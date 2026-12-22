//! Watches the server process ion owns until ion has seen it end. A failed
//! wait or kill never counts as an end: the process may still hold its port
//! and the GPU.

use std::future::Future;
use std::io;
use std::process::ExitStatus;
#[cfg(target_os = "linux")]
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::mpsc;
use tracing::Level;

use super::{emit_stopping, STOP_GRACE};
use crate::events::EventSink;
use crate::launch_policy::lifecycle::Engine;
use crate::logging::{self, Component};
use crate::process::identity::ProcessIdentity;
use crate::state::{AppState, StopMode};

/// How often a process is polled once waiting for it has failed.
const POLL: Duration = Duration::from_millis(250);
/// The pause after a failed wait or poll, doubled after each further one.
const RETRY_FIRST: Duration = Duration::from_millis(100);
/// The longest pause between two polls.
const RETRY_MAX: Duration = Duration::from_secs(5);

/// The process an exit watcher owns. Tests make its waits and kills fail.
pub(super) trait OwnedProcess: Send + 'static {
    /// Waits for the exit status. Not to be called again after an error.
    fn wait(&mut self) -> impl Future<Output = io::Result<ExitStatus>> + Send;
    /// The exit status, None while the process runs.
    fn try_wait(&mut self) -> io::Result<Option<ExitStatus>>;
    /// Asks the process to exit. An error where no such request exists.
    fn terminate(&mut self) -> io::Result<()>;
    /// Forces the process to end, without waiting for it.
    fn kill(&mut self) -> io::Result<()>;
    /// Whether the process ion started is proven to have ended.
    fn ended(&self) -> bool;
    /// Lets go of the process once it has ended. `reaped` is false when
    /// waiting for it failed to the last.
    fn release(self, reaped: bool) -> impl Future<Output = ()> + Send;
}

/// The engine ion started, with what tells it from a later process that has
/// its pid.
pub(super) struct EngineChild {
    engine: Engine,
    identity: ProcessIdentity,
}

impl EngineChild {
    pub(super) fn new(
        engine: Engine,
        #[cfg(target_os = "linux")] pin: Option<Arc<super::linux_probe::ProcessPin>>,
    ) -> Self {
        let identity = ProcessIdentity::of(
            &engine,
            #[cfg(target_os = "linux")]
            pin,
        );
        Self { engine, identity }
    }

    #[cfg(unix)]
    fn signal(&mut self, signal: i32) -> io::Result<()> {
        crate::process::signal_engine(&mut self.engine, signal)
            .or_else(|error| self.identity.signal(signal, error))
    }
}

impl OwnedProcess for EngineChild {
    fn wait(&mut self) -> impl Future<Output = io::Result<ExitStatus>> + Send {
        self.engine.wait()
    }

    fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        self.engine.try_wait()
    }

    #[cfg(unix)]
    fn terminate(&mut self) -> io::Result<()> {
        self.signal(libc::SIGTERM)
    }

    #[cfg(not(unix))]
    fn terminate(&mut self) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    #[cfg(unix)]
    fn kill(&mut self) -> io::Result<()> {
        self.signal(libc::SIGKILL)
    }

    #[cfg(not(unix))]
    fn kill(&mut self) -> io::Result<()> {
        self.engine.start_kill()
    }

    fn ended(&self) -> bool {
        self.identity.ended(&self.engine)
    }

    async fn release(mut self, reaped: bool) {
        if reaped {
            self.engine.finish().await;
        } else {
            self.engine.finish_unreaped().await;
        }
    }
}

/// Records in the slot that ion could not confirm the end of server `id`.
pub(super) struct Unconfirmed<'a> {
    pub(super) sink: &'a dyn EventSink,
    pub(super) state: &'a AppState,
    pub(super) id: u64,
}

