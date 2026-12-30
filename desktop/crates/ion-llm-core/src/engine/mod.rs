//! Inference engine abstraction.
//!
//! Each backend implements `InferenceEngine`. The engine is fixed per target OS:
//! MLX (`mlx_lm.server`) on macOS, llama.cpp (`llama-server`) everywhere else.

use std::path::Path;

use crate::commands::models::{CatalogEntry, LocalModel, ModelEntry};
use crate::commands::server::ServerConfig;
use crate::IonResult;
use launch::{ResolveOptions, Resolved};

pub mod advanced;
pub(crate) mod arguments;
pub(crate) mod context_pool;
pub mod devices;
pub mod draft_vocab;
pub(crate) mod launch;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
// only MLX's resolve splits its Extra arguments
pub(crate) mod mlx_options;
pub(crate) mod model_name;
pub(crate) mod moe;
pub mod option_grammar;
pub(crate) mod origins;
pub(crate) mod picture_file;
pub(crate) mod repeated_text;
pub(crate) mod risky_options;
pub(crate) mod thinking;

#[cfg(not(target_os = "macos"))]
pub mod llamacpp;
#[cfg(target_os = "macos")]
pub mod mlx;

pub(crate) trait InferenceEngine {
    /// Stable identifier exposed to the frontend ("mlx" | "llamacpp").
    const KIND: &'static str;

    /// The server launch: the program, its arguments grouped by source, the
    /// environment, and lines for the server log on how it came about (e.g.
    /// which binary was picked and what was passed over). `launch::assemble`
    /// turns it into the command; stdio is set by the caller.
    fn resolve_launch(config: &ServerConfig, options: ResolveOptions) -> IonResult<Resolved>;

    /// Find runnable models under the models directory.
    fn discover_models(dir: &Path) -> IonResult<Vec<LocalModel>>;

    /// Every model on disk: the runnable ones plus any that cannot be loaded
    /// yet (e.g. a split GGUF set missing shards), so those can be deleted.
    fn discover_all(dir: &Path) -> IonResult<Vec<ModelEntry>> {
        Ok(Self::discover_models(dir)?
            .into_iter()
            .map(ModelEntry::ready)
            .collect())
    }

    /// Recommended models offered in the download panel.
    fn catalog() -> Vec<CatalogEntry>;

    /// How ion decides the model is loaded and serving.
    fn readiness() -> Readiness;
}

/// How an engine proves it is ready to serve.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Readiness {
    /// `GET` this path answers 2xx.
    #[cfg_attr(target_os = "macos", allow(dead_code))] // only llama-server uses it
    Get(&'static str),
    /// A one-token completion succeeds; `/health` answering 503 means the
    /// engine can no longer serve.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))] // only MLX uses it
    Completion,
}

#[cfg(target_os = "macos")]
pub type ActiveEngine = mlx::Mlx;

#[cfg(not(target_os = "macos"))]
pub type ActiveEngine = llamacpp::LlamaCpp;
