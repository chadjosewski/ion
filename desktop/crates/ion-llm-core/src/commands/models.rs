use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::ops::Deref;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use crate::engine::{ActiveEngine, InferenceEngine};
use crate::events::{EventSink, IonEvent};
use crate::paths::DataRoot;
use crate::state::{AppState, ServerPhase, ServerSlot};
use crate::{IonError, IonResult};

mod delete_plan;
pub(crate) use delete_plan::is_delete_staging;
use delete_plan::Also;
pub use delete_plan::{DeletePlan, PicturePlan, PlanFile, PlanKind};
pub(crate) mod model_files;
use model_files::{is_part_of, loaded_files};

mod checked;
mod download_plan;
mod hf_api;
pub(crate) mod mlx_folder;
mod picture_download;
mod picture_files;
mod switch;
mod transfer;
mod verify;
use checked::CheckedDownload;
pub use download_plan::WholeRepoPlan;
use download_plan::*;
use hf_api::*;
use picture_download::{missing, model_state, Pictures};
pub use picture_download::{OfferedPicture, PictureChoice, PictureOffer, PictureState};
pub(crate) use picture_files::is_partial_projector;
#[cfg(not(target_os = "macos"))]
pub(crate) use picture_files::is_whole_projector;
pub use picture_files::{PictureFile, PictureFiles};
pub(crate) use switch::{settle_model, settle_model_by};
use transfer::*;
use verify::FileStep;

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
    /// The picture files that may belong to it. None for a model without
    /// such files: an MLX one, an incomplete one, or a projector.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picture_files: Option<PictureFiles>,
}

impl ModelEntry {
    pub fn ready(model: LocalModel) -> Self {
        Self {
            model,
            incomplete: None,
            downloading: false,
            context_length: None,
            kv_cache_bytes_per_token: None,
            picture_files: None,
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
    /// What the user should know about files ion left in the folder.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// The path in the repository of the picture file the user chose, which
    /// is in the folder now. No setup names it yet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picture_file: Option<String>,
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
    /// What is complete and what is missing, when only the picture file is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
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
        /// As in `DownloadFinished`.
        #[serde(skip_serializing_if = "Option::is_none")]
        note: Option<String>,
        /// As in `DownloadFinished`.
        #[serde(skip_serializing_if = "Option::is_none")]
        picture_file: Option<String>,
    },
    /// llama.cpp with no quant filter, which fetches every file in the repo:
    /// nothing was downloaded. Show the size, then call again with
    /// `confirm_all` and this plan. `changed` is set when the call confirmed a
    /// plan that no longer matches; this is the new one to review.
    ConfirmAll {
        #[serde(flatten)]
        plan: WholeRepoPlan,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        changed: bool,
    },
    /// The call asked for the repository's picture files, and there are some:
    /// nothing was downloaded. Show them, then call again with the choice.
    /// `changed` is set when the call sent a choice from another offer.
    ChoosePicture {
        #[serde(flatten)]
        offer: PictureOffer,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        changed: bool,
    },
    /// `cancel_download` stopped it. A `.part` it was writing stays, so
    /// running it again resumes.
    Cancelled {
        /// As in `DownloadCancelled`.
        #[serde(skip_serializing_if = "Option::is_none")]
        note: Option<String>,
    },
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

/// The manifest in a folder ion's downloads write into (see `Manifest`), and
/// the temporary file it is saved through.
const MANIFEST: &str = ".ion-llm-download.json";
const MANIFEST_TMP: &str = ".ion-llm-download.json.tmp";

/// Every file ion's downloads wrote into their `owner__name` folder, by
/// repo path (`<path>.part` while it is still downloading), with the repo
/// oid of the content written there. A delete tidies exactly these files,
/// and a `.part` is continued only while the repo still has its content.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
struct Manifest {
    files: BTreeMap<String, String>,
    /// The commit of the last finished download.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    commit: Option<String>,
    /// By the keys of `files`: how the file looked when ion last wrote or
    /// hashed it and it held the recorded content.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    checked: BTreeMap<String, Stamp>,
}

/// A file's size and time of last change.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
struct Stamp {
    size: u64,
    modified_ns: u64,
}

impl Stamp {
    /// None unless a regular file is at `path`.
    fn at(path: &Path) -> Option<Self> {
        fs::metadata(path)
            .ok()
            .filter(|meta| meta.is_file())
            .map(|meta| Self::new(&meta))
    }

    fn new(meta: &fs::Metadata) -> Self {
        let modified = meta.modified().ok();
        let age = modified.and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok());
        Self {
            size: meta.len(),
            modified_ns: age.map_or(0, |age| age.as_nanos() as u64),
        }
    }

    /// Same size and time. exFAT rounds times to two seconds.
    fn holds(&self, now: &Self) -> bool {
        self.size == now.size && self.modified_ns.abs_diff(now.modified_ns) < 2_000_000_000
    }
}

/// What `Manifest::load` found in a folder.
#[derive(Debug, PartialEq)]
enum Loaded {
    Missing,
    /// Not a manifest; nothing it says counts, and the next save replaces it.
    Damaged(String),
    Found(Manifest),
}

impl Manifest {
    /// An error when the manifest is there but cannot be read.
    fn load(dir: &Path) -> IonResult<Loaded> {
        let path = dir.join(MANIFEST);
        match fs::read(&path) {
            Ok(bytes) => Ok(match serde_json::from_slice(&bytes) {
                Ok(manifest) => Loaded::Found(manifest),
                Err(e) => Loaded::Damaged(e.to_string()),
            }),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Loaded::Missing),
            Err(e) => Err(IonError::io(&path, e)),
        }
    }

    fn save(&self, dir: &Path) -> IonResult<()> {
        self.save_on(&mut switch::RealDisk, dir)
    }

    fn save_on(&self, disk: &mut dyn switch::Disk, dir: &Path) -> IonResult<()> {
        let path = dir.join(MANIFEST);
        let json = serde_json::to_vec_pretty(self).map_err(|_| {
            IonError::internal(format!(
                "Cannot encode the download manifest {}. Retry the download.",
                path.display()
            ))
        })?;
        disk.write_synced(&path, &json)
            .and_then(|()| disk.sync_dir(dir))
            .map_err(|e| IonError::io(&path, e))
    }
}

/// Manifest key of the partial download of `repo_path`.
fn part_key(repo_path: &str) -> String {
    format!("{repo_path}.part")
}

/// The path `key` is the partial download of, if it is one.
fn part_of(key: &str) -> Option<&str> {
    key.strip_suffix(".part")
}

/// `.part` files downloads are writing now, by canonical folder and name, and
/// the whole folder while an MLX model downloads.
/// Discovery shows their models as downloading, and deletes leave them alone.
static WRITING: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

struct ActiveDownload {
    request_id: Option<String>,
    cancel: Arc<AtomicBool>,
    /// What `get_download_state` reports. `None` once the download's
    /// terminal event is on its way, though the slot is held until it drops.
    view: Option<DownloadView>,
}

static DOWNLOADS: Mutex<Option<ActiveDownload>> = Mutex::new(None);

/// What a download fetches.
#[derive(Debug, Serialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DownloadKind {
    /// The files of one quant (llama.cpp with a quant filter).
    Quant,
    /// Every file in the repository (llama.cpp with no quant filter).
    WholeRepo,
    /// An MLX model folder.
    ModelFolder,
}

impl DownloadKind {
    /// What a download fetches: the model folder on MLX, else the files of
    /// `quant`, else every file in the repository.
    fn of(whole_folder: bool, quant: Option<&str>) -> Self {
        match (whole_folder, quant) {
            (true, _) => Self::ModelFolder,
            (false, Some(_)) => Self::Quant,
            (false, None) => Self::WholeRepo,
        }
    }
}

/// How far a download has come: planning and checking before
/// `download://started`, then fetching and checking files.
#[derive(Debug, Serialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DownloadStage {
    Preparing,
    Transferring,
}

/// The running download, as `get_download_state` reports it, so a window
/// that missed its events (a reloaded webview) can show it and cancel it.
/// The progress fields are those of the last `download://started` and
/// `download://progress`. A daemon may add the principal who started it.
#[derive(Debug, Serialize, Clone, PartialEq, Eq)]
pub struct DownloadSnapshot {
    pub request_id: Option<String>,
    pub repo_id: String,
    pub kind: DownloadKind,
    pub stage: DownloadStage,
    pub current_file: String,
    pub file_index: usize,
    pub total_files: usize,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub overall_bytes_done: u64,
    pub overall_bytes_total: u64,
    /// `cancel_download` has been called for it.
    pub cancel_requested: bool,
}

/// A registered download's last known state: the snapshot without the
/// facts the registration holds itself.
#[derive(Debug, Clone)]
struct DownloadView {
    repo_id: String,
    kind: DownloadKind,
    stage: DownloadStage,
    current_file: String,
    file_index: usize,
    total_files: usize,
    bytes_done: u64,
    bytes_total: u64,
    overall_bytes_done: u64,
    overall_bytes_total: u64,
}

impl DownloadView {
    fn preparing(repo_id: &str, kind: DownloadKind) -> Self {
        Self {
            repo_id: repo_id.to_string(),
            kind,
            stage: DownloadStage::Preparing,
            current_file: String::new(),
            file_index: 0,
            total_files: 0,
            bytes_done: 0,
            bytes_total: 0,
            overall_bytes_done: 0,
            overall_bytes_total: 0,
        }
    }
}

impl ActiveDownload {
    /// Follows `event`, one of this download's own.
    fn follow(&mut self, event: &IonEvent) {
        match event {
            IonEvent::DownloadStarted(started) => {
                if let Some(view) = &mut self.view {
                    view.stage = DownloadStage::Transferring;
                    view.total_files = started.total_files;
                    view.overall_bytes_total = started.overall_bytes_total;
                }
            }
            IonEvent::DownloadProgress(progress) => {
                if let Some(view) = &mut self.view {
                    view.stage = DownloadStage::Transferring;
                    view.current_file.clone_from(&progress.current_file);
                    view.file_index = progress.file_index;
                    view.total_files = progress.total_files;
                    view.bytes_done = progress.bytes_done;
                    view.bytes_total = progress.bytes_total;
                    view.overall_bytes_done = progress.overall_bytes_done;
                    view.overall_bytes_total = progress.overall_bytes_total;
                }
            }
            IonEvent::DownloadFinished(_)
            | IonEvent::DownloadError(_)
            | IonEvent::DownloadCancelled(_) => self.view = None,
            _ => {}
        }
    }

    fn snapshot(&self) -> Option<DownloadSnapshot> {
        let view = self.view.as_ref()?;
        Some(DownloadSnapshot {
            request_id: self.request_id.clone(),
            repo_id: view.repo_id.clone(),
            kind: view.kind,
            stage: view.stage,
            current_file: view.current_file.clone(),
            file_index: view.file_index,
            total_files: view.total_files,
            bytes_done: view.bytes_done,
            bytes_total: view.bytes_total,
            overall_bytes_done: view.overall_bytes_done,
            overall_bytes_total: view.overall_bytes_total,
            cancel_requested: self.cancel.load(Ordering::Acquire),
        })
    }
}

/// The download registered in `registry`, unless its terminal event has
/// been sent.
fn snapshot_of(registry: &Mutex<Option<ActiveDownload>>) -> Option<DownloadSnapshot> {
    registry
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .and_then(ActiveDownload::snapshot)
}

/// The running download and its progress, if there is one.
pub fn download_state() -> Option<DownloadSnapshot> {
    snapshot_of(&DOWNLOADS)
}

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
        repo_id: &str,
        kind: DownloadKind,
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
            view: Some(DownloadView::preparing(repo_id, kind)),
        });
        Ok(Self { registry, cancel })
    }

    /// `inner`, with this download's registration following each event
    /// before it is sent.
    fn sink<'s>(&self, inner: &'s dyn EventSink) -> FollowingSink<'s>
    where
        'a: 's,
    {
        FollowingSink {
            inner,
            registry: self.registry,
            cancel: self.cancel.clone(),
        }
    }
}

/// A download's events, sent on to `inner` once its registration has
/// followed them. A terminal event ends the snapshot before it leaves, so
/// a window that reads the state after the event never sees the download
/// running. Only the registration this sink was made for follows: a sink
/// that outlives its download writes nothing into the next one.
struct FollowingSink<'a> {
    inner: &'a dyn EventSink,
    registry: &'a Mutex<Option<ActiveDownload>>,
    cancel: Arc<AtomicBool>,
}

