#[doc(hidden)]
pub mod commands;
#[doc(hidden)]
pub mod engine;
#[cfg(any(windows, target_os = "linux"))]
#[doc(hidden)]
pub mod engine_key;
#[doc(hidden)]
pub mod error;
#[doc(hidden)]
pub mod events;
#[cfg(test)]
mod golden_tests;
#[doc(hidden)]
pub mod hf_auth;
mod ipc;
pub mod launch_policy;
#[doc(hidden)]
pub mod launcher;
#[cfg(windows)]
#[doc(hidden)]
pub mod launcher_stop;
#[doc(hidden)]
pub mod logging;
#[doc(hidden)]
pub mod net;
#[doc(hidden)]
pub mod model_context;
#[doc(hidden)]
pub mod paths;
#[doc(hidden)]
pub mod process;
#[doc(hidden)]
pub mod state;
#[cfg(any(windows, test))]
#[doc(hidden)]
pub mod task;
mod tauri_sink;
#[cfg(any(target_os = "linux", target_os = "macos", test))]
#[doc(hidden)]
pub mod unix_autostart;

// The hidden reexports are for tests/lifecycle.rs: exactly the core items it drives.
#[doc(hidden)]
pub use commands::server::{get_server_state, start_server, stop_server, StartStatus};
#[doc(hidden)]
pub use error::{HerdError, HerdResult};
#[doc(hidden)]
pub use events::{EventSink, HerdEvent};
pub use launch_policy::Extensions;
#[doc(hidden)]
pub use paths::DataRoot;
#[doc(hidden)]
pub use state::AppState;

/// Runs Herd without launch policy providers.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    run_with(Extensions::none())
}

/// Runs Herd with the launch policy providers in `extensions`: the
/// composition root's entry point.
pub fn run_with(extensions: Extensions) {
    let mut guard = match launcher::startup(&extensions, engine::draft_vocab::dispatch) {
        Ok(guard) => guard,
        Err(code) => std::process::exit(code),
    };
    logging::event(tracing::Level::INFO, logging::Component::App, "Herd started.", None);
    tauri::Builder::default()
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .manage(AppState::new(extensions))
        .on_window_event(ipc::server_log::close_log_window_with_main)
        .invoke_handler(tauri::generate_handler![
            ipc::system::get_platform_info,
            ipc::system::get_hardware_info,
            ipc::server::check_server_status,
            ipc::server::get_server_state,
            ipc::server::start_server,
            ipc::server::stop_server,
            ipc::server::check_launch,
            ipc::engine::get_advanced_capabilities,
            ipc::engine::get_advanced_details,
            ipc::engine::get_engine_devices,
            ipc::server::get_request_observations,
            ipc::server::launch_recheck,
            ipc::server::sign_in_server,
            ipc::server::stop_sign_in_server,
            ipc::chat_key::copy_engine_key,
            ipc::server_log::server_log,
            ipc::server_log::clear_server_log,
            ipc::server_log::open_log_window,
            ipc::policy::get_launch_policy_features,
            ipc::models::list_models,
            ipc::models::delete_model,
            ipc::models::model_usage,
            ipc::models::list_model_catalog,
            ipc::models::check_hf_auth,
            ipc::models::download_model,
            ipc::models::cancel_download,
            ipc::doctor::run_doctor_checks,
            ipc::presets::list_presets,
            ipc::presets::create_preset,
            ipc::presets::update_preset,
            ipc::presets::delete_preset,
            ipc::presets::set_default_preset,
            ipc::settings::get_settings,
            ipc::settings::update_settings,
            ipc::settings::get_herd_defaults,
            ipc::settings::keep_setting_value,
            ipc::settings::use_herd_default,
            ipc::settings::dismiss_defaults_notice,
            ipc::settings::get_paths,
            ipc::settings::get_unused_engine_path,
            ipc::settings::forget_unused_engine_path,
            ipc::settings::update_paths,
            ipc::settings::get_hf_auth_status,
            ipc::settings::save_hf_token,
            ipc::settings::get_environment_info,
            ipc::settings::check_extra_args,
            ipc::settings::clear_hf_token,
            ipc::settings::clear_all_presets,
            ipc::settings::get_autostart_status,
            ipc::settings::install_autostart,
            ipc::settings::uninstall_autostart,
            ipc::settings::stop_autostart_server,
            ipc::settings::read_autostart_log,
            ipc::policy::get_policy_stop,
            ipc::policy::acknowledge_policy_stop,
            ipc::policy::list_controls,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Herd")
        .run(move |app, event| {
            // The managed server must not outlive Herd.
            if let tauri::RunEvent::Exit = event {
                tauri::async_runtime::block_on(ipc::server::stop_on_exit(app));
                logging::event(tracing::Level::INFO, logging::Component::App, "Herd shut down.", None);
                drop(guard.take());
            }
        });
}
