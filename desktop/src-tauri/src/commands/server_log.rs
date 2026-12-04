//! The server log Herd's backend keeps, so a window opened mid-run, or
//! reopened, shows recent lines, and the pop-out log window.

use std::collections::VecDeque;
use std::sync::Mutex;

use serde::Serialize;

use tauri::{AppHandle, Manager, Runtime, State, WebviewUrl, WebviewWindowBuilder, Window, WindowEvent};

use super::server::LogEvent;
use crate::events::{EventSink, HerdEvent};
use crate::{AppState, HerdResult};

/// How many lines the buffer keeps: the limit the desktop's own log uses.
pub const LOG_CAPACITY: usize = 500;

/// The pop-out log window's label; the capabilities file names it too.
const LOG_WINDOW: &str = "log";
/// The main window's label: Tauri's default for the window the config declares.
const MAIN_WINDOW: &str = "main";
const LOG_WINDOW_SIZE: (f64, f64) = (900.0, 600.0);
const LOG_WINDOW_MIN: (f64, f64) = (480.0, 320.0);

/// The last `LOG_CAPACITY` log lines, engine output and Herd's own `[herd]`
/// lines alike, oldest first.
#[derive(Default)]
pub struct LogBuffer {
    lines: Mutex<Lines>,
}

#[derive(Default)]
struct Lines {
    kept: VecDeque<LogEvent>,
    /// The number the last recorded line got. Never reset, so a line recorded
    /// before a clear can never share a number with one recorded after it.
    last_seq: u64,
}

impl LogBuffer {
    /// Keeps `e` under the next number and returns it so numbered, dropping the
    /// oldest line once the buffer is full. The number is taken under the same
    /// lock as the line's place, so the buffer's order is the numbers' order.
    pub fn push(&self, mut e: LogEvent) -> LogEvent {
        let mut lines = self.lines();
        lines.last_seq += 1;
        e.seq = lines.last_seq;
        if lines.kept.len() >= LOG_CAPACITY {
            lines.kept.pop_front();
        }
        lines.kept.push_back(e.clone());
        e
    }

    /// The kept lines, oldest first.
    pub fn snapshot(&self) -> Vec<LogEvent> {
        self.lines().kept.iter().cloned().collect()
    }

    /// Empties the buffer and returns the number of the last line recorded
    /// before the clear, read under the same lock: every line numbered above
    /// it was recorded after the clear.
    pub fn clear(&self) -> u64 {
        let mut lines = self.lines();
        lines.kept.clear();
        lines.last_seq
    }

    /// A panic while the lock was held leaves whole lines behind, so the
    /// buffer stays usable.
    fn lines(&self) -> std::sync::MutexGuard<'_, Lines> {
        self.lines.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// Records `e` in Herd's log buffer, then sends it, with its number, through `sink` as `server://log`.
pub(crate) fn push(log: &LogBuffer, sink: &dyn EventSink, e: LogEvent) {
    let e = log.push(e);
    sink.emit(HerdEvent::ServerLog(e));
}

/// Herd's own lifecycle line for server `id`: `[herd] <message>` on stdout.
pub(crate) fn herd_event(id: Option<u64>, message: &str) -> LogEvent {
    LogEvent { id, stream: "stdout".into(), message: format!("[herd] {message}"), seq: 0 }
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

/// `server://log-cleared`: the clear covers every line numbered up to
/// `through`. Lines and this event can reach a window in either order, so a
/// window keeps the lines numbered above it and drops the others, whenever
/// they arrive.
#[derive(Debug, Clone, Copy, Serialize, PartialEq)]
pub struct LogCleared {
    pub through: u64,
}

/// Empties the kept log and tells every window (`server://log-cleared`).
#[tauri::command]
pub async fn clear_server_log(app: AppHandle, state: State<'_, AppState>) -> HerdResult<()> {
    clear_log(&state.log, &*crate::tauri_sink::sink(&app));
    Ok(())
}

/// Empties `log` and sends `server://log-cleared` through `sink`.
pub(crate) fn clear_log(log: &LogBuffer, sink: &dyn EventSink) {
    let through = log.clear();
    sink.emit(HerdEvent::ServerLogCleared(LogCleared { through }));
}

/// Focuses the pop-out log window, or opens it when it is not open. Async,
/// because building a window from a synchronous command deadlocks on Windows.
#[tauri::command]
pub async fn open_log_window(app: AppHandle, state: State<'_, AppState>) -> HerdResult<()> {
    if let Some(window) = app.get_webview_window(LOG_WINDOW) {
        let _ = window.unminimize();
        window.show().map_err(|_| crate::HerdError::internal("Cannot show the server log window. Close it and try Pop out again.".into()))?;
        window.set_focus().map_err(|_| crate::HerdError::internal("Cannot focus the server log window. Select it from the taskbar or reopen it.".into()))?;
        return Ok(());
    }
    let (width, height) = log_window_size(*remembered_size(&state));
    let built = WebviewWindowBuilder::new(&app, LOG_WINDOW, WebviewUrl::App("index.html?view=log".into()))
        .title("Herd — Server log")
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
                return Err(crate::HerdError::internal(format!("Cannot open the server log window: {e}. Restart Herd and try again.")));
            };
            let _ = window.unminimize();
            window.show().map_err(|_| crate::HerdError::internal("Cannot show the server log window. Close it and try Pop out again.".into()))?;
            window.set_focus().map_err(|_| crate::HerdError::internal("Cannot focus the server log window. Select it from the taskbar or reopen it.".into()))?;
            return Ok(());
        }
    };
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

