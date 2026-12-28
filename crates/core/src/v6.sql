-- A correction holds where it was made: "the high school" is another one in the next county.
-- Those from before have no area and go on holding everywhere.
CREATE TABLE geo_fixes_new (
  id INTEGER PRIMARY KEY, heard TEXT NOT NULL, area TEXT NOT NULL DEFAULT '', label TEXT NOT NULL, lat REAL NOT NULL, lon REAL NOT NULL, at INTEGER NOT NULL,
  UNIQUE (heard, area));
INSERT INTO geo_fixes_new(id, heard, label, lat, lon, at) SELECT id, heard, label, lat, lon, at FROM geo_fixes;
DROP TABLE geo_fixes;
ALTER TABLE geo_fixes_new RENAME TO geo_fixes;
