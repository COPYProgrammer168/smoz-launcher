use serde::{Deserialize, Serialize};
use tauri::AppHandle;
use tauri::State;

use crate::commands::db::get_connection;
use crate::state::AppState;

#[derive(Debug, Serialize, Deserialize)]
struct ExportedData {
  games: Vec<crate::commands::games::Game>,
  collections: Vec<crate::commands::collections::Collection>,
  sessions: Vec<crate::commands::sessions::Session>,
}

#[tauri::command]
pub async fn export_data() -> Result<String, String> {
  let state = tauri::async move {
    let conn = get_connection().await?;
    let games = crate::commands::games::list_games(&conn).await?;
    let collections = crate::commands::collections::list_collections(&conn).await?;
    let sessions = crate::commands::sessions::list_sessions(&conn, None).await?;
    Ok(ExportedData { games, collections, sessions })
  }
  .await?;

  Ok(serde_json::to_string(&exported_data)?)
}

#[tauri::command]
pub async fn import_data(data: String) -> Result<String, String> {
  let parsed: ExportedData = serde_json::from_str(&data)
    .map_err(|e| format!("Invalid data format: {e}"))?;

  let conn = get_connection().await?;

  // Import games
  for game in parsed.games {
    let exists = crate::commands::games::get_game(&conn, &game.id)
      .await
      .map(|g| g.is_some())
      .unwrap_or(false);
    if !exists {
      crate::commands::games::create_game(&conn, game).await?;
    } else {
      crate::commands::games::update_game(&conn, game.id, game).await?;
    }
  }

  // Import collections
  for collection in parsed.collections {
    let exists = crate::commands::collections::get_collection(&conn, &collection.id)
      .await
      .map(|c| c.is_some())
      .unwrap_or(false);
    if !exists {
      crate::commands::collections::create_collection(&conn, collection).await?;
    } else {
      crate::commands::collections::update_collection(&conn, collection.id, collection).await?;
    }
  }

  // Import sessions
  for session in parsed.sessions {
    let exists = crate::commands::sessions::get_session(&conn, &session.id)
      .await
      .map(|s| s.is_some())
      .unwrap_or(false);
    if !exists {
      crate::commands::sessions::start_session(&conn, session).await?;
    }
  }

  Ok("Import completed successfully.".into())
}