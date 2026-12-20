//! One runtime per profile. Readers page through stable item IDs.
use char_api::client::{Guard, Uuid};
use char_api::{Activity, Failure, Input, Item, Kind, Result, Session, SessionId};
use char_core::{Archive, Receipt, Storage, Write};
use rusqlite::{Connection, OptionalExtension, Row, params};
use std::{fs::File, path::Path};

pub struct Sqlite {
    db: Connection,
    // Fields drop in order. Keep ownership until after SQLite has closed.
    _lock: ProfileLock,
}

struct ProfileLock(File);

impl Drop for ProfileLock {
    fn drop(&mut self) {
        // A concurrent process launch can temporarily duplicate the descriptor.
        // Closing our copy alone would leave the lock held until exec.
        let _ = self.0.unlock();
    }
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
    let setup: Box<char_api::Setup> =
        serde_json::from_str(&row.get::<_, String>(10)?).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(10, rusqlite::types::Type::Text, Box::new(e))
        })?;
    let project = row.get::<_, Option<String>>(5)?.map(Into::into);
    Ok(Session {
        updated_ms: row.get(12)?,
        id: row.get(0)?,
        harness: row.get(1)?,
        title: row.get(2)?,
        activity,
        revision: row.get(4)?,
        workspace: setup.bindings.last().map(|b| b.folder.clone()).or(project),
        setup,
        preview: row.get(6)?,
        guard: Guard {
            draft: row.get(7)?,
            setup: row.get(11)?,
            run: row.get(8)?,
            approval: row.get(9)?,
        },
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
    let tool = row
        .get::<_, Option<String>>(6)?
        .map(|v| {
            serde_json::from_str(&v).map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(
                    6,
                    rusqlite::types::Type::Text,
                    Box::new(e),
                )
            })
        })
        .transpose()?;
    Ok(Item {
        info: char_api::ItemInfo {
            turn: row.get(3)?,
            created_ms: row.get(4)?,
            updated_ms: row.get(5)?,
            tool,
        },
        id: row.get(0)?,
        kind,
        text: row.get(2)?,
    })
}

