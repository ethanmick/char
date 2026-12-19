//! The application boundary. Each connection observes summaries and at most one full timeline.
use super::*;
use std::path::PathBuf;
pub use uuid::Uuid;
pub type RuntimeId = Uuid;
pub type OperationId = Uuid;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SessionRef {
    pub runtime: RuntimeId,
    pub session: SessionId,
}
impl fmt::Display for SessionRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}-{}", self.runtime, self.session)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct WorkspaceRef {
    pub runtime: RuntimeId,
    pub workspace: Uuid,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Workspace {
    pub id: WorkspaceRef,
    pub path: PathBuf,
}

// Run and request IDs are the session revisions that introduced them, never reused.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Guard {
    pub run: Option<i64>,
    pub approval: Option<i64>,
    pub draft: i64,
    #[serde(default)]
    pub setup: i64,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Catalog {
    pub runtime: RuntimeId,
    pub default_harness: String,
    pub harnesses: std::collections::BTreeMap<String, Capabilities>,
    pub workspaces: Vec<Workspace>,
    pub sessions: Vec<Session>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Page {
    pub items: Vec<Item>,
    pub older: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Snapshot {
    pub session: Session,
    pub page: Page,
    pub draft: String,
    #[serde(default)]
    pub worktree: Option<Box<WorktreePicker>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorktreePicker {
    pub plugin: String,
    pub local: String,
    pub current: String,
    pub branches: Vec<(String, String)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Folders {
    pub path: PathBuf,
    pub children: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Request {
    Browse(RuntimeId, Option<PathBuf>),
    Register(RuntimeId, PathBuf),
    Catalog,
    Open(SessionRef),
    History(SessionRef, Option<i64>, usize),
    Create {
        operation: OperationId,
        workspace: WorkspaceRef,
        harness: String,
        title: String,
    },
    Command {
        operation: OperationId,
        target: SessionRef,
        expected: Guard,
        command: Command,
    },
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Reply {
    Folders(Folders),
    Registered(Workspace),
    Catalog(Catalog),
    Open(Snapshot),
    History(Page),
    Created(SessionRef),
    Accepted(Update),
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Notice {
    // Avoid resending metadata, paths or the original prompt for every token.
    Delta {
        session: SessionId,
        revision: i64,
        text: String,
    },
    Changed {
        session: Box<Session>,
        change: Option<Change>,
        draft: Option<String>,
    },
    Gap,
    /// A nonfatal service issue for the embedded owner.
    Warning(Failure),
    /// Last diagnostic before the runtime stops.
    Stopped(Failure),
}
