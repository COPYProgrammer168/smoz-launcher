//! Clip editing: lossless trim, export presets, rename and cleanup.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

use crate::clips::{
    clips_dir, sanitize_component, Clip, ClipEditDecision, ClipEditSegment, ClipKind, ClipSettings,
};
use crate::db;
use crate::recording::resolve_ffmpeg_path;
use crate::state::AppState;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const FFMPEG_TIMEOUT: Duration = Duration::from_secs(180);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExportPreset {
    /// 1080x1920 vertical video for Shorts/Reels, with a blurred fill.
    Vertical,
    /// Small VP9/Opus WebM.
    Webm,
    /// Animated GIF.
    Gif,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrimMode {
    /// Stream copy. Cuts land on the nearest keyframe (GOP is 1 s).
    Lossless,
    /// Re-encode. Frame-accurate but slower and lossy.
    Precise,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrimRequest {
    pub clip_id: String,
    pub start_s: f64,
    pub end_s: f64,
    pub mode: TrimMode,
}

/// Runs ffmpeg with a watchdog. Returns stderr on failure.
fn run_ffmpeg(mut command: Command) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("Could not start ffmpeg: {error}"))?;

    let deadline = Instant::now() + FFMPEG_TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(status)) => {
                let mut stderr = String::new();
                if let Some(mut pipe) = child.stderr.take() {
                    use std::io::Read;
                    let _ = pipe.read_to_string(&mut stderr);
                }
                let detail = stderr
                    .lines()
                    .rev()
                    .find(|line| !line.trim().is_empty())
                    .unwrap_or("ffmpeg failed");
                return Err(format!("ffmpeg exited with {status}: {detail}"));
            }
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(100));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("The video operation timed out.".to_string());
            }
        }
    }
}

fn unique_sibling(path: &Path, suffix: &str, extension: &str) -> PathBuf {
    let stem = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_else(|| "clip".to_string());
    let mut candidate = path.with_file_name(format!("{stem}-{suffix}.{extension}"));
    let mut index = 2;
    while candidate.exists() {
        candidate = path.with_file_name(format!("{stem}-{suffix}-{index}.{extension}"));
        index += 1;
    }
    candidate
}

/// Trims `clip` between `start_s` and `end_s`.
///
/// Returns the new clip path (and thumbnail when applicable).
pub fn trim_clip(
    app: &AppHandle,
    clip: &Clip,
    start_s: f64,
    end_s: f64,
    mode: TrimMode,
) -> Result<Clip, String> {
    let source = PathBuf::from(&clip.path);
    if !source.is_file() {
        return Err("That clip file no longer exists.".to_string());
    }
    if !(end_s > start_s) {
        return Err("The trim end must come after the start.".to_string());
    }
    let ffmpeg = resolve_ffmpeg_path()
        .ok_or_else(|| "The bundled ffmpeg executable could not be found.".to_string())?;

    let duration = (end_s - start_s).max(0.1);
    let target = unique_sibling(&source, "trim", "mp4");

    let mut command = Command::new(&ffmpeg);
    command.args(["-hide_banner", "-loglevel", "error", "-y"]);
    match mode {
        TrimMode::Lossless => {
            // Seek before the input so ffmpeg can stream-copy from a keyframe.
            command.args(["-ss", &format!("{start_s:.3}"), "-i"]);
            command.arg(&source);
            command.args([
                "-t",
                &format!("{duration:.3}"),
                "-c",
                "copy",
                "-avoid_negative_ts",
                "make_zero",
                "-movflags",
                "+faststart",
            ]);
        }
        TrimMode::Precise => {
            command.arg("-i").arg(&source);
            command.args([
                "-ss",
                &format!("{start_s:.3}"),
                "-t",
                &format!("{duration:.3}"),
                "-c:v",
                "libx264",
                "-preset",
                "veryfast",
                "-crf",
                "20",
                "-c:a",
                "aac",
                "-b:a",
                "192k",
                "-movflags",
                "+faststart",
            ]);
        }
    }
    command.arg(&target);
    run_ffmpeg(command)?;

    let thumb = target.with_extension("jpg");
    let mut thumb_command = Command::new(&ffmpeg);
    thumb_command
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-ss",
            "0.3",
            "-i",
        ])
        .arg(&target)
        .args(["-frames:v", "1", "-vf", "scale=480:-2", "-q:v", "3"])
        .arg(&thumb);
    let thumb_path: Option<PathBuf> = if run_ffmpeg(thumb_command).is_ok() && thumb.is_file() {
        Some(thumb)
    } else {
        None
    };

    let size_bytes = std::fs::metadata(&target)
        .map(|meta| meta.len())
        .unwrap_or(0) as i64;
    let new_clip = Clip {
        id: uuid::Uuid::new_v4().to_string(),
        game_id: clip.game_id.clone(),
        game_name: clip.game_name.clone(),
        session_id: clip.session_id.clone(),
        path: target.display().to_string(),
        thumb_path: thumb_path.map(|path| path.display().to_string()),
        duration_s: duration,
        size_bytes,
        offset_in_session_s: clip.offset_in_session_s,
        favorite: false,
        created_at: chrono::Utc::now().to_rfc3339(),
        kind: ClipKind::Clip,
        parent_id: Some(clip.id.clone()),
        source_width: clip.source_width,
        source_height: clip.source_height,
        frame_mode: clip.frame_mode,
        markers: clip
            .markers
            .iter()
            .filter(|marker| **marker >= start_s && **marker <= end_s)
            .map(|marker| marker - start_s)
            .collect(),
        edit: None,
    };
    if let Some(state) = app.try_state::<AppState>() {
        if let Ok(conn) = db::lock_mutex(&state.db) {
            let _ = crate::clips::commands::insert_clip(&conn, &new_clip);
        }
    }
    Ok(new_clip)
}

