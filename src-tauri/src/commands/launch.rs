use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use rusqlite::OptionalExtension;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::commands::games::{map_game, COLUMNS as GAME_COLUMNS};
use crate::commands::sessions as session_db;
use crate::db::models::{Game, Session};
use crate::db::{self};
use crate::state::{AppState, TrackedGame};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionEvent {
    pub game_id: String,
    pub session_id: String,
    pub elapsed_seconds: i64,
}

fn process_snapshot() -> HashMap<u32, (u32, String)> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };

    let mut result = HashMap::new();
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return result;
        };
        if snapshot.is_invalid() {
            return result;
        }
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snapshot, &mut entry).is_err() {
            let _ = CloseHandle(snapshot);
            return result;
        }
        loop {
            let name = String::from_utf16_lossy(&entry.szExeFile)
                .trim_end_matches('\0')
                .to_string();
            result.insert(entry.th32ProcessID, (entry.th32ParentProcessID, name));
            if Process32NextW(snapshot, &mut entry).is_err() {
                break;
            }
        }
        let _ = CloseHandle(snapshot);
    }
    result
}

fn is_descendant(pid: u32, root: u32, snapshot: &HashMap<u32, (u32, String)>) -> bool {
    let mut current = pid;
    for _ in 0..40 {
        match snapshot.get(&current) {
            Some((parent, _)) if *parent == root => return true,
            Some((parent, _)) if *parent != 0 && *parent != current => current = *parent,
            _ => return false,
        }
    }
    false
}

fn is_alive(track: &TrackedGame, snapshot: &HashMap<u32, (u32, String)>) -> bool {
    if let Some(root) = track.root_pid {
        if snapshot.contains_key(&root) {
            return true;
        }
        if snapshot
            .keys()
            .any(|pid| is_descendant(*pid, root, snapshot))
        {
            return true;
        }
    }
    // Fallback: check by install folder process presence
    snapshot.iter().any(|(pid, (_, name))| {
        !track.baseline.contains(pid) && name.eq_ignore_ascii_case(&track.exe_name)
    })
}

/// Get the install folder for a game (the folder containing the exe)
fn get_install_folder(exe_path: &str) -> String {
    Path::new(exe_path)
        .parent()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|| "C:\\".to_string())
}

/// Spawn a game process using a Job Object on Windows so all child processes are tracked.
/// Returns the root PID and the Job Object handle.
#[cfg(windows)]
fn spawn_process_with_job(game: &Game) -> Result<(u32, windows::Win32::System::Job::JobObject), String> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Job::{
        AssignProcessToJobObject, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
    };
    use windows::Win32::System::Threading::CREATE_NEW_CONSOLE;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::PCWSTR;

    let exe_path = &game.exe_path;
    let args = &game.args;
    let working_dir = Path::new(exe_path)
        .parent()
        .unwrap_or_else(|| Path::new("C:\\"))
        .to_string_lossy()
        .into_owned();

    // Create the job object
    let job = match windows::Win32::System::Job::JobObject::open(false) {
        Ok(j) => j,
        Err(_) => {
            // Fallback to regular spawn if job creation fails
            let child = Command::new(exe_path)
                .args(parse_args(args))
                .current_dir(&working_dir)
                .spawn()
                .map_err(|e| format!("Could not start {}: {e}", game.name))?;
            let pid = child.id();
            // Return a PID with a dummy job handle
            return Ok((pid, windows::Win32::System::Job::JobObject::default()));
        }
    };

    // Build the command line for CreateProcessW
    let wide_exe: Vec<u16> = exe_path.encode_utf16().chain(std::iter::once(0)).collect();
    let wide_args: Vec<u16> = args.encode_utf16().chain(std::iter::once(0)).collect();

    let mut startup_info = std::mem::zeroed();
    startup_info.cb = std::mem::size_of::<windows::Win32::System::Threading::STARTUPINFOW>() as u32;
    startup_info.dwFlags = windows::Win32::System::Threading::STARTF_USESHOWWINDOW;
    startup_info.wShowWindow = SW_SHOWNORMAL;

    let mut process_info = std::mem::zeroed();

    let result = unsafe {
        CreateProcessW(
            PCWSTR(wide_exe.as_ptr()),
            PCWSTRL(wide_args.as_ptr()),
            None,
            None,
            false,
            CREATE_NEW_CONSOLE,
            None,
            PCWSTR(working_dir.as_ptr()),
            &mut startup_info,
            &mut process_info,
        )
    };

    let pid = process_info.dwProcessId;

    // Associate the process with the job object
    let _ = unsafe {
        AssignProcessToJobObject(job.as_raw(), windows::core::HANDLE(process_info.dwProcessId))
    };

    Ok((pid, job))
}

#[cfg(not(windows))]
fn spawn_process_with_job(game: &Game) -> Result<(u32, windows::Win32::System::Job::JobObject), String> {
    let child = Command::new(&game.exe_path)
        .args(parse_args(&game.args))
        .spawn()
        .map_err(|e| format!("Could not start {}: {e}", game.name))?;
    let pid = child.id();
    Ok((pid, windows::Win32::System::Job::JobObject::default()))
}

