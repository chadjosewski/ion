use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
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

// ========================================================================
// Helpers
// ========================================================================

pub(crate) fn models_dir() -> HerdResult<PathBuf> {
    let d = dirs::home_dir()
        .ok_or_else(|| HerdError::System("no home directory".into()))?
        .join("models");
    if !d.exists() {
        fs::create_dir_all(&d)?;
    }
    Ok(d)
}

fn target_dir_for(repo_id: &str) -> HerdResult<PathBuf> {
    let safe = repo_id.replace('/', "__");
    Ok(models_dir()?.join(safe))
}

/// Split GGUF shard: "<base>-00001-of-00003.gguf" → Some(("<base>", 1)).
pub(crate) fn split_shard(file_name: &str) -> Option<(&str, u32)> {
    let lower = file_name.to_ascii_lowercase();
    if !lower.ends_with(".gguf") {
        return None;
    }
    let stem = &file_name[..file_name.len() - ".gguf".len()];
    let (left, total) = stem.rsplit_once("-of-")?;
    let (base, idx) = left.rsplit_once('-')?;
    let all_digits = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    if !all_digits(total) || !all_digits(idx) {
        return None;
    }
    Some((base, idx.parse().ok()?))
}

/// True if `quant` appears in `path` as a whole token (case-insensitive), so
/// "Q4_K" does not match "Q4_K_M" and "Q4_0" does not match "IQ4_0".
fn matches_quant(path: &str, quant: &str) -> bool {
    let hay = path.to_ascii_lowercase();
    let needle = quant.to_ascii_lowercase();
    let is_word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    hay.match_indices(&needle).any(|(i, _)| {
        let before_ok = hay[..i].chars().next_back().map_or(true, |c| !is_word(c));
        let after_ok = hay[i + needle.len()..]
            .chars()
            .next()
            .map_or(true, |c| !is_word(c));
        before_ok && after_ok
    })
}

/// Files that accompany weights (README, config, tokenizer …) but are not weights.
fn is_small_metadata(entry: &HfTreeEntry) -> bool {
    const WEIGHT_EXTS: [&str; 5] = [".gguf", ".safetensors", ".bin", ".pt", ".pth"];
    let lower = entry.path.to_ascii_lowercase();
    !WEIGHT_EXTS.iter().any(|ext| lower.ends_with(ext))
        && entry.size.unwrap_or(0) <= 10 * 1024 * 1024
}

