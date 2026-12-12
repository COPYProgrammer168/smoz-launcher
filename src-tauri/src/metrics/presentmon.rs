use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use crate::metrics::types::{
    round1, round2, EnableFpsCaptureResult, FpsCaptureStatus, PresentMonDiagnostic,
};

const SPARKLINE_LEN: usize = 120;
const ROLLING_WINDOW_SECS: f64 = 20.0;
const ROLLING_MAX_FRAMES: usize = 4096;
const CURRENT_FPS_WINDOW_SECS: f64 = 1.0;
const STALE_FPS_TIMEOUT_SECS: f64 = 2.0;

#[derive(Debug, Clone, PartialEq)]
pub struct PresentMonHeader {
    pub application_idx: Option<usize>,
    pub pid_idx: Option<usize>,
    pub swapchain_idx: Option<usize>,
    pub dropped_idx: Option<usize>,
    pub time_idx: Option<usize>,
    pub time_is_ms: bool,
    pub frametime_idx: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedFrame {
    pub pid: Option<u32>,
    pub application: Option<String>,
    pub swapchain: String,
    pub dropped: bool,
    pub time_s: Option<f64>,
    pub frametime_ms: f64,
}

/// Parse a PresentMon CSV header line into column indices.
/// Supports PresentMon 1.x (`msBetweenPresents`, `TimeInSeconds`, `Dropped`)
/// and PresentMon 2.x (`MsBetweenPresents`, `FrameTime`, `CPUStartTime`).
pub fn parse_csv_header(line: &str) -> Option<PresentMonHeader> {
    let cols: Vec<String> = line
        .trim_start_matches('\u{feff}')
        .split(',')
        .map(|c| c.trim().to_ascii_lowercase())
        .collect();
    if cols.is_empty() {
        return None;
    }

    let find = |candidates: &[&str]| -> Option<usize> {
        candidates
            .iter()
            .find_map(|name| cols.iter().position(|c| c == name))
    };

    // Prefer MsBetweenPresents (v1); fall back to FrameTime (v2 metrics).
    let frametime_idx = find(&["msbetweenpresents", "frametime"])?;

    // v1: TimeInSeconds / TimeInMs are real time in those units.
    // v2: CPUStartTime is the QPC timestamp; the sidecar is launched with
    // --qpc_time_ms, so it arrives in milliseconds. The other v2 time
    // columns are also milliseconds after conversion.
    let (time_idx, time_is_ms) = if let Some(idx) = find(&["timeinseconds"]) {
        (Some(idx), false)
    } else if let Some(idx) = find(&["timeinms"]) {
        (Some(idx), true)
    } else if let Some(idx) = find(&["cpustarttime", "cpustartqpctime", "qpctime"]) {
        (Some(idx), true)
    } else {
        (None, false)
    };

    Some(PresentMonHeader {
        application_idx: find(&["application"]),
        pid_idx: find(&["processid"]),
        swapchain_idx: find(&["swapchainaddress"]),
        dropped_idx: find(&["dropped"]),
        time_idx,
        time_is_ms,
        frametime_idx,
    })
}

/// Parse one PresentMon CSV data row using a previously parsed header.
pub fn parse_csv_row(header: &PresentMonHeader, line: &str) -> Option<ParsedFrame> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    let fields: Vec<&str> = trimmed.split(',').collect();
    let raw_ft = fields.get(header.frametime_idx)?.trim();
    let frametime_ms: f64 = raw_ft.parse().ok()?;
    if !frametime_ms.is_finite() || frametime_ms <= 0.0 || frametime_ms > 10_000.0 {
        return None;
    }

    let pid = header
        .pid_idx
        .and_then(|i| fields.get(i))
        .and_then(|s| s.trim().parse::<u32>().ok());

    let application = header
        .application_idx
        .and_then(|i| fields.get(i))
        .map(|s| s.trim().trim_matches('"').to_string())
        .filter(|s| !s.is_empty());

    let swapchain = header
        .swapchain_idx
        .and_then(|i| fields.get(i))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "default".to_string());

    let dropped = header
        .dropped_idx
        .and_then(|i| fields.get(i))
        .map(|s| {
            let v = s.trim();
            v == "1" || v.eq_ignore_ascii_case("true")
        })
        .unwrap_or(false);

    let time_s = header
        .time_idx
        .and_then(|i| fields.get(i))
        .and_then(|s| s.trim().parse::<f64>().ok())
        .filter(|t| t.is_finite() && *t >= 0.0)
        .map(|t| if header.time_is_ms { t / 1000.0 } else { t });

    Some(ParsedFrame {
        pid,
        application,
        swapchain,
        dropped,
        time_s,
        frametime_ms,
    })
}

#[derive(Debug, Clone)]
struct FrameSample {
    time_s: f64,
    frametime_ms: f64,
}

#[derive(Debug, Clone, Default)]
pub struct FpsSnapshot {
    pub fps_current: Option<f32>,
    pub fps_avg: Option<f32>,
    pub fps_1_low: Option<f32>,
    pub fps_01_low: Option<f32>,
    pub frametimes_ms: Vec<f32>,
}

