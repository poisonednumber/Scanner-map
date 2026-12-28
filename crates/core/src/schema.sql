-- Version 1. Times are Unix ms. Later versions are appended in db.rs, never edited here.
CREATE TABLE systems (
  id INTEGER PRIMARY KEY, key TEXT NOT NULL UNIQUE, name TEXT NOT NULL, kind TEXT NOT NULL DEFAULT 'other', last_call_at INTEGER);

CREATE TABLE talkgroups (
  system_id INTEGER NOT NULL REFERENCES systems(id) ON DELETE CASCADE, tgid INTEGER NOT NULL,
  label TEXT NOT NULL DEFAULT '', name TEXT NOT NULL DEFAULT '', tag TEXT NOT NULL DEFAULT '', grp TEXT NOT NULL DEFAULT '',
  service TEXT NOT NULL DEFAULT 'other', role TEXT NOT NULL DEFAULT 'other', area TEXT NOT NULL DEFAULT '',
  transcribe INTEGER NOT NULL DEFAULT 1, map INTEGER NOT NULL DEFAULT 1, cad INTEGER NOT NULL DEFAULT 1, muted INTEGER NOT NULL DEFAULT 0,
  -- 'learned' from calls, 'import', or 'user': a lower one never overwrites a higher one
  origin TEXT NOT NULL DEFAULT 'learned', last_call_at INTEGER, PRIMARY KEY (system_id, tgid)) WITHOUT ROWID;

CREATE TABLE radios (
  system_id INTEGER NOT NULL REFERENCES systems(id) ON DELETE CASCADE, radio_id INTEGER NOT NULL,
  alias TEXT, origin TEXT NOT NULL DEFAULT 'learned', unit_id INTEGER REFERENCES units(id) ON DELETE SET NULL,
  -- how sure the radio-to-unit link is, 0..1, and when it was last confirmed
  unit_confidence REAL, unit_seen_at INTEGER, is_console INTEGER NOT NULL DEFAULT 0,
  last_heard_at INTEGER, call_count INTEGER NOT NULL DEFAULT 0, PRIMARY KEY (system_id, radio_id)) WITHOUT ROWID;

-- AUTOINCREMENT: a deleted call's number is never given to another, or undoing the delete would clash.
CREATE TABLE calls (
  id INTEGER PRIMARY KEY AUTOINCREMENT, system_id INTEGER NOT NULL REFERENCES systems(id) ON DELETE CASCADE, tgid INTEGER NOT NULL,
  started_at INTEGER NOT NULL, duration_ms INTEGER NOT NULL DEFAULT 0, received_at INTEGER NOT NULL,
  freq_hz INTEGER, emergency INTEGER NOT NULL DEFAULT 0, encrypted INTEGER NOT NULL DEFAULT 0, kind TEXT NOT NULL, site TEXT,
  patches TEXT NOT NULL DEFAULT '[]', status TEXT NOT NULL DEFAULT 'received', fail_reason TEXT,
  -- audio_place: 'local', 'remote' (S3 only), 'both', or 'parked' (local until S3 answers again)
  audio_path TEXT, audio_mime TEXT, audio_bytes INTEGER, audio_place TEXT NOT NULL DEFAULT 'local',
  transcript TEXT NOT NULL DEFAULT '', transcript_raw TEXT, segments TEXT NOT NULL DEFAULT '[]', speech_engine TEXT, speech_ms INTEGER,
  tones TEXT NOT NULL DEFAULT '[]', keywords TEXT NOT NULL DEFAULT '[]', extraction TEXT,
  incident_type TEXT, category TEXT, priority TEXT, summary TEXT,
  -- lat/lon only when pinned; placement holds the whole answer, suggestions included
  lat REAL, lon REAL, placement TEXT,
  incident_id INTEGER REFERENCES incidents(id) ON DELETE SET NULL, starred INTEGER NOT NULL DEFAULT 0);
