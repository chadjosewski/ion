//! Exclusive quarantine and publication for stores with confirmed decode failures.

use chrono::{NaiveDateTime, Utc};
use std::ffi::{OsStr, OsString};
use std::fs::{self, Metadata, OpenOptions, Permissions};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use super::{regular_file, regular_read_options};
use crate::{HerdError, HerdResult};

const ARCHIVE_SUFFIX: &str = ".corrupt-";
const TIMESTAMP_FORMAT: &str = "%Y%m%dT%H%M%SZ";

/// The caller holds the storage mutex. The byte check also catches some
/// external writes, but this pair of renames is not a cross-process transaction.
pub(crate) fn recover_at(path: &Path, observed: &[u8], replacement: &[u8]) -> HerdResult<PathBuf> {
    let timestamp = Utc::now().format(TIMESTAMP_FORMAT).to_string();
    recover_with(path, observed, replacement, &timestamp, rename_noreplace)
}

/// List archive candidates by exact filename and type without following a
/// sibling symlink. The name alone does not establish the file's provenance.
pub(crate) fn archives_at(path: &Path) -> HerdResult<Vec<PathBuf>> {
    let (parent, leaf) = parent_and_leaf(path)?;
    let prefix = archive_name(leaf, "");
    let entries = match fs::read_dir(parent) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(HerdError::io(parent, e)),
    };
    let mut archives = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| HerdError::io(parent, e))?;
        let name = entry.file_name();
        let Some(timestamp) = name
            .as_encoded_bytes()
            .strip_prefix(prefix.as_encoded_bytes())
        else {
            continue;
        };
        if !valid_timestamp(timestamp) {
            continue;
        }
        let entry_path = entry.path();
        // DirEntry::metadata does not follow the final symlink.
        let metadata = entry
            .metadata()
            .map_err(|e| HerdError::io(&entry_path, e))?;
        if regular_file(&metadata) {
            archives.push(entry_path);
        }
    }
    archives.sort();
    Ok(archives)
}

fn parent_and_leaf(path: &Path) -> HerdResult<(&Path, &OsStr)> {
    let (parent, leaf) = path.parent().zip(path.file_name()).ok_or_else(|| {
        HerdError::validation(format!(
            "{} needs a filename. Choose a file in an existing directory.",
            path.display()
        ))
    })?;
    if parent.as_os_str().is_empty() {
        Ok((Path::new("."), leaf))
    } else {
        Ok((parent, leaf))
    }
}

fn archive_name(leaf: &OsStr, timestamp: &str) -> OsString {
    let mut name = leaf.to_os_string();
    name.push(ARCHIVE_SUFFIX);
    name.push(timestamp);
    name
}

fn valid_timestamp(bytes: &[u8]) -> bool {
    if bytes.len() != 16
        || bytes[8] != b'T'
        || bytes[15] != b'Z'
        || !bytes[..8]
            .iter()
            .chain(&bytes[9..15])
            .all(u8::is_ascii_digit)
    {
        return false;
    }
    std::str::from_utf8(bytes)
        .ok()
        .is_some_and(|stamp| NaiveDateTime::parse_from_str(stamp, TIMESTAMP_FORMAT).is_ok())
}

