//! Exactly one thread owns the profile. Subscribers never drive or block execution.
use super::*;
use char_api::{client::*, *};
use char_client::{Client, Endpoint, Publisher, offline, subscription};
use std::{
    collections::HashMap,
    sync::{Arc, Weak, mpsc},
    thread,
    time::{Duration, Instant},
};

enum Job {
    Attach(Uuid, Publisher),
    Detach(Uuid),
    Call(Uuid, Request, mpsc::Sender<Result<Reply>>),
    Warning(Failure),
    Shutdown,
}
#[derive(Clone)]
pub struct Handle {
    pub(crate) runtime: RuntimeId,
    tx: mpsc::SyncSender<Job>,
    pub(crate) alive: Weak<()>,
}
struct Native {
    handle: Handle,
    id: Uuid,
}
impl Endpoint for Native {
    fn call(&self, request: Request) -> Result<Reply> {
        // A slow mounted directory must not block the runtime's work loop.
        if let Request::Browse(runtime, path) = request {
            if runtime != self.handle.runtime {
                return Err(denied());
            }
            return browse(path).map(Reply::Folders);
        }
        let (tx, rx) = mpsc::channel();
        self.handle
            .tx
            .send(Job::Call(self.id, request, tx))
            .map_err(offline)?;
        rx.recv().map_err(offline)?
    }
}
impl Drop for Native {
    fn drop(&mut self) {
        let _ = self.handle.tx.send(Job::Detach(self.id));
    }
}
impl Handle {
    pub(crate) fn warn(&self, warning: Failure) {
        let _ = self.tx.send(Job::Warning(warning));
    }
    pub fn attach(&self) -> Result<Client> {
        let id = Uuid::new_v4();
        let (updates, inbox) = subscription();
        self.tx.send(Job::Attach(id, updates)).map_err(offline)?;
        Ok(Client {
            runtime: self.runtime,
            endpoint: Box::new(Native {
                handle: self.clone(),
                id,
            }),
            inbox,
        })
    }
}
pub struct Owner {
    pub handle: Handle,
    worker: Option<thread::JoinHandle<Result<()>>>,
}
impl Owner {
    pub fn start(
        runtime: Runtime<Sqlite>,
        config: &Config,
        suggestions: &[PathBuf],
    ) -> Result<Self> {
        Self::with_idle(runtime, config, suggestions, None)
    }
    pub(crate) fn with_idle(
        runtime: Runtime<Sqlite>,
        config: &Config,
        suggestions: &[PathBuf],
        idle: Option<Duration>,
    ) -> Result<Self> {
        let id = runtime.storage().runtime_id()?;
        let mut worker = Worker {
            views: views::Registry::new(config.ui_dir.as_deref()),
            runtime,
            id,
            default: config.default_harness.clone(),
            snapshot_through: config.snapshot_through,
            folders: vec![],
            observers: HashMap::new(),
        };
        for folder in suggestions {
            if !folder.is_absolute() {
                return Err(Failure::new(
                    "config.workspaces",
                    "Use absolute paths for suggested folders.",
                    "relative workspace path",
                ));
            }
            if folder.is_dir() {
                worker.register(folder)?;
            }
        }
        // A missing checkout must not hide history or prevent startup.
        for session in worker.runtime.sessions()? {
            if let Some(folder) = session.project() {
                worker.remember(folder.to_owned())?;
            }
        }
        let (tx, rx) = mpsc::sync_channel(128);
        let interval = Duration::from_millis(config.tick_ms);
        let running = Arc::new(());
        let alive = Arc::downgrade(&running);
        let worker = thread::spawn(move || {
            // Publish a terminal cause before dropping queued request senders.
            let result = worker.run(interval, &rx, idle);
            if let Err(e) = &result {
                // A poll may already have consumed harness output. Stop instead of
                // advancing other runs past a failed commit or replaying a poll.
                for observer in worker.observers.values() {
                    observer.updates.push(Notice::Stopped(e.clone()));
                }
            }
            drop(running);
            result
        });
        Ok(Self {
            handle: Handle {
                runtime: id,
                tx,
                alive,
            },
            worker: Some(worker),
        })
    }
    pub fn wait(mut self) -> Result<()> {
        self.worker
            .take()
            .unwrap()
            .join()
            .map_err(|_| offline("worker panicked"))?
    }
}
impl Drop for Owner {
    fn drop(&mut self) {
        if let Some(worker) = self.worker.take() {
            let _ = self.handle.tx.send(Job::Shutdown);
            let _ = worker.join();
        }
    }
}

