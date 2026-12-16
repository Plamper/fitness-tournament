-- Fitness Tournament D1 Schema (SQLite)

CREATE TABLE IF NOT EXISTS athletes (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  display_name TEXT NOT NULL UNIQUE,
  kanidm_sub TEXT UNIQUE,
  kanidm_username TEXT UNIQUE,
  is_active INTEGER NOT NULL DEFAULT 1,
  wins INTEGER NOT NULL DEFAULT 0,
  daily_goals_met INTEGER NOT NULL DEFAULT 0,
  current_streak INTEGER NOT NULL DEFAULT 0,
  created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS athlete_maxes (
  athlete_id INTEGER NOT NULL REFERENCES athletes(id) ON DELETE CASCADE,
  exercise TEXT NOT NULL,
  max_reps REAL,
  updated_at TEXT NOT NULL,
  PRIMARY KEY (athlete_id, exercise)
);

CREATE TABLE IF NOT EXISTS max_logs (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  athlete_id INTEGER NOT NULL REFERENCES athletes(id) ON DELETE CASCADE,
  exercise TEXT NOT NULL,
  max_reps REAL NOT NULL,
  logged_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_max_logs_athlete_date
  ON max_logs (athlete_id, logged_at DESC);

CREATE TABLE IF NOT EXISTS activity_logs (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  logged_at TEXT NOT NULL,
  tournament_date TEXT NOT NULL,
  athlete_id INTEGER NOT NULL REFERENCES athletes(id) ON DELETE CASCADE,
  entry_type TEXT NOT NULL CHECK (entry_type IN ('exercise', 'quest', 'challenge')),
  item_name TEXT NOT NULL,
  reps REAL NOT NULL,
  modifiers TEXT NOT NULL DEFAULT 'Standard',
  added_load_pct REAL NOT NULL DEFAULT 0,
  effective_reps REAL NOT NULL,
  created_by_sub TEXT,
  deleted_at TEXT
);

CREATE INDEX IF NOT EXISTS idx_activity_logs_date_active
  ON activity_logs (tournament_date, deleted_at);

CREATE INDEX IF NOT EXISTS idx_activity_logs_athlete_date
  ON activity_logs (athlete_id, tournament_date, deleted_at);

CREATE INDEX IF NOT EXISTS idx_activity_logs_logged_at
  ON activity_logs (logged_at DESC);

CREATE TABLE IF NOT EXISTS quests (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  name TEXT NOT NULL UNIQUE,
  description TEXT NOT NULL,
  points INTEGER NOT NULL,
  guide_url TEXT,
  quest_type TEXT NOT NULL CHECK (quest_type IN ('fixed', 'variable')),
  repeatable INTEGER NOT NULL DEFAULT 0,
  sort_order INTEGER NOT NULL DEFAULT 0,
  is_active INTEGER NOT NULL DEFAULT 1
);

CREATE TABLE IF NOT EXISTS challenges (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  slug TEXT NOT NULL UNIQUE,
  name TEXT NOT NULL,
  description TEXT NOT NULL,
  is_active INTEGER NOT NULL DEFAULT 1
);

CREATE TABLE IF NOT EXISTS challenge_progress (
  challenge_id INTEGER NOT NULL REFERENCES challenges(id) ON DELETE CASCADE,
  athlete_id INTEGER NOT NULL REFERENCES athletes(id) ON DELETE CASCADE,
  current_day INTEGER NOT NULL DEFAULT 0,
  last_logged_date TEXT,
  PRIMARY KEY (challenge_id, athlete_id)
);

CREATE TABLE IF NOT EXISTS hall_of_fame_entries (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  category TEXT NOT NULL CHECK (category IN ('challenge', 'skill')),
  title TEXT NOT NULL,
  athlete_id INTEGER NOT NULL REFERENCES athletes(id) ON DELETE CASCADE,
  achieved_date TEXT NOT NULL,
  result_text TEXT NOT NULL,
  created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS daily_rollovers (
  tournament_date TEXT PRIMARY KEY,
  winner_athlete_ids TEXT NOT NULL,
  winner_points REAL NOT NULL,
  scores_snapshot_json TEXT NOT NULL,
  processed_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS sessions (
  id_hash TEXT PRIMARY KEY,
  kanidm_sub TEXT NOT NULL,
  kanidm_username TEXT NOT NULL,
  display_name TEXT NOT NULL,
  groups_json TEXT NOT NULL,
  expires_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_sessions_expires_at
  ON sessions (expires_at);
