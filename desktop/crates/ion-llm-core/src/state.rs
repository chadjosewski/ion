use serde::Serialize;
use std::sync::Arc;
use tokio::sync::{mpsc, watch, Mutex, OwnedMutexGuard};

use crate::commands::server::setup::{Setup, SetupReads};
use crate::commands::server::sign_in::SignIn;
use crate::commands::server::ServerConfig;
use crate::commands::server_log::LogBuffer;
use crate::launch_policy::{Extensions, LaunchRecord, ReplacedServer, StopReason};
use crate::paths::DataRoot;
use crate::{IonError, IonResult};

/// How a stop ends the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StopMode {
    /// Ask it to exit first, then force it after the grace period (Unix);
    /// Windows always forces it.
    Graceful,
    /// Force it at once.
    Immediate,
}

/// Lifecycle of the server ion manages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ServerPhase {
    Stopped,
    /// Spawned; the readiness endpoint has not answered 2xx yet (model loading).
    Starting,
    /// The readiness endpoint answered while our child was alive.
    Ready,
    /// A stop was requested, or waiting for the process failed; kept until the
    /// exit watcher has seen the process end.
    Stopping,
}

/// A server child owned by the exit-watcher task. The handle only carries
/// the channels needed to stop it and to learn when it has gone.
pub struct ServerHandle {
    pub id: u64,
    pub pid: Option<u32>,
    pub(crate) windows_creation_time: Option<u64>,
    /// Captured before the exit watcher can reap/release the numeric PID.
    #[cfg(target_os = "linux")]
    pub(crate) process_pin: Option<Arc<crate::commands::server::linux_probe::ProcessPin>>,
    pub config: ServerConfig,
    /// What ion started: the effective-launch record, secret values
    /// redacted.
    pub(crate) launch: Option<Arc<LaunchRecord>>,
    /// The local model files its command line loads, read when it started:
    /// a delete of any of them is refused.
    pub(crate) model_files: Vec<std::path::PathBuf>,
    pub phase: ServerPhase,
    /// Why the end is not confirmed while the process may still be alive.
    pub stop_error: Option<String>,
    /// Each send asks the retained-child watcher to stop and reap the child
    /// in that mode; dropping it asks for a graceful stop.
    pub(crate) kill_tx: Option<mpsc::UnboundedSender<StopMode>>,
    /// Whether a stop was asked for. Stopping without one means that the exit
    /// watcher could not wait for the process.
    pub(crate) stop_requested: bool,
    /// Why a launch policy stopped this server, once one has.
    pub(crate) stop_reason: Option<StopReason>,
    /// Turns true once the watcher has seen the process end.
    pub exited: watch::Receiver<bool>,
    /// Which readiness check is under way while Starting, and whether the
    /// last one ended without an answer.
    pub(crate) readiness: ReadinessProbe,
}

/// Why ion no longer knows whether a Starting server is ready: its readiness
/// checks ended without the server answering. The process keeps running and
/// ion still owns it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReadinessGap {
    /// The checks ran for their whole time limit.
    Deadline,
    /// No HTTP client could be built, so no check was sent.
    ClientUnavailable,
    /// A server answered on the port, but ion could not confirm that the
    /// answer came from the process ion started: the check failed or timed
    /// out, the address cannot be checked, or another process holds the port.
    NotConfirmed,
}

/// The readiness checks of a Starting server, as `ServerState` reports them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReadinessCheck {
    /// 1 for the checks every start runs; each Retry adds one.
    pub attempt: u32,
    /// Set once the checks of `attempt` ended without the server answering.
    pub unknown: Option<ReadinessGap>,
}

/// A server's readiness checks: which attempt runs, and how the last one
/// ended when it ended without an answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReadinessProbe {
    pub(crate) attempt: u32,
    pub(crate) unknown: Option<ReadinessGap>,
}

