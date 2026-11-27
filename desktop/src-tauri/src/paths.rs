//! Path overrides live at the fixed legacy config location. Callers serialize
//! path changes, settings/preset writes and download admission with STORAGE.
//! Getters deliberately do not lock, so a guarded mutation may call them.
use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::commands::{presets::PresetStore, settings::Settings};
use crate::{HerdError, HerdResult};

static STORAGE: Mutex<()> = Mutex::new(());
static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);
const BOOTSTRAP: &str = "paths.json";
const TEMP_PREFIX: &str = ".herd-write-";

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

/// Resolve, but never create, the original platform-specific config directory.
pub fn default_config_dir() -> HerdResult<PathBuf> {
    dirs::config_dir()
        .map(|p| p.join("com.herd.app"))
        .ok_or_else(|| HerdError::System("no config directory available".into()))
}

/// Machine-local engine assets and credentials. This is deliberately separate
/// from the fixed legacy bootstrap and the user's chosen settings/preset paths.
pub(crate) fn local_data_dir() -> HerdResult<PathBuf> {
    #[cfg(windows)]
    let base = dirs::config_local_dir();
    #[cfg(not(windows))]
    let base = dirs::data_local_dir();
    base
        .map(|p| p.join("com.herd.app"))
        .ok_or_else(|| HerdError::System("no local application data directory available".into()))
}

pub fn configured() -> HerdResult<Option<PathSettings>> {
    configured_at(&default_config_dir()?)
}

pub fn settings_path() -> HerdResult<PathBuf> {
    let dir = default_config_dir()?;
    Ok(configured_at(&dir)?
        .map(|p| PathBuf::from(p.settings_path))
        .unwrap_or_else(|| dir.join("settings.json")))
}

fn problem(message: impl Into<String>) -> HerdError {
    HerdError::System(message.into())
}

fn absolute(value: &str, label: &str) -> HerdResult<PathBuf> {
    let path = PathBuf::from(value);
    if value.trim().is_empty() || !path.is_absolute() {
        return Err(problem(format!("{label} must be an absolute path")));
    }
    Ok(path)
}

fn check_shape(paths: &PathSettings) -> HerdResult<()> {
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

fn configured_at(dir: &Path) -> HerdResult<Option<PathSettings>> {
    let bootstrap = dir.join(BOOTSTRAP);
    match fs::symlink_metadata(&bootstrap) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
        Ok(meta) if !meta.file_type().is_file() => {
            return Err(problem(
                "paths.json must be a regular file, not a link or directory",
            ));
        }
        Ok(_) => {}
    }
    let paths: PathSettings = serde_json::from_slice(&fs::read(&bootstrap)?)
        .map_err(|e| problem(format!("paths.json parse error: {e}")))?;
    check_shape(&paths)?;
    Ok(Some(paths))
}

fn readable_dir(path: &Path, label: &str) -> HerdResult<()> {
    if !fs::metadata(path)?.is_dir() {
        return Err(problem(format!("{label} must be an existing directory")));
    }
    // Do not substitute a local directory if a configured network path fails.
    let mut entries = fs::read_dir(path)?;
    if let Some(entry) = entries.next() {
        entry?;
    }
    Ok(())
}

fn readable_file(path: &Path, label: &str) -> HerdResult<()> {
    let file = File::open(path)?;
    if !file.metadata()?.is_file() {
        return Err(problem(format!("{label} must be an existing file")));
    }
    Ok(())
}