impl Unconfirmed<'_> {
    /// `problem` follows "ion could not " and has `{process}` for the server
    /// process. Each stop attempt shows and logs one problem.
    async fn report(&self, problem: &str, error: &io::Error) {
        let mut slot = self.state.server.lock().await;
        let pid = slot.current.as_ref().and_then(|h| h.pid);
        let message = message(problem, pid, error);
        if slot.unconfirmed(self.id, message) {
            emit_stopping(self.sink, &self.state.log, &slot);
            logging::event(
                Level::ERROR,
                Component::Server,
                "Server process end could not be confirmed.",
                Some(self.id),
            );
        }
    }
}

const WAIT_FAILED: &str = "confirm that {process} has ended";
const KILL_FAILED: &str = "end {process}";

fn message(problem: &str, pid: Option<u32>, error: &io::Error) -> String {
    let pid = pid.map(|p| format!(" (pid {p})")).unwrap_or_default();
    let problem = problem.replace("{process}", &format!("the server process{pid}"));
    format!(
        "ion could not {problem}: {error}. It may still be running and hold its port and GPU \
         memory. ion keeps checking and starts no other server until it has ended. Choose Stop \
         to try again; if that does not help, end the process yourself."
    )
}

/// Waits until the process has ended, however often waiting fails, and gives
/// its exit status, or None when that cannot be read. After the first failure,
/// kept in `wait_failed`, it only polls: tokio's `wait` on Windows panics when
/// it is called again after an error. One failure is tried again before it is
/// shown, because the server may be running well.
async fn until_ended<P: OwnedProcess>(
    process: &mut P,
    wait_failed: &mut bool,
    report: &Unconfirmed<'_>,
) -> Option<ExitStatus> {
    let mut pause = RETRY_FIRST;
    loop {
        let result = if *wait_failed {
            process.try_wait()
        } else {
            process.wait().await.map(Some)
        };
        match result {
            Ok(Some(status)) => return Some(status),
            // Polling works, and the process is running.
            Ok(None) => {
                pause = RETRY_FIRST;
                tokio::time::sleep(POLL).await;
            }
            Err(error) => {
                *wait_failed = true;
                if process.ended() {
                    // A wait that failed only once still gives the status.
                    return process.try_wait().ok().flatten();
                }
                if pause > RETRY_FIRST {
                    report.report(WAIT_FAILED, &error).await;
                }
                tokio::time::sleep(pause).await;
                pause = (pause * 2).min(RETRY_MAX);
            }
        }
    }
}

/// Watches the process until it has ended, and stops it as often as `stops`
/// asks. The first graceful stop on Unix sends SIGTERM and waits up to
/// STOP_GRACE before the force-kill; an immediate stop, a repeated one, and
/// every stop on Windows force-kill at once. Gives the exit status, None when
/// it cannot be read, and whether SIGTERM came first and did not end it.
pub(super) async fn watch<P: OwnedProcess>(
    process: &mut P,
    stops: &mut mpsc::UnboundedReceiver<StopMode>,
    report: &Unconfirmed<'_>,
) -> (Option<ExitStatus>, bool) {
    let mut asking = true;
    let mut wait_failed = false;
    let mut killed = false;
    let mut outlived_sigterm = false;
    loop {
        let mode = tokio::select! {
            status = until_ended(process, &mut wait_failed, report) => return (status, outlived_sigterm),
            mode = stops.recv(), if asking => mode,
        };
        // A dropped sender asks for one graceful stop.
        asking = mode.is_some();
        let graceful = mode.unwrap_or(StopMode::Graceful) == StopMode::Graceful;
        if graceful && !killed && process.terminate().is_ok() {
            if let Ok(status) =
                tokio::time::timeout(STOP_GRACE, until_ended(process, &mut wait_failed, report))
                    .await
            {
                return (status, false);
            }
            outlived_sigterm = true;
        }
        killed = true;
        if let Err(error) = process.kill() {
            if !process.ended() {
                report.report(KILL_FAILED, &error).await;
            }
        }
    }
}

#[cfg(test)]
mod tests;
