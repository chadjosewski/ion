//! Saved-preset launcher. Dispatch happens before Tauri or a webview exists.
//! Configuration is read-only; only the autostart log, the engine key and the policy-stop record may be created.
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::launch_policy::stop_record::{self, PolicyStop};
use crate::launch_policy::watch::{StopKind, WatchSet, WatchStop};
use crate::launch_policy::{Extensions, StopReason};
use crate::HerdError;

pub(crate) const FILE_WAIT_SECS: u64 = 300;
const LOG_LIMIT: u64 = 10 * 1024 * 1024;
/// The launch was refused before start.
const EXIT_REFUSED: i32 = 6;
/// The launch was stopped by policy.
const EXIT_POLICY_STOP: i32 = 7;
/// How often a transient refusal is checked again.
const RECHECK_INTERVAL: std::time::Duration = std::time::Duration::from_secs(10);
const PREPARE_FAILURE_LINE: &str = "[herd] Could not prepare engine launch; run Doctor and check the engine key and arguments.";

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Desktop,
    ServePreset(String),
    AcknowledgePolicyStop,
    Invalid,
}

pub(crate) fn parse_args(args: impl IntoIterator<Item = OsString>) -> Mode {
    let args: Vec<OsString> = args.into_iter().collect();
    if args.is_empty() {
        return Mode::Desktop;
    }
    if args.len() == 1 && args[0] == "--acknowledge-policy-stop" {
        return Mode::AcknowledgePolicyStop;
    }
    if args.len() != 2 || args[0] != "--serve-preset" {
        return Mode::Invalid;
    }
    match args[1].to_str() {
        Some(id) if valid_preset_id(id) => Mode::ServePreset(id.to_owned()),
        _ => Mode::Invalid,
    }
}

pub(crate) fn valid_preset_id(id: &str) -> bool {
    !id.trim().is_empty()
        && !id.starts_with('-')
        && id.len() <= 512
        && !id.chars().any(char::is_control)
}

fn open_log(directory: &Path, limit: u64) -> io::Result<File> {
    fs::create_dir_all(directory)?;
    let path = directory.join("autostart.log");
    match fs::symlink_metadata(&path) {
        Ok(meta) if !meta.file_type().is_file() => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "autostart log must be a regular file",
            ));
        }
        Ok(meta) if meta.len() > limit => {
            let previous = directory.join("autostart.1.log");
            match fs::symlink_metadata(&previous) {
                Ok(meta) if !meta.file_type().is_file() => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "previous autostart log must be a regular file",
                    ));
                }
                Ok(_) => fs::remove_file(&previous)?,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
            fs::rename(&path, previous)?;
        }
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    OpenOptions::new().create(true).append(true).open(path)
}

/// Any engine exit other than success is reported as 1; the codes 2 to 7
/// belong to the launcher itself.
fn engine_exit_code(code: Option<i32>) -> i32 {
    if code == Some(0) {
        0
    } else {
        1
    }
}

pub(crate) fn dispatch(extensions: &Extensions) -> Option<i32> {
    let mode = parse_args(std::env::args_os().skip(1));
    if mode == Mode::Desktop {
        return None;
    }
    let mut log = match crate::paths::local_data_dir()
        .map_err(|_| io::Error::other("local data folder unavailable"))
        .and_then(|dir| open_log(&dir.join("logs"), LOG_LIMIT))
    {
        Ok(log) => log,
        Err(_) => return Some(1),
    };
    if mode == Mode::AcknowledgePolicyStop {
        let cleared = stop_record::record_path().and_then(|path| stop_record::clear_at(&path));
        if cleared.is_err() {
            let _ = writeln!(log, "[herd] Could not remove the policy stop record.");
            return Some(1);
        }
        let _ = writeln!(log, "[herd] Policy stop acknowledged.");
        return Some(0);
    }
    let Mode::ServePreset(id) = mode else {
        let _ = writeln!(
            log,
            "[herd] Invalid launcher arguments; expected --serve-preset <id>."
        );
        return Some(2);
    };
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(_) => {
            let _ = writeln!(log, "[herd] Cannot start launcher runtime.");
            return Some(1);
        }
    };
    let code = runtime.block_on(run_launcher(id, &mut log, extensions));
    let _ = log.flush();
    // A disconnected NAS can leave a blocking filesystem call outstanding.
    // Do not wait without a deadline while shutting down the launcher runtime.
    runtime.shutdown_timeout(std::time::Duration::from_secs(1));
    Some(code)
}

type Stop = tokio::sync::watch::Receiver<bool>;

async fn cancelled(stop: &mut Stop) {
    loop {
        let stopped = *stop.borrow_and_update();
        if stopped || stop.changed().await.is_err() {
            return;
        }
    }
}

async fn cancellable<T>(stop: &mut Stop, work: impl std::future::Future<Output = T>) -> Option<T> {
    tokio::select! {
        biased;
        _ = cancelled(stop) => None,
        result = work => Some(result),
    }
}

fn retry_allowed(completed: u8, limit: u8, code: i32, stopped: bool) -> bool {
    !stopped && completed < limit && !matches!(code, 0 | 2 | 4 | 5 | 6 | 7)
}

/// Admits the launch, checking a transient refusal again every `interval`
/// until `window` has passed. None means Stop arrived.
async fn admit_with_recheck<F, Fut>(
    stop: &mut Stop,
    log: &mut File,
    window: std::time::Duration,
    interval: std::time::Duration,
    mut attempt: F,
) -> Option<crate::launch_policy::pipeline::Verdict>
where
    F: FnMut(tokio::time::Instant) -> Fut,
    Fut: std::future::Future<Output = crate::launch_policy::pipeline::Verdict>,
{
    use crate::launch_policy::pipeline::Verdict;
    let deadline = tokio::time::Instant::now() + window;
    let mut announced = false;
    loop {
        let verdict = match cancellable(stop, tokio::time::timeout_at(deadline, attempt(deadline)))
            .await?
        {
            Ok(verdict) => verdict,
            Err(_) => return Some(Verdict::Refused(crate::launch_policy::Decision::refuse(
                "Launch policy checking did not finish within the re-check window. Try again."
            ).transient())),
        };
        match verdict {
            Verdict::Refused(decision)
                if decision.transient && tokio::time::Instant::now() + interval <= deadline =>
            {
                if !announced {
                    announced = true;
                    let _ = writeln!(
                        log,
                        "[herd] Not started yet: {} Checking again for up to {} seconds.",
                        decision.headline,
                        window.as_secs()
                    );
                }
                cancellable(stop, tokio::time::sleep(interval)).await?;
            }
            other => return Some(other),
        }
    }
}

