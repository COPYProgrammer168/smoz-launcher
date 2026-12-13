use tauri::{
    menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu},
    tray::TrayIconBuilder,
    AppHandle, Emitter, Manager,
};

use crate::audio::engine::AudioEngine;
use crate::clips::{ClipBufferService, ClipSettings};

pub fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        if let Err(error) = window.unminimize() {
            eprintln!("[window] failed to unminimize: {error}");
        }
        if let Err(error) = window.show() {
            eprintln!("[window] failed to show: {error}");
        }
        if let Err(error) = window.set_focus() {
            eprintln!("[window] failed to focus: {error}");
        }
    }
}

#[tauri::command]
pub fn end_launcher(app: AppHandle) {
    app.exit(0);
}

pub fn setup_tray(app: &AppHandle) -> tauri::Result<()> {
    let settings = ClipSettings::load(app);
    let save_1 = CheckMenuItem::with_id(
        app,
        "save-length-1",
        "1 minute",
        true,
        settings.save_length_minutes == 1,
        None::<&str>,
    )?;
    let save_2 = CheckMenuItem::with_id(
        app,
        "save-length-2",
        "2 minutes",
        true,
        settings.save_length_minutes == 2,
        None::<&str>,
    )?;
    let save_3 = CheckMenuItem::with_id(
        app,
        "save-length-3",
        "3 minutes",
        true,
        settings.save_length_minutes == 3,
        None::<&str>,
    )?;
    let save_5 = CheckMenuItem::with_id(
        app,
        "save-length-5",
        "5 minutes",
        true,
        settings.save_length_minutes == 5,
        None::<&str>,
    )?;
    let save_length = Submenu::with_items(
        app,
        "Save last",
        true,
        &[&save_1, &save_2, &save_3, &save_5],
    )?;

    let show = MenuItem::with_id(app, "show", "Show SMOZ", true, None::<&str>)?;
    let voice_on = MenuItem::with_id(
        app,
        "voice-denoise-on",
        "Voice denoise: On",
        true,
        None::<&str>,
    )?;
    let voice_off = MenuItem::with_id(
        app,
        "voice-denoise-off",
        "Voice denoise: Off",
        true,
        None::<&str>,
    )?;
    let separator = PredefinedMenuItem::separator(app)?;
    let exit = MenuItem::with_id(app, "exit", "Exit", true, None::<&str>)?;
    let menu = Menu::with_items(
        app,
        &[
            &show,
            &voice_on,
            &voice_off,
            &save_length,
            &separator,
            &exit,
        ],
    )?;
    let items = [save_1, save_2, save_3, save_5];

    let mut builder = TrayIconBuilder::with_id("smoz-tray")
        .menu(&menu)
        .show_menu_on_left_click(true)
        .on_menu_event(move |app, event| {
            let id = event.id().as_ref();
            if id == "show" {
                show_main_window(app);
                return;
            }
            if id == "exit" {
                end_launcher(app.clone());
                return;
            }
            if id == "voice-denoise-on" || id == "voice-denoise-off" {
                let result = app
                    .try_state::<AudioEngine>()
                    .ok_or_else(|| "Voice engine is unavailable.".to_owned())
                    .and_then(|engine| {
                        if id == "voice-denoise-on" {
                            engine.start_saved()
                        } else {
                            engine.stop()
                        }
                    });
                if let Err(error) = result {
                    if let Err(emit_error) = app.emit("voice-engine-error", error) {
                        eprintln!("[voice] could not emit tray error: {emit_error}");
                    }
                }
                return;
            }
            let minutes = match id {
                "save-length-1" => 1,
                "save-length-2" => 2,
                "save-length-3" => 3,
                "save-length-5" => 5,
                _ => return,
            };
            for (index, item) in items.iter().enumerate() {
                let _ = item.set_checked([1, 2, 3, 5][index] == minutes);
            }
            let mut settings = ClipSettings::load(app);
            settings.save_length_minutes = minutes;
            if let Some(service) = app.try_state::<ClipBufferService>() {
                match service.apply_settings(app, settings) {
                    Ok(status) => {
                        let _ = app.emit("clip-buffer-status", status);
                    }
                    Err(error) => {
                        let _ = app.emit("clip-error", error);
                    }
                }
            }
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    Ok(())
}
