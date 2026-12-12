CREATE TABLE IF NOT EXISTS recordings (
    id TEXT PRIMARY KEY,
    game_id TEXT REFERENCES games(id) ON DELETE SET NULL,
    path TEXT NOT NULL,
    mode TEXT NOT NULL,
    auto INTEGER NOT NULL DEFAULT 0,
    duration_seconds INTEGER NOT NULL DEFAULT 0,
    size_bytes INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_recordings_created_at ON recordings(created_at DESC);
