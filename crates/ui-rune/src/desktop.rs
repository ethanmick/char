#[path = "freehand.rs"]
mod freehand;
#[path = "picker.rs"]
mod picker;
#[path = "regions.rs"]
mod regions;
#[path = "renderer.rs"]
mod renderer;
#[path = "view.rs"]
mod view;
use char_api::{Change, Failure, Kind, Result};
use char_chat::{Chat, Driver, Event, ThreadDisplay};
use rune::{AppSpec, FileDialogOptions, Key, KeyEvent, TextEdit, Tx};
use std::{cell::Cell, thread, time::Duration};

#[derive(Clone, Copy, Default, PartialEq)]
pub enum Profile {
    #[default]
    Standard,
    Separate,
}

type Start = Box<dyn Fn(Profile) -> Result<(Chat, Driver)> + Send>;

// Tx::open_folder compiles even without a native picker. Require it in every desktop build.
const _: fn() -> rune::FileDialogs = rune::FileDialogs::native;

#[derive(Default)]
pub struct Window {
    customizing: bool,
    background: bool,
    profile: Profile,
    on_recovery: Option<Box<dyn FnOnce()>>,
    pub(crate) chat: Chat,
    pub(crate) transcript: crate::conversation::Cache,
    pub(crate) disclosures: crate::shared::Disclosures,
    pub(crate) pane_id: String,
    panes: std::collections::HashMap<String, Window>,
    observer_epoch: u64,
    regions: std::collections::HashMap<&'static str, renderer::View>,
    visible: std::cell::RefCell<std::collections::HashSet<String>>,
    dimensions: Cell<(u32, u32)>,
    view_revision: Cell<u64>,
    projected: Cell<Option<regions::ProjectionKey>>,
    item_revision: Cell<u64>,
    projected_items: Cell<Option<u64>>,
    menu_shortcuts: Vec<char_ui_runtime::registry::Shortcut>,
    settings: Option<freehand::Panel>,
    freehand_api: bool,
    freehand_ready: bool,
    input: TextEdit,
    search: TextEdit,
    find_on_open: bool,
    last_editor: Option<String>,
    sidebar: renderer::Sidebar,
    ui_dir: Option<std::path::PathBuf>,
    narrow: Cell<bool>,
    right_rail: Cell<bool>,
    hidden: bool,
    drawer: bool,
    picker: Option<picker::Picker>,
    folder_trigger: std::cell::RefCell<Option<String>>,
    folder_clicked: bool,
    picker_rect: Cell<Option<[f32; 4]>>,
    // A rejected choice can cover a browser that is still receiving listings.
    choice_error: Option<(Failure, bool)>,
    copied_path: bool,
    details: bool,
    pub(crate) copied: Option<i64>,

    worker: Option<thread::JoinHandle<()>>,
    start: Option<Start>,
    handle: Option<rune::AppHandle<Window>>,
}

fn is_draft_update(event: &Event) -> bool {
    matches!(
        event,
        Event::Saved(..) | Event::Changed(_, _, Some(Change::DraftSaved), _)
    )
}

impl Window {
    pub(crate) fn apply_chat_event(&mut self, event: Event) {
        self.disclosures.apply(&mut self.chat, event);
    }

    pub fn on_recovery(&mut self, callback: impl FnOnce() + 'static) {
        self.on_recovery = Some(Box::new(callback));
    }

    pub fn warn(&mut self, error: Failure) {
        self.chat.global = Some(error);
    }

    fn sync_sidebar(&mut self) {
        self.sidebar
            .sync(&self.chat, &self.search.text, false, None);
    }

    fn connect(&mut self) {
        let (Some(start), Some(handle)) = (self.start.as_ref(), self.handle.clone()) else {
            return;
        };
        self.details = false;
        match start(self.profile) {
            Ok((chat, driver)) => {
                self.input = TextEdit::new(chat.draft.clone());
                self.input.focused = true;
                self.chat = chat;
                self.refresh_mode();
                self.mount_views(handle.clone());
                self.sidebar.sync(&self.chat, "", true, None);
                self.worker = Some(thread::spawn(move || {
                    driver(Box::new(move |event| {
                        handle.update_if(move |w, tx| w.receive(event, tx));
                    }))
                }));
            }
            Err(e) => self.chat.global = Some(e),
        }
    }

    fn separate(&mut self, tx: &mut Tx) {
        if !self.can_separate() {
            return;
        }
        self.profile = Profile::Separate;
        // Never load the primary profile's local code in another profile.
        self.ui_dir = None;
        self.retry(tx);
    }

