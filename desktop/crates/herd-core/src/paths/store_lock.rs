//! Cross-process store locks (SDD-03 FR-1). A writer of settings.json or
//! presets.json holds an exclusive lock on `settings.lock` or `presets.lock`
//! in the data root's config folder across its whole read-modify-write, so
//! two processes on one data folder never lose a write. The files sit beside
//! paths.json, not beside a relocated store: resolving the store is part of
//! the read-modify-write, and a path change must not move the lock.
//!
//! Order: the in-process STORAGE mutex, then `settings.lock`, then
//! `presets.lock`. Only a path change holds both. The files are never
//! deleted; a lock ends when its guard drops or its process exits.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

use super::DataRoot;
use crate::{HerdError, HerdResult};

/// How long a writer waits for another process's write before it refuses.
const WAIT: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_millis(5);

#[derive(Clone, Copy, Debug)]
pub(crate) enum Store {
    Settings,
    Presets,
}

impl Store {
    fn file_name(self) -> &'static str {
        match self {
            Self::Settings => "settings.lock",
            Self::Presets => "presets.lock",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Settings => "settings",
            Self::Presets => "presets",
        }
    }
}

/// Held for one read-modify-write; dropping it releases the lock.
#[must_use]
pub(crate) struct StoreLock {
    _file: File,
}

/// Times another process held a lock this process waited for (test evidence).
#[cfg(test)]
pub(crate) static WAITS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Locks `store` for one read-modify-write, waiting at most ten seconds for
/// another process. The caller holds the storage mutex.
pub(crate) fn lock_store(root: &DataRoot, store: Store) -> HerdResult<StoreLock> {
    let dir = root.config_dir()?;
    fs::create_dir_all(&dir).map_err(|e| HerdError::io(&dir, e))?;
    lock_at(&dir.join(store.file_name()), store, WAIT)
}

fn lock_at(path: &Path, store: Store, wait: Duration) -> HerdResult<StoreLock> {
    let file = open_lock_file(path).map_err(|e| HerdError::io(path, e))?;
    let deadline = Instant::now() + wait;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(StoreLock { _file: file }),
            Err(TryLockError::WouldBlock) if Instant::now() < deadline => {
                #[cfg(test)]
                WAITS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                std::thread::sleep(POLL);
            }
            Err(TryLockError::WouldBlock) => {
                return Err(HerdError::conflict(format!(
                    "Another Herd process is still changing the {}. Wait for it to finish, then try again.",
                    store.label()
                )))
            }
            Err(TryLockError::Error(e)) => return Err(HerdError::io(path, e)),
        }
    }
}

/// Opens or creates the empty lock file. A FIFO or device cannot block the
/// open, and the opened handle must be a regular file.
fn open_lock_file(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options
            .mode(0o600)
            .custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY);
    }
    let file = options.open(path)?;
    if !file.metadata()?.is_file() {
        return Err(super::not_regular());
    }
    Ok(file)
}

#[cfg(test)]
pub(crate) mod tests {
    use std::ffi::OsStr;
    use std::io::Read;
    use std::path::Path;
    use std::process::{Child, Command, ExitStatus, Stdio};
    use std::time::{Duration, Instant};

    use super::{lock_at, lock_store, Store};
    use crate::commands::models::test_dirs::TempDir;
    use crate::paths::root_tests::{files, fixed};
    use crate::paths::DataRoot;

    const HOLDER_DIR: &str = "HERD_STORE_LOCK_HOLDER_DIR";

    fn lock_path(root: &DataRoot, store: Store) -> std::path::PathBuf {
        root.config_dir().unwrap().join(store.file_name())
    }

