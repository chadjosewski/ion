//! The events Herd sends to its windows, free of Tauri: each `HerdEvent`
//! holds its payload and knows its name, and an `EventSink` delivers it. The
//! desktop's sink is `tauri_sink::TauriSink`.

use serde::{Serialize, Serializer};

use crate::commands::models::{
    DownloadCancelled, DownloadErrorEvent, DownloadFinished, DownloadProgress, DownloadStarted,
};
use crate::commands::server::{ExitEvent, LogEvent};
use crate::commands::server_log::LogCleared;
use crate::state::ServerState;

/// One event and its payload. It serializes as its payload alone, so the
/// wire bytes are the payload's own.
#[derive(Debug, Clone)]
pub enum HerdEvent {
    /// `server://log`: one numbered log line.
    ServerLog(LogEvent),
    /// `server://log-cleared`: the kept log was emptied.
    ServerLogCleared(LogCleared),
    /// `server://started`: the server process started.
    ServerStarted(ServerState),
    /// `server://ready`: the engine's readiness endpoint answered.
    ServerReady(ServerState),
    /// `server://stopping`: a stop began, or gave up.
    ServerStopping(ServerState),
    /// `server://exited`: the server process was reaped.
    ServerExited(ExitEvent),
    /// `download://started`.
    #[cfg_attr(not(test), expect(dead_code))]
    DownloadStarted(DownloadStarted),
    /// `download://progress`.
    #[cfg_attr(not(test), expect(dead_code))]
    DownloadProgress(DownloadProgress),
    /// `download://finished`.
    #[cfg_attr(not(test), expect(dead_code))]
    DownloadFinished(DownloadFinished),
    /// `download://error`.
    #[cfg_attr(not(test), expect(dead_code))]
    DownloadError(DownloadErrorEvent),
    /// `download://cancelled`.
    #[cfg_attr(not(test), expect(dead_code))]
    DownloadCancelled(DownloadCancelled),
}

impl HerdEvent {
    /// The event's name on the wire.
    pub fn name(&self) -> &'static str {
        match self {
            HerdEvent::ServerLog(_) => "server://log",
            HerdEvent::ServerLogCleared(_) => "server://log-cleared",
            HerdEvent::ServerStarted(_) => "server://started",
            HerdEvent::ServerReady(_) => "server://ready",
            HerdEvent::ServerStopping(_) => "server://stopping",
            HerdEvent::ServerExited(_) => "server://exited",
            HerdEvent::DownloadStarted(_) => "download://started",
            HerdEvent::DownloadProgress(_) => "download://progress",
            HerdEvent::DownloadFinished(_) => "download://finished",
            HerdEvent::DownloadError(_) => "download://error",
            HerdEvent::DownloadCancelled(_) => "download://cancelled",
        }
    }
}

impl Serialize for HerdEvent {
    /// The payload, serialized directly rather than through
    /// `serde_json::Value`, which would reorder its keys.
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            HerdEvent::ServerLog(payload) => payload.serialize(serializer),
            HerdEvent::ServerLogCleared(payload) => payload.serialize(serializer),
            HerdEvent::ServerStarted(payload)
            | HerdEvent::ServerReady(payload)
            | HerdEvent::ServerStopping(payload) => payload.serialize(serializer),
            HerdEvent::ServerExited(payload) => payload.serialize(serializer),
            HerdEvent::DownloadStarted(payload) => payload.serialize(serializer),
            HerdEvent::DownloadProgress(payload) => payload.serialize(serializer),
            HerdEvent::DownloadFinished(payload) => payload.serialize(serializer),
            HerdEvent::DownloadError(payload) => payload.serialize(serializer),
            HerdEvent::DownloadCancelled(payload) => payload.serialize(serializer),
        }
    }
}

/// Where Herd's events go. Sending never fails the sender.
pub trait EventSink: Send + Sync {
    fn emit(&self, event: HerdEvent);
}

/// A sink that keeps every event it is sent, for tests.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct RecordingSink {
    events: std::sync::Mutex<Vec<HerdEvent>>,
}

#[cfg(test)]
impl RecordingSink {
    /// The events sent so far, oldest first, leaving none kept.
    pub(crate) fn take(&self) -> Vec<HerdEvent> {
        std::mem::take(&mut *self.events.lock().unwrap())
    }
}

#[cfg(test)]
impl EventSink for RecordingSink {
    fn emit(&self, event: HerdEvent) {
        self.events.lock().unwrap().push(event);
    }
}
