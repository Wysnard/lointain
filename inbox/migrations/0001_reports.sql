-- One row per report. Nothing about the sender's connection is kept.
CREATE TABLE reports (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
  kind TEXT NOT NULL,
  note TEXT NOT NULL,
  email TEXT NOT NULL,
  text TEXT NOT NULL,
  handled_at TEXT,
  outcome TEXT
);
CREATE INDEX reports_at ON reports (at);
