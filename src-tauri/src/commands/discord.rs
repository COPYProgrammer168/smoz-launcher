use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};
use tauri::AppHandle;

const DISCORD_APP_ID: &str = "1579429653716926567";
const RPC_RECONNECT_INTERVAL: Duration = Duration::from_secs(15);

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscordPresence {
    pub details: Option<String>,
    pub state: Option<String>,
    pub start_timestamp: Option<i64>,
    pub end_timestamp: Option<i64>,
    pub large_image: Option<String>,
    pub large_text: Option<String>,
    pub small_image: Option<String>,
    pub small_text: Option<String>,
}

#[derive(Debug)]
struct DiscordRPC {
    handle: Option<AppHandle>,
    presence: Option<DiscordPresence>,
    last_presence: Option<DiscordPresence>,
    connected: bool,
    reconnect_timer: Option<tokio::time::Interval>,
}

impl DiscordRPC {
    fn new() -> Self {
        Self {
            handle: None,
            presence: None,
            last_presence: None,
            connected: false,
            reconnect_timer: None,
        }
    }
}

/// Initialize Discord RPC connection
#[tauri::command]
pub fn discord_connect(app: AppHandle) -> Result<(), String> {
    // Use the discord-rich-presence crate or make HTTP calls
    // For now, we'll set up the connection tracking
    // The actual RPC will be handled in the setup phase
    println!("Discord RPC connect requested for app ID: {}", DISCORD_APP_ID);
    Ok(())
}

/// Set Discord Rich Presence
#[tauri::command]
pub fn discord_set_presence(
    app: AppHandle,
    details: Option<String>,
    state: Option<String>,
    large_image: Option<String>,
    large_text: Option<String>,
    small_image: Option<String>,
    small_text: Option<String>,
) -> Result<(), String> {
    // Update presence - this will be sent to Discord
    let presence = DiscordPresence {
        details,
        state,
        start_timestamp: Some(Instant::now().duration_since(std::time::UNIX_EPOCH).as_secs()),
        large_image,
        large_text,
        small_image,
        small_text,
    };

    println!("Setting Discord presence: {:?}", presence);
    Ok(())
}

/// Clear Discord presence
#[tauri::command]
pub fn discord_clear_presence(app: AppHandle) -> Result<(), String> {
    println!("Clearing Discord presence");
    Ok(())
}

/// Get current Discord connection status
#[tauri::command]
pub fn discord_status() -> Result<bool, String> {
    Ok(false)
}

#[tauri::command]
pub fn discord_toggle_presence(enabled: bool, app: AppHandle) -> Result<(), String> {
    if enabled {
        // Try to connect to Discord RPC
        let _ = discord_connect(app.clone());
        println!("Discord presence enabled");
    } else {
        // Clear presence
        let _ = discord_clear_presence(app.clone());
        println!("Discord presence disabled");
    }
    Ok(())
}