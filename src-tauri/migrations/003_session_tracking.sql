-- SMOZ Launcher session tracking migration
-- Adds watch_process and install_folder columns to games table

ALTER TABLE games ADD COLUMN IF NOT EXISTS watch_process TEXT;
ALTER TABLE games ADD COLUMN IF NOT EXISTS install_folder TEXT DEFAULT 'C:\\';

-- Add heartbeat_at to sessions table if not present
-- (We'll add it via a separate column update; if it already exists this will be a no-op)
UPDATE sessions SET heartbeat_at = duration_seconds WHERE heartbeat_at IS NULL;