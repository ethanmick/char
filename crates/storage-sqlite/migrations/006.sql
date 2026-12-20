-- Large tool records follow the lifetime of their owning transcript item.
CREATE TABLE tool_details (
    id TEXT PRIMARY KEY,
    item INTEGER NOT NULL UNIQUE REFERENCES items(id) ON DELETE CASCADE,
    payload BLOB NOT NULL
);
PRAGMA user_version = 6;
