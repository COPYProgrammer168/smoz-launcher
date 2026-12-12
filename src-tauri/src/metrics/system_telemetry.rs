use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use sysinfo::{
    CpuRefreshKind, MemoryRefreshKind, Pid, ProcessRefreshKind, ProcessesToUpdate, System,
};

use crate::metrics::types::round1;
use crate::state::TrackedGame;

#[derive(Debug, Clone, Default)]
pub struct SystemSample {
    pub cpu_total_percent: Option<f32>,
    pub cpu_game_percent: Option<f32>,
    pub cpu_clock_mhz: Option<u64>,
    pub ram_used_mb: Option<u64>,
    pub ram_total_mb: Option<u64>,
    pub battery_percent: Option<u8>,
    pub battery_charging: Option<bool>,
}

/// Collects the full active process tree PIDs for a tracked game session
/// (root PID, descendant PIDs, active tracked/watched PIDs excluding pre-launch baseline).
pub fn collect_game_pids(track: &TrackedGame, snap: &HashMap<u32, (u32, String)>) -> HashSet<u32> {
    let mut pids = HashSet::new();

    if let Some(root) = track.root_pid {
        if snap.contains_key(&root) {
            pids.insert(root);
        }
        // Walk all running processes to include descendants of root_pid.
        for &pid in snap.keys() {
            if is_descendant(pid, root, snap) {
                pids.insert(pid);
            }
        }
    }

    // Include any tracked PIDs that are still alive and not part of pre-launch baseline.
    for &pid in &track.tracked_pids {
        if !track.baseline.contains(&pid) && snap.contains_key(&pid) {
            pids.insert(pid);
        }
    }

    // Include any new process matching watch_process or exe_name not in baseline.
    let watch = track
        .watch_process
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(|w| w.rsplit('\\').next().unwrap_or(w));

    for (&pid, (_, name)) in snap {
        if track.baseline.contains(&pid) {
            continue;
        }
        if name.eq_ignore_ascii_case(&track.exe_name)
            || watch.map(|w| name.eq_ignore_ascii_case(w)).unwrap_or(false)
        {
            pids.insert(pid);
        }
    }

    pids
}

/// Includes PIDs reported by PresentMon that belong to the real game but are
/// outside the launcher's process tree (common with launcher -> game handoffs).
pub fn collect_game_pids_with_extra(
    track: &TrackedGame,
    snap: &HashMap<u32, (u32, String)>,
    extra_pids: &[u32],
) -> HashSet<u32> {
    let mut pids = collect_game_pids(track, snap);
    for &pid in extra_pids {
        if track.baseline.contains(&pid) || !snap.contains_key(&pid) {
            continue;
        }
        pids.extend(process_tree_pids(pid, snap));
    }
    pids
}

/// PID plus all of its descendants that are still alive.
pub fn process_tree_pids(pid: u32, snap: &HashMap<u32, (u32, String)>) -> HashSet<u32> {
    let mut pids = HashSet::new();
    if !snap.contains_key(&pid) {
        return pids;
    }
    pids.insert(pid);
    for &child in snap.keys() {
        if is_descendant(child, pid, snap) {
            pids.insert(child);
        }
    }
    pids
}

/// Full image path for a running process. Uses limited-information access so
/// it works for other users' and most elevated processes without elevation.
#[cfg(windows)]
pub fn process_image_path(pid: u32) -> Option<PathBuf> {
    use windows::core::PWSTR;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };

    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let mut buffer = vec![0u16; 32_768];
    let mut length = buffer.len() as u32;
    let result = unsafe {
        QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut length,
        )
    };
    unsafe {
        let _ = CloseHandle(handle);
    }
    if result.is_err() || length == 0 {
        return None;
    }
    Some(PathBuf::from(String::from_utf16_lossy(
        &buffer[..length as usize],
    )))
}

#[cfg(not(windows))]
pub fn process_image_path(_pid: u32) -> Option<PathBuf> {
    None
}

fn normalized_path(path: &Path) -> String {
    let mut text = path.to_string_lossy().replace('/', "\\").to_ascii_lowercase();
    if let Some(rest) = text.strip_prefix("\\\\?\\") {
        text = rest.to_string();
    }
    while text.len() > 3 && text.ends_with('\\') {
        text.pop();
    }
    text
}

fn path_is_in_folder(path: &Path, folder: &Path) -> bool {
    let path = normalized_path(path);
    let folder = normalized_path(folder);
    if folder.is_empty() {
        return false;
    }
    path == folder || path.starts_with(&format!("{folder}\\"))
}

