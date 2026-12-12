use std::collections::VecDeque;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use chrono::{DateTime, Local, Utc};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};

use crate::commands::recordings::insert_recording;
use crate::db;
use crate::db::models::Recording;
use crate::state::AppState;

pub const EVENT_STARTED: &str = "recording-started";
pub const EVENT_STOPPED: &str = "recording-stopped";
pub const EVENT_ERROR: &str = "recording-error";

pub mod audio;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const MUX_TIMEOUT: Duration = Duration::from_secs(15);
const ENCODERS: [&str; 5] = ["h264_nvenc", "h264_qsv", "h264_amf", "h264_mf", "libx264"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureMode {
    Monitor,
    Game,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartRecordingInput {
    pub mode: CaptureMode,
    pub monitor_index: Option<u32>,
    pub target_pid: Option<u32>,
    pub fps: Option<u32>,
    pub name: Option<String>,
    pub game_id: Option<String>,
    #[serde(default)]
    pub auto: bool,
    /// Whether to capture audio. Defaults to true so existing callers keep audio.
    #[serde(default)]
    pub include_audio: Option<bool>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordingStatus {
    pub id: Option<String>,
    pub game_id: Option<String>,
    pub auto: bool,
    pub audio: bool,
    pub active: bool,
    pub path: Option<String>,
    pub mode: Option<CaptureMode>,
    pub started_at: Option<String>,
    pub duration_seconds: u64,
    pub size_bytes: u64,
    pub encoder: Option<String>,
    pub error: Option<String>,
}

impl RecordingStatus {
    fn inactive() -> Self {
        Self {
            id: None,
            game_id: None,
            auto: false,
            audio: false,
            active: false,
            path: None,
            mode: None,
            started_at: None,
            duration_seconds: 0,
            size_bytes: 0,
            encoder: None,
            error: None,
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct CapturePlan {
    pub(crate) output_index: u32,
    pub(crate) crop: Option<CropRect>,
    pub(crate) label: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CropRect {
    pub(crate) x: u32,
    pub(crate) y: u32,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

struct ActiveRecording {
    id: String,
    game_id: Option<String>,
    auto: bool,
    audio: Option<audio::AudioCapture>,
    child: Child,
    stdin: Option<ChildStdin>,
    job: Option<usize>,
    /// Final output path (video + muxed audio).
    path: PathBuf,
    /// Temporary video-only file written by ffmpeg during capture.
    video_path: PathBuf,
    started_at: DateTime<Utc>,
    created_at: String,
    mode: CaptureMode,
    encoder: &'static str,
    error_tail: Arc<Mutex<VecDeque<String>>>,
}

impl Drop for ActiveRecording {
    fn drop(&mut self) {
        // Safety net: stop any audio capture still running when the recording
        // is dropped outside the normal stop path (ffmpeg crash, replacement).
        if let Some(mut capture) = self.audio.take() {
            let _ = audio::stop(&mut capture);
        }
        if let Some(job) = self.job.take() {
            close_job(job);
        }
        // Only clean up temp files while capture is still unfinished; after
        // finalize() the video file has been renamed/muxed away already.
        if !self.path.is_file() {
            let _ = std::fs::remove_file(&self.video_path);
            let _ = std::fs::remove_file(self.path.with_extension("audio.wav"));
        }
    }
}

#[derive(Default)]
pub struct RecorderService {
    active: Mutex<Option<ActiveRecording>>,
}

impl RecorderService {
    pub fn start(
        &self,
        app: &AppHandle,
        input: StartRecordingInput,
    ) -> Result<RecordingStatus, String> {
        let mut guard = self
            .active
            .lock()
            .map_err(|_| "Recording state is unavailable.".to_string())?;

        if let Some(existing) = guard.as_mut() {
            match existing.child.try_wait() {
                Ok(None) => return Err("A recording is already in progress.".to_string()),
                _ => {
                    guard.take();
                }
            }
        }

        let ffmpeg = resolve_ffmpeg_path().ok_or_else(|| {
            "The bundled ffmpeg executable could not be found.".to_string()
        })?;
        let fps = input.fps.unwrap_or(60).clamp(15, 240);

        // `target_pid` is resolved for both explicit PID and game-id launches so
        // audio capture targets the same process as the video capture.
        let (plan, target_pid) = match input.mode {
            CaptureMode::Monitor => (
                CapturePlan {
                    output_index: input.monitor_index.unwrap_or(0),
                    crop: None,
                    label: input.name.unwrap_or_else(|| "Desktop".to_string()),
                },
                None,
            ),
            CaptureMode::Game => {
                let pid = input
                    .target_pid
                    .or_else(|| resolve_game_pid(app, input.game_id.as_deref()))
                    .ok_or_else(|| {
                        "A running game process is required for game capture.".to_string()
                    })?;
                let target = find_game_window(pid).ok_or_else(|| {
                    "No visible game window was found for this process.".to_string()
                })?;
                (
                    CapturePlan {
                        output_index: target.output_index,
                        crop: Some(target.crop),
                        label: input.name.unwrap_or(target.title),
                    },
                    Some(pid),
                )
            }
        };

        let encoder = select_encoder(&ffmpeg)?;
        let directory = recordings_dir(app)?;
        std::fs::create_dir_all(&directory)
            .map_err(|error| format!("Could not create the recordings folder: {error}"))?;
        let path = unique_output_path(&directory, &plan.label);
        let video_path = path.with_extension("video.mp4");
        let args = build_ffmpeg_args(&plan, encoder, fps, &video_path);

        let mut command = Command::new(&ffmpeg);
        command
            .args(&args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(CREATE_NO_WINDOW);
        }

        let mut child = command
            .spawn()
            .map_err(|error| format!("Could not start ffmpeg: {error}"))?;
        let job = create_kill_on_close_job();
        if let Some(job) = job {
            assign_child_to_job(job, &child);
        }
        let stdin = child.stdin.take();
        let error_tail = Arc::new(Mutex::new(VecDeque::new()));
        if let Some(stderr) = child.stderr.take() {
            let tail = Arc::clone(&error_tail);
            std::thread::spawn(move || {
                use std::io::{BufRead, BufReader};
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    let mut tail = tail.lock().unwrap();
                    if tail.len() >= 16 {
                        tail.pop_front();
                    }
                    tail.push_back(line);
                }
            });
        }

        std::thread::sleep(Duration::from_millis(350));
        if let Ok(Some(status)) = child.try_wait() {
            if let Some(job) = job {
                close_job(job);
            }
            let detail = last_error(&error_tail)
                .unwrap_or_else(|| format!("ffmpeg exited with {status}."));
            let _ = std::fs::remove_file(&video_path);
            let _ = app.emit(EVENT_ERROR, &detail);
            return Err(format!("The encoder could not start: {detail}"));
        }

        // Start audio capture (process-loopback for game, device loopback for monitor).
        let audio_enabled = input.include_audio.unwrap_or(true);
        let audio_target = match (input.mode, target_pid) {
            (CaptureMode::Game, Some(pid)) if audio_enabled => {
                Some(audio::AudioTarget::Process(pid))
            }
            (CaptureMode::Monitor, _) if audio_enabled => Some(audio::AudioTarget::Device),
            _ => None,
        };
        let audio_opt: Option<audio::AudioCapture> = match audio_target {
            Some(target) => match audio::start(target, path.with_extension("audio.wav")) {
                Ok(capture) => Some(capture),
                Err(error) => {
                    eprintln!("Audio capture start failed: {error}");
                    None
                }
            },
            None => None,
        };

        let now = Utc::now();
        let created_at = now.to_rfc3339();
        let id = uuid::Uuid::new_v4().to_string();
        let record = Recording {
            id: id.clone(),
            game_id: input.game_id.clone(),
            game_name: None,
            path: path.display().to_string(),
            mode: mode_label(input.mode).to_string(),
            auto: input.auto,
            audio: audio_opt.is_some(),
            duration_seconds: 0,
            size_bytes: 0,
            created_at: created_at.clone(),
        };
        if let Some(state) = app.try_state::<AppState>() {
            if let Ok(conn) = db::lock_mutex(&state.db) {
                let _ = insert_recording(&conn, &record);
            }
        }

        let status = RecordingStatus {
            id: Some(id.clone()),
            game_id: input.game_id.clone(),
            auto: input.auto,
            audio: audio_opt.is_some(),
            active: true,
            path: Some(path.display().to_string()),
            mode: Some(input.mode),
            started_at: Some(now.to_rfc3339()),
            duration_seconds: 0,
            size_bytes: 0,
            encoder: Some(encoder.to_string()),
            error: None,
        };

        *guard = Some(ActiveRecording {
            id,
            game_id: input.game_id,
            auto: input.auto,
            audio: audio_opt,
            child,
            stdin,
            job,
            path,
            video_path,
            started_at: now,
            created_at,
            mode: input.mode,
            encoder,
            error_tail,
        });
        drop(guard);

        let _ = app.emit(EVENT_STARTED, &status);
        Ok(status)
    }

    pub fn stop(&self, app: &AppHandle) -> Result<RecordingStatus, String> {
        let active = self
            .active
            .lock()
            .map_err(|_| "Recording state is unavailable.".to_string())?
            .take();

        Ok(match active {
            Some(active) => finalize(Some(app), active),
            None => RecordingStatus::inactive(),
        })
    }

    pub fn status(&self, app: &AppHandle) -> Result<RecordingStatus, String> {
        let mut guard = self
            .active
            .lock()
            .map_err(|_| "Recording state is unavailable.".to_string())?;

        let Some(active) = guard.as_mut() else {
            return Ok(RecordingStatus::inactive());
        };

        if matches!(active.child.try_wait(), Ok(Some(_))) {
            let dead = guard.take().expect("recording was present");
            return Ok(finalize(Some(app), dead));
        }

        Ok(snapshot(active))
    }

    pub fn is_active(&self) -> bool {
        self.active
            .lock()
            .map(|guard| guard.is_some())
            .unwrap_or(false)
    }

    pub fn active_id(&self) -> Option<String> {
        self.active
            .lock()
            .ok()?
            .as_ref()
            .map(|active| active.id.clone())
    }

    pub fn active_game_id(&self) -> Option<String> {
        self.active
            .lock()
            .ok()?
            .as_ref()?
            .game_id
            .clone()
    }

    pub fn stop_for_game(&self, app: &AppHandle, game_id: &str) -> Option<RecordingStatus> {
        let matches = self
            .active
            .lock()
            .ok()
            .and_then(|guard| {
                guard
                    .as_ref()
                    .map(|active| active.game_id.as_deref() == Some(game_id))
            })
            .unwrap_or(false);
        if !matches {
            return None;
        }
        self.stop(app).ok()
    }
}

fn mode_label(mode: CaptureMode) -> &'static str {
    match mode {
        CaptureMode::Monitor => "monitor",
        CaptureMode::Game => "game",
    }
}

fn resolve_game_pid(app: &AppHandle, game_id: Option<&str>) -> Option<u32> {
    let game_id = game_id?;
    let state = app.try_state::<AppState>()?;
    let running = state.running.lock().ok()?;
    let track = running.get(game_id)?;
    track.game_primary_pid.or(track.root_pid)
}

fn snapshot(active: &ActiveRecording) -> RecordingStatus {
    let size_bytes = std::fs::metadata(&active.video_path)
        .or_else(|_| std::fs::metadata(&active.path))
        .map(|meta| meta.len())
        .unwrap_or(0);
    let audio = active.audio.is_some();
    RecordingStatus {
        id: Some(active.id.clone()),
        game_id: active.game_id.clone(),
        auto: active.auto,
        audio,
        active: true,
        path: Some(active.path.display().to_string()),
        mode: Some(active.mode),
        started_at: Some(active.started_at.to_rfc3339()),
        duration_seconds: (Utc::now() - active.started_at).num_seconds().max(0) as u64,
        size_bytes,
        encoder: Some(active.encoder.to_string()),
        error: None,
    }
}

fn finalize(app: Option<&AppHandle>, mut active: ActiveRecording) -> RecordingStatus {
    if !matches!(active.child.try_wait(), Ok(Some(_))) {
        if let Some(mut stdin) = active.stdin.take() {
            use std::io::Write;
            let _ = stdin.write_all(b"q\n");
            let _ = stdin.flush();
        }

        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match active.child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(100));
                }
                _ => {
                    let _ = active.child.kill();
                    let _ = active.child.wait();
                    break;
                }
            }
        }
    }

    // Stop audio after the video so both streams end at roughly the same moment.
    // `audio::stop` joins the capture thread, which finalizes the WAV header.
    let audio_was_active = if let Some(mut capture) = active.audio.take() {
        let _ = audio::stop(&mut capture);
        true
    } else {
        false
    };

    let audio_path = active.path.with_extension("audio.wav");
    let mut muxed = false;
    if audio_was_active && audio_path.is_file() {
        muxed = mux_audio(&active.video_path, &audio_path, &active.path);
    }

    if !muxed {
        // Video-only recording: move the temp file to its final name.
        if active.video_path.is_file() {
            if std::fs::rename(&active.video_path, &active.path).is_err() {
                let _ = std::fs::copy(&active.video_path, &active.path);
                let _ = std::fs::remove_file(&active.video_path);
            }
        }
    }
    let _ = std::fs::remove_file(&audio_path);

    let duration_seconds = (Utc::now() - active.started_at).num_seconds().max(0) as u64;
    let size_bytes = std::fs::metadata(&active.path)
        .map(|meta| meta.len())
        .unwrap_or(0);
    let error = if size_bytes == 0 {
        Some(
            last_error(&active.error_tail)
                .unwrap_or_else(|| "The recording file is empty.".to_string()),
        )
    } else {
        None
    };

    let status = RecordingStatus {
        id: Some(active.id.clone()),
        game_id: active.game_id.clone(),
        auto: active.auto,
        audio: muxed,
        active: false,
        path: Some(active.path.display().to_string()),
        mode: Some(active.mode),
        started_at: Some(active.started_at.to_rfc3339()),
        duration_seconds,
        size_bytes,
        encoder: Some(active.encoder.to_string()),
        error: error.clone(),
    };

    if let Some(app) = app {
        if let Some(state) = app.try_state::<AppState>() {
            if let Ok(conn) = db::lock_mutex(&state.db) {
                let record = Recording {
                    id: active.id.clone(),
                    game_id: active.game_id.clone(),
                    game_name: None,
                    path: active.path.display().to_string(),
                    mode: mode_label(active.mode).to_string(),
                    auto: active.auto,
                    audio: muxed,
                    duration_seconds: duration_seconds as i64,
                    size_bytes: size_bytes as i64,
                    created_at: active.created_at.clone(),
                };
                let _ = insert_recording(&conn, &record);
            }
        }
        let _ = app.emit(EVENT_STOPPED, &status);
        if error.is_some() {
            let _ = app.emit(EVENT_ERROR, &status);
        }
    }

    status
}

/// Mux the captured WAV into the video file.
///
/// Returns `true` when `output` was written with an AAC track. On any failure the
/// caller falls back to a video-only recording, so a mux problem never loses the video.
fn mux_audio(video: &Path, audio: &Path, output: &Path) -> bool {
    let Some(ffmpeg) = resolve_ffmpeg_path() else {
        return false;
    };

    let mut command = Command::new(&ffmpeg);
    command
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-i",
        ])
        .arg(video)
        .arg("-i")
        .arg(audio)
        .args([
            "-map",
            "0:v:0",
            "-map",
            "1:a:0",
            "-c:v",
            "copy",
            "-c:a",
            "aac",
            "-b:a",
            "192k",
            "-movflags",
            "+faststart",
        ])
        .arg(output)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }

    let Ok(mut child) = command.spawn() else {
        return false;
    };

    // Watchdog: a hung ffmpeg must not block stop() forever.
    let deadline = Instant::now() + MUX_TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if status.success() && output.is_file() {
                    let _ = std::fs::remove_file(video);
                    return true;
                }
                let _ = std::fs::remove_file(output);
                return false;
            }
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(100));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = std::fs::remove_file(output);
                return false;
            }
        }
    }
}

