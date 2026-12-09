use serde::Serialize;
use tauri::AppHandle;
use tauri_plugin_updater::UpdaterExt;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub current_version: String,
    pub version: String,
    pub body: Option<String>,
    pub date: Option<String>,
}

#[tauri::command]
pub async fn check_for_updates(app: AppHandle) -> Result<Option<UpdateInfo>, String> {
    let update = app
        .updater()
        .map_err(|e| format!("Updater is not available: {e}"))?
        .check()
        .await
        .map_err(|e| format!("Could not check for updates: {e}"))?;

    Ok(update.map(|update| UpdateInfo {
        current_version: update.current_version,
        version: update.version,
        body: update.body,
        date: update.date.map(|date| date.to_string()),
    }))
}

#[tauri::command]
pub async fn download_and_install_update(app: AppHandle) -> Result<String, String> {
    let update = app
        .updater()
        .map_err(|e| format!("Updater is not available: {e}"))?
        .check()
        .await
        .map_err(|e| format!("Could not check for updates: {e}"))?;

    let Some(update) = update else {
        return Ok("You are already on the latest version.".into());
    };

    let version = update.version.clone();
    update
        .download_and_install(|_, _| {}, || {})
        .await
        .map_err(|e| format!("Could not install update {version}: {e}"))?;

    app.restart();
}
