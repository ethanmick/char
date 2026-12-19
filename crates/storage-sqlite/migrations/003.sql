CREATE TABLE identity (id TEXT PRIMARY KEY);
INSERT INTO identity VALUES(lower(hex(randomblob(16))));
CREATE TABLE workspaces (path TEXT PRIMARY KEY, id TEXT NOT NULL UNIQUE);
ALTER TABLE sessions ADD COLUMN draft_version INTEGER NOT NULL DEFAULT 0;
ALTER TABLE sessions ADD COLUMN run_id INTEGER;
ALTER TABLE sessions ADD COLUMN approval_id INTEGER;
CREATE TABLE receipts (
    operation TEXT PRIMARY KEY,
    fingerprint BLOB NOT NULL,
    session INTEGER NOT NULL REFERENCES sessions,
    revision INTEGER NOT NULL
);
PRAGMA user_version = 3;
