//! Runtime watches: each registered watch runs on its own thread for one
//! server, from its spawn until it ends, and may ask Herd to stop it.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Arc;

use tokio::sync::{mpsc, OwnedSemaphorePermit, Semaphore};

use super::decision::{stop_unreadable, watch_stopped};
use super::{Decision, EndSignal, Extensions, LaunchView, StopReason, WatchContext, WatchEnd};

/// Who calls for a watch's stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StopKind {
    /// The watch asked for it with `WatchEnd::Stop`; a reason that fails
    /// validation is Herd's `stop_unreadable`.
    Requested,
    /// Herd's own stop, `watch_stopped`: the watch ended before its server,
    /// panicked or could not start.
    WatchFailed,
}

/// A stop that the end of a watch calls for.
#[derive(Debug)]
pub(crate) struct WatchStop {
    pub(crate) kind: StopKind,
    pub(crate) reason: StopReason,
}

// Stops always have a slot. Only warnings consume a permit, up to this
// many pending for the generation, shared by all of its registered watches.
const PENDING_WARNINGS: usize = 16;

#[derive(Debug)]
enum WatchEvent {
    End(Option<WatchStop>),
    Warning {
        line: String,
        _permit: OwnedSemaphorePermit,
    },
}

#[derive(Clone, Debug)]
pub(crate) struct WarningSink {
    id: String,
    sender: mpsc::WeakUnboundedSender<WatchEvent>,
    capacity: Arc<Semaphore>,
}

impl WarningSink {
    pub(crate) fn send(&self, message: &str) -> bool {
        let Ok(permit) = self.capacity.clone().try_acquire_owned() else {
            return false;
        };
        let Some(sender) = self.sender.upgrade() else {
            return false;
        };
        sender
            .send(WatchEvent::Warning {
                line: format!("[herd] Warning ({}): {message}", self.id),
                _permit: permit,
            })
            .is_ok()
    }
}

/// The watches of one server.
pub(crate) struct WatchSet {
    /// Tells the watches that their server has ended.
    end: Arc<EndSignal>,
    events: mpsc::UnboundedReceiver<WatchEvent>,
}

impl WatchSet {
    /// The signal to raise once the server has ended.
    pub(crate) fn end_signal(&self) -> Arc<EndSignal> {
        Arc::clone(&self.end)
    }

    /// The reason of the first stop (`next_watch_stop`).
    #[cfg(test)]
    pub(crate) async fn next_stop(&mut self) -> Option<StopReason> {
        self.next_watch_stop().await.map(|stop| stop.reason)
    }

    /// The first stop a watch asks for, or that Herd makes because a watch
    /// failed; None once every watch has ended with the server. Cancel-safe,
    /// so it may be a `select!` branch: dropping it loses no stop.
    #[cfg(test)]
    pub(crate) async fn next_watch_stop(&mut self) -> Option<WatchStop> {
        self.next_stop_with_warnings(|_| {}).await
    }

    pub(crate) async fn next_stop_with_warnings(
        &mut self,
        mut log: impl FnMut(String),
    ) -> Option<WatchStop> {
        while let Some(event) = self.events.recv().await {
            match event {
                WatchEvent::Warning { line, .. } => log(line),
                WatchEvent::End(Some(stop)) => return Some(stop),
                WatchEvent::End(None) => {}
            }
        }
        None
    }

    /// Drain already queued warnings and return the first stop a watch
    /// requested. Herd's own stops do not supersede a known engine exit.
    pub(crate) fn try_requested_stop(&mut self, mut log: impl FnMut(String)) -> Option<StopReason> {
        // Only the events queued when the engine exited can win that race.
        for _ in 0..self.events.len() {
            let Ok(event) = self.events.try_recv() else {
                break;
            };
            match event {
                WatchEvent::Warning { line, .. } => log(line),
                WatchEvent::End(Some(WatchStop {
                    kind: StopKind::Requested,
                    reason,
                })) => return Some(reason),
                _ => {}
            }
        }
        None
    }
}

