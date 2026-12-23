//! The events ion sends to its windows, free of Tauri: each `IonEvent`
//! holds its payload and knows its name, and an `EventSink` delivers it. The
//! desktop app's sink sends each event to its windows.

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
pub enum IonEvent {
    /// `server://log`: one numbered log line.
    ServerLog(LogEvent),
    /// `server://log-cleared`: the kept log was emptied.
    ServerLogCleared(LogCleared),
    /// `server://started`: the server process started.
    ServerStarted(ServerState),
    /// `server://ready`: the engine's readiness endpoint answered.
    ServerReady(ServerState),
    /// `server://readiness`: a Starting server's readiness checks ended
    /// without an answer, or a Retry began them again.
    ServerReadiness(ServerState),
    /// `server://stopping`: a stop began, or gave up.
    ServerStopping(ServerState),
    /// `server://exited`: the server process was reaped.
    ServerExited(ExitEvent),
    /// `download://started`.
    DownloadStarted(DownloadStarted),
    /// `download://progress`.
    DownloadProgress(DownloadProgress),
    /// `download://finished`.
    DownloadFinished(DownloadFinished),
    /// `download://error`.
    DownloadError(DownloadErrorEvent),
    /// `download://cancelled`.
    DownloadCancelled(DownloadCancelled),
}

impl IonEvent {
    /// The event's name on the wire.
    pub fn name(&self) -> &'static str {
        match self {
            IonEvent::ServerLog(_) => "server://log",
            IonEvent::ServerLogCleared(_) => "server://log-cleared",
            IonEvent::ServerStarted(_) => "server://started",
            IonEvent::ServerReady(_) => "server://ready",
            IonEvent::ServerReadiness(_) => "server://readiness",
            IonEvent::ServerStopping(_) => "server://stopping",
            IonEvent::ServerExited(_) => "server://exited",
            IonEvent::DownloadStarted(_) => "download://started",
            IonEvent::DownloadProgress(_) => "download://progress",
            IonEvent::DownloadFinished(_) => "download://finished",
            IonEvent::DownloadError(_) => "download://error",
            IonEvent::DownloadCancelled(_) => "download://cancelled",
        }
    }
}

impl Serialize for IonEvent {
    /// The payload, serialized directly rather than through
    /// `serde_json::Value`, which would reorder its keys.
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            IonEvent::ServerLog(payload) => payload.serialize(serializer),
            IonEvent::ServerLogCleared(payload) => payload.serialize(serializer),
            IonEvent::ServerStarted(payload)
            | IonEvent::ServerReady(payload)
            | IonEvent::ServerReadiness(payload)
            | IonEvent::ServerStopping(payload) => payload.serialize(serializer),
            IonEvent::ServerExited(payload) => payload.serialize(serializer),
            IonEvent::DownloadStarted(payload) => payload.serialize(serializer),
            IonEvent::DownloadProgress(payload) => payload.serialize(serializer),
            IonEvent::DownloadFinished(payload) => payload.serialize(serializer),
            IonEvent::DownloadError(payload) => payload.serialize(serializer),
            IonEvent::DownloadCancelled(payload) => payload.serialize(serializer),
        }
    }
}

/// Where ion's events go. Sending never fails the sender.
pub trait EventSink: Send + Sync {
    fn emit(&self, event: IonEvent);
}

/// A sink that sends every event to each current subscriber through a
/// `tokio::sync::broadcast` channel. Sending never waits: a subscriber that
/// falls more than the channel's capacity behind loses the oldest events and
/// is told how many (`Lagged`). Nothing consumes it before the daemon's event
/// stream.
pub struct BroadcastSink {
    sender: tokio::sync::broadcast::Sender<IonEvent>,
}

impl BroadcastSink {
    /// A sink each of whose subscribers may fall at least `capacity` events
    /// behind (tokio rounds `capacity` up to a power of two).
    /// Panics if `capacity` is 0, as `tokio::sync::broadcast::channel` does.
    pub fn new(capacity: usize) -> Self {
        let (sender, _) = tokio::sync::broadcast::channel(capacity);
        Self { sender }
    }

    /// A receiver of every event sent from now on.
    pub fn subscribe(&self) -> tokio::sync::broadcast::Receiver<IonEvent> {
        self.sender.subscribe()
    }
}

impl EventSink for BroadcastSink {
    fn emit(&self, event: IonEvent) {
        // No subscriber is not a failure: the event is dropped.
        let _ = self.sender.send(event);
    }
}

/// A sink that keeps every event it is sent, for tests.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct RecordingSink {
    events: std::sync::Mutex<Vec<IonEvent>>,
}

#[cfg(test)]
impl RecordingSink {
    /// The events sent so far, oldest first, leaving none kept.
    pub(crate) fn take(&self) -> Vec<IonEvent> {
        std::mem::take(&mut *self.events.lock().unwrap())
    }
}

#[cfg(test)]
impl EventSink for RecordingSink {
    fn emit(&self, event: IonEvent) {
        self.events.lock().unwrap().push(event);
    }
}

#[cfg(test)]
mod tests {
    use tokio::sync::broadcast::error::TryRecvError;

    use super::{BroadcastSink, IonEvent};
    use crate::commands::server_log::{self, LogBuffer};

    /// Sends `count` lines through `sink` the way ion does, numbered 1 up.
    fn send(log: &LogBuffer, sink: &BroadcastSink, count: u64) {
        for line in 0..count {
            server_log::push(log, sink, server_log::ion_event(1, &line.to_string()));
        }
    }

    /// An event's name and bytes.
    fn wire(event: &IonEvent) -> (&'static str, String) {
        (event.name(), serde_json::to_string(event).unwrap())
    }

    #[test]
    fn every_subscriber_receives_the_same_events_in_order() {
        let sink = BroadcastSink::new(8);
        let mut first = sink.subscribe();
        let mut second = sink.subscribe();
        let log = LogBuffer::default();
        send(&log, &sink, 3);
        let expected: Vec<_> = log
            .snapshot()
            .into_iter()
            .map(|line| wire(&IonEvent::ServerLog(line)))
            .collect();
        assert_eq!(expected.len(), 3);
        for receiver in [&mut first, &mut second] {
            let received: Vec<_> = (0..3)
                .map(|_| wire(&receiver.try_recv().unwrap()))
                .collect();
            assert_eq!(received, expected);
            assert!(matches!(receiver.try_recv(), Err(TryRecvError::Empty)));
        }
    }

    #[test]
    fn a_lagging_subscriber_is_told_and_emit_never_waits() {
        let sink = BroadcastSink::new(2);
        let mut lagging = sink.subscribe();
        let log = LogBuffer::default();
        // Five events into room for two: each emit returns at once.
        send(&log, &sink, 5);
        assert!(matches!(lagging.try_recv(), Err(TryRecvError::Lagged(3))));
        let kept = log.snapshot();
        for line in &kept[3..] {
            let event = IonEvent::ServerLog(line.clone());
            assert_eq!(wire(&lagging.try_recv().unwrap()), wire(&event));
        }
        assert!(matches!(lagging.try_recv(), Err(TryRecvError::Empty)));
        drop(lagging);
        // With no subscriber left, an event is dropped and emit still returns.
        send(&log, &sink, 1);
    }
}
