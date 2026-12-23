//! Server lifecycle commands, and the server stop on ion's exit.

use tauri::{AppHandle, Manager, State};
use tracing::Level;

use crate::commands::server::observations::{self, RequestObservations};
use crate::commands::server::{
    self, LaunchCheck, LaunchRecheck, ServerConfig, ServerStatus, SignInServer, StartStatus,
};
use crate::logging::{self, Component};
use crate::state::ServerState;
use crate::tauri_sink::sink;
use crate::{AppState, IonResult};

#[tauri::command]
pub async fn check_server_status(
    state: State<'_, AppState>,
    host: String,
    port: u16,
) -> IonResult<ServerStatus> {
    server::check_server_status(state.inner().clone(), host, port).await
}

#[tauri::command]
pub async fn get_server_state(state: State<'_, AppState>) -> IonResult<ServerState> {
    server::get_server_state(state.inner().clone()).await
}

#[tauri::command]
pub async fn start_server(
    app: AppHandle,
    state: State<'_, AppState>,
    config: ServerConfig,
    confirmed: Option<bool>,
    preset_id: Option<String>,
) -> IonResult<StartStatus> {
    server::start_server(
        state.inner().clone(),
        sink(&app),
        config,
        confirmed,
        preset_id,
    )
    .await
}

#[tauri::command]
pub async fn stop_server(
    app: AppHandle,
    state: State<'_, AppState>,
    server_id: Option<u64>,
) -> IonResult<()> {
    server::stop_server(state.inner().clone(), sink(&app), server_id).await
}

#[tauri::command]
pub async fn recheck_server_readiness(
    app: AppHandle,
    state: State<'_, AppState>,
    server_id: u64,
) -> IonResult<()> {
    server::recheck_server_readiness(state.inner().clone(), sink(&app), server_id).await
}

#[tauri::command]
pub async fn check_launch(
    state: State<'_, AppState>,
    config: ServerConfig,
    replacing_current: Option<bool>,
) -> IonResult<LaunchCheck> {
    server::check_launch(state.inner().clone(), config, replacing_current).await
}

#[tauri::command]
pub(crate) async fn get_request_observations(
    state: State<'_, AppState>,
    server_id: u64,
) -> IonResult<RequestObservations> {
    observations::get_request_observations(state.inner().clone(), server_id).await
}

#[tauri::command]
pub async fn launch_recheck(state: State<'_, AppState>) -> IonResult<LaunchRecheck> {
    server::launch_recheck(state.inner().clone()).await
}

#[tauri::command]
pub async fn sign_in_server(state: State<'_, AppState>) -> IonResult<Option<SignInServer>> {
    server::sign_in_server(state.inner().clone()).await
}

#[tauri::command]
pub async fn stop_sign_in_server(state: State<'_, AppState>) -> IonResult<()> {
    server::stop_sign_in_server(state.inner().clone()).await
}

/// Stop the managed server while ion exits (RunEvent::Exit). tao ends the
/// process with exit(), so the child's kill_on_drop would never run and the
/// server would keep the port and the model's memory.
pub async fn stop_on_exit(app: &AppHandle) {
    let state = app.state::<AppState>().inner().clone();
    match tokio::time::timeout(
        server::EXIT_STOP_BUDGET,
        server::stop_server(state, sink(app), None),
    )
    .await
    {
        Ok(Ok(())) => {}
        Ok(Err(_)) => logging::event(
            Level::WARN,
            Component::Server,
            "Server shutdown failed.",
            None,
        ),
        Err(_) => logging::event(
            Level::WARN,
            Component::Server,
            "Server shutdown timed out.",
            None,
        ),
    }
}
