use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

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
}

#[derive(Debug, Serialize, Deserialize, Default)]
pub struct PresetStore {
    pub presets: Vec<Preset>,
    pub default_id: Option<String>,
}

// ========================================================================
// Storage helpers
// ========================================================================

fn store_path() -> HerdResult<PathBuf> {
    let dir = dirs::config_dir()
        .ok_or_else(|| HerdError::System("no config dir available".into()))?
        .join("com.herd.app");
    fs::create_dir_all(&dir)?;
    Ok(dir.join("presets.json"))
}

fn load_store() -> HerdResult<PresetStore> {
    let path = store_path()?;
    if !path.exists() {
        return Ok(PresetStore::default());
    }
    let contents = fs::read_to_string(&path)?;
    if contents.trim().is_empty() {
        return Ok(PresetStore::default());
    }
    serde_json::from_str(&contents)
        .map_err(|e| HerdError::System(format!("presets.json parse error: {e}")))
}

fn save_store(store: &PresetStore) -> HerdResult<()> {
    let path = store_path()?;
    let json = serde_json::to_string_pretty(store)
        .map_err(|e| HerdError::System(format!("presets serialization: {e}")))?;
    fs::write(&path, json)?;
    Ok(())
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
pub fn list_presets() -> HerdResult<PresetStore> {
    load_store()
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub fn create_preset(
    name: String,
    model_path: String,
    host: String,
    port: u16,
    ctx_size: Option<u32>,
    n_gpu_layers: Option<i32>,
    threads: Option<u32>,
    extra_args: Option<String>,
) -> HerdResult<Preset> {
    let mut store = load_store()?;
    let preset = Preset {
        id: new_id(),
        name,
        model_path,
        host,
        port,
        created_at: now_secs(),
        ctx_size,
        n_gpu_layers,
        threads,
        extra_args: non_empty(extra_args),
    };
    store.presets.push(preset.clone());
    // First preset created becomes default automatically
    if store.default_id.is_none() {
        store.default_id = Some(preset.id.clone());
    }
    save_store(&store)?;
    Ok(preset)
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub fn update_preset(
    id: String,
    name: String,
    model_path: String,
    host: String,
    port: u16,
    ctx_size: Option<u32>,
    n_gpu_layers: Option<i32>,
    threads: Option<u32>,
    extra_args: Option<String>,
) -> HerdResult<Preset> {
    let mut store = load_store()?;
    let p = store
        .presets
        .iter_mut()
        .find(|p| p.id == id)
        .ok_or_else(|| HerdError::System(format!("preset not found: {id}")))?;
    p.name = name;
    p.model_path = model_path;
    p.host = host;
    p.port = port;
    p.ctx_size = ctx_size;
    p.n_gpu_layers = n_gpu_layers;
    p.threads = threads;
    p.extra_args = non_empty(extra_args);
    let updated = p.clone();
    save_store(&store)?;
    Ok(updated)
}

#[tauri::command]
pub fn delete_preset(id: String) -> HerdResult<()> {
    let mut store = load_store()?;
    store.presets.retain(|p| p.id != id);
    if store.default_id.as_ref() == Some(&id) {
        store.default_id = store.presets.first().map(|p| p.id.clone());
    }
    save_store(&store)?;
    Ok(())
}

#[tauri::command]
pub fn set_default_preset(id: Option<String>) -> HerdResult<()> {
    let mut store = load_store()?;
    if let Some(ref target_id) = id {
        if !store.presets.iter().any(|p| &p.id == target_id) {
            return Err(HerdError::System(format!("preset not found: {target_id}")));
        }
    }
    store.default_id = id;
    save_store(&store)?;
    Ok(())
}
