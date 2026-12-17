//! Tauri commands for the instant-replay clip buffer.

use rusqlite::{params, OptionalExtension};
use tauri::{AppHandle, Emitter, Manager, State};

use crate::clips::{
    buffer, Clip, ClipBufferService, ClipBufferStatus, ClipEditDecision, ClipFrameMode, ClipKind,
    ClipSettings,
};
use crate::db;
use crate::state::AppState;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clip_metadata_round_trips() {
        let mut conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::migrations::run(&mut conn).unwrap();
        let parent = Clip {
            id: "recording-1".to_string(),
            game_id: None,
            game_name: None,
            session_id: Some("session-1".to_string()),
            path: "recording.mp4".to_string(),
            thumb_path: None,
            duration_s: 120.0,
            size_bytes: 4096,
            offset_in_session_s: 240,
            favorite: false,
            created_at: "2026-01-01T00:00:00Z".to_string(),
            kind: ClipKind::Recording,
            parent_id: None,
            source_width: Some(1280),
            source_height: Some(1024),
            frame_mode: ClipFrameMode::Crop,
            markers: vec![30.5, 90.0],
            edit: Some(ClipEditDecision {
                segments: Vec::new(),
                fade_in_seconds: 0.25,
                fade_out_seconds: 0.5,
                muted: true,
            }),
        };
        insert_clip(&conn, &parent).unwrap();

        let loaded = conn
            .query_row(
                "SELECT c.id, c.game_id, NULL AS game_name, c.session_id, c.path,
                        c.thumb_path, c.duration_s, c.size_bytes, c.offset_in_session_s,
                        c.favorite, c.created_at, c.kind, c.parent_id, c.source_width,
                        c.source_height, c.frame_mode, c.markers, c.edit_json
                 FROM clips c WHERE c.id = ?1",
                params![parent.id],
                map_clip,
            )
            .unwrap();

        assert_eq!(loaded.kind, ClipKind::Recording);
        assert_eq!(loaded.source_width, Some(1280));
        assert_eq!(loaded.source_height, Some(1024));
        assert_eq!(loaded.frame_mode, ClipFrameMode::Crop);
        assert_eq!(loaded.markers, vec![30.5, 90.0]);
        assert_eq!(loaded.edit, parent.edit);
    }
}

pub(crate) fn insert_clip(conn: &rusqlite::Connection, clip: &Clip) -> rusqlite::Result<()> {
    let markers = serde_json::to_string(&clip.markers)
        .map_err(|error| rusqlite::Error::ToSqlConversionFailure(Box::new(error)))?;
    let edit_json = clip
        .edit
        .as_ref()
        .map(serde_json::to_string)
        .transpose()
        .map_err(|error| rusqlite::Error::ToSqlConversionFailure(Box::new(error)))?;
    conn.execute(
        "INSERT INTO clips (id, game_id, session_id, path, thumb_path, duration_s,
                            size_bytes, offset_in_session_s, favorite, created_at, kind,
                            parent_id, source_width, source_height, frame_mode, markers, edit_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
         ON CONFLICT(id) DO UPDATE SET
            game_id = excluded.game_id,
            session_id = excluded.session_id,
            path = excluded.path,
            thumb_path = excluded.thumb_path,
            duration_s = excluded.duration_s,
            size_bytes = excluded.size_bytes,
            offset_in_session_s = excluded.offset_in_session_s,
            favorite = excluded.favorite,
            kind = excluded.kind,
            parent_id = excluded.parent_id,
            source_width = excluded.source_width,
            source_height = excluded.source_height,
            frame_mode = excluded.frame_mode,
            markers = excluded.markers,
            edit_json = excluded.edit_json",
        params![
            clip.id,
            clip.game_id,
            clip.session_id,
            clip.path,
            clip.thumb_path,
            clip.duration_s,
            clip.size_bytes,
            clip.offset_in_session_s,
            clip.favorite as i64,
            clip.created_at,
            clip.kind.as_str(),
            clip.parent_id,
            clip.source_width.map(i64::from),
            clip.source_height.map(i64::from),
            clip.frame_mode.as_str(),
            markers,
            edit_json,
        ],
    )?;
    Ok(())
}

