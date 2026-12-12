use chrono::{DateTime, Utc};
use rusqlite::{params, OptionalExtension, Row};
use tauri::State;

use crate::db;
use crate::db::models::{Session, SessionInput};
use crate::state::AppState;

pub(crate) const COLUMNS: &str =
    "id, game_id, started_at, ended_at, duration_seconds, heartbeat_at";

pub(crate) fn map_session(row: &Row<'_>) -> rusqlite::Result<Session> {
    Ok(Session {
        id: row.get("id")?,
        game_id: row.get("game_id")?,
        started_at: row.get("started_at")?,
        ended_at: row.get("ended_at")?,
        duration_seconds: row.get("duration_seconds")?,
        heartbeat_at: row.get("heartbeat_at")?,
    })
}

pub(crate) fn elapsed_seconds(started_at: &str) -> i64 {
    DateTime::parse_from_rfc3339(started_at)
        .map(|start| {
            (Utc::now() - start.with_timezone(&Utc))
                .num_seconds()
                .max(0)
        })
        .unwrap_or(0)
}

pub(crate) fn heartbeat(conn: &rusqlite::Connection, session_id: &str, seconds: i64) {
    let _ = conn.execute(
        "UPDATE sessions SET duration_seconds = ?2, heartbeat_at = ?3 WHERE id = ?1",
        params![session_id, seconds, db::now()],
    );
}

pub(crate) fn finish(conn: &rusqlite::Connection, session_id: &str, seconds: i64) {
    let _ = conn.execute(
        "UPDATE sessions SET ended_at = ?2, duration_seconds = ?3, heartbeat_at = ?2 WHERE id = ?1",
        params![session_id, db::now(), seconds],
    );
}

pub(crate) fn recover_stale(conn: &rusqlite::Connection, keep: &std::collections::HashSet<String>) {
    let rows: Vec<(String, String, Option<String>, i64)> = match conn.prepare(
        "SELECT id, started_at, heartbeat_at, duration_seconds FROM sessions WHERE ended_at IS NULL",
    ) {
        Ok(mut stmt) => stmt
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))
            .map(|rows| rows.filter_map(|r| r.ok()).collect())
            .unwrap_or_default(),
        Err(_) => Vec::new(),
    };

    for (id, started_at, heartbeat_at, saved) in rows {
        // Sessions re-attached to a still-running game stay open.
        if keep.iter().any(|session_id| session_id == &id) {
            continue;
        }
        let last = heartbeat_at.as_deref().unwrap_or(&started_at);
        let recovered = elapsed_seconds(last).max(saved);
        finish(conn, &id, recovered);
    }
}

#[tauri::command]
pub fn list_sessions(
    game_id: Option<String>,
    state: State<'_, AppState>,
) -> Result<Vec<Session>, String> {
    let conn = db::lock_mutex(&state.db)?;
    let mut stmt = conn
        .prepare(&format!(
            "SELECT {COLUMNS} FROM sessions WHERE ?1 IS NULL OR game_id = ?1 ORDER BY started_at DESC"
        ))
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![game_id], map_session)
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_session(id: String, state: State<'_, AppState>) -> Result<Option<Session>, String> {
    let conn = db::lock_mutex(&state.db)?;
    conn.query_row(
        &format!("SELECT {COLUMNS} FROM sessions WHERE id = ?1"),
        params![id],
        map_session,
    )
    .optional()
    .map_err(|e| e.to_string())
}

pub(crate) fn start(conn: &rusqlite::Connection, game_id: &str) -> Result<Session, String> {
    let exists: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM games WHERE id = ?1)",
            params![game_id],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;
    if !exists {
        return Err("That game no longer exists.".into());
    }

    let now = db::now();
    let session = Session {
        id: db::new_id(),
        game_id: game_id.to_string(),
        started_at: now.clone(),
        ended_at: None,
        duration_seconds: 0,
        heartbeat_at: Some(now.clone()),
    };
    conn.execute(
        "INSERT INTO sessions (id, game_id, started_at, ended_at, duration_seconds, heartbeat_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            session.id,
            session.game_id,
            session.started_at,
            session.ended_at,
            session.duration_seconds,
            session.heartbeat_at,
        ],
    )
    .map_err(|e| format!("Could not start the session: {e}"))?;
    let _ = conn.execute(
        "UPDATE games SET last_played = ?2 WHERE id = ?1",
        params![game_id, now],
    );

    Ok(session)
}

#[tauri::command]
pub fn start_session(game_id: String, state: State<'_, AppState>) -> Result<Session, String> {
    let conn = db::lock_mutex(&state.db)?;
    start(&conn, &game_id)
}

#[tauri::command]
pub fn end_session(id: String, state: State<'_, AppState>) -> Result<Session, String> {
    let conn = db::lock_mutex(&state.db)?;
    let mut session = conn
        .query_row(
            &format!("SELECT {COLUMNS} FROM sessions WHERE id = ?1"),
            params![id],
            map_session,
        )
        .map_err(|e| e.to_string())?;

    if session.ended_at.is_none() {
        let seconds = elapsed_seconds(&session.started_at);
        finish(&conn, &id, seconds);
        session.ended_at = Some(db::now());
        session.duration_seconds = seconds;
        session.heartbeat_at = session.ended_at.clone();
    }
    Ok(session)
}

#[tauri::command]
pub fn update_session(
    id: String,
    input: SessionInput,
    state: State<'_, AppState>,
) -> Result<Session, String> {
    let conn = db::lock_mutex(&state.db)?;
    let changed = conn
        .execute(
            "UPDATE sessions SET started_at = ?2, ended_at = ?3, duration_seconds = ?4 WHERE id = ?1",
            params![id, input.started_at, input.ended_at, input.duration_seconds],
        )
        .map_err(|e| e.to_string())?;
    if changed == 0 {
        return Err("Session not found.".into());
    }

    conn.query_row(
        &format!("SELECT {COLUMNS} FROM sessions WHERE id = ?1"),
        params![id],
        map_session,
    )
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn delete_session(id: String, state: State<'_, AppState>) -> Result<(), String> {
    let conn = db::lock_mutex(&state.db)?;
    conn.execute("DELETE FROM sessions WHERE id = ?1", params![id])
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub fn total_playtime(game_id: String, state: State<'_, AppState>) -> Result<i64, String> {
    let conn = db::lock_mutex(&state.db)?;
    conn.query_row(
        "SELECT COALESCE(SUM(duration_seconds), 0) FROM sessions WHERE game_id = ?1",
        params![game_id],
        |row| row.get(0),
    )
    .map_err(|e| e.to_string())
}