CREATE INDEX calls_time ON calls(started_at DESC);
CREATE INDEX calls_tg ON calls(system_id, tgid, started_at DESC);
CREATE INDEX calls_incident ON calls(incident_id) WHERE incident_id IS NOT NULL;
CREATE INDEX calls_category ON calls(category, started_at DESC) WHERE category IS NOT NULL;
CREATE INDEX calls_mapped ON calls(started_at DESC) WHERE lat IS NOT NULL;
CREATE INDEX calls_unfinished ON calls(id) WHERE status IN ('received','transcribing','analyzing');

CREATE TABLE call_sources (
  call_id INTEGER NOT NULL REFERENCES calls(id) ON DELETE CASCADE, seq INTEGER NOT NULL, system_id INTEGER NOT NULL, radio_id INTEGER NOT NULL,
  pos_ms INTEGER NOT NULL DEFAULT 0, alias TEXT, lat REAL, lon REAL, emergency INTEGER NOT NULL DEFAULT 0, at INTEGER NOT NULL,
  PRIMARY KEY (call_id, seq)) WITHOUT ROWID;
CREATE INDEX call_sources_radio ON call_sources(system_id, radio_id, at DESC);

CREATE VIRTUAL TABLE calls_fts USING fts5(transcript, summary, address, content='', contentless_delete=1, tokenize='porter unicode61');
CREATE TRIGGER calls_fts_ins AFTER INSERT ON calls BEGIN
  INSERT INTO calls_fts(rowid, transcript, summary, address) VALUES (new.id, new.transcript, new.summary, json_extract(new.placement,'$.label')); END;
CREATE TRIGGER calls_fts_upd AFTER UPDATE OF transcript, summary, placement ON calls BEGIN
  DELETE FROM calls_fts WHERE rowid = old.id;
  INSERT INTO calls_fts(rowid, transcript, summary, address) VALUES (new.id, new.transcript, new.summary, json_extract(new.placement,'$.label')); END;
CREATE TRIGGER calls_fts_del AFTER DELETE ON calls BEGIN DELETE FROM calls_fts WHERE rowid = old.id; END;

CREATE TABLE incidents (
  id INTEGER PRIMARY KEY AUTOINCREMENT, opened_at INTEGER NOT NULL, updated_at INTEGER NOT NULL, closed_at INTEGER, close_reason TEXT,
  incident_type TEXT NOT NULL, category TEXT NOT NULL DEFAULT 'other', priority TEXT NOT NULL DEFAULT 'p3', status TEXT NOT NULL DEFAULT 'pending',
  service TEXT NOT NULL DEFAULT 'other', address TEXT, lat REAL, lon REAL, placement TEXT, summary TEXT, pinned INTEGER NOT NULL DEFAULT 0,
  -- fields an admin set by hand, as a JSON list; automation leaves these alone
  locked TEXT NOT NULL DEFAULT '[]', merged_into INTEGER,
  -- matcher's private memory (street sounds, radios heard); JSON owned by sm-cad
  state TEXT NOT NULL DEFAULT '{}');
CREATE INDEX incidents_open ON incidents(updated_at DESC) WHERE closed_at IS NULL;
CREATE INDEX incidents_time ON incidents(opened_at DESC);

CREATE TABLE units (
  id INTEGER PRIMARY KEY AUTOINCREMENT, system_id INTEGER NOT NULL REFERENCES systems(id) ON DELETE CASCADE, key TEXT NOT NULL,
  name TEXT NOT NULL, service TEXT NOT NULL DEFAULT 'other', agency TEXT, status TEXT NOT NULL DEFAULT 'unknown', status_at INTEGER,
  incident_id INTEGER REFERENCES incidents(id) ON DELETE SET NULL, lat REAL, lon REAL, loc_at INTEGER, loc_source TEXT,
  dest_lat REAL, dest_lon REAL, dest_label TEXT, last_heard_at INTEGER, UNIQUE (system_id, key));

CREATE TABLE unit_track (
  id INTEGER PRIMARY KEY, unit_id INTEGER NOT NULL REFERENCES units(id) ON DELETE CASCADE, at INTEGER NOT NULL, lat REAL NOT NULL, lon REAL NOT NULL,
  source TEXT NOT NULL, status TEXT NOT NULL, label TEXT, incident_id INTEGER, call_id INTEGER);
