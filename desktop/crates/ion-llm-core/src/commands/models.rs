use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::ops::Deref;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tokio::io::AsyncWriteExt;

use crate::engine::{ActiveEngine, InferenceEngine};
use crate::error::is_file_in_use;
use crate::events::{EventSink, IonEvent};
use crate::paths::DataRoot;
use crate::state::{AppState, ServerPhase, ServerState};
use crate::{IonError, IonResult};

// ========================================================================
// Types
// ========================================================================

#[derive(Debug, Serialize)]
pub struct LocalModel {
    pub name: String,
    pub path: String,
    pub size_bytes: u64,
}

/// A model on disk as `list_models` reports it.
#[derive(Debug, Serialize)]
pub struct ModelEntry {
    #[serde(flatten)]
    pub model: LocalModel,
    /// Why the model cannot be loaded yet, e.g. "missing shard 2 of 3"; None
    /// when it can. Incomplete models are listed so they can be deleted.
    pub incomplete: Option<String>,
    /// A download is writing part of it now, so it cannot be deleted yet.
    pub downloading: bool,
    /// Context tokens declared by the local model metadata, when available.
    pub context_length: Option<u64>,
    pub kv_cache_bytes_per_token: Option<u64>,
}

impl ModelEntry {
    pub fn ready(model: LocalModel) -> Self {
        Self {
            model,
            incomplete: None,
            downloading: false,
            context_length: None,
            kv_cache_bytes_per_token: None,
        }
    }
}

/// Code that only needs the name, path and size reads them through the entry.
impl Deref for ModelEntry {
    type Target = LocalModel;

    fn deref(&self) -> &LocalModel {
        &self.model
    }
}

#[derive(Debug, Serialize, Clone)]
pub struct CatalogEntry {
    pub repo_id: String,
    pub display_name: String,
    pub size_estimate: String,
    pub description: String,
    /// Context tokens declared by the published default configuration, not a RAM-fit estimate.
    pub context_length: Option<u64>,
    /// GGUF quant tags offered for this repo (first is the default). Empty for MLX.
    pub quants: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct HfTreeEntry {
    #[serde(rename = "type")]
    entry_type: String,
    path: String,
    size: Option<u64>,
    /// Git blob id. For a file stored in LFS it is the id of the pointer,
    /// which names the content's sha256, so it changes with the content.
    oid: Option<String>,
}

#[derive(Debug, Serialize, Clone)]
pub struct DownloadProgress {
    pub request_id: Option<String>,
    pub repo_id: String,
    pub current_file: String,
    pub file_index: usize,
    pub total_files: usize,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub overall_bytes_done: u64,
    pub overall_bytes_total: u64,
}

#[derive(Debug, Serialize, Clone)]
pub struct DownloadFinished {
    pub request_id: Option<String>,
    pub repo_id: String,
    pub local_path: String,
    pub already_present: bool,
}

#[derive(Debug, Serialize, Clone)]
pub struct DownloadErrorEvent {
    pub request_id: Option<String>,
    pub repo_id: String,
    pub message: String,
}

/// The `download://started` payload. Its fields are in sorted key order, the
/// order the `json!` object it replaces serialized them in.
#[derive(Debug, Serialize, Clone)]
pub struct DownloadStarted {
    pub overall_bytes_total: u64,
    pub repo_id: String,
    pub request_id: Option<String>,
    pub total_files: usize,
}

/// The `download://cancelled` payload, its fields in sorted key order.
#[derive(Debug, Serialize, Clone)]
pub struct DownloadCancelled {
    pub repo_id: String,
    pub request_id: Option<String>,
}

/// What `download_model` did.
#[derive(Debug, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum DownloadOutcome {
    /// Every selected file is in place under `local_path`.
    Finished {
        local_path: String,
        already_present: bool,
    },
    /// llama.cpp with no quant filter, which fetches every file in the repo:
    /// nothing was downloaded. Show the size, then call again with `confirm_all`.
    ConfirmAll {
        total_files: usize,
        total_bytes: u64,
    },
    /// `cancel_download` stopped it. A `.part` it was writing stays, so
    /// running it again resumes.
    Cancelled,
}

// ========================================================================
// Helpers
// ========================================================================

/// Weight file extensions. Anything else up to METADATA_MAX_BYTES is metadata.
const WEIGHT_EXTS: [&str; 5] = [".gguf", ".safetensors", ".bin", ".pt", ".pth"];

/// Non-weight files up to this size are fetched along with a quant's weights.
const METADATA_MAX_BYTES: u64 = 10 * 1024 * 1024;

/// llama.cpp numbers split shards with five digits.
const MAX_SHARDS: u32 = 99_999;

/// How many folder levels inside an ion download folder a delete looks at
/// before it keeps that folder.
const CLEANUP_DEPTH: u32 = 4;

/// Free space a download must leave on the disk.
const DISK_HEADROOM: u64 = 1_000_000_000;

/// Reading the mounts can hang on a stuck network or FUSE mount; the space
/// check is skipped then.
const DISK_PROBE_TIMEOUT: Duration = Duration::from_secs(10);

/// The manifest in a folder ion's llama.cpp downloads write into (see
/// `Manifest`), and the temporary file it is saved through.
const MANIFEST: &str = ".ion-llm-download.json";
const MANIFEST_TMP: &str = ".ion-llm-download.json.tmp";

/// Every file a llama.cpp download wrote into its `owner__name` folder, by
/// repo path (`<path>.part` while it is still downloading), with the repo
/// oid of the content written there. A delete tidies exactly these files,
/// and a `.part` is continued only while the repo still has its content.
#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
struct Manifest {
    files: BTreeMap<String, String>,
}

impl Manifest {
    /// None when `dir` has no manifest; an error when it cannot be read.
    fn load(dir: &Path) -> IonResult<Option<Self>> {
        let path = dir.join(MANIFEST);
        match fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text).map(Some).map_err(|e| {
                IonError::internal(format!(
                    "The manifest {} is unreadable: {e}. Retry the download to rebuild it.",
                    path.display()
                ))
            }),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(IonError::io(&path, e)),
        }
    }

    /// Written to MANIFEST_TMP first and renamed, so it is never half there.
    fn save(&self, dir: &Path) -> IonResult<()> {
        let path = dir.join(MANIFEST);
        let temporary = dir.join(MANIFEST_TMP);
        let json = serde_json::to_string_pretty(self).map_err(|_| {
            IonError::internal(format!(
                "Cannot encode the download manifest {}. Retry the download.",
                path.display()
            ))
        })?;
        fs::write(&temporary, json).map_err(|e| IonError::io(&temporary, e))?;
        fs::rename(&temporary, &path).map_err(|e| IonError::io(&path, e))?;
        Ok(())
    }

    /// Record what `key` (a repo path, or its `.part`) holds; saved at once.
    fn record(&mut self, dir: &Path, key: String, oid: &str) -> IonResult<()> {
        if self.files.get(&key).map(String::as_str) == Some(oid) {
            return Ok(());
        }
        self.files.insert(key, oid.to_string());
        self.save(dir)
    }
}

/// Manifest key of the partial download of `repo_path`.
fn part_key(repo_path: &str) -> String {
    format!("{repo_path}.part")
}

/// `.part` files downloads are writing now, by canonical folder and name.
/// Discovery shows their models as downloading, and deletes leave them alone.
static WRITING: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

struct ActiveDownload {
    request_id: Option<String>,
    cancel: Arc<AtomicBool>,
}

static DOWNLOADS: Mutex<Option<ActiveDownload>> = Mutex::new(None);

/// A whole download, including metadata requests, MLX and gaps between files.
/// Register under the same mutex used to save paths, before resolving the root.
struct DownloadActivity<'a> {
    registry: &'a Mutex<Option<ActiveDownload>>,
    cancel: Arc<AtomicBool>,
}

impl<'a> DownloadActivity<'a> {
    fn begin(
        registry: &'a Mutex<Option<ActiveDownload>>,
        request_id: Option<&str>,
    ) -> IonResult<Self> {
        let _storage = crate::paths::storage_mutex()
            .lock()
            .map_err(|_| IonError::internal("path storage lock is poisoned; restart ion".into()))?;
        let mut active = registry
            .lock()
            .map_err(|_| IonError::internal("download state is unavailable; restart ion".into()))?;
        if active.is_some() {
            return Err(IonError::conflict(
                "A model download is already active. Cancel it or wait for it to finish.".into(),
            ));
        }
        let cancel = Arc::new(AtomicBool::new(false));
        *active = Some(ActiveDownload {
            request_id: request_id.map(str::to_owned),
            cancel: cancel.clone(),
        });
        Ok(Self { registry, cancel })
    }
}

impl Drop for DownloadActivity<'_> {
    fn drop(&mut self) {
        let mut active = self.registry.lock().unwrap_or_else(|e| e.into_inner());
        if active
            .as_ref()
            .is_some_and(|download| Arc::ptr_eq(&download.cancel, &self.cancel))
        {
            *active = None;
        }
    }
}

/// Call while holding paths::storage_mutex when deciding whether paths may change.
pub(crate) fn any_download_active() -> bool {
    DOWNLOADS
        .lock()
        .map(|active| active.is_some())
        .unwrap_or(true)
}

fn writing() -> MutexGuard<'static, BTreeSet<PathBuf>> {
    WRITING.lock().unwrap_or_else(|e| e.into_inner())
}

/// `path` with its folder canonicalized; the file itself need not exist.
fn canonical_name(path: &Path) -> Option<PathBuf> {
    Some(
        fs::canonicalize(path.parent()?)
            .ok()?
            .join(path.file_name()?),
    )
}

/// Marks a `.part` as being written until dropped.
struct Writing(Option<PathBuf>);

impl Writing {
    fn new(part: &Path) -> Self {
        let key = canonical_name(part);
        if let Some(key) = &key {
            writing().insert(key.clone());
        }
        Self(key)
    }
}

impl Drop for Writing {
    fn drop(&mut self) {
        if let Some(key) = self.0.take() {
            writing().remove(&key);
        }
    }
}

/// Whether a download is writing `path` now.
pub(crate) fn is_downloading(path: &Path) -> bool {
    let set = writing();
    !set.is_empty() && canonical_name(path).is_some_and(|key| set.contains(&key))
}

pub(crate) fn models_dir(root: &DataRoot) -> IonResult<PathBuf> {
    let configured = crate::paths::configured(root)?.map(|paths| PathBuf::from(paths.models_dir));
    resolve_models_dir(configured, || {
        dirs::home_dir()
            .map(|home| home.join("models"))
            .ok_or_else(|| {
                IonError::internal(
                    "ion cannot find your home directory. Choose a models folder in Settings."
                        .into(),
                )
            })
    })
}

fn resolve_models_dir(
    configured: Option<PathBuf>,
    default: impl FnOnce() -> IonResult<PathBuf>,
) -> IonResult<PathBuf> {
    let (dir, using_default) = match configured {
        Some(dir) => (dir, false),
        None => (default()?, true),
    };
    if !dir.is_absolute() {
        return Err(IonError::validation(format!(
            "The models folder {} must be an absolute path. Choose a folder in Settings.",
            dir.display()
        )));
    }
    let unavailable = |error| IonError::io(&dir, error);
    let metadata = match fs::metadata(&dir) {
        Ok(metadata) => metadata,
        Err(error) if using_default && error.kind() == io::ErrorKind::NotFound => {
            // ~/models may be a symlink to another drive; dangling means that drive is not mounted.
            if let Ok(link) = fs::read_link(&dir) {
                return Err(IonError::internal(format!(
                    "{} points to {}, which does not exist. Mount the drive or choose another models folder in Settings.",
                    dir.display(), link.display()
                )));
            }
            fs::create_dir_all(&dir).map_err(unavailable)?;
            fs::metadata(&dir).map_err(unavailable)?
        }
        Err(error) => return Err(unavailable(error)),
    };
    if !metadata.is_dir() {
        return Err(IonError::validation(format!(
            "The models path {} is not a folder. Choose a folder in Settings.",
            dir.display()
        )));
    }
    // Discovery can skip unreadable descendants, but must surface a bad root.
    fs::read_dir(&dir).map_err(unavailable)?;
    Ok(dir)
}

/// One part of a repo id as Hugging Face allows it: 1-96 ASCII letters,
/// digits, '-', '_' or '.', starting and ending with a letter, digit or '_'.
fn is_hf_name_part(part: &str) -> bool {
    let word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let bytes = part.as_bytes();
    match (bytes.first(), bytes.last()) {
        (Some(&first), Some(&last)) => {
            bytes.len() <= 96
                && word(first)
                && word(last)
                && bytes.iter().all(|&b| word(b) || b == b'-' || b == b'.')
        }
        _ => false,
    }
}

/// Accept only `owner/name` repo ids that follow Hugging Face's rules (as
/// huggingface_hub's validate_repo_id checks them): no '--' or '..', no
/// '.git' suffix. This keeps a repo id from naming any path outside its
/// `owner__name` folder, e.g. through '..' or a Windows backslash.
pub(crate) fn validate_repo_id(repo_id: &str) -> IonResult<()> {
    let valid = repo_id
        .split_once('/')
        .is_some_and(|(owner, name)| is_hf_name_part(owner) && is_hf_name_part(name))
        && !repo_id.contains("--")
        && !repo_id.contains("..")
        && !repo_id.ends_with(".git");
    if valid {
        Ok(())
    } else {
        Err(IonError::validation(format!(
            "Invalid repo id {repo_id:?}. Use owner/name with letters, digits, '-', '_' and '.' \
             (each part starting and ending with a letter or digit, no '..')."
        )))
    }
}

/// True for a folder name ion's downloads create: `owner__name`.
fn is_ion_repo_dir(name: &str) -> bool {
    name.split_once("__")
        .is_some_and(|(owner, repo)| validate_repo_id(&format!("{owner}/{repo}")).is_ok())
}

fn target_dir_for(models_dir: &Path, repo_id: &str) -> IonResult<PathBuf> {
    validate_repo_id(repo_id)?;
    Ok(models_dir.join(repo_id.replace('/', "__")))
}

/// One shard of a split GGUF set: `<base>-00002-of-00003.gguf`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SplitShard<'a> {
    pub base: &'a str,
    pub index: u32,
    pub total: u32,
}

/// Parse a split shard file name. `-of-` and `.gguf` match in any case; the
/// shard number must lie in 1..=total.
pub(crate) fn split_shard(file_name: &str) -> Option<SplitShard<'_>> {
    // ASCII lowercasing keeps every byte offset, so they index file_name too.
    let lower = file_name.to_ascii_lowercase();
    let stem_len = lower.strip_suffix(".gguf")?.len();
    let of = lower[..stem_len].rfind("-of-")?;
    let (base, index) = file_name[..of].rsplit_once('-')?;
    let number = |s: &str| -> Option<u32> {
        if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        s.parse().ok()
    };
    let index = number(index)?;
    let total = number(&file_name[of + "-of-".len()..stem_len])?;
    if base.is_empty() || index == 0 || index > total || total > MAX_SHARDS {
        return None;
    }
    Some(SplitShard { base, index, total })
}

/// True if `quant` appears in `path` as a whole token (case-insensitive), so
/// "Q4_K" does not match "Q4_K_M" and "Q4_0" does not match "IQ4_0". A plain
/// tag skips Unsloth Dynamic files: "Q4_K_M" leaves "UD-Q4_K_M" alone, which
/// only "UD-Q4_K_M" selects.
fn matches_quant(path: &str, quant: &str) -> bool {
    let hay = path.to_ascii_lowercase();
    let needle = quant.to_ascii_lowercase();
    let is_word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    hay.match_indices(&needle).any(|(i, _)| {
        let before = &hay[..i];
        let before_ok = before.chars().next_back().is_none_or(|c| !is_word(c));
        let after_ok = hay[i + needle.len()..]
            .chars()
            .next()
            .is_none_or(|c| !is_word(c));
        before_ok && after_ok && !ends_with_ud_prefix(before)
    })
}

/// True if lowercase text ends in an Unsloth Dynamic "ud-" token.
fn ends_with_ud_prefix(before: &str) -> bool {
    before
        .strip_suffix("ud-")
        .is_some_and(|rest| !rest.ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_'))
}

/// A weight file or a partial download of one, by name.
fn is_weight(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let name = lower.strip_suffix(".part").unwrap_or(&lower);
    WEIGHT_EXTS.iter().any(|ext| name.ends_with(ext))
}

/// Files that accompany weights (README, config, chat template …): not a
/// weight or a partial download of one, and at most METADATA_MAX_BYTES.
fn is_small_metadata(path: &str, size: u64) -> bool {
    !is_weight(path) && size <= METADATA_MAX_BYTES
}

/// What an ion folder downloaded before manifests may hold besides weights
/// and still be tidied: the metadata files Hugging Face model repos keep at
/// their top level and ion's downloads fetched with the weights, by exact
/// repo path. Never a prefix or a pattern, so README-notes.txt, LICENSE.mine
/// or an imatrix file keeps the folder.
const PRE_MANIFEST_METADATA: [&str; 6] = [
    ".gitattributes",
    "README.md",
    "LICENSE",
    "config.json",
    "params",
    "template",
];

/// Importance matrices (`*.imatrix`, `imatrix*.dat`) only matter for making
/// quants, never for running one.
fn is_imatrix(file_name_lower: &str) -> bool {
    file_name_lower.ends_with(".imatrix") || file_name_lower.starts_with("imatrix")
}

/// A vision projector (`mmproj*.gguf`) by file name: it goes with a model
/// and is never loaded as one.
pub(crate) fn is_projector(file_name: &str) -> bool {
    file_name.to_ascii_lowercase().starts_with("mmproj")
}

/// Whether a quant-filtered download fetches this repo file: a .gguf tagged
/// with the quant (vision projectors excluded), or small metadata other than
/// imatrix data.
fn wanted_with_quant(path: &str, size: Option<u64>, quant: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let file = lower.rsplit('/').next().unwrap_or(&lower);
    if lower.ends_with(".gguf") {
        !is_projector(file) && matches_quant(path, quant)
    } else {
        is_small_metadata(&lower, size.unwrap_or(0)) && !is_imatrix(file)
    }
}

/// The repo files a download fetches: all of them, or with `quant` only the
/// matching weights and their small metadata.
fn select_files<'a>(tree: &'a [HfTreeEntry], quant: Option<&str>) -> Vec<&'a HfTreeEntry> {
    tree.iter()
        .filter(|e| e.entry_type == "file")
        .filter(|e| match quant {
            None => true,
            Some(q) => wanted_with_quant(&e.path, e.size, q),
        })
        .collect()
}

/// "No .gguf files matching Q4_K_XL in …", pointing at the Unsloth Dynamic
/// tag when only "UD-Q4_K_XL" files carry it.
fn no_match_message(tree: &[HfTreeEntry], repo_id: &str, quant: &str) -> String {
    let msg = format!("No .gguf files matching {quant} in {repo_id}");
    if !quant.to_ascii_lowercase().starts_with("ud-") {
        let ud = format!("UD-{quant}");
        let has_ud = tree.iter().any(|e| {
            e.entry_type == "file"
                && e.path.to_ascii_lowercase().ends_with(".gguf")
                && matches_quant(&e.path, &ud)
        });
        if has_ud {
            return format!("{msg}. Unsloth Dynamic files need the prefix: try {ud}");
        }
    }
    format!("{msg}. Check the available quants on the Hugging Face model page.")
}

/// `target/<repo path>`, or None when the repo path could point outside
/// `target` (`..`, a root or a drive prefix).
fn local_path_for(target: &Path, repo_path: &str) -> Option<PathBuf> {
    let rel = Path::new(repo_path);
    let safe = rel.components().next().is_some()
        && rel.components().all(|c| matches!(c, Component::Normal(_)));
    safe.then(|| target.join(rel))
}

/// `path` with `suffix` added to its file name.
pub(crate) fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}

/// Size of a regular file, or None if there is none.
fn file_len(path: &Path) -> Option<u64> {
    fs::metadata(path)
        .ok()
        .filter(|m| m.is_file())
        .map(|m| m.len())
}

// ========================================================================
// Basic model commands
// ========================================================================

/// Every model on disk, largest first, including incomplete ones (see
/// `ModelEntry::incomplete`).
pub async fn list_models(state: AppState) -> IonResult<Vec<ModelEntry>> {
    let root = state.data_root.clone();
    tokio::task::spawn_blocking(move || list_models_sync(&root))
        .await
        .map_err(|_| {
            IonError::internal(
                "The model scan stopped. Restart ion and refresh the model list.".into(),
            )
        })?
}

pub(crate) fn list_models_sync(root: &DataRoot) -> IonResult<Vec<ModelEntry>> {
    model_inventory(root).map(|(_, mut models)| {
        for model in &mut models {
            if model.incomplete.is_none() && !model.downloading {
                model.context_length =
                    crate::model_context::read_context_length(Path::new(&model.path));
                model.kv_cache_bytes_per_token =
                    crate::commands::model_memory::mlx_kv_bytes_per_token(Path::new(&model.path))
                        .or_else(|| {
                            crate::model_context::read_gguf_kv_bytes_per_token(Path::new(
                                &model.path,
                            ))
                        });
            }
        }
        models
    })
}