fn recover_with(
    path: &Path,
    observed: &[u8],
    replacement: &[u8],
    timestamp: &str,
    mut rename: impl FnMut(&Path, &Path) -> io::Result<()>,
) -> HerdResult<PathBuf> {
    let (parent, leaf) = parent_and_leaf(path)?;
    // Resolve the parent once. Keep the store leaf literal, even if replaced
    // with a symlink after the read. Windows also gets a verbatim parent path.
    let directory = fs::canonicalize(parent).map_err(|e| HerdError::io(parent, e))?;
    let source = directory.join(leaf);
    let name = archive_name(leaf, timestamp);
    let archive = directory.join(&name);
    let reported_archive = parent.join(name);

    let (bytes, permissions) = read_regular(&source)?;
    require_writable(path, &permissions)?;
    if bytes != observed {
        return Err(HerdError::conflict(format!(
            "{} changed while Herd was checking it. Review the current file and try again.",
            path.display()
        )));
    }
    match rename(&source, &archive) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            return Err(HerdError::conflict(format!(
                "Recovery for {} found an existing archive at {}. The active file was preserved. Review the archive and try again.",
                path.display(),
                reported_archive.display()
            )));
        }
        Err(e) => {
            let message = format!(
                "Cannot preserve {} at {}: {e}. Check permissions and close other programs using the store, then try again.",
                path.display(),
                reported_archive.display()
            );
            return Err(if crate::error::is_file_in_use(&e) {
                HerdError::conflict(message)
            } else {
                HerdError::internal(message)
            });
        }
    }

    // A writer can replace or edit the source between the read and the move.
    // Verify what was actually moved before publishing the replacement.
    let verified = read_regular(&archive).and_then(|(bytes, permissions)| {
        if bytes != observed {
            return Err(HerdError::conflict(
                "The archived file changed during recovery.".into(),
            ));
        }
        require_writable(path, &permissions)?;
        Ok(permissions)
    });
    let archived_permissions = match verified {
        Ok(archived_permissions) => archived_permissions,
        Err(error) => {
            let verification_failure = error.detail();
            let restore = rename(&archive, &source);
            let guidance = match restore {
                Ok(()) => {
                    #[cfg(unix)]
                    if let Err(e) = sync_directory(&directory) {
                        return Err(HerdError::conflict(format!(
                            "Recovery stopped for {}. {verification_failure} Herd restored the moved file, but directory sync failed: {e}. Review the file before retrying.",
                            path.display()
                        )));
                    }
                    "Herd restored the moved file. Review it and try again.".into()
                }
                Err(e) => format!(
                    "Herd could not restore {} from {}: {e}. Review both paths and restore the moved file manually if the active path is vacant.",
                    path.display(),
                    reported_archive.display()
                ),
            };
            return Err(HerdError::conflict(format!(
                "Recovery stopped for {}. {verification_failure} {guidance}",
                path.display()
            )));
        }
    };

    #[cfg(unix)]
    sync_directory(&directory)
        .map_err(|e| partial_recovery(path, &reported_archive, &HerdError::io(parent, e)))?;
    super::write_via_temporary(
        path,
        &source,
        replacement,
        replacement_options(&permissions, &archived_permissions),
        |temp| rename(temp, &source).map_err(|e| HerdError::io(path, e)),
    )
    .map_err(|e| partial_recovery(path, &reported_archive, &e))?;

    #[cfg(unix)]
    sync_directory(&directory).map_err(|e| {
        HerdError::internal(format!(
            "Herd published a replacement at {} and retained {}. Directory sync failed: {e}. Check that both files are present before continuing.",
            path.display(),
            reported_archive.display()
        ))
    })?;
    Ok(reported_archive)
}

fn partial_recovery(path: &Path, archive: &Path, error: &HerdError) -> HerdError {
    HerdError::internal(format!(
        "Herd retained {} but could not publish a replacement at {}. {} Review the archive. If the active path is vacant, restore a copy of the archive there.",
        archive.display(),
        path.display(),
        error.detail()
    ))
}

fn require_writable(path: &Path, permissions: &Permissions) -> HerdResult<()> {
    if permissions.readonly() {
        return Err(HerdError::conflict(format!(
            "Herd refused automatic recovery for the read-only file {}. Close Herd and repair the file or restore a known-good copy manually.",
            path.display()
        )));
    }
    Ok(())
}

fn replacement_options(source: &Permissions, archived: &Permissions) -> OpenOptions {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let mut options = OpenOptions::new();
        // Apply the access-bit ceiling at creation, before any bytes are written.
        options.mode(source.mode() & archived.mode() & 0o666);
        options
    }
    #[cfg(not(unix))]
    {
        let _ = (source, archived);
        OpenOptions::new()
    }
}

