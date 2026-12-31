-- Plates written in one piece ("5GeorgeYoung3308") are read now: every call is looked through again.
INSERT OR IGNORE INTO plates_unread SELECT id FROM calls WHERE transcript <> '';
