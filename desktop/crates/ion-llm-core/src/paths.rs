//! Path overrides live at the fixed legacy config location. Callers serialize
//! path changes, settings/preset writes and download admission with STORAGE.
//! Getters deliberately do not lock, so a guarded mutation may call them.
//! Settings and preset writers also hold a cross-process store lock
//! (`store_lock`) across each read-modify-write.
mod data_root;
pub(crate) mod recovery;
#[cfg(test)]
pub(crate) mod root_tests;
pub(crate) mod store_lock;

use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::commands::{
    presets::PresetStore,
    settings::{self, Settings},
};
use crate::{IonError, IonResult};
pub(crate) use data_root::deny_known_folders;
pub use data_root::DataRoot;

static STORAGE: Mutex<()> = Mutex::new(());
static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);
const BOOTSTRAP: &str = "paths.json";
const TEMP_PREFIX: &str = ".ion-llm-write-";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PathSettings {
    pub models_dir: String,
    pub venv_path: Option<String>,
    pub llama_server_path: Option<String>,
    pub presets_path: String,
    pub settings_path: String,
}

pub fn storage_mutex() -> &'static Mutex<()> {
    &STORAGE
}

/// How often a deadline-bound wait for a lock tries it again.
const LOCK_POLL: std::time::Duration = std::time::Duration::from_millis(5);

/// Locks `mutex`, waiting at most until `deadline`: past it the wait gives up
/// with `IonError::paths_busy`, so the work the lock guards never runs late.
/// A poisoned mutex is an internal error, as for the unbounded lock.
pub(crate) fn lock_by(
    mutex: &Mutex<()>,
    deadline: std::time::Instant,
) -> IonResult<std::sync::MutexGuard<'_, ()>> {
    loop {
        match mutex.try_lock() {
            Ok(guard) => return Ok(guard),
            Err(std::sync::TryLockError::WouldBlock) => {
                if std::time::Instant::now() >= deadline {
                    return Err(IonError::paths_busy());
                }
                std::thread::sleep(LOCK_POLL);
            }
            Err(std::sync::TryLockError::Poisoned(_)) => {
                return Err(IonError::internal(
                    "path storage lock is poisoned; restart ion".into(),
                ))
            }
        }
    }
}

/// The storage mutex, waited for until `deadline` at most (`lock_by`). For
/// the path-changing commands, which hold the path admission lock meanwhile.
pub(crate) fn storage_by(
    deadline: std::time::Instant,
) -> IonResult<std::sync::MutexGuard<'static, ()>> {
    lock_by(&STORAGE, deadline)
}

pub fn configured(root: &DataRoot) -> IonResult<Option<PathSettings>> {
    configured_at(&root.config_dir()?)
}

pub fn settings_path(root: &DataRoot) -> IonResult<PathBuf> {
    let dir = root.config_dir()?;
    Ok(configured_at(&dir)?
        .map(|p| PathBuf::from(p.settings_path))
        .unwrap_or_else(|| dir.join("settings.json")))
}

fn absolute(value: &str, label: &str) -> IonResult<PathBuf> {
    let path = PathBuf::from(value);
    if value.trim().is_empty() || !path.is_absolute() {
        return Err(IonError::validation(format!(
            "{label} must be an absolute path. Enter the full path in Settings."
        )));
    }
    Ok(path)
}

fn check_shape(paths: &PathSettings) -> IonResult<()> {
    absolute(&paths.models_dir, "Models directory")?;
    absolute(&paths.settings_path, "Settings file")?;
    absolute(&paths.presets_path, "Presets file")?;
    if let Some(path) = &paths.venv_path {
        absolute(path, "Python environment")?;
    }
    if let Some(path) = &paths.llama_server_path {
        absolute(path, "llama-server executable")?;
    }
    Ok(())
}

fn configured_at(dir: &Path) -> IonResult<Option<PathSettings>> {
    let bootstrap = dir.join(BOOTSTRAP);
    match fs::symlink_metadata(&bootstrap) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(IonError::io(&bootstrap, e)),
        Ok(meta) if !meta.file_type().is_file() => {
            return Err(IonError::internal(format!(
                "{} must be a regular file. Close ion and restore paths.json from a backup.",
                bootstrap.display()
            )));
        }
        Ok(_) => {}
    }
    // The opened handle must still be a regular file, so a special file or
    // directory swapped in after the type check is refused without blocking.
    // A link swapped in at that point is still followed.
    let bytes = read_store(&bootstrap).map_err(|e| IonError::io(&bootstrap, e))?;
    let invalid_bootstrap = |error: &dyn std::fmt::Display| {
        IonError::internal(format!(
            "Cannot load {}: {error} Close ion and correct the file or restore it from a backup.",
            bootstrap.display()
        ))
    };
    let paths: PathSettings = serde_json::from_slice(&bytes).map_err(|e| invalid_bootstrap(&e))?;
    check_shape(&paths).map_err(|e| invalid_bootstrap(&e))?;
    Ok(Some(paths))
}

fn required_path_error(
    path: &Path,
    label: &str,
    missing: fn(String) -> IonError,
    error: io::Error,
) -> IonError {
    if error.kind() == io::ErrorKind::NotFound {
        missing(format!(
            "{label} {} is missing. Reconnect its drive or select an existing path in Settings.",
            path.display()
        ))
    } else {
        IonError::io(path, error)
    }
}

fn readable_dir(path: &Path, label: &str, missing: fn(String) -> IonError) -> IonResult<()> {
    let access_error = |e| required_path_error(path, label, missing, e);
    if !fs::metadata(path).map_err(access_error)?.is_dir() {
        return Err(IonError::validation(format!(
            "{label} {} must be a directory. Select a directory in Settings.",
            path.display()
        )));
    }
    // Do not substitute a local directory if a configured network path fails.
    let mut entries = fs::read_dir(path).map_err(access_error)?;
    if let Some(entry) = entries.next() {
        entry.map_err(|e| IonError::io(path, e))?;
    }
    Ok(())
}

fn readable_file(path: &Path, label: &str) -> IonResult<()> {
    let access_error = |e| required_path_error(path, label, IonError::dependency, e);
    let wrong_type = || {
        IonError::validation(format!(
            "{label} {} must be a file. Select an existing file in Settings.",
            path.display()
        ))
    };
    // Windows may refuse to open the path before File::metadata can identify a directory.
    if !fs::metadata(path).map_err(access_error)?.is_file() {
        return Err(wrong_type());
    }
    // The opened handle decides, in case the path changed after the check.
    match open_regular(path) {
        Ok(_) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::InvalidData => Err(wrong_type()),
        Err(e) => Err(access_error(e)),
    }
}

