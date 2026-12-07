use rusqlite::{params, OptionalExtension, Row};
use tauri::State;

use crate::db::models::{Game, GameInput};
use crate::db;
use crate::state::AppState;

pub(crate) const COLUMNS: &str =
    "id, name, exe_path, args, cover_path, banner_path, is_favorite, run_as_admin, added_at, last_played";

pub(crate) fn map_game(row: &Row<'_>) -> rusqlite::Result<Game> {
    Ok(Game {
        id: row.get("id")?,
        name: row.get("name")?,
        exe_path: row.get("exe_path")?,
        args: row.get("args")?,
        cover_path: row.get("cover_path")?,
        banner_path: row.get("banner_path")?,
        is_favorite: row.get::<_, i64>("is_favorite")? != 0,
        run_as_admin: row.get::<_, i64>("run_as_admin")? != 0,
        added_at: row.get("added_at")?,
        last_played: row.get("last_played")?,
    })
}

#[tauri::command]
pub fn list_games(state: State<'_, AppState>) -> Result<Vec<Game>, String> {
    let conn = db::lock_mutex(&state.db)?;
    let mut stmt = conn
        .prepare(&format!("SELECT {COLUMNS} FROM games ORDER BY added_at DESC"))
        .map_err(|e| e.to_string())?;
    let rows = stmt.query_map([], map_game).map_err(|e| e.to_string())?;
    rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_game(id: String, state: State<'_, AppState>) -> Result<Option<Game>, String> {
    let conn = db::lock_mutex(&state.db)?;
    conn.query_row(
        &format!("SELECT {COLUMNS} FROM games WHERE id = ?1"),
        params![id],
        map_game,
    )
    .optional()
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn create_game(input: GameInput, state: State<'_, AppState>) -> Result<Game, String> {
    let name = input.name.trim().to_string();
    let exe_path = input.exe_path.trim().to_string();
    if name.is_empty() {
        return Err("Enter a game name.".into());
    }
    if exe_path.is_empty() {
        return Err("Choose an executable file.".into());
    }

    let game = Game {
        id: db::new_id(),
        name,
        exe_path,
        args: input.args.unwrap_or_default(),
        cover_path: input.cover_path,
        banner_path: input.banner_path,
        is_favorite: input.is_favorite.unwrap_or(false),
        run_as_admin: input.run_as_admin.unwrap_or(false),
        added_at: db::now(),
        last_played: None,
    };

    let conn = db::lock_mutex(&state.db)?;
    conn.execute(
        "INSERT INTO games (id, name, exe_path, args, cover_path, banner_path, is_favorite, run_as_admin, added_at, last_played)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            game.id,
            game.name,
            game.exe_path,
            game.args,
            game.cover_path,
            game.banner_path,
            game.is_favorite as i64,
            game.run_as_admin as i64,
            game.added_at,
            game.last_played,
        ],
    )
    .map_err(|e| format!("Could not save the game: {e}"))?;

    Ok(game)
}

#[tauri::command]
pub fn update_game(
    id: String,
    input: GameInput,
    state: State<'_, AppState>,
) -> Result<Game, String> {
    let name = input.name.trim().to_string();
    let exe_path = input.exe_path.trim().to_string();
    if name.is_empty() {
        return Err("Enter a game name.".into());
    }
    if exe_path.is_empty() {
        return Err("Choose an executable file.".into());
    }

    let conn = db::lock_mutex(&state.db)?;
    let existing: Option<Game> = conn
        .query_row(
            &format!("SELECT {COLUMNS} FROM games WHERE id = ?1"),
            params![id],
            map_game,
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let existing = existing.ok_or_else(|| "That game no longer exists.".to_string())?;

    let game = Game {
        id: id.clone(),
        name,
        exe_path,
        args: input.args.unwrap_or_default(),
        cover_path: input.cover_path,
        banner_path: input.banner_path,
        is_favorite: input.is_favorite.unwrap_or(false),
        run_as_admin: input.run_as_admin.unwrap_or(false),
        added_at: existing.added_at,
        last_played: existing.last_played,
    };

    conn.execute(
        "UPDATE games SET name = ?2, exe_path = ?3, args = ?4, cover_path = ?5,
                    banner_path = ?6, is_favorite = ?7, run_as_admin = ?8
             WHERE id = ?1",
        params![
            id,
            game.name,
            game.exe_path,
            game.args,
            game.cover_path,
            game.banner_path,
            game.is_favorite as i64,
            game.run_as_admin as i64,
        ],
    )
    .map_err(|e| format!("Could not update the game: {e}"))?;

    Ok(game)
}

#[tauri::command]
pub fn set_game_favorite(
    id: String,
    is_favorite: bool,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let conn = db::lock_mutex(&state.db)?;
    let changed = conn
        .execute(
            "UPDATE games SET is_favorite = ?2 WHERE id = ?1",
            params![id, is_favorite as i64],
        )
        .map_err(|e| e.to_string())?;
    if changed == 0 {
        return Err("That game no longer exists.".into());
    }
    Ok(())
}

#[tauri::command]
pub fn delete_game(id: String, state: State<'_, AppState>) -> Result<(), String> {
    let conn = db::lock_mutex(&state.db)?;
    let paths: Option<(Option<String>, Option<String>)> = conn
        .query_row(
            "SELECT cover_path, banner_path FROM games WHERE id = ?1",
            params![id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let Some((cover, banner)) = paths else {
        return Err("That game no longer exists.".into());
    };

    conn.execute("DELETE FROM games WHERE id = ?1", params![id])
        .map_err(|e| format!("Could not remove the game: {e}"))?;

    for path in [cover, banner].into_iter().flatten() {
        if path.contains("covers") || path.contains("banners") {
            let _ = std::fs::remove_file(path);
        }
    }
    Ok(())
}
