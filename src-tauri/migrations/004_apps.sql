-- Work applications: simple launcher shortcuts, separate from the game library
CREATE TABLE IF NOT EXISTS apps (
    id            TEXT PRIMARY KEY NOT NULL,
    name          TEXT NOT NULL,
    exe_path      TEXT NOT NULL,
    args          TEXT NOT NULL DEFAULT '',
    icon_path     TEXT,
    added_at      TEXT NOT NULL,
    last_launched TEXT,
    launch_effect TEXT NOT NULL DEFAULT 'full'
);

CREATE INDEX IF NOT EXISTS idx_apps_added_at ON apps(added_at);
