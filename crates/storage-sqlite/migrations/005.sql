-- Old conversations remain readable, with unknown timing and text-only tool rows.
ALTER TABLE sessions ADD COLUMN updated_ms INTEGER NOT NULL DEFAULT 0;
ALTER TABLE items ADD COLUMN turn INTEGER;
ALTER TABLE items ADD COLUMN created_ms INTEGER NOT NULL DEFAULT 0;
ALTER TABLE items ADD COLUMN updated_ms INTEGER NOT NULL DEFAULT 0;
ALTER TABLE items ADD COLUMN tool TEXT;
PRAGMA user_version = 5;