    fn can_separate(&self) -> bool {
        self.background
            && !self.chat.connected()
            && self.profile == Profile::Standard
            && self
                .chat
                .global
                .as_ref()
                .is_some_and(|e| e.site == "ember.profile.busy")
    }

    fn retry(&mut self, tx: &mut Tx) {
        if self.chat.connected() {
            return;
        }
        self.connect();
        if self.chat.connected()
            && let Some(ready) = self.on_recovery.take()
        {
            ready();
            return;
        }
        if self.chat.current().is_some() {
            tx.focus("input", false);
        }
    }

    /// Return whether Rune needs to commit a new view for this delivery.
    fn receive(&mut self, event: Event, tx: &mut Tx) -> bool {
        let receipt = matches!(event, Event::Saved(..));
        let failed_open = matches!(&event, Event::OpenError(runtime, _) | Event::Offline(runtime, _)
            if self.chat.opening_target() == Some(*runtime));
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
        let finished = matches!(
            &event,
            Event::Changed(_, _, Some(Change::Finished | Change::Failed(_)), _)
        ) && changed == self.chat.selected;
        let configured = matches!(&event, Event::Changed(runtime,session,Some(Change::SetupChanged|Change::CleanupFailed(_)),_) if self.chat.selected.is_some_and(|id|id.runtime==*runtime&&id.session==session.id));
        let was_working = self.chat.progress().is_some();
        // Draft acknowledgements still advance guards, release queued sends
        // and update native previews. ProjectionKey already tracks sendability,
        // errors and progress. Only a changed public title needs a new revision.
        let draft = is_draft_update(&event);
        let preview = draft && changed.is_some() && changed == self.chat.selected;
        let title = preview.then(|| self.chat.current().map(regions::projected_title));
        let browsing = match &event {
            Event::Browsed(_, result) if self.chat.loading_folders() => Some(result.is_err()),
            _ => None,
        };
        self.apply_chat_event(event);
        if let Some(failed) = browsing
            && !self.chat.loading_folders()
        {
            self.browse_complete(failed);
        }
        let renamed =
            title.is_some_and(|old| old != self.chat.current().map(regions::projected_title));
        if (!delta && !draft) || renamed || before != self.chat.items.len() {
            self.view_revision.set(self.view_revision.get() + 1);
            if before != self.chat.items.len() || opening.is_some() || configured || finished {
                self.item_revision.set(self.item_revision.get() + 1);
            }
        }
        // Saved only advances the local edit queue. DraftSaved carries the
        // visible preview. A failed follow-up post can restore a pending draft
        // or raise an error, so let those cases take the normal redraw path.
        if receipt && self.chat.error().is_none() && self.input.text.as_str() == self.chat.draft {
            return false;
        }
        let opened = opening.is_some() && opening == self.chat.selected;
        if opened || configured {
            self.refresh_mode();
            self.copied_path = false;
            self.details = false;
        }
        if opened || self.input.text.as_str() != self.chat.draft {
            self.input = TextEdit::new(self.chat.draft.clone());
        }
        // Search can start before the archive is acknowledged, while the
        // replacement is opening, or before its editor mounts.
        let keep_search = self.find_on_open || tx.focused() == Some("search");
        if opened || (!self.chat.pending() && !self.chat.loading()) {
            self.find_on_open = false;
        }
        if opened {
            // An accepted folder choice closes the picker at dispatch. A picker
            // still open here belongs to a newer interaction.
            if !keep_search {
                self.drawer = false;
            }
            self.details = false;
            self.copied = None;
            if !keep_search {
                self.search = TextEdit::new("");
            }
            tx.instant();
        }
        if !delta {
            self.sidebar
                .sync(&self.chat, &self.search.text, catalog, changed);
        }
        if failed_open {
            // The request cleared focus on acceptance. Leave a newer interaction
            // alone and do not scroll the transcript on a failed navigation.
            if self.picker.is_none() && tx.focused().is_none() && !keep_search {
                self.focus_composer(tx);
            }
        } else if opened || sent || configured || (was_working && self.chat.progress().is_none()) {
            tx.scroll_to_bottom("timeline");
            if self.picker.is_some() {
                return true;
            }
            if keep_search {
                tx.focus("search", false);
            } else {
                self.focus_composer(tx);
            }
        }
        true
    }