/// Resolve aliases, including a nonexistent leaf beneath an existing parent.
fn canonical_location(path: &Path) -> IonResult<PathBuf> {
    let parent = path.parent().ok_or_else(|| {
        IonError::validation(format!(
            "{} has no parent directory. Enter a full file path.",
            path.display()
        ))
    })?;
    let leaf = path.file_name().ok_or_else(|| {
        IonError::validation(format!(
            "{} needs a filename. Enter a full file path.",
            path.display()
        ))
    })?;
    let parent = fs::canonicalize(parent)
        .map_err(|e| required_path_error(parent, "Parent directory", IonError::not_found, e))?;
    let parent_meta = fs::metadata(&parent).map_err(|e| IonError::io(&parent, e))?;
    if !parent_meta.is_dir() {
        return Err(IonError::validation(format!("{} must have a directory as its parent. Choose a full file path in an existing directory.", path.display())));
    }
    match fs::symlink_metadata(path) {
        Ok(_) => fs::canonicalize(path)
            .map_err(|e| required_path_error(path, "File path", IonError::not_found, e)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(parent.join(leaf)),
        Err(e) => Err(IonError::io(path, e)),
    }
}

#[derive(Debug, PartialEq, Eq)]
struct FileIdentity(u64, u64);

#[cfg(unix)]
fn file_identity(file: &File) -> io::Result<FileIdentity> {
    use std::os::unix::fs::MetadataExt;
    let meta = file.metadata()?;
    Ok(FileIdentity(meta.dev(), meta.ino()))
}

#[cfg(windows)]
fn file_identity(file: &File) -> io::Result<FileIdentity> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
    };
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    // The borrowed File owns a live handle throughout this synchronous call.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(FileIdentity(
        u64::from(info.dwVolumeSerialNumber),
        (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow),
    ))
}

fn same_location(a: &Path, b: &Path) -> IonResult<bool> {
    let canonical_a = canonical_location(a)?;
    let canonical_b = canonical_location(b)?;
    if canonical_a == canonical_b {
        return Ok(true);
    }
    // Windows normally compares names without case. Be conservative even on
    // a directory with case sensitivity enabled; create_new also guards races.
    #[cfg(windows)]
    if canonical_a.to_string_lossy().to_lowercase() == canonical_b.to_string_lossy().to_lowercase()
    {
        return Ok(true);
    }
    // Canonical names alone do not detect hard links. A candidate that opened
    // as another file type is refused even when its peer is missing.
    match (open_regular(a), open_regular(b)) {
        (Ok(file_a), Ok(file_b)) => {
            let identity_a = file_identity(&file_a).map_err(|e| IonError::io(a, e))?;
            let identity_b = file_identity(&file_b).map_err(|e| IonError::io(b, e))?;
            Ok(identity_a == identity_b)
        }
        (Err(e), _) if e.kind() == io::ErrorKind::InvalidData => Err(IonError::io(a, e)),
        (_, Err(e)) if e.kind() == io::ErrorKind::InvalidData => Err(IonError::io(b, e)),
        (Err(e), _) | (_, Err(e)) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        (Err(e), _) => Err(IonError::io(a, e)),
        (_, Err(e)) => Err(IonError::io(b, e)),
    }
}

fn current_files(dir: &Path, paths: Option<&PathSettings>) -> (PathBuf, PathBuf) {
    match paths {
        Some(p) => (
            PathBuf::from(&p.settings_path),
            PathBuf::from(&p.presets_path),
        ),
        None => (dir.join("settings.json"), dir.join("presets.json")),
    }
}

fn source_bytes<T>(
    path: &Path,
    allow_absent: bool,
    label: &str,
    validate: impl FnOnce(&str) -> Result<(), serde_json::Error>,
) -> IonResult<Vec<u8>>
where
    T: Serialize + Default,
{
    let bytes = match read_store(path) {
        Ok(bytes) => bytes,
        Err(e) if allow_absent && e.kind() == io::ErrorKind::NotFound => {
            // A dangling link is not an absent legacy file.
            match fs::symlink_metadata(path) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(IonError::io(path, e)),
                Ok(_) => return Err(IonError::not_found(format!("The current {label} file {} points to a missing file. Restore the file or repair the link.", path.display()))),
            }
            serde_json::to_vec_pretty(&T::default()).map_err(|e| {
                IonError::internal(format!(
                    "Cannot encode default {label} for {}: {e}. Restart ion and try again.",
                    path.display()
                ))
            })?
        }
        Err(e) => return Err(required_path_error(path, label, IonError::not_found, e)),
    };
    let text = std::str::from_utf8(&bytes).map_err(|e| {
        IonError::internal(format!(
            "The current {label} file {} is not valid UTF-8: {e}. Correct the file or restore it from a backup.",
            path.display()
        ))
    })?;
    validate(text)
        .map_err(|e| IonError::internal(format!("Cannot read current {label} from {}: {e}. Correct the file or restore it from a backup.", path.display())))?;
    // Preserve source bytes, including unknown keys and formatting.
    Ok(bytes)
}

struct CopyPlan {
    path: PathBuf,
    bytes: Vec<u8>,
}

struct Prepared {
    paths: PathSettings,
    copies: Vec<CopyPlan>,
    migration: bool,
}

fn prepare(dir: &Path, paths: PathSettings) -> IonResult<Prepared> {
    check_shape(&paths)?;
    readable_dir(
        Path::new(&paths.models_dir),
        "Models directory",
        IonError::not_found,
    )?;
    if let Some(path) = &paths.venv_path {
        if !cfg!(target_os = "macos") {
            return Err(IonError::validation(
                "Python environment overrides are supported only on macOS. Clear the Python environment override.".into(),
            ));
        }
        readable_dir(Path::new(path), "Python environment", IonError::dependency)?;
        readable_file(&Path::new(path).join("bin/python"), "Python interpreter")?;
    }
    if let Some(path) = &paths.llama_server_path {
        if cfg!(target_os = "macos") {
            return Err(IonError::validation(
                "llama-server overrides are unavailable on macOS. Clear the llama-server override."
                    .into(),
            ));
        }
        readable_file(Path::new(path), "llama-server executable")?;
    }
    let bootstrap = dir.join(BOOTSTRAP);
    // Also validates the fixed bootstrap parent before any copies are made.
    canonical_location(&bootstrap)?;
    let previous = configured_at(dir)?;
    let (old_settings, old_presets) = current_files(dir, previous.as_ref());
    for source in [&old_settings, &old_presets] {
        if same_location(source, &bootstrap)? {
            return Err(IonError::internal("A current settings or presets file aliases paths.json. Close ion and restore valid, distinct paths in paths.json.".into()));
        }
    }
    if same_location(&old_settings, &old_presets)? {
        return Err(IonError::internal(
            "Current settings and presets must be distinct files. Close ion and restore valid, distinct paths in paths.json.".into(),
        ));
    }
    let settings = PathBuf::from(&paths.settings_path);
    let presets = PathBuf::from(&paths.presets_path);
    for path in [&settings, &presets] {
        if path
            .file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.starts_with(TEMP_PREFIX))
        {
            return Err(IonError::validation(
                "The settings or presets destination uses ion's reserved temporary filename prefix. Choose a different filename.".into(),
            ));
        }
        // Metadata never opens the path, so a special file cannot block here.
        // Checking the type first keeps a directory or special file a
        // validation error rather than `same_location`'s opened-handle error.
        if let Ok(meta) = fs::metadata(path) {
            if !meta.is_file() {
                return Err(IonError::validation(format!(
                    "{} must be a file path. Choose a filename in an existing directory.",
                    path.display()
                )));
            }
        }
        if same_location(path, &bootstrap)? {
            return Err(IonError::validation("The settings or presets destination aliases paths.json. Choose another destination.".into()));
        }
    }
    if same_location(&settings, &presets)? {
        return Err(IonError::validation(
            "Settings and presets must be distinct files. Choose a different path for one of them."
                .into(),
        ));
    }
    let settings_bytes = source_bytes::<Settings>(
        &old_settings,
        previous.is_none(),
        "settings",
        settings::validate_settings_document,
    )?;
    let presets_bytes =
        source_bytes::<PresetStore>(&old_presets, previous.is_none(), "presets", |text| {
            serde_json::from_str::<PresetStore>(text).map(drop)
        })?;
    let mut copies = Vec::new();
    let mut migration = false;
    for (destination, source, bytes) in [
        (settings, old_settings, settings_bytes),
        (presets, old_presets, presets_bytes),
    ] {
        let same = same_location(&destination, &source)?;
        migration |= !same;
        match fs::symlink_metadata(&destination) {
            Ok(_) if !same => {
                return Err(destination_exists(&destination));
            }
            Ok(_) => {} // Same location: never rewrite the existing original.
            Err(e) if e.kind() == io::ErrorKind::NotFound => copies.push(CopyPlan {
                path: destination,
                bytes,
            }),
            Err(e) => return Err(IonError::io(&destination, e)),
        }
    }
    Ok(Prepared {
        paths,
        copies,
        migration,
    })
}

