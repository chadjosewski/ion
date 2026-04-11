use serde::{Deserialize, Serialize};
use std::process::Stdio;
use std::time::Duration;
use tauri::{AppHandle, Emitter, State};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

use crate::state::{AppState, ServerHandle};
use crate::{HerdError, HerdResult};

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ServerConfig {
    pub model_path: String,
    pub host: String,
    pub port: u16,
}

#[derive(Debug, Serialize, Clone)]
pub struct LogEvent {
    pub stream: String, // "stdout" | "stderr"
    pub message: String,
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

/// Spawn mlx_lm.server as a managed child process.
/// Stdout and stderr are streamed to the frontend via Tauri events (`server://log`).
/// Lifecycle events: `server://started`, `server://exited`.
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

    let venv_python = dirs::home_dir()
        .ok_or_else(|| HerdError::System("no home directory".into()))?
        .join("traveller-referee-env/bin/python");

    if !venv_python.exists() {
        return Err(HerdError::Server(format!(
            "venv python not found at {}. Run setup first.",
            venv_python.display()
        )));
    }

    let mut child = Command::new(&venv_python)
        .args(["-m", "mlx_lm.server"])
        .args(["--model", &config.model_path])
        .args(["--host", &config.host])
        .args(["--port", &config.port.to_string()])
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

    *guard = Some(ServerHandle {
        child,
        config: config.clone(),
        started_at: std::time::SystemTime::now(),
    });

    app.emit("server://started", &config)?;
    Ok(())
}

/// Kill the managed server child. No-op if nothing is running under our control.
#[tauri::command]
pub async fn stop_server(app: AppHandle, state: State<'_, AppState>) -> HerdResult<()> {
    let handle_opt = {
        let mut guard = state.server.lock().await;
        guard.take()
    };

    if let Some(mut handle) = handle_opt {
        handle
            .child
            .kill()
            .await
            .map_err(|e| HerdError::Server(format!("kill failed: {e}")))?;
        let _ = handle.child.wait().await;
    }

    app.emit("server://exited", ())?;
    Ok(())
}
