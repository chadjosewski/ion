use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use tokio::process::Command;

use super::InferenceEngine;
use crate::commands::models::{CatalogEntry, LocalModel};
use crate::commands::server::ServerConfig;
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

fn is_gguf(path: &Path) -> bool {
    path.is_file()
        && path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("gguf"))
            .unwrap_or(false)
}

fn push_gguf(out: &mut Vec<LocalModel>, path: &Path) {
    let size_bytes = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let name = path
        .file_stem()
        .and_then(|n| n.to_str())
        .unwrap_or("unknown")
        .to_string();
    out.push(LocalModel {
        name,
        path: path.to_string_lossy().into_owned(),
        size_bytes,
    });
}

impl InferenceEngine for LlamaCpp {
    const KIND: &'static str = "llamacpp";

    fn build_command(config: &ServerConfig) -> HerdResult<Command> {
        let bin = find_llama_server(None).ok_or_else(|| {
            HerdError::Server(
                "llama-server not found. Build it via Linux-AMD/llama-manager.sh → setup, \
                 or put it on PATH."
                    .into(),
            )
        })?;

        let mut cmd = Command::new(&bin);
        cmd.args(["--model", &config.model_path])
            .args(["--host", &config.host])
            .args(["--port", &config.port.to_string()]);
        Ok(cmd)
    }

    /// GGUF models are loose .gguf files in the models dir, or .gguf files one
    /// level down inside a repo directory.
    fn discover_models(dir: &Path) -> HerdResult<Vec<LocalModel>> {
        let mut out = Vec::new();
        for entry in fs::read_dir(dir)? {
            let path = entry?.path();
            if is_gguf(&path) {
                push_gguf(&mut out, &path);
            } else if path.is_dir() {
                for sub in fs::read_dir(&path)?.flatten() {
                    let sub_path = sub.path();
                    if is_gguf(&sub_path) {
                        push_gguf(&mut out, &sub_path);
                    }
                }
            }
        }
        Ok(out)
    }

    fn catalog() -> Vec<CatalogEntry> {
        Vec::new()
    }

    fn readiness_path() -> &'static str {
        "/health"
    }
}