pub(crate) fn model_inventory(root: &DataRoot) -> IonResult<(PathBuf, Vec<ModelEntry>)> {
    let dir = models_dir(root)?;
    let mut out = ActiveEngine::discover_all(&dir)?;
    out.sort_by_key(|m| Reverse(m.size_bytes));
    Ok((dir, out))
}

pub async fn delete_model(state: AppState, path: String) -> IonResult<()> {
    let admission = state.path_change_lock.clone().lock_owned().await;
    let ion = state.server.lock().await.snapshot();
    let root = state.data_root.clone();
    tokio::task::spawn_blocking(move || {
        let _admission = admission;
        delete_model_sync(&root, &path, &ion)
    })
        .await
        .map_err(|_| IonError::internal("Model deletion stopped. Refresh the model list and check whether the model is still present.".into()))?
}

fn delete_model_sync(root: &DataRoot, path: &str, ion: &ServerState) -> IonResult<()> {
    let _storage = crate::paths::storage_mutex()
        .lock()
        .map_err(|_| IonError::internal("path storage lock is poisoned; restart ion".into()))?;
    if any_download_active() {
        return Err(IonError::conflict(
            "Wait for the active download to finish or cancel before deleting a model.".into(),
        ));
    }
    refuse_serving_model(path, ion, &running_model_processes(ion.pid))?;
    let dir = models_dir(root)?;
    let listed = ActiveEngine::discover_all(&dir)?;
    delete_listed_model(&dir, path, &listed)
}

/// What uses the model at `path` now, for the delete confirm to name: ion's
/// server, any other server process started with it, presets, and the
/// auto-start file. Empty when nothing does.
pub async fn model_usage(state: AppState, path: String) -> IonResult<Vec<String>> {
    let ion = state.server.lock().await.snapshot();
    let root = state.data_root.clone();
    tokio::task::spawn_blocking(move || model_usage_sync(&root, &path, &ion))
        .await
        .map_err(|_| {
            IonError::internal("The model usage check stopped. Restart ion and try again.".into())
        })?
}

fn model_usage_sync(root: &DataRoot, path: &str, ion: &ServerState) -> IonResult<Vec<String>> {
    // Advisory read-only snapshot. Deletion rechecks active use under its
    // own lock before touching files.
    let target = Path::new(&path);
    let mut uses = serving_model_uses(target, ion, &running_model_processes(ion.pid));

    let store = crate::commands::presets::list_presets_readonly(root)?;
    for preset in &store.presets {
        if same_model(Path::new(&preset.model_path), target) {
            let default = store.default_id.as_deref() == Some(preset.id.as_str());
            uses.push(format!(
                "preset \"{}\"{} loads it",
                preset.name,
                if default { " (the default)" } else { "" }
            ));
        }
    }

    let bound = crate::commands::settings::autostart_bound_preset_id(root)?;
    if autostart_references_model(bound.as_deref(), &store, target)
        || (bound.is_none()
            && crate::commands::settings::autostart_text().is_some_and(|text| text.contains(path)))
    {
        uses.push("auto-start loads it at login".to_string());
    }
    Ok(uses)
}

fn autostart_references_model(
    bound_id: Option<&str>,
    store: &crate::commands::presets::PresetStore,
    target: &Path,
) -> bool {
    bound_id.is_some_and(|id| {
        store
            .presets
            .iter()
            .any(|preset| preset.id == id && same_model(Path::new(&preset.model_path), target))
    })
}

struct ModelProcess {
    name: String,
    pid: u32,
    model: String,
}

fn serving_model_uses(target: &Path, ion: &ServerState, processes: &[ModelProcess]) -> Vec<String> {
    let mut uses = Vec::new();
    if ion.phase != ServerPhase::Stopped
        && ion
            .config
            .as_ref()
            .is_some_and(|c| same_model(Path::new(&c.model_path), target))
    {
        uses.push("ion's server is running it".to_string());
    }

    for process in processes {
        if same_model(Path::new(&process.model), target) {
            uses.push(format!(
                "{} (pid {}) is serving it",
                process.name, process.pid
            ));
        }
    }
    uses
}

fn refuse_serving_model(
    path: &str,
    ion: &ServerState,
    processes: &[ModelProcess],
) -> IonResult<()> {
    let uses = serving_model_uses(Path::new(path), ion, processes);
    if !uses.is_empty() {
        return Err(IonError::conflict(format!(
            "Stop the server before deleting this model: {}",
            uses.join("; ")
        )));
    }
    Ok(())
}

fn running_model_processes(ion_pid: Option<u32>) -> Vec<ModelProcess> {
    let mut found = Vec::new();
    let mut sys = sysinfo::System::new();
    sys.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
    for (pid, process) in sys.processes() {
        if Some(pid.as_u32()) == ion_pid {
            continue;
        }
        let cmd: Vec<String> = process
            .cmd()
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        let name = process.name().to_string_lossy();
        if is_server_process(&name, &cmd) {
            if let Some(model) = model_arg(&cmd) {
                found.push(ModelProcess {
                    name: name.into_owned(),
                    pid: pid.as_u32(),
                    model: model.into(),
                });
            }
        }
    }
    found
}

fn is_server_process(name: &str, cmd: &[String]) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "llama-server" | "llama-server.exe" | "mlx_lm.server"
    ) || cmd.iter().any(|word| word == "mlx_lm.server")
        // mlx-lm 0.22.4 and later: `python -m mlx_lm server`.
        || cmd.windows(3).any(|w| w[0] == "-m" && w[1] == "mlx_lm" && w[2] == "server")
        || crate::process::is_mlx_bootstrap(cmd)
}

/// The model a server command line loads: the word after `--model` or `-m`,
/// or the value of `--model=`.
fn model_arg(cmd: &[String]) -> Option<&str> {
    let mut words = cmd.iter();
    while let Some(word) = words.next() {
        if word == "--model" {
            return words.next().map(String::as_str);
        }
        if let Some(value) = word.strip_prefix("--model=") {
            return Some(value);
        }
    }
    // Python's `-m mlx_lm.server` and `-m mlx_lm server` name a module, not a
    // model. Prefer the explicit long option above, then accept llama.cpp's
    // short option.
    cmd.windows(2)
        .find(|pair| pair[0] == "-m" && pair[1] != "mlx_lm.server" && pair[1] != "mlx_lm")
        .map(|pair| pair[1].as_str())
}

/// Whether two paths name one model: the same file or folder, or shards of
/// one split set in the same folder (a delete removes the whole set).
fn same_model(a: &Path, b: &Path) -> bool {
    let canon = |p: &Path| fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let (a, b) = (canon(a), canon(b));
    if a == b {
        return true;
    }
    let shard = |p: &Path| {
        p.file_name()?
            .to_str()
            .and_then(split_shard)
            .map(|s| s.base.to_string())
    };
    a.parent() == b.parent() && shard(&a).is_some() && shard(&a) == shard(&b)
}

/// Delete `path`, which must be exactly one of the `listed` models found under
/// `models_dir`. A model directory (MLX) is removed whole. A GGUF loses only
/// its own file, or every shard of its split set, with their partial
/// downloads; the ion download folder it sat in goes too once nothing but
/// metadata ion fetched is left there. A model a download is writing to is
/// refused.
pub(crate) fn delete_listed_model(
    models_dir: &Path,
    path: &str,
    listed: &[ModelEntry],
) -> IonResult<()> {
    if !listed.iter().any(|m| m.path == path) {
        return Err(IonError::not_found(format!(
            "{path} is not a model in the models folder. Refresh the model list and try again."
        )));
    }
    let (base, target) = resolve_inside(models_dir, Path::new(path))?;
    fs::symlink_metadata(&target).map_err(|e| missing_model_or_io(&target, e))?;

    // MLX models are directories; a symlinked one loses only the link.
    if target.is_dir() {
        fs::remove_dir_all(&target).map_err(|e| {
            if is_file_in_use(&e) {
                IonError::conflict(format!(
                    "{} is in use. Close the app using it before deleting the model.",
                    target.display()
                ))
            } else {
                missing_model_or_io(&target, e)
            }
        })?;
        return Ok(());
    }

    let files = model_files(&target)?;
    if let Some(busy) = files.iter().find(|f| is_downloading(f)) {
        return Err(IonError::conflict(format!(
            "{} is still downloading. Let the download finish, then delete the model.",
            busy.display()
        )));
    }
    remove_all_or_nothing(&files, |from, to| fs::rename(from, to))?;
    tidy_download_dir(&base, &target);
    Ok(())
}

/// The canonical models dir and `target` resolved below it. Folder symlinks on
/// the way are followed (~/models may itself link to another drive); the
/// target's own name is kept, so a symlinked model is removed as a link. The
/// target must lie strictly inside the models dir, every step a plain name.
fn resolve_inside(models_dir: &Path, target: &Path) -> IonResult<(PathBuf, PathBuf)> {
    let refuse = |why: &str| {
        IonError::validation(format!(
            "Refusing to delete {}: {why}. Choose a model from the model list.",
            target.display()
        ))
    };
    let base = fs::canonicalize(models_dir).map_err(|e| IonError::io(models_dir, e))?;
    let name = target
        .file_name()
        .ok_or_else(|| refuse("it has no file name"))?;
    let parent = target
        .parent()
        .ok_or_else(|| refuse("it has no parent folder"))?;
    let parent = fs::canonicalize(parent).map_err(|e| missing_model_or_io(parent, e))?;
    let resolved = parent.join(name);
    let inside = resolved.strip_prefix(&base).is_ok_and(|rel| {
        rel.components().next().is_some()
            && rel.components().all(|c| matches!(c, Component::Normal(_)))
    });
    if !inside {
        return Err(refuse("it is not inside the models dir"));
    }
    Ok((base, resolved))
}

fn missing_model_or_io(path: &Path, error: io::Error) -> IonError {
    if error.kind() == io::ErrorKind::NotFound {
        IonError::not_found(format!(
            "{} no longer exists. Refresh the model list and try again.",
            path.display()
        ))
    } else {
        IonError::io(path, error)
    }
}

/// The file name of a GGUF model or of its partial download
/// (`<name>.gguf.part`): the model's own name, and whether it is the partial.
pub(crate) fn model_file_name(file_name: &str) -> (&str, bool) {
    match file_name.strip_suffix(".part") {
        Some(name) => (name, true),
        None => (file_name, false),
    }
}

/// The files of the GGUF model at `target` (its file or its `.part`): the
/// file and its partial download, or every shard of its split set in the
/// same folder (same base name and shard count), finished or partial, in
/// shard order. A vision projector's partial download is listed on its own
/// and is only itself: a finished projector beside it is no model entry and
/// stays. Only files that exist are named.
fn model_files(target: &Path) -> IonResult<Vec<PathBuf>> {
    let (Some(dir), Some(name)) = (target.parent(), target.file_name().and_then(|n| n.to_str()))
    else {
        return Ok(vec![target.to_path_buf()]);
    };
    let (model, partial) = model_file_name(name);
    if partial && is_projector(model) {
        return Ok(vec![target.to_path_buf()]);
    }
    let Some(shard) = split_shard(model) else {
        let file = dir.join(model);
        let part = with_suffix(&file, ".part");
        let mut files = Vec::new();
        for path in [file, part] {
            match fs::symlink_metadata(&path) {
                Ok(_) => files.push(path),
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(IonError::io(&path, e)),
            }
        }
        return Ok(files);
    };
    let mut shards = Vec::new();
    for entry in fs::read_dir(dir).map_err(|e| IonError::io(dir, e))? {
        let entry = entry.map_err(|e| IonError::io(dir, e))?;
        let name = entry.file_name();
        let Some((other, partial)) = name.to_str().map(model_file_name) else {
            continue;
        };
        let index = split_shard(other)
            .filter(|s| s.base == shard.base && s.total == shard.total)
            .map(|s| s.index);
        if let Some(index) = index {
            let path = entry.path();
            if !entry
                .file_type()
                .map_err(|e| IonError::io(&path, e))?
                .is_dir()
            {
                shards.push((index, partial, path));
            }
        }
    }
    shards.sort();
    Ok(shards.into_iter().map(|(_, _, path)| path).collect())
}

/// Remove every file in `files` or none of them. Each is first renamed to a
/// `.ion-llm-delete` name beside it, which needs the same folder permissions as
/// removing it. If a rename fails, restore already staged files and report
/// any that need manual recovery.
fn remove_all_or_nothing(
    files: &[PathBuf],
    mut rename: impl FnMut(&Path, &Path) -> io::Result<()>,
) -> IonResult<()> {
    let mut staged: Vec<(&PathBuf, PathBuf)> = Vec::new();
    for file in files {
        let tmp = with_suffix(file, ".ion-llm-delete");
        if let Err(e) = rename(file, &tmp) {
            let mut stuck = Vec::new();
            for (orig, tmp) in staged.iter().rev() {
                if let Err(rollback) = rename(tmp, orig) {
                    stuck.push(format!(
                        "{} to {} ({rollback})",
                        tmp.display(),
                        orig.display()
                    ));
                }
            }
            if !stuck.is_empty() {
                return Err(IonError::internal(format!(
                    "Could not delete {}: {e}. Restore these staged files before deleting the model again: {}.",
                    file.display(), stuck.join(", ")
                )));
            }
            return Err(if is_file_in_use(&e) {
                IonError::conflict(format!(
                    "{} is in use. Nothing was deleted. Close the app using it and retry.",
                    file.display()
                ))
            } else if e.kind() == io::ErrorKind::NotFound {
                missing_model_or_io(file, e)
            } else {
                IonError::internal(format!(
                    "Could not delete {}: {e}. Nothing was deleted. Check the folder and retry.",
                    file.display()
                ))
            });
        }
        staged.push((file, tmp));
    }

    let mut failed = Vec::new();
    for (_, tmp) in &staged {
        if let Err(e) = fs::remove_file(tmp) {
            failed.push(format!("{} ({e})", tmp.display()));
        }
    }
    if !failed.is_empty() {
        return Err(IonError::internal(format!(
            "Deleted {} of {} files, but could not remove {}. Check access and remove the remaining files.",
            files.len() - failed.len(),
            files.len(),
            failed.join(", ")
        )));
    }
    Ok(())
}

/// What tidying an ion download folder may remove besides its manifest.
#[derive(Debug)]
enum Leftovers {
    /// The files its manifest lists, by exact repo path, weights and their
    /// `.part`s excepted.
    Listed(Manifest),
    /// No manifest (a download from before them): the files named exactly
    /// as in PRE_MANIFEST_METADATA, at most METADATA_MAX_BYTES each.
    PreManifest,
    /// The manifest cannot be read: nothing.
    Nothing,
}

impl Leftovers {
    fn for_folder(repo_dir: &Path) -> Self {
        match Manifest::load(repo_dir) {
            Ok(Some(manifest)) => Leftovers::Listed(manifest),
            Ok(None) => Leftovers::PreManifest,
            Err(_) => Leftovers::Nothing,
        }
    }

    /// Whether the file at `path` (`len` bytes) in `repo_dir` may go.
    fn removes(&self, repo_dir: &Path, path: &Path, len: u64) -> bool {
        let Some(rel) = repo_path(repo_dir, path) else {
            return false;
        };
        match self {
            Leftovers::Listed(manifest) => manifest.files.contains_key(&rel) && !is_weight(&rel),
            Leftovers::PreManifest => {
                len <= METADATA_MAX_BYTES && PRE_MANIFEST_METADATA.contains(&rel.as_str())
            }
            Leftovers::Nothing => false,
        }
    }
}

/// `path` below `repo_dir` as a repo path ("Q4_K_M/x.gguf").
fn repo_path(repo_dir: &Path, path: &Path) -> Option<String> {
    let parts = path
        .strip_prefix(repo_dir)
        .ok()?
        .components()
        .map(|c| match c {
            Component::Normal(part) => part.to_str(),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    Some(parts.join("/"))
}

/// After a GGUF delete, tidy the ion download folder (`owner__name` directly
/// under the models dir) the model sat in. When nothing is left there but
/// files ion fetched with the weights (`Leftovers`) and its manifest, remove
/// those files and the then-empty folders one by one, never recursively; the
/// manifest goes last. Anything else (a weight, another file, a symlink, an
/// entry that cannot be read, a file being downloaded) keeps the folder; then
/// only the emptied quant subfolder the model sat in is removed.
fn tidy_download_dir(base: &Path, removed: &Path) {
    let Ok(rel) = removed.strip_prefix(base) else {
        return;
    };
    let Some(Component::Normal(top)) = rel.components().next() else {
        return;
    };
    let repo_dir = base.join(top);
    if repo_dir == removed || !top.to_str().is_some_and(is_ion_repo_dir) {
        return;
    }
    if !fs::symlink_metadata(&repo_dir).is_ok_and(|m| m.is_dir()) {
        return;
    }

    let rule = Leftovers::for_folder(&repo_dir);
    let mut files = Vec::new();
    let mut dirs = Vec::new();
    if collect_leftovers(
        &repo_dir,
        &repo_dir,
        CLEANUP_DEPTH,
        &rule,
        &mut files,
        &mut dirs,
    ) {
        for file in &files {
            if fs::remove_file(file).is_err() {
                return;
            }
        }
        // Deepest first, so each folder is empty when its turn comes.
        dirs.sort_by_key(|d| Reverse(d.components().count()));
        for dir in &dirs {
            if fs::remove_dir(dir).is_err() {
                return;
            }
        }
        for own in [MANIFEST_TMP, MANIFEST] {
            match fs::remove_file(repo_dir.join(own)) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => return,
                _ => {}
            }
        }
        let _ = fs::remove_dir(&repo_dir);
    } else if let Some(parent) = removed.parent() {
        if parent != repo_dir && parent.starts_with(&repo_dir) {
            // Succeeds only when the folder is empty.
            let _ = fs::remove_dir(parent);
        }
    }
}

/// Collect what tidying `dir` (in `repo_dir`) would remove: the files `rule`
/// allows and the folders (at most `depth` levels down) that hold them.
/// False if anything else is there or an entry cannot be read. The manifest
/// is left to the caller.
fn collect_leftovers(
    repo_dir: &Path,
    dir: &Path,
    depth: u32,
    rule: &Leftovers,
    files: &mut Vec<PathBuf>,
    dirs: &mut Vec<PathBuf>,
) -> bool {
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    for entry in entries {
        let Ok(entry) = entry else {
            return false;
        };
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            return false;
        };
        let own =
            dir == repo_dir && (entry.file_name() == MANIFEST || entry.file_name() == MANIFEST_TMP);
        if meta.is_dir() {
            if depth == 0 || !collect_leftovers(repo_dir, &path, depth - 1, rule, files, dirs) {
                return false;
            }
            dirs.push(path);
        } else if meta.is_file() && own {
            continue;
        } else if meta.is_file()
            && rule.removes(repo_dir, &path, meta.len())
            && !is_downloading(&path)
        {
            files.push(path);
        } else {
            return false;
        }
    }
    true
}

pub fn list_model_catalog() -> Vec<CatalogEntry> {
    ActiveEngine::catalog()
}

pub async fn check_hf_auth() -> IonResult<bool> {
    tokio::task::spawn_blocking(|| crate::hf_auth::status().map(|status| status.configured))
        .await
        .map_err(|_| IonError::internal("The Hugging Face credential check stopped. Restart ion and check the token in Settings.".into()))?
}

// ========================================================================
// Download
// ========================================================================

/// Download a repo (see `do_download`). With no quant on llama.cpp the first
/// call only reports the size; pass `confirm_all` to go ahead.
pub async fn download_model(
    state: AppState,
    sink: Arc<dyn EventSink>,
    repo_id: String,
    quant: Option<String>,
    confirm_all: Option<bool>,
    request_id: Option<String>,
) -> IonResult<DownloadOutcome> {
    let registration_id = request_id.clone();
    let download = tokio::task::spawn_blocking(move || {
        DownloadActivity::begin(&DOWNLOADS, registration_id.as_deref())
    })
    .await
    .map_err(|_| {
        IonError::internal(
            "The download could not start. Restart ion and retry the download.".into(),
        )
    })??;
    let quant = quant
        .map(|q| q.trim().to_string())
        .filter(|q| !q.is_empty());
    let result = do_download(
        &*sink,
        &state.data_root,
        &repo_id,
        quant.as_deref(),
        confirm_all.unwrap_or(false),
        request_id.as_deref(),
        &download.cancel,
    )
    .await;
    if let Err(IonError::Cancelled) = result {
        sink.emit(IonEvent::DownloadCancelled(download_cancelled_payload(
            &repo_id,
            request_id.as_deref(),
        )));
        return Ok(DownloadOutcome::Cancelled);
    }
    if let Err(e) = &result {
        sink.emit(IonEvent::DownloadError(DownloadErrorEvent {
            request_id: request_id.clone(),
            repo_id: repo_id.clone(),
            message: e.detail(),
        }));
    }
    result
}

/// The `download://cancelled` payload.
pub(crate) fn download_cancelled_payload(
    repo_id: &str,
    request_id: Option<&str>,
) -> DownloadCancelled {
    DownloadCancelled {
        repo_id: repo_id.to_string(),
        request_id: request_id.map(str::to_owned),
    }
}

