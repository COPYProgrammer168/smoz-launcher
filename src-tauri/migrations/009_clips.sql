-- Instant-replay clips saved from the rolling buffer.
CREATE TABLE IF NOT EXISTS clips (
    id                 TEXT PRIMARY KEY NOT NULL,
    game_id            TEXT REFERENCES games(id) ON DELETE SET NULL,
    session_id         TEXT,
    path               TEXT NOT NULL,
    thumb_path         TEXT,
    duration_s         REAL NOT NULL DEFAULT 0,
    size_bytes         INTEGER NOT NULL DEFAULT 0,
    offset_in_session_s INTEGER NOT NULL DEFAULT 0,
    favorite           INTEGER NOT NULL DEFAULT 0,
    created_at         TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_clips_created_at ON clips(created_at DESC);
CREATE INDEX IF NOT EXISTS idx_clips_game_id ON clips(game_id);
