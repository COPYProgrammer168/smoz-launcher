-- Session/launcher tracking: watch-process name + install folder per game.
-- NOTE: sessions.heartbeat_at already exists from 002_playtime.sql on real DBs.
-- For a fresh DB, 002_playtime.sql adds it: ALTER TABLE sessions ADD COLUMN heartbeat_at TEXT.
-- So we must NOT reference heartbeat_at here unconditionally.
ALTER TABLE games ADD COLUMN watch_process TEXT;
ALTER TABLE games ADD COLUMN install_folder TEXT NOT NULL DEFAULT '';