impl Default for ReadinessProbe {
    /// The first checks, which every start runs.
    fn default() -> Self {
        Self {
            attempt: 1,
            unknown: None,
        }
    }
}

impl ServerHandle {
    /// What `ServerState` reports of the readiness checks: only while
    /// Starting, and only once a Retry ran or the checks ended without an
    /// answer, so the first checks of a start serialize as before.
    fn readiness_check(&self) -> Option<ReadinessCheck> {
        let r = &self.readiness;
        (self.phase == ServerPhase::Starting && (r.attempt > 1 || r.unknown.is_some())).then_some(
            ReadinessCheck {
                attempt: r.attempt,
                unknown: r.unknown,
            },
        )
    }
}

/// What a stop needs, taken from the slot when it begins.
pub struct StopTicket {
    pub id: u64,
    pub pid: Option<u32>,
    pub(crate) kill_tx: Option<mpsc::UnboundedSender<StopMode>>,
    pub exited: watch::Receiver<bool>,
    /// How this stop ends the server.
    pub(crate) mode: StopMode,
}

/// Managed-server state for `get_server_state` and the lifecycle events.
#[derive(Debug, Clone, Serialize)]
pub struct ServerState {
    /// The current server, or the last one once it has exited (0 before the
    /// first start), so the UI can tell a late event from a newer server's.
    pub id: u64,
    pub phase: ServerPhase,
    pub config: Option<ServerConfig>,
    pub pid: Option<u32>,
    pub stop_error: Option<String>,
    /// The current server's effective-launch record; left out when there
    /// is none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) launch: Option<LaunchRecord>,
    /// Why a launch policy stopped this server, also once it has exited;
    /// left out when none did.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) stop_reason: Option<StopReason>,
    /// While Starting: a Retry's checks, or checks that ended without an
    /// answer. Left out for the first checks of a start and in every other
    /// phase.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub readiness: Option<ReadinessCheck>,
}

/// The managed-server slot. Only the exit watcher empties it, so a handle is
/// never dropped while its process may still be running.
#[derive(Default)]
pub struct ServerSlot {
    /// Id of the newest server started (0 before the first start).
    pub last_id: u64,
    /// The lowest id the next start may take. A start takes its id before
    /// its preparation notes; one refused after that leaves a gap, because
    /// `last_id` changes only when a server is spawned.
    pub(crate) next_generation: u64,
    pub current: Option<ServerHandle>,
    /// The id and policy stop reason of the last server to exit, when a
    /// launch policy stopped it, kept until the next server starts.
    pub(crate) last_stop: Option<(u64, StopReason)>,
}

impl ServerSlot {
    pub fn snapshot(&self) -> ServerState {
        match &self.current {
            Some(h) => ServerState {
                id: h.id,
                phase: h.phase,
                config: Some(h.config.clone()),
                pid: h.pid,
                stop_error: h.stop_error.clone(),
                launch: h.launch.as_deref().cloned(),
                stop_reason: h.stop_reason.clone(),
                readiness: h.readiness_check(),
            },
            None => ServerState {
                id: self.last_id,
                phase: ServerPhase::Stopped,
                config: None,
                pid: None,
                stop_error: None,
                launch: None,
                stop_reason: self.last_stop_reason(self.last_id),
                readiness: None,
            },
        }
    }

    /// Why a launch policy stopped server `id`, once it has exited.
    pub(crate) fn last_stop_reason(&self, id: u64) -> Option<StopReason> {
        match &self.last_stop {
            Some((stopped, reason)) if *stopped == id => Some(reason.clone()),
            _ => None,
        }
    }

    /// The running server as a launch replaces it, if one is running.
    pub(crate) fn replaced(&self) -> Option<ReplacedServer> {
        let h = self.current.as_ref()?;
        Some(ReplacedServer {
            server_id: h.id,
            pid: h.pid,
            windows_creation_time: h.windows_creation_time,
            record: h.launch.as_deref().cloned(),
        })
    }