fn map_clip(row: &rusqlite::Row<'_>) -> rusqlite::Result<Clip> {
    let kind = row
        .get::<_, String>("kind")
        .and_then(|value| ClipKind::from_str(&value).ok_or(rusqlite::Error::InvalidQuery))?;
    let frame_mode = row
        .get::<_, String>("frame_mode")
        .and_then(|value| ClipFrameMode::from_str(&value).ok_or(rusqlite::Error::InvalidQuery))?;
    let markers_json: String = row.get("markers")?;
    let markers = serde_json::from_str(&markers_json).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(16, rusqlite::types::Type::Text, Box::new(error))
    })?;
    let edit_json: Option<String> = row.get("edit_json")?;
    let edit = edit_json
        .map(|value| serde_json::from_str(&value))
        .transpose()
        .map_err(|error| {
            rusqlite::Error::FromSqlConversionFailure(
                17,
                rusqlite::types::Type::Text,
                Box::new(error),
            )
        })?;
    Ok(Clip {
        id: row.get("id")?,
        game_id: row.get("game_id")?,
        game_name: row.get("game_name")?,
        session_id: row.get("session_id")?,
        path: row.get("path")?,
        thumb_path: row.get("thumb_path")?,
        duration_s: row.get("duration_s")?,
        size_bytes: row.get("size_bytes")?,
        offset_in_session_s: row.get("offset_in_session_s")?,
        favorite: row.get::<_, i64>("favorite")? != 0,
        created_at: row.get("created_at")?,
        kind,
        parent_id: row.get("parent_id")?,
        source_width: row
            .get::<_, Option<i64>>("source_width")?
            .and_then(|value| u32::try_from(value).ok()),
        source_height: row
            .get::<_, Option<i64>>("source_height")?
            .and_then(|value| u32::try_from(value).ok()),
        frame_mode,
        markers,
        edit,
    })
}

#[tauri::command]
pub async fn trim_clip(
    app: AppHandle,
    request: crate::clips::edit::TrimRequest,
) -> Result<Clip, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let clip = load_clip(&app, &request.clip_id)?;
        crate::clips::edit::trim_clip(&app, &clip, request.start_s, request.end_s, request.mode)
    })
    .await
    .map_err(|error| format!("Clip trim task failed: {error}"))?
}

#[tauri::command]
pub async fn export_clip_edit(
    app: AppHandle,
    id: String,
    mode: crate::clips::edit::TrimMode,
) -> Result<Clip, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let parent = load_clip(&app, &id)?;
        let edit = parent
            .edit
            .as_ref()
            .ok_or_else(|| "Save the edit decision list before exporting.".to_string())?;
        let sources = edit
            .segments
            .iter()
            .map(|segment| load_clip(&app, &segment.clip_id))
            .collect::<Result<Vec<_>, _>>()?;
        let result = crate::clips::edit::export_edit(&app, &parent, edit, &sources, mode)?;

        let state = app.state::<AppState>();
        let conn = db::lock_mutex(&state.db)?;
        if let Err(error) = insert_clip(&conn, &result) {
            let _ = std::fs::remove_file(&result.path);
            if let Some(path) = result.thumb_path.as_ref() {
                let _ = std::fs::remove_file(path);
            }
            return Err(error.to_string());
        }
        Ok(result)
    })
    .await
    .map_err(|error| format!("Clip export task failed: {error}"))?
}