fn last_error(tail: &Arc<Mutex<VecDeque<String>>>) -> Option<String> {    let tail = tail.lock().ok()?;
    tail.iter()
        .rev()
        .find(|line| !line.trim().is_empty())
        .cloned()
}

pub fn resolve_ffmpeg_path() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("ffmpeg.exe"));
            candidates.push(dir.join("ffmpeg-x86_64-pc-windows-msvc.exe"));
            candidates.push(dir.join("binaries").join("ffmpeg.exe"));
            candidates.push(
                dir.join("binaries")
                    .join("ffmpeg-x86_64-pc-windows-msvc.exe"),
            );
        }
    }
    let manifest_bin = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("binaries")
        .join("ffmpeg-x86_64-pc-windows-msvc.exe");
    candidates.push(manifest_bin);

    candidates.into_iter().find(|path| path.is_file())
}

fn recordings_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let base = app
        .path()
        .video_dir()
        .or_else(|_| app.path().app_data_dir())
        .map_err(|error| format!("Could not resolve the recordings folder: {error}"))?;
    Ok(base.join("SMOZ Launcher"))
}

fn unique_output_path(directory: &Path, label: &str) -> PathBuf {
    let stem = sanitize_name(label);
    let timestamp = Local::now().format("%Y-%m-%d_%H-%M-%S");
    let mut candidate = directory.join(format!("{stem}-{timestamp}.mp4"));
    let mut suffix = 2;
    while candidate.exists() {
        candidate = directory.join(format!("{stem}-{timestamp}-{suffix}.mp4"));
        suffix += 1;
    }
    candidate
}

