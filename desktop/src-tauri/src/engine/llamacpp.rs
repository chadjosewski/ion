use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use tokio::process::Command;

use super::InferenceEngine;
use crate::commands::models::{split_shard, CatalogEntry, LocalModel};
use crate::commands::server::ServerConfig;
use crate::commands::settings;
use crate::{HerdError, HerdResult};

pub struct LlamaCpp;

const SERVER_EXE: &str = if cfg!(windows) {
    "llama-server.exe"
} else {
    "llama-server"
};

/// Locate the llama-server binary. Order: explicit setting, PATH, a
/// Linux-AMD/llama.cpp build tree above the executable or cwd, then ~/llama.cpp.
pub fn find_llama_server(configured: Option<&str>) -> Option<PathBuf> {
    if let Some(p) = configured.map(str::trim).filter(|s| !s.is_empty()) {
        let p = PathBuf::from(p);
        if p.is_file() {
            return Some(p);
        }
    }

    if let Some(paths) = env::var_os("PATH") {
        for dir in env::split_paths(&paths) {
            let candidate = dir.join(SERVER_EXE);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    let mut roots: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = env::current_exe() {
        roots.extend(exe.ancestors().map(Path::to_path_buf));
    }
    if let Ok(cwd) = env::current_dir() {
        roots.extend(cwd.ancestors().map(Path::to_path_buf));
    }
    if let Some(home) = dirs::home_dir() {
        roots.push(home.join("Llama-Manager"));
    }
    for root in &roots {
        let candidate = root.join("Linux-AMD/llama.cpp/build/bin").join(SERVER_EXE);
        if candidate.is_file() {
            return Some(candidate);
        }
    }

    let candidate = dirs::home_dir()?.join("llama.cpp/build/bin").join(SERVER_EXE);
    if candidate.is_file() {
        Some(candidate)
    } else {
        None
    }
}

/// How deep to look below ~/models (repo dir → quant subfolder → file).
const SCAN_DEPTH: u32 = 3;

fn is_gguf(path: &Path) -> bool {
    path.is_file()
        && path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("gguf"))
            .unwrap_or(false)
}

fn collect_gguf(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return,
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if depth > 0 {
                collect_gguf(&path, depth - 1, out);
            }
        } else if is_gguf(&path) {
            out.push(path);
        }
    }
}

fn catalog_entry(repo_id: &str, name: &str, size: &str, desc: &str, quants: &[&str]) -> CatalogEntry {
    CatalogEntry {
        repo_id: repo_id.into(),
        display_name: name.into(),
        size_estimate: size.into(),
        description: desc.into(),
        quants: quants.iter().map(|q| q.to_string()).collect(),
    }
}

impl InferenceEngine for LlamaCpp {
    const KIND: &'static str = "llamacpp";

    fn build_command(config: &ServerConfig) -> HerdResult<Command> {
        let settings = settings::get_settings().unwrap_or_default();

        let configured = settings
            .llama_server_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if let Some(path) = configured {
            if !Path::new(path).is_file() {
                return Err(HerdError::Server(format!(
                    "llama-server not found at {path} (set in Settings)."
                )));
            }
        }
        let bin = find_llama_server(configured).ok_or_else(|| {
            HerdError::Server(
                "llama-server not found. Build it via Linux-AMD/llama-manager.sh → setup, \
                 or set its path in Settings."
                    .into(),
            )
        })?;

        let mut cmd = Command::new(&bin);
        cmd.args(["--model", &config.model_path])
            .args(["--host", &config.host])
            .args(["--port", &config.port.to_string()]);

        // Per-launch values win; Settings supply the defaults.
        if let Some(ctx) = config.ctx_size.or(settings.ctx_size) {
            cmd.args(["--ctx-size", &ctx.to_string()]);
        }
        if let Some(ngl) = config.n_gpu_layers.or(settings.n_gpu_layers) {
            cmd.args(["--n-gpu-layers", &ngl.to_string()]);
        }
        if let Some(threads) = config.threads.or(settings.threads) {
            cmd.args(["--threads", &threads.to_string()]);
        }
        let extra = config
            .extra_args
            .clone()
            .filter(|s| !s.trim().is_empty())
            .or(settings.extra_args);
        if let Some(extra) = extra {
            cmd.args(extra.split_whitespace());
        }

        // RADV (Mesa) is the Vulkan driver the Linux-AMD build is tuned for.
        cmd.env("AMD_VULKAN_ICD", "RADV");
        Ok(cmd)
    }

