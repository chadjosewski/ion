//! Cross-process store locks (SDD-03 FR-1). A writer of settings.json or
//! presets.json holds an exclusive lock on `settings.lock` or `presets.lock`
//! in the data root's config folder across its whole read-modify-write, so
//! two processes on one data folder never lose a write. The files sit beside
//! paths.json, not beside a relocated store: resolving the store is part of
//! the read-modify-write, and a path change must not move the lock.
//! `models.lock` is held the same way while a downloaded model version
//! replaces the installed one, or such a switch is recovered; here it is on a
//! local disk even when the models folder is not.
//!
//! Order: the in-process STORAGE mutex, then `settings.lock`, then
//! `presets.lock`. Only a path change holds both, and nothing holds
//! `models.lock` together with another. The files are never
//! deleted; a lock ends when its guard drops or its process exits.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

use super::DataRoot;
use crate::{IonError, IonResult};

/// How long a writer waits for another process's write before it refuses.
const WAIT: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_millis(5);

#[derive(Clone, Copy, Debug)]
pub(crate) enum Store {
    Settings,
    Presets,
    Models,
}

impl Store {
    fn file_name(self) -> &'static str {
        match self {
            Self::Settings => "settings.lock",
            Self::Presets => "presets.lock",
            Self::Models => "models.lock",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Settings => "settings",
            Self::Presets => "presets",
            Self::Models => "models",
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
///
/// The wait happens under that mutex, so this process's other storage users
/// queue behind it: up to ten seconds per lock, twenty in a path change. Taking
/// the file lock first would instead rely on two handles of one process
/// excluding each other, which some network filesystems do not guarantee.
pub(crate) fn lock_store(root: &DataRoot, store: Store) -> IonResult<StoreLock> {
    let dir = root.config_dir()?;
    let path = dir.join(store.file_name());
    // A folder ion cannot create names the lock file it was for, so the
    // message asks the user to check the folder itself, not its parent.
    fs::create_dir_all(&dir).map_err(|e| {
        if lock_unavailable(&e) {
            lock_error(&path, e)
        } else {
            IonError::io(&dir, e)
        }
    })?;
    lock_at(&path, store, WAIT)
}

fn lock_at(path: &Path, store: Store, wait: Duration) -> IonResult<StoreLock> {
    let file = open_lock_file(path).map_err(|e| lock_error(path, e))?;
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
                return Err(IonError::conflict(format!(
                    "Another ion process is still changing the {}. Wait for it to finish, then try again.",
                    store.label()
                )))
            }
            Err(TryLockError::Error(e)) => return Err(lock_error(path, e)),
        }
    }
}

/// A folder the user cannot write to, or a filesystem without file locks, is
/// an environment precondition (`dependency`, as for an unreadable engine.key);
/// any other failure is the usual io error.
fn lock_error(path: &Path, error: io::Error) -> IonError {
    if !lock_unavailable(&error) {
        return IonError::io(path, error);
    }
    let folder = path.parent().unwrap_or(path);
    IonError::dependency(format!(
        "ion cannot lock {}: {error}. Settings and presets need a local folder that supports file locks and that you can write to. Check {}, then try again.",
        path.display(),
        folder.display()
    ))
    .with_details(serde_json::Map::from_iter([(
        "path".into(),
        serde_json::Value::String(path.to_string_lossy().into_owned()),
    )]))
}

fn lock_unavailable(error: &io::Error) -> bool {
    if matches!(
        error.kind(),
        io::ErrorKind::PermissionDenied | io::ErrorKind::Unsupported
    ) {
        return true;
    }
    #[cfg(unix)]
    {
        // ENOTSUP and EOPNOTSUPP are one value on Linux and two on macOS.
        error
            .raw_os_error()
            .is_some_and(|code| [libc::ENOTSUP, libc::EOPNOTSUPP, libc::ENOLCK].contains(&code))
    }
    // ERROR_INVALID_FUNCTION and ERROR_NOT_SUPPORTED: a file system without
    // byte-range locks.
    #[cfg(windows)]
    {
        matches!(error.raw_os_error(), Some(1 | 50))
    }
}

