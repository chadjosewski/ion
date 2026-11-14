//! Runtime watches: each registered watch runs on its own thread for one
//! server, from its spawn until it ends, and may ask Herd to stop it.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Arc;

use tokio::sync::mpsc;

use super::decision::{stop_unreadable, watch_stopped};
use super::{Decision, EndSignal, Extensions, LaunchView, StopReason, WatchContext, WatchEnd};

// Only the tests name these; they reach them through `use super::*`.
#[cfg(test)]
use super::{Provider, RuntimeWatch};
#[cfg(test)]
use std::time::Duration;

/// The watches of one server.
pub(crate) struct WatchSet {
    /// Tells the watches that their server has ended.
    end: Arc<EndSignal>,
    /// One message from each watch as it ends: the stop it asks for, or
    /// Herd's stop because it failed; None when it ended with the server.
    ends: mpsc::UnboundedReceiver<Option<StopReason>>,
}

impl WatchSet {
    /// The signal to raise once the server has ended.
    pub(crate) fn end_signal(&self) -> Arc<EndSignal> {
        Arc::clone(&self.end)
    }

    /// The first stop a watch asks for, or that Herd makes because a watch
    /// failed; None once every watch has ended with the server. Cancel-safe,
    /// so it may be a `select!` branch: dropping it loses no stop.
    pub(crate) async fn next_stop(&mut self) -> Option<StopReason> {
        while let Some(end) = self.ends.recv().await {
            if let Some(reason) = end {
                return Some(reason);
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
    let (tx, ends) = mpsc::unbounded_channel();
    for registered in &ext.watches {
        let ctx = WatchContext::new(server_id, pid, Arc::clone(&launch), admitted.clone(), Arc::clone(&end));
        let (provider, id, sender) = (Arc::clone(&registered.provider), registered.id.clone(), tx.clone());
        let started = std::thread::Builder::new().name("herd-watch".into()).spawn(move || {
            let server = ctx.clone();
            let watched = catch_unwind(AssertUnwindSafe(|| provider.watch(ctx)));
            let _ = sender.send(stop_for(&id, watched, server.has_ended()));
        });
        if started.is_err() {
            // A watch that cannot start stops its server, as one that ends
            // early does, so the server never runs unwatched.
            let _ = tx.send(Some(watch_stopped(&registered.id)));
        }
    }
    Some(WatchSet { end, ends })
}

/// What the end of the watch `id` means for its server: Some stops it, for
/// that reason; None means the watch ended with the server. `ended` tells
/// whether the server had ended when the watch returned. The id replaces
/// any source the watch gave before the reason is checked.
fn stop_for(id: &str, watched: std::thread::Result<WatchEnd>, ended: bool) -> Option<StopReason> {
    match watched {
        Ok(WatchEnd::Stop(mut reason)) => Some({
            reason.source = Some(id.to_string());
            match reason.validate() {
                Ok(()) => reason,
                Err(_) => stop_unreadable(id),
            }
        }),
        Ok(WatchEnd::ServerEnded) if ended => None,
        // A panic, or an end before the server's.
        Ok(WatchEnd::ServerEnded) | Err(_) => Some(watch_stopped(id)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Behaves(&'static str);
    impl Provider for Behaves { fn extension_id(&self) -> &str { "example.watch" } fn surface_version(&self) -> u32 { 1 } }
    impl RuntimeWatch for Behaves { fn watch(&self, ctx: WatchContext) -> WatchEnd { match self.0 {
        "stop" => WatchEnd::Stop(StopReason::new("Example stop.")), "panic" => panic!("conformance: watch panic"), "early" => WatchEnd::ServerEnded,
        _ => { while !ctx.wait_end(Duration::from_millis(20)) {} WatchEnd::ServerEnded } } } }
    fn set(b: &'static str) -> WatchSet { start_watches(&Extensions::none().with_watch(Arc::new(Behaves(b))), 1, None, Arc::new(LaunchView::for_test()), Decision::admit()).unwrap() }
    #[tokio::test]
    async fn watches_report_stops_deaths_and_quiet_ends() {
        let stop = set("stop").next_stop().await.unwrap();
        assert_eq!((stop.headline.as_str(), stop.source.as_deref()), ("Example stop.", Some("example.watch")));
        for dead in ["panic", "early"] { assert!(set(dead).next_stop().await.unwrap().headline.contains("stopped watching"), "{dead}"); }
        let mut quiet = set("wait");
        quiet.end_signal().signal();
        assert!(quiet.next_stop().await.is_none());
        assert!(start_watches(&Extensions::none(), 1, None, Arc::new(LaunchView::for_test()), Decision::admit()).is_none());
    }

    struct Returns(StopReason);
    impl Provider for Returns { fn extension_id(&self) -> &str { "example.watch" } fn surface_version(&self) -> u32 { 1 } }
    impl RuntimeWatch for Returns { fn watch(&self, _: WatchContext) -> WatchEnd { WatchEnd::Stop(self.0.clone()) } }
    async fn first_stop(reason: StopReason) -> StopReason {
        let ext = Extensions::none().with_watch(Arc::new(Returns(reason)));
        start_watches(&ext, 1, None, Arc::new(LaunchView::for_test()), Decision::admit()).unwrap().next_stop().await.unwrap()
    }
    #[tokio::test]
    async fn every_stop_names_the_watch_it_came_from() {
        let claimed = StopReason { source: Some("herd".into()), ..StopReason::new("Example stop.") };
        assert_eq!(first_stop(claimed).await.source.as_deref(), Some("example.watch"), "a watch cannot speak for Herd");
        let unreadable = first_stop(StopReason::new("")).await;
        assert_eq!((unreadable.headline.as_str(), unreadable.source.as_deref()),
            ("A launch policy extension stopped this server with a reason Herd cannot read.", Some("example.watch")));
        let failed = set("panic").next_stop().await.unwrap();
        assert_eq!((failed.headline.as_str(), failed.source.as_deref()),
            ("A launch policy extension stopped watching this server, so Herd stopped it.", Some("example.watch")));
        // Herd replaces whatever source the watch gave before it checks the reason.
        let long = first_stop(StopReason { source: Some("x".repeat(300)), ..StopReason::new("Example stop.") }).await;
        assert_eq!((long.headline.as_str(), long.source.as_deref()), ("Example stop.", Some("example.watch")));
    }
}