    /// GGUF models are .gguf files anywhere up to SCAN_DEPTH below the models
    /// dir. Split sets (`-00001-of-0000N.gguf`) count as one model whose path
    /// is the first shard and whose size is the sum of all shards. Vision
    /// projector files (mmproj*) are skipped.
    fn discover_models(dir: &Path) -> HerdResult<Vec<LocalModel>> {
        let mut files = Vec::new();
        collect_gguf(dir, SCAN_DEPTH, &mut files);

        let mut out = Vec::new();
        // (dir, base name) → (first shard, total size)
        let mut splits: BTreeMap<(PathBuf, String), (Option<PathBuf>, u64)> = BTreeMap::new();

        for path in files {
            let file_name = match path.file_name().and_then(|n| n.to_str()) {
                Some(n) => n.to_string(),
                None => continue,
            };
            if file_name.to_ascii_lowercase().starts_with("mmproj") {
                continue;
            }
            let size = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            match split_shard(&file_name) {
                Some((base, idx)) => {
                    let parent = path.parent().map(Path::to_path_buf).unwrap_or_default();
                    let slot = splits
                        .entry((parent, base.to_string()))
                        .or_insert((None, 0));
                    slot.1 += size;
                    if idx == 1 {
                        slot.0 = Some(path.clone());
                    }
                }
                None => {
                    let name = path
                        .file_stem()
                        .and_then(|n| n.to_str())
                        .unwrap_or("unknown")
                        .to_string();
                    out.push(LocalModel {
                        name,
                        path: path.to_string_lossy().into_owned(),
                        size_bytes: size,
                    });
                }
            }
        }

        // A split set without its first shard is incomplete and cannot be loaded.
        for ((_, base), (first, size)) in splits {
            if let Some(first) = first {
                out.push(LocalModel {
                    name: base,
                    path: first.to_string_lossy().into_owned(),
                    size_bytes: size,
                });
            }
        }
        Ok(out)
    }

    fn catalog() -> Vec<CatalogEntry> {
        vec![
            catalog_entry(
                "ggml-org/gpt-oss-120b-GGUF",
                "gpt-oss 120B",
                "~63 GB",
                "Primary target for 128 GB unified memory. Strong reasoning, MoE speed.",
                &["mxfp4"],
            ),
            catalog_entry(
                "bartowski/Llama-3.3-70B-Instruct-GGUF",
                "Llama 3.3 70B Instruct",
                "~43 GB (Q4_K_M)",
                "Broad instruction following, excellent general model.",
                &["Q4_K_M", "Q5_K_M", "Q6_K", "Q8_0"],
            ),
            catalog_entry(
                "unsloth/Qwen3-30B-A3B-GGUF",
                "Qwen3 30B A3B",
                "~19 GB (Q4_K_M)",
                "Fast MoE reasoning model. Good for quick iterations.",
                &["Q4_K_M", "Q6_K", "Q8_0"],
            ),
            catalog_entry(
                "ggml-org/gpt-oss-20b-GGUF",
                "gpt-oss 20B",
                "~12 GB",
                "Small sibling of gpt-oss 120B. Low latency.",
                &["mxfp4"],
            ),
            catalog_entry(
                "bartowski/Qwen2.5-Coder-14B-Instruct-GGUF",
                "Qwen 2.5 Coder 14B",
                "~9 GB (Q4_K_M)",
                "Best local model for code tasks.",
                &["Q4_K_M", "Q6_K", "Q8_0"],
            ),
            catalog_entry(
                "bartowski/Meta-Llama-3.1-8B-Instruct-GGUF",
                "Llama 3.1 8B Instruct",
                "~5 GB (Q4_K_M)",
                "Fast 8B model, widely compatible. Smallest memory footprint.",
                &["Q4_K_M", "Q8_0"],
            ),
        ]
    }

    fn readiness_path() -> &'static str {
        "/health"
    }
}