/// Computes rolling FPS, 1% low, 0.1% low, and sparkline frametimes from
/// streamed PresentMon frame events.
pub struct FpsTracker {
    chains: HashMap<(Option<u32>, String), VecDeque<FrameSample>>,
    synthetic_time_s: HashMap<(Option<u32>, String), f64>,
    /// Last frame arrival per PID, so a stopped game cannot borrow freshness
    /// from another process's frames.
    last_frame_instant: HashMap<Option<u32>, Instant>,
}

impl Default for FpsTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl FpsTracker {
    pub fn new() -> Self {
        Self {
            chains: HashMap::new(),
            synthetic_time_s: HashMap::new(),
            last_frame_instant: HashMap::new(),
        }
    }

    pub fn clear(&mut self) {
        self.chains.clear();
        self.synthetic_time_s.clear();
        self.last_frame_instant.clear();
    }

    /// PIDs that produced a frame within `max_age`, used to tell a real game
    /// apart from launchers and anti-cheat helpers that only own a window.
    pub fn recent_pids(&self, now: Instant, max_age: Duration) -> HashSet<u32> {
        self.last_frame_instant
            .iter()
            .filter_map(|(pid, at)| {
                let pid = (*pid)?;
                let fresh = now.saturating_duration_since(*at) <= max_age;
                fresh.then_some(pid)
            })
            .collect()
    }

    /// Frames presented per PID within `max_age`. The game normally presents
    /// far more than a launcher or anti-cheat splash, so this ranks candidates.
    pub fn recent_frame_counts(&self, now: Instant, max_age: Duration) -> HashMap<u32, usize> {
        let window_s = max_age.as_secs_f64();
        let mut counts = HashMap::new();
        for ((pid, _), chain) in &self.chains {
            let Some(pid) = *pid else { continue };
            let fresh = self
                .last_frame_instant
                .get(&Some(pid))
                .map(|at| now.saturating_duration_since(*at) <= max_age)
                .unwrap_or(false);
            let Some(latest) = chain.back().map(|f| f.time_s) else {
                continue;
            };
            if !fresh {
                continue;
            }
            let recent = chain
                .iter()
                .rev()
                .take_while(|f| latest - f.time_s <= window_s)
                .count();
            *counts.entry(pid).or_insert(0) += recent;
        }
        counts
    }

    pub fn push_frame(&mut self, frame: ParsedFrame, now: Instant) {
        self.last_frame_instant.insert(frame.pid, now);
        // Key by process as well as swapchain: PresentMon runs unfiltered, so
        // unrelated applications must never be mixed into the game's FPS.
        let key = (frame.pid, frame.swapchain);

        let time_s = match frame.time_s {
            Some(t) => t,
            None => {
                let acc = self.synthetic_time_s.entry(key.clone()).or_insert(0.0);
                *acc += frame.frametime_ms / 1000.0;
                *acc
            }
        };

        let queue = self.chains.entry(key).or_default();
        queue.push_back(FrameSample {
            time_s,
            frametime_ms: frame.frametime_ms,
        });

        while queue.len() > ROLLING_MAX_FRAMES {
            queue.pop_front();
        }
        if let Some(latest) = queue.back().map(|f| f.time_s) {
            while let Some(front) = queue.front() {
                if latest - front.time_s > ROLLING_WINDOW_SECS && queue.len() > SPARKLINE_LEN {
                    queue.pop_front();
                } else {
                    break;
                }
            }
        }
    }

    /// Select the primary active swapchain (the one with the most recent
    /// frames in the last second, breaking ties by total frames). When
    /// `pid` is given, only that process's chains are considered.
    fn active_chain(&self, pid: Option<u32>) -> Option<(Option<u32>, &VecDeque<FrameSample>)> {
        self.chains
            .iter()
            .filter(|((chain_pid, _), q)| !q.is_empty() && (pid.is_none() || *chain_pid == pid))
            .map(|((chain_pid, _), q)| (*chain_pid, q))
            .max_by_key(|(_, q)| {
                let latest = q.back().map(|f| f.time_s).unwrap_or(0.0);
                let recent = q
                    .iter()
                    .rev()
                    .take_while(|f| latest - f.time_s <= CURRENT_FPS_WINDOW_SECS)
                    .count();
                (recent, q.len())
            })
    }

