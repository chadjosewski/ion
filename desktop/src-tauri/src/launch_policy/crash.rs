//! Persist a launcher stop before a provider panic aborts a release process.
//! Only explicitly scoped provider calls carry a launch identity; unrelated
//! panics and desktop calls retain the process's previous panic behavior.

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, Once};
use std::sync::atomic::{AtomicBool, Ordering};

use super::stop_record::{self, PolicyStop, RECORD_VERSION};
use super::StopReason;

pub(crate) struct Context {
    path: PathBuf,
    fingerprint: String,
    active: AtomicBool,
}

static CURRENT: Mutex<Option<Arc<Context>>> = Mutex::new(None);
static INSTALL: Once = Once::new();
thread_local! {
    static CALL: RefCell<Option<(Arc<Context>, String)>> = const { RefCell::new(None) };
}

/// One saved-preset launcher attempt. Drop invalidates snapshots retained by
/// cancelled or slow providers, so they cannot stop a later launch identity.
pub(crate) struct Session;

impl Session {
    pub(crate) fn begin() -> Self {
        if cfg!(panic = "abort") {
            INSTALL.call_once(|| {
                let previous = std::panic::take_hook();
                std::panic::set_hook(Box::new(move |info| {
                    let handled = CALL.try_with(|call| {
                        let Ok(call) = call.try_borrow() else { return false; };
                        let Some((context, source)) = call.as_ref() else { return false; };
                        if !context.active.load(Ordering::Acquire) {
                            eprintln!("[herd] A launch policy extension crashed after its launch ended or changed.");
                            return true;
                        }
                        let mut reason = StopReason::new(
                            "A launch policy extension stopped unexpectedly. Review the extension before acknowledging this stop."
                        );
                        reason.source = Some(source.clone());
                        let stop = PolicyStop {
                            version: RECORD_VERSION,
                            fingerprint: context.fingerprint.clone(),
                            stopped_at: chrono::Utc::now().to_rfc3339(),
                            reason,
                        };
                        if stop_record::write_at(&context.path, &stop).is_err() {
                            eprintln!("[herd] Could not record the launch policy extension crash.");
                        } else {
                            eprintln!("[herd] Recorded the launch policy extension crash; acknowledge the stop before retrying this launch.");
                        }
                        true
                    }).unwrap_or(false);
                    // Do not log an extension's arbitrary panic payload.
                    if !handled { previous(info); }
                }));
            });
        }
        Self
    }

    pub(crate) fn arm(&self, path: PathBuf, fingerprint: String) {
        let mut current = CURRENT.lock().unwrap_or_else(|e| e.into_inner());
        // A timed-out provider can panic while later retries report Busy.
        // Keep its captured identity active as long as this is the same launch.
        if current.as_ref().is_some_and(|old| old.path == path && old.fingerprint == fingerprint) {
            return;
        }
        if let Some(old) = current.take() { old.active.store(false, Ordering::Release); }
        *current = Some(Arc::new(Context { path, fingerprint, active: AtomicBool::new(true) }));
    }
}

impl Drop for Session {
    fn drop(&mut self) { replace(None); }
}

fn replace(next: Option<Arc<Context>>) {
    let mut current = CURRENT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(previous) = current.take() {
        previous.active.store(false, Ordering::Release);
    }
    *current = next;
}

/// Capture on the calling task before moving work onto another thread.
pub(crate) fn capture() -> Option<Arc<Context>> {
    CURRENT.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Associate only the provider callback with its captured launcher identity.
/// In unwind builds the normal pipeline/watch error handling still applies.
pub(crate) fn scope<T>(context: Option<Arc<Context>>, source: String, call: impl FnOnce() -> T) -> T {
    struct Reset(Option<(Arc<Context>, String)>);
    impl Drop for Reset {
        fn drop(&mut self) { CALL.with(|slot| *slot.borrow_mut() = self.0.take()); }
    }
    let previous = CALL.with(|slot| slot.replace(context.map(|context| (context, source))));
    let _reset = Reset(previous);
    call()
}