/// Resolve aliases, including a nonexistent leaf beneath an existing parent.
fn canonical_location(path: &Path) -> HerdResult<PathBuf> {
    let parent = path
        .parent()
        .ok_or_else(|| problem("file has no parent directory"))?;
    let leaf = path
        .file_name()
        .ok_or_else(|| problem("a full file path is required"))?;
    let parent = fs::canonicalize(parent)?;
    if !fs::metadata(&parent)?.is_dir() {
        return Err(problem("file parent must be an existing directory"));
    }
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(fs::canonicalize(path)?),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(parent.join(leaf)),
        Err(e) => Err(e.into()),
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

fn same_location(a: &Path, b: &Path) -> HerdResult<bool> {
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
    // Canonical names alone do not detect hard links.
    match (File::open(a), File::open(b)) {
        (Ok(a), Ok(b)) => Ok(file_identity(&a)? == file_identity(&b)?),
        (Err(e), _) | (_, Err(e)) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        (Err(e), _) | (_, Err(e)) => Err(e.into()),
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

fn source_bytes<T>(path: &Path, allow_absent: bool, label: &str) -> HerdResult<Vec<u8>>
where
    T: serde::de::DeserializeOwned + Serialize + Default,
{
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if allow_absent && e.kind() == io::ErrorKind::NotFound => {
            // A dangling link is not an absent legacy file.
            match fs::symlink_metadata(path) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
                Ok(_) => return Err(problem(format!("{label} is a dangling link"))),
            }
            serde_json::to_vec_pretty(&T::default())
                .map_err(|e| problem(format!("{label} serialization: {e}")))?
        }
        Err(e) => return Err(problem(format!("cannot read current {label}: {e}"))),
    };
    serde_json::from_slice::<T>(&bytes)
        .map_err(|e| problem(format!("current {label} parse error: {e}")))?;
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

fn prepare(dir: &Path, paths: PathSettings) -> HerdResult<Prepared> {
    check_shape(&paths)?;
    readable_dir(Path::new(&paths.models_dir), "Models directory")?;
    if let Some(path) = &paths.venv_path {
        if !cfg!(target_os = "macos") {
            return Err(problem(
                "Python environment overrides are supported only on macOS",
            ));
        }
        readable_dir(Path::new(path), "Python environment")?;
        readable_file(&Path::new(path).join("bin/python"), "Python interpreter")?;
    }
    if let Some(path) = &paths.llama_server_path {
        if cfg!(target_os = "macos") {
            return Err(problem("llama-server overrides are not supported on macOS"));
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
            return Err(problem("current settings or presets alias paths.json"));
        }
    }
    if same_location(&old_settings, &old_presets)? {
        return Err(problem(
            "current settings and presets must be distinct files",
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
            return Err(problem(
                "settings and presets cannot use a reserved temporary filename",
            ));
        }
        if same_location(path, &bootstrap)? {
            return Err(problem("settings and presets cannot replace paths.json"));
        }
        if let Ok(meta) = fs::metadata(path) {
            if !meta.is_file() {
                return Err(problem(
                    "settings and presets destinations must be full file paths",
                ));
            }
        }
    }
    if same_location(&settings, &presets)? {
        return Err(problem("settings and presets must be distinct files"));
    }
    let settings_bytes = source_bytes::<Settings>(&old_settings, previous.is_none(), "settings")?;
    let presets_bytes = source_bytes::<PresetStore>(&old_presets, previous.is_none(), "presets")?;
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
                return Err(problem(format!(
                    "destination already exists: {}",
                    destination.display()
                )));
            }
            Ok(_) => {} // Same location: never rewrite the existing original.
            Err(e) if e.kind() == io::ErrorKind::NotFound => copies.push(CopyPlan {
                path: destination,
                bytes,
            }),
            Err(e) => return Err(e.into()),
        }
    }
    Ok(Prepared {
        paths,
        copies,
        migration,
    })
}

/// Read-only preflight. Caller holds storage_mutex when coordinating with writes.
pub fn validate_paths(paths: PathSettings) -> HerdResult<PathSettings> {
    Ok(prepare(&default_config_dir()?, paths)?.paths)
}

pub fn migration_required(paths: &PathSettings) -> HerdResult<bool> {
    Ok(prepare(&default_config_dir()?, paths.clone())?.migration)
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

impl OwnedCopy {
    fn remove_if_unchanged(&self) -> HerdResult<()> {
        let mut file = match File::open(&self.path) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e.into()),
        };
        if file_identity(&file)? != self.identity {
            return Err(problem(format!(
                "rollback preserved a replaced file: {}",
                self.path.display()
            )));
        }
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        if bytes != self.bytes {
            return Err(problem(format!(
                "rollback preserved a changed file: {}",
                self.path.display()
            )));
        }
        drop(file);
        fs::remove_file(&self.path)?;
        Ok(())
    }
}

/// Caller MUST hold storage_mutex and reject active downloads before saving.
pub fn save_paths(paths: PathSettings) -> HerdResult<PathSettings> {
    save_paths_at(&default_config_dir()?, paths, atomic_write)
}

