use std::collections::{HashMap, HashSet, VecDeque};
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
use crate::state::{AppState, TrackedGame};

pub mod audio;
pub mod diagnostics;
pub mod pipeline;
pub mod wgc;

pub use pipeline::{parse_progress, GpuVendor, HwEncoder};
pub use wgc::CaptureSource;

pub const EVENT_STARTED: &str = "recording-started";
pub const EVENT_STOPPED: &str = "recording-stopped";
pub const EVENT_ERROR: &str = "recording-error";
/// Emitted roughly every two seconds while recording with encoder health.
pub const EVENT_HEALTH: &str = "recording-health";

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const MUX_TIMEOUT: Duration = Duration::from_secs(30);
const HEALTH_INTERVAL: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureMode {
    Monitor,
    Game,
    Window,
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
    /// Raw HWND of the window to record when `mode` is `Window`.
    #[serde(default)]
    pub window_hwnd: Option<usize>,
    /// Bake the SMOZ overlay into the recording. Defaults to true.
    #[serde(default)]
    pub include_overlay: Option<bool>,
}

/// One recordable top-level window for the "Record window" picker.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureWindowInfo {
    pub hwnd: usize,
    pub title: String,
    pub pid: u32,
    pub process_name: String,
    pub width: u32,
    pub height: u32,
    pub output_index: u32,
    pub is_foreground: bool,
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

/// Encoder health sample pushed to the UI while recording.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordingHealth {
    pub speed: f64,
    pub drop: u64,
    pub frames: u64,
    pub warning: Option<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct CapturePlan {
    pub(crate) source: CaptureSource,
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
    /// Handle used by [`Drop`] to clear the recorder's capture exclusion.
    app: AppHandle,
    id: String,
    game_id: Option<String>,
    auto: bool,
    audio: Option<audio::AudioCapture>,
    child: Child,
    stdin: Option<ChildStdin>,
    job: Option<usize>,
    /// Final output path (video + muxed audio).
    path: PathBuf,
    /// Temporary Matroska file written by ffmpeg during capture.
    capture_path: PathBuf,
    started_at: DateTime<Utc>,
    created_at: String,
    mode: CaptureMode,
    encoder: &'static str,
    error_tail: Arc<Mutex<VecDeque<String>>>,
    diagnostics: Arc<diagnostics::DiagnosticsLog>,
    health: Arc<Mutex<RecordingHealth>>,
    /// Conversion tier used, kept for the diagnostics log on stop.
    conversion: &'static str,
}

impl Drop for ActiveRecording {
    fn drop(&mut self) {
        // Safety net: never leave the overlay hidden from capture once the
        // recording is gone.
        if let Some(overlay) = self.app.try_state::<crate::overlay::OverlayService>() {
            overlay.set_recorder_capture_excluded(&self.app, false);
        }
        // Safety net: stop any audio capture still running when the recording
        // is dropped outside the normal stop path (ffmpeg crash, replacement).
        if let Some(mut capture) = self.audio.take() {
            let _ = audio::stop(&mut capture);
        }
        if let Some(job) = self.job.take() {
            close_job(job);
        }
        // Only clean up temp files while capture is still unfinished; after
        // finalize() the capture file has been remuxed away already.
        if !self.path.is_file() {
            let _ = std::fs::remove_file(&self.capture_path);
            let _ = std::fs::remove_file(self.path.with_extension("audio.wav"));
        }
    }
}

#[derive(Default)]
pub struct RecorderService {
    active: Mutex<Option<ActiveRecording>>,
    /// Serializes start/stop/finalize so two lifecycle operations cannot
    /// race. Blocking work runs without `active` held.
    lifecycle: Mutex<()>,
}

