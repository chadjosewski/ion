mod commands;
mod error;
mod state;

pub use error::{HerdError, HerdResult};
pub use state::{AppState, ServerHandle};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_shell::init())
        .manage(AppState::new())
        .invoke_handler(tauri::generate_handler![
            commands::system::get_hardware_info,
            commands::server::check_server_status,
            commands::server::start_server,
            commands::server::stop_server,
            commands::models::list_mlx_models,
            commands::models::delete_model,
            commands::models::list_model_catalog,
            commands::models::check_hf_auth,
            commands::models::download_model,
            commands::doctor::run_doctor_checks,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Herd");
}
