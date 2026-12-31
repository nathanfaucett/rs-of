CREATE TABLE logs (
  id UUID PRIMARY KEY,
  name TEXT NOT NULL,
  time_zone TEXT NOT NULL,
  grouping TEXT NOT NULL DEFAULT 'day',
  first_weekday INTEGER NOT NULL DEFAULT 1,
  schedule TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
CREATE TABLE fields (
  id UUID PRIMARY KEY,
  log_id UUID NOT NULL,
  kind TEXT NOT NULL,
  label TEXT NOT NULL,
  help_text TEXT NOT NULL DEFAULT '',
  required INTEGER NOT NULL DEFAULT 0,
  ord INTEGER NOT NULL DEFAULT 0,
  archived INTEGER NOT NULL DEFAULT 0,
  config TEXT NOT NULL,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
CREATE INDEX idx_fields_log ON fields(log_id);
CREATE TABLE entries (
  id UUID PRIMARY KEY,
  log_id UUID NOT NULL,
  occurred_at TEXT NOT NULL,
  values TEXT NOT NULL,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
CREATE INDEX idx_entries_log ON entries(log_id, occurred_at);
CREATE TABLE summaries (
  id UUID PRIMARY KEY,
  log_id UUID NOT NULL,
  occurred_at TEXT NOT NULL,
  text TEXT NOT NULL,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
CREATE INDEX idx_summaries_log ON summaries(log_id, occurred_at);
CREATE TABLE attachments (
  id TEXT PRIMARY KEY,
  log_id UUID NOT NULL,
  entry_id UUID,
  field_id UUID NOT NULL,
  path TEXT NOT NULL UNIQUE,
  media_type TEXT NOT NULL,
  size_bytes INTEGER NOT NULL,
  width INTEGER,
  height INTEGER,
  caption TEXT,
  created_at TEXT NOT NULL
);
CREATE INDEX idx_attachments_log ON attachments(log_id);
CREATE INDEX idx_attachments_entry ON attachments(entry_id);
CREATE TABLE attachment_deletion_intents (
  id TEXT PRIMARY KEY,
  path TEXT NOT NULL
);
