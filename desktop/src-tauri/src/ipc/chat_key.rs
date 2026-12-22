//! **Copy API key**: the core reads ion's engine key and hands it only to
//! this clipboard writer; the command returns a status, never key bytes.

use tauri::{AppHandle, State};
#[cfg(not(target_os = "linux"))]
use tauri_plugin_clipboard_manager::ClipboardExt;

use crate::commands::chat_key::{self, CopyKeyStatus, Written};
use crate::{AppState, IonError, IonResult};

#[tauri::command]
pub async fn copy_engine_key(
    app: AppHandle,
    state: State<'_, AppState>,
) -> IonResult<CopyKeyStatus> {
    chat_key::copy_engine_key(state.inner().clone(), move |key| write_clipboard(&app, key)).await
}

#[cfg(not(target_os = "linux"))]
fn clipboard_error() -> IonError {
    IonError::internal(
        "ion could not use the clipboard. Check clipboard access and try Copy API key again."
            .into(),
    )
}

/// GTK owns ion's window, so its clipboard reaches other apps under Wayland
/// too. The clipboard plugin needs a compositor that offers the data-control
/// protocol; GNOME does not, and the plugin's X11 fallback never reached
/// Wayland apps there. GTK's clipboard is used on its main thread; a write
/// that has not started when the wait ends never runs (`guarded::run`), so a
/// reported failure never puts the key on the clipboard later, and the
/// cancelled job no longer holds the key.
#[cfg(target_os = "linux")]
fn write_clipboard(app: &AppHandle, key: &str) -> IonResult<Written> {
    use std::sync::{Arc, Mutex};
    let slot = Arc::new(Mutex::new(Some(key.to_owned())));
    let job_slot = Arc::clone(&slot);
    let wait = std::time::Duration::from_secs(5);
    let outcome = guarded::run(
        |job| app.run_on_main_thread(job).is_ok(),
        move || {
            // A poisoned lock still holds the key: the write must not be skipped
            // while reporting success.
            let key = job_slot.lock().unwrap_or_else(|e| e.into_inner()).take();
            if let Some(key) = key {
                gtk::Clipboard::get(&gtk::gdk::SELECTION_CLIPBOARD).set_text(&key);
            }
        },
        wait,
        wait,
    );
    match outcome {
        guarded::Outcome::Done => Ok(Written::Confirmed),
        guarded::Outcome::Unknown => Ok(Written::Unconfirmed),
        guarded::Outcome::NotDispatched | guarded::Outcome::Cancelled => {
            slot.lock().unwrap_or_else(|e| e.into_inner()).take();
            Err(IonError::internal(
                "ion's window did not respond in time, so nothing was copied. Try Copy API key \
                 again."
                    .into(),
            ))
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn write_clipboard(app: &AppHandle, key: &str) -> IonResult<Written> {
    app.clipboard()
        .write_text(key)
        .map(|()| Written::Confirmed)
        .map_err(|_| clipboard_error())
}

/// A write run on another thread (GTK's main thread) with a deadline, where
/// a write the deadline cancels never runs.
#[cfg(any(target_os = "linux", test))]
mod guarded {
    use std::sync::atomic::{AtomicU8, Ordering::SeqCst};
    use std::sync::{mpsc, Arc};
    use std::time::Duration;

    /// The write as `dispatch` receives it.
    pub(crate) type Job = Box<dyn FnOnce() + Send>;

    const PENDING: u8 = 0;
    const STARTED: u8 = 1;
    const CANCELLED: u8 = 2;

    #[derive(Debug, PartialEq, Eq)]
    pub(crate) enum Outcome {
        /// The write ran to its end.
        Done,
        /// `dispatch` could not hand the write over; it never runs.
        NotDispatched,
        /// The wait ended before the write started; it never runs.
        Cancelled,
        /// The write started but had not finished after `finish_wait`.
        Unknown,
    }

    /// Hands `write` to `dispatch` and waits up to `start_wait` for it. If it
    /// has not started by then it is cancelled; if it has started, a further
    /// wait of up to `finish_wait` decides between `Done` and `Unknown`.
    pub(crate) fn run<D, W>(
        dispatch: D,
        write: W,
        start_wait: Duration,
        finish_wait: Duration,
    ) -> Outcome
    where
        D: FnOnce(Job) -> bool,
        W: FnOnce() + Send + 'static,
    {
        let state = Arc::new(AtomicU8::new(PENDING));
        let (done, finished) = mpsc::channel();
        let job_state = Arc::clone(&state);
        let job: Job = Box::new(move || {
            if job_state
                .compare_exchange(PENDING, STARTED, SeqCst, SeqCst)
                .is_err()
            {
                return;
            }
            write();
            let _ = done.send(());
        });
        if !dispatch(job) {
            return Outcome::NotDispatched;
        }
        if finished.recv_timeout(start_wait).is_ok() {
            return Outcome::Done;
        }
        if state
            .compare_exchange(PENDING, CANCELLED, SeqCst, SeqCst)
            .is_ok()
        {
            return Outcome::Cancelled;
        }
        match finished.recv_timeout(finish_wait) {
            Ok(()) => Outcome::Done,
            Err(_) => Outcome::Unknown,
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::sync::atomic::AtomicBool;
        use std::sync::Mutex;
        use std::thread;

        /// Long enough that a write which finishes always does so inside it.
        const LONG: Duration = Duration::from_secs(10);
        const SHORT: Duration = Duration::from_millis(50);

        fn flag() -> (Arc<AtomicBool>, impl FnOnce() + Send + 'static) {
            let wrote = Arc::new(AtomicBool::new(false));
            let set = Arc::clone(&wrote);
            (wrote, move || set.store(true, SeqCst))
        }

        /// Runs the job on a new thread and returns once `write` has begun,
        /// so the job is past its start before the first wait ends.
        fn started(entered: mpsc::Receiver<()>) -> impl FnOnce(Job) -> bool {
            move |job| {
                thread::spawn(job);
                entered.recv().is_ok()
            }
        }

        #[test]
        fn a_write_run_at_once_is_done() {
            let (wrote, write) = flag();
            let at_once = |job: Job| {
                job();
                true
            };
            assert_eq!(run(at_once, write, SHORT, SHORT), Outcome::Done);
            assert!(wrote.load(SeqCst));
        }

        #[test]
        fn a_write_dispatched_after_the_wait_never_runs() {
            let (wrote, write) = flag();
            let queued: Arc<Mutex<Option<Job>>> = Arc::default();
            let queue = Arc::clone(&queued);
            let outcome = run(
                move |job| {
                    *queue.lock().unwrap() = Some(job);
                    true
                },
                write,
                SHORT,
                LONG,
            );
            assert_eq!(outcome, Outcome::Cancelled);
            // The main thread gets to the queued write after the failure was reported.
            (queued.lock().unwrap().take().unwrap())();
            assert!(!wrote.load(SeqCst));
        }

        #[test]
        fn a_started_write_that_finishes_after_the_first_wait_is_done() {
            let (wrote, write) = flag();
            let (enter, entered) = mpsc::channel();
            let outcome = run(
                started(entered),
                move || {
                    let _ = enter.send(());
                    thread::sleep(SHORT * 3);
                    write();
                },
                SHORT,
                LONG,
            );
            assert_eq!(outcome, Outcome::Done);
            assert!(wrote.load(SeqCst));
        }

        #[test]
        fn a_started_write_still_running_after_both_waits_is_unknown() {
            let (enter, entered) = mpsc::channel();
            let outcome = run(
                started(entered),
                move || {
                    let _ = enter.send(());
                    thread::sleep(Duration::from_secs(2));
                },
                SHORT,
                SHORT,
            );
            assert_eq!(outcome, Outcome::Unknown);
        }

        #[test]
        fn a_write_the_event_loop_drops_never_runs() {
            let (wrote, write) = flag();
            let dropped = |job: Job| {
                drop(job);
                true
            };
            assert_eq!(run(dropped, write, LONG, LONG), Outcome::Cancelled);
            assert!(!wrote.load(SeqCst));
        }

        #[test]
        fn a_write_that_cannot_be_dispatched_never_runs() {
            let (wrote, write) = flag();
            assert_eq!(
                run(|_job| false, write, SHORT, SHORT),
                Outcome::NotDispatched
            );
            assert!(!wrote.load(SeqCst));
        }
    }
}
