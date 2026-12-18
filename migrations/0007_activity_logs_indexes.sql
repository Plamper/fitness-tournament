-- Support O(1) per-exercise EXISTS lookups on /admin/scoring and indexed exercise renames
-- without scanning all rows of activity_logs.

CREATE INDEX IF NOT EXISTS idx_activity_logs_type_item
  ON activity_logs (entry_type, item_name);
