//! Non-blocking routing for workspace plugins. One independent connection per
//! runtime per view. Cloning a connection factory never shares a subscription.
use crate::{
    Client,
    directory::{Connector, Directory, Host},
};
use char_api::{client::*, *};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, mpsc},
    thread,
    time::Duration,
};

type Connect = Arc<dyn Fn() -> Result<Client> + Send + Sync>;

#[derive(Default)]
pub struct Routes {
    pub local: RuntimeId,
    pub embedded: bool,
    pub names: Vec<(RuntimeId, String)>,
    senders: HashMap<RuntimeId, mpsc::SyncSender<Action>>,
    connectors: HashMap<RuntimeId, Connect>,
}
pub enum Action {
    WatchViews(RuntimeId, String, u16, Vec<String>),
    Select(SessionRef),
    New(WorkspaceRef),
    Folder(RuntimeId, PathBuf),
    ResolveProject(RuntimeId, PathBuf),
    Browse(RuntimeId, Uuid, Option<PathBuf>),
    Earlier(SessionRef, i64),
    ToolDetails(SessionRef, Uuid),
    Run(SessionRef, Guard, Command),
    Retry,
}
pub enum Event {
    Views(RuntimeId, Vec<ViewBundle>),
    Connected(Catalog),
    Browsed(Uuid, Result<Folders>),
    Registered(Workspace),
    Open(SessionRef, Snapshot),
    Older(SessionRef, Page),
    ToolDetails(SessionRef, Uuid, Result<Box<ToolActivity>>),
    Delta(SessionRef, i64, String),
    Changed(RuntimeId, Session, Option<Change>, Option<String>),
    Saved(SessionRef, i64, String),
    Offline(RuntimeId, Failure),
    Warning(Failure),
    Accepted(SessionRef, i64),
    SaveError(SessionRef, Failure),
    CommandError(SessionRef, Failure),
    OpenError(RuntimeId, Failure),
    HistoryError(SessionRef, Failure),
}
pub type Driver = Box<dyn FnOnce(Box<dyn Fn(Event) + Send>) + Send>;
type Events = mpsc::SyncSender<Event>;
impl Routes {
    /// Add one independently reconnecting host, with no embedded runtime.
    pub fn add(&mut self, host: Host, connector: Arc<dyn Connector>) -> Driver {
        self.add_connection(
            host.runtime,
            host.name.clone(),
            Arc::new(move || connector.connect(&host)),
        )
    }

    fn add_connection(&mut self, runtime: RuntimeId, name: String, connect: Connect) -> Driver {
        let (tx, commands) = mpsc::sync_channel(64);
        self.senders.insert(runtime, tx);
        self.names.push((runtime, name));
        self.connectors.insert(runtime, connect.clone());
        Box::new(move |publish| {
            let (events, out) = mpsc::sync_channel(128);
            thread::spawn(move || reconnect(runtime, || connect(), commands, events));
            for event in out {
                publish(event);
            }
        })
    }

    /// Create a private observer with its own command and event queues. Its
    /// driver performs the actual attach asynchronously. A remote observer has
    /// no implicit local route, even when its parent also has a local runtime.
    pub fn observe(&self, runtime: RuntimeId) -> Result<(Self, Driver)> {
        let connect = self
            .connectors
            .get(&runtime)
            .ok_or_else(crate::unexpected)?;
        let (_, name) = self
            .names
            .iter()
            .find(|(id, _)| *id == runtime)
            .ok_or_else(crate::unexpected)?;
        let mut routes = Self::default();
        if runtime == self.local {
            routes.local = runtime;
            routes.embedded = self.embedded;
        }
        let driver = routes.add_connection(runtime, name.clone(), connect.clone());
        Ok((routes, driver))
    }

    pub fn remove(&mut self, id: RuntimeId) {
        self.senders.remove(&id);
        self.connectors.remove(&id);
        self.names.retain(|(runtime, _)| *runtime != id);
    }

    pub fn post(&self, id: RuntimeId, action: Action) -> Result<()> {
        let target = match &action {
            Action::Select(s)
            | Action::ToolDetails(s, _)
            | Action::Earlier(s, _)
            | Action::Run(s, ..) => s.runtime,
            Action::New(w) => w.runtime,
            Action::Folder(runtime, _)
            | Action::ResolveProject(runtime, _)
            | Action::Browse(runtime, ..) => *runtime,
            Action::WatchViews(runtime, ..) => *runtime,
            Action::Retry => id,
        };
        if target != id {
            return Err(crate::unexpected());
        }
        self.senders
            .get(&id)
            .ok_or_else(crate::unexpected)?
            .try_send(action)
            .map_err(|e| {
                Failure::new(
                    "client.queue",
                    "The connection is busy. Try again shortly.",
                    e,
                )
            })
    }
}

