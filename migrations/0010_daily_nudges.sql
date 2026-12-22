-- Peer nudges capped at 1 per target athlete per day via PRIMARY KEY.
CREATE TABLE IF NOT EXISTS daily_nudges (
  tournament_date TEXT NOT NULL,
  target_athlete_id INTEGER NOT NULL REFERENCES athletes(id) ON DELETE CASCADE,
  sender_athlete_id INTEGER NOT NULL REFERENCES athletes(id) ON DELETE CASCADE,
  sent_at TEXT NOT NULL,
  PRIMARY KEY (tournament_date, target_athlete_id)
);
