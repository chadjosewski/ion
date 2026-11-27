//! Unix key files are created owner-only and inspected through the same fd.
//! Existing files are never chmod'ed, repaired, replaced or rotated.
use std::ffi::CString;
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::sync::{atomic, Mutex};

use crate::{HerdError, HerdResult};

const NAME: &[u8] = b"engine.key\0";
static ACCESS: Mutex<()> = Mutex::new(());

fn problem(message: &str) -> HerdError {
    HerdError::System(format!("Engine key: {message}"))
}

fn io_problem(operation: &str) -> HerdError {
    // Neither paths, ownership identifiers nor key contents belong in errors.
    problem(&format!(
        "{operation} failed ({})",
        std::io::Error::last_os_error()
    ))
}

/// Walk with directory fds and O_NOFOLLOW. The engine may later reopen the
/// returned absolute path, so reject writable/untrusted ancestor directories.
fn directory(path: &Path, create: bool) -> HerdResult<Option<File>> {
    if !path.is_absolute() {
        return Err(problem("credential directory must be absolute"));
    }
    let flags = libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC;
    // SAFETY: the literal is NUL-terminated and the resulting fd is owned once.
    let root = unsafe { libc::open(c"/".as_ptr(), flags) };
    if root < 0 {
        return Err(io_problem("opening the credential directory"));
    }
    let mut parent = unsafe { File::from_raw_fd(root) };
    let uid = unsafe { libc::geteuid() };
    for part in path.components() {
        let Component::Normal(name) = part else {
            if part == Component::RootDir {
                continue;
            }
            return Err(problem("credential directory contains traversal"));
        };
        let name = CString::new(name.as_bytes())
            .map_err(|_| problem("credential directory contains NUL"))?;
        let mut fd = unsafe { libc::openat(parent.as_raw_fd(), name.as_ptr(), flags) };
        if fd < 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::NotFound {
            if !create {
                return Ok(None);
            }
            let made = unsafe { libc::mkdirat(parent.as_raw_fd(), name.as_ptr(), 0o700) };
            if made < 0
                && std::io::Error::last_os_error().kind() != std::io::ErrorKind::AlreadyExists
            {
                return Err(io_problem("creating the credential directory"));
            }
            fd = unsafe { libc::openat(parent.as_raw_fd(), name.as_ptr(), flags) };
        }
        if fd < 0 {
            return Err(io_problem(
                "opening the credential directory without following links",
            ));
        }
        let next = unsafe { File::from_raw_fd(fd) };
        let meta = next
            .metadata()
            .map_err(|_| problem("credential directory metadata is unavailable"))?;
        // Root-owned sticky /tmp is safe for a subsequently owner-only test
        // directory; ordinary group/world-writable parents are not trusted.
        // mode_t is 16-bit on macOS and 32-bit on Linux, so the cast is needed on one.
        #[allow(clippy::unnecessary_cast)]
        let sticky_root = meta.uid() == 0 && meta.mode() & libc::S_ISVTX as u32 != 0;
        if !meta.is_dir()
            || (meta.uid() != 0 && meta.uid() != uid)
            || (meta.mode() & 0o022 != 0 && !sticky_root)
        {
            return Err(problem(
                "credential directory has unsafe ownership or write permissions",
            ));
        }
        parent = next;
    }
    Ok(Some(parent))
}

fn validate(file: &File) -> HerdResult<()> {
    let meta = file
        .metadata()
        .map_err(|_| problem("credential metadata is unavailable"))?;
    if !meta.is_file()
        || meta.nlink() != 1
        || meta.uid() != unsafe { libc::geteuid() }
        || meta.mode() & 0o777 != 0o600
    {
        return Err(problem("credential must be an owner-only mode-0600 regular file with one link; it was not changed"));
    }
    Ok(())
}

struct Secret<const N: usize>([u8; N]);
impl<const N: usize> Drop for Secret<N> {
    fn drop(&mut self) {
        for byte in &mut self.0 {
            unsafe { std::ptr::write_volatile(byte, 0) };
        }
        atomic::compiler_fence(atomic::Ordering::SeqCst);
    }
}

fn read_file(parent: &File) -> HerdResult<Option<Secret<64>>> {
    let fd = unsafe {
        libc::openat(
            parent.as_raw_fd(),
            NAME.as_ptr().cast(),
            libc::O_RDONLY | libc::O_CLOEXEC | libc::O_NOFOLLOW | libc::O_NONBLOCK,
        )
    };
    if fd < 0 {
        return if std::io::Error::last_os_error().kind() == std::io::ErrorKind::NotFound {
            Ok(None)
        } else {
            Err(io_problem(
                "opening the existing credential without following links",
            ))
        };
    }
    let mut file = unsafe { File::from_raw_fd(fd) };
    validate(&file)?;
    if file
        .metadata()
        .map_err(|_| problem("credential metadata is unavailable"))?
        .len()
        != 64
    {
        return Err(problem(
            "credential must contain exactly 64 hexadecimal characters; it was not changed",
        ));
    }
    let mut value = Secret([0u8; 64]);
    file.read_exact(&mut value.0)
        .map_err(|_| problem("reading the credential failed"))?;
    validate(&file)?;
    if !value.0.iter().all(u8::is_ascii_hexdigit) {
        return Err(problem(
            "existing credential is malformed; it was not changed",
        ));
    }
    Ok(Some(value))
}

