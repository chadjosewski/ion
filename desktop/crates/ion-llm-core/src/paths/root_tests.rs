//! The data-root seam: `KnownFolders` matches the lookups it replaced, routed
//! storage runs with known-folder lookups denied, and a denied lookup panics.
//! In-process tests never set the deny variable; only the children below do.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use crate::commands::models::test_dirs::TempDir;
use crate::paths::DataRoot;

const DENY: &str = "ION_DENY_KNOWN_FOLDERS";
const CHILD_DIR: &str = "ION_DATA_ROOT_TEST_DIR";
const LOOKUP: &str = "ION_DATA_ROOT_TEST_LOOKUP";
const DENIED_MESSAGE: &str = "ion-llm: known-folder lookup denied (ION_DENY_KNOWN_FOLDERS=1)";

/// A `Fixed` root in a new temporary folder: `config/` and `local/` below it.
pub(crate) fn temp_root(tag: &str) -> (TempDir, DataRoot) {
    let dir = TempDir::new(tag);
    let root = fixed(dir.path());
    (dir, root)
}

/// The `Fixed` root `temp_root` makes, for a folder a test already has.
pub(crate) fn fixed(dir: &Path) -> DataRoot {
    DataRoot::Fixed {
        config: dir.join("config"),
        local_data: dir.join("local"),
    }
}

/// Runs the test `name` (its full path below the crate) alone in a child
/// process of this test binary, so it can hold the process-wide storage
/// mutex without stalling tests that run beside it. True inside that child,
/// where the test body runs; false in the parent once the child passed. A
/// child still running after `ISOLATED_LIMIT` is killed and the test fails.
pub(crate) fn isolated(name: &str) -> bool {
    isolated_within(name, ISOLATED_LIMIT)
}

const ISOLATED: &str = "ION_ISOLATED_TEST";
const ISOLATED_LIMIT: Duration = Duration::from_secs(120);

fn isolated_within(name: &str, limit: Duration) -> bool {
    if std::env::var(ISOLATED).as_deref() == Ok(name) {
        return true;
    }
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args(["--exact", name, "--nocapture", "--test-threads=1"])
        .env(ISOLATED, name)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    crate::process::hide_console(&mut command);
    let _forks = crate::commands::server::FORKS.blocking_read();
    let mut child = command.spawn().unwrap();
    let drain = |mut pipe: Box<dyn Read + Send>| {
        std::thread::spawn(move || {
            let mut text = Vec::new();
            let _ = pipe.read_to_end(&mut text);
            String::from_utf8_lossy(&text).into_owned()
        })
    };
    let stdout = drain(Box::new(child.stdout.take().unwrap()));
    let stderr = drain(Box::new(child.stderr.take().unwrap()));
    let deadline = Instant::now() + limit;
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break Some(status);
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    let (text, errors) = (stdout.join().unwrap(), stderr.join().unwrap());
    let Some(status) = status else {
        panic!("{name} was still running after {limit:?} and was stopped\n{text}{errors}");
    };
    assert!(
        status.success() && text.contains("1 passed"),
        "{text}{errors}"
    );
    false
}

/// An isolated test whose child hangs fails within its limit, and the child
/// is stopped, rather than holding up the whole run.
#[test]
fn an_isolated_test_whose_child_hangs_fails_in_time() {
    let started = Instant::now();
    let outcome = std::panic::catch_unwind(|| {
        isolated_within(
            "paths::root_tests::isolated_child_that_hangs",
            Duration::from_secs(1),
        )
    });
    assert!(outcome.is_err(), "the hung child's test failed");
    assert!(started.elapsed() < Duration::from_secs(15));
}

/// The child half of `an_isolated_test_whose_child_hangs_fails_in_time`:
/// it hangs only in that child.
#[test]
fn isolated_child_that_hangs() {
    if std::env::var(ISOLATED).as_deref() == Ok("paths::root_tests::isolated_child_that_hangs") {
        std::thread::sleep(Duration::from_secs(20));
    }
}

