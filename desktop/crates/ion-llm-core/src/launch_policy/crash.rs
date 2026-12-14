//! Persist a launcher stop before a provider panic aborts a release process.
//! Only explicitly scoped provider calls carry a launch identity; unrelated
//! panics and desktop calls retain the process's previous panic behavior.

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Once};

use super::stop_record::{self, PolicyStop, RECORD_VERSION};
use super::StopReason;
use crate::logging::{self, ProviderPanicOutcome};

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
            install_provider_hook();
        }
        Self
    }

    pub(crate) fn arm(&self, path: PathBuf, fingerprint: String) {
        let mut current = CURRENT.lock().unwrap_or_else(|e| e.into_inner());
        // A timed-out provider can panic while later retries report Busy.
        // Keep its captured identity active as long as this is the same launch.
        if current
            .as_ref()
            .is_some_and(|old| old.path == path && old.fingerprint == fingerprint)
        {
            return;
        }
        if let Some(old) = current.take() {
            old.active.store(false, Ordering::Release);
        }
        *current = Some(Arc::new(Context {
            path,
            fingerprint,
            active: AtomicBool::new(true),
        }));
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        replace(None);
    }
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
pub(crate) fn scope<T>(
    context: Option<Arc<Context>>,
    source: String,
    call: impl FnOnce() -> T,
) -> T {
    struct Reset(Option<(Arc<Context>, String)>);
    impl Drop for Reset {
        fn drop(&mut self) {
            CALL.with(|slot| *slot.borrow_mut() = self.0.take());
        }
    }
    let previous = CALL.with(|slot| slot.replace(context.map(|context| (context, source))));
    let _reset = Reset(previous);
    call()
}

fn install_provider_hook() {
    INSTALL.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if !handle_provider_panic() {
                previous(info);
            }
        }));
    });
}

fn handle_provider_panic() -> bool {
    let captured = CALL
        .try_with(|call| call.try_borrow().ok()?.as_ref().cloned())
        .ok()
        .flatten();
    let Some((context, source)) = captured else {
        return false;
    };
    let outcome = if !context.active.load(Ordering::Acquire) {
        ProviderPanicOutcome::Stale
    } else {
        let mut reason = StopReason::new(
            "A launch policy extension stopped unexpectedly. Review the extension before acknowledging this stop.",
        );
        reason.source = Some(source);
        let stop = PolicyStop {
            version: RECORD_VERSION,
            fingerprint: context.fingerprint.clone(),
            stopped_at: chrono::Utc::now().to_rfc3339(),
            reason,
        };
        if stop_record::write_at(&context.path, &stop).is_ok() {
            ProviderPanicOutcome::Persisted
        } else {
            ProviderPanicOutcome::Failed
        }
    };
    logging::record_provider_panic(outcome);
    true
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::panic::AssertUnwindSafe;

    use serde_json::{json, Value};
    use tracing::Level;

    use super::*;
    use crate::commands::models::test_dirs::TempDir;
    use crate::logging::tests::{child_params, run_child};
    use crate::logging::{self, LogOptions};

    const PROVIDER: &str = "private-provider-canary";
    const PAYLOAD: &str = "HF_TOKEN=provider-secret-canary Authorization: provider-prompt-canary";

    #[test]
    fn provider_panic_outcomes_are_sanitized_and_preserve_stop_semantics() {
        let root = TempDir::new("fr13-provider-panic");
        for mode in ["active", "stale", "failed", "unhandled"] {
            let output = run_child(
                "launch_policy::crash::tests::child",
                mode,
                &root.path().join(mode),
            );
            let stdout = String::from_utf8(output.stdout).unwrap();
            let stderr = String::from_utf8(output.stderr).unwrap();
            assert!(output.status.success(), "{mode}: {stdout}\n{stderr}");
            assert!(stdout.contains("test result: ok. 1 passed"), "{stdout}");
            for forbidden in [PROVIDER, "provider-secret-canary", "provider-prompt-canary"] {
                assert!(!stderr.contains(forbidden), "{stderr}");
            }
        }
    }

    #[test]
    fn child() {
        let Some((mode, dir)) = child_params() else {
            return;
        };
        let logs = dir.join("logs");
        let _guard = logging::init(LogOptions {
            dir: logs.clone(),
            stdout: false,
            level: Level::INFO,
        })
        .unwrap();
        install_provider_hook();
        let stop_path = dir.join("policy-stop.json");
        let session = Session::begin();
        session.arm(stop_path.clone(), "original-fingerprint".into());
        let captured = capture().unwrap();
        if mode == "stale" {
            session.arm(stop_path.clone(), "new-fingerprint".into());
        }
        if mode == "failed" {
            fs::create_dir(&stop_path).unwrap();
        }

        let result = std::panic::catch_unwind(AssertUnwindSafe(|| {
            scope(
                (mode != "unhandled").then_some(captured),
                PROVIDER.into(),
                || panic!("{PAYLOAD}"),
            );
        }));
        assert!(result.is_err());
        if mode == "active" {
            let stop = stop_record::read_at(&stop_path).unwrap().unwrap();
            assert_eq!(stop.fingerprint, "original-fingerprint");
            assert_eq!(stop.reason.source.as_deref(), Some(PROVIDER));
        } else if mode == "failed" {
            assert!(stop_path.is_dir());
            assert!(stop_record::read_at(&stop_path).is_err());
        } else {
            assert!(!stop_path.exists());
        }

        // Every dated file: a record written after UTC midnight starts a second one.
        let mut paths: Vec<_> = fs::read_dir(logs)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        paths.sort();
        let output: String = paths
            .iter()
            .map(|path| fs::read_to_string(path).unwrap())
            .collect();
        for forbidden in [
            PROVIDER,
            "provider-secret-canary",
            "provider-prompt-canary",
            "original-fingerprint",
        ] {
            assert!(!output.contains(forbidden));
        }
        let mut lines = output.lines();
        let line: Value = serde_json::from_str(lines.next().unwrap()).unwrap();
        assert!(lines.next().is_none());
        if mode == "unhandled" {
            assert_eq!(line["message"], "Herd panicked.");
        } else {
            let outcome = match mode.as_str() {
                "active" => "persisted",
                "stale" => "stale",
                "failed" => "failed",
                _ => unreachable!(),
            };
            assert_eq!(
                line,
                json!({
                    "ts": line["ts"], "level": "ERROR", "component": "system",
                    "message": "Launch policy extension panicked.",
                    "fields": {"panic_message": "[redacted]", "location": "[redacted]", "stop_record": outcome},
                })
            );
        }
    }
}
