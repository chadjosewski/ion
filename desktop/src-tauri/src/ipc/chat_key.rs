//! **Copy API key**: the core reads Herd's engine key and hands it only to
//! this clipboard writer; the command returns a status, never key bytes.

use tauri::{AppHandle, State};
use tauri_plugin_clipboard_manager::ClipboardExt;

use crate::commands::chat_key::{self, CopyKeyStatus};
use crate::{AppState, HerdError, HerdResult};

#[tauri::command]
pub async fn copy_engine_key(
    app: AppHandle,
    state: State<'_, AppState>,
) -> HerdResult<CopyKeyStatus> {
    chat_key::copy_engine_key(state.inner().clone(), move |key| {
        app.clipboard().write_text(key).map_err(|_| {
            HerdError::internal(
                "Herd could not use the clipboard. Check clipboard access and try Copy API key again."
                    .into(),
            )
        })
    })
    .await
}
