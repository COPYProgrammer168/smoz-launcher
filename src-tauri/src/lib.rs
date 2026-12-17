pub mod audio;
pub mod clips;
mod commands;
mod db;
mod discord_rpc;
pub mod game_filter;
pub mod metrics;
pub mod overlay;
pub mod recording;
pub mod state;

use std::collections::HashSet;
use std::sync::Mutex;

use tauri::Manager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            commands::tray::show_main_window(app);
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_store::Builder::default().build())
        .plugin(tauri_plugin_updater::Builder::default().build())
        .plugin(tauri_plugin_process::init())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, shortcut, event| {
                    if event.state == tauri_plugin_global_shortcut::ShortcutState::Pressed {
                        if let Some(service) = app.try_state::<clips::ClipBufferService>() {
                            if service.handle_shortcut(app, shortcut) {
                                return;
                            }
                        }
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
            let live_sessions = commands::launch::collect_live_sessions(&connection);
            let keep_sessions = live_sessions
                .iter()
                .map(|session| session.session_id.clone())
                .collect::<HashSet<_>>();
            commands::sessions::recover_stale(&connection, &keep_sessions);
            commands::apps::recover_stale_app_sessions(&connection);

            let running = live_sessions
                .into_iter()
                .map(|mut session| {
                    session.track.session_id = session.session_id;
                    (session.game_id, session.track)
                })
                .collect();
            app.manage(state::AppState {
                db: Mutex::new(connection),
                running: Mutex::new(running),
            });
            let audio_engine = audio::engine::AudioEngine::new(
                app.handle().clone(),
                data_dir.join("voice-audio-settings.json"),
            )
            .map_err(std::io::Error::other)?;
            app.manage(audio_engine.clone());
            std::thread::Builder::new()
                .name("smoz-voice-autostart".to_owned())
                .spawn(move || {
                    if let Err(error) = audio_engine.start_automatically() {
                        eprintln!("[voice] could not auto-start denoising: {error}");
                    }
                })?;
            app.manage(metrics::MetricsService::new());
            app.manage(recording::RecorderService::default());
            app.manage(clips::ClipBufferService::new());
            commands::tray::setup_tray(app.handle())?;
            // Crash recovery: kill an orphaned clip encoder and wipe segments.
            clips::buffer::recover_orphans(app.handle());
            let clip_settings = clips::ClipSettings::load(app.handle());
            if let Some(service) = app.try_state::<clips::ClipBufferService>() {
                if let Some(error) = service.register_hotkey(app.handle(), &clip_settings) {
                    eprintln!("[clips] hotkey unavailable: {error}");
                }
            }
            let overlay_settings = overlay::OverlayService::load_settings(app.handle());
            app.manage(overlay::OverlayService::new(overlay_settings));
            let filter_settings = game_filter::GameFilterService::load_settings(app.handle());
            app.manage(game_filter::GameFilterService::new(filter_settings));
            commands::launch::start_monitor(app.handle().clone());
            overlay::OverlayService::initialize(app.handle());
            game_filter::GameFilterService::initialize(app.handle());

            if let Some(main_window) = app.get_webview_window("main") {
                let window = main_window.clone();
                main_window.on_window_event(move |event| {
                    if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                        api.prevent_close();
                        if let Err(error) = window.minimize() {
                            eprintln!("[window] failed to minimize after close request: {error}");
                        }
                    }
                });
            }

            discord_rpc::start();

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
            commands::tray::end_launcher,
            commands::audio::list_audio_devices,
            commands::audio::open_vb_audio_download,
            commands::audio::get_audio_engine_state,
            commands::audio::start_denoise,
            commands::audio::stop_denoise,
            commands::audio::set_params,
            commands::audio::set_noise_gate,
            commands::audio::set_audio_preferences,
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
            commands::discord::discord_set_game,
            commands::discord::discord_set_idle,
            commands::metrics::set_overlay_enabled,
            commands::metrics::set_metrics_interval,
            commands::metrics::get_metrics_status,
            commands::metrics::get_latest_metrics,
            commands::metrics::get_metrics_diagnostics,
            commands::metrics::enable_fps_capture,
            commands::recording::start_recording,
            commands::recording::stop_recording,
            commands::recording::get_recording_status,
            commands::recording::get_recording_health,
            commands::recording::list_capture_windows,
            commands::recordings::list_recordings,
            commands::recordings::delete_recording,
            commands::recordings::open_recording,
            commands::recordings::reveal_recording,
            clips::commands::clip_buffer_status,
            clips::commands::clip_storage_usage,
            clips::commands::clip_save,
            clips::commands::clip_set_save_length,
            clips::commands::clip_debug_state,
            clips::commands::get_clip_settings,
            clips::commands::set_clip_settings,
            clips::commands::list_clips,
            clips::commands::delete_clip,
            clips::commands::toggle_clip_favorite,
            clips::commands::open_clip,
            clips::commands::trim_clip,
            clips::commands::export_clip_edit,
            clips::commands::save_clip_edit,
            clips::commands::export_clip,
            clips::commands::rename_clip,
            clips::commands::recycle_clip,
            clips::commands::copy_clip_file,
            clips::commands::cleanup_clip_storage,
            overlay::get_overlay_status,
            overlay::set_overlay_settings,
            overlay::overlay_set_content_size,
            overlay::set_overlay_settings_panel_open,
            game_filter::get_filter_state,
            game_filter::set_filter_settings,
            game_filter::reset_filter_settings,
            game_filter::set_filter_panel_open,
            commands::boost::get_scan_state,
            commands::boost::run_virus_scan,
            commands::boost::get_boost_state,
            commands::boost::run_system_boost,
            commands::launch::hide_launcher_window,
        ])
        .build(tauri::generate_context!())
        .expect("error while building SMOZ Launcher")
        .run(|app_handle, event| {
            if let tauri::RunEvent::Exit = event {
                if let Some(audio) = app_handle.try_state::<audio::engine::AudioEngine>() {
                    if let Err(error) = audio.stop() {
                        eprintln!("[voice] could not stop audio engine: {error}");
                    }
                }
                if let Some(recorder) = app_handle.try_state::<recording::RecorderService>() {
                    let _ = recorder.stop(app_handle);
                }
                if let Some(clips) = app_handle.try_state::<clips::ClipBufferService>() {
                    clips.stop(app_handle);
                }
                if let Some(overlay) = app_handle.try_state::<overlay::OverlayService>() {
                    overlay.shutdown(app_handle);
                }
                if let Some(filter) = app_handle.try_state::<game_filter::GameFilterService>() {
                    filter.shutdown();
                }
                if let Some(metrics) = app_handle.try_state::<metrics::MetricsService>() {
                    metrics.shutdown();
                }
            }
        });
}
