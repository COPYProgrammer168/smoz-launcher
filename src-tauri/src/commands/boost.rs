use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use chrono::Utc;
use serde::Serialize;
use tauri::{AppHandle, Emitter};

pub const BOOST_PROGRESS_EVENT: &str = "boost-progress";
pub const BOOST_FINISHED_EVENT: &str = "boost-finished";
pub const SCAN_PROGRESS_EVENT: &str = "scan-progress";
pub const SCAN_FINISHED_EVENT: &str = "scan-finished";

const SCAN_TIMEOUT: Duration = Duration::from_secs(15 * 60);

struct QuickScanOutcome {
    status: String,
    message: String,
    duration: Duration,
    log_tail: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanThreat {
    pub name: String,
    pub path: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanReport {
    pub status: String,
    pub message: String,
    pub duration_seconds: u64,
    pub threats: Vec<ScanThreat>,
    pub signature_version: Option<String>,
    pub engine_version: Option<String>,
    pub last_quick_scan: Option<String>,
    pub started_at: String,
    pub finished_at: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanState {
    pub running: bool,
    pub started_at: Option<String>,
    pub report: Option<ScanReport>,
}

impl ScanState {
    const fn empty() -> Self {
        Self {
            running: false,
            started_at: None,
            report: None,
        }
    }
}

static SCAN: Mutex<ScanState> = Mutex::new(ScanState::empty());

fn lock_scan() -> MutexGuard<'static, ScanState> {
    SCAN.lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn emit_scan_progress(app: &AppHandle) {
    let state = lock_scan().clone();
    let _ = app.emit(SCAN_PROGRESS_EVENT, state);
}

#[tauri::command]
pub fn get_scan_state() -> ScanState {
    lock_scan().clone()
}

#[tauri::command]
pub fn run_virus_scan(app: AppHandle) -> Result<(), String> {
    {
        let mut state = lock_scan();
        if state.running {
            return Err("A virus scan is already running.".to_string());
        }
        state.running = true;
        state.started_at = Some(Utc::now().to_rfc3339());
        state.report = None;
    }
    emit_scan_progress(&app);

    std::thread::spawn(move || {
        let started_at = lock_scan()
            .started_at
            .clone()
            .unwrap_or_else(|| Utc::now().to_rfc3339());
        let mut errors = Vec::new();
        let outcome = quick_scan(&mut errors, "smoz-virus-scan.log");
        let details = defender_details(&outcome);
        let report = ScanReport {
            status: outcome.status,
            message: outcome.message,
            duration_seconds: outcome.duration.as_secs(),
            threats: details.threats,
            signature_version: details.signature_version,
            engine_version: details.engine_version,
            last_quick_scan: details.last_quick_scan,
            started_at,
            finished_at: Utc::now().to_rfc3339(),
        };
        if !errors.is_empty() {
            eprintln!("SMOZ virus scan: {}", errors.join("; "));
        }
        {
            let mut state = lock_scan();
            state.running = false;
            state.started_at = None;
            state.report = Some(report.clone());
        }
        let _ = app.emit(SCAN_FINISHED_EVENT, report);
    });

    Ok(())
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BoostStep {
    pub step: String,
    pub status: String,
    pub freed_bytes: u64,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BoostReport {
    pub freed_bytes: u64,
    pub recycle_bytes: u64,
    pub temp_bytes: u64,
    pub disk_free_bytes: u64,
    pub disk_total_bytes: u64,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BoostState {
    pub running: bool,
    pub steps: Vec<BoostStep>,
    pub report: Option<BoostReport>,
}

impl BoostState {
    const fn empty() -> Self {
        Self {
            running: false,
            steps: Vec::new(),
            report: None,
        }
    }
}

static BOOST: Mutex<BoostState> = Mutex::new(BoostState::empty());

fn lock_boost() -> MutexGuard<'static, BoostState> {
    BOOST
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn record_step(
    app: &AppHandle,
    step: &str,
    status: &str,
    freed_bytes: u64,
    detail: impl Into<String>,
) {
    let progress = BoostStep {
        step: step.to_string(),
        status: status.to_string(),
        freed_bytes,
        detail: detail.into(),
    };
    {
        let mut state = lock_boost();
        if let Some(existing) = state.steps.iter_mut().find(|item| item.step == step) {
            *existing = progress.clone();
        } else {
            state.steps.push(progress.clone());
        }
    }
    let _ = app.emit(BOOST_PROGRESS_EVENT, progress);
}

#[tauri::command]
pub fn run_system_boost(app: AppHandle) -> Result<(), String> {
    {
        let mut state = lock_boost();
        if state.running {
            return Err("A boost is already running.".to_string());
        }
        state.running = true;
        state.steps.clear();
        state.report = None;
    }

    std::thread::spawn(move || {
        let report = perform_boost(&app);
        {
            let mut state = lock_boost();
            state.running = false;
            state.report = Some(report.clone());
        }
        let _ = app.emit(BOOST_FINISHED_EVENT, report);
    });

    Ok(())
}

#[tauri::command]
pub fn get_boost_state() -> BoostState {
    lock_boost().clone()
}

fn perform_boost(app: &AppHandle) -> BoostReport {
    let mut errors = Vec::new();

    record_step(app, "recycle", "running", 0, "Emptying the Recycle Bin");
    let recycle = empty_recycle_bin(&mut errors);
    let recycle_detail = if recycle > 0 {
        format!("Recycle Bin emptied, {} freed", format_bytes(recycle))
    } else {
        "Recycle Bin was already empty".to_string()
    };
    record_step(app, "recycle", "ok", recycle, recycle_detail);

    record_step(app, "temp", "running", 0, "Deleting temporary files");
    let temp = clean_temp_files(&mut errors);
    let temp_detail = if temp > 0 {
        format!("Deleted {} of temporary files", format_bytes(temp))
    } else {
        "No temporary files could be deleted".to_string()
    };
    record_step(app, "temp", "ok", temp, temp_detail);

    let (disk_free, disk_total) = disk_space();
    record_step(
        app,
        "space",
        "ok",
        disk_free,
        format!(
            "{} free of {}",
            format_bytes(disk_free),
            format_bytes(disk_total)
        ),
    );

    BoostReport {
        freed_bytes: recycle.saturating_add(temp),
        recycle_bytes: recycle,
        temp_bytes: temp,
        disk_free_bytes: disk_free,
        disk_total_bytes: disk_total,
        errors,
    }
}

fn format_duration(duration: Duration) -> String {
    let seconds = duration.as_secs();
    if seconds >= 3_600 {
        format!("{}h {}m", seconds / 3_600, (seconds % 3_600) / 60)
    } else if seconds >= 60 {
        format!("{}m {}s", seconds / 60, seconds % 60)
    } else {
        format!("{seconds}s")
    }
}

fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;

    let value = bytes as f64;
    if value >= GB {
        format!("{:.2} GB", value / GB)
    } else if value >= MB {
        format!("{:.1} MB", value / MB)
    } else if value >= KB {
        format!("{:.0} KB", value / KB)
    } else {
        format!("{bytes} B")
    }
}

#[cfg(windows)]
fn empty_recycle_bin(errors: &mut Vec<String>) -> u64 {
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::{
        SHEmptyRecycleBinW, SHQueryRecycleBinW, SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI,
        SHERB_NOSOUND, SHQUERYRBINFO,
    };

    let mut info = SHQUERYRBINFO {
        cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32,
        i64Size: 0,
        i64NumItems: 0,
    };
    let before = if unsafe { SHQueryRecycleBinW(PCWSTR::null(), &mut info) }.is_ok() {
        info.i64Size.max(0) as u64
    } else {
        0
    };

    let flags = SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND;
    match unsafe { SHEmptyRecycleBinW(None, PCWSTR::null(), flags) } {
        Ok(()) => before,
        Err(error) => {
            errors.push(format!("Recycle Bin: {error}"));
            0
        }
    }
}

#[cfg(not(windows))]
fn empty_recycle_bin(_errors: &mut Vec<String>) -> u64 {
    0
}

#[cfg(windows)]
fn clean_temp_files(errors: &mut Vec<String>) -> u64 {
    use std::path::{Path, PathBuf};

    fn clean_dir(dir: &Path, freed: &mut u64, errors: &mut Vec<String>, depth: u32) {
        if depth > 32 {
            return;
        }
        let entries = match std::fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(error) => {
                if depth == 0 {
                    errors.push(format!("Temp {}: {error}", dir.display()));
                }
                return;
            }
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(metadata) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if metadata.is_dir() {
                clean_dir(&path, freed, errors, depth + 1);
                let _ = std::fs::remove_dir(&path);
            } else if metadata.is_file() {
                let size = metadata.len();
                if std::fs::remove_file(&path).is_ok() {
                    *freed = freed.saturating_add(size);
                }
            }
        }
    }

    let mut roots: Vec<PathBuf> = vec![std::env::temp_dir()];
    if let Ok(windir) = std::env::var("WINDIR") {
        let windows_temp = PathBuf::from(windir).join("Temp");
        if windows_temp != roots[0] {
            roots.push(windows_temp);
        }
    }

    let mut freed = 0;
    for root in roots {
        clean_dir(&root, &mut freed, errors, 0);
    }
    freed
}

#[cfg(not(windows))]
fn clean_temp_files(_errors: &mut Vec<String>) -> u64 {
    0
}

#[cfg(windows)]
fn disk_space() -> (u64, u64) {
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

    let root = std::env::var("SystemDrive")
        .map(|drive| format!("{drive}\\"))
        .unwrap_or_else(|_| "C:\\".to_string());
    let wide: Vec<u16> = root.encode_utf16().chain(std::iter::once(0)).collect();
    let (mut free, mut total) = (0u64, 0u64);
    let result = unsafe {
        GetDiskFreeSpaceExW(
            PCWSTR(wide.as_ptr()),
            Some(&mut free as *mut u64),
            Some(&mut total as *mut u64),
            None,
        )
    };
    if result.is_ok() {
        (free, total)
    } else {
        (0, 0)
    }
}

#[cfg(not(windows))]
fn disk_space() -> (u64, u64) {
    (0, 0)
}

#[cfg(windows)]
fn quick_scan(errors: &mut Vec<String>, log_name: &str) -> QuickScanOutcome {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    use windows::Win32::System::Threading::CREATE_NO_WINDOW;

    let started = std::time::Instant::now();

    let Some(exe) = find_mpcmdrun() else {
        let message =
            "Windows Defender was not found. Run a scan from Windows Security.".to_string();
        errors.push(message.clone());
        return QuickScanOutcome {
            status: "unavailable".to_string(),
            message,
            duration: started.elapsed(),
            log_tail: String::new(),
        };
    };

    let log_path = std::env::temp_dir().join(log_name);
    let log = match std::fs::File::create(&log_path) {
        Ok(file) => file,
        Err(error) => {
            let message = format!("Could not prepare the Defender scan: {error}");
            errors.push(message.clone());
            return QuickScanOutcome {
                status: "failed".to_string(),
                message,
                duration: started.elapsed(),
                log_tail: String::new(),
            };
        }
    };

    let log_err = log.try_clone();
    let mut command = Command::new(&exe);
    command
        .args(["-Scan", "-ScanType", "1"])
        .stdin(Stdio::null())
        .stdout(Stdio::from(log));
    if let Ok(log_err) = log_err {
        command.stderr(Stdio::from(log_err));
    }
    command.creation_flags(CREATE_NO_WINDOW.0);

    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            let _ = std::fs::remove_file(&log_path);
            let message = format!("Could not start Windows Defender: {error}");
            errors.push(message.clone());
            return QuickScanOutcome {
                status: "failed".to_string(),
                message,
                duration: started.elapsed(),
                log_tail: String::new(),
            };
        }
    };

    let deadline = std::time::Instant::now() + SCAN_TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if std::time::Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = std::fs::remove_file(&log_path);
                let message = "The Defender scan took too long and was stopped.".to_string();
                errors.push(message.clone());
                return QuickScanOutcome {
                    status: "timeout".to_string(),
                    message,
                    duration: started.elapsed(),
                    log_tail: String::new(),
                };
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(500)),
            Err(error) => {
                let _ = child.kill();
                let _ = std::fs::remove_file(&log_path);
                let message = format!("The Defender scan could not finish: {error}");
                errors.push(message.clone());
                return QuickScanOutcome {
                    status: "failed".to_string(),
                    message,
                    duration: started.elapsed(),
                    log_tail: String::new(),
                };
            }
        }
    }

    let exit_code = child
        .wait()
        .ok()
        .and_then(|status| status.code())
        .unwrap_or(-1);
    let tail = read_log_tail(&log_path);
    let _ = std::fs::remove_file(&log_path);
    let duration = started.elapsed();

    match exit_code {
        0 => QuickScanOutcome {
            status: "clean".to_string(),
            message: format!(
                "No threats found. Scan finished in {}.",
                format_duration(duration)
            ),
            duration,
            log_tail: tail,
        },
        1 | 2 => QuickScanOutcome {
            status: "threats".to_string(),
            message: "Threats found. Open Windows Security to review them.".to_string(),
            duration,
            log_tail: tail,
        },
        code => {
            let mut message = format!("The Defender scan exited with code {code}.");
            if !tail.is_empty() {
                message.push(' ');
                message.push_str(&tail);
            }
            errors.push(message.clone());
            QuickScanOutcome {
                status: "failed".to_string(),
                message,
                duration,
                log_tail: tail,
            }
        }
    }
}

