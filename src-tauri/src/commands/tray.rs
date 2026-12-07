use serde::{Deserialize, Serialize};

use tauri::Manager;
use tauri::Window;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrayMenuItem {
    pub label: String,
    pub clicked: bool,
}

#[tauri::command]
pub fn setup_tray() -> Result<String, String> {
    tauri::plugin::tray::Builder::new()
        .with_menu(
            tauri::plugin::tray::TrayIconBuilder::new()
                .with_menu(
                    tauri::plugin::tray::TrayMenuBuilder::new()
                        .add_item(tauri::plugin::tray::TrayMenuItem::new("Show", || {}).build()?)
                        .add_item(tauri::plugin::tray::TrayMenuItem::new("Hide", || {}).build()?)
                        .add_native_separator()?
                        .add_item(tauri::plugin::tray::TrayMenuItem::new("Exit", || {}).build()?)
                        .build()?
                )
                .with_icon("icons/32x32.png")
                .build()?
        )
        .build()
        .map_err(|e| format!("Failed to setup tray: {e}"))?;

    Ok("tray setup complete".into())
}

#[tauri::command]
pub fn minimize_to_tray() -> Result<String, String> {
    // This will be called from the React side to minimize to tray
    Ok("minimized to tray".into())
}

#[tauri::command]
pub fn focus_window() -> Result<String, String> {
    // This will be called from the React side to focus the window
    Ok("window focused".into())
}

#[tauri::command]
pub fn exit_app() -> Result<String, String> {
    std::process::exit(0);
    Ok("app exited".into())
}