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
        assert_eq!(version, 11);

        let has_launch_effect: bool = conn
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info('apps') WHERE name = 'launch_effect'",
                [],
                |row| row.get::<_, i64>(0).map(|count| count > 0),
            )
            .unwrap();
        assert!(has_launch_effect);

        let has_total_seconds: bool = conn
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info('apps') WHERE name = 'total_seconds'",
                [],
                |row| row.get::<_, i64>(0).map(|count| count > 0),
            )
            .unwrap();
        assert!(has_total_seconds);
    }

    #[test]
    fn migration_005_repairs_legacy_apps_table() {
        let mut conn = Connection::open_in_memory().unwrap();
        // Simulate a database created before launch_effect was added to migration 004.
        conn.execute_batch(
            "CREATE TABLE schema_migrations (
                 version INTEGER PRIMARY KEY,
                 applied_at TEXT NOT NULL
             );
             INSERT INTO schema_migrations (version, applied_at)
                 VALUES (1, 'legacy'), (2, 'legacy'), (3, 'legacy'), (4, 'legacy');
             CREATE TABLE apps (
                 id            TEXT PRIMARY KEY NOT NULL,
                 name          TEXT NOT NULL,
                 exe_path      TEXT NOT NULL,
                 args          TEXT NOT NULL DEFAULT '',
                 icon_path     TEXT,
                 added_at      TEXT NOT NULL,
                 last_launched TEXT
             );",
        )
        .unwrap();

        migrations::run(&mut conn).unwrap();

        let version: i64 = conn
            .query_row(
                "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(version, 11);

        let has_launch_effect: bool = conn
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info('apps') WHERE name = 'launch_effect'",
                [],
                |row| row.get::<_, i64>(0).map(|count| count > 0),
            )
            .unwrap();
        assert!(has_launch_effect);

        let has_total_seconds: bool = conn
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info('apps') WHERE name = 'total_seconds'",
                [],
                |row| row.get::<_, i64>(0).map(|count| count > 0),
            )
            .unwrap();
        assert!(has_total_seconds);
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
