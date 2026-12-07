use tauri::Manager;

#[tauri::command]
pub fn check_for_updates(app: tauri::AppHandle) {
    let _ = app.emit("tauri:updater:check", ());
}

/// Download and install an available update.
#[tauri::command]
pub fn download_and_install_update(app: tauri::AppHandle) {
    let _ = app.emit("tauri:updater:install", ());
}