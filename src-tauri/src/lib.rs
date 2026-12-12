mod commands;
mod db;
pub mod metrics;
pub mod overlay;
pub mod state;

use std::collections::HashMap;
use std::sync::Mutex;

use tauri::Manager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_store::Builder::default().build())
        .plugin(tauri_plugin_updater::Builder::default().build())
        .plugin(tauri_plugin_process::init())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, shortcut, event| {
                    if event.state == tauri_plugin_global_shortcut::ShortcutState::Pressed {
                        if let Some(service) = app.try_state::<overlay::OverlayService>() {
                            service.handle_shortcut(app, shortcut);
                        }
                    }
                })
                .build(),
        )
        .setup(|app| {
            let data_dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&data_dir)?;
            let connection = db::open(data_dir.join("smoz.db")).map_err(std::io::Error::other)?;
            commands::sessions::recover_stale(&connection);
            commands::apps::recover_stale_app_sessions(&connection);

            app.manage(state::AppState {
                db: Mutex::new(connection),
                running: Mutex::new(HashMap::new()),
            });
            app.manage(metrics::MetricsService::new());
            let overlay_settings = overlay::OverlayService::load_settings(app.handle());
            app.manage(overlay::OverlayService::new(overlay_settings));
            commands::launch::start_monitor(app.handle().clone());
            overlay::OverlayService::initialize(app.handle());

            // Closing the launcher window must shut the app down completely.
            // The hidden overlay window otherwise keeps the process alive, so
            // it would linger in Task Manager after the user quits.
            if let Some(main_window) = app.get_webview_window("main") {
                let handle = app.handle().clone();
                main_window.on_window_event(move |event| {
                    if matches!(event, tauri::WindowEvent::CloseRequested { .. }) {
                        if let Some(overlay) = handle.get_webview_window("overlay") {
                            let _ = overlay.close();
                        }
                        handle.exit(0);
                    }
                });
            }

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::apps::list_apps,
            commands::apps::create_app,
            commands::apps::update_app,
            commands::apps::delete_app,
            commands::apps::launch_app,
            commands::apps::extract_app_icon,
            commands::startup::get_startup_enabled,
            commands::startup::set_startup_enabled,
            commands::games::list_games,
            commands::games::get_game,
            commands::games::create_game,
            commands::games::update_game,
            commands::games::set_game_favorite,
            commands::games::delete_game,
            commands::games::open_game_location,
            commands::gpu::list_gpus,
            commands::gpu::get_gpu_preference,
            commands::gpu::set_gpu_preference,
            commands::gpu::clear_gpu_preference,
            commands::gpu::get_gpu_preferences_bulk,
            commands::gpu::set_gpu_preferences_bulk,
            commands::gpu::open_windows_graphics_settings,
            commands::collections::list_collections,
            commands::collections::get_collection,
            commands::collections::create_collection,
            commands::collections::update_collection,
            commands::collections::delete_collection,
            commands::collections::add_game_to_collection,
            commands::collections::remove_game_from_collection,
            commands::collections::games_in_collection,
            commands::collections::collections_for_game,
            commands::sessions::list_sessions,
            commands::sessions::get_session,
            commands::sessions::start_session,
            commands::sessions::end_session,
            commands::sessions::update_session,
            commands::sessions::delete_session,
            commands::sessions::total_playtime,
            commands::files::import_image,
            commands::files::delete_image,
            commands::files::scan_folder,
            commands::export_import::export_backup,
            commands::export_import::import_backup,
            commands::launch::launch_game,
            commands::launch::active_sessions,
            commands::launch::end_active_session,
            commands::stats::get_stats,
            commands::artwork::search_artwork,
            commands::artwork::artwork_for_game,
            commands::artwork::download_artwork,
            commands::updater::check_for_updates,
            commands::updater::download_and_install_update,
            commands::discord::discord_toggle_presence,
            commands::discord::discord_status,
            commands::metrics::set_overlay_enabled,
            commands::metrics::set_metrics_interval,
            commands::metrics::get_metrics_status,
            commands::metrics::get_latest_metrics,
            commands::metrics::get_metrics_diagnostics,
            commands::metrics::enable_fps_capture,
            overlay::get_overlay_status,
            overlay::set_overlay_settings,
            overlay::overlay_set_content_size,
        ])
        .build(tauri::generate_context!())
        .expect("error while building SMOZ Launcher")
        .run(|app_handle, event| {
            if let tauri::RunEvent::Exit = event {
                if let Some(overlay) = app_handle.try_state::<overlay::OverlayService>() {
                    overlay.shutdown(app_handle);
                }
                if let Some(metrics) = app_handle.try_state::<metrics::MetricsService>() {
                    metrics.shutdown();
                }
            }
        });
}
