use std::fs;
use std::path::{Path, PathBuf};

use super::launch::{inherited_env, ArgGroup, KeyPlan, ProposalRule, ResolveOptions, Resolved};
use super::{InferenceEngine, Readiness};
use crate::commands::models::{CatalogEntry, LocalModel};
use crate::commands::server::ServerConfig;
use crate::launch_policy::Provenance;
use crate::{HerdError, HerdResult};

pub struct Mlx;

/// A configured environment fails closed; without one, preserve mac/setup.zsh's path.
pub fn try_venv_dir() -> HerdResult<Option<PathBuf>> {
    let configured = crate::paths::configured()?.and_then(|paths| paths.venv_path);
    resolve_venv_dir(configured.map(PathBuf::from), dirs::home_dir())
}

/// The Python environment's `bin/python`, which must exist.
#[cfg(target_os = "macos")]
pub(crate) fn venv_python() -> HerdResult<PathBuf> {
    let venv_python = try_venv_dir()?
        .ok_or_else(|| HerdError::System("no home directory".into()))?
        .join("bin/python");

    if !venv_python.exists() {
        return Err(HerdError::Server(format!(
            "venv python not found at {}. Run setup first.",
            venv_python.display()
        )));
    }
    Ok(venv_python)
}

fn resolve_venv_dir(
    configured: Option<PathBuf>,
    home: Option<PathBuf>,
) -> HerdResult<Option<PathBuf>> {
    if let Some(dir) = configured {
        if !dir.is_absolute() || !dir.is_dir() || !dir.join("bin/python").is_file() {
            return Err(HerdError::System(format!(
                "configured Python environment is unavailable or has no bin/python: {}. Check its path in Settings; no default environment was used.", dir.display()
            )));
        }
        fs::read_dir(&dir).map_err(|e| {
            HerdError::System(format!(
                "configured Python environment cannot be read: {} ({e})",
                dir.display()
            ))
        })?;
        return Ok(Some(dir));
    }
    Ok(home.map(|h| h.join("traveller-referee-env")))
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::models::test_dirs::TempDir;

    #[test]
    fn configured_environment_requires_python_and_never_falls_back() {
        let fixture = TempDir::new("mlx-venv");
        let custom = fixture.path().join("selected");
        let home = Some(fixture.path().to_path_buf());
        assert!(resolve_venv_dir(Some(custom.clone()), home.clone()).is_err());
        assert!(!custom.exists());
        fs::create_dir_all(custom.join("bin")).unwrap();
        assert!(resolve_venv_dir(Some(custom.clone()), home.clone()).is_err());
        fs::write(custom.join("bin/python"), "fixture only").unwrap();
        assert_eq!(
            resolve_venv_dir(Some(custom.clone()), home.clone()).unwrap(),
            Some(custom)
        );
        assert_eq!(
            resolve_venv_dir(None, home).unwrap(),
            Some(fixture.path().join("traveller-referee-env"))
        );
        assert!(resolve_venv_dir(Some(PathBuf::from("relative")), None).is_err());
        assert!(resolve_venv_dir(None, None).unwrap().is_none());
    }
}

impl InferenceEngine for Mlx {
    const KIND: &'static str = "mlx";