CREATE INDEX unit_track_unit ON unit_track(unit_id, at DESC);

CREATE TABLE incident_units (
  incident_id INTEGER NOT NULL REFERENCES incidents(id) ON DELETE CASCADE, unit_id INTEGER NOT NULL REFERENCES units(id) ON DELETE CASCADE,
  status TEXT NOT NULL DEFAULT 'dispatched', dispatched_at INTEGER, en_route_at INTEGER, on_scene_at INTEGER, transporting_at INTEGER, cleared_at INTEGER,
  PRIMARY KEY (incident_id, unit_id)) WITHOUT ROWID;

CREATE TABLE incident_events (
  id INTEGER PRIMARY KEY, incident_id INTEGER NOT NULL REFERENCES incidents(id) ON DELETE CASCADE, at INTEGER NOT NULL, kind TEXT NOT NULL,
  text TEXT NOT NULL, call_id INTEGER);
CREATE INDEX incident_events_incident ON incident_events(incident_id, at);

-- Where an admin moved a pin: the same spoken words land there next time.
CREATE TABLE geo_fixes (
  id INTEGER PRIMARY KEY, heard TEXT NOT NULL UNIQUE, label TEXT NOT NULL, lat REAL NOT NULL, lon REAL NOT NULL, at INTEGER NOT NULL);

CREATE TABLE alert_rules (
  id INTEGER PRIMARY KEY, name TEXT NOT NULL, enabled INTEGER NOT NULL DEFAULT 1, rule TEXT NOT NULL);
CREATE TABLE alerts (
  id INTEGER PRIMARY KEY, at INTEGER NOT NULL, rule_id INTEGER NOT NULL, rule_name TEXT NOT NULL, title TEXT NOT NULL, body TEXT NOT NULL,
  call_id INTEGER, incident_id INTEGER);
CREATE INDEX alerts_time ON alerts(at DESC);

CREATE TABLE users (
  id INTEGER PRIMARY KEY, username TEXT NOT NULL UNIQUE COLLATE NOCASE, password_hash TEXT NOT NULL, role TEXT NOT NULL DEFAULT 'viewer',
  created_at INTEGER NOT NULL, last_login_at INTEGER);
CREATE TABLE sessions (
  token_hash TEXT PRIMARY KEY, user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE, created_at INTEGER NOT NULL,
  expires_at INTEGER NOT NULL, last_seen_at INTEGER NOT NULL, user_agent TEXT) WITHOUT ROWID;
CREATE TABLE api_keys (
  id INTEGER PRIMARY KEY, name TEXT NOT NULL, key_hash TEXT NOT NULL UNIQUE, hint TEXT NOT NULL, enabled INTEGER NOT NULL DEFAULT 1,
  created_at INTEGER NOT NULL, last_used_at INTEGER, last_kind TEXT);

-- Calls deleted in bulk, whole rows as JSON, so it can be undone for a day. Their audio goes when the batch does.
CREATE TABLE trash (
  call_id INTEGER PRIMARY KEY, batch INTEGER NOT NULL, at INTEGER NOT NULL, call TEXT NOT NULL, sources TEXT NOT NULL);
CREATE INDEX trash_batch ON trash(batch);

-- Links that show one call or incident to someone without an account.
CREATE TABLE shares (
  token_hash TEXT PRIMARY KEY, call_id INTEGER REFERENCES calls(id) ON DELETE CASCADE, incident_id INTEGER REFERENCES incidents(id) ON DELETE CASCADE,
  created_at INTEGER NOT NULL, expires_at INTEGER NOT NULL) WITHOUT ROWID;

-- Phones and browsers that get alerts through web push.
CREATE TABLE push_devices (
  id INTEGER PRIMARY KEY, endpoint TEXT NOT NULL UNIQUE, p256dh TEXT NOT NULL, auth TEXT NOT NULL, name TEXT NOT NULL,
  max_priority TEXT NOT NULL DEFAULT 'p1', rules INTEGER NOT NULL DEFAULT 1, user_id INTEGER REFERENCES users(id) ON DELETE CASCADE,
  created_at INTEGER NOT NULL, last_ok_at INTEGER);
