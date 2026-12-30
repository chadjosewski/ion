//! Settings, paths, Hugging Face token and autostart commands.

use tauri::State;

use crate::commands::presets::removal::{AutostartAnswer, PresetRemoval};
use crate::commands::settings::{
    self, AutostartInstall, AutostartStatus, EnvironmentInfo, ExtraArgsCheck, IonDefaults,
    PathsUpdate, Settings, WebPagesCheck,
};
use crate::hf_auth::AuthStatus;
use crate::paths::PathSettings;
use crate::{AppState, IonResult};

#[tauri::command]
pub async fn get_settings(state: State<'_, AppState>) -> IonResult<Settings> {
    settings::get_settings(state.inner().clone()).await
}

#[tauri::command]
pub async fn update_settings(
    settings: Settings,
    drop_markers: Option<Vec<String>>,
    state: State<'_, AppState>,
) -> IonResult<Settings> {
    settings::update_settings(settings, drop_markers, state.inner().clone()).await
}

#[tauri::command]
pub async fn get_ion_defaults(state: State<'_, AppState>) -> IonResult<IonDefaults> {
    settings::get_ion_defaults(state.inner().clone()).await
}

#[tauri::command]
pub async fn keep_setting_value(
    state: State<'_, AppState>,
    field: String,
) -> IonResult<IonDefaults> {
    settings::keep_setting_value(state.inner().clone(), field).await
}

#[tauri::command]
pub async fn use_ion_default(state: State<'_, AppState>, field: String) -> IonResult<IonDefaults> {
    settings::use_ion_default(state.inner().clone(), field).await
}

#[tauri::command]
pub async fn dismiss_defaults_notice(state: State<'_, AppState>) -> IonResult<IonDefaults> {
    settings::dismiss_defaults_notice(state.inner().clone()).await
}

#[tauri::command]
pub async fn get_paths(state: State<'_, AppState>) -> IonResult<PathSettings> {
    settings::get_paths(state.inner().clone()).await
}

#[tauri::command]
pub async fn get_unused_engine_path(state: State<'_, AppState>) -> IonResult<Option<String>> {
    settings::get_unused_engine_path(state.inner().clone()).await
}

#[tauri::command]
pub async fn forget_unused_engine_path(
    state: State<'_, AppState>,
    stored: String,
) -> IonResult<()> {
    settings::forget_unused_engine_path(state.inner().clone(), stored).await
}

#[tauri::command]
pub async fn update_paths(
    paths: PathSettings,
    confirm_migration: bool,
    state: State<'_, AppState>,
) -> IonResult<PathsUpdate> {
    settings::update_paths(paths, confirm_migration, state.inner().clone()).await
}

#[tauri::command]
pub async fn get_environment_info(state: State<'_, AppState>) -> IonResult<EnvironmentInfo> {
    settings::get_environment_info(state.inner().clone()).await
}

#[tauri::command]
pub async fn check_extra_args(
    value: String,
    state: State<'_, AppState>,
) -> IonResult<ExtraArgsCheck> {
    settings::check_extra_args(state.inner().clone(), value).await
}

#[tauri::command]
pub fn check_web_pages(value: String) -> WebPagesCheck {
    settings::check_web_pages(value)
}

#[tauri::command]
pub async fn get_hf_auth_status() -> IonResult<AuthStatus> {
    settings::get_hf_auth_status().await
}

#[tauri::command]
pub async fn save_hf_token(token: String) -> IonResult<AuthStatus> {
    settings::save_hf_token(token).await
}

#[tauri::command]
pub async fn clear_hf_token() -> IonResult<AuthStatus> {
    settings::clear_hf_token().await
}

#[tauri::command]
pub async fn clear_all_presets(
    state: State<'_, AppState>,
    autostart: Option<AutostartAnswer>,
) -> IonResult<PresetRemoval> {
    settings::clear_all_presets(state.inner().clone(), autostart).await
}

#[tauri::command]
pub async fn get_autostart_status(state: State<'_, AppState>) -> IonResult<AutostartStatus> {
    settings::get_autostart_status(state.inner().clone()).await
}

#[tauri::command]
pub async fn install_autostart(
    state: State<'_, AppState>,
    confirm_conflict: bool,
) -> IonResult<AutostartInstall> {
    settings::install_autostart(state.inner().clone(), confirm_conflict).await
}

#[tauri::command]
pub async fn set_autostart_recovery(
    state: State<'_, AppState>,
    enabled: bool,
) -> IonResult<AutostartStatus> {
    settings::set_autostart_recovery(state.inner().clone(), enabled).await
}

#[tauri::command]
pub async fn uninstall_autostart(state: State<'_, AppState>) -> IonResult<AutostartStatus> {
    settings::uninstall_autostart(state.inner().clone()).await
}

#[tauri::command]
pub async fn stop_autostart_server(state: State<'_, AppState>) -> IonResult<()> {
    settings::stop_autostart_server(state.inner().clone()).await
}

#[tauri::command]
pub async fn read_autostart_log(state: State<'_, AppState>) -> IonResult<Vec<String>> {
    settings::read_autostart_log(state.inner().clone()).await
}
