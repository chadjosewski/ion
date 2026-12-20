//! Server log commands and the pop-out log window.

use tauri::{
    AppHandle, Manager, Runtime, State, WebviewUrl, WebviewWindowBuilder, Window, WindowEvent,
};

use crate::commands::server::LogEvent;
use crate::commands::server_log::{
    self, closes_log_window, log_window_size, remembered_size, LOG_WINDOW, LOG_WINDOW_MIN,
};
use crate::tauri_sink::sink;
use crate::{AppState, IonResult};

#[tauri::command]
pub async fn server_log(state: State<'_, AppState>) -> IonResult<Vec<LogEvent>> {
    server_log::server_log(state.inner().clone()).await
}

#[tauri::command]
pub async fn clear_server_log(app: AppHandle, state: State<'_, AppState>) -> IonResult<()> {
    server_log::clear_server_log(state.inner().clone(), sink(&app)).await
}

/// Focuses the pop-out log window, or opens it when it is not open. Async,
/// because building a window from a synchronous command deadlocks on Windows.
#[tauri::command]
pub async fn open_log_window(app: AppHandle, state: State<'_, AppState>) -> IonResult<()> {
    if let Some(window) = app.get_webview_window(LOG_WINDOW) {
        let _ = window.unminimize();
        window.show().map_err(|_| {
            crate::IonError::internal(
                "Cannot show the server log window. Close it and try Pop out again.".into(),
            )
        })?;
        window.set_focus().map_err(|_| {
            crate::IonError::internal(
                "Cannot focus the server log window. Select it from the taskbar or reopen it."
                    .into(),
            )
        })?;
        return Ok(());
    }
    let (width, height) = log_window_size(*remembered_size(&state));
    let built = WebviewWindowBuilder::new(
        &app,
        LOG_WINDOW,
        WebviewUrl::App("index.html?view=log".into()),
    )
    .title("ion — Server log")
    .inner_size(width, height)
    .min_inner_size(LOG_WINDOW_MIN.0, LOG_WINDOW_MIN.1)
    .decorations(true)
    .build();
    let window = match built {
        Ok(window) => window,
        // A second quick Pop out passed the lookup before the first window
        // was registered: the window it lost to is the one to focus.
        Err(e) => {
            let Some(window) = app.get_webview_window(LOG_WINDOW) else {
                return Err(crate::IonError::internal(format!(
                    "Cannot open the server log window: {e}. Restart ion and try again."
                )));
            };
            let _ = window.unminimize();
            window.show().map_err(|_| {
                crate::IonError::internal(
                    "Cannot show the server log window. Close it and try Pop out again.".into(),
                )
            })?;
            window.set_focus().map_err(|_| {
                crate::IonError::internal(
                    "Cannot focus the server log window. Select it from the taskbar or reopen it."
                        .into(),
                )
            })?;
            return Ok(());
        }
    };
    #[cfg(target_os = "linux")]
    {
        let built = window.clone();
        // GTK is for the main thread only.
        let _ = app.run_on_main_thread(move || crate::title_bar::show_window_buttons(&built));
    }
    let closing = window.clone();
    window.on_window_event(move |event| {
        if !matches!(event, WindowEvent::CloseRequested { .. }) {
            return;
        }
        let (Ok(size), Ok(scale)) = (closing.inner_size(), closing.scale_factor()) else {
            return;
        };
        // The builder takes logical sizes; the window reports physical ones.
        let size = size.to_logical::<f64>(scale);
        // A minimized window reports a size it was never given.
        if size.width < LOG_WINDOW_MIN.0 || size.height < LOG_WINDOW_MIN.1 {
            return;
        }
        let state = closing.state::<AppState>();
        *remembered_size(&state) = Some((size.width, size.height));
    });
    Ok(())
}

/// Closing the main window closes the pop-out log window too, so the last
/// window closes, `RunEvent::Exit` fires and the managed server stops, as it
/// does with no log window open.
pub fn close_log_window_with_main<R: Runtime>(window: &Window<R>, event: &WindowEvent) {
    if !closes_log_window(
        window.label(),
        matches!(event, WindowEvent::CloseRequested { .. }),
    ) {
        return;
    }
    if let Some(log) = window.app_handle().get_webview_window(LOG_WINDOW) {
        let _ = log.close();
    }
}