pub fn route(
    local: Client,
    embedded: bool,
    dir: Directory,
    connector: Arc<dyn Connector>,
    initial: Option<(SessionId, i64)>,
    reconnect_local: impl Fn() -> Result<Client> + Send + Sync + 'static,
) -> (Routes, Driver) {
    let reconnect_local: Connect = Arc::new(reconnect_local);
    let mut routes = Routes {
        local: local.runtime,
        embedded,
        names: vec![(local.runtime, "This Mac".into())],
        senders: HashMap::new(),
        connectors: HashMap::from([(local.runtime, reconnect_local.clone())]),
    };
    let (tx, rx) = mpsc::sync_channel(64);
    routes.senders.insert(local.runtime, tx);
    let (events, out) = mpsc::sync_channel(128);
    let mut remote = vec![];
    for host in dir.0 {
        if host.runtime == local.runtime {
            continue;
        }
        routes.names.push((host.runtime, host.name.clone()));
        let (tx, rx) = mpsc::sync_channel(64);
        routes.senders.insert(host.runtime, tx);
        let runtime = host.runtime;
        let connector = connector.clone();
        let connect: Connect = Arc::new(move || connector.connect(&host));
        routes.connectors.insert(runtime, connect.clone());
        remote.push((runtime, connect, rx));
    }
    let driver = Box::new(move |publish: Box<dyn Fn(Event) + Send>| {
        for (runtime, connect, commands) in remote {
            let events = events.clone();
            thread::spawn(move || reconnect(runtime, || connect(), commands, events));
        }
        let local_thread = thread::spawn(move || {
            if let Err(e) = drive(&local, &rx, &events, initial) {
                let runtime = local.runtime;
                let cause = local.inbox.failure().unwrap_or(e);
                drop(local);
                let _ = events.send(Event::Offline(runtime, cause));
                if embedded {
                    // There is no separate owner to attach to. Keep routing other
                    // hosts until the window releases its command senders.
                    while rx.recv().is_ok() {}
                } else {
                    reconnect(runtime, || reconnect_local(), rx, events);
                }
            }
        });
        // Disconnected SSH hosts may be in a handshake. Do not hold up local shutdown.
        loop {
            match out.recv_timeout(Duration::from_millis(40)) {
                Ok(event) => publish(event),
                Err(mpsc::RecvTimeoutError::Timeout) if !local_thread.is_finished() => {}
                _ => break,
            }
        }
        let _ = local_thread.join();
    });
    (routes, driver)
}
fn reconnect(
    runtime: RuntimeId,
    connect: impl Fn() -> Result<Client>,
    commands: mpsc::Receiver<Action>,
    events: Events,
) {
    loop {
        let result = connect().and_then(|client| {
            if client.runtime != runtime {
                return Err(crate::unexpected());
            }
            let catalog = client.catalog()?;
            // Discard any old intentions before announcing this new connection.
            while commands.try_recv().is_ok() {}
            let _ = events.send(Event::Connected(catalog));
            drive(&client, &commands, &events, None)
                .map_err(|e| client.inbox.failure().unwrap_or(e))
        });
        let Err(e) = result else { break };
        if events.send(Event::Offline(runtime, e)).is_err() {
            break;
        }
        match commands.recv_timeout(Duration::from_secs(8)) {
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Ok(Action::Retry) | Err(mpsc::RecvTimeoutError::Timeout) => {}
            Ok(_) => continue,
        }
    }
}
fn drive(
    client: &Client,
    rx: &mpsc::Receiver<Action>,
    events: &Events,
    initial: Option<(SessionId, i64)>,
) -> Result<()> {
    let runtime = client.runtime;
    let mut selected = initial.map(|s| s.0);
    let mut revision = initial.map(|s| s.1);
    loop {
        match rx.recv_timeout(Duration::from_millis(12)) {
            Ok(action) => {
                let result = handle(client, &action, events);
                match result {
                    Ok(Some(event)) => {
                        if let Event::Open(id, s) = &event {
                            selected = Some(id.session);
                            revision = Some(s.session.revision);
                        }
                        if events.send(event).is_err() {
                            return Ok(());
                        }
                    }
                    Ok(None) => {}
                    Err(e) if e.site == "client.offline" => return Err(e),
                    Err(e) => {
                        let error = match action {
                            Action::Run(id, _, Command::SaveDraft(_)) => Event::SaveError(id, e),
                            Action::Run(id, ..) => Event::CommandError(id, e),
                            Action::ToolDetails(id, key) => Event::ToolDetails(id, key, Err(e)),
                            Action::Earlier(id, _) => Event::HistoryError(id, e),
                            Action::ResolveProject(..) => Event::Warning(e),
                            _ => Event::OpenError(runtime, e),
                        };
                        let _ = events.send(error);
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        for _ in 0..128 {
            let Some(notice) = client.inbox.next_change(Duration::ZERO)? else {
                break;
            };
            match notice {
                Notice::Delta {
                    session,
                    revision: next,
                    text,
                } => {
                    if selected != Some(session) || revision.is_none_or(|r| next <= r) {
                        continue;
                    }
                    if revision.is_some_and(|r| next != r + 1) {
                        let _ = events.send(Event::Connected(client.catalog()?));
                        revision = None;
                    } else {
                        revision = Some(next);
                        let _ = events.send(Event::Delta(client.target(session), next, text));
                    }
                }
                Notice::Changed {
                    tool,
                    session,
                    change,
                    draft,
                } => {
                    if Some(session.id) == selected {
                        if revision.is_some_and(|r| session.revision <= r) {
                            continue;
                        }
                        if revision.is_some_and(|r| session.revision != r + 1) || change.is_none() {
                            let _ = events.send(Event::Connected(client.catalog()?));
                            revision = None;
                            continue;
                        }
                        revision = Some(session.revision);
                    }
                    let change = tool.map(Change::Tool).or(change);
                    let _ = events.send(Event::Changed(runtime, *session, change, draft));
                }
                Notice::Views(bundles) => {
                    let _ = events.send(Event::Views(runtime, bundles));
                }
                Notice::Stopped(error) => return Err(error),
                Notice::Warning(error) => {
                    let _ = events.send(Event::Warning(error));
                }
                Notice::Gap => {
                    let _ = events.send(Event::Connected(client.catalog()?));
                    revision = None;
                }
            }
        }
    }
}

fn handle(client: &Client, action: &Action, events: &Events) -> Result<Option<Event>> {
    Ok(Some(match action {
        Action::WatchViews(runtime, platform, sdk, known) => {
            let request = Request::WatchViews {
                runtime: *runtime,
                platform: platform.clone(),
                sdk: *sdk,
                known: known.clone(),
            };
            match client.endpoint.call(request)? {
                Reply::Views(bundles) => Event::Views(*runtime, bundles),
                _ => return Err(crate::unexpected()),
            }
        }
        Action::Select(id) => Event::Open(*id, client.open(id.session)?),
        // A different client can create a session in a previously unseen
        // project. Resolve its identity read-only, without opening a session.
        Action::ResolveProject(_, path) => {
            return Ok(client
                .catalog()?
                .workspaces
                .into_iter()
                .find(|w| w.path == *path)
                .map(Event::Registered));
        }
        Action::Browse(_, token, path) => {
            let result = client.browse(path.clone());
            if let Err(e) = &result
                && e.site == "client.offline"
            {
                return Err(e.clone());
            }
            Event::Browsed(*token, result)
        }
        Action::Folder(_, path) => {
            let workspace = client.register(path)?;
            let id = workspace.id;
            let _ = events.send(Event::Registered(workspace));
            return handle(client, &Action::New(id), events);
        }
        Action::New(workspace) => {
            let catalog = client.catalog()?;
            let folder = &catalog
                .workspaces
                .iter()
                .find(|w| w.id == *workspace)
                .ok_or_else(crate::unexpected)?
                .path;
            if let Some(s) = catalog.sessions.iter().find(|s| {
                !s.setup.archived
                    && s.project() == Some(folder.as_path())
                    && s.harness == catalog.default_harness
            }) && !s.setup.started
                && s.preview.is_none()
                && s.activity == Activity::Idle
                && s.revision == 0
            {
                let id = client.target(s.id);
                return Ok(Some(Event::Open(id, client.open(s.id)?)));
            }
            let id = client.create(
                *workspace,
                &catalog.default_harness,
                "New chat",
                Uuid::new_v4(),
            )?;
            Event::Open(id, client.open(id.session)?)
        }
        Action::ToolDetails(id, key) => {
            let mut bytes = Vec::new();
            loop {
                let Reply::ToolChunk(chunk) =
                    client
                        .endpoint
                        .call(Request::ToolChunk(*id, *key, bytes.len()))?
                else {
                    return Err(crate::unexpected());
                };
                let n = chunk.len();
                bytes.extend(chunk);
                if n < TOOL_CHUNK {
                    break;
                }
            }
            let tool = serde_json::from_slice(&bytes).map_err(|_| crate::unexpected())?;
            Event::ToolDetails(*id, *key, Ok(tool))
        }
        Action::Earlier(id, before) => {
            Event::Older(*id, client.page(id.session, Some(*before), 50)?)
        }
        Action::Run(id, guard, command) => {
            let update = client.command(*id, *guard, command.clone(), Uuid::new_v4())?;
            match command {
                Command::SaveDraft(text) => Event::Saved(*id, guard.draft + 1, text.clone()),
                _ => Event::Accepted(*id, update.revision),
            }
        }
        Action::Retry => return Ok(None),
    }))
}
