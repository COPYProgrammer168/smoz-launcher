-- SMOZ Launcher initial schema
CREATE TABLE IF NOT EXISTS games (
    id           TEXT PRIMARY KEY NOT NULL,
    name         TEXT NOT NULL,
    exe_path     TEXT NOT NULL,
    args         TEXT NOT NULL DEFAULT '',
    cover_path   TEXT,
    banner_path  TEXT,
    is_favorite  INTEGER NOT NULL DEFAULT 0 CHECK (is_favorite IN (0, 1)),
    run_as_admin INTEGER NOT NULL DEFAULT 0 CHECK (run_as_admin IN (0, 1)),
    added_at     TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS sessions (
    id               TEXT PRIMARY KEY NOT NULL,
    game_id          TEXT NOT NULL REFERENCES games(id) ON DELETE CASCADE,
    started_at       TEXT NOT NULL,
    ended_at         TEXT,
    duration_seconds INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS collections (
    id          TEXT PRIMARY KEY NOT NULL,
    name        TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    created_at  TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS game_collections (
    game_id       TEXT NOT NULL REFERENCES games(id) ON DELETE CASCADE,
    collection_id TEXT NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
    added_at      TEXT NOT NULL,
    PRIMARY KEY (game_id, collection_id)
);

CREATE INDEX IF NOT EXISTS idx_sessions_game_id ON sessions(game_id);
CREATE INDEX IF NOT EXISTS idx_game_collections_collection ON game_collections(collection_id);