// Preserve paired start/finish events. An unmatched start has no worker
// left to publish its outcome once a run is interrupted.
fn interrupt_tools(tx: &rusqlite::Transaction<'_>, id: SessionId) -> rusqlite::Result<()> {
    let mut stmt = tx.prepare(
        "SELECT id, tool FROM items WHERE session=?1
        AND turn=(SELECT run_id FROM sessions WHERE id=?1) AND tool IS NOT NULL ORDER BY id DESC",
    )?;
    let mut ended = std::collections::HashSet::new();
    let mut rows = stmt.query([id])?;
    while let Some(row) = rows.next()? {
        let item_id: i64 = row.get(0)?;
        let mut tool: char_api::ToolActivity = serde_json::from_str(&row.get::<_, String>(1)?)
            .map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(
                    1,
                    rusqlite::types::Type::Text,
                    Box::new(e),
                )
            })?;
        if tool.phase != char_api::ToolPhase::Running {
            ended.insert(tool.call_id);
        } else if !tool.call_id.is_empty() && !ended.contains(&tool.call_id) {
            // Without a call ID we cannot distinguish a completed start
            // from an orphan. Leave historical events as reported.
            tool.phase = char_api::ToolPhase::Interrupted;
            tx.execute(
                "UPDATE items SET tool=json_set(tool,'$.phase','interrupted'),body=?2 WHERE id=?1",
                params![item_id, tool.summary()],
            )?;
            if tool.details.is_some() {
                tx.execute("UPDATE tool_details SET payload=CAST(json_set(CAST(payload AS TEXT),'$.phase','interrupted') AS BLOB) WHERE item=?1",[item_id])?;
            }
        }
    }
    Ok(())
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
        let lock = ProfileLock(lock);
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
            1..=6 => {}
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
        if version < 3 {
            tx.execute_batch(include_str!("../migrations/003.sql"))
                .map_err(database("sqlite.migrate.003"))?;
        }
        if version < 4 {
            tx.execute_batch(include_str!("../migrations/004.sql"))
                .map_err(database("sqlite.migrate.004"))?;
        }
        if version < 5 {
            tx.execute_batch(include_str!("../migrations/005.sql"))
                .map_err(database("sqlite.migrate.005"))?;
        }
        if version < 6 {
            tx.execute_batch(include_str!("../migrations/006.sql"))
                .map_err(database("sqlite.migrate.006"))?;
        }
        {
            let mut active = tx
                .prepare("SELECT id FROM sessions WHERE activity IN ('running','approval')")
                .map_err(database("sqlite.active_runs"))?;
            let ids = active
                .query_map([], |row| row.get(0))
                .map_err(database("sqlite.active_runs"))?;
            for id in ids {
                interrupt_tools(&tx, id.map_err(database("sqlite.active_runs"))?)
                    .map_err(database("sqlite.recover_tools"))?;
            }
        }
        tx.execute_batch("
            INSERT INTO items(session,kind,body,turn,created_ms,updated_ms)
            SELECT id,'status','Interrupted before completion. Check the result before retrying.',run_id,CAST(unixepoch('subsec')*1000 AS INTEGER),CAST(unixepoch('subsec')*1000 AS INTEGER)
            FROM sessions WHERE activity IN ('running','approval');
            UPDATE sessions SET activity='interrupted',revision=revision+1,run_id=NULL,approval_id=NULL WHERE activity IN ('running','approval');
            UPDATE deliveries SET status='uncertain' WHERE status='pending';
        ").map_err(database("sqlite.recover"))?;
        tx.commit().map_err(database("sqlite.initialize"))?;
        Ok(Self { db, _lock: lock })
    }

    pub fn tool_chunk(&self, session: SessionId, id: Uuid, offset: usize) -> Result<Vec<u8>> {
        self.db
            .query_row(
                "SELECT substr(d.payload, ?3 + 1, ?4) FROM tool_details d
             JOIN items i ON i.id=d.item WHERE d.id=?1 AND i.session=?2",
                params![
                    id.to_string(),
                    session,
                    i64::try_from(offset).unwrap_or(i64::MAX),
                    char_api::client::TOOL_CHUNK as i64
                ],
                |row| row.get(0),
            )
            .map_err(database("sqlite.tool_chunk"))
    }

    pub fn runtime_id(&self) -> Result<Uuid> {
        self.db
            .query_row("SELECT id FROM identity", [], |r| r.get::<_, String>(0))
            .map_err(database("sqlite.identity"))?
            .parse()
            .map_err(|e| {
                Failure::new(
                    "profile.identity",
                    "Restore the original profile identity.",
                    e,
                )
            })
    }
    pub fn register(&self, path: &Path) -> Result<Uuid> {
        let path = path.to_str().ok_or_else(|| {
            Failure::new(
                "profile.workspace",
                "Choose a folder with a readable name.",
                "non-UTF8 path",
            )
        })?;
        self.db
            .execute(
                "INSERT OR IGNORE INTO workspaces VALUES(?1,lower(hex(randomblob(16))))",
                [path],
            )
            .map_err(database("sqlite.register"))?;
        self.db
            .query_row("SELECT id FROM workspaces WHERE path=?1", [path], |r| {
                r.get::<_, String>(0)
            })
            .map_err(database("sqlite.workspace"))?
            .parse()
            .map_err(|e| {
                Failure::new(
                    "profile.workspace.id",
                    "Check the workspace registration.",
                    e,
                )
            })
    }
    fn record(
        tx: &Connection,
        receipt: &Receipt,
        id: SessionId,
        revision: i64,
    ) -> rusqlite::Result<()> {
        tx.execute(
            "INSERT INTO receipts VALUES(?1,?2,?3,?4)",
            params![
                receipt.operation.to_string(),
                receipt.fingerprint,
                id,
                revision
            ],
        )?;
        Ok(())
    }
    pub fn bind_workspace(&self, id: SessionId, folder: &Path) -> Result<()> {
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
        if let Write::Begin {
            create: Some(new), ..
        } = write
        {
            // A conflicting ID must fail the entire transaction, never update another session.
            let folder = new
                .project()
                .and_then(Path::to_str)
                .ok_or(rusqlite::Error::InvalidQuery)?;
            tx.execute(
                "INSERT INTO sessions(id,harness,title,workspace) VALUES (?1,?2,?3,?4)",
                params![id, new.harness, new.title, folder],
            )?;
        }
        // Keystrokes advance the draft guard, never the public conversation
        // activity timestamp. This also keeps other observers' sort order stable.
        let revision = tx.query_row(
            "UPDATE sessions SET activity=?2,revision=revision+1,
             updated_ms=CASE WHEN ?3 THEN updated_ms ELSE CAST(unixepoch('subsec')*1000 AS INTEGER) END
             WHERE id=?1 RETURNING revision",
            params![id, label(state), matches!(write, Write::Draft(_))],
            |r| r.get(0),
        )?;
        let add = |kind: &str, text: &str| {
            tx.execute(
                "INSERT INTO items(session,kind,body,turn,created_ms,updated_ms) SELECT id,?2,?3,run_id,updated_ms,updated_ms FROM sessions WHERE id=?1",
                params![id, kind, text],
            )
        };
        if let Write::Begin { setup, .. } | Write::Setup(setup, _) = write {
            let encoded = serde_json::to_string(setup)
                .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
            tx.execute(
                "UPDATE sessions SET setup=?2 WHERE id=?1",
                params![id, encoded],
            )?;
        }
        match write {
            Write::Harness(harness) => {
                tx.execute(
                    "UPDATE sessions SET harness=?2,setup_version=revision WHERE id=?1",
                    params![id, harness],
                )?;
            }
            Write::Setup(_, preference) => {
                tx.execute(
                    "UPDATE sessions SET setup_version=revision WHERE id=?1",
                    [id],
                )?;
                if let Some((key, value)) = preference {
                    tx.execute("INSERT OR REPLACE INTO project_options(project,plugin,value)
                        SELECT workspace, ?2, ?3 FROM sessions WHERE id=?1 AND workspace IS NOT NULL",params![id,key,value])?;
                }
            }
            Write::Draft(text) => {
                tx.execute(
                    "UPDATE sessions SET draft=?2,draft_version=draft_version+1 WHERE id=?1",
                    params![id, text],
                )?;
            }
            Write::Begin { input, receipt, .. } => {
                if let Some(r) = receipt {
                    Self::record(&tx, r, id, revision)?;
                }
                tx.execute("UPDATE sessions SET run_id=revision WHERE id=?1", [id])?;
                let (source, key) = match input {
                    Input::Message(text) => {
                        add("user", text)?;
                        tx.execute("UPDATE sessions SET draft='',draft_version=draft_version+1 WHERE id=?1", [id])?;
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
                    Kind::Assistant => "assistant",
                    Kind::Approval => "request",
                    Kind::Decision => "decision",
                    Kind::Steering => "steering",
                    Kind::Tool => "tool",
                    _ => return Err(rusqlite::Error::InvalidQuery),
                };
                match kind {
                    Kind::Approval => {
                        tx.execute("UPDATE sessions SET approval_id=revision WHERE id=?1", [id])?;
                    }
                    Kind::Decision => {
                        tx.execute("UPDATE sessions SET approval_id=NULL WHERE id=?1", [id])?;
                    }
                    Kind::Steering => {
                        tx.execute("UPDATE sessions SET draft='',draft_version=draft_version+1 WHERE id=?1 AND draft=?2",params![id,text])?;
                    }
                    _ => {}
                }
                add(name, text)?;
            }
            Write::Tool { row: tool, full } => {
                let encoded = serde_json::to_string(tool)
                    .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
                tx.execute(
                    "INSERT INTO items(session,kind,body,turn,created_ms,updated_ms,tool)
                    SELECT id,'tool',?2,run_id,updated_ms,updated_ms,?3 FROM sessions WHERE id=?1",
                    params![id, tool.summary(), encoded],
                )?;
                if let (Some(key), Some(full)) = (tool.details, full) {
                    let payload = serde_json::to_vec(full)
                        .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
                    tx.execute(
                        "INSERT INTO tool_details(id,item,payload) VALUES(?1,?2,?3)",
                        params![key.to_string(), tx.last_insert_rowid(), payload],
                    )?;
                }
            }
            Write::Delta(text) => {
                let changed = tx.execute(
                    "UPDATE items SET body=body||?2,updated_ms=(SELECT updated_ms FROM sessions WHERE id=?1)
                     WHERE id=(SELECT max(id) FROM items WHERE session=?1) AND kind='assistant'",
                    params![id, text],
                )?;
                if changed == 0 {
                    add("assistant", text)?;
                }
            }
            Write::Checkpoint(_) | Write::Snapshot(_) => {}
            Write::Finish(_) | Write::Stop | Write::Failed { .. } => {
                if matches!(write, Write::Stop | Write::Failed { .. }) {
                    interrupt_tools(&tx, id)?;
                }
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
                                "UPDATE sessions SET draft_version=draft_version+1,draft=COALESCE((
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
                    "UPDATE sessions SET run_id=NULL,approval_id=NULL WHERE id=?1",
                    [id],
                )?;
                tx.execute(
                    "UPDATE deliveries SET status=?2 WHERE status='pending'
                     AND item IN (SELECT id FROM items WHERE session=?1)",
                    params![id, status],
                )?;
            }
        }
        if let Write::Snapshot(archive) = write {
            tx.execute(
                "DELETE FROM archives WHERE session=?1 AND format=?2",
                params![id, archive.format],
            )?;
        }
        if let Write::Checkpoint(archive)
        | Write::Snapshot(archive)
        | Write::Finish(Some(archive)) = write
        {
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
    fn lookup(&self, receipt: &Receipt) -> Result<Option<(SessionId, i64)>> {
        let row = self
            .db
            .query_row(
                "SELECT fingerprint,session,revision FROM receipts WHERE operation=?1",
                [receipt.operation.to_string()],
                |r| Ok((r.get::<_, Vec<u8>>(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(database("sqlite.receipt"))?;
        match row {
            None => Ok(None),
            Some((hash, id, rev)) if hash == receipt.fingerprint => Ok(Some((id, rev))),
            _ => Err(Failure::new(
                "operation.conflict",
                "This operation ID was already used. Review the original action.",
                "different intent for operation ID",
            )),
        }
    }
    fn plan(&self, harness: &str, title: &str, folder: &Path) -> Result<Session> {
        let path = folder.to_str().ok_or_else(|| {
            Failure::new(
                "sqlite.folder",
                "Choose a folder with a readable name.",
                "Plan session: non-UTF8 path",
            )
        })?;
        self.db
            .query_row(
                "SELECT coalesce(max(id),0)+1,?1,?2,'idle',0,?3,NULL,0,NULL,NULL,
                json_object('options',json((SELECT json_group_object(plugin,value)
                    FROM project_options WHERE project=?3))),0,0 FROM sessions",
                params![harness, title, path],
                session,
            )
            .map_err(database("sqlite.plan"))
    }
    fn create_once(
        &mut self,
        harness: &str,
        title: &str,
        folder: Option<&Path>,
        receipt: Option<&Receipt>,
    ) -> Result<Session> {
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
        let tx = self.db.transaction().map_err(database("sqlite.begin"))?;
        let s = tx.query_row(
                "INSERT INTO sessions(harness,title,workspace,updated_ms,setup)
            VALUES (?1,?2,?3,CAST(unixepoch('subsec')*1000 AS INTEGER),json_object('options',json((SELECT json_group_object(plugin,value)
                FROM project_options WHERE project=?3))))
            RETURNING id,harness,title,activity,revision,workspace, NULL,draft_version,run_id,approval_id,setup,setup_version,updated_ms",
                params![harness, title, path],
                session,
            )
            .map_err(database("sqlite.create"))?;
        if let Some(r) = receipt {
            Self::record(&tx, r, s.id, s.revision).map_err(database("sqlite.record"))?;
        }
        tx.commit().map_err(database("sqlite.commit"))?;
        Ok(s)
    }
    fn sessions(&self) -> Result<Vec<Session>> {
        let mut stmt = self
            .db
            .prepare("SELECT id,harness,title,activity,revision,workspace,
            COALESCE((SELECT substr(body,1,100) FROM items WHERE session=sessions.id AND kind IN ('user','event') ORDER BY id LIMIT 1), CASE WHEN draft!='' THEN 'Draft · ' || substr(draft,1,64) END),draft_version,run_id,approval_id,setup,setup_version,updated_ms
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
            COALESCE((SELECT substr(body,1,100) FROM items WHERE session=sessions.id AND kind IN ('user','event') ORDER BY id LIMIT 1), CASE WHEN draft!='' THEN 'Draft · ' || substr(draft,1,64) END),draft_version,run_id,approval_id,setup,setup_version,updated_ms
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
        let mut stmt = self.db.prepare("SELECT id,kind,body,turn,created_ms,updated_ms,tool FROM items WHERE session=?1 AND id<?2 ORDER BY id DESC LIMIT ?3").map_err(database("sqlite.history"))?;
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
    fn stopping_preserves_unidentified_tool_events() -> Result<()> {
        use char_api::{ToolAction, ToolActivity, ToolPhase};
        let dir = tempfile::tempdir().unwrap();
        let mut db = Sqlite::open(&dir.path().join("state.sqlite3"))?;
        let id = db.create_in("test", "test", None)?.id;
        db.write(
            id,
            Activity::Running,
            Write::Begin {
                input: &Input::Message("test".into()),
                setup: &Default::default(),
                receipt: None,
                create: None,
            },
        )?;
        for phase in [ToolPhase::Running, ToolPhase::Completed] {
            let row = ToolActivity {
                call_id: String::new(),
                phase,
                action: ToolAction::Command {
                    command: "pwd".into(),
                    read: true,
                },
                duration_ms: None,
                exit_code: None,
                description: None,
                input: None,
                details: None,
                output: None,
            };
            db.write(
                id,
                Activity::Running,
                Write::Tool {
                    row: &row,
                    full: None,
                },
            )?;
        }
        db.write(id, Activity::Idle, Write::Stop)?;
        let phases: Vec<_> = db
            .history(id, None, 10)?
            .into_iter()
            .filter_map(|i| i.info.tool.map(|t| t.phase))
            .collect();
        assert_eq!(phases, [ToolPhase::Running, ToolPhase::Completed]);
        Ok(())
    }

    #[test]
    fn closing_the_owner_releases_the_profile_with_a_duplicate_descriptor() -> Result<()> {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.sqlite3");
        let owner = Sqlite::open(&path)?;
        let duplicate = owner._lock.0.try_clone().unwrap();
        assert_eq!(Sqlite::open(&path).err().unwrap().site, "profile.lock");
        drop(owner);
        let next = Sqlite::open(&path)?;
        drop(duplicate);
        assert_eq!(Sqlite::open(&path).err().unwrap().site, "profile.lock");
        drop(next);
        Ok(())
    }

    #[test]
    fn migration_keeps_existing_conversations_bound_and_drafts_configurable() -> Result<()> {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("old.sqlite3");
        let db = Connection::open(&path).unwrap();
        db.execute_batch(include_str!("../migrations/001.sql"))
            .unwrap();
        db.execute_batch(include_str!("../migrations/002.sql"))
            .unwrap();
        db.execute_batch(
            "
            INSERT INTO sessions(harness,title,workspace,draft) VALUES
              ('h','active','/original',''),('h','draft','/other','unsent');
            INSERT INTO items(session,kind,body) VALUES(1,'user','hello');
        ",
        )
        .unwrap();
        drop(db);
        let store = Sqlite::open(&path)?;
        let old = store.history(1, None, 5)?;
        assert_eq!(old[0].text, "hello");
        assert_eq!(old[0].info, Default::default());
        assert!(store.session(1)?.setup.started);
        assert_eq!(store.session(1)?.project(), Some(Path::new("/original")));
        assert!(!store.session(2)?.setup.started);
        assert_eq!(store.draft(2)?, "unsent");
        Ok(())
    }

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
    fn long_tool_details_are_scoped_to_their_session_and_survive_reopening() -> Result<()> {
        use char_api::{ToolAction, ToolActivity, ToolPhase, client::TOOL_CHUNK};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.sqlite3");
        let mut db = Sqlite::open(&path)?;
        let id = db.create_in("harness", "session", None)?.id;
        let full = ToolActivity {
            call_id: "read".into(),
            phase: ToolPhase::Completed,
            action: ToolAction::Command {
                command: "長".repeat(2000),
                read: true,
            },
            input: None,
            output: Some("🪐".repeat(TOOL_CHUNK)),
            description: None,
            details: None,
            exit_code: Some(0),
            duration_ms: None,
        };
        let row = full.preview().unwrap();
        db.write(
            id,
            Activity::Idle,
            Write::Tool {
                row: &row,
                full: Some(&full),
            },
        )?;
        drop(db);
        let db = Sqlite::open(&path)?;
        let page = db.history(id, None, 1)?;
        assert_eq!(page[0].info.tool.as_deref(), Some(&row));
        let key = row.details.unwrap();
        assert!(db.tool_chunk(id + 1, key, 0).is_err());
        let mut bytes = Vec::new();
        loop {
            let chunk = db.tool_chunk(id, key, bytes.len())?;
            if chunk.is_empty() {
                break;
            }
            assert!(chunk.len() <= TOOL_CHUNK);
            bytes.extend(chunk);
        }
        assert_eq!(
            serde_json::from_slice::<ToolActivity>(&bytes).unwrap(),
            full
        );
        Ok(())
    }

    #[test]
    fn failed_archive_writes_do_not_mark_work_complete() -> Result<()> {
        let dir = tempfile::tempdir().unwrap();
        let mut db = Sqlite::open(&dir.path().join("test.sqlite3"))?;
        let id = db.create_in("harness", "session", None)?.id;
        let input = Input::Message("do something".into());
        let rev = db.write(
            id,
            Activity::Running,
            Write::Begin {
                input: &input,
                setup: &Default::default(),
                receipt: None,
                create: None,
            },
        )?;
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
