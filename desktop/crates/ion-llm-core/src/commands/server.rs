use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::io;
use std::net::SocketAddr;
use std::process::{ExitStatus, Stdio};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio::net::TcpSocket;
use tokio::sync::{mpsc, watch, Mutex};

use crate::commands::server_log::{self, LogBuffer};
use crate::commands::settings::{autostart_serving, AutostartServer};
use crate::engine::launch::{ResolveMode, ResolveOptions, Resolved, PREPARE_TIMED_OUT};
use crate::engine::{ActiveEngine, InferenceEngine, Readiness};
use crate::events::{EventSink, IonEvent};
use crate::launch_policy::pipeline::{self, Request, Verdict};
use crate::launch_policy::watch::{start_watches, WatchSet};
use crate::launch_policy::{Decision, EndSignal, Purpose, ReplacedServer, StopReason};
use crate::logging::{self, Component, RefusalStage};
use crate::option_guard::{self, Admission, OptionsQuestion};
use crate::paths::DataRoot;
use crate::state::{
    AppState, ReadinessGap, ServerHandle, ServerPhase, ServerSlot, ServerState, StopMode,
};
use crate::{IonError, IonResult};
use tracing::Level;

mod exit_watch;
#[cfg(target_os = "linux")]
pub(crate) mod linux_probe;
pub mod observations;
#[cfg(any(windows, target_os = "linux"))]
mod pinned_http;
pub(crate) mod setup;
pub(crate) mod sign_in;
#[cfg(windows)]
mod windows_probe;
#[cfg(windows)]
pub(crate) use windows_probe::owned_windows_health;

use exit_watch::{EngineChild, OwnedProcess, Unconfirmed};

const MODEL_LIST_LIMIT: usize = 64 * 1024;

/// How long to wait after SIGTERM (and again after a force-kill) for the child to exit.
const STOP_GRACE: Duration = Duration::from_secs(5);

/// Upper bound for the stop while ion exits: both grace periods plus slack.
pub const EXIT_STOP_BUDGET: Duration = Duration::from_secs(12);

/// Large models can take many minutes to load from disk.
const READY_TIMEOUT: Duration = Duration::from_secs(30 * 60);
/// One completion request may wait this long for a loading model.
const COMPLETION_TIMEOUT: Duration = Duration::from_secs(30);
const HEALTH_TIMEOUT: Duration = Duration::from_secs(2);
/// Pauses between failed completion rounds; the last one repeats.
const COMPLETION_BACKOFF: [Duration; 3] = [
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(5),
];

/// A listener answers a loopback connect at once; this only bounds odd hosts
/// (slow name lookups, unroutable addresses).
const PORT_PROBE_TIMEOUT: Duration = Duration::from_millis(500);
const BIND_GUARD_TIMEOUT: Duration = Duration::from_secs(10);
/// Bounds resolving a launch, and ion's key check of the final command.
// Allow the 15-second help probe to finish and report its own outcome,
// with bounded headroom for path resolution and command preparation.
pub(crate) const PREPARE_TIMEOUT: Duration = Duration::from_secs(20);
/// How long a Start whose server has started waits for its `last_used`
/// record, so a presets file on a path that hangs cannot hold the Start.
const LAST_USED_DEADLINE: Duration = Duration::from_secs(2);

const SIGKILL: i32 = 9;
const SIGTERM: i32 = 15;
/// SIGBUS is 7 on Linux and 10 on macOS.
const SIGBUS: i32 = if cfg!(target_os = "linux") { 7 } else { 10 };

#[derive(Debug, Serialize, Deserialize, Clone)]
#[non_exhaustive]
pub struct ServerConfig {
    /// The saved setup to compare with for display, and whose kept answer
    /// `option_guard` reads; the setup's values are never started in place of
    /// these.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset_id: Option<String>,
    pub model_path: String,
    pub host: String,
    pub port: u16,
    // llama.cpp options; None falls back to Settings. Ignored by MLX.
    #[serde(default)]
    pub ctx_size: Option<u32>,
    #[serde(default)]
    pub n_gpu_layers: Option<i32>,
    #[serde(default)]
    pub threads: Option<u32>,
    #[serde(default)]
    pub extra_args: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub advanced: Option<Box<crate::engine::advanced::AdvancedOptions>>,
    /// Launch policy extension values, keyed by extension id.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub extensions: crate::launch_policy::ExtensionValues,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum StartStatus {
    /// Server `server_id` was spawned; its events and log lines carry the id.
    Started {
        server_id: u64,
    },
    ConfirmNonloopback,
    /// The launch turns on options the user has not confirmed for it, and may
    /// need the network confirmation too; nothing was spawned.
    ConfirmOptions(crate::option_guard::OptionsQuestion),
    /// Refused before start; nothing was spawned.
    Refused {
        decision: Decision,
    },
}

#[derive(Debug, Serialize, Clone)]
pub struct LogEvent {
    /// None for preparation notes; engine output carries its owning generation.
    pub id: Option<u64>,
    pub stream: String, // "stdout" | "stderr"
    pub message: String,
    /// The line's place in ion's log, from 1: the log buffer numbers each line as it records it,
    /// so windows order and deduplicate lines by it. A clear does not reuse numbers. 0 until recorded.
    pub seq: u64,
    /// The server the line belongs to: the id its start took before the
    /// preparation notes, so those notes carry it too.
    pub server_id: u64,
}

#[derive(Debug, Serialize, Clone)]
pub struct ExitEvent {
    pub id: u64,
    pub code: Option<i32>,
    /// Signal that ended the process (unix only).
    pub signal: Option<i32>,
    /// How it ended, e.g. "exited with code 1" or
    /// "killed by signal 9 (SIGKILL), possibly the kernel OOM killer".
    pub message: String,
    /// Why a launch policy stopped it; left out when none did.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stop_reason: Option<StopReason>,
}

#[derive(Debug, Serialize)]
pub struct ServerStatus {
    pub running: bool,
    pub endpoint: String,
    pub model_id: Option<String>,
    /// ion's auto-start job, when it is the server answering.
    pub autostart: Option<AutostartServer>,
}

/// HTTP probe — returns whether the endpoint responds to /v1/models.
/// Works regardless of whether ion manages the process.
pub async fn check_server_status(
    state: AppState,
    host: String,
    port: u16,
) -> IonResult<ServerStatus> {
    // ion's own server is not the auto-start job: skip the lookup.
    let managed = state.server.lock().await.snapshot();
    probe_server(
        &state.data_root,
        host,
        port,
        managed.phase == ServerPhase::Stopped,
        Some(state.server.clone()),
    )
    .await
}

/// A local credential belongs only to the endpoint ion is managing. Merely
/// asking whether another endpoint is running must not disclose that key.
pub(crate) fn managed_probe_matches(managed: &ServerState, host: &str, port: u16) -> bool {
    matches!(managed.phase, ServerPhase::Starting | ServerPhase::Ready)
        && is_local_host(host)
        && managed.config.as_ref().is_some_and(|config| {
            config.port == port && probe_host(&config.host).eq_ignore_ascii_case(probe_host(host))
        })
}

/// The probe behind `check_server_status`. `find_autostart` looks up whether
/// ion's auto-start job is the server answering.
pub(crate) async fn probe_server(
    root: &DataRoot,
    host: String,
    port: u16,
    find_autostart: bool,
    managed: Option<Arc<Mutex<ServerSlot>>>,
) -> IonResult<ServerStatus> {
    #[cfg(windows)]
    if let Some(slot) = managed {
        if let Some(reply) = windows_probe::probe(root, &host, port, slot).await {
            let running = (200..300).contains(&reply.status) || matches!(reply.status, 401 | 403);
            let model_id = if (200..300).contains(&reply.status) {
                model_id_from_bytes(&reply.body)?
            } else {
                None
            };
            return Ok(ServerStatus {
                running,
                endpoint: host_port(&host, port),
                model_id,
                autostart: None,
            });
        }
    }
    #[cfg(target_os = "linux")]
    if let Some(slot) = managed {
        if let Some(reply) = linux_probe::probe(root, &host, port, slot).await {
            let running = (200..300).contains(&reply.status) || matches!(reply.status, 401 | 403);
            let model_id = if (200..300).contains(&reply.status) {
                model_id_from_bytes(&reply.body)?
            } else {
                None
            };
            return Ok(ServerStatus {
                running,
                endpoint: host_port(&host, port),
                model_id,
                autostart: None,
            });
        }
    }
    #[cfg(target_os = "macos")]
    {
        probe_mlx_server(root, host, port, find_autostart, managed).await
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    let _ = managed;
    // A failed ownership proof never falls back to a reconnect carrying a key.
    // Public 401/403 responses still identify a running protected endpoint.
    #[cfg(not(target_os = "macos"))]
    probe_server_public(root, host, port, find_autostart).await
}

#[cfg(target_os = "macos")]
async fn probe_mlx_server(
    root: &DataRoot,
    host: String,
    port: u16,
    find_autostart: bool,
    managed: Option<Arc<Mutex<ServerSlot>>>,
) -> IonResult<ServerStatus> {
    let before = if let Some(slot) = &managed {
        let snapshot = slot.lock().await.snapshot();
        managed_probe_matches(&snapshot, &host, port).then_some(snapshot)
    } else {
        None
    };
    let configured = before
        .as_ref()
        .and_then(|state| state.config.as_ref())
        .map(|config| config.model_path.clone());
    // MLX advertises the resolved path, while the original --model argument
    // selects its default model and preserves CLI adapter settings.
    let resolved = if let Some(path) = configured.clone() {
        tokio::time::timeout(
            Duration::from_millis(800),
            tokio::task::spawn_blocking(move || {
                std::fs::canonicalize(path)
                    .ok()
                    .and_then(|path| path.to_str().map(String::from))
            }),
        )
        .await
        .ok()
        .and_then(Result::ok)
        .flatten()
    } else {
        None
    };
    let mut status = probe_server_public_with_model(
        root,
        host.clone(),
        port,
        find_autostart,
        configured.as_deref(),
        resolved.as_deref(),
    )
    .await?;
    // Neither a late HTTP response nor a slow path resolution can attach a
    // previous generation's model to a replacement or stopped server.
    if let (Some(before), Some(slot)) = (before.as_ref(), managed.as_ref()) {
        let after = slot.lock().await.snapshot();
        if !same_mlx_model_generation(before, &after, &host, port) {
            status.model_id = None;
        }
    }
    Ok(status)
}

#[cfg(any(target_os = "macos", test))]
fn same_mlx_model_generation(
    before: &ServerState,
    after: &ServerState,
    host: &str,
    port: u16,
) -> bool {
    before.id == after.id
        && managed_probe_matches(after, host, port)
        && before.config.as_ref().map(|config| &config.model_path)
            == after.config.as_ref().map(|config| &config.model_path)
}

#[cfg(any(not(target_os = "macos"), test))]
async fn probe_server_public(
    root: &DataRoot,
    host: String,
    port: u16,
    find_autostart: bool,
) -> IonResult<ServerStatus> {
    probe_server_public_with_model(root, host, port, find_autostart, None, None).await
}

async fn probe_server_public_with_model(
    root: &DataRoot,
    host: String,
    port: u16,
    find_autostart: bool,
    configured_mlx_model: Option<&str>,
    resolved_mlx_model: Option<&str>,
) -> IonResult<ServerStatus> {
    let endpoint = host_port(&host, port);
    let url = format!("{}/v1/models", server_url(&host, port));

    let mut builder = reqwest::Client::builder()
        .timeout(Duration::from_millis(800))
        .redirect(reqwest::redirect::Policy::none());
    if is_local_host(&host) {
        builder = builder.no_proxy();
    }
    let client = builder.build().map_err(|e| {
        IonError::internal(format!(
            "Cannot prepare the server status probe: {e}. Restart ion and try again."
        ))
    })?;

    // ion's auto-start engine always requires the key, so an unauthenticated
    // model list only adds an "Invalid API Key" warning to its log at every
    // poll. Its public /health answers first; once socket ownership proves the
    // job, the model list is not requested.
    #[cfg(target_os = "linux")]
    if find_autostart {
        let health = format!("{}/health", server_url(&host, port));
        if let Ok(response) = client.get(&health).send().await {
            let code = response.status().as_u16();
            if code == 200 || code == 503 {
                if let Some(peer) = autostart_peer(&host, port, response.remote_addr()) {
                    if let Some(autostart) = autostart_serving(root, peer).await {
                        // 503 while the model loads: not serving yet.
                        return Ok(ServerStatus {
                            running: code == 200,
                            endpoint,
                            model_id: None,
                            autostart: (code == 200).then_some(autostart),
                        });
                    }
                }
            }
        }
    }

    let mut response = match client.get(&url).send().await {
        Ok(r) => r,
        Err(_) => {
            return Ok(ServerStatus {
                running: false,
                endpoint,
                model_id: None,
                autostart: None,
            });
        }
    };

    let auth_required = matches!(response.status().as_u16(), 401 | 403);
    if !response.status().is_success() && !auth_required {
        return Ok(ServerStatus {
            running: false,
            endpoint,
            model_id: None,
            autostart: None,
        });
    }

    // Capture the connection peer before json consumes the response. A port
    // alone cannot distinguish servers bound to different loopback addresses.
    let peer = autostart_peer(&host, port, response.remote_addr());
    let model_id = if auth_required {
        None
    } else {
        let mut bytes = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| IonError::upstream("The server model-list response was interrupted. Check the connection and try again.".into(), true))?
        {
            if bytes.len().saturating_add(chunk.len()) > MODEL_LIST_LIMIT {
                return Err(IonError::upstream(
                    "The server model list exceeded the probe size limit. Check the engine version and model list.".into(), false,
                ));
            }
            bytes.extend_from_slice(&chunk);
        }
        if cfg!(target_os = "macos") {
            mlx_model_id_from_bytes(&bytes, configured_mlx_model, resolved_mlx_model)?
        } else {
            model_id_from_bytes(&bytes)?
        }
    };

    // The job serves this machine only.
    let autostart = if let Some(peer) = peer.filter(|_| find_autostart) {
        autostart_serving(root, peer).await
    } else {
        None
    };

    Ok(ServerStatus {
        running: true,
        endpoint,
        model_id,
        autostart,
    })
}

fn model_id_from_bytes(bytes: &[u8]) -> IonResult<Option<String>> {
    let body: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| {
        IonError::upstream(
            "The server returned an invalid model list. Check the engine version and try again."
                .into(),
            false,
        )
    })?;
    Ok(body
        .get("data")
        .and_then(|d| d.as_array())
        .and_then(|a| a.first())
        .and_then(|m| m.get("id"))
        .and_then(|id| id.as_str())
        .map(String::from))
}

/// MLX lists cached models before its configured default. List order does not
/// identify a serving model, so unowned endpoints have no confirmed model ID.
fn mlx_model_id_from_bytes(
    bytes: &[u8],
    configured: Option<&str>,
    resolved: Option<&str>,
) -> IonResult<Option<String>> {
    let body: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| {
        IonError::upstream(
            "The server returned an invalid model list. Check the engine version and try again."
                .into(),
            false,
        )
    })?;
    let Some(configured) = configured.filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    let matches = body
        .get("data")
        .and_then(|data| data.as_array())
        .is_some_and(|models| {
            models
                .iter()
                .filter_map(|model| model.get("id").and_then(|id| id.as_str()))
                .any(|id| id == configured || resolved == Some(id))
        });
    Ok(matches.then(|| configured.to_string()))
}

/// Lifecycle of the server ion manages. The UI calls this on mount to
/// resync, then follows the `server://*` events.
pub async fn get_server_state(state: AppState) -> IonResult<ServerState> {
    Ok(state.server.lock().await.snapshot())
}

/// A start's preparation, which holds `admission` (the path admission lock)
/// and returns it with the resolved launch: an update of the model that was
/// cut off is put right, then the launch is resolved, in a worker the caller
/// waits for until `deadline`. A caller that timed out sees no later change:
/// the worker begins no write at or after the deadline, though it keeps the
/// lock until it returns, so path changes meanwhile report busy.
pub(crate) async fn prepare_start(
    admission: crate::state::PathAdmission,
    root: DataRoot,
    config: ServerConfig,
    want_grammar: bool,
    deadline: std::time::Instant,
) -> IonResult<(crate::state::PathAdmission, Resolved)> {
    let (admission, resolved) = tokio::time::timeout_at(
        deadline.into(),
        tokio::task::spawn_blocking(move || {
            let model = std::path::Path::new(&config.model_path);
            let resolved = crate::commands::models::settle_model_by(&root, model, deadline)
                .and_then(|()| {
                    ActiveEngine::resolve_launch(
                        &config,
                        ResolveOptions {
                            mode: ResolveMode::Start,
                            want_grammar,
                            root,
                            deadline: Some(deadline),
                        },
                    )
                });
            (admission, resolved)
        }),
    )
    .await
    .map_err(|_| crate::engine::launch::prepare_timed_out())?
    .map_err(|e| {
        IonError::internal(format!(
            "Engine preparation stopped: {e}. Restart ion and try again."
        ))
    })?;
    Ok((admission, resolved?))
}

/// Spawn the platform inference server as a managed child process.
/// Stdout and stderr are streamed to the frontend via Tauri events (`server://log`).
/// Lifecycle events all carry the server id: `server://started`,
/// `server://ready` (readiness endpoint answered) and `server://stopping` send
/// the ServerState; `server://exited` (the process ended) sends an ExitEvent.
pub async fn start_server(
    state: AppState,
    sink: Arc<dyn EventSink>,
    mut config: ServerConfig,
    confirmed: Option<bool>,
    preset_id: Option<String>,
) -> IonResult<StartStatus> {
    let preset_id = select_preset(&mut config, preset_id);
    // A first remote-bound request must not stop/replace a running engine,
    // probe a port, create a credential, or change the managed server state.
    // Nor may one that turns on options nobody confirmed (`option_guard`),
    // which can take the engine's --help to tell, hence the longer time.
    let confirmed = confirmed.unwrap_or(false);
    let guard_config = config.clone();
    let guard_state = state.clone();
    let decision = tokio::time::timeout(PREPARE_TIMEOUT, tokio::task::spawn_blocking(move || {
        let root = &guard_state.data_root;
        let kept = option_guard::kept_with(root, guard_config.preset_id.as_deref());
        option_guard::admission(root, &guard_config, confirmed, kept.as_ref(), &guard_state.asked)
    }))
    .await
    .map_err(|_| IonError::upstream("Bind admission timed out while checking configuration or credentials. Check their paths and try again.".into(), true))?
    .map_err(|e| IonError::internal(format!("Bind admission stopped: {e}. Restart ion and try again.")))??;
    let allowed = match decision {
        Admission::Allowed(allowed) => allowed,
        Admission::ConfirmNonloopback => return Ok(StartStatus::ConfirmNonloopback),
        Admission::ConfirmOptions(question) => return Ok(StartStatus::ConfirmOptions(question)),
    };
    let admission = state.admit_paths().await?;
    let blocked = state.server.lock().await.start_blocker();
    let occupied = match blocked {
        Some(reason) => Err(IonError::conflict(reason.into())),
        None => ensure_port_free(&config.host, config.port).await,
    };
    if occupied.is_err() {
        // A switch asks before it stops the running server, which may be the
        // sign-in task's on this port.
        if let Some(question) = extension_question(&state, &config, &allowed).await? {
            return Ok(StartStatus::ConfirmOptions(question));
        }
    }
    occupied?;
    // Before the slot is locked: resolving llama-server and reading its
    // --help (once per binary; with the Recommended flags toggle off, only for
    // a server bound beyond loopback or when launch policy providers need its
    // option grammar) can take seconds, and state reads and stops would wait
    // on the lock.
    let deadline = std::time::Instant::now() + PREPARE_TIMEOUT;
    let (_paths_stable, resolved) = prepare_start(
        admission,
        state.data_root.clone(),
        config.clone(),
        state.extensions.wants_grammar(),
        deadline,
    )
    .await?;
    let resolved = Arc::new(resolved);
    // Also before the lock: providers may take up to PROVIDER_TIMEOUT.
    let request = Request {
        config: config.clone(),
        purpose: Purpose::Start,
        replacing: None,
        confirmed: allowed,
    };
    let (verdict, stage) =
        pipeline::admit_with_stage(&state.extensions, Arc::clone(&resolved), request).await;
    let mut admitted = match verdict {
        Verdict::Admitted(admitted) => admitted,
        Verdict::Refused(decision) => {
            logging::launch_refused(
                Component::Server,
                None,
                "Server launch refused.",
                stage,
                Some(&decision),
            );
            return Ok(StartStatus::Refused { decision });
        }
        Verdict::Failed(e) => {
            logging::event(
                Level::ERROR,
                Component::Server,
                "Server launch could not be prepared.",
                None,
            );
            return Err(e);
        }
        // More than the check above knew of: what an extension adds, or what
        // changed since.
        Verdict::Unconfirmed(needs) => {
            return Ok(StartStatus::ConfirmOptions(
                state.asked.ask(&config, &needs),
            ));
        }
        Verdict::Unreadable(e) => {
            logging::event(
                Level::ERROR,
                Component::Server,
                "Could not check what the server's options turn on.",
                None,
            );
            return Err(e);
        }
        Verdict::PrepareTimedOut => {
            logging::event(
                Level::ERROR,
                Component::Server,
                "Server launch preparation timed out.",
                None,
            );
            return Err(IonError::upstream(PREPARE_TIMED_OUT.into(), true));
        }
    };

    // Held until the handle is in place, so the exit watcher always finds it.
    let mut slot = state.server.lock().await;
    // Another start may have won the slot meanwhile.
    if let Some(reason) = slot.start_blocker() {
        return Err(IonError::conflict(reason.into()));
    }
    // Taken before the notes, which carry it. A start refused from here on
    // leaves the server state as it was.
    let id = slot.allocate_generation();

    for note in resolved
        .notes
        .iter()
        .map(String::as_str)
        .chain(resolved.pages_warning)
    {
        server_log::push(
            &state.log,
            &*sink,
            LogEvent {
                id: None,
                stream: "stdout".into(),
                message: crate::engine::launch::note_line(note),
                seq: 0,
                server_id: id,
            },
        );
    }
    admitted.set_stdio(None, Stdio::piped(), Stdio::piped());
    let launch = admitted.launch();
    logging::launch_arguments(Component::Server, None, &launch.record.args);
    let decision = admitted.decision().clone();
    let needs = admitted.needs().clone();
    // From the final command, so later changes to Settings do not matter.
    // The engine starts in ion's working folder.
    let model_files = crate::commands::models::model_files::launched_files(
        &resolved,
        admitted.args(),
        std::env::current_dir().ok().as_deref(),
    );
    use crate::launch_policy::lifecycle::{self, StartError};
    let mut child = match lifecycle::start(&state.extensions, admitted).await {
        Ok(child) => child,
        Err(StartError::Refused(decision)) => {
            logging::launch_refused(
                Component::Server,
                None,
                "Server launch refused.",
                RefusalStage::Start,
                Some(&decision),
            );
            return Ok(StartStatus::Refused { decision });
        }
        Err(StartError::Process(error)) => {
            logging::event(
                Level::ERROR,
                Component::Server,
                "Server process could not be started.",
                None,
            );
            return Err(engine_start_error(&resolved.program, error));
        }
    };

    // Capture streams for background readers.
    let stdout = child.stdout.take().ok_or_else(|| {
        IonError::internal("Cannot capture engine output. Restart ion and try again.".into())
    })?;
    let stderr = child.stderr.take().ok_or_else(|| {
        IonError::internal("Cannot capture engine error output. Restart ion and try again.".into())
    })?;
    slot.record_start(id);
    let pid = child.id();
    let windows_creation_time = child.windows_creation_time();
    #[cfg(target_os = "linux")]
    let process_pin = pid.and_then(linux_probe::ProcessPin::open).map(Arc::new);
    let process = EngineChild::new(
        child,
        #[cfg(target_os = "linux")]
        process_pin.clone(),
    );
    // Each watch runs from here until the exit watcher signals the end.
    let watches = start_watches(&state.extensions, id, pid, launch.clone(), decision);
    let (kill_tx, kill_rx) = mpsc::unbounded_channel::<StopMode>();
    let (exited_tx, exited) = watch::channel(false);
    spawn_exit_watcher(
        sink.clone(),
        state.clone(),
        id,
        process,
        kill_rx,
        exited_tx,
        watches.as_ref().map(WatchSet::end_signal),
    );

    slot.current = Some(ServerHandle {
        id,
        pid,
        windows_creation_time,
        #[cfg(target_os = "linux")]
        process_pin,
        config: config.clone(),
        launch: Some(Arc::new(launch.record.clone())),
        model_files,
        phase: ServerPhase::Starting,
        stop_error: None,
        kill_tx: Some(kill_tx),
        stop_requested: false,
        stop_reason: None,
        exited,
        readiness: Default::default(),
    });
    sink.emit(IonEvent::ServerStarted(slot.snapshot()));
    logging::event(Level::INFO, Component::Server, "Server started.", Some(id));
    server_log::push(
        &state.log,
        &*sink,
        server_log::ion_event(id, "server process started"),
    );
    if let Some(advanced) = config.advanced.as_deref() {
        if let Ok(fields) = serde_json::to_string(advanced) {
            if fields != "{}" {
                let message = format!("Advanced preset overrides: {fields}");
                server_log::push(&state.log, &*sink, server_log::ion_event(id, &message));
            }
        }
    }
    // Publish lifecycle ownership before output can arrive at the frontend.
    spawn_log_reader(sink.clone(), state.clone(), id, "stdout", stdout);
    spawn_log_reader(sink.clone(), state.clone(), id, "stderr", stderr);
    drop(slot);

    if let Some(watches) = watches {
        spawn_watch_stop(sink.clone(), state.clone(), id, watches);
    }
    spawn_readiness_probe(sink.clone(), state.clone(), id, config.clone(), 1);
    // The server has started, so a record that cannot be written costs only
    // the same question again, or Home's memory of it.
    if let Some(preset) = preset_id.clone().filter(|_| confirmed) {
        let (root, started) = (state.data_root.clone(), config.clone());
        let record = move || {
            crate::commands::presets::record_started_options(&root, &preset, &started, &needs)
        };
        let what = "what you confirmed with this setup";
        if let Some(line) = record_failure(what, LAST_USED_DEADLINE, record).await {
            emit_server_log(&state.log, &*sink, id, "stderr", line);
        }
    }
    let root = state.data_root.clone();
    let record = move || crate::commands::presets::record_last_used(&root, &config, preset_id);
    let what = "the last started configuration";
    if let Some(line) = record_failure(what, LAST_USED_DEADLINE, record).await {
        emit_server_log(&state.log, &*sink, id, "stderr", line);
    }
    Ok(StartStatus::Started { server_id: id })
}

