//! Real child processes whose waits and kills are made to fail.

use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::Arc;

use tokio::process::{ChildStdin, Command};
use tokio::sync::watch as watch_channel;

use super::*;
use crate::commands::server::{
    spawn_exit_watcher, start_server, stop_server, stop_with, ExitEvent, StopRequest, FORKS,
};
use crate::events::{IonEvent, RecordingSink};
use crate::launch_policy::pipeline::Admitted;
use crate::launch_policy::{EndSignal, Extensions, StopReason};
use crate::state::{ServerHandle, ServerPhase, ServerState};
use crate::{IonError, IonResult};

const ALWAYS: usize = usize::MAX;

/// How many of the next waits (or polls) and signals fail, and the signals that did not.
#[derive(Default)]
struct Faults {
    waits: AtomicUsize,
    signals: AtomicUsize,
    sent: AtomicUsize,
}

fn fails(left: &AtomicUsize) -> bool {
    left.fetch_update(SeqCst, SeqCst, |n| match n {
        0 => None,
        ALWAYS => Some(ALWAYS),
        n => Some(n - 1),
    })
    .is_ok()
}

struct Faulty {
    inner: EngineChild,
    wait_failed: bool,
    faults: Arc<Faults>,
}

impl Faulty {
    fn signal(&mut self, send: impl FnOnce(&mut EngineChild) -> io::Result<()>) -> io::Result<()> {
        if fails(&self.faults.signals) {
            return Err(io::Error::other("injected kill failure"));
        }
        let sent = send(&mut self.inner);
        if sent.is_ok() {
            self.faults.sent.fetch_add(1, SeqCst);
        }
        sent
    }
}

impl OwnedProcess for Faulty {
    /// As tokio's on Windows, it may not be called again after an error.
    async fn wait(&mut self) -> io::Result<ExitStatus> {
        assert!(!self.wait_failed, "waited again after an error");
        let result = if fails(&self.faults.waits) {
            Err(io::Error::other("injected wait failure"))
        } else {
            self.inner.wait().await
        };
        self.wait_failed = result.is_err();
        result
    }
    fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        if fails(&self.faults.waits) {
            return Err(io::Error::other("injected wait failure"));
        }
        self.inner.try_wait()
    }
    fn terminate(&mut self) -> io::Result<()> {
        self.signal(EngineChild::terminate)
    }
    fn kill(&mut self) -> io::Result<()> {
        self.signal(EngineChild::kill)
    }
    fn ended(&self) -> bool {
        self.inner.ended()
    }
    async fn release(self, reaped: bool) {
        self.inner.release(reaped).await;
    }
}

/// How a test ends its server.
#[derive(Debug, Clone, Copy, PartialEq)]
enum How {
    Natural,
    Graceful,
    Immediate,
}

/// The child seen from outside the watcher.
struct Observed {
    #[cfg(windows)]
    pin: crate::commands::server::windows_probe::ProcessPin,
    #[cfg(target_os = "linux")]
    pin: Arc<crate::commands::server::linux_probe::ProcessPin>,
    #[cfg(target_os = "macos")]
    pid: i32,
}

impl Observed {
    fn gone(&self) -> bool {
        #[cfg(windows)]
        return !self.pin.running();
        #[cfg(target_os = "linux")]
        return self.pin.ended();
        #[cfg(target_os = "macos")]
        // Not by what the watcher goes by.
        return crate::process::identity::process_start(self.pid as u32).is_none();
    }
}

/// A server whose process runs until its input closes or it is killed.
struct Server {
    _root: crate::commands::models::test_dirs::TempDir,
    state: AppState,
    sink: Arc<RecordingSink>,
    events: Vec<IonEvent>,
    faults: Arc<Faults>,
    input: Option<ChildStdin>,
    process: Observed,
    pid: u32,
    exited: watch_channel::Receiver<bool>,
}

impl Server {
    async fn start(waits: usize, signals: usize) -> Self {
        #[cfg(windows)]
        let command = Command::new(crate::process::system32("sort.exe").unwrap());
        #[cfg(unix)]
        let command = Command::new("/bin/cat");
        Self::start_command(command, waits, signals).await
    }

