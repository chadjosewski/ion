//! Model list, catalog and download commands.

use tauri::{AppHandle, State};

use crate::commands::models::{self, CatalogEntry, DownloadOutcome, ModelEntry};
use crate::tauri_sink::sink;
use crate::{AppState, HerdResult};

#[tauri::command]
pub async fn list_models(state: State<'_, AppState>) -> HerdResult<Vec<ModelEntry>> {
    models::list_models(state.inner().clone()).await
}

#[tauri::command]
pub async fn delete_model(state: State<'_, AppState>, path: String) -> HerdResult<()> {
    models::delete_model(state.inner().clone(), path).await
}

#[tauri::command]
pub async fn model_usage(state: State<'_, AppState>, path: String) -> HerdResult<Vec<String>> {
    models::model_usage(state.inner().clone(), path).await
}

#[tauri::command]
pub fn list_model_catalog() -> Vec<CatalogEntry> {
    models::list_model_catalog()
}

#[tauri::command]
pub async fn check_hf_auth() -> HerdResult<bool> {
    models::check_hf_auth().await
}

#[tauri::command]
pub async fn download_model(
    app: AppHandle,
    state: State<'_, AppState>,
    repo_id: String,
    quant: Option<String>,
    confirm_all: Option<bool>,
    request_id: Option<String>,
) -> HerdResult<DownloadOutcome> {
    models::download_model(
        state.inner().clone(),
        sink(&app),
        repo_id,
        quant,
        confirm_all,
        request_id,
    )
    .await
}

#[tauri::command]
pub fn cancel_download(request_id: Option<String>) -> bool {
    models::cancel_download(request_id)
}
