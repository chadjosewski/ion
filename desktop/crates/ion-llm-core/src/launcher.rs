//! Saved-preset launcher. Dispatch happens before Tauri or a webview exists.
//! Configuration is read-only. Engine output and ion diagnostics go to separate logs.
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::launch_policy::stop_record::{self, PolicyStop};
use crate::launch_policy::watch::{StopKind, WatchSet, WatchStop};
use crate::launch_policy::{Extensions, StopReason};
use crate::logging::{self, Component, RefusalStage};
use crate::paths::DataRoot;
use tracing::Level;

pub(crate) const FILE_WAIT_SECS: u64 = 300;
const LOG_LIMIT: u64 = 10 * 1024 * 1024;
/// The launch was refused before start.
const EXIT_REFUSED: i32 = 6;
/// The launch was stopped by policy.
const EXIT_POLICY_STOP: i32 = 7;
/// How often a transient refusal is checked again.
const RECHECK_INTERVAL: std::time::Duration = std::time::Duration::from_secs(10);
const PREPARE_FAILURE: &str = "Could not prepare the engine launch.";
const REFUSED: &str = "Launch refused.";
/// The launcher's start line, with the version that wrote it.
const STARTED: &str = concat!("Launcher started (ion ", env!("CARGO_PKG_VERSION"), ").");
const OPTIONS_REFUSED: &str =
    "The preset turns on options that let a model or a client act on this computer, and nobody has confirmed them for it. Open ion, choose the preset on Home, press Start and confirm.";
const OPTIONS_UNREADABLE: &str =
    "Could not read a file that says what the preset's options turn on: the one --mcp-servers-config names, or llama.cpp's config.ini.";
const PICTURE_FILE_REFUSED: &str =
    "The preset's picture file cannot be used. Run Check on the preset in ion to see which file and why.";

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
    let previous = directory.join("autostart.1.log");
    match fs::symlink_metadata(&path) {
        Ok(meta) if !meta.file_type().is_file() => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "autostart log must be a regular file",
            ));
        }
        Ok(meta) if meta.len() > limit => {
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
            fs::rename(&path, &previous)?;
        }
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    // A previous log that an earlier version left readable, or that rotation
    // just moved, becomes owner-only too.
    #[cfg(unix)]
    logging::tighten_log(&previous);
    let mut options = OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let file = options.open(path)?;
    // The log is owner-only; an existing one is tightened when it is opened.
    #[cfg(unix)]
    let _ = file.set_permissions(owner_only());
    Ok(file)
}

#[cfg(unix)]
fn owner_only() -> fs::Permissions {
    std::os::unix::fs::PermissionsExt::from_mode(0o600)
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

fn launcher_event(level: Level, message: &'static str) {
    logging::event(level, Component::Launcher, message, None);
}

/// Records `Launch refused.` with its closed cause fields.
fn launch_refused(stage: RefusalStage, decision: Option<&crate::launch_policy::Decision>) {
    logging::launch_refused(Component::Launcher, None, REFUSED, stage, decision);
}

pub(crate) fn dispatch(extensions: &Extensions) -> Option<i32> {
    let mode = parse_args(std::env::args_os().skip(1));
    if mode == Mode::Desktop {
        return None;
    }
    // The launcher's only data root: the platform's known folders.
    let root = DataRoot::KnownFolders;
    let mut log = match root
        .local_data_dir()
        .map_err(|_| io::Error::other("local data folder unavailable"))
        .and_then(|dir| open_log(&dir.join("logs"), LOG_LIMIT))
    {
        Ok(log) => log,
        Err(_) => {
            launcher_event(Level::ERROR, "Could not open the autostart engine log.");
            return Some(1);
        }
    };
    if mode == Mode::AcknowledgePolicyStop {
        let cleared = stop_record::record_path(&root).and_then(|path| stop_record::clear_at(&path));
        if cleared.is_err() {
            launcher_event(Level::ERROR, "Could not remove the policy stop record.");
            return Some(1);
        }
        launcher_event(Level::INFO, "Policy stop acknowledged.");
        return Some(0);
    }
    let Mode::ServePreset(id) = mode else {
        launcher_event(Level::WARN, "Invalid launcher arguments.");
        return Some(2);
    };
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(_) => {
            launcher_event(Level::ERROR, "Could not start the launcher runtime.");
            return Some(1);
        }
    };
    let code = runtime.block_on(run_launcher(&root, id, &log, extensions));
    let _ = log.flush();
    // A disconnected NAS can leave a blocking filesystem call outstanding.
    // Do not wait without a deadline while shutting down the launcher runtime.
    runtime.shutdown_timeout(std::time::Duration::from_secs(1));
    Some(code)
}

pub fn startup(
    extensions: &Extensions,
    diagnostic: impl FnOnce() -> Option<i32>,
) -> Result<Option<logging::LogGuard>, i32> {
    if let Some(code) = diagnostic() {
        return Err(code);
    }
    // Before the log opens: the installer runs this mode on a machine where
    // ion has no data folder yet, and it reports by exit code alone.
    #[cfg(windows)]
    if let Some(code) = crate::task::windows::installer_dispatch(std::env::args_os().skip(1)) {
        return Err(code);
    }
    let guard = logging::init(logging::LogOptions {
        dir: logging::log_dir(),
        stdout: false,
        level: tracing::Level::INFO,
    })
    .ok();
    if let Some(code) = dispatch(extensions) {
        return Err(finish_launcher(code, guard));
    }
    Ok(guard)
}

pub fn finish_launcher(code: i32, guard: Option<logging::LogGuard>) -> i32 {
    logging::launcher_exit(code);
    drop(guard);
    code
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

/// Serves one launcher run may start when recovery is on.
pub(crate) const RECOVERY_SERVES: u8 = 4;
/// Pause between a failed serve and the next one.
pub(crate) const RECOVERY_DELAY_SECS: u64 = 60;
/// A serve that ran this long was healthy: the serve count starts over.
pub(crate) const RECOVERY_RESET_SECS: u64 = 600;

/// Recovery is on unless the user turned it off, and always while the
/// scheduler's own restart is still installed (a v0.1.0 task or unit).
pub(crate) fn recovery_enabled(setting: Option<bool>, native_restarts: bool) -> bool {
    native_restarts || setting.unwrap_or(true)
}

/// One serve while the scheduler restarts for us, so the two never stack.
pub(crate) fn recovery_limit(setting: Option<bool>, native_restarts: bool) -> u8 {
    if !native_restarts && recovery_enabled(setting, false) {
        RECOVERY_SERVES
    } else {
        1
    }
}

pub(crate) fn next_completed(completed: u8, ran_for: std::time::Duration) -> u8 {
    if ran_for >= std::time::Duration::from_secs(RECOVERY_RESET_SECS) {
        1
    } else {
        completed.saturating_add(1)
    }
}

/// Codes the launcher never serves again after: a normal stop, a missing
/// preset or invalid arguments, a refused binding, unconfirmed engine
/// cleanup, a refusal before start and a stop by policy.
fn never_retried(code: i32) -> bool {
    matches!(code, 0 | 2 | 4 | 5 | 6 | 7)
}

fn retry_allowed(completed: u8, limit: u8, code: i32, stopped: bool) -> bool {
    !stopped && completed < limit && !never_retried(code)
}

/// Recovery was on and its last allowed serve failed with a code it would
/// otherwise retry: the server stays stopped.
fn gave_up(completed: u8, limit: u8, code: i32, stopped: bool) -> bool {
    limit > 1 && !stopped && completed >= limit && !never_retried(code)
}

/// The launcher's last run failed: one of its own codes 1 to 7 (SDD-01
/// FR-16). Anything else, such as 0, Task Scheduler's running, never-run and
/// terminated values or another program's status, is no launcher failure.
pub(crate) fn failed_exit_code(code: i64) -> Option<i32> {
    (1..=7).contains(&code).then_some(code as i32)
}

/// Admits the launch, checking a transient refusal again every `interval`
/// until `window` has passed. None means Stop arrived.
async fn admit_with_recheck<F, Fut>(
    stop: &mut Stop,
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
            Err(_) => return Some(Verdict::Refused(
                crate::launch_policy::Decision::refuse(
                    "Launch policy checking did not finish within the re-check window. Try again.",
                )
                .transient(),
            )),
        };
        match verdict {
            Verdict::Refused(decision)
                if decision.transient && tokio::time::Instant::now() + interval <= deadline =>
            {
                if !announced {
                    announced = true;
                    logging::launch_refused(
                        Component::Launcher,
                        None,
                        "Launch is temporarily refused.",
                        RefusalStage::Admission,
                        Some(&decision),
                    );
                }
                cancellable(stop, tokio::time::sleep(interval)).await?;
            }
            other => return Some(other),
        }
    }
}