impl EventSink for FollowingSink<'_> {
    fn emit(&self, event: IonEvent) {
        {
            let mut active = self.registry.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(download) = active
                .as_mut()
                .filter(|download| Arc::ptr_eq(&download.cancel, &self.cancel))
            {
                download.follow(&event);
            }
        }
        // Sent without the registry lock, which path checks also take.
        self.inner.emit(event);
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

/// Lib tests share the one process-wide `DOWNLOADS`. A test that registers a
/// download there, or needs none registered, holds this for its whole run, so
/// such tests never overlap.
#[cfg(test)]
pub(crate) fn hold_download_registry() -> MutexGuard<'static, ()> {
    static TESTS: Mutex<()> = Mutex::new(());
    TESTS.lock().unwrap_or_else(|e| e.into_inner())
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

/// True for a folder name ion's downloads create: `owner__name`.
fn is_ion_repo_dir(name: &str) -> bool {
    name.split_once("__")
        .is_some_and(|(owner, repo)| validate_repo_id(&format!("{owner}/{repo}")).is_ok())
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
/// and is never loaded as one. For names that hold `mmproj` further in, see
/// `is_whole_projector` and `is_partial_projector`.
pub(crate) fn is_projector(file_name: &str) -> bool {
    file_name.to_ascii_lowercase().starts_with("mmproj")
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

/// An MLX model folder: a `config.json` and at least one finished
/// `*.safetensors` file at its top level. A folder with a config.json alone
/// (notes, a project) is no model, nor is one whose update was cut off.
pub(crate) fn is_mlx_model_dir(dir: &Path) -> bool {
    if !dir.join("config.json").is_file() || switch::is_half_done(dir) {
        return false;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    entries.flatten().any(|entry| {
        entry
            .file_name()
            .to_str()
            .is_some_and(|name| name.to_ascii_lowercase().ends_with(".safetensors"))
            && entry.path().is_file()
    })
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
    switch::settle_all(root, &models_dir(root)?, switch::settle);
    model_inventory(root).map(|(dir, mut models)| {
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
        for (model, files) in picture_files::find(&dir, &models).into_iter().enumerate() {
            models[model].picture_files = files;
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

/// Delete the model at `path` as the review the user confirmed says: the
/// files of `plan_id` and what used the model then (`review`, both from
/// `delete_plan`), the offered metadata too with `include_optional`, and the
/// offered picture files with `include_picture`, which a server that uses one
/// of them refuses as it does for the model.
/// Refused with a `review_changed` conflict when either differs now. A call
/// without `review` is refused too, so no caller skips the check: as
/// `review_changed`, except for a model a server is serving, which is
/// refused as served first, as every delete of a served model is unless its
/// review is stale.
pub async fn delete_model(
    state: AppState,
    path: String,
    plan_id: String,
    include_optional: bool,
    review: Option<String>,
    include_picture: Option<bool>,
) -> IonResult<()> {
    // No auto-start install or re-bind lands between the check and the
    // delete. Install holds this across scheduler work, so the wait is bounded.
    // One deadline, fixed here, bounds it, admission and the storage mutex:
    // together they wait `path_wait` at most.
    let deadline = std::time::Instant::now() + state.path_wait;
    let binding = tokio::time::timeout_at(
        deadline.into(),
        crate::commands::presets::removal::AUTOSTART_PRESET.lock(),
    )
    .await
    .map_err(|_| IonError::paths_busy())?;
    let admission = state
        .admit_paths_within(deadline.saturating_duration_since(std::time::Instant::now()))
        .await?;
    let ion = ManagedModels::of(&*state.server.lock().await);
    let root = state.data_root.clone();
    let deadline = admission.deadline();
    tokio::task::spawn_blocking(move || {
        let _binding = binding;
        let _admission = admission;
        let review = review.as_deref();
        let also = Also {
            optional: include_optional,
            picture: include_picture.unwrap_or(false),
        };
        delete_model_sync(&root, &path, &ion, &plan_id, review, also, deadline)
    })
        .await
        .map_err(|_| IonError::internal("Model deletion stopped. Refresh the model list and check whether the model is still present.".into()))?
}

fn delete_model_sync(
    root: &DataRoot,
    path: &str,
    ion: &ManagedModels,
    plan_id: &str,
    review: Option<&str>,
    also: Also,
    deadline: std::time::Instant,
) -> IonResult<()> {
    use crate::error::ReviewChange;
    let _storage = crate::paths::storage_by(deadline)?;
    if any_download_active() {
        return Err(IonError::conflict(
            "Wait for the active download to finish or cancel before deleting a model.".into(),
        ));
    }
    let users = ModelUsers::locked(root, ion)?;
    let mut usage = users.of(&[path.into()]);
    let dir = models_dir(root)?;
    if usage.serving.is_empty() {
        switch::settle_all(root, &dir, switch::settle_locked);
    }
    let listed = ActiveEngine::discover_all(&dir)?;
    usage.picture_for = picture_files::needed_by(&dir, Path::new(path), &listed);
    let planned = delete_plan::plan(&dir, path, &listed);
    let picture = planned.as_ref().ok().and_then(|p| picture_usage(p, &users));
    let usage_changed = review != Some(review_token(plan_id, &usage, picture.as_ref()).as_str());
    if !usage.serving.is_empty() {
        // Refused before any file is touched, as a caller without a review
        // is too. A server that started since the review changed it: the
        // confirmation shows it again, Cancel only.
        if review.is_some() && usage_changed {
            return Err(IonError::review_changed(&[ReviewChange::Usage]));
        }
        return refuse_serving("this model", &usage.serving);
    }
    let planned = planned?;
    let changed: Vec<ReviewChange> = [
        (planned.plan.id != plan_id, ReviewChange::Files),
        (usage_changed, ReviewChange::Usage),
    ]
    .into_iter()
    .filter_map(|(differs, part)| differs.then_some(part))
    .collect();
    if !changed.is_empty() {
        return Err(IonError::review_changed(&changed));
    }
    if also.picture {
        let Some(picture) = picture else {
            return Err(IonError::validation(
                "ion offers no picture file with this model. Delete the model without it.".into(),
            ));
        };
        refuse_serving("its picture file", &picture.serving)?;
    }
    delete_plan::apply_reviewed(&planned, also)?;
    switch::forget_deleted(root, Path::new(path));
    Ok(())
}

/// What deleting the model at `path` removes, offers and keeps, what uses
/// the model, and the review token over both, for the delete confirmation
/// to show; `delete_model` takes its `id` and `review`.
pub async fn delete_plan(state: AppState, path: String) -> IonResult<DeletePlan> {
    let admission = state.admit_paths().await?;
    let ion = ManagedModels::of(&*state.server.lock().await);
    let root = state.data_root.clone();
    let deadline = admission.deadline();
    tokio::task::spawn_blocking(move || {
        let _admission = admission;
        delete_plan_sync(&root, &path, &ion, deadline)
    })
    .await
    .map_err(|_| {
        IonError::internal("Reading the model's files stopped. Try Delete again.".into())
    })?
}

fn delete_plan_sync(
    root: &DataRoot,
    path: &str,
    ion: &ManagedModels,
    deadline: std::time::Instant,
) -> IonResult<DeletePlan> {
    let _storage = crate::paths::storage_by(deadline)?;
    let dir = models_dir(root)?;
    switch::settle_all(root, &dir, switch::settle_locked);
    let listed = ActiveEngine::discover_all(&dir)?;
    let planned = delete_plan::plan(&dir, path, &listed)?;
    let users = ModelUsers::locked(root, ion)?;
    let picture = picture_usage(&planned, &users);
    let mut plan = planned.plan;
    plan.usage = users.of(&[path.into()]);
    plan.usage.picture_for = picture_files::needed_by(&dir, Path::new(path), &listed);
    plan.review = review_token(&plan.id, &plan.usage, picture.as_ref());
    if let (Some(offer), Some(usage)) = (&mut plan.picture, picture) {
        offer.usage = usage;
    }
    Ok(plan)
}

/// What uses the picture files `planned` offers. None when it offers none.
fn picture_usage(planned: &delete_plan::Planned, users: &ModelUsers) -> Option<ModelUsage> {
    let offered = planned.plan.picture.is_some();
    offered.then(|| users.of(&planned.pictures))
}

/// What uses a model, as the delete confirmation names it. Empty when
/// nothing does.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ModelUsage {
    /// The presets that load it, as their model, their picture file or a file
    /// their Extra arguments name, in store order.
    pub presets: Vec<PresetUse>,
    /// Settings' Extra arguments, which every start gets, name a file of it.
    pub settings_extra_args: bool,
    /// Auto-start loads it at sign-in: its bound preset does, or a legacy
    /// definition names it.
    pub autostart: bool,
    /// Servers running it now. A blocker: the delete waits for their stop.
    pub serving: Vec<ServingUse>,
    /// It is a picture file: the names of the other listed models that may
    /// need it, whether a preset says so or not. The delete's plan and the
    /// delete fill it in.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub picture_for: Vec<String>,
}

/// A preset that loads the model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PresetUse {
    pub id: String,
    pub name: String,
    /// It is the default preset.
    pub is_default: bool,
}

/// A server running the model: ion's own, or another process.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ServingUse {
    Ion,
    External { name: String, pid: u32 },
}

impl std::fmt::Display for ServingUse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Ion => f.write_str("ion's server is running it"),
            Self::External { name, pid } => write!(f, "{name} (pid {pid}) is serving it"),
        }
    }
}

impl ModelUsage {
    /// The usage worded as `model_usage` answers: servers, presets,
    /// Settings, then auto-start.
    fn lines(&self) -> Vec<String> {
        let mut lines: Vec<String> = self.serving.iter().map(ToString::to_string).collect();
        for preset in &self.presets {
            lines.push(format!(
                "preset \"{}\"{} loads it",
                preset.name,
                if preset.is_default {
                    " (the default)"
                } else {
                    ""
                }
            ));
        }
        if self.settings_extra_args {
            lines.push("Settings' Extra arguments name it".to_string());
        }
        if self.autostart {
            lines.push("auto-start loads it at login".to_string());
        }
        if !self.picture_for.is_empty() {
            let models = self.picture_for.join(", ");
            lines.push(format!("it may be the picture file of {models}"));
        }
        lines
    }
}

/// The review token of a delete: a SHA-1, in hex, over the file plan's id
/// and the facts of `usage` that decide what the delete breaks or whether it
/// may run (which presets load the model and which of them is the default,
/// Settings, auto-start, whether a server runs it, and which models may need
/// it as their picture file), and of `picture`, the usage of the picture files
/// it offers. Preset names and pids are left out, so a rename alone does not
/// ask again.
fn review_token(plan_id: &str, usage: &ModelUsage, picture: Option<&ModelUsage>) -> String {
    use sha1::{Digest, Sha1};
    let mut hash = Sha1::new();
    let mut field = |bytes: &[u8]| {
        hash.update((bytes.len() as u64).to_le_bytes());
        hash.update(bytes);
    };
    field(plan_id.as_bytes());
    usage_fields(usage, &mut field);
    if let Some(picture) = picture {
        field(b"picture");
        usage_fields(picture, &mut field);
    }
    verify::hex(&hash.finalize())
}

/// The facts of `usage` a review token covers.
fn usage_fields(usage: &ModelUsage, field: &mut impl FnMut(&[u8])) {
    let mut presets: Vec<(&str, bool)> = usage
        .presets
        .iter()
        .map(|preset| (preset.id.as_str(), preset.is_default))
        .collect();
    presets.sort_unstable();
    field(&(presets.len() as u64).to_le_bytes());
    for (id, is_default) in presets {
        field(id.as_bytes());
        field(&[u8::from(is_default)]);
    }
    field(&[
        u8::from(usage.settings_extra_args),
        u8::from(usage.autostart),
        u8::from(!usage.serving.is_empty()),
    ]);
    for model in &usage.picture_for {
        field(model.as_bytes());
    }
}

/// What uses the model at `path` now, worded for display. Kept for callers
/// of the earlier interface; Home reads the typed usage `delete_plan` returns.
pub async fn model_usage(state: AppState, path: String) -> IonResult<Vec<String>> {
    let ion = ManagedModels::of(&*state.server.lock().await);
    let root = state.data_root.clone();
    tokio::task::spawn_blocking(move || model_usage_sync(&root, &path, &ion))
        .await
        .map_err(|_| {
            IonError::internal("The model usage check stopped. Restart ion and try again.".into())
        })?
}

fn model_usage_sync(root: &DataRoot, path: &str, ion: &ManagedModels) -> IonResult<Vec<String>> {
    // Advisory read-only snapshot. Deletion rechecks usage under its own
    // lock before touching files.
    let settings = crate::commands::settings::get_settings_sync(root).ok();
    let users = ModelUsers::now(root, ion, settings)?;
    Ok(users.of(&[path.into()]).lines())
}

/// Everything that can use a model, read once: ion's server, any other server
/// process, presets, Settings (None when they cannot be read) and auto-start.
struct ModelUsers<'a> {
    ion: &'a ManagedModels,
    processes: Vec<ModelProcess>,
    store: crate::commands::presets::PresetStore,
    settings: Option<crate::commands::settings::Settings>,
    /// The preset auto-start is bound to, or the text of a legacy definition.
    bound: Option<String>,
    legacy: Option<String>,
}

impl<'a> ModelUsers<'a> {
    /// For the delete's plan and the delete, which hold the storage mutex:
    /// Settings are read without taking it again.
    fn locked(root: &DataRoot, ion: &'a ManagedModels) -> IonResult<Self> {
        let settings = crate::commands::settings::load_settings_internal(root).ok();
        Self::now(root, ion, settings)
    }

    fn now(
        root: &DataRoot,
        ion: &'a ManagedModels,
        settings: Option<crate::commands::settings::Settings>,
    ) -> IonResult<Self> {
        let processes = running_model_processes(ion.pid);
        let store = crate::commands::presets::list_presets_readonly(root)?;
        let bound = crate::commands::settings::autostart_bound_preset_id(root)?;
        let legacy = match bound {
            Some(_) => None,
            None => crate::commands::settings::autostart_text(),
        };
        Ok(Self {
            ion,
            processes,
            store,
            settings,
            bound,
            legacy,
        })
    }

    /// What uses any of the models or picture files at `targets`.
    fn of(&self, targets: &[PathBuf]) -> ModelUsage {
        let any = |uses: &dyn Fn(&Path) -> bool| targets.iter().any(|target| uses(target));
        let presets = self
            .store
            .presets
            .iter()
            .filter(|preset| any(&|target| preset_loads(preset, target)))
            .map(|preset| PresetUse {
                id: preset.id.clone(),
                name: preset.name.clone(),
                is_default: self.store.default_id.as_deref() == Some(preset.id.as_str()),
            })
            .collect();
        // Every start gets these, though a preset's own option can replace one.
        // Settings that cannot be read stop a start, which says so; not this.
        let extra = self.settings.as_ref().and_then(|s| s.extra_args.as_deref());
        let named = |target: &Path| {
            let legacy = self.legacy.as_deref();
            legacy.is_some_and(|text| text.contains(&*target.to_string_lossy()))
        };
        let mut serving = Vec::new();
        for target in targets {
            for server in serving_model_uses(target, self.ion, &self.processes) {
                if !serving.contains(&server) {
                    serving.push(server);
                }
            }
        }
        ModelUsage {
            presets,
            settings_extra_args: any(&|target| extra_args_name(extra, target)),
            autostart: any(&|target| {
                autostart_references_model(self.bound.as_deref(), &self.store, target)
                    || named(target)
            }),
            serving,
            picture_for: Vec::new(),
        }
    }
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
            .any(|preset| preset.id == id && preset_loads(preset, target))
    })
}

