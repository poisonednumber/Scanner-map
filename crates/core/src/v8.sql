-- Licence plates read out in each call. Anything that changes what was said puts the call on the list; it's read again within seconds.
-- Every call so far starts out on it.
CREATE TABLE plates (
  call_id INTEGER NOT NULL REFERENCES calls(id) ON DELETE CASCADE, plate TEXT NOT NULL, state TEXT, PRIMARY KEY (call_id, plate)) WITHOUT ROWID;
CREATE INDEX plates_plate ON plates(plate);
CREATE TABLE plates_unread (call_id INTEGER PRIMARY KEY REFERENCES calls(id) ON DELETE CASCADE);
INSERT INTO plates_unread SELECT id FROM calls WHERE transcript <> '';
CREATE TRIGGER plates_ins AFTER INSERT ON calls WHEN new.transcript <> '' BEGIN INSERT OR IGNORE INTO plates_unread VALUES (new.id); END;
CREATE TRIGGER plates_upd AFTER UPDATE OF transcript ON calls WHEN new.transcript <> old.transcript BEGIN INSERT OR IGNORE INTO plates_unread VALUES (new.id); END;
