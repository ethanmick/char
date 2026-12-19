//! Toolkit-independent conversation state and actions for the desktop client.
use char_api::{Activity, Change, Command, Failure, Input, Item, Kind, Session, client::*};
use char_client::routes::{Action, Routes};
pub use char_client::routes::{Driver, Event};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
};

pub struct Thread {
    pub id: SessionRef,
    pub session: Session,
    pub harness: String,
    pub available: bool,
}
pub struct Host {
    pub id: RuntimeId,
    pub name: String,
    pub workspaces: Vec<Workspace>,
    pub online: bool,
    pub error: Option<Failure>,
    harnesses: HashSet<String>,
}
impl Host {
    /// Keep the shortest path suffix that distinguishes this checkout on this host.
    pub fn workspace_name(&self, path: &std::path::Path) -> String {
        char_client::workspace_name(&self.workspaces, path)
    }

    fn thread(&self, session: Session) -> Thread {
        let harness = match session.harness.as_str() {
            "local.scripted#harness" => "Scripted",
            "local.codex#harness" => "Codex",
            other => other,
        }
        .to_string();
        Thread {
            id: SessionRef {
                runtime: self.id,
                session: session.id,
            },
            available: self.harnesses.contains(&session.harness),
            session,
            harness,
        }
    }
}
pub trait ThreadDisplay {
    fn title(&self) -> String;
    fn busy(&self) -> bool;
}

impl ThreadDisplay for Thread {
    fn title(&self) -> String {
        let s = &self.session;
        if matches!(
            s.title.as_str(),
            "First session" | "New session" | "New chat"
        ) {
            return s
                .preview
                .as_deref()
                .and_then(|t| t.lines().find(|l| !l.trim().is_empty()))
                .map_or_else(|| "New chat".into(), |first| first.trim().to_owned());
        }
        s.title.clone()
    }

    fn busy(&self) -> bool {
        matches!(
            self.session.activity,
            Activity::Running | Activity::AwaitingApproval
        )
    }
}

// Coalesce edits while a save is in flight. An attempted send retains the run
// the person saw, even if a different run has started by the time the save lands.
struct Edit {
    text: String,
    queued: Option<(Guard, Command)>,
}
#[derive(Default)]
pub struct Chat {
    routes: Option<Routes>,
    pub hosts: Vec<Host>,
    pub threads: Vec<Thread>,
    pub selected: Option<SessionRef>,
    pub items: Vec<Item>,
    pub older: bool,
    pub draft: String,
    pub unread: HashSet<SessionRef>,
    pub pending: bool,
    pub opening: bool,
    opening_host: Option<RuntimeId>,
    errors: HashMap<SessionRef, Failure>,
    pub global: Option<Failure>,
    pub folder: PathBuf,
    edits: HashMap<SessionRef, Edit>,
    conflicts: HashMap<SessionRef, String>,
    draft_version: i64,
}
impl Chat {
    pub fn attach(routes: Routes, catalog: Catalog, first: Option<Snapshot>) -> Self {
        let local = routes.local;
        let hosts = routes
            .names
            .iter()
            .map(|(id, name)| Host {
                id: *id,
                name: name.clone(),
                online: false,
                error: None,
                workspaces: vec![],
                harnesses: HashSet::new(),
            })
            .collect();
        let mut chat = Self {
            routes: Some(routes),
            hosts,
            ..Self::default()
        };
        chat.apply(Event::Connected(catalog));
        if let Some(s) = first {
            chat.apply(Event::Open(
                SessionRef {
                    runtime: local,
                    session: s.session.id,
                },
                s,
            ));
        }
        chat
    }
    pub fn current(&self) -> Option<&Thread> {
        self.threads.iter().find(|t| Some(t.id) == self.selected)
    }
    pub fn host(&self) -> Option<&Host> {
        self.hosts
            .iter()
            .find(|h| Some(h.id) == self.selected.map(|id| id.runtime))
    }
    pub fn online(&self) -> bool {
        self.host().is_some_and(|h| h.online)
    }
    pub fn embedded(&self) -> bool {
        self.routes.as_ref().is_some_and(|r| r.embedded)
    }