fn save_paths_at(
    dir: &Path,
    paths: PathSettings,
    publish: impl FnOnce(&Path, &[u8]) -> HerdResult<()>,
) -> HerdResult<PathSettings> {
    let prepared = prepare(dir, paths)?;
    let bootstrap_bytes = serde_json::to_vec_pretty(&prepared.paths)
        .map_err(|e| problem(format!("paths serialization: {e}")))?;
    let mut owned = Vec::new();
    let outcome = (|| -> HerdResult<()> {
        for copy in prepared.copies {
            let mut file = OpenOptions::new()
                .read(true)
                .write(true)
                .create_new(true)
                .open(&copy.path)?;
            let identity = file_identity(&file).map_err(|e| {
                problem(format!(
                    "cannot identify newly created file {}; retained it for inspection: {e}",
                    copy.path.display()
                ))
            })?;
            owned.push(OwnedCopy {
                path: copy.path,
                identity,
                bytes: Vec::new(),
            });
            let write_result =
                write_owned(&mut file, &copy.bytes, &mut owned.last_mut().unwrap().bytes);
            drop(file);
            write_result?;
        }
        publish(&dir.join(BOOTSTRAP), &bootstrap_bytes)
    })();
    if let Err(error) = outcome {
        let mut failures = Vec::new();
        for copy in owned.iter().rev() {
            if let Err(e) = copy.remove_if_unchanged() {
                failures.push(e.to_string());
            }
        }
        return if failures.is_empty() {
            Err(error)
        } else {
            Err(problem(format!("{error}; {}", failures.join("; "))))
        };
    }
    Ok(prepared.paths)
}

/// Replace one file through an exclusive temporary file in its existing parent.
/// No remove-then-rename window, no recursive parent creation, no fallback path.
pub(crate) fn atomic_write(path: &Path, bytes: &[u8]) -> HerdResult<()> {
    let destination = canonical_location(path)?;
    let parent = destination
        .parent()
        .ok_or_else(|| problem("file has no parent"))?;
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
        match OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&temp)
        {
            Ok(file) => {
                created = Some((temp, file));
                break;
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.into()),
        }
    }
    let (temp, mut file) =
        created.ok_or_else(|| problem("cannot allocate an exclusive temporary file"))?;
    let identity = file_identity(&file).map_err(|e| {
        problem(format!(
            "cannot identify temporary file {}; retained it for inspection: {e}",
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
    let outcome = written.and_then(|_| fs::rename(&copy.path, &destination));
    if let Err(e) = outcome {
        copy.remove_if_unchanged()?;
        return Err(e.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!(
                "herd-paths-test-{}-{}-{}",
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
            serde_json::from_slice(&fs::read(request.settings_path).unwrap()).unwrap();
        let presets: PresetStore =
            serde_json::from_slice(&fs::read(request.presets_path).unwrap()).unwrap();
        assert_eq!(settings.default_port, Settings::default().default_port);
        assert!(presets.presets.is_empty());
        assert!(!f.0.join("settings.json").exists());
        assert!(!f.0.join("presets.json").exists());
    }

    #[test]
    fn publish_failure_rolls_back_only_new_copies_and_preserves_manifest() {
        let f = Fixture::new();
        f.originals();
        let request = f.request();
        let error = save_paths_at(&f.0, request.clone(), |_, _| {
            Err(problem("injected publish failure"))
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
        assert!(save_paths_at(&f.0, next.clone(), |_, _| Err(problem("publish failure"))).is_err());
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
            fs::write(&destination, b"external edit")?;
            Err(problem("injected failure"))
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
            f.0.join("moved/.herd-write-reserved.tmp")
                .to_string_lossy()
                .into_owned();
        assert!(prepare(&f.0, request).is_err());
    }

    #[test]
    fn invalid_model_directory_and_platform_engine_paths_are_rejected() {
        let f = Fixture::new();
        let mut request = f.request();
        request.models_dir = f.0.join("missing-models").to_string_lossy().into_owned();
        assert!(prepare(&f.0, request).is_err());
        let mut request = f.request();
        request.llama_server_path = Some(f.0.join("missing-engine").to_string_lossy().into_owned());
        assert!(prepare(&f.0, request).is_err());
        let mut request = f.request();
        request.venv_path = Some(f.0.join("models").to_string_lossy().into_owned());
        // Unsupported off macOS; on macOS rejected because bin/python is absent.
        assert!(prepare(&f.0, request).is_err());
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
            request.models_dir = r"\\herd-test.invalid\missing-share\models".into();
        }
        #[cfg(not(windows))]
        {
            request.models_dir = f.0.join("offline/models").to_string_lossy().into_owned();
        }
        fs::write(f.0.join(BOOTSTRAP), serde_json::to_vec(&request).unwrap()).unwrap();
        assert_eq!(configured_at(&f.0).unwrap(), Some(request));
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
}