/// True if the directory tree still holds a .gguf file.
fn contains_gguf(dir: &Path) -> bool {
    fs::read_dir(dir)
        .map(|rd| {
            rd.flatten().any(|e| {
                let p = e.path();
                if p.is_dir() {
                    contains_gguf(&p)
                } else {
                    p.extension()
                        .and_then(|x| x.to_str())
                        .map_or(false, |x| x.eq_ignore_ascii_case("gguf"))
                }
            })
        })
        .unwrap_or(false)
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

#[tauri::command]
pub fn list_models() -> HerdResult<Vec<LocalModel>> {
    let mut out = ActiveEngine::discover_models(&models_dir()?)?;
    out.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
    Ok(out)
}

#[tauri::command]
pub fn delete_model(path: String) -> HerdResult<()> {
    let target = PathBuf::from(&path);
    let dir = models_dir()?;
    // Safety: only allow deletion inside ~/models
    if !target.starts_with(&dir) {
        return Err(HerdError::System(format!(
            "refusing to delete path outside models dir: {path}"
        )));
    }
    if !target.exists() {
        return Err(HerdError::System(format!("path does not exist: {path}")));
    }

    // MLX models (and whole repo dirs) are directories.
    if target.is_dir() {
        fs::remove_dir_all(&target)?;
        return Ok(());
    }

    // GGUF: a single file, or every shard of a split set.
    let parent = target
        .parent()
        .ok_or_else(|| HerdError::System(format!("no parent directory: {path}")))?
        .to_path_buf();
    let file_name = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_string();
    match split_shard(&file_name) {
        Some((base, _)) => {
            for entry in fs::read_dir(&parent)?.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if matches!(split_shard(&name), Some((b, _)) if b == base) {
                    fs::remove_file(entry.path())?;
                }
            }
        }
        None => fs::remove_file(&target)?,
    }

    // Drop the downloaded repo dir once no weights remain in it.
    if parent != dir
        && parent.starts_with(&dir)
        && !parent.join("config.json").exists()
        && !contains_gguf(&parent)
    {
        fs::remove_dir_all(&parent)?;
    }
    Ok(())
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

#[tauri::command]
pub async fn download_model(
    app: AppHandle,
    repo_id: String,
    quant: Option<String>,
) -> HerdResult<()> {
    let quant = quant
        .map(|q| q.trim().to_string())
        .filter(|q| !q.is_empty());
    let result = do_download(&app, &repo_id, quant.as_deref()).await;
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

/// Download a repo into ~/models/<owner>__<repo>. With `quant`, only .gguf
/// files tagged with that quant (plus small metadata files) are fetched.
async fn do_download(app: &AppHandle, repo_id: &str, quant: Option<&str>) -> HerdResult<()> {
    let token = read_hf_token();
    if token.is_none() {
        return Err(HerdError::Server(
            "Not logged in to Hugging Face. Run `hf auth login` in Terminal first.".into(),
        ));
    }
    let token = token.unwrap();

    let target = target_dir_for(repo_id)?;
    fs::create_dir_all(&target)?;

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

    let files: Vec<&HfTreeEntry> = tree
        .iter()
        .filter(|e| e.entry_type == "file")
        .filter(|e| match quant {
            None => true,
            Some(q) => {
                let lower = e.path.to_ascii_lowercase();
                if lower.ends_with(".gguf") {
                    let file = lower.rsplit('/').next().unwrap_or(&lower);
                    !file.starts_with("mmproj") && matches_quant(&e.path, q)
                } else {
                    is_small_metadata(e)
                }
            }
        })
        .collect();

    if let Some(q) = quant {
        if !files.iter().any(|f| f.path.to_ascii_lowercase().ends_with(".gguf")) {
            return Err(HerdError::Server(format!(
                "No .gguf files matching {q} in {repo_id}"
            )));
        }
    }

    let total_files = files.len();
    let overall_total: u64 = files.iter().filter_map(|f| f.size).sum();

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

    let mut overall_done: u64 = 0;

    for (idx, entry) in files.iter().enumerate() {
        let file_path = &entry.path;
        let file_size_hint = entry.size.unwrap_or(0);
        let local_path = target.join(file_path);

        // Ensure parent dirs exist (repo files can be nested)
        if let Some(parent) = local_path.parent() {
            fs::create_dir_all(parent)?;
        }

        // Resume: if file exists and size matches, skip.
        if local_path.exists() {
            if let Ok(meta) = fs::metadata(&local_path) {
                if meta.len() == file_size_hint && file_size_hint > 0 {
                    overall_done += meta.len();
                    let _ = app.emit(
                        "download://progress",
                        DownloadProgress {
                            repo_id: repo_id.to_string(),
                            current_file: file_path.clone(),
                            file_index: idx + 1,
                            total_files,
                            bytes_done: meta.len(),
                            bytes_total: meta.len(),
                            overall_bytes_done: overall_done,
                            overall_bytes_total: overall_total,
                        },
                    );
                    continue;
                }
            }
        }

        // Fetch the file
        let file_url =
            format!("https://huggingface.co/{repo_id}/resolve/main/{file_path}");
        let resp = stream_client
            .get(&file_url)
            .bearer_auth(&token)
            .send()
            .await
            .map_err(|e| HerdError::Server(format!("file fetch failed: {e}")))?;

        if !resp.status().is_success() {
            return Err(HerdError::Server(format!(
                "failed to fetch {file_path}: status {}",
                resp.status()
            )));
        }

        let actual_total = resp.content_length().unwrap_or(file_size_hint);
        let mut stream = resp.bytes_stream();
        let mut file = tokio::fs::File::create(&local_path).await?;
        let mut file_done: u64 = 0;
        let mut last_emit = Instant::now();

        while let Some(chunk_res) = stream.next().await {
            let chunk = chunk_res
                .map_err(|e| HerdError::Server(format!("stream error: {e}")))?;
            file.write_all(&chunk).await?;
            file_done += chunk.len() as u64;
            overall_done += chunk.len() as u64;

            if last_emit.elapsed() > Duration::from_millis(250) {
                let _ = app.emit(
                    "download://progress",
                    DownloadProgress {
                        repo_id: repo_id.to_string(),
                        current_file: file_path.clone(),
                        file_index: idx + 1,
                        total_files,
                        bytes_done: file_done,
                        bytes_total: actual_total,
                        overall_bytes_done: overall_done,
                        overall_bytes_total: overall_total,
                    },
                );
                last_emit = Instant::now();
            }
        }

        file.flush().await?;

        // Final per-file emit
        let _ = app.emit(
            "download://progress",
            DownloadProgress {
                repo_id: repo_id.to_string(),
                current_file: file_path.clone(),
                file_index: idx + 1,
                total_files,
                bytes_done: file_done,
                bytes_total: actual_total,
                overall_bytes_done: overall_done,
                overall_bytes_total: overall_total,
            },
        );
    }

    let _ = app.emit(
        "download://finished",
        DownloadFinished {
            repo_id: repo_id.to_string(),
            local_path: target.to_string_lossy().into_owned(),
        },
    );
    Ok(())
}
