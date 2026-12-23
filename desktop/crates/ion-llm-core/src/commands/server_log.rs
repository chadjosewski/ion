//! The server log ion's backend keeps, so a window opened mid-run, or
//! reopened, shows recent lines, and the pop-out log window.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use serde::Serialize;

use super::server::{cut_point, LogEvent, LOG_LINE_CUT_MARKER};
use crate::events::{EventSink, IonEvent};
use crate::{AppState, IonResult};

/// How many lines the buffer keeps: the limit the desktop's own log uses.
pub const LOG_CAPACITY: usize = 500;
/// How many bytes of line text the buffer keeps. 500 typical lines (100 to 200
/// bytes each) take a tenth of 1 MiB, and it holds at least 40 of the longest
/// lines the engine reader passes on.
pub const LOG_BYTE_CAPACITY: usize = 1024 * 1024;
/// Line text longer than this is cut to it, at a character boundary, and the
/// marker is appended. 32 KiB is above any engine line (8 KiB raw, at most
/// three times that once invalid bytes are decoded), so only one of ion's own
/// lines could reach it.
pub const LOG_MESSAGE_MAX_BYTES: usize = 32 * 1024;

/// The pop-out log window's label; the capabilities file names it too.
pub const LOG_WINDOW: &str = "log";
/// The main window's label: Tauri's default for the window the config declares.
const MAIN_WINDOW: &str = "main";
const LOG_WINDOW_SIZE: (f64, f64) = (900.0, 600.0);
pub const LOG_WINDOW_MIN: (f64, f64) = (480.0, 320.0);

/// The newest log lines, engine output and ion's own `[ion]` lines alike,
/// oldest first: at most `LOG_CAPACITY` of them, holding at most
/// `LOG_BYTE_CAPACITY` bytes of line text.
#[derive(Default)]
pub struct LogBuffer {
    lines: Mutex<Lines>,
}

#[derive(Default)]
struct Lines {
    kept: VecDeque<LogEvent>,
    /// The bytes of the kept lines' text.
    bytes: usize,
    /// The number the last recorded line got. Never reset, so a line recorded
    /// before a clear can never share a number with one recorded after it.
    last_seq: u64,
}

impl LogBuffer {
    /// Keeps `e` under the next number and returns it so numbered, dropping the
    /// oldest lines until it fits in the line and byte capacities. Text past
    /// `LOG_MESSAGE_MAX_BYTES` is cut first, so the new line always fits. The
    /// number is taken under the same lock as the line's place, so the
    /// buffer's order is the numbers' order.
    pub fn push(&self, mut e: LogEvent) -> LogEvent {
        if e.message.len() > LOG_MESSAGE_MAX_BYTES {
            let end = cut_point(e.message.as_bytes(), LOG_MESSAGE_MAX_BYTES);
            e.message.truncate(end);
            e.message.push_str(LOG_LINE_CUT_MARKER);
        }
        let size = e.message.len();
        let mut lines = self.lines();
        lines.last_seq += 1;
        e.seq = lines.last_seq;
        while lines.kept.len() >= LOG_CAPACITY
            || (!lines.kept.is_empty() && lines.bytes + size > LOG_BYTE_CAPACITY)
        {
            let Some(old) = lines.kept.pop_front() else {
                break;
            };
            lines.bytes -= old.message.len();
        }
        lines.bytes += size;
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
        lines.bytes = 0;
        lines.last_seq
    }