fn sanitize_name(name: &str) -> String {
    let mut cleaned = String::with_capacity(name.len());
    for ch in name.chars() {
        if ch.is_alphanumeric() || matches!(ch, ' ' | '-' | '_' | '(' | ')') {
            cleaned.push(ch);
        } else if ch.is_whitespace() {
            cleaned.push(' ');
        }
    }
    let trimmed = cleaned.trim_matches(|ch: char| ch.is_whitespace() || ch == '-' || ch == '_');
    let collapsed = trimmed.split_whitespace().collect::<Vec<_>>().join(" ");
    let result = if collapsed.is_empty() {
        "Capture".to_string()
    } else {
        collapsed
    };
    result.chars().take(64).collect()
}

fn filter_chain(crop: Option<CropRect>) -> String {
    match crop {
        Some(crop) => format!(
            "hwdownload,format=bgra,crop={}:{}:{}:{},format=nv12",
            crop.width, crop.height, crop.x, crop.y
        ),
        None => "hwdownload,format=bgra,format=nv12".to_string(),
    }
}

fn encoder_args(encoder: &str) -> &'static [&'static str] {
    match encoder {
        "h264_nvenc" => &[
            "-preset", "p5", "-tune", "hq", "-rc", "vbr", "-cq", "23", "-b:v", "0",
        ],
        "h264_qsv" => &["-preset", "veryfast", "-global_quality", "23"],
        "h264_amf" => &[
            "-quality", "quality", "-rc", "cqp", "-qp_i", "22", "-qp_p", "24",
        ],
        "libx264" => &["-preset", "veryfast", "-crf", "20"],
        _ => &["-b:v", "12M"],
    }
}

