-- Idempotency watermark for the 21:05 Berlin pre-cutoff sniper push.
ALTER TABLE daily_rollovers ADD COLUMN sniper_processed_at TEXT;
