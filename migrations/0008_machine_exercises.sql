-- Machine exercise categories and Hybrid A2 scoring parameters.

ALTER TABLE scoring_settings ADD COLUMN machine_rep_tier1_max REAL NOT NULL DEFAULT 5.0;
ALTER TABLE scoring_settings ADD COLUMN machine_rep_tier1_pts REAL NOT NULL DEFAULT 3.0;
ALTER TABLE scoring_settings ADD COLUMN machine_rep_tier2_max REAL NOT NULL DEFAULT 15.0;
ALTER TABLE scoring_settings ADD COLUMN machine_rep_tier2_pts REAL NOT NULL DEFAULT 0.8;
ALTER TABLE scoring_settings ADD COLUMN machine_load_slope REAL NOT NULL DEFAULT 0.8;
ALTER TABLE scoring_settings ADD COLUMN machine_load_cap_bw REAL NOT NULL DEFAULT 1.25;

-- SQLite does not support ALTER CHECK, so rebuild exercises with 'machine' allowed in kind.
CREATE TABLE exercises_new (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  name TEXT NOT NULL UNIQUE,
  kind TEXT NOT NULL CHECK (kind IN ('core', 'variation', 'machine')),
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

INSERT INTO exercises_new (
  id, name, kind, base_points_mode, fixed_base_points, base_exercise,
  variation_scaler, secondary_base_exercise, secondary_weight, categories,
  sort_order, is_active
)
SELECT
  id, name, kind, base_points_mode, fixed_base_points, base_exercise,
  variation_scaler, secondary_base_exercise, secondary_weight, categories,
  sort_order, is_active
FROM exercises;

DROP TABLE exercises;
ALTER TABLE exercises_new RENAME TO exercises;

INSERT OR IGNORE INTO exercises (
  name, kind, base_points_mode, fixed_base_points, base_exercise, variation_scaler,
  secondary_base_exercise, secondary_weight, categories, sort_order, is_active
) VALUES
  ('Machine Push', 'machine', 'fixed', 1.0, 'Push-ups', 1.0, NULL, NULL, 'push', 31, 1),
  ('Machine Pull', 'machine', 'fixed', 1.0, 'Pull-ups', 1.0, NULL, NULL, 'pull', 32, 1),
  ('Machine Legs', 'machine', 'fixed', 1.0, 'Squats', 1.0, NULL, NULL, 'legs', 33, 1),
  ('Machine Core', 'machine', 'fixed', 1.0, 'Knee Raises', 1.0, NULL, NULL, 'core', 34, 1);