    pub fn snapshot(&self, now: Instant, pid: Option<u32>) -> FpsSnapshot {
        let Some((chain_pid, chain)) = self.active_chain(pid) else {
            return FpsSnapshot::default();
        };
        if chain.is_empty() {
            return FpsSnapshot::default();
        }

        // If PresentMon stopped producing frames for this PID, report
        // "unavailable" rather than a fabricated 0 FPS.
        let stale = self
            .last_frame_instant
            .get(&chain_pid)
            .map(|t| now.saturating_duration_since(*t).as_secs_f64() > STALE_FPS_TIMEOUT_SECS)
            .unwrap_or(true);
        if stale {
            return FpsSnapshot::default();
        }

        let latest_time_s = chain.back().map(|f| f.time_s).unwrap_or(0.0);

        let mut sum_ms = 0.0;
        let mut count = 0usize;
        for f in chain.iter().rev() {
            if latest_time_s - f.time_s <= CURRENT_FPS_WINDOW_SECS {
                sum_ms += f.frametime_ms;
                count += 1;
            } else {
                break;
            }
        }
        let fps_current = if count > 0 && sum_ms > 0.0 {
            round1((1000.0 * count as f64 / sum_ms) as f32)
        } else {
            None
        };

        let frametimes: Vec<f64> = chain.iter().map(|f| f.frametime_ms).collect();
        let stats = compute_fps_stats(&frametimes);

        let sparkline: Vec<f32> = chain
            .iter()
            .rev()
            .take(SPARKLINE_LEN)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .filter_map(|f| round2(f.frametime_ms as f32))
            .collect();

        FpsSnapshot {
            fps_current,
            fps_avg: stats.fps_avg,
            fps_1_low: stats.fps_1_low,
            fps_01_low: stats.fps_01_low,
            frametimes_ms: sparkline,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct RollingFpsStats {
    pub fps_avg: Option<f32>,
    pub fps_1_low: Option<f32>,
    pub fps_01_low: Option<f32>,
}

/// Compute average FPS, 1% low FPS, and 0.1% low FPS from a slice of frame times (ms).
///
/// - `fps_avg` = 1000 / mean(frametimes)
/// - `fps_1_low` = 1000 / mean(worst 1% of frametimes, at least 1 frame)
/// - `fps_01_low` = 1000 / mean(worst 0.1% of frametimes, at least 1 frame)
pub fn compute_fps_stats(frametimes_ms: &[f64]) -> RollingFpsStats {
    let valid: Vec<f64> = frametimes_ms
        .iter()
        .copied()
        .filter(|ft| ft.is_finite() && *ft > 0.0)
        .collect();
    if valid.is_empty() {
        return RollingFpsStats::default();
    }

    let n = valid.len();
    let total_ms: f64 = valid.iter().sum();
    let fps_avg = if total_ms > 0.0 {
        round1((1000.0 * n as f64 / total_ms) as f32)
    } else {
        None
    };

    let mut sorted_desc = valid;
    sorted_desc.sort_by(|a, b| b.total_cmp(a));

    let low_fps = |fraction: f64| -> Option<f32> {
        let k = ((n as f64) * fraction).ceil() as usize;
        let k = k.max(1).min(n);
        let worst_mean = sorted_desc[..k].iter().sum::<f64>() / k as f64;
        if worst_mean > 0.0 {
            round1((1000.0 / worst_mean) as f32)
        } else {
            None
        }
    };

    RollingFpsStats {
        fps_avg,
        fps_1_low: low_fps(0.01),
        fps_01_low: low_fps(0.001),
    }
}

// ---------------------------------------------------------------------------
// Permissions & UAC Setup
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
pub struct FpsPermissionState {
    pub is_elevated: bool,
    pub in_perf_log_users: bool,
}

impl FpsPermissionState {
    pub fn can_capture(self) -> bool {
        self.is_elevated || self.in_perf_log_users
    }
}

#[cfg(windows)]
fn check_well_known_sid(sid_type: windows::Win32::Security::WELL_KNOWN_SID_TYPE) -> bool {
    use windows::core::BOOL;
    use windows::Win32::Security::{CheckTokenMembership, CreateWellKnownSid, PSID};

    let mut sid_buf = [0u8; 68];
    let mut sid_size = sid_buf.len() as u32;
    let psid = PSID(sid_buf.as_mut_ptr() as *mut core::ffi::c_void);
    if unsafe { CreateWellKnownSid(sid_type, None, Some(psid), &mut sid_size) }.is_err() {
        return false;
    }
    let mut is_member = BOOL(0);
    if unsafe { CheckTokenMembership(None, psid, &mut is_member) }.is_err() {
        return false;
    }
    is_member.as_bool()
}

pub fn check_fps_permissions() -> FpsPermissionState {
    #[cfg(windows)]
    {
        use windows::Win32::Security::{
            WinBuiltinAdministratorsSid, WinBuiltinPerfLoggingUsersSid,
        };
        FpsPermissionState {
            is_elevated: check_well_known_sid(WinBuiltinAdministratorsSid),
            in_perf_log_users: check_well_known_sid(WinBuiltinPerfLoggingUsersSid),
        }
    }
    #[cfg(not(windows))]
    {
        FpsPermissionState {
            is_elevated: false,
            in_perf_log_users: false,
        }
    }
}

#[cfg(windows)]
fn current_sam_user() -> Result<String, String> {
    let username = std::env::var("USERNAME")
        .map_err(|_| "Could not determine the current Windows username.".to_string())?;
    let user = username.trim();
    if user.is_empty() {
        return Err("Current Windows username is empty.".into());
    }
    if let Ok(domain) = std::env::var("USERDOMAIN") {
        let dom = domain.trim();
        if !dom.is_empty() {
            return Ok(format!("{dom}\\{user}"));
        }
    }
    Ok(user.to_string())
}

/// Prompts once via UAC to add the current Windows user to the built-in
/// "Performance Log Users" group (SID S-1-5-32-559, locale-independent).
/// Windows requires signing out and back in for the updated logon token to apply.
pub fn enable_fps_capture_uac() -> Result<EnableFpsCaptureResult, String> {
    #[cfg(windows)]
    {
        use windows::core::PCWSTR;
        use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
        use windows::Win32::System::Threading::{
            GetExitCodeProcess, TerminateProcess, WaitForSingleObject,
        };
        use windows::Win32::UI::Shell::{
            ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
        };
        use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

        let perms = check_fps_permissions();
        if perms.can_capture() {
            return Ok(EnableFpsCaptureResult {
                ok: true,
                requires_sign_out: false,
                message: "FPS capture permissions are already active.".into(),
            });
        }

        let target_user = current_sam_user()?;
        // Locale-independent built-in group SID (S-1-5-32-559). The script is
        // idempotent so pressing setup again after a failed sign-out still
        // succeeds, and it is encoded to avoid command-line quoting issues.
        let ps_script = r#"
$ErrorActionPreference = 'Stop'
$sid = [System.Security.Principal.SecurityIdentifier]::new('S-1-5-32-559')
$group = Get-LocalGroup -SID $sid
$me = [System.Security.Principal.WindowsIdentity]::GetCurrent()
$member = Get-LocalGroupMember -Group $group.Name | Where-Object { $_.SID.Value -eq $me.User.Value }
if (-not $member) {
    Add-LocalGroupMember -Group $group.Name -Member $me.Name -ErrorAction Stop
}
"#;
        use base64::{engine::general_purpose::STANDARD, Engine as _};
        let encoded: String = STANDARD.encode(
            ps_script
                .encode_utf16()
                .flat_map(|unit| unit.to_le_bytes())
                .collect::<Vec<u8>>(),
        );
        let ps_args = format!(
            "-NoProfile -NonInteractive -WindowStyle Hidden -ExecutionPolicy Bypass -EncodedCommand {encoded}"
        );

        let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };
        let verb_w = wide("runas");
        let file_w = wide("powershell.exe");
        let args_w = wide(&ps_args);

        let mut info = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_FLAG_NO_UI,
            lpVerb: PCWSTR(verb_w.as_ptr()),
            lpFile: PCWSTR(file_w.as_ptr()),
            lpParameters: PCWSTR(args_w.as_ptr()),
            nShow: SW_HIDE.0 as i32,
            ..Default::default()
        };

        if let Err(err) = unsafe { ShellExecuteExW(&mut info) } {
            let code = err.code().0 as u32 & 0xFFFF;
            if code == 1223 {
                return Err(
                    "Administrator permission was cancelled. FPS capture setup was not completed."
                        .into(),
                );
            }
            return Err(format!("Could not launch elevated setup: {err}"));
        }

        if info.hProcess.is_invalid() {
            return Err("Elevated setup process did not start.".into());
        }

        let wait_res = unsafe { WaitForSingleObject(info.hProcess, 120_000) };
        let timed_out = wait_res != WAIT_OBJECT_0;
        let mut exit_code: u32 = 1;
        unsafe {
            if timed_out {
                let _ = TerminateProcess(info.hProcess, 1);
                let _ = WaitForSingleObject(info.hProcess, 5_000);
            }
            let _ = GetExitCodeProcess(info.hProcess, &mut exit_code);
            let _ = CloseHandle(info.hProcess);
        }

        if timed_out {
            return Err(
                "FPS capture setup timed out. Approve the administrator prompt and try again."
                    .into(),
            );
        }
        if wait_res != WAIT_OBJECT_0 || exit_code != 0 {
            return Err(format!(
                "Adding '{target_user}' to Performance Log Users failed (exit code {exit_code}). \
                 If you were already added earlier, sign out of Windows and sign back in."
            ));
        }

        Ok(EnableFpsCaptureResult {
            ok: true,
            requires_sign_out: true,
            message: format!(
                "Added {target_user} to Performance Log Users. Please sign out of Windows and sign back in for FPS capture to take effect."
            ),
        })
    }
    #[cfg(not(windows))]
    {
        Err("FPS capture via PresentMon is only supported on Windows.".into())
    }
}

// ---------------------------------------------------------------------------
// PresentMon Sidecar Runner
// ---------------------------------------------------------------------------

pub fn resolve_presentmon_path() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("PresentMon.exe"));
            candidates.push(dir.join("PresentMon-x86_64-pc-windows-msvc.exe"));
            candidates.push(dir.join("binaries").join("PresentMon.exe"));
            candidates.push(
                dir.join("binaries")
                    .join("PresentMon-x86_64-pc-windows-msvc.exe"),
            );
        }
    }
    let manifest_bin = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("binaries")
        .join("PresentMon-x86_64-pc-windows-msvc.exe");
    candidates.push(manifest_bin);

    candidates.into_iter().find(|p| p.is_file())
}

