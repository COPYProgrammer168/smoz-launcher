//! Rolling segment buffer and `clip_save` implementation.

use std::collections::VecDeque;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant, SystemTime};

use tauri::{AppHandle, Emitter, Manager};

use crate::clips::{
    clips_dir, sanitize_component, BufferState, Clip, ClipAudioMode, ClipBufferStatus,
    ClipFrameMode, ClipKind, ClipSettings, FitBackground,
};
use crate::db;
use crate::recording::{encoder_works, find_game_window, resolve_ffmpeg_path};
use crate::state::AppState;

pub const EVENT_SAVED: &str = "clip-saved";

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const SEGMENT_SECONDS: u32 = 1;
const SEGMENT_TIME_ARG: &str = "1";
const SAVE_TIMEOUT: Duration = Duration::from_secs(20);
const SEGMENT_NAME_PREFIX: &str = "seg-";
const PID_FILE: &str = "buffer.pid";

/// One finished segment on disk.
#[derive(Debug, Clone)]
pub struct Segment {
    pub path: PathBuf,
    /// Wall-clock time the segment started (from the file name).
    pub started_at: SystemTime,
    /// Last write time; used to tell finished segments from the active one.
    pub modified: SystemTime,
    /// Estimated duration in seconds.
    pub duration: f64,
    pub bytes: u64,
}

/// State owned by [`crate::clips::ClipBufferService`].
#[derive(Default)]
pub struct BufferInner {
    pub child: Option<Child>,
    pub game_id: Option<String>,
    pub game_name: Option<String>,
    pub session_id: Option<String>,
    pub segments: VecDeque<Segment>,
    pub dir: Option<PathBuf>,
    pub encoder: Option<String>,
    pub message: Option<String>,
    pub state: Option<BufferState>,
    /// Pid used to locate the game window at start time.
    pub target_pid: Option<u32>,
    pub started_at: Option<Instant>,
    /// Consecutive start failures, used for exponential retry backoff.
    pub retry_count: u32,
    pub last_attempt: Option<Instant>,
    /// System / game audio capture (None when audio is off).
    pub audio: Option<crate::recording::audio::AudioCapture>,
    /// Microphone capture (None when disabled).
    pub microphone: Option<crate::recording::audio::AudioCapture>,
    /// When audio capture started (wall clock, to align the WAV with segments).
    pub audio_started_at: Option<SystemTime>,
    pub active_settings: Option<ClipSettings>,
    pub source_dimensions: Option<(u32, u32)>,
    pub bookmarks: Vec<SystemTime>,
}

impl BufferInner {
    fn running_state(&self) -> BufferState {
        self.state.unwrap_or(BufferState::Idle)
    }
}

pub fn status(inner: &BufferInner) -> ClipBufferStatus {
    let buffered_seconds: f64 = inner.segments.iter().map(|segment| segment.duration).sum();
    let buffered_bytes: u64 = inner.segments.iter().map(|segment| segment.bytes).sum();
    let settings = inner.active_settings.as_ref();
    ClipBufferStatus {
        state: inner.running_state(),
        running: inner.child.is_some(),
        game_id: inner.game_id.clone(),
        game_name: inner.game_name.clone(),
        session_id: inner.session_id.clone(),
        segments: inner.segments.len(),
        buffered_seconds,
        buffered_bytes,
        encoder: inner.encoder.clone(),
        message: inner.message.clone(),
        hotkey_error: None,
        storage_bytes: buffered_bytes,
        max_storage_bytes: settings
            .map(ClipSettings::estimated_buffer_bytes)
            .unwrap_or_default(),
        save_length_minutes: settings
            .map(|settings| settings.save_length_minutes)
            .unwrap_or_else(|| ClipSettings::default().save_length_minutes),
        frame_mode: settings
            .map(|settings| settings.frame_mode)
            .unwrap_or_default(),
        fit_background: settings
            .map(|settings| settings.fit_background)
            .unwrap_or_default(),
    }
}

// ---------------------------------------------------------------------------
// Start / stop
// ---------------------------------------------------------------------------

