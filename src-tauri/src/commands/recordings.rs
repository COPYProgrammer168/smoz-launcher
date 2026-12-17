use std::path::Path;
use std::process::Command;

use rusqlite::{params, OptionalExtension};
use tauri::{AppHandle, Manager, State};

use crate::db;
use crate::db::models::Recording;
use crate::recording::RecorderService;
use crate::state::AppState;

pub(crate) fn insert_recording(
    conn: &rusqlite::Connection,
    recording: &Recording,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO recordings (id, game_id, path, thumb_path, mode, auto, audio, duration_seconds, size_bytes, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
         ON CONFLICT(id) DO UPDATE SET
            game_id = excluded.game_id,
            path = excluded.path,
            thumb_path = excluded.thumb_path,
            mode = excluded.mode,
            auto = excluded.auto,
            audio = excluded.audio,
            duration_seconds = excluded.duration_seconds,
            size_bytes = excluded.size_bytes,
            created_at = excluded.created_at",
        params![
            recording.id,
            recording.game_id,
            recording.path,
            recording.thumb_path,
            recording.mode,
            recording.auto as i64,
            recording.audio as i64,
            recording.duration_seconds,
            recording.size_bytes,
            recording.created_at,
        ],
    )?;
    Ok(())
}

pub(crate) fn delete_recording_row(
    conn: &rusqlite::Connection,
    id: &str,
) -> rusqlite::Result<usize> {
    conn.execute("DELETE FROM recordings WHERE id = ?1", params![id])
}

#[tauri::command]
pub fn list_recordings(state: State<'_, AppState>) -> Result<Vec<Recording>, String> {
    let conn = db::lock_mutex(&state.db)?;
    let mut stmt = conn
        .prepare(
            "SELECT r.id, r.game_id, g.name AS game_name, r.path, r.thumb_path, r.mode,
                    r.auto, r.audio, r.duration_seconds, r.size_bytes, r.created_at
             FROM recordings r
             LEFT JOIN games g ON g.id = r.game_id
             ORDER BY r.created_at DESC",
        )
        .map_err(|error| error.to_string())?;

    let rows = stmt
        .query_map([], |row| {
            Ok(Recording {
                id: row.get("id")?,
                game_id: row.get("game_id")?,
                game_name: row.get("game_name")?,
                path: row.get("path")?,
                thumb_path: row.get("thumb_path")?,
                mode: row.get("mode")?,
                auto: row.get::<_, i64>("auto")? != 0,
                audio: row.get::<_, i64>("audio")? != 0,
                duration_seconds: row.get("duration_seconds")?,
                size_bytes: row.get("size_bytes")?,
                created_at: row.get("created_at")?,
            })
        })
        .map_err(|error| error.to_string())?;

    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn delete_recording(id: String, app: AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        if let Some(recorder) = app.try_state::<RecorderService>() {
            if recorder.active_id().as_deref() == Some(id.as_str()) {
                return Err("Stop this recording before deleting it.".to_string());
            }
        }

        let state = app.state::<AppState>();
        let conn = db::lock_mutex(&state.db)?;
        let paths: Option<(String, Option<String>)> = conn
            .query_row(
                "SELECT path, thumb_path FROM recordings WHERE id = ?1",
                params![id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(|error| error.to_string())?;
        let (path, thumb) = paths.ok_or_else(|| "That recording no longer exists.".to_string())?;

        delete_recording_row(&conn, &id).map_err(|error| error.to_string())?;
        drop(conn);

        if Path::new(&path).is_file() {
            std::fs::remove_file(&path)
                .map_err(|error| format!("Could not delete the recording file: {error}"))?;
        }
        if let Some(thumb) = thumb {
            let _ = std::fs::remove_file(thumb);
        }

        Ok(())
    })
    .await
    .map_err(|error| format!("Recording delete task failed: {error}"))?
}

#[cfg(windows)]
#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::migrations;

    fn sample(id: &str, game_id: Option<&str>) -> Recording {
        Recording {
            id: id.to_string(),
            game_id: game_id.map(str::to_string),
            game_name: None,
            path: format!("C:/videos/{id}.mp4"),
            thumb_path: None,
            mode: if game_id.is_some() { "game" } else { "monitor" }.to_string(),
            auto: game_id.is_some(),
            audio: false,
            duration_seconds: 0,
            size_bytes: 0,
            created_at: "2026-12-12T00:00:00Z".to_string(),
        }
    }

    #[test]
    fn recording_rows_insert_finalize_and_delete() {
        let mut conn = rusqlite::Connection::open_in_memory().unwrap();
        migrations::run(&mut conn).unwrap();
        conn.execute(
            "INSERT INTO games (id, name, exe_path, added_at) VALUES (?1, ?2, ?3, ?4)",
            params!["g1", "Test Game", "C:/test.exe", "now"],
        )
        .unwrap();

        insert_recording(&conn, &sample("r1", Some("g1"))).unwrap();
        let finalized = Recording {
            thumb_path: Some("C:/videos/r1.jpg".to_string()),
            duration_seconds: 42,
            size_bytes: 2048,
            ..sample("r1", Some("g1"))
        };
        insert_recording(&conn, &finalized).unwrap();

        let (duration, size, auto, game_name): (i64, i64, i64, Option<String>) = conn
            .query_row(
                "SELECT r.duration_seconds, r.size_bytes, r.auto, g.name
                 FROM recordings r LEFT JOIN games g ON g.id = r.game_id
                 WHERE r.id = 'r1'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .unwrap();
        assert_eq!(duration, 42);
        assert_eq!(size, 2048);
        assert_eq!(auto, 1);
        assert_eq!(game_name.as_deref(), Some("Test Game"));
        let thumb: Option<String> = conn
            .query_row(
                "SELECT thumb_path FROM recordings WHERE id = 'r1'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(thumb.as_deref(), Some("C:/videos/r1.jpg"));

        conn.execute("DELETE FROM games WHERE id = 'g1'", [])
            .unwrap();
        let game_id: Option<String> = conn
            .query_row(
                "SELECT game_id FROM recordings WHERE id = 'r1'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert!(game_id.is_none());

        assert_eq!(delete_recording_row(&conn, "r1").unwrap(), 1);
        assert_eq!(delete_recording_row(&conn, "r1").unwrap(), 0);
    }
}

#[tauri::command]
pub fn open_recording(path: String) -> Result<(), String> {
    if !Path::new(&path).is_file() {
        return Err("The recording file no longer exists.".to_string());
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
            return Err("Windows could not open the recording.".to_string());
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        Err("Opening recordings is only supported on Windows.".to_string())
    }
}

#[tauri::command]
pub fn reveal_recording(path: String) -> Result<(), String> {
    #[cfg(windows)]
    {
        let safe = path.replace('"', "");
        Command::new("explorer.exe")
            .arg(format!("/select,\"{safe}\""))
            .spawn()
            .map_err(|error| format!("Could not open the recordings folder: {error}"))?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        Err("Revealing recordings is only supported on Windows.".to_string())
    }
}