async fn run_launcher(root: &DataRoot, id: String, log: &File, ext: &Extensions) -> i32 {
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
                launcher_event(Level::ERROR, "Could not install launcher stop handlers.");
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
    let _stop_request = windows_stop_request(crate::launcher_stop::current_event_name(), &stop_tx);
    #[cfg(not(unix))]
    let _keep_stop_channel = stop_tx;

    let limit = recovery_limit_step(root, &mut stop, RECOVERY_READ_TIMEOUT, read_recovery).await;
    let mut completed = 0;
    let code = loop {
        if *stop.borrow() {
            break 0;
        }
        // None: Stop arrived during the read.
        let Some(limit) = limit else {
            break 0;
        };
        let started = std::time::Instant::now();
        let code = serve(root, id.clone(), log, &mut stop, ext).await;
        completed = next_completed(completed, started.elapsed());
        let stopped = *stop.borrow();
        if !retry_allowed(completed, limit, code, stopped) {
            if gave_up(completed, limit, code, stopped) {
                launcher_event(
                    Level::WARN,
                    "Recovery stopped: the server failed after its last allowed restart and stays stopped.",
                );
            }
            break code;
        }
        launcher_event(
            Level::INFO,
            "Launcher will retry after the engine attempt ended.",
        );
        if cancellable(
            &mut stop,
            tokio::time::sleep(std::time::Duration::from_secs(RECOVERY_DELAY_SECS)),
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
        launcher_event(Level::INFO, "Launcher stop requested.");
    }
    code
}

/// How long the launcher waits for the recovery setting before it serves once.
const RECOVERY_READ_TIMEOUT: std::time::Duration =
    crate::launch_policy::machine_policy::READ_TIMEOUT;

/// The recovery setting, or why Settings could not be read, and whether a
/// v0.1.0 task or unit still restarts the launcher natively.
type RecoveryRead = (crate::IonResult<Option<bool>>, bool);

/// Reads Settings without the storage mutex, so a read that never returns
/// (a share that stopped answering) holds up none of the launcher's later
/// reads. The launcher only reads, and Settings files are replaced whole.
fn read_recovery(root: &DataRoot) -> RecoveryRead {
    (
        crate::commands::settings::load_settings_internal(root)
            .map(|settings| settings.autostart_recovery),
        crate::commands::settings::autostart_native_restarts(root),
    )
}

/// The serves this run may start. The launcher recovers a crashed serve
/// itself (the task, unit and plist carry no restart rule), unless the user
/// turned recovery off or a v0.1.0 task or unit still restarts it natively.
/// `read` runs in a worker for `wait` at most: a Settings file that cannot be
/// read, or not in time, means one serve. None when Stop arrived meanwhile.
async fn recovery_limit_step(
    root: &DataRoot,
    stop: &mut Stop,
    wait: std::time::Duration,
    read: impl FnOnce(&DataRoot) -> RecoveryRead + Send + 'static,
) -> Option<u8> {
    let root = root.clone();
    let read = tokio::task::spawn_blocking(move || read(&root));
    match cancellable(stop, tokio::time::timeout(wait, read)).await? {
        Ok(Ok((Ok(setting), native))) => Some(recovery_limit(setting, native)),
        Ok(Ok((Err(_), _)) | Err(_)) => Some(1),
        Err(_) => {
            launcher_event(
                Level::WARN,
                "Could not read Settings in time; this run serves once.",
            );
            Some(1)
        }
    }
}

/// A refusal of the binding check itself: the launch host differs from its
/// preset's, or lacks its confirmation (validation), or a remote launch has
/// no verifiable key (dependency). Any other error, such as a Settings file
/// that cannot be read, refused nothing.
fn binding_refused(error: &crate::IonError) -> bool {
    use crate::error::{ErrorCode, Failure};
    matches!(
        error,
        crate::IonError::Failure(Failure {
            code: ErrorCode::Validation | ErrorCode::Dependency,
            ..
        })
    )
}

/// The preset binding check, given `wait` to finish: the exit code when the
/// launcher ends here, or None to go on. 0 when Stop arrived; 4 when the
/// check refused the binding; 1, a failure, when it could not finish in
/// time (a Settings read that stalls) or could not read what it checks (a
/// Settings read that fails), as no binding was refused.
async fn binding_step(
    stop: &mut Stop,
    wait: std::time::Duration,
    check: impl FnOnce() -> crate::IonResult<()> + Send + 'static,
) -> Option<i32> {
    let check = tokio::task::spawn_blocking(check);
    match cancellable(stop, tokio::time::timeout(wait, check)).await {
        None => Some(0),
        Some(Ok(Ok(Ok(())))) => None,
        Some(Ok(Ok(Err(error)))) if binding_refused(&error) => {
            launcher_event(Level::WARN, "Launch refused by the preset binding check.");
            Some(4)
        }
        Some(Ok(Ok(Err(_)))) => {
            launcher_event(
                Level::ERROR,
                "Could not finish the preset binding check: it could not read what it checks.",
            );
            Some(1)
        }
        Some(Ok(Err(_)) | Err(_)) => {
            launcher_event(
                Level::ERROR,
                "Could not finish the preset binding check in time.",
            );
            Some(1)
        }
    }
}

/// The Windows stop request: a watch on this user's session stop event, or
/// None, logged, when it cannot be installed. The caller keeps `stop` alive.
#[cfg(windows)]
fn windows_stop_request(
    name: crate::IonResult<String>,
    stop: &tokio::sync::watch::Sender<bool>,
) -> Option<crate::launcher_stop::StopWatch> {
    let watch = name
        .and_then(|name| crate::launcher_stop::StopEvent::create(&name))
        .and_then(|event| event.watch(stop.clone()));
    match watch {
        Ok(watch) => Some(watch),
        Err(_) => {
            launcher_event(Level::WARN, "Graceful launcher stop is unavailable.");
            None
        }
    }
}

async fn serve(root: &DataRoot, id: String, log: &File, stop: &mut Stop, ext: &Extensions) -> i32 {
    use crate::commands::presets;
    use crate::engine::launch::{assemble, ResolveMode, ResolveOptions};
    use crate::engine::{ActiveEngine, InferenceEngine};
    use crate::launch_policy::machine_policy;
    use crate::launch_policy::pipeline::{Request, Verdict};
    use crate::launch_policy::stop_record::{
        launch_fingerprint, read_at, record_path, write_at, RECORD_VERSION,
    };
    use crate::launch_policy::watch::start_watches;
    use crate::launch_policy::Purpose;
    use std::process::Stdio;
    use std::sync::Arc;
    use std::time::Duration;

    launcher_event(Level::INFO, STARTED);
    // This computer's launch policy applies to every start, so it is checked
    // before the preset is read. A provider that failed registration is
    // reported first, as admission reports it: the policy would call a
    // required one missing from the build.
    if !ext.problems.is_empty() {
        launcher_event(Level::WARN, "Launch policy provider registration failed.");
        launch_refused(RefusalStage::Registration, None);
        return EXIT_REFUSED;
    }
    if let Some(code) = machine_policy_step(ext, stop, machine_policy::READ_TIMEOUT).await {
        return code;
    }
    let preset_root = root.clone();
    let preset = match cancellable(stop, async {
        tokio::time::timeout(
            Duration::from_secs(FILE_WAIT_SECS),
            tokio::task::spawn_blocking(move || {
                presets::list_presets_readonly(&preset_root)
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
            launcher_event(Level::ERROR, "Preset was missing or could not be read.");
            return 2;
        }
    };
    let config = preset.server_config();
    let confirmed =
        crate::option_guard::confirmed_on(preset.options_confirmed.as_ref(), &config.host);
    let guard_config = config.clone();
    let guard_root = root.clone();
    if let Some(code) = binding_step(stop, Duration::from_secs(10), move || {
        crate::net::validate_preset_binding(&guard_root, &preset, &guard_config)
    })
    .await
    {
        return code;
    }
    launcher_event(Level::INFO, "Waiting for the engine and model files.");
    let wait = Duration::from_secs(FILE_WAIT_SECS);
    match wait_for_files(stop, root, &config, wait).await {
        Some(true) => {}
        None => return 0,
        Some(false) => {
            launcher_event(Level::ERROR, "Engine or model files were unavailable.");
            return 3;
        }
    }
    use crate::commands::server::PortState;
    let occupied = cancellable(
        stop,
        crate::commands::server::port_state(&config.host, config.port),
    )
    .await;
    match occupied {
        None => return 0,
        Some(PortState::InUse) => {
            launcher_event(
                Level::WARN,
                "Launch refused because the preset endpoint is already in use.",
            );
            return 1;
        }
        Some(PortState::Reserved) => {
            launcher_event(
                Level::WARN,
                "Launch refused because Windows reserves the preset port (an excluded port range).",
            );
            return 1;
        }
        Some(PortState::Free) => {}
    }
    let build_config = config.clone();
    let want_grammar = ext.wants_grammar();
    let build_root = root.clone();
    let resolved = cancellable(stop, async {
        tokio::time::timeout(
            Duration::from_secs(30),
            tokio::task::spawn_blocking(move || {
                ActiveEngine::resolve_launch(
                    &build_config,
                    ResolveOptions {
                        mode: ResolveMode::Start,
                        want_grammar,
                        root: build_root,
                        // The launcher bounds its steps with timeouts of its own.
                        deadline: None,
                    },
                )
            }),
        )
        .await
    })
    .await;
    let resolved = match resolved {
        Some(Ok(Ok(Ok(resolved)))) => Arc::new(resolved),
        None => return 0,
        _ => {
            launcher_event(Level::ERROR, PREPARE_FAILURE);
            return 1;
        }
    };
    // A launch that was stopped by policy stays refused until the stop is
    // acknowledged. It is compared as configured, without proposals.
    let fp = launch_fingerprint(
        &assemble(&resolved).record,
        &config.extensions,
        &resolved.settings_extensions,
    );
    let record = record_path(root)
        .map_err(|e| e.to_string())
        .and_then(|p| read_at(&p));
    if let Some(code) = latch_step(record, &fp) {
        return code;
    }
    let crash = crate::launch_policy::crash::Session::begin();
    let latest = std::sync::Mutex::new(Arc::clone(&resolved));
    let request = Request {
        config,
        purpose: Purpose::Start,
        replacing: None,
        confirmed,
    };
    let mut first = true;
    // The check that refused the latest attempt, for the refusal record.
    let refused_at = std::sync::Mutex::new(RefusalStage::Admission);
    let mut admitted = match admit_with_recheck(stop, ext.recheck_window(), RECHECK_INTERVAL, |boot_deadline| {
        let refresh = !std::mem::replace(&mut first, false);
        let request = request.clone();
        let root = root.clone();
        let (latest, crash, refused_at) = (&latest, &crash, &refused_at);
        // A window that closes mid-attempt is an admission timeout, not the
        // previous attempt's stage.
        *refused_at.lock().unwrap_or_else(|e| e.into_inner()) = RefusalStage::Admission;
        async move {
            // Failed help probes expire in the engine's cache. Resolving again
            // also observes a changed engine path/settings during this window.
            let resolved = if refresh {
                let config = request.config.clone();
                let resolve_root = root.clone();
                match tokio::time::timeout(Duration::from_secs(30), tokio::task::spawn_blocking(move || {
                    ActiveEngine::resolve_launch(&config, ResolveOptions { mode: ResolveMode::Start, want_grammar, root: resolve_root, deadline: None })
                })).await {
                    Ok(Ok(Ok(resolved))) => Arc::new(resolved),
                    _ => return Verdict::PrepareTimedOut,
                }
            } else {
                Arc::clone(&latest.lock().unwrap_or_else(|e| e.into_inner()))
            };
            let fingerprint = launch_fingerprint(&assemble(&resolved).record, &request.config.extensions, &resolved.settings_extensions);
            let set_stage = |stage| *refused_at.lock().unwrap_or_else(|e| e.into_inner()) = stage;
            let path = match record_path(&root) {
                Ok(path) => path,
                Err(_) => {
                    set_stage(RefusalStage::PolicyStop);
                    return Verdict::Refused(crate::launch_policy::Decision::refuse("Cannot read the policy stop record; acknowledge the stop in ion's Settings."));
                }
            };
            // A newly resolved engine/settings snapshot must pass the latch too.
            if let Some(refusal) = stop_refusal(read_at(&path), &fingerprint) {
                set_stage(RefusalStage::PolicyStop);
                return Verdict::Refused(refusal);
            }
            crash.arm(path, fingerprint);
            *latest.lock().unwrap_or_else(|e| e.into_inner()) = Arc::clone(&resolved);
            let (verdict, stage) = admit_for_boot_staged(ext, resolved, request, boot_deadline).await;
            set_stage(stage);
            verdict
        }
    })
    .await
    {
        Some(Verdict::Admitted(admitted)) => admitted,
        None => return 0,
        Some(Verdict::Refused(decision)) => {
            let stage = *refused_at.lock().unwrap_or_else(|e| e.into_inner());
            // ion's log holds no path, so the check in ion names the file.
            if crate::engine::picture_file::refused(&decision) {
                launcher_event(Level::WARN, PICTURE_FILE_REFUSED);
            }
            launch_refused(stage, Some(&decision));
            return EXIT_REFUSED;
        }
        Some(Verdict::Failed(_)) => {
            launch_refused(RefusalStage::KeyCheck, None);
            return 4;
        }
        Some(Verdict::Unconfirmed(_)) => {
            launcher_event(Level::WARN, OPTIONS_REFUSED);
            launch_refused(RefusalStage::Options, None);
            return 4;
        }
        // A file on a drive that is not there yet: a failure, which recovery
        // tries again, and no refusal.
        Some(Verdict::Unreadable(_)) => {
            launcher_event(Level::ERROR, OPTIONS_UNREADABLE);
            return 1;
        }
        Some(Verdict::PrepareTimedOut) => {
            launcher_event(Level::ERROR, PREPARE_FAILURE);
            return 1;
        }
    };
    let resolved = latest.into_inner().unwrap_or_else(|e| e.into_inner());
    let fp = launch_fingerprint(
        &assemble(&resolved).record,
        &request.config.extensions,
        &resolved.settings_extensions,
    );
    for note in crate::engine::mlx_options::download_notes(&resolved.notes) {
        launcher_event(Level::WARN, note);
    }
    logging::launch_arguments(Component::Launcher, None, &admitted.launch().record.args);
    if let Some(warning) = resolved.pages_warning {
        launcher_event(Level::WARN, warning);
    }
    let (stdout, stderr) = match (log.try_clone(), log.try_clone()) {
        (Ok(stdout), Ok(stderr)) => (stdout, stderr),
        _ => {
            launcher_event(Level::ERROR, "Could not attach the autostart engine log.");
            return 1;
        }
    };
    admitted.set_stdio(
        Some(Stdio::null()),
        Stdio::from(stdout),
        Stdio::from(stderr),
    );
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
            launch_refused(RefusalStage::Start, Some(&decision));
            return EXIT_REFUSED;
        }
        Err(StartError::Process(_)) => {
            launcher_event(Level::ERROR, "Engine spawn or containment failed.");
            return 1;
        }
    };
    // Each watch runs from here until the engine has ended.
    let id = next_server_id();
    let mut watches = start_watches(ext, id, child.id(), launch, decision);
    logging::event(
        Level::INFO,
        Component::Launcher,
        "Engine started.",
        Some(id),
    );
    let (code, reason) = wait_for_engine(&mut child, stop, id, watches.as_mut()).await;
    child.finish().await;
    if let Some(reason) = reason {
        let stopped = PolicyStop {
            version: RECORD_VERSION,
            fingerprint: fp,
            stopped_at: chrono::Utc::now().to_rfc3339(),
            reason,
        };
        if record_path(root)
            .and_then(|path| write_at(&path, &stopped))
            .is_err()
        {
            launcher_event(Level::ERROR, "Could not record the policy stop.");
        }
    }
    launcher_event(Level::INFO, "Engine supervision ended.");
    code
}

/// Admits a boot launch and prepares it with the lifecycle providers,
/// also naming the check that refused. A lifecycle
/// provider that refuses while the launch is prepared refuses at `Start`,
/// as the same refusal does in the desktop's `lifecycle::start`.
async fn admit_for_boot_staged(
    ext: &Extensions,
    resolved: std::sync::Arc<crate::engine::launch::Resolved>,
    request: crate::launch_policy::pipeline::Request,
    boot_deadline: tokio::time::Instant,
) -> (crate::launch_policy::pipeline::Verdict, RefusalStage) {
    use crate::launch_policy::{
        lifecycle,
        pipeline::{admit_staged, Verdict},
        PROVIDER_TIMEOUT,
    };
    let deadline = boot_deadline.min(tokio::time::Instant::now() + PROVIDER_TIMEOUT);
    match admit_staged(ext, resolved, request, deadline).await {
        (Verdict::Admitted(admitted), stage) => {
            match lifecycle::prepare(ext, admitted, deadline).await {
                Ok(prepared) => (Verdict::Admitted(prepared), stage),
                Err(reason) => (Verdict::Refused(reason), RefusalStage::Start),
            }
        }
        other => other,
    }
}

/// This computer's launch policy, checked with up to `timeout` to read it:
/// the exit code when the launcher ends here (0 when Stop arrived), with
/// the refusal logged, or None to go on.
async fn machine_policy_step(
    ext: &Extensions,
    stop: &mut Stop,
    timeout: std::time::Duration,
) -> Option<i32> {
    use crate::launch_policy::machine_policy;
    match cancellable(stop, machine_policy::decide_in_time(ext, timeout)).await {
        None => Some(0),
        Some(Ok(None)) => None,
        Some(Ok(Some(decision))) => {
            launch_refused(RefusalStage::MachinePolicy, Some(&decision));
            Some(EXIT_REFUSED)
        }
        Some(Err(_)) => {
            launcher_event(
                Level::ERROR,
                "Could not read this computer's launch policy in time.",
            );
            launch_refused(RefusalStage::MachinePolicy, None);
            Some(EXIT_REFUSED)
        }
    }
}

/// The policy-stop record's latch for the launch with `fingerprint`, given
/// the record as `read_at` returned it: `EXIT_REFUSED`, with the reason
/// logged, when the record stopped this launch or cannot be read; None to go
/// on.
fn latch_step(record: Result<Option<PolicyStop>, String>, fingerprint: &str) -> Option<i32> {
    stop_refusal(record, fingerprint)?;
    launcher_event(Level::WARN, "Launch refused by the policy stop record.");
    launch_refused(RefusalStage::PolicyStop, None);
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
            "This launch was stopped by policy at {}: {} Acknowledge the stop in ion's Settings, run ion-llm --acknowledge-policy-stop, or change the preset.",
            stopped.stopped_at, stopped.reason.headline
        ))),
        Latch::Unreadable => Some(crate::launch_policy::Decision::refuse(
            "Cannot read the policy stop record; no engine started. Acknowledge the stop in ion's Settings or run ion-llm --acknowledge-policy-stop."
        )),
    }
}

