use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::launch_policy::{Decision, ExtensionValues};
use crate::{HerdError, HerdResult};

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Preset {
    pub id: String,
    pub name: String,
    pub model_path: String,
    pub host: String,
    pub port: u16,
    pub created_at: u64,
    // llama.cpp options (absent in presets saved before the Linux port).
    #[serde(default)]
    pub ctx_size: Option<u32>,
    #[serde(default)]
    pub n_gpu_layers: Option<i32>,
    #[serde(default)]
    pub threads: Option<u32>,
    #[serde(default)]
    pub extra_args: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nonloopback_confirmed_at: Option<String>,
    /// Prevent a hand-edited host from inheriting confirmation for another bind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nonloopback_confirmed_host: Option<String>,
    /// Launch policy extension values, keyed by extension id.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub extensions: ExtensionValues,
    /// Fields this version does not recognize, kept through every write.
    #[serde(flatten)]
    pub other: serde_json::Map<String, serde_json::Value>,
}

impl Preset {
    pub(crate) fn server_config(&self) -> crate::commands::server::ServerConfig {
        crate::commands::server::ServerConfig {
            model_path: self.model_path.clone(),
            host: self.host.clone(),
            port: self.port,
            ctx_size: self.ctx_size,
            n_gpu_layers: self.n_gpu_layers,
            threads: self.threads,
            extra_args: self.extra_args.clone(),
            extensions: self.extensions.clone(),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum PresetConfirmation {
    ConfirmNonloopback,
}

/// Keep the original successful Preset response compatible with older callers.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum PresetWriteResult {
    Saved(Preset),
    Confirmation(PresetConfirmation),
    Refused(PresetRefusal),
}

/// A launch policy extension refused the save; nothing was written.
#[derive(Debug, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum PresetRefusal {
    Refused { decision: Decision },
}

fn confirm_result() -> PresetWriteResult {
    PresetWriteResult::Confirmation(PresetConfirmation::ConfirmNonloopback)
}

fn record_confirmation(preset: &mut Preset, confirmed: bool) {
    if !crate::net::is_loopback(&preset.host) && confirmed {
        preset.nonloopback_confirmed_at = Some(chrono::Utc::now().to_rfc3339());
        preset.nonloopback_confirmed_host = Some(preset.host.clone());
    } else {
        preset.nonloopback_confirmed_at = None;
        preset.nonloopback_confirmed_host = None;
    }
}

fn create_preset_at(
    location: impl FnOnce() -> HerdResult<(PathBuf, bool)>,
    mut preset: Preset,
    confirmed: bool,
    gate: impl FnOnce(&crate::commands::server::ServerConfig) -> HerdResult<Option<Decision>>,
) -> HerdResult<PresetWriteResult> {
    if crate::net::validate_launch(&preset.server_config(), confirmed)?
        == crate::net::GuardDecision::ConfirmNonloopback
    {
        return Ok(confirm_result());
    }
    if let Some(decision) = gate(&preset.server_config())? {
        return Ok(PresetWriteResult::Refused(PresetRefusal::Refused { decision }));
    }
    record_confirmation(&mut preset, confirmed);
    mutate_store(location, |store| {
        store.presets.push(preset.clone());
        // First preset created becomes default automatically.
        if store.default_id.is_none() {
            store.default_id = Some(preset.id.clone());
        }
        Ok(PresetWriteResult::Saved(preset))
    })
}

fn update_preset_at(
    location: impl FnOnce() -> HerdResult<(PathBuf, bool)>,
    id: String,
    name: String,
    config: crate::commands::server::ServerConfig,
    extensions: Option<ExtensionValues>,
    confirmed: bool,
    gate: impl FnOnce(&crate::commands::server::ServerConfig) -> HerdResult<Option<Decision>>,
) -> HerdResult<PresetWriteResult> {
    if crate::net::validate_launch(&config, confirmed)?
        == crate::net::GuardDecision::ConfirmNonloopback
    {
        return Ok(confirm_result());
    }
    let mut checked = config.clone();
    if let Some(values) = &extensions {
        checked.extensions = values.clone();
    }
    if let Some(decision) = gate(&checked)? {
        return Ok(PresetWriteResult::Refused(PresetRefusal::Refused { decision }));
    }
    mutate_store(location, |store| {
        let p = store.presets.iter_mut().find(|p| p.id == id)
            .ok_or_else(|| HerdError::System(format!("preset not found: {id}")))?;
        p.name = name;
        p.model_path = config.model_path;
        p.host = config.host;
        p.port = config.port;
        p.ctx_size = config.ctx_size;
        p.n_gpu_layers = config.n_gpu_layers;
        p.threads = config.threads;
        p.extra_args = non_empty(config.extra_args);
        if let Some(extensions) = extensions {
            p.extensions = extensions;
        }
        record_confirmation(p, confirmed);
        Ok(PresetWriteResult::Saved(p.clone()))
    })
}

#[derive(Debug, Serialize, Deserialize, Default)]
pub struct PresetStore {
    pub presets: Vec<Preset>,
    pub default_id: Option<String>,
    /// Fields this version does not recognize, kept through every write.
    #[serde(flatten)]
    pub other: serde_json::Map<String, serde_json::Value>,
}

// ========================================================================
// Storage helpers
// ========================================================================

fn store_location() -> HerdResult<(PathBuf, bool)> {
    if let Some(paths) = crate::paths::configured()? {
        return Ok((PathBuf::from(paths.presets_path), false));
    }
    let dir = crate::paths::default_config_dir()?;
    fs::create_dir_all(&dir)?;
    Ok((dir.join("presets.json"), true))
}

fn load_store_at(path: &Path, allow_missing: bool) -> HerdResult<PresetStore> {
    let contents = match fs::read_to_string(path) {
        Ok(contents) => contents,
        Err(error) if allow_missing && error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(PresetStore::default());
        }
        Err(error) => {
            return Err(HerdError::System(format!(
                "cannot read presets file {}: {error}. Check its path and access in Settings.",
                path.display()
            )))
        }
    };
    if contents.trim().is_empty() {
        return if allow_missing {
            Ok(PresetStore::default())
        } else {
            Err(HerdError::System(format!(
                "configured presets file is empty: {}",
                path.display()
            )))
        };
    }
    serde_json::from_str(&contents)
        .map_err(|e| HerdError::System(format!("presets.json parse error: {e}")))
}

