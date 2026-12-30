use std::fs;
use std::path::{Path, PathBuf};

use super::launch::{inherited_env, ArgGroup, KeyPlan, ProposalRule, ResolveOptions, Resolved};
use super::{origins, InferenceEngine, Readiness};
use crate::commands::models::mlx_folder::{mlx_entries, refuse_incomplete};
use crate::commands::models::{CatalogEntry, LocalModel, ModelEntry};
use crate::commands::server::ServerConfig;
use crate::launch_policy::Provenance;
use crate::paths::DataRoot;
use crate::{IonError, IonResult};

pub struct Mlx;

/// The Python environment MLX uses when Settings names none, under the home folder.
const DEFAULT_VENV: [&str; 2] = [".ion-llm", "mlx-venv"];
/// The environment the legacy macOS scripts created, used while it is the only one.
const LEGACY_VENV: &str = "traveller-referee-env";

/// `~/.ion-llm/mlx-venv`, unless only the legacy environment (`LEGACY_VENV`)
/// has a `bin/python`.
pub(crate) fn default_venv_dir(home: &Path) -> PathBuf {
    let default = home.join(DEFAULT_VENV[0]).join(DEFAULT_VENV[1]);
    let legacy = home.join(LEGACY_VENV);
    if !default.join("bin/python").is_file() && legacy.join("bin/python").is_file() {
        legacy
    } else {
        default
    }
}

/// A configured environment fails closed; without one, `default_venv_dir`.
pub fn try_venv_dir(root: &DataRoot) -> IonResult<Option<PathBuf>> {
    let configured = crate::paths::configured(root)?.and_then(|paths| paths.venv_path);
    resolve_venv_dir(configured.map(PathBuf::from), dirs::home_dir())
}

/// The Python environment's `bin/python`, which must exist.
#[cfg(target_os = "macos")]
pub(crate) fn venv_python(root: &DataRoot) -> IonResult<PathBuf> {
    let venv_python = try_venv_dir(root)?
        .ok_or_else(|| IonError::dependency(
            "MLX has no Python environment and ion could not locate your home directory. Set the environment path in Settings.".into(),
        ))?
        .join("bin/python");

    match venv_python.try_exists() {
        Ok(true) => Ok(venv_python),
        Ok(false) => Err(IonError::dependency(format!(
            "venv python not found at {}. Run setup or select an existing MLX Python environment in Settings.",
            venv_python.display()
        ))),
        Err(error) => Err(IonError::io(&venv_python, error)),
    }
}

fn resolve_venv_dir(
    configured: Option<PathBuf>,
    home: Option<PathBuf>,
) -> IonResult<Option<PathBuf>> {
    if let Some(dir) = configured {
        if !dir.is_absolute() {
            return Err(IonError::validation(format!(
                "The Python environment path {} is relative. Set an absolute environment path in Settings.",
                dir.display()
            )));
        }
        let missing = || {
            IonError::dependency(format!(
                "The Python environment at {} is unavailable or has no bin/python. Check its path in Settings or run setup.",
                dir.display()
            ))
        };
        let python = dir.join("bin/python");
        let metadata = fs::metadata(&python).map_err(|error| {
            if matches!(
                error.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
            ) {
                missing()
            } else {
                IonError::io(&python, error)
            }
        })?;
        if !metadata.is_file() {
            return Err(missing());
        }
        fs::read_dir(&dir).map_err(|error| IonError::io(&dir, error))?;
        return Ok(Some(dir));
    }
    Ok(home.map(|h| default_venv_dir(&h)))
}

/// A venv replacement or mlx_lm upgrade invalidates the cached parser definitions.
fn server_stamp(python: &Path) -> Option<(PathBuf, std::time::SystemTime, std::time::SystemTime)> {
    let python_changed = python.metadata().ok()?.modified().ok()?;
    // Ambiguous or editable layouts get a fresh probe.
    let module = origins::mlx_server_module(python)?;
    let module_changed = module.metadata().ok()?.modified().ok()?;
    Some((python.to_owned(), python_changed, module_changed))
}