fn is_generic_game_root(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return path.parent().is_none();
    };
    matches!(
        name.to_ascii_lowercase().as_str(),
        "program files"
            | "program files (x86)"
            | "programdata"
            | "users"
            | "windows"
            | "steam"
            | "steamapps"
            | "common"
            | "games"
            | "desktop"
            | "documents"
            | "downloads"
            | "appdata"
            | "local"
            | "roaming"
    )
}

/// Whether a process image lives inside the configured game folder. For
/// launchers that put the game next to the launcher folder (for example
/// `C:\Naraka\tool` -> `C:\Naraka\program`), the immediate parent is accepted
/// unless it is a shared root such as Program Files.
pub fn path_is_in_install_folder(path: &Path, install_folder: &str) -> bool {
    let folder_text = install_folder.trim();
    if folder_text.is_empty() {
        return false;
    }
    let folder = Path::new(folder_text);
    if path_is_in_folder(path, folder) {
        return true;
    }
    match folder.parent() {
        Some(parent) if !is_generic_game_root(parent) => path_is_in_folder(path, parent),
        _ => false,
    }
}

/// PID of the foreground window's process, if any.
#[cfg(windows)]
pub fn foreground_window_pid() -> Option<u32> {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowThreadProcessId,
    };

    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.0.is_null() {
        return None;
    }
    let mut pid = 0u32;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    (pid != 0).then_some(pid)
}

#[cfg(not(windows))]
pub fn foreground_window_pid() -> Option<u32> {
    None
}

/// PIDs of processes owning visible top-level windows, foreground first.
/// Used to find a game window even when another app (terminal, Discord) is
/// focused, or when the game window appeared after its launcher exited.
#[cfg(windows)]
pub fn visible_window_pids() -> Vec<u32> {
    use windows::core::BOOL;
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowTextLengthW, GetWindowThreadProcessId, IsWindowVisible,
    };

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let pids = &mut *(lparam.0 as *mut Vec<u32>);
        unsafe {
            if IsWindowVisible(hwnd).as_bool() && GetWindowTextLengthW(hwnd) > 0 {
                let mut pid = 0u32;
                GetWindowThreadProcessId(hwnd, Some(&mut pid));
                if pid != 0 && !pids.contains(&pid) {
                    pids.push(pid);
                }
            }
        }
        BOOL(1)
    }

    let mut pids = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(enum_proc), LPARAM(&mut pids as *mut _ as isize));
    }
    if let Some(fg) = foreground_window_pid() {
        if let Some(pos) = pids.iter().position(|p| *p == fg) {
            pids.swap(0, pos);
        } else {
            pids.insert(0, fg);
        }
    }
    pids
}

#[cfg(not(windows))]
pub fn visible_window_pids() -> Vec<u32> {
    Vec::new()
}

fn is_descendant(pid: u32, root: u32, snap: &HashMap<u32, (u32, String)>) -> bool {
    let mut cur = pid;
    for _ in 0..64 {
        if cur == root {
            return true;
        }
        match snap.get(&cur) {
            Some((parent, _)) if *parent != 0 && *parent != cur => cur = *parent,
            _ => return false,
        }
    }
    false
}

/// Fast ToolHelp32 process snapshot: PID -> (parent PID, exe name).
#[cfg(windows)]
pub fn snapshot_processes() -> HashMap<u32, (u32, String)> {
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
        if Process32FirstW(snapshot, &mut entry).is_ok() {
            loop {
                let len = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
                result.insert(entry.th32ProcessID, (entry.th32ParentProcessID, name));
                if Process32NextW(snapshot, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snapshot);
    }
    result
}

#[cfg(not(windows))]
pub fn snapshot_processes() -> HashMap<u32, (u32, String)> {
    HashMap::new()
}

/// Current effective clock, averaged across logical processors. This matches
/// Task Manager's live MHz readout better than the nominal CPU frequency.
#[cfg(windows)]
fn current_cpu_clock_mhz() -> Option<u64> {
    use windows::Win32::System::Power::{
        CallNtPowerInformation, ProcessorInformation, PROCESSOR_POWER_INFORMATION,
    };

    let count = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .clamp(1, 256);
    let mut info = vec![PROCESSOR_POWER_INFORMATION::default(); count];
    let status = unsafe {
        CallNtPowerInformation(
            ProcessorInformation,
            None,
            0,
            Some(info.as_mut_ptr() as *mut core::ffi::c_void),
            (info.len() * std::mem::size_of::<PROCESSOR_POWER_INFORMATION>()) as u32,
        )
    };
    if status.0 < 0 {
        return None;
    }
    let freqs: Vec<u64> = info
        .iter()
        .map(|p| p.CurrentMhz as u64)
        .filter(|&mhz| mhz > 0)
        .collect();
    if freqs.is_empty() {
        None
    } else {
        Some(freqs.iter().sum::<u64>() / freqs.len() as u64)
    }
}

#[cfg(not(windows))]
fn current_cpu_clock_mhz() -> Option<u64> {
    None
}

pub fn sample_battery() -> (Option<u8>, Option<bool>) {
    #[cfg(windows)]
    {
        use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

        let mut status = SYSTEM_POWER_STATUS::default();
        if unsafe { GetSystemPowerStatus(&mut status) }.is_err() {
            return (None, None);
        }
        // BatteryFlag 128 = No system battery; 255 = Unknown status
        if status.BatteryFlag == 255
            || (status.BatteryFlag & 128) != 0
            || status.BatteryLifePercent == 255
        {
            return (None, None);
        }
        let percent = status.BatteryLifePercent.min(100);
        let charging = status.ACLineStatus == 1 || (status.BatteryFlag & 8) != 0;
        (Some(percent), Some(charging))
    }
    #[cfg(not(windows))]
    {
        (None, None)
    }
}

/// (idle, kernel, user) 100 ns intervals. Kernel time includes idle time.
#[cfg(windows)]
fn system_cpu_times() -> Option<(u64, u64, u64)> {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Threading::GetSystemTimes;

    let mut idle = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    unsafe {
        GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).ok()?;
    }
    let ticks = |t: FILETIME| ((t.dwHighDateTime as u64) << 32) | t.dwLowDateTime as u64;
    Some((ticks(idle), ticks(kernel), ticks(user)))
}