/// What launch policy extensions would add to `config` that is not `allowed`,
/// as a question. `allowed` already covers what it turns on by itself.
async fn extension_question(
    state: &AppState,
    config: &ServerConfig,
    allowed: &BTreeSet<String>,
) -> IonResult<Option<OptionsQuestion>> {
    if state.extensions.advisors.is_empty() {
        return Ok(None);
    }
    let replacing = state.server.lock().await.replaced();
    let checked = check_config_detailed(
        &state.extensions,
        &state.data_root,
        config.clone(),
        Purpose::Check,
        replacing,
    )
    .await?;
    let open = checked.needs.filter(|needs| !needs.covered(allowed));
    Ok(open.map(|needs| state.asked.ask(config, &needs)))
}

/// The config selector is the one preview checked. The older command argument
/// fills it only when absent; resolution and last-used must use the same id.
fn select_preset(config: &mut ServerConfig, legacy: Option<String>) -> Option<String> {
    let selected = config.preset_id.take().or(legacy);
    config.preset_id = selected.clone();
    selected
}

#[cfg(test)]
mod preset_selector_tests {
    use super::*;
    #[test]
    fn restore_and_legacy_calls_record_the_same_selector_they_resolve() {
        for (configured, legacy, expected) in [
            (Some("saved"), None, Some("saved")),
            (None, Some("legacy"), Some("legacy")),
            (Some("checked"), Some("different"), Some("checked")),
            (None, None, None),
        ] {
            let mut config = crate::launch_policy::LaunchView::for_test().config;
            config.preset_id = configured.map(String::from);
            let recorded = select_preset(&mut config, legacy.map(String::from));
            assert_eq!(recorded.as_deref(), expected);
            assert_eq!(config.preset_id, recorded);
        }
    }
}

/// Runs `record` on a blocking thread for at most `limit`, and gives the
/// `[ion]` log line for a record of `what` that failed or did not finish in
/// time. A late record still finishes in the background.
async fn record_failure(
    what: &str,
    limit: Duration,
    record: impl FnOnce() -> IonResult<()> + Send + 'static,
) -> Option<String> {
    let detail = match tokio::time::timeout(limit, tokio::task::spawn_blocking(record)).await {
        Ok(Ok(Ok(()))) => return None,
        Ok(Ok(Err(e))) => e.detail(),
        Ok(Err(e)) => format!("the record stopped: {e}"),
        Err(_) => format!("the presets file did not answer within {limit:?}."),
    };
    let detail = crate::launch_policy::decision::plain_inline(&detail);
    Some(format!("[ion] Could not record {what}: {detail}"))
}

/// Stops server `id` for the first stop its watches ask for, or that ion
/// makes because one of them failed. Waiting holds no lock.
fn spawn_watch_stop(sink: Arc<dyn EventSink>, state: AppState, id: u64, mut watches: WatchSet) {
    tokio::spawn(async move {
        let stop = watches
            .next_stop_with_warnings(|message| {
                emit_server_log(&state.log, &*sink, id, "stderr", message)
            })
            .await;
        let Some(reason) = stop.map(|event| event.reason) else {
            return;
        };
        // A stop that gives up records why in the server state.
        let _ = stop_with(&*sink, &state, StopRequest::Policy { id, reason }).await;
    });
}

/// What starting `config` would decide, without starting anything: the same
/// checks a start runs except ion's key check, with no token built, no slot
/// lock taken and no port probed. This computer's launch policy applies with
/// providers or without, but not to a save: its refusals never block saving,
/// and only a `blocks_save` refusal may stop one. With no advisors and no
/// admission providers it then admits without resolving the launch.
pub(crate) async fn check_config(
    ext: &crate::launch_policy::Extensions,
    root: &DataRoot,
    config: ServerConfig,
    purpose: Purpose,
    replacing: Option<ReplacedServer>,
) -> IonResult<Decision> {
    Ok(check_config_detailed(ext, root, config, purpose, replacing)
        .await?
        .decision)
}

/// Whether an option needs more of this computer than the engine's option
/// list: its devices, its environment or the engine's own files.
fn requires_launch_resolution(config: &ServerConfig, purpose: Purpose) -> bool {
    purpose != Purpose::Save
        && config.advanced.as_deref().is_some_and(|options| {
            options.needs_placement_check()
                || options.model_alias.is_some()
                || options.spec_type.is_some()
                || options.mmproj.is_some()
        })
}

/// `check_config`, also returning what the desktop shows beside the
/// decision: the proposals ion applied and the launch record the
/// admission providers decided on, when the check got that far.
pub(crate) async fn check_config_detailed(
    ext: &crate::launch_policy::Extensions,
    root: &DataRoot,
    config: ServerConfig,
    purpose: Purpose,
    replacing: Option<ReplacedServer>,
) -> IonResult<pipeline::Checked> {
    // Match admission ordering: report a rejected registration before machine
    // policy can misreport that same extension as absent from this build.
    if let Some(problem) = ext.problems.first() {
        return Ok(pipeline::Checked::only(
            crate::launch_policy::decision::registration_problem(problem),
        ));
    }
    if purpose != Purpose::Save {
        if let Some(refusal) = crate::launch_policy::machine_policy::refusal(ext).await {
            return Ok(pipeline::Checked::only(refusal));
        }
    }
    if !ext.wants_grammar() && !requires_launch_resolution(&config, purpose) {
        if config.advanced.is_some() {
            let root = root.clone();
            tokio::task::spawn_blocking(move || {
                crate::engine::advanced::validate_saved(&root, &config)
            })
            .await
            .map_err(|e| {
                IonError::internal(format!(
                    "Option check stopped: {e}. Reopen Options and try again."
                ))
            })??;
        }
        return Ok(pipeline::Checked::only(Decision::admit()));
    }
    let launch_config = config.clone();
    let root = root.clone();
    let resolved = tokio::time::timeout(
        PREPARE_TIMEOUT,
        tokio::task::spawn_blocking(move || {
            ActiveEngine::resolve_launch(
                &launch_config,
                ResolveOptions {
                    mode: ResolveMode::Check,
                    want_grammar: true,
                    root,
                    deadline: None,
                },
            )
        }),
    )
    .await
    .map_err(|_| IonError::upstream(PREPARE_TIMED_OUT.into(), true))?
    .map_err(|e| {
        IonError::internal(format!(
            "Engine preparation stopped: {e}. Restart ion and try again."
        ))
    })?;
    let request = Request {
        config,
        purpose,
        replacing,
        confirmed: Default::default(),
    };
    Ok(pipeline::check_detailed(ext, Arc::new(resolved?), request).await)
}

/// The decision, if it is a refusal that blocks saving; nothing else stops a save.
pub(crate) fn blocking_save_decision(decision: Decision) -> Option<Decision> {
    if decision.outcome == crate::launch_policy::Outcome::Refuse && decision.blocks_save {
        Some(decision)
    } else {
        None
    }
}

/// Validate typed options before saving a preset or auto-start configuration,
/// then ask extensions for refusals that explicitly block saving. Failed policy
/// preparation does not prevent portable saves. Runs `block_on`, so call it
/// only from a blocking thread, never from async code.
pub(crate) fn save_gate(
    handle: &tokio::runtime::Handle,
    ext: &crate::launch_policy::Extensions,
    root: &DataRoot,
    config: &ServerConfig,
) -> IonResult<Option<Decision>> {
    crate::engine::advanced::validate_saved(root, config)?;
    if !ext.wants_grammar() {
        return Ok(None);
    }
    match handle.block_on(check_config(ext, root, config.clone(), Purpose::Save, None)) {
        Ok(decision) => Ok(blocking_save_decision(decision)),
        Err(_) => {
            // A preparation error can contain paths or credentials. Keep the
            // diagnostic fixed; a failed check is never a refusal to save.
            logging::event(
                Level::WARN,
                Component::Server,
                "Could not check launch policy while saving.",
                None,
            );
            Ok(None)
        }
    }
}

/// A launch check as the desktop shows it: the decision, flattened so that
/// a client reading only the decision keeps working, then what ion applied.
#[derive(Debug, Serialize)]
pub struct LaunchCheck {
    #[serde(flatten)]
    pub decision: Decision,
    /// The advisors' proposals ion applied, in launch order; ion fills
    /// this list, not a provider.
    pub(crate) applied: Vec<pipeline::ShownProposal>,
    /// The launch the admission providers decided on, secrets redacted;
    /// absent when no provider checks launches or the check ended earlier.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub launch: Option<crate::launch_policy::LaunchRecord>,
    /// What a start would ask about first; absent when it would not ask
    /// about options. A check asks nothing itself, so a start still does.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub question: Option<OptionsQuestion>,
    /// Whether the question asked last about this launch held all of
    /// `question`, so that a confirmed start asks nothing more. A switch
    /// reads it before it stops the running server.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub question_answered: bool,
    /// What `question` is about: the grants the setup has no answer for.
    #[serde(skip)]
    pub(crate) open: BTreeSet<String>,
}

impl From<pipeline::Checked> for LaunchCheck {
    fn from(checked: pipeline::Checked) -> Self {
        LaunchCheck {
            decision: checked.decision,
            applied: checked.applied,
            launch: checked.record,
            question: None,
            question_answered: false,
            open: BTreeSet::new(),
        }
    }
}

/// The server a switch replaces: ion's own slot server first, then the
/// sign-in task's engine ion recognises.
pub(crate) fn replacement(
    own: Option<ReplacedServer>,
    signed_in: Option<&sign_in::SignInEngine>,
) -> Option<ReplacedServer> {
    own.or_else(|| signed_in.map(sign_in::SignInEngine::replaced))
}

/// `check_launch` on `slot`'s server: ion's setup checks first, whose
/// refusal ends the check before any provider is asked. With
/// `replacing_current` set, the running server counts as the one the launch
/// replaces, which is what a restart would decide: ion's own server, or,
/// with an empty slot, the sign-in task's server when ion recognises it,
/// whose address the setup checks then skip. A sign-in server ion cannot
/// read is no switch target. It only reads; nothing starts or stops.
pub(crate) async fn check_launch_in(
    ext: &crate::launch_policy::Extensions,
    root: &DataRoot,
    slot: &Mutex<ServerSlot>,
    setup: &setup::Setup,
    sign_in: &sign_in::SignIn,
    config: ServerConfig,
    replacing_current: bool,
) -> IonResult<LaunchCheck> {
    let own = if replacing_current {
        slot.lock().await.replaced()
    } else {
        None
    };
    let signed_in = if replacing_current && own.is_none() {
        sign_in.current().await.unwrap_or(None)
    } else {
        None
    };
    if let Some(refusal) = setup
        .refusal(root, &config, slot, signed_in.as_ref())
        .await?
    {
        return Ok(pipeline::Checked::only(refusal).into());
    }
    let replacing = replacement(own, signed_in.as_ref());
    let mut checked =
        check_config_detailed(ext, root, config.clone(), Purpose::Check, replacing).await?;
    if checked.decision.is_refusal() {
        return Ok(checked.into());
    }
    let (root, needs) = (root.clone(), checked.needs.take());
    let asks = tokio::task::spawn_blocking(move || {
        let needs =
            needs.unwrap_or_else(|| option_guard::needs_of(&root, &config).unwrap_or_default());
        if let Some(why) = needs.unreadable {
            return Err(why);
        }
        let kept = option_guard::kept_with(&root, config.preset_id.as_deref());
        let open = needs.open(&option_guard::confirmed_on(kept.as_ref(), &config.host));
        let question = (!open.is_empty()).then(|| option_guard::question(&config, &needs));
        Ok((question, open))
    });
    match tokio::time::timeout(PREPARE_TIMEOUT, asks).await {
        Ok(Ok(Ok((question, open)))) => Ok(LaunchCheck {
            question,
            open,
            ..checked.into()
        }),
        Ok(Ok(Err(why))) => Ok(pipeline::Checked::only(Decision::refuse(why)).into()),
        // The start asks, or fails with the reason.
        Ok(Err(_)) | Err(_) => Ok(checked.into()),
    }
}

/// What starting `config` would decide, for the UI to show while the user
/// edits it. With `replacing_current` set, the running server counts as the
/// one the launch replaces: a preview of what a restart or a switch would
/// choose. Changes nothing.
pub async fn check_launch(
    state: AppState,
    config: ServerConfig,
    replacing_current: Option<bool>,
) -> IonResult<LaunchCheck> {
    let mut check = check_launch_in(
        &state.extensions,
        &state.data_root,
        &state.server,
        &state.setup,
        &state.sign_in,
        config.clone(),
        replacing_current == Some(true),
    )
    .await?;
    check.question_answered = check.question.is_some() && state.asked.answers(&config, &check.open);
    Ok(check)
}

/// The sign-in task's server as Home shows it. `since` is the engine's
/// creation time in decimal FILETIME ticks, an opaque generation that tells
/// a restarted sign-in server on the same endpoint apart; no process id
/// crosses IPC.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct SignInServer {
    pub endpoint: String,
    pub preset_id: String,
    pub since: String,
}

/// The sign-in task's server ion recognises, or null: always null while
/// ion's own server is in its slot, and on Linux and macOS.
pub async fn sign_in_server(state: AppState) -> IonResult<Option<SignInServer>> {
    sign_in_server_in(&state.server, &state.sign_in).await
}

/// `sign_in_server` for `slot` and `sign_in`.
pub(crate) async fn sign_in_server_in(
    slot: &Mutex<ServerSlot>,
    sign_in: &sign_in::SignIn,
) -> IonResult<Option<SignInServer>> {
    if slot.lock().await.current.is_some() {
        return Ok(None);
    }
    Ok(sign_in.current().await?.map(|engine| SignInServer {
        endpoint: host_port(&engine.host, engine.port),
        preset_id: engine.preset_id,
        since: engine
            .windows_creation_time
            .map(|ticks| ticks.to_string())
            .unwrap_or_default(),
    }))
}

/// Stops the sign-in task's server: ends the task by the existing Stop task
/// path, then waits up to 10 s for its engine to exit and its port to be
/// free. Refused while ion's own server is in its slot.
pub async fn stop_sign_in_server(state: AppState) -> IonResult<()> {
    stop_sign_in_server_in(&state.server, &state.sign_in, |sign_in| {
        sign_in::stop(&state.data_root, sign_in)
    })
    .await
}

/// `stop_sign_in_server` for `slot` and `sign_in`, ending the task with
/// `stop` (`sign_in::stop` in the command), so a test never reaches Task
/// Scheduler.
pub(crate) async fn stop_sign_in_server_in<'a, Stop, Stopped>(
    slot: &Mutex<ServerSlot>,
    sign_in: &'a sign_in::SignIn,
    stop: Stop,
) -> IonResult<()>
where
    Stop: FnOnce(&'a sign_in::SignIn) -> Stopped,
    Stopped: std::future::Future<Output = IonResult<()>>,
{
    if slot.lock().await.current.is_some() {
        return Err(IonError::conflict(
            "ion's own server is running. Stop it with Stop instead.".into(),
        ));
    }
    stop(sign_in).await
}

/// What tells the desktop to check an unchanged launch again: a key that
/// changes when the engine program or a provider's recheck token does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LaunchRecheck {
    /// Opaque; compare it only for equality.
    pub key: String,
    /// Whether asking again can change the key. False with no launch policy
    /// providers, and once every admission provider answers no token.
    pub poll: bool,
}

/// The key `launch_recheck` returns for `engine`, the engine program's last
/// read revision, and the providers' `tokens`.
fn recheck_key(engine: &Option<Option<String>>, tokens: &pipeline::Recheck) -> LaunchRecheck {
    let engine = match engine {
        None => "?".to_string(),
        Some(None) => "-".to_string(),
        Some(Some(revision)) => format!("={revision}"),
    };
    LaunchRecheck {
        key: crate::launch_policy::fingerprint(&(engine, &tokens.key)),
        poll: tokens.poll,
    }
}

/// `launch_recheck`'s reads of the engine revision, one at a time. A read
/// that outlives its deadline keeps running on its blocking thread and
/// records its answer when it returns; until then later asks start no other
/// read and use the last answer, so slow storage neither piles up threads
/// nor moves the key back and forth.
#[derive(Default)]
pub(crate) struct EngineReads {
    /// The done flag of the latest read.
    running: std::sync::Mutex<Option<Arc<std::sync::atomic::AtomicBool>>>,
    /// The last answer: None before the first; `Some(None)` when the engine
    /// could not be found or read.
    last: std::sync::Mutex<Option<Option<String>>>,
}

impl EngineReads {
    /// Reads the revision with `engine`, waiting until `deadline` at most,
    /// unless an earlier read is still running.
    async fn read(
        self: &Arc<Self>,
        engine: impl FnOnce() -> Option<String> + Send + 'static,
        deadline: tokio::time::Instant,
    ) {
        use std::sync::atomic::{AtomicBool, Ordering};
        let done = {
            let mut running = self.running.lock().unwrap_or_else(|e| e.into_inner());
            if running
                .as_ref()
                .is_some_and(|done| !done.load(Ordering::Acquire))
            {
                return;
            }
            let done = Arc::new(AtomicBool::new(false));
            *running = Some(Arc::clone(&done));
            done
        };
        struct Finished(Arc<AtomicBool>);
        impl Drop for Finished {
            fn drop(&mut self) {
                self.0.store(true, Ordering::Release);
            }
        }
        let reads = Arc::clone(self);
        let task = tokio::task::spawn_blocking(move || {
            // Dropped last: the answer is recorded before the read counts as done.
            let _finished = Finished(done);
            let revision = engine();
            *reads.last.lock().unwrap_or_else(|e| e.into_inner()) = Some(revision);
        });
        let _ = tokio::time::timeout_at(deadline, task).await;
    }