    async fn start_command(mut command: Command, waits: usize, signals: usize) -> Self {
        let _forks = FORKS.read().await;
        command
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        let started = crate::launch_policy::lifecycle::start(
            &Extensions::none(),
            Admitted::for_test(command),
        )
        .await;
        let Ok(mut engine) = started else {
            panic!("the test child did not start");
        };
        // `wait` closes an input the child still holds.
        let input = engine.stdin.take();
        let pid = engine.id().unwrap();
        #[cfg(target_os = "linux")]
        let pin = Arc::new(crate::commands::server::linux_probe::ProcessPin::open(pid).unwrap());
        let process = Observed {
            #[cfg(windows)]
            pin: crate::commands::server::windows_probe::ProcessPin::open(pid).unwrap(),
            #[cfg(target_os = "linux")]
            pin: pin.clone(),
            #[cfg(target_os = "macos")]
            pid: pid as i32,
        };
        let faults = Arc::new(Faults {
            waits: waits.into(),
            signals: signals.into(),
            sent: 0.into(),
        });
        let faulty = Faulty {
            wait_failed: false,
            inner: EngineChild::new(
                engine,
                #[cfg(target_os = "linux")]
                Some(pin.clone()),
            ),
            faults: faults.clone(),
        };

        let (root_dir, root) = crate::paths::root_tests::temp_root("confirmed_exit");
        let state = AppState::with_data_root(Extensions::none().without_machine_policy(), root);
        let sink = Arc::new(RecordingSink::default());
        let (kill_tx, stops) = mpsc::unbounded_channel();
        let (exited_tx, exited) = watch_channel::channel(false);
        let mut slot = state.server.lock().await;
        let id = slot.allocate_generation();
        slot.record_start(id);
        slot.current = Some(ServerHandle {
            id,
            pid: Some(pid),
            windows_creation_time: None,
            #[cfg(target_os = "linux")]
            process_pin: Some(pin),
            config: config(),
            launch: None,
            model_files: Vec::new(),
            phase: ServerPhase::Ready,
            stop_error: None,
            kill_tx: Some(kill_tx),
            stop_requested: false,
            stop_reason: None,
            exited: exited.clone(),
            readiness: Default::default(),
        });
        drop(slot);
        spawn_exit_watcher(
            sink.clone(),
            state.clone(),
            id,
            faulty,
            stops,
            exited_tx,
            Some(Arc::new(EndSignal::new())),
        );
        Self {
            _root: root_dir,
            state,
            sink,
            events: Vec::new(),
            faults,
            input,
            process,
            pid,
            exited,
        }
    }

    /// Ends the server as `how` says. A stop runs on its own task.
    fn end(&mut self, how: How) -> Option<tokio::task::JoinHandle<IonResult<()>>> {
        let (sink, state) = (self.sink.clone(), self.state.clone());
        match how {
            How::Natural => {
                drop(self.input.take());
                None
            }
            How::Graceful => Some(tokio::spawn(stop_server(state, sink, None))),
            How::Immediate => Some(tokio::spawn(async move {
                let reason = StopReason::new("Example policy stop.").immediate();
                stop_with(&*sink, &state, StopRequest::Policy { id: 1, reason }).await
            })),
        }
    }

    async fn stop(&self) -> IonResult<()> {
        stop_server(self.state.clone(), self.sink.clone(), Some(1)).await
    }

    async fn snapshot(&self) -> ServerState {
        self.state.server.lock().await.snapshot()
    }

