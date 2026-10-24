use std::fs;
use std::path::{Path, PathBuf};
use tokio::process::Command;

use super::InferenceEngine;
use crate::commands::models::{CatalogEntry, LocalModel};
use crate::commands::server::ServerConfig;
use crate::{HerdError, HerdResult};

pub struct Mlx;

/// Shared Python venv created by mac/setup.zsh.
pub fn venv_dir() -> Option<PathBuf> {
    dirs::home_dir().map(|h| h.join("traveller-referee-env"))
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

impl InferenceEngine for Mlx {
    const KIND: &'static str = "mlx";

    fn build_command(config: &ServerConfig) -> HerdResult<Command> {
        let venv_python = venv_dir()
            .ok_or_else(|| HerdError::System("no home directory".into()))?
            .join("bin/python");

        if !venv_python.exists() {
            return Err(HerdError::Server(format!(
                "venv python not found at {}. Run setup first.",
                venv_python.display()
            )));
        }

        let mut cmd = Command::new(&venv_python);
        cmd.args(["-m", "mlx_lm.server"])
            .args(["--model", &config.model_path])
            .args(["--host", &config.host])
            .args(["--port", &config.port.to_string()]);
        Ok(cmd)
    }

    /// MLX models are directories containing a config.json.
    fn discover_models(dir: &Path) -> HerdResult<Vec<LocalModel>> {
        let mut out = Vec::new();
        for entry in fs::read_dir(dir)? {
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
            out.push(LocalModel {
                name,
                path: path.to_string_lossy().into_owned(),
                size_bytes,
            });
        }
        Ok(out)
    }

    fn catalog() -> Vec<CatalogEntry> {
        vec![
            CatalogEntry {
                repo_id: "mlx-community/NVIDIA-Nemotron-3-Super-120B-A12B-5bit".into(),
                display_name: "Nemotron Super 120B".into(),
                size_estimate: "~60 GB".into(),
                description: "Primary target for 128 GB machines. Best quality, largest context.".into(),
                quants: Vec::new(),
            },
            CatalogEntry {
                repo_id: "mlx-community/NVIDIA-Nemotron-3-Nano-30B-A3B-4bit".into(),
                display_name: "Nemotron Nano 30B".into(),
                size_estimate: "~18 GB".into(),
                description: "Fast reasoning model. Good for quick iterations.".into(),
                quants: Vec::new(),
            },
            CatalogEntry {
                repo_id: "mlx-community/Llama-3.3-70B-Instruct-4bit".into(),
                display_name: "Llama 3.3 70B Instruct".into(),
                size_estimate: "~40 GB".into(),
                description: "Broad instruction following, excellent general model.".into(),
                quants: Vec::new(),
            },
            CatalogEntry {
                repo_id: "mlx-community/Qwen2.5-14B-Instruct-4bit".into(),
                display_name: "Qwen 2.5 14B Instruct".into(),
                size_estimate: "~8 GB".into(),
                description: "Fast, high-quality mid-size model.".into(),
                quants: Vec::new(),
            },
            CatalogEntry {
                repo_id: "mlx-community/Qwen2.5-Coder-14B-Instruct-4bit".into(),
                display_name: "Qwen 2.5 Coder 14B".into(),
                size_estimate: "~8 GB".into(),
                description: "Code-specialized 14B model from Qwen (Nov 2024).".into(),
                quants: Vec::new(),
            },
            CatalogEntry {
                repo_id: "mlx-community/Mistral-7B-Instruct-v0.3-4bit".into(),
                display_name: "Mistral 7B Instruct".into(),
                size_estimate: "~4 GB".into(),
                description: "Lowest latency, smallest memory footprint.".into(),
                quants: Vec::new(),
            },
            CatalogEntry {
                repo_id: "mlx-community/Meta-Llama-3.1-8B-Instruct-4bit".into(),
                display_name: "Llama 3.1 8B Instruct".into(),
                size_estimate: "~5 GB".into(),
                description: "Fast 8B model, widely compatible.".into(),
                quants: Vec::new(),
            },
        ]
    }

    fn readiness_path() -> &'static str {
        "/v1/models"
    }
}