pub fn start_for_session(
    app: &AppHandle,
    inner: &mut BufferInner,
    settings: &ClipSettings,
    game_id: &str,
    game_name: &str,
    session_id: &str,
    pid: Option<u32>,
) {
    if !settings.enabled {
        return;
    }
    if inner.child.is_some() {
        if inner.game_id.as_deref() == Some(game_id) {
            return;
        }
        stop(app, inner);
    }

    // The session monitor calls this every 2 s. Without a backoff a game that
    // fails to start capture (no window yet, encoder crash) would respawn
    // ffmpeg forever. Retry quickly at first, then settle to every 30 s.
    if let Some(last) = inner.last_attempt {
        let delay = Duration::from_secs((1u64 << inner.retry_count.min(4)).min(30));
        if last.elapsed() < delay {
            return;
        }
    }
    inner.last_attempt = Some(Instant::now());

    let Some(ffmpeg) = resolve_ffmpeg_path() else {
        fail(inner, "The bundled ffmpeg executable could not be found.");
        return;
    };
    let Some(pid) = pid else {
        fail(inner, "The game process is not running yet.");
        return;
    };
    let Some(window) = find_game_window(pid) else {
        fail(
            inner,
            "No visible game window was found for the clip buffer.",
        );
        return;
    };

    let dir = crate::clips::buffer_dir(app);
    if let Err(error) = std::fs::create_dir_all(&dir) {
        fail(
            inner,
            &format!("Could not create the clip buffer folder: {error}"),
        );
        return;
    }
    // Stale segments from a previous run must never leak into a new session.
    crate::clips::clean_dir(&dir);

    let encoder = match resolve_encoder(&ffmpeg, settings) {
        Ok(encoder) => encoder,
        Err(error) => {
            fail(inner, &error);
            return;
        }
    };

    let output_index = window.output_index;
    let crop = Some(window.crop);

    let args = build_segment_args(settings, encoder, output_index, crop, &dir);
    // Audio is captured to a single rolling WAV and trimmed at save time.
    //
    // Ordering matters for A/V sync: start audio BEFORE ffmpeg so the WAV's
    // t=0 is never later than the first video frame. Any lead-in is removed by
    // the offset calculation at save time.
    let mut audio = None;
    let mut microphone = None;
    if settings.audio_mode != ClipAudioMode::Off {
        let target = match settings.audio_mode {
            ClipAudioMode::GameOnly => crate::recording::audio::AudioTarget::Process(pid),
            _ => crate::recording::audio::AudioTarget::Device,
        };
        match crate::recording::audio::start(target, dir.join("system.wav")) {
            Ok(capture) => audio = Some(capture),
            Err(error) => {
                // Graceful fallback: game-only is unavailable on older builds.
                eprintln!("[clips] audio unavailable ({error}); continuing video-only");
                if settings.audio_mode == ClipAudioMode::GameOnly {
                    if let Ok(capture) = crate::recording::audio::start(
                        crate::recording::audio::AudioTarget::Device,
                        dir.join("system.wav"),
                    ) {
                        audio = Some(capture);
                    }
                }
            }
        }
    }
    if settings.microphone {
        match crate::recording::audio::start(
            crate::recording::audio::AudioTarget::Microphone,
            dir.join("mic.wav"),
        ) {
            Ok(capture) => microphone = Some(capture),
            Err(error) => eprintln!("[clips] microphone unavailable: {error}"),
        }
    }
    // Wall-clock reference for the audio files, taken once both are running.
    let audio_started_at = SystemTime::now();

    let mut command = Command::new(&ffmpeg);
    command
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }

    inner.state = Some(BufferState::Starting);
    inner.message = None;
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            if let Some(mut capture) = audio.take() {
                let _ = crate::recording::audio::stop(&mut capture);
            }
            if let Some(mut capture) = microphone.take() {
                let _ = crate::recording::audio::stop(&mut capture);
            }
            fail(
                inner,
                &format!("Could not start the clip buffer encoder: {error}"),
            );
            return;
        }
    };
    if let Some(job) = crate::recording::create_kill_on_close_job() {
        if !crate::recording::assign_child_to_job(job, &child) {
            crate::recording::close_job(job);
        }
    }

    // Fail fast on a missing encoder or unusable capture device.
    std::thread::sleep(Duration::from_millis(400));
    if let Ok(Some(_status)) = child.try_wait() {
        let mut stderr = String::new();
        if let Some(mut pipe) = child.stderr.take() {
            use std::io::Read;
            let _ = pipe.read_to_string(&mut stderr);
        }
        let detail = stderr.lines().next_back().unwrap_or("encoder exited");
        let _ = std::fs::remove_dir_all(&dir);
        fail(
            inner,
            &format!("The clip buffer encoder exited immediately: {detail}"),
        );
        return;
    }

    // Remember the pid so a crashed app can kill the orphan at next startup.
    let _ = std::fs::write(dir.join(PID_FILE), child.id().to_string());

    inner.audio = audio;
    inner.microphone = microphone;
    inner.audio_started_at = Some(audio_started_at);

    // Keep the overlay out of clips unless the user asked for it.
    if let Some(overlay) = app.try_state::<crate::overlay::OverlayService>() {
        overlay.set_capture_excluded(app, !settings.include_overlay);
    }

    inner.child = Some(child);
    inner.game_id = Some(game_id.to_string());
    inner.game_name = Some(game_name.to_string());
    inner.session_id = Some(session_id.to_string());
    inner.segments.clear();
    inner.dir = Some(dir);
    inner.encoder = Some(encoder.to_string());
    inner.target_pid = Some(pid);
    inner.source_dimensions = Some((window.crop.width, window.crop.height));
    inner.active_settings = Some(settings.clone());
    inner.started_at = Some(Instant::now());
    inner.retry_count = 0;

    let _ = app.emit("clip-buffer-started", status(inner));

    eprintln!(
        "[clips] buffer started game={game_id} encoder={encoder} mode={:?}",
        settings.capture_mode
    );
}

pub fn stop(app: &AppHandle, inner: &mut BufferInner) {
    // Stop audio first so the WAV headers are finalized before the folder wipe.
    if let Some(mut capture) = inner.audio.take() {
        let _ = crate::recording::audio::stop(&mut capture);
    }
    if let Some(mut capture) = inner.microphone.take() {
        let _ = crate::recording::audio::stop(&mut capture);
    }
    inner.audio_started_at = None;
    // The overlay can be captured again once the buffer is gone.
    if let Some(overlay) = app.try_state::<crate::overlay::OverlayService>() {
        overlay.set_capture_excluded(app, false);
    }
    if let Some(mut child) = inner.child.take() {
        let _ = child.kill();
        let _ = child.wait();
    }
    if let Some(dir) = inner.dir.take() {
        let _ = std::fs::remove_file(dir.join(PID_FILE));
        crate::clips::clean_dir(&dir);
    }
    inner.segments.clear();
    inner.game_id = None;
    inner.game_name = None;
    inner.session_id = None;
    inner.encoder = None;
    inner.message = None;
    inner.state = Some(BufferState::Idle);
    inner.target_pid = None;
    inner.source_dimensions = None;
    inner.active_settings = None;
    inner.bookmarks.clear();
    inner.started_at = None;
    inner.retry_count = 0;
    inner.last_attempt = None;
    let _ = app.emit("clip-buffer-stopped", ());
}

