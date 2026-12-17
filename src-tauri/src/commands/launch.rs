use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::commands::games::{derive_install_folder, normalize_watch, COLUMNS as GAME_COLUMNS};
use crate::commands::sessions as session_db;
use crate::db;
use crate::db::models::{Game, Session};
use crate::state::{AppState, TrackedGame};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionEvent {
    pub game_id: String,
    pub session_id: String,
    pub elapsed_seconds: i64,
}

// ---------------------------------------------------------------------------
// Windows helpers
// ---------------------------------------------------------------------------

#[cfg(windows)]
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub(crate) fn parse_args(input: &str) -> Vec<String> {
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

// PID -> (parent PID, exe name)
#[cfg(windows)]
pub(crate) fn process_snapshot() -> HashMap<u32, (u32, String)> {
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

#[cfg(not(windows))]
pub(crate) fn process_snapshot() -> HashMap<u32, (u32, String)> {
    HashMap::new()
}

fn is_descendant(pid: u32, root: u32, snap: &HashMap<u32, (u32, String)>) -> bool {
    // walk up the tree; root itself is also a match
    let mut cur = pid;
    for _ in 0..64 {
        if cur == root {
            return true;
        }
        match snap.get(&cur) {
            Some((p, _)) if *p != 0 && *p != cur => cur = *p,
            _ => return false,
        }
    }
    false
}

// ---------------------------------------------------------------------------
// Windows Job Object (correct Win32_System_JobObjects API)
// ---------------------------------------------------------------------------

#[cfg(windows)]
fn create_job() -> Option<usize> {
    use windows::core::PCWSTR;
    use windows::Win32::System::JobObjects::CreateJobObjectW;
    match unsafe { CreateJobObjectW(None, PCWSTR::null()) } {
        Ok(h) if !h.is_invalid() => Some(h.0 as usize),
        _ => None,
    }
}

#[cfg(windows)]
fn job_active_processes(job: usize) -> Option<u32> {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::JobObjects::{
        JobObjectBasicAccountingInformation, QueryInformationJobObject,
        JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
    };
    let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
    let r = unsafe {
        QueryInformationJobObject(
            Some(HANDLE(job as *mut core::ffi::c_void)),
            JobObjectBasicAccountingInformation,
            &mut info as *mut _ as *mut core::ffi::c_void,
            std::mem::size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
            None,
        )
    };
    match r {
        Ok(()) => Some(info.ActiveProcesses),
        Err(_) => None,
    }
}

#[cfg(windows)]
fn job_terminate(job: usize) {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::JobObjects::TerminateJobObject;
    unsafe {
        let _ = TerminateJobObject(HANDLE(job as *mut core::ffi::c_void), 0);
    }
}

#[cfg(windows)]
fn job_close(job: usize) {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    unsafe {
        let _ = CloseHandle(HANDLE(job as *mut core::ffi::c_void));
    }
}

#[cfg(windows)]
fn assign_to_job(job: usize, process_handle: usize) -> bool {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::JobObjects::AssignProcessToJobObject;
    unsafe {
        AssignProcessToJobObject(
            HANDLE(job as *mut core::ffi::c_void),
            HANDLE(process_handle as *mut core::ffi::c_void),
        )
        .is_ok()
    }
}

// ---------------------------------------------------------------------------
// Spawning
// ---------------------------------------------------------------------------

#[cfg(windows)]
fn is_elevation_required(error: &std::io::Error) -> bool {
    error.raw_os_error() == Some(740)
}

#[cfg(windows)]
fn spawn_elevated(game: &Game) -> Result<u32, String> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::GetProcessId;
    use windows::Win32::UI::Shell::{
        ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
    };
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let verb_w = wide("runas");
    let exe_w = wide(&game.exe_path);
    let args_w = if game.args.trim().is_empty() {
        Vec::new()
    } else {
        wide(&game.args)
    };
    let dir = Path::new(&game.exe_path)
        .parent()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| "C:\\".into());
    let dir_w = wide(&dir);

    let mut info = SHELLEXECUTEINFOW::default();
    info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_FLAG_NO_UI;
    info.lpVerb = PCWSTR(verb_w.as_ptr());
    info.lpFile = PCWSTR(exe_w.as_ptr());
    info.lpParameters = if args_w.is_empty() {
        PCWSTR::null()
    } else {
        PCWSTR(args_w.as_ptr())
    };
    info.lpDirectory = PCWSTR(dir_w.as_ptr());
    info.nShow = SW_SHOWNORMAL.0 as i32;

    if let Err(error) = unsafe { ShellExecuteExW(&mut info) } {
        let code = error.code().0 as u32 & 0xFFFF;
        if code == 1223 {
            return Err(format!(
                "Administrator permission is required to start {}. The elevation prompt was cancelled.",
                game.name
            ));
        }
        return Err(format!(
            "Could not start {} as administrator: {error}",
            game.name
        ));
    }

    if info.hProcess.is_invalid() {
        return Err(format!(
            "Could not start {} as administrator: the process did not start.",
            game.name
        ));
    }
    let pid = unsafe { GetProcessId(info.hProcess) };
    unsafe {
        let _ = CloseHandle(info.hProcess);
    }
    if pid == 0 {
        return Err(format!(
            "Could not determine the process ID for {} after elevation.",
            game.name
        ));
    }
    Ok(pid)
}