    /// Why a new server may not start now, if it may not.
    pub fn start_blocker(&self) -> Option<&'static str> {
        match self.current.as_ref()?.phase {
            ServerPhase::Stopping => Some("the previous server is still stopping"),
            _ => Some("server already running"),
        }
    }

    /// The id for a start, taken under the slot lock before its preparation
    /// notes: above every id taken or started before. What `snapshot`
    /// reports changes only at `record_start`.
    pub(crate) fn allocate_generation(&mut self) -> u64 {
        let id = self.next_generation.max(self.last_id + 1);
        self.next_generation = id + 1;
        id
    }

    /// Server `id` has just been spawned: it becomes the last id, and the
    /// last server's policy stop reason is dropped.
    pub(crate) fn record_start(&mut self, id: u64) {
        self.last_id = id;
        self.last_stop = None;
    }

    /// Whether server `id` is current and still waiting to become ready.
    pub fn is_starting(&self, id: u64) -> bool {
        matches!(&self.current, Some(h) if h.id == id && h.phase == ServerPhase::Starting)
    }

    /// Starting → Ready, only while server `id` is still alive in the slot.
    pub fn mark_ready(&mut self, id: u64) -> bool {
        match self.current.as_mut() {
            Some(h) if h.id == id && h.phase == ServerPhase::Starting => {
                h.phase = ServerPhase::Ready;
                h.readiness.unknown = None;
                true
            }
            _ => false,
        }
    }

    /// Whether checks `attempt` of server `id` are the ones that count: the
    /// server is current, Starting, and no later Retry has begun.
    pub(crate) fn is_probing(&self, id: u64, attempt: u32) -> bool {
        matches!(&self.current, Some(h) if h.id == id
            && h.phase == ServerPhase::Starting
            && h.readiness.attempt == attempt
            && h.readiness.unknown.is_none())
    }

    /// Checks `attempt` of server `id` ended without an answer, for `gap`.
    /// The server stays Starting and keeps its process. False when they no
    /// longer count (see `is_probing`), so a late end changes nothing.
    pub(crate) fn mark_readiness_unknown(
        &mut self,
        id: u64,
        attempt: u32,
        gap: ReadinessGap,
    ) -> bool {
        if !self.is_probing(id, attempt) {
            return false;
        }
        if let Some(h) = self.current.as_mut() {
            h.readiness.unknown = Some(gap);
        }
        true
    }

    /// A Retry of server `id`'s readiness checks: the attempt it runs, only
    /// while the server is current, Starting and its last checks ended
    /// without an answer. Clearing that and counting the attempt here, under
    /// one lock, lets only one of two Retries run.
    pub(crate) fn begin_readiness_retry(&mut self, id: u64) -> Option<u32> {
        let h = self.current.as_mut()?;
        if h.id != id || h.phase != ServerPhase::Starting || h.readiness.unknown.is_none() {
            return None;
        }
        h.readiness.attempt += 1;
        h.readiness.unknown = None;
        Some(h.readiness.attempt)
    }

    /// Move the current server to Stopping, for a graceful stop. None when
    /// nothing is running.
    pub fn begin_stop(&mut self) -> Option<StopTicket> {
        let h = self.current.as_mut()?;
        h.phase = ServerPhase::Stopping;
        h.stop_requested = true;
        h.stop_error = None;
        Some(StopTicket {
            id: h.id,
            pid: h.pid,
            kill_tx: h.kill_tx.clone(),
            exited: h.exited.clone(),
            mode: StopMode::Graceful,
        })
    }

    /// Move server `id` to Stopping because a launch policy asked, and record
    /// `reason`; the stop is immediate when the reason says so. None when
    /// `id` is not the current server or a stop was already asked for.
    pub(crate) fn begin_policy_stop(&mut self, id: u64, reason: StopReason) -> Option<StopTicket> {
        let h = self.current.as_mut()?;
        if h.id != id || h.stop_requested {
            return None;
        }
        h.phase = ServerPhase::Stopping;
        h.stop_requested = true;
        h.stop_error = None;
        let mode = if reason.immediate {
            StopMode::Immediate
        } else {
            StopMode::Graceful
        };
        h.stop_reason = Some(reason);
        Some(StopTicket {
            id: h.id,
            pid: h.pid,
            kill_tx: h.kill_tx.clone(),
            exited: h.exited.clone(),
            mode,
        })
    }

    /// Record a stop that gave up. The slot stays Stopping, so nothing new
    /// starts while the old process may still hold the port and the memory.
    pub fn fail_stop(&mut self, id: u64, error: String) -> bool {
        match self.current.as_mut() {
            Some(h) if h.id == id => {
                h.stop_error = Some(error);
                true
            }
            _ => false,
        }
    }

    /// The exit watcher could not wait for server `id`, or could not kill it:
    /// it is Stopping until its end is seen. False when `id` is not current or
    /// this attempt already has an error, so a retry repeats nothing.
    pub(crate) fn unconfirmed(&mut self, id: u64, error: String) -> bool {
        match self.current.as_mut() {
            Some(h) if h.id == id && h.stop_error.is_none() => {
                h.phase = ServerPhase::Stopping;
                h.stop_error = Some(error);
                true
            }
            _ => false,
        }
    }

    /// Empty the slot once the end of server `id` was seen, keeping its policy
    /// stop reason as the last stop. Returns the phase it was in.
    pub fn finish(&mut self, id: u64) -> Option<ServerPhase> {
        if self.current.as_ref().map(|h| h.id) != Some(id) {
            return None;
        }
        let h = self.current.take()?;
        self.last_stop = h.stop_reason.map(|reason| (h.id, reason));
        Some(h.phase)
    }
}

