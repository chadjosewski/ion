//! Inference engine abstraction.
//!
//! Each backend implements `InferenceEngine`. The engine is fixed per target OS:
//! MLX (`mlx_lm.server`) on macOS, llama.cpp (`llama-server`) everywhere else.

use std::path::Path;
use tokio::process::Command;

use crate::commands::models::{CatalogEntry, LocalModel, ModelEntry};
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

    /// Every model on disk: the runnable ones plus any that cannot be loaded
    /// yet (e.g. a split GGUF set missing shards), so those can be deleted.
    fn discover_all(dir: &Path) -> HerdResult<Vec<ModelEntry>> {
        Ok(Self::discover_models(dir)?
            .into_iter()
            .map(ModelEntry::ready)
            .collect())
    }

    /// Recommended models offered in the download panel.
    fn catalog() -> Vec<CatalogEntry>;

    /// HTTP path that answers 2xx once the model is loaded and serving.
    fn readiness_path() -> &'static str;
}

#[cfg(target_os = "macos")]
pub type ActiveEngine = mlx::Mlx;

#[cfg(not(target_os = "macos"))]
pub type ActiveEngine = llamacpp::LlamaCpp;