    /// A panic while the lock was held leaves whole lines behind, so the
    /// buffer stays usable.
    fn lines(&self) -> std::sync::MutexGuard<'_, Lines> {
        self.lines
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// Records `e` in ion's log buffer, then sends it, with its number, through `sink` as `server://log`.
pub(crate) fn push(log: &LogBuffer, sink: &dyn EventSink, e: LogEvent) {
    let e = log.push(e);
    sink.emit(IonEvent::ServerLog(e));
}

/// ion's own lifecycle line for server `id`: `[ion] <message>` on stdout.
pub(crate) fn ion_event(id: u64, message: &str) -> LogEvent {
    LogEvent {
        id: Some(id),
        stream: "stdout".into(),
        message: format!("[ion] {message}"),
        seq: 0,
        server_id: id,
    }
}

/// The pop-out window's size: the one it had when it was last closed in this run, else 900×600.
pub fn log_window_size(remembered: Option<(f64, f64)>) -> (f64, f64) {
    remembered.unwrap_or(LOG_WINDOW_SIZE)
}

/// The lines ion's backend keeps, oldest first.
pub async fn server_log(state: AppState) -> IonResult<Vec<LogEvent>> {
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
pub async fn clear_server_log(state: AppState, sink: Arc<dyn EventSink>) -> IonResult<()> {
    clear_log(&state.log, &*sink);
    Ok(())
}

/// Empties `log` and sends `server://log-cleared` through `sink`.
pub(crate) fn clear_log(log: &LogBuffer, sink: &dyn EventSink) {
    let through = log.clear();
    sink.emit(IonEvent::ServerLogCleared(LogCleared { through }));
}

pub fn remembered_size<'a>(state: &'a AppState) -> std::sync::MutexGuard<'a, Option<(f64, f64)>> {
    state
        .log_window_size
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Whether a close request on the window labelled `label` also closes the
/// log window: only the main window's does.
pub fn closes_log_window(label: &str, close_requested: bool) -> bool {
    close_requested && label == MAIN_WINDOW
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_closing_the_main_window_closes_the_log_window() {
        assert!(closes_log_window("main", true));
        assert!(!closes_log_window("main", false), "only a close request");
        assert!(
            !closes_log_window(LOG_WINDOW, true),
            "the log window closes alone"
        );
    }

    #[test]
    fn buffer_keeps_the_last_500_lines() {
        let b = LogBuffer::default();
        for i in 0..(LOG_CAPACITY + 5) {
            b.push(LogEvent {
                id: Some(1),
                stream: "stdout".into(),
                message: i.to_string(),
                seq: 0,
                server_id: 1,
            });
        }
        let s = b.snapshot();
        assert_eq!(s.len(), LOG_CAPACITY);
        assert_eq!(s[0].message, "5");
        assert_eq!(
            b.clear(),
            (LOG_CAPACITY + 5) as u64,
            "a clear names the last line it covers"
        );
        assert!(b.snapshot().is_empty());
        assert_eq!(
            b.clear(),
            (LOG_CAPACITY + 5) as u64,
            "an empty buffer still names the last number given"
        );
        let payload = serde_json::to_value(LogCleared { through: 7 }).unwrap();
        assert_eq!(
            payload,
            serde_json::json!({ "through": 7 }),
            "the event's payload"
        );
    }

    fn line(message: String) -> LogEvent {
        LogEvent {
            id: Some(1),
            stream: "stderr".into(),
            message,
            seq: 0,
            server_id: 1,
        }
    }

    fn kept_bytes(b: &LogBuffer) -> usize {
        b.snapshot().iter().map(|e| e.message.len()).sum()
    }

    /// Long lines are dropped oldest first once their text passes the byte
    /// capacity, before the line count is reached; a clear starts the count
    /// of bytes over, and numbering is unchanged.
    #[test]
    fn buffer_keeps_at_most_its_byte_capacity() {
        let b = LogBuffer::default();
        let long = 8 * 1024;
        let fill = |b: &LogBuffer| {
            let mut last = 0;
            for i in 0..(2 * LOG_BYTE_CAPACITY / long) {
                last = b.push(line(format!("{i:0long$}"))).seq;
            }
            last
        };
        let last = fill(&b);
        let kept = b.snapshot();
        assert!(kept_bytes(&b) <= LOG_BYTE_CAPACITY, "{}", kept_bytes(&b));
        assert!(
            kept_bytes(&b) > LOG_BYTE_CAPACITY - long,
            "{}",
            kept_bytes(&b)
        );
        assert!(kept.len() < LOG_CAPACITY);
        let seqs: Vec<u64> = kept.iter().map(|e| e.seq).collect();
        let first = last - kept.len() as u64 + 1;
        assert_eq!(
            seqs,
            (first..=last).collect::<Vec<u64>>(),
            "the newest, in order"
        );
        assert_eq!(b.clear(), last);
        let again = fill(&b);
        assert_eq!(b.snapshot().len(), kept.len(), "a clear frees its bytes");
        assert_eq!(b.snapshot()[0].seq, again - kept.len() as u64 + 1);
    }

    /// A line too long for the buffer is kept, and sent, cut with the marker,
    /// so one line can never take the buffer past its byte capacity.
    #[test]
    fn a_line_longer_than_any_engine_line_is_cut_when_kept() {
        let b = LogBuffer::default();
        b.push(line("before".into()));
        let text = format!("[ion] {}", "\u{2580}".repeat(LOG_BYTE_CAPACITY));
        let sent = b.push(line(text.clone()));
        let kept = b.snapshot();
        assert_eq!(kept.last().unwrap().message, sent.message);
        assert!(sent.message.ends_with(LOG_LINE_CUT_MARKER));
        let head = sent.message.strip_suffix(LOG_LINE_CUT_MARKER).unwrap();
        assert!(text.starts_with(head));
        assert!(head.len() <= LOG_MESSAGE_MAX_BYTES && head.len() > LOG_MESSAGE_MAX_BYTES - 3);
        assert_eq!(kept[0].message, "before");
        assert!(kept_bytes(&b) <= LOG_BYTE_CAPACITY);
    }

    /// Text of exactly `LOG_MESSAGE_MAX_BYTES` is kept as it is; one byte more
    /// is cut back to it.
    #[test]
    fn a_line_of_exactly_the_message_limit_is_kept_whole() {
        let b = LogBuffer::default();
        let exact = "m".repeat(LOG_MESSAGE_MAX_BYTES);
        assert_eq!(b.push(line(exact.clone())).message, exact);
        let over = format!("{exact}n");
        assert_eq!(
            b.push(line(over)).message,
            format!("{exact}{LOG_LINE_CUT_MARKER}")
        );
        let kept: Vec<String> = b.snapshot().into_iter().map(|e| e.message).collect();
        assert_eq!(
            kept,
            [exact.clone(), format!("{exact}{LOG_LINE_CUT_MARKER}")]
        );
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
                        .map(|i| {
                            b.push(LogEvent {
                                id: Some(1),
                                stream: "stdout".into(),
                                message: format!("{w}-{i}"),
                                seq: 0,
                                server_id: 1,
                            })
                            .seq
                        })
                        .collect::<Vec<u64>>()
                })
            })
            .collect();
        let mut all = Vec::new();
        for writer in writers {
            let seqs = writer.join().unwrap();
            assert!(
                seqs.windows(2).all(|w| w[0] < w[1]),
                "one writer's lines are numbered in its order"
            );
            all.extend(seqs);
        }
        all.sort_unstable();
        let total = (WRITERS * LINES) as u64;
        assert_eq!(
            all,
            (1..=total).collect::<Vec<u64>>(),
            "each line has its own number, none skipped"
        );
        let kept: Vec<u64> = b.snapshot().iter().map(|e| e.seq).collect();
        assert_eq!(
            kept,
            ((total - LOG_CAPACITY as u64 + 1)..=total).collect::<Vec<u64>>(),
            "the buffer is in number order"
        );
        b.clear();
        let after = b.push(LogEvent {
            id: None,
            stream: "stdout".into(),
            message: "after".into(),
            seq: 0,
            server_id: 1,
        });
        assert_eq!(after.seq, total + 1, "a clear does not reuse numbers");
        assert_eq!(
            b.snapshot()[0].seq,
            total + 1,
            "the backlog carries the number"
        );
    }

    #[test]
    fn ion_lines_are_marked_and_the_window_size_is_remembered() {
        let line = ion_event(2, "server ready");
        assert_eq!(
            (line.id, line.stream.as_str(), line.message.as_str()),
            (Some(2), "stdout", "[ion] server ready")
        );
        assert_eq!(line.server_id, 2);
        assert_eq!(log_window_size(None), (900.0, 600.0));
        assert_eq!(log_window_size(Some((1200.0, 500.0))), (1200.0, 500.0));
    }
}
