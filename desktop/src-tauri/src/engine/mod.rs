//! Inference engine abstraction.
//!
//! Each backend implements `InferenceEngine`. The engine is fixed per target OS:
//! MLX (`mlx_lm.server`) on macOS, llama.cpp (`llama-server`) everywhere else.

use std::path::Path;
use tokio::process::Command;

use crate::commands::models::{CatalogEntry, LocalModel};
use crate::commands::server::ServerConfig;
use crate::HerdResult;

#[cfg(not(target_os = "macos"))]
pub mod llamacpp;
#[cfg(target_os = "macos")]
pub mod mlx;

pub trait InferenceEngine {
    /// Stable identifier exposed to the frontend ("mlx" | "llamacpp").
    const KIND: &'static str;

    /// Build the server command (program, args, env). Stdio is set by the caller.
    fn build_command(config: &ServerConfig) -> HerdResult<Command>;

    /// Find runnable models under the models directory.
    fn discover_models(dir: &Path) -> HerdResult<Vec<LocalModel>>;

    /// Recommended models offered in the download panel.
    fn catalog() -> Vec<CatalogEntry>;

    /// HTTP path that answers 2xx once the model is loaded and serving.
    fn readiness_path() -> &'static str;
}

#[cfg(target_os = "macos")]
pub type ActiveEngine = mlx::Mlx;

#[cfg(not(target_os = "macos"))]
pub type ActiveEngine = llamacpp::LlamaCpp;