pub fn export_edit(
    app: &AppHandle,
    parent: &Clip,
    edit: &ClipEditDecision,
    sources: &[Clip],
    requested_mode: TrimMode,
) -> Result<Clip, String> {
    if edit.segments.is_empty() || edit.segments.len() != sources.len() {
        return Err("The edit has no valid segments.".to_string());
    }

    let segments = edit
        .segments
        .iter()
        .zip(sources)
        .map(|(segment, source)| {
            if segment.clip_id != source.id
                || !segment.start_seconds.is_finite()
                || !segment.end_seconds.is_finite()
                || segment.start_seconds < 0.0
                || segment.end_seconds <= segment.start_seconds
                || segment.end_seconds > source.duration_s + 0.05
                || !Path::new(&source.path).is_file()
            {
                return Err("The edit contains an invalid source range.".to_string());
            }
            Ok((segment, source))
        })
        .collect::<Result<Vec<_>, _>>()?;

    let duration = segments
        .iter()
        .map(|(segment, _)| segment.end_seconds - segment.start_seconds)
        .sum::<f64>();
    let fade_in = edit.fade_in_seconds.min(duration);
    let fade_out = edit.fade_out_seconds.min(duration);
    let needs_precise = edit.muted
        || fade_in > 0.0
        || fade_out > 0.0
        || segments.iter().any(|(segment, source)| {
            let full_source =
                segment.start_seconds <= 0.001 && segment.end_seconds >= source.duration_s - 0.05;
            !full_source
                && ((segment.start_seconds.fract()).abs() > 0.001
                    || (segment.end_seconds.fract()).abs() > 0.001)
        });
    let mode = if needs_precise {
        TrimMode::Precise
    } else {
        requested_mode
    };

    let ffmpeg = resolve_ffmpeg_path()
        .ok_or_else(|| "The bundled ffmpeg executable could not be found.".to_string())?;
    let settings = ClipSettings::load(app);
    let output_dir = clips_dir(app, &settings)?.join(sanitize_component(
        parent.game_name.as_deref().unwrap_or("Game"),
    ));
    std::fs::create_dir_all(&output_dir)
        .map_err(|error| format!("Could not create the clips folder: {error}"))?;
    let stem = Path::new(&parent.path)
        .file_stem()
        .map(|value| value.to_string_lossy().into_owned())
        .unwrap_or_else(|| "highlight".to_string());
    let output = unique_sibling(&output_dir.join(format!("{stem}-highlight")), "clip", "mp4");

    if mode == TrimMode::Precise {
        render_precise(
            &ffmpeg, &segments, duration, fade_in, fade_out, edit.muted, &output,
        )?;
    } else {
        render_lossless(&ffmpeg, &segments, &output)?;
    }

    let thumb = output.with_extension("jpg");
    let mut thumbnail = Command::new(&ffmpeg);
    thumbnail
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-ss",
            "0.5",
            "-i",
        ])
        .arg(&output)
        .args(["-frames:v", "1", "-vf", "scale=480:-2", "-q:v", "3"])
        .arg(&thumb);
    let thumb_path = run_ffmpeg(thumbnail)
        .ok()
        .filter(|_| thumb.is_file())
        .map(|_| thumb);
    let markers = collect_markers(&segments);
    Ok(Clip {
        id: uuid::Uuid::new_v4().to_string(),
        game_id: parent.game_id.clone(),
        game_name: parent.game_name.clone(),
        session_id: parent.session_id.clone(),
        path: output.display().to_string(),
        thumb_path: thumb_path.map(|path| path.display().to_string()),
        duration_s: duration,
        size_bytes: std::fs::metadata(&output)
            .map(|meta| meta.len())
            .unwrap_or_default() as i64,
        offset_in_session_s: parent.offset_in_session_s,
        favorite: false,
        created_at: chrono::Utc::now().to_rfc3339(),
        kind: ClipKind::Clip,
        parent_id: Some(parent.id.clone()),
        source_width: parent.source_width,
        source_height: parent.source_height,
        frame_mode: parent.frame_mode,
        markers,
        edit: Some(edit.clone()),
    })
}

