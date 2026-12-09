use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::Instant;

use rusqlite::Connection;

#[derive(Debug, Clone)]
pub struct TrackedGame {
    pub game_id: String,
    pub session_id: String,
    pub root_pid: Option<u32>,
    pub job_handle: Option<usize>,
    pub exe_name: String,
    pub watch_process: Option<String>,
    pub baseline: HashSet<u32>,
    pub install_folder: String,
    pub started_at: String,
    pub last_heartbeat: Instant,
    pub game_seen: bool,
    pub last_game_seen: Instant,
    pub tracked_pids: HashSet<u32>,
}

pub struct AppState {
    pub db: Mutex<Connection>,
    pub running: Mutex<HashMap<String, TrackedGame>>,
}
