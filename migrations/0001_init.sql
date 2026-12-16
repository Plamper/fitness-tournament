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

CREATE TABLE IF NOT EXISTS scoring_settings (
  id INTEGER PRIMARY KEY CHECK (id = 1),
  daily_goal_points REAL NOT NULL DEFAULT 500.0,
  added_load_factor REAL NOT NULL DEFAULT 2.0,
  high_rep_min_reps REAL NOT NULL DEFAULT 10.0,
  high_rep_min_max_ratio REAL NOT NULL DEFAULT 0.5,
  high_rep_slope REAL NOT NULL DEFAULT 0.5,
  high_rep_offset REAL NOT NULL DEFAULT 0.05,
  base_points_round_step REAL NOT NULL DEFAULT 0.5,
  challenge_base_points REAL NOT NULL DEFAULT 100.0,
  challenge_step_days INTEGER NOT NULL DEFAULT 10,
  challenge_step_points REAL NOT NULL DEFAULT 50.0,
  daily_variable_quests_count INTEGER NOT NULL DEFAULT 4,
  updated_at TEXT NOT NULL DEFAULT '2026-01-01T00:00:00Z'
);

INSERT OR IGNORE INTO scoring_settings (
  id,
  daily_goal_points,
  added_load_factor,
  high_rep_min_reps,
  high_rep_min_max_ratio,
  high_rep_slope,
  high_rep_offset,
  base_points_round_step,
  challenge_base_points,
  challenge_step_days,
  challenge_step_points,
  daily_variable_quests_count,
  updated_at
) VALUES (1, 500.0, 2.0, 10.0, 0.5, 0.5, 0.05, 0.5, 100.0, 10, 50.0, 4, '2026-01-01T00:00:00Z');

CREATE TABLE IF NOT EXISTS exercises (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  name TEXT NOT NULL UNIQUE,
  kind TEXT NOT NULL CHECK (kind IN ('core', 'variation')),
  base_points_mode TEXT NOT NULL DEFAULT 'dynamic' CHECK (base_points_mode IN ('fixed', 'dynamic')),
  fixed_base_points REAL,
  base_exercise TEXT,
  variation_scaler REAL NOT NULL DEFAULT 1.0,
  secondary_base_exercise TEXT,
  secondary_weight REAL,
  categories TEXT NOT NULL DEFAULT '',
  sort_order INTEGER NOT NULL DEFAULT 0,
  is_active INTEGER NOT NULL DEFAULT 1
);

INSERT OR IGNORE INTO exercises (
  name, kind, base_points_mode, fixed_base_points, base_exercise, variation_scaler,
  secondary_base_exercise, secondary_weight, categories, sort_order, is_active
) VALUES
  ('Push-ups', 'core', 'dynamic', NULL, NULL, 1.0, NULL, NULL, 'push', 1, 1),
  ('Dips', 'core', 'fixed', 9.5, NULL, 1.0, NULL, NULL, 'push', 2, 1),
  ('Pike Push-ups', 'core', 'fixed', 9.0, NULL, 1.0, NULL, NULL, 'push', 3, 1),
  ('Pull-ups', 'core', 'dynamic', NULL, NULL, 1.0, NULL, NULL, 'pull', 4, 1),
  ('Chin-ups', 'core', 'fixed', 8.0, NULL, 1.0, NULL, NULL, 'pull', 5, 1),
  ('Squats', 'core', 'dynamic', NULL, NULL, 1.0, NULL, NULL, 'legs', 6, 1),
  ('Knee Raises', 'core', 'dynamic', NULL, NULL, 1.0, NULL, NULL, 'core', 7, 1),
  ('Hang (sec)', 'core', 'dynamic', NULL, NULL, 1.0, NULL, NULL, 'pull', 8, 1),
  ('Archer Push-ups', 'variation', 'dynamic', NULL, 'Push-ups', 3.0, NULL, NULL, 'push', 11, 1),
  ('Calf Raises', 'variation', 'dynamic', NULL, 'Squats', 0.4, NULL, NULL, 'legs', 12, 1),
  ('Cossack Squat', 'variation', 'dynamic', NULL, 'Squats', 1.5, NULL, NULL, 'legs', 13, 1),
  ('Leg Raises', 'variation', 'dynamic', NULL, 'Knee Raises', 2.2, NULL, NULL, 'core', 14, 1),
  ('Muscle-ups', 'variation', 'dynamic', NULL, 'Pull-ups', 2.0, 'Dips', 1.0, 'pull,push', 15, 1),
  ('Pistol Squat', 'variation', 'dynamic', NULL, 'Squats', 7.0, NULL, NULL, 'legs', 16, 1),
  ('Pseudo Planch PU', 'variation', 'dynamic', NULL, 'Push-ups', 3.0, NULL, NULL, 'push', 17, 1),
  ('Single-Leg Bridge', 'variation', 'dynamic', NULL, 'Squats', 2.0, NULL, NULL, 'legs', 18, 1),
  ('Wall Handstand PU', 'variation', 'dynamic', NULL, 'Pike Push-ups', 3.0, NULL, NULL, 'push', 19, 1),
  ('Wide Inverted Row', 'variation', 'dynamic', NULL, 'Pull-ups', 1.0, NULL, NULL, 'pull', 20, 1);

CREATE TABLE IF NOT EXISTS scoring_modifiers (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  name TEXT NOT NULL UNIQUE,
  multiplier REAL NOT NULL DEFAULT 1.0,
  standalone_difficulty_cap REAL,
  sort_order INTEGER NOT NULL DEFAULT 0,
  is_active INTEGER NOT NULL DEFAULT 1
);

INSERT OR IGNORE INTO scoring_modifiers (
  name, multiplier, standalone_difficulty_cap, sort_order, is_active
) VALUES
  ('Standard', 1.0, NULL, 1, 1),
  ('Explosive', 2.0, NULL, 2, 1),
  ('Rings', 2.0, NULL, 3, 1),
  ('Assisted Unilat', 3.0, NULL, 4, 1),
  ('Unilateral', 7.0, 3.0, 5, 1);