fn render_lossless(
    ffmpeg: &Path,
    segments: &[(&ClipEditSegment, &Clip)],
    output: &Path,
) -> Result<(), String> {
    let mut temporary_segments = Vec::new();
    let list_path = output.with_extension(format!("{}.txt", uuid::Uuid::new_v4()));
    let result = (|| {
        let mut list = String::new();
        for (index, (segment, source)) in segments.iter().enumerate() {
            let source_path = Path::new(&source.path);
            let path = if segment.start_seconds <= 0.001
                && segment.end_seconds >= source.duration_s - 0.05
            {
                source_path.to_path_buf()
            } else {
                let path =
                    output.with_file_name(format!(".edit-{}-{index}.mp4", uuid::Uuid::new_v4()));
                let mut command = Command::new(ffmpeg);
                command
                    .args(["-hide_banner", "-loglevel", "error", "-y", "-ss"])
                    .arg(format!("{:.3}", segment.start_seconds))
                    .arg("-i")
                    .arg(source_path)
                    .args(["-t"])
                    .arg(format!(
                        "{:.3}",
                        segment.end_seconds - segment.start_seconds
                    ))
                    .args([
                        "-c",
                        "copy",
                        "-avoid_negative_ts",
                        "make_zero",
                        "-movflags",
                        "+faststart",
                    ])
                    .arg(&path);
                if let Err(error) = run_ffmpeg(command) {
                    let _ = std::fs::remove_file(&path);
                    return Err(error);
                }
                temporary_segments.push(path.clone());
                path
            };
            let escaped = path
                .to_string_lossy()
                .replace('\\', "/")
                .replace('\'', "'\\''");
            list.push_str(&format!("file '{escaped}'\n"));
        }
        std::fs::write(&list_path, list)
            .map_err(|error| format!("Could not prepare the edit list: {error}"))?;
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
            .arg(&list_path)
            .args(["-c", "copy", "-movflags", "+faststart"])
            .arg(output);
        run_ffmpeg(command)
    })();
    let _ = std::fs::remove_file(list_path);
    for path in temporary_segments {
        let _ = std::fs::remove_file(path);
    }
    if result.is_err() {
        let _ = std::fs::remove_file(output);
    }
    result
}