    fn code(error: crate::HerdError) -> String {
        serde_json::to_value(error).unwrap()["error"]["code"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    /// Runs `test` alone in a child of this test binary with known-folder
    /// lookups denied and `env` set. Stderr is piped for `finish_child`.
    pub(crate) fn spawn_child(test: &str, env: &[(&str, &OsStr)]) -> Child {
        let _forks = crate::commands::server::FORKS.blocking_read();
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args(["--exact", test, "--nocapture", "--test-threads", "1"])
            .env("HERD_DENY_KNOWN_FOLDERS", "1")
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        for (key, value) in env {
            command.env(key, value);
        }
        command.spawn().unwrap()
    }

    /// Waits at most `limit` for `child`; a timed-out child is killed and reaped.
    pub(crate) fn finish_child(
        mut child: Child,
        test: &str,
        limit: Duration,
    ) -> (ExitStatus, String) {
        let mut stderr = child.stderr.take().unwrap();
        let reader = std::thread::spawn(move || {
            let mut text = String::new();
            let _ = stderr.read_to_string(&mut text);
            text
        });
        let deadline = Instant::now() + limit;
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

    /// Waits at most 30 seconds for `path` to exist.
    pub(crate) fn wait_for(path: &Path) {
        let deadline = Instant::now() + Duration::from_secs(30);
        while !path.exists() {
            assert!(
                Instant::now() < deadline,
                "{} never appeared",
                path.display()
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_store_lock_lives_in_the_config_folder_and_ends_when_dropped() {
        let dir = TempDir::new("store-lock-basic");
        let root = fixed(dir.path());
        let held = lock_store(&root, Store::Settings).unwrap();
        let path = lock_path(&root, Store::Settings);
        assert_eq!(path, dir.path().join("config").join("settings.lock"));
        assert_eq!(files(dir.path()), ["config/settings.lock"]);
        // Another handle, as another process would open it, is refused.
        let refused = lock_at(&path, Store::Settings, Duration::from_millis(50))
            .err()
            .unwrap();
        assert_eq!(code(refused), "conflict");
        // The presets lock is a separate file.
        drop(lock_store(&root, Store::Presets).unwrap());
        drop(held);
        drop(lock_at(&path, Store::Settings, Duration::ZERO).unwrap());
        assert_eq!(
            files(dir.path()),
            ["config/presets.lock", "config/settings.lock"]
        );
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 0);
    }

    #[test]
    fn a_waiting_writer_proceeds_once_the_holder_lets_go() {
        let dir = TempDir::new("store-lock-wait");
        let root = fixed(dir.path());
        let path = lock_path(&root, Store::Presets);
        let held = lock_store(&root, Store::Presets).unwrap();
        let started = Instant::now();
        let release = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            drop(held);
        });
        drop(lock_at(&path, Store::Presets, Duration::from_secs(10)).unwrap());
        assert!(started.elapsed() >= Duration::from_millis(150));
        release.join().unwrap();
    }

    #[test]
    fn a_lock_path_that_is_not_a_regular_file_is_refused() {
        let dir = TempDir::new("store-lock-directory");
        let root = fixed(dir.path());
        let path = lock_path(&root, Store::Presets);
        std::fs::create_dir_all(&path).unwrap();
        let error = lock_store(&root, Store::Presets).err().unwrap();
        assert_eq!(code(error), "internal");
        assert!(path.is_dir());
    }

    /// The child half of `a_killed_holder_releases_its_lock`: takes the
    /// presets lock, says so and waits to be killed. Without the parent's
    /// variable it does nothing.
    #[test]
    fn lock_holder_child() {
        let Some(dir) = std::env::var_os(HOLDER_DIR).map(std::path::PathBuf::from) else {
            return;
        };
        let _held = lock_store(&fixed(&dir), Store::Presets).unwrap();
        std::fs::write(dir.join("holding"), b"").unwrap();
        std::thread::sleep(Duration::from_secs(60));
    }

    #[test]
    fn a_killed_holder_releases_its_lock() {
        const CHILD: &str = "paths::store_lock::tests::lock_holder_child";
        let dir = TempDir::new("store-lock-holder");
        let root = fixed(dir.path());
        let mut child = spawn_child(CHILD, &[(HOLDER_DIR, dir.path().as_os_str())]);
        let holding = dir.path().join("holding");
        let deadline = Instant::now() + Duration::from_secs(30);
        while !holding.exists() {
            if let Some(status) = child.try_wait().unwrap() {
                panic!("{CHILD} exited early: {status}");
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                panic!("{CHILD} never took the lock");
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let path = lock_path(&root, Store::Presets);
        let refused = lock_at(&path, Store::Presets, Duration::from_millis(100))
            .err()
            .unwrap();
        assert_eq!(code(refused), "conflict");
        child.kill().unwrap();
        child.wait().unwrap();
        drop(lock_at(&path, Store::Presets, Duration::from_secs(10)).unwrap());
    }
}
