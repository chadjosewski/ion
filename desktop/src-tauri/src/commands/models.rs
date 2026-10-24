use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::fs;
use std::ops::Deref;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};
use tokio::io::AsyncWriteExt;

use crate::engine::{ActiveEngine, InferenceEngine};
use crate::{HerdError, HerdResult};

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
}

impl ModelEntry {
    pub fn ready(model: LocalModel) -> Self {
        Self {
            model,
            incomplete: None,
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
    /// GGUF quant tags offered for this repo (first is the default). Empty for MLX.
    pub quants: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct HfTreeEntry {
    #[serde(rename = "type")]
    entry_type: String,
    path: String,
    size: Option<u64>,
}

#[derive(Debug, Serialize, Clone)]
pub struct DownloadProgress {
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
    pub repo_id: String,
    pub local_path: String,
}

#[derive(Debug, Serialize, Clone)]
pub struct DownloadErrorEvent {
    pub repo_id: String,
    pub message: String,
}

/// What `download_model` did.
#[derive(Debug, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum DownloadOutcome {
    /// Every selected file is in place under `local_path`.
    Finished { local_path: String },
    /// llama.cpp with no quant filter, which fetches every file in the repo:
    /// nothing was downloaded. Show the size, then call again with `confirm_all`.
    ConfirmAll { total_files: usize, total_bytes: u64 },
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

/// How many folder levels inside a Herd download folder a delete looks at
/// before it keeps that folder.
const CLEANUP_DEPTH: u32 = 4;

/// Free space a download must leave on the disk.
const DISK_HEADROOM: u64 = 1_000_000_000;

/// Reading the mounts can hang on a stuck network or FUSE mount; the space
/// check is skipped then.
const DISK_PROBE_TIMEOUT: Duration = Duration::from_secs(10);

pub(crate) fn models_dir() -> HerdResult<PathBuf> {
    let d = dirs::home_dir()
        .ok_or_else(|| HerdError::System("no home directory".into()))?
        .join("models");
    if !d.exists() {
        // ~/models may be a symlink to another drive; dangling means that drive is not mounted.
        if let Ok(link) = fs::read_link(&d) {
            return Err(HerdError::System(format!(
                "{} points to {}, which does not exist. Is that drive mounted?",
                d.display(),
                link.display()
            )));
        }
        fs::create_dir_all(&d)?;
    }
    Ok(d)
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
pub(crate) fn validate_repo_id(repo_id: &str) -> HerdResult<()> {
    let valid = repo_id
        .split_once('/')
        .is_some_and(|(owner, name)| is_hf_name_part(owner) && is_hf_name_part(name))
        && !repo_id.contains("--")
        && !repo_id.contains("..")
        && !repo_id.ends_with(".git");
    if valid {
        Ok(())
    } else {
        Err(HerdError::Server(format!(
            "Invalid repo id {repo_id:?}. Use owner/name with letters, digits, '-', '_' and '.' \
             (each part starting and ending with a letter or digit, no '..')."
        )))
    }
}

/// True for a folder name Herd's downloads create: `owner__name`.
fn is_herd_repo_dir(name: &str) -> bool {
    name.split_once("__")
        .is_some_and(|(owner, repo)| validate_repo_id(&format!("{owner}/{repo}")).is_ok())
}

fn target_dir_for(models_dir: &Path, repo_id: &str) -> HerdResult<PathBuf> {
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
        let before_ok = before.chars().next_back().map_or(true, |c| !is_word(c));
        let after_ok = hay[i + needle.len()..]
            .chars()
            .next()
            .map_or(true, |c| !is_word(c));
        before_ok && after_ok && !ends_with_ud_prefix(before)
    })
}

/// True if lowercase text ends in an Unsloth Dynamic "ud-" token.
fn ends_with_ud_prefix(before: &str) -> bool {
    before
        .strip_suffix("ud-")
        .is_some_and(|rest| !rest.ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_'))
}

/// Files that accompany weights (README, config, chat template …): not a
/// weight or a partial download of one, and at most METADATA_MAX_BYTES.
fn is_small_metadata(path: &str, size: u64) -> bool {
    let lower = path.to_ascii_lowercase();
    let name = lower.strip_suffix(".part").unwrap_or(&lower);
    !WEIGHT_EXTS.iter().any(|ext| name.ends_with(ext)) && size <= METADATA_MAX_BYTES
}

/// Importance matrices (`*.imatrix`, `imatrix*.dat`) only matter for making
/// quants, never for running one.
fn is_imatrix(file_name_lower: &str) -> bool {
    file_name_lower.ends_with(".imatrix") || file_name_lower.starts_with("imatrix")
}

/// Whether a quant-filtered download fetches this repo file: a .gguf tagged
/// with the quant (vision projectors excluded), or small metadata other than
/// imatrix data.
fn wanted_with_quant(path: &str, size: Option<u64>, quant: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let file = lower.rsplit('/').next().unwrap_or(&lower);
    if lower.ends_with(".gguf") {
        !file.starts_with("mmproj") && matches_quant(path, quant)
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
    let mut msg = format!("No .gguf files matching {quant} in {repo_id}");
    if !quant.to_ascii_lowercase().starts_with("ud-") {
        let ud = format!("UD-{quant}");
        let has_ud = tree.iter().any(|e| {
            e.entry_type == "file"
                && e.path.to_ascii_lowercase().ends_with(".gguf")
                && matches_quant(&e.path, &ud)
        });
        if has_ud {
            msg.push_str(&format!(". Unsloth Dynamic files need the prefix: try {ud}"));
        }
    }
    msg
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
fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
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

fn read_hf_token() -> Option<String> {
    if let Ok(t) = std::env::var("HF_TOKEN") {
        if !t.trim().is_empty() {
            return Some(t.trim().to_string());
        }
    }
    let token_path = dirs::home_dir()?.join(".cache/huggingface/token");
    fs::read_to_string(&token_path)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

// ========================================================================
// Basic model commands
// ========================================================================

/// Every model on disk, largest first, including incomplete ones (see
/// `ModelEntry::incomplete`).
#[tauri::command]
pub fn list_models() -> HerdResult<Vec<ModelEntry>> {
    let mut out = ActiveEngine::discover_all(&models_dir()?)?;
    out.sort_by_key(|m| Reverse(m.size_bytes));
    Ok(out)
}

#[tauri::command]
pub fn delete_model(path: String) -> HerdResult<()> {
    let dir = models_dir()?;
    let listed = ActiveEngine::discover_all(&dir)?;
    delete_listed_model(&dir, &path, &listed)
}

/// Delete `path`, which must be exactly one of the `listed` models found under
/// `models_dir`. A model directory (MLX) is removed whole. A GGUF loses only
/// its own file, or every shard of its split set; the Herd download folder it
/// sat in goes too once nothing but metadata Herd fetched is left there.
pub(crate) fn delete_listed_model(
    models_dir: &Path,
    path: &str,
    listed: &[ModelEntry],
) -> HerdResult<()> {
    if !listed.iter().any(|m| m.path == path) {
        return Err(HerdError::System(format!(
            "refusing to delete {path}: it is not a model in the models dir"
        )));
    }
    let (base, target) = resolve_inside(models_dir, Path::new(path))?;
    if fs::symlink_metadata(&target).is_err() {
        return Err(HerdError::System(format!("path does not exist: {path}")));
    }

    // MLX models are directories; a symlinked one loses only the link.
    if target.is_dir() {
        fs::remove_dir_all(&target)?;
        return Ok(());
    }

    remove_all_or_nothing(&model_files(&target)?)?;
    tidy_download_dir(&base, &target);
    Ok(())
}

/// The canonical models dir and `target` resolved below it. Folder symlinks on
/// the way are followed (~/models may itself link to another drive); the
/// target's own name is kept, so a symlinked model is removed as a link. The
/// target must lie strictly inside the models dir, every step a plain name.
fn resolve_inside(models_dir: &Path, target: &Path) -> HerdResult<(PathBuf, PathBuf)> {
    let refuse = |why: &str| {
        HerdError::System(format!("refusing to delete {}: {why}", target.display()))
    };
    let base = fs::canonicalize(models_dir)?;
    let name = target.file_name().ok_or_else(|| refuse("it has no file name"))?;
    let parent = target
        .parent()
        .ok_or_else(|| refuse("it has no parent folder"))?;
    let parent = fs::canonicalize(parent).map_err(|_| refuse("its folder does not exist"))?;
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

/// The files of the GGUF model at `target`: the file itself, or every shard of
/// its split set in the same folder (same base name and shard count), in
/// shard order.
fn model_files(target: &Path) -> HerdResult<Vec<PathBuf>> {
    let shard = target
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(split_shard);
    let (Some(shard), Some(dir)) = (shard, target.parent()) else {
        return Ok(vec![target.to_path_buf()]);
    };
    let mut shards = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let index = name
            .to_str()
            .and_then(split_shard)
            .filter(|s| s.base == shard.base && s.total == shard.total)
            .map(|s| s.index);
        if let Some(index) = index {
            if !entry.file_type()?.is_dir() {
                shards.push((index, entry.path()));
            }
        }
    }
    shards.sort();
    Ok(shards.into_iter().map(|(_, path)| path).collect())
}

/// Remove every file in `files` or none of them. Each is first renamed to a
/// `.herd-delete` name beside it, which needs the same folder permissions as
/// removing it; when a rename fails, the files already renamed are put back.
fn remove_all_or_nothing(files: &[PathBuf]) -> HerdResult<()> {
    let mut staged: Vec<(&PathBuf, PathBuf)> = Vec::new();
    for file in files {
        let tmp = with_suffix(file, ".herd-delete");
        if let Err(e) = fs::rename(file, &tmp) {
            let mut stuck = Vec::new();
            for (orig, tmp) in staged.iter().rev() {
                if fs::rename(tmp, orig).is_err() {
                    stuck.push(tmp.display().to_string());
                }
            }
            let outcome = if stuck.is_empty() {
                "Nothing was deleted.".to_string()
            } else {
                format!("These could not be renamed back: {}", stuck.join(", "))
            };
            return Err(HerdError::System(format!(
                "could not delete {}: {e}. {outcome}",
                file.display()
            )));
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
        return Err(HerdError::System(format!(
            "deleted {} of {} files; could not remove {}",
            files.len() - failed.len(),
            files.len(),
            failed.join(", ")
        )));
    }
    Ok(())
}

/// After a GGUF delete, tidy the Herd download folder (`owner__name` directly
/// under the models dir) the model sat in: when all that is left there is
/// small metadata Herd fetched with the weights (README.md, .gitattributes,
/// params, template, *.imatrix …), remove those files and the then-empty
/// folders one by one, never recursively. Anything else (a weight, a large or
/// unreadable entry, a symlink) keeps the folder; then only the emptied quant
/// subfolder the model sat in is removed.
fn tidy_download_dir(base: &Path, removed: &Path) {
    let Ok(rel) = removed.strip_prefix(base) else {
        return;
    };
    let Some(Component::Normal(top)) = rel.components().next() else {
        return;
    };
    let repo_dir = base.join(top);
    if repo_dir == removed || !top.to_str().is_some_and(is_herd_repo_dir) {
        return;
    }
    if !fs::symlink_metadata(&repo_dir).is_ok_and(|m| m.is_dir()) {
        return;
    }

    let mut files = Vec::new();
    let mut dirs = Vec::new();
    if collect_leftovers(&repo_dir, CLEANUP_DEPTH, &mut files, &mut dirs) {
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
        let _ = fs::remove_dir(&repo_dir);
    } else if let Some(parent) = removed.parent() {
        if parent != repo_dir && parent.starts_with(&repo_dir) {
            // Succeeds only when the folder is empty.
            let _ = fs::remove_dir(parent);
        }
    }
}

/// Collect what tidying `dir` would remove: small metadata files and the
/// folders (at most `depth` levels down) that hold them. False if anything
/// else is there or an entry cannot be read.
fn collect_leftovers(
    dir: &Path,
    depth: u32,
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
        if meta.is_dir() {
            if depth == 0 || !collect_leftovers(&path, depth - 1, files, dirs) {
                return false;
            }
            dirs.push(path);
        } else if meta.is_file() && is_small_metadata(&entry.file_name().to_string_lossy(), meta.len())
        {
            files.push(path);
        } else {
            return false;
        }
    }
    true
}

#[tauri::command]
pub fn list_model_catalog() -> Vec<CatalogEntry> {
    ActiveEngine::catalog()
}

#[tauri::command]
pub fn check_hf_auth() -> bool {
    read_hf_token().is_some()
}

// ========================================================================
// Download
// ========================================================================

/// Download a repo (see `do_download`). With no quant on llama.cpp the first
/// call only reports the size; pass `confirm_all` to go ahead.
#[tauri::command]
pub async fn download_model(
    app: AppHandle,
    repo_id: String,
    quant: Option<String>,
    confirm_all: Option<bool>,
) -> HerdResult<DownloadOutcome> {
    let quant = quant
        .map(|q| q.trim().to_string())
        .filter(|q| !q.is_empty());
    let result = do_download(&app, &repo_id, quant.as_deref(), confirm_all.unwrap_or(false)).await;
    if let Err(e) = &result {
        let _ = app.emit(
            "download://error",
            DownloadErrorEvent {
                repo_id: repo_id.clone(),
                message: e.to_string(),
            },
        );
    }
    result
}

/// One file of a download: its path in the repo, where it goes and its size
/// from the repo tree.
struct PlannedFile<'a> {
    repo_path: &'a str,
    local: PathBuf,
    size: Option<u64>,
}

/// Download progress across all files, reported as `download://progress`.
struct Progress<'a> {
    app: &'a AppHandle,
    repo_id: &'a str,
    total_files: usize,
    overall_total: u64,
    overall_done: u64,
}

impl Progress<'_> {
    fn emit(&self, file: &str, index: usize, done: u64, total: u64) {
        let _ = self.app.emit(
            "download://progress",
            DownloadProgress {
                repo_id: self.repo_id.to_string(),
                current_file: file.to_string(),
                file_index: index,
                total_files: self.total_files,
                bytes_done: done,
                bytes_total: total,
                overall_bytes_done: self.overall_done,
                overall_bytes_total: self.overall_total,
            },
        );
    }
}

/// Download a repo into ~/models/<owner>__<repo>. With `quant`, only .gguf
/// files tagged with that quant (plus small metadata files) are fetched.
/// Each file is written to `<name>.part` and renamed once its size matches
/// the repo tree, so a cut-off download is never listed as a model; running
/// the download again resumes the `.part`.
async fn do_download(
    app: &AppHandle,
    repo_id: &str,
    quant: Option<&str>,
    confirm_all: bool,
) -> HerdResult<DownloadOutcome> {
    let models = models_dir()?;
    let target = target_dir_for(&models, repo_id)?;

    let token = read_hf_token().ok_or_else(|| {
        HerdError::Server(
            "Not logged in to Hugging Face. Run `hf auth login` in Terminal first.".into(),
        )
    })?;

    // Build reqwest client with a long timeout for the tree listing.
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| HerdError::Server(e.to_string()))?;

    // 1. List repo tree
    let tree_url = format!("https://huggingface.co/api/models/{repo_id}/tree/main?recursive=true");
    let tree_resp = client
        .get(&tree_url)
        .bearer_auth(&token)
        .send()
        .await
        .map_err(|e| HerdError::Server(format!("tree listing failed: {e}")))?;

    if tree_resp.status() == reqwest::StatusCode::UNAUTHORIZED {
        return Err(HerdError::Server(
            "Hugging Face token is invalid or expired. Re-run `hf auth login`.".into(),
        ));
    }
    if tree_resp.status() == reqwest::StatusCode::FORBIDDEN {
        return Err(HerdError::Server(format!(
            "Access denied to {repo_id}. You may need to accept the model license on huggingface.co."
        )));
    }
    if tree_resp.status() == reqwest::StatusCode::NOT_FOUND {
        return Err(HerdError::Server(format!(
            "Repository not found: {repo_id}"
        )));
    }
    if !tree_resp.status().is_success() {
        return Err(HerdError::Server(format!(
            "tree listing failed with status {}",
            tree_resp.status()
        )));
    }

    let tree: Vec<HfTreeEntry> = tree_resp
        .json()
        .await
        .map_err(|e| HerdError::Server(format!("tree parse failed: {e}")))?;

    // 2. Pick the files and where they go
    let selected = select_files(&tree, quant);
    if let Some(q) = quant {
        if !selected.iter().any(|f| f.path.to_ascii_lowercase().ends_with(".gguf")) {
            return Err(HerdError::Server(no_match_message(&tree, repo_id, q)));
        }
    }
    let mut files = Vec::with_capacity(selected.len());
    for entry in selected {
        let local = local_path_for(&target, &entry.path).ok_or_else(|| {
            HerdError::Server(format!("{repo_id} lists an unsafe file path: {}", entry.path))
        })?;
        files.push(PlannedFile {
            repo_path: &entry.path,
            local,
            size: entry.size,
        });
    }

    let total_files = files.len();
    let overall_total: u64 = files.iter().filter_map(|f| f.size).sum();

    // 3. Room on disk, and a confirmation before fetching a whole GGUF repo
    ensure_disk_space(&models, bytes_still_needed(&files)).await?;
    if quant.is_none() && !confirm_all && ActiveEngine::KIND == "llamacpp" {
        return Ok(DownloadOutcome::ConfirmAll {
            total_files,
            total_bytes: overall_total,
        });
    }
    fs::create_dir_all(&target)?;

    let _ = app.emit(
        "download://started",
        serde_json::json!({
            "repo_id": repo_id,
            "total_files": total_files,
            "overall_bytes_total": overall_total,
        }),
    );

    // Use a separate client for the streaming downloads with no timeout
    // (individual files can be tens of GB).
    let stream_client = reqwest::Client::builder()
        .build()
        .map_err(|e| HerdError::Server(e.to_string()))?;

    let mut progress = Progress {
        app,
        repo_id,
        total_files,
        overall_total,
        overall_done: 0,
    };
    for (idx, file) in files.iter().enumerate() {
        fetch_file(&stream_client, &token, repo_id, file, idx + 1, &mut progress).await?;
    }

    let local_path = target.to_string_lossy().into_owned();
    let _ = app.emit(
        "download://finished",
        DownloadFinished {
            repo_id: repo_id.to_string(),
            local_path: local_path.clone(),
        },
    );
    Ok(DownloadOutcome::Finished { local_path })
}

/// Fetch one file into `<name>.part`, continuing a partial one when the server
/// honours the range, check its size against the repo tree, then rename it
/// into place. A file that is already complete is skipped.
async fn fetch_file(
    client: &reqwest::Client,
    token: &str,
    repo_id: &str,
    file: &PlannedFile<'_>,
    index: usize,
    progress: &mut Progress<'_>,
) -> HerdResult<()> {
    // Ensure parent dirs exist (repo files can be nested)
    if let Some(parent) = file.local.parent() {
        fs::create_dir_all(parent)?;
    }
    if let Some(size) = file.size.filter(|&size| file_len(&file.local) == Some(size)) {
        progress.overall_done += size;
        progress.emit(file.repo_path, index, size, size);
        return Ok(());
    }

    let part = with_suffix(&file.local, ".part");
    let mut have = file_len(&part).unwrap_or(0);
    // A partial file longer than the real one is stale: start over.
    if file.size.is_some_and(|size| have > size) {
        fs::remove_file(&part)?;
        have = 0;
    }

    if have > 0 && file.size == Some(have) {
        // Fully downloaded before; only the rename is left.
        progress.overall_done += have;
        progress.emit(file.repo_path, index, have, have);
    } else {
        let url = format!("https://huggingface.co/{repo_id}/resolve/main/{}", file.repo_path);
        let mut resp = request_from(client, &url, token, have).await?;
        if have > 0 && resp.status() == reqwest::StatusCode::RANGE_NOT_SATISFIABLE {
            // The partial file no longer fits the remote one: start over.
            fs::remove_file(&part)?;
            have = 0;
            resp = request_from(client, &url, token, 0).await?;
        }
        if !resp.status().is_success() {
            return Err(HerdError::Server(format!(
                "failed to fetch {}: status {}",
                file.repo_path,
                resp.status()
            )));
        }
        let resumed = have > 0
            && resp.status() == reqwest::StatusCode::PARTIAL_CONTENT
            && resp
                .headers()
                .get(reqwest::header::CONTENT_RANGE)
                .and_then(|v| v.to_str().ok())
                .and_then(content_range_start)
                == Some(have);
        if !resumed {
            // The server sent the whole file.
            have = 0;
        }

        let file_total = file
            .size
            .unwrap_or_else(|| have + resp.content_length().unwrap_or(0));
        let mut out = if resumed {
            tokio::fs::OpenOptions::new().append(true).open(&part).await?
        } else {
            tokio::fs::File::create(&part).await?
        };
        let mut file_done = have;
        progress.overall_done += have;
        let mut stream = resp.bytes_stream();
        let mut last_emit = Instant::now();

        while let Some(chunk_res) = stream.next().await {
            let chunk = chunk_res
                .map_err(|e| HerdError::Server(format!("stream error: {e}")))?;
            out.write_all(&chunk).await?;
            file_done += chunk.len() as u64;
            progress.overall_done += chunk.len() as u64;

            if last_emit.elapsed() > Duration::from_millis(250) {
                progress.emit(file.repo_path, index, file_done, file_total);
                last_emit = Instant::now();
            }
        }

        out.flush().await?;
        out.sync_all().await?;
        // Final per-file emit
        progress.emit(file.repo_path, index, file_done, file_total);
    }

    let got = file_len(&part).unwrap_or(0);
    if let Some(size) = file.size.filter(|&size| size != got) {
        let next = if got > size {
            let _ = fs::remove_file(&part);
            "fetch it again"
        } else {
            "resume it"
        };
        return Err(HerdError::Server(format!(
            "{} came out at {got} bytes but Hugging Face lists {size}. Start the download again to {next}.",
            file.repo_path
        )));
    }
    tokio::fs::rename(&part, &file.local).await?;
    Ok(())
}

/// GET a repo file, from byte `from` on when that is above zero.
async fn request_from(
    client: &reqwest::Client,
    url: &str,
    token: &str,
    from: u64,
) -> HerdResult<reqwest::Response> {
    let mut req = client.get(url).bearer_auth(token);
    if from > 0 {
        req = req.header(reqwest::header::RANGE, format!("bytes={from}-"));
    }
    req.send()
        .await
        .map_err(|e| HerdError::Server(format!("file fetch failed: {e}")))
}

/// First byte of a partial response: "bytes 1000-1999/2000" → 1000.
fn content_range_start(value: &str) -> Option<u64> {
    value.strip_prefix("bytes ")?.split('-').next()?.trim().parse().ok()
}

/// Bytes a download still has to write: complete files count nothing and a
/// `.part` only what it is missing.
fn bytes_still_needed(files: &[PlannedFile]) -> u64 {
    files
        .iter()
        .map(|f| {
            let Some(size) = f.size else {
                return 0;
            };
            if file_len(&f.local) == Some(size) {
                return 0;
            }
            let part = file_len(&with_suffix(&f.local, ".part")).filter(|&p| p <= size);
            size - part.unwrap_or(0)
        })
        .sum()
}

/// Refuse a download that would not fit, with DISK_HEADROOM to spare, on the
/// disk holding the (canonical) models dir. A disk sysinfo does not list, or
/// one it cannot read in time, is not checked.
async fn ensure_disk_space(models_dir: &Path, needed: u64) -> HerdResult<()> {
    if needed == 0 {
        return Ok(());
    }
    let dir = fs::canonicalize(models_dir)?;
    let probe = tokio::task::spawn_blocking(move || {
        let disks = sysinfo::Disks::new_with_refreshed_list();
        let mounts: Vec<(PathBuf, u64)> = disks
            .list()
            .iter()
            .map(|d| (d.mount_point().to_path_buf(), d.available_space()))
            .collect();
        free_space_for(&dir, &mounts).cloned()
    });
    match tokio::time::timeout(DISK_PROBE_TIMEOUT, probe).await {
        Ok(Ok(Some((mount, available)))) => check_room(needed, available, &mount),
        _ => Ok(()),
    }
}

/// The mount holding `path`: the longest mount point it starts with.
fn free_space_for<'a>(path: &Path, mounts: &'a [(PathBuf, u64)]) -> Option<&'a (PathBuf, u64)> {
    mounts
        .iter()
        .filter(|(mount, _)| path.starts_with(mount))
        .max_by_key(|(mount, _)| mount.components().count())
}