/// Work that holds what `take` returns until it is released or dropped, as
/// a read of a share that stopped answering holds a lock.
pub(crate) struct Stalled {
    release: std::sync::mpsc::Sender<()>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Stalled {
    /// Starts the work and returns once it holds what `take` returned.
    pub(crate) fn holding<G>(take: impl FnOnce() -> G + Send + 'static) -> Self {
        let (held_tx, held) = std::sync::mpsc::channel();
        let (release, wait) = std::sync::mpsc::channel::<()>();
        let thread = std::thread::spawn(move || {
            let _held = take();
            held_tx.send(()).unwrap();
            let _ = wait.recv();
        });
        held.recv().expect("the stalled work holds its lock");
        Self {
            release,
            thread: Some(thread),
        }
    }

    /// Lets the work return, and waits until it let go.
    pub(crate) fn release(mut self) {
        self.finish();
    }

    fn finish(&mut self) {
        let _ = self.release.send(());
        if let Some(thread) = self.thread.take() {
            thread.join().unwrap();
        }
    }
}

impl Drop for Stalled {
    fn drop(&mut self) {
        self.finish();
    }
}

/// Every file below `dir`, as sorted relative paths with `/` separators.
pub(crate) fn files(dir: &Path) -> Vec<String> {
    fn walk(base: &Path, dir: &Path, out: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(base, &path, out);
            } else {
                let relative = path.strip_prefix(base).unwrap();
                let parts: Vec<_> = relative.iter().map(|part| part.to_string_lossy()).collect();
                out.push(parts.join("/"));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

#[test]
fn known_folders_equal_the_previous_lookups() {
    let config = dirs::config_dir().map(|p| p.join("com.ion-llm.app"));
    #[cfg(windows)]
    let local = dirs::config_local_dir().map(|p| p.join("com.ion-llm.app"));
    #[cfg(not(windows))]
    let local = dirs::data_local_dir().map(|p| p.join("com.ion-llm.app"));
    assert_eq!(DataRoot::KnownFolders.config_dir().ok(), config);
    assert_eq!(DataRoot::KnownFolders.local_data_dir().ok(), local);
    for path in [config.unwrap(), local.unwrap()] {
        assert!(path.is_absolute(), "{}", path.display());
        assert!(path.ends_with("com.ion-llm.app"), "{}", path.display());
    }
}

/// Runs `test` alone in a child with the deny variable set, `dir` passed and
/// `lookup` as the lookup selector, waiting at most 30 seconds. A timed-out
/// child is killed and reaped.
fn denied_child(test: &str, dir: &Path, lookup: &str) -> (ExitStatus, String) {
    let _forks = crate::commands::server::FORKS.blocking_read();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test, "--nocapture", "--test-threads", "1"])
        .env(DENY, "1")
        .env(CHILD_DIR, dir)
        .env(LOOKUP, lookup)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stderr = child.stderr.take().unwrap();
    let reader = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = stderr.read_to_string(&mut text);
        text
    });
    let deadline = Instant::now() + Duration::from_secs(30);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("{test} timed out");
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    (status, reader.join().unwrap())
}