fn spawn_regular(game: &Game) -> Result<Option<u32>, String> {
    #[cfg(windows)]
    if game.run_as_admin {
        return spawn_elevated(game).map(Some);
    }
    let dir = Path::new(&game.exe_path)
        .parent()
        .unwrap_or_else(|| Path::new("C:\\"));
    match Command::new(&game.exe_path)
        .args(parse_args(&game.args))
        .current_dir(dir)
        .spawn()
    {
        Ok(child) => Ok(Some(child.id())),
        Err(error) => {
            #[cfg(windows)]
            if is_elevation_required(&error) {
                return spawn_elevated(game).map(Some);
            }
            Err(format!("Could not start {}: {error}", game.name))
        }
    }
}

#[cfg(windows)]
fn spawn_with_job(game: &Game) -> Result<(Option<u32>, Option<usize>), String> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        CreateProcessW, ResumeThread, CREATE_NEW_CONSOLE, CREATE_SUSPENDED, PROCESS_INFORMATION,
        STARTUPINFOW,
    };
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    // Elevated games are started through UAC, so they cannot be put in a job
    // object from this non-elevated process. The monitor tracks them by PID/tree.
    if game.run_as_admin {
        return Ok((Some(spawn_elevated(game)?), None));
    }

    // Create the job FIRST so there's no race where the child creates grand-children
    // before being assigned.
    let job = create_job();

    let exe_w = wide(&game.exe_path);
    let cmdline_owned = format!("\"{}\" {}", game.exe_path, game.args)
        .trim()
        .to_string();
    let mut cmdline_w: Vec<u16> = cmdline_owned
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let dir_w = wide(
        Path::new(&game.exe_path)
            .parent()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| "C:\\".into())
            .as_str(),
    );

    let mut si = STARTUPINFOW::default();
    si.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
    si.dwFlags = windows::Win32::System::Threading::STARTF_USESHOWWINDOW;
    si.wShowWindow = SW_SHOWNORMAL.0 as u16;

    let mut pi = PROCESS_INFORMATION::default();
    // CREATE_SUSPENDED: assign to job while suspended, then resume => no child can escape.
    let started = unsafe {
        CreateProcessW(
            PCWSTR(exe_w.as_ptr()),
            Some(windows::core::PWSTR(cmdline_w.as_mut_ptr())),
            None,
            None,
            false,
            CREATE_NEW_CONSOLE | CREATE_SUSPENDED,
            None,
            PCWSTR(dir_w.as_ptr()),
            &si,
            &mut pi,
        )
    };
    if let Err(error) = started {
        if let Some(j) = job {
            job_close(j);
        }
        // The executable itself requires administrator rights: retry through UAC.
        if error.code().0 as u32 & 0xFFFF == 740 {
            return spawn_elevated(game).map(|pid| (Some(pid), None));
        }
        // Fallback: normal spawn (e.g. some launchers dislike suspended)
        let pid = spawn_regular(game)?;
        return Ok((pid, None));
    }
    let pid = pi.dwProcessId;
    let mut attached = false;
    if let Some(j) = job {
        attached = assign_to_job(j, pi.hProcess.0 as usize);
        if !attached {
            // Could not assign (e.g. already in another job) - close job, keep process
            job_close(j);
            unsafe {
                let _ = ResumeThread(pi.hThread);
            }
            unsafe {
                let _ = CloseHandle(pi.hProcess);
                let _ = CloseHandle(pi.hThread);
            }
            return Ok((Some(pid), None));
        }
    }
    unsafe {
        let _ = ResumeThread(pi.hThread);
    }
    unsafe {
        let _ = CloseHandle(pi.hProcess);
        let _ = CloseHandle(pi.hThread);
    }
    Ok((Some(pid), if attached { job } else { None }))
}

#[cfg(not(windows))]
fn spawn_with_job(game: &Game) -> Result<(Option<u32>, Option<usize>), String> {
    Ok((spawn_regular(game)?, None))
}

// ---------------------------------------------------------------------------
// Liveness
// ---------------------------------------------------------------------------

pub(crate) fn watch_alive(track: &TrackedGame, snap: &HashMap<u32, (u32, String)>) -> Option<u32> {
    let w = track.watch_process.as_deref().filter(|s| !s.trim().is_empty())?;
    let want = w.rsplit('\\').next().unwrap_or(w).to_ascii_lowercase();
    snap.iter()
        .filter(|(pid, _)| !track.baseline.contains(pid))
        .find(|(_, (_, name))| name.eq_ignore_ascii_case(&want))
        .map(|(pid, _)| *pid)
}