#[tauri::command]
pub fn save_clip_edit(
    app: AppHandle,
    id: String,
    edit: Option<ClipEditDecision>,
) -> Result<Clip, String> {
    if let Some(edit) = edit.as_ref() {
        if !edit.fade_in_seconds.is_finite()
            || !edit.fade_out_seconds.is_finite()
            || edit.fade_in_seconds < 0.0
            || edit.fade_out_seconds < 0.0
            || edit.segments.iter().any(|segment| {
                !segment.start_seconds.is_finite()
                    || !segment.end_seconds.is_finite()
                    || segment.start_seconds < 0.0
                    || segment.end_seconds <= segment.start_seconds
            })
        {
            return Err("The edit contains an invalid time range.".to_string());
        }
    }

    let mut clip = load_clip(&app, &id)?;
    let edit_json = edit
        .as_ref()
        .map(serde_json::to_string)
        .transpose()
        .map_err(|error| error.to_string())?;
    let state = app.state::<AppState>();
    let conn = db::lock_mutex(&state.db)?;
    conn.execute(
        "UPDATE clips SET edit_json = ?1 WHERE id = ?2",
        params![edit_json, id],
    )
    .map_err(|error| error.to_string())?;
    clip.edit = edit;
    Ok(clip)
}

#[tauri::command]
pub async fn export_clip(
    app: AppHandle,
    id: String,
    preset: crate::clips::edit::ExportPreset,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let clip = load_clip(&app, &id)?;
        let path = crate::clips::edit::export_clip(&app, &clip, preset)?;
        Ok(path.display().to_string())
    })
    .await
    .map_err(|error| format!("Clip export task failed: {error}"))?
}

#[tauri::command]
pub async fn rename_clip(app: AppHandle, id: String, name: String) -> Result<Clip, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let clip = load_clip(&app, &id)?;
        crate::clips::edit::rename_clip(&app, &clip, &name)
    })
    .await
    .map_err(|error| format!("Clip rename task failed: {error}"))?
}

#[tauri::command]
pub async fn recycle_clip(app: AppHandle, id: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let clip = load_clip(&app, &id)?;
        crate::clips::edit::recycle_clip(&app, &clip)
    })
    .await
    .map_err(|error| format!("Clip recycle task failed: {error}"))?
}

/// Copies the clip file itself to the Windows clipboard, so it can be pasted
/// into Telegram/Discord as an attachment.
#[tauri::command]
pub async fn copy_clip_file(path: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let source = std::path::PathBuf::from(&path);
        if !source.is_file() {
            return Err("That clip file no longer exists.".to_string());
        }
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStrExt;
            use windows::Win32::Foundation::HANDLE;
            use windows::Win32::System::DataExchange::{
                CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
            };
            use windows::Win32::System::Memory::{
                GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE,
            };
            use windows::Win32::System::Ole::CF_HDROP;
            use windows::Win32::UI::Shell::DROPFILES;

            // DROPFILES header + double-null-terminated UTF-16 path list.
            let mut path_wide: Vec<u16> = source
                .as_os_str()
                .encode_wide()
                .chain(std::iter::once(0))
                .chain(std::iter::once(0))
                .collect();
            let header_len = std::mem::size_of::<DROPFILES>();
            let bytes = header_len + path_wide.len() * 2;

            unsafe {
                let handle = GlobalAlloc(GMEM_MOVEABLE, bytes)
                    .map_err(|error| format!("Could not allocate clipboard memory: {error}"))?;
                let pointer = GlobalLock(handle);
                if pointer.is_null() {
                    return Err("Could not lock clipboard memory.".to_string());
                }
                let base = pointer as *mut u8;
                let dropfiles = base as *mut DROPFILES;
                (*dropfiles).pFiles = header_len as u32;
                (*dropfiles).fWide = true.into();
                let target = base.add(header_len) as *mut u16;
                std::ptr::copy_nonoverlapping(
                    path_wide.as_mut_ptr(),
                    target,
                    path_wide.len(),
                );
                let _ = GlobalUnlock(handle);

                OpenClipboard(None)
                    .map_err(|error| format!("Could not open the clipboard: {error}"))?;
                let _ = EmptyClipboard();
                let result = SetClipboardData(CF_HDROP.0 as u32, Some(HANDLE(handle.0)));
                let _ = CloseClipboard();
                if result.is_err() {
                    return Err("Could not put the clip on the clipboard.".to_string());
                }
            }
            Ok(())
        }
        #[cfg(not(windows))]
        {
            let _ = path;
            Err("Copying clip files is only supported on Windows.".to_string())
        }
    })
    .await
    .map_err(|error| format!("Clip copy task failed: {error}"))?
}