/// Whether a server started from `preset` loads the model at `target`, as
/// its model, as its picture file or as a file its Extra arguments name.
fn preset_loads(preset: &crate::commands::presets::Preset, target: &Path) -> bool {
    let picture = preset.advanced.as_ref().and_then(|a| a.mmproj.as_deref());
    is_part_of(Path::new(&preset.model_path), target)
        || picture.is_some_and(|file| is_part_of(Path::new(file), target))
        || extra_args_name(preset.extra_args.as_deref(), target)
}

/// Whether the Extra arguments `extra` name a file of the model at `target`.
/// A relative path there is matched by name: the folder a later start runs in
/// is not known.
fn extra_args_name(extra: Option<&str>, target: &Path) -> bool {
    let words = crate::engine::arguments::split_words(extra.unwrap_or_default());
    loaded_files(&words.unwrap_or_default(), None)
        .iter()
        .any(|file| is_part_of(file, target))
}

/// The server ion manages, in any phase but Stopped: its pid and the model
/// files it was started with.
#[derive(Default)]
struct ManagedModels {
    pid: Option<u32>,
    files: Vec<PathBuf>,
}

impl ManagedModels {
    fn of(slot: &ServerSlot) -> Self {
        match &slot.current {
            Some(server) if server.phase != ServerPhase::Stopped => Self {
                pid: server.pid,
                files: server.model_files.clone(),
            },
            _ => Self::default(),
        }
    }
}

/// A server process ion does not manage, and the model files it loads.
struct ModelProcess {
    name: String,
    pid: u32,
    files: Vec<PathBuf>,
}

fn serving_model_uses(
    target: &Path,
    ion: &ManagedModels,
    processes: &[ModelProcess],
) -> Vec<ServingUse> {
    let loads = |files: &[PathBuf]| files.iter().any(|file| is_part_of(file, target));
    let mut uses = Vec::new();
    if loads(&ion.files) {
        uses.push(ServingUse::Ion);
    }

    for process in processes {
        if loads(&process.files) {
            uses.push(ServingUse::External {
                name: process.name.clone(),
                pid: process.pid,
            });
        }
    }
    uses
}

#[cfg(test)]
fn refuse_serving_model(
    path: &str,
    ion: &ManagedModels,
    processes: &[ModelProcess],
) -> IonResult<()> {
    refuse_serving(
        "this model",
        &serving_model_uses(Path::new(path), ion, processes),
    )
}

/// Refuses the delete of `what` while the servers in `serving` run it.
fn refuse_serving(what: &str, serving: &[ServingUse]) -> IonResult<()> {
    if !serving.is_empty() {
        let uses: Vec<String> = serving.iter().map(ToString::to_string).collect();
        return Err(IonError::conflict(format!(
            "Stop the server before deleting {what}: {}",
            uses.join("; ")
        )));
    }
    Ok(())
}

fn running_model_processes(ion_pid: Option<u32>) -> Vec<ModelProcess> {
    let mut found = Vec::new();
    let mut sys = sysinfo::System::new();
    // `refresh_processes` alone reads neither the command line nor the folder.
    sys.refresh_processes_specifics(
        sysinfo::ProcessesToUpdate::All,
        true,
        sysinfo::ProcessRefreshKind::new()
            .with_cmd(sysinfo::UpdateKind::Always)
            .with_cwd(sysinfo::UpdateKind::Always),
    );
    for (pid, process) in sys.processes() {
        // Linux lists a process's threads too, each with its command line.
        if Some(pid.as_u32()) == ion_pid || process.thread_kind().is_some() {
            continue;
        }
        let cmd: Vec<String> = process
            .cmd()
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        let name = process.name().to_string_lossy();
        if is_server_process(&name, &cmd) {
            let files = loaded_files(&cmd, process.cwd());
            if !files.is_empty() {
                found.push(ModelProcess {
                    name: name.into_owned(),
                    pid: pid.as_u32(),
                    files,
                });
            }
        }
    }
    found
}

fn is_server_process(name: &str, cmd: &[String]) -> bool {
    let python = |program: &str| {
        let program = file_name_of(program).to_ascii_lowercase();
        program.starts_with("python")
    };
    matches!(
        name.to_ascii_lowercase().as_str(),
        "llama-server" | "llama-server.exe" | "mlx_lm.server"
    ) || starts_mlx_server(cmd)
        || ((python(name) || cmd.first().is_some_and(|program| python(program)))
            && starts_mlx_server(python_script(cmd)))
        // After any `-m`: a runner such as cProfile takes one of its own.
        || (0..cmd.len()).any(|at| cmd[at] == "-m" && starts_mlx_server(&cmd[at + 1..]))
        || crate::process::is_mlx_bootstrap(cmd)
}

/// Whether `words` begin with MLX's server, as a script's path or a module:
/// `mlx_lm.server`, or `mlx_lm server` of mlx-lm 0.22.4 and later.
fn starts_mlx_server(words: &[String]) -> bool {
    let Some((program, rest)) = words.split_first() else {
        return false;
    };
    match file_name_of(program) {
        "mlx_lm.server" => true,
        "mlx_lm" => rest.first().is_some_and(|word| word == "server"),
        _ => false,
    }
}

/// The words of a Python command line from its script or module on: pip's
/// scripts run as `<venv>/bin/python <venv>/bin/mlx_lm.server`, in a process
/// that macOS names after the interpreter.
fn python_script(cmd: &[String]) -> &[String] {
    let mut at = 1;
    while let Some(word) = cmd.get(at).filter(|word| word.starts_with('-')) {
        // These take the next word as their value.
        let value = matches!(word.as_str(), "-X" | "-W" | "--check-hash-based-pycs");
        at += 1 + usize::from(value);
    }
    cmd.get(at..).unwrap_or_default()
}

fn file_name_of(word: &str) -> &str {
    let name = Path::new(word).file_name();
    name.and_then(|name| name.to_str()).unwrap_or_default()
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
/// call only reports the plan; pass `confirm_all` with that `plan` to go
/// ahead. `confirm_all` without a plan that still matches downloads nothing
/// and reports the plan again. With a quant, `picture` asks for the picture
/// files of the repository and then says which one to fetch with the model.
#[allow(clippy::too_many_arguments)]
pub async fn download_model(
    state: AppState,
    sink: Arc<dyn EventSink>,
    repo_id: String,
    quant: Option<String>,
    confirm_all: Option<bool>,
    request_id: Option<String>,
    plan: Option<WholeRepoPlan>,
    picture: Option<PictureChoice>,
) -> IonResult<DownloadOutcome> {
    let source = Source {
        hub: HUGGING_FACE,
        token: crate::hf_auth::resolve_token,
        whole_folder: ActiveEngine::KIND == "mlx",
        available: available_space,
        downloads: &DOWNLOADS,
    };
    let request = DownloadRequest {
        repo_id,
        quant,
        confirm_all,
        request_id,
        plan,
        picture,
    };
    download_from(&source, state, sink, request).await
}

/// Where `download_model` downloads from, as `Env` takes it, and how it reads
/// the token. Tests point it at the stub Hub.
struct Source<'a> {
    hub: &'a str,
    token: fn() -> IonResult<Option<String>>,
    whole_folder: bool,
    available: fn(&Path) -> IonResult<u64>,
    /// The registry that admits one download at a time and reports it.
    downloads: &'static Mutex<Option<ActiveDownload>>,
}

/// The arguments of a `download_model` call.
struct DownloadRequest {
    repo_id: String,
    quant: Option<String>,
    confirm_all: Option<bool>,
    request_id: Option<String>,
    plan: Option<WholeRepoPlan>,
    picture: Option<PictureChoice>,
}