fn has_watch_process(track: &TrackedGame) -> bool {
    track
        .watch_process
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty())
}

/// PID whose process tree should be captured for a tracked game. When a watch
/// process is configured the launcher root is never an acceptable answer.
pub(crate) fn capture_primary_pid(
    track: &TrackedGame,
    snap: &HashMap<u32, (u32, String)>,
) -> Option<u32> {
    if has_watch_process(track) {
        return watch_alive(track, snap);
    }
    if let Some(primary) = track.game_primary_pid {
        if snap.contains_key(&primary) {
            return Some(primary);
        }
    }
    if let Some(root) = track.root_pid {
        if snap.contains_key(&root) {
            return Some(root);
        }
    }
    track
        .game_pids
        .iter()
        .copied()
        .find(|pid| snap.contains_key(pid))
        .or_else(|| {
            track
                .tracked_pids
                .iter()
                .copied()
                .find(|pid| !track.baseline.contains(pid) && snap.contains_key(pid))
        })
}

/// All PIDs that may own the game's visible window. For watched games this is
/// the watch process and its descendants only, so a launcher window can never
/// be picked up as the game.
pub(crate) fn capture_process_pids(
    track: &TrackedGame,
    snap: &HashMap<u32, (u32, String)>,
) -> HashSet<u32> {
    let mut pids = HashSet::new();
    if has_watch_process(track) {
        let Some(watch) = watch_alive(track, snap) else {
            return pids;
        };
        pids.insert(watch);
        for &pid in snap.keys() {
            if is_descendant(pid, watch, snap) {
                pids.insert(pid);
            }
        }
        if let Some(root) = track.root_pid {
            if root != watch {
                pids.remove(&root);
            }
        }
        for pid in &track.baseline {
            pids.remove(pid);
        }
        return pids;
    }
    if let Some(root) = track.root_pid {
        for &pid in snap.keys() {
            if is_descendant(pid, root, snap) {
                pids.insert(pid);
            }
        }
    }
    for &pid in track
        .game_primary_pid
        .iter()
        .chain(track.game_pids.iter())
        .chain(track.tracked_pids.iter())
    {
        if !track.baseline.contains(&pid) && snap.contains_key(&pid) {
            pids.insert(pid);
        }
    }
    pids
}

fn root_tree_alive(track: &TrackedGame, snap: &HashMap<u32, (u32, String)>) -> bool {
    let Some(root) = track.root_pid else {
        return false;
    };
    if snap.contains_key(&root) {
        return true;
    }
    snap.keys().any(|pid| is_descendant(*pid, root, snap))
}

fn install_folder_process(track: &TrackedGame, snap: &HashMap<u32, (u32, String)>) -> Option<u32> {
    // A new process running from inside the game folder (exe path unknown via ToolHelp,
    // so match on the exe file name / any new process that is NOT in baseline and whose
    // name matches the game exe or the watch name). Folder equality is strengthened by
    // also accepting any new process when the install folder is set and it's not a known
    // system helper - kept conservative: match exe_name or watch_process.
    snap.iter()
        .filter(|(pid, _)| !track.baseline.contains(pid))
        .find(|(_, (_, name))| {
            name.eq_ignore_ascii_case(&track.exe_name)
                || track
                    .watch_process
                    .as_deref()
                    .map(|w| name.eq_ignore_ascii_case(w))
                    .unwrap_or(false)
        })
        .map(|(pid, _)| *pid)
}

// ---------------------------------------------------------------------------
// Session ending (single source of truth)
// ---------------------------------------------------------------------------

fn close_job_for(track: &TrackedGame, kill: bool) {
    #[cfg(windows)]
    if let Some(job) = track.job_handle {
        if kill {
            job_terminate(job);
        }
        job_close(job);
    }
    #[cfg(not(windows))]
    let _ = kill;
}

fn kill_tracked(track: &TrackedGame) {
    close_job_for(track, true);
    let snap = process_snapshot();
    // Kill any tracked / watched / descendant PIDs we know (belt & braces if job missing)
    let mut to_kill: Vec<u32> = Vec::new();
    if let Some(r) = track.root_pid {
        to_kill.push(r);
    }
    for pid in &track.tracked_pids {
        if !to_kill.contains(pid) {
            to_kill.push(*pid);
        }
    }
    for pid in &track.game_pids {
        if !to_kill.contains(pid) {
            to_kill.push(*pid);
        }
    }
    if let Some(r) = track.root_pid {
        for pid in snap.keys() {
            if is_descendant(*pid, r, &snap) && !to_kill.contains(pid) {
                to_kill.push(*pid);
            }
        }
    }
    if let Some(w) = watch_alive(track, &snap) {
        if !to_kill.contains(&w) {
            to_kill.push(w);
        }
    }
    for pid in to_kill {
        #[cfg(windows)]
        {
            use windows::Win32::Foundation::CloseHandle;
            use windows::Win32::System::Threading::{
                OpenProcess, TerminateProcess, PROCESS_TERMINATE,
            };
            if let Ok(h) = unsafe { OpenProcess(PROCESS_TERMINATE, false, pid) } {
                unsafe {
                    let _ = TerminateProcess(h, 1);
                    let _ = CloseHandle(h);
                }
            }
        }
        #[cfg(not(windows))]
        {
            let _ = pid;
        }
    }
}

