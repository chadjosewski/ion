//! One fake-engine generation through ion's Tauri-free core: start, ready,
//! stop and exit, as the events an `EventSink` receives.
//!
//! The binary has no libtest harness (`harness = false`), because it is also
//! the engine: ion runs the configured llama-server path, and the scenario
//! configures this binary's own path. With both `ION_LIFECYCLE_ENGINE` and
//! `ION_LIFECYCLE_PARENT` set, as the scenario sets them for its children,
//! it acts as llama-server: it answers `--help` with the help fixture, serves
//! `GET /health` on the loopback `--host`/`--port` it is given, and exits when
//! ion ends it or after 60 s. It records its calls only in the temporary root
//! the parent names in `ION_LIFECYCLE_ROOT`, and without one records nothing.
//! Otherwise it parses libtest's arguments and runs the scenario, entirely
//! under a new temporary root.
//!
//! On macOS MLX is the engine and llama.cpp is not built, so the test reports
//! itself ignored there.

#[cfg(target_os = "macos")]
fn main() {
    if std::env::args().any(|arg| arg == "--list") {
        println!("lifecycle: test");
        return;
    }
    println!("\nrunning 1 test");
    println!("test lifecycle ... ignored");
    println!(
        "\ntest result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s\n"
    );
}

#[cfg(not(target_os = "macos"))]
fn main() {
    // Only the scenario's own children have both: a stray
    // ION_LIFECYCLE_ENGINE in the environment never turns a test run into a
    // silent engine exit.
    if std::env::var_os("ION_LIFECYCLE_ENGINE").is_some()
        && std::env::var_os("ION_LIFECYCLE_PARENT").is_some()
    {
        engine::run();
    }
    std::process::exit(harness::run());
}

/// The test's name, for `--list`, filters and the summary.
#[cfg(not(target_os = "macos"))]
const NAME: &str = "lifecycle";

/// The variable through which the scenario names its temporary root to the
/// engine children.
#[cfg(not(target_os = "macos"))]
const ROOT_VAR: &str = "ION_LIFECYCLE_ROOT";

/// The start of every temporary root's name, inside the temporary folder.
#[cfg(not(target_os = "macos"))]
const ROOT_PREFIX: &str = "ion-llm-lifecycle-";

/// The engine's call log, directly inside the temporary root.
#[cfg(not(target_os = "macos"))]
const CALL_LOG: &str = "lifecycle-engine-calls.log";

/// libtest's command line, as far as one test needs it.
#[cfg(not(target_os = "macos"))]
mod harness {
    use std::time::Instant;

    use super::NAME;

    /// What libtest's arguments ask for.
    #[derive(Debug, Default, PartialEq)]
    pub(crate) struct Args {
        pub(crate) list: bool,
        pub(crate) exact: bool,
        pub(crate) help: bool,
        /// `--ignored` without `--include-ignored`, or `--bench`: this
        /// test is neither ignored nor a benchmark, so nothing is selected.
        pub(crate) none: bool,
        pub(crate) filters: Vec<String>,
        pub(crate) skips: Vec<String>,
    }

    /// Options whose value is the next argument unless given as `--option=value`.
    const WITH_VALUE: [&str; 6] = [
        "--test-threads",
        "--format",
        "--color",
        "--skip",
        "--logfile",
        "--shuffle-seed",
    ];

    /// Flags accepted and ignored: one test, run in this process.
    const IGNORED_FLAGS: [&str; 11] = [
        "--nocapture",
        "--no-capture",
        "-q",
        "--quiet",
        "--show-output",
        "--report-time",
        "--ensure-time",
        "--shuffle",
        "--force-run-in-process",
        "--exclude-should-panic",
        "--test",
    ];

    const USAGE: &str = "Usage: lifecycle [OPTIONS] [FILTERS...]

The lifecycle test binary. It takes libtest's options: --list, --exact,
--skip FILTER, --ignored, --include-ignored, --bench, --format FORMAT (json is
unsupported), --test-threads N, --color WHEN, --logfile PATH, --shuffle-seed N,
-Z FLAG, and the flags --nocapture, --no-capture, -q, --quiet, --show-output,
--report-time, --ensure-time, --shuffle, --force-run-in-process,
--exclude-should-panic and --test, which change nothing for one test.";

    /// A `--format` value this binary can honour.
    fn check_format(value: &str) -> Result<(), String> {
        if value == "json" {
            Err("json output unsupported".into())
        } else {
            Ok(())
        }
    }