#[cfg(not(windows))]
fn quick_scan(_errors: &mut Vec<String>, _log_name: &str) -> QuickScanOutcome {
    QuickScanOutcome {
        status: "unavailable".to_string(),
        message: "Windows Defender is only available on Windows.".to_string(),
        duration: Duration::ZERO,
        log_tail: String::new(),
    }
}

struct DefenderDetails {
    threats: Vec<ScanThreat>,
    signature_version: Option<String>,
    engine_version: Option<String>,
    last_quick_scan: Option<String>,
}

impl DefenderDetails {
    fn empty() -> Self {
        Self {
            threats: Vec::new(),
            signature_version: None,
            engine_version: None,
            last_quick_scan: None,
        }
    }
}

#[cfg(windows)]
fn defender_details(outcome: &QuickScanOutcome) -> DefenderDetails {
    let mut details = DefenderDetails::empty();

    let status = run_powershell_json(
        "$s=Get-MpComputerStatus; $lq=''; if($s.QuickScanEndTime){$lq=$s.QuickScanEndTime.ToString('o')}; [pscustomobject]@{signatureVersion=$s.AntivirusSignatureVersion;engineVersion=$s.AMEngineVersion;lastQuickScan=$lq} | ConvertTo-Json -Compress",
        Duration::from_secs(10),
    );
    if let Some(value) = &status {
        details.signature_version = json_string(value, "signatureVersion");
        details.engine_version = json_string(value, "engineVersion");
        details.last_quick_scan = json_string(value, "lastQuickScan");
    }

    if outcome.status == "threats" {
        let threats = run_powershell_json(
            "$names=@{}; Get-MpThreat | ForEach-Object { $names[[string]$_.ThreatID]=$_.ThreatName }; $items=@(); Get-MpThreatDetection | Sort-Object InitialDetectionTime -Descending | Select-Object -First 6 | ForEach-Object { $items += [pscustomobject]@{name=[string]$names[[string]$_.ThreatID];path=[string](@($_.Resources) | Select-Object -First 1)} }; ConvertTo-Json -InputObject @($items) -Depth 3 -Compress",
            Duration::from_secs(15),
        );
        details.threats = threats
            .as_ref()
            .map(parse_scan_threats)
            .unwrap_or_default();
        if details.threats.is_empty() {
            details.threats = outcome
                .log_tail
                .lines()
                .map(str::trim)
                .filter(|line| {
                    !line.is_empty() && line.to_ascii_lowercase().contains("threat")
                })
                .take(5)
                .map(|line| ScanThreat {
                    name: line.to_string(),
                    path: String::new(),
                })
                .collect();
        }
    }

    details
}

