-- Persist an authoritative, organizer-editable all-time `best_streak` on `athletes`
-- so pre-cutover streaks that were later broken (where `current_streak` is now 0)
-- are preserved accurately across profiles, full-history Wrapped editions, and rollovers.

ALTER TABLE athletes ADD COLUMN best_streak INTEGER NOT NULL DEFAULT 0;

UPDATE athletes
SET best_streak = current_streak
WHERE best_streak < current_streak;

-- Leon's verified pre-cutover streak ran 40 consecutive days from streak start
-- (2026-07-26 through 2026-09-03) before breaking on day 41 (2026-09-04).
UPDATE athletes
SET best_streak = 40
WHERE display_name = 'Leon' AND best_streak < 40;
