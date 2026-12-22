-- Backend-driven Colosseum Bossfight Arena schema & exercise/quest tags
-- Strictly one-way firewall: Arena tables never modify main competition scores.

-- 1. Lightweight JSON tag arrays on exercises and quests (read-only metadata for Arena)
ALTER TABLE exercises ADD COLUMN tags TEXT NOT NULL DEFAULT '[]';

UPDATE exercises SET tags = '["push","classic"]' WHERE name = 'Push-ups';
UPDATE exercises SET tags = '["push","classic","compound"]' WHERE name = 'Dips';
UPDATE exercises SET tags = '["push","push_variant"]' WHERE name = 'Pike Push-ups';
UPDATE exercises SET tags = '["pull","classic","compound"]' WHERE name = 'Pull-ups';
UPDATE exercises SET tags = '["pull","classic","compound"]' WHERE name = 'Chin-ups';
UPDATE exercises SET tags = '["legs","classic","compound"]' WHERE name = 'Squats';
UPDATE exercises SET tags = '["core"]' WHERE name = 'Knee Raises';
UPDATE exercises SET tags = '["pull","isometric","grip"]' WHERE name = 'Hang (sec)';
UPDATE exercises SET tags = '["push","push_variant","unilateral"]' WHERE name = 'Archer Push-ups';
UPDATE exercises SET tags = '["legs"]' WHERE name = 'Calf Raises';
UPDATE exercises SET tags = '["legs","unilateral"]' WHERE name = 'Cossack Squat';
UPDATE exercises SET tags = '["core"]' WHERE name = 'Leg Raises';
UPDATE exercises SET tags = '["pull","push","compound","heavy"]' WHERE name = 'Muscle-ups';
UPDATE exercises SET tags = '["legs","unilateral","compound","heavy"]' WHERE name = 'Pistol Squat';
UPDATE exercises SET tags = '["push","push_variant"]' WHERE name = 'Pseudo Planch PU';
UPDATE exercises SET tags = '["legs","unilateral"]' WHERE name = 'Single-Leg Bridge';
UPDATE exercises SET tags = '["push","push_variant","heavy"]' WHERE name = 'Wall Handstand PU';
UPDATE exercises SET tags = '["pull","compound"]' WHERE name = 'Wide Inverted Row';

ALTER TABLE quests ADD COLUMN tags TEXT NOT NULL DEFAULT '[]';

UPDATE quests
SET tags = '["form_stretch"]'
WHERE tags = '[]'
  AND (
    LOWER(name) LIKE '%stretch%' OR LOWER(description) LIKE '%stretch%'
    OR LOWER(name) LIKE '%mobility%' OR LOWER(description) LIKE '%mobility%'
    OR LOWER(name) LIKE '%form%' OR LOWER(description) LIKE '%form%'
    OR LOWER(name) LIKE '%posture%' OR LOWER(description) LIKE '%posture%'
    OR LOWER(name) LIKE '%yoga%' OR LOWER(description) LIKE '%yoga%'
    OR LOWER(name) LIKE '%wall y%' OR LOWER(description) LIKE '%wall y%'
    OR LOWER(name) LIKE '%warm%' OR LOWER(description) LIKE '%warm%'
    OR LOWER(name) LIKE '%flexib%' OR LOWER(description) LIKE '%flexib%'
  );

-- 2. Weekly Boss Runs
CREATE TABLE IF NOT EXISTS boss_runs (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  week_key TEXT NOT NULL UNIQUE,
  boss_type TEXT NOT NULL,
  hp INTEGER NOT NULL,
  max_hp INTEGER NOT NULL,
  armor INTEGER NOT NULL,
  max_armor INTEGER NOT NULL,
  team_hp INTEGER NOT NULL,
  team_max_hp INTEGER NOT NULL,
  daily_block INTEGER NOT NULL DEFAULT 0,
  daily_damage_dealt INTEGER NOT NULL DEFAULT 0,
  daily_shield_locked INTEGER NOT NULL DEFAULT 0,
  is_vulnerable_today INTEGER NOT NULL DEFAULT 0,
  is_cursed INTEGER NOT NULL DEFAULT 0,
  phase INTEGER NOT NULL DEFAULT 1,
  current_intent TEXT NOT NULL DEFAULT 'slam',
  aggro_user_id INTEGER REFERENCES athletes(id),
  slayer_user_id INTEGER REFERENCES athletes(id),
  status TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'defeated', 'expired')),
  weekly_card_pool_json TEXT NOT NULL,
  last_turn_processed_date TEXT,
  last_morning_push_date TEXT,
  last_hit_alert_sent_at TEXT,
  started_at TEXT NOT NULL,
  defeated_at TEXT
);