fn build_ffmpeg_args(
    plan: &CapturePlan,
    encoder: &str,
    fps: u32,
    output: &Path,
) -> Vec<OsString> {
    let mut args: Vec<OsString> = Vec::new();
    args.extend(["-hide_banner", "-loglevel", "error", "-y"].map(OsString::from));
    args.extend(["-f", "lavfi", "-i"].map(OsString::from));
    args.push(OsString::from(format!(
        "ddagrab=output_idx={}:framerate={}",
        plan.output_index, fps
    )));
    args.extend(["-vf"].map(OsString::from));
    args.push(OsString::from(filter_chain(plan.crop)));
    args.extend(["-c:v"].map(OsString::from));
    args.push(OsString::from(encoder));
    args.extend(encoder_args(encoder).iter().map(OsString::from));
    args.extend(["-pix_fmt", "yuv420p", "-g"].map(OsString::from));
    args.push(OsString::from((fps * 2).to_string()));
    args.extend(["-an", "-movflags", "+frag_keyframe+empty_moov+default_base_moof"].map(OsString::from));
    args.push(output.as_os_str().to_os_string());
    args
}

pub(crate) fn select_encoder(ffmpeg: &Path) -> Result<&'static str, String> {
    static CACHE: OnceLock<Option<&'static str>> = OnceLock::new();

    if let Some(cached) = CACHE.get() {
        return match cached {
            Some(encoder) => Ok(*encoder),
            None => Err("No usable H.264 encoder was found in the bundled ffmpeg.".to_string()),
        };
    }

    let mut selected = None;
    for encoder in ENCODERS {
        if encoder_works(ffmpeg, encoder) {
            selected = Some(encoder);
            break;
        }
    }
    let _ = CACHE.set(selected);

    match selected {
        Some(encoder) => Ok(encoder),
        None => Err(
            "No usable H.264 encoder (NVENC, Quick Sync, AMF, Media Foundation or x264) was found."
                .to_string(),
        ),
    }
}

