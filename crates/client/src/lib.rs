//! Transport-neutral, single-runtime application client. A caller owns its selection.
use char_api::{client::*, *};
use std::{
    path::Path,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, TryRecvError},
    },
    time::Duration,
};

pub fn offline(reason: impl ToString) -> Failure {
    Failure::new(
        "client.offline",
        "Connection lost. Reconnect and check the session before retrying.",
        reason,
    )
}
pub fn unexpected() -> Failure {
    Failure::new(
        "client.reply",
        "Update Char on both machines and reconnect.",
        "unexpected response type",
    )
}

pub trait Endpoint: Send {
    fn call(&self, request: Request) -> Result<Reply>;
}

pub struct Publisher {
    tx: mpsc::SyncSender<Notice>,
    gap: Arc<AtomicBool>,
    stopped: Arc<OnceLock<Failure>>,
}
pub struct Inbox {
    rx: mpsc::Receiver<Notice>,
    gap: Arc<AtomicBool>,
    stopped: Arc<OnceLock<Failure>>,
}
pub fn subscription() -> (Publisher, Inbox) {
    let (tx, rx) = mpsc::sync_channel(128);
    let stopped = Arc::new(OnceLock::new());
    let gap = Arc::new(AtomicBool::new(false));
    (
        Publisher {
            tx,
            gap: gap.clone(),
            stopped: stopped.clone(),
        },
        Inbox { rx, gap, stopped },
    )
}
impl Publisher {
    pub fn push(&self, notice: Notice) {
        // A terminal diagnostic must survive even a full or lagging queue.
        if let Notice::Stopped(error) = &notice {
            let _ = self.stopped.set(error.clone());
        }
        if let Err(mpsc::TrySendError::Full(_)) = self.tx.try_send(notice) {
            self.gap.store(true, Ordering::Release)
        }
    }
}
impl Inbox {
    pub fn failure(&self) -> Option<Failure> {
        self.stopped.get().cloned()
    }
    pub fn next_change(&self, wait: Duration) -> Result<Option<Notice>> {
        if let Some(error) = self.failure() {
            return Err(error);
        }
        if self.gap.swap(false, Ordering::AcqRel) {
            for _ in self.rx.try_iter().take(128) {}
            return Ok(Some(Notice::Gap));
        }
        if wait.is_zero() {
            return match self.rx.try_recv() {
                Ok(n) => Ok(Some(n)),
                Err(TryRecvError::Empty) => Ok(None),
                Err(_) => Err(offline("subscription ended")),
            };
        }
        match self.rx.recv_timeout(wait) {
            Ok(n) => Ok(Some(n)),
            Err(mpsc::RecvTimeoutError::Timeout) => Ok(None),
            Err(_) => Err(offline("subscription ended")),
        }
    }
}

pub struct Client {
    pub runtime: RuntimeId,
    pub endpoint: Box<dyn Endpoint>,
    pub inbox: Inbox,
}
impl Client {
    pub fn target(&self, session: SessionId) -> SessionRef {
        SessionRef {
            runtime: self.runtime,
            session,
        }
    }
    pub fn register(&self, path: &Path) -> Result<Workspace> {
        match self
            .endpoint
            .call(Request::Register(self.runtime, path.into()))?
        {
            Reply::Registered(w) if w.id.runtime == self.runtime => Ok(w),
            _ => Err(unexpected()),
        }
    }
    pub fn browse(&self, path: Option<std::path::PathBuf>) -> Result<Folders> {
        match self.endpoint.call(Request::Browse(self.runtime, path))? {
            Reply::Folders(f) => Ok(f),
            _ => Err(unexpected()),
        }
    }
    pub fn catalog(&self) -> Result<Catalog> {
        match self.endpoint.call(Request::Catalog)? {
            Reply::Catalog(c) if c.runtime == self.runtime => Ok(c),
            _ => Err(unexpected()),
        }
    }
    pub fn open(&self, id: SessionId) -> Result<Snapshot> {
        match self.endpoint.call(Request::Open(self.target(id)))? {
            Reply::Open(s) if s.session.id == id => Ok(s),
            _ => Err(unexpected()),
        }
    }
    pub fn page(&self, id: SessionId, before: Option<i64>, limit: usize) -> Result<Page> {
        match self
            .endpoint
            .call(Request::History(self.target(id), before, limit))?
        {
            Reply::History(p) => Ok(p),
            _ => Err(unexpected()),
        }
    }
    pub fn create(
        &self,
        workspace: WorkspaceRef,
        harness: &str,
        title: &str,
        operation: OperationId,
    ) -> Result<SessionRef> {
        match self.endpoint.call(Request::Create {
            operation,
            workspace,
            harness: harness.into(),
            title: title.into(),
        })? {
            Reply::Created(id) if id.runtime == self.runtime => Ok(id),
            _ => Err(unexpected()),
        }
    }
    pub fn start_worktree(
        &self,
        workspace: WorkspaceRef,
        text: String,
        operation: OperationId,
    ) -> Result<SessionRef> {
        match self.endpoint.call(Request::StartWorktree {
            operation,
            workspace,
            text,
        })? {
            Reply::Created(id) if id.runtime == self.runtime => Ok(id),
            _ => Err(unexpected()),
        }
    }
    pub fn command(
        &self,
        target: SessionRef,
        expected: Guard,
        command: Command,
        operation: OperationId,
    ) -> Result<Update> {
        match self.endpoint.call(Request::Command {
            operation,
            target,
            expected,
            command,
        })? {
            Reply::Accepted(u) if u.session == target.session => Ok(u),
            _ => Err(unexpected()),
        }
    }
}
pub mod directory;

/// Local streaming IDs are negative. Older-page cursors always use persisted rows.
pub fn append(items: &mut Vec<Item>, change: &Change) {
    append_timed(items, change, None, 0)
}

pub fn append_timed(items: &mut Vec<Item>, change: &Change, turn: Option<i64>, time: i64) {
    let summary;
    let mut info = ItemInfo {
        turn,
        created_ms: time,
        updated_ms: time,
        tool: None,
    };
    let (kind, text) = match change {
        Change::Delta(delta) => {
            if let Some(item) = items.last_mut()
                && item.kind == Kind::Assistant
            {
                item.text.push_str(delta);
                item.info.updated_ms = item.info.updated_ms.max(time);
                return;
            }
            (Kind::Assistant, delta)
        }
        Change::Tool(tool) => {
            info.tool = Some(tool.clone());
            summary = tool.summary();
            (Kind::Tool, &summary)
        }
        Change::Added(kind, text) => (*kind, text),
        Change::Failed(e) => (Kind::Status, &e.message),
        _ => return,
    };
    items.push(Item {
        info,
        id: -(items.len() as i64) - 1,
        kind,
        text: text.clone(),
    })
}
pub mod routes;

/// The shortest path suffix that distinguishes this checkout on its host.
pub fn workspace_name(workspaces: &[Workspace], path: &Path) -> String {
    for parent in path.ancestors().skip(1) {
        if let Ok(suffix) = path.strip_prefix(parent)
            && !workspaces
                .iter()
                .any(|w| w.path != path && w.path.ends_with(suffix))
        {
            return suffix.display().to_string();
        }
    }
    path.display().to_string()
}