pub(super) fn advanced_catalog(python: &Path) -> IonResult<super::advanced::Catalog> {
    use std::{
        process::Command,
        sync::Mutex,
        time::{Duration, SystemTime},
    };
    type Entry = ((PathBuf, SystemTime, SystemTime), super::advanced::Catalog);
    static LAST: Mutex<Option<Entry>> = Mutex::new(None);

    let mut cache = LAST.lock().unwrap_or_else(|err| err.into_inner());
    let stamp = server_stamp(python);
    if let (Some(current), Some((previous, catalog))) = (&stamp, cache.as_ref()) {
        if current == previous {
            return Ok(catalog.clone());
        }
    }
    let mut cmd = Command::new(python);
    cmd.args(["-I", "-m", "mlx_lm", "server", "--help"]);
    let output = crate::commands::system::run_with_timeout(&mut cmd, Duration::from_secs(10))
        .map_err(|error| {
            use std::io::ErrorKind;
            let retryable = matches!(error.kind(), ErrorKind::Interrupted | ErrorKind::WouldBlock);
            IonError::upstream(
                "Could not run Python to read the MLX server's supported options. Run Doctor to check the selected environment.".into(),
                retryable,
            )
        })?
        .ok_or_else(|| IonError::upstream(
            "Reading the MLX server's supported options timed out. Retry discovery or run Doctor if it persists.".into(),
            true,
        ))?;
    if !output.status.success() {
        return Err(IonError::upstream(
            "Could not read this MLX server's supported options. Run Doctor to check the selected Python environment.".into(),
            false,
        ));
    }
    let catalog = super::advanced::Catalog::mlx(&String::from_utf8_lossy(&output.stdout));
    *cache = stamp.map(|key| (key, catalog.clone()));
    Ok(catalog)
}

impl InferenceEngine for Mlx {
    const KIND: &'static str = "mlx";