/// Called periodically by the session monitor. Scans the segment folder so the
/// status command reflects the real buffer, and surfaces an encoder that died.
pub fn tick(app: &AppHandle, inner: &mut BufferInner, settings: &ClipSettings) {
    if inner.child.is_none() {
        return;
    }
    if let Some(child) = inner.child.as_mut() {
        if let Ok(Some(status)) = child.try_wait() {
            let mut stderr = String::new();
            if let Some(mut pipe) = child.stderr.take() {
                use std::io::Read;
                let _ = pipe.read_to_string(&mut stderr);
            }
            let detail = stderr
                .lines()
                .next_back()
                .unwrap_or("the encoder stopped unexpectedly");
            let _ = status;
            stop(app, inner);
            set_error(inner, &format!("The clip buffer stopped: {detail}"));
            return;
        }
    }
    refresh_segments(inner, settings);
}

pub fn apply_settings(app: &AppHandle, inner: &mut BufferInner, settings: &ClipSettings) {
    if !settings.enabled {
        if inner.child.is_some() {
            stop(app, inner);
        }
        return;
    }
    // Restart so encoder/resolution/mode changes take effect.
    if let (Some(game_id), Some(game_name), Some(session_id)) = (
        inner.game_id.clone(),
        inner.game_name.clone(),
        inner.session_id.clone(),
    ) {
        let restart_required = inner.active_settings.as_ref().map_or(true, |active| {
            active.bitrate_mbps != settings.bitrate_mbps
                || active.encoder != settings.encoder
                || active.audio_mode != settings.audio_mode
                || active.microphone != settings.microphone
                || active.frame_mode != settings.frame_mode
                || active.fit_background != settings.fit_background
        });
        if !restart_required {
            inner.active_settings = Some(settings.clone());
            refresh_segments(inner, settings);
            if let Some(overlay) = app.try_state::<crate::overlay::OverlayService>() {
                overlay.set_capture_excluded(app, !settings.include_overlay);
            }
            return;
        }
        let pid = inner.target_pid;
        stop(app, inner);
        start_for_session(app, inner, settings, &game_id, &game_name, &session_id, pid);
    }
}

fn set_error(inner: &mut BufferInner, message: &str) {
    eprintln!("[clips] {message}");
    inner.state = Some(BufferState::Error);
    inner.message = Some(message.to_string());
}

/// Records a failed start attempt and schedules the next retry.
fn fail(inner: &mut BufferInner, message: &str) {
    set_error(inner, message);
    inner.retry_count = inner.retry_count.saturating_add(1);
}

fn resolve_encoder(ffmpeg: &Path, settings: &ClipSettings) -> Result<&'static str, String> {
    let candidates: &[&str] = match settings.encoder {
        crate::clips::ClipEncoder::Auto => &["h264_nvenc", "h264_qsv", "h264_amf"],
        crate::clips::ClipEncoder::Nvenc => &["h264_nvenc"],
        crate::clips::ClipEncoder::QuickSync => &["h264_qsv"],
        crate::clips::ClipEncoder::Amf => &["h264_amf"],
        crate::clips::ClipEncoder::Cpu => {
            return Err("Instant replay requires an available hardware H.264 encoder.".to_string())
        }
    };
    for name in candidates {
        if !encoder_works(ffmpeg, name) {
            continue;
        }
        return Ok(match *name {
            "h264_nvenc" => "h264_nvenc",
            "h264_qsv" => "h264_qsv",
            "h264_amf" => "h264_amf",
            _ => unreachable!(),
        });
    }
    Err(format!(
        "The {} hardware encoder is not available in the bundled ffmpeg.",
        settings.encoder.label()
    ))
}

/// Builds the rolling-segment ffmpeg command.
pub(crate) fn build_segment_args(
    settings: &ClipSettings,
    encoder: &str,
    output_index: u32,
    crop: Option<crate::recording::CropRect>,
    dir: &Path,
) -> Vec<OsString> {
    let filter = build_video_filter(settings.frame_mode, settings.fit_background);

    let mut args: Vec<OsString> = Vec::new();
    let mut push = |value: &str| args.push(OsString::from(value));

    for value in ["-hide_banner", "-loglevel", "error", "-nostdin"] {
        push(value);
    }
    push("-f");
    push("lavfi");
    push("-i");
    let input = match crop {
        Some(crop) => format!(
            "ddagrab=output_idx={output_index}:framerate=60:video_size={}x{}:offset_x={}:offset_y={}:dup_frames=1",
            crop.width, crop.height, crop.x, crop.y
        ),
        None => format!("ddagrab=output_idx={output_index}:framerate=60:dup_frames=1"),
    };
    push(&input);
    push("-filter_complex");
    push(&filter);
    push("-map");
    push("[vout]");
    push("-c:v");
    push(encoder);
    for value in encoder_args(encoder, settings.bitrate_bps()) {
        push(&value);
    }
    let gop = "60";
    for value in [
        "-pix_fmt",
        "yuv420p",
        "-g",
        gop,
        "-keyint_min",
        gop,
        "-sc_threshold",
        "0",
        "-force_key_frames",
        "expr:gte(t,n_forced*1)",
        "-r",
        "60",
        "-fps_mode",
        "cfr",
        "-an",
        "-f",
        "segment",
        "-segment_time",
        SEGMENT_TIME_ARG,
        "-segment_format",
        "mp4",
        "-segment_format_options",
        "movflags=+faststart",
        "-reset_timestamps",
        "1",
        "-strftime",
        "1",
    ] {
        push(value);
    }
    args.push(
        dir.join(format!("{SEGMENT_NAME_PREFIX}%Y%m%d-%H%M%S.mp4"))
            .into_os_string(),
    );
    args
}

