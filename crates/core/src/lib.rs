//! The host drives this single-writer runtime from a worker or its CLI event loop.
use char_api::client::{Guard, OperationId};
mod lifecycle;
use char_api::{
    Activity, Capabilities, Change, Command, Failure, Input, Item, Kind, Result, Session,
    SessionId, Setup, Update,
};
pub use lifecycle::SessionHook;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// Stable, length-delimited intent. No wire encoding or second copy of the prompt.
pub struct Receipt {
    pub operation: OperationId,
    pub fingerprint: [u8; 32],
}
impl Receipt {
    fn new(operation: OperationId, parts: &[&str]) -> Self {
        let mut hash = Sha256::new();
        for part in parts {
            hash.update((part.len() as u64).to_be_bytes());
            hash.update(part.as_bytes());
        }
        Self {
            operation,
            fingerprint: hash.finalize().into(),
        }
    }
}

/// An opaque harness checkpoint. Only the owning plugin interprets its contents.
pub struct Archive {
    pub format: String,
    pub bytes: Vec<u8>,
}

pub enum Write<'a> {
    Harness(&'a str),
    Draft(&'a str),
    Setup(&'a Setup, Option<(&'a str, &'a str)>),
    Begin {
        input: &'a Input,
        setup: &'a Setup,
        receipt: Option<&'a Receipt>,
        create: Option<&'a Session>,
    },
    Record(Kind, &'a str),
    Tool {
        row: &'a char_api::ToolActivity,
        full: Option<&'a char_api::ToolActivity>,
    },
    Delta(&'a str),
    Snapshot(&'a Archive),
    Checkpoint(&'a Archive),
    Failed {
        message: &'a str,
        restore_input: bool,
    },
    Finish(Option<&'a Archive>),
    Stop,
}

pub trait Storage {
    fn lookup(&self, receipt: &Receipt) -> Result<Option<(SessionId, i64)>>;
    fn create_in(
        &mut self,
        harness: &str,
        title: &str,
        folder: Option<&std::path::Path>,
    ) -> Result<Session> {
        self.create_once(harness, title, folder, None)
    }
    /// Plan an uncommitted session under the runtime's single-writer guarantee.
    fn plan(&self, harness: &str, title: &str, folder: &std::path::Path) -> Result<Session>;
    fn create_once(
        &mut self,
        harness: &str,
        title: &str,
        folder: Option<&std::path::Path>,
        receipt: Option<&Receipt>,
    ) -> Result<Session>;
    fn sessions(&self) -> Result<Vec<Session>>;
    fn session(&self, id: SessionId) -> Result<Session>;
    fn draft(&self, id: SessionId) -> Result<String>;
    fn history(&self, id: SessionId, before: Option<i64>, limit: usize) -> Result<Vec<Item>>;
    fn archive(&self, id: SessionId) -> Result<Option<Archive>>;
    fn delivered(&self, id: SessionId, source: &str, key: &str, text: &str) -> Result<bool>;
    /// Atomically record the change, activity and new session revision.
    fn write(&mut self, id: SessionId, activity: Activity, write: Write<'_>) -> Result<i64>;
}

pub trait Harness: Send {
    fn id(&self) -> &'static str;
    fn capabilities(&self) -> Capabilities;
    /// Prepare a run without dispatching work until the first poll.
    fn prepare(
        &self,
        session: &Session,
        input: &Input,
        archive: Option<Archive>,
    ) -> Result<Box<dyn Run>>;
}

pub enum Output {
    Pending,
    Text(String),
    /// Start a distinct agent message even immediately after another.
    Message(String),
    Approval(String),
    Tool(String),
    Activity(Box<char_api::ToolActivity>),
    /// A complete, replaceable checkpoint. Supersedes prior snapshots of this format.
    Snapshot(Archive),
    Checkpoint(Archive),
    Rejected(Failure),
    Failed(Failure),
    Complete(Option<Archive>),
}

/// Each call must return promptly. A harness with blocking I/O owns its worker.
pub trait Run: Send {
    /// Reconcile inputs already recorded before a previous run was interrupted.
    fn recover(&mut self, _storage: &dyn Storage, _id: SessionId) -> Result<()> {
        Ok(())
    }
    fn poll(&mut self) -> Output;
    fn accepts_steering(&self) -> bool {
        true
    }
    fn steer(&mut self, text: &str);
    fn decide(&mut self, allowed: bool);
    fn cancel(&mut self);
}

pub struct Runtime<S> {
    store: S,
    hooks: Vec<Box<dyn SessionHook>>,
    harnesses: BTreeMap<&'static str, Box<dyn Harness>>,
    runs: BTreeMap<SessionId, Box<dyn Run>>,
}

fn invalid(condition: &str) -> Failure {
    Failure::new(
        "session.command",
        "That action is unavailable. Check the session status or use /help.",
        condition,
    )
}

fn nonempty(text: &str) -> Result<()> {
    if text.trim().is_empty() {
        return Err(Failure::new(
            "session.input",
            "Enter some text first.",
            "empty input",
        ));
    }
    Ok(())
}

impl<S: Storage> Runtime<S> {
    pub fn new(store: S) -> Self {
        Self {
            store,
            hooks: vec![],
            harnesses: BTreeMap::new(),
            runs: BTreeMap::new(),
        }
    }

    /// Includes runs waiting for a decision with no clients attached.
    pub fn has_active_runs(&self) -> bool {
        !self.runs.is_empty()
    }
    pub fn storage(&self) -> &S {
        &self.store
    }
    pub fn harnesses(&self) -> BTreeMap<String, Capabilities> {
        self.harnesses
            .iter()
            .map(|(id, h)| (id.to_string(), h.capabilities()))
            .collect()
    }

    pub fn create_once(
        &mut self,
        operation: OperationId,
        harness: &str,
        title: &str,
        folder: &std::path::Path,
    ) -> Result<SessionId> {
        let receipt = Receipt::new(
            operation,
            &[
                "create",
                harness,
                title,
                folder
                    .to_str()
                    .ok_or_else(|| invalid("workspace encoding"))?,
            ],
        );
        if let Some((id, _)) = self.store.lookup(&receipt)? {
            return Ok(id);
        }
        self.harness(harness)?;
        nonempty(title)?;
        Ok(self
            .store
            .create_once(harness, title, Some(folder), Some(&receipt))?
            .id)
    }

    pub fn register(&mut self, harness: impl Harness + 'static) -> Result<()> {
        if self.harnesses.contains_key(harness.id()) {
            return Err(invalid("duplicate harness registration"));
        }
        self.harnesses.insert(harness.id(), Box::new(harness));
        Ok(())
    }

    fn harness(&self, name: &str) -> Result<&dyn Harness> {
        self.harnesses.get(name).map(Box::as_ref).ok_or_else(|| Failure::new(
            "harness.lookup", "This harness is unavailable. Restore the plugin or choose another for new sessions.", name))
    }

    pub fn capabilities(&self, name: &str) -> Result<Capabilities> {
        Ok(self.harness(name)?.capabilities())
    }

    pub fn create(&mut self, harness: &str, title: &str) -> Result<Session> {
        self.create_in(harness, title, std::env::current_dir().ok().as_deref())
    }

    pub fn create_in(
        &mut self,
        harness: &str,
        title: &str,
        folder: Option<&std::path::Path>,
    ) -> Result<Session> {
        self.harness(harness)?;
        nonempty(title)?;
        self.store.create_in(harness, title, folder)
    }

    pub fn sessions(&self) -> Result<Vec<Session>> {
        self.store.sessions()
    }
    pub fn session(&self, id: SessionId) -> Result<Session> {
        self.store.session(id)
    }
    pub fn draft(&self, id: SessionId) -> Result<String> {
        self.store.draft(id)
    }
    pub fn history(&self, id: SessionId, before: Option<i64>, limit: usize) -> Result<Vec<Item>> {
        self.store.history(id, before, limit.min(200))
    }

    /// Apply the caller's observed preconditions on the single writer, before any side effect.
    pub fn checked(
        &mut self,
        id: SessionId,
        expected: Guard,
        operation: OperationId,
        command: Command,
    ) -> Result<Update> {
        let receipt = if let Command::Submit(input) = &command {
            let id_text = id.to_string();
            let version = expected.draft.to_string();
            let signature = match input {
                Input::Message(text) => {
                    Receipt::new(operation, &["submit", &id_text, &version, text])
                }
                Input::Event { source, key, text } => {
                    Receipt::new(operation, &["event", &id_text, source, key, text])
                }
            };
            if let Some((session, revision)) = self.store.lookup(&signature)? {
                return Ok(Update {
                    session,
                    revision,
                    change: Change::Duplicate,
                });
            }
            Some(signature)
        } else {
            None
        };
        let guard = self.session(id)?.guard;
        match &command {
            Command::Configure { .. }
            | Command::Archive
            | Command::Restore
            | Command::Submit(_)
                if guard.setup != expected.setup =>
            {
                return Err(Failure::new(
                    "session.setup.changed",
                    "The workspace changed on another device. Reopen the chat before continuing.",
                    "setup revision mismatch",
                ));
            }
            Command::Stop | Command::Steer(_) | Command::Decide(_)
                if expected.run.is_none() || guard.run != expected.run =>
            {
                return Err(invalid("run changed"));
            }
            Command::Decide(_)
                if guard.approval != expected.approval || expected.approval.is_none() =>
            {
                return Err(invalid("request changed"));
            }
            Command::SaveDraft(_) | Command::Submit(Input::Message(_)) | Command::Steer(_)
                if guard.draft != expected.draft =>
            {
                return Err(Failure::new(
                    "draft.conflict",
                    "The draft changed on another device. Copy your edits and reopen the chat to compare them.",
                    "draft version mismatch",
                ));
            }
            _ => {}
        }
        self.apply(id, command, receipt.as_ref())
    }

    pub fn dispatch(&mut self, id: SessionId, command: Command) -> Result<Update> {
        self.apply(id, command, None)
    }
    fn apply(
        &mut self,
        id: SessionId,
        command: Command,
        receipt: Option<&Receipt>,
    ) -> Result<Update> {
        let mut session = self.session(id)?;
        if session.setup.archived && !matches!(command, Command::Archive | Command::Restore) {
            return Err(Failure::new(
                "session.archived",
                "Restore this chat before continuing.",
                "command on archived session",
            ));
        }
        let state = session.activity;
        let (revision, change) = match command {
            Command::Configure { plugin, value } => (
                self.configure(&mut session, plugin, value)?,
                Change::SetupChanged,
            ),
            Command::Archive | Command::Restore => {
                self.set_archived(&mut session, matches!(command, Command::Archive))?
            }
            Command::SaveDraft(text) => (
                self.store.write(id, state, Write::Draft(&text))?,
                Change::DraftSaved,
            ),
            Command::Submit(input) => {
                nonempty(input.text())?;
                let kind = match &input {
                    Input::Message(_) => Kind::User,
                    Input::Event { source, key, text } => {
                        nonempty(source)?;
                        nonempty(key)?;
                        if self.store.delivered(id, source, key, text)? {
                            return Ok(Update {
                                session: id,
                                revision: session.revision,
                                change: Change::Duplicate,
                            });
                        }
                        Kind::Event
                    }
                };
                if self.runs.contains_key(&id) {
                    return Err(Failure::new(
                        "session.busy",
                        "Work is in progress. Steer it or stop it first.",
                        "submit while active",
                    ));
                }
                let harness = self.harness(&session.harness)?;
                let archive = self.store.archive(id)?;
                if archive.is_some() && !harness.capabilities().resume {
                    return Err(invalid("resume unsupported"));
                }
                let revision = self.begin(session, &input, archive, receipt, false)?;
                (revision, Change::Added(kind, input.text().to_owned()))
            }
            control => {
                let caps = self.capabilities(&session.harness)?;
                let run = self
                    .runs
                    .get_mut(&id)
                    .ok_or_else(|| invalid("control requires active work"))?;
                match control {
                    Command::Steer(text) if caps.steering => {
                        nonempty(&text)?;
                        if !run.accepts_steering() {
                            return Err(Failure::new(
                                "session.steer.late",
                                "This reply just finished. Send your message again to start a new turn.",
                                "work ended before steering could be queued",
                            ));
                        }
                        let rev =
                            self.store
                                .write(id, state, Write::Record(Kind::Steering, &text))?;
                        run.steer(&text);
                        (rev, Change::Added(Kind::Steering, text))
                    }
                    Command::Decide(yes)
                        if caps.approvals && state == Activity::AwaitingApproval =>
                    {
                        let text = if yes { "Allowed" } else { "Denied" };
                        let rev = self.store.write(
                            id,
                            Activity::Running,
                            Write::Record(Kind::Decision, text),
                        )?;
                        run.decide(yes);
                        (rev, Change::Added(Kind::Decision, text.into()))
                    }
                    Command::Stop if caps.cancellation => {
                        let rev = self.store.write(id, Activity::Idle, Write::Stop)?;
                        run.cancel();
                        self.runs.remove(&id);
                        (rev, Change::Added(Kind::Status, "Stopped".into()))
                    }
                    _ => return Err(invalid("unsupported control or no pending request")),
                }
            }
        };
        Ok(Update {
            session: id,
            revision,
            change,
        })
    }

    /// Advance each active session once, including sessions without a visible client.
    pub fn tick(&mut self) -> Result<Vec<Update>> {
        let mut updates = vec![];
        let mut finished = vec![];
        for (&id, run) in &mut self.runs {
            let (revision, change) = match run.poll() {
                Output::Pending => continue,
                Output::Message(body) => {
                    let revision = self.store.write(
                        id,
                        Activity::Running,
                        Write::Record(Kind::Assistant, &body),
                    )?;
                    (revision, Change::Added(Kind::Assistant, body))
                }
                Output::Text(delta) => {
                    let rev = self
                        .store
                        .write(id, Activity::Running, Write::Delta(&delta))?;
                    (rev, Change::Delta(delta))
                }
                Output::Snapshot(archive) => {
                    let rev = self
                        .store
                        .write(id, Activity::Running, Write::Snapshot(&archive))?;
                    (rev, Change::Checkpoint)
                }
                Output::Checkpoint(archive) => {
                    let rev =
                        self.store
                            .write(id, Activity::Running, Write::Checkpoint(&archive))?;
                    (rev, Change::Checkpoint)
                }
                failure @ (Output::Rejected(_) | Output::Failed(_)) => {
                    let (error, restore_input) = match failure {
                        Output::Rejected(e) => (e, true),
                        Output::Failed(e) => (e, false),
                        _ => unreachable!(),
                    };
                    let rev = self.store.write(
                        id,
                        Activity::Interrupted,
                        Write::Failed {
                            message: &error.message,
                            restore_input,
                        },
                    )?;
                    finished.push(id);
                    (rev, Change::Failed(error))
                }
                Output::Activity(tool) => {
                    let (row, full) = match tool.preview() {
                        Some(preview) => (Box::new(preview), Some(tool)),
                        None => (tool, None),
                    };
                    let rev = self.store.write(
                        id,
                        Activity::Running,
                        Write::Tool {
                            row: &row,
                            full: full.as_deref(),
                        },
                    )?;
                    (rev, Change::Tool(row))
                }
                Output::Tool(text) => {
                    let rev = self.store.write(
                        id,
                        Activity::Running,
                        Write::Record(Kind::Tool, &text),
                    )?;
                    (rev, Change::Added(Kind::Tool, text))
                }
                Output::Approval(prompt) => {
                    let rev = self.store.write(
                        id,
                        Activity::AwaitingApproval,
                        Write::Record(Kind::Approval, &prompt),
                    )?;
                    (rev, Change::Added(Kind::Approval, prompt))
                }
                Output::Complete(archive) => {
                    let rev =
                        self.store
                            .write(id, Activity::Idle, Write::Finish(archive.as_ref()))?;
                    finished.push(id);
                    (rev, Change::Finished)
                }
            };
            updates.push(Update {
                session: id,
                revision,
                change,
            });
        }
        for id in finished {
            self.runs.remove(&id);
        }
        Ok(updates)
    }
}