/// The child half of `routed_storage_runs_with_known_folders_denied`: storage
/// reached through a `Fixed` root, in a process where any known-folder lookup
/// panics. Without the parent's variable it does nothing.
#[test]
fn routed_storage_child() {
    let Some(dir) = std::env::var_os(CHILD_DIR).map(PathBuf::from) else {
        return;
    };
    assert_eq!(
        std::env::var_os(DENY).as_deref(),
        Some(std::ffi::OsStr::new("1"))
    );
    let state = crate::AppState::with_data_root(crate::Extensions::none(), fixed(&dir));
    let root = &state.data_root;
    assert!(crate::paths::configured(root).unwrap().is_none());
    assert_eq!(
        crate::paths::settings_path(root).unwrap(),
        dir.join("config").join("settings.json")
    );
    let settings = crate::commands::settings::get_settings_sync(root).unwrap();
    assert!(settings.llama_server_path.is_none());
    let config = crate::launch_policy::LaunchView::for_test().config;
    crate::commands::presets::record_last_used(root, &config, None).unwrap();
    assert!(crate::commands::presets::list_presets_readonly(root)
        .unwrap()
        .last_used
        .is_some());
    assert_eq!(
        crate::commands::settings::autostart_bound_preset_id(root).unwrap(),
        None
    );
    #[cfg(any(windows, target_os = "linux"))]
    {
        let key = crate::engine_key::ensure_key(root).unwrap();
        assert_eq!(key, dir.join("local").join("engine.key"));
        assert!(crate::engine_key::read_existing_key(root)
            .unwrap()
            .is_some());
        let mut remote = config.clone();
        remote.host = "0.0.0.0".into();
        assert_eq!(
            crate::net::validate_launch(root, &remote, true).unwrap(),
            crate::net::GuardDecision::Allowed
        );
    }
    // The MLX environment default reads only the home directory (hosted
    // macOS runners only).
    #[cfg(target_os = "macos")]
    assert!(crate::engine::mlx::try_venv_dir(root).is_ok());
    // The key folder is created first, with its owner-only permissions.
    std::fs::create_dir_all(root.local_data_dir().unwrap()).unwrap();
    let stop = crate::launch_policy::stop_record::PolicyStop {
        version: 1,
        fingerprint: "00ff".into(),
        stopped_at: "2026-11-13T10:00:00Z".into(),
        reason: crate::launch_policy::StopReason::new("Example stop."),
    };
    let record = crate::launch_policy::stop_record::record_path(root).unwrap();
    crate::launch_policy::stop_record::write_at(&record, &stop).unwrap();
    std::fs::write(dir.join("child-done"), b"").unwrap();
}

#[test]
fn routed_storage_runs_with_known_folders_denied() {
    let dir = TempDir::new("denied-routes");
    let (status, stderr) = denied_child(
        "paths::root_tests::routed_storage_child",
        dir.path(),
        "none",
    );
    assert!(status.success(), "{stderr}");
    assert!(
        dir.path().join("child-done").exists(),
        "the child ran its fixture"
    );
    let mut expected = vec![
        "child-done",
        "config/presets.json",
        "config/presets.lock",
        "local/policy-stop.json",
    ];
    if cfg!(any(windows, target_os = "linux")) {
        expected.push("local/engine.key");
    }
    expected.sort();
    assert_eq!(files(dir.path()), expected);
}

/// The child half of the denied-lookup tests: one known-folder lookup, chosen
/// by the parent's selector (`config`, `local` or `log`).
#[test]
fn known_folders_denied_child() {
    if std::env::var_os(CHILD_DIR).is_none() {
        return;
    }
    match std::env::var(LOOKUP).as_deref() {
        Ok("config") => drop(DataRoot::KnownFolders.config_dir()),
        Ok("local") => drop(DataRoot::KnownFolders.local_data_dir()),
        Ok("log") => drop(crate::logging::default_log_dir()),
        other => panic!("unknown lookup selector {other:?}"),
    }
    std::process::exit(0);
}

/// The `lookup` child dies with the fixed message and leaves nothing behind.
fn assert_lookup_denied(lookup: &str) {
    let dir = TempDir::new(&format!("denied-{lookup}"));
    let (status, stderr) = denied_child(
        "paths::root_tests::known_folders_denied_child",
        dir.path(),
        lookup,
    );
    assert!(!status.success(), "the {lookup} lookup returned: {stderr}");
    assert!(stderr.contains(DENIED_MESSAGE), "{stderr}");
    assert!(files(dir.path()).is_empty());
}

#[test]
fn a_config_folder_lookup_panics_when_denied() {
    assert_lookup_denied("config");
}

#[test]
fn a_local_data_folder_lookup_panics_when_denied() {
    assert_lookup_denied("local");
}

#[test]
fn a_log_folder_lookup_panics_when_denied() {
    assert_lookup_denied("log");
}
