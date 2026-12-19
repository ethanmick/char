//! Toolkit-independent conversation state and actions for the desktop client.
use char_api::client::{Client, Request};
pub use char_api::client::{Driver, Event, Thread};
use char_api::{Activity, Command, Failure, Input, Item, SessionId};
use std::{collections::HashMap, path::PathBuf};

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

#[derive(Default)]
pub struct Chat {
    tx: Option<Client>,
    pub threads: Vec<Thread>,
    pub selected: Option<SessionId>,
    pub items: Vec<Item>,
    pub older: bool,
    pub draft: String,
    pub unread: std::collections::HashSet<SessionId>,
    pub pending: bool,
    pub opening: bool,
    errors: HashMap<SessionId, Failure>,
    pub global: Option<Failure>,
    pub folder: PathBuf,
    initial_folder: PathBuf,
}

impl Chat {
    pub fn attach(client: Client, folder: PathBuf, first: Event) -> Self {
        let mut chat = Self {
            tx: Some(client),
            initial_folder: folder.clone(),
            folder,
            ..Self::default()
        };
        chat.apply(first);
        chat
    }

    pub fn current(&self) -> Option<&Thread> {
        self.threads
            .iter()
            .find(|t| Some(t.session.id) == self.selected)
    }

    pub fn error(&self) -> Option<&Failure> {
        self.global
            .as_ref()
            .or_else(|| self.errors.get(&self.selected?))
    }

    pub fn dismiss(&mut self) {
        if self.global.take().is_none()
            && let Some(id) = self.selected
        {
            self.errors.remove(&id);
        }
    }

    pub fn can_send(&self) -> bool {
        !self.opening
            && !self.pending
            && !self.draft.trim().is_empty()
            && self
                .current()
                .is_some_and(|t| t.available && t.session.activity != Activity::AwaitingApproval)
    }

    pub fn select(&mut self, id: SessionId) {
        if !self.opening && !self.pending && self.selected != Some(id) {
            self.opening = self.post(Request::Select(id));
        }
    }

    pub fn new_chat(&mut self, folder: PathBuf) {
        if !self.opening && !self.pending {
            self.opening = self.post(Request::New(folder));
        }
    }

    pub fn earlier(&mut self) {
        if self.older
            && let (Some(id), Some(first)) = (self.selected, self.items.first())
        {
            self.older = false;
            self.post(Request::Earlier(id, first.id));
        }
    }

    pub fn edit(&mut self, text: String) {
        if let Some(id) = self.selected {
            self.draft = text;
            self.post(Request::Run(id, Command::SaveDraft(self.draft.clone())));
        }
    }

    pub fn send(&mut self) {
        if !self.can_send() {
            return;
        }
        let Some(t) = self.current() else { return };
        let id = t.session.id;
        let cmd = if t.busy() {
            Command::Steer(self.draft.clone())
        } else {
            Command::Submit(Input::Message(self.draft.clone()))
        };
        self.errors.remove(&id);
        self.pending = self.post(Request::Run(id, cmd));
    }

    pub fn stop(&mut self) {
        self.control(Command::Stop)
    }
    pub fn decide(&mut self, allowed: bool) {
        self.control(Command::Decide(allowed))
    }
    fn control(&mut self, cmd: Command) {
        if let Some(id) = self.selected
            && !self.pending
            && !self.opening
        {
            self.pending = self.post(Request::Run(id, cmd));
        }
    }

    fn post(&mut self, request: Request) -> bool {
        if self.tx.as_ref().is_some_and(|tx| tx.send(request).is_ok()) {
            return true;
        }
        self.global = Some(Failure::new(
            "desktop.connection",
            "The session service is unavailable. Reopen Char.",
            "request channel closed",
        ));
        false
    }

    pub fn disconnect(&mut self) {
        self.tx.take();
    }

    pub fn apply(&mut self, event: Event) {
        use char_api::{Change, Kind};
        match event {
            Event::Open {
                threads,
                id,
                page,
                draft,
            } => {
                self.threads = threads;
                self.selected = Some(id);
                self.unread.remove(&id);
                self.folder = self
                    .current()
                    .and_then(|t| t.session.workspace.clone())
                    .unwrap_or_else(|| self.initial_folder.clone());
                self.draft = draft;
                self.items = page.items;
                self.older = page.older;
                self.opening = false;
                self.pending = false;
            }
            Event::Older(id, mut page) if Some(id) == self.selected => {
                page.items.append(&mut self.items);
                self.items = page.items;
                self.older = page.older;
            }
            Event::Older(..) => {}
            Event::Error(id, error) => {
                if let Some(id) = id {
                    self.errors.insert(id, error);
                } else {
                    self.global = Some(error);
                }
                if id.is_none() || id == self.selected {
                    self.pending = false;
                    self.opening = false;
                }
            }
            Event::Updated {
                session,
                change,
                restored,
            } => {
                let id = session.id;
                let visible = Some(id) == self.selected;
                if let Some(t) = self.threads.iter_mut().find(|t| t.session.id == id) {
                    t.session = session;
                }
                if !visible
                    && matches!(
                        change,
                        Change::Finished | Change::Failed(_) | Change::Added(Kind::Approval, _)
                    )
                {
                    self.unread.insert(id);
                }
                match change {
                    Change::Failed(error) => {
                        if visible {
                            self.pending = false;
                            if self.draft.is_empty()
                                && let Some(text) = restored
                            {
                                self.draft = text;
                            }
                            self.append(Kind::Status, error.message.to_owned());
                        }
                        self.errors.insert(id, error);
                    }
                    Change::Added(kind, text) if visible => {
                        if matches!(kind, Kind::User | Kind::Steering) && self.draft == text {
                            self.draft.clear();
                        }
                        if matches!(
                            kind,
                            Kind::User | Kind::Steering | Kind::Decision | Kind::Status
                        ) {
                            self.pending = false;
                        }
                        self.append(kind, text);
                    }
                    Change::Delta(text) if visible => {
                        if let Some(last) = self.items.last_mut()
                            && last.kind == Kind::Assistant
                        {
                            last.text.push_str(&text);
                        } else {
                            self.append(Kind::Assistant, text);
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    fn append(&mut self, kind: char_api::Kind, text: String) {
        // Negative IDs are view-local. Paging always uses the first persisted row.
        self.items.push(Item {
            id: -(self.items.len() as i64) - 1,
            kind,
            text,
        });
    }
}
