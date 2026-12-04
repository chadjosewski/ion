//! Preset commands.

use tauri::State;

use crate::commands::presets::{self, PresetStore, PresetWriteResult};
use crate::engine::advanced::AdvancedOptions;
use crate::launch_policy::ExtensionValues;
use crate::{AppState, HerdResult};

#[tauri::command]
pub async fn list_presets(state: State<'_, AppState>) -> HerdResult<PresetStore> {
    presets::list_presets(state.inner().clone()).await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn create_preset(
    state: State<'_, AppState>,
    name: String,
    model_path: String,
    host: String,
    port: u16,
    ctx_size: Option<u32>,
    n_gpu_layers: Option<i32>,
    threads: Option<u32>,
    extra_args: Option<String>,
    advanced: Option<Box<AdvancedOptions>>,
    extensions: Option<ExtensionValues>,
    confirmed: Option<bool>,
) -> HerdResult<PresetWriteResult> {
    presets::create_preset(
        state.inner().clone(),
        name,
        model_path,
        host,
        port,
        ctx_size,
        n_gpu_layers,
        threads,
        extra_args,
        advanced,
        extensions,
        confirmed,
    )
    .await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn update_preset(
    state: State<'_, AppState>,
    id: String,
    name: String,
    model_path: String,
    host: String,
    port: u16,
    ctx_size: Option<u32>,
    n_gpu_layers: Option<i32>,
    threads: Option<u32>,
    extra_args: Option<String>,
    advanced: Option<Box<AdvancedOptions>>,
    extensions: Option<ExtensionValues>,
    confirmed: Option<bool>,
) -> HerdResult<PresetWriteResult> {
    presets::update_preset(
        state.inner().clone(),
        id,
        name,
        model_path,
        host,
        port,
        ctx_size,
        n_gpu_layers,
        threads,
        extra_args,
        advanced,
        extensions,
        confirmed,
    )
    .await
}

#[tauri::command]
pub async fn delete_preset(state: State<'_, AppState>, id: String) -> HerdResult<()> {
    presets::delete_preset(state.inner().clone(), id).await
}

#[tauri::command]
pub async fn set_default_preset(state: State<'_, AppState>, id: Option<String>) -> HerdResult<()> {
    presets::set_default_preset(state.inner().clone(), id).await
}
