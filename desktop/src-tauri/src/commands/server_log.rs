//! The server log Herd's backend keeps, so a window opened mid-run, or
//! reopened, shows recent lines, and the pop-out log window.

use std::collections::VecDeque;
use std::sync::Mutex;

use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder, WindowEvent};

use super::server::LogEvent;
use crate::{AppState, HerdResult};

/// How many lines the buffer keeps: the limit the desktop's own log uses.
pub const LOG_CAPACITY: usize = 500;

/// The pop-out log window's label; the capabilities file names it too.
const LOG_WINDOW: &str = "log";
const LOG_WINDOW_SIZE: (f64, f64) = (900.0, 600.0);
const LOG_WINDOW_MIN: (f64, f64) = (480.0, 320.0);

/// The last `LOG_CAPACITY` log lines, engine output and Herd's own `[herd]`
/// lines alike, oldest first.
#[derive(Default)]
pub struct LogBuffer {
    lines: Mutex<VecDeque<LogEvent>>,
}

impl LogBuffer {
    /// Keeps `e`, dropping the oldest line once the buffer is full.
    pub fn push(&self, e: LogEvent) {
        let mut lines = self.lines();
        if lines.len() >= LOG_CAPACITY {
            lines.pop_front();
        }
        lines.push_back(e);
    }

    /// The kept lines, oldest first.
    pub fn snapshot(&self) -> Vec<LogEvent> {
        self.lines().iter().cloned().collect()
    }

    pub fn clear(&self) {
        self.lines().clear();
    }

    /// A panic while the lock was held leaves whole lines behind, so the
    /// buffer stays usable.
    fn lines(&self) -> std::sync::MutexGuard<'_, VecDeque<LogEvent>> {
        self.lines.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// Records `e` in Herd's log buffer, then sends it to every window as `server://log`.
pub(crate) fn push(app: &AppHandle, e: LogEvent) {
    app.state::<AppState>().log.push(e.clone());
    let _ = app.emit("server://log", e);
}

/// Herd's own lifecycle line for server `id`: `[herd] <message>` on stdout.
pub(crate) fn herd_event(id: Option<u64>, message: &str) -> LogEvent {
    LogEvent { id, stream: "stdout".into(), message: format!("[herd] {message}") }
}

/// The pop-out window's size: the one it had when it was last closed in this run, else 900×600.
pub(crate) fn log_window_size(remembered: Option<(f64, f64)>) -> (f64, f64) {
    remembered.unwrap_or(LOG_WINDOW_SIZE)
}

/// The lines Herd's backend keeps, oldest first.
#[tauri::command]
pub async fn server_log(state: State<'_, AppState>) -> HerdResult<Vec<LogEvent>> {
    Ok(state.log.snapshot())
}

/// Empties the kept log and tells every window (`server://log-cleared`).
#[tauri::command]
pub async fn clear_server_log(app: AppHandle, state: State<'_, AppState>) -> HerdResult<()> {
    state.log.clear();
    let _ = app.emit("server://log-cleared", ());
    Ok(())
}

/// Focuses the pop-out log window, or opens it when it is not open. Async,
/// because building a window from a synchronous command deadlocks on Windows.
#[tauri::command]
pub async fn open_log_window(app: AppHandle, state: State<'_, AppState>) -> HerdResult<()> {
    if let Some(window) = app.get_webview_window(LOG_WINDOW) {
        let _ = window.unminimize();
        window.show()?;
        window.set_focus()?;
        return Ok(());
    }
    let (width, height) = log_window_size(*remembered_size(&state));
    let window = WebviewWindowBuilder::new(&app, LOG_WINDOW, WebviewUrl::App("index.html?view=log".into()))
        .title("Herd — Server log")
        .inner_size(width, height)
        .min_inner_size(LOG_WINDOW_MIN.0, LOG_WINDOW_MIN.1)
        .decorations(true)
        .build()?;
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

fn remembered_size<'a>(state: &'a AppState) -> std::sync::MutexGuard<'a, Option<(f64, f64)>> {
    state.log_window_size.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buffer_keeps_the_last_500_lines() {
        let b = LogBuffer::default();
        for i in 0..(LOG_CAPACITY + 5) {
            b.push(LogEvent { id: Some(1), stream: "stdout".into(), message: i.to_string() });
        }
        let s = b.snapshot();
        assert_eq!(s.len(), LOG_CAPACITY);
        assert_eq!(s[0].message, "5");
        b.clear();
        assert!(b.snapshot().is_empty());
    }

    #[test]
    fn herd_lines_are_marked_and_the_window_size_is_remembered() {
        let line = herd_event(Some(2), "server ready");
        assert_eq!((line.id, line.stream.as_str(), line.message.as_str()), (Some(2), "stdout", "[herd] server ready"));
        assert_eq!(log_window_size(None), (900.0, 600.0));
        assert_eq!(log_window_size(Some((1200.0, 500.0))), (1200.0, 500.0));
    }
}
