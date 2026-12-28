-- How much of a call's voice came through whole, 0 to 100. NULL when the recorder doesn't say.
ALTER TABLE calls ADD COLUMN signal INTEGER;