fn load_clip(app: &AppHandle, id: &str) -> Result<Clip, String> {
    let state = app.state::<AppState>();
    let conn = db::lock_mutex(&state.db)?;
    conn.query_row(
        "SELECT c.id, c.game_id, g.name AS game_name, c.session_id, c.path,
                c.thumb_path, c.duration_s, c.size_bytes, c.offset_in_session_s,
                c.favorite, c.created_at, c.kind, c.parent_id, c.source_width,
                c.source_height, c.frame_mode, c.markers, c.edit_json
         FROM clips c LEFT JOIN games g ON g.id = c.game_id
         WHERE c.id = ?1",
        params![id],
        map_clip,
    )
    .optional()
    .map_err(|error| error.to_string())?
    .ok_or_else(|| "That clip no longer exists.".to_string())
}

#[tauri::command]
pub async fn cleanup_clip_storage(app: AppHandle) -> Result<usize, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let settings = ClipSettings::load(&app);
        let max = u64::from(settings.max_storage_gb) * 1024 * 1024 * 1024;
        Ok::<_, String>(crate::clips::edit::cleanup_overflow(&app, max))
    })
    .await
    .map_err(|error| format!("Clip cleanup task failed: {error}"))?
}

#[tauri::command]
pub async fn clip_storage_usage(app: AppHandle) -> Result<(u64, u64), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<ClipBufferService>();
        Ok::<_, String>(state.storage_usage(&app))
    })
    .await
    .map_err(|error| format!("Clip storage task failed: {error}"))?
}

#[tauri::command]
pub async fn clip_buffer_status(app: AppHandle) -> Result<ClipBufferStatus, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<ClipBufferService>();
        Ok::<_, String>(state.status(&app))
    })
    .await
    .map_err(|error| format!("Clip buffer status task failed: {error}"))?
}

#[tauri::command]
pub async fn clip_save(
    app: AppHandle,
    pre_seconds: Option<u32>,
    post_seconds: Option<u32>,
) -> Result<Clip, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let settings = ClipSettings::load(&app);
        let pre = pre_seconds.unwrap_or(settings.save_length_minutes.saturating_mul(60));
        let post = post_seconds.unwrap_or(settings.post_roll_seconds);
        // Show "SAVING..." in the overlay during the post-roll, then report.
        let _ = app.emit("clip-saving", ());
        let state = app.state::<ClipBufferService>();
        match state.save(&app, pre, post) {
            Ok(clip) => {
                if settings.save_sound {
                    let _ = app.emit("clip-save-sound", ());
                }
                let _ = app.emit("clip-saved-ui", &clip);
                Ok(clip)
            }
            Err(error) => {
                let _ = app.emit("clip-error", &error);
                Err(error)
            }
        }
    })
    .await
    .map_err(|error| format!("Clip save task failed: {error}"))?
}

#[tauri::command]
pub async fn clip_set_save_length(
    app: AppHandle,
    minutes: u32,
) -> Result<ClipBufferStatus, String> {
    tauri::async_runtime::spawn_blocking(move || {
        if !matches!(minutes, 1 | 2 | 3 | 5) {
            return Err("Replay length must be 1, 2, 3, or 5 minutes.".to_string());
        }
        let mut settings = ClipSettings::load(&app);
        settings.save_length_minutes = minutes;
        let state = app.state::<ClipBufferService>();
        state.apply_settings(&app, settings)
    })
    .await
    .map_err(|error| format!("Clip settings task failed: {error}"))?
}

#[tauri::command]
pub fn get_clip_settings(app: AppHandle) -> Result<ClipSettings, String> {
    Ok(ClipSettings::load(&app))
}

