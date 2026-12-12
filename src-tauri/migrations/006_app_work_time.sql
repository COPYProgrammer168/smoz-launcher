-- Work time tracking for apps
ALTER TABLE apps ADD COLUMN total_seconds INTEGER NOT NULL DEFAULT 0;

CREATE TABLE IF NOT EXISTS app_sessions (
    id               TEXT PRIMARY KEY NOT NULL,
    app_id           TEXT NOT NULL REFERENCES apps(id) ON DELETE CASCADE,
    started_at       TEXT NOT NULL,
    heartbeat_at     TEXT NOT NULL,
    ended_at         TEXT,
    duration_seconds INTEGER NOT NULL DEFAULT 0
);

CREATE INDEX IF NOT EXISTS idx_app_sessions_app ON app_sessions(app_id, started_at);
CREATE INDEX IF NOT EXISTS idx_app_sessions_open ON app_sessions(app_id) WHERE ended_at IS NULL;
