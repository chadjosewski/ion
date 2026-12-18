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

/// Runs Ion without launch policy providers.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    run_with(Extensions::none())
}

/// Runs Ion with the launch policy providers in `extensions`: the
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
        "Ion started.",
        None,
    );
    tauri::Builder::default()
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
        .expect("error while building Ion")
        .run(move |app, event| {
            // The managed server must not outlive Ion.
            if let tauri::RunEvent::Exit = event {
                tauri::async_runtime::block_on(ipc::server::stop_on_exit(app));
                logging::event(
                    tracing::Level::INFO,
                    logging::Component::App,
                    "Ion shut down.",
                    None,
                );
                drop(guard.take());
            }
        });
}
