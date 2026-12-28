-- Alerts a device doesn't want, as a JSON list of alert_rules ids.
ALTER TABLE push_devices ADD COLUMN muted TEXT NOT NULL DEFAULT '[]';
