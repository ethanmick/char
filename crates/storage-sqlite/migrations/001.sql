CREATE TABLE sessions (
    id INTEGER PRIMARY KEY,
    harness TEXT NOT NULL,
    title TEXT NOT NULL,
    draft TEXT NOT NULL DEFAULT '',
    revision INTEGER NOT NULL DEFAULT 0,
    activity TEXT NOT NULL DEFAULT 'idle'
        CHECK(activity IN ('idle','running','approval','interrupted'))
);
CREATE TABLE items (
    id INTEGER PRIMARY KEY,
    session INTEGER NOT NULL REFERENCES sessions,
    kind TEXT NOT NULL,
    body TEXT NOT NULL
);
CREATE INDEX timeline ON items(session, id);
CREATE TABLE deliveries (
    item INTEGER PRIMARY KEY REFERENCES items,
    source TEXT,
    source_key TEXT,
    status TEXT NOT NULL CHECK(status IN ('pending','completed','stopped','uncertain')),
    UNIQUE(source, source_key)
);
CREATE TABLE archives (
    session INTEGER NOT NULL REFERENCES sessions,
    revision INTEGER NOT NULL,
    format TEXT NOT NULL,
    data BLOB NOT NULL,
    PRIMARY KEY(session, revision)
);
PRAGMA user_version = 1;
