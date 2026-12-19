#[path = "sidebar.rs"]
mod sidebar;
#[path = "view.rs"]
mod view;
use char_api::{Change, Failure, Kind, Result};
use char_chat::{Chat, Driver, Event, ThreadDisplay};
use rune::{AppSpec, FileDialogOptions, Key, KeyEvent, TextEdit, Tx};
use std::{cell::Cell, thread, time::Duration};

type Start = fn() -> Result<(Chat, Driver)>;

// Tx::open_folder compiles even without a native picker. Require it in every desktop build.
const _: fn() -> rune::FileDialogs = rune::FileDialogs::native;

#[derive(Default)]
struct Window {
    chat: Chat,
    input: TextEdit,
    search: TextEdit,
    sidebar: sidebar::Sidebar,
    override_path: Option<std::path::PathBuf>,
    narrow: Cell<bool>,
    hidden: bool,
    drawer: bool,
    choosing: bool,
    archived: bool,
    copied_path: bool,
    details: bool,
    copied: Option<i64>,
    timeline_version: u64,
    worker: Option<thread::JoinHandle<()>>,
    start: Option<Start>,
    handle: Option<rune::AppHandle<Window>>,
}

impl Window {
    fn sync_sidebar(&mut self) {
        self.sidebar.sync(
            &self.chat,
            &self.search.text,
            self.choosing,
            self.archived,
            false,
            None,
        );
    }

    fn connect(&mut self) {
        let (Some(start), Some(handle)) = (self.start, self.handle.clone()) else {
            return;
        };
        self.details = false;
        match start() {
            Ok((chat, driver)) => {
                self.input = TextEdit::new(chat.draft.clone());
                self.input.focused = true;
                self.chat = chat;
                self.sidebar
                    .start(self.override_path.clone(), handle.clone());
                self.archived = self
                    .chat
                    .current()
                    .is_some_and(|t| t.session.setup.archived);
                self.sidebar
                    .sync(&self.chat, "", false, self.archived, true, None);
                self.worker = Some(thread::spawn(move || {
                    driver(Box::new(move |event| {
                        handle.update(move |w, tx| w.receive(event, tx));
                    }))
                }));
            }
            Err(e) => self.chat.global = Some(e),
        }
    }

    fn retry(&mut self, tx: &mut Tx) {
        self.connect();
        if self.chat.current().is_some() {
            tx.focus("input", false);
        }
    }

    fn receive(&mut self, event: Event, tx: &mut Tx) {
        let opening = if let Event::Open(id, _) = &event {
            Some(*id)
        } else {
            None
        };
        let sent = matches!(&event,Event::Changed(runtime,session,Some(Change::Added(Kind::User|Kind::Steering,_)),_) if self.chat.selected.is_some_and(|id|id.runtime==*runtime&&id.session==session.id));
        let catalog = matches!(
            event,
            Event::Connected(..) | Event::Offline(..) | Event::Registered(..)
        );
        let changed = match &event {
            Event::Changed(runtime, s, ..) => Some(char_api::client::SessionRef {
                runtime: *runtime,
                session: s.id,
            }),
            Event::Open(id, _) => Some(*id),
            _ => None,
        };
        let delta = matches!(event, Event::Delta(..));
        // Observe actual appends instead of duplicating the client's list
        // of changes that produce items. Snapshots and streaming deltas can
        // also replace or extend text without changing the item count.
        let before = self.chat.items.len();
        let replaces_text = match &event {
            Event::Open(..) => true,
            Event::Delta(id, ..) => Some(*id) == self.chat.selected,
            Event::Changed(_, _, Some(Change::Delta(_)), _) => changed == self.chat.selected,
            _ => false,
        };
        let configured = matches!(&event, Event::Changed(runtime,session,Some(Change::SetupChanged|Change::CleanupFailed(_)),_) if self.chat.selected.is_some_and(|id|id.runtime==*runtime&&id.session==session.id));
        let was_working = self.chat.progress().is_some();
        self.chat.apply(event);
        if replaces_text || before != self.chat.items.len() {
            self.timeline_version += 1;
        }
        let opened = opening.is_some() && opening == self.chat.selected;
        if opened || configured {
            self.copied_path = false;
            self.archived = self
                .chat
                .current()
                .is_some_and(|t| t.session.setup.archived);
            self.details = false;
        }
        if opened || self.input.text.as_str() != self.chat.draft {
            self.input = TextEdit::new(self.chat.draft.clone());
        }
        if opened {
            self.chat.close_browser();
            self.choosing = false;
            self.drawer = false;
            self.details = false;
            self.copied = None;
            self.search = TextEdit::new("");
            tx.instant();
        }
        if !delta {
            self.sidebar.sync(
                &self.chat,
                &self.search.text,
                self.choosing,
                self.archived,
                catalog,
                changed,
            );
        }
        if opened || sent || configured || (was_working && self.chat.progress().is_none()) {
            tx.focus(
                if self
                    .chat
                    .current()
                    .is_some_and(|t| t.session.setup.archived)
                {
                    "restore"
                } else {
                    "input"
                },
                false,
            );
            tx.scroll_to_bottom("timeline");
        }
    }