/// Stop the running download, keeping what it has written.
pub fn cancel_download(request_id: Option<String>) -> bool {
    request_cancel(&DOWNLOADS, request_id.as_deref())
}

fn request_cancel(registry: &Mutex<Option<ActiveDownload>>, request_id: Option<&str>) -> bool {
    if let Some(download) = registry.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        // Legacy callers may omit the ID. A tracked UI cancellation only
        // applies to its own request, even if it arrives after another starts.
        if request_id.is_none() || request_id == download.request_id.as_deref() {
            download.cancel.store(true, Ordering::Release);
            return true;
        }
    }
    false
}

/// `Cancelled` once `cancel_download` has been called.
fn check_cancel(cancel: &AtomicBool) -> IonResult<()> {
    if cancel.load(Ordering::Acquire) {
        return Err(IonError::Cancelled);
    }
    Ok(())
}

/// How often a download waiting on the network checks its own cancel flag.
const CANCEL_POLL: Duration = Duration::from_millis(500);

/// The next chunk of `stream`, or None at its end or once cancelled; a stalled
/// stream still sees the cancel within `CANCEL_POLL`.
async fn next_chunk<S: futures_util::Stream + Unpin>(
    stream: &mut S,
    cancel: &AtomicBool,
) -> Option<S::Item> {
    loop {
        if cancel.load(Ordering::Acquire) {
            return None;
        }
        if let Ok(next) = tokio::time::timeout(CANCEL_POLL, stream.next()).await {
            return next;
        }
    }
}

/// Cancel only network futures. Disk writes still finish/flush before the
/// activity guard is released, so path changes cannot race pending writes.
async fn cancellable_network<T>(
    cancel: &AtomicBool,
    work: impl std::future::Future<Output = IonResult<T>>,
) -> IonResult<T> {
    check_cancel(cancel)?;
    tokio::select! {
        result = work => result,
        _ = async {
            while !cancel.load(Ordering::Acquire) {
                tokio::time::sleep(CANCEL_POLL).await;
            }
        } => Err(IonError::Cancelled),
    }
}

async fn write_download_stream<S, C, E>(
    stream: &mut S,
    out: &mut tokio::fs::File,
    path: &Path,
    cancel: &AtomicBool,
    mut remaining: Option<u64>,
    mut advanced: impl FnMut(usize),
) -> IonResult<()>
where
    S: futures_util::Stream<Item = Result<C, E>> + Unpin,
    C: AsRef<[u8]>,
{
    let mut stream_result = Ok(());
    while let Some(chunk) = next_chunk(stream, cancel).await {
        let chunk = match chunk {
            Ok(chunk) => chunk,
            Err(_) => {
                stream_result = Err(IonError::upstream(format!(
                    "The Hugging Face download to {} was interrupted. Check your connection and retry.", path.display()
                ), true));
                break;
            }
        };
        if let Some(budget) = remaining {
            let Some(left) = budget.checked_sub(chunk.as_ref().len() as u64) else {
                stream_result = Err(IonError::upstream(
                    "The response exceeds its admitted download size. Retry the download to refresh repository metadata.".into(),
                    true,
                ));
                break;
            };
            remaining = Some(left);
        }
        if let Err(e) = out.write_all(chunk.as_ref()).await {
            stream_result = Err(IonError::io(path, e));
            break;
        }
        advanced(chunk.as_ref().len());
    }
    // Finish queued filesystem work even on a network/write error before
    // releasing the download admission and exposing these bytes to a resume.
    out.flush().await.map_err(|e| IonError::io(path, e))?;
    out.sync_all().await.map_err(|e| IonError::io(path, e))?;
    stream_result?;
    check_cancel(cancel)
}

/// One file of a download: its path in the repo, where it goes, and its size
/// and oid from the repo tree.
struct PlannedFile<'a> {
    repo_path: &'a str,
    local: PathBuf,
    size: Option<u64>,
    oid: Option<&'a str>,
}

/// Download progress across all files, reported as `download://progress`.
struct Progress<'a> {
    sink: &'a dyn EventSink,
    request_id: Option<&'a str>,
    repo_id: &'a str,
    total_files: usize,
    overall_total: u64,
    overall_done: u64,
}

impl Progress<'_> {
    fn emit(&self, file: &str, index: usize, done: u64, total: u64) {
        self.sink.emit(IonEvent::DownloadProgress(DownloadProgress {
            request_id: self.request_id.map(str::to_owned),
            repo_id: self.repo_id.to_string(),
            current_file: file.to_string(),
            file_index: index,
            total_files: self.total_files,
            bytes_done: done,
            bytes_total: total,
            overall_bytes_done: self.overall_done,
            overall_bytes_total: self.overall_total,
        }));
    }
}

/// Download a repo into ~/models/<owner>__<repo>. With `quant`, only .gguf
/// files tagged with that quant (plus small metadata files) are fetched.
///
/// llama.cpp downloads are checked (`CheckedDownload`): a valid repo id,
/// room on disk, every file from the commit `main` points at, written to
/// `<name>.part` and renamed once its size matches the tree, and a manifest
/// of what was written. Running one again resumes a `.part` that still
/// holds the repo's content. MLX downloads write to their final names
/// (`fetch_direct`). Both engines require known write sizes and verified
/// destination capacity before creating a download folder or file.
async fn do_download(
    sink: &dyn EventSink,
    root: &DataRoot,
    repo_id: &str,
    quant: Option<&str>,
    confirm_all: bool,
    request_id: Option<&str>,
    cancel: &AtomicBool,
) -> IonResult<DownloadOutcome> {
    check_cancel(cancel)?;
    let checked = ActiveEngine::KIND == "llamacpp";
    let root = root.clone();
    let models = tokio::task::spawn_blocking(move || models_dir(&root))
        .await
        .map_err(|_| {
            IonError::internal(
                "The models folder check stopped. Restart ion and check the folder in Settings."
                    .into(),
            )
        })??;
    let target = if checked {
        target_dir_for(&models, repo_id)?
    } else {
        models.join(repo_id.replace('/', "__"))
    };

    let token = tokio::task::spawn_blocking(crate::hf_auth::resolve_token)
        .await
        .map_err(|_| IonError::internal("The Hugging Face credential read stopped. Restart ion and check the token in Settings.".into()))??;
    let token = token.as_deref();

    // Build reqwest client with a long timeout for the API calls.
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|_| {
            IonError::internal(
                "Could not initialize the Hugging Face client. Restart ion and retry the download."
                    .into(),
            )
        })?;

    // 1. The commit to fetch from, and its file tree
    let revision = if checked {
        cancellable_network(cancel, main_commit(&client, token, repo_id)).await?
    } else {
        "main".to_string()
    };
    let tree_url =
        format!("https://huggingface.co/api/models/{repo_id}/tree/{revision}?recursive=true");
    let tree: Vec<HfTreeEntry> = cancellable_network(cancel, async {
        hf_api_get(&client, token, &tree_url, repo_id, "tree listing")
            .await?
            .json()
            .await
            .map_err(|_| {
                IonError::upstream(
                    "The Hugging Face file listing could not be read. Retry the download.".into(),
                    true,
                )
            })
    })
    .await?;

    // 2. Pick the files and where they go
    let selected = select_files(&tree, quant);
    if let Some(q) = quant {
        if !selected
            .iter()
            .any(|f| f.path.to_ascii_lowercase().ends_with(".gguf"))
        {
            return Err(IonError::not_found(no_match_message(&tree, repo_id, q)));
        }
    }
    let mut files = Vec::with_capacity(selected.len());
    for entry in selected {
        // ion's own file names in the folder; no model repo has them.
        if checked && (entry.path == MANIFEST || entry.path == MANIFEST_TMP) {
            continue;
        }
        let local = local_path_for(&target, &entry.path).ok_or_else(|| {
            IonError::upstream(format!("Hugging Face lists an unsafe file path in {repo_id}. Choose another repository."), false)
        })?;
        files.push(PlannedFile {
            repo_path: &entry.path,
            local,
            size: entry.size,
            oid: entry.oid.as_deref(),
        });
    }

    // 3. Plan every engine's writes before creating any download targets.
    let manifest = if checked {
        // Unreadable, it is replaced; without its records no .part resumes.
        Some(Manifest::load(&target).ok().flatten().unwrap_or_default())
    } else {
        None
    };
    let steps: Vec<FileStep> = files
        .iter()
        .map(|file| match &manifest {
            Some(manifest) => file_step(file, manifest),
            None => direct_file_step(file),
        })
        .collect();
    let needed = bytes_still_needed(&files, &steps)?;
    let already_present = all_files_present(&steps)?;
    let total_files = files.len();
    let overall_total = files.iter().try_fold(0u64, |total, file| {
        total.checked_add(file.size.unwrap_or(0)).ok_or_else(|| {
            IonError::upstream("The repository's total download size is too large to verify. Choose a smaller download.".into(), false)
        })
    })?;
    // The repo folder may itself link to another drive.
    let lands_on = if target.is_dir() { &target } else { &models };
    ensure_disk_space(lands_on, needed).await?;
    check_cancel(cancel)?;
    if checked && quant.is_none() && !confirm_all {
        return Ok(DownloadOutcome::ConfirmAll {
            total_files,
            total_bytes: overall_total,
        });
    }
    check_cancel(cancel)?;
    create_download_target(&target)?;

    sink.emit(IonEvent::DownloadStarted(download_started_payload(
        request_id,
        repo_id,
        total_files,
        overall_total,
    )));

    // Use a separate client for the streaming downloads with no timeout
    // (individual files can be tens of GB).
    let stream_client = reqwest::Client::builder().build().map_err(|_| {
        IonError::internal(
            "Could not initialize the Hugging Face download client. Restart ion and retry.".into(),
        )
    })?;

    let mut progress = Progress {
        sink,
        request_id,
        repo_id,
        total_files,
        overall_total,
        overall_done: 0,
    };
    if let Some(manifest) = manifest {
        let mut download = CheckedDownload {
            client: &stream_client,
            token,
            base_url: format!("https://huggingface.co/{repo_id}/resolve/{revision}/"),
            target: &target,
            manifest,
            cancel,
        };
        for (idx, (file, step)) in files.iter().zip(steps).enumerate() {
            check_cancel(cancel)?;
            download.fetch(file, step, idx + 1, &mut progress).await?;
        }
    } else {
        for (idx, (file, step)) in files.iter().zip(steps).enumerate() {
            check_cancel(cancel)?;
            fetch_direct(
                &stream_client,
                token,
                repo_id,
                file,
                step,
                idx + 1,
                &mut progress,
                cancel,
            )
            .await?;
        }
    }

    check_cancel(cancel)?;
    let local_path = target.to_string_lossy().into_owned();
    sink.emit(IonEvent::DownloadFinished(DownloadFinished {
        request_id: request_id.map(str::to_owned),
        repo_id: repo_id.to_string(),
        local_path: local_path.clone(),
        already_present,
    }));
    Ok(DownloadOutcome::Finished {
        local_path,
        already_present,
    })
}

/// The `download://started` payload.
pub(crate) fn download_started_payload(
    request_id: Option<&str>,
    repo_id: &str,
    total_files: usize,
    overall_total: u64,
) -> DownloadStarted {
    DownloadStarted {
        overall_bytes_total: overall_total,
        repo_id: repo_id.to_string(),
        request_id: request_id.map(str::to_owned),
        total_files,
    }
}

fn create_download_target(target: &Path) -> IonResult<()> {
    // The selected root must still exist after metadata requests. Creating
    // only this direct child never recreates a missing configured models root.
    match fs::create_dir(target) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists && target.is_dir() => Ok(()),
        Err(error) => Err(IonError::io(target, error)),
    }
}

/// GET a Hugging Face API URL; the statuses a repo answers with become clear
/// errors. `what` names the call in the others.
async fn hf_api_get(
    client: &reqwest::Client,
    token: Option<&str>,
    url: &str,
    repo_id: &str,
    what: &str,
) -> IonResult<reqwest::Response> {
    let resp = with_hf_auth(client.get(url), token)
        .send()
        .await
        .map_err(|_| {
            IonError::upstream(
                format!("The Hugging Face {what} request failed. Check your connection and retry."),
                true,
            )
        })?;
    if !resp.status().is_success() {
        return Err(hf_refusal(client, url, resp, token, repo_id).await);
    }
    Ok(resp)
}

/// The commit `main` points at now. A checked download takes the tree and
/// every file from it, so a resumed `.part` never mixes two uploads of a file
/// that was replaced under the same name.
async fn main_commit(
    client: &reqwest::Client,
    token: Option<&str>,
    repo_id: &str,
) -> IonResult<String> {
    let url = format!("https://huggingface.co/api/models/{repo_id}/revision/main?expand%5B%5D=sha");
    let info: serde_json::Value = hf_api_get(client, token, &url, repo_id, "revision lookup")
        .await?
        .json()
        .await
        .map_err(|_| {
            IonError::upstream(
                "The Hugging Face revision details could not be read. Retry the download.".into(),
                true,
            )
        })?;
    info.get("sha")
        .and_then(|sha| sha.as_str())
        .filter(|sha| is_commit_id(sha))
        .map(String::from)
        .ok_or_else(|| {
            IonError::upstream(
                format!(
                    "Hugging Face names no commit for {repo_id}. Check the model page and retry."
                ),
                true,
            )
        })
}

/// A full git commit id: 40 lowercase hex digits.
fn is_commit_id(s: &str) -> bool {
    s.len() == 40
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// What a checked download still has to do for one file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FileStep {
    /// It is in place: its size matches, and no record says it holds other
    /// content than the repo lists now (with no oid either way, the size
    /// decides).
    Done,
    /// `<name>.part` holds all of it; only the rename is left.
    Rename,
    /// Continue `<name>.part`, which holds this many bytes of the content.
    Resume(u64),
    /// Fetch it from the start.
    Fetch,
}

/// No files need fetching or publishing. This is a repository size/manifest
/// comparison, not a content hash or model-load integrity check.
fn all_files_present(steps: &[FileStep]) -> IonResult<bool> {
    if steps.is_empty() {
        return Err(IonError::not_found("The repository lists no downloadable files. Check the repository ID and try another model.".into()));
    }
    Ok(steps.iter().all(|step| *step == FileStep::Done))
}

/// The step for `file`. A `.part` counts only when the manifest says it holds
/// the content the repo lists now (the same oid); otherwise it starts over.
fn file_step(file: &PlannedFile, manifest: &Manifest) -> FileStep {
    let Some(size) = file.size else {
        return FileStep::Fetch;
    };
    let recorded = |key: &str| manifest.files.get(key).map(String::as_str);
    let replaced = matches!(
        (recorded(file.repo_path), file.oid),
        (Some(was), Some(now)) if was != now
    );
    if file_len(&file.local) == Some(size) && !replaced {
        return FileStep::Done;
    }
    let part = file_len(&with_suffix(&file.local, ".part"));
    match (part, file.oid) {
        (Some(have), Some(oid))
            if have <= size && recorded(&part_key(file.repo_path)) == Some(oid) =>
        {
            match have {
                0 => FileStep::Fetch,
                have if have == size => FileStep::Rename,
                have => FileStep::Resume(have),
            }
        }
        _ => FileStep::Fetch,
    }
}

/// MLX does not resume partial files. Use this same decision for admission
/// and fetching, so only files already complete can avoid a payload budget.
fn direct_file_step(file: &PlannedFile) -> FileStep {
    match file.size {
        Some(size) if file_len(&file.local) == Some(size) => FileStep::Done,
        _ => FileStep::Fetch,
    }
}

/// Payload bytes still to write for either engine. Unknown sizes cannot
/// masquerade as no work; refuse them before any target or file is created.
fn bytes_still_needed(files: &[PlannedFile], steps: &[FileStep]) -> IonResult<u64> {
    if files.len() != steps.len() {
        return Err(IonError::internal(
            "The download plan is incomplete. Retry the download.".into(),
        ));
    }
    files.iter().zip(steps).try_fold(0u64, |total, (file, step)| {
        let needed = match step {
            FileStep::Done | FileStep::Rename => 0,
            FileStep::Resume(_) | FileStep::Fetch => {
                let size = file.size.ok_or_else(|| IonError::upstream(format!(
                    "Hugging Face did not report the size of {}. Cannot verify disk space; retry after the repository provides file sizes.",
                    file.repo_path
                ), false))?;
                let have = match step { FileStep::Resume(have) => *have, _ => 0 };
                size.checked_sub(have).ok_or_else(|| IonError::internal(
                    "The partial download exceeds its planned size. Retry the download.".into()
                ))?
            }
        };
        total.checked_add(needed).ok_or_else(|| IonError::upstream(
            "The repository's remaining download size is too large to verify. Choose a smaller download.".into(), false,
        ))
    })
}

/// A llama.cpp download: where it fetches from (one commit) and the manifest
/// of what it writes into `target`.
struct CheckedDownload<'a> {
    client: &'a reqwest::Client,
    token: Option<&'a str>,
    /// `https://huggingface.co/<repo>/resolve/<commit>/`
    base_url: String,
    target: &'a Path,
    manifest: Manifest,
    cancel: &'a AtomicBool,
}

impl CheckedDownload<'_> {
    /// Carry out `step` for `file`: fetch or resume its `.part`, check the
    /// size against the repo tree, rename it into place, and keep the
    /// manifest up to date throughout.
    async fn fetch(
        &mut self,
        file: &PlannedFile<'_>,
        step: FileStep,
        index: usize,
        progress: &mut Progress<'_>,
    ) -> IonResult<()> {
        // Ensure parent dirs exist (repo files can be nested)
        if let Some(parent) = file.local.parent() {
            fs::create_dir_all(parent).map_err(|e| IonError::io(parent, e))?;
        }
        let oid = file.oid.unwrap_or_default();
        let part = with_suffix(&file.local, ".part");
        let size = file.size.unwrap_or(0);
        if step == FileStep::Done {
            progress.overall_done += size;
            progress.emit(file.repo_path, index, size, size);
            // An older partial download ion left beside it is of no use.
            if self
                .manifest
                .files
                .remove(&part_key(file.repo_path))
                .is_some()
            {
                let _ = fs::remove_file(&part);
                self.manifest.save(self.target)?;
            }
            // A file from before manifests is listed from now on.
            if !self.manifest.files.contains_key(file.repo_path) {
                self.manifest
                    .record(self.target, file.repo_path.to_string(), oid)?;
            }
            return Ok(());
        }

        let _writing = Writing::new(&part);
        match step {
            FileStep::Resume(have) => self.stream_into(&part, file, have, index, progress).await?,
            FileStep::Fetch => {
                // Empty the .part before recording what it will hold.
                if fs::symlink_metadata(&part).is_ok() {
                    fs::remove_file(&part).map_err(|e| IonError::io(&part, e))?;
                }
                self.manifest
                    .record(self.target, part_key(file.repo_path), oid)?;
                self.stream_into(&part, file, 0, index, progress).await?;
            }
            FileStep::Done | FileStep::Rename => {
                progress.overall_done += size;
                progress.emit(file.repo_path, index, size, size);
            }
        }

        let got = fs::metadata(&part)
            .map_err(|e| IonError::io(&part, e))?
            .len();
        if let Some(size) = file.size.filter(|&size| size != got) {
            let next = if got > size {
                let _ = fs::remove_file(&part);
                "fetch it again"
            } else {
                "resume it"
            };
            return Err(IonError::upstream(format!(
                "{} came out at {got} bytes but Hugging Face lists {size}. Start the download again to {next}.",
                file.repo_path
            ), true));
        }
        tokio::fs::rename(&part, &file.local)
            .await
            .map_err(|e| IonError::io(&file.local, e))?;
        self.manifest.files.remove(&part_key(file.repo_path));
        self.manifest
            .files
            .insert(file.repo_path.to_string(), oid.to_string());
        self.manifest.save(self.target)
    }

    /// Stream `file` into `part`, which holds `have` bytes of it: appended to
    /// when the server sends the rest, written anew when it sends it all.
    async fn stream_into(
        &self,
        part: &Path,
        file: &PlannedFile<'_>,
        have: u64,
        index: usize,
        progress: &mut Progress<'_>,
    ) -> IonResult<()> {
        let url = format!("{}{}", self.base_url, file.repo_path);
        let (resp, from) = cancellable_network(
            self.cancel,
            open_from(self.client, &url, self.token, have, file.repo_path),
        )
        .await?;
        let file_total = file
            .size
            .unwrap_or_else(|| from + resp.content_length().unwrap_or(0));
        let mut out = if from > 0 {
            tokio::fs::OpenOptions::new().append(true).open(part).await
        } else {
            tokio::fs::File::create(part).await
        }
        .map_err(|e| IonError::io(part, e))?;
        let mut file_done = from;
        progress.overall_done += from;
        let mut stream = resp.bytes_stream();
        let mut last_emit = Instant::now();

        let result =
            write_download_stream(&mut stream, &mut out, part, self.cancel, None, |bytes| {
                file_done += bytes as u64;
                progress.overall_done += bytes as u64;
                if last_emit.elapsed() > Duration::from_millis(250) {
                    progress.emit(file.repo_path, index, file_done, file_total);
                    last_emit = Instant::now();
                }
            })
            .await;
        // Final per-file emit
        progress.emit(file.repo_path, index, file_done, file_total);
        // What was written stays in the .part for the next run to resume.
        result
    }
}