#[cfg(windows)]
fn create_kill_on_close_job() -> Option<usize> {
    use windows::core::PCWSTR;
    use windows::Win32::System::JobObjects::{
        CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };

    let job = unsafe { CreateJobObjectW(None, PCWSTR::null()) }.ok()?;
    if job.is_invalid() {
        return None;
    }

    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    let ok = unsafe {
        SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &limits as *const _ as *const core::ffi::c_void,
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )
    }
    .is_ok();

    if !ok {
        use windows::Win32::Foundation::CloseHandle;
        unsafe {
            let _ = CloseHandle(job);
        }
        return None;
    }

    Some(job.0 as usize)
}

#[cfg(windows)]
fn assign_child_to_job(job: usize, child: &Child) -> bool {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::JobObjects::AssignProcessToJobObject;

    let raw = child.as_raw_handle();
    unsafe {
        AssignProcessToJobObject(
            HANDLE(job as *mut core::ffi::c_void),
            HANDLE(raw as *mut core::ffi::c_void),
        )
        .is_ok()
    }
}

#[cfg(windows)]
fn read_pipe_nonblocking<H: std::os::windows::io::AsRawHandle>(
    pipe: &mut H,
    out: &mut Vec<u8>,
) -> bool {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::ReadFile;
    use windows::Win32::System::Pipes::PeekNamedPipe;

    let handle = HANDLE(pipe.as_raw_handle() as *mut core::ffi::c_void);
    let mut read_any = false;

    for _ in 0..16 {
        let mut avail: u32 = 0;
        let peek_ok =
            unsafe { PeekNamedPipe(handle, None, 0, None, Some(&mut avail), None) }.is_ok();
        if !peek_ok || avail == 0 {
            break;
        }
        let to_read = avail.min(65_536) as usize;
        let start = out.len();
        out.resize(start + to_read, 0);
        let mut actual: u32 = 0;
        let read_ok = unsafe {
            ReadFile(
                handle,
                Some(&mut out[start..start + to_read]),
                Some(&mut actual),
                None,
            )
        }
        .is_ok();
        out.truncate(start + actual as usize);
        if !read_ok || actual == 0 {
            break;
        }
        read_any = true;
    }

    read_any
}