/// Closing the main window closes the pop-out log window too, so the last
/// window closes, `RunEvent::Exit` fires and the managed server stops, as it
/// does with no log window open.
pub fn close_log_window_with_main<R: Runtime>(window: &Window<R>, event: &WindowEvent) {
    if !closes_log_window(window.label(), matches!(event, WindowEvent::CloseRequested { .. })) {
        return;
    }
    if let Some(log) = window.app_handle().get_webview_window(LOG_WINDOW) {
        let _ = log.close();
    }
}

/// Whether a close request on the window labelled `label` also closes the
/// log window: only the main window's does.
fn closes_log_window(label: &str, close_requested: bool) -> bool {
    close_requested && label == MAIN_WINDOW
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_closing_the_main_window_closes_the_log_window() {
        assert!(closes_log_window("main", true));
        assert!(!closes_log_window("main", false), "only a close request");
        assert!(!closes_log_window(LOG_WINDOW, true), "the log window closes alone");
    }

    #[test]
    fn buffer_keeps_the_last_500_lines() {
        let b = LogBuffer::default();
        for i in 0..(LOG_CAPACITY + 5) {
            b.push(LogEvent { id: Some(1), stream: "stdout".into(), message: i.to_string(), seq: 0 });
        }
        let s = b.snapshot();
        assert_eq!(s.len(), LOG_CAPACITY);
        assert_eq!(s[0].message, "5");
        assert_eq!(b.clear(), (LOG_CAPACITY + 5) as u64, "a clear names the last line it covers");
        assert!(b.snapshot().is_empty());
        assert_eq!(b.clear(), (LOG_CAPACITY + 5) as u64, "an empty buffer still names the last number given");
        let payload = serde_json::to_value(LogCleared { through: 7 }).unwrap();
        assert_eq!(payload, serde_json::json!({ "through": 7 }), "the event's payload");
    }

    #[test]
    fn every_line_gets_the_next_number_even_from_concurrent_writers() {
        const WRITERS: usize = 8;
        const LINES: usize = 200;
        let b = std::sync::Arc::new(LogBuffer::default());
        let writers: Vec<_> = (0..WRITERS)
            .map(|w| {
                let b = b.clone();
                std::thread::spawn(move || {
                    (0..LINES)
                        .map(|i| b.push(LogEvent { id: Some(1), stream: "stdout".into(), message: format!("{w}-{i}"), seq: 0 }).seq)
                        .collect::<Vec<u64>>()
                })
            })
            .collect();
        let mut all = Vec::new();
        for writer in writers {
            let seqs = writer.join().unwrap();
            assert!(seqs.windows(2).all(|w| w[0] < w[1]), "one writer's lines are numbered in its order");
            all.extend(seqs);
        }
        all.sort_unstable();
        let total = (WRITERS * LINES) as u64;
        assert_eq!(all, (1..=total).collect::<Vec<u64>>(), "each line has its own number, none skipped");
        let kept: Vec<u64> = b.snapshot().iter().map(|e| e.seq).collect();
        assert_eq!(kept, ((total - LOG_CAPACITY as u64 + 1)..=total).collect::<Vec<u64>>(), "the buffer is in number order");
        b.clear();
        let after = b.push(LogEvent { id: None, stream: "stdout".into(), message: "after".into(), seq: 0 });
        assert_eq!(after.seq, total + 1, "a clear does not reuse numbers");
        assert_eq!(b.snapshot()[0].seq, total + 1, "the backlog carries the number");
    }

    #[test]
    fn herd_lines_are_marked_and_the_window_size_is_remembered() {
        let line = herd_event(Some(2), "server ready");
        assert_eq!((line.id, line.stream.as_str(), line.message.as_str()), (Some(2), "stdout", "[herd] server ready"));
        assert_eq!(log_window_size(None), (900.0, 600.0));
        assert_eq!(log_window_size(Some((1200.0, 500.0))), (1200.0, 500.0));
    }
}