-- 3. Ordered Boss Combat & Card Event Log (used for contribution totals and replays)
CREATE TABLE IF NOT EXISTS boss_events (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  run_id INTEGER NOT NULL REFERENCES boss_runs(id) ON DELETE CASCADE,
  user_id INTEGER REFERENCES athletes(id) ON DELETE SET NULL,
  tournament_date TEXT NOT NULL,
  event_type TEXT NOT NULL,
  damage INTEGER NOT NULL DEFAULT 0,
  block INTEGER NOT NULL DEFAULT 0,
  impact INTEGER NOT NULL DEFAULT 0,
  is_crit INTEGER NOT NULL DEFAULT 0,
  fx_id TEXT NOT NULL DEFAULT 'default_strike',
  metadata_json TEXT NOT NULL DEFAULT '{}',
  created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_boss_events_run_id
  ON boss_events (run_id, id ASC);

CREATE INDEX IF NOT EXISTS idx_boss_events_run_date_user
  ON boss_events (run_id, tournament_date, user_id);

-- 4. Per-Run Secret 2-of-6 Tactical Card Loadouts & Active Buffs
CREATE TABLE IF NOT EXISTS arena_loadouts (
  run_id INTEGER NOT NULL REFERENCES boss_runs(id) ON DELETE CASCADE,
  user_id INTEGER NOT NULL REFERENCES athletes(id) ON DELETE CASCADE,
  card_1 TEXT NOT NULL,
  card_2 TEXT NOT NULL,
  card_1_used_at TEXT,
  card_2_used_at TEXT,
  active_buff_json TEXT NOT NULL DEFAULT '{}',
  PRIMARY KEY (run_id, user_id)
);

-- 5. Strictly Cosmetic Gear, Attack FX & Equipped Title
CREATE TABLE IF NOT EXISTS user_cosmetics (
  user_id INTEGER PRIMARY KEY REFERENCES athletes(id) ON DELETE CASCADE,
  equipped_fx_id TEXT NOT NULL DEFAULT 'default_strike',
  equipped_armor_id TEXT NOT NULL DEFAULT 'squire',
  equipped_weapon_id TEXT NOT NULL DEFAULT 'broadsword',
  equipped_shield_id TEXT NOT NULL DEFAULT 'iron',
  equipped_title_id TEXT,
  unlocked_fx_json TEXT NOT NULL DEFAULT '["default_strike","thunder_strike"]',
  updated_at TEXT NOT NULL
);

-- 6. Weekly Arena Raid Trophies (separate from hall_of_fame_entries CHECK constraint)
CREATE TABLE IF NOT EXISTS arena_hall_of_fame (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  run_id INTEGER NOT NULL REFERENCES boss_runs(id) ON DELETE CASCADE,
  week_key TEXT NOT NULL,
  boss_type TEXT NOT NULL,
  boss_name TEXT NOT NULL,
  title_kind TEXT NOT NULL CHECK (title_kind IN ('mvp', 'slayer', 'shieldwall')),
  athlete_id INTEGER NOT NULL REFERENCES athletes(id) ON DELETE CASCADE,
  score_value INTEGER NOT NULL DEFAULT 0,
  achieved_date TEXT NOT NULL,
  created_at TEXT NOT NULL,
  UNIQUE (run_id, title_kind)
);

CREATE INDEX IF NOT EXISTS idx_arena_hof_athlete
  ON arena_hall_of_fame (athlete_id, achieved_date DESC);