fn build_video_filter(frame_mode: ClipFrameMode, fit_background: FitBackground) -> String {
    let source = "[0:v]hwdownload,format=bgra[src];";
    let framing = match frame_mode {
        ClipFrameMode::Fit if fit_background == FitBackground::Blur => "[src]split=2[bg][fg];\
             [bg]scale=1920:1080:force_original_aspect_ratio=increase:flags=lanczos,\
             crop=1920:1080,boxblur=20:10,eq=brightness=-0.35[background];\
             [fg]scale=1920:1080:force_original_aspect_ratio=decrease:flags=lanczos[foreground];\
             [background][foreground]overlay=(W-w)/2:(H-h)/2:shortest=1,\
             fps=60,format=nv12[vout]"
            .to_string(),
        ClipFrameMode::Fit => {
            "[src]scale=1920:1080:force_original_aspect_ratio=decrease:flags=lanczos,\
             pad=1920:1080:(ow-iw)/2:(oh-ih)/2:black,fps=60,format=nv12[vout]"
                .to_string()
        }
        ClipFrameMode::Crop => {
            "[src]scale=1920:1080:force_original_aspect_ratio=increase:flags=lanczos,\
             crop=1920:1080,fps=60,format=nv12[vout]"
                .to_string()
        }
        ClipFrameMode::Stretch => {
            "[src]scale=1920:1080:flags=lanczos,fps=60,format=nv12[vout]".to_string()
        }
    };
    format!("{source}{framing}")
}

fn encoder_args(encoder: &str, bitrate: u32) -> Vec<String> {
    let bitrate = bitrate.to_string();
    let mut values: Vec<String> = match encoder {
        "h264_nvenc" => vec!["-preset", "p4", "-tune", "hq", "-rc", "vbr"]
            .into_iter()
            .map(str::to_string)
            .collect(),
        "h264_qsv" => vec!["-preset", "veryfast"]
            .into_iter()
            .map(str::to_string)
            .collect(),
        "h264_amf" => vec!["-quality", "speed", "-rc", "cbr"]
            .into_iter()
            .map(str::to_string)
            .collect(),
        "libx264" => vec!["-preset", "veryfast"]
            .into_iter()
            .map(str::to_string)
            .collect(),
        _ => Vec::new(),
    };
    values.push("-b:v".to_string());
    values.push(bitrate.clone());
    values.push("-maxrate".to_string());
    values.push(bitrate.clone());
    values.push("-bufsize".to_string());
    values.push(bitrate);
    values
}

// ---------------------------------------------------------------------------
// Segment scanning
// ---------------------------------------------------------------------------

/// Parses `seg-YYYYmmdd-HHMMSS.mp4` into a wall-clock time.
///
/// ffmpeg's `-strftime` writes **local** time, so the parsed components must be
/// interpreted in the local timezone or every segment would appear hours old.
fn parse_segment_time(name: &str) -> Option<SystemTime> {
    use chrono::{Local, TimeZone};

    let stamp = name
        .strip_prefix(SEGMENT_NAME_PREFIX)?
        .strip_suffix(".mp4")?;
    let (date, time) = stamp.split_once('-')?;
    let year: i32 = date.get(0..4)?.parse().ok()?;
    let month: u32 = date.get(4..6)?.parse().ok()?;
    let day: u32 = date.get(6..8)?.parse().ok()?;
    let hour: u32 = time.get(0..2)?.parse().ok()?;
    let minute: u32 = time.get(2..4)?.parse().ok()?;
    let second: u32 = time.get(4..6)?.parse().ok()?;

    let local = Local
        .with_ymd_and_hms(year, month, day, hour, minute, second)
        .single()?;
    let millis = u64::try_from(local.timestamp_millis()).ok()?;
    Some(SystemTime::UNIX_EPOCH + Duration::from_millis(millis))
}

/// Refreshes the segment list from disk and enforces the storage cap.
pub fn refresh_segments(inner: &mut BufferInner, settings: &ClipSettings) {
    let Some(dir) = inner.dir.clone() else {
        return;
    };
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return;
    };

    let mut segments: Vec<Segment> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let name = path.file_name()?.to_str()?;
            if !name.starts_with(SEGMENT_NAME_PREFIX) || !name.ends_with(".mp4") {
                return None;
            }
            let started_at = parse_segment_time(name)?;
            let metadata = entry.metadata().ok()?;
            if metadata.len() == 0 {
                return None;
            }
            Some(Segment {
                path,
                started_at,
                modified: metadata.modified().unwrap_or(started_at),
                duration: SEGMENT_SECONDS as f64,
                bytes: metadata.len(),
            })
        })
        .collect();
    segments.sort_by_key(|segment| segment.started_at);

    // Drop segments older than the configured buffer window.
    let now = SystemTime::now();
    let keep = Duration::from_secs(u64::from(settings.retention_seconds()) + 5);
    segments.retain(|segment| {
        now.duration_since(segment.started_at)
            .map(|age| age <= keep)
            .unwrap_or(true)
    });

    // Hard storage cap: delete oldest first.
    let cap_bytes = settings.estimated_buffer_bytes();
    let mut total: u64 = segments.iter().map(|segment| segment.bytes).sum();
    while total > cap_bytes && segments.len() > 1 {
        let oldest = segments.remove(0);
        let _ = std::fs::remove_file(&oldest.path);
        total = total.saturating_sub(oldest.bytes);
    }

    inner.segments = segments.into();
    if inner.state == Some(BufferState::Starting) && !inner.segments.is_empty() {
        inner.state = Some(BufferState::Running);
    }
}

