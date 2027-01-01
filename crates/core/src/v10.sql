-- Driver's licences were taken for plates ("Mary David, 1-0-2-9-3-5-5"): every call is looked through again.
INSERT OR IGNORE INTO plates_unread SELECT id FROM calls WHERE transcript <> '';
