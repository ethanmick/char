ALTER TABLE sessions ADD COLUMN setup TEXT NOT NULL DEFAULT '{}';
UPDATE sessions SET setup='{"started":true}'
WHERE EXISTS (SELECT 1 FROM items WHERE session=sessions.id)
   OR EXISTS (SELECT 1 FROM archives WHERE session=sessions.id);
ALTER TABLE sessions ADD COLUMN setup_version INTEGER NOT NULL DEFAULT 0;
CREATE TABLE project_options (
    project TEXT NOT NULL,
    plugin TEXT NOT NULL,
    value TEXT NOT NULL,
    PRIMARY KEY(project,plugin)
);
PRAGMA user_version = 4;
