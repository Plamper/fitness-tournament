-- Track retroactive edits/backdated logs (never win-eligible) and edit audit metadata.

ALTER TABLE activity_logs ADD COLUMN is_retroactive INTEGER NOT NULL DEFAULT 0;
ALTER TABLE activity_logs ADD COLUMN updated_at TEXT;
ALTER TABLE activity_logs ADD COLUMN updated_by_sub TEXT;