fn destination_exists(path: &Path) -> IonError {
    IonError::conflict(format!(
        "Destination {} already exists. Choose a different file path in Settings.",
        path.display()
    ))
}

/// Read-only preflight. Caller holds storage_mutex when coordinating with writes.
pub fn validate_paths(root: &DataRoot, paths: PathSettings) -> IonResult<PathSettings> {
    Ok(prepare(&root.config_dir()?, paths)?.paths)
}

pub fn migration_required(root: &DataRoot, paths: &PathSettings) -> IonResult<bool> {
    Ok(prepare(&root.config_dir()?, paths.clone())?.migration)
}

struct OwnedCopy {
    path: PathBuf,
    identity: FileIdentity,
    bytes: Vec<u8>,
}

/// Record only bytes written by this operation, never adopt an external edit
/// as our rollback snapshot. This also accounts for a partially failed write.
fn write_owned(file: &mut File, bytes: &[u8], written: &mut Vec<u8>) -> io::Result<()> {
    while written.len() < bytes.len() {
        match file.write(&bytes[written.len()..]) {
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::WriteZero,
                    "cannot write file",
                ))
            }
            Ok(count) => written.extend_from_slice(&bytes[written.len()..written.len() + count]),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    file.sync_all()
}

// Use the final entry itself, even if another process replaces it with a
// symlink. Opening a substituted Unix FIFO must not block cleanup.
fn regular_read_options() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    options
}

fn regular_file(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return false;
        }
    }
    metadata.is_file()
}

impl OwnedCopy {
    fn remove_if_unchanged(&self) -> IonResult<()> {
        let mut file = match regular_read_options().open(&self.path) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(IonError::io(&self.path, e)),
        };
        let metadata = file.metadata().map_err(|e| IonError::io(&self.path, e))?;
        if !regular_file(&metadata)
            || file_identity(&file).map_err(|e| IonError::io(&self.path, e))? != self.identity
        {
            return Err(IonError::conflict(format!(
                "ion preserved a replaced file during rollback: {}. Review that file before retrying.",
                self.path.display()
            )));
        }
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)
            .map_err(|e| IonError::io(&self.path, e))?;
        if bytes != self.bytes {
            return Err(IonError::conflict(format!(
                "ion preserved a changed file during rollback: {}. Review that file before retrying.",
                self.path.display()
            )));
        }
        drop(file);
        fs::remove_file(&self.path).map_err(|e| IonError::io(&self.path, e))?;
        Ok(())
    }
}

/// Caller MUST hold storage_mutex and reject active downloads before saving.
pub fn save_paths(root: &DataRoot, paths: PathSettings) -> IonResult<PathSettings> {
    save_paths_at(&root.config_dir()?, paths, atomic_write)
}

fn save_paths_at(
    dir: &Path,
    paths: PathSettings,
    publish: impl FnOnce(&Path, &[u8]) -> IonResult<()>,
) -> IonResult<PathSettings> {
    let prepared = prepare(dir, paths)?;
    let bootstrap = dir.join(BOOTSTRAP);
    let bootstrap_bytes = serde_json::to_vec_pretty(&prepared.paths).map_err(|e| {
        IonError::internal(format!(
            "Cannot encode path settings for {}: {e}. Restart ion and try again.",
            bootstrap.display()
        ))
    })?;
    let mut owned = Vec::new();
    let outcome = (|| -> IonResult<()> {
        for copy in prepared.copies {
            let mut options = OpenOptions::new();
            options.read(true).write(true).create_new(true);
            // The relocated Settings and Presets stores are owner-only, as every store write.
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
            let mut file = options.open(&copy.path).map_err(|e| {
                if e.kind() == io::ErrorKind::AlreadyExists {
                    destination_exists(&copy.path)
                } else {
                    IonError::io(&copy.path, e)
                }
            })?;
            let identity = file_identity(&file).map_err(|e| {
                IonError::internal(format!(
                    "Cannot identify the newly created file {}: {e}. Inspect the retained file before retrying.",
                    copy.path.display()
                ))
            })?;
            owned.push(OwnedCopy {
                path: copy.path,
                identity,
                bytes: Vec::new(),
            });
            let copy_state = owned.last_mut().unwrap();
            let write_result = write_owned(&mut file, &copy.bytes, &mut copy_state.bytes)
                .map_err(|e| IonError::io(&copy_state.path, e));
            drop(file);
            write_result?;
        }
        publish(&bootstrap, &bootstrap_bytes)
    })();
    if let Err(error) = outcome {
        let mut failures = Vec::new();
        for copy in owned.iter().rev() {
            if let Err(e) = copy.remove_if_unchanged() {
                failures.push(e.detail());
            }
        }
        return if failures.is_empty() {
            Err(error)
        } else {
            Err(IonError::internal(format!(
                "{} Rollback reported: {}",
                error.detail(),
                failures.join(" ")
            )))
        };
    }
    Ok(prepared.paths)
}

/// The opened handle is not a regular file. Callers match its InvalidData kind.
fn not_regular() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "ion requires a regular file")
}

/// Open for reading, following links to regular files. A Unix FIFO or device
/// cannot block the open, and the opened handle itself must be a regular file.
fn open_regular(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY);
    }
    let file = options.open(path)?;
    if !file.metadata()?.is_file() {
        return Err(not_regular());
    }
    Ok(file)
}

/// Read a store through its opened handle, following links to regular files.
pub(crate) fn read_store(path: &Path) -> io::Result<Vec<u8>> {
    let mut file = open_regular(path)?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Publish a Settings or Presets store. On Unix the temporary file is created
/// owner-only (0600) before any bytes are written, so a save tightens an
/// existing group- or world-readable store and never broadens access: an
/// existing regular target's owner read and write bits cap the mode. The
/// umask may tighten it further; execute and set-ID bits are never copied.
pub(crate) fn atomic_write_store(path: &Path, bytes: &[u8]) -> IonResult<()> {
    atomic_write_store_with(path, bytes, |temp, destination| {
        fs::rename(temp, destination)
    })
}

fn atomic_write_store_with(
    path: &Path,
    bytes: &[u8],
    publish: impl FnOnce(&Path, &Path) -> io::Result<()>,
) -> IonResult<()> {
    let destination = canonical_location(path)?;
    #[cfg(unix)]
    let options = {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let mut options = OpenOptions::new();
        // Metadata never opens the target, so a special file cannot block here.
        match fs::metadata(&destination) {
            Ok(metadata) if metadata.is_file() => {
                options.mode(metadata.permissions().mode() & 0o600);
            }
            Ok(_) => return Err(IonError::io(path, not_regular())),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                options.mode(0o600);
            }
            Err(e) => return Err(IonError::io(path, e)),
        }
        options
    };
    #[cfg(not(unix))]
    let options = OpenOptions::new();
    write_via_temporary(path, &destination, bytes, options, |temp| {
        publish(temp, &destination).map_err(|e| IonError::io(path, e))
    })
}