/// `download_model` from `source`.
async fn download_from(
    source: &Source<'_>,
    state: AppState,
    sink: Arc<dyn EventSink>,
    request: DownloadRequest,
) -> IonResult<DownloadOutcome> {
    let DownloadRequest {
        repo_id,
        quant,
        confirm_all,
        request_id,
        plan,
        picture,
    } = request;
    let quant = quant
        .map(|q| q.trim().to_string())
        .filter(|q| !q.is_empty());
    let kind = DownloadKind::of(source.whole_folder, quant.as_deref());
    let (registration_id, registration_repo) = (request_id.clone(), repo_id.clone());
    let downloads = source.downloads;
    let download = tokio::task::spawn_blocking(move || {
        DownloadActivity::begin(
            downloads,
            registration_id.as_deref(),
            &registration_repo,
            kind,
        )
    })
    .await
    .map_err(|_| {
        IonError::internal(
            "The download could not start. Restart ion and retry the download.".into(),
        )
    })??;
    let sink = download.sink(&*sink);
    let result = async {
        let token = tokio::task::spawn_blocking(source.token)
            .await
            .map_err(|_| IonError::internal("The Hugging Face credential read stopped. Restart ion and check the token in Settings.".into()))??;
        let env = Env {
            state: &state,
            hub: source.hub,
            token,
            whole_folder: source.whole_folder,
            available: source.available,
            picture: picture.as_ref(),
        };
        do_download(
            &env,
            &sink,
            &repo_id,
            quant.as_deref(),
            confirmed_plan(confirm_all, plan.as_ref()),
            request_id.as_deref(),
            &download.cancel,
        )
        .await
    }
    .await;
    let cancelled = match &result {
        Err(IonError::Cancelled) => Some(None),
        Ok(DownloadOutcome::Cancelled { note }) => Some(note.clone()),
        _ => None,
    };
    if let Some(note) = cancelled {
        sink.emit(IonEvent::DownloadCancelled(DownloadCancelled {
            note: note.clone(),
            ..download_cancelled_payload(&repo_id, request_id.as_deref())
        }));
        return Ok(DownloadOutcome::Cancelled { note });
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
        note: None,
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

/// What a download works with besides its request.
struct Env<'a> {
    state: &'a AppState,
    /// The Hugging Face origin, without a trailing slash.
    hub: &'a str,
    token: Option<String>,
    /// The download is the model folder itself (MLX), not files chosen from
    /// the repo (llama.cpp).
    whole_folder: bool,
    /// The free bytes on a folder's disk.
    available: fn(&Path) -> IonResult<u64>,
    /// What the call says about the repo's picture files; counts only with a
    /// quant.
    picture: Option<&'a PictureChoice>,
}

/// Download a repo into ~/models/<owner>__<repo>. With `quant`, only .gguf
/// files tagged with that quant (plus small metadata files) are fetched.
///
/// With no quant on llama.cpp, which fetches every file, nothing is written
/// unless `confirm` is the plan this call computes again: the same commit,
/// files and destination. Otherwise the call returns the plan to review,
/// marked `changed` when it confirmed another.
///
/// With a quant and `env.picture`, the call returns the repo's picture files
/// to choose from, or fetches the chosen one as the last file: whatever
/// happens to it, the model is complete by then.
///
/// Every file comes from the commit `main` points at and is written to
/// `<name>.part`, which replaces the file in place only once its content is
/// what the repo lists (`CheckedDownload`). Files already there count only by
/// their content too. Running a download again resumes a `.part` that still
/// holds the repo's content. An MLX model changes as a whole. Known sizes and
/// room on the disk are required before a folder or file is created.
async fn do_download(
    env: &Env<'_>,
    sink: &dyn EventSink,
    repo_id: &str,
    quant: Option<&str>,
    confirm: Option<&WholeRepoPlan>,
    request_id: Option<&str>,
    cancel: &Arc<AtomicBool>,
) -> IonResult<DownloadOutcome> {
    check_cancel(cancel)?;
    let root = env.state.data_root.clone();
    let models = tokio::task::spawn_blocking(move || models_dir(&root))
        .await
        .map_err(|_| {
            IonError::internal(
                "The models folder check stopped. Restart ion and check the folder in Settings."
                    .into(),
            )
        })??;
    let target = target_dir_for(&models, repo_id)?;
    let settled = (env.state.data_root.clone(), target.clone());
    tokio::task::spawn_blocking(move || switch::settle_for_download(&settled.0, &settled.1))
        .await
        .map_err(|_| {
            IonError::internal(
                "The check of the model folder stopped. Restart ion and retry the download.".into(),
            )
        })??;

    let token = env.token.as_deref();

    // Build reqwest client with a long timeout for the API calls.
    let client = hf_client()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|_| {
            IonError::internal(
                "Could not initialize the Hugging Face client. Restart ion and retry the download."
                    .into(),
            )
        })?;

    // 1. The commit to fetch from, and its file tree
    let commit = cancellable_network(cancel, main_commit(&client, env.hub, token, repo_id)).await?;
    let tree =
        cancellable_network(cancel, list_tree(&client, env.hub, token, repo_id, &commit)).await?;

    // 2. Pick the files and where they go
    let mut selected = select_files(&tree, quant);
    if let Some(q) = quant {
        if !quant_selects_gguf(&selected) {
            return Err(IonError::not_found(no_match_message(&tree, repo_id, q)));
        }
    }
    let choice = env.picture.filter(|_| !env.whole_folder && quant.is_some());
    let pictures = match (choice, quant) {
        (Some(_), Some(q)) => picture_download::take_out(&tree, &mut selected)
            .ok_or_else(|| IonError::not_found(picture_download::no_model_message(repo_id, q)))?,
        _ => Vec::new(),
    };
    let mut files = planned_files(&selected, &target, repo_id)?;
    // The repo folder may itself link to another drive.
    let lands_on = if target.is_dir() { &target } else { &models };
    let mut notes = Vec::new();
    if env.whole_folder {
        if let Some(gap) = mlx_folder::check_repo(repo_id, &target, &files)? {
            if !files.iter().any(|file| file.repo_path == mlx_folder::INDEX) {
                return Err(gap);
            }
            let index = weight_index(&client, env.hub, token, repo_id, &commit);
            let index = cancellable_network(cancel, index).await?;
            match mlx_folder::judge_gap(gap, repo_id, &index, &files) {
                Ok(None) => {}
                Ok(Some(refusal)) => return Err(refusal),
                Err(_) => return Err(index_unreadable(repo_id)),
            }
        }
    } else {
        notes = checked::leave_out_incomplete_sets(repo_id, &mut files, quant.is_none())?;
        checked::keep_names_apart(repo_id, lands_on, &mut files)?;
    }

    // 3. Plan every engine's writes before creating any download targets.
    // Use a separate client for the streaming downloads with no timeout
    // (individual files can be tens of GB).
    let stream_client = hf_client().build().map_err(|_| {
        IonError::internal(
            "Could not initialize the Hugging Face download client. Restart ion and retry.".into(),
        )
    })?;
    let mut download = CheckedDownload {
        env,
        client: stream_client,
        repo_id,
        commit,
        target: &target,
        manifest: load_manifest(&target)?,
        cancel,
        foreign: BTreeSet::new(),
        picture: None,
    };
    if env.whole_folder {
        download.adopt_new_case(&files)?;
    }
    let mut steps: Vec<FileStep> = download.plan(&files);
    let mut needed = bytes_still_needed(&files, &steps)?;
    all_files_present(&steps)?;
    // The picture file's place in `files`, behind the model's own.
    let mut picture = None;
    if let Some(choice) = choice {
        let found = Pictures::of(&pictures, &tree, &files, &target, repo_id)?;
        let (commit, manifest) = (&download.commit, &download.manifest);
        let offer = found.offer(repo_id, &target, commit, &files, needed, manifest);
        match found.decide(choice, &offer) {
            Err(changed) => {
                // An installed model may stay as it is.
                let least = if offer.installed { 0 } else { needed };
                ensure_disk_space(lands_on, least, env.available).await?;
                check_cancel(cancel)?;
                return Ok(DownloadOutcome::ChoosePicture { offer, changed });
            }
            Ok((None, _)) => {}
            Ok((Some(file), only)) => {
                if only {
                    files.clear();
                    notes.clear();
                }
                download.picture = Some(file.repo_path.to_string());
                picture = Some((files.len(), only));
                files.push(file);
                steps = download.plan(&files);
                needed = bytes_still_needed(&files, &steps)?;
            }
        }
    }
    let total_files = files.len();
    let overall_total = overall_total(&files)?;
    if !env.whole_folder && quant.is_none() {
        let commit = &download.commit;
        let review = review_decision(repo_id, &target, commit, &files, overall_total, confirm);
        if let Some(plan) = review {
            ensure_disk_space(lands_on, needed, env.available).await?;
            check_cancel(cancel)?;
            return Ok(DownloadOutcome::ConfirmAll {
                plan,
                changed: confirm.is_some(),
            });
        }
    }
    download.drop_unusable_parts(&tree, &files, &steps)?;
    ensure_disk_space(lands_on, needed, env.available).await?;
    check_cancel(cancel)?;
    create_download_target(&target)?;
    let _writing = env.whole_folder.then(|| Writing::new(&target));

    sink.emit(IonEvent::DownloadStarted(download_started_payload(
        request_id,
        repo_id,
        total_files,
        overall_total,
    )));

    let mut progress = Progress {
        sink,
        request_id,
        repo_id,
        total_files,
        overall_total,
        overall_done: 0,
    };
    if download.check_files(&files, &mut steps, &progress).await? {
        // The user's own file in the picture file's place stays, so nothing
        // is fetched for it.
        let fetched = match picture {
            Some((at, _)) if download.picture_is_taken() => at,
            _ => files.len(),
        };
        let needed = bytes_still_needed(&files[..fetched], &steps[..fetched])?;
        ensure_disk_space(&target, needed, env.available).await?;
    }
    let mut already_present = all_files_present(&steps)?;
    let model_files = picture.map_or(files.len(), |(at, _)| at);
    let units = match env.whole_folder {
        true => vec![mlx_folder::unit(&files)],
        false => download_plan::units(&files[..model_files]),
    };
    // A cancel counts while something is still to be fetched.
    for unit in units {
        let retired = download.update(&unit, &files, &steps, &mut progress);
        already_present &= !retired.await?;
    }
    if let Some((at, only)) = picture {
        if !only {
            download.finish(&files[..at], &steps[..at])?;
        }
        let fetched = download.update_picture(at, &files, &steps, &mut progress);
        match fetched.await {
            Ok(()) => {}
            Err(IonError::Cancelled) => {
                let (model, missing) = (model_state(only), missing(&files[at]));
                let note = Some(format!("{model} {missing}"));
                return Ok(DownloadOutcome::Cancelled { note });
            }
            Err(e) => return Err(e.led_by(model_state(only))),
        }
    }
    download.finish(&files, &steps)?;
    notes.extend(checked::kept_note(&target));

    let note = (!notes.is_empty()).then(|| notes.join(" "));
    let local_path = target.to_string_lossy().into_owned();
    let picture_file = picture.map(|(at, _)| files[at].repo_path.to_string());
    sink.emit(IonEvent::DownloadFinished(DownloadFinished {
        request_id: request_id.map(str::to_owned),
        repo_id: repo_id.to_string(),
        local_path: local_path.clone(),
        already_present,
        note: note.clone(),
        picture_file: picture_file.clone(),
    }));
    Ok(DownloadOutcome::Finished {
        local_path,
        already_present,
        note,
        picture_file,
    })
}

/// The manifest in `target`; an empty one when there is none, or when it is
/// damaged: then nothing it says counts, and every file is checked again.
fn load_manifest(target: &Path) -> IonResult<Manifest> {
    Ok(match Manifest::load(target)? {
        Loaded::Found(manifest) => manifest,
        Loaded::Missing => Manifest::default(),
        Loaded::Damaged(_) => {
            crate::logging::event(
                tracing::Level::WARN,
                crate::logging::Component::Models,
                "A model folder's download manifest is damaged; its files are checked again.",
                None,
            );
            Manifest::default()
        }
    })
}