/// GET a repo file for a `.part` that holds `have` bytes of it. Returns the
/// response and the offset its body starts at: `have` for a 206 whose
/// Content-Range starts there, else 0, the whole file. A 206 for any other
/// range is not trusted, nor is a 416: then the whole file is asked for.
async fn open_from(
    client: &reqwest::Client,
    url: &str,
    token: Option<&str>,
    have: u64,
    repo_path: &str,
) -> IonResult<(reqwest::Response, u64)> {
    if have > 0 {
        let resp = request_from(client, url, token, have).await?;
        match resp.status() {
            reqwest::StatusCode::PARTIAL_CONTENT => {
                let start = resp
                    .headers()
                    .get(reqwest::header::CONTENT_RANGE)
                    .and_then(|v| v.to_str().ok())
                    .and_then(content_range_start);
                if start == Some(have) {
                    return Ok((resp, have));
                }
            }
            reqwest::StatusCode::RANGE_NOT_SATISFIABLE => {}
            // The range was ignored (the whole file follows) or refused.
            _ => {
                return whole_file(client, url, resp, repo_path, token)
                    .await
                    .map(|resp| (resp, 0))
            }
        }
    }
    let resp = request_from(client, url, token, 0).await?;
    whole_file(client, url, resp, repo_path, token)
        .await
        .map(|resp| (resp, 0))
}

/// `resp` if it carries a whole file: a 2xx other than 206. `url` is the
/// request's, for `hf_refusal`.
async fn whole_file(
    client: &reqwest::Client,
    url: &str,
    resp: reqwest::Response,
    repo_path: &str,
    token: Option<&str>,
) -> IonResult<reqwest::Response> {
    let status = resp.status();
    if status.is_success() && status != reqwest::StatusCode::PARTIAL_CONTENT {
        return Ok(resp);
    }
    Err(hf_refusal(client, url, resp, token, repo_path).await)
}

/// MLX: fetch one file straight to its final name, as ion always has. A file
/// whose size already matches the repo tree is skipped.
// The download loop's state, passed as is; a struct would only rename it.
#[allow(clippy::too_many_arguments)]
async fn fetch_direct(
    client: &reqwest::Client,
    token: Option<&str>,
    repo_id: &str,
    file: &PlannedFile<'_>,
    step: FileStep,
    index: usize,
    progress: &mut Progress<'_>,
    cancel: &AtomicBool,
) -> IonResult<()> {
    let size_hint = file.size.unwrap_or(0);
    if step == FileStep::Done {
        // A file removed or changed after admission has no reserved payload
        // budget. Replan instead of silently starting an unbudgeted write.
        if direct_file_step(file) != FileStep::Done {
            return Err(IonError::conflict(format!(
                "{} changed after the disk-space check. Retry the download.",
                file.local.display()
            )));
        }
        progress.overall_done += size_hint;
        progress.emit(file.repo_path, index, size_hint, size_hint);
        return Ok(());
    }

    let url = format!(
        "https://huggingface.co/{repo_id}/resolve/main/{}",
        file.repo_path
    );
    let resp = cancellable_network(cancel, async {
        let resp = request_from(client, &url, token, 0).await?;
        whole_file(client, &url, resp, file.repo_path, token).await
    })
    .await?;
    // main may have changed since the tree listing. Reject a different known
    // size before truncating a local file; chunked bodies get the same budget.
    let (mut out, actual_total) = create_direct_file(file, resp.content_length()).await?;
    let mut stream = resp.bytes_stream();
    let mut file_done: u64 = 0;
    let mut last_emit = Instant::now();

    let result = write_download_stream(
        &mut stream,
        &mut out,
        &file.local,
        cancel,
        Some(actual_total),
        |bytes| {
            file_done += bytes as u64;
            progress.overall_done += bytes as u64;
            if last_emit.elapsed() > Duration::from_millis(250) {
                progress.emit(file.repo_path, index, file_done, actual_total);
                last_emit = Instant::now();
            }
        },
    )
    .await;
    // Final per-file emit
    progress.emit(file.repo_path, index, file_done, actual_total);
    result?;
    if file_done != actual_total {
        return Err(IonError::upstream(format!(
            "{} came out at {file_done} bytes but the admitted size was {actual_total}. Retry the download.",
            file.repo_path
        ), true));
    }
    Ok(())
}

async fn create_direct_file(
    file: &PlannedFile<'_>,
    content_length: Option<u64>,
) -> IonResult<(tokio::fs::File, u64)> {
    let expected = file.size.ok_or_else(|| IonError::upstream(format!(
        "Hugging Face did not report the size of {}. Retry after the repository provides file sizes.", file.repo_path
    ), false))?;
    if content_length.is_some_and(|size| size != expected) {
        return Err(IonError::upstream(format!(
            "The response size of {} differs from its admitted size. Retry the download to refresh repository metadata.",
            file.repo_path
        ), true));
    }
    if let Some(parent) = file.local.parent() {
        fs::create_dir_all(parent).map_err(|e| IonError::io(parent, e))?;
    }
    let out = tokio::fs::File::create(&file.local)
        .await
        .map_err(|e| IonError::io(&file.local, e))?;
    Ok((out, expected))
}

/// GET a repo file, from byte `from` on when that is above zero.
async fn request_from(
    client: &reqwest::Client,
    url: &str,
    token: Option<&str>,
    from: u64,
) -> IonResult<reqwest::Response> {
    let mut req = with_hf_auth(client.get(url), token);
    if from > 0 {
        req = req.header(reqwest::header::RANGE, format!("bytes={from}-"));
    }
    req.send().await.map_err(|_| {
        IonError::upstream(
            "A Hugging Face file request failed. Check your connection and retry the download."
                .into(),
            true,
        )
    })
}

fn with_hf_auth(request: reqwest::RequestBuilder, token: Option<&str>) -> reqwest::RequestBuilder {
    match token {
        Some(token) => request.bearer_auth(token),
        None => request,
    }
}

/// How long a refused request waits for `/api/whoami-v2`. Short in tests, so
/// the case of a Hub that never answers stays quick, but well above
/// `CANCEL_POLL`, so a cancel during the wait is seen before it ends.
const HF_WHOAMI_TIMEOUT: Duration = if cfg!(test) {
    Duration::from_millis(1500)
} else {
    Duration::from_secs(10)
};

/// The error for an unsuccessful Hugging Face `response` to a GET of `url`.
/// Since at least 2026-12-12 the Hub answers a missing repo and a refused
/// token alike: 401, no `X-Error-Code`, "Invalid username or password.". So a
/// request that sent a token and got such a 401 asks `/api/whoami-v2` once,
/// with the same token, on the host `url` names; the token goes to no other
/// host. A 401 there means the token was refused; any other answer, or none,
/// leaves the mapping as it was.
async fn hf_refusal(
    client: &reqwest::Client,
    url: &str,
    response: reqwest::Response,
    token: Option<&str>,
    resource: &str,
) -> IonError {
    let headers = response.headers();
    let ambiguous = response.status() == reqwest::StatusCode::UNAUTHORIZED
        && known_hf_code(headers).is_none()
        && !says_invalid_credentials(headers);
    let token_refused = match token {
        Some(token) if ambiguous => hf_whoami_refuses(client, url, token).await,
        _ => false,
    };
    hf_response_error(&response, token.is_some(), token_refused, resource)
}

/// Whether `/api/whoami-v2` on `url`'s host answers 401 to `token`. A failed
/// or slow request is no answer: false.
async fn hf_whoami_refuses(client: &reqwest::Client, url: &str, token: &str) -> bool {
    let Ok(mut whoami) = reqwest::Url::parse(url) else {
        return false;
    };
    whoami.set_path("/api/whoami-v2");
    whoami.set_query(None);
    whoami.set_fragment(None);
    with_hf_auth(client.get(whoami), Some(token))
        .timeout(HF_WHOAMI_TIMEOUT)
        .send()
        .await
        .is_ok_and(|resp| resp.status() == reqwest::StatusCode::UNAUTHORIZED)
}

/// The `X-Error-Code` values ion maps, if `headers` carry one.
fn known_hf_code(headers: &reqwest::header::HeaderMap) -> Option<&str> {
    match headers
        .get("x-error-code")
        .and_then(|value| value.to_str().ok())
    {
        Some(code @ ("GatedRepo" | "RepoNotFound" | "RevisionNotFound" | "EntryNotFound")) => {
            Some(code)
        }
        _ => None,
    }
}

/// The message the Hub gave a refused token before 2026-12-12.
fn says_invalid_credentials(headers: &reqwest::header::HeaderMap) -> bool {
    headers
        .get("x-error-message")
        .is_some_and(|value| value.as_bytes() == b"Invalid credentials in Authorization header")
}

/// `token_refused`: `/api/whoami-v2` refused the request's token.
fn hf_response_error(
    response: &reqwest::Response,
    authenticated: bool,
    token_refused: bool,
    resource: &str,
) -> IonError {
    use reqwest::StatusCode;

    let status = response.status();
    let headers = response.headers();
    let error_code = headers.get("x-error-code");
    let known_code = known_hf_code(headers);
    let credentials_refused = || token_refused || says_invalid_credentials(headers);
    let not_found = || {
        IonError::not_found(format!(
        "Hugging Face could not find {resource}: it may be missing, private or gated. Check the repository ID and your access in Settings."
    ))
    };
    let error = match (known_code, status) {
        (Some("GatedRepo"), _) if authenticated => IonError::dependency(format!(
            "Access to {resource} is gated. Request access or accept the license on the Hugging Face model page, then retry."
        )),
        (Some("GatedRepo"), _) => IonError::dependency(format!(
            "Access to {resource} is gated. Sign in on the Hugging Face model page, request access, and save your token in Settings."
        )),
        (Some("RepoNotFound"), _) => not_found(),
        (Some("RevisionNotFound" | "EntryNotFound"), _) => IonError::not_found(format!(
            "Hugging Face could not find the requested revision or file for {resource}. Check the model page and retry the download."
        )),
        (_, StatusCode::UNAUTHORIZED) if credentials_refused() => IonError::dependency(
            "The Hugging Face token was refused. Sign in again and update the token in Settings or its environment variable.".into()
        ),
        (_, StatusCode::UNAUTHORIZED) if error_code.is_none() => not_found(),
        (_, StatusCode::NOT_FOUND) => not_found(),
        (_, StatusCode::FORBIDDEN | StatusCode::UNAUTHORIZED) => IonError::upstream(format!(
            "Hugging Face denied access to {resource}. Check repository access and token permissions in Settings."
        ), false),
        _ => IonError::upstream(
            format!("Hugging Face returned status {} for {resource}. Retry the download or check the model page.", status.as_u16()),
            status.is_server_error() || matches!(status, StatusCode::REQUEST_TIMEOUT | StatusCode::TOO_MANY_REQUESTS | StatusCode::PARTIAL_CONTENT),
        ),
    };
    let mut details = serde_json::Map::new();
    details.insert("upstream_status".into(), status.as_u16().into());
    if let Some(code) = known_code {
        details.insert("hf_error_code".into(), code.into());
    }
    error.with_details(details)
}

/// First byte of a partial response: "bytes 1000-1999/2000" → 1000.
fn content_range_start(value: &str) -> Option<u64> {
    value
        .strip_prefix("bytes ")?
        .split('-')
        .next()?
        .trim()
        .parse()
        .ok()
}

/// Refuse a download that would not fit, with DISK_HEADROOM to spare, on the
/// filesystem holding `dir`. Query the destination itself, including mounted
/// network folders; an unknown capacity or timed-out probe cannot admit a write.
async fn ensure_disk_space(dir: &Path, needed: u64) -> IonResult<()> {
    // Even zero payload bytes can create folders or update a manifest.
    // Always verify the destination and leave the shared metadata headroom.
    checked_disk_space(
        dir.to_path_buf(),
        needed,
        DISK_PROBE_TIMEOUT,
        available_space,
    )
    .await
}

async fn checked_disk_space(
    dir: PathBuf,
    needed: u64,
    timeout: Duration,
    probe: impl FnOnce(&Path) -> IonResult<u64> + Send + 'static,
) -> IonResult<()> {
    let checked_dir = dir.clone();
    let probe = tokio::task::spawn_blocking(move || {
        let available = probe(&checked_dir)?;
        check_room(needed, available, &checked_dir)
    });
    tokio::time::timeout(timeout, probe)
        .await
        .map_err(|_| {
            IonError::internal(format!(
                "The disk-space check for {} timed out. Check the folder and retry the download.",
                dir.display()
            ))
        })?
        .map_err(|_| {
            IonError::internal(format!(
                "The disk-space check for {} stopped. Restart ion and retry the download.",
                dir.display()
            ))
        })?
}

fn available_space(dir: &Path) -> IonResult<u64> {
    #[cfg(windows)]
    {
        windows_available_space(dir)
    }
    #[cfg(unix)]
    {
        unix_available_space(dir)
    }
    #[cfg(not(any(windows, unix)))]
    {
        Err(IonError::internal(format!("Cannot verify free space for {} on this platform. Use a supported platform to download the model.", dir.display())))
    }
}

#[cfg(windows)]
fn windows_available_space(dir: &Path) -> IonResult<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

    // Canonicalization follows folder junctions and preserves the extended
    // Windows prefix. Both filesystem calls run only in a blocking worker.
    let canonical = fs::canonicalize(dir).map_err(|e| IonError::io(dir, e))?;
    let mut wide: Vec<u16> = canonical.as_os_str().encode_wide().collect();
    if wide.contains(&0) {
        return Err(IonError::validation(format!(
            "The models folder {} contains a NUL character. Select a valid folder in Settings.",
            dir.display()
        )));
    }
    if wide.last() != Some(&92) {
        wide.push(92);
    }
    wide.push(0);
    let mut available = 0u64;
    // SAFETY: wide is a terminated UTF-16 directory; output is a valid u64.
    if unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut available,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    } == 0
    {
        return Err(IonError::io(dir, io::Error::last_os_error()));
    }
    Ok(available)
}

#[cfg(unix)]
// statvfs field widths differ across Unix targets (macOS f_bavail is 32-bit), so
// a cast one target needs is a same-type cast on another.
#[allow(clippy::unnecessary_cast)]
fn unix_available_space(dir: &Path) -> IonResult<u64> {
    use std::os::fd::AsRawFd;

    // Keep the actual directory open through the query. This handles tmpfs,
    // NFS/CIFS and paths reached through links without a guessed parent mount.
    let directory = fs::File::open(dir).map_err(|e| IonError::io(dir, e))?;
    if !directory
        .metadata()
        .map_err(|e| IonError::io(dir, e))?
        .is_dir()
    {
        return Err(IonError::internal(format!(
            "The models folder {} is not a directory. Choose a folder in Settings.",
            dir.display()
        )));
    }
    let mut stats = std::mem::MaybeUninit::<libc::statvfs>::zeroed();
    // SAFETY: directory owns a live descriptor; stats points to a zeroed,
    // correctly sized statvfs that is read only after the successful call.
    if unsafe { libc::fstatvfs(directory.as_raw_fd(), stats.as_mut_ptr()) } != 0 {
        return Err(IonError::io(dir, io::Error::last_os_error()));
    }
    let stats = unsafe { stats.assume_init() };
    available_block_bytes(stats.f_bavail as u64, stats.f_frsize as u64).ok_or_else(|| {
        IonError::internal(format!("The filesystem reported an invalid available-space value for {}. Check the folder and retry before downloading.", dir.display()))
    })
}

#[cfg(any(unix, test))]
fn available_block_bytes(blocks: u64, fragment_size: u64) -> Option<u64> {
    // f_bavail excludes blocks reserved from ordinary users. Do not substitute
    // f_bfree, a filesystem total or saturating arithmetic for unavailable data.
    blocks
        .checked_mul(fragment_size)
        .filter(|_| fragment_size != 0)
}

fn check_room(needed: u64, available: u64, mount: &Path) -> IonResult<()> {
    if needed
        .checked_add(DISK_HEADROOM)
        .is_some_and(|total| total <= available)
    {
        return Ok(());
    }
    Err(IonError::internal(format!(
        "Not enough disk space: the download needs {} more (plus {} to spare), but {} has only {} free. Free space or choose another models folder in Settings.",
        format_gb(needed),
        format_gb(DISK_HEADROOM),
        mount.display(),
        format_gb(available)
    )))
}

/// Bytes in decimal GB, the unit Hugging Face lists sizes in.
fn format_gb(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / 1e9)
}

/// Throwaway folders for tests that touch the filesystem.
#[cfg(test)]
pub(crate) mod test_dirs {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A new, empty folder under the system temp dir, removed on drop.
    pub struct TempDir(PathBuf);

    impl TempDir {
        pub fn new(tag: &str) -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.subsec_nanos())
                .unwrap_or(0);
            let dir = std::env::temp_dir().join(format!(
                "ion-llm-test-{tag}-{}-{}-{nanos}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        pub fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Write `len` zero bytes to `path`, creating its folders.
    pub fn write_file(path: &Path, len: usize) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, vec![0u8; len]).unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::test_dirs::{write_file, TempDir};
    use super::*;

    #[test]
    fn download_cancelled_payload_bytes_are_pinned() {
        assert_eq!(
            serde_json::to_string(&download_cancelled_payload("example/repo", None)).unwrap(),
            r#"{"repo_id":"example/repo","request_id":null}"#
        );
        assert_eq!(
            serde_json::to_string(&download_cancelled_payload(
                "example/repo",
                Some("request-1")
            ))
            .unwrap(),
            r#"{"repo_id":"example/repo","request_id":"request-1"}"#
        );
    }

    #[test]
    fn download_started_payload_bytes_are_pinned() {
        assert_eq!(
            serde_json::to_string(&download_started_payload(None, "example/repo", 2, 4096))
                .unwrap(),
            r#"{"overall_bytes_total":4096,"repo_id":"example/repo","request_id":null,"total_files":2}"#
        );
        assert_eq!(
            serde_json::to_string(&download_started_payload(
                Some("request-1"),
                "example/repo",
                2,
                4096
            ))
            .unwrap(),
            r#"{"overall_bytes_total":4096,"repo_id":"example/repo","request_id":"request-1","total_files":2}"#
        );
    }

    #[test]
    fn fr10_final_default_models_root_rejects_regular_file() {
        let dir = TempDir::new("default-models-file");
        let models = dir.path().join("models");
        fs::write(&models, b"not a directory").unwrap();
        let error = resolve_models_dir(None, || Ok(models.clone())).unwrap_err();
        assert_eq!(
            serde_json::to_value(&error).unwrap()["error"]["code"],
            "validation.failed"
        );
        assert!(error.detail().contains(models.to_string_lossy().as_ref()));
        assert_eq!(fs::read(&models).unwrap(), b"not a directory");
    }

    #[test]
    fn fr10_incomplete_model_deletion_rollback_requires_recovery() {
        let dir = TempDir::new("delete-incomplete-rollback");
        let first = dir.path().join("first.gguf");
        let busy = dir.path().join("busy.gguf");
        let staged = with_suffix(&first, ".ion-llm-delete");
        write_file(&first, 1);
        write_file(&busy, 1);
        let error = remove_all_or_nothing(&[first.clone(), busy.clone()], |from, to| {
            if from == busy {
                return Err(io::Error::new(
                    io::ErrorKind::ResourceBusy,
                    "fixture sharing violation",
                ));
            }
            if from == staged {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "fixture rollback access denied",
                ));
            }
            fs::rename(from, to)
        })
        .unwrap_err();