fn render_precise(
    ffmpeg: &Path,
    segments: &[(&ClipEditSegment, &Clip)],
    duration: f64,
    fade_in: f64,
    fade_out: f64,
    muted: bool,
    output: &Path,
) -> Result<(), String> {
    let mut command = Command::new(ffmpeg);
    command.args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-y",
        "-filter_complex_threads",
        "1",
    ]);
    for (_, source) in segments {
        command.arg("-i").arg(&source.path);
    }

    let mut graph = String::new();
    for (index, (segment, _)) in segments.iter().enumerate() {
        graph.push_str(&format!(
            "[{index}:v:0]trim=start={:.3}:end={:.3},setpts=PTS-STARTPTS[v{index}];",
            segment.start_seconds, segment.end_seconds
        ));
        graph.push_str(&format!(
            "[{index}:a:0]atrim=start={:.3}:end={:.3},asetpts=PTS-STARTPTS[a{index}];",
            segment.start_seconds, segment.end_seconds
        ));
    }
    for index in 0..segments.len() {
        graph.push_str(&format!("[v{index}][a{index}]"));
    }
    graph.push_str(&format!("concat=n={}:v=1:a=1[vcat][acat];", segments.len()));
    let video_fade = [
        (fade_in > 0.0).then(|| format!("fade=t=in:st=0:d={fade_in:.3}")),
        (fade_out > 0.0)
            .then(|| format!("fade=t=out:st={:.3}:d={fade_out:.3}", duration - fade_out)),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(",");
    graph.push_str(&format!(
        "[vcat]{}scale=1920:1080:flags=lanczos,fps=60,format=yuv420p[vout]",
        if video_fade.is_empty() {
            String::new()
        } else {
            format!("{video_fade},")
        }
    ));
    if !muted {
        let audio_fade = [
            (fade_in > 0.0).then(|| format!("afade=t=in:st=0:d={fade_in:.3}")),
            (fade_out > 0.0)
                .then(|| format!("afade=t=out:st={:.3}:d={fade_out:.3}", duration - fade_out)),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(",");
        graph.push_str(&format!(";[acat]{}[aout]", audio_fade));
    }
    command.args(["-filter_complex", &graph, "-map", "[vout]"]);
    if !muted {
        command.args(["-map", "[aout]"]);
    }
    command.args([
        "-c:v",
        "libx264",
        "-preset",
        "veryfast",
        "-crf",
        "20",
        "-r",
        "60",
        "-fps_mode",
        "cfr",
        "-g",
        "60",
    ]);
    if muted {
        command.args(["-an"]);
    } else {
        command.args(["-c:a", "aac", "-b:a", "192k"]);
    }
    command.args(["-movflags", "+faststart"]).arg(output);
    run_ffmpeg(command)
}

fn collect_markers(segments: &[(&ClipEditSegment, &Clip)]) -> Vec<f64> {
    let mut offset = 0.0;
    let mut markers = Vec::new();
    for (segment, source) in segments {
        markers.extend(
            source
                .markers
                .iter()
                .filter(|marker| {
                    **marker >= segment.start_seconds && **marker <= segment.end_seconds
                })
                .map(|marker| offset + marker - segment.start_seconds),
        );
        offset += segment.end_seconds - segment.start_seconds;
    }
    markers
}

/// Exports `clip` using one of the share presets.
pub fn export_clip(app: &AppHandle, clip: &Clip, preset: ExportPreset) -> Result<PathBuf, String> {
    let source = PathBuf::from(&clip.path);
    if !source.is_file() {
        return Err("That clip file no longer exists.".to_string());
    }
    let ffmpeg = resolve_ffmpeg_path()
        .ok_or_else(|| "The bundled ffmpeg executable could not be found.".to_string())?;
    let settings = ClipSettings::load(app);
    let output_dir = clips_dir(app, &settings)?
        .join("Exports")
        .join(sanitize_component(
            clip.game_name.as_deref().unwrap_or("Game"),
        ));
    std::fs::create_dir_all(&output_dir)
        .map_err(|error| format!("Could not create the export folder: {error}"))?;
    let stem = source
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_else(|| "clip".to_string());

    let mut command = Command::new(&ffmpeg);
    command.args(["-hide_banner", "-loglevel", "error", "-y", "-i"]);
    command.arg(&source);

    let output = match preset {
        ExportPreset::Vertical => {
            let path = unique_sibling(&output_dir.join(format!("{stem}-vertical")), "short", "mp4");
            // Blurred, scaled background + centered foreground, 1080x1920.
            let filter = "split=2[bg][fg];\
                [bg]scale=1080:1920:force_original_aspect_ratio=increase,crop=1080:1920,gblur=sigma=28[bgb];\
                [fg]scale=1080:-2[fgscaled];\
                [bgb][fgscaled]overlay=(W-w)/2:(H-h)/2,format=yuv420p";
            command.args([
                "-vf", filter, "-c:v", "libx264", "-preset", "veryfast", "-crf", "21",
            ]);
            command.args(["-c:a", "aac", "-b:a", "192k", "-movflags", "+faststart"]);
            command.arg(&path);
            path
        }
        ExportPreset::Webm => {
            let path = unique_sibling(&output_dir.join(&stem), "webm", "webm");
            command.args([
                "-c:v",
                "libvpx-vp9",
                "-crf",
                "34",
                "-b:v",
                "0",
                "-row-mt",
                "1",
                "-c:a",
                "libopus",
                "-b:a",
                "96k",
            ]);
            command.arg(&path);
            path
        }
        ExportPreset::Gif => {
            let path = unique_sibling(&output_dir.join(&stem), "gif", "gif");
            let filter = "fps=15,scale=640:-2:flags=lanczos,split[a][b];\
                [a]palettegen=max_colors=128[p];[b][p]paletteuse=dither=bayer";
            command.args(["-vf", filter, "-loop", "0"]);
            command.arg(&path);
            path
        }
    };

    run_ffmpeg(command)?;
    Ok(output)
}

/// Renames a clip (file + DB row). Returns the updated clip.
pub fn rename_clip(app: &AppHandle, clip: &Clip, new_name: &str) -> Result<Clip, String> {
    let trimmed = new_name.trim();
    if trimmed.is_empty() {
        return Err("Enter a name for the clip.".to_string());
    }
    let source = PathBuf::from(&clip.path);
    let extension = source
        .extension()
        .map(|ext| ext.to_string_lossy().into_owned())
        .unwrap_or_else(|| "mp4".to_string());
    let folder = source
        .parent()
        .ok_or_else(|| "The clip folder could not be resolved.".to_string())?;
    // Use the requested name verbatim (plus a numeric suffix only on collision).
    let mut target = folder.join(format!("{}.{}", sanitize_component(trimmed), extension));
    let mut index = 2;
    while target.exists() {
        target = folder.join(format!(
            "{} ({index}).{}",
            sanitize_component(trimmed),
            extension
        ));
        index += 1;
    }

    if source.is_file() {
        std::fs::rename(&source, &target)
            .map_err(|error| format!("Could not rename the clip: {error}"))?;
    }

    let mut updated = clip.clone();
    updated.path = target.display().to_string();
    if let Some(state) = app.try_state::<AppState>() {
        if let Ok(conn) = db::lock_mutex(&state.db) {
            let _ = crate::clips::commands::insert_clip(&conn, &updated);
        }
    }
    Ok(updated)
}

/// Moves a clip (and thumbnail) to the Recycle Bin.
pub fn recycle_clip(app: &AppHandle, clip: &Clip) -> Result<(), String> {
    let source = PathBuf::from(&clip.path);
    if source.is_file() {
        recycle_file(&source)?;
    }
    if let Some(thumb) = clip.thumb_path.as_deref() {
        let thumb = PathBuf::from(thumb);
        if thumb.is_file() {
            let _ = recycle_file(&thumb);
        }
    }
    if let Some(state) = app.try_state::<AppState>() {
        if let Ok(conn) = db::lock_mutex(&state.db) {
            let _ = conn.execute(
                "DELETE FROM clips WHERE id = ?1",
                rusqlite::params![clip.id],
            );
        }
    }
    Ok(())
}

#[cfg(windows)]
fn recycle_file(path: &Path) -> Result<(), String> {
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::{SHFileOperationW, FO_DELETE, SHFILEOPSTRUCTW};

    // SHFileOperationW needs a double-null-terminated path.
    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    wide.push(0);
    wide.push(0);

    let mut operation = SHFILEOPSTRUCTW::default();
    operation.wFunc = FO_DELETE;
    operation.pFrom = PCWSTR(wide.as_ptr());
    // These flags are plain u16 bit values in the Win32 headers.
    operation.fFlags = 0x0040 | 0x0010 | 0x0004 | 0x0400;

    let result = unsafe { SHFileOperationW(&mut operation) };
    if result != 0 {
        return Err(format!(
            "Windows could not move the clip to the Recycle Bin (code {result})."
        ));
    }
    Ok(())
}

#[cfg(not(windows))]
fn recycle_file(path: &Path) -> Result<(), String> {
    std::fs::remove_file(path).map_err(|error| format!("Could not delete the clip: {error}"))
}

#[cfg(windows)]
use std::os::windows::ffi::OsStrExt;

/// Deletes the oldest non-favorite clips until the clips folder fits `max_bytes`.
///
/// Returns the number of deleted clips.
pub fn cleanup_overflow(app: &AppHandle, max_bytes: u64) -> usize {
    let settings = ClipSettings::load(app);
    let Ok(dir) = clips_dir(app, &settings) else {
        return 0;
    };
    let mut used = crate::clips::dir_size(&dir);
    if used <= max_bytes {
        return 0;
    }

    let state = app.state::<AppState>();
    let Ok(conn) = db::lock_mutex(&state.db) else {
        return 0;
    };
    let mut stmt = match conn.prepare(
        "SELECT id, path, thumb_path, size_bytes FROM clips
         WHERE favorite = 0
         ORDER BY created_at ASC",
    ) {
        Ok(stmt) => stmt,
        Err(_) => return 0,
    };
    let rows: Vec<(String, String, Option<String>, i64)> = stmt
        .query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default();
    drop(stmt);

    let mut deleted = 0;
    for (id, path, thumb, size) in rows {
        if used <= max_bytes {
            break;
        }
        let path = PathBuf::from(path);
        if path.is_file() && recycle_file(&path).is_ok() {
            if let Some(thumb) = thumb {
                let _ = recycle_file(Path::new(&thumb));
            }
            let _ = conn.execute("DELETE FROM clips WHERE id = ?1", rusqlite::params![id]);
            used = used.saturating_sub(size.max(0) as u64);
            deleted += 1;
            eprintln!("[clips] cleanup removed {path:?} (storage over limit)");
        }
    }
    deleted
}