/// ion's id for the next engine this launcher starts. On macOS one launcher
/// makes up to four attempts, and every start gets a new id.
fn next_server_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Waits up to `wait` for the engine, the model and the picture file, which a
/// drive may bring only after sign-in. None: Stop arrived. False: no engine or
/// model. A picture file alone that never came is not waited for longer: the
/// check before the start refuses it.
async fn wait_for_files(
    stop: &mut Stop,
    root: &DataRoot,
    config: &crate::commands::server::ServerConfig,
    wait: std::time::Duration,
) -> Option<bool> {
    use std::time::Duration;
    let deadline = tokio::time::Instant::now() + wait;
    let picture = config
        .advanced
        .as_deref()
        .and_then(|options| options.mmproj.clone());
    let mut without_picture = false;
    loop {
        let model = config.model_path.clone();
        let picture = picture.clone();
        let files_root = root.clone();
        let available = cancellable(stop, async {
            tokio::time::timeout_at(
                deadline,
                tokio::task::spawn_blocking(move || {
                    files_available(&files_root, &model)
                        .map(|()| picture.is_none_or(|picture| Path::new(&picture).is_file()))
                }),
            )
            .await
        })
        .await?;
        if let Ok(Ok(found)) = available {
            if found == Some(true) {
                return Some(true);
            }
            without_picture = found.is_some();
        }
        let now = tokio::time::Instant::now();
        if now >= deadline {
            return Some(without_picture);
        }
        let next = std::cmp::min(deadline, now + Duration::from_millis(500));
        cancellable(stop, tokio::time::sleep_until(next)).await?;
    }
}

fn files_available(root: &DataRoot, model: &str) -> Option<()> {
    // An update of the model that was cut off is put right first.
    crate::commands::models::settle_model(root, Path::new(model)).ok()?;
    #[cfg(target_os = "macos")]
    {
        // MLX stores a model as a directory. Its configured environment can be
        // on a volume that appears after login, just like a GGUF mount.
        let environment = crate::engine::mlx::try_venv_dir(root).ok()??;
        (environment.join("bin/python").is_file() && Path::new(model).is_dir()).then_some(())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let settings = crate::commands::settings::get_settings_sync(root).ok()?;
        let binary = crate::engine::llamacpp::find_llama_server(
            root,
            settings.llama_server_path.as_deref(),
        )?;
        (binary.is_file() && Path::new(model).is_file()).then_some(())
    }
}

