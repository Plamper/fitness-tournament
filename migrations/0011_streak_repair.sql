-- Next-day 5000-point streak repair state on athletes.
ALTER TABLE athletes ADD COLUMN repairable_streak INTEGER NOT NULL DEFAULT 0;
ALTER TABLE athletes ADD COLUMN repair_expires_date TEXT;
