//! **Copy API key**: the core reads ion's engine key and hands it only to
//! this clipboard writer; the command returns a status, never key bytes.

use tauri::{AppHandle, State};
#[cfg(not(target_os = "linux"))]
use tauri_plugin_clipboard_manager::ClipboardExt;

use crate::commands::chat_key::{self, CopyKeyStatus};
use crate::{AppState, IonError, IonResult};

#[tauri::command]
pub async fn copy_engine_key(
    app: AppHandle,
    state: State<'_, AppState>,
) -> IonResult<CopyKeyStatus> {
    chat_key::copy_engine_key(state.inner().clone(), move |key| write_clipboard(&app, key)).await
}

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
/// reported failure never puts the key on the clipboard later.
#[cfg(target_os = "linux")]
fn write_clipboard(app: &AppHandle, key: &str) -> IonResult<()> {
    let key = key.to_owned();
    let outcome = guarded::run(
        |job| app.run_on_main_thread(job).is_ok(),
        move || gtk::Clipboard::get(&gtk::gdk::SELECTION_CLIPBOARD).set_text(&key),
        std::time::Duration::from_secs(5),
    );
    match outcome {
        guarded::Outcome::Done => Ok(()),
        guarded::Outcome::NotDispatched | guarded::Outcome::Cancelled => Err(clipboard_error()),
        guarded::Outcome::Unknown => Err(IonError::internal(
            "ion could not confirm that the key reached the clipboard. Paste to check, or try \
             Copy API key again."
                .into(),
        )),
    }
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
        /// The write started but had not finished after a second wait.
        Unknown,
    }

    /// Hands `write` to `dispatch` and waits up to `wait` for it. If it has
    /// not started by then it is cancelled; if it has started, one more wait
    /// of the same length decides between `Done` and `Unknown`.
    pub(crate) fn run<D, W>(dispatch: D, write: W, wait: Duration) -> Outcome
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
        if finished.recv_timeout(wait).is_ok() {
            return Outcome::Done;
        }
        if state
            .compare_exchange(PENDING, CANCELLED, SeqCst, SeqCst)
            .is_ok()
        {
            return Outcome::Cancelled;
        }
        match finished.recv_timeout(wait) {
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

        const WAIT: Duration = Duration::from_millis(100);

        fn flag() -> (Arc<AtomicBool>, impl FnOnce() + Send + 'static) {
            let wrote = Arc::new(AtomicBool::new(false));
            let set = Arc::clone(&wrote);
            (wrote, move || set.store(true, SeqCst))
        }

        #[test]
        fn a_write_run_at_once_is_done() {
            let (wrote, write) = flag();
            assert_eq!(
                run(
                    |job| {
                        job();
                        true
                    },
                    write,
                    WAIT
                ),
                Outcome::Done
            );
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
                WAIT,
            );
            assert_eq!(outcome, Outcome::Cancelled);
            // The main thread gets to the queued write after the failure was reported.
            (queued.lock().unwrap().take().unwrap())();
            assert!(!wrote.load(SeqCst));
        }

        #[test]
        fn a_started_write_that_finishes_in_the_second_wait_is_done() {
            let (wrote, write) = flag();
            let outcome = run(
                |job| {
                    thread::spawn(job);
                    true
                },
                move || {
                    thread::sleep(WAIT * 3 / 2);
                    write();
                },
                WAIT,
            );
            assert_eq!(outcome, Outcome::Done);
            assert!(wrote.load(SeqCst));
        }

        #[test]
        fn a_started_write_still_running_after_both_waits_is_unknown() {
            let outcome = run(
                |job| {
                    thread::spawn(job);
                    true
                },
                || thread::sleep(WAIT * 4),
                WAIT,
            );
            assert_eq!(outcome, Outcome::Unknown);
        }

        #[test]
        fn a_write_that_cannot_be_dispatched_never_runs() {
            let (wrote, write) = flag();
            assert_eq!(run(|_job| false, write, WAIT), Outcome::NotDispatched);
            assert!(!wrote.load(SeqCst));
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn write_clipboard(app: &AppHandle, key: &str) -> IonResult<()> {
    app.clipboard()
        .write_text(key)
        .map_err(|_| clipboard_error())
}