/// Starts each registered watch on its own thread for server `server_id`,
/// with the launch and the decision that admitted it; None when no watch is
/// registered.
pub(crate) fn start_watches(
    ext: &Extensions,
    server_id: u64,
    pid: Option<u32>,
    launch: Arc<LaunchView>,
    admitted: Decision,
) -> Option<WatchSet> {
    if ext.watches.is_empty() {
        return None;
    }
    let end = Arc::new(EndSignal::new());
    let (tx, events) = mpsc::unbounded_channel();
    let capacity = Arc::new(Semaphore::new(PENDING_WARNINGS));
    for registered in &ext.watches {
        let launch = LaunchView::for_surface(&launch, registered.version);
        let ctx = WatchContext::new(server_id, pid, launch, admitted.clone(), Arc::clone(&end))
            .with_warning_sink(WarningSink {
                id: registered.id.clone(),
                sender: tx.downgrade(),
                capacity: capacity.clone(),
            });
        let (provider, id, sender) = (
            Arc::clone(&registered.provider),
            registered.id.clone(),
            tx.clone(),
        );
        let crash = super::crash::capture();
        let started = std::thread::Builder::new()
            .name("ion-llm-watch".into())
            .spawn(move || {
                let server = ctx.clone();
                let watched = catch_unwind(AssertUnwindSafe(|| {
                    super::crash::scope(crash, id.clone(), || provider.watch(ctx))
                }));
                let _ = sender.send(WatchEvent::End(stop_for(&id, watched, server.has_ended())));
            });
        if started.is_err() {
            // A watch that cannot start stops its server, as one that ends
            // early does, so the server never runs unwatched.
            let _ = tx.send(WatchEvent::End(Some(WatchStop {
                kind: StopKind::WatchFailed,
                reason: watch_stopped(&registered.id),
            })));
        }
    }
    Some(WatchSet { end, events })
}