#[cfg(not(windows))]
fn defender_details(_outcome: &QuickScanOutcome) -> DefenderDetails {
    DefenderDetails::empty()
}

#[cfg(windows)]
fn run_powershell_json(script: &str, timeout: Duration) -> Option<serde_json::Value> {
    use std::io::Read;
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    use windows::Win32::System::Threading::CREATE_NO_WINDOW;

    let mut command = Command::new("powershell.exe");
    command
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            script,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW.0);

    let mut child = command.spawn().ok()?;

    let deadline = std::time::Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if std::time::Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }

    let mut output = String::new();
    if let Some(mut stdout) = child.stdout.take() {
        let _ = stdout.read_to_string(&mut output);
    }
    let text = output.trim();
    if text.is_empty() {
        return None;
    }
    serde_json::from_str(text).ok()
}

#[cfg(windows)]
fn json_string(value: &serde_json::Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_string)
}

#[cfg(windows)]
fn parse_scan_threats(value: &serde_json::Value) -> Vec<ScanThreat> {
    let items: Vec<&serde_json::Value> = match value {
        serde_json::Value::Array(items) => items.iter().collect(),
        other => vec![other],
    };

    items
        .into_iter()
        .filter_map(|item| {
            let name = json_string(item, "name").unwrap_or_default();
            let path = json_string(item, "path").unwrap_or_default();
            if name.is_empty() && path.is_empty() {
                return None;
            }
            Some(ScanThreat {
                name: if name.is_empty() {
                    "Unknown threat".to_string()
                } else {
                    name
                },
                path,
            })
        })
        .collect()
}

