-- A desktop window can display several folders without changing the process cwd.
ALTER TABLE sessions ADD COLUMN workspace TEXT;
PRAGMA user_version = 2;
