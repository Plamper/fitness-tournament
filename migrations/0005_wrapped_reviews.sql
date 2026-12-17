-- Spotify Wrapped-style tournament review editions and frozen per-athlete snapshots.

CREATE TABLE IF NOT EXISTS wrapped_editions (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  slug TEXT NOT NULL UNIQUE,
  title TEXT NOT NULL,
  subtitle TEXT NOT NULL DEFAULT '',
  period_start TEXT NOT NULL,
  period_end TEXT NOT NULL,
  status TEXT NOT NULL CHECK (status IN ('test', 'live', 'archived')),
  group_payload_json TEXT NOT NULL,
  generated_at TEXT NOT NULL,
  published_at TEXT,
  created_by_sub TEXT
);

CREATE INDEX IF NOT EXISTS idx_wrapped_editions_status_id
  ON wrapped_editions (status, id DESC);

CREATE TABLE IF NOT EXISTS wrapped_snapshots (
  edition_id INTEGER NOT NULL REFERENCES wrapped_editions(id) ON DELETE CASCADE,
  athlete_id INTEGER NOT NULL REFERENCES athletes(id) ON DELETE CASCADE,
  payload_json TEXT NOT NULL,
  PRIMARY KEY (edition_id, athlete_id)
);