/// What the end of the watch `id` means for its server: Some stops it, for
/// that reason; None means the watch ended with the server. `ended` tells
/// whether the server had ended when the watch returned. The id replaces
/// any source the watch gave before the reason is checked.
fn stop_for(id: &str, watched: std::thread::Result<WatchEnd>, ended: bool) -> Option<WatchStop> {
    match watched {
        Ok(WatchEnd::Stop(mut reason)) => {
            reason.source = Some(id.to_string());
            let reason = match reason.validate() {
                Ok(()) => reason,
                Err(_) => stop_unreadable(id),
            };
            Some(WatchStop {
                kind: StopKind::Requested,
                reason,
            })
        }
        Ok(WatchEnd::ServerEnded) if ended => None,
        // A panic, or an end before the server's.
        Ok(WatchEnd::ServerEnded) | Err(_) => Some(WatchStop {
            kind: StopKind::WatchFailed,
            reason: watch_stopped(id),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Provider, RuntimeWatch};
    use super::*;
    use std::time::Duration;
    struct Behaves(&'static str);
    impl Provider for Behaves {
        fn extension_id(&self) -> &str {
            "example.watch"
        }
        fn surface_version(&self) -> u32 {
            1
        }
    }
    impl RuntimeWatch for Behaves {
        fn watch(&self, ctx: WatchContext) -> WatchEnd {
            match self.0 {
                "stop" => WatchEnd::Stop(StopReason::new("Example stop.")),
                "panic" => panic!("conformance: watch panic"),
                "early" => WatchEnd::ServerEnded,
                _ => {
                    while !ctx.wait_end(Duration::from_millis(20)) {}
                    WatchEnd::ServerEnded
                }
            }
        }
    }
    fn set(b: &'static str) -> WatchSet {
        start_watches(
            &Extensions::none().with_watch(Arc::new(Behaves(b))),
            1,
            None,
            Arc::new(LaunchView::for_test()),
            Decision::admit(),
        )
        .unwrap()
    }
    #[tokio::test]
    async fn watches_report_stops_deaths_and_quiet_ends() {
        let stop = set("stop").next_stop().await.unwrap();
        assert_eq!(
            (stop.headline.as_str(), stop.source.as_deref()),
            ("Example stop.", Some("example.watch"))
        );
        for dead in ["panic", "early"] {
            assert!(
                set(dead)
                    .next_stop()
                    .await
                    .unwrap()
                    .headline
                    .contains("stopped watching"),
                "{dead}"
            );
        }
        let mut quiet = set("wait");
        quiet.end_signal().signal();
        assert!(quiet.next_stop().await.is_none());
        assert!(start_watches(
            &Extensions::none(),
            1,
            None,
            Arc::new(LaunchView::for_test()),
            Decision::admit()
        )
        .is_none());
    }

    struct Returns(StopReason);
    impl Provider for Returns {
        fn extension_id(&self) -> &str {
            "example.watch"
        }
        fn surface_version(&self) -> u32 {
            1
        }
    }
    impl RuntimeWatch for Returns {
        fn watch(&self, _: WatchContext) -> WatchEnd {
            WatchEnd::Stop(self.0.clone())
        }
    }
    async fn first_stop(reason: StopReason) -> StopReason {
        let ext = Extensions::none().with_watch(Arc::new(Returns(reason)));
        start_watches(
            &ext,
            1,
            None,
            Arc::new(LaunchView::for_test()),
            Decision::admit(),
        )
        .unwrap()
        .next_stop()
        .await
        .unwrap()
    }
    #[tokio::test]
    async fn every_stop_names_the_watch_it_came_from() {
        let claimed = StopReason {
            source: Some("ion".into()),
            ..StopReason::new("Example stop.")
        };
        assert_eq!(
            first_stop(claimed).await.source.as_deref(),
            Some("example.watch"),
            "a watch cannot speak for Herd"
        );
        let unreadable = first_stop(StopReason::new("")).await;
        assert_eq!(
            (unreadable.headline.as_str(), unreadable.source.as_deref()),
            (
                "A launch policy extension stopped this server with a reason Herd cannot read.",
                Some("example.watch")
            )
        );
        let failed = set("panic").next_stop().await.unwrap();
        assert_eq!(
            (failed.headline.as_str(), failed.source.as_deref()),
            (
                "A launch policy extension stopped watching this server, so Herd stopped it.",
                Some("example.watch")
            )
        );
        // Herd replaces whatever source the watch gave before it checks the reason.
        let long = first_stop(StopReason {
            source: Some("x".repeat(300)),
            ..StopReason::new("Example stop.")
        })
        .await;
        assert_eq!(
            (long.headline.as_str(), long.source.as_deref()),
            ("Example stop.", Some("example.watch"))
        );
    }
    #[tokio::test]
    async fn a_stop_says_whether_the_watch_asked_for_it() {
        assert_eq!(
            set("stop").next_watch_stop().await.unwrap().kind,
            StopKind::Requested
        );
        let unreadable = Extensions::none().with_watch(Arc::new(Returns(StopReason::new(""))));
        let stop = start_watches(
            &unreadable,
            1,
            None,
            Arc::new(LaunchView::for_test()),
            Decision::admit(),
        )
        .unwrap()
        .next_watch_stop()
        .await
        .unwrap();
        assert_eq!(
            stop.kind,
            StopKind::Requested,
            "an unreadable reason is still the watch's own stop"
        );
        for failed in ["panic", "early"] {
            assert_eq!(
                set(failed).next_watch_stop().await.unwrap().kind,
                StopKind::WatchFailed,
                "{failed}"
            );
        }
    }
    #[test]
    fn warnings_are_bounded_scoped_and_end_with_the_generation() {
        let (sender, mut events) = mpsc::unbounded_channel();
        let end = Arc::new(EndSignal::new());
        let ctx = WatchContext::new(
            7,
            None,
            Arc::new(LaunchView::for_test()),
            Decision::admit(),
            end.clone(),
        )
        .with_warning_sink(WarningSink {
            id: "example.watch".into(),
            sender: sender.downgrade(),
            capacity: Arc::new(Semaphore::new(1)),
        });
        for text in [
            "",
            "  ",
            "fake\nline",
            "hidden\u{202e}text",
            &"x".repeat(301),
        ] {
            assert!(!ctx.report_warning(text));
        }
        assert!(events.try_recv().is_err());
        assert!(ctx.report_warning("Check the running engine."));
        assert!(!ctx.report_warning("Queue full."));
        let WatchEvent::Warning { line, .. } = events.try_recv().unwrap() else {
            panic!("expected a warning")
        };
        assert_eq!(
            line,
            "[herd] Warning (example.watch): Check the running engine."
        );
        assert!(ctx.report_warning("Capacity restored."));
        end.signal();
        drop(events.try_recv().unwrap());
        assert!(!ctx.report_warning("Too late."));
        assert!(events.try_recv().is_err());
    }

    #[test]
    fn only_a_requested_stop_is_taken_without_waiting() {
        let (tx, events) = mpsc::unbounded_channel();
        let mut watches = WatchSet {
            end: Arc::new(EndSignal::new()),
            events,
        };
        assert!(
            watches.try_requested_stop(|_| {}).is_none(),
            "nothing there yet"
        );
        let stop = |kind, headline| {
            Some(WatchStop {
                kind,
                reason: StopReason::new(headline),
            })
        };
        for end in [
            None,
            stop(StopKind::WatchFailed, "Herd's stop."),
            stop(StopKind::Requested, "Example stop."),
        ] {
            tx.send(WatchEvent::End(end)).unwrap();
        }
        assert_eq!(
            watches.try_requested_stop(|_| {}).map(|r| r.headline),
            Some("Example stop.".to_string())
        );
        tx.send(WatchEvent::End(stop(StopKind::WatchFailed, "Herd's stop.")))
            .unwrap();
        assert!(
            watches.try_requested_stop(|_| {}).is_none(),
            "Herd's own stop is not a requested one"
        );
    }
}