    /// Waits until the slot holds a stop error, and gives it.
    async fn unconfirmed(&self) -> String {
        let shown = async {
            loop {
                if let Some(error) = self.snapshot().await.stop_error {
                    return error;
                }
                assert!(!*self.exited.borrow(), "an exit was reported instead");
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(20), shown)
            .await
            .expect("no unconfirmed stop was shown")
    }

    fn exits(&mut self) -> Vec<ExitEvent> {
        self.events.extend(self.sink.take());
        let exits = self.events.iter().filter_map(|event| match event {
            IonEvent::ServerExited(exit) => Some(exit.clone()),
            _ => None,
        });
        exits.collect()
    }

    /// The process lives, so nothing may say that it ended.
    async fn assert_held(&mut self) {
        assert!(!self.process.gone(), "the test needs a live process");
        assert!(!*self.exited.borrow());
        assert!(self.exits().is_empty(), "an exit before the end");
        let state = self.snapshot().await;
        assert_eq!(state.phase, ServerPhase::Stopping);
        assert_eq!(state.pid, Some(self.pid));
        let refused = start_server(self.state.clone(), self.sink.clone(), config(), None, None);
        match refused.await {
            Err(IonError::Failure(failure)) => {
                assert!(failure.message.contains("still stopping"), "{failure:?}")
            }
            other => panic!("a second server may not start: {other:?}"),
        }
    }

    /// Waits for the exit report: one, after the real end, with a free slot.
    async fn ended(&mut self) -> ExitEvent {
        let done = self.exited.wait_for(|done| *done);
        tokio::time::timeout(Duration::from_secs(20), done)
            .await
            .expect("no exit was reported")
            .unwrap();
        assert!(self.process.gone(), "reported before the process ended");
        let state = self.snapshot().await;
        assert_eq!(
            (state.phase, state.stop_error),
            (ServerPhase::Stopped, None)
        );
        assert_eq!(self.state.server.lock().await.start_blocker(), None);
        let exits = self.exits();
        assert_eq!(exits.len(), 1);
        exits[0].clone()
    }
}

fn config() -> crate::commands::server::ServerConfig {
    serde_json::from_value(
        serde_json::json!({"model_path": "/m/x.gguf", "host": "127.0.0.1", "port": 8080}),
    )
    .unwrap()
}

#[tokio::test]
async fn one_failed_wait_changes_nothing() {
    for how in [How::Natural, How::Graceful, How::Immediate] {
        let mut server = Server::start(1, 0).await;
        // The first wait has failed by now, on a server that runs well.
        tokio::time::sleep(RETRY_FIRST * 3).await;
        assert_eq!(server.snapshot().await.phase, ServerPhase::Ready, "{how:?}");
        server.faults.waits.store(1, SeqCst);
        let stop = server.end(how);
        let exit = server.ended().await;
        assert!(exit.code.is_some() || exit.signal.is_some(), "{exit:?}");
        if how == How::Natural {
            assert_eq!(exit.message, "exited with code 0");
        }
        if let Some(stop) = stop {
            stop.await.unwrap().unwrap();
        }
    }
}

#[tokio::test]
async fn a_live_server_that_cannot_be_waited_for_is_held_until_a_stop_ends_it() {
    let mut server = Server::start(ALWAYS, 0).await;
    let error = server.unconfirmed().await;
    assert!(error.contains(&format!("(pid {})", server.pid)), "{error}");
    assert!(error.contains("injected wait failure"), "{error}");
    assert!(error.contains("Choose Stop to try again"), "{error}");
    server.assert_held().await;
    // The retries say it once.
    tokio::time::sleep(RETRY_FIRST * 8).await;
    server.assert_held().await;
    let stopping = |event: &&IonEvent| matches!(event, IonEvent::ServerStopping(_));
    assert_eq!(server.events.iter().filter(stopping).count(), 1);

    server.stop().await.unwrap();
    let exit = server.ended().await;
    assert_eq!((exit.code, exit.signal), (None, None));
    assert_eq!(exit.message, "exited");
}

#[tokio::test]
async fn a_requested_stop_that_can_neither_kill_nor_wait_is_held() {
    for how in [How::Graceful, How::Immediate] {
        let mut server = Server::start(ALWAYS, ALWAYS).await;
        let stop = server.end(how).unwrap();
        server.unconfirmed().await;
        server.assert_held().await;
        assert!(stop.await.unwrap().is_err());
        server.assert_held().await;
        server.faults.signals.store(0, SeqCst);
        server.stop().await.unwrap();
        server.ended().await;
    }
}

#[tokio::test]
async fn a_failed_kill_is_shown_and_each_stop_sends_another() {
    for how in [How::Graceful, How::Immediate] {
        let mut server = Server::start(0, ALWAYS).await;
        let error = server.end(how).unwrap().await.unwrap().unwrap_err();
        assert!(error.detail().contains("could not end the server process"));
        assert_eq!(server.snapshot().await.stop_error, Some(error.detail()));
        server.assert_held().await;
        // A second failure keeps the state.
        server.stop().await.unwrap_err();
        assert!(server.snapshot().await.stop_error.is_some());
        server.assert_held().await;
        assert_eq!(server.faults.sent.load(SeqCst), 0);
        // The third stop really kills it.
        server.faults.signals.store(0, SeqCst);
        server.stop().await.unwrap();
        assert_eq!(server.faults.sent.load(SeqCst), 1);
        let exit = server.ended().await;
        assert!(exit.code.is_some() || exit.signal.is_some(), "{exit:?}");
        // The first stop's reason stays with the exit.
        assert_eq!(exit.stop_reason.is_some(), how == How::Immediate);
    }
}

#[tokio::test]
async fn a_process_that_is_gone_is_released_although_waiting_fails() {
    for how in [How::Natural, How::Graceful, How::Immediate] {
        let mut server = Server::start(ALWAYS, 0).await;
        let stop = server.end(how);
        let exit = server.ended().await;
        assert_eq!((exit.code, exit.signal), (None, None), "{how:?}");
        if let Some(stop) = stop {
            stop.await.unwrap().unwrap();
        }
    }
}

#[tokio::test]
async fn a_policy_stop_still_ends_a_server_that_could_not_be_waited_for() {
    let mut server = Server::start(ALWAYS, 0).await;
    server.unconfirmed().await;
    let stop = server.end(How::Immediate).unwrap();
    stop.await.unwrap().unwrap();
    let exit = server.ended().await;
    assert_eq!(exit.stop_reason.unwrap().headline, "Example policy stop.");
}

/// An exit nobody asked for never reads as a stop, although the server was
/// shown as stopping.
#[cfg(unix)]
#[tokio::test]
async fn an_unrequested_exit_after_failed_waits_keeps_its_wording() {
    let mut server = Server::start(ALWAYS, 0).await;
    server.unconfirmed().await;
    server.faults.waits.store(0, SeqCst);
    assert_eq!(unsafe { libc::kill(server.pid as i32, libc::SIGTERM) }, 0);
    let exit = server.ended().await;
    assert_eq!(exit.message, "killed by signal 15 (SIGTERM)");
}

/// The real error: somebody else reaped the child, so its pid is free. The
/// watcher runs on this test's thread, so it sees the child only afterwards.
#[cfg(unix)]
#[tokio::test]
async fn a_child_reaped_elsewhere_is_released() {
    let mut server = Server::start(0, 0).await;
    let pid = server.pid as i32;
    let mut status = 0;
    assert_eq!(unsafe { libc::kill(pid, libc::SIGKILL) }, 0);
    assert_eq!(unsafe { libc::waitpid(pid, &mut status, 0) }, pid);
    let exit = server.ended().await;
    assert_eq!((exit.code, exit.signal), (None, None));
}

#[cfg(unix)]
#[tokio::test]
async fn an_immediate_stop_skips_the_grace_period_and_a_graceful_one_does_not_kill() {
    for (how, signal) in [(How::Graceful, 15), (How::Immediate, 9)] {
        let mut server = Server::start(0, 0).await;
        server.end(how).unwrap().await.unwrap().unwrap();
        // SIGTERM ends this process: a SIGKILL that came without one
        // skipped the grace period, and one after it would say so.
        let exit = server.ended().await;
        assert_eq!(exit.signal, Some(signal), "{how:?}");
        assert!(
            !exit.message.contains("after SIGTERM did not stop it"),
            "{how:?}: {}",
            exit.message
        );
    }
}

#[cfg(unix)]
#[tokio::test]
async fn an_engine_that_ignores_sigterm_is_killed_after_the_grace_period() {
    let dir = crate::commands::models::test_dirs::TempDir::new("sigterm-trap");
    let armed = dir.path().join("armed");
    let mut command = Command::new("/bin/sh");
    command
        .args(["-c", "trap '' TERM; : > \"$ION_TEST_ARMED\"; read line"])
        .env("ION_TEST_ARMED", &armed);
    let mut server = Server::start_command(command, 0, 0).await;
    // The shell writes the marker once it has set its trap.
    let set = async {
        while !armed.exists() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(60), set)
        .await
        .expect("the shell never set its trap");
    let started = std::time::Instant::now();
    server.stop().await.unwrap();
    assert!(started.elapsed() >= STOP_GRACE);
    assert_eq!(
        server.ended().await.message,
        "stopped by signal 9 (SIGKILL) after SIGTERM did not stop it"
    );
}

#[tokio::test]
async fn a_stop_ends_only_its_own_process() {
    let mut one = Server::start(0, 0).await;
    let mut other = Server::start(0, 0).await;
    one.stop().await.unwrap();
    // It ended at the stop, with no force-kill after a grace period.
    let exit = one.ended().await;
    assert!(
        !exit.message.contains("after SIGTERM did not stop it"),
        "{}",
        exit.message
    );
    #[cfg(unix)]
    assert_eq!(exit.signal, Some(15));
    assert!(!other.process.gone());
    other.stop().await.unwrap();
    other.ended().await;
}
