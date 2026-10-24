use serde::{Deserialize, Serialize};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tauri::{AppHandle, Emitter, State};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::sync::oneshot;

use crate::engine::{ActiveEngine, InferenceEngine};
use crate::state::{AppState, ServerHandle};
use crate::{HerdError, HerdResult};

static NEXT_SERVER_ID: AtomicU64 = AtomicU64::new(1);

/// How long to wait after SIGTERM (and again after a force-kill) for the child to exit.
const STOP_GRACE: Duration = Duration::from_secs(5);

/// Large models can take many minutes to load from disk.
const READY_TIMEOUT: Duration = Duration::from_secs(30 * 60);

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ServerConfig {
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
}

#[derive(Debug, Serialize, Clone)]
pub struct LogEvent {
    pub stream: String, // "stdout" | "stderr"
    pub message: String,
}

#[derive(Debug, Serialize, Clone)]
pub struct ExitEvent {
    pub code: Option<i32>,
}

#[derive(Debug, Serialize)]
pub struct ServerStatus {
    pub running: bool,
    pub endpoint: String,
    pub model_id: Option<String>,
}

/// HTTP probe — returns whether the endpoint responds to /v1/models.
/// Works regardless of whether Herd manages the process.
#[tauri::command]
pub async fn check_server_status(host: String, port: u16) -> HerdResult<ServerStatus> {
    let endpoint = format!("{host}:{port}");
    let url = format!("http://{endpoint}/v1/models");

    let client = reqwest::Client::builder()
        .timeout(Duration::from_millis(800))
        .build()
        .map_err(|e| HerdError::Server(e.to_string()))?;

    let response = match client.get(&url).send().await {
        Ok(r) => r,
        Err(_) => {
            return Ok(ServerStatus {
                running: false,
                endpoint,
                model_id: None,
            });
        }
    };

    if !response.status().is_success() {
        return Ok(ServerStatus {
            running: false,
            endpoint,
            model_id: None,
        });
    }

    let body: serde_json::Value = response
        .json()
        .await
        .map_err(|e| HerdError::Server(e.to_string()))?;

    let model_id = body
        .get("data")
        .and_then(|d| d.as_array())
        .and_then(|a| a.first())
        .and_then(|m| m.get("id"))
        .and_then(|id| id.as_str())
        .map(|s| s.to_string());

    Ok(ServerStatus {
        running: true,
        endpoint,
        model_id,
    })
}