fn finish_and_emit(app: &AppHandle, state: &AppState, id: &str) -> Option<(String, String, i64)> {
    let track = {
        let mut map = state.running.lock().ok()?;
        map.remove(id)?
    };
    let seconds = session_db::elapsed_seconds(&track.started_at);
    if let Ok(conn) = db::lock_mutex(&state.db) {
        session_db::finish(&conn, &track.session_id, seconds);
    }
    if let Some(recorder) = app.try_state::<crate::recording::RecorderService>() {
        let _ = recorder.stop_for_game(app, &track.game_id);
    }
    if let Some(clips) = app.try_state::<crate::clips::ClipBufferService>() {
        clips.stop_for_game(app, &track.game_id);
    }
    let _ = app.emit(
        "session-ended",
        SessionEvent {
            game_id: track.game_id.clone(),
            session_id: track.session_id.clone(),
            elapsed_seconds: seconds,
        },
    );
    close_job_for(&track, false);
    app.state::<crate::metrics::MetricsService>()
        .sync_lifecycle(app);
    if let Some(overlay) = app.try_state::<crate::overlay::OverlayService>() {
        overlay.session_finished(app);
    }
    Some((track.game_id.clone(), track.session_id.clone(), seconds))
}

// ---------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn launch_game(
    id: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Session, String> {
    let game = {
        let conn = db::lock_mutex(&state.db)?;
        query_game(&conn, &id).ok_or_else(|| "That game no longer exists.".to_string())?
    };

    {
        let running = state
            .running
            .lock()
            .map_err(|_| "Tracker unavailable.".to_string())?;
        if running.contains_key(&id) {
            return Err(format!("{} is already playing.", game.name));
        }
    }

    if !Path::new(&game.exe_path).is_file() {
        return Err("The executable could not be found. Update its path in Edit Game.".into());
    }

    crate::commands::gpu::apply_default_if_unset(&app, &game.exe_path);

    let exe_name = Path::new(&game.exe_path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("game.exe")
        .to_string();
    let watch_process = game
        .watch_process
        .as_deref()
        .map(normalize_watch)
        .filter(|s| !s.is_empty());
    let install_folder = if !game.install_folder.trim().is_empty() {
        game.install_folder.clone()
    } else {
        derive_install_folder(&game.exe_path).to_string()
    };

    // Baseline BEFORE spawn: PIDs + exe names already running that look like this game.
    let before = process_snapshot();
    let baseline: HashSet<u32> = before
        .iter()
        .filter(|(_, (_, name))| {
            name.eq_ignore_ascii_case(&exe_name)
                || watch_process
                    .as_deref()
                    .map(|w| name.eq_ignore_ascii_case(w))
                    .unwrap_or(false)
        })
        .map(|(pid, _)| *pid)
        .collect();
    let (root_pid, job_handle) = if watch_process.is_some() {
        (spawn_regular(&game)?, None)
    } else {
        spawn_with_job(&game)?
    };

    let session = {
        let conn = db::lock_mutex(&state.db)?;
        session_db::start(&conn, &id)?
    };

    let mut tracked = baseline.clone();
    if let Some(r) = root_pid {
        if r != 0 {
            tracked.insert(r);
        }
    }

    // Seed last-seen so the 60s grace timer starts from launch.
    state
        .running
        .lock()
        .map_err(|_| "Tracker unavailable.".to_string())?
        .insert(
            id.clone(),
            TrackedGame {
                game_id: id.clone(),
                session_id: session.id.clone(),
                game_name: game.name.clone(),
                root_pid,
                job_handle,
                exe_name,
                watch_process: watch_process.clone(),
                baseline,
                install_folder,
                auto_record: game.auto_record,
                auto_record_started: false,
                started_at: session.started_at.clone(),
                last_heartbeat: Instant::now(),
                game_seen: false,
                watch_seen: false,
                last_game_seen: Instant::now(),
                tracked_pids: tracked,
                game_pids: HashSet::new(),
                game_primary_pid: None,
            },
        );

    let _ = app.emit(
        "session-started",
        SessionEvent {
            game_id: id.clone(),
            session_id: session.id.clone(),
            elapsed_seconds: 0,
        },
    );
    app.state::<crate::metrics::MetricsService>()
        .sync_lifecycle(&app);
    if let Some(overlay) = app.try_state::<crate::overlay::OverlayService>() {
        overlay.session_started(&app);
    }
    eprintln!(
        "[session] started game={id} session={} root_pid={:?} job={} watch={:?}",
        session.id,
        root_pid,
        job_handle.is_some(),
        watch_process
    );
    Ok(session)
}

/// Hides the launcher window once the launch animation has played. The
/// frontend calls this after its launch sequence so the animation is not cut
/// off; the tray icon restores the window. Respects the "hide while playing"
/// setting.
#[tauri::command]
pub fn hide_launcher_window(app: AppHandle) {
    if let Some(overlay) = app.try_state::<crate::overlay::OverlayService>() {
        if !overlay.hide_launcher_on_game() {
            return;
        }
    }
    if let Some(main) = app.get_webview_window("main") {
        if main.is_visible().unwrap_or(false) {
            let _ = main.hide();
        }
    }
}

fn query_game(conn: &rusqlite::Connection, id: &str) -> Option<Game> {
    conn.query_row(
        &format!("SELECT {GAME_COLUMNS} FROM games WHERE id = ?1"),
        rusqlite::params![id],
        crate::commands::games::map_game,
    )
    .ok()
}

/// A session that was still open when the launcher exited, whose game process
/// is still alive after the restart.
pub(crate) struct LiveSession {
    pub game_id: String,
    pub session_id: String,
    pub track: TrackedGame,
}

/// Finds open sessions whose game is still running and rebuilds tracking state
/// for them, keeping the ORIGINAL session id and start time so playtime is not
/// reset by a launcher restart.
///
/// Sessions whose game is really gone are left alone; `recover_stale` closes
/// them with the last heartbeat duration.
pub(crate) fn collect_live_sessions(conn: &rusqlite::Connection) -> Vec<LiveSession> {
    let open: Vec<(String, String, String)> = match conn.prepare(
        "SELECT id, game_id, started_at FROM sessions WHERE ended_at IS NULL ORDER BY started_at ASC",
    ) {
        Ok(mut stmt) => stmt
            .query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })
            .map(|rows| rows.filter_map(|r| r.ok()).collect())
            .unwrap_or_default(),
        Err(_) => Vec::new(),
    };
    if open.is_empty() {
        return Vec::new();
    }

    let snap = process_snapshot();
    let mut live = Vec::new();
    let mut attached_games: HashSet<String> = HashSet::new();

    for (session_id, game_id, started_at) in open {
        if !attached_games.insert(game_id.clone()) {
            continue;
        }
        let Some(game) = query_game(conn, &game_id) else {
            continue;
        };

        let exe_name = Path::new(&game.exe_path)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("game.exe")
            .to_string();
        let watch_process = game
            .watch_process
            .as_deref()
            .map(normalize_watch)
            .filter(|s| !s.is_empty());

        // Find a live process for this game. The watch process (the real game
        // behind a launcher) wins; otherwise match the game exe itself.
        let mut primary_pid: Option<u32> = None;
        let mut game_pids: HashSet<u32> = HashSet::new();
        if let Some(watch) = &watch_process {
            for (pid, (_, name)) in snap.iter() {
                if name.eq_ignore_ascii_case(watch) {
                    primary_pid = Some(*pid);
                    game_pids.insert(*pid);
                    break;
                }
            }
        }
        if primary_pid.is_none() {
            for (pid, (_, name)) in snap.iter() {
                if name.eq_ignore_ascii_case(&exe_name) {
                    primary_pid = Some(*pid);
                    game_pids.insert(*pid);
                    break;
                }
            }
        }
        let Some(primary_pid) = primary_pid else {
            // Game is really gone; the stale sweep will close this session.
            continue;
        };

        let mut tracked_pids = game_pids.clone();
        tracked_pids.insert(primary_pid);

        eprintln!(
            "[session] re-attached game={game_id} session={session_id} pid={primary_pid} elapsed={}s",
            session_db::elapsed_seconds(&started_at)
        );

        live.push(LiveSession {
            session_id,
            game_id: game_id.clone(),
            track: TrackedGame {
                game_id,
                session_id: String::new(), // filled by caller from LiveSession
                game_name: game.name,
                root_pid: Some(primary_pid),
                job_handle: None,
                exe_name,
                watch_process: watch_process.clone(),
                // The live processes ARE the game; nothing is "pre-existing".
                baseline: HashSet::new(),
                install_folder: if game.install_folder.trim().is_empty() {
                    derive_install_folder(&game.exe_path).to_string()
                } else {
                    game.install_folder
                },
                auto_record: game.auto_record,
                // Allow auto-record to pick the session back up mid-play.
                auto_record_started: false,
                started_at,
                last_heartbeat: Instant::now(),
                game_seen: true,
                watch_seen: watch_process.is_some(),
                last_game_seen: Instant::now(),
                tracked_pids,
                game_pids,
                game_primary_pid: Some(primary_pid),
            },
        });
    }

    live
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
pub async fn end_active_session(id: String, app: AppHandle) -> Result<(), String> {
    let handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let state = handle.state::<AppState>();
        // Kill the whole tracked set first, then end the session.
        {
            let running = state
                .running
                .lock()
                .map_err(|_| "Tracker unavailable.".to_string())?;
            if let Some(t) = running.get(&id) {
                kill_tracked(&t.clone());
            }
        }
        let _ = finish_and_emit(&handle, &state, &id);
        Ok(())
    })
    .await
    .map_err(|error| format!("End session task failed: {error}"))?
}