        assert!(staged.is_file());
        assert!(!first.exists());
        assert!(busy.is_file());
        let payload = serde_json::to_value(&error).unwrap();
        assert_eq!(payload["error"]["code"], "internal", "{payload}");
        assert_eq!(payload["error"]["retryable"], false, "{payload}");
        let message = error.detail();
        assert!(message.contains(&*staged.to_string_lossy()), "{message}");
        assert!(message.contains("fixture sharing violation"), "{message}");
    }

    #[test]
    fn configured_models_root_never_creates_or_falls_back() {
        let dir = TempDir::new("configured-root");
        let chosen = dir.path().join("chosen");
        let fallback = || panic!("configured root must not consult the default");
        let error = resolve_models_dir(Some(chosen.clone()), fallback).unwrap_err();
        assert!(error.detail().contains(&*chosen.to_string_lossy()));
        let payload = serde_json::to_value(error).unwrap();
        assert_eq!(payload["error"]["code"], "internal");
        assert_eq!(
            payload["error"]["details"]["path"],
            chosen.to_string_lossy().as_ref()
        );
        assert!(!chosen.exists());
        fs::write(&chosen, b"not a directory").unwrap();
        assert!(resolve_models_dir(Some(chosen.clone()), fallback)
            .unwrap_err()
            .to_string()
            .contains("not a folder"));
        fs::remove_file(&chosen).unwrap();
        fs::create_dir(&chosen).unwrap();
        assert_eq!(
            resolve_models_dir(Some(chosen.clone()), fallback).unwrap(),
            chosen
        );
        assert!(resolve_models_dir(Some(PathBuf::from("relative/models")), fallback).is_err());
    }

    #[test]
    fn unset_models_root_preserves_default_creation() {
        let dir = TempDir::new("default-root");
        let default = dir.path().join("models");
        assert_eq!(
            resolve_models_dir(None, || Ok(default.clone())).unwrap(),
            default
        );
        assert!(default.is_dir());
    }

    #[test]
    fn download_target_does_not_recreate_a_missing_models_root() {
        let dir = TempDir::new("download-target-root");
        let root = dir.path().join("models");
        let target = root.join("owner__repo");
        assert!(create_download_target(&target).is_err());
        assert!(!root.exists());
        fs::create_dir(&root).unwrap();
        create_download_target(&target).unwrap();
        create_download_target(&target).unwrap();
        fs::remove_dir(&target).unwrap();
        fs::write(&target, b"not a directory").unwrap();
        assert!(create_download_target(&target).is_err());
    }

    #[test]
    fn download_activity_is_singleton_and_releases_on_error() {
        let registry = Mutex::new(None);
        let first = DownloadActivity::begin(&registry, None).unwrap();
        assert!(registry.lock().unwrap().is_some());
        assert!(DownloadActivity::begin(&registry, None).is_err());
        drop(first);
        let result = (|| -> IonResult<()> {
            let _download = DownloadActivity::begin(&registry, None)?;
            Err(IonError::internal("metadata request failed".into()))
        })();
        assert!(result.is_err());
        assert!(registry.lock().unwrap().is_none());
    }

    #[test]
    fn idle_and_old_cancellation_cannot_poison_the_next_download() {
        let registry = Mutex::new(None);
        request_cancel(&registry, None);
        let first = DownloadActivity::begin(&registry, None).unwrap();
        assert!(check_cancel(&first.cancel).is_ok());
        let old_flag = first.cancel.clone();
        request_cancel(&registry, None);
        assert!(matches!(
            check_cancel(&first.cancel),
            Err(IonError::Cancelled)
        ));
        // Cancellation is a request, not completion: admission stays occupied.
        assert!(DownloadActivity::begin(&registry, None).is_err());
        drop(first);
        let next = DownloadActivity::begin(&registry, None).unwrap();
        old_flag.store(true, Ordering::Release);
        assert!(check_cancel(&next.cancel).is_ok());
    }

    #[test]
    fn download_cancellation_only_targets_its_request() {
        let registry = Mutex::new(None);
        let first = DownloadActivity::begin(&registry, Some("first")).unwrap();
        request_cancel(&registry, Some("other"));
        assert!(check_cancel(&first.cancel).is_ok());
        request_cancel(&registry, Some("first"));
        assert!(matches!(
            check_cancel(&first.cancel),
            Err(IonError::Cancelled)
        ));
        drop(first);
        let next = DownloadActivity::begin(&registry, Some("next")).unwrap();
        request_cancel(&registry, Some("first"));
        assert!(check_cancel(&next.cancel).is_ok());
        // Existing callers without an ID retain the original cancel behavior.
        request_cancel(&registry, None);
        assert!(matches!(
            check_cancel(&next.cancel),
            Err(IonError::Cancelled)
        ));
    }

    #[tokio::test]
    async fn download_activity_releases_on_cancellation() {
        let registry = Mutex::new(None);
        let work = async {
            let _download = DownloadActivity::begin(&registry, None).unwrap();
            std::future::pending::<()>().await;
        };
        assert!(tokio::time::timeout(Duration::from_millis(20), work)
            .await
            .is_err());
        assert!(registry.lock().unwrap().is_none());
    }

    #[test]
    fn download_registration_waits_for_the_path_save_lock() {
        let registry = Mutex::new(None);
        let lock = crate::paths::storage_mutex().lock().unwrap();
        std::thread::scope(|scope| {
            let (ready_tx, ready_rx) = std::sync::mpsc::channel();
            let (done_tx, done_rx) = std::sync::mpsc::channel();
            let shared = &registry;
            scope.spawn(move || {
                let _download = DownloadActivity::begin(shared, None).unwrap();
                ready_tx.send(()).unwrap();
                done_rx.recv().unwrap();
            });
            assert!(ready_rx.recv_timeout(Duration::from_millis(20)).is_err());
            assert!(registry.lock().unwrap().is_none());
            drop(lock);
            ready_rx.recv_timeout(Duration::from_secs(2)).unwrap();
            assert!(registry.lock().unwrap().is_some());
            done_tx.send(()).unwrap();
        });
        assert!(registry.lock().unwrap().is_none());
    }

    fn tree(entries: &[(&str, u64)]) -> Vec<HfTreeEntry> {
        entries
            .iter()
            .map(|&(path, size)| HfTreeEntry {
                entry_type: "file".into(),
                path: path.into(),
                size: Some(size),
                oid: Some(format!("oid-of-{path}")),
            })
            .collect()
    }

    fn selected(tree: &[HfTreeEntry], quant: &str) -> Vec<String> {
        select_files(tree, Some(quant))
            .iter()
            .map(|e| e.path.clone())
            .collect()
    }

    /// unsloth/Qwen3-30B-A3B-GGUF as the HF tree API listed it on 2026-10-24.
    fn unsloth_qwen3_tree() -> Vec<HfTreeEntry> {
        tree(&[
            (".gitattributes", 3313),
            ("BF16/Qwen3-30B-A3B-BF16-00001-of-00002.gguf", 49693950144),
            ("BF16/Qwen3-30B-A3B-BF16-00002-of-00002.gguf", 11401853280),
            ("Qwen3-30B-A3B-IQ4_NL.gguf", 17310782016),
            ("Qwen3-30B-A3B-IQ4_XS.gguf", 16378073664),
            ("Qwen3-30B-A3B-Q2_K.gguf", 11258610240),
            ("Qwen3-30B-A3B-Q2_K_L.gguf", 11331539520),
            ("Qwen3-30B-A3B-Q4_0.gguf", 17379988032),
            ("Qwen3-30B-A3B-Q4_1.gguf", 19192500800),
            ("Qwen3-30B-A3B-Q4_K_M.gguf", 18556686912),
            ("Qwen3-30B-A3B-Q4_K_S.gguf", 17456009792),
            ("Qwen3-30B-A3B-Q6_K.gguf", 25092532800),
            ("Qwen3-30B-A3B-Q8_0.gguf", 32483932736),
            ("Qwen3-30B-A3B-UD-IQ1_S.gguf", 9043300928),
            ("Qwen3-30B-A3B-UD-Q2_K_XL.gguf", 11814277696),
            ("Qwen3-30B-A3B-UD-Q4_K_XL.gguf", 17715663424),
            ("Qwen3-30B-A3B-UD-Q8_K_XL.gguf", 35989944896),
            ("README.md", 20099),
            ("config.json", 989),
            ("imatrix_unsloth.dat", 121910657),
            ("params", 178),
            ("template", 1482),
        ])
    }

    const QWEN3_METADATA: [&str; 5] = [
        ".gitattributes",
        "README.md",
        "config.json",
        "params",
        "template",
    ];

    #[test]
    fn quant_filter_on_the_real_unsloth_tree() {
        let t = unsloth_qwen3_tree();
        for (quant, file) in [
            ("Q4_K_M", "Qwen3-30B-A3B-Q4_K_M.gguf"),
            ("Q6_K", "Qwen3-30B-A3B-Q6_K.gguf"),
            ("Q8_0", "Qwen3-30B-A3B-Q8_0.gguf"),
            ("UD-Q4_K_XL", "Qwen3-30B-A3B-UD-Q4_K_XL.gguf"),
        ] {
            let mut want: Vec<String> = QWEN3_METADATA.iter().map(|s| s.to_string()).collect();
            want.push(file.into());
            want.sort();
            let mut got = selected(&t, quant);
            got.sort();
            assert_eq!(got, want, "{quant}");
        }
        assert_eq!(
            selected(&t, "BF16")
                .into_iter()
                .filter(|p| p.ends_with(".gguf"))
                .collect::<Vec<_>>(),
            [
                "BF16/Qwen3-30B-A3B-BF16-00001-of-00002.gguf",
                "BF16/Qwen3-30B-A3B-BF16-00002-of-00002.gguf"
            ]
        );
    }

    #[test]
    fn plain_quant_never_selects_unsloth_dynamic_files() {
        assert!(matches_quant("Model-Q4_K_M.gguf", "Q4_K_M"));
        assert!(!matches_quant("Model-UD-Q4_K_M.gguf", "Q4_K_M"));
        assert!(matches_quant("Model-UD-Q4_K_M.gguf", "UD-Q4_K_M"));
        assert!(matches_quant("Model-ud-q4_k_m.gguf", "UD-Q4_K_M"));
        assert!(!matches_quant("Qwen3-30B-A3B-UD-Q4_K_XL.gguf", "Q4_K_XL"));
        assert!(!matches_quant("Qwen3-30B-A3B-UD-IQ1_S.gguf", "IQ1_S"));
        // unsloth's large repos keep each quant in a folder named after it.
        let folder = "UD-Q4_K_XL/Qwen3-235B-A22B-UD-Q4_K_XL-00001-of-00003.gguf";
        assert!(!matches_quant(folder, "Q4_K_XL"));
        assert!(matches_quant(folder, "UD-Q4_K_XL"));
        assert!(matches_quant(
            "Q4_K_M/Qwen3-235B-A22B-Q4_K_M-00001-of-00003.gguf",
            "Q4_K_M"
        ));
        // Only a whole "UD" token counts as the prefix.
        assert!(matches_quant("Mud-Q4_K_M.gguf", "Q4_K_M"));
    }

    #[test]
    fn quant_matching_keeps_whole_token_rejections() {
        assert!(!matches_quant("Model-Q4_K_M.gguf", "Q4_K"));
        assert!(!matches_quant("Model-BF16.gguf", "F16"));
        assert!(matches_quant("Model-F16.gguf", "F16"));
        assert!(!matches_quant("Model-Q4_0_4_4.gguf", "Q4_0"));
        assert!(!matches_quant("Model-IQ4_0.gguf", "Q4_0"));
        assert!(matches_quant("model-q4_0.GGUF", "Q4_0"));
    }

    #[test]
    fn quant_filter_skips_projectors_imatrix_and_large_files() {
        let t = tree(&[
            ("Qwen2.5-Coder-14B-Instruct-Q4_K_M.gguf", 8988111072),
            ("Qwen2.5-Coder-14B-Instruct.imatrix", 8563610),
            ("mmproj-Qwen2.5-Q4_K_M.gguf", 600_000_000),
            ("README.md", 20000),
            ("tokenizer.json", 33_000_000),
            ("model.safetensors", 1000),
        ]);
        let mut got = selected(&t, "Q4_K_M");
        got.sort();
        assert_eq!(got, ["Qwen2.5-Coder-14B-Instruct-Q4_K_M.gguf", "README.md"]);
        assert_eq!(select_files(&t, None).len(), t.len());
    }

    #[test]
    fn no_match_message_points_at_the_ud_tag() {
        let t = unsloth_qwen3_tree();
        let msg = no_match_message(&t, "unsloth/Qwen3-30B-A3B-GGUF", "Q4_K_XL");
        assert!(msg.ends_with("try UD-Q4_K_XL"), "{msg}");
        let msg = no_match_message(&t, "unsloth/Qwen3-30B-A3B-GGUF", "Q3_K_L");
        assert_eq!(msg, "No .gguf files matching Q3_K_L in unsloth/Qwen3-30B-A3B-GGUF. Check the available quants on the Hugging Face model page.");
    }

    #[test]
    fn split_shard_parsing() {
        let s = |name| split_shard(name).map(|s| (s.base, s.index, s.total));
        assert_eq!(
            s("Model-Q4_K_M-00001-of-00003.gguf"),
            Some(("Model-Q4_K_M", 1, 3))
        );
        assert_eq!(
            s("Llama-3.3-70B-Instruct-Q8_0-00002-of-00002.GGUF"),
            Some(("Llama-3.3-70B-Instruct-Q8_0", 2, 2))
        );
        assert_eq!(s("Model-00002-OF-00004.gguf"), Some(("Model", 2, 4)));
        assert_eq!(s("model-1-of-3.gguf"), Some(("model", 1, 3)));
        assert_eq!(s("Model-00000-of-00003.gguf"), None);
        assert_eq!(s("Model-00004-of-00003.gguf"), None);
        assert_eq!(s("Model-0000a-of-00003.gguf"), None);
        assert_eq!(s("-00001-of-00002.gguf"), None);
        assert_eq!(s("Model-00001-of-.gguf"), None);
        assert_eq!(s("Model-00001-of-00002.bin"), None);
        assert_eq!(s("Model-Q4_K_M.gguf"), None);
        assert_eq!(s("Model-00001-of-99999999999.gguf"), None);
    }

    #[test]
    fn repo_id_validation() {
        for ok in [
            "unsloth/Qwen3-30B-A3B-GGUF",
            "bartowski/Qwen2.5-Coder-14B-Instruct-GGUF",
            "ggml-org/gpt-oss-120b-GGUF",
            "a/b",
            "A_1/x.y-z",
            "_a/b_",
        ] {
            assert!(validate_repo_id(ok).is_ok(), "{ok}");
        }
        let long = format!("owner/{}", "a".repeat(97));
        for bad in [
            "",
            "no-slash",
            "a/b/c",
            "../x",
            "a/..",
            "a/../b",
            "..\\x/y",
            "a\\b/c",
            "a/b\\..\\..\\c",
            ".a/b",
            "a/.b",
            "a/b.",
            "-a/b",
            "a/b-",
            "a--b/c",
            "a/b.git",
            "a b/c",
            "a/b?c",
            "a/b#c",
            "a/b:c",
            "café/x",
            "a/",
            "/b",
            "/",
            long.as_str(),
        ] {
            assert!(validate_repo_id(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn ion_repo_dirs_are_recognized_by_name() {
        assert!(is_ion_repo_dir("unsloth__Qwen3-30B-A3B-GGUF"));
        assert!(is_ion_repo_dir("bartowski__Llama-3.3-70B-Instruct-GGUF"));
        assert!(!is_ion_repo_dir("flux"));
        assert!(!is_ion_repo_dir("owner__"));
        assert!(!is_ion_repo_dir("__name"));
        assert!(!is_ion_repo_dir("..__x"));
    }

    #[test]
    fn local_paths_stay_inside_the_target() {
        let target = Path::new("models").join("o__r");
        assert_eq!(
            local_path_for(&target, "a/b.gguf"),
            Some(target.join("a/b.gguf"))
        );
        assert_eq!(local_path_for(&target, "../x"), None);
        assert_eq!(local_path_for(&target, "a/../../x"), None);
        assert_eq!(local_path_for(&target, "/etc/passwd"), None);
        assert_eq!(local_path_for(&target, ""), None);
        if cfg!(windows) {
            assert_eq!(local_path_for(&target, "a\\..\\..\\x"), None);
            assert_eq!(local_path_for(&target, "C:/x"), None);
        }
    }

    #[test]
    fn metadata_rules() {
        assert!(is_small_metadata("README.md", 20_000));
        assert!(is_small_metadata("params", 178));
        assert!(!is_small_metadata("x.gguf", 10));
        assert!(!is_small_metadata("x.gguf.part", 10));
        assert!(!is_small_metadata("notes.txt", METADATA_MAX_BYTES + 1));
        assert!(is_imatrix("model.imatrix"));
        assert!(is_imatrix("imatrix_unsloth.dat"));
        assert!(!is_imatrix("readme.md"));
    }

    #[test]
    fn a_folder_from_before_manifests_tidies_exact_names_only() {
        let repo = Path::new("models").join("o__r");
        let removes = |rel: &str| Leftovers::PreManifest.removes(&repo, &repo.join(rel), 100);
        for name in PRE_MANIFEST_METADATA {
            assert!(removes(name), "{name}");
        }
        for name in [
            "README-notes.txt",
            "README.md.bak",
            "readme.md",
            "README",
            "LICENSE.mine",
            "LICENSE.txt",
            "LICENSES",
            "Qwen2.5-Coder-14B-Instruct.imatrix",
            "imatrix_unsloth.dat",
            "configs.json",
            "README.md.part",
            "Q4_K_M/README.md",
            "my-notes.txt",
            "tokenizer.json",
        ] {
            assert!(!removes(name), "{name}");
        }
        let big = repo.join("README.md");
        assert!(!Leftovers::PreManifest.removes(&repo, &big, METADATA_MAX_BYTES + 1));
        // Outside the folder nothing is a leftover of it.
        assert!(!Leftovers::PreManifest.removes(&repo, Path::new("README.md"), 1));
    }

    #[test]
    fn manifest_round_trips_and_says_when_it_is_missing_or_bad() {
        let dir = TempDir::new("manifest");
        assert_eq!(Manifest::load(dir.path()).unwrap(), None);
        let mut m = Manifest::default();
        m.record(dir.path(), "README.md".into(), "a1").unwrap();
        m.record(dir.path(), part_key("Q4_K_M/x.gguf"), "b2")
            .unwrap();
        let loaded = Manifest::load(dir.path()).unwrap().unwrap();
        assert_eq!(loaded, m);
        assert_eq!(loaded.files["Q4_K_M/x.gguf.part"], "b2");
        assert!(!dir.path().join(MANIFEST_TMP).exists());
        fs::write(dir.path().join(MANIFEST), "{not json").unwrap();
        assert!(Manifest::load(dir.path()).is_err());
    }

    #[test]
    fn commit_ids_are_40_lowercase_hex_digits() {
        assert!(is_commit_id("d5b1d57bd0b504ac62ae6c725904e96ef228dc74"));
        assert!(!is_commit_id("main"));
        assert!(!is_commit_id("D5B1D57BD0B504AC62AE6C725904E96EF228DC74"));
        assert!(!is_commit_id("d5b1d57bd0b504ac62ae6c725904e96ef228dc7"));
        assert!(!is_commit_id("../../../../d5b1d57bd0b504ac62ae6c72590"));
    }

    #[test]
    fn content_range_parsing() {
        assert_eq!(content_range_start("bytes 1000-1999/2000"), Some(1000));
        assert_eq!(content_range_start("bytes 0-0/1"), Some(0));
        assert_eq!(content_range_start("bytes */2000"), None);
        assert_eq!(content_range_start("items 1-2/3"), None);
    }

    /// An HTTP server for one file that answers every request with
    /// `respond(its Range header)`.
    async fn serve(respond: impl Fn(Option<&str>) -> String + Send + Sync + 'static) -> String {
        serve_requests(move |head| Some(respond(header_value(head, "range")))).await
    }

    /// An HTTP server whose answer to each request is `respond(its head)`,
    /// sent on its own connection; None holds the connection unanswered.
    async fn serve_requests(
        respond: impl Fn(&str) -> Option<String> + Send + Sync + 'static,
    ) -> String {
        use tokio::io::AsyncReadExt;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/file", listener.local_addr().unwrap());
        let respond = Arc::new(respond);
        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let respond = Arc::clone(&respond);
                tokio::spawn(async move {
                    let mut head = Vec::new();
                    let mut buf = [0u8; 1024];
                    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                        match sock.read(&mut buf).await {
                            Ok(0) | Err(_) => break,
                            Ok(n) => head.extend_from_slice(&buf[..n]),
                        }
                    }
                    match respond(&String::from_utf8_lossy(&head)) {
                        Some(answer) => {
                            let _ = sock.write_all(answer.as_bytes()).await;
                            let _ = sock.shutdown().await;
                        }
                        None => tokio::time::sleep(Duration::from_secs(30)).await,
                    }
                });
            }
        });
        url
    }

    /// The value of header `name` in a request head.
    fn header_value<'a>(head: &'a str, name: &str) -> Option<&'a str> {
        head.lines().find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.eq_ignore_ascii_case(name).then(|| value.trim())
        })
    }

    /// The path in a request head's first line.
    fn request_path(head: &str) -> &str {
        head.split(' ').nth(1).unwrap_or_default()
    }

    fn reply(status: &str, headers: &str, body: &str) -> String {
        format!(
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n{headers}\r\n{body}",
            body.len()
        )
    }

    async fn capture_request(status: &'static str) -> (String, tokio::task::JoinHandle<String>) {
        use tokio::io::AsyncReadExt;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/fixture", listener.local_addr().unwrap());
        let task = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut bytes = Vec::new();
            while !bytes.ends_with(b"\r\n\r\n") {
                assert!(bytes.len() < 8192);
                bytes.push(socket.read_u8().await.unwrap());
            }
            socket
                .write_all(reply(status, "", "{}").as_bytes())
                .await
                .unwrap();
            socket.shutdown().await.unwrap();
            String::from_utf8(bytes).unwrap()
        });
        (url, task)
    }

    #[tokio::test]
    async fn hf_requests_allow_anonymous_and_use_only_the_provided_token() {
        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(2))
            .build()
            .unwrap();
        for token in [None, Some("hf_SavedFixture")] {
            for api in [true, false] {
                let (url, captured) = capture_request("200 OK").await;
                if api {
                    hf_api_get(&client, token, &url, "fixture/repo", "fixture lookup")
                        .await
                        .unwrap();
                } else {
                    request_from(&client, &url, token, 0).await.unwrap();
                }
                let request = captured.await.unwrap();
                let header = request.lines().find_map(|line| {
                    let (key, value) = line.split_once(':')?;
                    key.eq_ignore_ascii_case("authorization")
                        .then_some(value.trim())
                });
                assert_eq!(header, token.map(|_| "Bearer hf_SavedFixture"));
            }
        }
        let request = with_hf_auth(
            client.get("http://127.0.0.1/fixture"),
            Some("hf_SavedFixture"),
        )
        .build()
        .unwrap();
        assert!(request.headers()[reqwest::header::AUTHORIZATION].is_sensitive());
    }

    #[tokio::test]
    async fn fr10_hf_refusals_share_structured_errors_for_metadata_and_files() {
        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(2))
            .build()
            .unwrap();
        let invalid_credentials =
            "X-Error-Message: Invalid credentials in Authorization header\r\n";
        // The Hub's answer to a missing repo and to a refused token, 2026-12-12.
        let invalid_username = "X-Error-Message: Invalid username or password.\r\n";
        let unknown_code_401 =
            "X-Error-Code: HEADER_SECRET_FIXTURE\r\nX-Error-Message: Invalid username or password.\r\n";
        // How `/api/whoami-v2` answers: a status, "close" (no answer) or
        // "hang" (never answers); and whether ion should have asked it.
        let cases = [
            ("401 Unauthorized", 401, Some("GatedRepo"), invalid_credentials, None, "401 Unauthorized", false, "dependency.missing", false, "sign in"),
            ("401 Unauthorized", 401, Some("GatedRepo"), invalid_credentials, Some("hf_SavedFixture"), "401 Unauthorized", false, "dependency.missing", false, "request access"),
            ("401 Unauthorized", 401, Some("GatedRepo"), invalid_username, Some("hf_SavedFixture"), "401 Unauthorized", false, "dependency.missing", false, "request access"),
            ("401 Unauthorized", 401, Some("RepoNotFound"), invalid_credentials, Some("hf_SavedFixture"), "401 Unauthorized", false, "not_found", false, "private or gated"),
            ("401 Unauthorized", 401, None, "", Some("hf_SavedFixture"), "200 OK", true, "not_found", false, "private or gated"),
            ("401 Unauthorized", 401, None, invalid_credentials, Some("hf_SavedFixture"), "401 Unauthorized", false, "dependency.missing", false, "token was refused"),
            ("401 Unauthorized", 401, None, "X-Error-Code: HEADER_SECRET_FIXTURE\r\nX-Error-Message: Invalid credentials in Authorization header\r\n", Some("hf_SavedFixture"), "401 Unauthorized", false, "dependency.missing", false, "token was refused"),
            ("401 Unauthorized", 401, None, invalid_username, None, "401 Unauthorized", false, "not_found", false, "private or gated"),
            ("401 Unauthorized", 401, None, invalid_username, Some("hf_SavedFixture"), "401 Unauthorized", true, "dependency.missing", false, "token was refused"),
            ("401 Unauthorized", 401, None, invalid_username, Some("hf_SavedFixture"), "200 OK", true, "not_found", false, "private or gated"),
            ("401 Unauthorized", 401, None, invalid_username, Some("hf_SavedFixture"), "503 Service Unavailable", true, "not_found", false, "private or gated"),
            ("401 Unauthorized", 401, None, invalid_username, Some("hf_SavedFixture"), "close", true, "not_found", false, "private or gated"),
            ("401 Unauthorized", 401, None, invalid_username, Some("hf_SavedFixture"), "hang", true, "not_found", false, "private or gated"),
            ("401 Unauthorized", 401, None, unknown_code_401, Some("hf_SavedFixture"), "401 Unauthorized", true, "dependency.missing", false, "token was refused"),
            ("401 Unauthorized", 401, None, unknown_code_401, Some("hf_SavedFixture"), "200 OK", true, "upstream.unavailable", false, "settings"),
            ("403 Forbidden", 403, None, "X-Error-Code: HEADER_SECRET_FIXTURE\r\n", Some("hf_SavedFixture"), "401 Unauthorized", false, "upstream.unavailable", false, "settings"),
            ("404 Not Found", 404, Some("EntryNotFound"), "", None, "401 Unauthorized", false, "not_found", false, "check the model page"),
            ("503 Service Unavailable", 503, None, "X-Error-Message: HEADER_SECRET_FIXTURE\r\n", Some("hf_SavedFixture"), "401 Unauthorized", false, "upstream.unavailable", true, "retry"),
        ];
        for (
            status,
            status_number,
            hf_code,
            extra_headers,
            token,
            whoami,
            asks_whoami,
            code,
            retryable,
            guidance,
        ) in cases
        {
            let mut headers = extra_headers.to_string();
            if let Some(code) = hf_code {
                headers.push_str(&format!("X-Error-Code: {code}\r\n"));
            }
            // The Authorization header of each whoami request.
            let asked = Arc::new(Mutex::new(Vec::new()));
            let url = serve_requests({
                let asked = Arc::clone(&asked);
                move |head| {
                    if !request_path(head).starts_with("/api/whoami-v2") {
                        return Some(reply(status, &headers, "BODY_SECRET_FIXTURE"));
                    }
                    assert_eq!(request_path(head), "/api/whoami-v2");
                    asked
                        .lock()
                        .unwrap()
                        .push(header_value(head, "authorization").map(String::from));
                    match whoami {
                        "close" => Some(String::new()),
                        "hang" => None,
                        status => Some(reply(status, "", "WHOAMI_SECRET_FIXTURE")),
                    }
                }
            })
            .await;
            // Metadata URLs carry a query; whoami must not.
            let api_url = format!("{url}?recursive=true");
            let mut errors = Vec::new();
            for call in 0..3 {
                let started = Instant::now();
                let error = match call {
                    0 => hf_api_get(&client, token, &api_url, "fixture/repo", "fixture lookup")
                        .await
                        .unwrap_err(),
                    have => open_from(&client, &url, token, have - 1, "model.gguf")
                        .await
                        .map(|_| ())
                        .unwrap_err(),
                };
                // A whoami that never answers costs its timeout, no more.
                assert!(
                    started.elapsed() < HF_WHOAMI_TIMEOUT + Duration::from_secs(1),
                    "{status} {whoami}"
                );
                errors.push(error);
            }
            let asked = asked.lock().unwrap().clone();
            let expected = if asks_whoami {
                vec![Some("Bearer hf_SavedFixture".to_string()); 3]
            } else {
                Vec::new()
            };
            assert_eq!(asked, expected, "{status} {extra_headers} {whoami}");
            for error in errors {
                let payload = serde_json::to_value(&error).unwrap();
                assert_eq!(payload["error"]["code"], code, "{payload}");
                assert_eq!(payload["error"]["retryable"], retryable, "{payload}");
                assert_eq!(
                    payload["error"]["details"]["upstream_status"], status_number,
                    "{payload}"
                );
                assert_eq!(
                    payload["error"]["details"].get("hf_error_code"),
                    hf_code.map(serde_json::Value::from).as_ref(),
                    "{payload}"
                );
                let message = payload["error"]["message"].as_str().unwrap();
                assert_eq!(message, error.detail());
                assert!(message.to_ascii_lowercase().contains(guidance), "{payload}");
                let serialized = payload.to_string();
                for secret in [
                    "BODY_SECRET_FIXTURE",
                    "HEADER_SECRET_FIXTURE",
                    "WHOAMI_SECRET_FIXTURE",
                    "hf_SavedFixture",
                    "Invalid credentials in Authorization header",
                    "Invalid username or password",
                ] {
                    assert!(!serialized.contains(secret), "{payload}");
                }
            }
        }
    }

    #[tokio::test]
    async fn fr10_a_cancel_during_the_whoami_check_ends_the_file_request() {
        // Otherwise the check could end before the cancel is seen.
        assert!(HF_WHOAMI_TIMEOUT >= CANCEL_POLL * 2);
        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(5))
            .build()
            .unwrap();
        let cancel = Arc::new(AtomicBool::new(false));
        let whoami_requests = Arc::new(Mutex::new(0));
        let url = serve_requests({
            let cancel = Arc::clone(&cancel);
            let whoami_requests = Arc::clone(&whoami_requests);
            move |head| {
                if request_path(head) != "/api/whoami-v2" {
                    return Some(reply(
                        "401 Unauthorized",
                        "X-Error-Message: Invalid username or password.\r\n",
                        "",
                    ));
                }
                *whoami_requests.lock().unwrap() += 1;
                // The check is in flight: cancel the download, never answer.
                cancel.store(true, Ordering::Release);
                None
            }
        })
        .await;
        // A fresh file and a resumed one, as `stream_into` asks for them.
        for have in [0, 3] {
            cancel.store(false, Ordering::Release);
            let started = Instant::now();
            let result = cancellable_network(
                &cancel,
                open_from(&client, &url, Some("hf_SavedFixture"), have, "model.gguf"),
            )
            .await
            .map(|_| ());
            assert!(matches!(result, Err(IonError::Cancelled)), "{result:?}");
            assert!(started.elapsed() < HF_WHOAMI_TIMEOUT, "{have}");
        }
        assert_eq!(*whoami_requests.lock().unwrap(), 2);
    }

    #[tokio::test]
    async fn hf_access_failures_point_to_settings_and_repository_access() {
        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(2))
            .build()
            .unwrap();
        for status in ["401 Unauthorized", "403 Forbidden"] {
            for token in [None, Some("hf_SavedFixture")] {
                let (url, captured) = capture_request(status).await;
                let message = hf_api_get(&client, token, &url, "fixture/repo", "fixture lookup")
                    .await
                    .unwrap_err()
                    .to_string();
                captured.await.unwrap();
                assert!(message.contains("Settings"));
                assert!(!message.contains("hf auth login"));
                assert!(!message.contains("hf_SavedFixture"));
                let (url, captured) = capture_request(status).await;
                let message = open_from(&client, &url, token, 0, "model.gguf")
                    .await
                    .unwrap_err()
                    .to_string();
                captured.await.unwrap();
                assert!(message.contains("Settings"));
            }
        }
    }

    /// Where `open_from` says the body starts, and the body.
    async fn open(url: &str, have: u64) -> IonResult<(u64, String)> {
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let (resp, from) = open_from(&client, url, Some("token"), have, "x.gguf").await?;
        Ok((from, resp.text().await.unwrap()))
    }

    #[test]
    fn server_command_lines_name_their_model() {
        let words = |s: &str| s.split(' ').map(String::from).collect::<Vec<_>>();
        assert_eq!(
            model_arg(&words("llama-server --model /m/a.gguf --port 8080")),
            Some("/m/a.gguf")
        );
        assert_eq!(
            model_arg(&words("llama-server -m /m/a.gguf")),
            Some("/m/a.gguf")
        );
        assert_eq!(
            model_arg(&words("mlx_lm.server --model=/m/dir")),
            Some("/m/dir")
        );
        assert_eq!(
            model_arg(&words("python -m mlx_lm.server --model /m/dir")),
            Some("/m/dir")
        );
        assert_eq!(
            model_arg(&words("python -m mlx_lm.server --model=/m/dir")),
            Some("/m/dir")
        );
        assert_eq!(model_arg(&words("python -m mlx_lm.server")), None);
        assert_eq!(
            model_arg(&words("python -m mlx_lm server --model /m/dir")),
            Some("/m/dir")
        );
        assert_eq!(
            model_arg(&words("python -m mlx_lm server --model=/m/dir")),
            Some("/m/dir")
        );
        assert_eq!(model_arg(&words("python -m mlx_lm server")), None);
        assert_eq!(model_arg(&words("llama-server --port 8080")), None);
        assert_eq!(model_arg(&words("llama-server --model")), None);
    }

    #[test]
    fn shards_of_one_split_set_are_one_model() {
        let root = TempDir::new("same-model");
        let dir = root.path();
        let one = dir.join("M-00001-of-00002.gguf");
        let two = dir.join("M-00002-of-00002.gguf");
        assert!(same_model(&one, &one));
        assert!(same_model(&one, &two));
        assert!(!same_model(&one, &dir.join("N-00001-of-00002.gguf")));
        assert!(!same_model(&one, &dir.join("other/M-00002-of-00002.gguf")));
        assert!(!same_model(&dir.join("a.gguf"), &dir.join("b.gguf")));
    }

    #[test]
    fn autostart_model_reference_follows_bound_id_and_current_preset() {
        use crate::commands::presets::PresetStore;
        let root = TempDir::new("bound-model-reference");
        let original = root.path().join("M-00001-of-00002.gguf");
        let shard = root.path().join("M-00002-of-00002.gguf");
        let replacement = root.path().join("replacement.gguf");
        let mut store: PresetStore = serde_json::from_value(serde_json::json!({
            "default_id": "different-default", "presets": [{
                "id": "bound", "name": "Bound", "model_path": original,
                "host": "127.0.0.1", "port": 8080, "created_at": 0
            }]
        }))
        .unwrap();
        assert!(autostart_references_model(Some("bound"), &store, &shard));
        assert!(!autostart_references_model(
            Some("different-default"),
            &store,
            &shard
        ));
        assert!(!autostart_references_model(None, &store, &shard));
        store.presets[0].model_path = replacement.to_string_lossy().into_owned();
        assert!(!autostart_references_model(Some("bound"), &store, &shard));
        assert!(autostart_references_model(
            Some("bound"),
            &store,
            &replacement
        ));
    }

    #[test]
    fn serving_uses_keep_the_words_home_reads_as_blockers() {
        // Home's model list (ModelList.tsx `SERVING_USE`) reads these words to show a delete as
        // blocked, Cancel only, rather than a use to acknowledge: keep them as they are.
        let root = TempDir::new("serving-words");
        let path = root.path().join("a.gguf").to_string_lossy().into_owned();
        let ion = ServerState {
            id: 1,
            phase: ServerPhase::Ready,
            config: Some(
                serde_json::from_value(serde_json::json!({
                    "model_path": path, "host": "127.0.0.1", "port": 8080
                }))
                .unwrap(),
            ),
            pid: Some(1234),
            stop_error: None,
            launch: None,
            stop_reason: None,
        };
        let external = [ModelProcess {
            name: "llama-server.exe".into(),
            pid: 4120,
            model: path.clone(),
        }];
        assert_eq!(
            serving_model_uses(Path::new(&path), &ion, &external),
            [
                "ion's server is running it",
                "llama-server.exe (pid 4120) is serving it"
            ]
        );
    }

    #[test]
    fn serving_models_are_refused_in_every_managed_phase_and_for_external_servers() {
        let root = TempDir::new("serving-model");
        let one = root.path().join("M-00001-of-00002.gguf");
        let two = root.path().join("M-00002-of-00002.gguf");
        let path = one.to_string_lossy().into_owned();
        let config = serde_json::from_value(serde_json::json!({
            "model_path": path, "host": "127.0.0.1", "port": 8080
        }))
        .unwrap();
        let mut ion = ServerState {
            id: 1,
            phase: ServerPhase::Starting,
            config: Some(config),
            pid: Some(1234),
            stop_error: None,
            launch: None,
            stop_reason: None,
        };
        for phase in [
            ServerPhase::Starting,
            ServerPhase::Ready,
            ServerPhase::Stopping,
        ] {
            ion.phase = phase;
            assert!(refuse_serving_model(&two.to_string_lossy(), &ion, &[]).is_err());
        }
        ion.phase = ServerPhase::Stopped;
        assert!(refuse_serving_model(&path, &ion, &[]).is_ok());
        let external = [ModelProcess {
            name: "llama-server.exe".into(),
            pid: 5678,
            model: path.clone(),
        }];
        assert!(refuse_serving_model(&path, &ion, &external).is_err());
        assert!(refuse_serving_model(
            &root.path().join("other.gguf").to_string_lossy(),
            &ion,
            &external
        )
        .is_ok());
        assert!(is_server_process("llama-server.exe", &[]));
        assert!(is_server_process(
            "python",
            &["-m".into(), "mlx_lm.server".into()]
        ));
        assert!(is_server_process(
            "python3.12",
            &[
                "/venv/bin/python".into(),
                "-m".into(),
                "mlx_lm".into(),
                "server".into(),
                "--model".into(),
                path.clone(),
            ]
        ));
        assert!(!is_server_process(
            "python",
            &["-m".into(), "mlx_lm".into(), "generate".into()]
        ));
        assert!(!is_server_process(
            "trainer",
            &["--model".into(), path.clone()]
        ));
        let mut bootstrap = vec!["/venv/bin/python".to_string()];
        bootstrap.extend(
            crate::process::macos::python_bootstrap_args()
                .into_iter()
                .map(|word| word.to_string_lossy().into_owned()),
        );
        bootstrap.extend(["--model".into(), path.clone()]);
        assert!(is_server_process("python", &bootstrap));
        let external = [ModelProcess {
            name: "python".into(),
            pid: 6789,
            model: model_arg(&bootstrap).unwrap().into(),
        }];
        assert!(refuse_serving_model(&path, &ion, &external).is_err());
        bootstrap[3] = "print('mlx_lm.server')".into();
        assert!(!is_server_process("python", &bootstrap));
        // An engine the v0.1.0 bootstrap started still blocks deleting its model.
        bootstrap[3] = crate::process::MLX_BOOTSTRAP_V0_1_0.into();
        assert!(is_server_process("python", &bootstrap));
        assert_eq!(model_arg(&bootstrap), Some(path.as_str()));
    }

    #[tokio::test]
    async fn a_cancel_ends_even_a_stalled_stream_or_metadata_request() {
        let cancel = Arc::new(AtomicBool::new(false));
        let mut items = futures_util::stream::iter([1, 2]);
        assert_eq!(next_chunk(&mut items, &cancel).await, Some(1));
        let later = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(20)).await;
            later.store(true, Ordering::Release);
        });
        let mut stalled = futures_util::stream::pending::<u8>();
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(2), next_chunk(&mut stalled, &cancel))
                .await
                .unwrap(),
            None
        );
        assert_eq!(next_chunk(&mut items, &cancel).await, None);
        assert!(matches!(check_cancel(&cancel), Err(IonError::Cancelled)));

        let cancel = Arc::new(AtomicBool::new(false));
        let later = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(20)).await;
            later.store(true, Ordering::Release);
        });
        let result = tokio::time::timeout(
            Duration::from_secs(2),
            cancellable_network(&cancel, std::future::pending::<IonResult<()>>()),
        )
        .await
        .unwrap();
        assert!(matches!(result, Err(IonError::Cancelled)));
    }

    #[tokio::test]
    async fn cancelled_stream_keeps_a_manifested_partial_ready_to_resume() {
        let root = TempDir::new("cancel-partial");
        let file = PlannedFile {
            repo_path: "model.gguf",
            local: root.path().join("model.gguf"),
            size: Some(6),
            oid: Some("same-content"),
        };
        let part = with_suffix(&file.local, ".part");
        let mut manifest = Manifest::default();
        manifest
            .record(root.path(), part_key(file.repo_path), "same-content")
            .unwrap();
        let cancel = AtomicBool::new(false);
        let mut out = tokio::fs::File::create(&part).await.unwrap();
        let mut chunks =
            futures_util::stream::iter([Ok::<_, io::Error>(b"abc".to_vec()), Ok(b"def".to_vec())]);
        let result = write_download_stream(&mut chunks, &mut out, &part, &cancel, None, |_| {
            cancel.store(true, Ordering::Release)
        })
        .await;
        drop(out);
        assert!(matches!(result, Err(IonError::Cancelled)));
        assert_eq!(fs::read(&part).unwrap(), b"abc");
        assert!(!file.local.exists());
        assert_eq!(file_step(&file, &manifest), FileStep::Resume(3));

        let next_cancel = AtomicBool::new(false);
        let mut out = tokio::fs::OpenOptions::new()
            .append(true)
            .open(&part)
            .await
            .unwrap();
        let mut chunks = futures_util::stream::iter([Ok::<_, io::Error>(b"def".to_vec())]);
        write_download_stream(&mut chunks, &mut out, &part, &next_cancel, None, |_| {})
            .await
            .unwrap();
        drop(out);
        assert_eq!(fs::read(&part).unwrap(), b"abcdef");
        assert_eq!(file_step(&file, &manifest), FileStep::Rename);
    }

    #[tokio::test]
    async fn a_network_error_flushes_the_partial_before_releasing_the_writer() {
        let root = TempDir::new("error-partial");
        let part = root.path().join("model.gguf.part");
        let cancel = AtomicBool::new(false);
        let mut out = tokio::fs::File::create(&part).await.unwrap();
        let mut chunks = futures_util::stream::iter([
            Ok(b"retained".to_vec()),
            Err(io::Error::new(
                io::ErrorKind::ConnectionReset,
                "fixture disconnect",
            )),
        ]);
        let error = write_download_stream(&mut chunks, &mut out, &part, &cancel, None, |_| {})
            .await
            .unwrap_err();
        assert_eq!(
            serde_json::to_value(error).unwrap()["error"]["code"],
            "upstream.unavailable"
        );
        drop(out);
        assert_eq!(fs::read(&part).unwrap(), b"retained");
    }

    #[tokio::test]
    async fn resume_trusts_only_a_206_that_starts_where_the_part_ends() {
        // The rest of the file, as asked for.
        let url = serve(|range| match range {
            Some("bytes=3-") => reply(
                "206 Partial Content",
                "Content-Range: bytes 3-7/8\r\n",
                "defgh",
            ),
            _ => reply("200 OK", "", "abcdefgh"),
        })
        .await;
        assert_eq!(open(&url, 3).await.unwrap(), (3, "defgh".into()));
        assert_eq!(open(&url, 0).await.unwrap(), (0, "abcdefgh".into()));

        // A 206 for another range is not appended: the whole file is fetched.
        let url = serve(|range| match range {
            Some(_) => reply(
                "206 Partial Content",
                "Content-Range: bytes 0-4/8\r\n",
                "abcde",
            ),
            None => reply("200 OK", "", "abcdefgh"),
        })
        .await;
        assert_eq!(open(&url, 3).await.unwrap(), (0, "abcdefgh".into()));

        // Nor is a 416 the end of it.
        let url = serve(|range| match range {
            Some(_) => reply(
                "416 Range Not Satisfiable",
                "Content-Range: bytes */8\r\n",
                "",
            ),
            None => reply("200 OK", "", "abcdefgh"),
        })
        .await;
        assert_eq!(open(&url, 3).await.unwrap(), (0, "abcdefgh".into()));

        // A server that ignores the range sends the whole file at once.
        let url = serve(|_| reply("200 OK", "", "abcdefgh")).await;
        assert_eq!(open(&url, 3).await.unwrap(), (0, "abcdefgh".into()));

        // Part of a file nobody asked for, or a failure, is an error.
        let url = serve(|_| {
            reply(
                "206 Partial Content",
                "Content-Range: bytes 3-7/8\r\n",
                "defgh",
            )
        })
        .await;
        assert!(open(&url, 0).await.is_err());
        let url = serve(|_| reply("404 Not Found", "", "")).await;
        let error = serde_json::to_value(open(&url, 3).await.unwrap_err()).unwrap();
        assert_eq!(error["error"]["code"], "not_found");
        assert_eq!(error["error"]["details"]["upstream_status"], 404);
    }

    #[test]
    fn steps_resume_only_a_part_recorded_with_the_repos_content() {
        let dir = TempDir::new("steps");
        let at = |name: &str| dir.path().join(name);
        let plan = |name: &'static str, size: Option<u64>| PlannedFile {
            repo_path: name,
            local: at(name),
            size,
            oid: Some("new"),
        };
        let mut m = Manifest::default();
        let mut record = |key: &str, oid: &str| m.files.insert(key.into(), oid.into());
        // In place: from before manifests (no record) or recorded as the same.
        write_file(&at("legacy.gguf"), 10);
        write_file(&at("same.gguf"), 10);
        record("same.gguf", "new");
        // In place, but replaced upstream under the same name since.
        write_file(&at("replaced.gguf"), 10);
        record("replaced.gguf", "old");
        // Partial downloads of the content the repo has now ...
        write_file(&with_suffix(&at("resume.gguf"), ".part"), 3);
        record("resume.gguf.part", "new");
        write_file(&with_suffix(&at("whole.gguf"), ".part"), 10);
        record("whole.gguf.part", "new");
        write_file(&with_suffix(&at("stale.gguf"), ".part"), 50);
        record("stale.gguf.part", "new");
        // ... of an older upload, and of nothing known.
        write_file(&with_suffix(&at("spliced.gguf"), ".part"), 3);
        record("spliced.gguf.part", "old");
        write_file(&with_suffix(&at("unrecorded.gguf"), ".part"), 3);
        let files = [
            plan("legacy.gguf", Some(10)),
            plan("same.gguf", Some(10)),
            plan("replaced.gguf", Some(10)),
            plan("resume.gguf", Some(10)),
            plan("whole.gguf", Some(10)),
            plan("stale.gguf", Some(10)),
            plan("spliced.gguf", Some(10)),
            plan("unrecorded.gguf", Some(10)),
            plan("missing.gguf", Some(10)),
            plan("unknown", None),
        ];
        let steps: Vec<FileStep> = files.iter().map(|f| file_step(f, &m)).collect();
        use FileStep::{Done, Fetch, Rename, Resume};
        assert_eq!(
            steps,
            [
                Done,
                Done,
                Fetch,
                Resume(3),
                Rename,
                Fetch,
                Fetch,
                Fetch,
                Fetch,
                Fetch
            ]
        );
        // replaced, resume (7 left), stale, spliced, unrecorded, missing.
        assert_eq!(
            bytes_still_needed(&files[..9], &steps[..9]).unwrap(),
            10 + 7 + 10 + 10 + 10 + 10
        );
        let unknown = bytes_still_needed(&files, &steps).unwrap_err().to_string();
        assert!(
            unknown.contains("did not report the size of unknown"),
            "{unknown}"
        );

        // A tree entry without an oid: the size decides, and nothing resumes.
        let blind = |name: &'static str| PlannedFile {
            oid: None,
            ..plan(name, Some(10))
        };
        assert_eq!(file_step(&blind("replaced.gguf"), &m), Done);
        assert_eq!(file_step(&blind("resume.gguf"), &m), Fetch);
    }

    #[test]
    fn mlx_admission_budgets_rewrites_and_rejects_unknown_sizes() {
        let dir = TempDir::new("mlx-admission");
        let plan = |name: &'static str, size: Option<u64>| PlannedFile {
            repo_path: name,
            local: dir.path().join(name),
            size,
            oid: None,
        };
        write_file(&dir.path().join("complete.safetensors"), 10);
        write_file(&dir.path().join("partial.safetensors"), 3);
        write_file(&dir.path().join("empty.json"), 0);
        let files = [
            plan("complete.safetensors", Some(10)),
            plan("partial.safetensors", Some(10)),
            plan("missing.safetensors", Some(12)),
            plan("empty.json", Some(0)),
            plan("unknown.safetensors", None),
        ];
        let steps: Vec<_> = files.iter().map(direct_file_step).collect();
        assert_eq!(
            steps,
            [
                FileStep::Done,
                FileStep::Fetch,
                FileStep::Fetch,
                FileStep::Done,
                FileStep::Fetch
            ]
        );
        // Direct MLX downloads overwrite a partial file; all ten bytes count.
        assert_eq!(bytes_still_needed(&files[..4], &steps[..4]).unwrap(), 22);
        let unknown = bytes_still_needed(&files, &steps).unwrap_err().to_string();
        assert!(unknown.contains("unknown.safetensors"), "{unknown}");
        assert!(!dir.path().join("missing.safetensors").exists());
        assert!(!dir.path().join("unknown.safetensors").exists());
    }

    #[test]
    fn download_noop_requires_a_nonempty_plan_of_complete_files() {
        let dir = TempDir::new("download-noop");
        let file = PlannedFile {
            repo_path: "weights.safetensors",
            local: dir.path().join("weights.safetensors"),
            size: Some(10),
            oid: None,
        };
        write_file(&file.local, 10);
        let complete = [direct_file_step(&file)];
        assert!(all_files_present(&complete).unwrap());
        assert_eq!(
            bytes_still_needed(std::slice::from_ref(&file), &complete).unwrap(),
            0
        );

        // An incomplete MLX file must restart, even when it already exists.
        write_file(&file.local, 3);
        let incomplete = [direct_file_step(&file)];
        assert!(!all_files_present(&incomplete).unwrap());
        assert_eq!(
            bytes_still_needed(std::slice::from_ref(&file), &incomplete).unwrap(),
            10
        );
        assert!(!all_files_present(&[FileStep::Rename]).unwrap());
        assert!(!all_files_present(&[FileStep::Resume(3)]).unwrap());
        assert!(all_files_present(&[]).is_err());
    }

    #[tokio::test]
    async fn mlx_rejects_changed_response_size_before_truncating_existing_files() {
        let dir = TempDir::new("mlx-response-size");
        let file = PlannedFile {
            repo_path: "weights.safetensors",
            local: dir.path().join("weights.safetensors"),
            size: Some(6),
            oid: None,
        };
        fs::write(&file.local, b"previous").unwrap();
        for length in [Some(5), Some(7)] {
            assert!(create_direct_file(&file, length).await.is_err());
            assert_eq!(fs::read(&file.local).unwrap(), b"previous");
        }
        let unknown = PlannedFile { size: None, ..file };
        assert!(create_direct_file(&unknown, None).await.is_err());
        assert_eq!(fs::read(&unknown.local).unwrap(), b"previous");
    }

    #[tokio::test]
    async fn mlx_unknown_length_stream_cannot_exceed_its_admitted_payload() {
        let dir = TempDir::new("mlx-stream-budget");
        let file = PlannedFile {
            repo_path: "weights.safetensors",
            local: dir.path().join("weights.safetensors"),
            size: Some(5),
            oid: None,
        };
        let (mut out, budget) = create_direct_file(&file, None).await.unwrap();
        let mut chunks =
            futures_util::stream::iter([Ok::<_, io::Error>(b"abc".to_vec()), Ok(b"def".to_vec())]);
        let mut advanced = 0;
        let result = write_download_stream(
            &mut chunks,
            &mut out,
            &file.local,
            &AtomicBool::new(false),
            Some(budget),
            |bytes| advanced += bytes,
        )
        .await;
        assert!(result
            .unwrap_err()
            .to_string()
            .contains("exceeds its admitted"));
        assert_eq!(advanced, 3);
        assert_eq!(fs::read(&file.local).unwrap(), b"abc");

        let (mut out, budget) = create_direct_file(&file, Some(5)).await.unwrap();
        let mut chunks = futures_util::stream::iter([Ok::<_, io::Error>(b"abcde".to_vec())]);
        write_download_stream(
            &mut chunks,
            &mut out,
            &file.local,
            &AtomicBool::new(false),
            Some(budget),
            |_| {},
        )
        .await
        .unwrap();
        assert_eq!(fs::read(&file.local).unwrap(), b"abcde");
    }

    #[test]
    fn write_budget_distinguishes_zero_payload_from_unknown_and_overflow() {
        let file = |name: &'static str, size| PlannedFile {
            repo_path: name,
            local: PathBuf::from(name),
            size,
            oid: None,
        };
        let zero = [file("empty", Some(0))];
        assert_eq!(bytes_still_needed(&zero, &[FileStep::Fetch]).unwrap(), 0);
        let unknown = [file("unknown", None)];
        assert!(bytes_still_needed(&unknown, &[FileStep::Fetch]).is_err());
        assert!(bytes_still_needed(&unknown, &[FileStep::Resume(1)]).is_err());
        assert_eq!(bytes_still_needed(&unknown, &[FileStep::Done]).unwrap(), 0);
        assert_eq!(
            bytes_still_needed(&unknown, &[FileStep::Rename]).unwrap(),
            0
        );
        let overflow = [file("huge", Some(u64::MAX)), file("extra", Some(1))];
        assert!(bytes_still_needed(&overflow, &[FileStep::Fetch, FileStep::Fetch]).is_err());
        assert!(bytes_still_needed(&zero, &[FileStep::Resume(1)]).is_err());
        assert!(bytes_still_needed(&zero, &[]).is_err());
    }

    #[tokio::test]
    async fn zero_payload_still_requires_an_available_destination_and_metadata_headroom() {
        let dir = TempDir::new("zero-payload-admission");
        assert!(ensure_disk_space(&dir.path().join("missing"), 0)
            .await
            .is_err());
        let error = checked_disk_space(dir.path().to_owned(), 0, Duration::from_secs(1), |_| {
            Ok(DISK_HEADROOM - 1)
        })
        .await
        .unwrap_err()
        .to_string();
        assert!(error.contains("Not enough disk space"), "{error}");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn available_space_rejects_unknown_units_and_overflow() {
        assert_eq!(available_block_bytes(7, 4096).unwrap(), 28672);
        assert_eq!(available_block_bytes(0, 4096).unwrap(), 0);
        assert!(available_block_bytes(100, 0).is_none());
        assert!(available_block_bytes(u64::MAX, 4096).is_none());
    }

    #[tokio::test]
    async fn disk_admission_never_converts_probe_failure_or_timeout_into_room() {
        let dir = TempDir::new("disk-admission");
        let failed = checked_disk_space(dir.path().to_owned(), 1, Duration::from_secs(1), |_| {
            Err(IonError::internal("fixture unavailable filesystem".into()))
        })
        .await
        .unwrap_err()
        .to_string();
        assert!(failed.contains("unavailable filesystem"), "{failed}");
        let timed_out =
            checked_disk_space(dir.path().to_owned(), 1, Duration::from_millis(1), |_| {
                std::thread::sleep(Duration::from_millis(60));
                Ok(u64::MAX)
            })
            .await
            .unwrap_err()
            .to_string();
        assert!(timed_out.contains("timed out"), "{timed_out}");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn unix_destination_space_is_checked_before_creating_download_files() {
        use std::os::unix::fs::symlink;
        let dir = TempDir::new("unix-disk-admission");
        let models = dir.path().join("models");
        let alias = dir.path().join("mounted-models");
        fs::create_dir(&models).unwrap();
        symlink(&models, &alias).unwrap();
        assert!(unix_available_space(&alias).is_ok());
        let error = ensure_disk_space(&alias, u64::MAX)
            .await
            .unwrap_err()
            .to_string();
        assert!(error.contains("Not enough disk space"), "{error}");
        assert!(ensure_disk_space(&dir.path().join("missing"), 1)
            .await
            .is_err());
        let file = dir.path().join("not-a-directory");
        fs::write(&file, b"fixture").unwrap();
        assert!(unix_available_space(&file).is_err());
        assert_eq!(fs::read_dir(&models).unwrap().count(), 0);
    }

    #[test]
    fn room_check_shows_both_sizes() {
        let mount = Path::new("/data");
        assert!(check_room(10_000_000_000, 11_000_000_000, mount).is_ok());
        let err = check_room(61_100_000_000, 40_200_000_000, mount)
            .unwrap_err()
            .to_string();
        assert!(err.contains("needs 61.1 GB more"), "{err}");
        assert!(err.contains("only 40.2 GB free"), "{err}");
        // The headroom counts too.
        assert!(check_room(10_000_000_000, 10_500_000_000, mount).is_err());
        assert!(check_room(u64::MAX, u64::MAX, mount).is_err());
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn windows_verbatim_disk_check_refuses_oversize_before_creating_files() {
        let root = TempDir::new("verbatim-space");
        let canonical = fs::canonicalize(root.path()).unwrap();
        assert!(canonical.as_os_str().to_string_lossy().starts_with(r"\\?\"));
        assert!(windows_available_space(&canonical).unwrap() > 0);
        let error = ensure_disk_space(&canonical, u64::MAX)
            .await
            .unwrap_err()
            .to_string();
        assert!(error.contains("Not enough disk space"), "{error}");
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 0);
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn windows_disk_check_fails_closed_when_folder_is_unavailable() {
        let root = TempDir::new("missing-space");
        assert!(ensure_disk_space(&root.path().join("missing"), 1)
            .await
            .is_err());
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 0);
    }

    #[test]
    fn download_outcome_json() {
        for already_present in [false, true] {
            assert_eq!(
                serde_json::to_value(DownloadOutcome::Finished {
                    local_path: "/models/owner__repo".into(),
                    already_present,
                })
                .unwrap(),
                serde_json::json!({"status": "finished", "local_path": "/models/owner__repo", "already_present": already_present})
            );
        }
        assert_eq!(
            serde_json::to_value(DownloadOutcome::Cancelled).unwrap(),
            serde_json::json!({"status": "cancelled"})
        );
        let json = serde_json::to_value(DownloadOutcome::ConfirmAll {
            total_files: 3,
            total_bytes: 42,
        })
        .unwrap();
        assert_eq!(
            json,
            serde_json::json!({"status": "confirm_all", "total_files": 3, "total_bytes": 42})
        );
        let entry = ModelEntry {
            model: LocalModel {
                name: "m".into(),
                path: "/m.gguf".into(),
                size_bytes: 1,
            },
            incomplete: Some("missing shard 2 of 2".into()),
            downloading: true,
            context_length: None,
            kv_cache_bytes_per_token: None,
        };
        assert_eq!(
            serde_json::to_value(&entry).unwrap(),
            serde_json::json!({"name": "m", "path": "/m.gguf", "size_bytes": 1, "incomplete": "missing shard 2 of 2", "downloading": true, "context_length": null, "kv_cache_bytes_per_token": null})
        );
    }

    #[test]
    fn delete_refuses_paths_outside_the_models_dir() {
        let root = TempDir::new("contain");
        let models = root.path().join("models");
        write_file(&models.join("o__r/m.gguf"), 1);
        write_file(&root.path().join("outside/victim.gguf"), 1);

        let refused = |path: &Path| resolve_inside(&models, path).is_err();
        assert!(refused(&models));
        assert!(refused(&models.join(".")));
        assert!(refused(&models.join("..")));
        assert!(refused(&models.join("o__r/..")));
        assert!(refused(&models.join("../outside/victim.gguf")));
        assert!(refused(&root.path().join("outside/victim.gguf")));
        assert!(refused(Path::new("relative.gguf")));
        assert!(!refused(&models.join("o__r/m.gguf")));
        assert!(!refused(&models.join("o__r/../o__r/m.gguf")));

        // A path must also be exactly one that discovery listed.
        let listed = [ModelEntry::ready(LocalModel {
            name: "m".into(),
            path: models.join("o__r/m.gguf").to_string_lossy().into_owned(),
            size_bytes: 1,
        })];
        let sneaky = models.join("../outside/victim.gguf");
        assert!(delete_listed_model(&models, &sneaky.to_string_lossy(), &listed).is_err());
        assert!(root.path().join("outside/victim.gguf").exists());
    }

    /// A manifest listing `paths`.
    fn listing(paths: &[&str]) -> Manifest {
        Manifest {
            files: paths
                .iter()
                .map(|p| (p.to_string(), format!("oid-of-{p}")))
                .collect(),
        }
    }

    #[test]
    fn leftover_rules_for_tidying() {
        let dir = TempDir::new("leftovers");
        let repo = dir.path().join("o__r");
        write_file(&repo.join("README.md"), 100);
        write_file(&repo.join("Q4_K_M/params"), 10);
        // The files and folders tidying would remove, or None to keep it all.
        let collect = |rule: &Leftovers| {
            let (mut files, mut dirs) = (Vec::new(), Vec::new());
            collect_leftovers(&repo, &repo, CLEANUP_DEPTH, rule, &mut files, &mut dirs)
                .then_some((files.len(), dirs))
        };
        let quant_dir = vec![repo.join("Q4_K_M")];
        // Without a manifest only top-level names count: Q4_K_M/params stays.
        assert_eq!(collect(&Leftovers::PreManifest), None);
        assert_eq!(collect(&Leftovers::Nothing), None);
        // With a manifest, exactly the files it lists may go, weights never.
        let listed = Leftovers::Listed(listing(&["README.md", "Q4_K_M/params"]));
        assert_eq!(collect(&listed), Some((2, quant_dir.clone())));
        assert_eq!(collect(&Leftovers::Listed(listing(&["README.md"]))), None);
        write_file(&repo.join("x.gguf.part"), 1);
        let with_weight =
            Leftovers::Listed(listing(&["README.md", "Q4_K_M/params", "x.gguf.part"]));
        assert_eq!(collect(&with_weight), None);
        fs::remove_file(repo.join("x.gguf.part")).unwrap();
        // ion's own manifest files never keep the folder, and are left out.
        write_file(&repo.join(MANIFEST), 2);
        write_file(&repo.join(MANIFEST_TMP), 2);
        assert_eq!(collect(&listed), Some((2, quant_dir.clone())));
        fs::remove_file(repo.join("Q4_K_M/params")).unwrap();
        assert_eq!(collect(&Leftovers::PreManifest), Some((1, quant_dir)));
        // Too deep counts as "keep", even for a file the manifest lists.
        write_file(&repo.join("a/b/c/d/e/f.md"), 1);
        assert_eq!(
            collect(&Leftovers::Listed(listing(&[
                "README.md",
                "a/b/c/d/e/f.md"
            ]))),
            None
        );
    }

    /// GGUF deletes run discovery for real, so they need the llama.cpp engine.
    #[cfg(not(target_os = "macos"))]
    mod gguf_delete {
        use super::super::test_dirs::{write_file, TempDir};
        use super::super::*;
        use super::listing;

        /// Delete as Home's model list does: with the path string discovery
        /// listed (paths built here may use other separators on Windows).
        fn delete(models: &Path, path: &Path) -> IonResult<()> {
            let listed = ActiveEngine::discover_all(models)?;
            let as_listed = listed
                .iter()
                .find(|m| Path::new(&m.path) == path)
                .map_or_else(|| path.to_string_lossy().into_owned(), |m| m.path.clone());
            delete_listed_model(models, &as_listed, &listed)
        }

        #[test]
        fn deleting_a_gguf_keeps_other_files_in_a_foreign_folder() {
            let dir = TempDir::new("foreign");
            let models = dir.path().join("models");
            let flux = models.join("flux");
            write_file(&flux.join("flux1-dev-Q8_0.gguf"), 4);
            write_file(&flux.join("ae.safetensors"), 4);
            write_file(&flux.join("notes.txt"), 4);
            delete(&models, &flux.join("flux1-dev-Q8_0.gguf")).unwrap();
            assert!(!flux.join("flux1-dev-Q8_0.gguf").exists());
            assert!(flux.join("ae.safetensors").exists());
            assert!(flux.join("notes.txt").exists());
        }

        #[test]
        fn ion_folder_goes_once_only_metadata_is_left() {
            let dir = TempDir::new("tidy");
            let models = dir.path().join("models");
            let repo = models.join("unsloth__Qwen3-30B-A3B-GGUF");
            for name in PRE_MANIFEST_METADATA {
                write_file(&repo.join(name), 10);
            }
            write_file(&repo.join("Qwen3-30B-A3B-Q4_K_M.gguf"), 8);
            write_file(&repo.join("Qwen3-30B-A3B-Q8_0.gguf"), 8);
            // An imatrix file is no metadata name ion knows: it keeps the folder.
            write_file(&repo.join("Qwen3-30B-A3B.imatrix"), 10);
            delete(&models, &repo.join("Qwen3-30B-A3B-Q4_K_M.gguf")).unwrap();
            delete(&models, &repo.join("Qwen3-30B-A3B-Q8_0.gguf")).unwrap();
            assert!(repo.join("Qwen3-30B-A3B.imatrix").exists());
            assert!(repo.join("README.md").exists());

            fs::remove_file(repo.join("Qwen3-30B-A3B.imatrix")).unwrap();
            write_file(&repo.join("Qwen3-30B-A3B-Q4_K_M.gguf"), 8);
            delete(&models, &repo.join("Qwen3-30B-A3B-Q4_K_M.gguf")).unwrap();
            assert!(!repo.exists());
            assert!(models.exists());
        }

        /// Names that only start like Hugging Face metadata are the user's,
        /// with a manifest and without one.
        #[test]
        fn files_named_like_metadata_survive_the_tidy() {
            for manifest in [false, true] {
                let dir = TempDir::new("lookalike");
                let models = dir.path().join("models");
                let repo = models.join("unsloth__Qwen3-30B-A3B-GGUF");
                write_file(&repo.join("Qwen3-30B-A3B-Q4_K_M.gguf"), 8);
                write_file(&repo.join("README.md"), 10);
                write_file(&repo.join("LICENSE"), 10);
                write_file(&repo.join("README-notes.txt"), 10);
                write_file(&repo.join("LICENSE.mine"), 10);
                if manifest {
                    listing(&["Qwen3-30B-A3B-Q4_K_M.gguf", "README.md", "LICENSE"])
                        .save(&repo)
                        .unwrap();
                }
                delete(&models, &repo.join("Qwen3-30B-A3B-Q4_K_M.gguf")).unwrap();
                assert!(!repo.join("Qwen3-30B-A3B-Q4_K_M.gguf").exists());
                for f in ["README-notes.txt", "LICENSE.mine", "README.md", "LICENSE"] {
                    assert!(repo.join(f).exists(), "{f}, manifest: {manifest}");
                }
            }
        }

        #[test]
        fn ion_folder_stays_while_it_holds_other_data() {
            let dir = TempDir::new("keep");
            let models = dir.path().join("models");
            let repo = models.join("bartowski__Llama-3.3-70B-Instruct-GGUF");
            write_file(&repo.join("README.md"), 10);
            write_file(&repo.join("Llama-3.3-70B-Instruct-Q4_K_M.gguf"), 8);
            write_file(&repo.join("Llama-3.3-70B-Instruct-Q8_0.gguf"), 8);
            let big = repo.join("tokenizer.json");
            fs::File::create(&big)
                .unwrap()
                .set_len(METADATA_MAX_BYTES + 1)
                .unwrap();
            delete(&models, &repo.join("Llama-3.3-70B-Instruct-Q4_K_M.gguf")).unwrap();
            assert!(repo.join("Llama-3.3-70B-Instruct-Q8_0.gguf").exists());
            assert!(repo.join("README.md").exists());

            delete(&models, &repo.join("Llama-3.3-70B-Instruct-Q8_0.gguf")).unwrap();
            assert!(big.exists(), "a large leftover keeps the folder");
            assert!(repo.join("README.md").exists());
        }

        #[test]
        fn split_delete_removes_exactly_its_own_shards() {
            let dir = TempDir::new("split");
            let models = dir.path().join("models");
            let repo = models.join("unsloth__Qwen3-235B-A22B-GGUF");
            let quant = repo.join("Q4_K_M");
            for i in 1..=3 {
                write_file(
                    &quant.join(format!("Qwen3-235B-Q4_K_M-0000{i}-of-00003.gguf")),
                    4,
                );
            }
            // Same base with another shard count, and another set beside it.
            write_file(&quant.join("Qwen3-235B-Q4_K_M-00001-of-00002.gguf"), 4);
            write_file(&quant.join("Other-00001-of-00001.gguf"), 4);
            write_file(&repo.join("README.md"), 10);

            delete(
                &models,
                &quant.join("Qwen3-235B-Q4_K_M-00001-of-00003.gguf"),
            )
            .unwrap();
            let mut left: Vec<String> = fs::read_dir(&quant)
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            left.sort();
            assert_eq!(
                left,
                [
                    "Other-00001-of-00001.gguf",
                    "Qwen3-235B-Q4_K_M-00001-of-00002.gguf"
                ]
            );
            assert!(repo.join("README.md").exists());
        }

        #[test]
        fn nested_split_delete_tidies_the_quant_folder_and_repo() {
            let dir = TempDir::new("nested");
            let models = dir.path().join("models");
            let repo = models.join("unsloth__GLM-4.5-Air-GGUF");
            let quant = repo.join("Q4_K_M");
            write_file(&quant.join("GLM-4.5-Air-Q4_K_M-00001-of-00002.gguf"), 4);
            write_file(&quant.join("GLM-4.5-Air-Q4_K_M-00002-of-00002.gguf"), 4);
            write_file(&repo.join("README.md"), 10);
            write_file(&repo.join(".gitattributes"), 10);
            delete(
                &models,
                &quant.join("GLM-4.5-Air-Q4_K_M-00001-of-00002.gguf"),
            )
            .unwrap();
            assert!(!repo.exists());
        }

        #[test]
        fn emptied_quant_folder_goes_even_when_the_repo_stays() {
            let dir = TempDir::new("quantdir");
            let models = dir.path().join("models");
            let repo = models.join("unsloth__GLM-4.5-Air-GGUF");
            write_file(
                &repo.join("Q4_K_M/GLM-4.5-Air-Q4_K_M-00001-of-00001.gguf"),
                4,
            );
            write_file(&repo.join("Q8_0/GLM-4.5-Air-Q8_0-00001-of-00001.gguf"), 4);
            delete(
                &models,
                &repo.join("Q4_K_M/GLM-4.5-Air-Q4_K_M-00001-of-00001.gguf"),
            )
            .unwrap();
            assert!(!repo.join("Q4_K_M").exists());
            assert!(repo
                .join("Q8_0/GLM-4.5-Air-Q8_0-00001-of-00001.gguf")
                .exists());
        }

        #[test]
        fn incomplete_sets_are_listed_and_deletable() {
            let dir = TempDir::new("incomplete");
            let models = dir.path().join("models");
            let repo = models.join("o__r");
            write_file(&repo.join("M-00002-of-00003.gguf"), 4);
            let listed = ActiveEngine::discover_all(&models).unwrap();
            assert_eq!(listed.len(), 1);
            assert_eq!(
                listed[0].incomplete.as_deref(),
                Some("missing shards 1, 3 of 3")
            );
            delete(&models, &repo.join("M-00002-of-00003.gguf")).unwrap();
            assert!(!repo.exists());
        }

        #[test]
        fn a_shard_that_cannot_be_deleted_rolls_the_others_back() {
            let dir = TempDir::new("rollback");
            let models = dir.path().join("models");
            let repo = models.join("o__r");
            write_file(&repo.join("M-00001-of-00002.gguf"), 4);
            write_file(&repo.join("M-00002-of-00002.gguf"), 4);
            // A folder in the way of the second shard's staging name.
            write_file(&repo.join("M-00002-of-00002.gguf.ion-llm-delete/keep"), 1);
            let err = delete(&models, &repo.join("M-00001-of-00002.gguf"))
                .unwrap_err()
                .to_string();
            assert!(err.contains("M-00002-of-00002.gguf"), "{err}");
            assert!(err.contains("Nothing was deleted"), "{err}");
            assert!(repo.join("M-00001-of-00002.gguf").exists());
            assert!(repo.join("M-00002-of-00002.gguf").exists());
            assert!(!repo.join("M-00001-of-00002.gguf.ion-llm-delete").exists());
        }

        /// The verifier's case: an ion folder from before manifests, with the
        /// user's own files in it.
        #[test]
        fn an_ion_folder_with_the_users_files_keeps_them_all() {
            let dir = TempDir::new("userfiles");
            let models = dir.path().join("models");
            let repo = models.join("bartowski__Llama-3.3-70B-Instruct-GGUF");
            write_file(&repo.join("Llama-3.3-70B-Instruct-Q4_K_M.gguf"), 8);
            write_file(&repo.join("README.md"), 10);
            let user = [
                "my-notes.txt",
                "my-chat-template.jinja",
                "photos/cat.png",
                "adapter.onnx",
            ];
            for f in user {
                write_file(&repo.join(f), 100);
            }
            delete(&models, &repo.join("Llama-3.3-70B-Instruct-Q4_K_M.gguf")).unwrap();
            for f in user.iter().chain(&["README.md"]) {
                assert!(repo.join(f).exists(), "{f}");
            }

            // Its manifest does not list them either.
            write_file(&repo.join("Llama-3.3-70B-Instruct-Q8_0.gguf"), 8);
            listing(&["README.md", "Llama-3.3-70B-Instruct-Q8_0.gguf"])
                .save(&repo)
                .unwrap();
            delete(&models, &repo.join("Llama-3.3-70B-Instruct-Q8_0.gguf")).unwrap();
            for f in user.iter().chain(&["README.md", MANIFEST]) {
                assert!(repo.join(f).exists(), "{f}");
            }
        }

        #[test]
        fn a_manifest_lets_the_folder_go_with_exactly_its_files() {
            let dir = TempDir::new("listed");
            let models = dir.path().join("models");
            let repo = models.join("unsloth__Qwen3-30B-A3B-GGUF");
            let files = [
                "Q4_K_M/Qwen3-30B-A3B-Q4_K_M.gguf",
                "README.md",
                "chat_template.jinja",
                "params",
            ];
            for f in files {
                write_file(&repo.join(f), 8);
            }
            listing(&files).save(&repo).unwrap();
            delete(&models, &repo.join("Q4_K_M/Qwen3-30B-A3B-Q4_K_M.gguf")).unwrap();
            assert!(!repo.exists());
            assert!(models.exists());
        }

        #[test]
        fn an_unreadable_manifest_keeps_the_folder() {
            let dir = TempDir::new("badmanifest");
            let models = dir.path().join("models");
            let repo = models.join("o__r");
            write_file(&repo.join("m.gguf"), 4);
            write_file(&repo.join("README.md"), 4);
            fs::write(repo.join(MANIFEST), "{").unwrap();
            delete(&models, &repo.join("m.gguf")).unwrap();
            assert!(repo.join("README.md").exists());
        }

        /// The verifier's second case: an incomplete split set whose missing
        /// shard is a partial download.
        #[test]
        fn deleting_a_split_set_takes_its_partial_shards_along() {
            let dir = TempDir::new("partshards");
            let models = dir.path().join("models");
            let repo = models.join("o__r");
            write_file(&repo.join("M-00001-of-00002.gguf"), 4);
            write_file(&repo.join("M-00002-of-00002.gguf.part"), 2);
            write_file(&repo.join("README.md"), 4);
            let listed = ActiveEngine::discover_all(&models).unwrap();
            assert_eq!(listed.len(), 1);
            assert_eq!(
                listed[0].incomplete.as_deref(),
                Some("missing shard 2 of 2")
            );
            assert_eq!(listed[0].size_bytes, 6);
            delete(&models, &repo.join("M-00001-of-00002.gguf")).unwrap();
            assert!(!repo.exists());

            // Another set's partial download is not this set's.
            write_file(&repo.join("M-00001-of-00002.gguf"), 4);
            write_file(&repo.join("M-00002-of-00003.gguf.part"), 2);
            delete(&models, &repo.join("M-00001-of-00002.gguf")).unwrap();
            assert!(repo.join("M-00002-of-00003.gguf.part").exists());
        }

        #[test]
        fn a_set_of_partial_shards_only_is_listed_and_deletable() {
            let dir = TempDir::new("allparts");
            let models = dir.path().join("models");
            let repo = models.join("o__r");
            write_file(&repo.join("M-00001-of-00002.gguf.part"), 3);
            let listed = ActiveEngine::discover_all(&models).unwrap();
            assert_eq!(listed.len(), 1);
            assert_eq!(
                listed[0].incomplete.as_deref(),
                Some("missing shards 1-2 of 2")
            );
            assert!(listed[0].path.ends_with("M-00001-of-00002.gguf.part"));
            delete(&models, Path::new(&listed[0].path)).unwrap();
            assert!(!repo.exists());
        }

        #[test]
        fn a_cut_off_download_is_listed_and_deletable() {
            let dir = TempDir::new("cutoff");
            let models = dir.path().join("models");
            let repo = models.join("o__r");
            write_file(&repo.join("X-Q4_K_M.gguf.part"), 4);
            write_file(&repo.join("README.md"), 4);
            let listed = ActiveEngine::discover_all(&models).unwrap();
            assert_eq!(listed.len(), 1);
            let entry = &listed[0];
            assert_eq!(
                (
                    entry.name.as_str(),
                    entry.incomplete.as_deref(),
                    entry.downloading
                ),
                ("X-Q4_K_M", Some("download cut off"), false)
            );
            delete(&models, Path::new(&entry.path)).unwrap();
            assert!(!repo.exists());

            // Beside its finished file it is not a model of its own, and goes
            // with that file.
            write_file(&repo.join("Y.gguf"), 4);
            write_file(&repo.join("Y.gguf.part"), 2);
            let listed = ActiveEngine::discover_all(&models).unwrap();
            assert_eq!(listed.len(), 1);
            assert_eq!(listed[0].incomplete, None);
            delete(&models, &repo.join("Y.gguf")).unwrap();
            assert!(!repo.exists());
        }

        #[test]
        fn a_projectors_partial_download_is_listed_and_deleted_alone() {
            let dir = TempDir::new("projector");
            let models = dir.path().join("models");
            let repo = models.join("o__r");
            write_file(&repo.join("M-Q4_K_M.gguf"), 8);
            write_file(&repo.join("mmproj-M-f16.gguf"), 4);
            write_file(&repo.join("mmproj-M-f16.gguf.part"), 2);
            let f32_part = repo.join("mmproj-M-f32.gguf.part");
            write_file(&f32_part, 3);
            let writing = Writing::new(&f32_part);

            let mut incomplete: Vec<(String, u64, Option<String>, bool)> =
                ActiveEngine::discover_all(&models)
                    .unwrap()
                    .into_iter()
                    .filter(|m| m.incomplete.is_some())
                    .map(|m| {
                        (
                            m.model.name,
                            m.model.size_bytes,
                            m.incomplete,
                            m.downloading,
                        )
                    })
                    .collect();
            incomplete.sort();
            assert_eq!(
                incomplete,
                [
                    (
                        "mmproj-M-f16".into(),
                        2,
                        Some("vision projector, download cut off".into()),
                        false
                    ),
                    (
                        "mmproj-M-f32".into(),
                        3,
                        Some("vision projector, still downloading".into()),
                        true
                    ),
                ]
            );

            // Its finished projector is no model entry, so it stays.
            delete(&models, &repo.join("mmproj-M-f16.gguf.part")).unwrap();
            assert!(!repo.join("mmproj-M-f16.gguf.part").exists());
            assert!(repo.join("mmproj-M-f16.gguf").exists());
            assert!(delete(&models, &repo.join("mmproj-M-f16.gguf")).is_err());

            // One a download is writing is refused, as for any model.
            let err = delete(&models, &f32_part).unwrap_err().to_string();
            assert!(err.contains("still downloading"), "{err}");
            drop(writing);
            delete(&models, &f32_part).unwrap();
            assert!(!f32_part.exists());
            assert!(repo.join("M-Q4_K_M.gguf").exists());
        }

        #[test]
        fn a_file_being_downloaded_is_shown_and_not_deleted() {
            let dir = TempDir::new("inflight");
            let models = dir.path().join("models");
            let repo = models.join("o__r");
            let part = repo.join("Z.gguf.part");
            write_file(&part, 4);
            let writing = Writing::new(&part);
            let listed = ActiveEngine::discover_all(&models).unwrap();
            assert_eq!(
                (listed[0].incomplete.as_deref(), listed[0].downloading),
                (Some("still downloading"), true)
            );
            let err = delete(&models, &part).unwrap_err().to_string();
            assert!(err.contains("still downloading"), "{err}");
            assert!(part.exists());
            drop(writing);
            assert!(!ActiveEngine::discover_all(&models).unwrap()[0].downloading);
            delete(&models, &part).unwrap();
            assert!(!part.exists());
        }

        #[test]
        fn unknown_paths_are_refused() {
            let dir = TempDir::new("unlisted");
            let models = dir.path().join("models");
            write_file(&models.join("o__r/m.gguf"), 4);
            write_file(&models.join("o__r/README.md"), 4);
            assert!(delete(&models, &models.join("o__r/README.md")).is_err());
            assert!(delete(&models, &models.join("o__r")).is_err());
            assert!(delete(&models, &models).is_err());
            assert!(models.join("o__r/README.md").exists());
        }

        #[cfg(unix)]
        mod unix {
            use super::super::super::test_dirs::{write_file, TempDir};
            use super::super::super::*;
            use super::delete;
            use std::os::unix::fs::{symlink, PermissionsExt};

            fn running_as_root() -> bool {
                extern "C" {
                    fn geteuid() -> u32;
                }
                unsafe { geteuid() == 0 }
            }

            fn chmod(path: &Path, mode: u32) {
                fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
            }

            #[test]
            fn deletes_work_through_a_symlinked_models_dir() {
                let dir = TempDir::new("symlinked");
                let data = dir.path().join("data/Linux-AMD/models");
                let repo = data.join("unsloth__Qwen3-30B-A3B-GGUF");
                write_file(&repo.join("Qwen3-30B-A3B-Q4_K_M.gguf"), 4);
                write_file(&repo.join("README.md"), 4);
                write_file(&dir.path().join("data/Linux-AMD/secret.gguf"), 4);
                let home = dir.path().join("home");
                fs::create_dir_all(&home).unwrap();
                let models = home.join("models");
                symlink(&data, &models).unwrap();

                // `..` resolves after the link: models/.. is data/Linux-AMD, outside.
                let escape = models.join("../secret.gguf");
                assert!(resolve_inside(&models, &escape).is_err());

                let linked = models.join("unsloth__Qwen3-30B-A3B-GGUF/Qwen3-30B-A3B-Q4_K_M.gguf");
                delete(&models, &linked).unwrap();
                assert!(!repo.exists());
                assert!(data.exists());
                assert!(dir.path().join("data/Linux-AMD/secret.gguf").exists());
            }

            #[test]
            fn a_symlinked_model_loses_only_its_link() {
                let dir = TempDir::new("linkfile");
                let models = dir.path().join("models");
                let real = dir.path().join("elsewhere/real.gguf");
                write_file(&real, 4);
                fs::create_dir_all(&models).unwrap();
                symlink(&real, models.join("link.gguf")).unwrap();
                delete(&models, &models.join("link.gguf")).unwrap();
                assert!(fs::symlink_metadata(models.join("link.gguf")).is_err());
                assert!(real.exists());
            }

            #[test]
            fn an_unreadable_subfolder_keeps_the_ion_folder() {
                if running_as_root() {
                    return;
                }
                let dir = TempDir::new("unreadable");
                let models = dir.path().join("models");
                let repo = models.join("o__r");
                write_file(&repo.join("m.gguf"), 4);
                write_file(&repo.join("locked/x.md"), 4);
                chmod(&repo.join("locked"), 0o000);
                let result = delete(&models, &repo.join("m.gguf"));
                chmod(&repo.join("locked"), 0o755);
                result.unwrap();
                assert!(repo.join("locked/x.md").exists());
            }

            #[test]
            fn a_failed_split_delete_deletes_nothing() {
                if running_as_root() {
                    return;
                }
                let dir = TempDir::new("readonly");
                let models = dir.path().join("models");
                let repo = models.join("o__r");
                write_file(&repo.join("M-00001-of-00002.gguf"), 4);
                write_file(&repo.join("M-00002-of-00002.gguf"), 4);
                chmod(&repo, 0o555);
                let result = delete(&models, &repo.join("M-00001-of-00002.gguf"));
                chmod(&repo, 0o755);
                let err = result.unwrap_err().to_string();
                assert!(err.contains("Nothing was deleted"), "{err}");
                assert!(repo.join("M-00001-of-00002.gguf").exists());
                assert!(repo.join("M-00002-of-00002.gguf").exists());
            }
        }
    }
}