async fn run_launcher(id: String, log: &mut File, ext: &Extensions) -> i32 {
    let (stop_tx, mut stop) = tokio::sync::watch::channel(false);
    #[cfg(unix)]
    let signals = {
        use tokio::signal::unix::{signal, SignalKind};
        // Register once, before any file access, spawn, or retry delay. Tokio
        // keeps the installed handler even after a Signal is dropped.
        let (mut terminate, mut interrupt) = match (
            signal(SignalKind::terminate()),
            signal(SignalKind::interrupt()),
        ) {
            (Ok(terminate), Ok(interrupt)) => (terminate, interrupt),
            _ => {
                let _ = writeln!(log, "[herd] Cannot install launcher stop handlers.");
                return 1;
            }
        };
        tokio::spawn(async move {
            tokio::select! {
                _ = terminate.recv() => {},
                _ = interrupt.recv() => {},
            }
            let _ = stop_tx.send(true);
        })
    };
    // Runs on the thread that blocks on this launcher, before any task exists,
    // so the event's short retry wait holds up no runtime worker.
    #[cfg(windows)]
    let _stop_request =
        windows_stop_request(crate::launcher_stop::current_event_name(), &stop_tx, log);
    #[cfg(not(unix))]
    let _keep_stop_channel = stop_tx;

    // Windows Task Scheduler and systemd own their bounded retry policy.
    // launchd has no retry-count setting: one invocation gets four attempts,
    // and the plist deliberately has no KeepAlive respawn rule.
    let limit = if cfg!(target_os = "macos") { 4 } else { 1 };
    let mut completed = 0;
    let code = loop {
        if *stop.borrow() {
            break 0;
        }
        let code = serve(id.clone(), log, &mut stop, ext).await;
        completed += 1;
        if !retry_allowed(completed, limit, code, *stop.borrow()) {
            break code;
        }
        let _ = writeln!(
            log,
            "[herd] Attempt {completed}/{limit} ended; retrying in 60 seconds."
        );
        if cancellable(
            &mut stop,
            tokio::time::sleep(std::time::Duration::from_secs(60)),
        )
        .await
        .is_none()
        {
            break 0;
        }
    };
    #[cfg(unix)]
    signals.abort();
    if *stop.borrow() {
        let _ = writeln!(
            log,
            "[herd] Stop requested; launcher exiting with code {code}."
        );
    }
    code
}

/// The Windows stop request: a watch on this user's session stop event, or
/// None, logged, when it cannot be installed. The caller keeps `stop` alive.
#[cfg(windows)]
fn windows_stop_request(
    name: crate::HerdResult<String>,
    stop: &tokio::sync::watch::Sender<bool>,
    log: &mut File,
) -> Option<crate::launcher_stop::StopWatch> {
    let watch = name
        .and_then(|name| crate::launcher_stop::StopEvent::create(&name))
        .and_then(|event| event.watch(stop.clone()));
    match watch {
        Ok(watch) => Some(watch),
        Err(_) => {
            let _ = writeln!(
                log,
                "[herd] Graceful stop unavailable; Stop task will end the launcher."
            );
            None
        }
    }
}