fn read_regular(path: &Path) -> HerdResult<(Vec<u8>, Permissions)> {
    let require_file = |metadata: &Metadata| {
        if regular_file(metadata) {
            Ok(())
        } else {
            Err(HerdError::conflict(format!(
                "Herd requires a regular file at {}. Review the store path and try again.",
                path.display()
            )))
        }
    };
    require_file(&fs::symlink_metadata(path).map_err(|e| HerdError::io(path, e))?)?;
    let mut file = regular_read_options()
        .open(path)
        .map_err(|e| HerdError::io(path, e))?;
    let metadata = file.metadata().map_err(|e| HerdError::io(path, e))?;
    require_file(&metadata)?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)
        .map_err(|e| HerdError::io(path, e))?;
    Ok((bytes, metadata.permissions()))
}

#[cfg(unix)]
fn sync_directory(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;

    let directory = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(path)?;
    match directory.sync_all() {
        // Some filesystems do not implement directory fsync.
        Err(e)
            if e.kind() == io::ErrorKind::Unsupported || e.raw_os_error() == Some(libc::EINVAL) =>
        {
            Ok(())
        }
        result => result,
    }
}

#[cfg(windows)]
fn rename_noreplace(source: &Path, destination: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_WRITE_THROUGH};

    let to_wide = |path: &Path| {
        let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
        if wide.contains(&0) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "path contains NUL",
            ));
        }
        wide.push(0);
        Ok(wide)
    };
    let source = to_wide(source)?;
    let destination = to_wide(destination)?;
    // Both buffers are NUL terminated and live through the call. With only
    // WRITE_THROUGH, the move cannot replace a destination or copy volumes.
    if unsafe {
        MoveFileExW(
            source.as_ptr(),
            destination.as_ptr(),
            MOVEFILE_WRITE_THROUGH,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn rename_noreplace(source: &Path, destination: &Path) -> io::Result<()> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    let to_cstring = |path: &Path| {
        CString::new(path.as_os_str().as_bytes())
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))
    };
    let source = to_cstring(source)?;
    let destination = to_cstring(destination)?;

    // Both buffers are NUL terminated and remain live through the syscall.
    #[cfg(target_os = "linux")]
    let result = unsafe {
        libc::syscall(
            libc::SYS_renameat2,
            libc::AT_FDCWD,
            source.as_ptr(),
            libc::AT_FDCWD,
            destination.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    // Both buffers are NUL terminated and remain live through the call.
    #[cfg(target_os = "macos")]
    let result =
        unsafe { libc::renamex_np(source.as_ptr(), destination.as_ptr(), libc::RENAME_EXCL) };
    if result != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn rename_noreplace(_source: &Path, _destination: &Path) -> io::Result<()> {
    Err(io::Error::from(io::ErrorKind::Unsupported))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::Ordering;
    use std::time::{SystemTime, UNIX_EPOCH};

    const STAMP: &str = "20261203T123456Z";
    const OBSERVED: &[u8] = b"{\xff";
    const REPLACEMENT: &[u8] = b"{}";
    const EDITED: &[u8] = b"external edit";

    struct Fixture {
        dir: PathBuf,
        active: PathBuf,
        archive: PathBuf,
    }

    impl Fixture {
        fn new() -> Self {
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let sequence = super::super::NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "herd-recovery-test-{}-{nonce}-{sequence}",
                std::process::id()
            ));
            fs::create_dir(&dir).unwrap();
            let dir = fs::canonicalize(dir).unwrap();
            let active = dir.join("store.json");
            let archive = dir.join(format!("store.json.corrupt-{STAMP}"));
            fs::write(&active, OBSERVED).unwrap();
            Self {
                dir,
                active,
                archive,
            }
        }

        fn recover(&self) -> HerdResult<PathBuf> {
            self.recover_using(rename_noreplace)
        }

        fn recover_using(
            &self,
            rename: impl FnMut(&Path, &Path) -> io::Result<()>,
        ) -> HerdResult<PathBuf> {
            recover_with(&self.active, OBSERVED, REPLACEMENT, STAMP, rename)
        }

        fn expect_entries(&self, count: usize) {
            assert_eq!(fs::read_dir(&self.dir).unwrap().count(), count);
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    fn assert_error(error: &HerdError, code: &str, retryable: bool) {
        let value = serde_json::to_value(error).unwrap();
        assert_eq!(value["error"]["code"], code, "{error}");
        assert_eq!(value["error"]["retryable"], retryable, "{error}");
    }

    #[cfg(unix)]
    #[test]
    fn fr11_recovery_refuses_deliberate_readonly_before_quarantine() {
        use std::os::unix::fs::PermissionsExt;

        let fixture = Fixture::new();
        fs::set_permissions(&fixture.active, fs::Permissions::from_mode(0o444)).unwrap();
        let result = fixture.recover_using(|_, _| panic!("read-only recovery must not rename"));
        let error = result.unwrap_err();
        assert!(error
            .detail()
            .contains(&fixture.active.display().to_string()));
        assert!(error.detail().contains("read-only"));
        assert!(error.detail().contains("manually"));
        assert_eq!(fs::read(&fixture.active).unwrap(), OBSERVED);
        assert_eq!(
            fs::metadata(&fixture.active).unwrap().permissions().mode() & 0o777,
            0o444
        );
        fixture.expect_entries(1);
    }

    #[cfg(unix)]
    #[test]
    fn fr11_recovery_keeps_protected_modes_under_permissive_umask() {
        use std::os::unix::fs::PermissionsExt;
        use std::process::Command;
        use std::time::{Duration, Instant};

        const DIR: &str = "HERD_TEST_RECOVERY_MODE_DIR";
        if let Some(dir) = std::env::var_os(DIR) {
            let dir = PathBuf::from(dir);
            let active = dir.join("store.json");
            let archive = dir.join(format!("store.json.corrupt-{STAMP}"));
            // The test child runs only this fixture. Keep the parent's umask untouched.
            let previous_umask = unsafe { libc::umask(0) };
            let result = recover_with(
                &active,
                OBSERVED,
                REPLACEMENT,
                STAMP,
                |source, destination| {
                    if destination == active {
                        let mode = fs::metadata(source)?.permissions().mode() & 0o777;
                        assert_eq!(
                            mode, 0o600,
                            "the temporary file is protected before publication"
                        );
                    }
                    rename_noreplace(source, destination)
                },
            );
            unsafe { libc::umask(previous_umask) };
            assert_eq!(result.unwrap(), archive);
            for (path, expected) in [(active, REPLACEMENT), (archive, OBSERVED)] {
                assert_eq!(
                    fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                    0o600
                );
                assert_eq!(fs::read(path).unwrap(), expected);
            }
            return;
        }

        let fixture = Fixture::new();
        fs::set_permissions(&fixture.active, fs::Permissions::from_mode(0o600)).unwrap();
        let _forks = crate::commands::server::FORKS.blocking_read();
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "paths::recovery::tests::fr11_recovery_keeps_protected_modes_under_permissive_umask"])
            .env(DIR, &fixture.dir)
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(status) = child.try_wait().unwrap() {
                assert!(status.success());
                break;
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                panic!("protected recovery fixture timed out");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        fixture.expect_entries(2);
    }

    #[test]
    fn preserves_exact_observed_bytes_then_publishes_replacement() {
        let f = Fixture::new();
        let archive = recover_at(&f.active, OBSERVED, REPLACEMENT).unwrap();
        assert_eq!(fs::read(&archive).unwrap(), OBSERVED);
        assert_eq!(fs::read(&f.active).unwrap(), REPLACEMENT);
        assert_eq!(archives_at(&f.active).unwrap(), [archive]);
        f.expect_entries(2);
    }

    #[test]
    fn same_second_collision_preserves_both_files() {
        let f = Fixture::new();
        fs::write(&f.archive, EDITED).unwrap();
        let error = f.recover().unwrap_err();
        assert_error(&error, "conflict", true);
        assert!(error.detail().contains(&f.archive.display().to_string()));
        assert_eq!(fs::read(&f.active).unwrap(), OBSERVED);
        assert_eq!(fs::read(&f.archive).unwrap(), EDITED);
        f.expect_entries(2);
    }

    #[test]
    fn quarantine_failure_keeps_original_and_reports_cause() {
        let f = Fixture::new();
        let error = f
            .recover_using(|_, _| {
                Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "quarantine refused",
                ))
            })
            .unwrap_err();
        assert!(error.detail().contains("quarantine refused"));
        assert!(error.detail().contains("store.json"));
        assert_eq!(fs::read(&f.active).unwrap(), OBSERVED);
        f.expect_entries(1);
    }

    #[test]
    fn changed_source_is_refused_before_quarantine() {
        let f = Fixture::new();
        fs::write(&f.active, EDITED).unwrap();
        let error = f
            .recover_using(|_, _| panic!("must refuse before renaming"))
            .unwrap_err();
        assert_error(&error, "conflict", true);
        assert_eq!(fs::read(&f.active).unwrap(), EDITED);
        f.expect_entries(1);
    }

    #[test]
    fn replacement_between_read_and_quarantine_is_restored() {
        let f = Fixture::new();
        let error = f
            .recover_using(|source, destination| {
                if destination == f.archive {
                    let edited = f.dir.join("edited.json");
                    fs::write(&edited, EDITED)?;
                    fs::rename(&edited, source)?;
                }
                rename_noreplace(source, destination)
            })
            .unwrap_err();
        assert_error(&error, "conflict", true);
        assert_eq!(fs::read(&f.active).unwrap(), EDITED);
        f.expect_entries(1);
    }

    #[test]
    fn changed_archive_and_concurrent_restore_are_both_preserved() {
        let f = Fixture::new();
        let error = f
            .recover_using(|source, destination| {
                if destination == f.archive {
                    fs::write(source, EDITED)?;
                    rename_noreplace(source, destination)?;
                    fs::write(source, b"concurrent restore")
                } else {
                    rename_noreplace(source, destination)
                }
            })
            .unwrap_err();
        assert_error(&error, "conflict", true);
        assert!(error.detail().contains("changed"));
        assert!(error.detail().to_lowercase().contains("restore"));
        assert_eq!(fs::read(&f.active).unwrap(), b"concurrent restore");
        assert_eq!(fs::read(&f.archive).unwrap(), EDITED);
        f.expect_entries(2);
    }

    #[test]
    fn replacement_does_not_overwrite_a_concurrent_restore() {
        let f = Fixture::new();
        let error = f
            .recover_using(|source, destination| {
                if destination == f.active {
                    fs::write(destination, EDITED)?;
                }
                rename_noreplace(source, destination)
            })
            .unwrap_err();
        assert_error(&error, "internal", false);
        assert!(error.detail().contains(&f.archive.display().to_string()));
        assert!(error.detail().to_lowercase().contains("restore"));
        assert_eq!(fs::read(&f.active).unwrap(), EDITED);
        assert_eq!(fs::read(&f.archive).unwrap(), OBSERVED);
        f.expect_entries(2);
    }

    #[test]
    fn interruption_after_quarantine_leaves_archive() {
        let f = Fixture::new();
        let interrupted = std::panic::catch_unwind(|| {
            f.recover_using(|source, destination| {
                rename_noreplace(source, destination)?;
                panic!("simulated interruption after quarantine");
            })
        });
        assert!(interrupted.is_err());
        assert!(!f.active.exists());
        assert_eq!(fs::read(&f.archive).unwrap(), OBSERVED);
        assert_eq!(
            archives_at(&f.active).unwrap(),
            std::slice::from_ref(&f.archive)
        );
    }

    #[test]
    fn publication_and_guarded_cleanup_failures_retain_both_causes() {
        let f = Fixture::new();
        let error = f
            .recover_using(|source, destination| {
                if destination == f.active {
                    fs::write(source, EDITED)?;
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        "publication refused",
                    ));
                }
                rename_noreplace(source, destination)
            })
            .unwrap_err();
        assert_error(&error, "internal", false);
        assert!(error.detail().contains("publication refused"));
        assert!(error.detail().contains("changed file during rollback"));
        assert!(error.detail().contains(&f.archive.display().to_string()));
        assert!(!f.active.exists());
        assert_eq!(fs::read(&f.archive).unwrap(), OBSERVED);
        f.expect_entries(2);
        let temp = fs::read_dir(&f.dir)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|path| path != &f.archive)
            .unwrap();
        assert_eq!(fs::read(temp).unwrap(), EDITED);
    }

    #[test]
    fn directory_source_is_refused() {
        let f = Fixture::new();
        fs::remove_file(&f.active).unwrap();
        fs::create_dir(&f.active).unwrap();
        let error = f
            .recover_using(|_, _| panic!("must refuse a directory"))
            .unwrap_err();
        assert!(error.detail().contains("regular file"));
        assert!(f.active.is_dir());
        f.expect_entries(1);
    }

    #[test]
    fn archives_only_include_exact_regular_siblings_sorted() {
        let f = Fixture::new();
        let older = f.dir.join("store.json.corrupt-20241104T092018Z");
        for path in [&f.archive, &older] {
            fs::write(path, OBSERVED).unwrap();
        }
        for invalid in [
            "different.json.corrupt-20261203T123456Z",
            "store.json.corrupt-20261203T123456",
            "store.json.corrupt-20261203T123456Z.bak",
            "store.json.corrupt-20260230T123456Z",
            "store.json.corrupt-20261203t123456z",
            "store.json.corrupt-20261203T12345+0000",
        ] {
            fs::write(f.dir.join(invalid), OBSERVED).unwrap();
        }
        fs::create_dir(f.dir.join("store.json.corrupt-20261203T123457Z")).unwrap();
        assert_eq!(archives_at(&f.active).unwrap(), [older, f.archive.clone()]);
    }

    #[cfg(unix)]
    #[test]
    fn failed_publication_preserves_a_temporary_path_replaced_with_a_fifo() {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;
        use std::os::unix::fs::FileTypeExt;
        use std::process::Command;
        use std::time::{Duration, Instant};

        const MARKER: &str = "HERD_TEST_RECOVERY_FIFO_DIR";
        if let Some(dir) = std::env::var_os(MARKER) {
            let dir = PathBuf::from(dir);
            let active = dir.join("store.json");
            let archive = dir.join(format!("store.json.corrupt-{STAMP}"));
            let _storage = super::super::storage_mutex().lock().unwrap();
            let mut replaced = None;
            let error = recover_with(
                &active,
                OBSERVED,
                REPLACEMENT,
                STAMP,
                |source, destination| {
                    if destination != active {
                        return rename_noreplace(source, destination);
                    }
                    fs::remove_file(source)?;
                    let name = CString::new(source.as_os_str().as_bytes()).unwrap();
                    // The FIFO is created at the fixture's temporary leaf. No
                    // process opens it for writing, so a blocking open would hang.
                    if unsafe { libc::mkfifo(name.as_ptr(), 0o600) } != 0 {
                        return Err(io::Error::last_os_error());
                    }
                    replaced = Some(source.to_path_buf());
                    Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        "publication refused",
                    ))
                },
            )
            .unwrap_err();
            assert_error(&error, "internal", false);
            assert!(error.detail().contains("publication refused"));
            assert!(error
                .detail()
                .contains("preserved a replaced file during rollback"));
            let fifo = replaced.unwrap();
            assert!(fs::symlink_metadata(fifo).unwrap().file_type().is_fifo());
            assert_eq!(fs::read(archive).unwrap(), OBSERVED);
            assert!(!active.exists());
            return;
        }

        let fixture = Fixture::new();
        let _forking = crate::commands::server::FORKS.blocking_read();
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "paths::recovery::tests::failed_publication_preserves_a_temporary_path_replaced_with_a_fifo",
            ])
            .env(MARKER, &fixture.dir)
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(status) = child.try_wait().unwrap() {
                assert!(status.success());
                assert_eq!(fs::read(&fixture.archive).unwrap(), OBSERVED);
                break;
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                panic!("temporary-file cleanup blocked on a replaced FIFO");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[cfg(unix)]
    #[test]
    fn failed_publication_preserves_a_symlink_to_the_old_temporary_file() {
        use std::os::unix::fs::symlink;

        let f = Fixture::new();
        let retained = f.dir.join("retained.tmp");
        let mut link = None;
        let error = f
            .recover_using(|source, destination| {
                if destination != f.active {
                    return rename_noreplace(source, destination);
                }
                fs::rename(source, &retained)?;
                symlink(&retained, source)?;
                link = Some(source.to_path_buf());
                Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "publication refused",
                ))
            })
            .unwrap_err();
        assert_error(&error, "internal", false);
        assert!(error.detail().contains("publication refused"));
        assert!(error.detail().contains("Rollback reported"));
        assert!(fs::symlink_metadata(link.unwrap()).unwrap().is_symlink());
        assert_eq!(fs::read(retained).unwrap(), REPLACEMENT);
        assert_eq!(fs::read(&f.archive).unwrap(), OBSERVED);
        assert!(!f.active.exists());
    }
    #[cfg(unix)]
    #[test]
    fn symlink_source_and_archive_are_refused() {
        use std::os::unix::fs::symlink;

        let f = Fixture::new();
        let target = f.dir.join("target.json");
        fs::rename(&f.active, &target).unwrap();
        symlink(&target, &f.active).unwrap();
        symlink(&target, &f.archive).unwrap();
        let error = f
            .recover_using(|_, _| panic!("must refuse a symlink"))
            .unwrap_err();
        assert!(error.detail().contains("regular file"));
        assert!(fs::symlink_metadata(&f.active).unwrap().is_symlink());
        assert_eq!(fs::read(target).unwrap(), OBSERVED);
        assert!(archives_at(&f.active).unwrap().is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn archive_name_keeps_non_utf8_leaf_bytes() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;

        let name = archive_name(OsStr::from_bytes(b"store-\xff.json"), STAMP);
        assert_eq!(name.as_bytes(), b"store-\xff.json.corrupt-20261203T123456Z");
    }

    #[cfg(unix)]
    #[test]
    fn archive_keeps_non_utf8_leaf_bytes() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;

        let f = Fixture::new();
        let active = f.dir.join(OsStr::from_bytes(b"store-\xff.json"));
        if let Err(error) = fs::rename(&f.active, &active) {
            #[cfg(target_os = "macos")]
            if error.raw_os_error() == Some(libc::EILSEQ) {
                eprintln!("filesystem does not support non-UTF-8 filenames");
                return;
            }
            panic!("could not create non-UTF-8 fixture: {error}");
        }
        let archive =
            recover_with(&active, OBSERVED, REPLACEMENT, STAMP, rename_noreplace).unwrap();
        assert_eq!(
            archive.file_name().unwrap().as_bytes(),
            b"store-\xff.json.corrupt-20261203T123456Z"
        );
        assert_eq!(archives_at(&active).unwrap(), [archive]);
    }
}
