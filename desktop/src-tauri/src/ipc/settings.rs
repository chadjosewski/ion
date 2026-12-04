//! Settings, paths, Hugging Face token and autostart commands.

use tauri::State;

use crate::commands::settings::{
    self, AutostartInstall, AutostartStatus, EnvironmentInfo, ExtraArgsCheck, HerdDefaults,
    PathsUpdate, Settings,
};
use crate::hf_auth::AuthStatus;
use crate::paths::PathSettings;
use crate::{AppState, HerdResult};

#[tauri::command]
pub async fn get_settings(state: State<'_, AppState>) -> HerdResult<Settings> {
    settings::get_settings(state.inner().clone()).await
}

#[tauri::command]
pub async fn update_settings(
    settings: Settings,
    drop_markers: Option<Vec<String>>,
    state: State<'_, AppState>,
) -> HerdResult<Settings> {
    settings::update_settings(settings, drop_markers, state.inner().clone()).await
}

#[tauri::command]
pub async fn get_herd_defaults(state: State<'_, AppState>) -> HerdResult<HerdDefaults> {
    settings::get_herd_defaults(state.inner().clone()).await
}

#[tauri::command]
pub async fn keep_setting_value(
    state: State<'_, AppState>,
    field: String,
) -> HerdResult<HerdDefaults> {
    settings::keep_setting_value(state.inner().clone(), field).await
}

#[tauri::command]
pub async fn use_herd_default(
    state: State<'_, AppState>,
    field: String,
) -> HerdResult<HerdDefaults> {
    settings::use_herd_default(state.inner().clone(), field).await
}

#[tauri::command]
pub async fn dismiss_defaults_notice(state: State<'_, AppState>) -> HerdResult<HerdDefaults> {
    settings::dismiss_defaults_notice(state.inner().clone()).await
}

#[tauri::command]
pub async fn get_paths(state: State<'_, AppState>) -> HerdResult<PathSettings> {
    settings::get_paths(state.inner().clone()).await
}

#[tauri::command]
pub async fn get_unused_engine_path(state: State<'_, AppState>) -> HerdResult<Option<String>> {
    settings::get_unused_engine_path(state.inner().clone()).await
}

#[tauri::command]
pub async fn forget_unused_engine_path(
    state: State<'_, AppState>,
    stored: String,
) -> HerdResult<()> {
    settings::forget_unused_engine_path(state.inner().clone(), stored).await
}

#[tauri::command]
pub async fn update_paths(
    paths: PathSettings,
    confirm_migration: bool,
    state: State<'_, AppState>,
) -> HerdResult<PathsUpdate> {
    settings::update_paths(paths, confirm_migration, state.inner().clone()).await
}

#[tauri::command]
pub async fn get_environment_info(state: State<'_, AppState>) -> HerdResult<EnvironmentInfo> {
    settings::get_environment_info(state.inner().clone()).await
}

#[tauri::command]
pub fn check_extra_args(value: String) -> ExtraArgsCheck {
    settings::check_extra_args(value)
}

#[tauri::command]
pub async fn get_hf_auth_status() -> HerdResult<AuthStatus> {
    settings::get_hf_auth_status().await
}

#[tauri::command]
pub async fn save_hf_token(token: String) -> HerdResult<AuthStatus> {
    settings::save_hf_token(token).await
}

#[tauri::command]
pub async fn clear_hf_token() -> HerdResult<AuthStatus> {
    settings::clear_hf_token().await
}

#[tauri::command]
pub async fn clear_all_presets(state: State<'_, AppState>) -> HerdResult<()> {
    settings::clear_all_presets(state.inner().clone()).await
}

#[tauri::command]
pub async fn get_autostart_status(state: State<'_, AppState>) -> HerdResult<AutostartStatus> {
    settings::get_autostart_status(state.inner().clone()).await
}

#[tauri::command]
pub async fn install_autostart(
    state: State<'_, AppState>,
    confirm_conflict: bool,
) -> HerdResult<AutostartInstall> {
    settings::install_autostart(state.inner().clone(), confirm_conflict).await
}

#[tauri::command]
pub async fn uninstall_autostart(state: State<'_, AppState>) -> HerdResult<AutostartStatus> {
    settings::uninstall_autostart(state.inner().clone()).await
}

#[tauri::command]
pub async fn stop_autostart_server(state: State<'_, AppState>) -> HerdResult<()> {
    settings::stop_autostart_server(state.inner().clone()).await
}

#[tauri::command]
pub async fn read_autostart_log(state: State<'_, AppState>) -> HerdResult<Vec<String>> {
    settings::read_autostart_log(state.inner().clone()).await
}