fn classify_presentmon_spawn_error(err: &std::io::Error) -> (FpsCaptureStatus, String) {
    match err.raw_os_error() {
        Some(2) | Some(3) => (
            FpsCaptureStatus::Failed,
            "PresentMon sidecar executable could not be found.".into(),
        ),
        Some(5) | Some(225) | Some(226) | Some(1260) => (
            FpsCaptureStatus::Failed,
            format!("PresentMon was blocked by Windows or antivirus software ({err})."),
        ),
        Some(740) => (
            FpsCaptureStatus::NeedsSetup,
            "PresentMon requires administrator rights or Performance Log Users membership.".into(),
        ),
        _ => (
            FpsCaptureStatus::Failed,
            format!("Could not start PresentMon sidecar: {err}"),
        ),
    }
}

fn classify_presentmon_stderr(stderr_text: &str) -> Option<(FpsCaptureStatus, String)> {
    let lower = stderr_text.to_ascii_lowercase();
    if lower.contains("access denied") || lower.contains("performance log users") {
        return Some((
            FpsCaptureStatus::NeedsSetup,
            "PresentMon access denied: add your user to Performance Log Users and sign out/in."
                .into(),
        ));
    }
    if lower.contains("failed to start trace session") || lower.contains("error:") {
        let first_err = stderr_text
            .lines()
            .find(|l| l.to_ascii_lowercase().contains("error:"))
            .unwrap_or(stderr_text)
            .trim()
            .to_string();
        return Some((FpsCaptureStatus::Failed, first_err));
    }
    None
}

pub struct PresentMonRunner {
    child: Option<Child>,
    #[cfg(windows)]
    job_handle: Option<usize>,
    session_name: String,
    stdout_buf: Vec<u8>,
    stderr_buf: Vec<u8>,
    header: Option<PresentMonHeader>,
    tracker: FpsTracker,
    command_line: Option<String>,
    last_output_line: Option<String>,
    stderr_tail: Option<String>,
    exit_code: Option<i32>,
    /// Per-PID count of CSV frame rows seen since this runner started.
    pub present_counts: HashMap<u32, u64>,
    /// Application names observed per PID (from PresentMon's Application column).
    pub application_names: HashMap<u32, String>,
    /// Last PID seen presenting, for diagnostics.
    pub last_present_pid: Option<u32>,
    /// Set when the process exited on its own; the service may restart it.
    pub spawn_failed: bool,
    pub status: FpsCaptureStatus,
    pub status_message: Option<String>,
}

fn cleanup_legacy_presentmon_sessions() {
    use std::sync::Once;
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        #[cfg(windows)]
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        let query = {
            let mut cmd = Command::new("logman");
            cmd.args(["query", "-ets"]);
            #[cfg(windows)]
            cmd.creation_flags(CREATE_NO_WINDOW);
            cmd.output()
        };
        let Ok(output) = query else {
            return;
        };
        let text = String::from_utf8_lossy(&output.stdout);
        for line in text.lines() {
            let Some(name) = line.split_whitespace().next() else {
                continue;
            };
            if !name.starts_with("SmozPresentMon_") {
                continue;
            }
            let mut cmd = Command::new("logman");
            cmd.args(["stop", name, "-ets"]);
            #[cfg(windows)]
            cmd.creation_flags(CREATE_NO_WINDOW);
            let _ = cmd.output();
        }
    });
}

