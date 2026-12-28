-- What the AI found when asked to look over a time that has passed, and what was done with it.
CREATE TABLE checkups (
  id INTEGER PRIMARY KEY AUTOINCREMENT, started_at INTEGER NOT NULL, finished_at INTEGER, from_at INTEGER NOT NULL, to_at INTEGER NOT NULL,
  scheduled INTEGER NOT NULL DEFAULT 0,
  -- 'running' | 'done' | 'stopped' | 'failed'
  state TEXT NOT NULL DEFAULT 'running', note TEXT, looked INTEGER NOT NULL DEFAULT 0);
CREATE TABLE checkup_fixes (
  id INTEGER PRIMARY KEY AUTOINCREMENT, checkup_id INTEGER NOT NULL REFERENCES checkups(id) ON DELETE CASCADE, at INTEGER NOT NULL,
  -- what it is about, so the same thing isn't suggested twice
  subject TEXT NOT NULL UNIQUE, kind TEXT NOT NULL, call_id INTEGER, incident_id INTEGER,
  title TEXT NOT NULL, was TEXT NOT NULL, becomes TEXT NOT NULL, reason TEXT NOT NULL, sure REAL NOT NULL,
  -- the change itself and what it takes to undo it, as JSON owned by sm-server
  change TEXT NOT NULL, undo TEXT,
  -- 'open' | 'applied' | 'undone' | 'dismissed'
  state TEXT NOT NULL DEFAULT 'open', decided_at INTEGER);
CREATE INDEX checkup_fixes_state ON checkup_fixes(state, id DESC);