#[tauri::command]
pub async fn set_clip_settings(
    app: AppHandle,
    settings: ClipSettings,
) -> Result<ClipBufferStatus, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let settings = settings.sanitized();
        let state = app.state::<ClipBufferService>();
        state.apply_settings(&app, settings)
    })
    .await
    .map_err(|error| format!("Clip settings task failed: {error}"))?
}

#[tauri::command]
pub fn list_clips(state: State<'_, AppState>) -> Result<Vec<Clip>, String> {
    let conn = db::lock_mutex(&state.db)?;
    let mut stmt = conn
        .prepare(
            "SELECT c.id, c.game_id, g.name AS game_name, c.session_id, c.path,
                    c.thumb_path, c.duration_s, c.size_bytes, c.offset_in_session_s,
                    c.favorite, c.created_at, c.kind, c.parent_id, c.source_width,
                    c.source_height, c.frame_mode, c.markers, c.edit_json
             FROM clips c
             LEFT JOIN games g ON g.id = c.game_id
             ORDER BY c.created_at DESC",
        )
        .map_err(|error| error.to_string())?;
    let rows = stmt
        .query_map([], map_clip)
        .map_err(|error| error.to_string())?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn delete_clip(app: AppHandle, id: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let conn = db::lock_mutex(&state.db)?;
        let paths: Option<(String, Option<String>)> = conn
            .query_row(
                "SELECT path, thumb_path FROM clips WHERE id = ?1",
                params![id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(|error| error.to_string())?;
        let (path, thumb) = paths.ok_or_else(|| "That clip no longer exists.".to_string())?;

        conn.execute("DELETE FROM clips WHERE id = ?1", params![id])
            .map_err(|error| error.to_string())?;
        drop(conn);

        let _ = std::fs::remove_file(&path);
        if let Some(thumb) = thumb {
            let _ = std::fs::remove_file(thumb);
        }
        let _ = app.emit("clip-deleted", id);
        Ok(())
    })
    .await
    .map_err(|error| format!("Clip delete task failed: {error}"))?
}

#[tauri::command]
pub fn toggle_clip_favorite(state: State<'_, AppState>, id: String) -> Result<bool, String> {
    let conn = db::lock_mutex(&state.db)?;
    conn.execute(
        "UPDATE clips SET favorite = 1 - favorite WHERE id = ?1",
        params![id],
    )
    .map_err(|error| error.to_string())?;
    let favorite: i64 = conn
        .query_row(
            "SELECT favorite FROM clips WHERE id = ?1",
            params![id],
            |row| row.get(0),
        )
        .map_err(|error| error.to_string())?;
    Ok(favorite != 0)
}

#[tauri::command]
pub fn open_clip(path: String) -> Result<(), String> {
    if !std::path::Path::new(&path).is_file() {
        return Err("The clip file no longer exists.".to_string());
    }
    #[cfg(windows)]
    {
        use windows::core::PCWSTR;
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

        let verb: Vec<u16> = "open\0".encode_utf16().collect();
        let file: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
        let result = unsafe {
            ShellExecuteW(
                None,
                PCWSTR(verb.as_ptr()),
                PCWSTR(file.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        if result.0 as isize <= 32 {
            return Err("Windows could not open the clip.".to_string());
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        Err("Opening clips is only supported on Windows.".to_string())
    }
}

/// Debug-only helper used by the temporary UI button.
#[tauri::command]
pub async fn clip_debug_state(app: AppHandle) -> Result<ClipBufferStatus, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<ClipBufferService>();
        let status = state.status(&app);
        eprintln!("[clips] status={status:?}");
        Ok(status)
    })
    .await
    .map_err(|error| format!("Clip debug task failed: {error}"))?
}

// Keep the buffer module reachable for the service (and silence dead_code on
// platforms where the debug helpers are unused).
#[allow(unused_imports)]
use buffer as _buffer;
#[allow(unused_imports)]
use tauri::Manager as _;
