//! One runtime per profile. Readers page through stable item IDs.
use char_api::{Activity, Failure, Input, Item, Kind, Result, Session, SessionId};
use char_core::{Archive, Storage, Write};
use rusqlite::{Connection, OptionalExtension, Row, params};
use std::{fs::File, path::Path};

pub struct Sqlite {
    db: Connection,
    _lock: File,
}

fn database(op: &'static str) -> impl Fn(rusqlite::Error) -> Failure {
    move |e| {
        Failure::new(
            op,
            "Char couldn’t access the session database. Check the profile and free space.",
            e,
        )
    }
}

fn label(activity: Activity) -> &'static str {
    match activity {
        Activity::Idle => "idle",
        Activity::Running => "running",
        Activity::AwaitingApproval => "approval",
        Activity::Interrupted => "interrupted",
    }
}

fn session(row: &Row<'_>) -> rusqlite::Result<Session> {
    let activity = match row.get::<_, String>(3)?.as_str() {
        "idle" => Activity::Idle,
        "running" => Activity::Running,
        "approval" => Activity::AwaitingApproval,
        "interrupted" => Activity::Interrupted,
        _ => return Err(rusqlite::Error::InvalidQuery),
    };
    Ok(Session {
        id: row.get(0)?,
        harness: row.get(1)?,
        title: row.get(2)?,
        activity,
        revision: row.get(4)?,
        workspace: row.get::<_, Option<String>>(5)?.map(Into::into),
        preview: row.get(6)?,
    })
}

fn item(row: &Row<'_>) -> rusqlite::Result<Item> {
    let kind = match row.get::<_, String>(1)?.as_str() {
        "user" => Kind::User,
        "assistant" => Kind::Assistant,
        "tool" => Kind::Tool,
        "steering" => Kind::Steering,
        "request" => Kind::Approval,
        "decision" => Kind::Decision,
        "event" => Kind::Event,
        "status" => Kind::Status,
        _ => return Err(rusqlite::Error::InvalidQuery),
    };
    Ok(Item {
        id: row.get(0)?,
        kind,
        text: row.get(2)?,
    })
}

impl Sqlite {
    pub fn open(path: &Path) -> Result<Self> {
        // Recover only after acquiring ownership. A second CLI must never interrupt the first.
        let lock = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path.with_extension("sqlite3.lock"))
            .map_err(|e| {
                Failure::new(
                    "profile.open",
                    "Char can’t write here. Choose a writable profile.",
                    e,
                )
            })?;
        lock.try_lock().map_err(|e| {
            Failure::new(
                "profile.lock",
                "This profile is busy. Close the other Char process or choose another profile.",
                e,
            )
        })?;
        let mut db = Connection::open(path).map_err(database("sqlite.open"))?;
        db.busy_timeout(std::time::Duration::from_millis(120))
            .map_err(database("sqlite.busy_timeout"))?;
        db.execute_batch("PRAGMA foreign_keys = ON; PRAGMA journal_mode = WAL;")
            .map_err(database("sqlite.configure"))?;
        let tx = db.transaction().map_err(database("sqlite.begin"))?;
        let version: i64 = tx
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .map_err(database("sqlite.version"))?;
        match version {
            0 => tx
                .execute_batch(include_str!("../migrations/001.sql"))
                .map_err(database("sqlite.migrate.001"))?,
            1 | 2 => {}
            _ => {
                return Err(Failure::new(
                    "sqlite.version",
                    "This profile needs a newer Char version. Update Char before reopening it.",
                    format!("unsupported schema {version}"),
                ));
            }
        }
        if version < 2 {
            tx.execute_batch(include_str!("../migrations/002.sql"))
                .map_err(database("sqlite.migrate.002"))?;
        }
        tx.execute_batch("
            INSERT INTO items(session,kind,body)
            SELECT id,'status','Interrupted before completion. Check the result before retrying.'
            FROM sessions WHERE activity IN ('running','approval');
            UPDATE sessions SET activity='interrupted',revision=revision+1 WHERE activity IN ('running','approval');
            UPDATE deliveries SET status='uncertain' WHERE status='pending';
        ").map_err(database("sqlite.recover"))?;
        tx.commit().map_err(database("sqlite.initialize"))?;
        Ok(Self { db, _lock: lock })
    }

    pub fn bind_workspace(&mut self, id: SessionId, folder: &Path) -> Result<()> {
        let path = folder.to_str().ok_or_else(|| {
            Failure::new(
                "sqlite.folder",
                "Choose another folder.",
                "non-UTF8 workspace",
            )
        })?;
        self.db
            .execute(
                "UPDATE sessions SET workspace=?2 WHERE id=?1 AND workspace IS NULL",
                params![id, path],
            )
            .map_err(database("sqlite.bind_workspace"))?;
        Ok(())
    }

