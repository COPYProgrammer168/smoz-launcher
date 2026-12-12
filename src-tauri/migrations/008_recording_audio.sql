-- Track whether a recording contains an audio track.
ALTER TABLE recordings ADD COLUMN audio INTEGER NOT NULL DEFAULT 0;