/// How long a path-changing command (Start's preparation, a delete and its
/// plan, Save paths) waits for earlier model or path work before it reports
/// busy. Ordinary holders take milliseconds; a Start that is still preparing
/// or a path migration can take far longer.
pub(crate) const PATH_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// ion's shared state: a cheap handle, so spawned tasks clone it instead of
/// looking it up again. Fields are reached through `Deref`.
#[derive(Clone)]
pub struct AppState(Arc<AppStateInner>);

pub struct AppStateInner {
    pub(crate) server: Arc<Mutex<ServerSlot>>,
    /// Serialize path commits with server admission, without blocking Stop/state reads.
    pub(crate) path_change_lock: Arc<Mutex<()>>,
    /// How long a path-changing command waits for the path admission lock,
    /// and then for the storage mutex, before it reports busy.
    pub(crate) path_wait: std::time::Duration,
    /// One stop at a time, so concurrent callers do not double-signal the child.
    pub(crate) stop_lock: Mutex<()>,
    /// The launch policy providers ion runs with.
    pub(crate) extensions: Extensions,
    /// `launch_recheck`'s engine revision reads, one at a time.
    pub(crate) engine_reads: Arc<crate::commands::server::EngineReads>,
    /// The setup checks `check_launch` runs before any provider.
    pub(crate) setup: Setup,
    /// The sign-in task's server, as a switch from it recognises it.
    pub(crate) sign_in: SignIn,
    /// The last server log lines, for a window that opens mid-run.
    pub(crate) log: Arc<LogBuffer>,
    /// The pop-out log window's logical size when it was last closed in this run.
    pub(crate) log_window_size: std::sync::Mutex<Option<(f64, f64)>>,
    /// Where configuration and local data live.
    pub(crate) data_root: DataRoot,
    /// The Settings copies this state served, which a save is compared with.
    pub(crate) settings_bases: std::sync::Mutex<crate::commands::settings::SettingsBases>,
    /// The option questions asked last, which `confirmed` answers.
    pub(crate) asked: crate::option_guard::Asked,
}