/// What uses the model at `target` now, for a download that would replace it.
fn model_users(target: &Path, ion: &ManagedModels) -> Vec<String> {
    serving_model_uses(target, ion, &running_model_processes(ion.pid))
        .iter()
        .map(ToString::to_string)
        .collect()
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
mod download_tests;
#[cfg(test)]
mod mlx_download_tests;
/// macOS lists MLX folders only, so there no GGUF model is deleted.
#[cfg(all(test, not(target_os = "macos")))]
mod picture_delete_tests;
#[cfg(test)]
mod picture_download_tests;
#[cfg(test)]
pub(crate) use download_tests::interrupted_update;
#[cfg(test)]
mod stub_hub;

#[cfg(test)]
mod tests {
    use super::stub_hub::{header_value, reply, request_path, serve_requests};
    use super::test_dirs::{write_file, TempDir};
    use super::verify::file_step;
    use super::*;

    /// What uses the one model at `path`, as the delete reads it.
    fn usage_of(root: &DataRoot, path: &str, ion: &ManagedModels) -> ModelUsage {
        ModelUsers::locked(root, ion).unwrap().of(&[path.into()])
    }
    use crate::events::RecordingSink;
    use std::time::Instant;
    use tokio::io::AsyncWriteExt;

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

    /// A download of `example/repo`'s quant files, registered in `registry`.
    fn register<'a>(
        registry: &'a Mutex<Option<ActiveDownload>>,
        request_id: Option<&str>,
    ) -> IonResult<DownloadActivity<'a>> {
        DownloadActivity::begin(registry, request_id, "example/repo", DownloadKind::Quant)
    }

    #[test]
    fn download_activity_is_singleton_and_releases_on_error() {
        let registry = Mutex::new(None);
        let first = register(&registry, None).unwrap();
        assert!(registry.lock().unwrap().is_some());
        assert!(register(&registry, None).is_err());
        drop(first);
        let result = (|| -> IonResult<()> {
            let _download = register(&registry, None)?;
            Err(IonError::internal("metadata request failed".into()))
        })();
        assert!(result.is_err());
        assert!(registry.lock().unwrap().is_none());
    }

    #[test]
    fn idle_and_old_cancellation_cannot_poison_the_next_download() {
        let registry = Mutex::new(None);
        request_cancel(&registry, None);
        let first = register(&registry, None).unwrap();
        assert!(check_cancel(&first.cancel).is_ok());
        let old_flag = first.cancel.clone();
        request_cancel(&registry, None);
        assert!(matches!(
            check_cancel(&first.cancel),
            Err(IonError::Cancelled)
        ));
        // Cancellation is a request, not completion: admission stays occupied.
        assert!(register(&registry, None).is_err());
        drop(first);
        let next = register(&registry, None).unwrap();
        old_flag.store(true, Ordering::Release);
        assert!(check_cancel(&next.cancel).is_ok());
    }

    #[test]
    fn download_cancellation_only_targets_its_request() {
        let registry = Mutex::new(None);
        let first = register(&registry, Some("first")).unwrap();
        request_cancel(&registry, Some("other"));
        assert!(check_cancel(&first.cancel).is_ok());
        request_cancel(&registry, Some("first"));
        assert!(matches!(
            check_cancel(&first.cancel),
            Err(IonError::Cancelled)
        ));
        drop(first);
        let next = register(&registry, Some("next")).unwrap();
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
            let _download = register(&registry, None).unwrap();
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
                let _download = register(shared, None).unwrap();
                ready_tx.send(()).unwrap();
                done_rx.recv().unwrap();
            });
            assert!(ready_rx.recv_timeout(Duration::from_millis(20)).is_err());
            assert!(registry.lock().unwrap().is_none());
            drop(lock);
            ready_rx.recv_timeout(Duration::from_secs(60)).unwrap();
            assert!(registry.lock().unwrap().is_some());
            done_tx.send(()).unwrap();
        });
        assert!(registry.lock().unwrap().is_none());
    }

    /// Progress of `example/repo` through `sink`: two files of 100 bytes.
    fn progress_through(sink: &dyn EventSink, request_id: &str, done: u64) {
        let progress = Progress {
            sink,
            request_id: Some(request_id),
            repo_id: "example/repo",
            total_files: 2,
            overall_total: 200,
            overall_done: done,
        };
        progress.emit("example-Q4_K_M.gguf", 1, done, 100);
    }

    #[test]
    fn download_state_reports_the_registered_transfer_and_its_progress() {
        let registry = Mutex::new(None);
        assert_eq!(snapshot_of(&registry), None);
        let download = register(&registry, Some("r1")).unwrap();
        let preparing = snapshot_of(&registry).unwrap();
        assert_eq!(preparing.request_id.as_deref(), Some("r1"));
        assert_eq!(preparing.repo_id, "example/repo");
        assert_eq!(preparing.kind, DownloadKind::Quant);
        assert_eq!(preparing.stage, DownloadStage::Preparing);
        assert_eq!(
            (preparing.overall_bytes_done, preparing.overall_bytes_total),
            (0, 0)
        );
        assert!(!preparing.cancel_requested);

        let inner = RecordingSink::default();
        progress_through(&download.sink(&inner), "r1", 40);
        let transferring = snapshot_of(&registry).unwrap();
        assert_eq!(transferring.stage, DownloadStage::Transferring);
        assert_eq!(transferring.current_file, "example-Q4_K_M.gguf");
        assert_eq!((transferring.file_index, transferring.total_files), (1, 2));
        assert_eq!(
            (transferring.bytes_done, transferring.bytes_total),
            (40, 100)
        );
        assert_eq!(
            (
                transferring.overall_bytes_done,
                transferring.overall_bytes_total
            ),
            (40, 200)
        );
        // The event still reaches the window, unchanged.
        let sent = inner.take();
        assert_eq!(sent.len(), 1);
        assert!(matches!(&sent[0], IonEvent::DownloadProgress(p) if p.overall_bytes_done == 40));
        drop(download);
        assert_eq!(snapshot_of(&registry), None);
    }

    #[test]
    fn a_stray_sink_cannot_write_into_the_next_transfer() {
        let registry = Mutex::new(None);
        let inner = RecordingSink::default();
        let first = register(&registry, Some("r1")).unwrap();
        let stray = first.sink(&inner);
        drop(first);
        let next = register(&registry, Some("r2")).unwrap();
        progress_through(&stray, "r1", 90);
        let snapshot = snapshot_of(&registry).unwrap();
        assert_eq!(snapshot.request_id.as_deref(), Some("r2"));
        assert_eq!(snapshot.stage, DownloadStage::Preparing);
        assert_eq!(snapshot.overall_bytes_done, 0);
        progress_through(&next.sink(&inner), "r2", 10);
        assert_eq!(snapshot_of(&registry).unwrap().overall_bytes_done, 10);
    }

    #[test]
    fn a_download_is_reported_by_what_it_fetches() {
        assert_eq!(DownloadKind::of(true, None), DownloadKind::ModelFolder);
        assert_eq!(
            DownloadKind::of(true, Some("Q4_K_M")),
            DownloadKind::ModelFolder
        );
        assert_eq!(DownloadKind::of(false, Some("Q4_K_M")), DownloadKind::Quant);
        assert_eq!(DownloadKind::of(false, None), DownloadKind::WholeRepo);
        let wire: Vec<String> = [
            DownloadKind::Quant,
            DownloadKind::WholeRepo,
            DownloadKind::ModelFolder,
        ]
        .iter()
        .map(|kind| serde_json::to_string(kind).unwrap())
        .collect();
        assert_eq!(wire, [r#""quant""#, r#""whole_repo""#, r#""model_folder""#]);
    }

    #[test]
    fn the_snapshot_reports_a_cancel_only_for_its_own_transfer() {
        let registry = Mutex::new(None);
        let first = register(&registry, Some("r1")).unwrap();
        request_cancel(&registry, Some("other"));
        assert!(!snapshot_of(&registry).unwrap().cancel_requested);
        request_cancel(&registry, Some("r1"));
        assert!(snapshot_of(&registry).unwrap().cancel_requested);
        drop(first);
        let _next = register(&registry, Some("r2")).unwrap();
        request_cancel(&registry, Some("r1"));
        let snapshot = snapshot_of(&registry).unwrap();
        assert_eq!(snapshot.request_id.as_deref(), Some("r2"));
        assert!(!snapshot.cancel_requested);
    }

    fn tree(entries: &[(&str, u64)]) -> Vec<HfTreeEntry> {
        entries
            .iter()
            .map(|&(path, size)| HfTreeEntry {
                entry_type: "file".into(),
                path: path.into(),
                size: Some(size),
                oid: Some(format!("oid-of-{path}")),
                lfs: None,
                xet_hash: None,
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
    fn manifest_round_trips_and_says_when_it_is_missing_or_bad() {
        let dir = TempDir::new("manifest");
        assert_eq!(Manifest::load(dir.path()).unwrap(), Loaded::Missing);
        let mut m = Manifest::default();
        m.files.insert("README.md".into(), "a1".into());
        m.files.insert(part_key("Q4_K_M/x.gguf"), "b2".into());
        m.save(dir.path()).unwrap();
        assert_eq!(m.files["Q4_K_M/x.gguf.part"], "b2");
        assert_eq!(Manifest::load(dir.path()).unwrap(), Loaded::Found(m));
        assert!(!dir.path().join(MANIFEST_TMP).exists());
        // As 0.2.0 wrote it.
        fs::write(dir.path().join(MANIFEST), r#"{"files":{"a":"1"}}"#).unwrap();
        let Loaded::Found(old) = Manifest::load(dir.path()).unwrap() else {
            panic!("an older manifest was not read");
        };
        assert_eq!((old.files["a"].as_str(), old.checked.len()), ("1", 0));
        for bad in [&b"{not json"[..], b"{\"files\":{\"\xff\":\"1\"}}"] {
            fs::write(dir.path().join(MANIFEST), bad).unwrap();
            let loaded = Manifest::load(dir.path()).unwrap();
            assert!(matches!(loaded, Loaded::Damaged(_)), "{loaded:?}");
        }
        fs::remove_file(dir.path().join(MANIFEST)).unwrap();
        fs::create_dir(dir.path().join(MANIFEST)).unwrap();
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
                let error = match call {
                    0 => hf_api_get(&client, token, &api_url, "fixture/repo", "fixture lookup")
                        .await
                        .unwrap_err(),
                    have => open_from(&client, &url, token, have - 1, "model.gguf")
                        .await
                        .map(|_| ())
                        .unwrap_err(),
                };
                // Each call asks whoami once at most: one that never answers
                // costs its timeout once, no more.
                assert_eq!(
                    asked.lock().unwrap().len(),
                    if asks_whoami { call as usize + 1 } else { 0 },
                    "{status} {whoami} call {call}"
                );
                errors.push(error);
            }
            let asked = asked.lock().unwrap().clone();
            let expected = if asks_whoami {
                vec![Some("Bearer hf_SavedFixture".to_string()); 3]
            } else {
                Vec::new()
            };
            assert_eq!(asked, expected, "{status} {whoami}");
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

    /// ion's server in `phase`, started with `cmd`.
    fn managed(phase: ServerPhase, cmd: &[&str]) -> ManagedModels {
        let cmd: Vec<String> = cmd.iter().map(|word| word.to_string()).collect();
        let (_, exited) = tokio::sync::watch::channel(false);
        let slot = ServerSlot {
            current: Some(crate::state::ServerHandle {
                id: 1,
                pid: Some(1234),
                windows_creation_time: None,
                #[cfg(target_os = "linux")]
                process_pin: None,
                config: serde_json::from_value(serde_json::json!({
                    "model_path": "/m/a.gguf", "host": "127.0.0.1", "port": 8080
                }))
                .unwrap(),
                launch: None,
                model_files: loaded_files(&cmd, None),
                phase,
                stop_error: None,
                kill_tx: None,
                stop_requested: false,
                stop_reason: None,
                exited,
                readiness: Default::default(),
            }),
            ..ServerSlot::default()
        };
        ManagedModels::of(&slot)
    }

    #[test]
    fn presets_and_auto_start_name_a_model_they_load_as_a_draft_or_other_file() {
        let (_dir, root) = crate::paths::root_tests::temp_root("preset-files");
        let models = TempDir::new("preset-files-models");
        let path = |name: &str| models.path().join(name).to_string_lossy().into_owned();
        let store = serde_json::json!({
            "default_id": "a", "presets": [{
                "id": "a", "name": "A", "model_path": path("main.gguf"),
                "host": "127.0.0.1", "port": 8080, "created_at": 0,
                "extra_args": format!(
                    "--alias x -md '{}' --lora-scaled '{}:0.5'",
                    path("draft.gguf"),
                    path("lora.gguf")
                ),
                "advanced": {"mmproj": path("vision.gguf")}
            }]
        });
        let config = root.config_dir().unwrap();
        fs::create_dir_all(&config).unwrap();
        fs::write(config.join("presets.json"), store.to_string()).unwrap();
        let ion = ManagedModels::default();
        let usage = |name: &str| usage_of(&root, &path(name), &ion);
        for name in ["main.gguf", "draft.gguf", "lora.gguf", "vision.gguf"] {
            assert_eq!(
                usage(name),
                ModelUsage {
                    presets: vec![PresetUse {
                        id: "a".into(),
                        name: "A".into(),
                        is_default: true
                    }],
                    ..ModelUsage::default()
                },
                "{name}"
            );
        }
        assert_eq!(usage("other.gguf"), ModelUsage::default());
        let store = serde_json::from_value(store).unwrap();
        for (name, loads) in [
            ("draft.gguf", true),
            ("vision.gguf", true),
            ("other.gguf", false),
        ] {
            let target = path(name);
            assert_eq!(
                autostart_references_model(Some("a"), &store, Path::new(&target)),
                loads,
                "{name}"
            );
        }
    }

    #[test]
    fn a_named_model_is_in_use_by_the_server_that_runs_it_whatever_its_name() {
        let root = TempDir::new("named-model-use");
        let path = |name: &str| root.path().join(name).to_string_lossy().into_owned();
        let (model, other) = (path("a.gguf"), path("other.gguf"));
        for name in ["short", "-m", &format!("--model={other}"), &other] {
            let cmd = ["llama-server", "--model", &model, "--alias", name];
            let ion = managed(ServerPhase::Ready, &cmd);
            let external = [ModelProcess {
                name: "llama-server.exe".into(),
                pid: 5678,
                files: loaded_files(&cmd.map(String::from), None),
            }];
            let none = ManagedModels::default();
            assert!(refuse_serving_model(&model, &ion, &[]).is_err(), "{name}");
            assert!(
                refuse_serving_model(&model, &none, &external).is_err(),
                "{name}"
            );
            assert!(
                refuse_serving_model(&other, &ion, &external).is_ok(),
                "{name}"
            );
        }
    }

    #[test]
    fn settings_that_name_a_file_are_reported_once_and_never_as_a_server() {
        let (_dir, root) = crate::paths::root_tests::temp_root("settings-files");
        let models = TempDir::new("settings-files-models");
        let path = |name: &str| models.path().join(name).to_string_lossy().into_owned();
        let config = root.config_dir().unwrap();
        fs::create_dir_all(&config).unwrap();
        let settings = config.join("settings.json");
        let extra = format!(
            "-md '{0}' --lora '{0},{1}'",
            path("draft.gguf"),
            path("lora.gguf")
        );
        fs::write(
            &settings,
            serde_json::json!({ "extra_args": extra }).to_string(),
        )
        .unwrap();
        let usage = |name: &str| usage_of(&root, &path(name), &ManagedModels::default());
        for name in ["draft.gguf", "lora.gguf"] {
            // A use to acknowledge, never a server that blocks the delete.
            let named = ModelUsage {
                settings_extra_args: true,
                ..ModelUsage::default()
            };
            assert_eq!(usage(name), named, "{name}");
            // The earlier interface words it the same way it always did, once.
            let lines = model_usage_sync(&root, &path(name), &ManagedModels::default()).unwrap();
            assert_eq!(lines.len(), 1, "{name}");
        }
        assert_eq!(usage("other.gguf"), ModelUsage::default());
        // Settings that cannot be read, or hold an open quote, fail no check.
        fs::write(&settings, "{").unwrap();
        assert_eq!(usage("draft.gguf"), ModelUsage::default());
        fs::write(&settings, r#"{"extra_args":"-md 'open"}"#).unwrap();
        assert_eq!(usage("draft.gguf"), ModelUsage::default());
    }

    #[test]
    fn a_server_script_is_known_by_its_place_in_the_command() {
        let server = |name: &str, cmd: &[&str]| {
            let cmd: Vec<String> = cmd.iter().map(|word| word.to_string()).collect();
            is_server_process(name, &cmd)
        };
        for cmd in [
            &[
                "/venv/bin/python",
                "/venv/bin/mlx_lm.server",
                "--model",
                "x",
            ][..],
            &[
                "/venv/bin/python",
                "/venv/bin/mlx_lm",
                "server",
                "--model",
                "x",
            ],
            &["python3", "-u", "-X", "dev", "/venv/bin/mlx_lm.server"],
            &["python3", "-um", "mlx_lm.server"],
            &["python3", "-m", "mlx_lm", "server"],
            // A runner that loads the module into its own process.
            &["python3", "-m", "cProfile", "-m", "mlx_lm.server"],
            &["/venv/bin/mlx_lm.server", "--model", "x"],
            &["/venv/bin/mlx_lm", "server", "--model", "x"],
        ] {
            assert!(server("Python", cmd), "{cmd:?}");
        }
        for (name, cmd) in [
            ("vim", &["vim", "/venv/bin/mlx_lm.server"][..]),
            ("grep", &["grep", "--model", "mlx_lm.server", "x"]),
            ("grep", &["grep", "-r", "mlx_lm.server", "."]),
            ("less", &["less", "mlx_lm", "server"]),
            ("python3", &["python3", "edit.py", "mlx_lm.server"]),
            (
                "python3",
                &["python3", "-m", "pip", "show", "mlx_lm.server"],
            ),
            ("python3", &["python3", "-X", "mlx_lm.server", "edit.py"]),
            ("python3", &["python3", "/venv/bin/mlx_lm", "generate"]),
            ("python3", &["python3", "/venv/bin/mlx_lm.generate"]),
            ("python3", &["python3"]),
            ("python3", &[]),
        ] {
            assert!(!server(name, cmd), "{cmd:?}");
        }
    }

    /// A real process: its command line and working folder are read from the
    /// operating system.
    #[test]
    fn a_running_external_server_protects_a_draft_named_from_its_folder() {
        let root = TempDir::new("external-draft");
        let draft = root.path().join("draft.gguf");
        write_file(&draft, 1);
        write_file(&root.path().join("other.gguf"), 1);
        // A shell under a server's name. It waits for input and never runs
        // the words after its first command.
        #[cfg(windows)]
        let mut cmd = {
            let server = root.path().join("llama-server.exe");
            fs::copy(std::env::var_os("ComSpec").unwrap(), &server).unwrap();
            let mut cmd = std::process::Command::new(server);
            cmd.args(["/d", "/k", "rem"]);
            cmd
        };
        #[cfg(unix)]
        let mut cmd = {
            use std::os::unix::process::CommandExt;
            let mut cmd = std::process::Command::new("/bin/sh");
            cmd.arg0("mlx_lm.server").args(["-c", "read line"]);
            cmd
        };
        // Not while a port test has dropped a listener this child would keep.
        let forking = crate::commands::server::FORKS.blocking_read();
        let mut child = cmd
            .args(["--draft-model", "draft.gguf"])
            // A model name with quotes and spaces, which names no file.
            .args(["--alias", r#"--draft-model=a "b" other.gguf"#])
            .current_dir(root.path())
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        drop(forking);
        // A child may show its parent's command line until it runs its own.
        let deadline = Instant::now() + Duration::from_secs(10);
        let found = loop {
            let mut found = running_model_processes(None);
            found.retain(|process| process.pid == child.id());
            if !found.is_empty() || Instant::now() >= deadline {
                break found;
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        child.kill().unwrap();
        child.wait().unwrap();
        let refused = |path: &Path| {
            refuse_serving_model(&path.to_string_lossy(), &ManagedModels::default(), &found)
                .is_err()
        };
        assert_eq!(found.len(), 1, "the process is seen, once");
        // The system may name the temporary folder by another path.
        assert!(found[0].files[0].is_absolute());
        assert_eq!(
            fs::canonicalize(&found[0].files[0]).unwrap(),
            fs::canonicalize(&draft).unwrap()
        );
        assert!(refused(&draft));
        assert!(!refused(&root.path().join("other.gguf")));
    }

    /// What uses a model reaches the confirmation as typed facts, never as
    /// words to parse: presets by id, name and whether each is the default,
    /// Settings and auto-start as flags, and each server by its kind.
    #[test]
    fn usage_is_typed() {
        let root = TempDir::new("usage-typed");
        let path = root.path().join("a.gguf").to_string_lossy().into_owned();
        let ion = managed(ServerPhase::Ready, &["llama-server", "--model", &path]);
        let external = [ModelProcess {
            name: "llama-server.exe".into(),
            pid: 4120,
            files: vec![path.clone().into()],
        }];
        let serving = serving_model_uses(Path::new(&path), &ion, &external);
        assert_eq!(
            serving,
            [
                ServingUse::Ion,
                ServingUse::External {
                    name: "llama-server.exe".into(),
                    pid: 4120
                }
            ]
        );
        let usage = ModelUsage {
            presets: vec![PresetUse {
                id: "a".into(),
                name: "A".into(),
                is_default: true,
            }],
            settings_extra_args: true,
            autostart: false,
            serving,
            picture_for: Vec::new(),
        };
        assert_eq!(
            serde_json::to_value(&usage).unwrap(),
            serde_json::json!({
                "presets": [{"id": "a", "name": "A", "is_default": true}],
                "settings_extra_args": true,
                "autostart": false,
                "serving": [
                    {"kind": "ion"},
                    {"kind": "external", "name": "llama-server.exe", "pid": 4120}
                ]
            })
        );
        // The earlier interface still words every use, one line each.
        assert_eq!(usage.lines().len(), 4);
    }

    #[test]
    fn serving_models_are_refused_in_every_managed_phase_and_for_external_servers() {
        let root = TempDir::new("serving-model");
        let one = root.path().join("M-00001-of-00002.gguf");
        let two = root.path().join("M-00002-of-00002.gguf");
        let path = one.to_string_lossy().into_owned();
        let draft = root.path().join("draft.gguf");
        let draft = draft.to_string_lossy();
        let cmd = ["llama-server", "--model", &path, "--model-draft", &draft];
        for phase in [
            ServerPhase::Starting,
            ServerPhase::Ready,
            ServerPhase::Stopping,
        ] {
            let ion = managed(phase, &cmd);
            assert!(refuse_serving_model(&two.to_string_lossy(), &ion, &[]).is_err());
            assert!(
                refuse_serving_model(&draft, &ion, &[]).is_err(),
                "{phase:?}"
            );
        }
        let ion = managed(ServerPhase::Stopped, &cmd);
        assert!(refuse_serving_model(&path, &ion, &[]).is_ok());
        assert!(refuse_serving_model(&draft, &ion, &[]).is_ok());
        let external = [ModelProcess {
            name: "llama-server.exe".into(),
            pid: 5678,
            files: loaded_files(&cmd.map(String::from), None),
        }];
        assert!(refuse_serving_model(&draft, &ion, &external).is_err());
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
            files: loaded_files(&bootstrap, None),
        }];
        assert!(refuse_serving_model(&path, &ion, &external).is_err());
        bootstrap[3] = "print('mlx_lm.server')".into();
        assert!(!is_server_process("python", &bootstrap));
        // An engine the v0.1.0 bootstrap started still blocks deleting its model.
        bootstrap[3] = crate::process::MLX_BOOTSTRAP_V0_1_0.into();
        assert!(is_server_process("python", &bootstrap));
        assert_eq!(loaded_files(&bootstrap, None), [Path::new(&path)]);
        // So does one the v0.2.0 bootstrap started, whose message said "Ion".
        bootstrap[3] = crate::process::MLX_BOOTSTRAP_V0_2_0.into();
        assert!(is_server_process("python", &bootstrap));
        let external = [ModelProcess {
            name: "python".into(),
            pid: 6789,
            files: loaded_files(&bootstrap, None),
        }];
        assert!(refuse_serving_model(&path, &ion, &external).is_err());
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
            digest: Some(verify::Digest::GitBlob("same-content".into())),
        };
        let part = with_suffix(&file.local, ".part");
        let mut manifest = Manifest::default();
        let key = part_key(file.repo_path);
        manifest.files.insert(key, "same-content".into());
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
        assert_eq!(file_step(&file, &manifest), FileStep::CheckPart);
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

    /// A chunk that would pass the budget is neither written nor counted, and
    /// a chunk that ends exactly at it is.
    #[tokio::test]
    async fn write_download_stream_never_writes_or_counts_past_its_budget() {
        let root = TempDir::new("budget");
        let part = root.path().join("model.gguf.part");
        let cancel = AtomicBool::new(false);
        for (chunks, budget, written, ok) in [
            (&[&b"abc"[..], b"defgh"][..], 4, &b"abc"[..], false),
            (&[&b"ab"[..], b"cd"][..], 4, b"abcd", true),
            (&[&b"x"[..]][..], 0, b"", false),
        ] {
            let mut out = tokio::fs::File::create(&part).await.unwrap();
            let mut stream =
                futures_util::stream::iter(chunks.iter().map(|c| Ok::<_, io::Error>(c.to_vec())));
            let mut counted = 0;
            let result = write_download_stream(
                &mut stream,
                &mut out,
                &part,
                &cancel,
                Some(budget),
                |bytes| counted += bytes.len(),
            )
            .await;
            drop(out);
            let what = format!("{chunks:?} with a budget of {budget}");
            match result {
                Ok(()) => assert!(ok, "{what}"),
                Err(error) => {
                    assert!(!ok, "{what}: {error}");
                    let code = serde_json::to_value(error).unwrap()["error"]["code"].clone();
                    assert_eq!(code, "upstream.unavailable", "{what}");
                }
            }
            assert_eq!(fs::read(&part).unwrap(), written, "{what}");
            assert_eq!(counted, written.len(), "{what}");
        }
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
    fn a_checked_plan_needs_room_only_for_the_bytes_still_to_fetch() {
        let plan = |size| PlannedFile {
            repo_path: "m.gguf",
            local: PathBuf::from("m.gguf"),
            size,
            oid: Some("new"),
            digest: None,
        };
        use FileStep::*;
        let steps = [Done, Edited, Check, Staged, CheckPart, Resume(3), Fetch];
        let files: Vec<_> = steps.iter().map(|_| plan(Some(10))).collect();
        assert_eq!(bytes_still_needed(&files, &steps).unwrap(), 7 + 10);
        let unknown = bytes_still_needed(&[plan(None)], &[Fetch]).unwrap_err();
        let unknown = unknown.to_string();
        assert!(
            unknown.contains("did not report the size of m.gguf"),
            "{unknown}"
        );
        assert!(all_files_present(&steps[..2]).unwrap());
        assert!(!all_files_present(&steps[..3]).unwrap());
    }

    #[test]
    fn only_a_nonempty_plan_with_every_file_in_place_has_nothing_to_do() {
        assert!(all_files_present(&[FileStep::Done]).unwrap());
        assert!(!all_files_present(&[FileStep::Staged]).unwrap());
        assert!(!all_files_present(&[FileStep::Resume(3)]).unwrap());
        assert!(all_files_present(&[]).is_err());
    }

    #[test]
    fn write_budget_distinguishes_zero_payload_from_unknown_and_overflow() {
        let file = |name: &'static str, size| PlannedFile {
            repo_path: name,
            local: PathBuf::from(name),
            size,
            oid: None,
            digest: None,
        };
        let zero = [file("empty", Some(0))];
        assert_eq!(bytes_still_needed(&zero, &[FileStep::Fetch]).unwrap(), 0);
        let unknown = [file("unknown", None)];
        assert!(bytes_still_needed(&unknown, &[FileStep::Fetch]).is_err());
        assert!(bytes_still_needed(&unknown, &[FileStep::Resume(1)]).is_err());
        assert_eq!(bytes_still_needed(&unknown, &[FileStep::Done]).unwrap(), 0);
        assert_eq!(
            bytes_still_needed(&unknown, &[FileStep::Staged]).unwrap(),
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
        assert!(
            ensure_disk_space(&dir.path().join("missing"), 0, available_space)
                .await
                .is_err()
        );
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
        let error = ensure_disk_space(&alias, u64::MAX, available_space)
            .await
            .unwrap_err()
            .to_string();
        assert!(error.contains("Not enough disk space"), "{error}");
        assert!(
            ensure_disk_space(&dir.path().join("missing"), 1, available_space)
                .await
                .is_err()
        );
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
        let error = ensure_disk_space(&canonical, u64::MAX, available_space)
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
        assert!(
            ensure_disk_space(&root.path().join("missing"), 1, available_space)
                .await
                .is_err()
        );
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 0);
    }

    #[test]
    fn download_outcome_json() {
        for already_present in [false, true] {
            assert_eq!(
                serde_json::to_value(DownloadOutcome::Finished {
                    local_path: "/models/owner__repo".into(),
                    already_present,
                    note: None,
                    picture_file: None,
                })
                .unwrap(),
                serde_json::json!({"status": "finished", "local_path": "/models/owner__repo", "already_present": already_present})
            );
        }
        let noted = DownloadOutcome::Finished {
            local_path: "m".into(),
            already_present: false,
            note: Some("kept".into()),
            picture_file: None,
        };
        assert_eq!(
            serde_json::to_value(noted).unwrap(),
            serde_json::json!({"status": "finished", "local_path": "m", "already_present": false, "note": "kept"})
        );
        assert_eq!(
            serde_json::to_value(DownloadOutcome::Cancelled { note: None }).unwrap(),
            serde_json::json!({"status": "cancelled"})
        );
        let plan = WholeRepoPlan {
            total_files: 3,
            total_bytes: 42,
            revision: "c".repeat(40),
            plan_id: "p".into(),
        };
        let reviewed = serde_json::json!({"total_files": 3, "total_bytes": 42, "revision": "c".repeat(40), "plan_id": "p"});
        let mut first = serde_json::json!({"status": "confirm_all"});
        first
            .as_object_mut()
            .unwrap()
            .extend(reviewed.as_object().unwrap().clone());
        let mut changed = first.clone();
        changed["changed"] = true.into();
        for (flag, expected) in [(false, &first), (true, &changed)] {
            let outcome = DownloadOutcome::ConfirmAll {
                plan: plan.clone(),
                changed: flag,
            };
            assert_eq!(&serde_json::to_value(outcome).unwrap(), expected);
        }
        // The confirming call sends back the plan's fields from the answer.
        let echoed: WholeRepoPlan = serde_json::from_value(changed).unwrap();
        assert_eq!(echoed, plan);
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
            picture_files: None,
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
        assert!(delete_plan::delete_listed_model(
            &models,
            &sneaky.to_string_lossy(),
            &listed,
            "",
            false
        )
        .is_err());
        assert!(root.path().join("outside/victim.gguf").exists());
    }

    /// Work that stalls while it holds the path admission lock, or the
    /// storage mutex (as a read of a settings file on a share that stopped
    /// answering does), makes the delete's plan and the delete report busy
    /// within the path wait, deleting nothing. Once the work returns, both
    /// work again. Isolated: it holds the process-wide storage mutex.
    #[cfg(not(target_os = "macos"))] // macOS lists MLX folders only
    #[test]
    fn a_path_change_held_by_stalled_work_reports_busy_then_recovers() {
        use crate::error::ConflictKind;
        use crate::paths::root_tests::{fixed, isolated, Stalled};
        use std::time::Duration;
        if !isolated(
            "commands::models::tests::a_path_change_held_by_stalled_work_reports_busy_then_recovers",
        ) {
            return;
        }
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let dir = TempDir::new("stalled-path-work");
        let root = fixed(dir.path());
        let config = root.config_dir().unwrap();
        fs::create_dir_all(&config).unwrap();
        let paths = serde_json::json!({
            "models_dir": dir.path().join("models"),
            "venv_path": null, "llama_server_path": null,
            "presets_path": config.join("presets.json"),
            "settings_path": config.join("settings.json"),
        });
        fs::write(config.join("paths.json"), paths.to_string()).unwrap();
        fs::write(config.join("presets.json"), r#"{"presets":[]}"#).unwrap();
        let model = dir.path().join("models").join("a.gguf");
        write_file(&model, 16);
        let path = model.to_string_lossy().into_owned();
        let state = AppState::with_data_root(crate::Extensions::none(), root)
            .with_path_wait(Duration::from_millis(40));
        // An outer bound far above the path wait: a wait without a bound of
        // its own fails here instead of hanging the test.
        fn bounded<T>(
            runtime: &tokio::runtime::Runtime,
            work: impl std::future::Future<Output = T>,
        ) -> T {
            runtime
                .block_on(async { tokio::time::timeout(Duration::from_secs(10), work).await })
                .expect("the command gave up while the stalled work held its lock")
        }

        for held in ["admission", "storage"] {
            let stalled = if held == "admission" {
                let admission = Arc::clone(&state.path_change_lock);
                Stalled::holding(move || admission.blocking_lock_owned())
            } else {
                Stalled::holding(|| crate::paths::storage_mutex().lock().unwrap())
            };
            let error =
                bounded(&runtime, delete_plan(state.clone(), path.clone())).expect_err(held);
            assert_eq!(
                error.conflict_kind(),
                Some(ConflictKind::PathsBusy),
                "{held}"
            );
            let error = bounded(
                &runtime,
                delete_model(
                    state.clone(),
                    path.clone(),
                    String::new(),
                    false,
                    None,
                    None,
                ),
            )
            .expect_err(held);
            assert_eq!(
                error.conflict_kind(),
                Some(ConflictKind::PathsBusy),
                "{held}"
            );
            assert!(model.exists(), "{held}: nothing was deleted");
            stalled.release();
            assert!(model.exists(), "{held}: no delete ran late");
        }

        let plan = runtime
            .block_on(delete_plan(state.clone(), path.clone()))
            .unwrap();
        runtime
            .block_on(delete_model(
                state.clone(),
                path,
                plan.id,
                false,
                Some(plan.review),
                None,
            ))
            .unwrap();
        assert!(!model.exists());
    }

    /// A delete is bound to everything the user reviewed: its files and what
    /// uses the model. The fixtures are GGUF files, which macOS does not list
    /// as models (it lists MLX folders only), so these run elsewhere.
    #[cfg(not(target_os = "macos"))]
    mod review_binding {
        use super::*;

        /// A storage deadline no test reaches.
        fn later() -> std::time::Instant {
            Instant::now() + Duration::from_secs(600)
        }

        /// A data root whose paths.json keeps the models folder, presets and
        /// Settings inside a temporary folder, holding one model, a.gguf.
        fn review_root(tag: &str) -> (TempDir, DataRoot, PathBuf, String) {
            let dir = TempDir::new(tag);
            let root = crate::paths::root_tests::fixed(dir.path());
            let config = root.config_dir().unwrap();
            fs::create_dir_all(&config).unwrap();
            let paths = serde_json::json!({
                "models_dir": dir.path().join("models"),
                "venv_path": null, "llama_server_path": null,
                "presets_path": config.join("presets.json"),
                "settings_path": config.join("settings.json"),
            });
            fs::write(config.join("paths.json"), paths.to_string()).unwrap();
            fs::write(config.join("presets.json"), r#"{"presets":[]}"#).unwrap();
            let model = dir.path().join("models").join("a.gguf");
            write_file(&model, 16);
            let path = model.to_string_lossy().into_owned();
            (dir, root, model, path)
        }

        /// Writes the preset store: one preset `name`, id `id`, loading `model`.
        fn write_preset(root: &DataRoot, id: &str, name: &str, model: &str, default: Option<&str>) {
            write_presets(root, &[(id, name, model)], default);
        }

        /// Writes the preset store: each (id, name, model) in this order.
        fn write_presets(root: &DataRoot, presets: &[(&str, &str, &str)], default: Option<&str>) {
            let presets: Vec<_> = presets
                .iter()
                .map(|(id, name, model)| {
                    serde_json::json!({
                        "id": id, "name": name, "model_path": model,
                        "host": "127.0.0.1", "port": 8080, "created_at": 0
                    })
                })
                .collect();
            let store = serde_json::json!({ "default_id": default, "presets": presets });
            let file = root.config_dir().unwrap().join("presets.json");
            fs::write(file, store.to_string()).unwrap();
        }

        /// The parts a `review_changed` conflict names, or a failure for any other error.
        fn review_changes(error: &IonError) -> serde_json::Value {
            use crate::error::ConflictKind;
            assert_eq!(
                error.conflict_kind(),
                Some(ConflictKind::ReviewChanged),
                "{error:?}"
            );
            serde_json::to_value(error).unwrap()["error"]["details"]["changed"].clone()
        }

        fn delete_reviewed(
            root: &DataRoot,
            path: &str,
            reviewed: &DeletePlan,
            review: Option<&str>,
        ) -> IonResult<()> {
            // A delete is refused while a test's download is registered.
            let _registry = hold_download_registry();
            let ion = ManagedModels::default();
            delete_model_sync(
                root,
                path,
                &ion,
                &reviewed.id,
                review,
                Also::default(),
                later(),
            )
        }

        fn preview(root: &DataRoot, path: &str) -> DeletePlan {
            delete_plan_sync(root, path, &ManagedModels::default(), later()).unwrap()
        }

        /// A preset that starts loading the model after the user reviewed the
        /// delete is caught: nothing is deleted, and the review shown again names
        /// it, under a new token that then deletes.
        #[test]
        fn a_preset_added_after_review_refuses_the_delete_and_keeps_the_file() {
            let (_dir, root, model, path) = review_root("review-preset-added");
            let reviewed = preview(&root, &path);
            assert_eq!(reviewed.usage, ModelUsage::default());
            write_preset(&root, "p", "coding-32k", &path, Some("p"));

            let error =
                delete_reviewed(&root, &path, &reviewed, Some(&reviewed.review)).unwrap_err();
            assert_eq!(review_changes(&error), serde_json::json!(["usage"]));
            assert!(model.exists(), "nothing was deleted");

            let again = preview(&root, &path);
            assert_eq!(
                again.usage.presets,
                [PresetUse {
                    id: "p".into(),
                    name: "coding-32k".into(),
                    is_default: true
                }]
            );
            assert_eq!(again.id, reviewed.id, "the files are the same");
            assert_ne!(again.review, reviewed.review);
            delete_reviewed(&root, &path, &again, Some(&again.review)).unwrap();
            assert!(!model.exists());
        }

        /// Settings' Extra arguments that name the model after the review are
        /// caught too. The delete's plan and the delete read Settings while they
        /// hold the storage mutex, without waiting on it again: the bound below
        /// fails the test instead of hanging it if they did. Isolated, so a
        /// thread stuck holding the storage mutex ends with its own process.
        #[test]
        fn settings_extra_args_named_after_review_refuses_the_delete() {
            if !crate::paths::root_tests::isolated(
                "commands::models::tests::review_binding::settings_extra_args_named_after_review_refuses_the_delete",
            ) {
                return;
            }
            let (done, result) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let (_dir, root, model, path) = review_root("review-settings-added");
                let reviewed = preview(&root, &path);
                let settings = root.config_dir().unwrap().join("settings.json");
                let extra = format!("-md '{path}'");
                fs::write(
                    &settings,
                    serde_json::json!({ "extra_args": extra }).to_string(),
                )
                .unwrap();
                let outcome = delete_reviewed(&root, &path, &reviewed, Some(&reviewed.review));
                let kept = model.exists();
                let again = preview(&root, &path);
                let _ = done.send((outcome, kept, again));
            });
            let (outcome, kept, again) = result.recv_timeout(Duration::from_secs(60)).expect(
                "the plan and the delete read Settings without waiting on the storage mutex they hold",
            );
            assert_eq!(
                review_changes(&outcome.unwrap_err()),
                serde_json::json!(["usage"])
            );
            assert!(kept);
            assert!(again.usage.settings_extra_args);
            assert!(again.usage.presets.is_empty());
        }

        /// Auto-start bound to a preset that loads the model, after the review,
        /// is caught: the binding is one of the uses a delete is bound to.
        #[test]
        fn an_autostart_binding_added_after_review_refuses_the_delete() {
            let (_dir, root, model, path) = review_root("review-autostart-added");
            write_preset(&root, "p", "coding-32k", &path, None);
            let reviewed = preview(&root, &path);
            assert!(!reviewed.usage.autostart);
            assert_eq!(reviewed.usage.presets.len(), 1);

            #[cfg(windows)]
            crate::task::windows::plant_binding(&root, "p");
            #[cfg(target_os = "linux")]
            crate::unix_autostart::plant_binding(&root, "p");

            let error =
                delete_reviewed(&root, &path, &reviewed, Some(&reviewed.review)).unwrap_err();
            assert_eq!(review_changes(&error), serde_json::json!(["usage"]));
            assert!(model.exists());
            let again = preview(&root, &path);
            assert!(again.usage.autostart);
            delete_reviewed(&root, &path, &again, Some(&again.review)).unwrap();
            assert!(!model.exists());
        }

        /// A server serving the model refuses the delete before any file is
        /// touched. One that started after the review is a changed review, so
        /// the confirmation shows it; a caller without a review gets the server's
        /// refusal, as before.
        #[test]
        fn a_server_that_started_after_review_refuses_the_delete() {
            let (_dir, root, model, path) = review_root("review-serving");
            let reviewed = preview(&root, &path);
            let ion = managed(ServerPhase::Ready, &["llama-server", "--model", &path]);
            let delete = |review: Option<&str>| {
                let _registry = hold_download_registry();
                delete_model_sync(
                    &root,
                    &path,
                    &ion,
                    &reviewed.id,
                    review,
                    Also::default(),
                    later(),
                )
                .unwrap_err()
            };
            let error = delete(Some(&reviewed.review));
            assert_eq!(review_changes(&error), serde_json::json!(["usage"]));
            let error = delete(None);
            assert_eq!(error.conflict_kind(), None);
            assert_eq!(
                serde_json::to_value(&error).unwrap()["error"]["code"],
                "conflict"
            );
            assert!(model.exists());
            let served = delete_plan_sync(&root, &path, &ion, later()).unwrap();
            assert_eq!(served.usage.serving, [ServingUse::Ion]);
            let error = delete(Some(&served.review));
            assert_eq!(error.conflict_kind(), None, "the review saw the server");
            assert!(model.exists());
        }

        /// A delete refused because a server runs the model leaves another
        /// model's interrupted update as it is; one that a server does not
        /// stop puts it right first.
        #[test]
        fn a_delete_refused_for_a_server_does_not_settle_an_interrupted_update() {
            let (dir, root, model, path) = review_root("review-serving-update");
            let reviewed = preview(&root, &path);
            let repo = dir.path().join("models").join("repo");
            let first = interrupted_update(&repo);
            let record = repo.join(".ion-llm-update.json");
            let old = with_suffix(&first, ".ion-old");
            let serving = managed(ServerPhase::Ready, &["llama-server", "--model", &path]);
            let delete = |ion: &ManagedModels, review: Option<&str>| {
                let _registry = hold_download_registry();
                delete_model_sync(
                    &root,
                    &path,
                    ion,
                    &reviewed.id,
                    review,
                    Also::default(),
                    later(),
                )
                .unwrap_err()
            };
            for review in [Some(reviewed.review.as_str()), None] {
                delete(&serving, review);
                assert!(record.exists() && old.exists() && !first.exists());
            }
            delete(&ManagedModels::default(), None);
            assert!(!record.exists() && !old.exists() && first.exists());
            assert!(model.exists());
        }

        /// A picture file whose name does not say that it is one is listed, so
        /// it can be deleted. The review says which models may need it, used or
        /// not, and is bound to them; a preset or a server that uses it counts
        /// as for any model; and its model's delete leaves the file.
        #[test]
        fn a_picture_file_is_deleted_only_after_a_review_that_names_its_models() {
            use crate::model_context::picture::fixtures::{model as text, projector};
            let (_dir, root, model, path) = review_root("review-picture-file");
            let write = |name: &str, bytes: Vec<u8>| {
                let file = model.with_file_name(name);
                fs::write(&file, bytes).unwrap();
                file.to_string_lossy().into_owned()
            };
            let first = write("vl-Q4_K_M.gguf", text(8));
            let picture = write("vl-vision-f16.gguf", projector(8));
            let entry = |models: &[ModelEntry], path: &str| {
                let found = models.iter().find(|model| model.path == path).unwrap();
                found.picture_files.clone()
            };
            let listed = list_models_sync(&root).unwrap();
            let offered = entry(&listed, &first).unwrap();
            assert_eq!(offered.guess.as_ref(), Some(&picture));
            assert_eq!(offered.files.len(), 1);
            assert_eq!(entry(&listed, &picture), None);

            let reviewed = preview(&root, &picture);
            assert_eq!(reviewed.usage.picture_for, ["vl-Q4_K_M"]);
            assert_eq!(reviewed.usage.lines().len(), 1);
            assert!(preview(&root, &path).usage.picture_for.is_empty());

            // Another model that may need it, then a preset that uses it.
            write("vl-Q8_0.gguf", text(8));
            let error =
                delete_reviewed(&root, &picture, &reviewed, Some(&reviewed.review)).unwrap_err();
            assert_eq!(review_changes(&error), serde_json::json!(["usage"]));
            let two = preview(&root, &picture);
            assert_eq!(two.usage.picture_for.len(), 2);
            let store = serde_json::json!({"presets": [{
                "id": "p", "name": "Pictures", "model_path": first, "host": "127.0.0.1",
                "port": 8080, "created_at": 0, "advanced": {"mmproj": picture}
            }]});
            let presets = root.config_dir().unwrap().join("presets.json");
            fs::write(presets, store.to_string()).unwrap();
            let error = delete_reviewed(&root, &picture, &two, Some(&two.review)).unwrap_err();
            assert_eq!(review_changes(&error), serde_json::json!(["usage"]));
            let used = preview(&root, &picture);
            assert_eq!(used.usage.presets[0].name, "Pictures");

            let cmd = ["llama-server", "--model", &first, "--mmproj", &picture];
            let ion = managed(ServerPhase::Ready, &cmd);
            let served = delete_plan_sync(&root, &picture, &ion, later()).unwrap();
            assert_eq!(served.usage.serving, [ServingUse::Ion]);
            {
                let _registry = hold_download_registry();
                let (id, review) = (&served.id, Some(served.review.as_str()));
                let error =
                    delete_model_sync(&root, &picture, &ion, id, review, Also::default(), later())
                        .unwrap_err();
                assert_eq!(error.conflict_kind(), None, "the review saw the server");
            }
            assert!(Path::new(&picture).exists());

            // The model's own delete leaves the picture file.
            let alone = preview(&root, &first);
            let removed: Vec<&str> = alone.remove.iter().map(|f| f.path.as_str()).collect();
            assert_eq!(removed, ["vl-Q4_K_M.gguf"]);
            delete_reviewed(&root, &first, &alone, Some(&alone.review)).unwrap();
            assert!(Path::new(&picture).exists());

            // The preset's model is gone; it still names the picture file.
            let orphan = preview(&root, &picture);
            assert_eq!(orphan.usage.presets.len(), 1);
            delete_reviewed(&root, &picture, &orphan, Some(&orphan.review)).unwrap();
            assert!(!Path::new(&picture).exists());
        }

        /// Names are not part of the review: a preset renamed since still deletes.
        #[test]
        fn a_preset_renamed_after_review_still_deletes() {
            let (_dir, root, model, path) = review_root("review-preset-renamed");
            write_preset(&root, "p", "coding-32k", &path, None);
            let reviewed = preview(&root, &path);
            write_preset(&root, "p", "coding-64k", &path, None);
            delete_reviewed(&root, &path, &reviewed, Some(&reviewed.review)).unwrap();
            assert!(!model.exists());
        }

        /// A model file that changed since the review is a typed files change,
        /// with the usage unchanged, and nothing is deleted.
        #[test]
        fn a_file_change_after_review_is_a_typed_files_change() {
            let (_dir, root, model, path) = review_root("review-files-changed");
            let reviewed = preview(&root, &path);
            write_file(&model, 32);
            let error =
                delete_reviewed(&root, &path, &reviewed, Some(&reviewed.review)).unwrap_err();
            assert_eq!(review_changes(&error), serde_json::json!(["files"]));
            assert_eq!(fs::metadata(&model).unwrap().len(), 32);

            // Both parts at once.
            write_preset(&root, "p", "coding-32k", &path, None);
            write_file(&model, 48);
            let error =
                delete_reviewed(&root, &path, &reviewed, Some(&reviewed.review)).unwrap_err();
            assert_eq!(
                review_changes(&error),
                serde_json::json!(["files", "usage"])
            );
            assert!(model.exists());
        }

        /// A delete without a review token, as from a caller of the earlier
        /// interface, fails closed as a changed review, and so does a token for
        /// another plan.
        #[test]
        fn a_delete_without_its_review_is_refused_as_changed() {
            let (_dir, root, model, path) = review_root("review-missing");
            let reviewed = preview(&root, &path);
            let error = delete_reviewed(&root, &path, &reviewed, None).unwrap_err();
            assert_eq!(review_changes(&error), serde_json::json!(["usage"]));
            let error = delete_reviewed(&root, &path, &reviewed, Some("")).unwrap_err();
            assert_eq!(review_changes(&error), serde_json::json!(["usage"]));
            assert!(model.exists());
        }

        /// A preset that loads the model becoming the default after the review
        /// changes what the delete breaks (a fresh start, and auto-start after
        /// its re-bind, load the default), so the delete is refused.
        #[test]
        fn the_default_moving_onto_a_preset_that_loads_it_refuses_the_delete() {
            let (_dir, root, model, path) = review_root("review-default-moved");
            let other = root.config_dir().unwrap().join("other.gguf");
            let other = other.to_string_lossy().into_owned();
            let presets = [
                ("p", "coding-32k", path.as_str()),
                ("q", "chat-8k", other.as_str()),
            ];
            write_presets(&root, &presets, Some("q"));
            let reviewed = preview(&root, &path);
            assert!(!reviewed.usage.presets[0].is_default);
            write_presets(&root, &presets, Some("p"));
            let error =
                delete_reviewed(&root, &path, &reviewed, Some(&reviewed.review)).unwrap_err();
            assert_eq!(review_changes(&error), serde_json::json!(["usage"]));
            assert!(model.exists());
        }

        /// The order of the preset store is not part of the review: presets
        /// saved again in another order still delete.
        #[test]
        fn reordered_presets_keep_the_review() {
            let (_dir, root, model, path) = review_root("review-presets-reordered");
            let one = ("p", "coding-32k", path.as_str());
            let two = ("q", "chat-8k", path.as_str());
            write_presets(&root, &[one, two], Some("q"));
            let reviewed = preview(&root, &path);
            assert_eq!(reviewed.usage.presets.len(), 2);
            write_presets(&root, &[two, one], Some("q"));
            assert_eq!(preview(&root, &path).review, reviewed.review);
            delete_reviewed(&root, &path, &reviewed, Some(&reviewed.review)).unwrap();
            assert!(!model.exists());
        }

        /// With paths set up, a presets file that is gone (removed, or on a
        /// share that is offline) leaves what uses the model unknown: the
        /// preview and the delete both refuse, and the model stays.
        #[test]
        fn a_missing_presets_file_refuses_the_preview_and_the_delete() {
            let (_dir, root, model, path) = review_root("review-presets-missing");
            let reviewed = preview(&root, &path);
            fs::remove_file(root.config_dir().unwrap().join("presets.json")).unwrap();
            assert!(delete_plan_sync(&root, &path, &ManagedModels::default(), later()).is_err());
            assert!(delete_reviewed(&root, &path, &reviewed, Some(&reviewed.review)).is_err());
            assert!(model.exists());
        }

        /// The auto-start lock, path admission and the storage mutex share one
        /// deadline: earlier work that holds the first for most of the path
        /// wait, then admission, gets busy once the path wait is over, not
        /// after a second full wait. Isolated: it holds process-wide locks.
        #[test]
        fn a_delete_waits_one_path_wait_for_all_its_locks() {
            use crate::error::ConflictKind;
            if !crate::paths::root_tests::isolated(
                "commands::models::tests::review_binding::a_delete_waits_one_path_wait_for_all_its_locks",
            ) {
                return;
            }
            // One wait ends near 2 s and two near 3.5 s: the bound lies
            // between them, far from both.
            let wait = Duration::from_secs(2);
            let runtime = tokio::runtime::Runtime::new().unwrap();
            let (_dir, root, model, path) = review_root("review-one-deadline");
            let state =
                AppState::with_data_root(crate::Extensions::none(), root).with_path_wait(wait);
            let reviewed = runtime
                .block_on(delete_plan(state.clone(), path.clone()))
                .unwrap();
            let admission = runtime.block_on(state.path_change_lock.clone().lock_owned());
            let binding =
                runtime.block_on(crate::commands::presets::removal::AUTOSTART_PRESET.lock());
            let holder = std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(1500));
                drop(binding);
            });
            let started = Instant::now();
            let error = runtime
                .block_on(delete_model(
                    state.clone(),
                    path.clone(),
                    reviewed.id.clone(),
                    false,
                    Some(reviewed.review.clone()),
                    None,
                ))
                .unwrap_err();
            let waited = started.elapsed();
            holder.join().unwrap();
            drop(admission);
            assert_eq!(error.conflict_kind(), Some(ConflictKind::PathsBusy));
            assert!(waited < Duration::from_millis(2900), "waited {waited:?}");
            // It waited for the shared deadline, not less.
            assert!(
                waited >= wait - Duration::from_millis(50),
                "waited {waited:?}"
            );
            assert!(model.exists());
        }

        /// An auto-start install or re-bind that holds its lock (as one waiting on
        /// the scheduler does) makes the delete report busy within the path wait,
        /// deleting nothing; once it lets go, the same review deletes. Isolated:
        /// it holds the process-wide auto-start lock.
        #[test]
        fn a_held_autostart_change_makes_the_delete_busy_then_it_deletes() {
            use crate::error::ConflictKind;
            if !crate::paths::root_tests::isolated(
                "commands::models::tests::review_binding::a_held_autostart_change_makes_the_delete_busy_then_it_deletes",
            ) {
                return;
            }
            let runtime = tokio::runtime::Runtime::new().unwrap();
            let (_dir, root, model, path) = review_root("review-autostart-busy");
            let state = AppState::with_data_root(crate::Extensions::none(), root)
                .with_path_wait(Duration::from_millis(40));
            let reviewed = runtime
                .block_on(delete_plan(state.clone(), path.clone()))
                .unwrap();
            let delete = || {
                let work = delete_model(
                    state.clone(),
                    path.clone(),
                    reviewed.id.clone(),
                    false,
                    Some(reviewed.review.clone()),
                    None,
                );
                runtime
                    .block_on(async { tokio::time::timeout(Duration::from_secs(10), work).await })
                    .expect("the delete gave up while the auto-start lock was held")
            };
            let held = runtime.block_on(crate::commands::presets::removal::AUTOSTART_PRESET.lock());
            let error = delete().unwrap_err();
            assert_eq!(error.conflict_kind(), Some(ConflictKind::PathsBusy));
            assert!(model.exists());
            drop(held);
            delete().unwrap();
            assert!(!model.exists());
        }
    }
}