fn check_room(needed: u64, available: u64, mount: &Path) -> HerdResult<()> {
    if needed.saturating_add(DISK_HEADROOM) <= available {
        return Ok(());
    }
    Err(HerdError::Server(format!(
        "Not enough disk space: the download needs {} more (plus {} to spare), but {} has only {} free.",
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
                "herd-test-{tag}-{}-{}-{nanos}",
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

    fn tree(entries: &[(&str, u64)]) -> Vec<HfTreeEntry> {
        entries
            .iter()
            .map(|&(path, size)| HfTreeEntry {
                entry_type: "file".into(),
                path: path.into(),
                size: Some(size),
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

    const QWEN3_METADATA: [&str; 5] = [".gitattributes", "README.md", "config.json", "params", "template"];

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
        assert_eq!(msg, "No .gguf files matching Q3_K_L in unsloth/Qwen3-30B-A3B-GGUF");
    }

    #[test]
    fn split_shard_parsing() {
        let s = |name| split_shard(name).map(|s| (s.base, s.index, s.total));
        assert_eq!(s("Model-Q4_K_M-00001-of-00003.gguf"), Some(("Model-Q4_K_M", 1, 3)));
        assert_eq!(s("Llama-3.3-70B-Instruct-Q8_0-00002-of-00002.GGUF"), Some(("Llama-3.3-70B-Instruct-Q8_0", 2, 2)));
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
    fn herd_repo_dirs_are_recognized_by_name() {
        assert!(is_herd_repo_dir("unsloth__Qwen3-30B-A3B-GGUF"));
        assert!(is_herd_repo_dir("bartowski__Llama-3.3-70B-Instruct-GGUF"));
        assert!(!is_herd_repo_dir("flux"));
        assert!(!is_herd_repo_dir("owner__"));
        assert!(!is_herd_repo_dir("__name"));
        assert!(!is_herd_repo_dir("..__x"));
    }

    #[test]
    fn local_paths_stay_inside_the_target() {
        let target = Path::new("models").join("o__r");
        assert_eq!(local_path_for(&target, "a/b.gguf"), Some(target.join("a/b.gguf")));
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
    fn content_range_parsing() {
        assert_eq!(content_range_start("bytes 1000-1999/2000"), Some(1000));
        assert_eq!(content_range_start("bytes 0-0/1"), Some(0));
        assert_eq!(content_range_start("bytes */2000"), None);
        assert_eq!(content_range_start("items 1-2/3"), None);
    }

    #[test]
    fn bytes_still_needed_counts_only_what_is_missing() {
        let dir = TempDir::new("needed");
        let complete = dir.path().join("complete.gguf");
        write_file(&complete, 10);
        let partial = dir.path().join("partial.gguf");
        write_file(&with_suffix(&partial, ".part"), 3);
        let stale = dir.path().join("stale.gguf");
        write_file(&with_suffix(&stale, ".part"), 50);
        let plan = |name: &'static str, local: PathBuf, size: Option<u64>| PlannedFile {
            repo_path: name,
            local,
            size,
        };
        let files = [
            plan("complete.gguf", complete, Some(10)),
            plan("partial.gguf", partial, Some(10)),
            plan("stale.gguf", stale, Some(10)),
            plan("missing.gguf", dir.path().join("missing.gguf"), Some(10)),
            plan("unknown", dir.path().join("unknown"), None),
        ];
        assert_eq!(bytes_still_needed(&files), 7 + 10 + 10);
    }

    #[test]
    fn free_space_comes_from_the_longest_matching_mount() {
        let mounts = vec![
            (PathBuf::from("/"), 100),
            (PathBuf::from("/home"), 50),
            (PathBuf::from("/home/u/data"), 10),
            (PathBuf::from("/home/u/datastore"), 1),
        ];
        let pick = |p: &str| free_space_for(Path::new(p), &mounts).map(|(_, free)| *free);
        assert_eq!(pick("/home/u/models"), Some(50));
        assert_eq!(pick("/home/u/data/models"), Some(10));
        assert_eq!(pick("/home/u/datastorage/models"), Some(50));
        assert_eq!(pick("/srv/models"), Some(100));
        assert_eq!(free_space_for(Path::new("/x"), &[]), None);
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
    }

    #[test]
    fn download_outcome_json() {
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
        };
        assert_eq!(
            serde_json::to_value(&entry).unwrap(),
            serde_json::json!({"name": "m", "path": "/m.gguf", "size_bytes": 1, "incomplete": "missing shard 2 of 2"})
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

    #[test]
    fn leftover_metadata_rules_for_tidying() {
        let dir = TempDir::new("leftovers");
        let repo = dir.path().join("o__r");
        write_file(&repo.join("README.md"), 100);
        write_file(&repo.join("Q4_K_M/params"), 10);
        let (mut files, mut dirs) = (Vec::new(), Vec::new());
        assert!(collect_leftovers(&repo, CLEANUP_DEPTH, &mut files, &mut dirs));
        assert_eq!(files.len(), 2);
        assert_eq!(dirs, [repo.join("Q4_K_M")]);

        // Too deep counts as "keep".
        write_file(&repo.join("a/b/c/d/e/f.md"), 1);
        assert!(!collect_leftovers(&repo, CLEANUP_DEPTH, &mut Vec::new(), &mut Vec::new()));
    }

    /// GGUF deletes run discovery for real, so they need the llama.cpp engine.
    #[cfg(not(target_os = "macos"))]
    mod gguf_delete {
        use super::super::test_dirs::{write_file, TempDir};
        use super::super::*;

        /// Delete as the Models page does: with the path string discovery
        /// listed (paths built here may use other separators on Windows).
        fn delete(models: &Path, path: &Path) -> HerdResult<()> {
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
        fn herd_folder_goes_once_only_metadata_is_left() {
            let dir = TempDir::new("tidy");
            let models = dir.path().join("models");
            let repo = models.join("unsloth__Qwen3-30B-A3B-GGUF");
            for name in ["README.md", ".gitattributes", "params", "template", "config.json"] {
                write_file(&repo.join(name), 10);
            }
            write_file(&repo.join("Qwen3-30B-A3B.imatrix"), 10);
            write_file(&repo.join("Qwen3-30B-A3B-Q4_K_M.gguf"), 8);
            delete(&models, &repo.join("Qwen3-30B-A3B-Q4_K_M.gguf")).unwrap();
            assert!(!repo.exists());
            assert!(models.exists());
        }

        #[test]
        fn herd_folder_stays_while_it_holds_other_data() {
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
                write_file(&quant.join(format!("Qwen3-235B-Q4_K_M-0000{i}-of-00003.gguf")), 4);
            }
            // Same base with another shard count, and another set beside it.
            write_file(&quant.join("Qwen3-235B-Q4_K_M-00001-of-00002.gguf"), 4);
            write_file(&quant.join("Other-00001-of-00001.gguf"), 4);
            write_file(&repo.join("README.md"), 10);

            delete(&models, &quant.join("Qwen3-235B-Q4_K_M-00001-of-00003.gguf")).unwrap();
            let mut left: Vec<String> = fs::read_dir(&quant)
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            left.sort();
            assert_eq!(
                left,
                ["Other-00001-of-00001.gguf", "Qwen3-235B-Q4_K_M-00001-of-00002.gguf"]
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
            delete(&models, &quant.join("GLM-4.5-Air-Q4_K_M-00001-of-00002.gguf")).unwrap();
            assert!(!repo.exists());
        }

        #[test]
        fn emptied_quant_folder_goes_even_when_the_repo_stays() {
            let dir = TempDir::new("quantdir");
            let models = dir.path().join("models");
            let repo = models.join("unsloth__GLM-4.5-Air-GGUF");
            write_file(&repo.join("Q4_K_M/GLM-4.5-Air-Q4_K_M-00001-of-00001.gguf"), 4);
            write_file(&repo.join("Q8_0/GLM-4.5-Air-Q8_0-00001-of-00001.gguf"), 4);
            delete(&models, &repo.join("Q4_K_M/GLM-4.5-Air-Q4_K_M-00001-of-00001.gguf")).unwrap();
            assert!(!repo.join("Q4_K_M").exists());
            assert!(repo.join("Q8_0/GLM-4.5-Air-Q8_0-00001-of-00001.gguf").exists());
        }

        #[test]
        fn incomplete_sets_are_listed_and_deletable() {
            let dir = TempDir::new("incomplete");
            let models = dir.path().join("models");
            let repo = models.join("o__r");
            write_file(&repo.join("M-00002-of-00003.gguf"), 4);
            let listed = ActiveEngine::discover_all(&models).unwrap();
            assert_eq!(listed.len(), 1);
            assert_eq!(listed[0].incomplete.as_deref(), Some("missing shards 1, 3 of 3"));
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
            write_file(&repo.join("M-00002-of-00002.gguf.herd-delete/keep"), 1);
            let err = delete(&models, &repo.join("M-00001-of-00002.gguf"))
                .unwrap_err()
                .to_string();
            assert!(err.contains("M-00002-of-00002.gguf"), "{err}");
            assert!(err.contains("Nothing was deleted"), "{err}");
            assert!(repo.join("M-00001-of-00002.gguf").exists());
            assert!(repo.join("M-00002-of-00002.gguf").exists());
            assert!(!repo.join("M-00001-of-00002.gguf.herd-delete").exists());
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
            fn an_unreadable_subfolder_keeps_the_herd_folder() {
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