    fn new_chat(&mut self, tx: &mut Tx) {
        self.chat.close_browser();
        if self.chat.multi() {
            self.choosing = !self.choosing;
            self.drawer = self.narrow.get();
            self.hidden = false;
            self.search = TextEdit::new("");
            self.sync_sidebar();
            tx.instant();
            return;
        }
        if !self.chat.online() {
            return;
        }
        if self.chat.folder.as_os_str().is_empty() {
            self.local_folder(tx);
            return;
        }
        self.chat.new_chat(self.chat.folder.clone());
        tx.focus("input", false);
    }

    fn folder(&mut self, tx: &mut Tx) {
        if self.chat.multi() {
            if !self.choosing {
                self.new_chat(tx);
            }
        } else if self.chat.online() {
            self.local_folder(tx);
        }
    }

    fn local_folder(&mut self, tx: &mut Tx) {
        tx.open_folder(
            FileDialogOptions {
                title: "New chat in folder".into(),
                ..Default::default()
            },
            |w: &mut Window, result, tx| {
                match result {
                    Ok(Some(path)) => w.chat.new_chat(path.canonicalize().unwrap_or(path)),
                    Ok(None) => {}
                    Err(e) => {
                        w.chat.global = Some(Failure::new(
                            "desktop.folder",
                            "Couldn’t open that folder. Try another folder.",
                            format!("folder picker failed: {e:?}"),
                        ))
                    }
                }
                tx.focus("input", false);
            },
        );
    }

    fn send(&mut self, tx: &mut Tx) {
        self.details = false;
        self.chat.send();
        self.sync_sidebar();
        if self.input.text.as_str() != self.chat.draft {
            self.input = TextEdit::new(self.chat.draft.clone());
        }
        tx.focus("input", false);
    }

    fn toggle(&mut self, tx: &mut Tx) {
        self.choosing = false;
        self.sync_sidebar();
        if self.narrow.get() {
            self.drawer = !self.drawer
        } else {
            self.hidden = !self.hidden
        }
        tx.instant();
    }

    fn key(&mut self, e: &KeyEvent, tx: &mut Tx) -> bool {
        if !self.chat.connected() && !matches!(e.key, Key::Command('q' | 'w') | Key::Escape) {
            return false;
        }
        match e.key {
            Key::Command('n') => self.new_chat(tx),
            Key::Command('o') => self.folder(tx),
            Key::Command('b') => self.toggle(tx),
            Key::Command('f') => {
                // Repeated ⌘F must keep the temporary editor until SearchInput mounts.
                self.sidebar.finding |= self.choosing;
                self.choosing = false;
                self.hidden = false;
                self.drawer = self.narrow.get();
                tx.focus("search", false);
            }
            Key::Command('q') | Key::Command('w') => tx.quit(),
            Key::Escape if self.details => self.details = false,
            Key::Escape if self.choosing => self.choosing = false,
            Key::Escape if self.drawer => self.drawer = false,
            Key::Escape if !self.search.text.is_empty() => {
                self.search = TextEdit::new("");
                tx.focus("input", false);
            }
            Key::Escape if self.chat.current().is_some_and(|t| t.busy()) => self.chat.stop(),
            _ => return false,
        }
        self.sync_sidebar();
        true
    }
}

pub fn run(start: Start, override_path: Option<std::path::PathBuf>) {
    let spec = AppSpec {
        min_size: Some((580., 440.)),
        on_key: Some(Window::key),
        ..AppSpec::new("Char", (1100., 760.), Window::default, view::render)
    };
    let app = rune::App::new(spec);
    let mut state = Window {
        start: Some(start),
        override_path,
        handle: Some(app.handle()),
        ..Window::default()
    };
    state.connect();
    let handle = app.handle();
    app.with_state(state)
        .chrome(rune::Chrome {
            full_size_content: true,
            traffic_lights: Some((14., 19.)),
            drag_regions: true,
        })
        .on_ready(move |_| handle.update(|_, tx| tx.focus("input", false)))
        .on_quit_cleanup(Duration::from_secs(3), |s, cleanup, _| {
            s.chat.disconnect();
            let worker = s.worker.take();
            thread::spawn(move || {
                if let Some(handle) = worker {
                    let _ = handle.join();
                }
                cleanup.finish();
            });
        })
        .run();
}