    fn commit(
        &mut self,
        id: SessionId,
        state: Activity,
        write: Write<'_>,
    ) -> rusqlite::Result<i64> {
        let tx = self.db.transaction()?;
        let revision = tx.query_row(
            "UPDATE sessions SET activity=?2,revision=revision+1 WHERE id=?1 RETURNING revision",
            params![id, label(state)],
            |r| r.get(0),
        )?;
        let add = |kind: &str, text: &str| {
            tx.execute(
                "INSERT INTO items(session,kind,body) VALUES (?1,?2,?3)",
                params![id, kind, text],
            )
        };
        match write {
            Write::Draft(text) => {
                tx.execute(
                    "UPDATE sessions SET draft=?2 WHERE id=?1",
                    params![id, text],
                )?;
            }
            Write::Begin(input) => {
                let (source, key) = match input {
                    Input::Message(text) => {
                        add("user", text)?;
                        tx.execute("UPDATE sessions SET draft='' WHERE id=?1", [id])?;
                        (None, None)
                    }
                    Input::Event { source, key, text } => {
                        add("event", text)?;
                        (Some(source), Some(key))
                    }
                };
                tx.execute("INSERT INTO deliveries(item,source,source_key,status) VALUES (?1,?2,?3,'pending')",params![tx.last_insert_rowid(),source,key])?;
            }
            Write::Record(kind, text) => {
                let name = match kind {
                    Kind::Approval => "request",
                    Kind::Decision => "decision",
                    Kind::Steering => "steering",
                    Kind::Tool => "tool",
                    _ => return Err(rusqlite::Error::InvalidQuery),
                };
                add(name, text)?;
            }
            Write::Delta(text) => {
                let changed = tx.execute(
                    "UPDATE items SET body=body||?2
                     WHERE id=(SELECT max(id) FROM items WHERE session=?1) AND kind='assistant'",
                    params![id, text],
                )?;
                if changed == 0 {
                    add("assistant", text)?;
                }
            }
            Write::Checkpoint(_) => {}
            Write::Finish(_) | Write::Stop | Write::Failed { .. } => {
                let status = match write {
                    Write::Stop => {
                        add("status", "Stopped")?;
                        "stopped"
                    }
                    Write::Failed {
                        message,
                        restore_input,
                    } => {
                        if restore_input {
                            tx.execute(
                                "UPDATE sessions SET draft=COALESCE((
                                    SELECT body FROM items JOIN deliveries ON items.id=deliveries.item
                                    WHERE session=?1 AND status='pending' AND kind='user'
                                ),'') WHERE id=?1 AND draft=''",[id])?;
                        }
                        add("status", message)?;
                        "uncertain"
                    }
                    _ => "completed",
                };
                tx.execute(
                    "UPDATE deliveries SET status=?2 WHERE status='pending'
                     AND item IN (SELECT id FROM items WHERE session=?1)",
                    params![id, status],
                )?;
            }
        }
        if let Write::Checkpoint(archive) | Write::Finish(Some(archive)) = write {
            tx.execute(
                "INSERT INTO archives(session,revision,format,data) VALUES (?1,?2,?3,?4)",
                params![id, revision, archive.format, archive.bytes],
            )?;
        }
        tx.commit()?;
        Ok(revision)
    }
}