/// Regular spawn (used as fallback when job object isn't available)
#[cfg(windows)]
fn spawn_process_regular(game: &Game) -> Result<Option<u32>, String> {
    let child = Command::new(&game.exe_path)
        .args(parse_args(&game.args))
        .current_dir(
            Path::new(&game.exe_path)
                .parent()
                .unwrap_or_else(|| Path::new("C:\\")),
        )
        .spawn()
        .map_err(|e| format!("Could not start {}: {e}", game.name))?;
    Ok(Some(child.id()))
}

#[cfg(not(windows))]
fn spawn_process_regular(game: &Game) -> Result<Option<u32>, String> {
    let child = Command::new(&game.exe_path)
        .args(parse_args(&game.args))
        .spawn()
        .map_err(|e| format!("Could not start {}: {e}", game.name))?;
    Ok(Some(child.id()))
}

/// Parse command-line arguments, respecting quoted strings
fn parse_args(input: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    for ch in input.trim().chars() {
        match ch {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !current.is_empty() {
                    args.push(std::mem::take(&mut current));
                }
            }
            c => current.push(c),
        }
    }
    if !current.is_empty() {
        args.push(current);
    }
    args
}

#[cfg(windows)]
fn find_install_folder(exe_path: &str) -> String {
    let exe = Path::new(exe_path);
    exe.parent()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|| "C:\\".to_string())
}

#[cfg(not(windows))]
fn find_install_folder(exe_path: &str) -> String {
    exe_path.to_string()
}

/// Check if any tracked process is still alive via the Job Object
#[cfg(windows)]
fn check_job_object_alive(job: windows::Win32::System::Job::JobObject) -> bool {
    use windows::Win32::System::Job::JOBOBJECT_BASIC_ACCOUNTING_INFORMATION;
    use windows::Win32::Foundation::CloseHandle;

    let mut accounting = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
    let result = unsafe {
        job.query_basic_job_object(
            windows::Win32::System::Job::JobObjectBasicAccountingInformation,
            Some(&mut accounting),
        )
    };

    match result {
        Ok(_) => accounting.ActiveProcesses > 0,
        Err(_) => false,
    }
}

#[cfg(not(windows))]
fn check_job_object_alive(_job: windows::Win32::System::Job::JobObject) -> bool {
    false
}

/// Emits session-started or session-ended events
fn emit_session_event(
    app: &AppHandle,
    game_id: &str,
    session_id: &str,
    elapsed: i64,
    event: &str,
) {
    let _ = app.emit(
        event,
        SessionEvent {
            game_id: game_id.to_string(),
            session_id: session_id.to_string(),
            elapsed_seconds: elapsed,
        },
    );
}

/// End a session and emit the session-ended event
fn end_session_inner(
    id: String,
    app: &AppHandle,
    state: State<'_, AppState>,
) -> i64 {
    let track = state
        .running
        .lock()
        .map_err(|_| "Tracker unavailable.".to_string())?
        .remove(&id)
        .ok_or_else(|| "That game is not playing.".to_string())
        .unwrap_or_else(|_| {
            // Return 0 if not found
            emit_session_event(&app, &id, &id, 0, "session-ended");
            return 0;
        });

    let seconds = session_db::elapsed_seconds(&track.started_at);
    {
        let conn = db::lock_mutex(&state.db)?;
        session_db::finish(&conn, &track.session_id, seconds);
    }
    emit_session_event(&app, &track.game_id, &track.session_id, seconds, "session-ended");
    seconds
}

#[tauri::command]
pub fn launch_game(
    id: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Session, String> {
    let game = {
        let conn = db::lock_mutex(&state.db)?;
        conn.query_row(
            &format!("SELECT {GAME_COLUMNS} FROM games WHERE id = ?1"),
            rusqlite::params![id],
            map_game,
        )
        .optional()
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "That game no longer exists.".to_string())?
    };

    if state
        .running
        .lock()
        .map_err(|_| "Tracker unavailable.".to_string())?
        .contains_key(&id)
    {
        return Err(format!("{} is already playing.", game.name));
    }

    {
        let conn = db::lock_mutex(&state.db)?;
        let open: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sessions WHERE game_id = ?1 AND ended_at IS NULL)",
                rusqlite::params![id],
                |row| row.get(0),
            )
            .map_err(|e| e.to_string())?;
        if open {
            return Err(format!(
                "{} has an unfinished session. It will be closed on the next launch check.",
                game.name
            ));
        }
    }

    if !Path::new(&game.exe_path).is_file() {
        return Err("The executable could not be found. Update its path in Edit Game.".into());
    }

    let exe_name = Path::new(&game.exe_path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("game.exe")
        .to_string();
    let install_folder = get_install_folder(&game.exe_path);

    // If a "watch process" is configured for this game, use it
    let watch_process = game.watch_process.clone();

    let (root_pid, job_handle) = if !watch_process.is_empty() {
        // Use watch-process mode: spawn normally, watch for specific process name
        spawn_process_regular(&game)?
    } else {
        // Try job object first, fall back to regular spawn
        match spawn_process_with_job(&game) {
            Ok((pid, job)) => (pid, Some(job)),
            Err(_) => spawn_process_regular(&game)?,
        }
    };

    let baseline: HashSet<u32> = process_snapshot()
        .into_iter()
        .filter(|(_, (_, name))| name.eq_ignore_ascii_case(&exe_name))
        .map(|(pid, _)| pid)
        .collect();

    let session = {
        let conn = db::lock_mutex(&state.db)?;
        session_db::start(&conn, &id)?
    };

    state
        .running
        .lock()
        .map_err(|_| "Tracker unavailable.".to_string())?
        .insert(
            id.clone(),
            TrackedGame {
                game_id: id.clone(),
                session_id: session.id.clone(),
                root_pid,
                job_handle,
                exe_name,
                watch_process: watch_process.clone(),
                baseline,
                install_folder,
                started_at: session.started_at.clone(),
                last_heartbeat: Instant::now(),
                tracked_pids: baseline.clone(),
            },
        );

    let _ = app.emit(
        "session-started",
        SessionEvent {
            game_id: id,
            session_id: session.id.clone(),
            elapsed_seconds: 0,
        },
    );

    Ok(session)
}