impl RecorderService {
    pub fn start(
        &self,
        app: &AppHandle,
        input: StartRecordingInput,
    ) -> Result<RecordingStatus, String> {
        let _lifecycle = self
            .lifecycle
            .lock()
            .map_err(|_| "Recording state is unavailable.".to_string())?;

        {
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
        }

        let ffmpeg = resolve_ffmpeg_path()
            .ok_or_else(|| "The bundled ffmpeg executable could not be found.".to_string())?;
        let fps = input.fps.unwrap_or(60).clamp(15, 240);

        // `target_pid` / the tracked game resolve to the real game process for
        // both video capture and audio process-loopback. Watched games never
        // fall back to the launcher root PID.
        let (plan, target_pid, target_output) = match input.mode {
            CaptureMode::Monitor => {
                let index = input.monitor_index.unwrap_or(0);
                (
                    CapturePlan {
                        source: CaptureSource::Monitor { index },
                        label: input.name.unwrap_or_else(|| "Desktop".to_string()),
                    },
                    None,
                    index,
                )
            }
            CaptureMode::Game => {
                let target = resolve_game_capture(
                    app,
                    input.game_id.as_deref(),
                    input.target_pid,
                )
                .ok_or_else(|| {
                    "No visible game window was found for the running game process.".to_string()
                })?;
                let output_index = target.window.output_index;
                (
                    CapturePlan {
                        source: CaptureSource::Window {
                            title: target.window.title.clone(),
                            hwnd: target.window.hwnd,
                        },
                        label: input.name.unwrap_or(target.window.title),
                    },
                    Some(target.pid),
                    output_index,
                )
            }
            CaptureMode::Window => {
                let hwnd = input
                    .window_hwnd
                    .ok_or_else(|| "No window was selected to record.".to_string())?;
                let target = resolve_window_capture(hwnd)
                    .ok_or_else(|| "The selected window is no longer available.".to_string())?;
                let output_index = target.output_index;
                let pid = target.pid;
                let label = input
                    .name
                    .clone()
                    .unwrap_or_else(|| target.title.clone());
                (
                    CapturePlan {
                        source: CaptureSource::Window {
                            title: target.title,
                            hwnd: target.hwnd,
                        },
                        label,
                    },
                    Some(pid),
                    output_index,
                )
            }
        };

        // Pick the best working hardware pipeline by probing a real capture.
        let vendor = pipeline::detect_vendor(target_output);
        let mut color_filter = app
            .try_state::<crate::game_filter::GameFilterService>()
            .and_then(|service| service.capture_filter_chain(app));
        let mut pipeline_choice =
            pipeline::probe_pipeline(&ffmpeg, vendor, fps, color_filter.as_deref());
        let mut filter_note = None;
        if pipeline_choice.is_none() && color_filter.is_some() {
            color_filter = None;
            filter_note = Some(
                "Game Filter chain failed to probe; recording without the visual filter."
                    .to_string(),
            );
            pipeline_choice = pipeline::probe_pipeline(&ffmpeg, vendor, fps, None);
        }
        let Some((encoder, conversion, mut probe_notes)) = pipeline_choice else {
            return Err(
                "No working hardware H.264 encoder and capture pipeline was found. \
                 The bundled ffmpeg supports NVENC, Quick Sync and AMF; check that the GPU \
                 driver is installed and up to date."
                    .to_string(),
            );
        };
        if let Some(note) = filter_note {
            probe_notes.push(note);
        }
        let encoder_name = encoder.name();
        let conversion_label = conversion.label();

        let directory = recordings_dir(app)?;
        std::fs::create_dir_all(&directory)
            .map_err(|error| format!("Could not create the recordings folder: {error}"))?;
        let path = unique_output_path(&directory, &plan.label);
        let capture_path = path.with_extension("mkv");
        // Full-resolution native capture: the recorder records the game window
        // or monitor as-is; framing filters are a clip-buffer concern.
        let args = pipeline::build_capture_args(
            &plan.source,
            encoder,
            conversion,
            pipeline::Framing::Native,
            fps,
            &capture_path,
            None,
            color_filter.as_deref(),
        );

        let command_line = pipeline::display_args(&ffmpeg, &args);
        let diagnostics = Arc::new(
            diagnostics::DiagnosticsLog::open(&directory.join("recording-diagnostics.log"))
                .unwrap_or_default(),
        );
        diagnostics.write_startup(
            &command_line,
            vendor.label(),
            encoder_name,
            conversion_label,
            &probe_notes,
        );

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
        let health = Arc::new(Mutex::new(RecordingHealth {
            speed: 0.0,
            drop: 0,
            frames: 0,
            warning: None,
        }));
        if let Some(stderr) = child.stderr.take() {
            let tail = Arc::clone(&error_tail);
            let diagnostics = Arc::clone(&diagnostics);
            let health = Arc::clone(&health);
            let app = app.clone();
            std::thread::spawn(move || {
                use std::io::{BufRead, BufReader};
                let mut last_sample = Instant::now();
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    if let Some((speed, drop)) = parse_progress(&line) {
                        if last_sample.elapsed() >= HEALTH_INTERVAL {
                            last_sample = Instant::now();
                            diagnostics.write_sample(speed, drop, None);
                            let warning = if speed < 1.0 {
                                Some("Encoder cannot keep up (speed below 1.0x)".to_string())
                            } else if drop > 0 {
                                Some(format!("{drop} frames dropped"))
                            } else {
                                None
                            };
                            if let Ok(mut slot) = health.lock() {
                                slot.speed = speed;
                                slot.drop = drop;
                                slot.warning = warning.clone();
                            }
                            let _ = app.emit(
                                EVENT_HEALTH,
                                RecordingHealth {
                                    speed,
                                    drop,
                                    frames: 0,
                                    warning,
                                },
                            );
                        }
                    }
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
            let detail =
                last_error(&error_tail).unwrap_or_else(|| format!("ffmpeg exited with {status}."));
            let _ = std::fs::remove_file(&capture_path);
            let _ = app.emit(EVENT_ERROR, &detail);
            return Err(format!("The encoder could not start: {detail}"));
        }

        // Start audio capture (process-loopback for game/window, device loopback for monitor).
        let audio_enabled = input.include_audio.unwrap_or(true);
        let audio_target = match (input.mode, target_pid) {
            (CaptureMode::Game | CaptureMode::Window, Some(pid)) if audio_enabled => {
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
            thumb_path: None,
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
            encoder: Some(encoder_name.to_string()),
            error: None,
        };

        let include_overlay = input.include_overlay.unwrap_or(true);
        let active = ActiveRecording {
            app: app.clone(),
            id,
            game_id: input.game_id,
            auto: input.auto,
            audio: audio_opt,
            child,
            stdin,
            job,
            path,
            capture_path,
            started_at: now,
            created_at,
            mode: input.mode,
            encoder: encoder_name,
            error_tail,
            diagnostics,
            health,
            conversion: conversion_label,
        };
        {
            let mut guard = self
                .active
                .lock()
                .map_err(|_| "Recording state is unavailable.".to_string())?;
            *guard = Some(active);
        }
        if let Some(overlay) = app.try_state::<crate::overlay::OverlayService>() {
            overlay.set_recorder_capture_excluded(app, !include_overlay);
        }

        let _ = app.emit(EVENT_STARTED, &status);
        Ok(status)
    }

    pub fn stop(&self, app: &AppHandle) -> Result<RecordingStatus, String> {
        let _lifecycle = self
            .lifecycle
            .lock()
            .map_err(|_| "Recording state is unavailable.".to_string())?;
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
        let _lifecycle = self
            .lifecycle
            .lock()
            .map_err(|_| "Recording state is unavailable.".to_string())?;
        let dead = {
            let mut guard = self
                .active
                .lock()
                .map_err(|_| "Recording state is unavailable.".to_string())?;
            let Some(active) = guard.as_mut() else {
                return Ok(RecordingStatus::inactive());
            };
            if matches!(active.child.try_wait(), Ok(Some(_))) {
                guard.take()
            } else {
                return Ok(snapshot(active));
            }
        };

        Ok(match dead {
            Some(dead) => finalize(Some(app), dead),
            None => RecordingStatus::inactive(),
        })
    }

    /// Latest encoder health, if a recording is running.
    pub fn health(&self) -> Option<RecordingHealth> {
        let guard = self.active.lock().ok()?;
        guard
            .as_ref()
            .and_then(|active| active.health.lock().ok().map(|health| health.clone()))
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
        self.active.lock().ok()?.as_ref()?.game_id.clone()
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
        CaptureMode::Window => "window",
    }
}

pub(crate) struct CaptureTarget {
    pub(crate) pid: u32,
    pub(crate) window: WindowTarget,
}

fn track_for_game(app: &AppHandle, game_id: &str) -> Option<TrackedGame> {
    let state = app.try_state::<AppState>()?;
    let running = state.running.lock().ok()?;
    running.get(game_id).cloned()
}

pub(crate) fn resolve_game_capture(
    app: &AppHandle,
    game_id: Option<&str>,
    explicit_pid: Option<u32>,
) -> Option<CaptureTarget> {
    let snap = crate::commands::launch::process_snapshot();
    if let Some(track) = game_id.and_then(|id| track_for_game(app, id)) {
        return resolve_track_capture(&track, &snap);
    }
    resolve_pid_capture(explicit_pid?, &snap)
}

pub(crate) fn resolve_track_capture(
    track: &TrackedGame,
    snap: &HashMap<u32, (u32, String)>,
) -> Option<CaptureTarget> {
    let pids = crate::commands::launch::capture_process_pids(track, snap);
    if pids.is_empty() {
        return None;
    }
    let window = find_game_window_for_pids(&pids)?;
    let pid = crate::commands::launch::capture_primary_pid(track, snap)
        .filter(|pid| pids.contains(pid))
        .unwrap_or(window.pid);
    Some(CaptureTarget { pid, window })
}

fn resolve_pid_capture(
    pid: u32,
    snap: &HashMap<u32, (u32, String)>,
) -> Option<CaptureTarget> {
    if !snap.contains_key(&pid) {
        return None;
    }
    let pids = crate::metrics::system_telemetry::process_tree_pids(pid, snap);
    let window = find_game_window_for_pids(&pids)?;
    Some(CaptureTarget { pid, window })
}

fn snapshot(active: &ActiveRecording) -> RecordingStatus {
    let size_bytes = std::fs::metadata(&active.capture_path)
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

        let deadline = Instant::now() + Duration::from_secs(8);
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

    // The encoder is gone and the overlay can be captured again while the
    // (potentially slow) remux runs.
    if let Some(overlay) = active
        .app
        .try_state::<crate::overlay::OverlayService>()
    {
        overlay.set_recorder_capture_excluded(&active.app, false);
    }

    let audio_path = active.path.with_extension("audio.wav");
    // Remux the crash-safe Matroska capture to MP4 (video stream copied) and
    // add the audio track in the same pass when audio was captured.
    let remuxed = remux_to_mp4(
        &active.capture_path,
        &audio_path,
        &active.path,
        audio_was_active && audio_path.is_file(),
    );
    if !remuxed && active.capture_path.is_file() {
        // Never lose the capture: fall back to the Matroska file itself.
        let fallback = active.path.with_extension("mkv");
        if std::fs::rename(&active.capture_path, &fallback).is_err() {
            let _ = std::fs::copy(&active.capture_path, &fallback);
            let _ = std::fs::remove_file(&active.capture_path);
        }
    }
    let _ = std::fs::remove_file(&audio_path);

    let final_path = if active.path.is_file() {
        active.path.clone()
    } else if active.path.with_extension("mkv").is_file() {
        active.path.with_extension("mkv")
    } else {
        active.path.clone()
    };

    let duration_seconds = (Utc::now() - active.started_at).num_seconds().max(0) as u64;
    let size_bytes = std::fs::metadata(&final_path)
        .map(|meta| meta.len())
        .unwrap_or(0);
    let thumb_path = if size_bytes > 0 {
        resolve_ffmpeg_path()
            .and_then(|ffmpeg| crate::clips::buffer::extract_thumbnail(&ffmpeg, &final_path))
    } else {
        None
    };
    let error = if size_bytes == 0 {
        Some(
            last_error(&active.error_tail)
                .unwrap_or_else(|| "The recording file is empty.".to_string()),
        )
    } else {
        None
    };

    active
        .diagnostics
        .write_stop(duration_seconds as f64, size_bytes);
    active.diagnostics.write(&format!(
        "conversion={} encoder={}",
        active.conversion, active.encoder
    ));

    let status = RecordingStatus {
        id: Some(active.id.clone()),
        game_id: active.game_id.clone(),
        auto: active.auto,
        audio: remuxed && audio_was_active,
        active: false,
        path: Some(final_path.display().to_string()),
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
                    path: final_path.display().to_string(),
                    mode: mode_label(active.mode).to_string(),
                    auto: active.auto,
                    audio: status.audio,
                    duration_seconds: duration_seconds as i64,
                    size_bytes: size_bytes as i64,
                    created_at: active.created_at.clone(),
                    thumb_path: thumb_path
                        .as_ref()
                        .map(|path| path.display().to_string()),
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

/// Remux the Matroska capture to MP4, copying the video stream and adding the
/// WAV audio track when present. Returns `true` when `output` was written.
fn remux_to_mp4(video: &Path, audio: &Path, output: &Path, with_audio: bool) -> bool {
    let Some(ffmpeg) = resolve_ffmpeg_path() else {
        return false;
    };
    if !video.is_file() {
        return false;
    }

    let mut command = Command::new(&ffmpeg);
    command
        .args(["-hide_banner", "-loglevel", "error", "-nostats", "-y", "-i"])
        .arg(video);
    if with_audio {
        command.arg("-i").arg(audio);
    }
    command.args(["-map", "0:v:0"]);
    if with_audio {
        command.args(["-map", "1:a:0", "-c:a", "aac", "-b:a", "192k"]);
    }
    command
        .args(["-c:v", "copy", "-movflags", "+faststart"])
        .arg(output)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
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

fn last_error(tail: &Arc<Mutex<VecDeque<String>>>) -> Option<String> {
    let tail = tail.lock().ok()?;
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

/// Quick availability check used by the clip buffer. Recording itself probes
/// the full pipeline; this only answers "does a hardware encoder exist?".
#[allow(dead_code)]
pub(crate) fn select_encoder(ffmpeg: &Path) -> Result<&'static str, String> {
    static CACHE: OnceLock<Option<&'static str>> = OnceLock::new();

    if let Some(cached) = CACHE.get() {
        return match cached {
            Some(encoder) => Ok(*encoder),
            None => Err("No usable hardware H.264 encoder was found in the bundled ffmpeg.".to_string()),
        };
    }

    let vendor = pipeline::detect_vendor(0);
    let mut selected = None;
    for encoder in pipeline::encoder_candidates(vendor) {
        if encoder_works(ffmpeg, encoder.name()) {
            selected = Some(encoder.name());
            break;
        }
    }
    let _ = CACHE.set(selected);

    match selected {
        Some(encoder) => Ok(encoder),
        None => Err(
            "No usable hardware H.264 encoder (NVENC, Quick Sync or AMF) was found in the bundled ffmpeg."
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
            "-nostats",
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
    command
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

pub(crate) struct WindowTarget {
    pub(crate) output_index: u32,
    pub(crate) crop: CropRect,
    pub(crate) title: String,
    pub(crate) hwnd: usize,
    pub(crate) pid: u32,
}

#[cfg(windows)]
pub(crate) fn find_game_window_for_pids(pids: &HashSet<u32>) -> Option<WindowTarget> {
    if pids.is_empty() {
        return None;
    }
    use windows::core::BOOL;
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetForegroundWindow, GetWindowLongW, GetWindowThreadProcessId, IsIconic,
        IsWindowVisible, GWL_STYLE, WS_CHILD,
    };

    struct Search<'a> {
        pids: &'a HashSet<u32>,
        foreground: HWND,
        best: Option<(HWND, i64, u32, bool)>,
    }

    unsafe extern "system" fn callback(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let search = unsafe { &mut *(lparam.0 as *mut Search) };
        let mut window_pid = 0u32;
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut window_pid));
        }
        if !search.pids.contains(&window_pid) {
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
                let is_foreground = hwnd.0 == search.foreground.0;
                let better = match search.best {
                    None => true,
                    Some((_, best_area, _, best_foreground)) => {
                        (is_foreground && !best_foreground)
                            || (is_foreground == best_foreground && area > best_area)
                    }
                };
                if better {
                    search.best = Some((hwnd, area, window_pid, is_foreground));
                }
            }
        }
        BOOL(1)
    }

    let mut search = Search {
        pids,
        foreground: unsafe { GetForegroundWindow() },
        best: None,
    };
    let _ = unsafe { EnumWindows(Some(callback), LPARAM(&mut search as *mut Search as isize)) };
    let (hwnd, _, _, _) = search.best?;
    window_target_from_hwnd(hwnd)
}

/// Builds a [`WindowTarget`] for a specific top-level window handle.
#[cfg(windows)]
fn window_target_from_hwnd(hwnd: windows::Win32::Foundation::HWND) -> Option<WindowTarget> {
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITORINFOEXW, MONITOR_DEFAULTTONEAREST,
    };
    use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;

    let mut pid = 0u32;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    let rect = window_client_rect(hwnd)?;
    let title = window_title(hwnd);

    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    let ok = unsafe {
        GetMonitorInfoW(
            monitor,
            &mut info as *mut MONITORINFOEXW as *mut MONITORINFO,
        )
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
        hwnd: hwnd.0 as usize,
        pid,
    })
}

/// Resolves a user-picked HWND to a capture target. Rejects windows that
/// disappeared, are hidden/minimized, or are too small to capture.
#[cfg(windows)]
pub(crate) fn resolve_window_capture(hwnd: usize) -> Option<WindowTarget> {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{IsIconic, IsWindow, IsWindowVisible};

    if hwnd == 0 {
        return None;
    }
    let handle = HWND(hwnd as *mut core::ffi::c_void);
    if !unsafe { IsWindow(Some(handle)) }.as_bool()
        || !unsafe { IsWindowVisible(handle) }.as_bool()
        || unsafe { IsIconic(handle) }.as_bool()
    {
        return None;
    }
    window_target_from_hwnd(handle)
}

#[cfg(not(windows))]
pub(crate) fn resolve_window_capture(_hwnd: usize) -> Option<WindowTarget> {
    None
}

/// Lists visible, non-minimized top-level windows the user can record.
/// The foreground window is listed first.
#[cfg(windows)]
pub fn list_capture_windows() -> Vec<CaptureWindowInfo> {
    use windows::core::BOOL;
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetForegroundWindow, GetWindowLongW, GetWindowThreadProcessId, IsIconic,
        IsWindowVisible, GWL_EXSTYLE, GWL_STYLE, WS_CHILD, WS_EX_TOOLWINDOW,
    };