#[cfg(not(windows))]
fn system_cpu_times() -> Option<(u64, u64, u64)> {
    None
}

pub struct SystemSampler {
    sys: Option<System>,
    previous_cpu_times: Option<(u64, u64, u64)>,
}

impl SystemSampler {
    pub fn new() -> Self {
        let mut sys = System::new().ok();
        if let Some(s) = sys.as_mut() {
            s.refresh_cpu_specifics(CpuRefreshKind::nothing().with_frequency());
            s.refresh_memory_specifics(MemoryRefreshKind::nothing().with_ram());
        }
        Self {
            sys,
            previous_cpu_times: None,
        }
    }

    pub fn sample(&mut self, game_pids: &HashSet<u32>) -> SystemSample {
        let (battery_percent, battery_charging) = sample_battery();

        let current_cpu_times = system_cpu_times();
        let cpu_total_percent = match (self.previous_cpu_times, current_cpu_times) {
            (Some((prev_idle, prev_kernel, prev_user)), Some((idle, kernel, user))) => {
                let idle_delta = idle.saturating_sub(prev_idle);
                let kernel_delta = kernel.saturating_sub(prev_kernel);
                let user_delta = user.saturating_sub(prev_user);
                let total_delta = kernel_delta.saturating_add(user_delta);
                if total_delta == 0 {
                    None
                } else {
                    let busy_delta = kernel_delta
                        .saturating_sub(idle_delta)
                        .saturating_add(user_delta);
                    round1(
                        ((busy_delta as f64 / total_delta as f64) * 100.0)
                            .clamp(0.0, 100.0) as f32,
                    )
                }
            }
            _ => None,
        };
        if current_cpu_times.is_some() {
            self.previous_cpu_times = current_cpu_times;
        }

        let Some(sys) = self.sys.as_mut() else {
            return SystemSample {
                cpu_total_percent,
                battery_percent,
                battery_charging,
                ..Default::default()
            };
        };

        sys.refresh_cpu_specifics(CpuRefreshKind::nothing().with_frequency());
        sys.refresh_memory_specifics(MemoryRefreshKind::nothing().with_ram());

        let pid_list: Vec<Pid> = game_pids.iter().map(|&p| Pid::from_u32(p)).collect();
        if !pid_list.is_empty() {
            sys.refresh_processes_specifics(
                ProcessesToUpdate::Some(&pid_list),
                false,
                ProcessRefreshKind::nothing().with_cpu(),
            );
        }

        let cpu_count = sys.cpus().len().max(1) as f32;
        let cpu_clock_mhz = current_cpu_clock_mhz().or_else(|| {
            let freqs: Vec<u64> = sys
                .cpus()
                .iter()
                .map(|c| c.frequency())
                .filter(|&f| f > 0)
                .collect();
            if freqs.is_empty() {
                None
            } else {
                Some(freqs.iter().sum::<u64>() / freqs.len() as u64)
            }
        });

        let cpu_game_percent = if pid_list.is_empty() {
            None
        } else {
            let sum_raw: f32 = pid_list
                .iter()
                .filter_map(|pid| sys.process(*pid).map(|p| p.cpu_usage()))
                .sum();
            round1((sum_raw / cpu_count).clamp(0.0, 100.0))
        };

        let total_bytes = sys.total_memory();
        let used_bytes = sys.used_memory();
        let ram_total_mb = if total_bytes > 0 {
            Some(total_bytes / (1024 * 1024))
        } else {
            None
        };
        let ram_used_mb = if total_bytes > 0 {
            Some(used_bytes / (1024 * 1024))
        } else {
            None
        };

        SystemSample {
            cpu_total_percent,
            cpu_game_percent,
            cpu_clock_mhz,
            ram_used_mb,
            ram_total_mb,
            battery_percent,
            battery_charging,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn collects_process_tree_and_excludes_baseline_instances() {
        let mut baseline = HashSet::new();
        baseline.insert(100); // pre-existing instance of Game.exe

        let mut tracked_pids = HashSet::new();
        tracked_pids.insert(200);

        let track = TrackedGame {
            game_id: "g1".into(),
            session_id: "s1".into(),
            game_name: "Test Game".into(),
            root_pid: Some(200),
            job_handle: None,
            exe_name: "Game.exe".into(),
            watch_process: Some("Game-Win64.exe".into()),
            baseline,
            install_folder: "C:\\Games\\Test".into(),
            auto_record: false,
            auto_record_started: false,
            started_at: "2026-12-09T00:00:00Z".into(),
            last_heartbeat: Instant::now(),
            game_seen: true,
            watch_seen: true,
            last_game_seen: Instant::now(),
            tracked_pids,
            game_pids: HashSet::new(),
            game_primary_pid: None,
        };

        let mut snap = HashMap::new();
        snap.insert(1, (0, "System".into()));
        snap.insert(100, (1, "Game.exe".into())); // baseline instance -> must be excluded
        snap.insert(200, (1, "Launcher.exe".into())); // root
        snap.insert(201, (200, "Game-Win64.exe".into())); // child
        snap.insert(202, (201, "CrashHandler.exe".into())); // grandchild
        snap.insert(300, (1, "unrelated.exe".into()));

        let pids = collect_game_pids(&track, &snap);
        assert!(pids.contains(&200));
        assert!(pids.contains(&201));
        assert!(pids.contains(&202));
        assert!(!pids.contains(&100));
        assert!(!pids.contains(&300));
    }

    #[test]
    fn accepts_game_next_to_launcher_subfolder() {
        assert!(path_is_in_install_folder(
            Path::new(r"C:\Naraka\program\NarakaBladepoint.exe"),
            r"C:\Naraka\tool"
        ));
        assert!(path_is_in_install_folder(
            Path::new(r"C:\Naraka\tool\LootHoarder.exe"),
            r"C:\Naraka\tool"
        ));
        assert!(path_is_in_install_folder(
            Path::new(
                r"C:\Program Files (x86)\Racing Master\g112\Binaries\Win64\g112-Win64-Shipping.exe"
            ),
            r"C:\Program Files (x86)\Racing Master"
        ));
    }

    #[test]
    fn rejects_unrelated_and_shared_program_files_paths() {
        assert!(!path_is_in_install_folder(
            Path::new(r"C:\Program Files (x86)\Other\game.exe"),
            r"C:\Program Files (x86)\Racing Master"
        ));
        assert!(!path_is_in_install_folder(
            Path::new(r"C:\Windows\System32\notepad.exe"),
            r"C:\Naraka\tool"
        ));
        assert!(!path_is_in_install_folder(
            Path::new(r"C:\Other\game.exe"),
            r"C:\Naraka\tool"
        ));
        assert!(!path_is_in_install_folder(
            Path::new(r"C:\Naraka\other\game.exe"),
            ""
        ));
    }

    #[test]
    fn extra_pids_add_their_descendants() {
        let track = TrackedGame {
            game_id: "g1".into(),
            session_id: "s1".into(),
            game_name: "Launcher".into(),
            root_pid: Some(200),
            job_handle: None,
            exe_name: "Launcher.exe".into(),
            watch_process: None,
            baseline: HashSet::new(),
            install_folder: r"C:\Naraka\tool".into(),
            auto_record: false,
            auto_record_started: false,
            started_at: "2026-12-09T00:00:00Z".into(),
            last_heartbeat: Instant::now(),
            game_seen: false,
            watch_seen: false,
            last_game_seen: Instant::now(),
            tracked_pids: HashSet::new(),
            game_pids: HashSet::new(),
            game_primary_pid: None,
        };

        let mut snap = HashMap::new();
        snap.insert(200, (1, "Launcher.exe".into()));
        snap.insert(300, (1, "NarakaBladepoint.exe".into()));
        snap.insert(301, (300, "CrashReporter.exe".into()));

        let pids = collect_game_pids_with_extra(&track, &snap, &[300]);
        assert!(pids.contains(&200));
        assert!(pids.contains(&300));
        assert!(pids.contains(&301));
    }
}
