use crate::discord_rpc;
use tauri::AppHandle;

const DISCORD_APP_ID: &str = "1579429653716926567";

#[tauri::command]
pub fn discord_connect(_app: AppHandle) -> Result<(), String> {
    println!("Discord RPC connect requested for app ID: {DISCORD_APP_ID}");
    Ok(())
}

#[tauri::command]
pub fn discord_clear_presence(_app: AppHandle) -> Result<(), String> {
    println!("Clearing Discord presence");
    Ok(())
}

#[tauri::command]
pub fn discord_status() -> Result<bool, String> {
    Ok(false)
}

#[tauri::command]
pub fn discord_set_game(name: String) -> Result<(), String> {
    discord_rpc::set_game(&name)
}

#[tauri::command]
pub fn discord_set_idle() -> Result<(), String> {
    discord_rpc::set_idle()
}

#[tauri::command]
pub fn discord_toggle_presence(enabled: bool, app: AppHandle) -> Result<(), String> {
    if enabled {
        discord_connect(app.clone())?;
        println!("Discord presence enabled");
    } else {
        discord_clear_presence(app.clone())?;
        println!("Discord presence disabled");
    }
    Ok(())
}
