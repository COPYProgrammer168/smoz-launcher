use std::collections::{HashMap, HashSet};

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

pub struct SystemSampler {
    sys: Option<System>,
    primed: bool,
}

impl SystemSampler {
    pub fn new() -> Self {
        let mut sys = System::new().ok();
        if let Some(s) = sys.as_mut() {
            s.refresh_cpu_specifics(CpuRefreshKind::nothing().with_usage().with_frequency());
            s.refresh_memory_specifics(MemoryRefreshKind::nothing().with_ram());
        }
        Self { sys, primed: false }
    }

    pub fn sample(&mut self, game_pids: &HashSet<u32>) -> SystemSample {
        let (battery_percent, battery_charging) = sample_battery();

        let Some(sys) = self.sys.as_mut() else {
            return SystemSample {
                battery_percent,
                battery_charging,
                ..Default::default()
            };
        };

        sys.refresh_cpu_specifics(CpuRefreshKind::nothing().with_usage().with_frequency());
        sys.refresh_memory_specifics(MemoryRefreshKind::nothing().with_ram());

        let pid_list: Vec<Pid> = game_pids.iter().map(|&p| Pid::from_u32(p)).collect();
        if !pid_list.is_empty() {
            sys.refresh_processes_specifics(
                ProcessesToUpdate::Some(&pid_list),
                false,
                ProcessRefreshKind::nothing().with_cpu(),
            );
        }

        if !self.primed {
            self.primed = true;
        }

        let cpu_total_percent = round1(sys.global_cpu_usage().clamp(0.0, 100.0));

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
            root_pid: Some(200),
            job_handle: None,
            exe_name: "Game.exe".into(),
            watch_process: Some("Game-Win64.exe".into()),
            baseline,
            install_folder: "C:\\Games\\Test".into(),
            started_at: "2026-12-09T00:00:00Z".into(),
            last_heartbeat: Instant::now(),
            game_seen: true,
            last_game_seen: Instant::now(),
            tracked_pids,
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
}
