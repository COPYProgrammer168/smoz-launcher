use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::Instant;

use rusqlite::Connection;

#[derive(Debug, Clone)]
pub struct TrackedGame {
    pub game_id: String,
    pub session_id: String,
    pub game_name: String,
    pub root_pid: Option<u32>,
    pub job_handle: Option<usize>,
    pub exe_name: String,
    pub watch_process: Option<String>,
    pub baseline: HashSet<u32>,
    pub install_folder: String,
    pub auto_record: bool,
    pub auto_record_started: bool,
    pub started_at: String,
    pub last_heartbeat: Instant,
    pub game_seen: bool,
    /// Whether the configured watch process has appeared at least once.
    pub watch_seen: bool,
    pub last_game_seen: Instant,
    pub tracked_pids: HashSet<u32>,
    /// Real game process tree selected by the metrics service.
    pub game_pids: HashSet<u32>,
    /// The chosen primary game process. Liveness follows this PID so lingering
    /// children (anti-cheat helpers, crash handlers, conhost) cannot keep a
    /// session alive after the game itself exits.
    pub game_primary_pid: Option<u32>,
}

pub struct AppState {
    pub db: Mutex<Connection>,
    pub running: Mutex<HashMap<String, TrackedGame>>,
}