#[cfg(windows)]
fn find_mpcmdrun() -> Option<std::path::PathBuf> {
    let legacy = std::path::PathBuf::from(r"C:\Program Files\Windows Defender\MpCmdRun.exe");
    if legacy.is_file() {
        return Some(legacy);
    }

    let platform = std::path::PathBuf::from(r"C:\ProgramData\Microsoft\Windows Defender\Platform");
    let mut best: Option<(Vec<u64>, std::path::PathBuf)> = None;
    for entry in std::fs::read_dir(platform).ok()?.flatten() {
        let exe = entry.path().join("MpCmdRun.exe");
        if !exe.is_file() {
            continue;
        }
        let version: Vec<u64> = entry
            .file_name()
            .to_string_lossy()
            .split('.')
            .filter_map(|part| part.parse().ok())
            .collect();
        if best
            .as_ref()
            .map_or(true, |(best_version, _)| version > *best_version)
        {
            best = Some((version, exe));
        }
    }
    best.map(|(_, exe)| exe)
}

#[cfg(windows)]
fn read_log_tail(path: &std::path::Path) -> String {
    use std::io::{Read, Seek, SeekFrom};

    let Ok(mut file) = std::fs::File::open(path) else {
        return String::new();
    };
    let len = file.metadata().map(|meta| meta.len()).unwrap_or(0);
    if len == 0 {
        return String::new();
    }
    let start = len.saturating_sub(4096);
    if file.seek(SeekFrom::Start(start)).is_err() {
        return String::new();
    }
    let mut bytes = Vec::new();
    if file.take(4096).read_to_end(&mut bytes).is_err() {
        return String::new();
    }
    String::from_utf8_lossy(&bytes)
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .map(|line| line.trim().to_string())
        .unwrap_or_default()
}