pub(crate) fn encoder_works(ffmpeg: &Path, encoder: &str) -> bool {
    let mut command = Command::new(ffmpeg);
    command
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=black:s=320x240:r=30:d=0.2",
            "-frames:v",
            "2",
            "-c:v",
            encoder,
            "-pix_fmt",
            "yuv420p",
            "-f",
            "null",
            "-",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command.status().map(|status| status.success()).unwrap_or(false)
}

pub(crate) struct WindowTarget {
    pub(crate) output_index: u32,
    pub(crate) crop: CropRect,
    pub(crate) title: String,
}

#[cfg(windows)]
pub(crate) fn find_game_window(pid: u32) -> Option<WindowTarget> {
    use windows::core::BOOL;
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITORINFOEXW,
        MONITOR_DEFAULTTONEAREST,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowLongW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
        GWL_STYLE, WS_CHILD,
    };

    struct Search {
        pid: u32,
        best: Option<(HWND, i64)>,
    }

    unsafe extern "system" fn callback(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let search = unsafe { &mut *(lparam.0 as *mut Search) };
        let mut window_pid = 0u32;
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut window_pid));
        }
        if window_pid != search.pid {
            return BOOL(1);
        }
        if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
            return BOOL(1);
        }
        if unsafe { IsIconic(hwnd) }.as_bool() {
            return BOOL(1);
        }
        let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32;
        if style & WS_CHILD.0 != 0 {
            return BOOL(1);
        }
        if let Some(rect) = window_rect(hwnd) {
            let width = rect.right - rect.left;
            let height = rect.bottom - rect.top;
            if width >= 160 && height >= 90 {
                let area = i64::from(width) * i64::from(height);
                if search
                    .best
                    .map(|(_, best_area)| area > best_area)
                    .unwrap_or(true)
                {
                    search.best = Some((hwnd, area));
                }
            }
        }
        BOOL(1)
    }

    let mut search = Search { pid, best: None };
    let _ = unsafe {
        EnumWindows(
            Some(callback),
            LPARAM(&mut search as *mut Search as isize),
        )
    };
    let (hwnd, _) = search.best?;

    let rect = window_client_rect(hwnd)?;
    let title = window_title(hwnd);

    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    let ok = unsafe {
        GetMonitorInfoW(monitor, &mut info as *mut MONITORINFOEXW as *mut MONITORINFO)
    }
    .as_bool();
    if !ok {
        return None;
    }

    let monitor_rect = info.monitorInfo.rcMonitor;
    let left = rect.left.max(monitor_rect.left);
    let top = rect.top.max(monitor_rect.top);
    let right = rect.right.min(monitor_rect.right);
    let bottom = rect.bottom.min(monitor_rect.bottom);
    if right - left < 16 || bottom - top < 16 {
        return None;
    }

    let monitor_device = utf16_string(&info.szDevice);
    let output_index = dxgi_output_index(&monitor_device).unwrap_or(0);

    Some(WindowTarget {
        output_index,
        crop: CropRect {
            x: ((left - monitor_rect.left) as u32) & !1,
            y: ((top - monitor_rect.top) as u32) & !1,
            width: ((right - left) as u32) & !1,
            height: ((bottom - top) as u32) & !1,
        },
        title,
    })
}