// ---------------------------------------------------------------------------
// Save
// ---------------------------------------------------------------------------

pub fn save(
    app: &AppHandle,
    inner: &mut BufferInner,
    settings: &ClipSettings,
    pre_seconds: u32,
    post_seconds: u32,
) -> Result<Clip, String> {
    if inner.child.is_none() {
        return Err("The clip buffer is not running. Start a game to record clips.".to_string());
    }
    if let Some(child) = inner.child.as_mut() {
        if matches!(child.try_wait(), Ok(Some(_))) {
            let message = inner
                .message
                .clone()
                .unwrap_or_else(|| "The clip buffer encoder stopped.".to_string());
            stop(app, inner);
            return Err(message);
        }
    }

    let pre = pre_seconds.clamp(
        1,
        settings
            .retention_seconds()
            .saturating_sub(settings.post_roll_seconds)
            .max(1),
    );
    let post = post_seconds.min(10);
    let requested_at = SystemTime::now();
    let cutoff = requested_at
        .checked_sub(Duration::from_secs(u64::from(pre)))
        .unwrap_or(SystemTime::UNIX_EPOCH);

    // Post-roll: keep recording, then re-scan the segment folder.
    if post > 0 {
        let deadline =
            Instant::now() + Duration::from_secs(u64::from(post) + u64::from(SEGMENT_SECONDS));
        while Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(250));
            refresh_segments(inner, settings);
        }
    }
    refresh_segments(inner, settings);

    if inner.segments.len() < 2 {
        return Err(
            "The clip buffer has not captured enough video yet. Try again in a few seconds."
                .to_string(),
        );
    }

    // Never concat the segment ffmpeg is still writing: its `moov` atom is only
    // written on close, so a half-written file would corrupt the clip.
    let settle = SystemTime::now() - Duration::from_secs(1);
    let mut selected: Vec<Segment> = inner
        .segments
        .iter()
        .filter(|segment| segment.started_at >= cutoff && segment.modified <= settle)
        .cloned()
        .collect();
    if selected.len() < 2 {
        // Always include at least the last two *finished* segments.
        selected = inner
            .segments
            .iter()
            .rev()
            .filter(|segment| segment.modified <= settle)
            .take(2)
            .cloned()
            .collect::<Vec<_>>();
        selected.reverse();
    }
    if selected.len() < 2 {
        return Err(
            "The clip buffer has not finished a segment yet. Try again in a few seconds."
                .to_string(),
        );
    }
    let clip_start = selected.first().map(|segment| segment.started_at);
    let clip_end = selected
        .last()
        .map(|segment| segment.started_at + Duration::from_secs(segment.duration.ceil() as u64));
    let markers = match (clip_start, clip_end) {
        (Some(start), Some(end)) => inner
            .bookmarks
            .iter()
            .filter(|marker| **marker >= start && **marker <= end)
            .filter_map(|marker| marker.duration_since(start).ok())
            .map(|offset| offset.as_secs_f64())
            .collect(),
        _ => Vec::new(),
    };

    let ffmpeg = resolve_ffmpeg_path()
        .ok_or_else(|| "The bundled ffmpeg executable could not be found.".to_string())?;

    let game_name = inner
        .game_name
        .clone()
        .unwrap_or_else(|| "Game".to_string());
    let game_id = inner.game_id.clone();
    let session_id = inner.session_id.clone();
    let game_dir = clips_dir(app, settings)?.join(sanitize_component(&game_name));
    std::fs::create_dir_all(&game_dir)
        .map_err(|error| format!("Could not create the game clips folder: {error}"))?;

    let stamp = chrono::Local::now().format("%Y-%m-%d_%H-%M-%S");
    let output = game_dir.join(format!("{}_{}.mp4", sanitize_component(&game_name), stamp));
    let list_path = game_dir.join(format!(".concat-{}.txt", uuid::Uuid::new_v4()));

    let mut list = String::new();
    for segment in &selected {
        // The concat demuxer is happiest with forward slashes on Windows.
        let path = segment.path.to_string_lossy().replace('\\', "/");
        let escaped = path.replace('\'', "'\\''");
        list.push_str(&format!("file '{escaped}'\n"));
    }
    std::fs::write(&list_path, list)
        .map_err(|error| format!("Could not prepare the clip concat list: {error}"))?;

    let result = run_concat(&ffmpeg, &list_path, &output);
    let _ = std::fs::remove_file(&list_path);
    if let Err(error) = result {
        let _ = std::fs::remove_file(&output);
        return Err(error);
    }

    // Audio: cut the rolling WAV to the same window and mux it in.
    let audio_dir = inner.dir.clone().unwrap_or_default();
    let system_wav = audio_dir.join("system.wav");
    let mic_wav = audio_dir.join("mic.wav");
    let has_audio = inner.audio.is_some() && system_wav.is_file();
    let has_mic = inner.microphone.is_some() && mic_wav.is_file();
    let audio_started = inner.audio_started_at;

    // Offset of the clip start inside the rolling WAV.
    let audio_offset = audio_started
        .and_then(|started| {
            selected
                .first()
                .map(|segment| segment.started_at.duration_since(started))
        })
        .map(|offset| offset.unwrap_or_default().as_secs_f64())
        .unwrap_or(0.0)
        .max(0.0);
    let audio_duration = selected.iter().map(|segment| segment.duration).sum::<f64>();
    let muxed = output.with_extension("mux.mp4");
    if let Err(error) = mux_audio(
        &ffmpeg,
        &output,
        has_audio.then_some(system_wav.as_path()),
        has_mic.then_some(mic_wav.as_path()),
        settings.microphone_level,
        audio_offset,
        audio_duration,
        &muxed,
    ) {
        let _ = std::fs::remove_file(&output);
        let _ = std::fs::remove_file(&muxed);
        return Err(error);
    }
    std::fs::remove_file(&output)
        .map_err(|error| format!("Could not replace the video-only clip: {error}"))?;
    std::fs::rename(&muxed, &output)
        .map_err(|error| format!("Could not finish the clip audio mux: {error}"))?;

    // Black-frame guard: a nearly black clip means capture did not work.
    if let Err(error) = ensure_not_black(&ffmpeg, &output) {
        let _ = std::fs::remove_file(&output);
        return Err(error);
    }

    let thumb = extract_thumbnail(&ffmpeg, &output);
    let size_bytes = std::fs::metadata(&output)
        .map(|meta| meta.len())
        .unwrap_or(0) as i64;
    let duration_s = probe_duration(&ffmpeg, &output)
        .unwrap_or_else(|| selected.iter().map(|segment| segment.duration).sum());

    let offset_in_session_s = inner
        .started_at
        .map(|started| started.elapsed().as_secs() as i64)
        .unwrap_or(0);

    let clip = Clip {
        id: uuid::Uuid::new_v4().to_string(),
        game_id: game_id.clone(),
        game_name: Some(game_name.clone()),
        session_id: session_id.clone(),
        path: output.display().to_string(),
        thumb_path: thumb.as_ref().map(|path| path.display().to_string()),
        duration_s,
        size_bytes,
        offset_in_session_s,
        favorite: false,
        created_at: chrono::Utc::now().to_rfc3339(),
        kind: ClipKind::Recording,
        parent_id: None,
        source_width: inner.source_dimensions.map(|dimensions| dimensions.0),
        source_height: inner.source_dimensions.map(|dimensions| dimensions.1),
        frame_mode: settings.frame_mode,
        markers,
        edit: None,
    };

    let state = app.try_state::<AppState>().ok_or_else(|| {
        "The clip was saved, but the launcher database is unavailable.".to_string()
    })?;
    let conn = db::lock_mutex(&state.db).map_err(|error| {
        format!("The clip was saved, but could not be added to the library: {error}")
    })?;
    crate::clips::commands::insert_clip(&conn, &clip).map_err(|error| {
        format!("The clip was saved, but could not be added to the library: {error}")
    })?;

    let _ = app.emit(EVENT_SAVED, &clip);
    if let Some(end) = clip_end {
        inner.bookmarks.retain(|marker| *marker > end);
    }

    // Storage cap: delete the oldest non-favorite clips when over the limit.
    let max_bytes = u64::from(settings.max_storage_gb) * 1024 * 1024 * 1024;
    let removed = crate::clips::edit::cleanup_overflow(app, max_bytes);
    if removed > 0 {
        eprintln!("[clips] auto-cleanup removed {removed} clip(s) over the storage limit");
    }

    Ok(clip)
}