impl PresentMonRunner {
    pub fn start() -> Self {
        let perms = check_fps_permissions();
        cleanup_legacy_presentmon_sessions();
        // A stable session name lets `--stop_existing_session` reclaim a
        // session left behind by a previous crash instead of leaking a new
        // per-PID ETW session on every launch.
        let session_name = "SmozPresentMon".to_string();
        let mut runner = Self {
            child: None,
            #[cfg(windows)]
            job_handle: None,
            session_name,
            stdout_buf: Vec::with_capacity(8192),
            stderr_buf: Vec::with_capacity(2048),
            header: None,
            tracker: FpsTracker::new(),
            command_line: None,
            last_output_line: None,
            stderr_tail: None,
            exit_code: None,
            present_counts: HashMap::new(),
            application_names: HashMap::new(),
            last_present_pid: None,
            spawn_failed: false,
            status: FpsCaptureStatus::Ok,
            status_message: None,
        };

        if !perms.can_capture() {
            runner.status = FpsCaptureStatus::NeedsSetup;
            runner.status_message = Some(
                "FPS capture requires Performance Log Users group membership or administrator rights."
                    .into(),
            );
            return runner;
        }

        let Some(bin_path) = resolve_presentmon_path() else {
            runner.status = FpsCaptureStatus::Failed;
            runner.status_message = Some("PresentMon sidecar binary is missing.".into());
            return runner;
        };

        // Intentionally NO --process_name filter: launchers/stubs often start
        // the real game as a child process, which a name filter would miss.
        // We parse ProcessID from the CSV and attribute frames ourselves.
        // `--terminate_on_proc_exit` is omitted because it needs a target
        // filter; the service owns the lifecycle and stops us explicitly.
        let mut cmd = Command::new(&bin_path);
        cmd.args([
            "--output_stdout",
            "--v2_metrics",
            // Emit CPUStartTime in milliseconds rather than raw QPC ticks so
            // window math does not depend on the QPC frequency.
            "--qpc_time_ms",
            "--no_console_stats",
            "--no_track_input",
            "--no_track_gpu",
            "--no_track_display",
            "--session_name",
            &runner.session_name,
            "--stop_existing_session",
        ]);
        runner.command_line = Some(format!(
            "{} --output_stdout --v2_metrics --qpc_time_ms --no_console_stats --no_track_input --no_track_gpu --no_track_display --session_name {} --stop_existing_session",
            bin_path.to_string_lossy(),
            runner.session_name
        ));
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        match cmd.spawn() {
            Ok(child) => {
                #[cfg(windows)]
                {
                    if let Some(job) = create_kill_on_close_job() {
                        if assign_child_to_job(job, &child) {
                            runner.job_handle = Some(job);
                        } else {
                            use windows::Win32::Foundation::{CloseHandle, HANDLE};
                            unsafe {
                                let _ = CloseHandle(HANDLE(job as *mut core::ffi::c_void));
                            }
                        }
                    }
                }
                runner.child = Some(child);
            }
            Err(err) => {
                let (status, msg) = classify_presentmon_spawn_error(&err);
                runner.status = status;
                runner.status_message = Some(msg);
                runner.spawn_failed = true;
            }
        }

        runner
    }

    pub fn is_running(&self) -> bool {
        self.child.is_some()
    }

    /// PIDs that presented a frame within `max_age`.
    pub fn recent_pids(&self, now: Instant, max_age: Duration) -> HashSet<u32> {
        self.tracker.recent_pids(now, max_age)
    }

    /// Recent frame counts per PID within `max_age`.
    pub fn recent_frame_counts(&self, now: Instant, max_age: Duration) -> HashMap<u32, usize> {
        self.tracker.recent_frame_counts(now, max_age)
    }

    /// True when the process has exited and should be restarted (e.g. another
    /// ETW session was stopped, or the sidecar died) while a game is running.
    pub fn needs_restart(&self) -> bool {
        self.child.is_none()
            && !self.spawn_failed
            && matches!(self.status, FpsCaptureStatus::Ok | FpsCaptureStatus::Failed)
    }

    pub fn diagnostics(
        &self,
        perms: FpsPermissionState,
        requires_sign_out: bool,
    ) -> PresentMonDiagnostic {
        let path = resolve_presentmon_path();
        PresentMonDiagnostic {
            bundled: path.is_some(),
            path: path.map(|p| p.to_string_lossy().to_string()),
            running: self.child.is_some(),
            command: self.command_line.clone(),
            last_output_line: self.last_output_line.clone(),
            stderr: self.stderr_line(),
            exit_code: self.exit_code,
            status: self.status,
            status_message: self.status_message.clone(),
            etw_permission_ok: perms.can_capture(),
            in_perf_log_users: perms.in_perf_log_users,
            is_elevated: perms.is_elevated,
            requires_sign_out,
        }
    }

    /// The most recent non-empty stderr line (used to surface AV/ETW errors).
    pub fn stderr_line(&self) -> Option<String> {
        self.stderr_tail
            .as_deref()
            .and_then(|text| text.lines().rev().find(|line| !line.trim().is_empty()))
            .map(|line| line.trim().to_string())
    }

