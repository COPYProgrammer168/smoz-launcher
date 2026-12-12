use rusqlite::{params, OptionalExtension, Row};
use tauri::{AppHandle, State};

#[cfg(target_os = "windows")]
use std::process::Command;

use crate::db;
use crate::db::models::{Game, GameInput};
use crate::state::AppState;

pub(crate) const COLUMNS: &str =
    "id, name, exe_path, args, cover_path, banner_path, is_favorite, run_as_admin, added_at, last_played, watch_process, install_folder, auto_record";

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
        watch_process: row.get("watch_process")?,
        install_folder: row.get::<_, String>("install_folder").unwrap_or_default(),
        auto_record: row.get::<_, i64>("auto_record").unwrap_or(0) != 0,
    })
}

pub(crate) fn derive_install_folder(exe_path: &str) -> &str {
    std::path::Path::new(exe_path)
        .parent()
        .and_then(|p| p.to_str())
        .unwrap_or("")
}

pub(crate) fn normalize_watch(name: &str) -> String {
    let n = name.trim().to_ascii_lowercase();
    if n.is_empty() || n == "\"\"" {
        String::new()
    } else {
        n
    }
}

#[tauri::command]
pub fn list_games(state: State<'_, AppState>) -> Result<Vec<Game>, String> {
    let conn = db::lock_mutex(&state.db)?;
    let mut stmt = conn
        .prepare(&format!(
            "SELECT {COLUMNS} FROM games ORDER BY added_at DESC"
        ))
        .map_err(|e| e.to_string())?;
    let rows = stmt.query_map([], map_game).map_err(|e| e.to_string())?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())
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
pub fn create_game(
    input: GameInput,
    app: AppHandle,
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

    let watch_process = input
        .watch_process
        .as_deref()
        .map(|s| normalize_watch(s))
        .filter(|s| !s.is_empty());
    let install_folder = input
        .install_folder
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| derive_install_folder(&exe_path).to_string())
        .clone();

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
        watch_process,
        install_folder,
        auto_record: input.auto_record.unwrap_or(false),
    };

    let conn = db::lock_mutex(&state.db)?;
    conn.execute(
        "INSERT INTO games (id, name, exe_path, args, cover_path, banner_path, is_favorite, run_as_admin, added_at, last_played, watch_process, install_folder, auto_record)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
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
            game.watch_process,
            game.install_folder,
            game.auto_record as i64,
        ],
    )
    .map_err(|e| format!("Could not save the game: {e}"))?;

    let exe_path = game.exe_path.clone();
    drop(conn);
    crate::commands::gpu::apply_default_if_unset(&app, &exe_path);

    Ok(game)
}

#[tauri::command]
pub fn update_game(
    id: String,
    input: GameInput,
    _app: AppHandle,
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

    let watch_process = input
        .watch_process
        .as_deref()
        .map(|s| normalize_watch(s))
        .filter(|s| !s.is_empty());
    let install_folder = input
        .install_folder
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| derive_install_folder(&exe_path).to_string())
        .clone();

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
        watch_process,
        install_folder,
        auto_record: input.auto_record.unwrap_or(false),
    };

    conn.execute(
        "UPDATE games SET name = ?2, exe_path = ?3, args = ?4, cover_path = ?5,
                    banner_path = ?6, is_favorite = ?7, run_as_admin = ?8, watch_process = ?9, install_folder = ?10,
                    auto_record = ?11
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
            game.watch_process,
            game.install_folder,
            game.auto_record as i64,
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

#[tauri::command]
pub fn open_game_location(id: String, state: State<'_, AppState>) -> Result<(), String> {
    let conn = db::lock_mutex(&state.db)?;
    let (exe_path, install_folder): (String, String) = conn
        .query_row(
            "SELECT exe_path, install_folder FROM games WHERE id = ?1",
            params![id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "That game no longer exists.".to_string())?;
    drop(conn);

    let exe = std::path::Path::new(&exe_path);
    let folder = if install_folder.trim().is_empty() {
        exe.parent()
            .map(|path| path.to_path_buf())
            .unwrap_or_default()
    } else {
        std::path::PathBuf::from(install_folder.trim())
    };

    #[cfg(target_os = "windows")]
    {
        let mut command = Command::new("explorer.exe");
        if exe.is_file() {
            command.arg(format!("/select,{}", exe.display()));
        } else if folder.is_dir() {
            command.arg(&folder);
        } else {
            return Err("The game file and its install folder could not be found.".into());
        }
        command
            .spawn()
            .map_err(|e| format!("Could not open File Explorer: {e}"))?;
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = (&exe, &folder);
        return Err("Opening the file location is only supported on Windows.".into());
    }

    Ok(())
}
