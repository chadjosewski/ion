// The moved core modules that ipc/ and tauri_sink.rs use, under their old
// crate paths.
#[doc(hidden)]
pub use ion_llm_core::{commands, engine, events, hf_auth, logging, paths, state};
mod ipc;
pub use ion_llm_core::launch_policy;
mod tauri_sink;

// Crate-root reexports of core items: ipc/ uses AppState, IonError and
// IonResult, and the rest keep ion_llm_lib's surface as it was before the move.
pub use ion_llm_core::launch_policy::Extensions;
#[doc(hidden)]
pub use ion_llm_core::AppState;
#[doc(hidden)]
pub use ion_llm_core::DataRoot;
#[doc(hidden)]
pub use ion_llm_core::{get_server_state, start_server, stop_server, StartStatus};
#[doc(hidden)]
pub use ion_llm_core::{EventSink, IonEvent};
#[doc(hidden)]
pub use ion_llm_core::{IonError, IonResult};

/// The main window's label: the window tauri.conf.json declares.
const MAIN_WINDOW: &str = "main";
/// The size ion is designed at, in logical pixels: tauri.conf.json's default window size.
const DESIGN_SIZE: (f64, f64) = (1840.0, 1000.0);

/// Whether a monitor work area (width, height in logical pixels) is too small for the design size in
/// either dimension, so ion opens maximized there instead of at its default size.
fn should_maximize(work_area_logical: (f64, f64)) -> bool {
    work_area_logical.0 < DESIGN_SIZE.0 || work_area_logical.1 < DESIGN_SIZE.1
}

/// Maximizes the main window on a monitor whose work area cannot hold the design size. Without a
/// main window or a monitor reading the window keeps its default size.
fn maximize_on_small_screen<R: tauri::Runtime>(app: &tauri::App<R>) {
    use tauri::Manager;
    let Some(window) = app.get_webview_window(MAIN_WINDOW) else {
        return;
    };
    let Ok(Some(monitor)) = window.current_monitor() else {
        return;
    };
    let area = monitor
        .work_area()
        .size
        .to_logical::<f64>(monitor.scale_factor());
    if should_maximize((area.width, area.height)) && window.maximize().is_err() {
        logging::event(
            tracing::Level::WARN,
            logging::Component::App,
            "ion could not maximize its window on a screen smaller than its design size.",
            None,
        );
    }
}

/// Runs ion without launch policy providers.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    run_with(Extensions::none())
}

/// Runs ion with the launch policy providers in `extensions`: the
/// composition root's entry point.
pub fn run_with(extensions: Extensions) {
    let mut guard = match ion_llm_core::launcher::startup(
        &extensions,
        ion_llm_core::engine::draft_vocab::dispatch,
    ) {
        Ok(guard) => guard,
        Err(code) => std::process::exit(code),
    };
    logging::event(
        tracing::Level::INFO,
        logging::Component::App,
        "ion started.",
        None,
    );
    tauri::Builder::default()
        .plugin(tauri_plugin_clipboard_manager::init())
        .manage(AppState::new(extensions))
        .setup(|app| {
            maximize_on_small_screen(app);
            Ok(())
        })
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
            ipc::open_url::open_external_url,
            ipc::open_url::open_model_folder,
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
            ipc::settings::get_ion_defaults,
            ipc::settings::keep_setting_value,
            ipc::settings::use_ion_default,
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
            ipc::settings::set_autostart_recovery,
            ipc::settings::uninstall_autostart,
            ipc::settings::stop_autostart_server,
            ipc::settings::read_autostart_log,
            ipc::policy::get_policy_stop,
            ipc::policy::acknowledge_policy_stop,
            ipc::policy::list_controls,
        ])
        .build(tauri::generate_context!())
        .expect("error while building ion")
        .run(move |app, event| {
            // The managed server must not outlive ion.
            if let tauri::RunEvent::Exit = event {
                tauri::async_runtime::block_on(ipc::server::stop_on_exit(app));
                logging::event(
                    tracing::Level::INFO,
                    logging::Component::App,
                    "ion shut down.",
                    None,
                );
                drop(guard.take());
            }
        });
}

#[cfg(test)]
mod tests {
    use super::should_maximize;

    #[test]
    fn a_work_area_of_the_design_size_or_larger_keeps_the_window_size() {
        assert!(!should_maximize((1840.0, 1000.0)));
        assert!(!should_maximize((1920.0, 1040.0)));
        assert!(!should_maximize((2560.0, 1400.0)));
    }

    #[test]
    fn a_work_area_short_in_either_dimension_maximizes() {
        // 1920x1080 at 125% scaling, less a 48 px taskbar.
        assert!(should_maximize((1536.0, 825.6)));
        // A 13-inch MacBook Air: 1470x956 less the menu bar.
        assert!(should_maximize((1470.0, 919.0)));
        assert!(should_maximize((1839.5, 1200.0)), "too narrow only");
        assert!(should_maximize((2560.0, 999.0)), "too short only");
    }
}
