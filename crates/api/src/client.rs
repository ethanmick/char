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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub views: Vec<ViewSpec>,
    pub runtime: RuntimeId,
    pub default_harness: String,
    /// Supports char.harness configuration before the first submission.
    #[serde(default)]
    pub can_choose_harness: bool,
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
    #[serde(default)]
    pub default_base: Option<String>,
    pub plugin: String,
    pub local: String,
    pub current: String,
    /// Checked-out local branch when the picker was loaded, independent of the chosen base.
    #[serde(default)]
    pub current_branch: Option<String>,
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
    WatchViews {
        runtime: RuntimeId,
        platform: String,
        sdk: u16,
        known: Vec<String>,
    },
    Open(SessionRef),
    History(SessionRef, Option<i64>, usize),
    ToolChunk(SessionRef, Uuid, usize),
    Create {
        operation: OperationId,
        workspace: WorkspaceRef,
        harness: String,
        title: String,
    },
    /// Create and submit in a fresh Git worktree as a single operation.
    StartWorktree {
        operation: OperationId,
        workspace: WorkspaceRef,
        text: String,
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
    Views(Vec<ViewBundle>),
    Open(Snapshot),
    History(Page),
    ToolChunk(Vec<u8>),
    Created(SessionRef),
    Accepted(Update),
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Notice {
    // Only sent to clients that explicitly subscribed.
    Views(Vec<ViewBundle>),
    // Avoid resending metadata, paths or the original prompt for every token.
    Delta {
        session: SessionId,
        revision: i64,
        text: String,
    },
    Changed {
        session: Box<Session>,
        change: Option<Change>,
        // Kept beside Added(Tool, summary) for protocol v1 clients.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tool: Option<Box<ToolActivity>>,
        draft: Option<String>,
    },
    Gap,
    /// A nonfatal service issue for the embedded owner.
    Warning(Failure),
    /// Last diagnostic before the runtime stops.
    Stopped(Failure),
}

pub const TOOL_CHUNK: usize = 128 * 1024;

pub const MAX_VIEW_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ViewSpec {
    pub plugin: String,
    pub platform: String,
    pub slot: String,
    pub sdk: u16,
    pub digest: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ViewBundle {
    pub spec: ViewSpec,
    // Omitted for content the subscriber already has.
    pub source: Option<String>,
}

pub fn view_digest(source: &str) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(source.as_bytes()))
}

#[cfg(test)]
mod harness_compatibility {
    use super::*;
    #[test]
    fn old_catalog_does_not_offer_harness_switching() {
        let runtime = Uuid::new_v4();
        let json = format!(
            r#"{{"runtime":"{runtime}","default_harness":"old","harnesses":{{}},"workspaces":[],"sessions":[]}}"#
        );
        let catalog: Catalog = serde_json::from_str(&json).unwrap();
        assert!(!catalog.can_choose_harness);
    }
}