    /// Non-blockingly drains PresentMon stdout & stderr and updates FPS state.
    pub fn poll(&mut self, allowed_pids: Option<&HashSet<u32>>, now: Instant) -> FpsSnapshot {
        let Some(child) = self.child.as_mut() else {
            return FpsSnapshot::default();
        };

        #[cfg(windows)]
        {
            if let Some(stdout) = child.stdout.as_mut() {
                read_pipe_nonblocking(stdout, &mut self.stdout_buf);
            }
            if let Some(stderr) = child.stderr.as_mut() {
                read_pipe_nonblocking(stderr, &mut self.stderr_buf);
            }
        }

        if !self.stderr_buf.is_empty() {
            let text = String::from_utf8_lossy(&self.stderr_buf).to_string();
            self.stderr_tail = Some(text.trim().to_string());
            if let Some((status, msg)) = classify_presentmon_stderr(&text) {
                self.status = status;
                self.status_message = Some(msg);
            }
            // Keep only tail if no newline yet, or clear processed lines
            if text.ends_with('\n') {
                self.stderr_buf.clear();
            }
        }

        while let Some(pos) = self.stdout_buf.iter().position(|&b| b == b'\n') {
            let line_bytes: Vec<u8> = self.stdout_buf.drain(..=pos).collect();
            let line = String::from_utf8_lossy(&line_bytes);
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            self.last_output_line = Some(trimmed.to_string());
            if self.header.is_none() {
                if let Some(h) = parse_csv_header(trimmed) {
                    self.header = Some(h);
                }
                continue;
            }
            if let Some(header) = self.header.as_ref() {
                if let Some(frame) = parse_csv_row(header, trimmed) {
                    // Always record present counts per PID, even for processes
                    // outside the tracked tree, so the service can discover the
                    // process that is actually presenting.
                    if let Some(pid) = frame.pid {
                        self.last_present_pid = Some(pid);
                        *self.present_counts.entry(pid).or_insert(0) += 1;
                        if let Some(name) = frame.application.as_ref() {
                            self.application_names
                                .entry(pid)
                                .or_insert_with(|| name.clone());
                        }
                    }
                    // Only frames from a known game PID feed the FPS tracker;
                    // never mix unrelated applications into the game's stats.
                    let is_game_frame = match (allowed_pids, frame.pid) {
                        (Some(allowed), Some(pid)) => !allowed.is_empty() && allowed.contains(&pid),
                        _ => false,
                    };
                    if is_game_frame {
                        self.tracker.push_frame(frame, now);
                    }
                }
            }
        }

        // Check if child exited unexpectedly
        if let Ok(Some(exit)) = child.try_wait() {
            self.exit_code = Some(exit.code().unwrap_or(-1));
            if !exit.success() && self.status == FpsCaptureStatus::Ok {
                self.status = FpsCaptureStatus::Failed;
                self.status_message = Some(format!("PresentMon exited unexpectedly ({exit})."));
            }
            self.child = None;
        }

        self.tracker.snapshot(now, None)
    }

    /// Snapshot FPS for a specific presenting PID. Returns an empty snapshot
    /// when that PID has produced no recent frames.
    pub fn snapshot_for(&self, pid: Option<u32>, now: Instant) -> FpsSnapshot {
        match pid {
            Some(pid) => self.tracker.snapshot(now, Some(pid)),
            None => FpsSnapshot::default(),
        }
    }

    pub fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        #[cfg(windows)]
        if let Some(job) = self.job_handle.take() {
            use windows::Win32::Foundation::{CloseHandle, HANDLE};
            use windows::Win32::System::JobObjects::TerminateJobObject;
            unsafe {
                let h = HANDLE(job as *mut core::ffi::c_void);
                let _ = TerminateJobObject(h, 0);
                let _ = CloseHandle(h);
            }
        }
        self.tracker.clear();
    }
}

impl Drop for PresentMonRunner {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn parses_v1_and_v2_presentmon_csv_headers_and_rows() {
        let v1_header = "Application,ProcessID,SwapChainAddress,PresentRuntime,SyncInterval,PresentFlags,AllowsTearing,PresentMode,TimeInSeconds,MsBetweenSimulationStart,MsBetweenPresents,MsBetweenDisplayChange,MsInPresentAPI,MsRenderPresentLatency,MsUntilDisplayed";
        let h1 = parse_csv_header(v1_header).expect("v1 header");
        let row1 = "Game.exe,1234,0x000001A0B0C0D0E0,DXGI,0,0,1,Hardware: Independent Flip,1.250000,16.6,8.3333,8.3333,0.12,2.1,5.0";
        let f1 = parse_csv_row(&h1, row1).expect("v1 row");
        assert_eq!(f1.pid, Some(1234));
        assert_eq!(f1.swapchain, "0x000001A0B0C0D0E0");
        assert!(!f1.dropped);
        assert_eq!(f1.time_s, Some(1.25));
        assert!((f1.frametime_ms - 8.3333).abs() < 1e-4);

        let v2_header = "\u{feff}Application,ProcessID,SwapChainAddress,PresentRuntime,SyncInterval,PresentFlags,AllowsTearing,PresentMode,CPUStartTime,FrameTime,CPUBusy,CPUWait";
        let h2 = parse_csv_header(v2_header).expect("v2 header");
        // CPUStartTime is emitted in milliseconds (--qpc_time_ms): 42500 ms = 42.5 s.
        let row2 = "Game.exe,5678,0x00000222,D3D12,0,0,0,Composed: Flip,42500.0,16.6667,4.2,12.4";
        let f2 = parse_csv_row(&h2, row2).expect("v2 row");
        assert_eq!(f2.pid, Some(5678));
        assert_eq!(f2.time_s, Some(42.5));
        assert!((f2.frametime_ms - 16.6667).abs() < 1e-4);
    }

    #[test]
    fn rejects_invalid_and_na_presentmon_rows() {
        let header = parse_csv_header(
            "Application,ProcessID,SwapChainAddress,Dropped,TimeInSeconds,msBetweenPresents",
        )
        .unwrap();
        assert!(parse_csv_row(&header, "").is_none());
        assert!(parse_csv_row(&header, "Game.exe,100,0x1,0,1.0,NA").is_none());
        assert!(parse_csv_row(&header, "Game.exe,100,0x1,0,1.0,0.0").is_none());
        assert!(parse_csv_row(&header, "Game.exe,100,0x1,0,1.0,-5.0").is_none());

        let dropped_row = parse_csv_row(&header, "Game.exe,100,0x1,1,1.0,10.0").unwrap();
        assert!(dropped_row.dropped);
    }