/// Opens or creates the empty lock file. A FIFO or device cannot block the
/// open, and the opened handle must be a regular file. Windows refuses to open
/// a folder for writing, so that refusal is reported as the wrong file type,
/// not as missing write permission.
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
    let file = options.open(path).map_err(|error| {
        let not_a_file = fs::symlink_metadata(path).is_ok_and(|metadata| !metadata.is_file());
        if error.kind() == io::ErrorKind::PermissionDenied && not_a_file {
            super::not_regular()
        } else {
            error
        }
    })?;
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

    use super::{lock_at, lock_error, lock_store, Store};
    use crate::commands::models::test_dirs::TempDir;
    use crate::paths::root_tests::{files, fixed};
    use crate::paths::DataRoot;

    const HOLDER_DIR: &str = "ION_STORE_LOCK_HOLDER_DIR";

    fn lock_path(root: &DataRoot, store: Store) -> std::path::PathBuf {
        root.config_dir().unwrap().join(store.file_name())
    }

    fn code(error: crate::IonError) -> String {
        serde_json::to_value(error).unwrap()["error"]["code"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    /// A spawned test child. Dropping it kills and reaps the child, so a
    /// failed assertion leaves no process behind.
    pub(crate) struct Spawned(pub(crate) Child);

    impl Drop for Spawned {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// Runs `test` alone in a child of this test binary with known-folder
    /// lookups denied and `env` set. Stderr is piped for `finish_child`.
    pub(crate) fn spawn_child(test: &str, env: &[(&str, &OsStr)]) -> Spawned {
        let _forks = crate::commands::server::FORKS.blocking_read();
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args(["--exact", test, "--nocapture", "--test-threads", "1"])
            .env("ION_DENY_KNOWN_FOLDERS", "1")
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        for (key, value) in env {
            command.env(key, value);
        }
        Spawned(command.spawn().unwrap())
    }

    /// Waits at most `limit` for `child`; a timed-out child is killed and reaped.
    pub(crate) fn finish_child(
        mut child: Spawned,
        test: &str,
        limit: Duration,
    ) -> (ExitStatus, String) {
        let mut stderr = child.0.stderr.take().unwrap();
        let reader = std::thread::spawn(move || {
            let mut text = String::new();
            let _ = stderr.read_to_string(&mut text);
            text
        });
        let deadline = Instant::now() + limit;
        let status = loop {
            if let Some(status) = child.0.try_wait().unwrap() {
                break status;
            }
            if Instant::now() >= deadline {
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
        // A child another test is spawning may still share the handle until
        // it starts its program, so the reacquire waits like a writer.
        drop(lock_at(&path, Store::Settings, Duration::from_secs(10)).unwrap());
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

    fn assert_needs_a_lockable_folder(error: crate::IonError) {
        let value = serde_json::to_value(error).unwrap();
        assert_eq!(value["error"]["code"], "dependency.missing");
        assert_eq!(value["error"]["retryable"], false);
        let message = value["error"]["message"].as_str().unwrap();
        assert!(message.contains("supports file locks"), "{message}");
        assert!(message.contains("can write to"), "{message}");
    }

    /// Root ignores read-only modes, so the permission tests have nothing to
    /// refuse there.
    fn running_as_root() -> bool {
        #[cfg(unix)]
        {
            // SAFETY: geteuid has no preconditions and cannot fail.
            unsafe { libc::geteuid() == 0 }
        }
        #[cfg(not(unix))]
        {
            false
        }
    }

    #[test]
    fn a_lock_file_the_user_cannot_write_needs_a_writable_folder() {
        if running_as_root() {
            eprintln!("skipped: root ignores read-only files");
            return;
        }
        let dir = TempDir::new("store-lock-readonly");
        let root = fixed(dir.path());
        let path = lock_path(&root, Store::Settings);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"").unwrap();
        let mut permissions = std::fs::metadata(&path).unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&path, permissions.clone()).unwrap();
        let result = lock_store(&root, Store::Settings);
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        std::fs::set_permissions(&path, permissions).unwrap();
        assert_needs_a_lockable_folder(result.err().unwrap());
    }

    /// A config folder without write permission refuses the new lock file.
    #[cfg(unix)]
    #[test]
    fn a_config_folder_the_user_cannot_write_needs_a_writable_folder() {
        use std::os::unix::fs::PermissionsExt;
        if running_as_root() {
            eprintln!("skipped: root ignores read-only folders");
            return;
        }
        let dir = TempDir::new("store-lock-readonly-folder");
        let root = fixed(dir.path());
        let config = root.config_dir().unwrap();
        std::fs::create_dir_all(&config).unwrap();
        std::fs::set_permissions(&config, std::fs::Permissions::from_mode(0o500)).unwrap();
        let result = lock_store(&root, Store::Presets);
        std::fs::set_permissions(&config, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert_needs_a_lockable_folder(result.err().unwrap());
        assert!(files(dir.path()).is_empty());
    }

    #[test]
    fn a_filesystem_without_locks_needs_a_local_folder() {
        let path = Path::new("settings.lock");
        assert_needs_a_lockable_folder(lock_error(
            path,
            std::io::Error::from(std::io::ErrorKind::Unsupported),
        ));
        // ENOTSUP and EOPNOTSUPP differ on macOS, so each is checked.
        #[cfg(unix)]
        let codes = [libc::ENOTSUP, libc::EOPNOTSUPP, libc::ENOLCK];
        #[cfg(windows)]
        let codes = [1, 50];
        for raw in codes {
            assert_needs_a_lockable_folder(lock_error(
                path,
                std::io::Error::from_raw_os_error(raw),
            ));
        }
        // Any other failure keeps the io error's classification.
        let other = lock_error(path, std::io::Error::other("disk failure"));
        assert_eq!(code(other), "internal");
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
            if let Some(status) = child.0.try_wait().unwrap() {
                panic!("{CHILD} exited early: {status}");
            }
            if Instant::now() >= deadline {
                panic!("{CHILD} never took the lock");
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let path = lock_path(&root, Store::Presets);
        let refused = lock_at(&path, Store::Presets, Duration::from_millis(100))
            .err()
            .unwrap();
        assert_eq!(code(refused), "conflict");
        child.0.kill().unwrap();
        child.0.wait().unwrap();
        drop(lock_at(&path, Store::Presets, Duration::from_secs(10)).unwrap());
    }
}