    fn last(&self) -> Option<Option<String>> {
        self.last.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

/// The engine program a launch would run now, as its path, size and
/// modification time, so that a new build in its place checks launches
/// again; None when it cannot be found or read.
fn engine_revision(root: &DataRoot) -> Option<String> {
    #[cfg(not(target_os = "macos"))]
    {
        let settings = crate::commands::settings::get_settings_sync(root).ok()?;
        let path = crate::engine::llamacpp::find_llama_server(
            root,
            settings.llama_server_path.as_deref(),
        )?;
        let metadata = std::fs::metadata(&path).ok()?;
        let modified = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |since| since.as_nanos());
        Some(format!("{}|{}|{modified}", path.display(), metadata.len()))
    }
    #[cfg(target_os = "macos")]
    {
        let _ = root;
        None
    }
}

/// `launch_recheck` for `ext`, with `engine` reading the engine revision
/// through `reads`, each answer waited for until `deadline`. With no
/// provider that checks launches, nothing is read and nothing changes, so
/// the desktop asks once and stops.
pub(crate) async fn launch_recheck_by(
    ext: &crate::launch_policy::Extensions,
    reads: &Arc<EngineReads>,
    engine: impl FnOnce() -> Option<String> + Send + 'static,
    deadline: tokio::time::Instant,
) -> LaunchRecheck {
    if !ext.wants_grammar() {
        return LaunchRecheck {
            key: String::new(),
            poll: false,
        };
    }
    let ((), tokens) = tokio::join!(
        reads.read(engine, deadline),
        pipeline::recheck(ext, deadline)
    );
    recheck_key(&reads.last(), &tokens)
}

/// Whether the desktop should check an unchanged launch again: ask this
/// while a launch form is open, every few seconds while `poll` is true and
/// once more when the ion window regains focus, and check again when `key`
/// changes. Changes nothing; a slow provider answer never makes that
/// provider busy for launches.
pub async fn launch_recheck(state: AppState) -> IonResult<LaunchRecheck> {
    let deadline = tokio::time::Instant::now() + pipeline::TOKEN_TIMEOUT;
    let root = state.data_root.clone();
    Ok(launch_recheck_by(
        &state.extensions,
        &state.engine_reads,
        move || engine_revision(&root),
        deadline,
    )
    .await)
}

/// Stop the managed server: SIGTERM, wait, then force-kill. No-op if nothing
/// is running under our control. `server://exited` is emitted by the watcher.
pub async fn stop_server(
    state: AppState,
    sink: Arc<dyn EventSink>,
    server_id: Option<u64>,
) -> IonResult<()> {
    stop_with(&*sink, &state, StopRequest::User { server_id }).await
}

/// Check again whether server `server_id` is ready, after its readiness
/// checks ended without an answer. The same process is checked: nothing is
/// started, and the port, the launch and the generation stay as they are.
/// Refused with `conflict` unless that server is current, Starting and its
/// last checks ended without an answer, so two Retries run one check.
pub async fn recheck_server_readiness(
    state: AppState,
    sink: Arc<dyn EventSink>,
    server_id: u64,
) -> IonResult<()> {
    recheck_with(state, sink, server_id, ProbePlan::production)
        .await
        .map(drop)
}

/// `recheck_server_readiness` with the checks `plan` gives, built once the
/// Retry is admitted; the handle ends with those checks.
async fn recheck_with(
    state: AppState,
    sink: Arc<dyn EventSink>,
    server_id: u64,
    plan: impl FnOnce() -> ProbePlan,
) -> IonResult<tokio::task::JoinHandle<()>> {
    let mut slot = state.server.lock().await;
    let Some(attempt) = slot.begin_readiness_retry(server_id) else {
        return Err(IonError::conflict(
            "This server's readiness is not waiting for a Retry: it is being checked, it is no longer starting, or another server runs."
                .into(),
        ));
    };
    let Some(config) = slot.current.as_ref().map(|h| h.config.clone()) else {
        return Err(IonError::internal("The server slot is empty.".into()));
    };
    emit_readiness(&*sink, &slot);
    logging::event(
        Level::INFO,
        Component::Server,
        "Server readiness checked again.",
        Some(server_id),
    );
    server_log::push(
        &state.log,
        &*sink,
        server_log::ion_event(server_id, "checking readiness again"),
    );
    drop(slot);
    let plan = plan();
    Ok(tokio::spawn(run_readiness_probe(
        sink, state, server_id, config, attempt, plan,
    )))
}

/// Which server a stop is for, and why.
pub(crate) enum StopRequest {
    /// Preset replacement pins the generation it checked. Ordinary Stop and exit target the current server.
    User { server_id: Option<u64> },
    /// A launch policy's stop of server `id`, for `reason`.
    Policy { id: u64, reason: StopReason },
}

/// SIGTERM, wait, then force-kill and wait again; an immediate policy stop
/// force-kills at once. A policy stop applies only while its server is
/// current and not already stopping, and records its reason. The slot stays
/// Stopping until the watcher has seen the child end; if even the force-kill
/// does not end it in time, the error is recorded in the slot and returned,
/// and another stop sends another kill.
///
/// Locks: `stop_lock`, then the slot. The slot lock is never held while
/// this waits for the child, so the exit watcher can always take it to reap.
async fn stop_with(sink: &dyn EventSink, state: &AppState, request: StopRequest) -> IonResult<()> {
    let _one_stop = state.stop_lock.lock().await;
    let ticket = {
        let mut slot = state.server.lock().await;
        let ticket = match request {
            StopRequest::User { server_id } => {
                if server_id.is_some_and(|id| slot.current.as_ref().map(|h| h.id) != Some(id)) {
                    return Err(IonError::not_found("The server changed during the replacement check. Review the current server and try again.".into()));
                }
                slot.begin_stop()
            }
            StopRequest::Policy { id, reason } => slot.begin_policy_stop(id, reason),
        };
        let Some(ticket) = ticket else {
            return Ok(());
        };
        emit_stopping(sink, &state.log, &slot);
        if let Some(tx) = &ticket.kill_tx {
            let _ = tx.send(ticket.mode);
        }
        ticket
    };
    let mut exited = ticket.exited;

    // The watcher owns the actual child. It performs Unix graceful shutdown
    // before escalation, rather than sending a signal using a cached slot PID.
    let stop_budget = if cfg!(unix) && ticket.mode == StopMode::Graceful {
        STOP_GRACE * 2
    } else {
        STOP_GRACE
    };
    if wait_exited(&mut exited, stop_budget).await {
        return Ok(());
    }

    let message = format!(
        "the server process{} did not exit within {} s of being force-killed. It may be \
         stuck in the GPU driver; ion keeps it marked as stopping and will not start \
         another server until it exits.",
        ticket
            .pid
            .map(|p| format!(" (pid {p})"))
            .unwrap_or_default(),
        STOP_GRACE.as_secs()
    );
    let mut slot = state.server.lock().await;
    // The watcher knows better why this stop failed, and has shown it.
    if let Some(reported) = slot
        .current
        .as_ref()
        .filter(|h| h.id == ticket.id)
        .and_then(|h| h.stop_error.clone())
    {
        return Err(IonError::conflict(reported));
    }
    // The watcher can reap the child between the wait giving up and this
    // lock; then the slot no longer holds it and the stop succeeded.
    if !slot.fail_stop(ticket.id, message.clone()) {
        return Ok(());
    }
    emit_stopping(sink, &state.log, &slot);
    logging::event(
        Level::ERROR,
        Component::Server,
        "Server stop could not be confirmed.",
        Some(ticket.id),
    );
    Err(IonError::conflict(message))
}

/// Sends `server://stopping` with the slot's state, then ion's log line: the
/// stop's error once it has given up, else "stopping server".
fn emit_stopping(sink: &dyn EventSink, log: &LogBuffer, slot: &ServerSlot) {
    let state = slot.snapshot();
    sink.emit(IonEvent::ServerStopping(state.clone()));
    let message = state.stop_error.as_deref().unwrap_or("stopping server");
    server_log::push(log, sink, server_log::ion_event(state.id, message));
}

async fn wait_exited(exited: &mut watch::Receiver<bool>, limit: Duration) -> bool {
    matches!(
        tokio::time::timeout(limit, exited.wait_for(|done| *done)).await,
        Ok(Ok(_))
    )
}

/// Exit watcher: owns the child until it has seen it end, whether it dies on
/// its own or is stopped, then empties the slot, signals `end` to the server's
/// watches and reports how it ended. The slot lock is never held while it
/// waits.
fn spawn_exit_watcher<P: OwnedProcess>(
    sink: Arc<dyn EventSink>,
    state: AppState,
    id: u64,
    mut process: P,
    mut stops: mpsc::UnboundedReceiver<StopMode>,
    exited_tx: watch::Sender<bool>,
    end: Option<Arc<EndSignal>>,
) {
    tokio::spawn(async move {
        let report = Unconfirmed {
            sink: &*sink,
            state: &state,
            id,
        };
        let (status, force_killed) = exit_watch::watch(&mut process, &mut stops, &report).await;
        let code = status.and_then(|s| s.code());
        let signal = status.and_then(|s| exit_signal(&s));
        process.release(status.is_some()).await;

        // Empty the slot before announcing the exit, so a stop that sees it
        // can start the next server at once. The lock also keeps a new
        // server's `started` from overtaking this `exited`.
        let mut slot = state.server.lock().await;
        let stop_requested = slot
            .current
            .as_ref()
            .is_some_and(|h| h.id == id && h.stop_requested);
        slot.finish(id);
        record_server_exit(id, status, code, signal, stop_requested, || {
            if let Some(end) = &end {
                end.signal();
            }
            let _ = exited_tx.send(true);
        });
        let exit = ExitEvent {
            id,
            code,
            signal,
            message: describe_exit(code, signal, stop_requested, force_killed),
            stop_reason: slot.last_stop_reason(id),
        };
        sink.emit(IonEvent::ServerExited(exit.clone()));
        for line in exit_lines(&exit) {
            server_log::push(&state.log, &*sink, server_log::ion_event(id, &line));
        }
    });
}

/// Records how a server ended, then runs `announce`, which ends its watches
/// and releases `stop_with`. The records must come first: on quit,
/// `stop_on_exit` returns once `exited` flips and ion then drops its log
/// guard, which discards any record written after that.
fn record_server_exit(
    id: u64,
    status: Option<std::process::ExitStatus>,
    code: Option<i32>,
    signal: Option<i32>,
    stop_requested: bool,
    announce: impl FnOnce(),
) {
    if status.is_some() {
        logging::engine_exit(Component::Server, Some(id), code, signal);
    } else {
        logging::event(
            Level::WARN,
            Component::Server,
            "Server exit status was unavailable.",
            Some(id),
        );
    }
    if stop_requested {
        logging::event(Level::INFO, Component::Server, "Server stopped.", Some(id));
    } else if status.is_some_and(|status| !status.success()) {
        logging::event(
            Level::WARN,
            Component::Server,
            "Server exited unsuccessfully.",
            Some(id),
        );
    }
    announce();
}

/// ion's log lines for an exit: how it ended, then who stopped it when a stop reason is recorded.
fn exit_lines(exit: &ExitEvent) -> Vec<String> {
    let mut lines = vec![format!("server process {}", exit.message)];
    if let Some(reason) = &exit.stop_reason {
        lines.push(if reason.source.as_deref() == Some("ion") {
            format!("stopped by ion: {}", reason.headline)
        } else {
            format!("stopped by a launch policy extension: {}", reason.headline)
        });
    }
    lines
}

/// How a readiness wait ended.
pub(crate) enum ReadyEnd {
    Ready,
    /// The engine's `/health` answered 503.
    Failed,
    /// The server is no longer the one starting.
    Superseded,
    /// The deadline passed.
    GaveUp,
    /// No HTTP client could be built, so no probe was sent.
    ClientUnavailable,
}

/// Why checks that ended this way leave readiness unknown; None for an end
/// that settles it (ready, failed) or that no longer concerns the server.
fn readiness_gap(end: &ReadyEnd) -> Option<ReadinessGap> {
    match end {
        ReadyEnd::GaveUp => Some(ReadinessGap::Deadline),
        ReadyEnd::ClientUnavailable => Some(ReadinessGap::ClientUnavailable),
        ReadyEnd::Ready | ReadyEnd::Failed | ReadyEnd::Superseded => None,
    }
}

/// ion's log line for readiness left unknown by `gap`. Display text only.
fn readiness_unknown_line(id: u64, gap: ReadinessGap) -> LogEvent {
    let message = match gap {
        ReadinessGap::Deadline => format!(
            "Readiness checks stopped after {} minutes before the server answered. The engine is still running. Check the server log and Doctor for engine or model errors, then choose Retry to check again, or Stop.",
            READY_TIMEOUT.as_secs() / 60
        ),
        ReadinessGap::ClientUnavailable => "Readiness checks could not initialize the HTTP client, so no check was sent. The engine is still running. Choose Retry to check again, or Stop and restart ion if this repeats.".into(),
        ReadinessGap::NotConfirmed => "A server answered on this port, but ion could not confirm that the answer came from the engine process it started, so the server is not marked ready. The check may have failed or timed out, the server's address may not be one ion can check, or another process may hold the port. Choose Retry or Stop.".into(),
    };
    server_log::ion_event(id, &message)
}

/// `server://readiness` with the slot's current state: readiness checks
/// that ended without an answer, or a Retry that began them again.
fn emit_readiness(sink: &dyn EventSink, slot: &ServerSlot) {
    sink.emit(IonEvent::ServerReadiness(slot.snapshot()));
}

/// Checks `attempt` of server `id` ended without an answer, for `gap`: the
/// server stays Starting with its process, its state says so, and the log
/// says what to do. Nothing happens when those checks no longer count.
async fn readiness_unknown(
    sink: &dyn EventSink,
    state: &AppState,
    id: u64,
    attempt: u32,
    gap: ReadinessGap,
) {
    let mut slot = state.server.lock().await;
    if !slot.mark_readiness_unknown(id, attempt, gap) {
        return;
    }
    logging::event(
        Level::WARN,
        Component::Server,
        "Server readiness could not be confirmed.",
        Some(id),
    );
    // Under the slot lock, as the ready branch emits, so events follow the
    // order of the state they carry.
    emit_readiness(sink, &slot);
    server_log::push(&state.log, sink, readiness_unknown_line(id, gap));
}

/// The one-token request that proves a model serves.
fn completion_body(model: &str) -> serde_json::Value {
    serde_json::json!({"model": model, "messages": [{"role": "user", "content": "."}], "max_tokens": 1, "stream": false})
}

/// Probe `base` one request at a time until the engine is ready, a MLX-style
/// `/health` answers 503, `still_starting` turns false, or `deadline` passes.
/// The probe itself runs `wait_until_ready_with_client` with its plan's client.
#[cfg(test)]
async fn wait_until_ready<S, F>(
    readiness: Readiness,
    base: &str,
    model: &str,
    backoff: &[Duration],
    deadline: tokio::time::Instant,
    still_starting: S,
) -> ReadyEnd
where
    S: FnMut() -> F,
    F: std::future::Future<Output = bool>,
{
    wait_until_ready_with_client(
        readiness_client(),
        readiness,
        base,
        model,
        backoff,
        deadline,
        still_starting,
    )
    .await
}

async fn wait_until_ready_with_client<S, F>(
    client: Result<reqwest::Client, reqwest::Error>,
    readiness: Readiness,
    base: &str,
    model: &str,
    backoff: &[Duration],
    deadline: tokio::time::Instant,
    mut still_starting: S,
) -> ReadyEnd
where
    S: FnMut() -> F,
    F: std::future::Future<Output = bool>,
{
    let client = match client {
        Ok(c) => c,
        Err(_) => return ReadyEnd::ClientUnavailable,
    };
    let probing = async {
        let mut round = 0usize;
        loop {
            if !still_starting().await {
                return ReadyEnd::Superseded;
            }
            if tokio::time::Instant::now() >= deadline {
                return ReadyEnd::GaveUp;
            }
            let pause = match readiness {
                Readiness::Get(path) => {
                    let answered = matches!(
                        client.get(format!("{base}{path}")).timeout(HEALTH_TIMEOUT).send().await,
                        Ok(r) if r.status().is_success()
                    );
                    if answered {
                        return ReadyEnd::Ready;
                    }
                    Duration::from_millis(500)
                }
                Readiness::Completion => {
                    let health = client
                        .get(format!("{base}/health"))
                        .timeout(HEALTH_TIMEOUT)
                        .send()
                        .await;
                    if matches!(health, Ok(r) if r.status().as_u16() == 503) {
                        return ReadyEnd::Failed;
                    }
                    let completed = matches!(
                        client
                            .post(format!("{base}/v1/chat/completions"))
                            .timeout(COMPLETION_TIMEOUT)
                            .json(&completion_body(model))
                            .send()
                            .await,
                        Ok(r) if r.status().is_success()
                    );
                    if completed {
                        return ReadyEnd::Ready;
                    }
                    backoff
                        .get(round.min(backoff.len().saturating_sub(1)))
                        .copied()
                        .unwrap_or(Duration::from_millis(500))
                }
            };
            round += 1;
            tokio::time::sleep(pause).await;
        }
    };
    // Bound the whole round, including slot checks, HTTP requests and backoff.
    // A per-request timeout alone can finish after the readiness deadline.
    match tokio::time::timeout_at(deadline, probing).await {
        Ok(end) if tokio::time::Instant::now() < deadline => end,
        Ok(_) | Err(_) => ReadyEnd::GaveUp,
    }
}

/// The HTTP client readiness checks use: no proxy, no redirects.
fn readiness_client() -> Result<reqwest::Client, reqwest::Error> {
    reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
}

/// How one round of readiness checks runs: what proves readiness, until
/// when, the pauses between completion rounds, and the HTTP client.
pub(crate) struct ProbePlan {
    readiness: Readiness,
    deadline: tokio::time::Instant,
    backoff: Vec<Duration>,
    client: Result<reqwest::Client, reqwest::Error>,
}

impl ProbePlan {
    /// The active engine's checks, for `READY_TIMEOUT` from now.
    fn production() -> Self {
        Self {
            readiness: ActiveEngine::readiness(),
            deadline: tokio::time::Instant::now() + READY_TIMEOUT,
            backoff: COMPLETION_BACKOFF.to_vec(),
            client: readiness_client(),
        }
    }
}

/// Readiness probe for checks `attempt` of server `id`: 1 at its start, then
/// one more for each Retry.
fn spawn_readiness_probe(
    sink: Arc<dyn EventSink>,
    state: AppState,
    id: u64,
    config: ServerConfig,
    attempt: u32,
) {
    tokio::spawn(run_readiness_probe(
        sink,
        state,
        id,
        config,
        attempt,
        ProbePlan::production(),
    ));
}

/// Wait until the engine is ready, the checks no longer count (the server
/// stopped, was replaced, or a later Retry began), the engine's `/health`
/// answers 503, or the checks end without an answer. An engine that answers
/// 503 is stopped with an ion reason. Checks that end without an answer leave
/// the server Starting, with its process, and its readiness unknown.
async fn run_readiness_probe(
    sink: Arc<dyn EventSink>,
    state: AppState,
    id: u64,
    config: ServerConfig,
    attempt: u32,
    plan: ProbePlan,
) {
    let slot = state.server.clone();
    let end = wait_until_ready_with_client(
        plan.client,
        plan.readiness,
        &server_url(&config.host, config.port),
        &config.model_path,
        &plan.backoff,
        plan.deadline,
        || {
            let slot = slot.clone();
            async move { slot.lock().await.is_probing(id, attempt) }
        },
    )
    .await;
    match end {
        ReadyEnd::Ready => {
            // At the start the port was free at spawn, so this is our child's
            // answer, provided the watcher has not reaped it in the meantime.
            // A Retry comes after the start's checks ended, when another
            // process may have taken the port.
            if attempt > 1 && !answered_by_own_process(&state, id, attempt, &config).await {
                readiness_unknown(&*sink, &state, id, attempt, ReadinessGap::NotConfirmed).await;
                return;
            }
            let mut slot = slot.lock().await;
            if slot.is_probing(id, attempt) && slot.mark_ready(id) {
                sink.emit(IonEvent::ServerReady(slot.snapshot()));
                logging::event(Level::INFO, Component::Server, "Server ready.", Some(id));
                server_log::push(
                    &state.log,
                    &*sink,
                    server_log::ion_event(id, "server ready"),
                );
            }
        }
        ReadyEnd::Failed => {
            logging::event(
                Level::WARN,
                Component::Server,
                "Server readiness failed.",
                Some(id),
            );
            let reason = crate::launch_policy::decision::engine_cannot_serve();
            let _ = stop_with(&*sink, &state, StopRequest::Policy { id, reason }).await;
        }
        ReadyEnd::GaveUp | ReadyEnd::ClientUnavailable => {
            if let Some(gap) = readiness_gap(&end) {
                readiness_unknown(&*sink, &state, id, attempt, gap).await;
            }
        }
        ReadyEnd::Superseded => {}
    }
}

/// Whether the server that answered checks `attempt` of server `id` is the
/// process ion started. On Windows the process must be the same live process
/// (its id and creation time) and the server side of a loopback connection to
/// the port, and must answer `/health` there. Other platforms have no such
/// check here and trust the answer, as a start's checks do.
#[cfg(windows)]
async fn answered_by_own_process(
    state: &AppState,
    id: u64,
    attempt: u32,
    config: &ServerConfig,
) -> bool {
    let child = {
        let slot = state.server.lock().await;
        match slot.current.as_ref() {
            Some(h) if slot.is_probing(id, attempt) => match h.pid {
                Some(pid) => crate::launch_policy::EngineProcess {
                    pid,
                    windows_creation_time: h.windows_creation_time,
                },
                None => return false,
            },
            _ => return false,
        }
    };
    // The slot lock is not held across the check, so Stop is never held up.
    owned_windows_health(&config.host, config.port, child).await == Some(true)
}

#[cfg(not(windows))]
async fn answered_by_own_process(
    _state: &AppState,
    _id: u64,
    _attempt: u32,
    _config: &ServerConfig,
) -> bool {
    true
}

fn emit_server_log(log: &LogBuffer, sink: &dyn EventSink, id: u64, stream: &str, message: String) {
    server_log::push(
        log,
        sink,
        LogEvent {
            id: Some(id),
            stream: stream.to_owned(),
            message,
            seq: 0,
            server_id: id,
        },
    );
}

fn spawn_log_reader<R>(
    sink: Arc<dyn EventSink>,
    state: AppState,
    id: u64,
    stream: &'static str,
    reader: R,
) where
    R: AsyncRead + Unpin + Send + 'static,
{
    tokio::spawn(async move {
        read_lines(reader, |message| {
            emit_server_log(&state.log, &*sink, id, stream, message)
        })
        .await;
    });
}

/// The most raw bytes of one engine output line ion keeps, not counting its
/// LF or CRLF. 8 KiB is far above typical engine lines (100 to 200 bytes) and
/// is one fill of the reader's buffer. Longer output, such as verbose request
/// dumps, a chat template printed on one line or progress written with `\r`
/// only, is shown cut.
pub(crate) const LOG_LINE_MAX_BYTES: usize = 8 * 1024;
/// What ion puts after the kept head of a cut line. Display text only: it
/// starts with no space and holds no word the log classes look for, so a cut
/// line keeps the class of its head.
pub(crate) const LOG_LINE_CUT_MARKER: &str = "\u{2026} [cut by ion]";

/// Feed each line of `reader` to `on_line` until EOF or a read error.
///
/// A line longer than `LOG_LINE_MAX_BYTES` goes out as soon as it passes the
/// cap: its head, cut at a character boundary, then `LOG_LINE_CUT_MARKER`.
/// The rest of it is read and dropped up to its newline, so the engine never
/// blocks on a full pipe and ion holds at most one capped line per stream.
async fn read_lines<R: AsyncRead + Unpin>(reader: R, mut on_line: impl FnMut(String)) {
    let mut reader = BufReader::new(reader);
    // The line so far: at most the cap and a CRLF.
    let mut raw = Vec::with_capacity(LOG_LINE_MAX_BYTES + 2);
    // The line went out cut; its rest is dropped up to the newline.
    let mut dropping = false;
    loop {
        let buf = match reader.fill_buf().await {
            Ok([]) => break,
            Ok(buf) => buf,
            Err(_) => return,
        };
        let newline = buf.iter().position(|&b| b == b'\n');
        let taken = newline.map_or(buf.len(), |at| at + 1);
        if !dropping {
            let room = LOG_LINE_MAX_BYTES + 2 - raw.len();
            raw.extend_from_slice(&buf[..taken.min(room)]);
            let ended = newline.is_some() && taken <= room;
            if over_cap(&raw, ended) {
                let end = cut_point(&raw, LOG_LINE_MAX_BYTES);
                on_line(String::from_utf8_lossy(&raw[..end]).into_owned() + LOG_LINE_CUT_MARKER);
                raw.clear();
                dropping = newline.is_none();
            } else if ended {
                on_line(decode_line(&raw));
                raw.clear();
            }
        } else if newline.is_some() {
            dropping = false;
        }
        reader.consume(taken);
    }
    if !raw.is_empty() {
        on_line(decode_line(&raw));
    }
}

/// Whether the line in `raw` is longer than the cap. While the line goes
/// on, a last CR may still turn out to start its CRLF.
fn over_cap(raw: &[u8], ended: bool) -> bool {
    let content = if ended {
        let line = raw.strip_suffix(b"\n").unwrap_or(raw);
        line.strip_suffix(b"\r").unwrap_or(line).len()
    } else if raw.ends_with(b"\r") {
        raw.len() - 1
    } else {
        raw.len()
    };
    content > LOG_LINE_MAX_BYTES
}

/// Where to cut `raw` to keep at most `max` bytes without splitting a
/// character: before the start of a character that would cross `max`. Bytes
/// that are no valid character are cut at `max` and decoded lossily.
pub(crate) fn cut_point(raw: &[u8], max: usize) -> usize {
    if raw.len() <= max {
        return raw.len();
    }
    let continues = |b: u8| b & 0xC0 == 0x80;
    let mut start = max;
    while start > 0 && max - start < 3 && continues(raw[start]) {
        start -= 1;
    }
    let width = match raw[start] {
        0xF0..=0xFF => 4,
        0xE0..=0xEF => 3,
        0xC0..=0xDF => 2,
        _ => 1,
    };
    if start < max && start + width > max {
        start
    } else {
        max
    }
}

/// One raw output line as text: invalid UTF-8 becomes U+FFFD instead of
/// ending the reader, and the trailing LF or CRLF is dropped.
fn decode_line(raw: &[u8]) -> String {
    let line = raw.strip_suffix(b"\n").unwrap_or(raw);
    let line = line.strip_suffix(b"\r").unwrap_or(line);
    String::from_utf8_lossy(line).into_owned()
}

/// Refuse to start when something already owns host:port, or Windows
/// reserves it (see `port_state`). Otherwise the readiness probe could take another
/// server's answer for our child's.
async fn ensure_port_free(host: &str, port: u16) -> IonResult<()> {
    match port_state(host, port).await {
        PortState::InUse => Err(IonError::conflict(port_in_use_message(host, port))),
        PortState::Reserved => Err(IonError::conflict(port_reserved_message(host, port))),
        PortState::Free => Ok(()),
    }
}

/// What a start would meet on host:port, from one connect and one bind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PortState {
    Free,
    /// Something answers there, or the bind fails with AddrInUse (e.g.
    /// 0.0.0.0:8080 is held while `host` is `::`, so nothing answers on
    /// [::1]).
    InUse,
    /// Nothing answers, but Windows keeps the port in an excluded range.
    Reserved,
}