    pub(crate) fn parse(args: impl IntoIterator<Item = String>) -> Result<Args, String> {
        let mut parsed = Args::default();
        let (mut ignored, mut include_ignored) = (false, false);
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            if let Some((option, value)) =
                arg.split_once('=').filter(|(o, _)| WITH_VALUE.contains(o))
            {
                match option {
                    "--skip" => parsed.skips.push(value.to_string()),
                    "--format" => check_format(value)?,
                    _ => {}
                }
                continue;
            }
            if WITH_VALUE.contains(&arg.as_str()) || arg == "-Z" {
                let value = args.next().ok_or_else(|| format!("{arg} needs a value"))?;
                match arg.as_str() {
                    "--skip" => parsed.skips.push(value),
                    "--format" => check_format(&value)?,
                    _ => {}
                }
                continue;
            }
            match arg.as_str() {
                "--list" => parsed.list = true,
                "--exact" => parsed.exact = true,
                "-h" | "--help" => parsed.help = true,
                "--ignored" => ignored = true,
                "--bench" => parsed.none = true,
                "--include-ignored" => include_ignored = true,
                _ if IGNORED_FLAGS.contains(&arg.as_str()) => {}
                // -Zflag, as libtest takes it.
                _ if arg.starts_with("-Z") => {}
                _ if arg.starts_with('-') => return Err(format!("unsupported option {arg}")),
                _ => parsed.filters.push(arg),
            }
        }
        parsed.none |= ignored && !include_ignored;
        Ok(parsed)
    }

    impl Args {
        fn matches(&self, pattern: &str) -> bool {
            if self.exact {
                NAME == pattern
            } else {
                NAME.contains(pattern)
            }
        }

        /// Whether the filters select the test and no `--skip` drops it.
        pub(crate) fn selects(&self) -> bool {
            !self.none
                && (self.filters.is_empty() || self.filters.iter().any(|f| self.matches(f)))
                && !self.skips.iter().any(|s| self.matches(s))
        }
    }

    /// Runs as libtest would, and returns the process exit code.
    pub(crate) fn run() -> i32 {
        let args = match parse(std::env::args().skip(1)) {
            Ok(args) => args,
            Err(message) => {
                eprintln!("error: {message}");
                return 101;
            }
        };
        if args.help {
            println!("{USAGE}");
            return 0;
        }
        if args.list {
            if args.selects() {
                println!("{NAME}: test");
            }
            return 0;
        }
        // A spawned copy of this binary that is not in the engine role must
        // never run the scenario again.
        if std::env::var_os("ION_LIFECYCLE_PARENT").is_some() {
            eprintln!("error: the lifecycle scenario is already running in a parent process");
            return 1;
        }
        let started = Instant::now();
        if !args.selects() {
            println!("\nrunning 0 tests\n");
            println!(
                "test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 1 filtered out; finished in {:.2}s\n",
                started.elapsed().as_secs_f64()
            );
            return 0;
        }
        println!("\nrunning 1 test");
        let outcome = super::scenario::run();
        let seconds = started.elapsed().as_secs_f64();
        match outcome {
            Ok(()) => {
                println!("test {NAME} ... ok\n");
                println!("test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in {seconds:.2}s\n");
                0
            }
            Err(failure) => {
                println!("test {NAME} ... FAILED\n\nfailures:\n\n---- {NAME} ----\n{failure}\n");
                println!("failures:\n    {NAME}\n");
                println!("test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in {seconds:.2}s\n");
                101
            }
        }
    }
}

/// The llama-server stand-in that ion starts.
#[cfg(not(target_os = "macos"))]
mod engine {
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::path::PathBuf;
    use std::time::Duration;

    use super::{CALL_LOG, ROOT_PREFIX, ROOT_VAR};

    const HELP: &str = include_str!("../src/engine/fixtures/llama-server-help-master.txt");
    /// How long the engine serves at most, so a lost stop cannot leave it running.
    const SELF_TIMEOUT: Duration = Duration::from_secs(60);

    pub(crate) fn run() -> ! {
        let args: Vec<String> = std::env::args().skip(1).collect();
        record(&args);
        if args.iter().any(|a| a == "--help") {
            print!("{HELP}");
            let _ = std::io::stdout().flush();
            std::process::exit(0);
        }
        let (Some(host), Some(port)) = (value(&args, "--host"), value(&args, "--port")) else {
            std::process::exit(0);
        };
        if !matches!(host.as_str(), "127.0.0.1" | "localhost" | "::1") {
            eprintln!("lifecycle engine: refusing non-loopback host {host}");
            std::process::exit(2);
        }
        let listener = match TcpListener::bind((host.as_str(), port.parse::<u16>().unwrap_or(0))) {
            Ok(listener) => listener,
            Err(error) => {
                eprintln!("lifecycle engine: cannot bind {host}:{port}: {error}");
                std::process::exit(2);
            }
        };
        std::thread::spawn(|| {
            std::thread::sleep(SELF_TIMEOUT);
            eprintln!("lifecycle engine: self-timeout");
            std::process::exit(3);
        });
        println!("lifecycle engine: listening on {host}:{port}");
        let _ = std::io::stdout().flush();
        for stream in listener.incoming().flatten() {
            let _ = answer(stream);
        }
        std::process::exit(0);
    }