// ---------------------------------------------------------------------------
// Monitor thread
// ---------------------------------------------------------------------------

fn maybe_start_clip_buffer(app: &AppHandle, snap: &HashMap<u32, (u32, String)>) {
    let Some(clips) = app.try_state::<crate::clips::ClipBufferService>() else {
        return;
    };
    let settings = crate::clips::ClipSettings::load(app);
    if !settings.enabled {
        // Disabling clips mid-session must tear the buffer down.
        if clips.is_running() {
            clips.stop(app);
        }
        return;
    }
    if clips.is_running() {
        return;
    }

    let state = app.state::<AppState>();
    let candidate: Option<(String, String, String)> = {
        let Ok(running) = state.running.lock() else {
            return;
        };
        running.values().find_map(|track| {
            let pids = capture_process_pids(track, snap);
            if pids.is_empty()
                || crate::recording::find_game_window_for_pids(&pids).is_none()
            {
                return None;
            }
            Some((
                track.game_id.clone(),
                track.game_name.clone(),
                track.session_id.clone(),
            ))
        })
    };

    if let Some((game_id, game_name, session_id)) = candidate {
        clips.start_for_session(app, &game_id, &game_name, &session_id);
    }
}

fn maybe_start_auto_record(app: &AppHandle, snap: &HashMap<u32, (u32, String)>) {
    let Some(recorder) = app.try_state::<crate::recording::RecorderService>() else {
        return;
    };
    if recorder.is_active() {
        return;
    }

    let state = app.state::<AppState>();
    let candidates: Vec<(String, String, Option<u32>, bool)> = {
        let Ok(running) = state.running.lock() else {
            return;
        };
        running
            .values()
            .map(|track| {
                let pid = capture_primary_pid(track, snap).filter(|_| {
                    let pids = capture_process_pids(track, snap);
                    !pids.is_empty()
                        && crate::recording::find_game_window_for_pids(&pids).is_some()
                });
                (
                    track.game_id.clone(),
                    track.game_name.clone(),
                    pid,
                    track.auto_record && !track.auto_record_started,
                )
            })
            .collect()
    };

    for (game_id, game_name, pid, eligible) in candidates {
        if !eligible {
            continue;
        }
        let Some(pid) = pid else {
            continue;
        };
        let input = crate::recording::StartRecordingInput {
            mode: crate::recording::CaptureMode::Game,
            monitor_index: None,
            target_pid: Some(pid),
            fps: None,
            name: Some(game_name),
            game_id: Some(game_id.clone()),
            auto: true,
            include_audio: Some(true),
            window_hwnd: None,
            include_overlay: None,
        };
        if recorder.start(app, input).is_ok() {
            eprintln!("[recording] auto-record started for game={game_id} pid={pid}");
            if let Ok(mut running) = state.running.lock() {
                if let Some(track) = running.get_mut(&game_id) {
                    track.auto_record_started = true;
                }
            }
        }
        break;
    }
}

