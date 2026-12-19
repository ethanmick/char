use char_api::{Activity, Command, SessionId, client::*};
use char_api::{Change, Result, Update};
use char_core::{Runtime, Storage};
use std::path::PathBuf;
use std::{
    sync::mpsc::{self, Receiver, RecvTimeoutError},
    time::{Duration, Instant},
};

struct Worker<S> {
    runtime: Runtime<S>,
    default: String,
    label: fn(&str) -> &'static str,
}

pub fn connect<S: Storage + Send + 'static>(
    runtime: Runtime<S>,
    default: String,
    folder: PathBuf,
    interval: Duration,
    label: fn(&str) -> &'static str,
) -> Result<(Client, Event, Driver)> {
    let mut worker = Worker {
        runtime,
        default,
        label,
    };
    let (tx, rx) = mpsc::channel();
    let current =
        worker.runtime.sessions()?.into_iter().find(|s| {
            s.harness == worker.default && s.workspace.as_ref().is_none_or(|p| p == &folder)
        });
    let id = if let Some(s) = current {
        s.id
    } else {
        worker.create(folder)?
    };
    Ok((
        tx,
        worker.open(id)?,
        Box::new(move |publish| worker.run(interval, rx, publish)),
    ))
}

impl<S: Storage> Worker<S> {
    fn create(&mut self, folder: PathBuf) -> Result<SessionId> {
        for s in self.runtime.sessions()? {
            if s.workspace.as_ref() == Some(&folder)
                && s.harness == self.default
                && s.preview.is_none()
                && s.activity == Activity::Idle
                && self.runtime.draft(s.id)?.is_empty()
                && self.runtime.history(s.id, None, 1)?.is_empty()
            {
                return Ok(s.id);
            }
        }
        Ok(self
            .runtime
            .create_in(&self.default, "New chat", Some(&folder))?
            .id)
    }
    fn page(&self, id: SessionId, before: Option<i64>) -> Result<Page> {
        let mut items = self.runtime.history(id, before, 51)?;
        let older = items.len() > 50;
        if older {
            items.remove(0);
        }
        Ok(Page { items, older })
    }
    fn open(&self, id: SessionId) -> Result<Event> {
        let threads = self
            .runtime
            .sessions()?
            .into_iter()
            .map(|session| Thread {
                available: self.runtime.capabilities(&session.harness).is_ok(),
                harness: (self.label)(&session.harness),
                session,
            })
            .collect();
        Ok(Event::Open {
            threads,
            id,
            page: self.page(id, None)?,
            draft: self.runtime.draft(id)?,
        })
    }

    fn update(&self, u: Update) -> Result<Event> {
        let restored = if matches!(u.change, Change::Failed(_)) {
            Some(self.runtime.draft(u.session)?)
        } else {
            None
        };
        Ok(Event::Updated {
            session: self.runtime.session(u.session)?,
            change: u.change,
            restored,
        })
    }

    fn handle(&mut self, req: Request) -> Result<Option<Event>> {
        Ok(Some(match req {
            Request::New(folder) => {
                let id = self.create(folder)?;
                self.open(id)?
            }
            Request::Select(id) => self.open(id)?,
            Request::Earlier(id, before) => Event::Older(id, self.page(id, Some(before))?),
            Request::Run(id, cmd) => {
                let u = self.runtime.dispatch(id, cmd)?;
                if u.change == Change::DraftSaved {
                    return Ok(None);
                }
                if matches!(u.change, Change::Added(char_api::Kind::Steering, _)) {
                    self.runtime
                        .dispatch(id, Command::SaveDraft(String::new()))?;
                }
                self.update(u)?
            }
        }))
    }

    fn run(
        mut self,
        interval: Duration,
        rx: Receiver<Request>,
        publish: Box<dyn Fn(Event) + Send>,
    ) {
        let mut next = Instant::now() + interval;
        loop {
            match rx.recv_timeout(next.saturating_duration_since(Instant::now())) {
                Ok(request) => {
                    let target = match &request {
                        Request::Run(id, _) => Some(*id),
                        _ => None,
                    };
                    match self.handle(request) {
                        Ok(Some(event)) => publish(event),
                        Ok(None) => {}
                        Err(error) => publish(Event::Error(target, error)),
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            if Instant::now() >= next {
                match self.runtime.tick() {
                    Ok(updates) => {
                        for update in updates {
                            match self.update(update) {
                                Ok(event) => publish(event),
                                Err(error) => publish(Event::Error(None, error)),
                            }
                        }
                    }
                    Err(error) => {
                        publish(Event::Error(None, error));
                        break;
                    }
                }
                next = Instant::now() + interval;
            }
        }
    }
}