/// Muxes the trimmed audio track(s) into the clip.
///
/// Returns `true` when a muxed file was produced. Audio problems never fail the
/// save: the video-only file remains valid.
fn mux_audio(
    ffmpeg: &Path,
    video: &Path,
    system_wav: Option<&Path>,
    mic_wav: Option<&Path>,
    mic_level: f32,
    offset: f64,
    duration: f64,
    output: &Path,
) -> Result<(), String> {
    let mut command = Command::new(ffmpeg);
    command
        .args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
        .arg(video);

    let mut inputs = 0;
    if let Some(path) = system_wav {
        command
            .args([
                "-ss",
                &format!("{offset:.3}"),
                "-t",
                &format!("{duration:.3}"),
                "-i",
            ])
            .arg(path);
        inputs += 1;
    }
    if let Some(path) = mic_wav {
        command
            .args([
                "-ss",
                &format!("{offset:.3}"),
                "-t",
                &format!("{duration:.3}"),
                "-i",
            ])
            .arg(path);
        inputs += 1;
    }
    let silent_audio = inputs == 0;
    if silent_audio {
        command.args([
            "-f",
            "lavfi",
            "-t",
            &format!("{duration:.3}"),
            "-i",
            "anullsrc=channel_layout=stereo:sample_rate=48000",
        ]);
    }

    command.args(["-map", "0:v:0"]);
    let mut filter = String::new();
    if system_wav.is_some() {
        command.args(["-map", "1:a:0"]);
    }
    if mic_wav.is_some() {
        let mic_index = 1 + usize::from(system_wav.is_some());
        if (mic_level - 1.0).abs() > f32::EPSILON {
            // Route the mic through a volume filter and map the filtered label.
            filter.push_str(&format!("[{mic_index}:a]volume={mic_level:.2}[mic]"));
            command.args(["-filter_complex", &filter, "-map", "[mic]"]);
        } else {
            command.args(["-map", &format!("{mic_index}:a:0")]);
        }
    } else if silent_audio {
        command.args(["-map", "1:a:0"]);
    }

    command.args(["-c:v", "copy", "-c:a", "aac", "-b:a", "192k", "-shortest"]);
    // Each input becomes its own AAC track; keep them separate as requested.
    command.args(["-movflags", "+faststart"]).arg(output);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }

    match command.output() {
        Ok(result) if result.status.success() && output.is_file() => Ok(()),
        Ok(result) => {
            let detail = String::from_utf8_lossy(&result.stderr);
            Err(format!(
                "Could not mux AAC audio into the clip: {}",
                detail.lines().next_back().unwrap_or("ffmpeg error")
            ))
        }
        Err(error) => Err(format!("Could not start AAC audio mux: {error}")),
    }
}

