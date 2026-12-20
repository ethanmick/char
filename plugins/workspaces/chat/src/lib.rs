//! Toolkit-independent conversation state and actions for Char clients.
use char_api::{Activity, Change, Command, Failure, Input, Item, Session, client::*};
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
    harnesses: HashMap<String, String>,
    can_choose_harness: bool,
}
fn harness_name(id: &str) -> String {
    let Some(name) = id
        .strip_prefix("local.")
        .and_then(|s| s.strip_suffix("#harness"))
    else {
        return id.to_owned();
    };
    let mut label = name.to_owned();
    if let Some(first) = label.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    label
}
impl Host {
    /// Keep the shortest path suffix that distinguishes this checkout on this host.
    pub fn workspace_name(&self, path: &std::path::Path) -> String {
        char_client::workspace_name(&self.workspaces, path)
    }

    fn thread(&self, session: Session) -> Thread {
        let harness = self.harnesses.get(&session.harness);
        Thread {
            id: SessionRef {
                runtime: self.id,
                session: session.id,
            },
            available: session.workspace.is_some() && harness.is_some(),
            harness: harness
                .cloned()
                .unwrap_or_else(|| harness_name(&session.harness)),
            session,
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
// Only the notice for the accepted revision can acknowledge a control or
// release edits made after Send. Other clients publish to this stream too.
#[derive(Default)]
struct Pending {
    progress: Option<&'static str>,
    revision: Option<i64>,
    sent: Option<String>,
    next: Option<String>,
}

#[derive(Clone, Copy, PartialEq)]
enum OpenReason {
    Navigate,
    AfterArchive(SessionRef),
}

#[derive(Default)]
pub struct Chat {
    pub dev_copy: bool,
    routes: Option<Routes>,
    observer: bool,
    pub hosts: Vec<Host>,
    pub browsing: Option<(RuntimeId, Folders)>,
    browse_request: Option<(RuntimeId, Uuid)>,
    pub worktree: Option<WorktreePicker>,
    pub threads: Vec<Thread>,
    pub selected: Option<SessionRef>,
    pub items: Vec<Item>,
    pub older: bool,
    pub draft: String,
    pub unread: HashSet<SessionRef>,
    pending: HashMap<SessionRef, Pending>,
    opening: HashMap<RuntimeId, OpenReason>,
    focus: Option<RuntimeId>,
    errors: HashMap<SessionRef, Failure>,
    pub global: Option<Failure>,
    cleanup_warning: Option<Failure>,
    pub folder: PathBuf,
    edits: HashMap<SessionRef, Edit>,
    conflicts: HashMap<SessionRef, String>,
    draft_version: i64,
}
fn unsaved() -> Failure {
    Failure::new(
        "draft.unsaved",
        "Copy your unsaved edits before reloading the host draft.",
        "save was interrupted",
    )
}

impl Chat {
    /// Bind a second view to a known session, without modifying navigation,
    /// drafts or the active subscription of the originating view. Run the
    /// returned driver off the UI thread and apply its events only to this
    /// Chat. Dropping the Chat releases its observer, never the running turn.
    pub fn observe(&self, id: SessionRef) -> char_api::Result<(Self, Driver)> {
        let unavailable = || {
            Failure::new(
                "chat.observe",
                "This chat is unavailable. Reconnect to its host and try again.",
                format!("Open independent view: session {id} absent from attached catalog"),
            )
        };
        if !self.threads.iter().any(|t| t.id == id) {
            return Err(unavailable());
        }
        let (routes, driver) = self
            .routes
            .as_ref()
            .ok_or_else(unavailable)?
            .observe(id.runtime)?;
        let mut chat = Self::with_routes(routes);
        chat.dev_copy = self.dev_copy;
        // An explicit pane belongs to its binding. Only the navigation
        // view should open a replacement session after archiving.
        chat.observer = true;
        chat.selected = Some(id);
        Ok((chat, driver))
    }

    /// Only this runtime's pending open can still change the navigation selection.
    pub fn opening_target(&self) -> Option<RuntimeId> {
        self.focus
    }

    /// Wait for the initial snapshot before offering an editor or commands.
    pub fn loading(&self) -> bool {
        self.selected.is_some_and(|id| {
            self.opening.contains_key(&id.runtime)
                || (self.current().is_none() && self.error().is_none())
        })
    }

    pub fn add_host(
        &mut self,
        host: char_client::directory::Host,
        connector: std::sync::Arc<dyn char_client::directory::Connector>,
    ) -> Driver {
        self.hosts.push(Host {
            id: host.runtime,
            name: host.name.clone(),
            online: false,
            error: None,
            workspaces: vec![],
            harnesses: HashMap::new(),
            can_choose_harness: false,
        });
        self.routes
            .get_or_insert_with(Routes::default)
            .add(host, connector)
    }
    pub fn watch_views(&mut self, id: RuntimeId, platform: &str, sdk: u16, known: Vec<String>) {
        self.post(id, Action::WatchViews(id, platform.to_owned(), sdk, known));
    }
    pub fn forget(&mut self, runtime: RuntimeId) {
        if let Some(routes) = self.routes.as_mut() {
            routes.remove(runtime);
        }
        self.hosts.retain(|h| h.id != runtime);
        self.threads.retain(|t| t.id.runtime != runtime);
        self.unread.retain(|id| id.runtime != runtime);
        self.pending.retain(|id, _| id.runtime != runtime);
        self.errors.retain(|id, _| id.runtime != runtime);
        self.edits.retain(|id, _| id.runtime != runtime);
        self.conflicts.retain(|id, _| id.runtime != runtime);
        self.opening.remove(&runtime);
        if self.focus == Some(runtime) {
            self.focus = None;
        }
        if self.selected.is_some_and(|id| id.runtime == runtime) {
            self.clear_selection();
        }
        self.close_browser();
    }
    fn clear_selection(&mut self) {
        self.selected = None;
        self.items.clear();
        self.draft.clear();
        self.folder.clear();
        self.worktree = None;
        self.older = false;
    }
    pub fn browse(&mut self, runtime: RuntimeId, path: Option<PathBuf>) {
        let token = Uuid::new_v4();
        self.global = None;
        if self.post(runtime, Action::Browse(runtime, token, path)) {
            self.browse_request = Some((runtime, token));
        }
    }
    pub fn loading_folders(&self) -> bool {
        self.browse_request.is_some()
    }
    pub fn close_browser(&mut self) {
        self.browse_request = None;
        self.browsing = None;
    }
    pub fn start_in(&mut self, runtime: RuntimeId, path: PathBuf) {
        self.global = self.try_start_in(runtime, path).err();
    }

    pub fn try_start_in(&mut self, runtime: RuntimeId, path: PathBuf) -> char_api::Result<()> {
        self.try_open(runtime, Action::Folder(runtime, path))
    }

    fn with_routes(routes: Routes) -> Self {
        let hosts = routes
            .names
            .iter()
            .map(|(id, name)| Host {
                id: *id,
                name: name.clone(),
                online: false,
                error: None,
                workspaces: vec![],
                harnesses: HashMap::new(),
                can_choose_harness: false,
            })
            .collect();
        Self {
            routes: Some(routes),
            hosts,
            ..Self::default()
        }
    }

    pub fn attach(routes: Routes, catalog: Catalog, first: Option<Snapshot>) -> Self {
        let local = routes.local;
        let mut chat = Self::with_routes(routes);
        chat.apply(Event::Connected(catalog));
        if let Some(s) = first {
            chat.focus = Some(local);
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
    pub fn is_local(&self, runtime: RuntimeId) -> bool {
        self.routes
            .as_ref()
            .is_some_and(|routes| routes.local == runtime)
    }
    pub fn embedded(&self) -> bool {
        self.routes.as_ref().is_some_and(|r| r.embedded)
    }

    pub fn multi(&self) -> bool {
        self.hosts.len() > 1
            || self.routes.as_ref().is_none_or(|r| r.local.is_nil())
            || self.hosts.first().is_some_and(|h| h.workspaces.len() > 1)
    }
    pub fn connected(&self) -> bool {
        self.routes.is_some()
    }
    pub fn conflict(&self) -> bool {
        self.selected
            .is_some_and(|id| self.conflicts.contains_key(&id))
    }
    pub fn global_error(&self) -> Option<&Failure> {
        self.global.as_ref().or(self.cleanup_warning.as_ref())
    }
    pub fn error(&self) -> Option<&Failure> {
        self.global_error()
            .or_else(|| self.host()?.error.as_ref())
            .or_else(|| self.errors.get(&self.selected?))
    }
    pub fn dismiss(&mut self) {
        if self.global.take().is_none()
            && self.cleanup_warning.take().is_none()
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
            self.select_session(id);
        }
    }
    pub fn pending(&self) -> bool {
        self.selected
            .is_some_and(|id| self.pending.contains_key(&id))
    }
    pub fn stopped_owner(&self, runtime: RuntimeId) -> bool {
        self.routes
            .as_ref()
            .is_some_and(|r| r.embedded && r.local == runtime)
            && self.hosts.iter().any(|h| h.id == runtime && !h.online)
    }
    fn ready(&self) -> bool {
        self.online()
            && !self.pending()
            && self
                .selected
                .is_some_and(|id| !self.opening.contains_key(&id.runtime))
    }
    pub fn can_send(&self) -> bool {
        self.ready()
            && !self.conflict()
            && !self.draft.trim().is_empty()
            && self.current().is_some_and(|t| {
                !t.session.setup.archived
                    && t.available
                    && t.session.activity != Activity::AwaitingApproval
            })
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
    fn open_blocker(&self, runtime: RuntimeId) -> Option<&'static str> {
        if self.opening.contains_key(&runtime) {
            Some("another chat is opening")
        } else if self.pending.keys().any(|id| id.runtime == runtime) {
            Some("a command is pending")
        } else {
            None
        }
    }

    // Selection can also be a background refresh. Only explicit chat creation
    // should surface a busy runtime as a rejected user action.
    fn select_session(&mut self, id: SessionRef) {
        self.open_for(id.runtime, Action::Select(id), OpenReason::Navigate);
    }
    fn open_for(&mut self, runtime: RuntimeId, action: Action, reason: OpenReason) {
        if self.open_blocker(runtime).is_none()
            && self.hosts.iter().any(|h| h.id == runtime && h.online)
            && let Err(error) = self.post_open(runtime, action, reason)
        {
            self.global = Some(error);
        }
    }

    fn try_open(&mut self, runtime: RuntimeId, action: Action) -> char_api::Result<()> {
        if let Some(reason) = self.open_blocker(runtime) {
            return Err(Failure::new(
                "chat.open.busy",
                "This runtime is busy. Try again in a moment.",
                format!("Start a chat on runtime {runtime}: {reason}"),
            ));
        }
        if !self.hosts.iter().any(|h| h.id == runtime && h.online) {
            return Err(Failure::new(
                "chat.open.offline",
                "This runtime is offline. Reconnect and try again.",
                format!("Open chat on runtime {runtime}: host is not online"),
            ));
        }
        self.post_open(runtime, action, OpenReason::Navigate)
    }

    fn post_open(
        &mut self,
        runtime: RuntimeId,
        action: Action,
        reason: OpenReason,
    ) -> char_api::Result<()> {
        let routes = self.routes.as_ref().ok_or_else(|| {
            Failure::new(
                "chat.open.disconnected",
                "Char is disconnected. Reopen Char and try again.",
                format!("Open chat on runtime {runtime}: no client routes"),
            )
        })?;
        routes.post(runtime, action)?;
        self.opening.insert(runtime, reason);
        self.focus = Some(runtime);
        Ok(())
    }
    pub fn show_stopped_owner(&mut self, runtime: RuntimeId) {
        if self.stopped_owner(runtime)
            && let Some(mut e) = self
                .hosts
                .iter()
                .find(|h| h.id == runtime)
                .and_then(|h| h.error.clone())
        {
            e.message = format!(
                "Local work stopped. {} Reopen Char to check your sessions.",
                e.message
            );
            self.global = Some(e);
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
            self.select_session(id);
        } else if !self.opening.contains_key(&id.runtime) {
            self.focus = None;
        }
    }
    pub fn new_chat(&mut self, folder: PathBuf) {
        if let Some(r) = &self.routes {
            self.start_in(r.local, folder);
        }
    }
    pub fn create(&mut self, w: WorkspaceRef) {
        self.global = self.try_create(w).err();
    }
    pub fn try_create(&mut self, w: WorkspaceRef) -> char_api::Result<()> {
        self.try_open(w.runtime, Action::New(w))
    }
    // Only follow an archive confirmed for this view. Another host may already
    // be opening, and a managed checkout may have just been removed.
    fn after_archive(&mut self, id: SessionRef) {
        if self.selected != Some(id) || self.focus.is_some() || self.folder.as_os_str().is_empty() {
            return;
        }
        let action = self
            .host()
            .and_then(|h| h.workspaces.iter().find(|w| w.path == self.folder))
            .map_or_else(
                || Action::Folder(id.runtime, self.folder.clone()),
                |w| Action::New(w.id),
            );
        self.open_for(id.runtime, action, OpenReason::AfterArchive(id));
        if self.focus.is_none() {
            self.clear_selection();
        }
    }
    pub fn load_tool(&mut self, key: Uuid) {
        if let Some(id) = self.selected {
            self.post(id.runtime, Action::ToolDetails(id, key));
        }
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
        if !self.opening.contains_key(&id.runtime) {
            self.focus = None;
        }
        self.draft = text.clone();
        if let Some(send) = self.pending.get_mut(&id).filter(|p| p.sent.is_some()) {
            send.next = Some(text);
            return;
        }
        if let Some(local) = self.conflicts.get_mut(&id) {
            *local = text;
            return;
        }
        if let Some(edit) = self.edits.get_mut(&id) {
            edit.text = text;
            return;
        }
        self.save(id, self.draft_version, text);
    }
    fn save(&mut self, id: SessionRef, version: i64, text: String) {
        let guard = Guard {
            draft: version,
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
        let starting = !t.session.setup.started
            && self.worktree.as_ref().is_some_and(|picker| {
                t.session
                    .setup
                    .options
                    .get(&picker.plugin)
                    .is_some_and(|v| v != &picker.local)
            });
        self.errors.remove(&id);
        if let Some(edit) = self.edits.get_mut(&id) {
            edit.queued = Some((guard, cmd));
        } else if !self.post(id.runtime, Action::Run(id, guard, cmd)) {
            return;
        }
        self.focus = None;
        self.pending.insert(
            id,
            Pending {
                progress: starting.then_some("Creating worktree…"),
                sent: Some(std::mem::take(&mut self.draft)),
                ..Default::default()
            },
        );
    }
    pub fn progress(&self) -> Option<&'static str> {
        let id = self.selected?;
        if self.opening.get(&id.runtime) == Some(&OpenReason::AfterArchive(id)) {
            return Some("Opening chat…");
        }
        self.pending.get(&id)?.progress
    }
    pub fn local_session(&self) -> bool {
        self.routes
            .as_ref()
            .is_some_and(|r| self.selected.is_some_and(|s| s.runtime == r.local))
    }
    pub fn supports(&self, id: &str) -> bool {
        self.host().is_some_and(|h| h.harnesses.contains_key(id))
    }
    pub fn can_choose_harness(&self) -> bool {
        self.ready()
            && self
                .host()
                .is_some_and(|h| h.can_choose_harness && h.harnesses.len() > 1)
            && self
                .current()
                .is_some_and(|c| !c.session.setup.started && !c.session.setup.archived && !c.busy())
    }
    pub fn harness_choices(&self) -> Vec<(&str, &str)> {
        if !self.can_choose_harness() {
            return Vec::new();
        }
        let mut choices: Vec<_> = self
            .host()
            .unwrap()
            .harnesses
            .iter()
            .map(|(id, name)| (id.as_str(), name.as_str()))
            .collect();
        choices.sort_unstable_by_key(|(id, name)| (*name, *id));
        choices
    }
    pub fn choose_harness(&mut self, value: &str) {
        if self.can_choose_harness()
            && self.supports(value)
            && self
                .current()
                .is_some_and(|c| !c.session.setup.started && c.session.harness != value)
        {
            self.dismiss();
            self.control(Command::Configure {
                plugin: "char.harness".into(),
                value: value.into(),
            });
        }
    }
    pub fn configure(&mut self, value: String) {
        if let Some(picker) = &self.worktree {
            let plugin = picker.plugin.clone();
            self.dismiss();
            self.control(Command::Configure { plugin, value });
        }
    }
    pub fn archive(&mut self) {
        self.dismiss();
        self.control(Command::Archive)
    }
    pub fn restore(&mut self) {
        self.dismiss();
        self.control(Command::Restore)
    }
    pub fn stop(&mut self) {
        self.control(Command::Stop)
    }
    pub fn decide(&mut self, allowed: bool) {
        self.control(Command::Decide(allowed))
    }
    fn control(&mut self, cmd: Command) {
        if self.ready()
            && let Some(t) = self.current()
        {
            let id = t.id;
            let progress = match cmd {
                Command::Archive => Some("Archiving chat…"),
                Command::Restore => Some("Restoring chat…"),
                _ => None,
            };
            if self.post(id.runtime, Action::Run(id, t.session.guard, cmd)) {
                self.focus = None;
                self.pending.insert(
                    id,
                    Pending {
                        progress,
                        ..Default::default()
                    },
                );
            }
        }
    }
    pub fn disconnect(&mut self) {
        self.routes.take();
    }
    fn cancel_pending(&mut self, id: SessionRef) {
        if let Some(pending) = self.pending.remove(&id)
            && let Some(sent) = pending.sent
        {
            let text = match &pending.next {
                Some(next) if pending.revision.is_some() => next.clone(),
                Some(next) if !next.is_empty() => format!("{sent}\n{next}"),
                _ => sent,
            };
            if let Some(edit) = self.edits.get_mut(&id) {
                edit.text.clone_from(&text);
            } else if pending.next.is_some()
                || self
                    .errors
                    .get(&id)
                    .is_some_and(|e| e.site == "draft.conflict")
            {
                self.conflicts.insert(id, text.clone());
                self.errors.entry(id).or_insert_with(unsaved);
            }
            if self.selected == Some(id) {
                self.draft = text;
            }
        }
    }
    fn preserve(&mut self, id: SessionRef) {
        if let Some(edit) = self.edits.remove(&id) {
            self.conflicts.insert(id, edit.text);
            self.errors.entry(id).or_insert_with(unsaved);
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
            if !self.post(id.runtime, Action::Run(id, guard, cmd)) {
                self.cancel_pending(id);
            }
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
            if let Some(origin) = thread.session.project()
                && !host.workspaces.iter().any(|w| w.path == origin)
            {
                self.post(runtime, Action::ResolveProject(runtime, origin.to_owned()));
            }
            self.threads.insert(0, thread);
        }
    }
    pub fn apply(&mut self, event: Event) {
        match event {
            Event::Views(..) => {}
            Event::Registered(ws) => {
                if let Some(h) = self.hosts.iter_mut().find(|h| h.id == ws.id.runtime)
                    && !h.workspaces.iter().any(|w| w.id == ws.id)
                {
                    h.workspaces.push(ws);
                }
            }
            Event::Browsed(token, result) => {
                if let Some((id, current)) = self.browse_request
                    && current == token
                {
                    self.browse_request = None;
                    match result {
                        Ok(f) => self.browsing = Some((id, f)),
                        Err(e) => self.global = Some(e),
                    }
                }
            }
            Event::Connected(c) => {
                let runtime = c.runtime;
                if let Some(h) = self.hosts.iter_mut().find(|h| h.id == runtime) {
                    if h.error.is_some() && self.global == h.error {
                        self.global = None;
                    }
                    h.online = true;
                    h.error = None;
                    h.workspaces = c.workspaces;
                    h.can_choose_harness = c.can_choose_harness;
                    h.harnesses = c
                        .harnesses
                        .into_keys()
                        .map(|id| {
                            let name = harness_name(&id);
                            (id, name)
                        })
                        .collect();
                    self.threads.retain(|t| t.id.runtime != runtime);
                    self.threads
                        .extend(c.sessions.into_iter().map(|s| h.thread(s)));
                }
                // A gap can swallow a command's notice even while its host
                // is in the background. Release only acknowledged commands.
                if let Some((id, revision)) = self
                    .pending
                    .iter()
                    .find_map(|(id, p)| (id.runtime == runtime).then_some((*id, p.revision?)))
                {
                    self.cancel_pending(id);
                    if !self.observer
                        && self.selected == Some(id)
                        && self.current().is_some_and(|t| {
                            t.session.setup.archived && t.session.revision == revision
                        })
                    {
                        self.after_archive(id);
                        return;
                    }
                }
                if let Some(id) = self.selected.filter(|id| id.runtime == runtime) {
                    self.select_session(id);
                }
            }
            Event::Warning(e) => self.global = Some(e),
            Event::Offline(runtime, e) => {
                if self.browse_request.is_some_and(|(id, _)| id == runtime)
                    || self.browsing.as_ref().is_some_and(|(id, _)| *id == runtime)
                {
                    self.close_browser();
                    self.global = Some(e.clone());
                }
                let reason = self.opening.remove(&runtime);
                if self.focus == Some(runtime) {
                    self.focus = None;
                    if let Some(OpenReason::AfterArchive(id)) = reason
                        && self.selected == Some(id)
                    {
                        // Without a selection the welcome screen no longer
                        // inherits this host's error. Keep it until reconnect.
                        self.global = Some(e.clone());
                        self.clear_selection();
                    }
                }
                if let Some(h) = self.hosts.iter_mut().find(|h| h.id == runtime) {
                    h.online = false;
                    h.error = Some(e);
                }
                if self.selected.is_none_or(|id| id.runtime != runtime) {
                    self.show_stopped_owner(runtime);
                }
                for id in self
                    .pending
                    .keys()
                    .filter(|id| id.runtime == runtime)
                    .copied()
                    .collect::<Vec<_>>()
                {
                    self.cancel_pending(id);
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
                self.opening.remove(&id.runtime);
                if self.focus != Some(id.runtime) {
                    self.upsert(id.runtime, s.session);
                    return;
                }
                self.focus = None;
                if self.selected.is_none()
                    && self
                        .global
                        .as_ref()
                        .is_some_and(|e| e.site == "host.workspace")
                {
                    self.global = None;
                }
                self.selected = Some(id);
                self.unread.remove(&id);
                self.worktree = s.worktree.map(|p| *p);
                self.folder = s.session.project().map(PathBuf::from).unwrap_or_default();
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
            Event::ToolDetails(id, key, result) => {
                if self.selected == Some(id)
                    && let Some(item) = self.items.iter_mut().find(|item| {
                        item.info
                            .tool
                            .as_ref()
                            .is_some_and(|t| t.details == Some(key))
                    })
                {
                    match result {
                        Ok(tool) => item.info.tool = Some(tool),
                        Err(error) => {
                            self.errors.insert(id, error);
                        }
                    }
                }
            }
            Event::Accepted(id, revision) => {
                if let Some(pending) = self.pending.get_mut(&id) {
                    pending.revision = Some(revision);
                }
            }
            Event::SaveError(id, error) => {
                self.errors.insert(id, error);
                if self.edits.get(&id).is_some_and(|e| e.queued.is_some()) {
                    self.cancel_pending(id);
                }
                self.preserve(id);
            }
            Event::CommandError(id, error) => {
                self.errors.insert(id, error);
                self.cancel_pending(id);
            }
            Event::HistoryError(id, error) => {
                self.errors.insert(id, error);
                if self.selected == Some(id) {
                    self.older = true;
                }
            }
            Event::OpenError(runtime, mut error) => {
                let reason = self.opening.remove(&runtime);
                if self.focus == Some(runtime) {
                    self.focus = None;
                    // The archive already succeeded. Return to the workspace
                    // chooser instead of reopening a read-only transcript.
                    if let Some(OpenReason::AfterArchive(id)) = reason
                        && self.selected == Some(id)
                    {
                        self.clear_selection();
                        error.message = format!("Chat archived. {}", error.message);
                    }
                    if let Some(host) = self.hosts.iter().find(|h| h.id == runtime) {
                        error.message = format!("{} · {}", host.name, error.message);
                    }
                    self.global = Some(error);
                }
            }
            Event::Delta(id, revision, text) => {
                if self.selected == Some(id) {
                    let turn = self.current().and_then(|t| t.session.guard.run);
                    char_client::append_timed(&mut self.items, &Change::Delta(text), turn, 0);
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
                let confirmed =
                    self.pending.get(&id).and_then(|p| p.revision) == Some(session.revision);
                if confirmed && let Some(next) = self.pending.remove(&id).and_then(|p| p.next) {
                    self.save(id, session.guard.draft, next);
                }
                if confirmed && session.setup.archived && !self.observer {
                    self.after_archive(id);
                }
                if visible {
                    if let Some(text) = draft
                        && !self.pending.get(&id).is_some_and(|p| p.sent.is_some())
                        && session.guard.draft >= self.draft_version
                        && !self.edits.contains_key(&id)
                        && !self.conflict()
                    {
                        self.draft = text;
                        self.draft_version = session.guard.draft;
                    }
                    if let Some(c) = change {
                        let turn = session
                            .guard
                            .run
                            .or_else(|| self.current().and_then(|t| t.session.guard.run));
                        if matches!(c, Change::Finished)
                            && let Some(item) = self.items.last_mut()
                            && item.kind == char_api::Kind::Assistant
                        {
                            item.info.updated_ms = session.updated_ms;
                        }
                        char_client::append_timed(&mut self.items, &c, turn, session.updated_ms);
                        match c {
                            // Cleanup can fail after the archive has committed.
                            // Keep the notice visible in the new chat.
                            Change::CleanupFailed(error) if confirmed => {
                                self.cleanup_warning = Some(error)
                            }
                            Change::Failed(error) | Change::CleanupFailed(error) => {
                                self.errors.insert(id, error);
                            }
                            _ => {}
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
            harnesses: HashMap::new(),
            can_choose_harness: false,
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

pub mod sidebar;