fn save_store_at(path: &Path, store: &PresetStore) -> HerdResult<()> {
    let json = serde_json::to_string_pretty(store)
        .map_err(|e| HerdError::System(format!("presets serialization: {e}")))?;
    crate::paths::atomic_write(path, json.as_bytes())
}

fn mutate_store<T>(
    location: impl FnOnce() -> HerdResult<(PathBuf, bool)>,
    update: impl FnOnce(&mut PresetStore) -> HerdResult<T>,
) -> HerdResult<T> {
    let _storage = crate::paths::storage_mutex()
        .lock()
        .map_err(|_| HerdError::System("path storage lock is poisoned; restart Herd".into()))?;
    let (path, allow_missing) = location()?;
    let mut store = load_store_at(&path, allow_missing)?;
    let result = update(&mut store)?;
    save_store_at(&path, &store)?;
    Ok(result)
}

/// Settings uses this on a blocking worker; it owns the same lock as preset CRUD.
pub(crate) fn clear_store() -> HerdResult<()> {
    mutate_store(store_location, |store| {
        *store = PresetStore::default();
        Ok(())
    })
}

fn new_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("p{nanos}")
}

fn non_empty(s: Option<String>) -> Option<String> {
    s.map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

// ========================================================================
// Commands
// ========================================================================

#[tauri::command]
pub async fn list_presets() -> HerdResult<PresetStore> {
    tokio::task::spawn_blocking(list_presets_sync)
        .await
        .map_err(|e| HerdError::System(format!("preset read stopped: {e}")))?
}

pub(crate) fn list_presets_sync() -> HerdResult<PresetStore> {
    let (path, allow_missing) = store_location()?;
    load_store_at(&path, allow_missing)
}

/// Unattended startup must never create a configuration directory or file.
pub(crate) fn list_presets_readonly() -> HerdResult<PresetStore> {
    if let Some(paths) = crate::paths::configured()? {
        load_store_at(Path::new(&paths.presets_path), false)
    } else {
        load_store_at(&crate::paths::default_config_dir()?.join("presets.json"), true)
    }
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn create_preset(
    state: tauri::State<'_, crate::state::AppState>,
    name: String,
    model_path: String,
    host: String,
    port: u16,
    ctx_size: Option<u32>,
    n_gpu_layers: Option<i32>,
    threads: Option<u32>,
    extra_args: Option<String>,
    extensions: Option<ExtensionValues>,
    confirmed: Option<bool>,
) -> HerdResult<PresetWriteResult> {
    let handle = tokio::runtime::Handle::current();
    let ext = state.extensions.clone();
    tokio::task::spawn_blocking(move || {
        let preset = Preset {
            id: new_id(), name, model_path, host, port, created_at: now_secs(),
            ctx_size, n_gpu_layers, threads, extra_args: non_empty(extra_args),
            nonloopback_confirmed_at: None, nonloopback_confirmed_host: None,
            extensions: extensions.unwrap_or_default(), other: Default::default(),
        };
        create_preset_at(store_location, preset, confirmed.unwrap_or(false), |config| {
            crate::commands::server::save_gate(&handle, &ext, config)
        })
    })
    .await
    .map_err(|e| HerdError::System(format!("preset creation stopped: {e}")))?
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn update_preset(
    state: tauri::State<'_, crate::state::AppState>,
    id: String,
    name: String,
    model_path: String,
    host: String,
    port: u16,
    ctx_size: Option<u32>,
    n_gpu_layers: Option<i32>,
    threads: Option<u32>,
    extra_args: Option<String>,
    extensions: Option<ExtensionValues>,
    confirmed: Option<bool>,
) -> HerdResult<PresetWriteResult> {
    let handle = tokio::runtime::Handle::current();
    let ext = state.extensions.clone();
    tokio::task::spawn_blocking(move || {
        let config = crate::commands::server::ServerConfig {
            model_path, host, port, ctx_size, n_gpu_layers, threads, extra_args,
            extensions: ExtensionValues::new(),
        };
        update_preset_at(store_location, id, name, config, extensions, confirmed.unwrap_or(false), |config| {
            crate::commands::server::save_gate(&handle, &ext, config)
        })
    })
    .await
    .map_err(|e| HerdError::System(format!("preset update stopped: {e}")))?
}

#[tauri::command]
pub async fn delete_preset(id: String) -> HerdResult<()> {
    tokio::task::spawn_blocking(move || {
        mutate_store(store_location, |store| {
            store.presets.retain(|p| p.id != id);
            if store.default_id.as_ref() == Some(&id) {
                store.default_id = store.presets.first().map(|p| p.id.clone());
            }
            Ok(())
        })
    })
    .await
    .map_err(|e| HerdError::System(format!("preset deletion stopped: {e}")))?
}

#[tauri::command]
pub async fn set_default_preset(id: Option<String>) -> HerdResult<()> {
    tokio::task::spawn_blocking(move || {
        mutate_store(store_location, |store| {
            if let Some(ref target_id) = id {
                if !store.presets.iter().any(|p| &p.id == target_id) {
                    return Err(HerdError::System(format!("preset not found: {target_id}")));
                }
            }
            store.default_id = id;
            Ok(())
        })
    })
    .await
    .map_err(|e| HerdError::System(format!("default preset update stopped: {e}")))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::models::test_dirs::TempDir;

    fn fixture(host: &str) -> Preset {
        serde_json::from_value(serde_json::json!({
            "id":"fixture", "name":"fixture", "model_path":"missing.gguf",
            "host":host, "port":8080, "created_at":0
        })).unwrap()
    }

    #[test]
    fn first_remote_create_and_update_do_not_touch_the_store() {
        let dir = TempDir::new("preset-bind-refusal");
        let path = dir.path().join("presets.json");
        let location = || Ok((path.clone(), true));
        let result = create_preset_at(location, fixture("0.0.0.0"), false, |_| Ok(None));
        #[cfg(not(target_os = "macos"))]
        assert_eq!(serde_json::to_value(result.unwrap()).unwrap(), serde_json::json!({"status":"confirm_nonloopback"}));
        #[cfg(target_os = "macos")]
        assert!(result.is_err());
        assert!(!path.exists());

        create_preset_at(location, fixture("127.0.0.1"), false, |_| Ok(None)).unwrap();
        let before = fs::read(&path).unwrap();
        let result = update_preset_at(location, "fixture".into(), "changed".into(), fixture("0.0.0.0").server_config(), None, false, |_| Ok(None));
        #[cfg(not(target_os = "macos"))]
        assert_eq!(serde_json::to_value(result.unwrap()).unwrap(), serde_json::json!({"status":"confirm_nonloopback"}));
        #[cfg(target_os = "macos")]
        assert!(result.is_err());
        assert_eq!(fs::read(&path).unwrap(), before);
        assert_eq!(load_store_at(&path, false).unwrap().presets[0].host, "127.0.0.1");
    }

    #[test]
    fn a_blocking_decision_leaves_the_store_untouched() {
        let dir = TempDir::new("preset-gate");
        let path = dir.path().join("presets.json");
        let loc = || Ok((path.clone(), true));
        let block = |_: &crate::commands::server::ServerConfig| Ok(Some(Decision::refuse("Refused by policy: example.").blocking_save()));
        assert_eq!(serde_json::to_value(create_preset_at(loc, fixture("127.0.0.1"), false, block).unwrap()).unwrap()["status"], "refused");
        assert!(!path.exists());
        assert!(matches!(create_preset_at(loc, fixture("127.0.0.1"), false, |_| Ok(None)).unwrap(), PresetWriteResult::Saved(_)));
        let bytes = fs::read(&path).unwrap();
        let refused = update_preset_at(loc, "fixture".into(), "n".into(), fixture("127.0.0.1").server_config(), None, false, block).unwrap();
        assert!(matches!(refused, PresetWriteResult::Refused(_)) && fs::read(&path).unwrap() == bytes);
        let sent: ExtensionValues = [("example.policy".to_string(), serde_json::json!({"flavor": "plain"}))].into();
        let sees_sent = |c: &crate::commands::server::ServerConfig| { assert_eq!(c.extensions, sent, "the gate checks the values being saved"); Ok(None) };
        assert!(matches!(update_preset_at(loc, "fixture".into(), "n".into(), fixture("127.0.0.1").server_config(), Some(sent.clone()), false, sees_sent).unwrap(),
            PresetWriteResult::Saved(_)));
        assert_eq!(serde_json::to_string(&PresetWriteResult::Refused(PresetRefusal::Refused { decision: Decision::refuse("No.") })).unwrap(),
            r#"{"status":"refused","decision":{"outcome":"refuse","transient":false,"blocks_save":false,"headline":"No.","findings":[],"actions":[],"working":[]}}"#);
    }

    #[test]
    fn preset_writes_keep_unknown_fields_and_extension_values() {
        let dir = TempDir::new("preset-keep");
        let path = dir.path().join("presets.json");
        fs::write(&path, r#"{"presets":[{"id":"a","name":"A","model_path":"/m/a.gguf","host":"127.0.0.1","port":8080,"created_at":1,"future_field":{"x":1},"extensions":{"example.policy":{"flavor":"plain"}}},{"id":"b","name":"B","model_path":"/m/b.gguf","host":"127.0.0.1","port":8081,"created_at":2,"other_future":[1]}],"default_id":"a","future_top":true}"#).unwrap();
        let loc = || Ok((path.clone(), false));
        let read = || serde_json::from_slice::<serde_json::Value>(&fs::read(&path).unwrap()).unwrap();
        let config = fixture("127.0.0.1").server_config();
        update_preset_at(loc, "a".into(), "A2".into(), config.clone(), None, false, |_| Ok(None)).unwrap();
        mutate_store(loc, |store| { store.default_id = Some("b".into()); Ok(()) }).unwrap();
        let saved = read();
        assert_eq!((saved["presets"][0]["name"].as_str(), saved["presets"][0]["future_field"]["x"].as_i64()), (Some("A2"), Some(1)));
        assert_eq!(saved["presets"][0]["extensions"]["example.policy"]["flavor"], "plain");
        assert_eq!((saved["presets"][1]["other_future"][0].as_i64(), saved["future_top"].as_bool()), (Some(1), Some(true)));
        let replaced: ExtensionValues = [("example.policy".to_string(), serde_json::json!({"flavor": "fancy"}))].into();
        update_preset_at(loc, "a".into(), "A2".into(), config, Some(replaced), false, |_| Ok(None)).unwrap();
        assert_eq!(read()["presets"][0]["extensions"]["example.policy"]["flavor"], "fancy");
    }

    #[test]
    fn configs_without_extension_values_serialize_as_before() {
        let config: crate::commands::server::ServerConfig = serde_json::from_value(serde_json::json!({"model_path":"m","host":"127.0.0.1","port":1})).unwrap();
        assert_eq!(serde_json::to_value(&config).unwrap(),
            serde_json::json!({"model_path":"m","host":"127.0.0.1","port":1,"ctx_size":null,"n_gpu_layers":null,"threads":null,"extra_args":null}));
    }

    #[test]
    fn persisted_host_changes_cannot_reuse_an_old_confirmation() {
        let mut preset = fixture("0.0.0.0");
        record_confirmation(&mut preset, true);
        assert!(crate::net::preset_confirmation_matches(&preset));
        assert!(chrono::DateTime::parse_from_rfc3339(preset.nonloopback_confirmed_at.as_deref().unwrap()).is_ok());
        preset.host = "192.0.2.15".into();
        assert!(!crate::net::preset_confirmation_matches(&preset));
        record_confirmation(&mut preset, false);
        assert!(preset.nonloopback_confirmed_at.is_none());
        assert!(preset.nonloopback_confirmed_host.is_none());
        record_confirmation(&mut preset, true);
        preset.host = "127.0.0.1".into();
        record_confirmation(&mut preset, false);
        assert!(preset.nonloopback_confirmed_at.is_none());
        assert!(preset.nonloopback_confirmed_host.is_none());
    }

    #[test]
    fn configured_presets_missing_or_invalid_never_become_an_empty_store() {
        let dir = TempDir::new("presets-errors");
        let path = dir.path().join("custom.json");
        assert!(load_store_at(&path, true).unwrap().presets.is_empty());
        assert!(load_store_at(&path, false).is_err());
        assert!(!path.exists());
        fs::write(&path, " ").unwrap();
        assert!(load_store_at(&path, false).is_err());
        fs::write(&path, "broken json").unwrap();
        let result = mutate_store(
            || Ok((path.clone(), false)),
            |store| {
                store.default_id = None;
                Ok(())
            },
        );
        assert!(result.is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "broken json");
    }

    #[test]
    fn concurrent_preset_edits_keep_every_change_and_absolute_model_path() {
        let dir = TempDir::new("presets-concurrent");
        let path = dir.path().join("presets.json");
        save_store_at(&path, &PresetStore::default()).unwrap();
        std::thread::scope(|scope| {
            for index in 0..6 {
                let path = &path;
                scope.spawn(move || {
                    mutate_store(
                        || Ok((path.clone(), false)),
                        |store| {
                            store.presets.push(Preset {
                                id: format!("p{index}"),
                                name: format!("preset {index}"),
                                model_path: r"\\server\models\model.gguf".into(),
                                host: "127.0.0.1".into(),
                                port: 8080,
                                created_at: 0,
                                ctx_size: None,
                                n_gpu_layers: None,
                                threads: None,
                                extra_args: None,
                                nonloopback_confirmed_at: None,
                                nonloopback_confirmed_host: None,
                                extensions: ExtensionValues::new(),
                                other: Default::default(),
                            });
                            Ok(())
                        },
                    )
                    .unwrap();
                });
            }
        });
        let store = load_store_at(&path, false).unwrap();
        assert_eq!(store.presets.len(), 6);
        assert!(store
            .presets
            .iter()
            .all(|preset| preset.model_path == r"\\server\models\model.gguf"));
    }
}
