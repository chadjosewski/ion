//! Model list, catalog and download commands.

use tauri::{AppHandle, State};

use crate::commands::models::{
    self, CatalogEntry, DeletePlan, DownloadOutcome, DownloadSnapshot, ModelEntry, PictureChoice,
    WholeRepoPlan,
};
use crate::tauri_sink::sink;
use crate::{AppState, IonResult};

#[tauri::command]
pub async fn list_models(state: State<'_, AppState>) -> IonResult<Vec<ModelEntry>> {
    models::list_models(state.inner().clone()).await
}

#[tauri::command]
pub async fn delete_model(
    state: State<'_, AppState>,
    path: String,
    plan_id: String,
    include_optional: bool,
    review: Option<String>,
    include_picture: Option<bool>,
) -> IonResult<()> {
    models::delete_model(
        state.inner().clone(),
        path,
        plan_id,
        include_optional,
        review,
        include_picture,
    )
    .await
}

#[tauri::command]
pub async fn delete_plan(state: State<'_, AppState>, path: String) -> IonResult<DeletePlan> {
    models::delete_plan(state.inner().clone(), path).await
}

/// Deprecated: Home reads the typed usage `delete_plan` returns.
#[tauri::command]
pub async fn model_usage(state: State<'_, AppState>, path: String) -> IonResult<Vec<String>> {
    models::model_usage(state.inner().clone(), path).await
}

#[tauri::command]
pub fn list_model_catalog() -> Vec<CatalogEntry> {
    models::list_model_catalog()
}

#[tauri::command]
pub async fn check_hf_auth() -> IonResult<bool> {
    models::check_hf_auth().await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn download_model(
    app: AppHandle,
    state: State<'_, AppState>,
    repo_id: String,
    quant: Option<String>,
    confirm_all: Option<bool>,
    request_id: Option<String>,
    plan: Option<WholeRepoPlan>,
    picture: Option<PictureChoice>,
) -> IonResult<DownloadOutcome> {
    models::download_model(
        state.inner().clone(),
        sink(&app),
        repo_id,
        quant,
        confirm_all,
        request_id,
        plan,
        picture,
    )
    .await
}

#[tauri::command]
pub fn cancel_download(request_id: Option<String>) -> bool {
    models::cancel_download(request_id)
}

/// The running download and its progress, so a reloaded window can show it
/// and cancel it.
#[tauri::command]
pub fn get_download_state() -> Option<DownloadSnapshot> {
    models::download_state()
}
