-- Private per-athlete added-load input preferences (bodyweight & input mode).
-- Kept in a separate table from `athletes` so bodyweight is never surfaced in
-- profiles, leaderboards, admin views, or JSON exports.

CREATE TABLE IF NOT EXISTS athlete_load_prefs (
  athlete_id INTEGER PRIMARY KEY REFERENCES athletes(id) ON DELETE CASCADE,
  bodyweight_kg REAL,
  load_input_mode TEXT NOT NULL DEFAULT 'pct' CHECK (load_input_mode IN ('pct', 'kg')),
  updated_at TEXT NOT NULL
);