impl std::ops::Deref for AppState {
    type Target = AppStateInner;

    fn deref(&self) -> &AppStateInner {
        &self.0
    }
}

impl AppState {
    /// ion's state on the platform's known folders: desktop app only; the
    /// daemon and tests use `with_data_root`.
    pub fn new(extensions: Extensions) -> Self {
        Self::with_data_root(extensions, DataRoot::KnownFolders)
    }

    /// ion's state on `data_root`.
    pub fn with_data_root(extensions: Extensions, data_root: DataRoot) -> Self {
        Self(Arc::new(AppStateInner {
            server: Arc::new(Mutex::new(ServerSlot::default())),
            path_change_lock: Arc::new(Mutex::new(())),
            path_wait: PATH_WAIT,
            stop_lock: Mutex::new(()),
            extensions,
            engine_reads: Arc::default(),
            setup: Setup::new(SetupReads::system()),
            sign_in: SignIn::system(data_root.clone()),
            log: Arc::default(),
            log_window_size: std::sync::Mutex::new(None),
            data_root,
            settings_bases: Default::default(),
            asked: Default::default(),
        }))
    }

    /// This state with `wait` as its path wait (`PATH_WAIT`), for tests that
    /// stall the work holding the path locks. Call it before cloning.
    #[cfg(test)]
    pub(crate) fn with_path_wait(mut self, wait: std::time::Duration) -> Self {
        Arc::get_mut(&mut self.0)
            .expect("the path wait is set before the state is shared")
            .path_wait = wait;
        self
    }

    /// This state with `setup` and `sign_in` in place of this computer's, for
    /// tests of `check_launch`. Call it before cloning.
    #[cfg(all(test, not(target_os = "macos")))]
    pub(crate) fn with_checks(mut self, setup: Setup, sign_in: SignIn) -> Self {
        let inner = Arc::get_mut(&mut self.0).expect("set before the state is shared");
        (inner.setup, inner.sign_in) = (setup, sign_in);
        self
    }

    /// The path admission lock, waited for `path_wait` at most: then the
    /// command gives up with `IonError::paths_busy` and has changed nothing.
    /// A wait that gave up never takes the lock later. The admission's
    /// deadline, fixed before the wait, also bounds the storage mutex, so
    /// both waits together last `path_wait` at most.
    pub(crate) async fn admit_paths(&self) -> IonResult<PathAdmission> {
        self.admit_paths_within(self.path_wait).await
    }

    /// `admit_paths` with a wait of its own.
    pub(crate) async fn admit_paths_within(
        &self,
        wait: std::time::Duration,
    ) -> IonResult<PathAdmission> {
        let deadline = std::time::Instant::now() + wait;
        let guard =
            tokio::time::timeout_at(deadline.into(), self.path_change_lock.clone().lock_owned())
                .await
                .map_err(|_| IonError::paths_busy())?;
        Ok(PathAdmission {
            _guard: guard,
            deadline,
        })
    }
}

/// The path admission lock, held until dropped, and the deadline its wait
/// started with: the storage mutex is waited for until the same deadline.
pub(crate) struct PathAdmission {
    _guard: OwnedMutexGuard<()>,
    deadline: std::time::Instant,
}

