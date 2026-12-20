//! Values shared by the runtime, clients and plugins. No wire or storage format.
pub mod client;
use serde::{Deserialize, Serialize};
use std::fmt;

pub type SessionId = i64;
pub type Result<T> = std::result::Result<T, Failure>;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub message: String,
    pub site: String,
    pub condition: String,
}

impl Failure {
    pub fn new(site: &'static str, message: &'static str, condition: impl ToString) -> Self {
        Self {
            site: site.into(),
            message: message.into(),
            condition: condition.to_string(),
        }
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Failure {}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Activity {
    Idle,
    Running,
    AwaitingApproval,
    Interrupted,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Session {
    pub id: SessionId,
    pub title: String,
    pub workspace: Option<std::path::PathBuf>,
    #[serde(default)]
    pub setup: Box<Setup>,
    pub preview: Option<String>,
    pub harness: String,
    pub activity: Activity,
    pub revision: i64,
    pub guard: client::Guard,
}

/// The project stays fixed when a hook changes the agent's working directory.
impl Session {
    pub fn project(&self) -> Option<&std::path::Path> {
        self.setup.origin.as_deref().or(self.workspace.as_deref())
    }
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Setup {
    pub options: std::collections::BTreeMap<String, String>,
    pub started: bool,
    pub archived: bool,
    pub origin: Option<std::path::PathBuf>,
    pub bindings: Vec<Binding>,
}

/// Opaque plugin state, independent of the harness checkpoint.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Binding {
    pub plugin: String,
    pub folder: std::path::PathBuf,
    pub data: String,
    pub retained: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    User,
    Assistant,
    Tool,
    Steering,
    Approval,
    Decision,
    Event,
    Status,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub id: i64,
    pub kind: Kind,
    pub text: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy)]
pub struct Capabilities {
    pub streaming: bool,
    pub steering: bool,
    pub cancellation: bool,
    pub approvals: bool,
    pub resume: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum Input {
    Message(String),
    Event {
        source: String,
        key: String,
        text: String,
    },
}

impl Input {
    pub fn text(&self) -> &str {
        match self {
            Self::Message(text) | Self::Event { text, .. } => text,
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum Command {
    Configure {
        plugin: String,
        value: String,
    },
    /// Set up this session without changing the project's defaults.
    ConfigureOnce {
        plugin: String,
        value: String,
    },
    Archive,
    Restore,
    SaveDraft(String),
    Submit(Input),
    Steer(String),
    Decide(bool),
    Stop,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub enum Change {
    SetupChanged,
    CleanupFailed(Failure),
    DraftSaved,
    Duplicate,
    Added(Kind, String),
    Delta(String),
    Checkpoint,
    Failed(Failure),
    Finished,
}

/// Changes are scoped to one session. A missed revision calls for a fresh snapshot.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Update {
    pub session: SessionId,
    pub revision: i64,
    pub change: Change,
}