#[cfg(windows)]
fn window_client_rect(
    hwnd: windows::Win32::Foundation::HWND,
) -> Option<windows::Win32::Foundation::RECT> {
    use windows::Win32::Foundation::{POINT, RECT};
    use windows::Win32::Graphics::Gdi::ClientToScreen;
    use windows::Win32::UI::WindowsAndMessaging::GetClientRect;

    let mut client = RECT::default();
    unsafe { GetClientRect(hwnd, &mut client) }.ok()?;
    let mut top_left = POINT {
        x: client.left,
        y: client.top,
    };
    let mut bottom_right = POINT {
        x: client.right,
        y: client.bottom,
    };
    if !unsafe { ClientToScreen(hwnd, &mut top_left) }.as_bool()
        || !unsafe { ClientToScreen(hwnd, &mut bottom_right) }.as_bool()
    {
        return None;
    }
    Some(RECT {
        left: top_left.x,
        top: top_left.y,
        right: bottom_right.x,
        bottom: bottom_right.y,
    })
}

#[cfg(not(windows))]
pub(crate) fn find_game_window(_pid: u32) -> Option<WindowTarget> {
    None
}

#[cfg(windows)]
fn window_rect(hwnd: windows::Win32::Foundation::HWND) -> Option<windows::Win32::Foundation::RECT> {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
    use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;

    let mut rect = RECT::default();
    let dwm_ok = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut rect as *mut RECT as *mut core::ffi::c_void,
            std::mem::size_of::<RECT>() as u32,
        )
    }
    .is_ok();

    if !dwm_ok || rect.right <= rect.left || rect.bottom <= rect.top {
        let mut fallback = RECT::default();
        unsafe { GetWindowRect(hwnd, &mut fallback) }.ok()?;
        rect = fallback;
    }

    (rect.right > rect.left && rect.bottom > rect.top).then_some(rect)
}

