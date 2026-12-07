use chrono::Utc;
use rusqlite::{params, Connection};

const MIGRATIONS: &[&str] = &[
    include_str!("../../migrations/001_init.sql"),
    include_str!("../../migrations/002_playtime.sql"),
    include_str!("../../migrations/003_session_tracking.sql"),
];

pub fn run(conn: &mut Connection) -> Result<(), String> {
    conn.execute_batch(
        "PRAGMA foreign_keys = ON;
         CREATE TABLE IF NOT EXISTS schema_migrations (
             version INTEGER PRIMARY KEY,
             applied_at TEXT NOT NULL
         );",
    )
    .map_err(|e| format!("failed to initialize migration table: {e}"))?;

    let current: i64 = conn
        .query_row(
            "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
            [],
            |row| row.get(0),
        )
        .map_err(|e| format!("failed to read migration version: {e}"))?;

    for (index, sql) in MIGRATIONS.iter().enumerate() {
        let version = (index + 1) as i64;
        if version <= current {
            continue;
        }

        let tx = conn
            .transaction()
            .map_err(|e| format!("failed to start migration {version}: {e}"))?;
        tx.execute_batch(sql)
            .map_err(|e| format!("migration {version} failed: {e}"))?;
        tx.execute(
            "INSERT INTO schema_migrations (version, applied_at) VALUES (?1, ?2)",
            params![version, Utc::now().to_rfc3339()],
        )
        .map_err(|e| format!("failed to record migration {version}: {e}"))?;
        tx.commit()
            .map_err(|e| format!("failed to commit migration {version}: {e}"))?;
    }

    Ok(())
}
