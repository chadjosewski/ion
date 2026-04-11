use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};
use tokio::io::AsyncWriteExt;

use crate::{HerdError, HerdResult};

// ========================================================================
// Types
// ========================================================================

#[derive(Debug, Serialize)]
pub struct MlxModel {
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

fn models_dir() -> HerdResult<PathBuf> {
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

fn dir_size(path: &Path) -> u64 {
    let mut total: u64 = 0;
    if let Ok(entries) = fs::read_dir(path) {
        for entry in entries.flatten() {
            let p = entry.path();
            if let Ok(meta) = fs::metadata(&p) {
                if meta.is_file() {
                    total += meta.len();
                } else if meta.is_dir() {
                    total += dir_size(&p);
                }
            }
        }
    }
    total
}

// ========================================================================
// Basic model commands
// ========================================================================

#[tauri::command]
pub fn list_mlx_models() -> HerdResult<Vec<MlxModel>> {
    let dir = models_dir()?;
    let mut out = Vec::new();
    for entry in fs::read_dir(&dir)? {
        let entry = entry?;
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        if !path.join("config.json").exists() {
            continue;
        }
        let size_bytes = dir_size(&path);
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("unknown")
            .to_string();
        out.push(MlxModel {
            name,
            path: path.to_string_lossy().into_owned(),
            size_bytes,
        });
    }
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
    fs::remove_dir_all(&target)?;
    Ok(())
}

#[tauri::command]
pub fn list_model_catalog() -> Vec<CatalogEntry> {
    vec![
        CatalogEntry {
            repo_id: "mlx-community/NVIDIA-Nemotron-3-Super-120B-A12B-5bit".into(),
            display_name: "Nemotron Super 120B".into(),
            size_estimate: "~60 GB".into(),
            description: "Primary target for 128 GB machines. Best quality, largest context.".into(),
        },
        CatalogEntry {
            repo_id: "mlx-community/NVIDIA-Nemotron-3-Nano-30B-A3B-4bit".into(),
            display_name: "Nemotron Nano 30B".into(),
            size_estimate: "~18 GB".into(),
            description: "Fast reasoning model. Good for quick iterations.".into(),
        },
        CatalogEntry {
            repo_id: "mlx-community/Llama-3.3-70B-Instruct-4bit".into(),
            display_name: "Llama 3.3 70B Instruct".into(),
            size_estimate: "~40 GB".into(),
            description: "Broad instruction following, excellent general model.".into(),
        },
        CatalogEntry {
            repo_id: "mlx-community/Qwen2.5-14B-Instruct-4bit".into(),
            display_name: "Qwen 2.5 14B Instruct".into(),
            size_estimate: "~8 GB".into(),
            description: "Fast, high-quality mid-size model.".into(),
        },
        CatalogEntry {
            repo_id: "mlx-community/Qwen2.5-Coder-14B-Instruct-4bit".into(),
            display_name: "Qwen 2.5 Coder 14B".into(),
            size_estimate: "~8 GB".into(),
            description: "Best local model for code tasks.".into(),
        },
        CatalogEntry {
            repo_id: "mlx-community/Mistral-7B-Instruct-v0.3-4bit".into(),
            display_name: "Mistral 7B Instruct".into(),
            size_estimate: "~4 GB".into(),
            description: "Lowest latency, smallest memory footprint.".into(),
        },
        CatalogEntry {
            repo_id: "mlx-community/Meta-Llama-3.1-8B-Instruct-4bit".into(),
            display_name: "Llama 3.1 8B Instruct".into(),
            size_estimate: "~5 GB".into(),
            description: "Fast 8B model, widely compatible.".into(),
        },
    ]
}

#[tauri::command]
pub fn check_hf_auth() -> bool {
    read_hf_token().is_some()
}

// ========================================================================
// Download
// ========================================================================

#[tauri::command]
pub async fn download_model(app: AppHandle, repo_id: String) -> HerdResult<()> {
    let result = do_download(&app, &repo_id).await;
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

async fn do_download(app: &AppHandle, repo_id: &str) -> HerdResult<()> {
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

    let files: Vec<&HfTreeEntry> = tree.iter().filter(|e| e.entry_type == "file").collect();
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
