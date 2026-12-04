mod commands;
mod engine;
#[cfg(any(windows, target_os = "linux"))]
mod engine_key;
mod error;
#[cfg(test)]
mod golden_tests;
mod hf_auth;
pub mod launch_policy;
mod launcher;
#[cfg(windows)]
mod launcher_stop;
mod logging;
mod net;
mod model_context;
mod paths;
mod process;
mod state;
#[cfg(any(windows, test))]
mod task;
#[cfg(any(target_os = "linux", target_os = "macos", test))]
mod unix_autostart;

pub(crate) use error::{HerdError, HerdResult};
pub use launch_policy::Extensions;
pub(crate) use state::AppState;

/// Runs Herd without launch policy providers.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    run_with(Extensions::none())
}

/// Runs Herd with the launch policy providers in `extensions`: the
/// composition root's entry point.
pub fn run_with(extensions: Extensions) {
    let mut guard = match startup(&extensions, engine::draft_vocab::dispatch) {
        Ok(guard) => guard,
        Err(code) => std::process::exit(code),
    };
    logging::event(tracing::Level::INFO, logging::Component::App, "Herd started.", None);
    tauri::Builder::default()
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .manage(AppState::new(extensions))
        .on_window_event(commands::server_log::close_log_window_with_main)
        .invoke_handler(tauri::generate_handler![
            commands::system::get_platform_info,
            commands::system::get_hardware_info,
            commands::server::check_server_status,
            commands::server::get_server_state,
            commands::server::start_server,
            commands::server::stop_server,
            commands::server::check_launch,
            engine::advanced::get_advanced_capabilities,
            engine::advanced::get_advanced_details,
            engine::devices::get_engine_devices,
            commands::server::observations::get_request_observations,
            commands::server::launch_recheck,
            commands::server::sign_in_server,
            commands::server::stop_sign_in_server,
            commands::chat_key::copy_engine_key,
            commands::server_log::server_log,
            commands::server_log::clear_server_log,
            commands::server_log::open_log_window,
            commands::policy::get_launch_policy_features,
            commands::models::list_models,
            commands::models::delete_model,
            commands::models::model_usage,
            commands::models::list_model_catalog,
            commands::models::check_hf_auth,
            commands::models::download_model,
            commands::models::cancel_download,
            commands::doctor::run_doctor_checks,
            commands::presets::list_presets,
            commands::presets::create_preset,
            commands::presets::update_preset,
            commands::presets::delete_preset,
            commands::presets::set_default_preset,
            commands::settings::get_settings,
            commands::settings::update_settings,
            commands::settings::get_herd_defaults,
            commands::settings::keep_setting_value,
            commands::settings::use_herd_default,
            commands::settings::dismiss_defaults_notice,
            commands::settings::get_paths,
            commands::settings::get_unused_engine_path,
            commands::settings::forget_unused_engine_path,
            commands::settings::update_paths,
            commands::settings::get_hf_auth_status,
            commands::settings::save_hf_token,
            commands::settings::get_environment_info,
            commands::settings::check_extra_args,
            commands::settings::clear_hf_token,
            commands::settings::clear_all_presets,
            commands::settings::get_autostart_status,
            commands::settings::install_autostart,
            commands::settings::uninstall_autostart,
            commands::settings::stop_autostart_server,
            commands::settings::read_autostart_log,
            commands::policy::get_policy_stop,
            commands::policy::acknowledge_policy_stop,
            commands::policy::list_controls,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Herd")
        .run(move |app, event| {
            // The managed server must not outlive Herd.
            if let tauri::RunEvent::Exit = event {
                tauri::async_runtime::block_on(commands::server::stop_on_exit(app));
                logging::event(tracing::Level::INFO, logging::Component::App, "Herd shut down.", None);
                drop(guard.take());
            }
        });
}

fn startup(
    extensions: &Extensions,
    diagnostic: impl FnOnce() -> Option<i32>,
) -> Result<Option<logging::LogGuard>, i32> {
    if let Some(code) = diagnostic() {
        return Err(code);
    }
    let guard = logging::init(logging::LogOptions {
        dir: logging::log_dir(),
        stdout: false,
        level: tracing::Level::INFO,
    })
    .ok();
    if let Some(code) = launcher::dispatch(extensions) {
        return Err(finish_launcher(code, guard));
    }
    Ok(guard)
}

fn finish_launcher(code: i32, guard: Option<logging::LogGuard>) -> i32 {
    logging::launcher_exit(code);
    drop(guard);
    code
}