fn ensure_at(dir: &Path) -> HerdResult<PathBuf> {
    let _lock = ACCESS
        .lock()
        .map_err(|_| problem("credential lock unavailable"))?;
    let parent =
        directory(dir, true)?.ok_or_else(|| problem("credential directory unavailable"))?;
    let path = dir.join("engine.key");
    if read_file(&parent)?.is_some() {
        return Ok(path);
    }
    let mut random = Secret([0u8; 32]);
    if unsafe { libc::getentropy(random.0.as_mut_ptr().cast(), random.0.len()) } != 0 {
        return Err(io_problem("the operating-system random generator"));
    }
    let mut value = Secret([0u8; 64]);
    const HEX: &[u8] = b"0123456789abcdef";
    for (i, byte) in random.0.iter().enumerate() {
        value.0[i * 2] = HEX[(byte >> 4) as usize];
        value.0[i * 2 + 1] = HEX[(byte & 15) as usize];
    }
    let fd = unsafe {
        libc::openat(
            parent.as_raw_fd(),
            NAME.as_ptr().cast(),
            libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            0o600,
        )
    };
    if fd < 0 {
        return if std::io::Error::last_os_error().kind() == std::io::ErrorKind::AlreadyExists
            && read_file(&parent)?.is_some()
        {
            Ok(path)
        } else {
            Err(io_problem("creating the owner-only credential"))
        };
    }
    let mut file = unsafe { File::from_raw_fd(fd) };
    validate(&file)?;
    // On failed write, retain the incomplete owner-only file and refuse the
    // next Start. Unix cannot unlink by file handle without a pathname race.
    file.write_all(&value.0).and_then(|_| file.sync_all())
        .map_err(|_| problem("writing the new credential failed; inspect the incomplete owner-only file before retrying"))?;
    Ok(path)
}

fn read_at(dir: &Path) -> HerdResult<Option<Secret<64>>> {
    let _lock = ACCESS
        .lock()
        .map_err(|_| problem("credential lock unavailable"))?;
    directory(dir, false)?
        .map(|parent| read_file(&parent))
        .transpose()
        .map(Option::flatten)
}

pub(crate) fn ensure_key() -> HerdResult<PathBuf> {
    ensure_at(&crate::paths::local_data_dir()?)
}
pub(crate) fn read_existing_key() -> HerdResult<Option<String>> {
    Ok(read_at(&crate::paths::local_data_dir()?)?
        .map(|value| String::from_utf8_lossy(&value.0).into_owned()))
}
pub(crate) fn inspect_key() -> HerdResult<Option<PathBuf>> {
    let dir = crate::paths::local_data_dir()?;
    Ok(read_at(&dir)?.map(|_| dir.join("engine.key")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::models::test_dirs::TempDir;
    use std::fs;
    use std::os::unix::fs::{symlink, PermissionsExt};

    #[test]
    fn creation_is_owner_only_and_existing_value_is_preserved() {
        let temp = TempDir::new("unix-engine-key");
        // macOS temp roots may begin with the system /var symlink. Resolve
        // only this fixture root; production credential paths still refuse it.
        let dir = temp.path().canonicalize().unwrap().join("private");
        assert!(read_at(&dir).unwrap().is_none());
        let path = ensure_at(&dir).unwrap();
        let first = fs::read(&path).unwrap();
        assert_eq!(first.len(), 64);
        assert!(first.iter().all(u8::is_ascii_hexdigit));
        assert_eq!(fs::metadata(&path).unwrap().mode() & 0o777, 0o600);
        assert_eq!(ensure_at(&dir).unwrap(), path);
        assert_eq!(fs::read(&path).unwrap(), first);
    }

    #[test]
    fn unsafe_files_links_and_malformed_keys_are_never_repaired() {
        let temp = TempDir::new("unix-engine-key-refusal");
        let dir = temp.path().canonicalize().unwrap().join("private");
        let path = ensure_at(&dir).unwrap();
        let original = fs::read(&path).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(read_at(&dir).is_err());
        assert!(ensure_at(&dir).is_err());
        assert_eq!(fs::read(&path).unwrap(), original);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        let alias = dir.join("alias");
        fs::hard_link(&path, &alias).unwrap();
        assert!(read_at(&dir).is_err());
        fs::remove_file(&alias).unwrap();
        fs::rename(&path, &alias).unwrap();
        symlink(&alias, &path).unwrap();
        assert!(ensure_at(&dir).is_err());
        fs::remove_file(&path).unwrap();
        fs::rename(&alias, &path).unwrap();
        fs::write(&path, b"malformed").unwrap();
        assert!(read_at(&dir).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"malformed");
    }

    #[test]
    fn unsafe_or_linked_directory_does_not_receive_a_key() {
        let temp = TempDir::new("unix-key-parent");
        let root = temp.path().canonicalize().unwrap();
        let real = root.join("real");
        fs::create_dir(&real).unwrap();
        fs::set_permissions(&real, fs::Permissions::from_mode(0o777)).unwrap();
        assert!(ensure_at(&real).is_err());
        assert!(!real.join("engine.key").exists());
        fs::set_permissions(&real, fs::Permissions::from_mode(0o700)).unwrap();
        let alias = root.join("alias");
        symlink(&real, &alias).unwrap();
        assert!(ensure_at(&alias).is_err());
        assert!(!real.join("engine.key").exists());
    }
}
