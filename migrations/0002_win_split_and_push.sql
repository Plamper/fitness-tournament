-- Split 21:30 Daily Win settlement from Midnight Streak rollover,
-- and store browser Web Push subscriptions per athlete.

ALTER TABLE daily_rollovers ADD COLUMN win_processed_at TEXT;
ALTER TABLE daily_rollovers ADD COLUMN streak_processed_at TEXT;
ALTER TABLE daily_rollovers ADD COLUMN win_scores_snapshot_json TEXT;

-- Historical rollovers settled both daily wins and streaks together.
UPDATE daily_rollovers
SET win_processed_at = processed_at,
    streak_processed_at = processed_at
WHERE win_processed_at IS NULL AND streak_processed_at IS NULL;

CREATE TABLE IF NOT EXISTS push_subscriptions (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  athlete_id INTEGER NOT NULL REFERENCES athletes(id) ON DELETE CASCADE,
  endpoint TEXT NOT NULL UNIQUE,
  p256dh TEXT NOT NULL,
  auth TEXT NOT NULL,
  user_agent TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_push_subscriptions_athlete
  ON push_subscriptions (athlete_id);