/// Supervises the engine until it exits, Stop arrives or a watch stops it.
/// Returns the launcher's exit code, with the reason when policy stopped
/// the engine. A stop a watch asked for wins over the engine's own exit,
/// also when the exit comes first; ion's own stop for a failed watch does
/// not, when the engine had already exited.
async fn wait_for_engine(
    child: &mut tokio::process::Child,
    stop: &mut Stop,
    id: u64,
    mut watches: Option<&mut WatchSet>,
) -> (i32, Option<StopReason>) {
    enum Ended {
        Stopped,
        Exited(io::Result<std::process::ExitStatus>),
        Policy(WatchStop),
    }
    let warning = |_| {
        logging::event(
            Level::WARN,
            Component::Launcher,
            "Launch policy watch reported a diagnostic.",
            Some(id),
        )
    };
    let policy_stop = || {
        logging::event(
            Level::WARN,
            Component::Launcher,
            "Engine stopped by launch policy.",
            Some(id),
        )
    };
    let end = watches.as_ref().map(|watches| watches.end_signal());
    let ended = {
        // Never ready without watches, nor once every watch has ended quietly.
        let policy_stop = async {
            match watches.as_deref_mut() {
                Some(watches) => match watches.next_stop_with_warnings(warning).await {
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
    // A watch that saw the engine end before ion did is not a policy stop.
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
            logging::engine_exit(Component::Launcher, Some(id), status.code(), signal);
            // A stop a watch had already asked for still stops this launch.
            if let Some(reason) = watches
                .as_deref_mut()
                .and_then(|watch| watch.try_requested_stop(warning))
            {
                policy_stop();
                return (EXIT_POLICY_STOP, Some(reason));
            }
            return (engine_exit_code(status.code()), None);
        }
        Ended::Exited(Err(_)) => {
            launcher_event(Level::ERROR, "Could not read the engine exit status.");
            let reason = watches.and_then(|watch| watch.try_requested_stop(warning));
            if reason.is_some() {
                policy_stop();
            }
            (
                if reason.is_some() {
                    EXIT_POLICY_STOP
                } else {
                    1
                },
                reason,
            )
        }
        Ended::Stopped => (0, None),
        Ended::Policy(stop) => {
            policy_stop();
            (EXIT_POLICY_STOP, Some(stop.reason))
        }
    };
    // kill_engine includes reaping. The retained child, not a port or an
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
            launcher_event(Level::ERROR, "Engine cleanup could not be confirmed.");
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
    use crate::launch_policy::{
        Decision, LaunchView, Provider, RuntimeWatch, WatchContext, WatchEnd,
    };
    use crate::logging::tests::{test_events, test_logs};
    use std::sync::Arc;
    use std::time::Duration;

    fn messages(dir: &Path) -> Vec<String> {
        test_events(dir)
            .into_iter()
            .map(|event| event["message"].as_str().unwrap().to_owned())
            .collect()
    }

    #[test]
    fn the_start_line_names_the_version() {
        let version = crate::PKG_VERSION;
        assert_eq!(STARTED, format!("Launcher started (ion {version})."));
    }

    /// Each `Launch refused.` record's closed cause fields, in order.
    fn refusals(dir: &Path) -> Vec<serde_json::Value> {
        test_events(dir)
            .into_iter()
            .filter(|event| event["message"] == REFUSED)
            .map(|event| event["fields"].clone())
            .collect()
    }

    /// tokio's `wait` on Windows panics when it is called again after an error.
    #[cfg(windows)]
    #[tokio::test]
    async fn cleanup_after_a_failed_wait_gives_its_normal_codes() {
        use crate::process::failed_wait::{isolated, Unreadable};
        if !isolated("launcher::tests::cleanup_after_a_failed_wait_gives_its_normal_codes") {
            return;
        }
        let engine = || {
            let mut command =
                tokio::process::Command::new(crate::process::system32("ping.exe").unwrap());
            command.args(["-n", "30", "127.0.0.1"]);
            command.stdout(std::process::Stdio::null());
            crate::process::hide_console(command.as_std_mut());
            command.kill_on_drop(true).spawn().unwrap()
        };
        // The wait fails for good: the end stays unconfirmed.
        let (_running, mut stop) = tokio::sync::watch::channel(false);
        let mut child = engine();
        let _unreadable = Unreadable::end(&mut child).await;
        let (code, reason) = wait_for_engine(&mut child, &mut stop, 1, None).await;
        assert_eq!((code, reason.is_none()), (5, true));
        // It failed once, and then Stop arrives: the cleanup reads the end.
        let (_stopped, mut stop) = tokio::sync::watch::channel(true);
        let mut child = engine();
        let unreadable = Unreadable::end(&mut child).await;
        child.wait().await.unwrap_err();
        unreadable.restore(&child);
        let (code, reason) = wait_for_engine(&mut child, &mut stop, 2, None).await;
        assert_eq!((code, reason.is_none()), (0, true));
        assert!(child.try_wait().unwrap().is_some());
    }

    #[test]
    fn an_interrupted_update_is_put_right_before_the_model_is_looked_for() {
        let dir = TempDir::new("launcher-update");
        let root = crate::paths::root_tests::fixed(dir.path());
        let first = crate::commands::models::interrupted_update(&dir.path().join("model"));
        files_available(&root, first.to_str().unwrap());
        assert!(first.is_file());
    }

    /// An engine and a model, and Settings that name the engine.
    #[cfg(not(target_os = "macos"))]
    fn files_to_wait_for(
        dir: &TempDir,
        picture: Option<&Path>,
    ) -> (DataRoot, crate::commands::server::ServerConfig) {
        let root = crate::paths::root_tests::fixed(dir.path());
        let engine = dir.path().join("llama-server.exe");
        let model = dir.path().join("model.gguf");
        for file in [&engine, &model] {
            fs::write(file, b"fixture").unwrap();
        }
        #[cfg(unix)]
        fs::set_permissions(&engine, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let config_dir = root.config_dir().unwrap();
        fs::create_dir_all(&config_dir).unwrap();
        let settings = serde_json::json!({ "llama_server_path": engine });
        fs::write(config_dir.join("settings.json"), settings.to_string()).unwrap();
        let config = serde_json::from_value(serde_json::json!({
            "model_path": model, "host": "127.0.0.1", "port": 1,
            "advanced": { "mmproj": picture },
        }))
        .unwrap();
        (root, config)
    }

    #[cfg(not(target_os = "macos"))] // MLX has no picture file
    #[tokio::test]
    async fn the_picture_file_is_waited_for_with_the_model_and_alone_stops_no_launch() {
        let dir = TempDir::new("launcher-picture-wait");
        let picture = dir.path().join("mmproj.gguf");
        let (_tx, mut stop) = tokio::sync::watch::channel(false);
        let short = Duration::from_millis(700);
        let long = Duration::from_secs(60);
        let (root, plain) = files_to_wait_for(&dir, None);
        assert_eq!(
            wait_for_files(&mut stop, &root, &plain, long).await,
            Some(true)
        );
        // It comes while the launcher waits.
        let (root, config) = files_to_wait_for(&dir, Some(&picture));
        let late = picture.clone();
        let writer = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(300)).await;
            fs::write(late, b"fixture").unwrap();
        });
        let found = wait_for_files(&mut stop, &root, &config, long).await;
        assert_eq!((found, picture.is_file()), (Some(true), true));
        writer.await.unwrap();
        // It never comes: the check before the start says so.
        fs::remove_file(&picture).unwrap();
        let begun = std::time::Instant::now();
        let found = wait_for_files(&mut stop, &root, &config, short).await;
        assert_eq!(found, Some(true));
        assert!(begun.elapsed() >= short);
        fs::remove_file(&config.model_path).unwrap();
        assert_eq!(
            wait_for_files(&mut stop, &root, &config, short).await,
            Some(false)
        );
        let (_stopped, mut stop) = tokio::sync::watch::channel(true);
        assert_eq!(wait_for_files(&mut stop, &root, &config, long).await, None);
    }

    /// At sign-in too the file is refused before the start. ion's log says what
    /// is wrong and never the path.
    #[cfg(not(target_os = "macos"))]
    #[tokio::test]
    async fn an_unusable_picture_file_is_refused_at_sign_in_without_its_path_in_the_log() {
        let dir = TempDir::new("launcher-picture-refused");
        let picture = dir.path().join("mmproj.gguf");
        fs::write(&picture, b"not a projector").unwrap();
        let (root, mut config) = files_to_wait_for(&dir, Some(&picture));
        config.port = std::net::TcpListener::bind("127.0.0.1:0")
            .and_then(|taken| taken.local_addr())
            .unwrap()
            .port();
        let engine = dir.path().join("llama-server.exe");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&engine, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let help = include_str!("engine/fixtures/llama-server-help-master.txt");
        crate::engine::llamacpp::as_probed(&engine, help);
        let store = serde_json::json!({
            "default_id": null,
            "presets": [{
                "id": "fixture", "name": "Fixture", "model_path": config.model_path,
                "host": "127.0.0.1", "port": config.port, "created_at": 0,
                "advanced": { "mmproj": picture },
            }],
        });
        let presets = root.config_dir().unwrap().join("presets.json");
        fs::write(presets, store.to_string()).unwrap();
        let _logs = test_logs(dir.path());
        let engine_log = dir.path().join("autostart.log");
        let log = File::create(&engine_log).unwrap();
        let (_tx, mut stop) = tokio::sync::watch::channel(false);
        let ext = Extensions::none().without_machine_policy();
        let code = serve(&root, "fixture".into(), &log, &mut stop, &ext).await;
        assert_eq!(
            messages(dir.path()),
            [
                STARTED,
                "Waiting for the engine and model files.",
                PICTURE_FILE_REFUSED,
                "Launch refused.",
            ]
        );
        assert_eq!(code, EXIT_REFUSED);
        assert_eq!(fs::read_to_string(&engine_log).unwrap(), "");
        assert!(!format!("{:?}", test_events(dir.path())).contains("mmproj"));
    }

    /// Nobody can be asked at sign-in: a preset whose options nobody confirmed
    /// is refused, and ion's log names no value. A file ion cannot read is a
    /// failure, which recovery tries again.
    #[cfg(not(target_os = "macos"))]
    #[tokio::test]
    async fn unconfirmed_options_are_refused_at_sign_in_without_their_values_in_the_log() {
        let dir = TempDir::new("launcher-options-refused");
        let (root, config) = files_to_wait_for(&dir, None);
        let engine = dir.path().join("llama-server.exe");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&engine, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let help = include_str!("engine/fixtures/llama-server-help-b12110.txt");
        crate::engine::llamacpp::as_probed(&engine, help);
        let _logs = test_logs(dir.path());
        let engine_log = dir.path().join("autostart.log");
        let log = File::create(&engine_log).unwrap();
        let missing = dir.path().join("absent").join("mcp-canary.json");
        let missing = format!("--mcp-servers-config '{}'", missing.display());
        for (extra, line, code) in [
            (
                r#"--mcp-servers-json '{"key":"canary"}'"#,
                OPTIONS_REFUSED,
                4,
            ),
            (missing.as_str(), OPTIONS_UNREADABLE, 1),
        ] {
            let port = std::net::TcpListener::bind("127.0.0.1:0")
                .and_then(|taken| taken.local_addr())
                .unwrap()
                .port();
            let store = serde_json::json!({
                "default_id": null,
                "presets": [{
                    "id": "fixture", "name": "Fixture", "model_path": config.model_path,
                    "host": "127.0.0.1", "port": port, "created_at": 0, "extra_args": extra,
                }],
            });
            let presets = root.config_dir().unwrap().join("presets.json");
            fs::write(presets, store.to_string()).unwrap();
            let (_tx, mut stop) = tokio::sync::watch::channel(false);
            let ext = Extensions::none().without_machine_policy();
            assert_eq!(
                serve(&root, "fixture".into(), &log, &mut stop, &ext).await,
                code
            );
            let said = messages(dir.path());
            assert!(said.iter().any(|message| message == line), "{said:?}");
        }
        assert_eq!(fs::read_to_string(&engine_log).unwrap(), "");
        let events = test_events(dir.path());
        let stage = |event: &serde_json::Value| event["fields"]["stage"] == "options";
        assert_eq!(
            events.iter().filter(|event| stage(event)).count(),
            1,
            "{events:?}"
        );
        assert!(!format!("{events:?}").contains("canary"), "{events:?}");
    }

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

    #[cfg(unix)]
    #[test]
    fn autostart_logs_are_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        let dir = TempDir::new("launcher-log-modes");
        let log = dir.path().join("autostart.log");
        // A new log is created owner-only.
        drop(open_log(dir.path(), LOG_LIMIT).unwrap());
        assert_eq!(mode(&log), 0o600);
        // An existing readable log is tightened when it is opened.
        fs::set_permissions(&log, fs::Permissions::from_mode(0o644)).unwrap();
        drop(open_log(dir.path(), LOG_LIMIT).unwrap());
        assert_eq!(mode(&log), 0o600);
        // A readable log over the limit is rotated owner-only.
        fs::write(&log, b"12345").unwrap();
        fs::set_permissions(&log, fs::Permissions::from_mode(0o644)).unwrap();
        drop(open_log(dir.path(), 4).unwrap());
        assert_eq!(
            fs::read(dir.path().join("autostart.1.log")).unwrap(),
            b"12345"
        );
        assert_eq!(mode(&dir.path().join("autostart.1.log")), 0o600);
        assert_eq!(mode(&log), 0o600);
        // An existing readable previous log, from an older version, is tightened
        // without a rotation.
        let previous = dir.path().join("autostart.1.log");
        fs::set_permissions(&previous, fs::Permissions::from_mode(0o644)).unwrap();
        drop(open_log(dir.path(), LOG_LIMIT).unwrap());
        assert_eq!(mode(&previous), 0o600);
        // A link in its place is not followed.
        let other = TempDir::new("launcher-log-modes-link");
        let target = other.path().join("elsewhere.log");
        fs::write(&target, b"other").unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o644)).unwrap();
        fs::remove_file(&previous).unwrap();
        std::os::unix::fs::symlink(&target, &previous).unwrap();
        drop(open_log(dir.path(), LOG_LIMIT).unwrap());
        assert_eq!(mode(&target), 0o644);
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
            assert!(retry_allowed(1, RECOVERY_SERVES, code, false));
            assert!(retry_allowed(3, RECOVERY_SERVES, code, false));
            assert!(!retry_allowed(
                RECOVERY_SERVES,
                RECOVERY_SERVES,
                code,
                false
            ));
            assert!(!retry_allowed(1, RECOVERY_SERVES, code, true));
            assert!(!retry_allowed(1, 1, code, false));
        }
        for code in [0, 2, 4, 5] {
            assert!(!retry_allowed(1, RECOVERY_SERVES, code, false));
        }
    }

    #[test]
    fn recovery_limit_follows_the_setting_and_never_stacks_on_a_native_restart() {
        assert_eq!(recovery_limit(Some(false), false), 1);
        assert_eq!(recovery_limit(Some(true), false), RECOVERY_SERVES);
        assert_eq!(recovery_limit(None, false), RECOVERY_SERVES); // v0.1.0 macOS keeps its 4 serves
        assert_eq!(recovery_limit(None, true), 1); // v0.1.0 Windows/Linux: scheduler restarts
        assert_eq!(recovery_limit(Some(true), true), 1);
        assert!(
            recovery_enabled(None, true)
                && recovery_enabled(None, false)
                && !recovery_enabled(Some(false), false)
        );
    }

    #[test]
    fn next_completed_resets_only_after_a_long_healthy_run() {
        use std::time::Duration;
        assert_eq!(next_completed(1, Duration::from_secs(5)), 2);
        assert_eq!(next_completed(3, Duration::from_secs(599)), 4);
        assert_eq!(next_completed(3, Duration::from_secs(600)), 1);
    }

    #[test]
    fn recovery_never_repeats_refusals_or_policy_stops() {
        for code in [0, 2, 4, 5, 6, 7] {
            assert!(
                !retry_allowed(1, RECOVERY_SERVES, code, false),
                "code {code}"
            );
        }
        assert!(retry_allowed(1, RECOVERY_SERVES, 1, false));
        assert!(retry_allowed(3, RECOVERY_SERVES, 3, false));
        assert!(!retry_allowed(RECOVERY_SERVES, RECOVERY_SERVES, 1, false));
    }

    #[test]
    fn recovery_gives_up_only_when_the_last_allowed_serve_fails() {
        // The last allowed serve failed with a code recovery would retry.
        assert!(gave_up(RECOVERY_SERVES, RECOVERY_SERVES, 1, false));
        assert!(gave_up(RECOVERY_SERVES, RECOVERY_SERVES, 3, false));
        // Recovery off (one serve) never "gives up": it never tried.
        assert!(!gave_up(1, 1, 1, false));
        // Serves left, a stop, or a code that is never retried.
        assert!(!gave_up(2, RECOVERY_SERVES, 1, false));
        assert!(!gave_up(RECOVERY_SERVES, RECOVERY_SERVES, 1, true));
        for code in [0, 2, 4, 5, 6, 7] {
            assert!(
                !gave_up(RECOVERY_SERVES, RECOVERY_SERVES, code, false),
                "code {code}"
            );
        }
    }

    #[test]
    fn only_the_launchers_own_failure_codes_count_as_a_failed_run() {
        for code in 1..=7 {
            assert_eq!(failed_exit_code(code), Some(code as i32));
        }
        // A normal stop; Task Scheduler's running (0x41301), never-run
        // (0x41303) and terminated (0x41306) values; an HRESULT; a crash.
        for code in [
            0,
            0x41301,
            0x41303,
            0x41306,
            -2147160572,
            0xC0000005_u32 as i32 as i64,
            8,
            255,
        ] {
            assert_eq!(failed_exit_code(code), None, "code {code}");
        }
    }

    #[test]
    fn engine_exits_map_to_one_and_policy_codes_are_never_retried() {
        for code in [
            Some(1),
            Some(2),
            Some(4),
            Some(5),
            Some(6),
            Some(7),
            Some(23),
            Some(-1073741819),
            None,
        ] {
            assert_eq!(engine_exit_code(code), 1, "{code:?}");
        }
        assert_eq!(engine_exit_code(Some(0)), 0);
        for code in [1, 3, 9, -1] {
            assert!(retry_allowed(1, 4, code, false));
        }
        for code in [0, 2, 4, 5, 6, 7] {
            assert!(!retry_allowed(1, 4, code, false), "{code}");
        }
    }

    #[tokio::test]
    async fn transient_refusals_are_rechecked_until_the_window_closes() {
        use crate::launch_policy::pipeline::Verdict;
        use crate::launch_policy::Decision;
        use std::time::Duration;
        let dir = TempDir::new("recheck");
        let _logs = test_logs(dir.path());
        let (_tx, mut stop) = tokio::sync::watch::channel(false);
        let mut attempts = 0;
        let verdict = admit_with_recheck(
            &mut stop,
            Duration::from_millis(300),
            Duration::from_millis(50),
            |_| {
                attempts += 1;
                async { Verdict::Refused(Decision::refuse("Not now.").transient()) }
            },
        )
        .await;
        assert!(
            matches!(verdict, Some(Verdict::Refused(d)) if d.transient)
                && (2..=7).contains(&attempts),
            "{attempts}"
        ); // 7 on an idle machine; at least one re-check
        assert_eq!(messages(dir.path()), ["Launch is temporarily refused."]);
        assert_eq!(
            test_events(dir.path())[0]["fields"],
            serde_json::json!({"stage": "admission", "extension": false, "transient": true, "sources": []})
        );
        assert!(!format!("{:?}", test_events(dir.path())).contains("Not now."));
        let mut hard = 0;
        let verdict = admit_with_recheck(
            &mut stop,
            Duration::from_secs(5),
            Duration::from_millis(50),
            |_| {
                hard += 1;
                async { Verdict::Refused(Decision::refuse("No.")) }
            },
        )
        .await;
        assert!(matches!(verdict, Some(Verdict::Refused(_))) && hard == 1);
    }

    #[tokio::test]
    async fn a_pending_admission_cannot_overrun_the_recheck_window() {
        use crate::launch_policy::pipeline::Verdict;
        let (_tx, mut stop) = tokio::sync::watch::channel(false);
        let outcome = tokio::time::timeout(
            Duration::from_secs(1),
            admit_with_recheck(
                &mut stop,
                Duration::from_millis(30),
                Duration::from_millis(5),
                |_| std::future::pending::<Verdict>(),
            ),
        )
        .await
        .expect("the admission overran its re-check window");
        assert!(
            matches!(outcome, Some(Verdict::Refused(d)) if d.transient && d.validate().is_ok())
        );
    }

    #[tokio::test]
    async fn transient_preparation_repeats_full_admission_under_one_boot_deadline() {
        use crate::launch_policy::pipeline::{Request, Verdict};
        use crate::launch_policy::{
            Admission, EngineProcess, LaunchEnd, LaunchLifecycle, PreparedStart, Purpose,
        };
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
        let (_tx, mut stop) = tokio::sync::watch::channel(false);
        let stages = Mutex::new(Vec::new());
        let result = admit_with_recheck(
            &mut stop,
            Duration::from_secs(2),
            Duration::from_millis(5),
            |deadline| {
                let request = Request {
                    config: LaunchView::for_test().config,
                    purpose: Purpose::Start,
                    replacing: None,
                    confirmed: Default::default(),
                };
                let (ext, stages) = (&ext, &stages);
                async move {
                    let (verdict, stage) = admit_for_boot_staged(
                        ext,
                        Arc::new(crate::engine::launch::test_resolved()),
                        request,
                        deadline,
                    )
                    .await;
                    stages
                        .lock()
                        .unwrap()
                        .push((matches!(verdict, Verdict::Refused(_)), stage));
                    verdict
                }
            },
        )
        .await;
        assert!(matches!(result, Some(Verdict::Admitted(_))));
        // The lifecycle provider's prepare refusal is a Start refusal, as the
        // desktop's lifecycle::start reports it.
        let stages = stages.lock().unwrap();
        assert!(
            matches!(stages[0], (true, RefusalStage::Start)),
            "{:?}",
            stages[0]
        );
        assert!(
            matches!(stages[1], (false, RefusalStage::Admission)),
            "{:?}",
            stages[1]
        );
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
        let (tx, mut stop) = tokio::sync::watch::channel(false);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(100)).await;
            let _ = tx.send(true);
        });
        let started = std::time::Instant::now();
        let verdict = admit_with_recheck(
            &mut stop,
            Duration::from_secs(120),
            Duration::from_secs(10),
            |_| async { Verdict::Refused(Decision::refuse("Not now.").transient()) },
        )
        .await;
        assert!(verdict.is_none() && started.elapsed() < Duration::from_secs(2));
    }

    /// The window shows an engine's notes; at sign-in only ion's log can.
    #[cfg(target_os = "macos")] // only MLX starts without downloads
    #[tokio::test]
    async fn at_sign_in_ions_log_says_what_starting_without_downloads_changed() {
        for (extra, noted) in [("", 0), (" --draft-model owner/repo", 1)] {
            let dir = TempDir::new("launcher-no-downloads");
            let root = crate::paths::root_tests::fixed(dir.path());
            let model = crate::engine::mlx::test_setup(&root, dir.path());
            // No program is given port 1, so none can hold it.
            let preset = serde_json::json!({
                "id": "fixture", "name": "Fixture", "model_path": model,
                "host": "127.0.0.1", "port": 1, "created_at": 0,
                "extra_args": format!("--allowed-origins *{extra}"),
            });
            fs::write(
                root.config_dir().unwrap().join("presets.json"),
                serde_json::json!({ "default_id": null, "presets": [preset] }).to_string(),
            )
            .unwrap();
            let _logs = test_logs(dir.path());
            let log = File::create(dir.path().join("autostart.log")).unwrap();
            let (_tx, mut stop) = tokio::sync::watch::channel(false);
            let ext = Extensions::none().without_machine_policy();
            let code = serve(&root, "fixture".into(), &log, &mut stop, &ext).await;
            let messages = messages(dir.path());
            // The start got as far as the engine, which cannot run.
            assert_eq!(code, 1, "{messages:?}");
            assert_eq!(
                messages.last().unwrap(),
                "Engine spawn or containment failed."
            );
            let notes = messages
                .iter()
                .filter(|message| message.starts_with("--draft-model names no folder"));
            assert_eq!(notes.count(), noted, "{messages:?}");
        }
    }

    #[tokio::test]
    async fn an_unconfirmed_remote_preset_exits_4_and_logs_the_refusal() {
        // A preset edited in presets.json to 0.0.0.0: never confirmed, or
        // confirmed for the host it had before the edit.
        for confirmation in [
            serde_json::json!({}),
            serde_json::json!({
                "nonloopback_confirmed_at": "2026-11-06T12:00:00Z",
                "nonloopback_confirmed_host": "192.0.2.15"
            }),
        ] {
            let dir = TempDir::new("launcher-binding-check");
            let _logs = test_logs(dir.path());
            let root = crate::paths::root_tests::fixed(dir.path());
            let mut preset = serde_json::json!({
                "id": "fixture", "name": "fixture", "model_path": "missing.gguf",
                "host": "0.0.0.0", "port": 8080, "created_at": 0
            });
            preset
                .as_object_mut()
                .unwrap()
                .extend(confirmation.as_object().unwrap().clone());
            let config = root.config_dir().unwrap();
            fs::create_dir_all(&config).unwrap();
            fs::write(
                config.join("presets.json"),
                serde_json::json!({"presets": [preset], "default_id": "fixture"}).to_string(),
            )
            .unwrap();
            let log = File::create(dir.path().join("autostart.log")).unwrap();
            let (_tx, mut stop) = tokio::sync::watch::channel(false);
            let code = serve(
                &root,
                "fixture".into(),
                &log,
                &mut stop,
                &Extensions::none(),
            )
            .await;
            assert_eq!(code, 4, "{confirmation}");
            assert_eq!(
                messages(dir.path()),
                [STARTED, "Launch refused by the preset binding check."],
                "{confirmation}"
            );
        }
    }

    #[tokio::test]
    async fn the_machine_policy_refuses_before_the_preset_is_read() {
        fn refusing(
            _: &std::collections::BTreeSet<String>,
        ) -> Option<crate::launch_policy::Decision> {
            Some(crate::launch_policy::decision::missing_extension(
                "example.other",
            ))
        }
        let ext = Extensions {
            machine_policy: Some(refusing),
            ..Extensions::none()
        };
        let dir = TempDir::new("launcher-machine-policy");
        let _logs = test_logs(dir.path());
        let path = dir.path().join("autostart.log");
        let log = File::create(&path).unwrap();
        let (_tx, mut stop) = tokio::sync::watch::channel(false);
        // No preset has this id, so a launcher that read the presets first
        // would exit 2.
        let root = crate::paths::root_tests::fixed(dir.path());
        let code = serve(
            &root,
            "conformance-no-such-preset".into(),
            &log,
            &mut stop,
            &ext,
        )
        .await;
        assert_eq!(code, EXIT_REFUSED);
        assert_eq!(messages(dir.path()), [STARTED, "Launch refused."]);
        assert_eq!(
            refusals(dir.path()),
            [
                serde_json::json!({"stage": "machine_policy", "extension": false, "transient": false, "sources": []})
            ]
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), "");
        assert!(!format!("{:?}", test_events(dir.path())).contains("example.other"));
    }

    #[tokio::test]
    async fn a_provider_that_failed_registration_is_reported_before_the_machine_policy() {
        use crate::launch_policy::{Admission, Decision, LaunchView, Provider, SURFACE_VERSION};
        struct TooNew;
        impl Provider for TooNew {
            fn extension_id(&self) -> &str {
                "example.policy"
            }
            fn surface_version(&self) -> u32 {
                SURFACE_VERSION + 1
            }
        }
        impl Admission for TooNew {
            fn decide(&self, _: &LaunchView) -> Decision {
                Decision::admit()
            }
        }
        fn requires(present: &std::collections::BTreeSet<String>) -> Option<Decision> {
            (!present.contains("example.policy"))
                .then(|| crate::launch_policy::decision::missing_extension("example.policy"))
        }
        let ext = Extensions {
            machine_policy: Some(requires),
            ..Extensions::none().with_admission(std::sync::Arc::new(TooNew))
        };
        let dir = TempDir::new("launcher-registration-first");
        let _logs = test_logs(dir.path());
        let path = dir.path().join("autostart.log");
        let log = File::create(&path).unwrap();
        let (_tx, mut stop) = tokio::sync::watch::channel(false);
        let root = crate::paths::root_tests::fixed(dir.path());
        assert_eq!(
            serve(
                &root,
                "conformance-no-such-preset".into(),
                &log,
                &mut stop,
                &ext
            )
            .await,
            EXIT_REFUSED
        );
        assert_eq!(
            messages(dir.path()),
            [
                STARTED,
                "Launch policy provider registration failed.",
                "Launch refused.",
            ]
        );
        assert_eq!(
            refusals(dir.path()),
            [
                serde_json::json!({"stage": "registration", "extension": false, "transient": false, "sources": []})
            ]
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), "");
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
        let _logs = test_logs(dir.path());
        let stop = PolicyStop {
            version: 1,
            fingerprint: "00ff".into(),
            stopped_at: "2026-11-13T10:00:00Z".into(),
            reason: StopReason::new("Example stop."),
        };
        assert_eq!(latch_step(Ok(Some(stop.clone())), "00ff"), Some(6));
        assert_eq!(
            latch_step(Ok(Some(stop)), "0100"),
            None,
            "another launch goes on"
        );
        assert_eq!(latch_step(Ok(None), "00ff"), None);
        assert_eq!(
            latch_step(Err("the policy stop record cannot be read".into()), "00ff"),
            Some(6)
        );
        assert_eq!(
            messages(dir.path()),
            [
                "Launch refused by the policy stop record.",
                "Launch refused.",
                "Launch refused by the policy stop record.",
                "Launch refused.",
            ]
        );
        let latched = serde_json::json!({"stage": "policy_stop", "extension": false, "transient": false, "sources": []});
        assert_eq!(refusals(dir.path()), [latched.clone(), latched]);
        assert!(!format!("{:?}", test_events(dir.path())).contains("Example stop."));
    }

    #[test]
    fn a_stop_record_logs_no_text_it_cannot_show() {
        use crate::launch_policy::stop_record::{read_at, write_at};
        let dir = TempDir::new("launcher-stop-time");
        let _logs = test_logs(dir.path());
        let record = dir.path().join("policy-stop.json");
        let stop = PolicyStop {
            version: 1,
            fingerprint: "00ff".into(),
            stopped_at: "2026\n[ion] Engine started; launcher owns its lifetime.\u{202e}".into(),
            reason: StopReason::new("Example stop."),
        };
        write_at(&record, &stop).unwrap();
        assert_eq!(latch_step(read_at(&record), "00ff"), Some(EXIT_REFUSED));
        assert_eq!(
            messages(dir.path()),
            [
                "Launch refused by the policy stop record.",
                "Launch refused."
            ]
        );
        assert!(!format!("{:?}", test_events(dir.path())).contains("Engine started"));
    }

    #[tokio::test]
    async fn a_launch_policy_that_cannot_be_read_in_time_refuses() {
        fn hangs(_: &std::collections::BTreeSet<String>) -> Option<crate::launch_policy::Decision> {
            std::thread::sleep(Duration::from_secs(1));
            None
        }
        let ext = Extensions {
            machine_policy: Some(hangs),
            ..Extensions::none()
        };
        let dir = TempDir::new("launcher-policy-timeout");
        let _logs = test_logs(dir.path());
        let (_tx, mut stop) = tokio::sync::watch::channel(false);
        assert_eq!(
            machine_policy_step(&ext, &mut stop, Duration::from_millis(50)).await,
            Some(EXIT_REFUSED)
        );
        assert_eq!(
            messages(dir.path()),
            [
                "Could not read this computer's launch policy in time.",
                "Launch refused."
            ]
        );
        assert_eq!(
            refusals(dir.path()),
            [
                serde_json::json!({"stage": "machine_policy", "extension": false, "transient": false, "sources": []})
            ]
        );
    }

    /// The key check refuses a remote launch as `serve` admits it, with the
    /// binary's option list; its typed error detail excludes key values.
    #[cfg(not(target_os = "macos"))] // MLX serves only on loopback, so it has no key check
    #[tokio::test]
    async fn a_failed_key_check_has_one_line_without_a_glued_key() {
        use crate::launch_policy::pipeline::{Request, Verdict};
        let mut wrong = Vec::new();
        for (extra, shown, hidden) in [
            (
                "--api-keysk-example",
                "does not accept --api-key….",
                &["sk-example", "keysk"][..],
            ),
            (
                "--example\n[ion] Engine started; launcher owns its lifetime.",
                "does not accept --example….",
                &[],
            ),
            // URL user information is redacted before anything is cut.
            (
                "--model-url:https://u:p@h.invalid/m.gguf",
                "does not accept --model-url:https://[redacted]@h.invalid/m.gguf.",
                &["u:p@"],
            ),
            (
                "--hf-repohttps://u:p@h",
                "does not accept --hf-repohttps://[redacted]@h.",
                &["u:p@"],
            ),
            (
                "-xhttps://u:p@h",
                "does not accept -xhttps://[redacted]@h.",
                &["u:p@"],
            ),
            // Also when the user information holds '=', as base64 padding does.
            (
                "--model-url:https://u:p=@h.invalid/m",
                "does not accept --model-url:https://[redacted]@h.invalid/m.",
                &["//u", "u:p"],
            ),
            (
                "-xhttps://u:dG9r==@h",
                "does not accept -xhttps://[redacted]@h.",
                &["//u", "dG9r"],
            ),
            (
                "--hf-repohttps://u=x:p@h",
                "does not accept --hf-repohttps://[redacted]@h.",
                &["//u", "x:p"],
            ),
            // So does one with a bidirectional, zero-width or line separator character.
            ("--x\u{202e}y", "does not accept --x….", &["\u{202e}"]),
            ("--x\u{200b}y", "does not accept --x….", &["\u{200b}"]),
            ("--x\u{2028}y", "does not accept --x….", &["\u{2028}"]),
            (
                "--\u{202e}yek-ipa--",
                "does not accept --….",
                &["\u{202e}", "yek-ipa"],
            ),
        ] {
            let mut resolved = crate::engine::launch::test_resolved();
            resolved.grammar = crate::engine::option_grammar::OptionGrammar::from_help(
                include_str!("engine/fixtures/llama-server-help-master.txt"),
            )
            .map(Arc::new);
            resolved.groups[0].words[3] = "0.0.0.0".into();
            resolved.groups[2].words = vec![extra.into()];
            resolved.key = crate::engine::launch::KeyPlan::None;
            let mut config = LaunchView::for_test().config;
            config.host = "0.0.0.0".into();
            let request = Request {
                config,
                purpose: crate::launch_policy::Purpose::Start,
                replacing: None,
                confirmed: Default::default(),
            };
            let deadline = tokio::time::Instant::now() + crate::launch_policy::PROVIDER_TIMEOUT;
            let Verdict::Failed(error) = crate::launch_policy::pipeline::admit_by(
                &Extensions::none().without_machine_policy(),
                Arc::new(resolved),
                request,
                deadline,
            )
            .await
            else {
                panic!("the key check refuses {extra:?}");
            };
            let line = error.detail();
            // No character Rust's `{:?}` would escape, quotes and backslashes aside.
            let raw =
                |c: char| !matches!(c, '"' | '\'' | '\\') && c.escape_debug().nth(1).is_some();
            let one_line = line.lines().count() == 1 && !line.chars().any(raw);
            if !one_line
                || !line.contains(shown)
                || ["sk-example", "keysk"]
                    .iter()
                    .chain(hidden)
                    .any(|value| line.contains(value))
            {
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
        assert_eq!(
            args(&["--acknowledge-policy-stop"]),
            Mode::AcknowledgePolicyStop
        );
        assert_eq!(args(&["--acknowledge-policy-stop", "p1"]), Mode::Invalid);
    }
    /// Invoked as a separate process by the Windows arm below; a normal test run does nothing.
    #[test]
    fn wait_fixture() {
        if std::env::var("ION_LAUNCHER_TEST_ROLE").as_deref() == Ok("wait") {
            std::thread::sleep(Duration::from_secs(30));
        }
    }
    const ENGINE_CANARY: &str = "[ion] raw engine HF_TOKEN=fixture-canary";

    #[test]
    fn engine_output_fixture() {
        let Ok(role) = std::env::var("ION_LAUNCHER_TEST_ROLE") else {
            return;
        };
        println!("{ENGINE_CANARY}");
        #[cfg(unix)]
        if role == "signal" {
            unsafe { libc::raise(libc::SIGTERM) };
            panic!("fixture signal did not terminate the child");
        }
        assert_eq!(role, "exit23");
        std::process::exit(23);
    }

    #[test]
    fn launcher_logs_numeric_engine_outcomes_and_keeps_engine_bytes_separate() {
        use std::process::Stdio;

        let dir = TempDir::new("fr13-launcher-engine-outcomes");
        let diagnostics = dir.path().join("diagnostics");
        let _logs = test_logs(&diagnostics);
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let log = open_log(dir.path(), LOG_LIMIT).unwrap();
        #[cfg(unix)]
        let cases = [
            ("exit23", "exit_code", 23),
            ("signal", "signal", libc::SIGTERM),
        ];
        #[cfg(not(unix))]
        let cases = [("exit23", "exit_code", 23)];
        for (index, (role, field, value)) in cases.into_iter().enumerate() {
            rt.block_on(async {
                let mut command = tokio::process::Command::new(std::env::current_exe().unwrap());
                // More than one test thread keeps libtest's `test <name> ...`
                // prefix off the canary line, whatever RUST_TEST_THREADS says.
                command
                    .args([
                        "--exact",
                        "launcher::tests::engine_output_fixture",
                        "--nocapture",
                        "--test-threads=2",
                    ])
                    .env("ION_LAUNCHER_TEST_ROLE", role)
                    .stdout(Stdio::from(log.try_clone().unwrap()))
                    .stderr(Stdio::from(log.try_clone().unwrap()));
                crate::process::hide_console(command.as_std_mut());
                let forks = crate::commands::server::FORKS.read().await;
                let mut child = crate::process::spawn_engine(Admitted::for_test(command))
                    .await
                    .unwrap();
                drop(forks);
                let (_tx, mut stop) = tokio::sync::watch::channel(false);
                let result = tokio::time::timeout(
                    Duration::from_secs(10),
                    wait_for_engine(&mut child, &mut stop, 1, None),
                )
                .await
                .unwrap();
                assert_eq!(result.0, 1);
                assert!(result.1.is_none());
                assert!(child.try_wait().unwrap().is_some());
            });
            let entries = test_events(&diagnostics);
            assert_eq!(entries.len(), index + 1);
            let event = &entries[index];
            assert_eq!(event["message"], "Engine exited.");
            assert_eq!(event["fields"][field], value);
            assert!(!event.to_string().contains("fixture-canary"));
        }
        let engine_log = fs::read_to_string(dir.path().join("autostart.log")).unwrap();
        assert_eq!(
            engine_log
                .lines()
                .filter(|line| *line == ENGINE_CANARY)
                .count(),
            cases.len()
        );
        // No record this run made reached the engine's file. The serve()
        // spawn path's engine-bytes-only check is the conformance script's.
        let entries = test_events(&diagnostics);
        assert_eq!(entries.len(), cases.len());
        for entry in entries {
            assert!(!engine_log.contains(entry["message"].as_str().unwrap()));
        }
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn a_stop_event_feeds_the_launcher_stop_channel() {
        let dir = TempDir::new("stop-event");
        let _logs = test_logs(dir.path());
        let name = crate::launcher_stop::test_event_name();
        let (tx, mut stop) = tokio::sync::watch::channel(false);
        let watch = windows_stop_request(Ok(name.clone()), &tx);
        assert!(watch.is_some());
        assert_eq!(
            crate::launcher_stop::signal(&name).unwrap(),
            crate::launcher_stop::Signalled::Sent
        );
        tokio::time::timeout(Duration::from_secs(2), cancelled(&mut stop))
            .await
            .unwrap();
        assert!(*stop.borrow());
        assert!(messages(dir.path()).is_empty());
    }
    #[cfg(windows)]
    #[tokio::test]
    async fn an_unavailable_stop_event_is_logged_and_keeps_the_launcher_running() {
        let dir = TempDir::new("stop-event-missing");
        let _logs = test_logs(dir.path());
        let (tx, mut stop) = tokio::sync::watch::channel(false);
        let watch = windows_stop_request(Err(crate::IonError::internal("no".into())), &tx);
        assert!(watch.is_none());
        assert!(
            tokio::time::timeout(Duration::from_millis(300), cancelled(&mut stop))
                .await
                .is_err()
        ); // not stopped
        assert_eq!(
            messages(dir.path()),
            ["Graceful launcher stop is unavailable."]
        );
        drop(tx);
    }
    #[cfg(windows)]
    #[tokio::test]
    async fn a_signalled_stop_cancels_a_pending_admission() {
        use crate::launch_policy::pipeline::Verdict;
        let name = crate::launcher_stop::test_event_name();
        let (tx, mut stop) = tokio::sync::watch::channel(false);
        let _watch = windows_stop_request(Ok(name.clone()), &tx).unwrap();
        let signaller = tokio::task::spawn_blocking(move || {
            std::thread::sleep(Duration::from_millis(200));
            crate::launcher_stop::signal(&name)
        });
        let outcome = tokio::time::timeout(
            Duration::from_secs(5),
            admit_with_recheck(
                &mut stop,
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
        let name = crate::launcher_stop::test_event_name();
        let (tx, mut stop) = tokio::sync::watch::channel(false);
        let _watch = windows_stop_request(Ok(name.clone()), &tx).unwrap();
        // Same real child as a_watch_stop_kills_the_engine_and_exits_seven.
        let cmd = {
            let mut c = tokio::process::Command::new(std::env::current_exe().unwrap());
            c.args(["--exact", "launcher::tests::wait_fixture", "--nocapture"])
                .env("ION_LAUNCHER_TEST_ROLE", "wait")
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
            wait_for_engine(&mut child, &mut stop, 1, None),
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
        impl Provider for StopsAtOnce {
            fn extension_id(&self) -> &str {
                "example.watch"
            }
            fn surface_version(&self) -> u32 {
                1
            }
        }
        impl RuntimeWatch for StopsAtOnce {
            fn watch(&self, ctx: WatchContext) -> WatchEnd {
                assert!(ctx.report_warning("Check the engine."));
                assert!(!ctx.report_warning("Injected\nlog line."));
                WatchEnd::Stop(StopReason::new("Example stop."))
            }
        }
        let _forks = crate::commands::server::FORKS.read().await;
        let dir = TempDir::new("launcher-watch");
        let _logs = test_logs(dir.path());
        let mut log = open_log(dir.path(), LOG_LIMIT).unwrap();
        writeln!(log, "{ENGINE_CANARY}").unwrap();
        drop(log);
        #[cfg(unix)]
        let cmd = {
            let mut c = tokio::process::Command::new("/bin/sleep");
            c.arg("30");
            c
        };
        #[cfg(windows)]
        // a real child, as process::windows::tests uses: on Windows this is the launcher's only kill path
        let cmd = {
            let mut c = tokio::process::Command::new(std::env::current_exe().unwrap());
            c.args(["--exact", "launcher::tests::wait_fixture", "--nocapture"])
                .env("ION_LAUNCHER_TEST_ROLE", "wait")
                .stdout(std::process::Stdio::null());
            crate::process::hide_console(c.as_std_mut());
            c
        };
        let mut child = crate::process::spawn_engine(Admitted::for_test(cmd))
            .await
            .unwrap();
        let ext = Extensions::none().with_watch(Arc::new(StopsAtOnce));
        let mut watches = start_watches(
            &ext,
            1,
            child.id(),
            Arc::new(LaunchView::for_test()),
            Decision::admit(),
        )
        .unwrap();
        let (_tx, mut stop) = tokio::sync::watch::channel(false);
        let (code, reason) = wait_for_engine(&mut child, &mut stop, 1, Some(&mut watches)).await;
        assert!(
            code == EXIT_POLICY_STOP && reason.is_some() && child.try_wait().unwrap().is_some()
        );
        let contents = fs::read_to_string(dir.path().join("autostart.log")).unwrap();
        assert_eq!(contents.lines().collect::<Vec<_>>(), [ENGINE_CANARY]);
        assert_eq!(
            messages(dir.path()),
            [
                "Launch policy watch reported a diagnostic.",
                "Engine stopped by launch policy.",
            ]
        );
        let json = format!("{:?}", test_events(dir.path()));
        for canary in [
            "example.watch",
            "Check the engine.",
            "Example stop.",
            "Injected",
            "fixture-canary",
        ] {
            assert!(!json.contains(canary));
        }
    }

    /// A watch that ends at once: "early" returns ServerEnded, which ion
    /// turns into its own stop; "stop" asks for a stop.
    #[cfg(target_os = "linux")]
    struct EndsAtOnce(&'static str);
    #[cfg(target_os = "linux")]
    impl Provider for EndsAtOnce {
        fn extension_id(&self) -> &str {
            "example.watch"
        }
        fn surface_version(&self) -> u32 {
            1
        }
    }
    #[cfg(target_os = "linux")]
    impl RuntimeWatch for EndsAtOnce {
        fn watch(&self, _: WatchContext) -> WatchEnd {
            if self.0 == "stop" {
                WatchEnd::Stop(StopReason::new("Example stop."))
            } else {
                WatchEnd::ServerEnded
            }
        }
    }
    /// An engine that exits with code 3 once its stdin closes, watched by
    /// `watch`, after the watch's end is queued. This thread blocks until
    /// then, so the runtime handles no event meanwhile: on Linux,
    /// `Child::wait` learns of the exit only when the runtime next runs.
    #[cfg(target_os = "linux")]
    async fn exited_engine(watch: &'static str) -> (tokio::process::Child, WatchSet) {
        let mut cmd = tokio::process::Command::new("/bin/sh");
        cmd.args(["-c", "read line; exit 3"])
            .stdin(std::process::Stdio::piped());
        let mut child = crate::process::spawn_engine(Admitted::for_test(cmd))
            .await
            .unwrap();
        let ext = Extensions::none().with_watch(Arc::new(EndsAtOnce(watch)));
        let watches = start_watches(
            &ext,
            1,
            child.id(),
            Arc::new(LaunchView::for_test()),
            Decision::admit(),
        )
        .unwrap();
        drop(child.stdin.take());
        let pid = child.id().unwrap();
        let started = std::time::Instant::now();
        let zombie = || {
            fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| {
                stat.rsplit_once(") ")
                    .is_some_and(|(_, rest)| rest.starts_with('Z'))
            })
        };
        while !zombie() {
            assert!(
                started.elapsed() < Duration::from_secs(5),
                "the engine did not exit"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        std::thread::sleep(Duration::from_millis(200)); // the watch thread queues its end meanwhile
        (child, watches)
    }
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn an_engine_that_exits_first_is_not_stopped_by_policy() {
        let _forks = crate::commands::server::FORKS.read().await;
        let dir = TempDir::new("launcher-engine-first");
        let _logs = test_logs(dir.path());
        // ion's own stop for the watch that ended early is queued before the
        // runtime sees the exit, so the select! sees it first.
        let (mut child, mut watches) = exited_engine("early").await;
        let (_tx, mut stop) = tokio::sync::watch::channel(false);
        let (code, reason) = wait_for_engine(&mut child, &mut stop, 1, Some(&mut watches)).await;
        let events = test_events(dir.path());
        assert!(code == 1 && reason.is_none(), "{code}: {events:?}");
        assert_eq!(messages(dir.path()), ["Engine exited."]);
        assert_eq!(events[0]["fields"]["exit_code"], 3);
    }
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_requested_policy_stop_is_not_reclassified_as_an_engine_exit() {
        let _forks = crate::commands::server::FORKS.read().await;
        let dir = TempDir::new("launcher-policy-first");
        let _logs = test_logs(dir.path());
        let (mut child, mut watches) = exited_engine("stop").await;
        // Keep the runtime from observing the exit before select!: the queued
        // policy stop must retain its reason even though try_wait can reap the engine.
        let (_tx, mut stop) = tokio::sync::watch::channel(false);
        let (code, reason) = wait_for_engine(&mut child, &mut stop, 1, Some(&mut watches)).await;
        let events = test_events(dir.path());
        assert!(
            code == EXIT_POLICY_STOP && reason.is_some_and(|r| r.headline == "Example stop."),
            "{code}: {events:?}"
        );
        assert_eq!(messages(dir.path()), ["Engine stopped by launch policy."]);
        assert!(
            child.try_wait().unwrap().is_some(),
            "the engine was not reaped"
        );
    }
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_stop_the_watch_asked_for_wins_over_the_engine_exit() {
        let _forks = crate::commands::server::FORKS.read().await;
        let dir = TempDir::new("launcher-stop-pending");
        let _logs = test_logs(dir.path());
        let (mut child, mut watches) = exited_engine("stop").await;
        // Let the runtime see the exit, so the engine's end comes first.
        tokio::time::sleep(Duration::from_millis(200)).await;
        let (_tx, mut stop) = tokio::sync::watch::channel(false);
        let (code, reason) = wait_for_engine(&mut child, &mut stop, 1, Some(&mut watches)).await;
        let events = test_events(dir.path());
        assert!(
            code == EXIT_POLICY_STOP && reason.is_some_and(|r| r.headline == "Example stop."),
            "{code}: {events:?}"
        );
        assert_eq!(
            messages(dir.path()),
            ["Engine exited.", "Engine stopped by launch policy."]
        );
        assert_eq!(events[0]["fields"]["exit_code"], 3);
    }

    /// A data root the recovery step is handed but its test read never opens.
    fn unused_root() -> DataRoot {
        crate::paths::root_tests::fixed(&std::env::temp_dir().join("ion-llm-unused-root"))
    }

    /// A recovery read that blocks until its test lets it go.
    fn stalled_read() -> (
        std::sync::mpsc::Sender<()>,
        impl FnOnce(&DataRoot) -> RecoveryRead + Send + 'static,
    ) {
        let (release, wait) = std::sync::mpsc::channel::<()>();
        (release, move |_: &DataRoot| {
            let _ = wait.recv();
            (Ok(Some(true)), false)
        })
    }

    #[tokio::test]
    async fn a_recovery_read_that_stalls_serves_once_in_time() {
        let dir = TempDir::new("launcher-recovery-stall");
        let _logs = test_logs(dir.path());
        let (_tx, mut stop) = tokio::sync::watch::channel(false);
        let (release, read) = stalled_read();
        let limit = tokio::time::timeout(
            Duration::from_secs(10),
            recovery_limit_step(&unused_root(), &mut stop, Duration::from_millis(50), read),
        )
        .await
        .expect("the step gave up on the read in time");
        drop(release);
        assert_eq!(limit, Some(1));
        assert_eq!(
            messages(dir.path()),
            ["Could not read Settings in time; this run serves once."]
        );
    }

    #[tokio::test]
    async fn a_stop_during_the_recovery_read_ends_the_launcher_at_once() {
        let (stop_tx, mut stop) = tokio::sync::watch::channel(false);
        let (release, read) = stalled_read();
        let stopper = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(20)).await;
            stop_tx.send(true).unwrap();
            stop_tx
        });
        let limit = tokio::time::timeout(
            Duration::from_secs(10),
            recovery_limit_step(&unused_root(), &mut stop, Duration::from_secs(30), read),
        )
        .await
        .expect("Stop ended the read's wait");
        drop(release);
        let _stop_tx = stopper.await.unwrap();
        assert_eq!(limit, None);
    }

    /// The step keeps the rule the read decides: the setting, one serve while
    /// the scheduler restarts natively, and one for an unreadable file.
    #[tokio::test]
    async fn the_recovery_read_maps_setting_and_native_restarts() {
        let (_tx, mut stop) = tokio::sync::watch::channel(false);
        for (read, limit) in [
            ((Ok(Some(true)), false), RECOVERY_SERVES),
            ((Ok(None), false), RECOVERY_SERVES),
            ((Ok(Some(false)), false), 1),
            ((Ok(None), true), 1),
            (
                (Err(crate::IonError::internal("unreadable".into())), false),
                1,
            ),
        ] {
            let shown = format!("{read:?}");
            let root = unused_root();
            let step =
                recovery_limit_step(&root, &mut stop, Duration::from_secs(10), move |_| read);
            assert_eq!(step.await, Some(limit), "{shown}");
        }
    }

    /// The launcher reads the recovery setting without the storage mutex, so
    /// a read that holds it and never returns cannot hold up this one, nor
    /// the launcher's later reads behind an abandoned one. Isolated: it holds
    /// the process-wide storage mutex.
    #[test]
    fn the_recovery_read_takes_no_storage_lock() {
        use crate::paths::root_tests::{isolated, temp_root, Stalled};
        if !isolated("launcher::tests::the_recovery_read_takes_no_storage_lock") {
            return;
        }
        let (_dir, root) = temp_root("launcher-recovery-lock-free");
        let config = root.config_dir().unwrap();
        fs::create_dir_all(&config).unwrap();
        fs::write(
            config.join("settings.json"),
            br#"{"autostart_recovery": false}"#,
        )
        .unwrap();
        let _stalled = Stalled::holding(|| crate::paths::storage_mutex().lock().unwrap());
        let (done, read) = std::sync::mpsc::channel();
        std::thread::spawn(move || done.send(read_recovery(&root).0.ok()));
        assert_eq!(
            read.recv_timeout(Duration::from_secs(10)),
            Ok(Some(Some(false))),
            "the read answered while the storage mutex was held"
        );
    }

    /// A binding check that cannot finish in time, or cannot read what it
    /// checks, is a failure the launcher may retry (1), never the refused
    /// binding no one retries (4); a refusal (the host or its confirmation,
    /// a missing key) stays 4, and Stop during the check ends the launcher
    /// with 0.
    #[tokio::test]
    async fn a_binding_check_that_stalls_fails_without_refusing() {
        let dir = TempDir::new("launcher-binding-stall");
        let _logs = test_logs(dir.path());
        let (stop_tx, mut stop) = tokio::sync::watch::channel(false);
        let (release, wait) = std::sync::mpsc::channel::<()>();
        let stalled = binding_step(&mut stop, Duration::from_millis(50), move || {
            let _ = wait.recv();
            Ok(())
        });
        let code = tokio::time::timeout(Duration::from_secs(10), stalled)
            .await
            .expect("the step gave up on the check in time");
        drop(release);
        assert_eq!(code, Some(1));
        let refused = binding_step(&mut stop, Duration::from_secs(10), || {
            Err(crate::IonError::validation("refused".into()))
        });
        assert_eq!(refused.await, Some(4));
        let no_key = binding_step(&mut stop, Duration::from_secs(10), || {
            Err(crate::IonError::dependency("no key".into()))
        });
        assert_eq!(no_key.await, Some(4));
        // A Settings read that fails at once is a failure too, not a refusal.
        let unreadable = binding_step(&mut stop, Duration::from_secs(10), || {
            Err(crate::IonError::io(
                std::path::Path::new("settings.json"),
                std::io::Error::from(std::io::ErrorKind::PermissionDenied),
            ))
        });
        assert_eq!(unreadable.await, Some(1));
        assert_eq!(
            binding_step(&mut stop, Duration::from_secs(10), || Ok(())).await,
            None
        );
        assert_eq!(
            messages(dir.path()),
            [
                "Could not finish the preset binding check in time.",
                "Launch refused by the preset binding check.",
                "Launch refused by the preset binding check.",
                "Could not finish the preset binding check: it could not read what it checks."
            ]
        );
        stop_tx.send(true).unwrap();
        let (release, wait) = std::sync::mpsc::channel::<()>();
        let stopped = binding_step(&mut stop, Duration::from_secs(30), move || {
            let _ = wait.recv();
            Ok(())
        });
        assert_eq!(stopped.await, Some(0));
        drop(release);
    }
}