struct Observer {
    views: Option<(String, u16)>,
    updates: Publisher,
    selected: Option<SessionId>,
}
struct Worker {
    views: views::Registry,
    runtime: Runtime<Sqlite>,
    id: RuntimeId,
    default: String,
    snapshot_through: Option<i64>,
    folders: Vec<Workspace>,
    observers: HashMap<Uuid, Observer>,
}
fn denied() -> Failure {
    Failure::new(
        "host.workspace",
        "Choose an existing folder on this host and try again.",
        "unregistered, changed or inaccessible workspace or wrong runtime",
    )
}
fn browse(path: Option<PathBuf>) -> Result<Folders> {
    let requested = path
        .or_else(|| env::var_os("HOME").map(PathBuf::from))
        .unwrap_or_else(|| "/".into());
    if !requested.is_absolute() {
        return Err(denied());
    }
    let failed = |e: io::Error| {
        Failure::new(
            "host.browse",
            "Can’t read this folder. Choose another folder or check its permissions.",
            format!("list {}: {e}", requested.display()),
        )
    };
    let path = requested.canonicalize().map_err(failed)?;
    let mut children = Vec::new();
    for entry in fs::read_dir(&path).map_err(failed)? {
        let entry = entry.map_err(failed)?;
        if let Ok(name) = entry.file_name().into_string()
            && entry.path().is_dir()
        {
            children.push(name);
        }
    }
    children.sort_by_cached_key(|n| (n.starts_with('.'), n.to_lowercase()));
    Ok(Folders { path, children })
}
impl Worker {
    fn register(&mut self, path: &Path) -> Result<Workspace> {
        if !path.is_absolute() {
            return Err(denied());
        }
        let path = path.canonicalize().map_err(|_| denied())?;
        if !path.is_dir() {
            return Err(denied());
        }
        self.remember(path)
    }
    fn remember(&mut self, path: PathBuf) -> Result<Workspace> {
        if let Some(w) = self.folders.iter().find(|w| w.path == path) {
            return Ok(w.clone());
        }
        let id = WorkspaceRef {
            runtime: self.id,
            workspace: self.runtime.storage().register(&path)?,
        };
        let workspace = Workspace { id, path };
        self.folders.push(workspace.clone());
        Ok(workspace)
    }
    fn session(&self, target: SessionRef) -> Result<Session> {
        if self.id != target.runtime {
            return Err(denied());
        }
        self.runtime.session(target.session)
    }
    fn page(&self, id: SessionId, before: Option<i64>, limit: usize) -> Result<Page> {
        let limit = limit.clamp(1, 199);
        let mut items = self.runtime.history(id, before, limit + 1)?;
        let older = items.len() > limit;
        if older {
            items.remove(0);
        }
        Ok(Page { items, older })
    }
    fn notify(&self, id: SessionId, change: Option<Change>) -> Result<()> {
        if let Some(Change::Delta(text)) = &change {
            let session = self.runtime.session(id)?;
            for observer in self.observers.values().filter(|o| o.selected == Some(id)) {
                observer.updates.push(Notice::Delta {
                    session: id,
                    revision: session.revision,
                    text: text.clone(),
                });
            }
            return Ok(());
        }
        let session = self.runtime.session(id)?;
        let draft = if matches!(
            change,
            Some(
                Change::DraftSaved
                    | Change::Failed(_)
                    | Change::Added(Kind::User | Kind::Steering, _)
            )
        ) {
            Some(self.runtime.draft(id)?)
        } else {
            None
        };
        let (change, tool) = match change {
            Some(Change::Tool(tool)) => {
                (Some(Change::Added(Kind::Tool, tool.summary())), Some(tool))
            }
            other => (other, None),
        };
        for observer in self.observers.values() {
            let full = observer.selected == Some(id);
            if !full && matches!(change, Some(Change::Checkpoint)) {
                continue;
            }
            observer.updates.push(Notice::Changed {
                session: Box::new(session.clone()),
                tool: if full { tool.clone() } else { None },
                change: if full { change.clone() } else { None },
                draft: if full { draft.clone() } else { None },
            });
        }
        Ok(())
    }
    fn call(&mut self, client: Uuid, request: Request) -> Result<Reply> {
        if !self.observers.contains_key(&client) {
            return Err(offline("missing subscription"));
        }
        Ok(match request {
            Request::Browse(..) => unreachable!("handled before dispatch"),
            Request::Register(runtime, path) => {
                if runtime != self.id {
                    return Err(denied());
                }
                Reply::Registered(self.register(&path)?)
            }
            Request::WatchViews {
                runtime,
                platform,
                sdk,
                known,
            } => {
                if self.id != runtime {
                    return Err(denied());
                }
                let bundles = self.views.bundles(&platform, sdk, &known);
                self.observers.get_mut(&client).unwrap().views = Some((platform, sdk));
                Reply::Views(bundles)
            }
            Request::Catalog => Reply::Catalog(Catalog {
                views: self.views.catalog(),
                runtime: self.id,
                default_harness: self.default.clone(),
                can_choose_harness: true,
                harnesses: self.runtime.harnesses(),
                workspaces: self.folders.clone(),
                sessions: self.runtime.sessions()?,
            }),
            Request::Open(target) => {
                let session = self.session(target)?;
                let page = self.page(session.id, None, 50)?;
                let draft = self.runtime.draft(session.id)?;
                self.observers.get_mut(&client).unwrap().selected = Some(session.id);
                let worktree = if !session.setup.started {
                    session
                        .project()
                        .and_then(worktree::branches)
                        .or_else(|| {
                            session
                                .setup
                                .options
                                .contains_key(worktree::ID)
                                .then(worktree::Branches::default)
                        })
                        .map(|branches| WorktreePicker {
                            default_base: session
                                .project()
                                .and_then(worktree::default_base)
                                .filter(|base| branches.choices.iter().any(|(id, _)| id == base)),
                            plugin: worktree::ID.into(),
                            local: worktree::LOCAL.into(),
                            current: worktree::CURRENT.into(),
                            current_branch: branches.current,
                            branches: branches.choices,
                        })
                } else {
                    None
                };
                Reply::Open(Snapshot {
                    worktree: worktree.map(Box::new),
                    session,
                    page,
                    draft,
                })
            }
            Request::ToolChunk(target, key, offset) => {
                let session = self.session(target)?;
                Reply::ToolChunk(self.runtime.storage().tool_chunk(session.id, key, offset)?)
            }
            Request::History(target, before, limit) => {
                let session = self.session(target)?;
                Reply::History(self.page(session.id, before, limit)?)
            }
            Request::StartWorktree {
                operation,
                workspace,
                text,
            } => {
                let entry = self
                    .folders
                    .iter()
                    .find(|w| w.id == workspace)
                    .ok_or_else(denied)?;
                verify(&entry.path)?;
                let session = self.runtime.start_once(
                    operation,
                    &self.default,
                    &entry.path,
                    (worktree::ID, worktree::CURRENT),
                    text,
                )?;
                self.notify(session, None)?;
                Reply::Created(SessionRef {
                    runtime: self.id,
                    session,
                })
            }
            Request::Create {
                operation,
                workspace,
                harness,
                title,
            } => {
                let entry = self
                    .folders
                    .iter()
                    .find(|w| w.id == workspace)
                    .ok_or_else(denied)?;
                verify(&entry.path)?;
                let session = self
                    .runtime
                    .create_once(operation, &harness, &title, &entry.path)?;
                self.notify(session, None)?;
                Reply::Created(SessionRef {
                    runtime: self.id,
                    session,
                })
            }
            Request::Command {
                operation,
                target,
                expected,
                command,
            } => {
                let s = self.session(target)?;
                // Archive/restore can delete or recreate real checkouts using
                // absolute paths embedded in copied plugin records.
                if self.snapshot_through.is_some_and(|last| s.id <= last)
                    && !s.setup.bindings.is_empty()
                    && !matches!(command, Command::SaveDraft(_))
                {
                    return Err(Failure::new(
                        "dev.binding",
                        "This copied chat uses an original worktree. Start a new chat in the copy.",
                        "refused external effect on a pre-snapshot binding",
                    ));
                }
                if matches!(
                    command,
                    Command::Submit(_) | Command::Steer(_) | Command::Decide(true)
                ) {
                    verify(s.workspace.as_deref().ok_or_else(|| unbound(s.id))?)?;
                }
                let update = self.runtime.checked(s.id, expected, operation, command)?;
                if update.change != Change::Duplicate {
                    self.notify(s.id, Some(update.change.clone()))?;
                }
                Reply::Accepted(update)
            }
        })
    }
    fn run(
        &mut self,
        interval: Duration,
        rx: &mpsc::Receiver<Job>,
        idle: Option<Duration>,
    ) -> Result<()> {
        let mut idle_since = Instant::now();
        let mut next = Instant::now() + interval;
        let mut refresh = Instant::now();
        loop {
            match rx.recv_timeout(next.saturating_duration_since(Instant::now())) {
                Ok(Job::Attach(id, updates)) => {
                    self.observers.insert(
                        id,
                        Observer {
                            updates,
                            selected: None,
                            views: None,
                        },
                    );
                }
                Ok(Job::Detach(id)) => {
                    self.observers.remove(&id);
                }
                Ok(Job::Call(id, req, tx)) => {
                    let _ = tx.send(self.call(id, req));
                }
                Ok(Job::Warning(warning)) => {
                    for observer in self.observers.values() {
                        observer.updates.push(Notice::Warning(warning.clone()));
                    }
                }
                Ok(Job::Shutdown) | Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            if Instant::now() >= refresh {
                refresh = Instant::now() + Duration::from_secs(1);
                if self.observers.values().any(|o| o.views.is_some()) && self.views.refresh() {
                    for observer in self.observers.values() {
                        if let Some((platform, sdk)) = &observer.views {
                            observer.updates.push(Notice::Views(self.views.bundles(
                                platform,
                                *sdk,
                                &[],
                            )));
                        }
                    }
                }
            }
            if Instant::now() >= next {
                for update in self.runtime.tick()? {
                    self.notify(update.session, Some(update.change))?;
                }
                if !self.observers.is_empty() || self.runtime.has_active_runs() {
                    idle_since = Instant::now();
                } else if idle.is_some_and(|limit| idle_since.elapsed() >= limit) {
                    return Ok(());
                }
                next = Instant::now() + interval;
            }
        }
    }
}
fn verify(path: &Path) -> Result<()> {
    if !path.is_dir() || path.canonicalize().ok().as_deref() != Some(path) {
        return Err(denied());
    }
    Ok(())
}
