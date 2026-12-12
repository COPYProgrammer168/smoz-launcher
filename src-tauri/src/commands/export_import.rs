use std::path::{Path, PathBuf};

use base64::Engine;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, State};

use crate::commands::games::{map_game, COLUMNS as GAME_COLUMNS};
use crate::commands::sessions::{map_session, COLUMNS as SESSION_COLUMNS};
use crate::db;
use crate::db::models::{Collection as CollectionModel, Game, Session};
use crate::state::AppState;

const BACKUP_FORMAT: &str = "smoz-backup";
const BACKUP_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BackupLink {
    game_id: String,
    collection_id: String,
    added_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BackupImage {
    game_id: String,
    kind: String,
    filename: String,
    data: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BackupFile {
    format: String,
    version: u32,
    exported_at: String,
    games: Vec<Game>,
    collections: Vec<CollectionModel>,
    sessions: Vec<Session>,
    links: Vec<BackupLink>,
    images: Vec<BackupImage>,
}

fn collect_backup(conn: &Connection) -> Result<BackupFile, String> {
    let games = {
        let mut stmt = conn
            .prepare(&format!(
                "SELECT {GAME_COLUMNS} FROM games ORDER BY added_at"
            ))
            .map_err(|e| e.to_string())?;
        let rows = stmt.query_map([], map_game).map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?
    };

    let collections = {
        let mut stmt = conn
            .prepare(
                "SELECT id, name, description, created_at FROM collections ORDER BY created_at",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |row| {
                Ok(CollectionModel {
                    id: row.get("id")?,
                    name: row.get("name")?,
                    description: row.get("description")?,
                    created_at: row.get("created_at")?,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?
    };

    let sessions = {
        let mut stmt = conn
            .prepare(&format!(
                "SELECT {SESSION_COLUMNS} FROM sessions ORDER BY started_at"
            ))
            .map_err(|e| e.to_string())?;
        let rows = stmt.query_map([], map_session).map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?
    };

    let links = {
        let mut stmt = conn
            .prepare("SELECT game_id, collection_id, added_at FROM game_collections")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |row| {
                Ok(BackupLink {
                    game_id: row.get(0)?,
                    collection_id: row.get(1)?,
                    added_at: row.get(2)?,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?
    };

    let mut images = Vec::new();
    for game in &games {
        for (kind, value) in [
            ("cover", game.cover_path.as_deref()),
            ("banner", game.banner_path.as_deref()),
        ] {
            let Some(path) = value else { continue };
            let source = Path::new(path);
            if !source.is_file() {
                continue;
            }
            let bytes =
                std::fs::read(source).map_err(|e| format!("Could not read artwork {path}: {e}"))?;
            let filename = source
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or_else(|| format!("Invalid artwork file name: {path}"))?
                .to_string();
            images.push(BackupImage {
                game_id: game.id.clone(),
                kind: kind.to_string(),
                filename,
                data: base64::engine::general_purpose::STANDARD.encode(bytes),
            });
        }
    }

    Ok(BackupFile {
        format: BACKUP_FORMAT.to_string(),
        version: BACKUP_VERSION,
        exported_at: db::now(),
        games,
        collections,
        sessions,
        links,
        images,
    })
}

fn image_dir(data_dir: &Path, kind: &str) -> PathBuf {
    data_dir.join(if kind == "banner" {
        "banners"
    } else {
        "covers"
    })
}

fn safe_filename(name: &str) -> Result<String, String> {
    Path::new(name)
        .file_name()
        .and_then(|value| value.to_str())
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .ok_or_else(|| format!("Invalid artwork file name in backup: {name}"))
}

fn apply_backup(
    conn: &mut Connection,
    data_dir: &Path,
    backup: &BackupFile,
) -> Result<(usize, usize, usize, usize), String> {
    if backup.format != BACKUP_FORMAT {
        return Err("That file is not a SMOZ Launcher backup.".into());
    }
    if backup.version > BACKUP_VERSION {
        return Err("This backup was made by a newer version of SMOZ Launcher.".into());
    }

    let tx = conn.transaction().map_err(|e| e.to_string())?;

    for game in &backup.games {
        tx.execute(
            "INSERT INTO games (id, name, exe_path, args, cover_path, banner_path, is_favorite, run_as_admin, added_at, last_played, watch_process, install_folder, auto_record)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                exe_path = excluded.exe_path,
                args = excluded.args,
                cover_path = COALESCE(excluded.cover_path, games.cover_path),
                banner_path = COALESCE(excluded.banner_path, games.banner_path),
                is_favorite = excluded.is_favorite,
                run_as_admin = excluded.run_as_admin,
                added_at = excluded.added_at,
                last_played = COALESCE(excluded.last_played, games.last_played),
                watch_process = excluded.watch_process,
                install_folder = excluded.install_folder,
                auto_record = excluded.auto_record",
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
        .map_err(|e| format!("Could not restore game {}: {e}", game.name))?;
    }

    for collection in &backup.collections {
        tx.execute(
            "INSERT INTO collections (id, name, description, created_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                description = excluded.description",
            params![
                collection.id,
                collection.name,
                collection.description,
                collection.created_at
            ],
        )
        .map_err(|e| format!("Could not restore collection {}: {e}", collection.name))?;
    }

    for session in &backup.sessions {
        tx.execute(
            "INSERT INTO sessions (id, game_id, started_at, ended_at, duration_seconds, heartbeat_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(id) DO UPDATE SET
                ended_at = excluded.ended_at,
                duration_seconds = excluded.duration_seconds,
                heartbeat_at = excluded.heartbeat_at",
            params![
                session.id,
                session.game_id,
                session.started_at,
                session.ended_at,
                session.duration_seconds,
                session.heartbeat_at
            ],
        )
        .map_err(|e| format!("Could not restore session {}: {e}", session.id))?;
    }

    for link in &backup.links {
        tx.execute(
            "INSERT INTO game_collections (game_id, collection_id, added_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(game_id, collection_id) DO UPDATE SET added_at = excluded.added_at",
            params![link.game_id, link.collection_id, link.added_at],
        )
        .map_err(|e| format!("Could not restore collection link: {e}"))?;
    }

    let mut restored_images = 0usize;
    for image in &backup.images {
        if image.kind != "cover" && image.kind != "banner" {
            continue;
        }
        let filename = safe_filename(&image.filename)?;
        let dir = image_dir(data_dir, &image.kind);
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("Could not create artwork folder: {e}"))?;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(image.data.as_bytes())
            .map_err(|e| format!("Invalid artwork in backup: {e}"))?;
        let destination = dir.join(filename);
        std::fs::write(&destination, bytes)
            .map_err(|e| format!("Could not restore artwork: {e}"))?;
        let column = if image.kind == "banner" {
            "banner_path"
        } else {
            "cover_path"
        };
        tx.execute(
            &format!("UPDATE games SET {column} = ?2 WHERE id = ?1"),
            params![image.game_id, destination.to_string_lossy().into_owned()],
        )
        .map_err(|e| format!("Could not link restored artwork: {e}"))?;
        restored_images += 1;
    }

    tx.commit().map_err(|e| e.to_string())?;

    Ok((
        backup.games.len(),
        backup.collections.len(),
        backup.sessions.len(),
        restored_images,
    ))
}

#[tauri::command]
pub fn export_backup(path: String, state: State<'_, AppState>) -> Result<String, String> {
    let destination = Path::new(path.trim());
    if destination.as_os_str().is_empty() {
        return Err("Choose where to save the backup.".into());
    }
    if let Some(parent) = destination.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Could not create the backup folder: {e}"))?;
    }

    let conn = db::lock_mutex(&state.db)?;
    let backup = collect_backup(&conn)?;
    let json = serde_json::to_string_pretty(&backup)
        .map_err(|e| format!("Could not build the backup: {e}"))?;
    std::fs::write(destination, json).map_err(|e| format!("Could not write the backup: {e}"))?;

    Ok(format!(
        "Backup saved with {} games, {} collections, {} sessions and {} artwork files.",
        backup.games.len(),
        backup.collections.len(),
        backup.sessions.len(),
        backup.images.len()
    ))
}

#[tauri::command]
pub fn import_backup(
    path: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<String, String> {
    let raw = std::fs::read_to_string(path.trim())
        .map_err(|e| format!("Could not read the backup: {e}"))?;
    let backup: BackupFile =
        serde_json::from_str(&raw).map_err(|e| format!("Invalid backup file: {e}"))?;

    let data_dir = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("Could not find the app data folder: {e}"))?;
    std::fs::create_dir_all(&data_dir).map_err(|e| e.to_string())?;

    let mut conn = db::lock_mutex(&state.db)?;
    let (games, collections, sessions, images) = apply_backup(&mut conn, &data_dir, &backup)?;

    Ok(format!(
        "Restored {games} games, {collections} collections, {sessions} sessions and {images} artwork files."
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{migrations, now};
    use base64::Engine;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("smoz-test-{name}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn backup_roundtrip_preserves_rows_and_images() {
        let dir = temp_dir("backup");
        let mut conn = Connection::open_in_memory().unwrap();
        migrations::run(&mut conn).unwrap();

        let cover = dir.join("cover.png");
        std::fs::write(&cover, b"image-bytes").unwrap();

        conn.execute(
            "INSERT INTO games (id, name, exe_path, args, cover_path, is_favorite, added_at, watch_process, install_folder)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                "game-1",
                "Test Game",
                "C:/test.exe",
                "--windowed",
                cover.to_string_lossy().into_owned(),
                1,
                now(),
                "test.exe",
                "C:/Games/Test"
            ],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO sessions (id, game_id, started_at, ended_at, duration_seconds) VALUES (?1, ?2, ?3, ?4, ?5)",
            params!["session-1", "game-1", now(), now(), 120],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO collections (id, name, description, created_at) VALUES (?1, ?2, ?3, ?4)",
            params!["collection-1", "Favorites", "Fun", now()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO game_collections (game_id, collection_id, added_at) VALUES (?1, ?2, ?3)",
            params!["game-1", "collection-1", now()],
        )
        .unwrap();

        let backup = collect_backup(&conn).unwrap();
        assert_eq!(backup.games.len(), 1);
        assert_eq!(backup.sessions.len(), 1);
        assert_eq!(backup.images.len(), 1);
        assert_eq!(
            base64::engine::general_purpose::STANDARD
                .decode(&backup.images[0].data)
                .unwrap(),
            b"image-bytes"
        );

        let restore_dir = temp_dir("restore");
        let mut restored = Connection::open_in_memory().unwrap();
        migrations::run(&mut restored).unwrap();
        let (games, collections, sessions, images) =
            apply_backup(&mut restored, &restore_dir, &backup).unwrap();

        assert_eq!((games, collections, sessions, images), (1, 1, 1, 1));
        let count: i64 = restored
            .query_row("SELECT COUNT(*) FROM game_collections", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(count, 1);
        let restored_cover: String = restored
            .query_row(
                "SELECT cover_path FROM games WHERE id = 'game-1'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert!(restored_cover.starts_with(&restore_dir.to_string_lossy().to_string()));
        assert_eq!(std::fs::read(&restored_cover).unwrap(), b"image-bytes");

        let _ = std::fs::remove_dir_all(dir);
        let _ = std::fs::remove_dir_all(restore_dir);
    }
}
