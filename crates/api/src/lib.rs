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
    /// Unix milliseconds on the owning runtime. Zero for pre-timing history.
    #[serde(default)]
    pub updated_ms: i64,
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
#[serde(rename_all = "camelCase")]
pub struct ToolActivity {
    pub call_id: String,
    pub phase: ToolPhase,
    pub action: ToolAction,
    pub duration_ms: Option<u64>,
    pub exit_code: Option<i64>,
    /// Optional harness description. Raw details stay out of UI plugin projections.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Additional input (e.g. MCP arguments) beyond the typed action.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<String>,
    /// Reference to the full record if this is a bounded history preview.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<client::Uuid>,
    pub output: Option<String>,
}
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ToolPhase {
    Running,
    Completed,
    Failed,
    Interrupted,
}
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ToolAction {
    Command { command: String, read: bool },
    Edit { paths: Vec<String> },
    Mcp { server: String, tool: String },
    Search { query: String },
}
impl ToolActivity {
    /// Keep large payloads out of timeline pages and live notifications.
    pub fn preview(&self) -> Option<Self> {
        fn shorten(s: &str, limit: usize) -> String {
            if let Some((end, _)) = s.char_indices().nth(limit) {
                format!("{}…", &s[..end])
            } else {
                s.into()
            }
        }
        let action = match &self.action {
            ToolAction::Command { command, read } => ToolAction::Command {
                command: shorten(command, 1024),
                read: *read,
            },
            ToolAction::Search { query } => ToolAction::Search {
                query: shorten(query, 1024),
            },
            ToolAction::Edit { paths } => ToolAction::Edit {
                paths: paths.iter().take(32).map(|s| shorten(s, 512)).collect(),
            },
            other => other.clone(),
        };
        let input = self.input.as_deref().map(|s| shorten(s, 1024));
        let output = self.output.as_deref().map(|s| shorten(s, 4096));
        if action == self.action && input == self.input && output == self.output {
            return None;
        }
        Some(Self {
            action,
            input,
            output,
            details: Some(client::Uuid::new_v4()),
            call_id: self.call_id.clone(),
            phase: self.phase,
            duration_ms: self.duration_ms,
            exit_code: self.exit_code,
            description: self.description.clone(),
        })
    }

    pub fn summary(&self) -> String {
        let action = match &self.action {
            ToolAction::Command { command, .. } => command.clone(),
            ToolAction::Edit { paths } => format!("Edit {}", paths.join(", ")),
            ToolAction::Mcp { server, tool } => format!("{server} / {tool}"),
            ToolAction::Search { query } => format!("Search {query}"),
        };
        let status = match self.phase {
            ToolPhase::Running => "running",
            ToolPhase::Completed => "completed",
            ToolPhase::Failed => "failed",
            ToolPhase::Interrupted => "interrupted",
        };
        format!(
            "{status} · {}",
            action.chars().take(500).collect::<String>()
        )
    }
}
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
pub struct ItemInfo {
    #[serde(default)]
    pub turn: Option<i64>,
    #[serde(default)]
    pub created_ms: i64,
    #[serde(default)]
    pub updated_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<Box<ToolActivity>>,
}
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Item {
    #[serde(flatten)]
    pub info: ItemInfo,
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
    Configure { plugin: String, value: String },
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
    Tool(Box<ToolActivity>),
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