pub(crate) async fn port_state(host: &str, port: u16) -> PortState {
    if accepts_connection(host, port).await {
        return PortState::InUse;
    }
    match bind_probe(host, port).await {
        BindProbe::InUse => PortState::InUse,
        BindProbe::Reserved => PortState::Reserved,
        BindProbe::Free | BindProbe::NotHere | BindProbe::Unknown => PortState::Free,
    }
}

/// Whether something accepts a connection on host:port within the probe timeout.
pub(crate) async fn accepts_connection(host: &str, port: u16) -> bool {
    matches!(
        tokio::time::timeout(
            PORT_PROBE_TIMEOUT,
            tokio::net::TcpStream::connect((probe_host(host), port))
        )
        .await,
        Ok(Ok(_))
    )
}

/// What binding host:port shows, as a listener bind would report it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BindProbe {
    /// An address `host` resolves to can be bound.
    Free,
    /// Something already owns the port (AddrInUse).
    InUse,
    /// Windows keeps the port in one of its excluded port ranges: the bind
    /// fails with PermissionDenied (WSAEACCES) and no program can listen there.
    Reserved,
    /// `host` is not an address of this computer (AddrNotAvailable), or it
    /// cannot be looked up.
    NotHere,
    /// The lookup timed out, or the bind failed for another reason.
    Unknown,
}

/// Bind host:port for every address `host` resolves to: the first that binds
/// is `Free`, otherwise the last error counts. A lookup error, or a lookup
/// with no address, is `NotHere`; a lookup timeout is `Unknown`.
/// The socket is bound but never listens: a listening socket on a LAN address
/// can make the macOS firewall ask whether ion may accept connections.
pub(crate) async fn bind_probe(host: &str, port: u16) -> BindProbe {
    let lookup = tokio::net::lookup_host((bare_host(host), port));
    let addrs = match tokio::time::timeout(PORT_PROBE_TIMEOUT, lookup).await {
        Ok(Ok(addrs)) => addrs,
        Ok(Err(_)) => return BindProbe::NotHere,
        Err(_) => return BindProbe::Unknown,
    };
    let mut probe = BindProbe::NotHere;
    for addr in addrs {
        probe = match bind_only(addr) {
            Ok(()) => return BindProbe::Free,
            Err(e) => probe_of(e.kind(), cfg!(windows)),
        };
    }
    probe
}

/// What a failed bind's error kind says about the port. PermissionDenied is
/// an excluded port range only on Windows; elsewhere it is a port below 1024,
/// which is left to the connect, as before.
fn probe_of(kind: io::ErrorKind, windows: bool) -> BindProbe {
    match kind {
        io::ErrorKind::AddrInUse => BindProbe::InUse,
        io::ErrorKind::AddrNotAvailable => BindProbe::NotHere,
        io::ErrorKind::PermissionDenied if windows => BindProbe::Reserved,
        _ => BindProbe::Unknown,
    }
}

fn bind_only(addr: SocketAddr) -> io::Result<()> {
    let socket = if addr.is_ipv4() {
        TcpSocket::new_v4()?
    } else {
        TcpSocket::new_v6()?
    };
    // SO_REUSEADDR as a listener bind (std, mio) sets it: on unix, so a port
    // left in TIME_WAIT can be bound again; never on Windows, where it would
    // let a bind take over a port in use.
    #[cfg(unix)]
    socket.set_reuseaddr(true)?;
    socket.bind(addr)
}

fn port_in_use_message(host: &str, port: u16) -> String {
    // The holder is unknown, so name ion's own auto-start only as one possibility.
    let own = if cfg!(target_os = "linux") {
        " If it is ion's own auto-start unit (ion-llm.service), stop it in Settings. \
         For the Linux-AMD TUI service, run: systemctl --user stop llama-server.service"
    } else if cfg!(target_os = "macos") {
        " If it is ion's own auto-start LaunchAgent (com.ion-llm.app), stop it in Settings."
    } else if cfg!(windows) {
        " If it is ion's own auto-start task, stop it in Settings."
    } else {
        ""
    };
    format!(
        "{} is already in use by another program. Stop that program or choose another port.{own}",
        host_port(host, port)
    )
}

pub(crate) fn port_reserved_message(host: &str, port: u16) -> String {
    let family = if bare_host(host).contains(':') {
        "ipv6"
    } else {
        "ipv4"
    };
    format!(
        "Windows reserves {} for other programs (an excluded port range), so no server can \
         listen there. Choose another port. To list the reserved ranges, run in PowerShell: \
         netsh int {family} show excludedportrange protocol=tcp",
        host_port(host, port)
    )
}

/// Base URL for talking to a server bound to `host:port`, e.g.
/// `http://127.0.0.1:8080`. Wildcard binds are reached on loopback and IPv6
/// literals are bracketed (`http://[::1]:8080`).
pub(crate) fn server_url(host: &str, port: u16) -> String {
    format!("http://{}", host_port(probe_host(host), port))
}