/// Spawn the platform inference server as a managed child process.
/// Stdout and stderr are streamed to the frontend via Tauri events (`server://log`).
/// Lifecycle events: `server://started` (spawned), `server://ready` (readiness
/// endpoint answered), `server://exited` (child reaped, carries the exit code).
#[tauri::command]
pub async fn start_server(
    app: AppHandle,
    state: State<'_, AppState>,
    config: ServerConfig,
) -> HerdResult<()> {
    let mut guard = state.server.lock().await;
    if guard.is_some() {
        return Err(HerdError::Server("server already running".into()));
    }

    let mut cmd = ActiveEngine::build_command(&config)?;
    let mut child = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| HerdError::Server(format!("spawn failed: {e}")))?;

    // Capture streams for background readers.
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| HerdError::Server("failed to capture stdout".into()))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| HerdError::Server("failed to capture stderr".into()))?;

    // stdout reader
    let app_out = app.clone();
    tokio::spawn(async move {
        let reader = BufReader::new(stdout);
        let mut lines = reader.lines();
        while let Ok(Some(line)) = lines.next_line().await {
            let _ = app_out.emit(
                "server://log",
                LogEvent {
                    stream: "stdout".to_string(),
                    message: line,
                },
            );
        }
    });

    // stderr reader
    let app_err = app.clone();
    tokio::spawn(async move {
        let reader = BufReader::new(stderr);
        let mut lines = reader.lines();
        while let Ok(Some(line)) = lines.next_line().await {
            let _ = app_err.emit(
                "server://log",
                LogEvent {
                    stream: "stderr".to_string(),
                    message: line,
                },
            );
        }
    });

    let id = NEXT_SERVER_ID.fetch_add(1, Ordering::Relaxed);
    let pid = child.id();
    let (kill_tx, kill_rx) = oneshot::channel::<()>();
    let (exited_tx, exited_rx) = oneshot::channel::<()>();

    // Exit watcher: owns the child, reaps it whether it dies on its own or is
    // force-killed, clears the slot if it still belongs to us, then notifies.
    let app_exit = app.clone();
    let slot = state.server.clone();
    tokio::spawn(async move {
        let status = tokio::select! {
            s = child.wait() => s.ok(),
            _ = kill_rx => {
                let _ = child.kill().await;
                child.wait().await.ok()
            }
        };
        {
            let mut guard = slot.lock().await;
            if guard.as_ref().map(|h| h.id) == Some(id) {
                *guard = None;
            }
        }
        let _ = exited_tx.send(());
        let _ = app_exit.emit(
            "server://exited",
            ExitEvent {
                code: status.and_then(|s| s.code()),
            },
        );
    });

    *guard = Some(ServerHandle {
        id,
        pid,
        config: config.clone(),
        started_at: std::time::SystemTime::now(),
        kill_tx: Some(kill_tx),
        exited_rx,
    });
    drop(guard);

    app.emit("server://started", &config)?;

    // Readiness probe: poll the engine's health endpoint until it answers 2xx,
    // the server goes away, or we give up.
    let app_ready = app.clone();
    let slot = state.server.clone();
    let ready_config = config.clone();
    tokio::spawn(async move {
        let url = format!(
            "http://{}:{}{}",
            probe_host(&ready_config.host),
            ready_config.port,
            ActiveEngine::readiness_path()
        );
        let client = match reqwest::Client::builder()
            .timeout(Duration::from_secs(2))
            .build()
        {
            Ok(c) => c,
            Err(_) => return,
        };
        let deadline = tokio::time::Instant::now() + READY_TIMEOUT;
        while tokio::time::Instant::now() < deadline {
            let still_ours = slot.lock().await.as_ref().map(|h| h.id) == Some(id);
            if !still_ours {
                return;
            }
            if let Ok(r) = client.get(&url).send().await {
                if r.status().is_success() {
                    let _ = app_ready.emit("server://ready", &ready_config);
                    return;
                }
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    });

    Ok(())
}

/// Stop the managed server: SIGTERM, wait, then force-kill. No-op if nothing
/// is running under our control. `server://exited` is emitted by the watcher.
#[tauri::command]
pub async fn stop_server(state: State<'_, AppState>) -> HerdResult<()> {
    let handle_opt = {
        let mut guard = state.server.lock().await;
        guard.take()
    };

    if let Some(mut handle) = handle_opt {
        let exited = send_sigterm(handle.pid)
            && tokio::time::timeout(STOP_GRACE, &mut handle.exited_rx)
                .await
                .is_ok();
        if !exited {
            if let Some(tx) = handle.kill_tx.take() {
                let _ = tx.send(());
            }
            if tokio::time::timeout(STOP_GRACE, &mut handle.exited_rx)
                .await
                .is_err()
            {
                return Err(HerdError::Server("server did not exit after kill".into()));
            }
        }
    }

    Ok(())
}

/// A server bound to the wildcard address is reachable on loopback.
fn probe_host(host: &str) -> &str {
    if host == "0.0.0.0" {
        "127.0.0.1"
    } else {
        host
    }
}

#[cfg(unix)]
fn send_sigterm(pid: Option<u32>) -> bool {
    // Minimal libc shim — avoid adding the libc crate for one call.
    extern "C" {
        fn kill(pid: i32, sig: i32) -> i32;
    }
    const SIGTERM: i32 = 15;
    match pid {
        Some(p) => unsafe { kill(p as i32, SIGTERM) == 0 },
        None => false,
    }
}

#[cfg(not(unix))]
fn send_sigterm(_pid: Option<u32>) -> bool {
    false
}