    // A progress notice can temporarily replace the editor or Restore button.
    // Rune cancels this request on the next user input or explicit focus change.
    fn focus_composer(&self, tx: &mut Tx) {
        let target = if self.chat.progress().is_some() {
            "input"
        } else if let Some(thread) = self.chat.current() {
            if !self.chat.online() {
                "reconnect"
            } else if thread.session.setup.archived {
                "restore"
            } else {
                "input"
            }
        } else if self.chat.multi() || self.chat.hosts.first().is_some_and(|h| h.online) {
            "pick-workspace"
        } else {
            "reconnect"
        };
        tx.focus_when_shown(target, false);
    }

    fn preserve_search(&mut self) {
        self.find_on_open = self.chat.loading() || self.chat.pending();
    }

    fn new_chat(&mut self, tx: &mut Tx) {
        self.find_on_open = false;
        if let Some(id) = self.chat.selected
            && self.chat.online()
            && !self.chat.folder.as_os_str().is_empty()
        {
            let result = self.chat.try_start_in(id.runtime, self.chat.folder.clone());
            self.finish_folder_choice(result, tx);
        } else if !self.customizing && self.picker.is_none() {
            self.folder(tx);
        }
    }

    fn local_folder(&mut self, runtime: char_api::client::RuntimeId, tx: &mut Tx) {
        // Keep the local folder list behind the system dialog until the
        // request is accepted, so an immediate rejection can return to it.
        tx.open_folder(
            FileDialogOptions {
                title: "New chat in folder".into(),
                directory: self
                    .chat
                    .selected
                    .filter(|id| id.runtime == runtime && !self.chat.folder.as_os_str().is_empty())
                    .map(|_| self.chat.folder.clone()),
                ..Default::default()
            },
            move |w: &mut Window, result, tx| {
                let request = match result {
                    Ok(Some(path)) => w
                        .chat
                        .try_start_in(runtime, path.canonicalize().unwrap_or(path)),
                    Ok(None) => return w.dismiss_picker(tx),
                    Err(e) => Err(Failure::new(
                        "desktop.folder",
                        "Couldn’t open that folder. Try another folder.",
                        format!("folder picker failed: {e:?}"),
                    )),
                };
                w.finish_folder_choice(request, tx);
            },
        );
    }

    fn submit_bound(&mut self, key: &str, tx: &mut Tx) {
        if let Some(p) = self.pane_mut(key)
            && p.chat.can_send()
        {
            p.chat.send();
            if p.input.text.as_str() != p.chat.draft {
                p.input = TextEdit::new(p.chat.draft.clone());
            }
            self.projected.set(None);
            tx.focus(key.to_owned(), false);
        }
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
        if self.picker.is_some() {
            self.dismiss_picker(tx);
        }
        if self.narrow.get() {
            self.drawer = !self.drawer
        } else {
            self.hidden = !self.hidden
        }
        tx.instant();
    }