/// `host:port`, bracketing IPv6 literals: `[::1]:8080`.
pub(crate) fn host_port(host: &str, port: u16) -> String {
    let host = bare_host(host);
    if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

/// The host without URL-style brackets: `[::1]` → `::1`.
fn bare_host(host: &str) -> &str {
    host.strip_prefix('[')
        .and_then(|h| h.strip_suffix(']'))
        .unwrap_or(host)
}

/// The host is this machine: loopback, a wildcard or "localhost".
fn is_local_host(host: &str) -> bool {
    let host = probe_host(host);
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

/// Only a known loopback peer on the requested port can be our local job.
/// A proxy, redirect to another port, or unavailable peer is not ownership.
fn autostart_peer(host: &str, port: u16, peer: Option<SocketAddr>) -> Option<SocketAddr> {
    peer.filter(|peer| is_local_host(host) && peer.ip().is_loopback() && peer.port() == port)
}

/// A server bound to a wildcard address is reachable on loopback.
fn probe_host(host: &str) -> &str {
    match bare_host(host) {
        "0.0.0.0" => "127.0.0.1",
        "::" => "::1",
        h => h,
    }
}

#[cfg(unix)]
fn exit_signal(status: &ExitStatus) -> Option<i32> {
    use std::os::unix::process::ExitStatusExt;
    status.signal()
}

#[cfg(not(unix))]
fn exit_signal(_status: &ExitStatus) -> Option<i32> {
    None
}

/// How the server process ended, phrased to follow "server process".
fn describe_exit(
    code: Option<i32>,
    signal: Option<i32>,
    stop_requested: bool,
    force_killed: bool,
) -> String {
    let Some(sig) = signal else {
        return match code {
            Some(code) => format!("exited with code {code}"),
            None => "exited".into(),
        };
    };
    let verb = if stop_requested { "stopped" } else { "killed" };
    let name = signal_name(sig)
        .map(|n| format!(" ({n})"))
        .unwrap_or_default();
    let cause = match sig {
        SIGKILL if force_killed => " after SIGTERM did not stop it",
        SIGKILL if !stop_requested => ", possibly the kernel OOM killer",
        _ => "",
    };
    format!("{verb} by signal {sig}{name}{cause}")
}

/// Names of the signals that commonly end a server; the numbers below SIGBUS
/// and the listed ones above it are the same on Linux and macOS.
fn signal_name(signal: i32) -> Option<&'static str> {
    Some(match signal {
        1 => "SIGHUP",
        2 => "SIGINT",
        3 => "SIGQUIT",
        4 => "SIGILL",
        5 => "SIGTRAP",
        6 => "SIGABRT",
        8 => "SIGFPE",
        SIGKILL => "SIGKILL",
        SIGBUS => "SIGBUS",
        11 => "SIGSEGV",
        13 => "SIGPIPE",
        14 => "SIGALRM",
        SIGTERM => "SIGTERM",
        _ => return None,
    })
}

/// Test-only. A forked child holds a copy of every socket the test process
/// has open until it execs, which closes them (they are CLOEXEC), so a socket
/// one test drops can stay bound for a moment while another test starts a
/// process. Tests that start processes hold this for reading, any number at
/// once (`spawn` returns only once the child has exec'd); tests that need a
/// dropped socket gone at once hold it for writing, so no fork copies theirs.
#[cfg(test)]
pub(crate) static FORKS: tokio::sync::RwLock<()> = tokio::sync::RwLock::const_new(());

fn engine_start_error(program: &std::path::Path, error: std::io::Error) -> IonError {
    use crate::launch_policy::lifecycle::EngineExited;
    use crate::process::NotCreated;
    use std::io::ErrorKind;

    let source = error.get_ref();
    match source.and_then(|cause| cause.downcast_ref::<NotCreated>()) {
        Some(NotCreated::Executable(cause)) if cause.kind() == ErrorKind::NotFound => {
            IonError::dependency(format!(
                "Cannot start the engine at {}: {cause}. Install the engine or update its path in Settings.",
                program.display()
            ))
        }
        Some(NotCreated::Executable(cause)) if cause.kind() == ErrorKind::PermissionDenied => {
            IonError::io(program, error)
        }
        #[cfg(windows)]
        Some(NotCreated::RetainedChild(_)) => IonError::conflict(format!(
            "Cannot start {}: {error}.", program.display()
        )),
        Some(NotCreated::Executable(_)) => IonError::upstream(format!(
            "Could not launch the engine at {}: {error}. Run Doctor to check the executable and its runtime.",
            program.display()
        ), true),
        _ if source.is_some_and(|cause| cause.is::<EngineExited>()) => IonError::upstream(format!(
            "The engine at {} exited during startup: {error}. Run Doctor to check the engine and its runtime.",
            program.display()
        ), true),
        _ => IonError::internal(format!(
            "Could not supervise the engine at {}: {error}. Follow any cleanup guidance above, then restart ion and check the engine in Doctor.",
            program.display()
        )),
    }
}

#[cfg(test)]
mod tests {
    /// tests/lifecycle.rs matches these texts: a port-in-use start is a
    /// `conflict` whose message has "is already in use", a machine launch
    /// policy refusal's headline starts "This computer's launch policy", a
    /// failed last-used record logs "Could not record the last started
    /// configuration", and unusable allowed web pages log "ion cannot use the
    /// allowed web pages". Changing one means changing the harness too.
    #[tokio::test]
    async fn the_lifecycle_harness_message_texts_are_pinned() {
        use crate::error::ErrorCode;
        use crate::launch_policy::decision::{missing_extension, untrusted_policy};

        let held = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = held.local_addr().unwrap().port();
        match ensure_port_free("127.0.0.1", port).await {
            Err(IonError::Failure(failure)) => {
                assert_eq!(failure.code, ErrorCode::Conflict);
                assert!(
                    failure.message.contains("is already in use"),
                    "{}",
                    failure.message
                );
            }
            other => panic!("expected the port-in-use conflict, got {other:?}"),
        }
        drop(held);

        let warning = crate::engine::origins::UNREADABLE;
        assert!(warning.contains("ion cannot use the allowed web pages"));

        for refusal in [
            missing_extension("example.required"),
            untrusted_policy("/etc/ion-llm/policy.json", "It is not owned by root"),
        ] {
            assert!(
                refusal
                    .headline
                    .starts_with("This computer's launch policy"),
                "{}",
                refusal.headline
            );
        }

        let line = record_failure(
            "the last started configuration",
            Duration::from_secs(5),
            || Err(IonError::internal("no presets file".into())),
        )
        .await
        .expect("a failed record is logged");
        assert!(
            line.contains("Could not record the last started configuration"),
            "{line}"
        );
    }

    /// Quit drops the log guard as soon as `exited` flips, so every exit
    /// record must already be written when the exit is announced.
    #[test]
    fn exit_records_are_written_before_the_exit_is_announced() {
        use crate::commands::models::test_dirs::TempDir;
        use crate::logging::tests::{test_events, test_logs};
        #[cfg(unix)]
        use std::os::unix::process::ExitStatusExt;
        #[cfg(windows)]
        use std::os::windows::process::ExitStatusExt;

        #[cfg(unix)]
        let exited_23 = std::process::ExitStatus::from_raw(23 << 8);
        #[cfg(windows)]
        let exited_23 = std::process::ExitStatus::from_raw(23);
        let succeeded = std::process::ExitStatus::from_raw(0);
        let cases: [(_, _, _, &[&str]); 3] = [
            (
                Some(exited_23),
                Some(23),
                false,
                &["Engine exited.", "Server exited unsuccessfully."],
            ),
            (
                Some(succeeded),
                Some(0),
                true,
                &["Engine exited.", "Server stopped."],
            ),
            (None, None, false, &["Server exit status was unavailable."]),
        ];
        for (index, (status, code, stop_requested, expected)) in cases.into_iter().enumerate() {
            let dir = TempDir::new("fr13-server-exit-records");
            let _logs = test_logs(dir.path());
            let id = 40 + index as u64;
            let (exited_tx, exited) = tokio::sync::watch::channel(false);
            let mut announced = false;
            super::record_server_exit(id, status, code, None, stop_requested, || {
                let events = test_events(dir.path());
                let messages: Vec<_> = events
                    .iter()
                    .map(|event| event["message"].as_str().unwrap())
                    .collect();
                assert_eq!(messages, expected);
                assert!(events
                    .iter()
                    .all(|event| event["server_id"] == id && event["component"] == "server"));
                if let Some(code) = code {
                    assert_eq!(events[0]["fields"]["exit_code"], code);
                }
                let _ = exited_tx.send(true);
                announced = true;
            });
            assert!(announced && *exited.borrow());
            assert_eq!(test_events(dir.path()).len(), expected.len());
        }
    }

    #[tokio::test]
    async fn fr10_final_missing_spawn_executable_is_dependency() {
        use crate::launch_policy::{lifecycle, pipeline::Admitted, Extensions};
        let _forks = FORKS.read().await;
        let dir = crate::commands::models::test_dirs::TempDir::new("missing-engine-start");
        let program = dir.path().join("missing-engine.exe");
        let admitted = Admitted::for_test(tokio::process::Command::new(&program));
        let result = lifecycle::start(&Extensions::default(), admitted).await;
        let Err(lifecycle::StartError::Process(error)) = result else {
            panic!("expected an operating-system spawn failure");
        };
        let error = super::engine_start_error(&program, error);
        let payload = serde_json::to_value(&error).unwrap();
        assert_eq!(payload["error"]["code"], "dependency.missing", "{payload}");
        assert_eq!(payload["error"]["retryable"], false);
        assert!(error.detail().contains(program.to_string_lossy().as_ref()));
    }

    #[test]
    fn fr10_final_engine_supervision_failure_is_internal() {
        let program = std::path::Path::new("engine-fixture");
        let error = super::engine_start_error(
            program,
            std::io::Error::other("fixture containment failure"),
        );
        let payload = serde_json::to_value(&error).unwrap();
        assert_eq!(payload["error"]["code"], "internal", "{payload}");
        assert_eq!(payload["error"]["retryable"], false);
        assert!(error.detail().contains("fixture containment failure"));
        assert!(error.detail().contains("engine-fixture"));
    }

    #[cfg(windows)]
    #[test]
    fn fr10_final_retained_engine_blocks_start_as_conflict() {
        let cause = crate::process::NotCreated::RetainedChild(std::io::Error::other(
            "fixture retained PID",
        ));
        let program = std::path::Path::new("engine-fixture.exe");
        let error = super::engine_start_error(program, std::io::Error::other(cause));
        let payload = serde_json::to_value(&error).unwrap();
        assert_eq!(payload["error"]["code"], "conflict", "{payload}");
        assert_eq!(payload["error"]["retryable"], true);
        assert!(error.detail().contains("fixture retained PID"));
    }
    #[tokio::test]
    async fn fr10_lifecycle_busy_port_is_conflict() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let value = serde_json::to_value(
            super::ensure_port_free("127.0.0.1", port)
                .await
                .unwrap_err(),
        )
        .unwrap();
        assert_eq!(value["error"]["code"], "conflict");
        assert_eq!(value["error"]["retryable"], true);
    }

    use super::*;

    /// Answers scripted statuses on sequential connections; returns the port, the most requests open at once, and the request lines.
    async fn scripted(
        health: u16,
        completions: Vec<(u16, u64)>,
    ) -> (
        u16,
        Arc<std::sync::atomic::AtomicUsize>,
        Arc<Mutex<Vec<String>>>,
    ) {
        scripted_with_health((health, 0), completions).await
    }
    async fn scripted_with_health(
        health: (u16, u64),
        completions: Vec<(u16, u64)>,
    ) -> (
        u16,
        Arc<std::sync::atomic::AtomicUsize>,
        Arc<Mutex<Vec<String>>>,
    ) {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let (open, peak, seen) = (
            Arc::new(AtomicUsize::new(0)),
            Arc::new(AtomicUsize::new(0)),
            Arc::new(Mutex::new(Vec::new())),
        );
        let (peak2, seen2, script) = (
            peak.clone(),
            seen.clone(),
            Arc::new(Mutex::new(completions.into_iter())),
        );
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    return;
                };
                let (open, peak, seen, script) =
                    (open.clone(), peak2.clone(), seen2.clone(), script.clone());
                tokio::spawn(async move {
                    peak.fetch_max(open.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                    let mut buf = vec![0u8; 8192];
                    let n = socket.read(&mut buf).await.unwrap_or(0);
                    let line = String::from_utf8_lossy(&buf[..n])
                        .lines()
                        .next()
                        .unwrap_or_default()
                        .to_string();
                    let (status, delay) = if line.starts_with("GET /health") {
                        health
                    } else {
                        script.lock().await.next().unwrap_or((200, 0))
                    };
                    seen.lock().await.push(line);
                    tokio::time::sleep(Duration::from_millis(delay)).await;
                    open.fetch_sub(1, Ordering::SeqCst); // before the answer, so the client's next request never overlaps
                    let _ = socket.write_all(format!("HTTP/1.1 {status} X\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}").as_bytes()).await;
                });
            }
        });
        (port, peak, seen)
    }
    #[tokio::test]
    async fn mlx_readiness_needs_a_completion_and_never_overlaps_probes() {
        let (port, peak, seen) = scripted(200, vec![(503, 0), (503, 0), (200, 300)]).await;
        let end = wait_until_ready(
            Readiness::Completion,
            &format!("http://127.0.0.1:{port}"),
            "/models/mlx-example",
            &[Duration::from_millis(10)],
            tokio::time::Instant::now() + Duration::from_secs(10),
            || async { true },
        )
        .await;
        assert!(
            matches!(end, ReadyEnd::Ready) && peak.load(std::sync::atomic::Ordering::SeqCst) == 1
        );
        assert_eq!(
            seen.lock()
                .await
                .iter()
                .filter(|l| l.starts_with("POST /v1/chat/completions"))
                .count(),
            3
        );
        assert_eq!(
            completion_body("/models/mlx-example"),
            serde_json::json!({"model": "/models/mlx-example", "messages": [{"role": "user", "content": "."}], "max_tokens": 1, "stream": false})
        );
    }
    #[tokio::test]
    async fn mlx_health_503_fails_the_start_and_llama_cpp_keeps_its_health_poll() {
        let (port, _, seen) = scripted(503, vec![]).await;
        let (base, quick) = (
            format!("http://127.0.0.1:{port}"),
            [Duration::from_millis(10)],
        );
        let soon = || tokio::time::Instant::now() + Duration::from_secs(5);
        assert!(matches!(
            wait_until_ready(
                Readiness::Completion,
                &base,
                "m",
                &quick,
                soon(),
                || async { true }
            )
            .await,
            ReadyEnd::Failed
        ));
        assert_eq!(
            *seen.lock().await,
            ["GET /health HTTP/1.1"],
            "health 503 must not send a completion"
        );
        assert!(matches!(
            wait_until_ready(
                Readiness::Get("/health"),
                &base,
                "m",
                &quick,
                tokio::time::Instant::now() + Duration::from_millis(300),
                || async { true }
            )
            .await,
            ReadyEnd::GaveUp
        ));
        assert!(matches!(
            wait_until_ready(
                Readiness::Completion,
                &base,
                "m",
                &quick,
                soon(),
                || async { false }
            )
            .await,
            ReadyEnd::Superseded
        ));
        assert!(crate::launch_policy::decision::engine_cannot_serve()
            .headline
            .contains("503"));
    }

    #[tokio::test]
    async fn readiness_deadline_bounds_health_completion_and_backoff() {
        for (readiness, health, completions) in [
            (Readiness::Get("/health"), (200, 5000), vec![]),
            (Readiness::Completion, (200, 5000), vec![]),
            (Readiness::Completion, (200, 0), vec![(200, 5000)]),
            (Readiness::Completion, (200, 0), vec![(503, 0)]),
        ] {
            let (port, _, _) = scripted_with_health(health, completions).await;
            let end = tokio::time::timeout(
                Duration::from_secs(1),
                wait_until_ready(
                    readiness,
                    &format!("http://127.0.0.1:{port}"),
                    "m",
                    &[Duration::from_secs(5)],
                    tokio::time::Instant::now() + Duration::from_millis(50),
                    || async { true },
                ),
            )
            .await
            .expect("a readiness round outlived its deadline");
            assert!(matches!(end, ReadyEnd::GaveUp));
        }
    }

    #[tokio::test]
    async fn readiness_deadline_also_bounds_the_current_server_check() {
        let end = tokio::time::timeout(
            Duration::from_secs(1),
            wait_until_ready(
                Readiness::Completion,
                "http://127.0.0.1:1",
                "m",
                &[],
                tokio::time::Instant::now() + Duration::from_millis(50),
                std::future::pending::<bool>,
            ),
        )
        .await
        .expect("a blocked server check outlived the readiness deadline");
        assert!(matches!(end, ReadyEnd::GaveUp));
    }

    /// ion's state holding `running_slot`'s server 7, Starting on `port`.
    async fn starting_state(
        tag: &str,
        port: u16,
    ) -> (
        impl Sized,
        AppState,
        mpsc::UnboundedReceiver<StopMode>,
        watch::Sender<bool>,
    ) {
        let (dir, root) = crate::paths::root_tests::temp_root(tag);
        let state = AppState::with_data_root(crate::launch_policy::Extensions::none(), root);
        let (slot, kill_rx, exited) = running_slot();
        let mut slot = slot.into_inner();
        let handle = slot.current.as_mut().unwrap();
        handle.phase = ServerPhase::Starting;
        handle.config.port = port;
        *state.server.lock().await = slot;
        (dir, state, kill_rx, exited)
    }

    /// Server 7's configuration.
    async fn config_of(state: &AppState) -> ServerConfig {
        state
            .server
            .lock()
            .await
            .current
            .as_ref()
            .unwrap()
            .config
            .clone()
    }

    /// Readiness checks of `readiness` with `client`, for `ms` milliseconds.
    fn plan_for(
        readiness: Readiness,
        ms: u64,
        client: Result<reqwest::Client, reqwest::Error>,
    ) -> ProbePlan {
        ProbePlan {
            readiness,
            deadline: tokio::time::Instant::now() + Duration::from_millis(ms),
            backoff: Vec::new(),
            client,
        }
    }

    /// The events `sink` was sent, log lines left out: name and payload.
    fn lifecycle_events(
        sink: &crate::events::RecordingSink,
    ) -> Vec<(&'static str, serde_json::Value)> {
        sink.take()
            .into_iter()
            .filter(|e| !matches!(e, IonEvent::ServerLog(_)))
            .map(|e| (e.name(), serde_json::to_value(&e).unwrap()))
            .collect()
    }

    fn no_stop_requested(kill_rx: &mut mpsc::UnboundedReceiver<StopMode>) -> bool {
        matches!(kill_rx.try_recv(), Err(mpsc::error::TryRecvError::Empty))
    }

    #[tokio::test]
    async fn readiness_deadline_marks_unknown_and_keeps_the_process() {
        let _no_forks = FORKS.write().await;
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let (_dir, state, mut kill_rx, _exited) =
            starting_state("readiness_deadline_marks_unknown", port).await;
        let sink = Arc::new(crate::events::RecordingSink::default());
        let config = config_of(&state).await;
        let client = readiness_client();
        tokio::time::timeout(
            Duration::from_secs(3),
            run_readiness_probe(
                sink.clone(),
                state.clone(),
                7,
                config,
                1,
                plan_for(Readiness::Get("/health"), 200, client),
            ),
        )
        .await
        .expect("closed-port readiness exceeded its bound");
        let snapshot = state.server.lock().await.snapshot();
        assert_eq!(snapshot.phase, ServerPhase::Starting, "ion still owns it");
        assert_eq!((snapshot.id, snapshot.pid), (7, Some(4242)));
        assert_eq!(
            snapshot.readiness,
            Some(crate::state::ReadinessCheck {
                attempt: 1,
                unknown: Some(ReadinessGap::Deadline)
            })
        );
        assert_eq!(
            lifecycle_events(&sink),
            vec![(
                "server://readiness",
                serde_json::to_value(&snapshot).unwrap()
            )]
        );
        let lines = state.log.snapshot();
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].id, Some(7));
        assert!(lines[0].message.starts_with("[ion] ") && lines[0].message.contains("Retry"));
        assert!(no_stop_requested(&mut kill_rx), "no stop request");
    }

    #[tokio::test]
    async fn readiness_client_failure_marks_unknown_without_a_request() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let client = reqwest::Client::builder().user_agent("\n").build();
        assert!(
            client.is_err(),
            "exercise the real HTTP client builder failure"
        );
        let (_dir, state, mut kill_rx, _exited) =
            starting_state("readiness_client_failure_marks_unknown", port).await;
        let sink = Arc::new(crate::events::RecordingSink::default());
        let config = config_of(&state).await;
        tokio::time::timeout(
            Duration::from_secs(1),
            run_readiness_probe(
                sink.clone(),
                state.clone(),
                7,
                config,
                1,
                plan_for(Readiness::Get("/health"), 30_000, client),
            ),
        )
        .await
        .expect("client construction failure must return immediately");
        assert!(
            tokio::time::timeout(Duration::from_millis(20), listener.accept())
                .await
                .is_err(),
            "no request is made after client construction fails"
        );
        let snapshot = state.server.lock().await.snapshot();
        assert_eq!(snapshot.phase, ServerPhase::Starting);
        assert_eq!(
            snapshot.readiness,
            Some(crate::state::ReadinessCheck {
                attempt: 1,
                unknown: Some(ReadinessGap::ClientUnavailable)
            })
        );
        let events = lifecycle_events(&sink);
        assert_eq!(
            events.iter().map(|(name, _)| *name).collect::<Vec<_>>(),
            ["server://readiness"]
        );
        let lines = state.log.snapshot();
        assert_eq!(lines.len(), 1);
        assert!(lines[0].message.starts_with("[ion] ") && lines[0].message.contains("HTTP client"));
        assert!(no_stop_requested(&mut kill_rx));
    }

    #[tokio::test]
    async fn readiness_retry_reprobes_the_same_process_and_becomes_ready() {
        let (port, _peak, seen) = scripted(200, Vec::new()).await;
        let (_dir, state, mut kill_rx, _exited) =
            starting_state("readiness_retry_reprobes_the_same_process", port).await;
        let (pid, generation) = {
            let mut slot = state.server.lock().await;
            // The test process holds the port, so it stands for ion's engine.
            let handle = slot.current.as_mut().unwrap();
            handle.pid = Some(std::process::id());
            #[cfg(windows)]
            {
                handle.windows_creation_time =
                    windows_probe::ProcessPin::open(std::process::id()).and_then(|p| p.birth());
            }
            assert!(slot.mark_readiness_unknown(7, 1, ReadinessGap::Deadline));
            (
                Some(std::process::id()),
                (slot.last_id, slot.next_generation),
            )
        };
        let sink = Arc::new(crate::events::RecordingSink::default());
        let probe = recheck_with(state.clone(), sink.clone(), 7, || {
            plan_for(Readiness::Get("/health"), 5_000, readiness_client())
        })
        .await
        .expect("a Retry of unknown readiness is admitted");
        tokio::time::timeout(Duration::from_secs(10), probe)
            .await
            .expect("the Retry's checks exceeded their bound")
            .unwrap();
        let events = lifecycle_events(&sink);
        assert_eq!(
            events.iter().map(|(name, _)| *name).collect::<Vec<_>>(),
            ["server://readiness", "server://ready"],
            "no server://started: nothing new was spawned"
        );
        assert_eq!(events[0].1["phase"], "starting");
        assert_eq!(
            events[0].1["readiness"],
            serde_json::json!({"attempt": 2, "unknown": null})
        );
        assert_eq!(events[1].1["phase"], "ready");
        assert_eq!(events[1].1["id"], 7);
        assert_eq!(events[1].1["pid"], serde_json::json!(pid));
        assert!(events[1].1.get("readiness").is_none());
        let slot = state.server.lock().await;
        assert_eq!(
            (slot.last_id, slot.next_generation),
            generation,
            "no new generation"
        );
        assert_eq!(slot.snapshot().phase, ServerPhase::Ready);
        drop(slot);
        assert!(no_stop_requested(&mut kill_rx));
        let seen = seen.lock().await;
        assert!(!seen.is_empty() && seen.iter().all(|l| l.starts_with("GET /health")));
        let lines: Vec<String> = state
            .log
            .snapshot()
            .into_iter()
            .map(|l| l.message)
            .collect();
        assert!(lines.iter().any(|l| l.contains("checking readiness again")));
        assert!(lines.iter().any(|l| l.contains("server ready")));
    }

    #[tokio::test]
    async fn readiness_retry_is_refused_unless_unknown() {
        let (_dir, state, mut kill_rx, _exited) =
            starting_state("readiness_retry_is_refused_unless_unknown", 8080).await;
        let sink = Arc::new(crate::events::RecordingSink::default());
        let no_probe = || -> ProbePlan { panic!("a refused Retry runs no checks") };
        let refused = |result: IonResult<tokio::task::JoinHandle<()>>| {
            let error = result.expect_err("the Retry is refused");
            serde_json::to_value(error).unwrap()["error"]["code"] == "conflict"
        };
        // The start's checks still run.
        assert!(refused(
            recheck_with(state.clone(), sink.clone(), 7, no_probe).await
        ));
        state
            .server
            .lock()
            .await
            .mark_readiness_unknown(7, 1, ReadinessGap::Deadline);
        // Not the current server.
        assert!(refused(
            recheck_with(state.clone(), sink.clone(), 6, no_probe).await
        ));
        {
            // Two Retries: only the first runs checks, so the second finds them running.
            let mut slot = state.server.lock().await;
            assert_eq!(slot.begin_readiness_retry(7), Some(2));
            assert_eq!(slot.begin_readiness_retry(7), None);
        }
        assert!(refused(
            recheck_with(state.clone(), sink.clone(), 7, no_probe).await
        ));
        state
            .server
            .lock()
            .await
            .mark_readiness_unknown(7, 2, ReadinessGap::Deadline);
        state.server.lock().await.begin_stop().unwrap();
        assert!(refused(
            recheck_with(state.clone(), sink.clone(), 7, no_probe).await
        ));
        state.server.lock().await.finish(7);
        assert!(refused(
            recheck_with(state.clone(), sink.clone(), 7, no_probe).await
        ));
        assert!(lifecycle_events(&sink).is_empty(), "no event for a refusal");
        assert!(state.log.snapshot().is_empty());
        assert_eq!(kill_rx.try_recv().ok(), None, "the stop sent nothing");
    }

    /// A server that answers on the port after a Retry, while the process ion
    /// started is another one, is not ion's server.
    #[cfg(windows)]
    #[tokio::test]
    async fn readiness_retry_refuses_a_responder_ion_did_not_start() {
        let (port, _peak, _seen) = scripted(200, Vec::new()).await;
        let (_dir, state, mut kill_rx, _exited) =
            starting_state("readiness_retry_refuses_a_responder", port).await;
        let mut sleeper = {
            let _forks = FORKS.read().await;
            let mut cmd = std::process::Command::new(
                crate::process::system32("WindowsPowerShell/v1.0/powershell.exe").unwrap(),
            );
            crate::process::hide_console(&mut cmd);
            cmd.args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "Start-Sleep -Seconds 15",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap()
        };
        {
            let mut slot = state.server.lock().await;
            let handle = slot.current.as_mut().unwrap();
            handle.pid = Some(sleeper.id());
            handle.windows_creation_time =
                windows_probe::ProcessPin::open(sleeper.id()).and_then(|p| p.birth());
            assert!(handle.windows_creation_time.is_some());
            assert!(slot.mark_readiness_unknown(7, 1, ReadinessGap::Deadline));
        }
        let sink = Arc::new(crate::events::RecordingSink::default());
        let probe = recheck_with(state.clone(), sink.clone(), 7, || {
            plan_for(Readiness::Get("/health"), 5_000, readiness_client())
        })
        .await
        .unwrap();
        tokio::time::timeout(Duration::from_secs(10), probe)
            .await
            .unwrap()
            .unwrap();
        let _ = sleeper.kill();
        let _ = sleeper.wait();
        let events = lifecycle_events(&sink);
        assert_eq!(
            events.iter().map(|(name, _)| *name).collect::<Vec<_>>(),
            ["server://readiness", "server://readiness"],
            "no server://ready"
        );
        let snapshot = state.server.lock().await.snapshot();
        assert_eq!(snapshot.phase, ServerPhase::Starting);
        assert_eq!(
            snapshot.readiness,
            Some(crate::state::ReadinessCheck {
                attempt: 2,
                unknown: Some(ReadinessGap::NotConfirmed)
            })
        );
        assert_eq!(events[1].1, serde_json::to_value(&snapshot).unwrap());
        assert!(no_stop_requested(&mut kill_rx));
    }

    #[tokio::test]
    async fn readiness_unknown_never_labels_a_replaced_or_stopping_generation() {
        for end in [ReadyEnd::Ready, ReadyEnd::Failed, ReadyEnd::Superseded] {
            assert!(readiness_gap(&end).is_none());
        }
        let (_dir, state, _kill_rx, _exited) =
            starting_state("readiness_unknown_never_labels", 8080).await;
        let sink = crate::events::RecordingSink::default();
        readiness_unknown(&sink, &state, 6, 1, ReadinessGap::Deadline).await;
        readiness_unknown(&sink, &state, 7, 2, ReadinessGap::Deadline).await;
        state.server.lock().await.begin_stop().unwrap();
        readiness_unknown(&sink, &state, 7, 1, ReadinessGap::Deadline).await;
        state.server.lock().await.finish(7);
        readiness_unknown(&sink, &state, 7, 1, ReadinessGap::Deadline).await;
        assert!(sink.take().is_empty());
        assert!(state.log.snapshot().is_empty());
    }

    #[test]
    fn saves_are_blocked_only_by_refusals_that_say_so() {
        assert_eq!(
            blocking_save_decision(Decision::refuse("x").transient()),
            None
        );
        assert_eq!(blocking_save_decision(Decision::refuse("x")), None);
        assert!(blocking_save_decision(Decision::refuse("x").blocking_save()).is_some());
        assert_eq!(blocking_save_decision(Decision::admit()), None);
    }

    #[test]
    fn free_placement_checks_resolve_hardware_while_saves_remain_portable() {
        let mut config: ServerConfig = serde_json::from_value(
            serde_json::json!({"model_path":"missing.gguf","host":"127.0.0.1","port":8080}),
        )
        .unwrap();
        assert!(!requires_launch_resolution(&config, Purpose::Check));
        for field in [
            serde_json::json!({"devices":["none"]}),
            serde_json::json!({"tensor_split":[0.0]}),
            serde_json::json!({"main_gpu":0}),
            serde_json::json!({"split_mode":"layer"}),
            serde_json::json!({"cpu_moe":true}),
            serde_json::json!({"n_cpu_moe":1}),
            serde_json::json!({"cache_type_v":"q8_0"}),
            serde_json::json!({"flash_attention":"off"}),
            serde_json::json!({"model_alias":"x"}),
            serde_json::json!({"spec_type":"ngram-mod"}),
            serde_json::json!({"mmproj":"x"}),
        ] {
            config.advanced = Some(Box::new(serde_json::from_value(field).unwrap()));
            assert!(requires_launch_resolution(&config, Purpose::Check));
            assert!(!requires_launch_resolution(&config, Purpose::Save));
        }
    }

    #[test]
    fn saves_and_installs_run_no_check_without_providers() {
        let (_root_dir, root) = crate::paths::root_tests::temp_root(
            "saves_and_installs_run_no_check_without_providers",
        );
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let config: ServerConfig = serde_json::from_value(serde_json::json!({"model_path": "/ion-llm-test/none.gguf", "host": "127.0.0.1", "port": 1})).unwrap();
        assert_eq!(
            save_gate(
                runtime.handle(),
                &crate::launch_policy::Extensions::none(),
                &root,
                &config
            )
            .unwrap(),
            None
        );
    }

    #[cfg(target_os = "linux")]
    use crate::launch_policy::pipeline::Admitted;
    #[cfg(target_os = "linux")]
    use crate::process::linux_spawner;
    #[cfg(target_os = "linux")]
    use tokio::process::Command;

    #[test]
    fn exit_events_gain_stop_reason_only_when_set() {
        let event = |stop_reason| ExitEvent {
            id: 1,
            code: Some(0),
            signal: None,
            message: "exited with code 0".into(),
            stop_reason,
        };
        assert_eq!(
            serde_json::to_string(&event(None)).unwrap(),
            r#"{"id":1,"code":0,"signal":null,"message":"exited with code 0"}"#
        );
        assert_eq!(
            serde_json::to_value(event(Some(StopReason::new("x")))).unwrap()["stop_reason"]
                ["headline"],
            "x"
        );
    }

    #[test]
    fn start_status_golden_json() {
        assert_eq!(
            serde_json::to_string(&StartStatus::Started { server_id: 3 }).unwrap(),
            r#"{"status":"started","server_id":3}"#
        );
        assert_eq!(
            serde_json::to_string(&StartStatus::ConfirmNonloopback).unwrap(),
            r#"{"status":"confirm_nonloopback"}"#
        );
        assert_eq!(
            serde_json::to_string(&StartStatus::Refused {
                decision: Decision::refuse("No.")
            })
            .unwrap(),
            r#"{"status":"refused","decision":{"outcome":"refuse","transient":false,"blocks_save":false,"headline":"No.","findings":[],"actions":[],"working":[]}}"#
        );
    }

    /// A single in-process HTTP exchange, bounded even when a regression
    /// prevents the client from connecting or finishing its request headers.
    async fn http_probe_fixture(
        status: &str,
        body: &str,
        headers: &str,
    ) -> (u16, tokio::task::JoinHandle<String>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let response = format!(
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n{headers}\r\n{body}",
            body.len()
        );
        let task = tokio::spawn(async move {
            tokio::time::timeout(Duration::from_secs(3), async move {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut request = Vec::new();
                let mut buffer = [0u8; 1024];
                while !request.windows(4).any(|bytes| bytes == b"\r\n\r\n") {
                    let count = stream.read(&mut buffer).await.unwrap();
                    assert!(count > 0, "client closed before sending headers");
                    request.extend_from_slice(&buffer[..count]);
                    assert!(
                        request.len() <= 16 * 1024,
                        "unexpectedly large test request"
                    );
                }
                stream.write_all(response.as_bytes()).await.unwrap();
                stream.shutdown().await.unwrap();
                String::from_utf8(request).unwrap()
            })
            .await
            .expect("HTTP fixture timed out")
        });
        (port, task)
    }

    #[tokio::test]
    async fn http_probe_recognizes_auth_denials_without_parsing_html() {
        let (_root_dir, root) = crate::paths::root_tests::temp_root(
            "http_probe_recognizes_auth_denials_without_parsing_html",
        );
        for status in ["401 Unauthorized", "403 Forbidden"] {
            let (port, request) = http_probe_fixture(
                status,
                "<html>Authentication required</html>",
                "Content-Type: text/html\r\n",
            )
            .await;
            let status = probe_server_public(&root, "127.0.0.1".into(), port, false)
                .await
                .unwrap();
            assert!(status.running);
            assert!(status.model_id.is_none());
            assert!(status.autostart.is_none());
            assert_eq!(status.endpoint, format!("127.0.0.1:{port}"));
            let request = request.await.unwrap().to_ascii_lowercase();
            assert!(request.starts_with("get /v1/models http/1.1\r\n"));
            assert!(!request.contains("authorization:"));
        }
    }

    #[tokio::test]
    async fn http_probe_distinguishes_unavailable_and_public_models_response() {
        let (_root_dir, root) = crate::paths::root_tests::temp_root(
            "http_probe_distinguishes_unavailable_and_public_models_response",
        );
        let (port, request) = http_probe_fixture("503 Service Unavailable", "loading", "").await;
        let status = probe_server_public(&root, "127.0.0.1".into(), port, false)
            .await
            .unwrap();
        assert!(!status.running);
        assert!(status.model_id.is_none());
        request.await.unwrap();

        let (port, request) = http_probe_fixture(
            "200 OK",
            r#"{"data":[{"id":"fixture-model"}]}"#,
            "Content-Type: application/json\r\n",
        )
        .await;
        let status = probe_server_public(&root, "127.0.0.1".into(), port, false)
            .await
            .unwrap();
        assert!(status.running);
        #[cfg(not(target_os = "macos"))]
        assert_eq!(status.model_id.as_deref(), Some("fixture-model"));
        #[cfg(target_os = "macos")]
        assert!(
            status.model_id.is_none(),
            "an unowned MLX catalog does not establish the configured model"
        );
        let request = request.await.unwrap().to_ascii_lowercase();
        assert!(!request.contains("authorization:"));
    }

    #[tokio::test]
    async fn http_probe_does_not_follow_redirects_or_forward_credentials() {
        let (_root_dir, root) = crate::paths::root_tests::temp_root(
            "http_probe_does_not_follow_redirects_or_forward_credentials",
        );
        let target = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let headers = format!(
            "Location: http://127.0.0.1:{}/v1/models\r\n",
            target.local_addr().unwrap().port()
        );
        let (port, request) = http_probe_fixture("302 Found", "", &headers).await;
        let status = probe_server_public(&root, "127.0.0.1".into(), port, false)
            .await
            .unwrap();
        assert!(!status.running);
        let request = request.await.unwrap().to_ascii_lowercase();
        assert!(!request.contains("authorization:"));
        assert!(
            tokio::time::timeout(Duration::from_millis(150), target.accept())
                .await
                .is_err(),
            "redirect destination received a connection"
        );
    }

    #[test]
    fn mlx_model_selection_matches_the_configured_model_not_the_first_cached_entry() {
        let list = br#"{"data":[{"id":"cached/unrelated-model"},{"id":"/models/selected"}]}"#;
        assert_eq!(
            mlx_model_id_from_bytes(list, Some("/models/selected"), None)
                .unwrap()
                .as_deref(),
            Some("/models/selected")
        );
        assert_eq!(
            model_id_from_bytes(list).unwrap().as_deref(),
            Some("cached/unrelated-model"),
            "llama.cpp parsing is unchanged"
        );
        assert!(mlx_model_id_from_bytes(list, Some("/models/missing"), None)
            .unwrap()
            .is_none());
        assert!(mlx_model_id_from_bytes(list, None, None).unwrap().is_none());
        assert!(
            mlx_model_id_from_bytes(br#"{"data":[{"id":"cached/only-model"}]}"#, None, None)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn mlx_resolved_match_preserves_the_original_cli_path_for_default_adapter_settings() {
        let list =
            br#"{"data":[{"id":"cached/unrelated-model"},{"id":"/volumes/models/selected"}]}"#;
        assert_eq!(
            mlx_model_id_from_bytes(
                list,
                Some("/models/selected-link"),
                Some("/volumes/models/selected")
            )
            .unwrap()
            .as_deref(),
            Some("/models/selected-link")
        );
        assert!(mlx_model_id_from_bytes(
            list,
            Some("/models/selected-link"),
            Some("/volumes/models/other")
        )
        .unwrap()
        .is_none());
    }

    #[test]
    fn mlx_model_identity_is_discarded_after_a_generation_model_endpoint_or_phase_change() {
        let before = ServerState {
            id: 7,
            phase: ServerPhase::Ready,
            pid: Some(42),
            stop_error: None,
            launch: None,
            stop_reason: None,
            readiness: None,
            config: Some(ServerConfig {
                preset_id: None,
                model_path: "/models/selected".into(),
                host: "127.0.0.1".into(),
                port: 8080,
                ctx_size: None,
                n_gpu_layers: None,
                threads: None,
                extra_args: None,
                advanced: None,
                extensions: crate::launch_policy::ExtensionValues::new(),
            }),
        };
        assert!(same_mlx_model_generation(
            &before,
            &before,
            "127.0.0.1",
            8080
        ));
        for change in ["generation", "model", "endpoint", "stopped", "stopping"] {
            let mut after = before.clone();
            match change {
                "generation" => after.id += 1,
                "model" => after.config.as_mut().unwrap().model_path = "/models/other".into(),
                "endpoint" => after.config.as_mut().unwrap().port = 9000,
                "stopped" => after.phase = ServerPhase::Stopped,
                _ => after.phase = ServerPhase::Stopping,
            }
            assert!(
                !same_mlx_model_generation(&before, &after, "127.0.0.1", 8080),
                "{change}"
            );
        }
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn mlx_http_probe_selects_the_confirmed_configured_model_from_a_multi_model_list() {
        let (port, request) = http_probe_fixture(
            "200 OK",
            r#"{"data":[{"id":"cached/unrelated-model"},{"id":"/models/selected"}]}"#,
            "Content-Type: application/json\r\n",
        )
        .await;
        let (_root_dir, root) = crate::paths::root_tests::temp_root("mlx-http-probe");
        let status = probe_server_public_with_model(
            &root,
            "127.0.0.1".into(),
            port,
            false,
            Some("/models/selected"),
            None,
        )
        .await
        .unwrap();
        assert!(status.running);
        assert_eq!(status.model_id.as_deref(), Some("/models/selected"));
        request.await.unwrap();
    }

    #[test]
    fn http_probe_managed_endpoint_scope_rejects_unowned_addresses() {
        let mut managed = ServerState {
            id: 1,
            phase: ServerPhase::Ready,
            pid: Some(42),
            stop_error: None,
            launch: None,
            stop_reason: None,
            readiness: None,
            config: Some(ServerConfig {
                preset_id: None,
                model_path: "fixture-model.gguf".into(),
                host: "127.0.0.1".into(),
                port: 8080,
                ctx_size: None,
                n_gpu_layers: None,
                threads: None,
                extra_args: None,
                advanced: None,
                extensions: crate::launch_policy::ExtensionValues::new(),
            }),
        };
        for phase in [ServerPhase::Starting, ServerPhase::Ready] {
            managed.phase = phase;
            assert!(managed_probe_matches(&managed, "127.0.0.1", 8080));
        }
        assert!(!managed_probe_matches(&managed, "127.0.0.1", 8081));
        assert!(!managed_probe_matches(&managed, "127.0.0.2", 8080));
        assert!(!managed_probe_matches(&managed, "localhost", 8080));
        assert!(!managed_probe_matches(&managed, "198.51.100.7", 8080));
        for phase in [ServerPhase::Stopping, ServerPhase::Stopped] {
            managed.phase = phase;
            assert!(!managed_probe_matches(&managed, "127.0.0.1", 8080));
        }
        managed.phase = ServerPhase::Ready;
        managed.config.as_mut().unwrap().host = "0.0.0.0".into();
        assert!(managed_probe_matches(&managed, "127.0.0.1", 8080));
        managed.config.as_mut().unwrap().host = "::".into();
        assert!(managed_probe_matches(&managed, "[::1]", 8080));
        assert!(!managed_probe_matches(&managed, "127.0.0.1", 8080));
        managed.config.as_mut().unwrap().host = "localhost".into();
        assert!(managed_probe_matches(&managed, "LOCALHOST", 8080));
        managed.config.as_mut().unwrap().host = "198.51.100.7".into();
        assert!(!managed_probe_matches(&managed, "198.51.100.7", 8080));
        managed.config = None;
        assert!(!managed_probe_matches(&managed, "127.0.0.1", 8080));
    }

    #[test]
    fn server_url_brackets_ipv6_and_maps_wildcards_to_loopback() {
        assert_eq!(server_url("127.0.0.1", 8080), "http://127.0.0.1:8080");
        assert_eq!(server_url("localhost", 1234), "http://localhost:1234");
        assert_eq!(server_url("0.0.0.0", 8080), "http://127.0.0.1:8080");
        assert_eq!(server_url("::1", 8080), "http://[::1]:8080");
        assert_eq!(server_url("[::1]", 8080), "http://[::1]:8080");
        assert_eq!(server_url("::", 8080), "http://[::1]:8080");
        assert_eq!(server_url("[::]", 8080), "http://[::1]:8080");
        assert_eq!(server_url("fe80::1", 8080), "http://[fe80::1]:8080");
    }

    #[test]
    fn local_hosts_are_loopback_wildcards_and_localhost() {
        for host in [
            "127.0.0.1",
            "127.0.1.1",
            "0.0.0.0",
            "::",
            "[::1]",
            "::1",
            "localhost",
        ] {
            assert!(is_local_host(host), "{host}");
        }
        for host in ["192.0.2.20", "10.0.0.5", "studio.local", "[fe80::1]"] {
            assert!(!is_local_host(host), "{host}");
        }
    }

    #[test]
    fn autostart_ownership_requires_the_actual_local_peer_on_the_requested_port() {
        let v4 = "127.0.0.2:8080".parse().unwrap();
        let v6 = "[::1]:8080".parse().unwrap();
        assert_eq!(autostart_peer("localhost", 8080, Some(v4)), Some(v4));
        assert_eq!(autostart_peer("localhost", 8080, Some(v6)), Some(v6));
        assert_eq!(autostart_peer("0.0.0.0", 8080, Some(v4)), Some(v4));
        assert_eq!(autostart_peer("localhost", 8080, None), None);
        assert_eq!(autostart_peer("localhost", 9090, Some(v4)), None);
        assert_eq!(autostart_peer("remote.example", 8080, Some(v4)), None);
        assert_eq!(
            autostart_peer("localhost", 8080, Some("192.0.2.55:8080".parse().unwrap())),
            None
        );
        assert_eq!(
            autostart_peer("localhost", 8080, Some("0.0.0.0:8080".parse().unwrap())),
            None
        );
    }

    #[test]
    fn server_url_parses_as_a_url() {
        for host in ["127.0.0.1", "0.0.0.0", "localhost", "::1", "[::1]", "::"] {
            let url = reqwest::Url::parse(&format!("{}/health", server_url(host, 8080)))
                .unwrap_or_else(|e| panic!("{host}: {e}"));
            assert_eq!(url.port(), Some(8080), "{host}");
        }
    }

    #[test]
    fn endpoint_keeps_the_configured_host() {
        assert_eq!(host_port("0.0.0.0", 8080), "0.0.0.0:8080");
        assert_eq!(host_port("::1", 8080), "[::1]:8080");
        assert_eq!(host_port("[::1]", 8080), "[::1]:8080");
        assert_eq!(bare_host("[::1]"), "::1");
        assert_eq!(bare_host("127.0.0.1"), "127.0.0.1");
    }

    #[test]
    fn decode_line_is_lossy_and_trims_the_line_ending() {
        assert_eq!(decode_line(b"hello\n"), "hello");
        assert_eq!(decode_line(b"hello\r\n"), "hello");
        assert_eq!(decode_line(b"no newline"), "no newline");
        assert_eq!(decode_line(b"\n"), "");
        // A token cut mid-character, as llama.cpp does with long metadata values.
        assert_eq!(decode_line(b"tok \xE2\x96\n"), "tok \u{FFFD}");
        assert_eq!(decode_line(b"\xFF\xFE ok\r\n"), "\u{FFFD}\u{FFFD} ok");
    }

    #[tokio::test]
    async fn reader_keeps_going_after_invalid_utf8() {
        let input: &[u8] = b"first\n\xFF\xFE bad\r\nlast";
        let mut lines = Vec::new();
        read_lines(input, |line| lines.push(line)).await;
        assert_eq!(lines, ["first", "\u{FFFD}\u{FFFD} bad", "last"]);
    }

    /// Every line `read_lines` gives for `input`.
    async fn lines_of(input: impl AsyncRead + Unpin) -> Vec<String> {
        let mut lines = Vec::new();
        read_lines(input, |line| lines.push(line)).await;
        lines
    }

    /// The line ion shows for a longer line whose kept head is `head`.
    fn cut(head: &str) -> String {
        format!("{head}{LOG_LINE_CUT_MARKER}")
    }

    /// The frontend checks that a cut line keeps its head's class with the
    /// marker in this file, so the two cannot drift apart.
    #[test]
    fn the_cut_marker_is_the_one_the_frontend_checks() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../golden/log-line-cut.json"
        )))
        .unwrap();
        assert_eq!(fixture["marker"], LOG_LINE_CUT_MARKER);
    }

    #[tokio::test]
    async fn a_long_unterminated_line_is_cut_and_the_next_line_arrives() {
        let mut input = vec![b'x'; 1 << 20];
        input.extend_from_slice(b"\nnext\r\nlast\n");
        let lines = lines_of(&input[..]).await;
        let head = "x".repeat(LOG_LINE_MAX_BYTES);
        assert_eq!(
            lines.len(),
            3,
            "one line each: {:?}",
            lines.iter().map(String::len).collect::<Vec<_>>()
        );
        assert_eq!(lines[0], cut(&head));
        assert_eq!(lines[1..], ["next", "last"]);
    }

    #[tokio::test]
    async fn an_unterminated_tail_at_eof_is_bounded() {
        let input = vec![b'y'; LOG_LINE_MAX_BYTES * 4];
        let lines = lines_of(&input[..]).await;
        assert_eq!(lines, [cut(&"y".repeat(LOG_LINE_MAX_BYTES))]);
    }

    /// A line of exactly the cap is kept whole, whichever way it ends and
    /// however its ending arrives; one byte more is cut.
    #[tokio::test]
    async fn a_line_exactly_at_the_cap_is_not_cut() {
        use tokio::io::AsyncReadExt;
        let full = "x".repeat(LOG_LINE_MAX_BYTES);
        let line = |end: &str| format!("{full}{end}after\n").into_bytes();
        for end in ["\n", "\r\n"] {
            assert_eq!(
                lines_of(&line(end)[..]).await,
                [full.as_str(), "after"],
                "{end:?}"
            );
        }
        // The CR and the LF reach the reader in separate reads.
        let head = format!("{full}\r").into_bytes();
        let split = (&head[..]).chain(&b"\nafter\n"[..]);
        assert_eq!(
            lines_of(split).await,
            [full.as_str(), "after"],
            "split CRLF"
        );
        // A CR that no LF follows is part of the line.
        let split = (&head[..]).chain(&b"y\nafter\n"[..]);
        assert_eq!(lines_of(split).await, [cut(&full), "after".into()]);
        // At EOF, as before: an exact tail and one with a CR are whole.
        assert_eq!(lines_of(full.as_bytes()).await, [full.as_str()]);
        assert_eq!(lines_of(&head[..]).await, [full.as_str()]);
        let over = format!("{full}z");
        assert_eq!(lines_of(over.as_bytes()).await, [cut(&full)]);
        let over = format!("{full}z\n");
        assert_eq!(lines_of(over.as_bytes()).await, [cut(&full)]);
    }

    /// A character that straddles the cap is left out whole, wherever the cap
    /// falls in it; invalid bytes there are decoded lossily, as elsewhere.
    #[tokio::test]
    async fn a_cut_never_splits_a_character() {
        for ch in ["\u{e9}", "\u{2580}", "\u{1F600}"] {
            for before in 0..=ch.len() {
                let prefix = "a".repeat(LOG_LINE_MAX_BYTES - before);
                let input = format!("{prefix}{ch}more\nnext\n");
                let head = if before == ch.len() {
                    format!("{prefix}{ch}")
                } else {
                    prefix
                };
                let what = format!("{ch} with {before} bytes before the cap");
                let lines = lines_of(input.as_bytes()).await;
                assert_eq!(lines, [cut(&head), "next".into()], "{what}");
            }
        }
        let mut input = vec![b'a'; LOG_LINE_MAX_BYTES - 2];
        input.extend_from_slice(&[0x80; 10]);
        input.extend_from_slice(b"\nnext\n");
        let head = format!("{}\u{FFFD}\u{FFFD}", "a".repeat(LOG_LINE_MAX_BYTES - 2));
        assert_eq!(lines_of(&input[..]).await, [cut(&head), "next".into()]);
    }

    /// A reader that hands over one byte per read.
    struct ByteByByte<'a>(&'a [u8]);

    impl AsyncRead for ByteByByte<'_> {
        fn poll_read(
            mut self: std::pin::Pin<&mut Self>,
            _: &mut std::task::Context<'_>,
            buf: &mut tokio::io::ReadBuf<'_>,
        ) -> std::task::Poll<io::Result<()>> {
            if let Some((&first, rest)) = self.0.split_first() {
                buf.put_slice(&[first]);
                self.0 = rest;
            }
            std::task::Poll::Ready(Ok(()))
        }
    }

    /// Lines come out the same whatever the reads look like: here every byte,
    /// a CR before its LF included, arrives in a read of its own.
    #[tokio::test]
    async fn lines_are_the_same_one_byte_per_read() {
        let full = "x".repeat(LOG_LINE_MAX_BYTES);
        let near = "a".repeat(LOG_LINE_MAX_BYTES - 1);
        let cases: [(String, Vec<String>); 7] = [
            (format!("{full}\nnext\n"), vec![full.clone(), "next".into()]),
            (
                format!("{full}\r\nnext\n"),
                vec![full.clone(), "next".into()],
            ),
            (
                format!("{full}\ry\nnext\n"),
                vec![cut(&full), "next".into()],
            ),
            (format!("{full}zz\nnext\n"), vec![cut(&full), "next".into()]),
            (
                format!("{near}\u{2580}more\nnext\n"),
                vec![cut(&near), "next".into()],
            ),
            (format!("{full}\r"), vec![full.clone()]),
            (format!("{full}{full}"), vec![cut(&full)]),
        ];
        for (input, expected) in cases {
            let lines = lines_of(ByteByByte(input.as_bytes())).await;
            assert_eq!(lines, expected, "{} bytes in", input.len());
            assert_eq!(lines, lines_of(input.as_bytes()).await);
        }
    }

    /// The head of a line longer than the cap reaches the sink as soon as the
    /// cap is passed, once, while the reader keeps taking the rest of the line
    /// from the pipe, so the engine never blocks on a full pipe.
    #[tokio::test]
    async fn a_cut_line_arrives_before_its_newline_and_the_pipe_keeps_draining() {
        use tokio::io::AsyncWriteExt;
        let (_root_dir, root) = crate::paths::root_tests::temp_root("a_cut_line_arrives_early");
        let state = AppState::with_data_root(crate::launch_policy::Extensions::none(), root);
        let recorder = Arc::new(crate::events::RecordingSink::default());
        let (mut engine, reader) = tokio::io::duplex(64 * 1024);
        spawn_log_reader(recorder.clone(), state.clone(), 4, "stderr", reader);
        let messages = |events: Vec<IonEvent>| -> Vec<serde_json::Value> {
            events
                .iter()
                .map(|event| serde_json::to_value(event).unwrap())
                .collect()
        };
        tokio::time::timeout(
            Duration::from_secs(5),
            engine.write_all(&vec![b'x'; 1 << 20]),
        )
        .await
        .expect("the reader drains the pipe while the line goes on")
        .unwrap();
        let mut seen = Vec::new();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while seen.is_empty() && tokio::time::Instant::now() < deadline {
            seen.extend(messages(recorder.take()));
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        seen.extend(messages(recorder.take()));
        let head = cut(&"x".repeat(LOG_LINE_MAX_BYTES));
        assert_eq!(seen.len(), 1, "one line before the newline");
        assert_eq!(seen[0]["message"], serde_json::json!(head));
        engine.write_all(b"\nok\n").await.unwrap();
        drop(engine);
        let mut seen = Vec::new();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while seen.is_empty() && tokio::time::Instant::now() < deadline {
            seen.extend(messages(recorder.take()));
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(seen.len(), 1, "{seen:?}");
        assert_eq!(
            (
                &seen[0]["message"],
                &seen[0]["server_id"],
                &seen[0]["stream"]
            ),
            (
                &serde_json::json!("ok"),
                &serde_json::json!(4),
                &serde_json::json!("stderr")
            )
        );
    }

    /// Engine output reaches the sink as `server://log` lines that carry
    /// their server's id as `server_id`.
    #[tokio::test]
    async fn engine_output_lines_carry_the_server_id() {
        use tokio::io::AsyncWriteExt;
        let (_root_dir, root) =
            crate::paths::root_tests::temp_root("engine_output_lines_carry_the_server_id");
        let state = AppState::with_data_root(crate::launch_policy::Extensions::none(), root);
        let recorder = Arc::new(crate::events::RecordingSink::default());
        let (mut engine, reader) = tokio::io::duplex(256);
        spawn_log_reader(recorder.clone(), state.clone(), 3, "stderr", reader);
        engine
            .write_all(b"first line\nsecond line\n")
            .await
            .unwrap();
        drop(engine);
        let mut events = Vec::new();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while events.len() < 2 && tokio::time::Instant::now() < deadline {
            events.extend(recorder.take());
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let lines: Vec<serde_json::Value> = events
            .iter()
            .map(|event| {
                assert_eq!(event.name(), "server://log");
                serde_json::to_value(event).unwrap()
            })
            .collect();
        assert_eq!(lines.len(), 2, "both lines arrived: {lines:?}");
        for (line, message) in lines.iter().zip(["first line", "second line"]) {
            assert_eq!(
                (&line["message"], &line["id"], &line["stream"]),
                (
                    &serde_json::json!(message),
                    &serde_json::json!(3),
                    &serde_json::json!("stderr")
                )
            );
            assert_eq!(line["server_id"], 3, "{line}");
        }
    }

    #[test]
    fn an_exit_logs_how_it_ended_and_who_stopped_it() {
        let exit = |stop_reason| ExitEvent {
            id: 1,
            code: Some(0),
            signal: None,
            message: "exited with code 0".into(),
            stop_reason,
        };
        assert_eq!(
            exit_lines(&exit(None)),
            ["server process exited with code 0"]
        );
        let ion = StopReason {
            source: Some("ion".into()),
            ..StopReason::new("The engine cannot serve.")
        };
        assert_eq!(
            exit_lines(&exit(Some(ion))),
            [
                "server process exited with code 0",
                "stopped by ion: The engine cannot serve."
            ]
        );
        let provider = StopReason {
            source: Some("example.watch".into()),
            ..StopReason::new("Example stop.")
        };
        assert_eq!(
            exit_lines(&exit(Some(provider)))[1],
            "stopped by a launch policy extension: Example stop."
        );
    }

    #[test]
    fn describe_exit_reports_codes_and_signals() {
        assert_eq!(
            describe_exit(Some(0), None, false, false),
            "exited with code 0"
        );
        assert_eq!(
            describe_exit(Some(1), None, true, false),
            "exited with code 1"
        );
        assert_eq!(describe_exit(None, None, false, false), "exited");
        assert_eq!(
            describe_exit(None, Some(9), false, false),
            "killed by signal 9 (SIGKILL), possibly the kernel OOM killer"
        );
        assert_eq!(
            describe_exit(None, Some(9), true, true),
            "stopped by signal 9 (SIGKILL) after SIGTERM did not stop it"
        );
        assert_eq!(
            describe_exit(None, Some(15), true, false),
            "stopped by signal 15 (SIGTERM)"
        );
        assert_eq!(
            describe_exit(None, Some(11), false, false),
            "killed by signal 11 (SIGSEGV)"
        );
        assert_eq!(
            describe_exit(None, Some(SIGBUS), false, false),
            format!("killed by signal {SIGBUS} (SIGBUS)")
        );
        assert_eq!(
            describe_exit(None, Some(64), false, false),
            "killed by signal 64"
        );
    }

    #[test]
    fn port_message_names_the_address_without_guessing_the_holder() {
        let msg = port_in_use_message("::1", 8080);
        assert!(
            msg.starts_with(
                "[::1]:8080 is already in use by another program. Stop that program or choose another port."
            ),
            "{msg}"
        );
        if cfg!(any(windows, target_os = "linux", target_os = "macos")) {
            assert!(msg.contains("If it is ion's own auto-start"), "{msg}");
            assert!(msg.contains("stop it in Settings."), "{msg}");
        }
        if cfg!(target_os = "linux") {
            assert!(msg.contains("ion-llm.service"), "{msg}");
            assert!(msg.contains("llama-server.service"), "{msg}");
        }
    }

    #[tokio::test]
    async fn port_check_refuses_a_port_with_a_listener() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let err = ensure_port_free("127.0.0.1", port)
            .await
            .unwrap_err()
            .to_string();
        assert!(
            err.contains(&format!("127.0.0.1:{port} is already in use")),
            "{err}"
        );
    }

    #[tokio::test]
    async fn port_check_refuses_a_port_that_is_bound_but_not_listening() {
        // A child another test forked meanwhile would keep `holder` bound
        // after the drop below until it execs.
        let _no_forks = FORKS.write().await;
        let holder = TcpSocket::new_v4().unwrap();
        holder.bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let port = holder.local_addr().unwrap().port();
        // Nothing accepts there, so only the bind test can tell it is taken.
        let connect = tokio::net::TcpStream::connect(("127.0.0.1", port));
        assert!(!matches!(
            tokio::time::timeout(PORT_PROBE_TIMEOUT, connect).await,
            Ok(Ok(_))
        ));
        assert_eq!(port_state("127.0.0.1", port).await, PortState::InUse);
        drop(holder);
        assert_eq!(port_state("127.0.0.1", port).await, PortState::Free);
    }

    #[test]
    fn a_denied_bind_is_a_reserved_port_only_on_windows() {
        use io::ErrorKind::*;
        assert_eq!(probe_of(PermissionDenied, true), BindProbe::Reserved);
        assert_eq!(probe_of(PermissionDenied, false), BindProbe::Unknown);
        for windows in [true, false] {
            assert_eq!(probe_of(AddrInUse, windows), BindProbe::InUse);
            assert_eq!(probe_of(AddrNotAvailable, windows), BindProbe::NotHere);
            assert_eq!(probe_of(ConnectionRefused, windows), BindProbe::Unknown);
        }
    }

    #[test]
    fn the_reserved_port_message_names_the_netsh_command() {
        let text = port_reserved_message("127.0.0.1", 13508);
        assert!(text.contains("127.0.0.1:13508"), "{text}");
        assert!(text.contains("Choose another port"), "{text}");
        assert!(
            text.contains("netsh int ipv4 show excludedportrange protocol=tcp"),
            "{text}"
        );
        let v6 = port_reserved_message("::1", 13508);
        assert!(v6.contains("[::1]:13508"), "{v6}");
        assert!(v6.contains("netsh int ipv6 show excludedportrange"), "{v6}");
    }

    /// Run by hand on Windows with a port inside one of the ranges
    /// `netsh int ipv4 show excludedportrange protocol=tcp` lists, not marked
    /// as administered, that nothing listens on (a one-port exclusion is often
    /// a port Windows itself serves): `ION_RESERVED_PORT=49200 cargo test -p
    /// ion-llm-core a_port_windows_reserves -- --ignored`.
    #[cfg(windows)]
    #[tokio::test]
    #[ignore = "needs a port in one of this computer's excluded ranges"]
    async fn a_port_windows_reserves_is_refused_with_the_netsh_command() {
        let port: u16 = std::env::var("ION_RESERVED_PORT").unwrap().parse().unwrap();
        assert_eq!(bind_probe("127.0.0.1", port).await, BindProbe::Reserved);
        assert_eq!(port_state("127.0.0.1", port).await, PortState::Reserved);
        let err = ensure_port_free("127.0.0.1", port).await.unwrap_err();
        assert!(err.to_string().contains("netsh"), "{err}");
    }

    #[tokio::test]
    async fn the_bind_probe_tells_a_taken_port_from_an_address_not_on_this_computer() {
        // A child another test forked meanwhile would keep `listener` bound after the drop.
        let _no_forks = FORKS.write().await;
        let port = on_a_free_port(async |port| {
            let listener = std::net::TcpListener::bind(("127.0.0.1", port)).ok()?;
            assert_eq!(bind_probe("127.0.0.1", port).await, BindProbe::InUse);
            drop(listener);
            match bind_probe("127.0.0.1", port).await {
                BindProbe::InUse => None,
                free => {
                    assert_eq!(free, BindProbe::Free);
                    Some(port)
                }
            }
        })
        .await;
        // 192.0.2.0/24 is TEST-NET-1 (RFC 5737): no computer has it.
        assert_eq!(bind_probe("192.0.2.1", port).await, BindProbe::NotHere);
    }

    #[tokio::test]
    async fn a_last_used_record_that_hangs_is_logged_at_its_deadline() {
        assert_eq!(LAST_USED_DEADLINE, Duration::from_secs(2));
        const PREFIX: &str = "[ion] Could not record the last started configuration: ";
        let (release, parked) = std::sync::mpsc::channel::<()>();
        let asked = std::time::Instant::now();
        let line = record_failure(
            "the last started configuration",
            Duration::from_millis(100),
            move || {
                let _ = parked.recv();
                Ok(())
            },
        )
        .await;
        assert!(
            asked.elapsed() < Duration::from_secs(2),
            "the deadline returns: {:?}",
            asked.elapsed()
        );
        // The runtime waits for its blocking threads when the test ends.
        release.send(()).unwrap();
        let line = line.expect("a timed-out record is logged");
        assert!(
            line.starts_with(PREFIX) && line.contains("did not answer"),
            "{line}"
        );
        assert_eq!(
            record_failure("the last started configuration", LAST_USED_DEADLINE, || Ok(
                ()
            ))
            .await,
            None,
            "a written record logs nothing"
        );
        let failed = record_failure("the last started configuration", LAST_USED_DEADLINE, || {
            Err(IonError::internal("cannot write\nforged".into()))
        })
        .await
        .unwrap();
        assert!(
            failed.starts_with(&format!("{PREFIX}cannot write")) && !failed.contains('\n'),
            "{failed}"
        );
        // The log line is read by a person: a Windows path keeps its single backslashes.
        let path = record_failure("the last started configuration", LAST_USED_DEADLINE, || {
            Err(IonError::internal(r"cannot write D:\h\presets.json".into()))
        })
        .await
        .unwrap();
        assert_eq!(path, format!(r"{PREFIX}cannot write D:\h\presets.json"));
    }

    #[tokio::test]
    async fn port_check_accepts_a_free_port() {
        let _no_forks = FORKS.write().await;
        on_a_free_port(async |port| {
            let taken = IonError::conflict(port_in_use_message("127.0.0.1", port));
            match ensure_port_free("127.0.0.1", port).await {
                Ok(()) => Some(()),
                Err(error) if error.to_string() == taken.to_string() => None,
                Err(error) => panic!("{error}"),
            }
        })
        .await;
    }

    fn running_slot() -> (
        Mutex<ServerSlot>,
        mpsc::UnboundedReceiver<StopMode>,
        watch::Sender<bool>,
    ) {
        let (kill_tx, kill_rx) = mpsc::unbounded_channel();
        let (exited_tx, exited) = watch::channel(false);
        let config: ServerConfig = serde_json::from_value(
            serde_json::json!({"model_path": "/m/x.gguf", "host": "127.0.0.1", "port": 8080}),
        )
        .unwrap();
        let record =
            crate::engine::launch::assemble(&crate::engine::launch::test_resolved()).record;
        let slot = ServerSlot {
            last_id: 7,
            next_generation: 0,
            current: Some(ServerHandle {
                id: 7,
                pid: Some(4242),
                windows_creation_time: None,
                #[cfg(target_os = "linux")]
                process_pin: None,
                config,
                launch: Some(Arc::new(record)),
                model_files: Vec::new(),
                phase: ServerPhase::Ready,
                stop_error: None,
                kill_tx: Some(kill_tx),
                stop_requested: false,
                stop_reason: None,
                exited,
                readiness: Default::default(),
            }),
            last_stop: None,
        };
        (Mutex::new(slot), kill_rx, exited_tx)
    }

    #[tokio::test]
    async fn a_restart_preview_reads_the_running_server_and_changes_nothing() {
        let (_root_dir, root) = crate::paths::root_tests::temp_root(
            "a_restart_preview_reads_the_running_server_and_changes_nothing",
        );
        let (slot, mut kill_rx, _exited) = running_slot();
        let before = serde_json::to_value(slot.lock().await.snapshot()).unwrap();
        let config = slot.lock().await.current.as_ref().unwrap().config.clone();
        let ext = crate::launch_policy::Extensions::none().without_machine_policy();
        for replacing in [true, false] {
            // ion's own server holds 8080, so the port is not probed.
            let check = check_launch_in(
                &ext,
                &root,
                &slot,
                &fine_setup(),
                &no_sign_in(),
                config.clone(),
                replacing,
            )
            .await
            .unwrap();
            // With no provider nothing is resolved: free ion shows nothing new.
            assert_eq!(
                serde_json::to_value(&check).unwrap(),
                serde_json::json!({"outcome": "admit", "transient": false, "blocks_save": false, "headline": "", "findings": [], "actions": [], "working": [], "applied": []})
            );
        }
        let guard = slot.lock().await;
        assert_eq!(
            serde_json::to_value(guard.snapshot()).unwrap(),
            before,
            "the running server is untouched"
        );
        let handle = guard.current.as_ref().unwrap();
        assert!(handle.kill_tx.is_some() && handle.phase == ServerPhase::Ready);
        assert!(
            matches!(kill_rx.try_recv(), Err(mpsc::error::TryRecvError::Empty)),
            "no stop was requested"
        );
        assert_eq!(
            guard.replaced().map(|server| server.server_id),
            Some(7),
            "a restart would replace the running server"
        );
    }

    fn fine_setup() -> setup::Setup {
        setup::Setup::new(setup::SetupReads::fine())
    }
    fn config_on(host: &str, port: u16) -> ServerConfig {
        serde_json::from_value(
            serde_json::json!({"model_path": "/ion-llm-test/x.gguf", "host": host, "port": port}),
        )
        .unwrap()
    }
    fn setup_limit(check: &LaunchCheck) -> Option<&str> {
        check
            .decision
            .findings
            .first()
            .and_then(|f| f.limit.as_deref())
    }
    /// Whether `check` stops at the port: something holds it.
    fn reports_the_port_taken(check: &LaunchCheck) -> bool {
        check
            .decision
            .findings
            .first()
            .is_some_and(|finding| finding.field == "port")
    }
    fn free_port() -> u16 {
        std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    }

    /// The most ports `on_a_free_port` tries.
    const FREE_PORT_ATTEMPTS: usize = 20;

    /// Runs `attempt` on a port that was free a moment ago, until one attempt
    /// finds it still free. The attempt gives None only when it finds the
    /// port taken: its check reports so, or it cannot bind the port itself.
    /// Another test or program can take a released port before the check, so
    /// a taken port is retried with another one, `FREE_PORT_ATTEMPTS` times
    /// at most: a check that reports every port taken still fails.
    pub(super) async fn on_a_free_port<T>(attempt: impl AsyncFnMut(u16) -> Option<T>) -> T {
        match free_port_within(FREE_PORT_ATTEMPTS, attempt).await {
            Some(done) => done,
            None => panic!("each of {FREE_PORT_ATTEMPTS} free ports was reported taken"),
        }
    }

    async fn free_port_within<T>(
        attempts: usize,
        mut attempt: impl AsyncFnMut(u16) -> Option<T>,
    ) -> Option<T> {
        for _ in 0..attempts {
            if let Some(done) = attempt(free_port()).await {
                return Some(done);
            }
        }
        None
    }

    #[tokio::test]
    async fn on_a_free_port_retries_until_one_attempt_is_free() {
        let _no_forks = FORKS.write().await;
        // The first port is taken before its check, as another test may take it.
        let (mut tried, mut held) = (Vec::new(), None);
        let port = on_a_free_port(async |port| {
            tried.push(port);
            if tried.len() == 1 {
                held = std::net::TcpListener::bind(("127.0.0.1", port)).ok();
            }
            (bind_probe("127.0.0.1", port).await == BindProbe::Free).then_some(port)
        })
        .await;
        assert!(tried.len() >= 2, "{tried:?}");
        assert_eq!(tried.last(), Some(&port));
        assert_ne!(port, tried[0]);
        drop(held);
        // A check that reports every port taken fails after the last attempt.
        let mut attempts = 0;
        let never = free_port_within(FREE_PORT_ATTEMPTS, async |_| {
            attempts += 1;
            None::<()>
        })
        .await;
        assert_eq!((never, attempts), (None, FREE_PORT_ATTEMPTS));
    }

    #[tokio::test]
    async fn free_ion_checks_the_setup_and_admits_a_clean_one() {
        let (_root_dir, root) =
            crate::paths::root_tests::temp_root("free_ion_checks_the_setup_and_admits_a_clean_one");
        let _no_forks = FORKS.write().await;
        let ext = crate::launch_policy::Extensions::none().without_machine_policy();
        let slot = Mutex::new(ServerSlot::default());
        let missing = setup::Setup::new(setup::SetupReads {
            engine: |_, _| {
                Ok(Some(setup::Problem::Engine {
                    field: "engine",
                    text: "llama-server not found.".into(),
                }))
            },
            ..setup::SetupReads::fine()
        });
        // The port step comes before the engine step: both checks need the
        // port still free.
        let check = on_a_free_port(async |port| {
            let clean = check_launch_in(
                &ext,
                &root,
                &slot,
                &fine_setup(),
                &no_sign_in(),
                config_on("127.0.0.1", port),
                false,
            )
            .await
            .unwrap();
            if reports_the_port_taken(&clean) {
                return None;
            }
            assert_eq!(clean.decision, Decision::admit());
            let check = check_launch_in(
                &ext,
                &root,
                &slot,
                &missing,
                &no_sign_in(),
                config_on("127.0.0.1", port),
                false,
            )
            .await
            .unwrap();
            (!reports_the_port_taken(&check)).then_some(check)
        })
        .await;
        assert!(
            check.decision.is_refusal() && !check.decision.transient && !check.decision.blocks_save
        );
        assert_eq!(setup_limit(&check), Some(crate::launch_policy::LIMIT_SETUP));
        assert_eq!(check.decision.findings[0].text, "llama-server not found.");
        assert!(check.applied.is_empty() && check.launch.is_none());
    }

    /// A check says what a start would ask about, and asks nothing itself.
    #[cfg(not(target_os = "macos"))]
    #[tokio::test]
    async fn a_check_carries_the_question_until_the_setup_has_the_answer() {
        let (root_dir, root) = crate::paths::root_tests::temp_root("check-options");
        let _no_forks = FORKS.write().await;
        let ext = crate::launch_policy::Extensions::none().without_machine_policy();
        let slot = Mutex::new(ServerSlot::default());
        let check = async |extra: &str| {
            on_a_free_port(async |port| {
                let mut config = config_on("0.0.0.0", port);
                config.extra_args = Some(extra.into());
                config.preset_id = Some("fixture".into());
                let checked = check_launch_in(
                    &ext,
                    &root,
                    &slot,
                    &fine_setup(),
                    &no_sign_in(),
                    config,
                    false,
                )
                .await
                .unwrap();
                (!reports_the_port_taken(&checked)).then_some(checked)
            })
            .await
        };
        assert_eq!(check("--temp 1").await.question, None);
        let tools = "--tools get_datetime";
        let asked = check(tools).await;
        assert!(!asked.decision.is_refusal());
        let question = asked.question.expect("no question");
        assert!(question.network && question.options[0].option == "--tools");
        let store = serde_json::json!({ "default_id": null, "presets": [{
            "id": "fixture", "name": "Fixture", "model_path": "x", "host": "0.0.0.0",
            "port": 8080, "created_at": 0, "options_confirmed": {
                "confirmed_at": "2026-01-02T03:04:05Z", "host": "0.0.0.0",
                "grants": ["--tools=get_datetime", "--tools-runtime="],
            },
        }]});
        let config_dir = root.config_dir().unwrap();
        std::fs::create_dir_all(&config_dir).unwrap();
        std::fs::write(config_dir.join("presets.json"), store.to_string()).unwrap();
        assert_eq!(check(tools).await.question, None);
        assert!(check("--tools all").await.question.is_some());
        let unreadable = check("--mcp-servers-config /ion-llm-test/no-such.json").await;
        assert!(unreadable.decision.is_refusal() && unreadable.question.is_none());
        // What Settings turn on and the setup switches off again asks nothing.
        let engine = crate::engine::llamacpp::plant_b12110(root_dir.path());
        let settings = serde_json::json!({ "llama_server_path": engine, "extra_args": "--agent" });
        std::fs::write(config_dir.join("settings.json"), settings.to_string()).unwrap();
        assert_eq!(check("--metrics --no-agent").await.question, None);
        assert!(check("--metrics").await.question.is_some());
    }

    struct Counts(Arc<std::sync::atomic::AtomicUsize>);
    impl crate::launch_policy::Provider for Counts {
        fn extension_id(&self) -> &str {
            "example.counts"
        }
        fn surface_version(&self) -> u32 {
            3
        }
    }
    impl crate::launch_policy::Admission for Counts {
        fn decide(&self, _: &crate::launch_policy::LaunchView) -> Decision {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Decision::admit()
        }
    }

    #[tokio::test]
    async fn a_setup_problem_refuses_before_any_provider_is_asked() {
        let (_root_dir, root) = crate::paths::root_tests::temp_root(
            "a_setup_problem_refuses_before_any_provider_is_asked",
        );
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let ext = crate::launch_policy::Extensions::none()
            .without_machine_policy()
            .with_admission(Arc::new(Counts(calls.clone())));
        let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = taken.local_addr().unwrap().port();
        let check = check_launch_in(
            &ext,
            &root,
            &Mutex::new(ServerSlot::default()),
            &fine_setup(),
            &no_sign_in(),
            config_on("127.0.0.1", port),
            false,
        )
        .await
        .unwrap();
        assert_eq!(check.decision.findings[0].field, "port");
        assert_eq!(
            check.decision.findings[0].value.as_deref(),
            Some(format!("127.0.0.1:{port}").as_str())
        );
        assert_eq!(setup_limit(&check), Some(crate::launch_policy::LIMIT_SETUP));
        assert_eq!(
            calls.load(std::sync::atomic::Ordering::SeqCst),
            0,
            "no provider is asked about a launch that cannot start"
        );
    }

    #[tokio::test]
    async fn the_port_of_ions_own_server_is_never_a_setup_problem() {
        let (_root_dir, root) = crate::paths::root_tests::temp_root(
            "the_port_of_ions_own_server_is_never_a_setup_problem",
        );
        let ext = crate::launch_policy::Extensions::none().without_machine_policy();
        let held = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = held.local_addr().unwrap().port();
        let (slot, _kill, _exited) = running_slot();
        slot.lock().await.current.as_mut().unwrap().config.port = port;
        for replacing in [true, false] {
            let check = check_launch_in(
                &ext,
                &root,
                &slot,
                &fine_setup(),
                &no_sign_in(),
                config_on("127.0.0.1", port),
                replacing,
            )
            .await
            .unwrap();
            assert_eq!(check.decision, Decision::admit(), "replacing {replacing}");
        }
        let other = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = other.local_addr().unwrap().port();
        let check = check_launch_in(
            &ext,
            &root,
            &slot,
            &fine_setup(),
            &no_sign_in(),
            config_on("127.0.0.1", port),
            true,
        )
        .await
        .unwrap();
        assert_eq!(
            setup_limit(&check),
            Some(crate::launch_policy::LIMIT_SETUP),
            "another program's port still is"
        );
    }

    #[tokio::test]
    async fn setup_checks_report_the_first_problem_a_start_would_meet() {
        let (_root_dir, root) = crate::paths::root_tests::temp_root(
            "setup_checks_report_the_first_problem_a_start_would_meet",
        );
        let _no_forks = FORKS.write().await;
        let ext = crate::launch_policy::Extensions::none().without_machine_policy();
        let slot = Mutex::new(ServerSlot::default());
        let key: fn(&DataRoot, &ServerConfig) -> IonResult<Option<setup::Problem>> = |_, _| {
            Ok(Some(setup::Problem::Key {
                field: "extra_args",
                text: "key".into(),
            }))
        };
        let engine: fn(&DataRoot, &ServerConfig) -> IonResult<Option<setup::Problem>> = |_, _| {
            Ok(Some(setup::Problem::Engine {
                field: "engine",
                text: "engine".into(),
            }))
        };
        let text = |check: LaunchCheck| check.decision.findings[0].text.clone();
        let both = setup::Setup::new(setup::SetupReads {
            remote_key: key,
            engine,
        });
        let engine_only = setup::Setup::new(setup::SetupReads {
            engine,
            ..setup::SetupReads::fine()
        });
        on_a_free_port(async |port| {
            let taken = std::net::TcpListener::bind(("127.0.0.1", port)).ok()?;
            assert_eq!(
                text(
                    check_launch_in(
                        &ext,
                        &root,
                        &slot,
                        &both,
                        &no_sign_in(),
                        config_on("127.0.0.1", port),
                        false
                    )
                    .await
                    .unwrap()
                ),
                "key"
            );
            let check = check_launch_in(
                &ext,
                &root,
                &slot,
                &engine_only,
                &no_sign_in(),
                config_on("127.0.0.1", port),
                false,
            )
            .await
            .unwrap();
            assert_eq!(
                check.decision.findings[0].field, "port",
                "the port comes before the engine"
            );
            drop(taken);
            let after = setup::Setup::new(setup::SetupReads {
                engine,
                ..setup::SetupReads::fine()
            });
            let check = check_launch_in(
                &ext,
                &root,
                &slot,
                &after,
                &no_sign_in(),
                config_on("127.0.0.1", port),
                false,
            )
            .await
            .unwrap();
            if reports_the_port_taken(&check) {
                return None;
            }
            assert_eq!(text(check), "engine");
            Some(())
        })
        .await;
        let unsplittable = setup::Setup::new(setup::SetupReads {
            engine: |_, _| {
                Err(IonError::validation(
                    "Extra arguments in Settings have an unclosed quote.".into(),
                ))
            },
            ..setup::SetupReads::fine()
        });
        let split = on_a_free_port(async |port| {
            match check_launch_in(
                &ext,
                &root,
                &slot,
                &unsplittable,
                &no_sign_in(),
                config_on("127.0.0.1", port),
                false,
            )
            .await
            {
                Ok(check) if reports_the_port_taken(&check) => None,
                other => Some(other),
            }
        })
        .await;
        assert!(split.is_err(), "a configuration error stays an error");
        let remote = on_a_free_port(async |port| {
            let check = check_launch_in(
                &ext,
                &root,
                &slot,
                &fine_setup(),
                &no_sign_in(),
                config_on("0.0.0.0", port),
                false,
            )
            .await
            .unwrap();
            (!reports_the_port_taken(&check)).then_some(check)
        })
        .await;
        assert_eq!(
            remote.decision.is_refusal(),
            cfg!(target_os = "macos"),
            "MLX serves only on loopback"
        );
        // 192.0.2.0/24 is TEST-NET-1 (RFC 5737): no computer has it. On macOS
        // the loopback-only rule refuses it first, on the same field.
        let away = check_launch_in(
            &ext,
            &root,
            &slot,
            &fine_setup(),
            &no_sign_in(),
            config_on("192.0.2.1", free_port()),
            false,
        )
        .await
        .unwrap();
        assert_eq!(setup_limit(&away), Some(crate::launch_policy::LIMIT_SETUP));
        let finding = &away.decision.findings[0];
        assert_eq!(
            (finding.field.as_str(), finding.value.as_deref()),
            ("host", Some("192.0.2.1"))
        );
        #[cfg(not(target_os = "macos"))]
        assert!(
            finding.text.starts_with("192.0.2.1:")
                && finding.text.contains("is not an address of this computer"),
            "{}",
            finding.text
        );
    }

    fn signed_in(port: u16) -> sign_in::SignIn {
        sign_in::SignIn::known(Some(sign_in::SignInEngine {
            host: "127.0.0.1".into(),
            port,
            pid: 40,
            windows_creation_time: Some(7),
            preset_id: "p1".into(),
        }))
    }
    fn no_sign_in() -> sign_in::SignIn {
        sign_in::SignIn::known(None)
    }

    // Free ion admits once the setup checks pass and resolves no engine, so these
    // checks read no Settings and need no engine program on the test machine.
    #[tokio::test]
    async fn a_replacing_check_with_an_empty_slot_skips_only_the_sign_in_engines_address() {
        let (_root_dir, root) = crate::paths::root_tests::temp_root(
            "a_replacing_check_with_an_empty_slot_skips_only_the_sign_in_engines_address",
        );
        let _no_forks = FORKS.write().await;
        let ext = crate::launch_policy::Extensions::none().without_machine_policy();
        let slot = Mutex::new(ServerSlot::default());
        let held = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = held.local_addr().unwrap().port();
        let limit = crate::launch_policy::LIMIT_SETUP;
        let switch = check_launch_in(
            &ext,
            &root,
            &slot,
            &fine_setup(),
            &signed_in(port),
            config_on("127.0.0.1", port),
            true,
        )
        .await
        .unwrap();
        assert_eq!(
            switch.decision,
            Decision::admit(),
            "the sign-in engine's port is no setup problem for a switch"
        );
        let plain = check_launch_in(
            &ext,
            &root,
            &slot,
            &fine_setup(),
            &signed_in(port),
            config_on("127.0.0.1", port),
            false,
        )
        .await
        .unwrap();
        assert_eq!(
            setup_limit(&plain),
            Some(limit),
            "a plain Start there would fail"
        );
        let unknown = check_launch_in(
            &ext,
            &root,
            &slot,
            &fine_setup(),
            &no_sign_in(),
            config_on("127.0.0.1", port),
            true,
        )
        .await
        .unwrap();
        assert_eq!(
            setup_limit(&unknown),
            Some(limit),
            "a holder ion does not recognise stays a setup problem"
        );
        let unreadable = check_launch_in(
            &ext,
            &root,
            &slot,
            &fine_setup(),
            &sign_in::SignIn::unreadable(),
            config_on("127.0.0.1", port),
            true,
        )
        .await
        .unwrap();
        assert_eq!(
            setup_limit(&unreadable),
            Some(limit),
            "a sign-in server ion cannot read is no switch target"
        );
        let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let elsewhere = check_launch_in(
            &ext,
            &root,
            &slot,
            &fine_setup(),
            &signed_in(port),
            config_on("127.0.0.1", taken.local_addr().unwrap().port()),
            true,
        )
        .await
        .unwrap();
        assert_eq!(
            setup_limit(&elsewhere),
            Some(limit),
            "another program's port still is"
        );
        // ion's own server is on 8080: a switch stops that server, not the sign-in engine.
        let (own, _kill, _exited) = running_slot();
        let beside_own = check_launch_in(
            &ext,
            &root,
            &own,
            &fine_setup(),
            &signed_in(port),
            config_on("127.0.0.1", port),
            true,
        )
        .await
        .unwrap();
        assert_eq!(
            setup_limit(&beside_own),
            Some(limit),
            "with ion's own server in its slot, the sign-in engine's port stays a setup problem"
        );
        // 127.0.0.2 is a loopback address on Windows and Linux; macOS has only 127.0.0.1 unless configured.
        #[cfg(not(target_os = "macos"))]
        {
            let beside = std::net::TcpListener::bind(("127.0.0.2", port)).unwrap();
            let other_address = check_launch_in(
                &ext,
                &root,
                &slot,
                &fine_setup(),
                &signed_in(port),
                config_on("127.0.0.2", port),
                true,
            )
            .await
            .unwrap();
            assert_eq!(
                setup_limit(&other_address),
                Some(limit),
                "the same port on another address is not the sign-in engine's"
            );
            drop(beside);
        }
    }

    #[tokio::test]
    async fn home_sees_and_stops_the_sign_in_server_only_while_ions_own_slot_is_empty() {
        let empty = Mutex::new(ServerSlot::default());
        assert_eq!(
            sign_in_server_in(&empty, &signed_in(8080)).await.unwrap(),
            Some(SignInServer {
                endpoint: "127.0.0.1:8080".into(),
                preset_id: "p1".into(),
                since: "7".into()
            }),
            "the endpoint, the bound preset and the creation time in decimal ticks; no process id",
        );
        assert_eq!(
            sign_in_server_in(&empty, &no_sign_in()).await.unwrap(),
            None
        );
        assert!(
            sign_in_server_in(&empty, &sign_in::SignIn::unreadable())
                .await
                .is_err(),
            "an unread sign-in server is an error, never null"
        );
        let (own, _kill, _exited) = running_slot();
        assert_eq!(
            sign_in_server_in(&own, &signed_in(8080)).await.unwrap(),
            None,
            "always null while ion's own server is in its slot"
        );
        let refused = stop_sign_in_server_in(&own, &signed_in(8080), no_stop)
            .await
            .unwrap_err();
        assert_eq!(
            refused.detail(),
            "ion's own server is running. Stop it with Stop instead."
        );
        let stopped = std::cell::Cell::new(false);
        stop_sign_in_server_in(&empty, &signed_in(8080), |_| {
            stopped.set(true);
            std::future::ready(Ok(()))
        })
        .await
        .unwrap();
        assert!(stopped.get(), "with an empty slot the stop ends the task");
    }

    /// A stop no test may reach: the real one ends this computer's task.
    async fn no_stop(_: &sign_in::SignIn) -> IonResult<()> {
        panic!("a refused stop never ends the sign-in task")
    }

    #[tokio::test]
    async fn a_switch_replaces_ions_own_server_first_then_the_sign_in_engine() {
        let engine = sign_in::SignInEngine {
            host: "127.0.0.1".into(),
            port: 8080,
            pid: 40,
            windows_creation_time: Some(7),
            preset_id: "p1".into(),
        };
        let ids =
            |r: Option<ReplacedServer>| r.map(|r| (r.server_id, r.pid, r.windows_creation_time));
        let to_sign_in = replacement(None, Some(&engine));
        assert!(
            to_sign_in.as_ref().is_some_and(|r| r.record.is_none()),
            "no launch record for the sign-in engine"
        );
        assert_eq!(
            ids(to_sign_in),
            Some((sign_in::SIGN_IN_SERVER_ID, Some(40), Some(7)))
        );
        assert_eq!(
            ids(replacement(None, None)),
            None,
            "with neither, a replacing check is a plain live check"
        );
        let (slot, _kill, _exited) = running_slot();
        let own = slot.lock().await.replaced();
        assert_eq!(
            ids(replacement(own, Some(&engine))),
            Some((7, Some(4242), None)),
            "ion's own slot server is the one a switch replaces"
        );
    }

    #[tokio::test]
    async fn the_recheck_key_follows_the_engine_and_stays_put_without_providers() {
        let none = crate::launch_policy::Extensions::none().without_machine_policy();
        let reads = Arc::new(EngineReads::default());
        let soon = || tokio::time::Instant::now() + pipeline::TOKEN_TIMEOUT;
        let read = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let seen = read.clone();
        let free = launch_recheck_by(
            &none,
            &reads,
            move || {
                seen.store(true, std::sync::atomic::Ordering::SeqCst);
                Some("x".into())
            },
            soon(),
        )
        .await;
        assert_eq!(
            free,
            LaunchRecheck {
                key: String::new(),
                poll: false
            }
        );
        assert!(
            !read.load(std::sync::atomic::Ordering::SeqCst),
            "free ion reads no engine revision"
        );
        let ext = none.with_admission(Arc::new(RecheckPolicy));
        let at = |engine: &'static str| {
            launch_recheck_by(&ext, &reads, move || Some(engine.to_string()), soon())
        };
        let (first, again, rebuilt) = (
            at("/e/llama-server|10|1").await,
            at("/e/llama-server|10|1").await,
            at("/e/llama-server|11|2").await,
        );
        assert_eq!(first, again, "an unchanged engine keeps the key");
        assert_ne!(
            first.key, rebuilt.key,
            "a new build in the same place moves the key"
        );
        assert!(!first.poll, "a provider with no token is asked once");
        assert!(!first.key.contains("llama-server"), "the key is opaque");
        let missing = launch_recheck_by(&ext, &reads, || None, soon()).await;
        assert_ne!(
            missing.key, rebuilt.key,
            "an engine that went away moves the key"
        );
    }

    struct RecheckPolicy;
    impl crate::launch_policy::Provider for RecheckPolicy {
        fn extension_id(&self) -> &str {
            "example.policy"
        }
        fn surface_version(&self) -> u32 {
            3
        }
    }
    impl crate::launch_policy::Admission for RecheckPolicy {
        fn decide(&self, _: &crate::launch_policy::LaunchView) -> Decision {
            Decision::admit()
        }
    }

    #[tokio::test]
    async fn a_slow_engine_read_keeps_the_key_and_starts_no_second_read() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let ext = crate::launch_policy::Extensions::none()
            .without_machine_policy()
            .with_admission(Arc::new(RecheckPolicy));
        let reads = Arc::new(EngineReads::default());
        let shortly = || tokio::time::Instant::now() + Duration::from_millis(50);
        let known = launch_recheck_by(
            &ext,
            &reads,
            || Some("/e/llama-server|10|1".into()),
            // This read must finish, however busy the machine is.
            tokio::time::Instant::now() + Duration::from_secs(60),
        )
        .await;
        // A read on slow storage outlives its deadline: the last answer stands.
        let (release, gate) = std::sync::mpsc::channel::<()>();
        let slow = launch_recheck_by(
            &ext,
            &reads,
            move || {
                let _ = gate.recv_timeout(Duration::from_secs(60));
                Some("/e/llama-server|11|2".into())
            },
            shortly(),
        )
        .await;
        assert_eq!(
            slow, known,
            "a late read neither moves the key nor reads as a missing engine"
        );
        // While it runs, no other read starts, so polls pile up no blocking threads.
        let ran = Arc::new(AtomicBool::new(false));
        let flag = ran.clone();
        let meanwhile = launch_recheck_by(
            &ext,
            &reads,
            move || {
                flag.store(true, Ordering::SeqCst);
                None
            },
            shortly(),
        )
        .await;
        assert_eq!(meanwhile, known);
        assert!(
            !ran.load(Ordering::SeqCst),
            "no second read while the first one runs"
        );
        // Once it returns, its answer counts: the next ask reports the new build.
        release.send(()).unwrap();
        let started = std::time::Instant::now();
        loop {
            let now = launch_recheck_by(
                &ext,
                &reads,
                || Some("/e/llama-server|11|2".into()),
                shortly(),
            )
            .await;
            if now != known {
                break;
            }
            assert!(
                started.elapsed() < Duration::from_secs(60),
                "the slow read never finished"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// Why servers are forked on one long-lived thread: the death signal
    /// fires as soon as the forking thread exits, while ion is still alive.
    #[cfg(target_os = "linux")]
    #[test]
    fn death_signal_fires_when_the_forking_thread_exits() {
        use std::os::unix::process::ExitStatusExt;
        let _forking = FORKS.blocking_read();
        let mut child = std::thread::spawn(|| {
            let mut cmd = std::process::Command::new("sleep");
            cmd.arg("30");
            linux_spawner::set_death_signal(&mut cmd);
            cmd.spawn().unwrap()
        })
        .join()
        .unwrap();
        assert_eq!(child.wait().unwrap().signal(), Some(SIGKILL));
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn linux_spawner_children_are_piped_and_reaped() {
        let _forking = FORKS.read().await;
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "echo $PPID"]).stdout(Stdio::piped());
        let out = crate::process::spawn_engine(Admitted::for_test(cmd))
            .await
            .unwrap()
            .wait_with_output()
            .await
            .unwrap();
        assert!(out.status.success());
        let ppid = String::from_utf8_lossy(&out.stdout).trim().to_string();
        assert_eq!(ppid, std::process::id().to_string());
    }

    #[tokio::test]
    async fn checking_with_no_policy_providers_resolves_nothing() {
        let (_root_dir, root) = crate::paths::root_tests::temp_root(
            "checking_with_no_policy_providers_resolves_nothing",
        );
        let config: ServerConfig = serde_json::from_value(serde_json::json!({"model_path": "/ion-llm-test/no-such/model.gguf", "host": "127.0.0.1", "port": 1})).unwrap();
        assert_eq!(
            check_config(
                &crate::launch_policy::Extensions::none().without_machine_policy(),
                &root,
                config,
                Purpose::Check,
                None
            )
            .await
            .unwrap(),
            Decision::admit()
        );
    }

    /// A Start pressed while earlier path work holds the path admission
    /// lock reports busy within the path wait, before it probes the port or
    /// touches the server, and keeps no lock once it gave up.
    #[tokio::test]
    async fn a_start_while_path_work_holds_admission_reports_busy_and_changes_nothing() {
        use crate::error::ConflictKind;
        use crate::events::RecordingSink;
        use crate::paths::root_tests::{files, temp_root, Stalled};
        let (dir, root) = temp_root("start-busy");
        let state = AppState::with_data_root(crate::launch_policy::Extensions::none(), root)
            .with_path_wait(Duration::from_millis(40));
        let config: ServerConfig = serde_json::from_value(serde_json::json!({
            "model_path": dir.path().join("absent.gguf"), "host": "127.0.0.1", "port": 8080
        }))
        .unwrap();
        let sink = Arc::new(RecordingSink::default());
        let admission = Arc::clone(&state.path_change_lock);
        let stalled = Stalled::holding(move || admission.blocking_lock_owned());
        let started = tokio::time::timeout(
            Duration::from_secs(10),
            start_server(state.clone(), sink.clone(), config.clone(), None, None),
        )
        .await
        .expect("Start gave up while the stalled work held admission");
        let error = started.map(|_| ()).expect_err("admission is still held");
        assert_eq!(error.conflict_kind(), Some(ConflictKind::PathsBusy));
        assert!(sink.take().is_empty(), "no server event");
        assert!(files(dir.path()).is_empty(), "no file written");
        assert!(state.server.lock().await.start_blocker().is_none());
        stalled.release();
        // The Start that gave up holds nothing: the next one is admitted.
        state.admit_paths().await.expect("admission is free again");
    }

    /// A start without the answer is refused by the backend: before it waits
    /// for path work, probes the port or looks at the running server. A setup
    /// with the answer is not asked about.
    #[cfg(not(target_os = "macos"))]
    #[tokio::test]
    async fn a_start_with_unconfirmed_options_asks_before_anything_else_happens() {
        use crate::events::RecordingSink;
        use crate::paths::root_tests::{files, temp_root};
        let (dir, root) = temp_root("start-options");
        let state = AppState::with_data_root(crate::launch_policy::Extensions::none(), root)
            .with_path_wait(Duration::from_millis(40));
        let _path_work = state.path_change_lock.clone().lock_owned().await;
        let sink = Arc::new(RecordingSink::default());
        let config: ServerConfig = serde_json::from_value(serde_json::json!({
            "model_path": dir.path().join("absent.gguf"), "host": "127.0.0.1", "port": 8080,
            "preset_id": "fixture", "extra_args": "--tools get_datetime"
        }))
        .unwrap();
        let start = |confirmed| {
            let config = config.clone();
            start_server(state.clone(), sink.clone(), config, confirmed, None)
        };
        // `confirmed` alone, without a question before it, is no answer.
        for confirmed in [Some(true), None, Some(false)] {
            let Ok(StartStatus::ConfirmOptions(question)) = start(confirmed).await else {
                panic!("{confirmed:?} passed the question")
            };
            assert_eq!(question.options[0].option, "--tools");
            assert!(!question.network);
        }
        assert!(sink.take().is_empty() && files(dir.path()).is_empty());
        // With the answer it goes on, here to the path work it cannot pass.
        let busy = |started: IonResult<StartStatus>| {
            let error = started.map(|_| ()).expect_err("path work is under way");
            assert_eq!(
                error.conflict_kind(),
                Some(crate::error::ConflictKind::PathsBusy)
            );
        };
        busy(start(Some(true)).await);
        let needs = option_guard::needs_of(&state.data_root, &config).unwrap();
        let store = serde_json::json!({ "default_id": null, "presets": [{
            "id": "fixture", "name": "Fixture", "model_path": "x", "host": "127.0.0.1",
            "port": 8080, "created_at": 0, "options_confirmed": {
                "confirmed_at": "2026-01-02T03:04:05Z", "host": "127.0.0.1", "grants": needs.grants,
            },
        }]});
        let config_dir = state.data_root.config_dir().unwrap();
        std::fs::create_dir_all(&config_dir).unwrap();
        std::fs::write(config_dir.join("presets.json"), store.to_string()).unwrap();
        busy(start(None).await);
    }

    /// What a switch to a setup asks, driven as the desktop drives it: a check
    /// first, then a start that asks, until the check's question is answered.
    /// `extension` names a registered advisor, and whether it adds an option.
    #[cfg(not(target_os = "macos"))]
    async fn questions_of_a_switch(
        extension: Option<bool>,
        host: &str,
        settings: &str,
        extra: &str,
        kept: bool,
    ) -> Vec<String> {
        struct Shares(bool);
        impl crate::launch_policy::Provider for Shares {
            fn extension_id(&self) -> &str {
                "example.shares"
            }
            fn surface_version(&self) -> u32 {
                1
            }
        }
        impl crate::launch_policy::LaunchAdvisor for Shares {
            fn propose(
                &self,
                _: &crate::launch_policy::LaunchView,
            ) -> Vec<crate::launch_policy::Proposal> {
                let adds = |adds: bool| {
                    adds.then(|| {
                        let folder = vec!["/pictures".into()];
                        crate::launch_policy::Proposal::new("--media-path", folder, "Example.")
                    })
                };
                adds(self.0).into_iter().collect()
            }
        }
        let (dir, root) = crate::paths::root_tests::temp_root("switch-questions");
        let engine = crate::engine::llamacpp::plant_b12110(dir.path());
        let model = dir.path().join("model.gguf");
        std::fs::write(&model, b"fixture").unwrap();
        let config_dir = root.config_dir().unwrap();
        std::fs::create_dir_all(&config_dir).unwrap();
        let settings = serde_json::json!({ "llama_server_path": engine, "extra_args": settings });
        std::fs::write(config_dir.join("settings.json"), settings.to_string()).unwrap();
        // The setup may have the answer for the extension's part already.
        let folder = std::path::absolute("/pictures").unwrap();
        let grants = kept.then(|| format!("--media-path={}", folder.display()));
        let kept: Vec<String> = grants.into_iter().collect();
        let store = serde_json::json!({ "default_id": null, "presets": [{
            "id": "fixture", "name": "Fixture", "model_path": "x", "host": host, "port": 1,
            "created_at": 0, "options_confirmed": {
                "confirmed_at": "2026-01-02T03:04:05Z", "host": host, "grants": kept,
            },
        }]});
        std::fs::write(config_dir.join("presets.json"), store.to_string()).unwrap();
        let mut ext = crate::launch_policy::Extensions::none().without_machine_policy();
        if let Some(adds) = extension {
            ext = ext.with_advisor(Arc::new(Shares(adds)));
        }
        let state = AppState::with_data_root(ext, root).with_checks(fine_setup(), no_sign_in());
        let (slot, _kill, _exited) = running_slot();
        *state.server.lock().await = slot.into_inner();
        let mut config = config_on(host, 1);
        config.model_path = model.to_string_lossy().into_owned();
        config.extra_args = Some(extra.into());
        config.preset_id = Some("fixture".into());
        let start = |confirmed| {
            let sink = Arc::new(crate::events::RecordingSink::default());
            start_server(state.clone(), sink, config.clone(), confirmed, None)
        };
        let (mut said, mut confirmed) = (Vec::new(), false);
        while said.len() < 5 {
            if confirmed || crate::net::is_loopback(host) {
                let check = check_launch(state.clone(), config.clone(), Some(true));
                let check = check.await.unwrap();
                assert!(!check.decision.is_refusal(), "{:?}", check.decision);
                if check.question.is_none() || (confirmed && check.question_answered) {
                    // Nothing is left to ask, so the start after the stop does
                    // not: here it fails, as the other server still runs.
                    assert!(start(Some(confirmed)).await.is_err());
                    return said;
                }
            }
            said.push(match start(Some(confirmed)).await {
                Ok(StartStatus::ConfirmOptions(question)) => {
                    let names = question.options.iter().map(|on| on.option.as_str());
                    let network = question.network.then_some("network");
                    names.chain(network).collect::<Vec<_>>().join(" ")
                }
                Ok(StartStatus::ConfirmNonloopback) => "network".into(),
                other => panic!("neither a question nor the switch: {other:?}"),
            });
            confirmed = true;
        }
        panic!("the switch asks for ever: {said:?}")
    }

    /// Each question of a switch is answered once, also when an extension adds
    /// to what the setup itself needs confirmed.
    #[cfg(not(target_os = "macos"))]
    #[tokio::test]
    async fn a_switch_comes_to_the_end_of_its_questions() {
        let here = "127.0.0.1";
        let everyone = "0.0.0.0";
        let off = "--metrics --no-agent";
        let and_a_folder = format!("{off} --path /p");
        let (own, both) = ("--path /p", "--media-path --path");
        for (extension, host, settings, extra, kept, asked) in [
            (None, here, "", "--temp 1", false, &[][..]),
            (None, here, "", own, false, &["--path"]),
            (Some(true), here, "", own, false, &["--path", both]),
            (
                Some(true),
                everyone,
                "",
                "--temp 1",
                false,
                &["network", "--media-path network"],
            ),
            (Some(false), here, "--agent", off, false, &[]),
            (
                Some(false),
                here,
                "--agent",
                &and_a_folder,
                false,
                &["--path"],
            ),
            (Some(true), here, "", own, true, &["--path"]),
        ] {
            let said = questions_of_a_switch(extension, host, settings, extra, kept).await;
            assert_eq!(
                said, asked,
                "{extension:?} {host} {settings} {extra} {kept}"
            );
        }
    }

    /// While a server runs, a start answers with what an extension would add,
    /// so that a switch asks before it stops anything.
    #[cfg(not(target_os = "macos"))]
    #[tokio::test]
    async fn a_start_beside_a_running_server_asks_about_what_an_extension_adds() {
        struct Shares;
        impl crate::launch_policy::Provider for Shares {
            fn extension_id(&self) -> &str {
                "example.shares"
            }
            fn surface_version(&self) -> u32 {
                1
            }
        }
        impl crate::launch_policy::LaunchAdvisor for Shares {
            fn propose(
                &self,
                _: &crate::launch_policy::LaunchView,
            ) -> Vec<crate::launch_policy::Proposal> {
                vec![crate::launch_policy::Proposal::new(
                    "--media-path",
                    vec!["/pictures".into()],
                    "Example.",
                )]
            }
        }
        let (dir, root) = crate::paths::root_tests::temp_root("switch-options");
        let engine = dir.path().join("llama-server.exe");
        let model = dir.path().join("model.gguf");
        for file in [&engine, &model] {
            std::fs::write(file, b"fixture").unwrap();
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&engine, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let help = include_str!("../engine/fixtures/llama-server-help-b12110.txt");
        crate::engine::llamacpp::as_probed(&engine, help);
        let config_dir = root.config_dir().unwrap();
        std::fs::create_dir_all(&config_dir).unwrap();
        let settings = serde_json::json!({ "llama_server_path": engine });
        std::fs::write(config_dir.join("settings.json"), settings.to_string()).unwrap();
        let ext = crate::launch_policy::Extensions::none()
            .without_machine_policy()
            .with_advisor(Arc::new(Shares));
        let state = AppState::with_data_root(ext, root);
        let (slot, _kill, _exited) = running_slot();
        *state.server.lock().await = slot.into_inner();
        let sink = Arc::new(crate::events::RecordingSink::default());
        let mut config = config_on("127.0.0.1", 1);
        config.model_path = model.to_string_lossy().into_owned();
        let start = |confirmed| {
            let config = config.clone();
            start_server(state.clone(), sink.clone(), config, confirmed, None)
        };
        let question = match start(None).await {
            Ok(StartStatus::ConfirmOptions(question)) => question,
            other => panic!("the extension's option was not asked about: {other:?}"),
        };
        assert_eq!(question.options[0].option, "--media-path");
        assert_eq!(question.options[0].place, "a launch policy extension");
        // Confirmed, it is refused because the other server still runs.
        let error = start(Some(true)).await.map(|_| ()).unwrap_err();
        assert!(error.conflict_kind().is_none(), "{error:?}");
        assert!(sink.take().is_empty());
        assert_eq!(state.server.lock().await.snapshot().pid, Some(4242));
        // The sign-in task's server is in no slot; it holds the port.
        *state.server.lock().await = ServerSlot::default();
        let holder = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        config.port = holder.local_addr().unwrap().port();
        let started = start_server(state.clone(), sink.clone(), config, None, None).await;
        assert!(
            matches!(started, Ok(StartStatus::ConfirmOptions(_))),
            "{started:?}"
        );
    }

    /// A start's preparation that stalls (here on Settings, while a read of
    /// a share that stopped answering holds the storage mutex) times out at
    /// its deadline. Its worker keeps the path admission lock until it
    /// returns, so a delete meanwhile reports busy; once it returns, it has
    /// created no engine key, as that write would have begun after the
    /// deadline. Isolated: it holds the process-wide storage mutex.
    #[cfg(any(windows, target_os = "linux"))] // only llama-server's start creates a key
    #[test]
    fn a_timed_out_start_preparation_holds_paths_busy_but_starts_no_write_after_its_deadline() {
        use crate::error::{ConflictKind, ErrorCode};
        use crate::paths::root_tests::{files, fixed, isolated, Stalled};
        use std::fs;
        use std::time::Instant;
        if !isolated(
            "commands::server::tests::a_timed_out_start_preparation_holds_paths_busy_but_starts_no_write_after_its_deadline",
        ) {
            return;
        }
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let dir = crate::commands::models::test_dirs::TempDir::new("stalled-start");
        let root = fixed(dir.path());
        let config_dir = root.config_dir().unwrap();
        fs::create_dir_all(&config_dir).unwrap();
        fs::create_dir_all(dir.path().join("models")).unwrap();
        let bin = dir.path().join(if cfg!(windows) {
            "llama-server.exe"
        } else {
            "llama-server"
        });
        fs::write(&bin, b"fixture").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let model = dir.path().join("models").join("model.gguf");
        fs::write(&model, b"fixture").unwrap();
        let paths = serde_json::json!({
            "models_dir": dir.path().join("models"),
            "venv_path": null, "llama_server_path": bin,
            "presets_path": config_dir.join("presets.json"),
            "settings_path": config_dir.join("settings.json"),
        });
        fs::write(config_dir.join("paths.json"), paths.to_string()).unwrap();
        fs::write(
            config_dir.join("settings.json"),
            br#"{"recommended_flags": false}"#,
        )
        .unwrap();
        let config: ServerConfig = serde_json::from_value(serde_json::json!({
            "model_path": model, "host": "127.0.0.1", "port": 8080
        }))
        .unwrap();
        let state =
            AppState::with_data_root(crate::launch_policy::Extensions::none(), root.clone())
                .with_path_wait(Duration::from_millis(40));
        let before = files(dir.path());

        let stalled = Stalled::holding(|| crate::paths::storage_mutex().lock().unwrap());
        let prepared = runtime.block_on(async {
            let admission = state.admit_paths().await.unwrap();
            let deadline = Instant::now() + Duration::from_millis(40);
            tokio::time::timeout(
                Duration::from_secs(10),
                prepare_start(admission, root.clone(), config, false, deadline),
            )
            .await
            .expect("the preparation gave up at its deadline")
        });
        let IonError::Failure(failure) = prepared.map(|_| ()).unwrap_err() else {
            panic!("a timed-out preparation is a failure");
        };
        assert_eq!(
            (failure.code, failure.retryable),
            (ErrorCode::Upstream, true)
        );
        let path = model.to_string_lossy().into_owned();
        let planned = runtime.block_on(async {
            tokio::time::timeout(
                Duration::from_secs(10),
                crate::commands::models::delete_plan(state.clone(), path),
            )
            .await
            .expect("the delete's plan gave up while the preparation held the paths")
        });
        assert_eq!(
            planned.unwrap_err().conflict_kind(),
            Some(ConflictKind::PathsBusy)
        );

        stalled.release();
        // The worker lets go of the path admission lock once it returns.
        let admitted = runtime.block_on(state.admit_paths_within(Duration::from_secs(10)));
        drop(admitted.expect("the stalled preparation returned"));
        assert_eq!(
            files(dir.path()),
            before,
            "no engine key or other file was written"
        );
        assert!(!root.local_data_dir().unwrap().join("engine.key").exists());
    }
}
