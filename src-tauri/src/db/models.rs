use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Game {
    pub id: String,
    pub name: String,
    pub exe_path: String,
    pub args: String,
    pub cover_path: Option<String>,
    pub banner_path: Option<String>,
    pub is_favorite: bool,
    pub run_as_admin: bool,
    pub added_at: String,
    pub last_played: Option<String>,
    pub watch_process: Option<String>,
    pub install_folder: String,
    #[serde(default)]
    pub auto_record: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameInput {
    pub name: String,
    pub exe_path: String,
    #[serde(default)]
    pub args: Option<String>,
    #[serde(default)]
    pub cover_path: Option<String>,
    #[serde(default)]
    pub banner_path: Option<String>,
    #[serde(default)]
    pub is_favorite: Option<bool>,
    #[serde(default)]
    pub run_as_admin: Option<bool>,
    #[serde(default)]
    pub watch_process: Option<String>,
    #[serde(default)]
    pub install_folder: Option<String>,
    #[serde(default)]
    pub auto_record: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkApp {
    pub id: String,
    pub name: String,
    pub exe_path: String,
    pub args: String,
    pub icon_path: Option<String>,
    pub added_at: String,
    pub last_launched: Option<String>,
    pub launch_effect: Option<String>,
    pub total_seconds: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkAppInput {
    pub name: String,
    pub exe_path: String,
    #[serde(default)]
    pub args: Option<String>,
    #[serde(default)]
    pub icon_path: Option<String>,
    #[serde(default)]
    pub launch_effect: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Collection {
    pub id: String,
    pub name: String,
    pub description: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CollectionInput {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub id: String,
    pub game_id: String,
    pub started_at: String,
    pub ended_at: Option<String>,
    pub duration_seconds: i64,
    pub heartbeat_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionInput {
    pub started_at: String,
    pub ended_at: Option<String>,
    pub duration_seconds: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Recording {
    pub id: String,
    pub game_id: Option<String>,
    #[serde(default)]
    pub game_name: Option<String>,
    pub path: String,
    #[serde(default)]
    pub thumb_path: Option<String>,
    pub mode: String,
    pub auto: bool,
    #[serde(default)]
    pub audio: bool,
    pub duration_seconds: i64,
    pub size_bytes: i64,
    pub created_at: String,
}