    /// The value after `option`, or of `option=value`.
    fn value(args: &[String], option: &str) -> Option<String> {
        args.iter().enumerate().find_map(|(i, arg)| {
            if arg == option {
                args.get(i + 1).cloned()
            } else {
                arg.strip_prefix(option)?
                    .strip_prefix('=')
                    .map(str::to_string)
            }
        })
    }

    /// Appends this call's arguments, with any key value redacted, to the
    /// call log in the scenario's temporary root, for the scenario to check.
    /// Without a valid root from the parent it records nothing, in `HOME` or
    /// anywhere else.
    fn record(args: &[String]) {
        let Some(root) = call_log_root() else {
            eprintln!("lifecycle engine: no valid {ROOT_VAR}; this call is not recorded");
            return;
        };
        let mut line = Vec::new();
        let mut redact = false;
        for arg in args {
            line.push(if redact {
                "<redacted>".to_string()
            } else {
                arg.clone()
            });
            redact = arg == "--api-key";
        }
        let path = root.join(CALL_LOG);
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = writeln!(file, "{}", line.join(" "));
        }
    }

    /// The root the parent named in `ION_LIFECYCLE_ROOT`, only if it is one
    /// of the scenario's temporary roots: an existing folder whose name starts
    /// with `ion-llm-lifecycle-`, directly inside the temporary folder.
    fn call_log_root() -> Option<PathBuf> {
        let named = PathBuf::from(std::env::var_os(ROOT_VAR)?);
        if !named.is_absolute() {
            return None;
        }
        let root = std::fs::canonicalize(named).ok()?;
        let temp = std::fs::canonicalize(std::env::temp_dir()).ok()?;
        let name = root.file_name()?.to_str()?;
        (root.is_dir() && name.starts_with(ROOT_PREFIX) && root.parent() == Some(temp.as_path()))
            .then_some(root)
    }

    /// 200 for `GET /health`, 404 for anything else.
    fn answer(mut stream: TcpStream) -> std::io::Result<()> {
        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
        let mut request = Vec::new();
        let mut buffer = [0u8; 1024];
        while !request.windows(4).any(|w| w == b"\r\n\r\n") && request.len() < 16 * 1024 {
            let read = stream.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            request.extend_from_slice(&buffer[..read]);
        }
        let health = request.starts_with(b"GET /health ");
        let (status, body) = if health {
            ("200 OK", "{\"status\":\"ok\"}")
        } else {
            ("404 Not Found", "{\"error\":\"not found\"}")
        };
        write!(
            stream,
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )?;
        stream.flush()
    }
}

/// Start, wait for ready, stop and wait for the exit, through the core
/// functions and a recording sink.
#[cfg(not(target_os = "macos"))]
mod scenario {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use ion_llm_core::commands::models::delete_model;
    use ion_llm_core::commands::presets::list_presets;
    use ion_llm_core::launch_policy::{
        Decision, EngineProcess, LaunchEnd, LaunchLifecycle, LaunchView, PreparedStart, Provider,
        ServerConfig,
    };
    use ion_llm_core::{
        get_server_state, start_server, stop_server, AppState, DataRoot, EventSink, Extensions,
        IonError, IonEvent, IonResult, StartStatus,
    };

    use super::{CALL_LOG, ROOT_PREFIX, ROOT_VAR};

    const READY_LIMIT: Duration = Duration::from_secs(30);
    const EXIT_LIMIT: Duration = Duration::from_secs(20);
    const GONE_LIMIT: Duration = Duration::from_secs(10);
    /// How long the start after the refused one may find the lifecycle
    /// provider still finishing the refused start.
    const BUSY_LIMIT: Duration = Duration::from_secs(10);
    /// The extension id of the lifecycle provider the scenario registers.
    const GATE: &str = "example.lifecycle-gate";
    // These four texts are pinned in the lib by
    // commands::server::tests::the_lifecycle_harness_message_texts_are_pinned.
    const LAST_USED_FAILURE: &str = "Could not record the last started configuration";
    const MACHINE_POLICY: &str = "This computer's launch policy";
    const PORT_IN_USE: &str = "is already in use";
    const PAGES_WARNING: &str = "ion cannot use the allowed web pages";