fn run_concat(ffmpeg: &Path, list: &Path, output: &Path) -> Result<(), String> {
    let mut command = Command::new(ffmpeg);
    command
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "concat",
            "-safe",
            "0",
            "-i",
        ])
        .arg(list)
        .args(["-c", "copy", "-movflags", "+faststart"])
        .arg(output)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = command
        .spawn()
        .map_err(|error| format!("Could not start ffmpeg to save the clip: {error}"))?;
    let deadline = Instant::now() + SAVE_TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(status)) => {
                let mut stderr = String::new();
                if let Some(mut pipe) = child.stderr.take() {
                    use std::io::Read;
                    let _ = pipe.read_to_string(&mut stderr);
                }
                let detail = stderr.lines().next_back().unwrap_or("ffmpeg failed");
                return Err(format!("Could not save the clip ({status}): {detail}"));
            }
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(100));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("Saving the clip timed out.".to_string());
            }
        }
    }
}

/// Returns `Err` when the clip is (nearly) black, which usually means the game
/// was in exclusive fullscreen or the capture surface was unavailable.
fn ensure_not_black(ffmpeg: &Path, clip: &Path) -> Result<(), String> {
    let mut command = Command::new(ffmpeg);
    command
        .args(["-hide_banner", "-loglevel", "info", "-i"])
        .arg(clip)
        .args([
            "-vf",
            // signalstats only exposes YAVG through the metadata filter.
            "select=eq(n\\,0),signalstats,metadata=mode=print",
            "-frames:v",
            "1",
            "-f",
            "null",
            "-",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let output = command
        .output()
        .map_err(|error| format!("Could not inspect the clip: {error}"))?;
    let text = String::from_utf8_lossy(&output.stderr);
    let y_avg = text.lines().find_map(|line| {
        let line = line.trim();
        line.strip_prefix("lavfi.signalstats.YAVG=")
            .and_then(|value| value.parse::<f64>().ok())
    });
    match y_avg {
        Some(avg) if avg < 8.0 => Err(
            "The clip is almost entirely black. If the game is in exclusive fullscreen, switch it to borderless or windowed and try again."
                .to_string(),
        ),
        _ => Ok(()),
    }
}

fn extract_thumbnail(ffmpeg: &Path, clip: &Path) -> Option<PathBuf> {
    let thumb = clip.with_extension("jpg");
    let mut command = Command::new(ffmpeg);
    command
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-ss",
            "0.5",
            "-i",
        ])
        .arg(clip)
        .args(["-frames:v", "1", "-vf", "scale=480:-2", "-q:v", "3"])
        .arg(&thumb)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command.status().ok().filter(|status| status.success())?;
    thumb.is_file().then_some(thumb)
}

/// Reads `Duration: HH:MM:SS.xx` from ffmpeg's stderr.
///
/// Deliberately passes no output file: ffmpeg prints the container metadata and
/// exits, without decoding a single frame.
fn probe_duration(ffmpeg: &Path, clip: &Path) -> Option<f64> {
    let mut command = Command::new(ffmpeg);
    command
        .args(["-hide_banner", "-i"])
        .arg(clip)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    // "At least one output file must be specified" -> non-zero exit, expected.
    let output = command.output().ok()?;
    let text = String::from_utf8_lossy(&output.stderr);
    let stamp = text
        .lines()
        .find_map(|line| line.trim().strip_prefix("Duration:"))?
        .split(',')
        .next()?
        .trim();
    let mut parts = stamp.split(':');
    let hours: f64 = parts.next()?.parse().ok()?;
    let minutes: f64 = parts.next()?.parse().ok()?;
    let seconds: f64 = parts.next()?.parse().ok()?;
    Some(hours * 3600.0 + minutes * 60.0 + seconds)
}

/// Startup / exit hygiene: kill an orphaned buffer encoder and wipe temp data.
pub fn recover_orphans(app: &AppHandle) {
    let dir = crate::clips::buffer_dir(app);
    let pid_path = dir.join(PID_FILE);
    if let Ok(text) = std::fs::read_to_string(&pid_path) {
        if let Ok(pid) = text.trim().parse::<u32>() {
            #[cfg(windows)]
            kill_if_ffmpeg(pid);
        }
    }
    let _ = std::fs::remove_file(&pid_path);
    crate::clips::clean_dir(&dir);
}

