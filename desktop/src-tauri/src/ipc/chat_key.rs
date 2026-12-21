//! **Copy API key**: the core reads ion's engine key and hands it only to
//! this clipboard writer; the command returns a status, never key bytes.

use tauri::{AppHandle, State};
#[cfg(not(target_os = "linux"))]
use tauri_plugin_clipboard_manager::ClipboardExt;

use crate::commands::chat_key::{self, CopyKeyStatus};
use crate::{AppState, IonError, IonResult};

#[tauri::command]
pub async fn copy_engine_key(
    app: AppHandle,
    state: State<'_, AppState>,
) -> IonResult<CopyKeyStatus> {
    chat_key::copy_engine_key(state.inner().clone(), move |key| write_clipboard(&app, key)).await
}

fn clipboard_error() -> IonError {
    IonError::internal(
        "ion could not use the clipboard. Check clipboard access and try Copy API key again."
            .into(),
    )
}

/// GTK owns ion's window, so its clipboard reaches other apps under Wayland
/// too. The clipboard plugin needs a compositor that offers the data-control
/// protocol; GNOME does not, and the plugin's X11 fallback never reached
/// Wayland apps there.
#[cfg(target_os = "linux")]
fn write_clipboard(app: &AppHandle, key: &str) -> IonResult<()> {
    let key = key.to_owned();
    let (done, wait) = std::sync::mpsc::channel();
    app.run_on_main_thread(move || {
        gtk::Clipboard::get(&gtk::gdk::SELECTION_CLIPBOARD).set_text(&key);
        let _ = done.send(());
    })
    .map_err(|_| clipboard_error())?;
    wait.recv_timeout(std::time::Duration::from_secs(5))
        .map_err(|_| clipboard_error())
}

#[cfg(not(target_os = "linux"))]
fn write_clipboard(app: &AppHandle, key: &str) -> IonResult<()> {
    app.clipboard()
        .write_text(key)
        .map_err(|_| clipboard_error())
}