async fn serve(id: String, log: &mut File, stop: &mut Stop, ext: &Extensions) -> i32 {
    use crate::commands::presets;
    use crate::engine::launch::{assemble, ResolveMode, ResolveOptions};
    use crate::engine::{ActiveEngine, InferenceEngine};
    use crate::launch_policy::machine_policy;
    use crate::launch_policy::pipeline::{Request, Verdict};
    use crate::launch_policy::stop_record::{launch_fingerprint, read_at, record_path, write_at, RECORD_VERSION};
    use crate::launch_policy::watch::start_watches;
    use crate::launch_policy::Purpose;
    use std::process::Stdio;
    use std::sync::Arc;
    use std::time::Duration;

    let _ = writeln!(
        log,
        "[herd] Launcher started at {}.",
        chrono::Utc::now().to_rfc3339()
    );
    // This computer's launch policy applies to every start, so it is checked
    // before the preset is read. A provider that failed registration is
    // reported first, as admission reports it: the policy would call a
    // required one missing from the build.
    if let Some(problem) = ext.problems.first() {
        log_refusal(log, &crate::launch_policy::decision::registration_problem(problem));
        return EXIT_REFUSED;
    }
    if let Some(code) = machine_policy_step(ext, log, stop, machine_policy::READ_TIMEOUT).await {
        return code;
    }
    let preset = match cancellable(stop, async {
        tokio::time::timeout(
            Duration::from_secs(FILE_WAIT_SECS),
            tokio::task::spawn_blocking(move || {
                presets::list_presets_readonly()
                    .map(|store| store.presets.into_iter().find(|preset| preset.id == id))
            }),
        )
        .await
    })
    .await
    {
        Some(Ok(Ok(Ok(Some(preset))))) => preset,
        None => return 0,
        _ => {
            let _ = writeln!(
                log,
                "[herd] Preset not found or its file could not be read; no engine started."
            );
            return 2;
        }
    };
    let config = preset.server_config();
    let guard_config = config.clone();
    let admitted = cancellable(stop, async {
        tokio::time::timeout(
            Duration::from_secs(10),
            tokio::task::spawn_blocking(move || {
                crate::net::validate_preset_for_autostart(&preset, &guard_config)
            }),
        )
        .await
    })
    .await;
    if admitted.is_none() {
        return 0;
    }
    if !matches!(admitted, Some(Ok(Ok(Ok(()))))) {
        let _ = writeln!(log, "[herd] Refused unconfirmed or unauthenticated non-loopback preset; confirm its current host in Herd.");
        return 4;
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(FILE_WAIT_SECS);
    let _ = writeln!(
        log,
        "[herd] Waiting up to {FILE_WAIT_SECS} seconds for the engine and model."
    );
    loop {
        let model = config.model_path.clone();
        let available = cancellable(stop, async {
            tokio::time::timeout_at(
                deadline,
                tokio::task::spawn_blocking(move || files_available(&model)),
            )
            .await
        })
        .await;
        match available {
            Some(Ok(Ok(Some(())))) => break,
            None => return 0,
            _ if tokio::time::Instant::now() < deadline => {
                if cancellable(
                    stop,
                    tokio::time::sleep_until(std::cmp::min(
                        deadline,
                        tokio::time::Instant::now() + Duration::from_millis(500),
                    )),
                )
                .await
                .is_none()
                {
                    return 0;
                }
            }
            _ => {
                let _ = writeln!(log, "[herd] Engine or model still missing after {FILE_WAIT_SECS} seconds; check paths and network access.");
                return 3;
            }
        }
    }
    let occupied = cancellable(
        stop,
        crate::commands::server::port_in_use(&config.host, config.port),
    )
    .await;
    if occupied.is_none() {
        return 0;
    }
    if occupied == Some(true) {
        let _ = writeln!(
            log,
            "[herd] Refused Start: preset endpoint is already in use."
        );
        return 1;
    }
    let build_config = config.clone();
    let want_grammar = ext.wants_grammar();
    let resolved = cancellable(stop, async {
        tokio::time::timeout(
            Duration::from_secs(30),
            tokio::task::spawn_blocking(move || {
                ActiveEngine::resolve_launch(&build_config, ResolveOptions { mode: ResolveMode::Start, want_grammar })
            }),
        )
        .await
    })
    .await;
    let resolved = match resolved {
        Some(Ok(Ok(Ok(resolved)))) => Arc::new(resolved),
        None => return 0,
        _ => {
            let _ = writeln!(log, "{PREPARE_FAILURE_LINE}");
            return 1;
        }
    };
    // A launch that was stopped by policy stays refused until the stop is
    // acknowledged. It is compared as configured, without proposals.
    let fp = launch_fingerprint(&assemble(&resolved).record, &config.extensions, &resolved.settings_extensions);
    let record = record_path().map_err(|e| e.to_string()).and_then(|p| read_at(&p));
    if let Some(code) = latch_step(record, &fp, log) {
        return code;
    }
    let crash = crate::launch_policy::crash::Session::begin();
    let latest = std::sync::Mutex::new(Arc::clone(&resolved));
    let request = Request { config, purpose: Purpose::Start, replacing: None };
    let mut first = true;
    let mut admitted = match admit_with_recheck(stop, log, ext.recheck_window(), RECHECK_INTERVAL, |boot_deadline| {
        let refresh = !std::mem::replace(&mut first, false);
        let request = request.clone();
        let (latest, crash) = (&latest, &crash);
        async move {
            // Failed help probes expire in the engine's cache. Resolving again
            // also observes a changed engine path/settings during this window.
            let resolved = if refresh {
                let config = request.config.clone();
                match tokio::time::timeout(Duration::from_secs(30), tokio::task::spawn_blocking(move || {
                    ActiveEngine::resolve_launch(&config, ResolveOptions { mode: ResolveMode::Start, want_grammar })
                })).await {
                    Ok(Ok(Ok(resolved))) => Arc::new(resolved),
                    _ => return Verdict::PrepareTimedOut,
                }
            } else {
                Arc::clone(&latest.lock().unwrap_or_else(|e| e.into_inner()))
            };
            let fingerprint = launch_fingerprint(&assemble(&resolved).record, &request.config.extensions, &resolved.settings_extensions);
            let path = match record_path() {
                Ok(path) => path,
                Err(_) => return Verdict::Refused(crate::launch_policy::Decision::refuse("Cannot read the policy stop record; acknowledge the stop in Herd's Settings.")),
            };
            // A newly resolved engine/settings snapshot must pass the latch too.
            if let Some(refusal) = stop_refusal(read_at(&path), &fingerprint) {
                return Verdict::Refused(refusal);
            }
            crash.arm(path, fingerprint);
            *latest.lock().unwrap_or_else(|e| e.into_inner()) = Arc::clone(&resolved);
            admit_for_boot(ext, resolved, request, boot_deadline).await
        }
    })
    .await
    {
        Some(Verdict::Admitted(admitted)) => admitted,
        None => return 0,
        Some(Verdict::Refused(decision)) => {
            log_refusal(log, &decision);
            return EXIT_REFUSED;
        }
        Some(Verdict::Failed(error)) => {
            let _ = writeln!(log, "{}", failed_launch_line(&error));
            return 4;
        }
        Some(Verdict::PrepareTimedOut) => {
            let _ = writeln!(log, "{PREPARE_FAILURE_LINE}");
            return 1;
        }
    };
    let resolved = latest.into_inner().unwrap_or_else(|e| e.into_inner());
    let fp = launch_fingerprint(&assemble(&resolved).record, &request.config.extensions, &resolved.settings_extensions);
    for note in &resolved.notes {
        let _ = writeln!(log, "{}", crate::engine::launch::note_line(note));
    }
    for line in admitted.launch().record.log_lines() {
        let _ = writeln!(log, "[herd] {line}");
    }
    let (stdout, stderr) = match (log.try_clone(), log.try_clone()) {
        (Ok(stdout), Ok(stderr)) => (stdout, stderr),
        _ => return 1,
    };
    admitted.set_stdio(Some(Stdio::null()), Stdio::from(stdout), Stdio::from(stderr));
    let launch = admitted.launch();
    let decision = admitted.decision().clone();
    // Do not cancel an in-flight native spawn: receive the retained child and
    // explicitly kill/reap it if Stop arrived during containment setup.
    if *stop.borrow() {
        return 0;
    }
    use crate::launch_policy::lifecycle::{self, StartError};
    let mut child = match lifecycle::spawn_prepared(admitted, Some(stop)).await {
        Ok(None) => return 0,
        Ok(Some(child)) => child,
        Err(StartError::Refused(decision)) => {
            // An engine already spawned. End this invocation after cleanup.
            log_refusal(log, &decision);
            return EXIT_REFUSED;
        }
        Err(StartError::Process(_)) => {
            let _ = writeln!(
                log,
                "[herd] Engine spawn or containment failed; no uncontained engine is accepted."
            );
            return 1;
        }
    };
    // Each watch runs from here until the engine has ended.
    let mut watches = start_watches(ext, next_server_id(), child.id(), launch, decision);
    let _ = writeln!(log, "[herd] Engine started; launcher owns its lifetime.");
    let (code, reason) = wait_for_engine(&mut child, stop, log, watches.as_mut()).await;
    child.finish().await;
    if let Some(reason) = reason {
        let stopped = PolicyStop {
            version: RECORD_VERSION,
            fingerprint: fp,
            stopped_at: chrono::Utc::now().to_rfc3339(),
            reason,
        };
        if record_path().and_then(|path| write_at(&path, &stopped)).is_err() {
            let _ = writeln!(log, "[herd] Could not record the policy stop.");
        }
    }
    let _ = writeln!(
        log,
        "[herd] Engine supervision ended with launcher exit code {code}."
    );
    code
}

async fn admit_for_boot(
    ext: &Extensions,
    resolved: std::sync::Arc<crate::engine::launch::Resolved>,
    request: crate::launch_policy::pipeline::Request,
    boot_deadline: tokio::time::Instant,
) -> crate::launch_policy::pipeline::Verdict {
    use crate::launch_policy::{
        lifecycle,
        pipeline::{admit_by, Verdict},
        PROVIDER_TIMEOUT,
    };
    let deadline = boot_deadline.min(tokio::time::Instant::now() + PROVIDER_TIMEOUT);
    match admit_by(ext, resolved, request, deadline).await {
        Verdict::Admitted(admitted) => match lifecycle::prepare(ext, admitted, deadline).await {
            Ok(prepared) => Verdict::Admitted(prepared),
            Err(reason) => Verdict::Refused(reason),
        },
        other => other,
    }
}

/// Logs a refusal before start: its headline, then each finding.
fn log_refusal(log: &mut File, decision: &crate::launch_policy::Decision) {
    let _ = writeln!(log, "[herd] Refused before start: {}", decision.headline);
    for finding in &decision.findings {
        let _ = writeln!(log, "[herd]   {}: {}", finding.field, finding.text);
    }
}

/// Logs a stop by policy: its headline, then each finding.
fn log_policy_stop(log: &mut File, reason: &StopReason) {
    let _ = writeln!(log, "[herd] Stopped by policy: {}", reason.headline);
    for finding in &reason.findings {
        let _ = writeln!(log, "[herd]   {}: {}", finding.field, finding.text);
    }
}

/// This computer's launch policy, checked with up to `timeout` to read it:
/// the exit code when the launcher ends here (0 when Stop arrived), with
/// the refusal logged, or None to go on.
async fn machine_policy_step(
    ext: &Extensions,
    log: &mut File,
    stop: &mut Stop,
    timeout: std::time::Duration,
) -> Option<i32> {
    use crate::launch_policy::machine_policy;
    match cancellable(stop, machine_policy::decide_in_time(ext, timeout)).await {
        None => Some(0),
        Some(Ok(None)) => None,
        Some(Ok(Some(decision))) => {
            log_refusal(log, &decision);
            Some(EXIT_REFUSED)
        }
        Some(Err(_)) => {
            let _ = writeln!(
                log,
                "[herd] Could not read this computer's launch policy in time; no engine started."
            );
            Some(EXIT_REFUSED)
        }
    }
}

/// The policy-stop record's latch for the launch with `fingerprint`, given
/// the record as `read_at` returned it: `EXIT_REFUSED`, with the reason
/// logged, when the record stopped this launch or cannot be read; None to go
/// on.
fn latch_step(
    record: Result<Option<PolicyStop>, String>,
    fingerprint: &str,
    log: &mut File,
) -> Option<i32> {
    let refusal = stop_refusal(record, fingerprint)?;
    let _ = writeln!(log, "[herd] {}", refusal.headline);
    Some(EXIT_REFUSED)
}

/// The same latch refusal for initial preparation and every fresh resolution.
fn stop_refusal(
    record: Result<Option<PolicyStop>, String>,
    fingerprint: &str,
) -> Option<crate::launch_policy::Decision> {
    use crate::launch_policy::stop_record::{latch, Latch};
    match latch(record, fingerprint) {
        Latch::Clear => None,
        Latch::Stopped(stopped) => Some(crate::launch_policy::Decision::refuse(format!(
            "This launch was stopped by policy at {}: {} Acknowledge the stop in Herd's Settings, run herd --acknowledge-policy-stop, or change the preset.",
            stopped.stopped_at, stopped.reason.headline
        ))),
        Latch::Unreadable => Some(crate::launch_policy::Decision::refuse(
            "Cannot read the policy stop record; no engine started. Acknowledge the stop in Herd's Settings or run herd --acknowledge-policy-stop."
        )),
    }
}

/// The log line for a launch whose final command failed Herd's key check:
/// the check's own reason, which names an option but never a value, or the
/// general line for any other error.
fn failed_launch_line(error: &HerdError) -> String {
    match error {
        HerdError::Failure(failure) if matches!(failure.code, crate::error::ErrorCode::Validation | crate::error::ErrorCode::Dependency) => format!("[herd] Refused prepared launch: {}", error.detail()),
        _ => "[herd] Refused prepared launch: non-loopback engine has no verified authentication argument.".into(),
    }
}

/// Herd's id for the next engine this launcher starts. On macOS one launcher
/// makes up to four attempts, and every start gets a new id.
fn next_server_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

fn files_available(model: &str) -> Option<()> {
    #[cfg(target_os = "macos")]
    {
        // MLX stores a model as a directory. Its configured environment can be
        // on a volume that appears after login, just like a GGUF mount.
        let environment = crate::engine::mlx::try_venv_dir().ok()??;
        (environment.join("bin/python").is_file() && Path::new(model).is_dir()).then_some(())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let settings = crate::commands::settings::get_settings_sync().ok()?;
        let binary =
            crate::engine::llamacpp::find_llama_server(settings.llama_server_path.as_deref())?;
        (binary.is_file() && Path::new(model).is_file()).then_some(())
    }
}

/// Supervises the engine until it exits, Stop arrives or a watch stops it.
/// Returns the launcher's exit code, with the reason when policy stopped
/// the engine. A stop a watch asked for wins over the engine's own exit,
/// also when the exit comes first; Herd's own stop for a failed watch does
/// not, when the engine had already exited.
async fn wait_for_engine(
    child: &mut tokio::process::Child,
    stop: &mut Stop,
    log: &mut File,
    mut watches: Option<&mut WatchSet>,
) -> (i32, Option<StopReason>) {
    enum Ended {
        Stopped,
        Exited(io::Result<std::process::ExitStatus>),
        Policy(WatchStop),
    }
    let end = watches.as_ref().map(|watches| watches.end_signal());
    let ended = {
        // Never ready without watches, nor once every watch has ended quietly.
        let policy_stop = async {
            match watches.as_deref_mut() {
                Some(watches) => match watches
                    .next_stop_with_warnings(|line| {
                        let _ = writeln!(log, "{line}");
                    })
                    .await
                {
                    Some(stop) => stop,
                    None => std::future::pending().await,
                },
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            biased;
            _ = cancelled(stop) => Ended::Stopped,
            status = child.wait() => Ended::Exited(status),
            stop = policy_stop => Ended::Policy(stop),
        }
    };
    // A watch that saw the engine end before Herd did is not a policy stop.
    let ended = match ended {
        Ended::Policy(stop) if stop.kind == StopKind::WatchFailed => match child.try_wait() {
            Ok(Some(status)) => Ended::Exited(Ok(status)),
            _ => Ended::Policy(stop),
        },
        other => other,
    };
    let (code, reason) = match ended {
        Ended::Exited(Ok(status)) => {
            // The engine ended on its own; its watches end with it.
            if let Some(end) = &end {
                end.signal();
            }
            #[cfg(unix)]
            let signal = std::os::unix::process::ExitStatusExt::signal(&status);
            #[cfg(not(unix))]
            let signal: Option<i32> = None;
            match (status.code(), signal) {
                (Some(code), _) => {
                    let _ = writeln!(log, "[herd] Engine exited with code {code}.");
                }
                (None, Some(signal)) => {
                    let _ = writeln!(log, "[herd] Engine ended by signal {signal}.");
                }
                (None, None) => { let _ = writeln!(log, "[herd] Engine exited without a reported exit code."); }
            }
            // A stop a watch had already asked for still stops this launch.
            if let Some(reason) = watches.as_deref_mut().and_then(|watch| {
                watch.try_requested_stop(|line| {
                    let _ = writeln!(log, "{line}");
                })
            }) {
                log_policy_stop(log, &reason);
                return (EXIT_POLICY_STOP, Some(reason));
            }
            return (engine_exit_code(status.code()), None);
        }
        Ended::Exited(Err(_)) => {
            let _ = writeln!(log, "[herd] Could not read the engine's exit status; confirming cleanup.");
            let reason = watches.and_then(|watch| watch.try_requested_stop(|line| { let _ = writeln!(log, "{line}"); }));
            if let Some(reason) = &reason { log_policy_stop(log, reason); }
            (if reason.is_some() { EXIT_POLICY_STOP } else { 1 }, reason)
        }
        Ended::Stopped => (0, None),
        Ended::Policy(stop) => {
            log_policy_stop(log, &stop.reason);
            (EXIT_POLICY_STOP, Some(stop.reason))
        }
    };
    // Child::kill includes wait/reaping. The retained child, not a port or an
    // executable-name lookup, is the sole target. Bound failure remains visible.
    match tokio::time::timeout(
        std::time::Duration::from_secs(5),
        crate::process::kill_engine(child),
    )
    .await
    {
        Ok(Ok(())) => {
            if let Some(end) = &end {
                end.signal();
            }
            (code, reason)
        }
        _ => {
            let _ = writeln!(
                log,
                "[herd] Engine cleanup could not be confirmed within five seconds."
            );
            // Never spawn a replacement while an earlier child's cleanup is
            // uncertain. Its retained handle lasts until the launcher exits.
            (5, reason)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::models::test_dirs::TempDir;
    use crate::launch_policy::pipeline::Admitted;
    use crate::launch_policy::watch::start_watches;
    use crate::launch_policy::{Decision, LaunchView, Provider, RuntimeWatch, WatchContext, WatchEnd};
    use std::sync::Arc;
    use std::time::Duration;

    fn args(items: &[&str]) -> Mode {
        parse_args(items.iter().map(OsString::from))
    }

    #[test]
    fn cli_is_exact_and_never_turns_bad_launcher_arguments_into_desktop() {
        assert_eq!(args(&[]), Mode::Desktop);
        assert_eq!(
            args(&["--serve-preset", "p123"]),
            Mode::ServePreset("p123".into())
        );
        for bad in [
            &["--serve-preset"][..],
            &["--serve-preset", ""],
            &["--serve-preset", "--help"],
            &["--serve-preset", "p1", "extra"],
            &["--unknown"],
            &["--serve-preset", "p1\n--host"],
        ] {
            assert_eq!(args(bad), Mode::Invalid);
        }
    }

    #[test]
    fn rotation_preserves_latest_log_and_uses_append_at_boundary() {
        let dir = TempDir::new("launcher-logs");
        let log = dir.path().join("autostart.log");
        let old = dir.path().join("autostart.1.log");
        fs::write(&log, b"1234").unwrap();
        fs::write(&old, b"older").unwrap();
        writeln!(open_log(dir.path(), 4).unwrap(), "more").unwrap();
        assert_eq!(fs::read(&old).unwrap(), b"older");
        let latest = fs::read(&log).unwrap();
        writeln!(open_log(dir.path(), 4).unwrap(), "new").unwrap();
        assert_eq!(fs::read(&old).unwrap(), latest);
        assert_eq!(fs::read(&log).unwrap(), b"new\n");
    }

    #[test]
    fn rotation_refuses_directory_targets_and_exit_mapping_is_exact() {
        let dir = TempDir::new("launcher-invalid-log");
        fs::create_dir(dir.path().join("autostart.log")).unwrap();
        assert!(open_log(dir.path(), LOG_LIMIT).is_err());
        assert_eq!(engine_exit_code(Some(23)), 1);
        assert_eq!(engine_exit_code(Some(0)), 0);
        assert_eq!(engine_exit_code(None), 1);
        assert_eq!(FILE_WAIT_SECS, 300);
    }

    #[test]
    fn retries_are_bounded_and_never_repeat_success_invalid_binding_or_stop() {
        for code in [1, 3, 9, -1] {
            assert!(retry_allowed(1, 4, code, false));
            assert!(retry_allowed(3, 4, code, false));
            assert!(!retry_allowed(4, 4, code, false));
            assert!(!retry_allowed(1, 4, code, true));
            assert!(!retry_allowed(1, 1, code, false));
        }
        for code in [0, 2, 4, 5] {
            assert!(!retry_allowed(1, 4, code, false));
        }
    }

    #[test]
    fn engine_exits_map_to_one_and_policy_codes_are_never_retried() {
        for code in [Some(1), Some(2), Some(4), Some(5), Some(6), Some(7), Some(23), Some(-1073741819), None] { assert_eq!(engine_exit_code(code), 1, "{code:?}"); }
        assert_eq!(engine_exit_code(Some(0)), 0);
        for code in [1, 3, 9, -1] { assert!(retry_allowed(1, 4, code, false)); }
        for code in [0, 2, 4, 5, 6, 7] { assert!(!retry_allowed(1, 4, code, false), "{code}"); }
    }

    #[tokio::test]
    async fn transient_refusals_are_rechecked_until_the_window_closes() {
        use crate::launch_policy::pipeline::Verdict;
        use crate::launch_policy::Decision;
        use std::time::Duration;
        let dir = TempDir::new("recheck");
        let mut log = File::create(dir.path().join("log")).unwrap();
        let (_tx, mut stop) = tokio::sync::watch::channel(false);
        let mut attempts = 0;
        let verdict = admit_with_recheck(&mut stop, &mut log, Duration::from_millis(300), Duration::from_millis(50),
            |_| { attempts += 1; async { Verdict::Refused(Decision::refuse("Not now.").transient()) } }).await;
        assert!(matches!(verdict, Some(Verdict::Refused(d)) if d.transient) && (2..=7).contains(&attempts), "{attempts}");   // 7 on an idle machine; at least one re-check
        assert_eq!(fs::read_to_string(dir.path().join("log")).unwrap().matches("[herd] Not started yet: Not now.").count(), 1);
        let mut hard = 0;
        let verdict = admit_with_recheck(&mut stop, &mut log, Duration::from_secs(5), Duration::from_millis(50),
            |_| { hard += 1; async { Verdict::Refused(Decision::refuse("No.")) } }).await;
        assert!(matches!(verdict, Some(Verdict::Refused(_))) && hard == 1);
    }

    #[tokio::test]
    async fn a_pending_admission_cannot_overrun_the_recheck_window() {
        use crate::launch_policy::pipeline::Verdict;
        let dir = TempDir::new("recheck-deadline");
        let mut log = File::create(dir.path().join("log")).unwrap();
        let (_tx, mut stop) = tokio::sync::watch::channel(false);
        let outcome = tokio::time::timeout(Duration::from_secs(1), admit_with_recheck(
            &mut stop, &mut log, Duration::from_millis(30), Duration::from_millis(5),
            |_| std::future::pending::<Verdict>(),
        )).await.expect("the admission overran its re-check window");
        assert!(matches!(outcome, Some(Verdict::Refused(d)) if d.transient && d.validate().is_ok()));
    }

    #[tokio::test]
    async fn transient_preparation_repeats_full_admission_under_one_boot_deadline() {
        use crate::launch_policy::{Admission, EngineProcess, LaunchEnd, LaunchLifecycle, PreparedStart, Purpose};
        use crate::launch_policy::pipeline::{Request, Verdict};
        use std::sync::Mutex;
        use std::time::Instant;
        struct Retry {
            visits: Mutex<Vec<(Purpose, Instant)>>,
            admissions: Mutex<usize>,
        }
        impl Provider for Retry {
            fn extension_id(&self) -> &str {
                "example.retry"
            }
            fn surface_version(&self) -> u32 {
                2
            }
        }
        impl Admission for Retry {
            fn decide(&self, _: &LaunchView) -> Decision {
                *self.admissions.lock().unwrap() += 1;
                Decision::admit()
            }
        }
        struct Ready;
        impl PreparedStart for Ready {
            fn attach(&self, _: EngineProcess, _: Instant) -> Result<(), Decision> {
                unreachable!()
            }
            fn finished(self: Box<Self>, end: LaunchEnd) {
                assert_eq!(end, LaunchEnd::NeverStarted);
            }
        }
        impl LaunchLifecycle for Retry {
            fn prepare(
                &self,
                view: &LaunchView,
                deadline: Instant,
            ) -> Result<Box<dyn PreparedStart>, Decision> {
                let mut visits = self.visits.lock().unwrap();
                visits.push((view.purpose, deadline));
                if visits.len() == 1 {
                    Err(Decision::refuse("Check again.").transient())
                } else {
                    Ok(Box::new(Ready))
                }
            }
        }
        let retry = Arc::new(Retry {
            visits: Mutex::new(vec![]),
            admissions: Mutex::new(0),
        });
        let ext = Extensions::none()
            .without_machine_policy()
            .with_admission(retry.clone())
            .with_lifecycle(retry.clone());
        let dir = TempDir::new("retry-prepare");
        let mut log = File::create(dir.path().join("log")).unwrap();
        let (_tx, mut stop) = tokio::sync::watch::channel(false);
        let result = admit_with_recheck(
            &mut stop,
            &mut log,
            Duration::from_secs(2),
            Duration::from_millis(5),
            |deadline| {
                let request = Request {
                    config: LaunchView::for_test().config,
                    purpose: Purpose::Start,
                    replacing: None,
                };
                admit_for_boot(
                    &ext,
                    Arc::new(crate::engine::launch::test_resolved()),
                    request,
                    deadline,
                )
            },
        )
        .await;
        assert!(matches!(result, Some(Verdict::Admitted(_))));
        assert_eq!(*retry.admissions.lock().unwrap(), 2);
        let visits = retry.visits.lock().unwrap();
        assert_eq!(visits.len(), 2);
        assert_eq!(visits[0], visits[1]);
        assert_eq!(visits[0].0, Purpose::Start);
    }

    #[tokio::test]
    async fn a_stop_during_the_recheck_window_exits_at_once() {
        use crate::launch_policy::pipeline::Verdict;
        use crate::launch_policy::Decision;
        use std::time::Duration;
        let dir = TempDir::new("recheck-stop");
        let mut log = File::create(dir.path().join("log")).unwrap();
        let (tx, mut stop) = tokio::sync::watch::channel(false);
        tokio::spawn(async move { tokio::time::sleep(Duration::from_millis(100)).await; let _ = tx.send(true); });
        let started = std::time::Instant::now();
        let verdict = admit_with_recheck(&mut stop, &mut log, Duration::from_secs(120), Duration::from_secs(10),
            |_| async { Verdict::Refused(Decision::refuse("Not now.").transient()) }).await;
        assert!(verdict.is_none() && started.elapsed() < Duration::from_secs(2));
    }

    #[tokio::test]
    async fn the_machine_policy_refuses_before_the_preset_is_read() {
        fn refusing(_: &std::collections::BTreeSet<String>) -> Option<crate::launch_policy::Decision> {
            Some(crate::launch_policy::decision::missing_extension("example.other"))
        }
        let ext = Extensions { machine_policy: Some(refusing), ..Extensions::none() };
        let dir = TempDir::new("launcher-machine-policy");
        let path = dir.path().join("autostart.log");
        let mut log = File::create(&path).unwrap();
        let (_tx, mut stop) = tokio::sync::watch::channel(false);
        // No preset has this id, so a launcher that read the presets first
        // would exit 2.
        let code = serve("conformance-no-such-preset".into(), &mut log, &mut stop, &ext).await;
        assert_eq!(code, EXIT_REFUSED);
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("[herd] Refused before start: This computer's launch policy requires the extension \"example.other\""), "{text}");
    }

    #[tokio::test]
    async fn a_provider_that_failed_registration_is_reported_before_the_machine_policy() {
        use crate::launch_policy::{Admission, Decision, LaunchView, Provider, SURFACE_VERSION};
        struct TooNew;
        impl Provider for TooNew { fn extension_id(&self) -> &str { "example.policy" } fn surface_version(&self) -> u32 { SURFACE_VERSION + 1 } }
        impl Admission for TooNew { fn decide(&self, _: &LaunchView) -> Decision { Decision::admit() } }
        fn requires(present: &std::collections::BTreeSet<String>) -> Option<Decision> {
            (!present.contains("example.policy")).then(|| crate::launch_policy::decision::missing_extension("example.policy"))
        }
        let ext = Extensions { machine_policy: Some(requires), ..Extensions::none().with_admission(std::sync::Arc::new(TooNew)) };
        let dir = TempDir::new("launcher-registration-first");
        let path = dir.path().join("autostart.log");
        let mut log = File::create(&path).unwrap();
        let (_tx, mut stop) = tokio::sync::watch::channel(false);
        assert_eq!(serve("conformance-no-such-preset".into(), &mut log, &mut stop, &ext).await, EXIT_REFUSED);
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("registered incorrectly") && !text.contains("requires the extension"), "{text}");
    }

    #[tokio::test]
    async fn latched_stop_prevents_polling_new_work_and_interrupts_waits() {
        let (tx, mut rx) = tokio::sync::watch::channel(false);
        let stop_later = tx.clone();
        tokio::spawn(async move {
            let _ = stop_later.send(true);
        });
        assert!(tokio::time::timeout(
            std::time::Duration::from_secs(1),
            cancellable(&mut rx, std::future::pending::<()>())
        )
        .await
        .unwrap()
        .is_none());
        let mut polled = false;
        assert!(cancellable(&mut rx, async {
            polled = true;
        })
        .await
        .is_none());
        assert!(!polled);
        assert!(*rx.borrow());
        drop(tx);
    }

    #[test]
    fn refusals_and_policy_stops_keep_their_exit_codes() {
        // The systemd unit's RestartPreventExitStatus=2 4 5 6 7 names these numbers.
        assert_eq!((EXIT_REFUSED, EXIT_POLICY_STOP), (6, 7));
    }

    #[test]
    fn the_latch_refuses_the_stopped_launch_and_an_unreadable_record() {
        let dir = TempDir::new("launcher-latch");
        let path = dir.path().join("autostart.log");
        let mut log = File::create(&path).unwrap();
        let stop = PolicyStop { version: 1, fingerprint: "00ff".into(), stopped_at: "2026-11-13T10:00:00Z".into(), reason: StopReason::new("Example stop.") };
        assert_eq!(latch_step(Ok(Some(stop.clone())), "00ff", &mut log), Some(6));
        assert!(fs::read_to_string(&path).unwrap().contains("[herd] This launch was stopped by policy at 2026-11-13T10:00:00Z: Example stop."));
        assert_eq!(latch_step(Ok(Some(stop)), "0100", &mut log), None, "another launch goes on");
        assert_eq!(latch_step(Ok(None), "00ff", &mut log), None);
        assert_eq!(latch_step(Err("the policy stop record cannot be read".into()), "00ff", &mut log), Some(6));
        assert!(fs::read_to_string(&path).unwrap().contains("[herd] Cannot read the policy stop record; no engine started."));
    }

    #[test]
    fn a_stop_record_logs_no_text_it_cannot_show() {
        use crate::launch_policy::stop_record::{read_at, write_at};
        let dir = TempDir::new("launcher-stop-time");
        let record = dir.path().join("policy-stop.json");
        let stop = PolicyStop { version: 1, fingerprint: "00ff".into(),
            stopped_at: "2026\n[herd] Engine started; launcher owns its lifetime.\u{202e}".into(), reason: StopReason::new("Example stop.") };
        write_at(&record, &stop).unwrap();
        let path = dir.path().join("autostart.log");
        let mut log = File::create(&path).unwrap();
        assert_eq!(latch_step(read_at(&record), "00ff", &mut log), Some(EXIT_REFUSED));
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.lines().count() == 1 && text.starts_with("[herd] Cannot read the policy stop record;")
            && !text.contains("Engine started") && !text.contains('\u{202e}'), "{text:?}");
    }

    #[tokio::test]
    async fn a_launch_policy_that_cannot_be_read_in_time_refuses() {
        fn hangs(_: &std::collections::BTreeSet<String>) -> Option<crate::launch_policy::Decision> {
            std::thread::sleep(Duration::from_secs(1));
            None
        }
        let ext = Extensions { machine_policy: Some(hangs), ..Extensions::none() };
        let dir = TempDir::new("launcher-policy-timeout");
        let path = dir.path().join("autostart.log");
        let mut log = File::create(&path).unwrap();
        let (_tx, mut stop) = tokio::sync::watch::channel(false);
        assert_eq!(machine_policy_step(&ext, &mut log, &mut stop, Duration::from_millis(50)).await, Some(EXIT_REFUSED));
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("[herd] Could not read this computer's launch policy in time; no engine started."), "{text}");
    }

    #[test]
    fn a_failed_key_check_logs_its_reason() {
        let named = HerdError::validation("Cannot verify the engine key: this llama-server does not accept --foo. Review the engine version and launch options.".into());
        assert_eq!(failed_launch_line(&named), "[herd] Refused prepared launch: Cannot verify the engine key: this llama-server does not accept --foo. Review the engine version and launch options.");
        assert_eq!(failed_launch_line(&HerdError::internal("x".into())),
            "[herd] Refused prepared launch: non-loopback engine has no verified authentication argument.");
    }

    /// The key check refuses a remote launch as `serve` admits it, with the
    /// binary's option list; its log line is one line with no key.
    #[cfg(not(target_os = "macos"))]   // MLX serves only on loopback, so it has no key check
    #[tokio::test]
    async fn a_failed_key_check_logs_one_line_without_a_glued_key() {
        use crate::launch_policy::pipeline::{admit, Request, Verdict};
        let mut wrong = Vec::new();
        for (extra, shown, hidden) in [("--api-keysk-example", "does not accept --api-key….", &["sk-example", "keysk"][..]),
            ("--example\n[herd] Engine started; launcher owns its lifetime.", "does not accept --example….", &[]),
            // URL user information is redacted before anything is cut.
            ("--model-url:https://u:p@h.invalid/m.gguf", "does not accept --model-url:https://[redacted]@h.invalid/m.gguf.", &["u:p@"]),
            ("--hf-repohttps://u:p@h", "does not accept --hf-repohttps://[redacted]@h.", &["u:p@"]),
            ("-xhttps://u:p@h", "does not accept -xhttps://[redacted]@h.", &["u:p@"]),
            // Also when the user information holds '=', as base64 padding does.
            ("--model-url:https://u:p=@h.invalid/m", "does not accept --model-url:https://[redacted]@h.invalid/m.", &["//u", "u:p"]),
            ("-xhttps://u:dG9r==@h", "does not accept -xhttps://[redacted]@h.", &["//u", "dG9r"]),
            ("--hf-repohttps://u=x:p@h", "does not accept --hf-repohttps://[redacted]@h.", &["//u", "x:p"]),
            // So does one with a bidirectional, zero-width or line separator character.
            ("--x\u{202e}y", "does not accept --x….", &["\u{202e}"]),
            ("--x\u{200b}y", "does not accept --x….", &["\u{200b}"]),
            ("--x\u{2028}y", "does not accept --x….", &["\u{2028}"]),
            ("--\u{202e}yek-ipa--", "does not accept --….", &["\u{202e}", "yek-ipa"])] {
            let mut resolved = crate::engine::launch::test_resolved();
            resolved.grammar = crate::engine::option_grammar::OptionGrammar::from_help(include_str!("engine/fixtures/llama-server-help-master.txt")).map(Arc::new);
            resolved.groups[0].words[3] = "0.0.0.0".into();
            resolved.groups[2].words = vec![extra.into()];
            resolved.key = crate::engine::launch::KeyPlan::None;
            let mut config = LaunchView::for_test().config;
            config.host = "0.0.0.0".into();
            let request = Request { config, purpose: crate::launch_policy::Purpose::Start, replacing: None };
            let Verdict::Failed(error) = admit(&Extensions::none().without_machine_policy(), Arc::new(resolved), request).await else {
                panic!("the key check refuses {extra:?}");
            };
            let line = failed_launch_line(&error);
            // No character Rust's `{:?}` would escape, quotes and backslashes aside.
            let raw = |c: char| !matches!(c, '"' | '\'' | '\\') && c.escape_debug().nth(1).is_some();
            let one_line = line.lines().count() == 1 && line.matches("[herd]").count() == 1 && !line.chars().any(raw);
            if !one_line || !line.contains(shown) || ["sk-example", "keysk"].iter().chain(hidden).any(|value| line.contains(value)) {
                wrong.push(line);
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn every_engine_start_gets_a_new_server_id() {
        let (first, second) = (next_server_id(), next_server_id());
        assert!(first >= 1 && second > first, "{first} {second}");
    }

    #[test]
    fn acknowledging_a_policy_stop_is_its_own_exact_mode() {
        assert_eq!(args(&["--acknowledge-policy-stop"]), Mode::AcknowledgePolicyStop);
        assert_eq!(args(&["--acknowledge-policy-stop", "p1"]), Mode::Invalid);
    }
    /// Invoked as a separate process by the Windows arm below; a normal test run does nothing.
    #[test]
    fn wait_fixture() {
        if std::env::var("HERD_LAUNCHER_TEST_ROLE").as_deref() == Ok("wait") { std::thread::sleep(Duration::from_secs(30)); }
    }
    #[cfg(windows)]
    #[tokio::test]
    async fn a_stop_event_feeds_the_launcher_stop_channel() {
        let dir = TempDir::new("stop-event");
        let mut log = File::create(dir.path().join("log")).unwrap();
        let name = crate::launcher_stop::test_event_name();
        let (tx, mut stop) = tokio::sync::watch::channel(false);
        let watch = windows_stop_request(Ok(name.clone()), &tx, &mut log);
        assert!(watch.is_some());
        assert_eq!(
            crate::launcher_stop::signal(&name).unwrap(),
            crate::launcher_stop::Signalled::Sent
        );
        tokio::time::timeout(Duration::from_secs(2), cancelled(&mut stop))
            .await
            .unwrap();
        assert!(*stop.borrow());
        assert_eq!(fs::read_to_string(dir.path().join("log")).unwrap(), "");
    }
    #[cfg(windows)]
    #[tokio::test]
    async fn an_unavailable_stop_event_is_logged_and_keeps_the_launcher_running() {
        let dir = TempDir::new("stop-event-missing");
        let mut log = File::create(dir.path().join("log")).unwrap();
        let (tx, mut stop) = tokio::sync::watch::channel(false);
        let watch = windows_stop_request(Err(crate::HerdError::internal("no".into())), &tx, &mut log);
        assert!(watch.is_none());
        assert!(
            tokio::time::timeout(Duration::from_millis(300), cancelled(&mut stop))
                .await
                .is_err()
        ); // not stopped
        assert_eq!(
            fs::read_to_string(dir.path().join("log")).unwrap(),
            "[herd] Graceful stop unavailable; Stop task will end the launcher.\n"
        );
        drop(tx);
    }
    #[cfg(windows)]
    #[tokio::test]
    async fn a_signalled_stop_cancels_a_pending_admission() {
        use crate::launch_policy::pipeline::Verdict;
        let dir = TempDir::new("stop-event-admission");
        let mut log = File::create(dir.path().join("log")).unwrap();
        let name = crate::launcher_stop::test_event_name();
        let (tx, mut stop) = tokio::sync::watch::channel(false);
        let _watch = windows_stop_request(Ok(name.clone()), &tx, &mut log).unwrap();
        let signaller = tokio::task::spawn_blocking(move || {
            std::thread::sleep(Duration::from_millis(200));
            crate::launcher_stop::signal(&name)
        });
        let outcome = tokio::time::timeout(
            Duration::from_secs(5),
            admit_with_recheck(
                &mut stop,
                &mut log,
                Duration::from_secs(60),
                Duration::from_millis(50),
                |_| std::future::pending::<Verdict>(),
            ),
        )
        .await
        .unwrap();
        assert!(outcome.is_none());
        assert_eq!(
            signaller.await.unwrap().unwrap(),
            crate::launcher_stop::Signalled::Sent
        );
    }
    #[cfg(windows)]
    #[tokio::test]
    async fn a_signalled_stop_event_ends_a_running_engine_with_exit_zero() {
        let _forks = crate::commands::server::FORKS.read().await;
        let dir = TempDir::new("stop-event-engine");
        let mut log = open_log(dir.path(), LOG_LIMIT).unwrap();
        let name = crate::launcher_stop::test_event_name();
        let (tx, mut stop) = tokio::sync::watch::channel(false);
        let _watch = windows_stop_request(Ok(name.clone()), &tx, &mut log).unwrap();
        // Same real child as a_watch_stop_kills_the_engine_and_exits_seven.
        let cmd = {
            let mut c = tokio::process::Command::new(std::env::current_exe().unwrap());
            c.args(["--exact", "launcher::tests::wait_fixture", "--nocapture"])
                .env("HERD_LAUNCHER_TEST_ROLE", "wait")
                .stdout(std::process::Stdio::null());
            crate::process::hide_console(c.as_std_mut());
            c
        };
        let mut child = crate::process::spawn_engine(Admitted::for_test(cmd))
            .await
            .unwrap();
        let signaller = tokio::task::spawn_blocking(move || {
            std::thread::sleep(Duration::from_millis(200));
            crate::launcher_stop::signal(&name)
        });
        let (code, reason) = tokio::time::timeout(
            Duration::from_secs(10),
            wait_for_engine(&mut child, &mut stop, &mut log, None),
        )
        .await
        .unwrap();
        assert_eq!(code, 0);
        assert!(reason.is_none());
        assert!(child.try_wait().unwrap().is_some());
        assert_eq!(
            signaller.await.unwrap().unwrap(),
            crate::launcher_stop::Signalled::Sent
        );
    }
    #[tokio::test]
    async fn a_watch_stop_kills_the_engine_and_exits_seven() {
        struct StopsAtOnce;
        impl Provider for StopsAtOnce { fn extension_id(&self) -> &str { "example.watch" } fn surface_version(&self) -> u32 { 1 } }
        impl RuntimeWatch for StopsAtOnce {
            fn watch(&self, ctx: WatchContext) -> WatchEnd {
                assert!(ctx.report_warning("Check the engine."));
                assert!(!ctx.report_warning("Injected\nlog line."));
                WatchEnd::Stop(StopReason::new("Example stop."))
            }
        }
        let _forks = crate::commands::server::FORKS.read().await;
        let dir = TempDir::new("launcher-watch");
        let mut log = open_log(dir.path(), LOG_LIMIT).unwrap();
        writeln!(log, "[herd] Earlier launch.").unwrap();
        drop(log);
        let mut log = open_log(dir.path(), LOG_LIMIT).unwrap();
        #[cfg(unix)]
        let cmd = { let mut c = tokio::process::Command::new("/bin/sleep"); c.arg("30"); c };
        #[cfg(windows)]   // a real child, as process::windows::tests uses: on Windows this is the launcher's only kill path
        let cmd = { let mut c = tokio::process::Command::new(std::env::current_exe().unwrap());
            c.args(["--exact", "launcher::tests::wait_fixture", "--nocapture"]).env("HERD_LAUNCHER_TEST_ROLE", "wait").stdout(std::process::Stdio::null());
            crate::process::hide_console(c.as_std_mut()); c };
        let mut child = crate::process::spawn_engine(Admitted::for_test(cmd)).await.unwrap();
        let ext = Extensions::none().with_watch(Arc::new(StopsAtOnce));
        let mut watches = start_watches(&ext, 1, child.id(), Arc::new(LaunchView::for_test()), Decision::admit()).unwrap();
        let (_tx, mut stop) = tokio::sync::watch::channel(false);
        let (code, reason) = wait_for_engine(&mut child, &mut stop, &mut log, Some(&mut watches)).await;
        assert!(code == EXIT_POLICY_STOP && reason.is_some() && child.try_wait().unwrap().is_some());
        let contents = fs::read_to_string(dir.path().join("autostart.log")).unwrap();
        assert!(contents.starts_with("[herd] Earlier launch."));
        assert!(contents.contains("[herd] Warning (example.watch): Check the engine."));
        assert!(!contents.contains("Injected"));
        assert!(contents.contains("[herd] Stopped by policy: Example stop."));
    }

    /// A watch that ends at once: "early" returns ServerEnded, which Herd
    /// turns into its own stop; "stop" asks for a stop.
    #[cfg(target_os = "linux")]
    struct EndsAtOnce(&'static str);
    #[cfg(target_os = "linux")]
    impl Provider for EndsAtOnce { fn extension_id(&self) -> &str { "example.watch" } fn surface_version(&self) -> u32 { 1 } }
    #[cfg(target_os = "linux")]
    impl RuntimeWatch for EndsAtOnce { fn watch(&self, _: WatchContext) -> WatchEnd {
        if self.0 == "stop" { WatchEnd::Stop(StopReason::new("Example stop.")) } else { WatchEnd::ServerEnded } } }
    /// An engine that exits with code 3 once its stdin closes, watched by
    /// `watch`, after the watch's end is queued. This thread blocks until
    /// then, so the runtime handles no event meanwhile: on Linux,
    /// `Child::wait` learns of the exit only when the runtime next runs.
    #[cfg(target_os = "linux")]
    async fn exited_engine(watch: &'static str) -> (tokio::process::Child, WatchSet) {
        let mut cmd = tokio::process::Command::new("/bin/sh");
        cmd.args(["-c", "read line; exit 3"]).stdin(std::process::Stdio::piped());
        let mut child = crate::process::spawn_engine(Admitted::for_test(cmd)).await.unwrap();
        let ext = Extensions::none().with_watch(Arc::new(EndsAtOnce(watch)));
        let watches = start_watches(&ext, 1, child.id(), Arc::new(LaunchView::for_test()), Decision::admit()).unwrap();
        drop(child.stdin.take());
        let pid = child.id().unwrap();
        let started = std::time::Instant::now();
        let zombie = || fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| stat.rsplit_once(") ").is_some_and(|(_, rest)| rest.starts_with('Z')));
        while !zombie() {
            assert!(started.elapsed() < Duration::from_secs(5), "the engine did not exit");
            std::thread::sleep(Duration::from_millis(10));
        }
        std::thread::sleep(Duration::from_millis(200));   // the watch thread queues its end meanwhile
        (child, watches)
    }
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn an_engine_that_exits_first_is_not_stopped_by_policy() {
        let _forks = crate::commands::server::FORKS.read().await;
        let dir = TempDir::new("launcher-engine-first");
        let mut log = File::create(dir.path().join("log")).unwrap();
        // Herd's own stop for the watch that ended early is queued before the
        // runtime sees the exit, so the select! sees it first.
        let (mut child, mut watches) = exited_engine("early").await;
        let (_tx, mut stop) = tokio::sync::watch::channel(false);
        let (code, reason) = wait_for_engine(&mut child, &mut stop, &mut log, Some(&mut watches)).await;
        let text = fs::read_to_string(dir.path().join("log")).unwrap();
        assert!(code == 1 && reason.is_none(), "{code}: {text}");
        assert!(text.contains("[herd] Engine exited with code 3.") && !text.contains("Stopped by policy"), "{text}");
    }
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_requested_policy_stop_is_not_reclassified_as_an_engine_exit() {
        let _forks = crate::commands::server::FORKS.read().await;
        let dir = TempDir::new("launcher-policy-first");
        let mut log = File::create(dir.path().join("log")).unwrap();
        let (mut child, mut watches) = exited_engine("stop").await;
        // Keep the runtime from observing the exit before select!: the queued
        // policy stop must retain its reason even though try_wait can reap the engine.
        let (_tx, mut stop) = tokio::sync::watch::channel(false);
        let (code, reason) = wait_for_engine(&mut child, &mut stop, &mut log, Some(&mut watches)).await;
        let text = fs::read_to_string(dir.path().join("log")).unwrap();
        assert!(code == EXIT_POLICY_STOP && reason.is_some_and(|r| r.headline == "Example stop."), "{code}: {text}");
        assert!(text.contains("[herd] Stopped by policy: Example stop.") && !text.contains("[herd] Engine exited"), "{text}");
        assert!(child.try_wait().unwrap().is_some(), "the engine was not reaped");
    }
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_stop_the_watch_asked_for_wins_over_the_engine_exit() {
        let _forks = crate::commands::server::FORKS.read().await;
        let dir = TempDir::new("launcher-stop-pending");
        let mut log = File::create(dir.path().join("log")).unwrap();
        let (mut child, mut watches) = exited_engine("stop").await;
        // Let the runtime see the exit, so the engine's end comes first.
        tokio::time::sleep(Duration::from_millis(200)).await;
        let (_tx, mut stop) = tokio::sync::watch::channel(false);
        let (code, reason) = wait_for_engine(&mut child, &mut stop, &mut log, Some(&mut watches)).await;
        let text = fs::read_to_string(dir.path().join("log")).unwrap();
        assert!(code == EXIT_POLICY_STOP && reason.is_some_and(|r| r.headline == "Example stop."), "{code}: {text}");
        assert!(text.contains("[herd] Engine exited with code 3.") && text.contains("[herd] Stopped by policy: Example stop."), "{text}");
    }
}