impl PathAdmission {
    /// The deadline of this admission's wait, for `paths::storage_by`.
    pub(crate) fn deadline(&self) -> std::time::Instant {
        self.deadline
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A slot holding one freshly started server, plus the watcher's ends.
    fn started_slot() -> (
        ServerSlot,
        mpsc::UnboundedReceiver<StopMode>,
        watch::Sender<bool>,
    ) {
        let config: ServerConfig = serde_json::from_value(serde_json::json!({
            "model_path": "/models/a.gguf",
            "host": "127.0.0.1",
            "port": 8080
        }))
        .unwrap();
        let (kill_tx, kill_rx) = mpsc::unbounded_channel::<StopMode>();
        let (exited_tx, exited) = watch::channel(false);
        let mut slot = ServerSlot::default();
        let id = slot.allocate_generation();
        slot.record_start(id);
        slot.current = Some(ServerHandle {
            id,
            pid: Some(4242),
            windows_creation_time: None,
            #[cfg(target_os = "linux")]
            process_pin: None,
            config,
            launch: None,
            model_files: Vec::new(),
            phase: ServerPhase::Starting,
            stop_error: None,
            kill_tx: Some(kill_tx),
            stop_requested: false,
            stop_reason: None,
            exited,
            readiness: Default::default(),
        });
        (slot, kill_rx, exited_tx)
    }

    #[test]
    fn empty_slot_is_stopped_and_may_start() {
        let slot = ServerSlot::default();
        let s = slot.snapshot();
        assert_eq!((s.id, s.phase), (0, ServerPhase::Stopped));
        assert!(s.config.is_none());
        assert_eq!(slot.start_blocker(), None);
    }

    #[test]
    fn ready_only_from_starting_for_the_current_id() {
        let (mut slot, _kill_rx, _exited_tx) = started_slot();
        assert!(slot.is_starting(1));
        assert!(!slot.mark_ready(2), "another server's probe");
        assert!(slot.mark_ready(1));
        assert_eq!(slot.snapshot().phase, ServerPhase::Ready);
        assert!(!slot.mark_ready(1), "already ready");
        assert!(!slot.is_starting(1));
        assert_eq!(slot.start_blocker(), Some("server already running"));
    }

    #[test]
    fn late_unknown_from_an_older_attempt_is_ignored() {
        let (mut slot, _kill_rx, _exited_tx) = started_slot();
        assert!(slot.mark_readiness_unknown(1, 1, ReadinessGap::Deadline));
        assert!(
            !slot.mark_readiness_unknown(1, 1, ReadinessGap::ClientUnavailable),
            "recorded once"
        );
        assert_eq!(slot.begin_readiness_retry(1), Some(2));
        assert!(!slot.mark_readiness_unknown(1, 1, ReadinessGap::Deadline));
        assert!(!slot.is_probing(1, 1) && slot.is_probing(1, 2));
        assert_eq!(
            slot.snapshot().readiness,
            Some(ReadinessCheck {
                attempt: 2,
                unknown: None
            })
        );
        assert!(slot.mark_readiness_unknown(1, 2, ReadinessGap::NotConfirmed));
        assert_eq!(
            slot.snapshot().readiness,
            Some(ReadinessCheck {
                attempt: 2,
                unknown: Some(ReadinessGap::NotConfirmed)
            })
        );
    }

    #[test]
    fn snapshot_reports_readiness_only_while_starting() {
        let (mut slot, _kill_rx, _exited_tx) = started_slot();
        assert_eq!(slot.snapshot().readiness, None, "a start's first checks");
        assert!(slot.mark_readiness_unknown(1, 1, ReadinessGap::Deadline));
        assert!(slot.snapshot().readiness.is_some());
        assert_eq!(slot.begin_readiness_retry(1), Some(2));
        assert!(slot.mark_ready(1));
        assert_eq!(slot.snapshot().readiness, None, "gone once ready");
        assert_eq!(slot.begin_readiness_retry(1), None, "nothing to retry");
        let (mut slot, _kill_rx, _exited_tx) = started_slot();
        assert!(slot.mark_readiness_unknown(1, 1, ReadinessGap::Deadline));
        slot.begin_stop().unwrap();
        assert_eq!(slot.snapshot().readiness, None, "gone once stopping");
        assert!(slot.begin_readiness_retry(1).is_none());
        assert!(!slot.mark_ready(1));
    }

    #[test]
    fn stop_keeps_the_handle_until_the_watcher_finishes() {
        let (mut slot, _kill_rx, _exited_tx) = started_slot();
        let ticket = slot.begin_stop().unwrap();
        assert_eq!((ticket.id, ticket.pid), (1, Some(4242)));
        assert!(ticket.kill_tx.is_some());
        assert_eq!(slot.snapshot().phase, ServerPhase::Stopping);
        assert_eq!(
            slot.start_blocker(),
            Some("the previous server is still stopping")
        );
        assert!(
            !slot.mark_ready(1),
            "a late probe must not revive a stopping server"
        );

        // A second stop can ask the watcher for another kill.
        assert!(slot.begin_stop().unwrap().kill_tx.is_some());

        assert_eq!(slot.finish(1), Some(ServerPhase::Stopping));
        let s = slot.snapshot();
        assert_eq!((s.id, s.phase), (1, ServerPhase::Stopped));
        assert_eq!(slot.start_blocker(), None);
        assert!(slot.begin_stop().is_none());
    }

    #[test]
    fn failed_stop_stays_stopping_and_blocks_start() {
        let (mut slot, _kill_rx, _exited_tx) = started_slot();
        slot.begin_stop().unwrap();
        assert!(!slot.fail_stop(7, "other".into()));
        assert!(slot.fail_stop(1, "did not exit".into()));
        let s = slot.snapshot();
        assert_eq!(s.phase, ServerPhase::Stopping);
        assert_eq!(s.stop_error.as_deref(), Some("did not exit"));
        assert!(slot.start_blocker().is_some());

        // Retrying clears the old error until that attempt fails too.
        slot.begin_stop().unwrap();
        assert_eq!(slot.snapshot().stop_error, None);
    }

    #[test]
    fn an_unconfirmed_end_blocks_start_and_still_takes_a_policy_stop() {
        let (mut slot, _kill_rx, _exited_tx) = started_slot();
        assert!(slot.mark_ready(1));
        assert!(!slot.unconfirmed(7, "other".into()));
        assert!(slot.unconfirmed(1, "first".into()));
        assert!(!slot.unconfirmed(1, "again".into()), "said once");
        let s = slot.snapshot();
        assert_eq!(s.phase, ServerPhase::Stopping);
        assert_eq!(s.stop_error.as_deref(), Some("first"));
        assert!(slot.start_blocker().is_some());
        // Nobody asked for a stop yet, so a policy still can.
        assert!(slot.begin_policy_stop(1, StopReason::new("x")).is_some());
        assert!(slot.begin_policy_stop(1, StopReason::new("y")).is_none());
        assert!(slot.unconfirmed(1, "second".into()), "a new attempt");
    }

    #[test]
    fn a_stop_that_gives_up_after_the_reap_finds_nothing_to_fail() {
        let (mut slot, _kill_rx, _exited_tx) = started_slot();
        slot.begin_stop().unwrap();
        // The watcher reaps the child just after the stop's wait timed out.
        assert_eq!(slot.finish(1), Some(ServerPhase::Stopping));
        assert!(!slot.fail_stop(1, "did not exit".into()));
        let s = slot.snapshot();
        assert_eq!((s.phase, s.stop_error), (ServerPhase::Stopped, None));
    }

    #[test]
    fn unrequested_exit_reports_the_phase_and_ignores_other_ids() {
        let (mut slot, _kill_rx, _exited_tx) = started_slot();
        assert_eq!(slot.finish(2), None);
        assert!(slot.current.is_some());
        assert_eq!(slot.finish(1), Some(ServerPhase::Starting));
        assert_eq!(
            slot.allocate_generation(),
            2,
            "ids keep growing after an exit"
        );
    }

    #[test]
    fn a_running_state_gains_only_its_launch_record() {
        let (mut slot, _kill_rx, _exited_tx) = started_slot();
        slot.current.as_mut().unwrap().launch =
            Some(Arc::new(crate::launch_policy::LaunchRecord::default()));
        let mut json = serde_json::to_value(slot.snapshot()).unwrap();
        assert!(json.as_object_mut().unwrap().remove("launch").is_some());
        assert_eq!(
            json,
            serde_json::json!({"id":1,"phase":"starting","config":{"model_path":"/models/a.gguf","host":"127.0.0.1","port":8080,
            "ctx_size":null,"n_gpu_layers":null,"threads":null,"extra_args":null},"pid":4242,"stop_error":null})
        );
    }

    #[test]
    fn a_policy_stop_records_its_reason_for_that_server_only() {
        let (mut slot, _kill_rx, _exited_tx) = started_slot();
        let reason = StopReason::new("Stopped by policy: example.").immediate();
        assert!(
            slot.begin_policy_stop(2, reason.clone()).is_none(),
            "another generation"
        );
        assert_eq!(
            slot.begin_policy_stop(1, reason.clone()).unwrap().mode,
            StopMode::Immediate
        );
        assert_eq!(slot.snapshot().stop_reason.as_ref(), Some(&reason));
        assert!(
            slot.begin_policy_stop(1, reason.clone()).is_none(),
            "already stopping"
        );
        assert_eq!(slot.finish(1), Some(ServerPhase::Stopping));
        assert_eq!(
            slot.snapshot().stop_reason,
            Some(reason),
            "kept for a reload"
        );
        let id = slot.allocate_generation();
        slot.record_start(id);
        assert_eq!(slot.snapshot().stop_reason, None);
        assert_eq!(
            serde_json::to_value(ServerSlot::default().snapshot()).unwrap(),
            serde_json::json!({"id":0,"phase":"stopped","config":null,"pid":null,"stop_error":null})
        );
    }

    /// A start refused after its id was allocated leaves the state
    /// `get_server_state` reports unchanged, byte for byte: the last id and
    /// the last policy stop stay. A later start gets a larger id; gaps are
    /// allowed.
    #[test]
    fn a_refused_start_keeps_its_allocated_id_out_of_the_server_state() {
        let (mut slot, _kill_rx, _exited_tx) = started_slot();
        let reason = StopReason::new("Stopped by policy: example.");
        slot.begin_policy_stop(1, reason).unwrap();
        assert_eq!(slot.finish(1), Some(ServerPhase::Stopping));
        let before = serde_json::to_string(&slot.snapshot()).unwrap();
        let refused = slot.allocate_generation();
        assert_eq!(refused, 2);
        assert_eq!(
            serde_json::to_string(&slot.snapshot()).unwrap(),
            before,
            "a refused start changes nothing"
        );
        let started = slot.allocate_generation();
        assert_eq!(started, 3, "a refused start's id is not reused");
        slot.record_start(started);
        let state = slot.snapshot();
        assert_eq!(
            (state.id, state.stop_reason),
            (3, None),
            "a started server replaces the last id and stop"
        );
        let mut fixture = ServerSlot {
            last_id: 7,
            ..ServerSlot::default()
        };
        assert_eq!(
            fixture.allocate_generation(),
            8,
            "never at or below a server's id"
        );
    }

    #[test]
    fn phases_serialize_lowercase() {
        let phases = [
            ServerPhase::Stopped,
            ServerPhase::Starting,
            ServerPhase::Ready,
            ServerPhase::Stopping,
        ];
        assert_eq!(
            serde_json::to_string(&phases).unwrap(),
            r#"["stopped","starting","ready","stopping"]"#
        );
    }

    #[test]
    fn the_running_server_is_the_one_a_launch_replaces() {
        let (mut slot, _kill_rx, _exited_tx) = started_slot();
        assert_eq!(slot.replaced().unwrap().windows_creation_time, None);
        slot.current.as_mut().unwrap().windows_creation_time = Some(12345);
        let replaced = slot.replaced().unwrap();
        assert_eq!((replaced.server_id, replaced.pid), (1, Some(4242)));
        assert_eq!(replaced.windows_creation_time, Some(12345));
        assert!(ServerSlot::default().replaced().is_none());
    }
}