/// Replace one file through an exclusive temporary file in its existing parent.
/// No remove-then-rename window, no recursive parent creation, no fallback path.
pub(crate) fn atomic_write(path: &Path, bytes: &[u8]) -> IonResult<()> {
    let destination = canonical_location(path)?;
    write_via_temporary(path, &destination, bytes, OpenOptions::new(), |temp| {
        fs::rename(temp, &destination).map_err(|e| IonError::io(path, e))
    })
}

fn write_via_temporary(
    path: &Path,
    destination: &Path,
    bytes: &[u8],
    mut options: OpenOptions,
    publish: impl FnOnce(&Path) -> IonResult<()>,
) -> IonResult<()> {
    options.read(true).write(true).create_new(true);
    let parent = destination.parent().ok_or_else(|| {
        IonError::validation(format!(
            "{} has no parent directory. Enter a full file path.",
            path.display()
        ))
    })?;
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let mut created = None;
    for _ in 0..16 {
        let sequence = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let temp = parent.join(format!(
            "{TEMP_PREFIX}{}-{nonce}-{sequence}.tmp",
            std::process::id()
        ));
        match options.open(&temp) {
            Ok(file) => {
                created = Some((temp, file));
                break;
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(IonError::io(&temp, e)),
        }
    }
    let (temp, mut file) = created.ok_or_else(|| IonError::conflict(format!(
        "Cannot allocate an exclusive temporary file for {}. Wait for other writes to finish, then try again.",
        path.display()
    )))?;
    let identity = file_identity(&file).map_err(|e| {
        IonError::internal(format!(
            "Cannot identify temporary file {}: {e}. Inspect the retained file before retrying.",
            temp.display()
        ))
    })?;
    let mut copy = OwnedCopy {
        path: temp,
        identity,
        bytes: Vec::new(),
    };
    let written = write_owned(&mut file, bytes, &mut copy.bytes);
    drop(file);
    let outcome = written
        .map_err(|e| IonError::io(&copy.path, e))
        .and_then(|_| publish(&copy.path));
    finish_atomic_write(outcome, &copy)
}

fn finish_atomic_write(outcome: IonResult<()>, copy: &OwnedCopy) -> IonResult<()> {
    outcome.map_err(|error| match copy.remove_if_unchanged() {
        Ok(()) => error,
        Err(cleanup) => IonError::internal(format!(
            "{} Rollback reported: {}",
            error.detail(),
            cleanup.detail()
        )),
    })
}

/// Test support: run one test in a child process with `env` set, waiting at
/// most ten seconds. The child must create `marker`, so a misnamed test that
/// runs nothing cannot pass. A timed-out child is killed and reaped.
#[cfg(all(test, unix))]
pub(crate) fn bounded_child(
    test: &str,
    env: &[(&str, &std::ffi::OsStr)],
    marker: &Path,
) -> Result<(), String> {
    use std::process::Command;
    use std::time::{Duration, Instant};

    let _forks = crate::commands::server::FORKS.blocking_read();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test])
        .envs(env.iter().copied())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            if !status.success() {
                return Err(format!("{test} failed: {status}"));
            }
            if !marker.exists() {
                return Err(format!("{test} ran no fixture"));
            }
            return Ok(());
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("{test} timed out"));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            // macOS's per-user temp folder is long; socket fixtures must fit in
            // its 104-byte socket path limit.
            let base = if cfg!(target_os = "macos") {
                PathBuf::from("/tmp")
            } else {
                std::env::temp_dir()
            };
            let dir = base.join(format!(
                "ion-llm-paths-test-{}-{}-{}",
                std::process::id(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_nanos(),
                NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&dir).unwrap();
            fs::create_dir(dir.join("models")).unwrap();
            fs::create_dir(dir.join("moved")).unwrap();
            Self(dir)
        }
        fn request(&self) -> PathSettings {
            PathSettings {
                models_dir: self.0.join("models").to_string_lossy().into_owned(),
                venv_path: None,
                llama_server_path: None,
                settings_path: self
                    .0
                    .join("moved/settings.json")
                    .to_string_lossy()
                    .into_owned(),
                presets_path: self
                    .0
                    .join("moved/presets.json")
                    .to_string_lossy()
                    .into_owned(),
            }
        }
        fn originals(&self) {
            fs::write(
                self.0.join("settings.json"),
                b"{\"default_port\":8123,\"future_key\":true}\n",
            )
            .unwrap();
            fs::write(
                self.0.join("presets.json"),
                b"{\"presets\":[],\"default_id\":null}\n",
            )
            .unwrap();
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn fr10_store_destination_exists() {
        let f = Fixture::new();
        f.originals();
        let request = f.request();
        fs::write(&request.presets_path, b"keep my data").unwrap();
        let error = prepare(&f.0, request.clone()).err().unwrap();
        let payload = serde_json::to_value(error).unwrap();
        assert_eq!(payload["error"]["code"], "conflict");
        assert_eq!(payload["error"]["retryable"], true);
        assert_eq!(fs::read(&request.presets_path).unwrap(), b"keep my data");
        assert!(!Path::new(&request.settings_path).exists());
    }

    #[test]
    fn fr10_store_atomic_replace_failure_names_destination() {
        let f = Fixture::new();
        let path = f.0.join("moved");
        let error = atomic_write(&path, b"should not replace a directory").unwrap_err();
        let payload = serde_json::to_value(error).unwrap();
        assert_eq!(payload["error"]["code"], "internal");
        assert_eq!(payload["error"]["retryable"], false);
        let message = payload["error"]["message"].as_str().unwrap();
        assert!(message.contains(&*path.to_string_lossy()));
        assert_eq!(
            payload["error"]["details"]["path"],
            path.to_string_lossy().as_ref()
        );
        assert!(path.is_dir());
    }

    #[test]
    fn fr10_store_atomic_cleanup_failure_retains_publish_failure() {
        let f = Fixture::new();
        let destination = f.0.join("settings.json");
        let temporary = f.0.join(".ion-llm-write-changed.tmp");
        fs::write(&temporary, b"another writer's bytes").unwrap();
        let copy = OwnedCopy {
            path: temporary.clone(),
            identity: file_identity(&File::open(&temporary).unwrap()).unwrap(),
            bytes: b"ion's bytes".to_vec(),
        };
        let publish_error = IonError::io(
            &destination,
            io::Error::new(io::ErrorKind::PermissionDenied, "publication refused"),
        );
        let error = finish_atomic_write(Err(publish_error), &copy).unwrap_err();
        let payload = serde_json::to_value(error).unwrap();
        assert_eq!(payload["error"]["code"], "internal");
        assert_eq!(payload["error"]["retryable"], false);
        let message = payload["error"]["message"].as_str().unwrap();
        assert!(message.contains(&*destination.to_string_lossy()));
        assert!(message.contains("publication refused"));
        assert!(message.contains(&*temporary.to_string_lossy()));
        assert!(message.contains("preserved a changed file"));
        assert_eq!(fs::read(&temporary).unwrap(), b"another writer's bytes");
        assert!(!destination.exists());
    }

    #[test]
    fn migration_preserves_bytes_originals_and_reloads_all_overrides() {
        let f = Fixture::new();
        f.originals();
        #[cfg_attr(target_os = "macos", allow(unused_mut))] // Only the block below changes it.
        let mut request = f.request();
        #[cfg(not(target_os = "macos"))]
        {
            let engine = f.0.join("test-engine");
            fs::write(&engine, b"fixture").unwrap();
            request.llama_server_path = Some(engine.to_string_lossy().into_owned());
        }
        assert!(prepare(&f.0, request.clone()).unwrap().migration);
        save_paths_at(&f.0, request.clone(), atomic_write).unwrap();
        assert_eq!(configured_at(&f.0).unwrap(), Some(request.clone()));
        assert_eq!(
            fs::read(&request.settings_path).unwrap(),
            fs::read(f.0.join("settings.json")).unwrap()
        );
        assert_eq!(
            fs::read(&request.presets_path).unwrap(),
            fs::read(f.0.join("presets.json")).unwrap()
        );
        assert!(!prepare(&f.0, request.clone()).unwrap().migration);
        let before = file_identity(&File::open(&request.settings_path).unwrap()).unwrap();
        save_paths_at(&f.0, request.clone(), atomic_write).unwrap();
        assert_eq!(
            before,
            file_identity(&File::open(&request.settings_path).unwrap()).unwrap()
        );
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn save_paths_clears_the_engine_path_only_when_asked_and_never_rewrites_settings() {
        let f = Fixture::new();
        f.originals();
        let mut request = f.request();
        let engine = f.0.join("test-engine");
        fs::write(&engine, b"fixture").unwrap();
        request.llama_server_path = Some(engine.to_string_lossy().into_owned());
        save_paths_at(&f.0, request.clone(), atomic_write).unwrap();
        assert_eq!(
            configured_at(&f.0).unwrap().unwrap().llama_server_path,
            request.llama_server_path
        );
        let settings = fs::read(&request.settings_path).unwrap();
        // A save that names the same engine keeps it.
        save_paths_at(&f.0, request.clone(), atomic_write).unwrap();
        assert_eq!(
            configured_at(&f.0).unwrap().unwrap().llama_server_path,
            request.llama_server_path
        );
        // Blanking the field and saving paths is the explicit clear.
        request.llama_server_path = None;
        save_paths_at(&f.0, request.clone(), atomic_write).unwrap();
        assert_eq!(
            configured_at(&f.0).unwrap().unwrap().llama_server_path,
            None
        );
        assert_eq!(fs::read(&request.settings_path).unwrap(), settings);
    }

    #[test]
    fn absent_legacy_files_get_typed_defaults_without_creating_source_files() {
        let f = Fixture::new();
        let request = f.request();
        save_paths_at(&f.0, request.clone(), atomic_write).unwrap();
        let settings: Settings =
            serde_json::from_slice(&fs::read(&request.settings_path).unwrap()).unwrap();
        let presets: PresetStore =
            serde_json::from_slice(&fs::read(&request.presets_path).unwrap()).unwrap();
        assert_eq!(settings.default_port, Settings::default().default_port);
        assert!(presets.presets.is_empty());
        assert!(!f.0.join("settings.json").exists());
        assert!(!f.0.join("presets.json").exists());
        #[cfg(unix)]
        for path in [&request.settings_path, &request.presets_path] {
            assert_eq!(mode(Path::new(path)), 0o600, "{path} is owner-only");
        }
    }

    #[test]
    fn publish_failure_rolls_back_only_new_copies_and_preserves_manifest() {
        let f = Fixture::new();
        f.originals();
        let request = f.request();
        let error = save_paths_at(&f.0, request.clone(), |_, _| {
            Err(IonError::internal("injected publish failure".into()))
        })
        .unwrap_err();
        assert!(error.to_string().contains("injected"));
        assert!(!Path::new(&request.settings_path).exists());
        assert!(!Path::new(&request.presets_path).exists());
        assert!(!f.0.join(BOOTSTRAP).exists());
        assert!(f.0.join("settings.json").exists());
        assert!(f.0.join("presets.json").exists());
    }

    #[test]
    fn failed_second_migration_preserves_previous_bootstrap_and_active_files() {
        let f = Fixture::new();
        f.originals();
        let current = f.request();
        save_paths_at(&f.0, current.clone(), atomic_write).unwrap();
        let manifest = fs::read(f.0.join(BOOTSTRAP)).unwrap();
        fs::create_dir(f.0.join("next")).unwrap();
        let mut next = current.clone();
        next.settings_path =
            f.0.join("next/settings.json")
                .to_string_lossy()
                .into_owned();
        next.presets_path = f.0.join("next/presets.json").to_string_lossy().into_owned();
        assert!(
            save_paths_at(&f.0, next.clone(), |_, _| Err(IonError::internal(
                "publish failure".into()
            )))
            .is_err()
        );
        assert_eq!(fs::read(f.0.join(BOOTSTRAP)).unwrap(), manifest);
        assert_eq!(configured_at(&f.0).unwrap(), Some(current.clone()));
        assert!(Path::new(&current.settings_path).exists());
        assert!(Path::new(&current.presets_path).exists());
        assert!(!Path::new(&next.settings_path).exists());
        assert!(!Path::new(&next.presets_path).exists());
    }

    #[test]
    fn rollback_preserves_a_copy_changed_by_another_writer() {
        let f = Fixture::new();
        f.originals();
        let request = f.request();
        let destination = request.settings_path.clone();
        let error = save_paths_at(&f.0, request.clone(), |_, _| {
            fs::write(&destination, b"external edit")
                .map_err(|e| IonError::io(Path::new(&destination), e))?;
            Err(IonError::internal("injected failure".into()))
        })
        .unwrap_err();
        assert!(error.to_string().contains("preserved a changed file"));
        assert_eq!(fs::read(&destination).unwrap(), b"external edit");
        assert!(!Path::new(&request.presets_path).exists());
    }

    #[test]
    fn existing_destinations_and_aliases_are_rejected_without_writes() {
        let f = Fixture::new();
        f.originals();
        let mut request = f.request();
        fs::write(&request.presets_path, b"do not overwrite").unwrap();
        assert!(prepare(&f.0, request.clone()).is_err());
        assert!(!Path::new(&request.settings_path).exists());
        request.presets_path =
            f.0.join("moved/../moved/settings.json")
                .to_string_lossy()
                .into_owned();
        assert!(prepare(&f.0, request.clone())
            .err()
            .unwrap()
            .to_string()
            .contains("distinct"));
        request.presets_path = f.0.join(BOOTSTRAP).to_string_lossy().into_owned();
        assert!(prepare(&f.0, request).is_err());
    }

    #[test]
    fn hardlink_alias_is_same_source_but_not_a_distinct_store() {
        let f = Fixture::new();
        f.originals();
        let mut request = f.request();
        fs::hard_link(f.0.join("settings.json"), &request.settings_path).unwrap();
        assert!(same_location(
            Path::new(&request.settings_path),
            &f.0.join("settings.json")
        )
        .unwrap());
        fs::hard_link(f.0.join("settings.json"), &request.presets_path).unwrap();
        assert!(prepare(&f.0, request.clone()).is_err());
        request.presets_path = f.0.join("presets.json").to_string_lossy().into_owned();
        let plan = prepare(&f.0, request).unwrap();
        assert!(!plan.migration);
        assert!(plan.copies.is_empty());
    }

    #[test]
    fn fr11_migration_rejects_invalid_settings_documents_without_writes() {
        for (kind, original) in [
            (
                "invalid UTF-8",
                &b"{\"default_port\":8123,\"future_key\":\"\xff\"}"[..],
            ),
            ("positional JSON array", &br#"["127.0.0.1",9123]"#[..]),
        ] {
            let fixture = Fixture::new();
            fixture.originals();
            let source = fixture.0.join("settings.json");
            fs::write(&source, original).unwrap();
            let request = fixture.request();

            let result = save_paths_at(&fixture.0, request.clone(), atomic_write);
            assert!(result.is_err(), "Migration accepted {kind}");
            assert_eq!(fs::read(&source).unwrap(), original);
            assert!(recovery::archives_at(&source).unwrap().is_empty());
            assert!(!Path::new(&request.settings_path).exists());
            assert!(!Path::new(&request.presets_path).exists());
            assert!(!fixture.0.join(BOOTSTRAP).exists());
        }
    }

    #[test]
    fn bad_sources_and_missing_custom_paths_never_fall_back() {
        let f = Fixture::new();
        f.originals();
        let request = f.request();
        fs::write(f.0.join("presets.json"), b"{broken").unwrap();
        assert!(save_paths_at(&f.0, request.clone(), atomic_write).is_err());
        assert!(!Path::new(&request.settings_path).exists());
        f.originals();
        save_paths_at(&f.0, request.clone(), atomic_write).unwrap();
        fs::remove_file(&request.settings_path).unwrap();
        assert!(prepare(&f.0, request.clone()).is_err());
        assert_eq!(configured_at(&f.0).unwrap(), Some(request));
        fs::write(f.0.join(BOOTSTRAP), b"{broken").unwrap();
        assert!(configured_at(&f.0).is_err());
    }

    #[test]
    fn missing_parents_relative_paths_and_reserved_names_are_rejected() {
        let f = Fixture::new();
        let mut request = f.request();
        request.settings_path =
            f.0.join("absent/settings.json")
                .to_string_lossy()
                .into_owned();
        assert!(prepare(&f.0, request).is_err());
        assert!(!f.0.join("absent").exists());
        let mut request = f.request();
        request.models_dir = "relative".into();
        assert!(prepare(&f.0, request).is_err());
        let mut request = f.request();
        request.settings_path =
            f.0.join("moved/.ion-llm-write-reserved.tmp")
                .to_string_lossy()
                .into_owned();
        assert!(prepare(&f.0, request).is_err());
    }

    #[test]
    fn invalid_model_directory_and_platform_engine_paths_are_rejected() {
        let f = Fixture::new();
        let mut request = f.request();
        request.models_dir = f.0.join("missing-models").to_string_lossy().into_owned();
        let error = prepare(&f.0, request).err().unwrap();
        assert_eq!(
            serde_json::to_value(error).unwrap()["error"]["code"],
            "not_found"
        );
        let mut request = f.request();
        request.llama_server_path = Some(f.0.join("missing-engine").to_string_lossy().into_owned());
        let error = prepare(&f.0, request).err().unwrap();
        let expected = if cfg!(target_os = "macos") {
            "validation.failed"
        } else {
            "dependency.missing"
        };
        assert_eq!(
            serde_json::to_value(error).unwrap()["error"]["code"],
            expected
        );
        let mut request = f.request();
        request.venv_path = Some(f.0.join("models").to_string_lossy().into_owned());
        // Unsupported off macOS; on macOS rejected because bin/python is absent.
        let error = prepare(&f.0, request).err().unwrap();
        let expected = if cfg!(target_os = "macos") {
            "dependency.missing"
        } else {
            "validation.failed"
        };
        assert_eq!(
            serde_json::to_value(error).unwrap()["error"]["code"],
            expected
        );
        assert!(!f.0.join(BOOTSTRAP).exists());
    }

    #[cfg(windows)]
    #[test]
    fn windows_case_alias_destinations_are_rejected() {
        let f = Fixture::new();
        let mut request = f.request();
        request.presets_path =
            f.0.join("moved/SETTINGS.JSON")
                .to_string_lossy()
                .into_owned();
        assert!(prepare(&f.0, request).is_err());
        assert!(!f.0.join(BOOTSTRAP).exists());
    }

    #[test]
    fn inaccessible_configured_models_path_remains_explicit() {
        let f = Fixture::new();
        let mut request = f.request();
        // Syntax-only UNC fixture: do not contact a network share during tests.
        #[cfg(windows)]
        {
            request.models_dir = r"\\ion-llm-test.invalid\missing-share\models".into();
        }
        #[cfg(not(windows))]
        {
            request.models_dir = f.0.join("offline/models").to_string_lossy().into_owned();
        }
        fs::write(f.0.join(BOOTSTRAP), serde_json::to_vec(&request).unwrap()).unwrap();
        assert_eq!(configured_at(&f.0).unwrap(), Some(request));
    }

    #[test]
    fn fr11_failed_publication_preserves_existing_valid_file() {
        let fixture = Fixture::new();
        let directory = fixture.0.join("moved");
        let path = directory.join("presets.json");
        let original = br#"{"presets":[],"default_id":null}"#;
        let replacement = br#"{"presets":[],"default_id":null,"future":true}"#;
        fs::write(&path, original).unwrap();

        let error = write_via_temporary(&path, &path, replacement, OpenOptions::new(), |temp| {
            assert_eq!(fs::read(temp).unwrap(), replacement);
            assert_eq!(fs::read(&path).unwrap(), original);
            Err(IonError::internal(
                "Simulated failure before publication.".into(),
            ))
        })
        .unwrap_err();

        assert!(error
            .detail()
            .contains("Simulated failure before publication."));
        assert_eq!(fs::read(&path).unwrap(), original);
        assert_eq!(fs::read_dir(&directory).unwrap().count(), 1);
    }

    #[test]
    fn atomic_replace_and_failed_publish_leave_no_temporary_file() {
        let f = Fixture::new();
        let path = f.0.join("atomic.json");
        atomic_write(&path, b"old").unwrap();
        atomic_write(&path, b"new").unwrap();
        assert_eq!(fs::read(path).unwrap(), b"new");
        assert!(atomic_write(&f.0.join("moved"), b"not a directory").is_err());
        assert!(fs::read_dir(&f.0).unwrap().all(|e| !e
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(TEMP_PREFIX)));
    }

    fn no_temporary_files(dir: &Path) -> bool {
        fs::read_dir(dir).unwrap().all(|e| {
            !e.unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(TEMP_PREFIX)
        })
    }

    #[test]
    fn fr11_store_writer_refuses_a_directory_without_a_temporary_file() {
        let f = Fixture::new();
        let path = f.0.join("moved");
        let error = atomic_write_store(&path, b"not a directory").unwrap_err();
        // On Unix the type check refuses it before any temporary file, not the rename.
        #[cfg(unix)]
        assert!(error.detail().contains("regular file"), "{error}");
        #[cfg(not(unix))]
        drop(error);
        assert!(path.is_dir());
        assert!(no_temporary_files(&f.0));
    }

    /// A rename would silently replace a FIFO or socket; the store writer refuses it.
    /// The writer only stats the target, so no bounded child is needed.
    #[cfg(unix)]
    #[test]
    fn fr11_store_writer_refuses_special_targets_without_replacing_them() {
        use std::os::unix::fs::{symlink, FileTypeExt};
        use std::os::unix::net::UnixListener;

        let f = Fixture::new();
        let fifo = f.0.join("settings.json");
        mkfifo(&fifo);
        let socket = f.0.join("presets.json");
        drop(UnixListener::bind(&socket).unwrap());
        let link = f.0.join("link.json");
        symlink(&fifo, &link).unwrap();
        for path in [&fifo, &socket, &link] {
            let error = atomic_write_store(path, b"new").unwrap_err();
            assert!(
                error.detail().contains("regular file"),
                "{}: {error}",
                path.display()
            );
        }
        assert!(fs::symlink_metadata(&fifo).unwrap().file_type().is_fifo());
        assert!(fs::symlink_metadata(&socket)
            .unwrap()
            .file_type()
            .is_socket());
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
        assert!(no_temporary_files(&f.0));
    }

    #[cfg(unix)]
    fn mode(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path).unwrap().permissions().mode() & 0o7777
    }

    #[cfg(unix)]
    #[test]
    fn fr11_store_writes_cap_modes_at_creation_under_permissive_umask() {
        use std::os::unix::fs::{symlink, PermissionsExt};

        const MARKER: &str = "ION_TEST_STORE_MODE_MARKER";
        let Some(marker) = std::env::var_os(MARKER) else {
            let f = Fixture::new();
            let marker = f.0.join("child-done");
            bounded_child(
                "paths::tests::fr11_store_writes_cap_modes_at_creation_under_permissive_umask",
                &[(MARKER, marker.as_os_str())],
                &marker,
            )
            .unwrap();
            return;
        };
        let f = Fixture::new();
        let set = |path: &Path, mode| {
            fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
        };
        // The test child runs only this fixture. Keep the parent's umask untouched.
        let previous_umask = unsafe { libc::umask(0) };
        // Existing files: the owner-only ceiling applies before any bytes are written.
        for (before, after) in [
            (0o600, 0o600),
            (0o640, 0o600),
            (0o644, 0o600),
            (0o755, 0o600),
            (0o400, 0o400),
        ] {
            let path = f.0.join(format!("store-{before:o}.json"));
            fs::write(&path, b"old").unwrap();
            set(&path, before);
            atomic_write_store_with(&path, b"new", |temp, destination| {
                assert_eq!(mode(temp), after, "temporary file for mode {before:o}");
                assert_eq!(fs::read(destination).unwrap(), b"old");
                fs::rename(temp, destination)
            })
            .unwrap();
            assert_eq!(mode(&path), after, "published file for mode {before:o}");
            assert_eq!(fs::read(&path).unwrap(), b"new");
        }
        // A missing file is created owner-only.
        let created = f.0.join("created.json");
        atomic_write_store(&created, b"new").unwrap();
        assert_eq!(mode(&created), 0o600);
        // A link to a regular file publishes at its target and keeps the target's mode.
        let target = f.0.join("target.json");
        let link = f.0.join("link.json");
        fs::write(&target, b"old").unwrap();
        set(&target, 0o600);
        symlink(&target, &link).unwrap();
        atomic_write_store(&link, b"new").unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(
            (mode(&target), fs::read(&target).unwrap()),
            (0o600, b"new".to_vec())
        );
        // A failure before publication keeps the original bytes and mode.
        let kept = f.0.join("kept.json");
        fs::write(&kept, b"old").unwrap();
        set(&kept, 0o600);
        let error = atomic_write_store_with(&kept, b"new", |_, _| {
            Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "publication refused",
            ))
        })
        .unwrap_err();
        unsafe { libc::umask(previous_umask) };
        assert!(error.detail().contains("publication refused"));
        assert_eq!(
            (mode(&kept), fs::read(&kept).unwrap()),
            (0o600, b"old".to_vec())
        );
        assert!(no_temporary_files(&f.0));
        fs::write(marker, b"").unwrap();
    }

    #[cfg(unix)]
    fn mkfifo(path: &Path) {
        use std::os::unix::ffi::OsStrExt;
        let name = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
        // No process opens it for writing, so a blocking open would hang.
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
    }

    /// Every entry below `dir` except the child's marker, with its type and a
    /// regular file's bytes. Links and special files are never followed or opened.
    #[cfg(unix)]
    fn snapshot(dir: &Path) -> Vec<(PathBuf, String, Vec<u8>)> {
        let mut entries = Vec::new();
        let mut pending = vec![dir.to_path_buf()];
        while let Some(next) = pending.pop() {
            for entry in fs::read_dir(&next).unwrap() {
                let path = entry.unwrap().path();
                if path.file_name().is_some_and(|name| name == "child-done") {
                    continue;
                }
                let kind = fs::symlink_metadata(&path).unwrap().file_type();
                let bytes = if kind.is_file() {
                    fs::read(&path).unwrap()
                } else {
                    Vec::new()
                };
                if kind.is_dir() {
                    pending.push(path.clone());
                }
                entries.push((path, format!("{kind:?}"), bytes));
            }
        }
        entries.sort();
        entries
    }

    #[cfg(unix)]
    #[test]
    fn fr11_preflight_rejects_special_files_without_waiting() {
        use std::os::unix::fs::symlink;
        use std::os::unix::net::UnixListener;

        const CASE: &str = "ION_TEST_PREFLIGHT_CASE";
        const DIR: &str = "ION_TEST_PREFLIGHT_DIR";
        const OFFENDING: &str = "ION_TEST_PREFLIGHT_OFFENDING";
        if let Some(case) = std::env::var_os(CASE) {
            let case = case.into_string().unwrap();
            // The parent owns and removes the fixture directory.
            let f =
                std::mem::ManuallyDrop::new(Fixture(PathBuf::from(std::env::var_os(DIR).unwrap())));
            let offending = PathBuf::from(std::env::var_os(OFFENDING).unwrap());
            let shown = offending.display().to_string();
            let missing = f.0.join("missing.json");
            match case.as_str() {
                "same-location" => {
                    for result in [
                        same_location(&offending, &missing),
                        same_location(&missing, &offending),
                    ] {
                        assert!(result.unwrap_err().detail().contains(&shown));
                    }
                }
                "source-bytes" => {
                    let error = source_bytes::<Settings>(
                        &offending,
                        true,
                        "settings",
                        settings::validate_settings_document,
                    )
                    .unwrap_err();
                    assert!(error.detail().contains("regular file"), "{error}");
                }
                "readable-file" => {
                    let error = readable_file(&offending, "llama-server executable").unwrap_err();
                    assert!(error.detail().contains(&shown), "{error}");
                }
                "open-handle" => {
                    // The opened handle's own type decides, also through a link.
                    let link = f.0.join("pipe-link");
                    for path in [&offending, &link] {
                        let error = open_regular(path).unwrap_err();
                        assert_eq!(error.kind(), io::ErrorKind::InvalidData, "{error}");
                        assert_eq!(
                            read_store(path).unwrap_err().kind(),
                            io::ErrorKind::InvalidData
                        );
                    }
                }
                _ => {
                    let mut request = f.request();
                    if case == "engine" {
                        request.llama_server_path = Some(shown.clone());
                    }
                    // Mirror update_paths: the preflight runs under the storage mutex.
                    let result = {
                        let _storage = storage_mutex().lock().unwrap();
                        save_paths_at(&f.0, request, atomic_write)
                    };
                    let error = result.unwrap_err();
                    drop(storage_mutex().lock().unwrap());
                    assert!(error.detail().contains(&shown), "{case}: {error}");
                    // A destination of the wrong type is the user's choice to correct.
                    if case.ends_with("destination") {
                        let code = &serde_json::to_value(&error).unwrap()["error"]["code"];
                        assert_eq!(code, "validation.failed", "{case}: {error}");
                    }
                }
            }
            fs::write(f.0.join("child-done"), b"").unwrap();
            return;
        }

        let mut cases = vec![
            "settings-source",
            "presets-source",
            "configured-source",
            "destination",
            "directory-destination",
            "linked-source",
            "directory-source",
            "socket-source",
            "socket-destination",
            "same-location",
            "source-bytes",
            "readable-file",
            "open-handle",
        ];
        if !cfg!(target_os = "macos") {
            cases.push("engine");
        }
        let mut failures = Vec::new();
        for case in cases {
            let f = Fixture::new();
            f.originals();
            let offending = match case {
                "settings-source" | "presets-source" => {
                    let path = f.0.join(if case == "settings-source" {
                        "settings.json"
                    } else {
                        "presets.json"
                    });
                    fs::remove_file(&path).unwrap();
                    mkfifo(&path);
                    path
                }
                "configured-source" => {
                    let current = f.0.join("current");
                    fs::create_dir(&current).unwrap();
                    fs::copy(f.0.join("settings.json"), current.join("settings.json")).unwrap();
                    mkfifo(&current.join("presets.json"));
                    let mut configured = f.request();
                    configured.settings_path =
                        current.join("settings.json").to_string_lossy().into_owned();
                    configured.presets_path =
                        current.join("presets.json").to_string_lossy().into_owned();
                    fs::write(
                        f.0.join(BOOTSTRAP),
                        serde_json::to_vec(&configured).unwrap(),
                    )
                    .unwrap();
                    current.join("presets.json")
                }
                "destination" => {
                    let path = f.0.join("moved/presets.json");
                    mkfifo(&path);
                    path
                }
                "linked-source" => {
                    let path = f.0.join("settings.json");
                    fs::remove_file(&path).unwrap();
                    mkfifo(&f.0.join("pipe"));
                    symlink(f.0.join("pipe"), &path).unwrap();
                    path
                }
                "directory-source" => {
                    let path = f.0.join("settings.json");
                    fs::remove_file(&path).unwrap();
                    fs::create_dir(&path).unwrap();
                    path
                }
                "directory-destination" => {
                    let path = f.0.join("moved/presets.json");
                    fs::create_dir(&path).unwrap();
                    path
                }
                "socket-source" | "socket-destination" => {
                    let path = f.0.join(if case == "socket-source" {
                        "settings.json"
                    } else {
                        "moved/presets.json"
                    });
                    let _ = fs::remove_file(&path);
                    // A setup failure is reported with this case, not in place of every case.
                    match UnixListener::bind(&path) {
                        Ok(listener) => drop(listener),
                        Err(e) => {
                            failures.push(format!("{case}: cannot bind the fixture socket: {e}"));
                            continue;
                        }
                    }
                    path
                }
                "open-handle" => {
                    let path = f.0.join("pipe");
                    mkfifo(&path);
                    symlink(&path, f.0.join("pipe-link")).unwrap();
                    path
                }
                _ => {
                    let path = f.0.join("pipe");
                    mkfifo(&path);
                    path
                }
            };
            let before = snapshot(&f.0);
            let marker = f.0.join("child-done");
            let outcome = bounded_child(
                "paths::tests::fr11_preflight_rejects_special_files_without_waiting",
                &[
                    (CASE, std::ffi::OsStr::new(case)),
                    (DIR, f.0.as_os_str()),
                    (OFFENDING, offending.as_os_str()),
                ],
                &marker,
            );
            match outcome {
                // No copies, temporary files or locator changes; the special file remains.
                Ok(()) if snapshot(&f.0) == before => {}
                Ok(()) => failures.push(format!("{case}: the fixture changed")),
                Err(e) => failures.push(format!("{case}: {e}")),
            }
        }
        assert!(failures.is_empty(), "{failures:#?}");
    }

    #[cfg(unix)]
    #[test]
    fn fr11_linked_regular_sources_migrate_and_dangling_links_fail() {
        use std::os::unix::fs::symlink;

        let f = Fixture::new();
        f.originals();
        let source = f.0.join("settings.json");
        let target = f.0.join("real-settings.json");
        fs::rename(&source, &target).unwrap();
        symlink(&target, &source).unwrap();
        assert!(same_location(&source, &target).unwrap());
        let request = f.request();
        save_paths_at(&f.0, request.clone(), atomic_write).unwrap();
        assert_eq!(
            fs::read(&request.settings_path).unwrap(),
            fs::read(&target).unwrap()
        );
        assert!(fs::symlink_metadata(&source).unwrap().is_symlink());

        let f = Fixture::new();
        f.originals();
        let source = f.0.join("settings.json");
        fs::remove_file(&source).unwrap();
        symlink(f.0.join("absent.json"), &source).unwrap();
        let error = save_paths_at(&f.0, f.request(), atomic_write).unwrap_err();
        assert!(
            error.detail().contains(&source.display().to_string()),
            "{error}"
        );
        assert!(!f.0.join(BOOTSTRAP).exists());
        assert!(!Path::new(&f.request().settings_path).exists());
    }

    /// A lock held by stalled work: the bounded wait gives up at its deadline
    /// with the typed busy error, and the work it guards never runs, also
    /// after the holder lets go. A wait with time to spare then gets it.
    #[test]
    fn storage_wait_gives_up_at_its_deadline_and_never_runs_the_commit_late() {
        use std::sync::atomic::AtomicBool;
        use std::sync::{mpsc, Arc};
        use std::time::{Duration, Instant};

        let lock = Arc::new(Mutex::new(()));
        let wrote = Arc::new(AtomicBool::new(false));
        let (held_tx, held) = mpsc::channel();
        let (release, release_rx) = mpsc::channel::<()>();
        let holder = {
            let lock = Arc::clone(&lock);
            std::thread::spawn(move || {
                let _held = lock.lock().unwrap();
                held_tx.send(()).unwrap();
                let _ = release_rx.recv();
            })
        };
        held.recv().unwrap();
        let (done_tx, done) = mpsc::channel();
        let waiter = {
            let (lock, wrote) = (Arc::clone(&lock), Arc::clone(&wrote));
            std::thread::spawn(move || {
                let result = lock_by(&lock, Instant::now() + Duration::from_millis(40))
                    .map(|_guard| wrote.store(true, Ordering::SeqCst));
                done_tx.send(result).unwrap();
            })
        };
        let given_up = done.recv_timeout(Duration::from_secs(10));
        release.send(()).unwrap();
        holder.join().unwrap();
        waiter.join().unwrap();
        let error = given_up
            .expect("the bounded wait ends while the lock is still held")
            .unwrap_err();
        assert_eq!(
            error.conflict_kind(),
            Some(crate::error::ConflictKind::PathsBusy)
        );
        assert!(!wrote.load(Ordering::SeqCst), "the commit never runs late");

        lock_by(&lock, Instant::now() + Duration::from_secs(10))
            .map(|_guard| wrote.store(true, Ordering::SeqCst))
            .unwrap();
        assert!(wrote.load(Ordering::SeqCst));
    }
}