    fn resolve_launch(config: &ServerConfig, options: ResolveOptions) -> IonResult<Resolved> {
        refuse_incomplete(Path::new(&config.model_path))?;
        let root = &options.root;
        let venv_python = venv_python(root)?;

        let settings = crate::commands::settings::get_settings_sync(root)?;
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
            group(Provenance::Ion, bootstrap, Some(shown)),
            group(
                Provenance::Ion,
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
        let mut catalog = None;
        if let Some(options) = config
            .advanced
            .as_deref()
            .filter(|o| **o != super::advanced::AdvancedOptions::default())
        {
            let catalog = catalog.insert(advanced_catalog(&venv_python)?);
            let words = options.words(catalog, [&settings_extra, &launch_extra])?;
            groups.push(group(Provenance::Launch, words, None));
        }
        let mut pages_warning = None;
        if !origins::mlx_sets(&settings_extra) && !origins::mlx_sets(&launch_extra) {
            let shadow = std::env::var_os("PYTHONPATH");
            // The typed options have read `--help` for this launch already.
            let known = catalog.map(|catalog| catalog.lists_allowed_origins);
            let takes = origins::mlx_takes(&venv_python, shadow.as_deref(), || {
                static LAST: origins::Listed = origins::Listed::new(None);
                let now = std::time::Instant::now;
                origins::listed_for_a_while(&LAST, &venv_python, known, now, || {
                    let catalog = advanced_catalog(&venv_python).ok()?;
                    Some(catalog.lists_allowed_origins)
                })
            });
            let named = settings.allowed_web_pages.as_deref();
            let port = config.port;
            pages_warning = origins::limit(&mut groups, &origins::MLX, takes, port, named, || None);
        }
        let extra_at = groups.len();
        for (provenance, words) in [
            (Provenance::ExtraArgsSettings, settings_extra),
            (Provenance::ExtraArgsLaunch, launch_extra),
        ] {
            if !words.is_empty() {
                groups.push(group(provenance, words, None));
            }
        }
        let mut resolved = Resolved {
            preset: crate::commands::presets::recorded_preset(root, config),
            engine: Self::KIND,
            program: venv_python,
            program_source: Some("MLX Python environment".into()),
            groups,
            extra_at,
            env: Vec::new(),
            inherited: inherited_env(Self::KIND, std::env::vars_os()),
            config_files: Vec::new(),
            notes: Vec::new(),
            pages_warning,
            key: KeyPlan::None,
            hide_console: false,
            grammar: None,
            rule: ProposalRule::Mlx,
            settings_extensions: settings.extensions.clone(),
        };
        super::mlx_options::stop_downloads(&mut resolved, |name| std::env::var_os(name));
        Ok(resolved)
    }

    /// MLX models are directories with a config.json and at least one
    /// finished *.safetensors file at their top level (`is_mlx_model_dir`).
    fn discover_models(dir: &Path) -> IonResult<Vec<LocalModel>> {
        Ok(Self::discover_all(dir)?
            .into_iter()
            .filter(|m| m.incomplete.is_none())
            .map(|m| m.model)
            .collect())
    }

    fn discover_all(dir: &Path) -> IonResult<Vec<ModelEntry>> {
        mlx_entries(dir)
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

/// A model and a Python environment that cannot run in `dir`, and the settings
/// of `root` that name them. Returns the model's folder.
#[cfg(test)]
pub(crate) fn test_setup(root: &DataRoot, dir: &Path) -> PathBuf {
    let model = dir.join("model");
    let venv = dir.join("venv");
    let config_dir = root.config_dir().unwrap();
    for folder in [&model, &venv.join("bin"), &config_dir] {
        fs::create_dir_all(folder).unwrap();
    }
    for file in ["model/config.json", "model/model.safetensors"] {
        fs::write(dir.join(file), "{}").unwrap();
    }
    fs::write(venv.join("bin/python"), "fixture only").unwrap();
    fs::write(
        config_dir.join("paths.json"),
        serde_json::json!({
            "models_dir": dir, "venv_path": venv, "llama_server_path": null,
            "presets_path": config_dir.join("presets.json"),
            "settings_path": config_dir.join("settings.json"),
        })
        .to_string(),
    )
    .unwrap();
    fs::write(config_dir.join("settings.json"), "{}").unwrap();
    model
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
            Some(fixture.path().join(".ion-llm").join("mlx-venv"))
        );
        assert!(resolve_venv_dir(Some(PathBuf::from("relative")), None).is_err());
        assert!(resolve_venv_dir(None, None).unwrap().is_none());
    }

    #[test]
    fn every_launch_starts_the_engine_without_downloads() {
        use crate::engine::launch::{assemble, ResolveMode};
        let fixture = TempDir::new("mlx-no-downloads");
        let root = crate::paths::root_tests::fixed(fixture.path());
        let model = test_setup(&root, fixture.path());
        // Extra arguments that name the pages spare the fixture an mlx-lm.
        let config: ServerConfig = serde_json::from_value(serde_json::json!({
            "model_path": &model, "host": "127.0.0.1", "port": 9001,
            "extra_args": "--allowed-origins * --draft-model owner/repo"
        }))
        .unwrap();
        for mode in [ResolveMode::Start, ResolveMode::Check] {
            let options = ResolveOptions {
                mode,
                want_grammar: false,
                root: root.clone(),
                deadline: None,
            };
            let resolved = Mlx::resolve_launch(&config, options).unwrap();
            assert!(!resolved.notes.is_empty());
            let command = assemble(&resolved).command;
            let env: Vec<_> = command.as_std().get_envs().collect();
            assert!(env.contains(&("HF_HUB_OFFLINE".as_ref(), Some("1".as_ref()))));
            assert!(env.contains(&("MLXLM_USE_MODELSCOPE".as_ref(), None)));
        }
    }

    #[test]
    fn an_incomplete_model_folder_never_becomes_a_launch() {
        use crate::engine::launch::ResolveMode;
        let fixture = TempDir::new("mlx-incomplete");
        let model = fixture.path().join("owner__repo");
        fs::create_dir(&model).unwrap();
        fs::write(model.join("config.json.part"), "{}").unwrap();
        let config: ServerConfig = serde_json::from_value(serde_json::json!({
            "model_path": &model, "host": "127.0.0.1", "port": 8080
        }))
        .unwrap();
        for mode in [ResolveMode::Start, ResolveMode::Check] {
            let options = ResolveOptions {
                mode,
                want_grammar: false,
                root: crate::paths::root_tests::fixed(fixture.path()),
                deadline: None,
            };
            let error = Mlx::resolve_launch(&config, options).err().unwrap();
            assert!(
                error.detail().starts_with("owner__repo is not complete"),
                "{error}"
            );
        }
    }

    #[test]
    fn a_launch_limits_the_web_pages_when_mlx_lm_can_and_the_user_did_not_choose() {
        use crate::engine::launch::{assemble, ResolveMode};
        let fixture = TempDir::new("mlx-web-pages");
        let root = crate::paths::root_tests::fixed(fixture.path());
        let model = fixture.path().join("model");
        fs::create_dir(&model).unwrap();
        for name in ["config.json", "model.safetensors"] {
            fs::write(model.join(name), "{}").unwrap();
        }
        let venv = fixture.path().join("venv");
        let package = venv.join("lib/python3.12/site-packages/mlx_lm");
        fs::create_dir_all(&package).unwrap();
        fs::create_dir_all(venv.join("bin")).unwrap();
        fs::write(venv.join("bin/python"), "fixture only").unwrap();
        let config_dir = root.config_dir().unwrap();
        fs::create_dir_all(&config_dir).unwrap();
        fs::write(
            config_dir.join("paths.json"),
            serde_json::json!({
                "models_dir": fixture.path(), "venv_path": venv, "llama_server_path": null,
                "presets_path": config_dir.join("presets.json"),
                "settings_path": config_dir.join("settings.json"),
            })
            .to_string(),
        )
        .unwrap();
        // The command from the option on, and the warning for the log.
        let resolve_with = |named: Option<&str>,
                            source: &str,
                            settings_extra: Option<&str>,
                            extra: Option<&str>| {
            fs::write(package.join("server.py"), source).unwrap();
            fs::write(
                config_dir.join("settings.json"),
                serde_json::json!({ "extra_args": settings_extra, "allowed_web_pages": named })
                    .to_string(),
            )
            .unwrap();
            let config: ServerConfig = serde_json::from_value(serde_json::json!({
                "model_path": &model, "host": "127.0.0.1", "port": 9001, "extra_args": extra
            }))
            .unwrap();
            let options = ResolveOptions {
                mode: ResolveMode::Start,
                want_grammar: false,
                root: root.clone(),
                deadline: None,
            };
            let resolved = Mlx::resolve_launch(&config, options).unwrap();
            let launch = assemble(&resolved);
            let from = |words: Vec<String>| {
                let at = words
                    .iter()
                    .position(|w| w.starts_with("--allowed-origins"));
                at.map(|at| words[at..].join(" "))
            };
            let command = launch.command.as_std().get_args();
            let set = from(command.map(|w| w.to_string_lossy().into_owned()).collect());
            // The record shows what the command passes.
            assert_eq!(from(launch.record.argv()), set);
            (set, resolved.pages_warning)
        };
        let resolve =
            |source, settings_extra, extra| resolve_with(None, source, settings_extra, extra);
        let new = "add_argument(\"--port\") add_argument(\"--allowed-origins\")";
        let own = "--allowed-origins http://127.0.0.1:9001";
        assert_eq!(resolve(new, None, None), (Some(own.into()), None));
        assert_eq!(
            resolve(new, Some("--temp 0.5"), None),
            (Some(format!("{own} --temp 0.5")), None)
        );
        for theirs in [
            "--allowed-origins http://localhost:3000",
            "--allowed-origins=*",
        ] {
            let set = (Some(theirs.to_string()), None);
            assert_eq!(resolve(new, Some(theirs), None), set);
            assert_eq!(resolve(new, None, Some(theirs)), set);
        }
        // A page Settings names is allowed, unless Extra arguments say otherwise.
        let page = Some("https://chat.example");
        assert_eq!(
            resolve_with(page, new, None, None),
            (Some("--allowed-origins https://chat.example".into()), None)
        );
        let theirs = "--allowed-origins=*";
        assert_eq!(
            resolve_with(page, new, None, Some(theirs)),
            (Some(theirs.into()), None)
        );
        // An mlx-lm without the option gets none, and the log says so.
        let (set, warning) = resolve("add_argument(\"--port\")", None, None);
        assert!(set.is_none() && warning.is_some());
    }

    #[test]
    fn the_default_environment_is_ions_then_the_legacy_one() {
        let fixture = TempDir::new("mlx-venv-order");
        let home = fixture.path();
        let ion = home.join(".ion-llm").join("mlx-venv");
        let legacy = home.join("traveller-referee-env");
        let python = |dir: &Path| {
            fs::create_dir_all(dir.join("bin")).unwrap();
            fs::write(dir.join("bin/python"), "fixture only").unwrap();
        };
        // Neither exists: ion's own, which setup creates.
        assert_eq!(default_venv_dir(home), ion);
        // A legacy folder without bin/python does not count.
        fs::create_dir_all(&legacy).unwrap();
        assert_eq!(default_venv_dir(home), ion);
        // Only the legacy environment exists.
        python(&legacy);
        assert_eq!(default_venv_dir(home), legacy);
        assert_eq!(
            resolve_venv_dir(None, Some(home.to_path_buf())).unwrap(),
            Some(legacy)
        );
        // Both exist: ion's own wins.
        python(&ion);
        assert_eq!(default_venv_dir(home), ion);
        assert_eq!(
            resolve_venv_dir(None, Some(home.to_path_buf())).unwrap(),
            Some(ion)
        );
    }
}