    static PANICS: AtomicUsize = AtomicUsize::new(0);

    #[derive(Default)]
    struct RecordingSink {
        events: Mutex<Vec<IonEvent>>,
    }

    impl EventSink for RecordingSink {
        fn emit(&self, event: IonEvent) {
            self.events
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .push(event);
        }
    }

    impl RecordingSink {
        fn events(&self) -> Vec<IonEvent> {
            self.events
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .clone()
        }

        fn clear(&self) {
            self.events
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .clear();
        }

        /// Waits up to `limit` for an event `found` accepts.
        fn wait_for(&self, limit: Duration, found: impl Fn(&IonEvent) -> bool) -> bool {
            let deadline = Instant::now() + limit;
            loop {
                if self.events().iter().any(&found) {
                    return true;
                }
                if Instant::now() >= deadline {
                    return false;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }

    /// A lifecycle provider that refuses each start at attach, once the
    /// engine process exists, until `allowed` is set, and records the pid of
    /// every engine it is shown.
    #[derive(Default)]
    struct Gate {
        allowed: AtomicBool,
        pids: Mutex<Vec<u32>>,
    }

    struct GateProvider(Arc<Gate>);

    struct GateStart(Arc<Gate>);

    impl Provider for GateProvider {
        fn extension_id(&self) -> &str {
            GATE
        }

        fn surface_version(&self) -> u32 {
            3
        }
    }

    impl LaunchLifecycle for GateProvider {
        fn prepare(
            &self,
            _launch: &LaunchView,
            _deadline: Instant,
        ) -> Result<Box<dyn PreparedStart>, Decision> {
            Ok(Box::new(GateStart(Arc::clone(&self.0))))
        }
    }

    impl PreparedStart for GateStart {
        fn attach(&self, process: EngineProcess, _deadline: Instant) -> Result<(), Decision> {
            self.0
                .pids
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .push(process.pid);
            if self.0.allowed.load(Ordering::SeqCst) {
                Ok(())
            } else {
                Err(Decision::refuse("The lifecycle test refuses this start."))
            }
        }

        fn finished(self: Box<Self>, _end: LaunchEnd) {}
    }

    /// The temporary root: every folder ion or the engine could reach.
    struct Root {
        path: PathBuf,
    }

    impl Root {
        fn create() -> Result<Self, String> {
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos());
            let path =
                std::env::temp_dir().join(format!("{ROOT_PREFIX}{}-{stamp}", std::process::id()));
            #[cfg(unix)]
            let builder = {
                use std::os::unix::fs::DirBuilderExt;
                let mut builder = std::fs::DirBuilder::new();
                builder.mode(0o700);
                builder
            };
            #[cfg(not(unix))]
            let builder = std::fs::DirBuilder::new();
            builder
                .create(&path)
                .map_err(|e| format!("cannot create {}: {e}", path.display()))?;
            for dir in [
                "home",
                "config",
                "local",
                "xdg-config",
                "xdg-data",
                "xdg-state",
                "xdg-cache",
                "appdata",
                "localappdata",
                "models",
            ] {
                std::fs::create_dir(path.join(dir))
                    .map_err(|e| format!("cannot create {dir}: {e}"))?;
            }
            Ok(Self { path })
        }

        fn join(&self, part: &str) -> PathBuf {
            self.path.join(part)
        }
    }

    pub(crate) fn run() -> Result<(), String> {
        let root = Root::create()?;
        // Before any runtime or thread starts: the engine child inherits all
        // of these; this process has already taken the scenario branch.
        let env = [
            ("ION_DENY_KNOWN_FOLDERS", PathBuf::from("1")),
            // An engine option the running server takes from its environment.
            (
                "LLAMA_ARG_MMPROJ",
                root.join("models").join("projector.gguf"),
            ),
            ("ION_LIFECYCLE_PARENT", PathBuf::from("1")),
            ("ION_LIFECYCLE_ENGINE", PathBuf::from("1")),
            (ROOT_VAR, root.path.clone()),
            ("HOME", root.join("home")),
            ("USERPROFILE", root.join("home")),
            ("XDG_CONFIG_HOME", root.join("xdg-config")),
            ("XDG_DATA_HOME", root.join("xdg-data")),
            ("XDG_STATE_HOME", root.join("xdg-state")),
            ("XDG_CACHE_HOME", root.join("xdg-cache")),
            ("LOCALAPPDATA", root.join("localappdata")),
            ("APPDATA", root.join("appdata")),
        ];
        for (name, value) in env {
            std::env::set_var(name, value);
        }
        let default_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            PANICS.fetch_add(1, Ordering::SeqCst);
            default_hook(info);
        }));