    #[test]
    fn computes_avg_1_low_and_01_low_accurately() {
        // 1000 frames: 990 at 10.0 ms (100 FPS), 9 at 20.0 ms (50 FPS), 1 at 50.0 ms (20 FPS)
        let mut frames = vec![10.0; 990];
        frames.extend(std::iter::repeat(20.0).take(9));
        frames.push(50.0);

        let stats = compute_fps_stats(&frames);
        // Mean frametime = (9900 + 180 + 50) / 1000 = 10.13 ms -> 1000 / 10.13 = 98.7 FPS
        assert_eq!(stats.fps_avg, Some(98.7));
        // Worst 1% (10 frames) = nine 20ms + one 50ms -> mean = 23.0 ms -> 1000 / 23.0 = 43.5 FPS
        assert_eq!(stats.fps_1_low, Some(43.5));
        // Worst 0.1% (1 frame) = 50.0 ms -> 20.0 FPS
        assert_eq!(stats.fps_01_low, Some(20.0));
    }

    #[test]
    fn tracker_maintains_sparkline_and_prefers_active_swapchain() {
        let mut tracker = FpsTracker::new();
        let base = Instant::now();

        // Auxiliary idle swapchain (2 frames)
        for i in 0..2 {
            tracker.push_frame(
                ParsedFrame {
                    pid: Some(100),
                    application: Some("Game.exe".into()),
                    swapchain: "0xAUX".into(),
                    dropped: false,
                    time_s: Some(i as f64 * 0.5),
                    frametime_ms: 500.0,
                },
                base,
            );
        }

        // Main game swapchain (150 frames at 10ms = 100 FPS)
        for i in 0..150 {
            tracker.push_frame(
                ParsedFrame {
                    pid: Some(100),
                    application: Some("Game.exe".into()),
                    swapchain: "0xMAIN".into(),
                    dropped: false,
                    time_s: Some(i as f64 * 0.01),
                    frametime_ms: 10.0,
                },
                base + Duration::from_millis(i * 10),
            );
        }

        let snap = tracker.snapshot(base + Duration::from_millis(1500), None);
        assert_eq!(snap.fps_current, Some(100.0));
        assert_eq!(snap.fps_avg, Some(100.0));
        assert_eq!(snap.fps_1_low, Some(100.0));
        assert_eq!(snap.fps_01_low, Some(100.0));
        assert_eq!(snap.frametimes_ms.len(), SPARKLINE_LEN);
        assert!(snap
            .frametimes_ms
            .iter()
            .all(|&ft| (ft - 10.0).abs() < 0.01));

        // Stale timeout reports "unavailable" instead of a fabricated 0 FPS
        let stale_snap = tracker.snapshot(base + Duration::from_secs(5), None);
        assert_eq!(stale_snap.fps_current, None);
    }

    #[test]
    fn tracker_isolates_fps_per_process_for_unfiltered_capture() {
        let mut tracker = FpsTracker::new();
        let base = Instant::now();

        // A noisy browser compositor at 30 FPS must not contaminate the game.
        for i in 0..60 {
            tracker.push_frame(
                ParsedFrame {
                    pid: Some(500),
                    application: Some("browser.exe".into()),
                    swapchain: "0xB".into(),
                    dropped: false,
                    time_s: Some(i as f64 / 30.0),
                    frametime_ms: 33.333,
                },
                base + Duration::from_millis(i * 33),
            );
        }
        // The game presents at 120 FPS.
        for i in 0..120 {
            tracker.push_frame(
                ParsedFrame {
                    pid: Some(100),
                    application: Some("Game.exe".into()),
                    swapchain: "0xG".into(),
                    dropped: false,
                    time_s: Some(i as f64 / 120.0),
                    frametime_ms: 8.333,
                },
                base + Duration::from_millis(i * 8),
            );
        }

        let now = base + Duration::from_millis(1000);
        let game = tracker.snapshot(now, Some(100));
        assert_eq!(game.fps_current, Some(120.0));
        let browser = tracker.snapshot(now, Some(500));
        assert_eq!(browser.fps_current, Some(30.0));
        // No frames for an untracked PID -> unavailable, not another app's FPS.
        assert_eq!(tracker.snapshot(now, Some(999)).fps_current, None);
    }

    #[test]
    fn classifies_spawn_and_stderr_errors_cleanly() {
        let not_found = std::io::Error::from_raw_os_error(2);
        assert_eq!(
            classify_presentmon_spawn_error(&not_found).0,
            FpsCaptureStatus::Failed
        );

        let av_blocked = std::io::Error::from_raw_os_error(225);
        let (st, msg) = classify_presentmon_spawn_error(&av_blocked);
        assert_eq!(st, FpsCaptureStatus::Failed);
        assert!(msg.to_ascii_lowercase().contains("antivirus"));

        let stderr_denied = "warning: ...\nerror: failed to start trace session: access denied.\nPerformance Log Users";
        let (st2, _) = classify_presentmon_stderr(stderr_denied).expect("classified");
        assert_eq!(st2, FpsCaptureStatus::NeedsSetup);

        let stderr_other = "error: failed to start trace session: unknown";
        let (st3, _) = classify_presentmon_stderr(stderr_other).expect("classified");
        assert_eq!(st3, FpsCaptureStatus::Failed);
    }
}