#[tauri::command]
pub fn active_sessions(state: State<'_, AppState>) -> Result<Vec<String>, String> {
    Ok(state
        .running
        .lock()
        .map_err(|_| "Tracker unavailable.".to_string())?
        .keys()
        .cloned()
        .collect())
}

#[tauri::command]
pub fn end_active_session(
    id: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let seconds = end_session_inner(id, &app, state);
    Ok(())
}

/// End a session by game ID
#[tauri::command]
pub fn end_session_by_id(
    id: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let seconds = end_session_inner(id, &app, state);
    Ok(())
}

#[tauri::command]
pub fn start_session(game_id: String, state: State<'_, AppState>) -> Result<Session, String> {
    let conn = db::lock_mutex(&state.db)?;
    start(&conn, &game_id)
}

/// Monitor running games in a separate thread
pub fn start_monitor(app: AppHandle) {
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(2));

        let state = app.state::<AppState>();
        let ids: Vec<String> = match state.running.lock() {
            Ok(map) => map.keys().cloned().collect(),
            Err(_) => continue,
        };
        if ids.is_empty() {
            continue;
        }

        let snapshot = process_snapshot();

        for id in ids {
            let mut map: std::sync::MutexGuard<'_, HashMap<String, TrackedGame>> =
                match state.running.lock() {
                    Ok(map) => map,
                    Err(_) => break,
                };
            let Some(track) = map.get_mut(&id) else {
                continue;
            };

            // First check: Job Object tracking on Windows
            #[cfg(windows)]
            if let Some(job) = track.job_handle.as_ref() {
                if !check_job_object_alive(job.clone()) {
                    // Job object has no active processes - end session
                    let seconds = end_session_inner(id.clone(), &app, state.clone());
                    map.remove(&id);
                    drop(map);
                    continue;
                }
            }

            // Check if the tracked process is still alive
            if !is_alive(track, &snapshot) {
                // Process is dead - end session with grace period fallback
                let mut should_end = true;

                // Grace period: wait 60s and check if any new matching process appeared
                if track.install_folder != "C:\\" {
                    // Check for processes in the install folder
                    let mut new_pid_found = false;
                    for (pid, (_, name)) in &snapshot {
                        if !track.baseline.contains(pid)
                            && name.eq_ignore_ascii_case(&track.exe_name)
                        {
                            // Check if process is in install folder
                            let exe_path = format!("{}\\{}", track.install_folder, track.exe_name);
                            // Simple check - if process name matches, consider it attached
                            new_pid_found = true;
                            break;
                        }
                    }

                    if new_pid_found {
                        // A matching process was found - continue the session
                        should_end = false;
                    } else {
                        // No matching process found yet - check grace period
                        // If we've been tracking for less than 60s, keep waiting
                        // If 60s have passed with no new process, end the session
                        if track.last_heartbeat.elapsed() >= Duration::from_secs(60) {
                            should_end = true;
                        }
                    }
                }

                if should_end {
                    let seconds = end_session_inner(id.clone(), &app, state.clone());
                    map.remove(&id);
                    drop(map);
                    continue;
                } else {
                    // Continue monitoring - don't end the session
                    continue;
                }
            }

            if track.last_heartbeat.elapsed() >= Duration::from_secs(5) {
                track.last_heartbeat = Instant::now();
                let track = track.clone();
                drop(map);
                let conn = match db::lock_mutex(&state.db) {
                    Ok(c) => c,
                    Err(_) => continue,
                };
                let seconds = session_db::elapsed_seconds(&track.started_at);
                if let Ok(_) = session_db::heartbeat(&conn, &track.session_id, seconds) {
                    let _ = app.emit(
                        "session-tick",
                        SessionEvent {
                            game_id: track.game_id,
                            session_id: track.session_id,
                            elapsed_seconds: seconds,
                        },
                    );
                }
                let map = state.running.lock().unwrap_or_default();
                let t = map.get(&id).cloned();
                drop(map);
                let track = t?;
            }
        }
    });
}