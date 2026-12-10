use rusqlite::{params, OptionalExtension, Row};
use tauri::State;

use crate::commands::games::map_game;
use crate::db;
use crate::db::models::{Collection, CollectionInput, Game};
use crate::state::AppState;

const COLUMNS: &str = "id, name, description, created_at";

fn map_collection(row: &Row<'_>) -> rusqlite::Result<Collection> {
    Ok(Collection {
        id: row.get("id")?,
        name: row.get("name")?,
        description: row.get("description")?,
        created_at: row.get("created_at")?,
    })
}

#[tauri::command]
pub fn list_collections(state: State<'_, AppState>) -> Result<Vec<Collection>, String> {
    let conn = db::lock_mutex(&state.db)?;
    let mut stmt = conn
        .prepare(&format!(
            "SELECT {COLUMNS} FROM collections ORDER BY created_at DESC"
        ))
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], map_collection)
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_collection(
    id: String,
    state: State<'_, AppState>,
) -> Result<Option<Collection>, String> {
    let conn = db::lock_mutex(&state.db)?;
    conn.query_row(
        &format!("SELECT {COLUMNS} FROM collections WHERE id = ?1"),
        params![id],
        map_collection,
    )
    .optional()
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn create_collection(
    input: CollectionInput,
    state: State<'_, AppState>,
) -> Result<Collection, String> {
    let name = input.name.trim().to_string();
    if name.is_empty() {
        return Err("collection name is required".into());
    }

    let collection = Collection {
        id: db::new_id(),
        name,
        description: input.description.unwrap_or_default(),
        created_at: db::now(),
    };

    let conn = db::lock_mutex(&state.db)?;
    conn.execute(
        "INSERT INTO collections (id, name, description, created_at) VALUES (?1, ?2, ?3, ?4)",
        params![
            collection.id,
            collection.name,
            collection.description,
            collection.created_at,
        ],
    )
    .map_err(|e| e.to_string())?;

    Ok(collection)
}

#[tauri::command]
pub fn update_collection(
    id: String,
    input: CollectionInput,
    state: State<'_, AppState>,
) -> Result<Collection, String> {
    let name = input.name.trim().to_string();
    if name.is_empty() {
        return Err("collection name is required".into());
    }
    let description = input.description.unwrap_or_default();

    let conn = db::lock_mutex(&state.db)?;
    let changed = conn
        .execute(
            "UPDATE collections SET name = ?2, description = ?3 WHERE id = ?1",
            params![id, name, description],
        )
        .map_err(|e| e.to_string())?;
    if changed == 0 {
        return Err("collection not found".into());
    }

    Ok(Collection {
        id: id.clone(),
        name,
        description,
        created_at: conn
            .query_row(
                "SELECT created_at FROM collections WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?,
    })
}

#[tauri::command]
pub fn delete_collection(id: String, state: State<'_, AppState>) -> Result<(), String> {
    let conn = db::lock_mutex(&state.db)?;
    conn.execute("DELETE FROM collections WHERE id = ?1", params![id])
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub fn add_game_to_collection(
    game_id: String,
    collection_id: String,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let conn = db::lock_mutex(&state.db)?;
    conn.execute(
        "INSERT OR IGNORE INTO game_collections (game_id, collection_id, added_at) VALUES (?1, ?2, ?3)",
        params![game_id, collection_id, db::now()],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub fn remove_game_from_collection(
    game_id: String,
    collection_id: String,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let conn = db::lock_mutex(&state.db)?;
    conn.execute(
        "DELETE FROM game_collections WHERE game_id = ?1 AND collection_id = ?2",
        params![game_id, collection_id],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub fn games_in_collection(
    collection_id: String,
    state: State<'_, AppState>,
) -> Result<Vec<Game>, String> {
    let conn = db::lock_mutex(&state.db)?;
    let mut stmt = conn
        .prepare(
            "SELECT g.id, g.name, g.exe_path, g.args, g.cover_path, g.banner_path,
                    g.is_favorite, g.run_as_admin, g.added_at, g.last_played
             FROM games g
             JOIN game_collections gc ON gc.game_id = g.id
             WHERE gc.collection_id = ?1
             ORDER BY gc.added_at DESC",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![collection_id], map_game)
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn collections_for_game(
    game_id: String,
    state: State<'_, AppState>,
) -> Result<Vec<Collection>, String> {
    let conn = db::lock_mutex(&state.db)?;
    let mut stmt = conn
        .prepare(
            "SELECT c.id, c.name, c.description, c.created_at
             FROM collections c
             JOIN game_collections gc ON gc.collection_id = c.id
             WHERE gc.game_id = ?1
             ORDER BY gc.added_at DESC",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![game_id], map_collection)
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())
}
