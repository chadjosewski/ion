//! Opening a Hugging Face page or a loopback address in the system browser,
//! and a model's folder in the file manager.

use tauri::State;

use crate::commands::open_url;
use crate::{AppState, IonResult};

#[tauri::command]
pub async fn open_external_url(url: String) -> IonResult<()> {
    open_url::open_external_url(url).await
}

#[tauri::command]
pub async fn open_model_folder(state: State<'_, AppState>, path: String) -> IonResult<()> {
    open_url::open_model_folder(state.inner().clone(), path).await
}
