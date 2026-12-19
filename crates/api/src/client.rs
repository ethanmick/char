//! In-process application boundary. Renderers observe results on their own UI thread.
use super::{Change, Command, Failure, Item, Session, SessionId};
use std::{path::PathBuf, sync::mpsc::Sender};

pub type Client = Sender<Request>;
pub type Driver = Box<dyn FnOnce(Box<dyn Fn(Event) + Send>) + Send>;

pub struct Thread {
    pub session: Session,
    pub harness: &'static str,
    pub available: bool,
}

pub struct Page {
    pub items: Vec<Item>,
    pub older: bool,
}

pub enum Event {
    Open {
        threads: Vec<Thread>,
        id: SessionId,
        page: Page,
        draft: String,
    },
    Older(SessionId, Page),
    Updated {
        session: Session,
        change: Change,
        restored: Option<String>,
    },
    Error(Option<SessionId>, Failure),
}

pub enum Request {
    New(PathBuf),
    Select(SessionId),
    Earlier(SessionId, i64),
    Run(SessionId, Command),
}