    struct Search<'a> {
        foreground: HWND,
        own_pid: u32,
        snapshot: &'a HashMap<u32, (u32, String)>,
        windows: Vec<CaptureWindowInfo>,
    }

    unsafe extern "system" fn callback(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let search = unsafe { &mut *(lparam.0 as *mut Search) };
        let mut pid = 0u32;
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
        }
        if pid == 0 || pid == search.own_pid {
            return BOOL(1);
        }
        if !unsafe { IsWindowVisible(hwnd) }.as_bool() || unsafe { IsIconic(hwnd) }.as_bool() {
            return BOOL(1);
        }
        let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32;
        if style & WS_CHILD.0 != 0 {
            return BOOL(1);
        }
        let ex_style = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
        if ex_style & WS_EX_TOOLWINDOW.0 != 0 {
            return BOOL(1);
        }
        let Some(title) = raw_window_title(hwnd) else {
            return BOOL(1);
        };
        let Some(rect) = window_rect(hwnd) else {
            return BOOL(1);
        };
        let width = rect.right - rect.left;
        let height = rect.bottom - rect.top;
        if width < 160 || height < 90 {
            return BOOL(1);
        }
        let process_name = search
            .snapshot
            .get(&pid)
            .map(|(_, name)| name.clone())
            .unwrap_or_default();
        search.windows.push(CaptureWindowInfo {
            hwnd: hwnd.0 as usize,
            title,
            pid,
            process_name,
            width: width as u32,
            height: height as u32,
            output_index: monitor_output_index(hwnd),
            is_foreground: hwnd.0 == search.foreground.0,
        });
        BOOL(1)
    }

    let snapshot = crate::commands::launch::process_snapshot();
    let mut search = Search {
        foreground: unsafe { GetForegroundWindow() },
        own_pid: std::process::id(),
        snapshot: &snapshot,
        windows: Vec::new(),
    };
    let _ = unsafe { EnumWindows(Some(callback), LPARAM(&mut search as *mut Search as isize)) };
    search
        .windows
        .sort_by_key(|window| !window.is_foreground);
    search.windows
}