#[cfg(windows)]
fn window_title(hwnd: windows::Win32::Foundation::HWND) -> String {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowTextLengthW, GetWindowTextW,
    };

    let length = unsafe { GetWindowTextLengthW(hwnd) };
    if length <= 0 {
        return "Game".to_string();
    }
    let mut buffer = vec![0u16; length as usize + 1];
    let written = unsafe { GetWindowTextW(hwnd, &mut buffer) };
    if written <= 0 {
        return "Game".to_string();
    }
    let title = String::from_utf16_lossy(&buffer[..written as usize]);
    if title.trim().is_empty() {
        "Game".to_string()
    } else {
        title
    }
}

fn utf16_string(buffer: &[u16]) -> String {
    let end = buffer
        .iter()
        .position(|value| *value == 0)
        .unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..end])
}

#[cfg(windows)]
fn dxgi_output_index(device_name: &str) -> Option<u32> {
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

    let initialized = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    let result = (|| {
        let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }.ok()?;
        let mut output_index = 0u32;
        let mut adapter_index = 0u32;
        loop {
            let Ok(adapter) = (unsafe { factory.EnumAdapters1(adapter_index) }) else {
                break;
            };
            adapter_index += 1;
            let mut index = 0u32;
            loop {
                let Ok(output) = (unsafe { adapter.EnumOutputs(index) }) else {
                    break;
                };
                index += 1;
                if let Ok(desc) = unsafe { output.GetDesc() } {
                    if utf16_string(&desc.DeviceName).eq_ignore_ascii_case(device_name) {
                        return Some(output_index);
                    }
                }
                output_index += 1;
            }
        }
        None
    })();
    if initialized {
        unsafe { CoUninitialize() };
    }
    result
}

#[cfg(windows)]
pub(crate) fn create_kill_on_close_job() -> Option<usize> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::System::JobObjects::{
        CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };

    let job: HANDLE = unsafe { CreateJobObjectW(None, PCWSTR::null()) }.ok()?;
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
        unsafe {
            let _ = CloseHandle(job);
        }
        return None;
    }

    Some(job.0 as usize)
}

