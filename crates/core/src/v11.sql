-- More plates are read: a first digit heard as a word ("non-Frank David 4418"), full stops inside, and five-digit ones. Every call is looked through again.
INSERT OR IGNORE INTO plates_unread SELECT id FROM calls WHERE transcript <> '';