    pub fn multi(&self) -> bool {
        self.hosts.len() > 1
            || !self.embedded()
            || self.hosts.first().is_some_and(|h| h.workspaces.len() > 1)
    }
    pub fn connected(&self) -> bool {
        self.routes.is_some()
    }
    pub fn conflict(&self) -> bool {
        self.selected
            .is_some_and(|id| self.conflicts.contains_key(&id))
    }
    pub fn error(&self) -> Option<&Failure> {
        self.global
            .as_ref()
            .or_else(|| self.host()?.error.as_ref())
            .or_else(|| self.errors.get(&self.selected?))
    }
    pub fn dismiss(&mut self) {
        if self.global.take().is_none()
            && let Some(id) = self.selected
            && !self.conflict()
        {
            self.errors.remove(&id);
        }
    }
    pub fn reload(&mut self) {
        if let Some(id) = self.selected {
            self.conflicts.remove(&id);
            self.errors.remove(&id);
            self.open(id.runtime, Action::Select(id));
        }
    }
    pub fn can_send(&self) -> bool {
        self.online()
            && !self.conflict()
            && !self.opening
            && !self.pending
            && !self.draft.trim().is_empty()
            && self
                .current()
                .is_some_and(|t| t.available && t.session.activity != Activity::AwaitingApproval)
    }
    fn post(&mut self, runtime: RuntimeId, action: Action) -> bool {
        let Some(routes) = &self.routes else {
            return false;
        };
        if let Err(e) = routes.post(runtime, action) {
            self.global = Some(e);
            return false;
        }
        true
    }
    fn open(&mut self, runtime: RuntimeId, action: Action) {
        if !self.opening
            && !self.pending
            && self.hosts.iter().any(|h| h.id == runtime && h.online)
            && self.post(runtime, action)
        {
            self.opening = true;
            self.opening_host = Some(runtime);
        }
    }
    pub fn retry(&mut self, runtime: RuntimeId) {
        if let Some(h) = self.hosts.iter().find(|h| h.id == runtime) {
            self.global = h.error.clone();
        }
        self.post(runtime, Action::Retry);
    }
    pub fn select(&mut self, id: SessionRef) {
        if self.selected != Some(id) {
            self.open(id.runtime, Action::Select(id));
        }
    }
    pub fn new_chat(&mut self, folder: PathBuf) {
        if let Some(r) = &self.routes {
            self.open(r.local, Action::Folder(folder));
        }
    }
    pub fn create(&mut self, w: WorkspaceRef) {
        self.open(w.runtime, Action::New(w));
    }
    pub fn earlier(&mut self) {
        if self.online()
            && self.older
            && let (Some(id), Some(first)) = (self.selected, self.items.first())
        {
            self.older = false;
            self.post(id.runtime, Action::Earlier(id, first.id));
        }
    }
    pub fn edit(&mut self, text: String) {
        let Some(id) = self.selected else { return };
        self.draft = text.clone();
        if let Some(local) = self.conflicts.get_mut(&id) {
            *local = text;
            return;
        }
        if let Some(edit) = self.edits.get_mut(&id) {
            if edit.queued.take().is_some() {
                self.pending = false;
            }
            edit.text = text;
            return;
        }
        let guard = Guard {
            draft: self.draft_version,
            ..Default::default()
        };
        self.edits.insert(
            id,
            Edit {
                text: text.clone(),
                queued: None,
            },
        );
        if !self.post(id.runtime, Action::Run(id, guard, Command::SaveDraft(text))) {
            self.preserve(id);
        }
    }
    pub fn send(&mut self) {
        if !self.can_send() {
            return;
        }
        let Some(t) = self.current() else { return };
        let id = t.id;
        let guard = Guard {
            draft: self.draft_version,
            ..t.session.guard
        };
        let cmd = if t.busy() {
            Command::Steer(self.draft.clone())
        } else {
            Command::Submit(Input::Message(self.draft.clone()))
        };
        self.errors.remove(&id);
        if let Some(edit) = self.edits.get_mut(&id) {
            edit.queued = Some((guard, cmd));
            self.pending = true;
        } else {
            self.pending = self.post(id.runtime, Action::Run(id, guard, cmd));
        }
    }
    pub fn stop(&mut self) {
        self.control(Command::Stop)
    }
    pub fn decide(&mut self, allowed: bool) {
        self.control(Command::Decide(allowed))
    }
    fn control(&mut self, cmd: Command) {
        if self.online()
            && !self.pending
            && !self.opening
            && let Some(t) = self.current()
        {
            self.pending = self.post(t.id.runtime, Action::Run(t.id, t.session.guard, cmd));
        }
    }
    pub fn disconnect(&mut self) {
        self.routes.take();
    }
    fn preserve(&mut self, id: SessionRef) {
        if let Some(edit) = self.edits.remove(&id) {
            self.conflicts.insert(id, edit.text);
            self.errors.entry(id).or_insert_with(|| {
                Failure::new(
                    "draft.unsaved",
                    "Copy your unsaved edits before reloading the host draft.",
                    "save was interrupted",
                )
            });
        }
    }
    fn saved(&mut self, id: SessionRef, version: i64, text: String) {
        let Some(edit) = self.edits.remove(&id) else {
            return;
        };
        if self.selected == Some(id) {
            self.draft_version = self.draft_version.max(version);
        }
        if edit.text != text {
            let guard = Guard {
                draft: version,
                ..Default::default()
            };
            let cmd = Command::SaveDraft(edit.text.clone());
            self.edits.insert(id, edit);
            if !self.post(id.runtime, Action::Run(id, guard, cmd)) {
                self.preserve(id);
            }
        } else if let Some((mut guard, cmd)) = edit.queued {
            guard.draft = version;
            self.pending = self.post(id.runtime, Action::Run(id, guard, cmd));
        }
    }
    fn upsert(&mut self, runtime: RuntimeId, session: Session) {
        let Some(host) = self.hosts.iter().find(|h| h.id == runtime) else {
            return;
        };
        let thread = host.thread(session);
        if let Some(t) = self.threads.iter_mut().find(|t| t.id == thread.id) {
            if thread.session.revision >= t.session.revision {
                *t = thread;
            }
        } else {
            self.threads.insert(0, thread);
        }
    }
    pub fn apply(&mut self, event: Event) {
        match event {
            Event::Connected(c) => {
                let runtime = c.runtime;
                if let Some(h) = self.hosts.iter_mut().find(|h| h.id == runtime) {
                    if h.error.is_some() && self.global == h.error {
                        self.global = None;
                    }
                    h.online = true;
                    h.error = None;
                    h.workspaces = c.workspaces;
                    h.harnesses = c.harnesses.into_keys().collect();
                    self.threads.retain(|t| t.id.runtime != runtime);
                    self.threads
                        .extend(c.sessions.into_iter().map(|s| h.thread(s)));
                }
                if let Some(id) = self.selected.filter(|id| id.runtime == runtime) {
                    self.pending = false;
                    self.preserve(id);
                    self.open(runtime, Action::Select(id));
                }
            }
            Event::Offline(runtime, e) => {
                if let Some(h) = self.hosts.iter_mut().find(|h| h.id == runtime) {
                    h.online = false;
                    h.error = Some(e);
                }
                if self.opening_host == Some(runtime) {
                    self.opening = false;
                    self.opening_host = None;
                }
                if self.selected.is_some_and(|id| id.runtime == runtime) {
                    self.pending = false;
                }
                for id in self
                    .edits
                    .keys()
                    .filter(|id| id.runtime == runtime)
                    .copied()
                    .collect::<Vec<_>>()
                {
                    self.preserve(id);
                }
            }
            Event::Open(id, s) => {
                self.opening = false;
                self.opening_host = None;
                self.pending = false;
                self.selected = Some(id);
                self.unread.remove(&id);
                self.folder = s.session.workspace.clone().unwrap_or_default();
                self.draft_version = s.session.guard.draft;
                self.draft = self
                    .conflicts
                    .get(&id)
                    .or_else(|| self.edits.get(&id).map(|e| &e.text))
                    .cloned()
                    .unwrap_or(s.draft);
                self.items = s.page.items;
                self.older = s.page.older;
                self.upsert(id.runtime, s.session);
            }
            Event::Saved(id, version, text) => self.saved(id, version, text),
            Event::Older(id, mut page) if Some(id) == self.selected => {
                page.items.append(&mut self.items);
                self.items = page.items;
                self.older = page.older;
            }
            Event::Older(..) => {}
            Event::Error(runtime, id, error) => {
                if let Some(id) = id {
                    self.errors.insert(id, error);
                    self.preserve(id);
                    if Some(id) == self.selected {
                        self.pending = false;
                    }
                } else {
                    self.global = Some(error);
                    if self.opening_host == Some(runtime) {
                        self.opening = false;
                        self.opening_host = None;
                    }
                }
            }
            Event::Delta(id, revision, text) => {
                if self.selected == Some(id) {
                    char_client::append(&mut self.items, &Change::Delta(text));
                    if let Some(t) = self.threads.iter_mut().find(|t| t.id == id) {
                        t.session.revision = revision;
                    }
                }
            }
            Event::Changed(runtime, session, change, draft) => {
                let id = SessionRef {
                    runtime,
                    session: session.id,
                };
                let visible = Some(id) == self.selected;
                if !visible
                    && self
                        .threads
                        .iter()
                        .any(|t| t.id == id && t.busy() && t.session.activity != session.activity)
                {
                    self.unread.insert(id);
                }
                if visible {
                    if let Some(text) = draft
                        && session.guard.draft >= self.draft_version
                        && !self.edits.contains_key(&id)
                        && !self.conflict()
                    {
                        self.draft = text;
                        self.draft_version = session.guard.draft;
                    }
                    if let Some(c) = change {
                        char_client::append(&mut self.items, &c);
                        if matches!(
                            c,
                            Change::Failed(_)
                                | Change::Added(
                                    Kind::User | Kind::Steering | Kind::Decision | Kind::Status,
                                    _
                                )
                        ) {
                            self.pending = false;
                        }
                        if let Change::Failed(error) = c {
                            self.errors.insert(id, error);
                        }
                    }
                }
                self.upsert(runtime, session);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinguishes_checkouts_without_the_shared_prefix() {
        let runtime = Uuid::new_v4();
        let host = Host {
            id: runtime,
            name: "Mini".into(),
            online: true,
            error: None,
            harnesses: HashSet::new(),
            workspaces: [
                "/a/very/long/work/src/char",
                "/a/very/long/personal/src/char",
                "/a/very/long/personal/other",
            ]
            .map(|path| Workspace {
                path: path.into(),
                id: WorkspaceRef {
                    runtime,
                    workspace: Uuid::new_v4(),
                },
            })
            .into(),
        };
        assert_eq!(
            host.workspace_name(&host.workspaces[0].path),
            "work/src/char"
        );
        assert_eq!(
            host.workspace_name(&host.workspaces[1].path),
            "personal/src/char"
        );
        assert_eq!(host.workspace_name(&host.workspaces[2].path), "other");
    }
}
