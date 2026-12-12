-- Migration 005: Add launch_effect column to apps table
-- This column stores the launch effect mode for each app (default: 'full')
ALTER TABLE apps ADD COLUMN launch_effect TEXT NOT NULL DEFAULT 'full';