        // A panic in the scenario itself still ends in the summary and the
        // kept-root message; the hook has counted it.
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| scenario(&root)))
            .unwrap_or_else(|_| Err("the scenario panicked".into()));
        let panics = PANICS.load(Ordering::SeqCst);
        let outcome = match (outcome, panics) {
            (Ok(()), 0) => Ok(()),
            (Ok(()), n) => Err(format!("{n} panic(s) during the scenario")),
            (Err(e), 0) => Err(e),
            (Err(e), n) => Err(format!("{e}\n{n} panic(s) during the scenario")),
        };
        match &outcome {
            Ok(()) => {
                if let Err(error) = std::fs::remove_dir_all(&root.path) {
                    eprintln!(
                        "lifecycle: warning: cannot remove the temporary root {}: {error}",
                        root.path.display()
                    );
                }
            }
            Err(_) => eprintln!(
                "lifecycle: the temporary root is kept at {}",
                root.path.display()
            ),
        }
        outcome
    }

    fn scenario(root: &Root) -> Result<(), String> {
        let exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
        let model = root.join("models").join("model.gguf");
        std::fs::write(&model, b"GGUF placeholder")
            .map_err(|e| format!("cannot write the model: {e}"))?;
        let draft = root.join("models").join("draft.gguf");
        std::fs::write(&draft, b"GGUF placeholder")
            .map_err(|e| format!("cannot write the draft model: {e}"))?;
        let write_settings = |extra_args: &str| {
            let settings = serde_json::json!({
                "llama_server_path": exe.to_string_lossy(),
                "extra_args": extra_args,
                // Not usable: the server starts with a warning in its log.
                "allowed_web_pages": "*",
            });
            std::fs::write(
                root.join("config").join("settings.json"),
                settings.to_string(),
            )
            .map_err(|e| format!("cannot write settings.json: {e}"))
        };
        // `--media-path` needs the user's answer; the engine here ignores it.
        write_settings(&format!(
            "--model-draft '{}' --media-path media",
            draft.display()
        ))?;
        let presets = root.join("config").join("presets.json");
        let preset = serde_json::json!({ "default_id": null, "presets": [{
            "id": PRESET, "name": "Fixture", "model_path": model.to_string_lossy(),
            "host": "127.0.0.1", "port": 8080, "created_at": 0,
        }]});
        std::fs::write(&presets, preset.to_string())
            .map_err(|e| format!("cannot write presets.json: {e}"))?;
        let data_root = DataRoot::Fixed {
            config: root.join("config"),
            local_data: root.join("local"),
        };

        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .map_err(|e| format!("cannot build the runtime: {e}"))?;
        let gate = Arc::new(Gate::default());
        let extensions =
            Extensions::none().with_lifecycle(Arc::new(GateProvider(Arc::clone(&gate))));
        let state = AppState::with_data_root(extensions, data_root);

        let refused_id = refused_start(&runtime, &state, &model, &gate)?;
        gate.allowed.store(true, Ordering::SeqCst);

        let recorder = Arc::new(RecordingSink::default());
        let sink: Arc<dyn EventSink> = recorder.clone();
        let started_at = Instant::now();
        let started_id = loop {
            match start(&runtime, &state, &sink, &model)? {
                StartStatus::Started { server_id } => break server_id,
                // The provider may still be finishing the refused start.
                StartStatus::Refused { decision }
                    if decision.transient
                        && decision.source.as_deref() == Some(GATE)
                        && started_at.elapsed() < BUSY_LIMIT =>
                {
                    println!("lifecycle: the lifecycle provider is still busy; retrying");
                    recorder.clear();
                    std::thread::sleep(Duration::from_millis(100));
                }
                StartStatus::Refused { decision } => {
                    let text = serde_json::to_string(&decision).unwrap_or_default();
                    return Err(format!("the start was refused: {text}"));
                }
                other => return Err(format!("unexpected start status {other:?}")),
            }
        };

        let ready = recorder.wait_for(READY_LIMIT, |e| {
            matches!(e, IonEvent::ServerReady(_) | IonEvent::ServerExited(_))
        });
        let ready_after = started_at.elapsed();
        let became_ready = recorder
            .events()
            .iter()
            .any(|e| matches!(e, IonEvent::ServerReady(_)));
        let answered =
            std::fs::read_to_string(&presets).map_err(|e| format!("cannot read presets.json: {e}"));
        // The running server keeps the draft it was started with, whatever
        // Settings name now, and the projector its environment names.
        let settings_changed = write_settings("");
        let deletes = [draft, root.join("models").join("projector.gguf")].map(|path| {
            runtime.block_on(delete_model(
                state.clone(),
                path.to_string_lossy().into_owned(),
                String::new(),
                false,
                None,
                None,
            ))
        });
        // Stop in every case, so no engine outlives the scenario.
        let stopped = runtime.block_on(stop_server(state.clone(), sink.clone(), None));
        let exited = recorder.wait_for(EXIT_LIMIT, |e| matches!(e, IonEvent::ServerExited(_)));
        let snapshot = runtime
            .block_on(get_server_state(state.clone()))
            .map_err(|e| format!("get_server_state: {e}"))?;
        runtime.shutdown_timeout(Duration::from_secs(5));
        if !ready || !became_ready {
            return Err(format!(
                "no server://ready within {READY_LIMIT:?}; events: {}",
                names(&recorder.events())
            ));
        }
        println!(
            "lifecycle: ready {:.2}s after the start",
            ready_after.as_secs_f64()
        );
        settings_changed?;
        let answered = answered?;
        if !answered.contains("--media-path=") {
            return Err(format!(
                "the confirmed start did not keep its answer with the preset: {answered}"
            ));
        }
        println!("lifecycle: the confirmed start kept its answer with the preset");
        for (what, delete) in ["draft model", "projector"].into_iter().zip(deletes) {
            match delete {
                Err(error) if error.to_string().contains("ion's server is running it") => {
                    println!("lifecycle: deleting the running server's {what} is refused: {error}")
                }
                other => {
                    return Err(format!(
                        "expected the delete of the running server's {what} to be refused, got {other:?}"
                    ))
                }
            }
        }
        stopped.map_err(|e| format!("stop_server failed: {e}"))?;
        if !exited {
            return Err(format!(
                "no server://exited within {EXIT_LIMIT:?} of the stop"
            ));
        }

        let events = recorder.events();
        let lifecycle: Vec<(&str, u64)> = events
            .iter()
            .filter_map(|event| match event {
                IonEvent::ServerStarted(s) => Some(("server://started", s.id)),
                IonEvent::ServerReady(s) => Some(("server://ready", s.id)),
                IonEvent::ServerStopping(s) => Some(("server://stopping", s.id)),
                IonEvent::ServerExited(e) => Some(("server://exited", e.id)),
                _ => None,
            })
            .collect();
        let id = lifecycle.first().map(|(_, id)| *id).unwrap_or(0);
        let expected: Vec<(&str, u64)> = [
            "server://started",
            "server://ready",
            "server://stopping",
            "server://exited",
        ]
        .into_iter()
        .map(|name| (name, id))
        .collect();
        if lifecycle != expected {
            return Err(format!(
                "lifecycle events {lifecycle:?}, expected {expected:?}"
            ));
        }
        println!("lifecycle: events started, ready, stopping, exited for server {id}");
        if id <= refused_id {
            return Err(format!(
                "server {id} started after the refused start's server id {refused_id}; expected a larger id"
            ));
        }
        println!("lifecycle: server {id} is above the refused start's server id {refused_id}");
        if started_id != id {
            return Err(format!(
                "StartStatus::Started carried server_id {started_id}; the server events carry {id}"
            ));
        }
        let logs: Vec<u64> = events
            .iter()
            .filter_map(|event| match event {
                IonEvent::ServerLog(line) => Some(line.server_id),
                _ => None,
            })
            .collect();
        if logs.is_empty() {
            return Err("the run sent no server://log line".into());
        }
        if let Some(other) = logs.iter().find(|&&server_id| server_id != id) {
            return Err(format!(
                "a server://log line of the run carries server_id {other}, not {id}"
            ));
        }
        println!(
            "lifecycle: StartStatus::Started and all {} server://log line(s) carry server id {id}",
            logs.len()
        );
        let phase = serde_json::to_value(&snapshot).map_err(|e| e.to_string())?["phase"].clone();
        if snapshot.id != id || phase != "stopped" {
            return Err(format!(
                "server state after the exit is id {} phase {phase}",
                snapshot.id
            ));
        }

        let pid = events
            .iter()
            .find_map(|e| match e {
                IonEvent::ServerStarted(s) => s.pid,
                _ => None,
            })
            .ok_or("server://started carried no pid")?;
        if !gone_within(pid, GONE_LIMIT) {
            return Err(format!(
                "engine pid {pid} is still running {GONE_LIMIT:?} after server://exited"
            ));
        }
        println!("lifecycle: engine pid {pid} is gone");

        let lines: Vec<&str> = events
            .iter()
            .filter_map(|e| match e {
                IonEvent::ServerLog(line) => Some(line.message.as_str()),
                _ => None,
            })
            .collect();
        if !lines.iter().any(|line| line.contains(PAGES_WARNING)) {
            return Err(format!(
                "the server log has no warning about the allowed web pages: {lines:?}"
            ));
        }
        if let Some(line) = lines.iter().find(|line| line.contains(LAST_USED_FAILURE)) {
            return Err(format!("the last-used record failed: {line}"));
        }
        let presets = std::fs::read_to_string(root.join("config").join("presets.json"))
            .map_err(|e| format!("the last-used file is missing under the temporary root: {e}"))?;
        if !presets.contains("\"last_used\"") {
            return Err("presets.json under the temporary root has no last_used record".into());
        }

        let calls = std::fs::read_to_string(root.join(CALL_LOG)).unwrap_or_default();
        let help = calls.lines().position(|call| call == "--help");
        let serve = calls.lines().position(|call| call.contains("--port"));
        match (help, serve) {
            (Some(help), Some(serve)) if help < serve => {}
            _ => {
                return Err(format!(
                    "expected a --help probe before the serve call; engine calls:\n{calls}"
                ))
            }
        }
        // Only the server's own page may read the answers.
        let limited = calls.lines().any(|call| {
            let words: Vec<&str> = call.split(' ').collect();
            let after = |option: &str| {
                let at = words.iter().position(|word| *word == option)?;
                words.get(at + 1).copied()
            };
            after("--port").is_some_and(|port| {
                after("--cors-origins") == Some(format!("http://127.0.0.1:{port}").as_str())
            })
        });
        if !limited {
            return Err(format!(
                "the engine was not limited to its own web page; engine calls:\n{calls}"
            ));
        }
        println!("lifecycle: engine calls:");
        for call in calls.lines() {
            println!("  {call}");
        }
        Ok(())
    }

    /// The saved setup the scenario starts.
    const PRESET: &str = "fixture";

    /// One start while `gate` refuses at attach, after the spawn. The refusal
    /// must leave `get_server_state`'s bytes unchanged, every preparation note
    /// it pushed must carry one allocated `server_id` with `id` null, and no
    /// engine process may survive it. Returns that server id.
    fn refused_start(
        runtime: &tokio::runtime::Runtime,
        state: &AppState,
        model: &Path,
        gate: &Gate,
    ) -> Result<u64, String> {
        let state_bytes = || -> Result<String, String> {
            let snapshot = runtime
                .block_on(get_server_state(state.clone()))
                .map_err(|e| format!("get_server_state: {e}"))?;
            serde_json::to_string(&snapshot).map_err(|e| e.to_string())
        };
        let before = state_bytes()?;
        let recorder = Arc::new(RecordingSink::default());
        let sink: Arc<dyn EventSink> = recorder.clone();
        match start(runtime, state, &sink, model)? {
            StartStatus::Refused { decision }
                if decision.source.as_deref() == Some(GATE) && !decision.transient => {}
            other => {
                return Err(format!(
                    "expected the lifecycle provider's refusal, got {other:?}"
                ))
            }
        }
        let after = state_bytes()?;
        let kept = list_presets(state.clone());
        let kept = runtime.block_on(kept).map_err(|e| e.to_string())?;
        let kept = serde_json::to_string(&kept).map_err(|e| e.to_string())?;
        if kept.contains("options_confirmed") {
            return Err(format!("a refused start kept an answer: {kept}"));
        }
        if after != before {
            return Err(format!(
                "get_server_state changed across the refused start:\n  before {before}\n  after  {after}"
            ));
        }
        let mut notes = Vec::new();
        for event in recorder.events() {
            match event {
                IonEvent::ServerLog(line) => {
                    notes.push(serde_json::to_value(&line).map_err(|e| e.to_string())?)
                }
                other => return Err(format!("the refused start sent {}", other.name())),
            }
        }
        let server_id = notes
            .first()
            .ok_or("the refused start pushed no preparation note")?["server_id"]
            .as_u64()
            .ok_or_else(|| format!("a preparation note without a server_id: {}", notes[0]))?;
        if let Some(note) = notes
            .iter()
            .find(|note| !note["id"].is_null() || note["server_id"] != server_id)
        {
            return Err(format!(
                "a preparation note of the refused start is not id null and server_id {server_id}: {note}"
            ));
        }
        let pids = gate.pids.lock().unwrap_or_else(|p| p.into_inner()).clone();
        let [pid] = pids[..] else {
            return Err(format!(
                "expected the one engine pid the refusing provider saw, got {pids:?}"
            ));
        };
        if !gone_within(pid, GONE_LIMIT) {
            return Err(format!(
                "engine pid {pid} is still running {GONE_LIMIT:?} after the refused start"
            ));
        }
        println!(
            "lifecycle: refused start: server id {server_id} on {} note(s), server state unchanged, engine pid {pid} is gone",
            notes.len()
        );
        Ok(server_id)
    }

    /// One start on a free loopback port, retried once with a new port when
    /// another process takes the port first. Settings turn on an option that
    /// needs the user's answer, and the preset has none, so each start asks
    /// before it is confirmed. A refusal by this computer's machine launch
    /// policy is an environment failure.
    fn start(
        runtime: &tokio::runtime::Runtime,
        state: &AppState,
        sink: &Arc<dyn EventSink>,
        model: &Path,
    ) -> Result<StartStatus, String> {
        let mut retried = false;
        loop {
            let port = free_port()?;
            let config = server_config(model, port)?;
            let begin = |confirmed| -> IonResult<StartStatus> {
                runtime.block_on(start_server(
                    state.clone(),
                    sink.clone(),
                    config.clone(),
                    confirmed,
                    Some(PRESET.into()),
                ))
            };
            match begin(None) {
                Ok(StartStatus::ConfirmOptions(_)) => {}
                other => return Err(format!("the start did not ask first: {other:?}")),
            }
            match begin(Some(true)) {
                Ok(StartStatus::Refused { decision })
                    if decision.headline.starts_with(MACHINE_POLICY) =>
                {
                    let text = serde_json::to_string(&decision).unwrap_or_default();
                    return Err(format!("environment failure: this computer's machine launch policy refused the start: {text}"));
                }
                Ok(status) => {
                    let outcome = serde_json::to_value(&status).map_err(|e| e.to_string())?;
                    println!(
                        "lifecycle: start on 127.0.0.1:{port}{}: {}",
                        if retried {
                            " (after one port retry)"
                        } else {
                            ""
                        },
                        outcome["status"]
                    );
                    return Ok(status);
                }
                Err(error) if port_taken(&error) && !retried => {
                    println!("lifecycle: port {port} was taken; retrying once with a new port");
                    retried = true;
                }
                Err(error) => return Err(format!("start_server failed: {error}")),
            }
        }
    }

    fn server_config(model: &Path, port: u16) -> Result<ServerConfig, String> {
        serde_json::from_value(serde_json::json!({
            "model_path": model.to_string_lossy(),
            "host": "127.0.0.1",
            "port": port,
        }))
        .map_err(|e| format!("server config: {e}"))
    }

    /// A loopback port that was free a moment ago.
    fn free_port() -> Result<u16, String> {
        let listener = std::net::TcpListener::bind("127.0.0.1:0")
            .map_err(|e| format!("cannot bind a port: {e}"))?;
        listener
            .local_addr()
            .map(|a| a.port())
            .map_err(|e| e.to_string())
    }

    /// Start's port-in-use conflict: a `conflict` failure with the
    /// port-in-use message.
    fn port_taken(error: &IonError) -> bool {
        match error {
            IonError::Failure(failure) => {
                serde_json::to_value(failure.code).ok() == Some(serde_json::json!("conflict"))
                    && failure.message.contains(PORT_IN_USE)
            }
            _ => false,
        }
    }

    fn names(events: &[IonEvent]) -> String {
        events
            .iter()
            .map(IonEvent::name)
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn gone_within(pid: u32, limit: Duration) -> bool {
        let deadline = Instant::now() + limit;
        loop {
            if !alive(pid) {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    #[cfg(windows)]
    fn alive(pid: u32) -> bool {
        use windows_sys::Win32::Foundation::{CloseHandle, STILL_ACTIVE};
        use windows_sys::Win32::System::Threading::{
            GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
        };
        // SAFETY: OpenProcess has no preconditions; a null handle means no such process.
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if handle.is_null() {
            return false;
        }
        let mut code = 0u32;
        // SAFETY: `handle` is a valid process handle opened above, closed once below.
        let queried = unsafe { GetExitCodeProcess(handle, &mut code) };
        // SAFETY: as above.
        unsafe { CloseHandle(handle) };
        queried != 0 && code == STILL_ACTIVE as u32
    }

    #[cfg(unix)]
    fn alive(pid: u32) -> bool {
        // SAFETY: signal 0 only checks that the process exists.
        let result = unsafe { libc::kill(pid as libc::pid_t, 0) };
        result == 0 || std::io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH)
    }
}
