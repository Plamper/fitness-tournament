-- Customizable rotating Web Push notification copy (title + body templates per kind).
CREATE TABLE IF NOT EXISTS push_notification_templates (
  kind TEXT PRIMARY KEY,
  variants_json TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
