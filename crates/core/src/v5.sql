-- Transcripts somebody checked, to teach the speech model with. Each keeps its own copy of the recording,
-- so clean-up rules for calls don't take it away. One per call; nothing is kept unless training is switched on.
CREATE TABLE training (
  id INTEGER PRIMARY KEY AUTOINCREMENT, call_id INTEGER NOT NULL UNIQUE, at INTEGER NOT NULL, label TEXT NOT NULL, duration_ms INTEGER NOT NULL,
  heard TEXT NOT NULL, segments TEXT NOT NULL DEFAULT '[]', text TEXT NOT NULL,
  state TEXT NOT NULL DEFAULT 'ready', source TEXT NOT NULL, who TEXT NOT NULL,
  mime TEXT NOT NULL, audio BLOB NOT NULL
);
CREATE INDEX training_state ON training(state, id);