    fn resolve_launch(config: &ServerConfig, _options: ResolveOptions) -> HerdResult<Resolved> {
        let venv_python = venv_python()?;

        let settings = crate::commands::settings::get_settings_sync()?;
        let (settings_extra, launch_extra) = super::mlx_options::split(
            settings.extra_args.as_deref(),
            config.extra_args.as_deref(),
        )?;
        let group = |provenance, words: Vec<String>, shown: Option<Vec<String>>| ArgGroup {
            provenance,
            words,
            shown,
            note: None,
        };
        let bootstrap: Vec<String> = crate::process::macos::python_bootstrap_args()
            .into_iter()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        // The record shows placeholders, so its fingerprint never sees the
        // launcher's pid.
        let shown = Vec::from(["-u", "-c", "[bootstrap]", "[pid]"].map(String::from));
        let mut groups = vec![
            group(Provenance::Herd, bootstrap, Some(shown)),
            group(
                Provenance::Herd,
                vec![
                    "--model".into(),
                    config.model_path.clone(),
                    "--host".into(),
                    config.host.clone(),
                    "--port".into(),
                    config.port.to_string(),
                ],
                None,
            ),
        ];
        for (provenance, words) in [
            (Provenance::ExtraArgsSettings, settings_extra),
            (Provenance::ExtraArgsLaunch, launch_extra),
        ] {
            if !words.is_empty() {
                groups.push(group(provenance, words, None));
            }
        }
        Ok(Resolved {
            engine: Self::KIND,
            program: venv_python,
            program_source: Some("MLX Python environment".into()),
            groups,
            extra_at: 2,
            env: Vec::new(),
            inherited: inherited_env(Self::KIND, std::env::vars_os()),
            config_files: Vec::new(),
            notes: Vec::new(),
            key: KeyPlan::None,
            hide_console: false,
            grammar: None,
            rule: ProposalRule::Mlx,
            settings_extensions: settings.extensions.clone(),
        })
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
        // max_position_embeddings from each repo's config.json, checked 2026-11-08:
        // https://huggingface.co/<repo_id>/blob/main/config.json
        // These are shipped defaults; optional long-context extensions are not implied.
        vec![
            CatalogEntry {
                repo_id: "mlx-community/NVIDIA-Nemotron-3-Super-120B-A12B-5bit".into(),
                display_name: "Nemotron Super 120B".into(),
                size_estimate: "~60 GB".into(),
                description: "Primary target for 128 GB machines. High quality, long context."
                    .into(),
                context_length: Some(262_144),
                quants: Vec::new(),
            },
            CatalogEntry {
                repo_id: "mlx-community/NVIDIA-Nemotron-3-Nano-30B-A3B-4bit".into(),
                display_name: "Nemotron Nano 30B".into(),
                size_estimate: "~18 GB".into(),
                description: "Fast reasoning model. Good for quick iterations.".into(),
                context_length: Some(262_144),
                quants: Vec::new(),
            },
            CatalogEntry {
                repo_id: "mlx-community/Llama-3.3-70B-Instruct-4bit".into(),
                display_name: "Llama 3.3 70B Instruct".into(),
                size_estimate: "~40 GB".into(),
                description: "Broad instruction following, excellent general model.".into(),
                context_length: Some(131_072),
                quants: Vec::new(),
            },
            CatalogEntry {
                repo_id: "mlx-community/Qwen2.5-14B-Instruct-4bit".into(),
                display_name: "Qwen 2.5 14B Instruct".into(),
                size_estimate: "~8 GB".into(),
                description: "Fast, high-quality mid-size model.".into(),
                context_length: Some(32_768),
                quants: Vec::new(),
            },
            CatalogEntry {
                repo_id: "mlx-community/Qwen2.5-Coder-14B-Instruct-4bit".into(),
                display_name: "Qwen 2.5 Coder 14B".into(),
                size_estimate: "~8 GB".into(),
                description: "Code-specialized 14B model from Qwen (Nov 2024).".into(),
                context_length: Some(32_768),
                quants: Vec::new(),
            },
            CatalogEntry {
                repo_id: "mlx-community/Mistral-7B-Instruct-v0.3-4bit".into(),
                display_name: "Mistral 7B Instruct".into(),
                size_estimate: "~4 GB".into(),
                description: "Lowest latency, smallest memory footprint.".into(),
                context_length: Some(32_768),
                quants: Vec::new(),
            },
            CatalogEntry {
                repo_id: "mlx-community/Meta-Llama-3.1-8B-Instruct-4bit".into(),
                display_name: "Llama 3.1 8B Instruct".into(),
                size_estimate: "~5 GB".into(),
                description: "Fast 8B model, widely compatible.".into(),
                context_length: Some(131_072),
                quants: Vec::new(),
            },
        ]
    }

    fn readiness() -> Readiness {
        Readiness::Completion
    }
}