    fn key(&mut self, e: &KeyEvent, tx: &mut Tx) -> bool {
        if self.settings.is_some() {
            if matches!(e.key, Key::Escape) {
                self.close_settings(tx);
                return true;
            }
            return false;
        }
        if !self.chat.connected() && !matches!(e.key, Key::Command('q' | 'w') | Key::Escape) {
            return false;
        }
        use char_ui_runtime::Command;
        // Resolve the focused editor *before* checking availability. An idle
        // secondary pane must never send a shortcut to a busy primary pane.
        let focused = tx
            .focused_path()
            .and_then(|path| {
                path.rsplit('/').find_map(|part| {
                    part.strip_prefix("input-")
                        .or_else(|| part.strip_prefix("composer-"))
                        .filter(|id| renderer::session_ref(id).is_some())
                })
            })
            .map(str::to_owned)
            .or_else(|| {
                // Rune consumes the first Escape when leaving a text field.
                // Retain that field's scope while no other editor has focus.
                if !matches!(e.key, Key::Escape)
                    || tx.focused().is_some()
                    || !self.search.text.is_empty()
                {
                    return None;
                }
                self.last_editor
                    .clone()
                    .filter(|id| self.panes.contains_key(&format!("input-{id}")))
            });
        if let Some((cmd, mut target)) = regions::shortcut(e, &self.menu_shortcuts) {
            if let Some(id) = focused.as_deref() {
                match cmd {
                    Command::Send | Command::Stop => target = id.into(),
                    Command::Archive
                    | Command::Restore
                    | Command::Configure
                    | Command::Prompt
                    | Command::CopyPath => {
                        let key = format!("input-{id}");
                        if let Some(p) = self.pane_mut(&key) {
                            renderer::dispatch(p, tx, cmd, &target);
                            tx.focus(key, false);
                            self.projected.set(None);
                        }
                        return true;
                    }
                    _ => {}
                }
            }
            renderer::dispatch(self, tx, cmd, &target);
            return true;
        }
        if matches!(e.key, Key::Escape) {
            if self.picker.is_some() {
                self.dismiss_picker(tx);
                return true;
            }
            self.find_on_open = false;
            // A notice can also belong to a read-only timeline without an editor.
            // Only the focused notice or editor may consume Escape for Details.
            let scope = tx
                .focused_path()
                .and_then(|path| {
                    path.rsplit('/')
                        .find_map(|part| part.strip_prefix("notices-"))
                })
                .map(str::to_owned)
                .or_else(|| focused.as_ref().map(|id| format!("input-{id}")))
                .unwrap_or_default();
            if let Some(pane) = self.pane_mut(&scope)
                && pane.details
                && pane.chat.error().is_some()
            {
                pane.details = false;
                return true;
            }
        }
        match e.key {
            Key::Command('w') if self.background => tx.close_window(),
            Key::Command('q') | Key::Command('w') => tx.quit(),
            Key::Escape if self.drawer => self.drawer = false,
            Key::Escape if focused.is_some() => {
                renderer::dispatch(self, tx, Command::Stop, focused.as_deref().unwrap());
            }
            Key::Escape if !self.search.text.is_empty() => {
                self.search = TextEdit::new("");
                tx.focus("input", false);
            }
            Key::Escape if self.chat.current().is_some_and(|t| t.busy()) => {
                renderer::dispatch(self, tx, char_ui_runtime::Command::Stop, "")
            }
            _ => return false,
        }
        self.sync_sidebar();
        true
    }
}

pub fn run(start: fn() -> Result<(Chat, Driver)>, ui_dir: Option<std::path::PathBuf>) {
    workspace(move |_| start(), ui_dir, None).run();
}

/// The shell decides whether closing this window also quits the application.
pub fn workspace(
    start: impl Fn(Profile) -> Result<(Chat, Driver)> + Send + 'static,
    ui_dir: Option<std::path::PathBuf>,
    background: Option<Profile>,
) -> rune::App<Window> {
    chat_window(Box::new(start), ui_dir, background, false)
}

/// Attach one lazily connected, independently closable secondary window. Rune
/// keeps its state on close, but it never keeps the primary app alive.
pub fn with_customize(
    mut app: rune::App<Window>,
    start: impl Fn() -> Result<(Chat, Driver)> + Send + 'static,
    ui_dir: Option<std::path::PathBuf>,
) -> rune::App<Window> {
    let panel = chat_window(Box::new(move |_| start()), ui_dir, None, true).windowless();
    let (handle, _) = app.window(
        rune::WindowSpec::from_app("customize", panel)
            .options(rune::WindowOptions::default().always_on_top(true)),
    );
    app.menu_item(
        rune::MenuItem::with_action("Customize…", move |_, _| {
            handle.update(|_, tx| tx.focus("input", false));
            handle.open();
        })
        .id("customize"),
    )
}

fn chat_window(
    start: Start,
    ui_dir: Option<std::path::PathBuf>,
    background: Option<Profile>,
    customizing: bool,
) -> rune::App<Window> {
    let (title, size, minimum) = if customizing {
        ("Customize Char", (480., 620.), (380., 440.))
    } else {
        ("Char", (1100., 760.), (580., 440.))
    };
    let spec = AppSpec {
        min_size: Some(minimum),
        on_key: Some(Window::key),
        ..AppSpec::new(title, size, Window::default, view::render)
    };
    let app = rune::App::new(spec);
    let mut state = Window {
        customizing,
        background: background.is_some() || customizing,
        profile: background.unwrap_or_default(),
        start: Some(start),
        ui_dir,
        handle: Some(app.handle()),
        ..Window::default()
    };
    if !customizing {
        state.connect();
    }
    let handle = app.handle();
    app.with_state(state)
        .chrome(rune::Chrome {
            full_size_content: true,
            traffic_lights: Some((14., 19.)),
            drag_regions: true,
        })
        .on_ready(move |_| {
            handle.update(|w, tx| {
                if w.customizing && !w.chat.connected() {
                    w.connect();
                }
                tx.focus("input", false);
            })
        })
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
}