impl Storage for Sqlite {
    fn create_in(&mut self, harness: &str, title: &str, folder: Option<&Path>) -> Result<Session> {
        let path = folder
            .map(|p| {
                p.to_str().ok_or_else(|| {
                    Failure::new(
                        "sqlite.folder",
                        "Choose a folder with a readable name.",
                        "non-UTF8 path",
                    )
                })
            })
            .transpose()?;
        self.db
            .query_row(
                "INSERT INTO sessions(harness,title,workspace) VALUES (?1,?2,?3)
            RETURNING id,harness,title,activity,revision,workspace, NULL",
                params![harness, title, path],
                session,
            )
            .map_err(database("sqlite.create"))
    }
    fn sessions(&self) -> Result<Vec<Session>> {
        let mut stmt = self
            .db
            .prepare("SELECT id,harness,title,activity,revision,workspace,
            COALESCE((SELECT substr(body,1,100) FROM items WHERE session=sessions.id AND kind IN ('user','event') ORDER BY id LIMIT 1), CASE WHEN draft!='' THEN 'Draft · ' || substr(draft,1,64) END)
            FROM sessions ORDER BY id DESC")
            .map_err(database("sqlite.list"))?;
        stmt.query_map([], session)
            .map_err(database("sqlite.list"))?
            .collect::<rusqlite::Result<_>>()
            .map_err(database("sqlite.list"))
    }
    fn session(&self, id: SessionId) -> Result<Session> {
        self.db
            .query_row(
                "SELECT id,harness,title,activity,revision,workspace,
            COALESCE((SELECT substr(body,1,100) FROM items WHERE session=sessions.id AND kind IN ('user','event') ORDER BY id LIMIT 1), CASE WHEN draft!='' THEN 'Draft · ' || substr(draft,1,64) END)
            FROM sessions WHERE id=?1",
                [id],
                session,
            )
            .optional()
            .map_err(database("sqlite.session"))?
            .ok_or_else(|| {
                Failure::new(
                    "session.lookup",
                    "Session not found. Use /list to see available sessions.",
                    format!("missing id {id}"),
                )
            })
    }
    fn draft(&self, id: SessionId) -> Result<String> {
        self.db
            .query_row("SELECT draft FROM sessions WHERE id=?1", [id], |row| {
                row.get(0)
            })
            .map_err(database("sqlite.draft"))
    }
    fn history(&self, id: SessionId, before: Option<i64>, limit: usize) -> Result<Vec<Item>> {
        let mut stmt = self.db.prepare("SELECT id,kind,body FROM items WHERE session=?1 AND id<?2 ORDER BY id DESC LIMIT ?3").map_err(database("sqlite.history"))?;
        let mut entries: Vec<Item> = stmt
            .query_map(params![id, before.unwrap_or(i64::MAX), limit as i64], item)
            .map_err(database("sqlite.history"))?
            .collect::<rusqlite::Result<_>>()
            .map_err(database("sqlite.history"))?;
        entries.reverse();
        Ok(entries)
    }
    fn archive(&self, id: SessionId) -> Result<Option<Archive>> {
        self.db
            .query_row(
                "SELECT format,data FROM archives WHERE session=?1 ORDER BY revision DESC LIMIT 1",
                [id],
                |row| {
                    Ok(Archive {
                        format: row.get(0)?,
                        bytes: row.get(1)?,
                    })
                },
            )
            .optional()
            .map_err(database("sqlite.archive"))
    }
    fn delivered(&self, id: SessionId, source: &str, key: &str, text: &str) -> Result<bool> {
        let stored = self.db.query_row("SELECT session,body FROM deliveries JOIN items ON items.id=deliveries.item WHERE source=?1 AND source_key=?2", [source,key],
            |row| Ok((row.get::<_,i64>(0)?,row.get::<_,String>(1)?))).optional().map_err(database("sqlite.delivery"))?;
        match stored {
            None => Ok(false),
            Some((s, t)) if s == id && t == text => Ok(true),
            Some(_) => Err(Failure::new(
                "delivery.conflict",
                "This event ID was used for different work. Choose a new ID.",
                "source key has different payload or session",
            )),
        }
    }
    fn write(&mut self, id: SessionId, activity: Activity, write: Write<'_>) -> Result<i64> {
        self.commit(id, activity, write)
            .map_err(database("sqlite.commit"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_a_future_schema_without_running_recovery() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("future.sqlite3");
        let db = Connection::open(&path).unwrap();
        db.execute_batch("PRAGMA user_version = 99;").unwrap();
        drop(db);
        assert_eq!(Sqlite::open(&path).err().unwrap().site, "sqlite.version");
        let version: i64 = Connection::open(path)
            .unwrap()
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, 99);
    }

    #[test]
    fn failed_archive_writes_do_not_mark_work_complete() -> Result<()> {
        let dir = tempfile::tempdir().unwrap();
        let mut db = Sqlite::open(&dir.path().join("test.sqlite3"))?;
        let id = db.create_in("harness", "session", None)?.id;
        let input = Input::Message("do something".into());
        let rev = db.write(id, Activity::Running, Write::Begin(&input))?;
        db.db
            .execute_batch(
                "CREATE TRIGGER fail BEFORE INSERT ON archives
            BEGIN SELECT RAISE(ABORT, 'archive unavailable'); END;",
            )
            .unwrap();
        let archive = Archive {
            format: "test".into(),
            bytes: vec![1, 2, 3],
        };
        assert!(
            db.write(id, Activity::Idle, Write::Finish(Some(&archive)))
                .is_err()
        );
        let session = db.session(id)?;
        assert_eq!(session.activity, Activity::Running);
        assert_eq!(session.revision, rev);
        assert!(db.archive(id)?.is_none());
        Ok(())
    }
}
