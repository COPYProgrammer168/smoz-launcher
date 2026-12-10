pub mod migrations;
pub mod models;

use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use chrono::Utc;
use rusqlite::Connection;
pub fn open(path: impl AsRef<Path>) -> Result<Connection, String> {
    let mut conn = Connection::open(path).map_err(|e| format!("failed to open database: {e}"))?;
    migrations::run(&mut conn)?;
    Ok(conn)
}

pub fn lock_mutex(conn: &Mutex<Connection>) -> Result<MutexGuard<'_, Connection>, String> {
    conn.lock()
        .map_err(|_| "database lock poisoned".to_string())
}

pub fn now() -> String {
    Utc::now().to_rfc3339()
}

pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::params;

    #[test]
    fn migrations_create_schema_and_are_idempotent() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrations::run(&mut conn).unwrap();
        migrations::run(&mut conn).unwrap();

        let version: i64 = conn
            .query_row(
                "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(version, 3);
    }

    #[test]
    fn game_and_session_roundtrip() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrations::run(&mut conn).unwrap();

        conn.execute(
            "INSERT INTO games (id, name, exe_path, added_at) VALUES (?1, ?2, ?3, ?4)",
            params!["game-1", "Test Game", "C:/test.exe", now()],
        )
        .unwrap();

        conn.execute(
            "INSERT INTO sessions (id, game_id, started_at) VALUES (?1, ?2, ?3)",
            params!["session-1", "game-1", now()],
        )
        .unwrap();

        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sessions WHERE game_id = ?1",
                params!["game-1"],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(count, 1);
    }
}