#[cfg(not(windows))]
pub fn list_capture_windows() -> Vec<CaptureWindowInfo> {
    Vec::new()
}

#[cfg(windows)]
fn monitor_output_index(hwnd: windows::Win32::Foundation::HWND) -> u32 {
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITORINFOEXW, MONITOR_DEFAULTTONEAREST,
    };
    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    let ok = unsafe {
        GetMonitorInfoW(
            monitor,
            &mut info as *mut MONITORINFOEXW as *mut MONITORINFO,
        )
    }
    .as_bool();
    if !ok {
        return 0;
    }
    dxgi_output_index(&utf16_string(&info.szDevice)).unwrap_or(0)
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
pub(crate) fn find_game_window_for_pids(_pids: &HashSet<u32>) -> Option<WindowTarget> {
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
    raw_window_title(hwnd).unwrap_or_else(|| "Game".to_string())
}

/// Raw caption text for a window, or `None` when it has no visible title.
#[cfg(windows)]
fn raw_window_title(hwnd: windows::Win32::Foundation::HWND) -> Option<String> {
    use windows::Win32::UI::WindowsAndMessaging::{GetWindowTextLengthW, GetWindowTextW};

    let length = unsafe { GetWindowTextLengthW(hwnd) };
    if length <= 0 {
        return None;
    }
    let mut buffer = vec![0u16; length as usize + 1];
    let written = unsafe { GetWindowTextW(hwnd, &mut buffer) };
    if written <= 0 {
        return None;
    }
    let title = String::from_utf16_lossy(&buffer[..written as usize]);
    let trimmed = title.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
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

    #[test]
    fn sanitizes_recording_names() {
        assert_eq!(
            sanitize_name("Grand Theft Auto V: Enhanced!"),
            "Grand Theft Auto V Enhanced"
        );
        assert_eq!(sanitize_name("  ..  "), "Capture");
        assert_eq!(sanitize_name("Cyberpunk 2077"), "Cyberpunk 2077");
        assert_eq!(sanitize_name("ゲーム テスト"), "ゲーム テスト");
    }

    #[test]
    fn capture_output_uses_mkv_during_recording() {
        let path = unique_output_path(Path::new("C:\\Videos"), "Game");
        assert_eq!(path.extension().and_then(|ext| ext.to_str()), Some("mp4"));
        let capture = path.with_extension("mkv");
        assert_eq!(capture.extension().and_then(|ext| ext.to_str()), Some("mkv"));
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
            target = find_game_window_for_pids(&HashSet::from([child.id()]));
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