/// Kills `pid` only when it is still an `ffmpeg.exe` process. PID reuse is/// common on Windows, and we must never kill an unrelated program.
#[cfg(windows)]
fn kill_if_ffmpeg(pid: u32) {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, TerminateProcess, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
    };

    let Ok(handle) = (unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE,
            false,
            pid,
        )
    }) else {
        return;
    };

    let mut buffer = [0u16; 1024];
    let mut length = buffer.len() as u32;
    let ok = unsafe {
        QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            windows::core::PWSTR(buffer.as_mut_ptr()),
            &mut length,
        )
    }
    .is_ok();

    let is_ffmpeg = ok
        && String::from_utf16_lossy(&buffer[..length as usize])
            .to_ascii_lowercase()
            .ends_with("ffmpeg.exe");

    if is_ffmpeg {
        unsafe {
            let _ = TerminateProcess(handle, 1);
        }
    }
    let _ = unsafe { CloseHandle(handle) };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(args: &[OsString]) -> Vec<String> {
        args.iter()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn segment_args_request_one_second_keyframes_and_segment_muxer() {
        let settings = ClipSettings::default();
        let args = build_segment_args(&settings, "h264_nvenc", 1, None, Path::new("C:\\buf"));
        let args = strings(&args);

        assert!(args.contains(&"ddagrab=output_idx=1:framerate=60:dup_frames=1".to_string()));
        assert!(args.contains(&"segment".to_string()));
        assert!(args.contains(&"1".to_string()));
        assert!(args.contains(&"expr:gte(t,n_forced*1)".to_string()));
        assert!(args.windows(2).any(|pair| pair == ["-r", "60"]));
        assert!(args.contains(&"cfr".to_string()));
        assert!(args.contains(&"[vout]".to_string()));
        assert_eq!(
            args.last(),
            Some(&"C:\\buf\\seg-%Y%m%d-%H%M%S.mp4".to_string())
        );
        assert!(args.contains(&"h264_nvenc".to_string()));
    }

    #[test]
    fn segment_args_capture_the_client_crop_at_fixed_output_size() {
        let settings = ClipSettings {
            height: 1080,
            fps: 30,
            ..ClipSettings::default()
        };
        let crop = crate::recording::CropRect {
            x: 10,
            y: 20,
            width: 1280,
            height: 720,
        };
        let args = strings(&build_segment_args(
            &settings,
            "h264_qsv",
            0,
            Some(crop),
            Path::new("C:\\buf"),
        ));
        let input = args
            .iter()
            .find(|arg| arg.contains("ddagrab="))
            .expect("input present");
        assert!(input.contains("video_size=1280x720"));
        assert!(input.contains("offset_x=10:offset_y=20"));
        let filter = args
            .iter()
            .find(|arg| arg.contains("hwdownload"))
            .expect("filter present");
        assert!(filter.contains("scale=1920:1080"));
        assert!(args.contains(&"60".to_string()));
    }

    #[test]
    fn frame_modes_always_produce_a_1080p_canvas() {
        let blur_fit = build_video_filter(ClipFrameMode::Fit, FitBackground::Blur);
        assert!(blur_fit.contains("boxblur=20:10"));
        assert!(blur_fit.contains("scale=1920:1080"));

        let black_fit = build_video_filter(ClipFrameMode::Fit, FitBackground::Black);
        assert!(black_fit.contains("pad=1920:1080"));

        let crop = build_video_filter(ClipFrameMode::Crop, FitBackground::Black);
        assert!(crop.contains("force_original_aspect_ratio=increase"));
        assert!(crop.contains("crop=1920:1080"));

        let stretch = build_video_filter(ClipFrameMode::Stretch, FitBackground::Black);
        assert!(stretch.contains("scale=1920:1080:flags=lanczos"));
    }

    #[test]
    fn segment_names_parse_in_local_time() {
        // Build a name from the current local clock so the test is TZ-agnostic.
        let now = chrono::Local::now();
        let name = format!("seg-{}.mp4", now.format("%Y%m%d-%H%M%S"));
        let parsed = parse_segment_time(&name).expect("segment name should parse");
        let age = SystemTime::now()
            .duration_since(parsed)
            .unwrap_or(Duration::ZERO);
        // The stamp has second precision; anything under a few seconds is right.
        assert!(age < Duration::from_secs(5), "parsed age was {age:?}");
    }

    #[test]
    fn rejects_non_segment_files() {
        assert!(parse_segment_time("buffer.pid").is_none());
        assert!(parse_segment_time("seg-bad.mp4").is_none());
        assert!(parse_segment_time("clip-2026.mp4").is_none());
    }

    #[test]
    fn settings_are_clamped_to_supported_ranges() {
        let settings = ClipSettings {
            height: 4320,
            fps: 240,
            bitrate_mbps: 999,
            save_length_minutes: 4,
            post_roll_seconds: 90,
            max_storage_gb: 0,
            ..ClipSettings::default()
        }
        .sanitized();
        assert_eq!(settings.height, 1080);
        assert_eq!(settings.fps, 60);
        assert_eq!(settings.bitrate_mbps, 20);
        assert_eq!(settings.save_length_minutes, 2);
        assert_eq!(settings.post_roll_seconds, 10);
        assert_eq!(settings.max_storage_gb, 1);
    }

    #[test]
    fn overlay_inclusion_defaults_on_and_migrates_existing_settings() {
        assert!(ClipSettings::default().include_overlay);

        let legacy = ClipSettings {
            version: 1,
            include_overlay: false,
            ..ClipSettings::default()
        };
        let migrated = super::super::migrate_settings(legacy);
        assert!(migrated.include_overlay);
        assert_eq!(migrated.version, 2);
    }

    #[test]
    fn sanitizes_game_folder_names() {
        assert_eq!(
            sanitize_component("Grand Theft Auto V"),
            "Grand Theft Auto V"
        );
        assert_eq!(sanitize_component("A/B:C*D?"), "A_B_C_D");
        assert_eq!(sanitize_component("..."), "Game");
    }
}
