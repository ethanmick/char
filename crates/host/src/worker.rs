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
    Attach(Uuid, Publisher, bool),
    Detach(Uuid),
    Register(PathBuf, mpsc::Sender<Result<Workspace>>),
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
    trusted: bool,
}
impl Endpoint for Native {
    fn call(&self, request: Request) -> Result<Reply> {
        let (tx, rx) = mpsc::channel();
        self.handle
            .tx
            .send(Job::Call(self.id, request, tx))
            .map_err(offline)?;
        rx.recv().map_err(offline)?
    }
    fn register(&self, path: &Path) -> Result<Workspace> {
        if !self.trusted {
            return Err(denied());
        }
        let (tx, rx) = mpsc::channel();
        self.handle
            .tx
            .send(Job::Register(path.into(), tx))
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
        self.connect(true)
    }
    pub(crate) fn restricted(&self) -> Result<Client> {
        self.connect(false)
    }
    fn connect(&self, trusted: bool) -> Result<Client> {
        let id = Uuid::new_v4();
        let (updates, inbox) = subscription();
        self.tx
            .send(Job::Attach(id, updates, trusted))
            .map_err(offline)?;
        Ok(Client {
            runtime: self.runtime,
            endpoint: Box::new(Native {
                handle: self.clone(),
                id,
                trusted,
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
    pub fn start(runtime: Runtime<Sqlite>, config: &Config, shared: &[PathBuf]) -> Result<Self> {
        let id = runtime.storage().runtime_id()?;
        let mut worker = Worker {
            runtime,
            id,
            default: config.default_harness.clone(),
            folders: vec![],
            shared: vec![],
            observers: HashMap::new(),
        };
        for folder in shared {
            let entry = worker.register(folder)?;
            worker.shared.push(entry.id);
        }
        let (tx, rx) = mpsc::sync_channel(128);
        let interval = Duration::from_millis(config.tick_ms);
        let running = Arc::new(());
        let alive = Arc::downgrade(&running);
        let worker = thread::spawn(move || {
            // Publish a terminal cause before dropping queued request senders.
            let result = worker.run(interval, &rx);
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
    updates: Publisher,
    trusted: bool,
    selected: Option<SessionId>,
}
struct Worker {
    runtime: Runtime<Sqlite>,
    id: RuntimeId,
    default: String,
    folders: Vec<Workspace>,
    shared: Vec<WorkspaceRef>,
    observers: HashMap<Uuid, Observer>,
}
fn denied() -> Failure {
    Failure::new(
        "host.workspace",
        "Choose a workspace shared by this host and reconnect.",
        "unregistered, changed or inaccessible workspace or wrong runtime",
    )
}
impl Worker {
    fn register(&mut self, path: &Path) -> Result<Workspace> {
        let path = path.canonicalize().map_err(|_| denied())?;
        if !path.is_dir() {
            return Err(denied());
        }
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
    fn is_shared(&self, s: &Session) -> bool {
        self.folders
            .iter()
            .any(|w| self.shared.contains(&w.id) && Some(&w.path) == s.workspace.as_ref())
    }
    fn session(&self, target: SessionRef, trusted: bool) -> Result<Session> {
        if self.id != target.runtime {
            return Err(denied());
        }
        let s = self.runtime.session(target.session)?;
        if !trusted && !self.is_shared(&s) {
            return Err(denied());
        }
        Ok(s)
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
        let shared = self.is_shared(&session);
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
        for observer in self.observers.values() {
            if !shared && !observer.trusted {
                continue;
            }
            let full = observer.selected == Some(id);
            if !full && matches!(change, Some(Change::Checkpoint)) {
                continue;
            }
            observer.updates.push(Notice::Changed {
                session: Box::new(session.clone()),
                change: if full { change.clone() } else { None },
                draft: if full { draft.clone() } else { None },
            });
        }
        Ok(())
    }
    fn call(&mut self, client: Uuid, request: Request) -> Result<Reply> {
        let trusted = self
            .observers
            .get(&client)
            .ok_or_else(|| offline("missing subscription"))?
            .trusted;
        Ok(match request {
            Request::Catalog => Reply::Catalog(Catalog {
                runtime: self.id,
                default_harness: self.default.clone(),
                harnesses: self.runtime.harnesses(),
                workspaces: self
                    .folders
                    .iter()
                    .filter(|w| trusted || self.shared.contains(&w.id))
                    .cloned()
                    .collect(),
                sessions: self
                    .runtime
                    .sessions()?
                    .into_iter()
                    .filter(|s| trusted || self.is_shared(s))
                    .collect(),
            }),
            Request::Open(target) => {
                let session = self.session(target, trusted)?;
                let page = self.page(session.id, None, 50)?;
                let draft = self.runtime.draft(session.id)?;
                self.observers.get_mut(&client).unwrap().selected = Some(session.id);
                Reply::Open(Snapshot {
                    session,
                    page,
                    draft,
                })
            }
            Request::History(target, before, limit) => {
                let session = self.session(target, trusted)?;
                Reply::History(self.page(session.id, before, limit)?)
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
                    .find(|w| w.id == workspace && (trusted || self.shared.contains(&w.id)))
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
                let s = self.session(target, trusted)?;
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
    fn run(&mut self, interval: Duration, rx: &mpsc::Receiver<Job>) -> Result<()> {
        let mut next = Instant::now() + interval;
        loop {
            match rx.recv_timeout(next.saturating_duration_since(Instant::now())) {
                Ok(Job::Attach(id, updates, trusted)) => {
                    self.observers.insert(
                        id,
                        Observer {
                            updates,
                            trusted,
                            selected: None,
                        },
                    );
                }
                Ok(Job::Detach(id)) => {
                    self.observers.remove(&id);
                }
                Ok(Job::Register(path, tx)) => {
                    let _ = tx.send(self.register(&path));
                }
                Ok(Job::Call(id, req, tx)) => {
                    let _ = tx.send(self.call(id, req));
                }
                Ok(Job::Warning(warning)) => {
                    for observer in self.observers.values().filter(|o| o.trusted) {
                        observer.updates.push(Notice::Warning(warning.clone()));
                    }
                }
                Ok(Job::Shutdown) | Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            if Instant::now() >= next {
                for update in self.runtime.tick()? {
                    self.notify(update.session, Some(update.change))?;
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
