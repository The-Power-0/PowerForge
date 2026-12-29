pub mod backend;

use backend::{
    blue_light, commands, nitro_guard, nitro_key, service_pipe, single_instance, smart_charge,
    state::BackendState,
};
use tauri::Manager;

// Startup preferences and explicit setting changes share the same gate.
// The webview never waits for firmware or service recovery on its setup thread.
pub(crate) static STARTUP_SETTINGS: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    if single_instance::activate_existing_instance() {
        return;
    }

    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            commands::runtime_shell,
            commands::get_backend_contract,
            commands::get_service_status,
            commands::get_capability_snapshot,
            commands::get_control_snapshot,
            commands::get_live_control_snapshot,
            commands::get_telemetry_snapshot,
            commands::get_backend_poll_snapshot,
            commands::get_backend_bootstrap,
            commands::get_persistence_status,
            commands::get_update_status,
            commands::check_for_updates,
            commands::stage_update_download,
            commands::install_staged_update,
            commands::show_update_notification,
            commands::append_performance_log,
            commands::apply_blue_light_filter,
            commands::apply_smart_charging,
            commands::apply_auto_refresh_rate,
            commands::set_nvidia_telemetry_enabled,
            commands::save_control_snapshot,
            commands::reset_control_snapshot,
            commands::apply_power_profile,
            commands::apply_gpu_tuning,
            commands::apply_fan_profile,
            commands::apply_custom_fan_curves,
            commands::apply_boot_logo
        ])
        .setup(move |app| {
            let config_root = app.path().app_config_dir()?;
            let backend_state = BackendState::load(config_root)
                .map_err(|error| -> Box<dyn std::error::Error> { error })?;
            let settings = backend_state.controls().personal_settings;
            let saved_blue_light_state = settings.blue_light_filter_enabled;
            let saved_smart_charge_state = settings.smart_charging_enabled;
            let saved_nvidia_telemetry_state = settings.nvidia_telemetry_enabled;
            app.manage(backend_state);
            nitro_guard::check()?;
            nitro_key::start(app.handle().clone());

            let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel(0);
            tauri::async_runtime::spawn_blocking(move || {
                let _guard = STARTUP_SETTINGS.lock().unwrap_or_else(|e| e.into_inner());
                let _ = ready_tx.send(());
                if let Err(error) = blue_light::sync_saved_state(saved_blue_light_state) {
                    eprintln!("PowerForge blue-light sync failed during startup: {error}");
                }
                let smart_charge_sync = match service_pipe::apply_smart_charging(saved_smart_charge_state, true)
                {
                    Ok(_) => Ok(()),
                    Err(service_error) => tauri::async_runtime::block_on(smart_charge::sync_saved_state(
                        saved_smart_charge_state,
                    ))
                    .map(|_| ())
                    .map_err(|desktop_error| {
                        format!(
                            "service path failed: {service_error}; desktop fallback failed: {desktop_error}"
                        )
                    }),
                };
                if let Err(error) = smart_charge_sync {
                    eprintln!("PowerForge smart-charge sync failed during startup: {error}");
                }
                if let Err(error) = service_pipe::apply_telemetry_settings(saved_nvidia_telemetry_state)
                {
                    eprintln!("PowerForge NVIDIA telemetry sync failed during startup: {error}");
                }

            });
            // Wait only for the background worker to claim the settings gate.
            let _ = ready_rx.recv();

            if cfg!(debug_assertions) {
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.set_title("PowerForge Control [DEV]");
                }

                app.handle().plugin(
                    tauri_plugin_log::Builder::default()
                        .level(log::LevelFilter::Info)
                        .build(),
                )?;
            }

            if let Some(window) = app.get_webview_window("main") {
                let _ = window.show();
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