#[cfg(not(windows))]
pub(crate) fn create_kill_on_close_job() -> Option<usize> {
    None
}

#[cfg(windows)]
pub(crate) fn assign_child_to_job(job: usize, child: &Child) -> bool {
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

#[cfg(not(windows))]
fn assign_child_to_job(_job: usize, _child: &Child) -> bool {
    false
}

#[cfg(windows)]
pub(crate) fn close_job(job: usize) {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    unsafe {
        let _ = CloseHandle(HANDLE(job as *mut core::ffi::c_void));
    }
}

#[cfg(not(windows))]
fn close_job(_job: usize) {}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(args: &[OsString]) -> Vec<String> {
        args.iter()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn builds_monitor_capture_arguments() {
        let plan = CapturePlan {
            output_index: 1,
            crop: None,
            label: "Desktop".to_string(),
        };
        let output = Path::new("C:\\Videos\\clip.mp4");
        let args = strings(&build_ffmpeg_args(&plan, "h264_nvenc", 60, output));

        assert!(args.contains(&"ddagrab=output_idx=1:framerate=60".to_string()));
        assert!(args.contains(&"hwdownload,format=bgra,format=nv12".to_string()));
        assert!(args.contains(&"h264_nvenc".to_string()));
        assert!(args.contains(&"+frag_keyframe+empty_moov+default_base_moof".to_string()));
        assert_eq!(args.last(), Some(&"C:\\Videos\\clip.mp4".to_string()));
    }

    #[test]
    fn builds_cropped_game_capture_arguments() {
        let plan = CapturePlan {
            output_index: 0,
            crop: Some(CropRect {
                x: 100,
                y: 50,
                width: 1280,
                height: 720,
            }),
            label: "Game".to_string(),
        };
        let output = Path::new("C:\\Videos\\game.mp4");
        let args = strings(&build_ffmpeg_args(&plan, "h264_qsv", 30, output));

        assert!(args.contains(&"hwdownload,format=bgra,crop=1280:720:100:50,format=nv12".to_string()));
        assert!(args.contains(&"-global_quality".to_string()));
    }

    #[test]
    fn sanitizes_recording_names() {        assert_eq!(sanitize_name("Grand Theft Auto V: Enhanced!"), "Grand Theft Auto V Enhanced");
        assert_eq!(sanitize_name("  ..  "), "Capture");
        assert_eq!(sanitize_name("Cyberpunk 2077"), "Cyberpunk 2077");
        assert_eq!(sanitize_name("ゲーム テスト"), "ゲーム テスト");
    }

    #[test]
    fn capture_output_is_written_to_a_temp_video_file() {
        let plan = CapturePlan {
            output_index: 0,
            crop: None,
            label: "Desktop".to_string(),
        };
        let output = Path::new("C:\\Videos\\clip.video.mp4");
        let args = strings(&build_ffmpeg_args(&plan, "libx264", 60, output));
        assert_eq!(args.last(), Some(&"C:\\Videos\\clip.video.mp4".to_string()));
    }

    #[test]
    fn uses_software_fallback_encoder_arguments() {        let args = encoder_args("libx264");
        assert!(args.contains(&"-crf"));
        assert!(args.contains(&"veryfast"));
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "manual: briefly opens the Windows version dialog to validate window detection"]
    fn detects_game_window_and_monitor_for_process() {
        let mut child = Command::new("winver.exe")
            .spawn()
            .expect("winver should launch");

        let mut target = None;
        for _ in 0..50 {
            target = find_game_window(child.id());
            if target.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }

        let _ = child.kill();
        let _ = child.wait();

        let target = target.expect("notepad window should be found");
        assert!(target.crop.width >= 160);
        assert!(target.crop.height >= 90);
        assert_eq!(target.crop.x % 2, 0);
        assert_eq!(target.crop.y % 2, 0);
        assert_eq!(target.crop.width % 2, 0);
        assert_eq!(target.crop.height % 2, 0);
        assert!(!target.title.trim().is_empty());
        println!(
            "monitor={} crop={:?} title={:?}",
            target.output_index, target.crop, target.title
        );
    }
}
