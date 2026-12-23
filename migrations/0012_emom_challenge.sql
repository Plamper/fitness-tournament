-- EMOM challenge session logs; top performance per (athlete_id, exercise, pct)
-- is derived by highest total_points, and soft-deletes keep Undo lossless.
CREATE TABLE IF NOT EXISTS emom_logs (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  athlete_id INTEGER NOT NULL REFERENCES athletes(id) ON DELETE CASCADE,
  tournament_date TEXT NOT NULL,
  logged_at TEXT NOT NULL,
  exercise TEXT NOT NULL,
  pct INTEGER NOT NULL CHECK (pct >= 20 AND pct <= 100 AND pct % 5 = 0),
  target_reps INTEGER NOT NULL CHECK (target_reps >= 1),
  rounds INTEGER NOT NULL CHECK (rounds >= 1),
  scaled_max REAL NOT NULL,
  points_per_round REAL NOT NULL,
  total_points REAL NOT NULL,
  activity_log_id INTEGER REFERENCES activity_logs(id) ON DELETE SET NULL,
  created_by_sub TEXT,
  deleted_at TEXT
);

CREATE INDEX IF NOT EXISTS idx_emom_logs_active_points
  ON emom_logs(deleted_at, total_points DESC, id DESC);
CREATE INDEX IF NOT EXISTS idx_emom_logs_activity_log
  ON emom_logs(activity_log_id);