pub fn start_monitor(app: AppHandle) {
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(2));
        let state = app.state::<AppState>();
        let ids: Vec<String> = match state.running.lock() {
            Ok(m) => m.keys().cloned().collect(),
            Err(_) => continue,
        };
        if ids.is_empty() {
            // No active games - clean up PresentMon and ETW sessions
            app.state::<crate::metrics::MetricsService>()
                .sync_lifecycle(&app);
            if let Some(clips) = app.try_state::<crate::clips::ClipBufferService>() {
                if clips.is_running() {
                    clips.stop(&app);
                }
            }
            continue;
        }
        let snap = process_snapshot();
        for id in &ids {
            let track_opt = { state.running.lock().ok().and_then(|m| m.get(id).cloned()) };
            let Some(track) = track_opt else { continue };
            if has_watch_process(&track) {
                if let Some(pid) = watch_alive(&track, &snap) {
                    if let Ok(mut m) = state.running.lock() {
                        if let Some(t) = m.get_mut(id) {
                            t.tracked_pids.insert(pid);
                            t.game_primary_pid = Some(pid);
                            t.game_pids.insert(pid);
                            for &desc in snap.keys() {
                                if is_descendant(desc, pid, &snap) {
                                    t.game_pids.insert(desc);
                                }
                            }
                            t.game_seen = true;
                            t.watch_seen = true;
                            t.last_game_seen = Instant::now();
                        }
                    }
                }
            }
        }
        maybe_start_clip_buffer(&app, &snap);
        if let Some(clips) = app.try_state::<crate::clips::ClipBufferService>() {
            clips.tick(&app);
        }
        maybe_start_auto_record(&app, &snap);

        for id in ids {
            // Snapshot the track (clone) without holding the lock during work.
            let track_opt = { state.running.lock().ok().and_then(|m| m.get(&id).cloned()) };
            let Some(track) = track_opt else { continue };

            let mut verdict: Option<&str> = None; // reason when ending
            let mut alive = false;

            // 1) Watch-process (highest priority). When configured, once the game
            // process has been seen it becomes the authority on liveness: many
            // launchers stay open after the game closes, and must not keep the
            // session alive forever.
            if let Some(pid) = watch_alive(&track, &snap) {
                alive = true;
                // keep tracked set fresh
                if let Ok(mut m) = state.running.lock() {
                    if let Some(t) = m.get_mut(&id) {
                        t.tracked_pids.insert(pid);
                        t.game_seen = true;
                        t.watch_seen = true;
                        t.last_game_seen = Instant::now();
                    }
                }
            }

            // 2) Real game process tree discovered by the metrics service.
            // This is the authority for launcher games: a launcher may stay
            // open after the game closes, so it must not keep the session alive.
            let mut game_pids_handled = false;
            if track.watch_process.is_none() {
                if let Some(primary) = track.game_primary_pid {
                    if snap.contains_key(&primary) {
                        game_pids_handled = true;
                        alive = true;
                        if let Ok(mut m) = state.running.lock() {
                            if let Some(t) = m.get_mut(&id) {
                                t.game_seen = true;
                                t.last_game_seen = Instant::now();
                                t.tracked_pids.extend(track.game_pids.iter().copied());
                            }
                        }
                    } else if Some(primary) == track.root_pid {
                        // The launcher root exited as part of the handoff to
                        // the real game. Fall through to the job/tree checks so
                        // the new game process gets time to open its window.
                    } else {
                        game_pids_handled = true;
                        if track.last_game_seen.elapsed() >= Duration::from_secs(6) {
                            verdict = Some("game-exited");
                        } else {
                            alive = true;
                        }
                    }
                } else if !track.game_pids.is_empty() {
                    // Fallback until the service has chosen a primary PID.
                    game_pids_handled = true;
                    if track.game_pids.iter().any(|pid| snap.contains_key(pid)) {
                        alive = true;
                        if let Ok(mut m) = state.running.lock() {
                            if let Some(t) = m.get_mut(&id) {
                                t.game_seen = true;
                                t.last_game_seen = Instant::now();
                                t.tracked_pids.extend(track.game_pids.iter().copied());
                            }
                        }
                    } else if track.last_game_seen.elapsed() >= Duration::from_secs(6) {
                        verdict = Some("game-exited");
                    } else {
                        alive = true;
                    }
                }
            }

            let mut grace_expired = false;
            if !game_pids_handled {
                if !alive && track.watch_process.is_some() && track.game_seen && track.watch_seen {
                    // The watched game process exited. Short grace so the launcher
                    // can restart it, then end even if the launcher stays open.
                    if track.last_game_seen.elapsed() >= Duration::from_secs(6) {
                        verdict = Some("watch-exited");
                    } else {
                        alive = true;
                    }
                } else if !alive {
                    // 3) Job Object
                    let job_active = track
                        .job_handle
                        .map(|j| job_active_processes(j))
                        .unwrap_or(None);
                    #[cfg(windows)]
                    if let Some(n) = job_active {
                        if n > 0 {
                            alive = true;
                        } else {
                            verdict = Some("job-empty");
                        }
                    }
                    #[cfg(not(windows))]
                    let _ = job_active;
                    // If job says 0 but root tree / watch says alive, trust those (handled below)
                    if !alive && verdict.is_none() && track.job_handle.is_some() {
                        // job query failed -> fall through to tree check
                    }

                    // 4) Root process tree
                    if !alive && root_tree_alive(&track, &snap) {
                        alive = true;
                    }

                    // 5) Fallback: folder / exe / watch re-attach within grace window
                    if !alive {
                        if let Some(pid) = install_folder_process(&track, &snap) {
                            alive = true;
                            if let Ok(mut m) = state.running.lock() {
                                if let Some(t) = m.get_mut(&id) {
                                    t.tracked_pids.insert(pid);
                                    t.last_heartbeat = Instant::now();
                                }
                            }
                            eprintln!(
                                "[session] fallback re-attach game={id} pid={pid} (folder={})",
                                track.install_folder
                            );
                        } else if track.last_heartbeat.elapsed() >= Duration::from_secs(60) {
                            grace_expired = true;
                            verdict = Some(if track.watch_process.is_some() {
                                "watch-gone+grace"
                            } else if track.job_handle.is_some() {
                                "job-empty+grace"
                            } else {
                                "tree-gone+grace"
                            });
                        } else {
                            // Within 60s grace: keep session alive, do not end yet.
                            alive = true;
                        }
                    }
                }
            }

            if !alive || grace_expired {
                let reason = verdict.unwrap_or("gone");
                eprintln!(
                    "[session] ended game={id} reason={reason} elapsed={}s",
                    session_db::elapsed_seconds(&track.started_at)
                );
                let _ = finish_and_emit(&app, &state, &id);
                continue;
            }

            // Heartbeat + tick (~every 5s), using ORIGINAL start time
            if track.last_heartbeat.elapsed() >= Duration::from_secs(5) {
                if let Ok(mut m) = state.running.lock() {
                    if let Some(t) = m.get_mut(&id) {
                        t.last_heartbeat = Instant::now();
                    }
                }
                let secs = session_db::elapsed_seconds(&track.started_at);
                if let Ok(conn) = db::lock_mutex(&state.db) {
                    session_db::heartbeat(&conn, &track.session_id, secs);
                }
                let _ = app.emit(
                    "session-tick",
                    SessionEvent {
                        game_id: track.game_id.clone(),
                        session_id: track.session_id.clone(),
                        elapsed_seconds: secs,
                    },
                );
            }
        }
        app.state::<crate::metrics::MetricsService>()
            .sync_lifecycle(&app);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(
        watch_process: Option<&str>,
        root_pid: Option<u32>,
        game_primary_pid: Option<u32>,
    ) -> TrackedGame {
        TrackedGame {
            game_id: "game".to_string(),
            session_id: "session".to_string(),
            game_name: "Game".to_string(),
            root_pid,
            job_handle: None,
            exe_name: "launcher.exe".to_string(),
            watch_process: watch_process.map(str::to_string),
            baseline: HashSet::new(),
            install_folder: String::new(),
            auto_record: false,
            auto_record_started: false,
            started_at: String::new(),
            last_heartbeat: Instant::now(),
            game_seen: false,
            watch_seen: false,
            last_game_seen: Instant::now(),
            tracked_pids: HashSet::new(),
            game_pids: HashSet::new(),
            game_primary_pid,
        }
    }

    #[test]
    fn watch_targets_the_watch_tree_and_never_the_launcher() {
        let snap = HashMap::from([
            (100, (1, "launcher.exe".to_string())),
            (200, (100, "launcher_child.exe".to_string())),
            (300, (100, "Game.exe".to_string())),
            (400, (300, "game_helper.exe".to_string())),
        ]);
        let tracked = track(Some("Game.exe"), Some(100), None);

        assert_eq!(capture_primary_pid(&tracked, &snap), Some(300));
        let pids = capture_process_pids(&tracked, &snap);
        assert_eq!(pids, HashSet::from([300, 400]));
        assert!(!pids.contains(&100));
        assert!(!pids.contains(&200));
    }

    #[test]
    fn watch_waiting_for_the_game_has_no_capture_target() {
        let snap = HashMap::from([
            (100, (1, "launcher.exe".to_string())),
            (200, (100, "launcher_child.exe".to_string())),
        ]);
        let tracked = track(Some("Game.exe"), Some(100), Some(100));

        assert_eq!(capture_primary_pid(&tracked, &snap), None);
        assert!(capture_process_pids(&tracked, &snap).is_empty());
    }

    #[test]
    fn watch_ignores_baseline_processes_with_the_same_name() {
        let snap = HashMap::from([
            (100, (1, "launcher.exe".to_string())),
            (500, (1, "Game.exe".to_string())),
            (700, (100, "Game.exe".to_string())),
        ]);
        let mut tracked = track(Some("Game.exe"), Some(100), None);
        tracked.baseline.insert(500);

        assert_eq!(capture_primary_pid(&tracked, &snap), Some(700));
        assert_eq!(
            capture_process_pids(&tracked, &snap),
            HashSet::from([700])
        );
    }

    #[test]
    fn watch_matching_the_launched_root_keeps_that_game_process() {
        let snap = HashMap::from([
            (100, (1, "Game.exe".to_string())),
            (200, (100, "game_helper.exe".to_string())),
        ]);
        let tracked = track(Some("Game.exe"), Some(100), None);

        assert_eq!(capture_primary_pid(&tracked, &snap), Some(100));
        assert_eq!(
            capture_process_pids(&tracked, &snap),
            HashSet::from([100, 200])
        );
    }

    #[test]
    fn non_watch_games_keep_root_and_metrics_fallback() {
        let snap = HashMap::from([
            (100, (1, "game.exe".to_string())),
            (200, (100, "game_child.exe".to_string())),
        ]);
        let tracked = track(None, Some(100), None);

        assert_eq!(capture_primary_pid(&tracked, &snap), Some(100));
        assert_eq!(
            capture_process_pids(&tracked, &snap),
            HashSet::from([100, 200])
        );
    }
}
