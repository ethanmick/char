//! A bundled, opt-in native shell. Owns no runtime and no Chat selection.
use char_api::{
    Command, Failure, Input, Result,
    client::{SessionRef, Uuid},
};
use char_client::Client;

use char_ui_rune::{Window, shared::*};
use rune::{
    AnyWindowSpec, App, AppHandle, AppSpec, Cx, El, Key, KeyEvent, ScrollSpec, TextEdit, TextStyle,
    Tray, TrayEvent, TrayIcon, TrayItem, TraySpec, Tx, WindowOptions, WindowSpec, auto_grow, col,
    icon, row, text_input,
};
use rune_kit_core::glyphs as g;
use std::{
    cell::Cell,
    collections::VecDeque,
    path::PathBuf,
    sync::{Arc, OnceLock},
};

pub struct Project {
    pub profile_label: Option<&'static str>,
    pub folder: PathBuf,
    pub connect: Box<dyn Fn() -> Result<Client> + Send + Sync>,
}

impl Project {
    // A separate observer lets Chat keep its current timeline, draft and stream.
    fn dispatch(&self, text: String) -> Result<SessionRef> {
        let client = (self.connect)()?;
        let workspace = client.register(&self.folder)?;
        let harness = client.catalog()?.default_harness;
        let id = client.create(workspace.id, &harness, "New chat", Uuid::new_v4())?;
        let snapshot = client.open(id.session)?;
        let picker = snapshot.worktree.ok_or_else(|| {
            Failure::new(
                "ember.worktree",
                "Choose a Git project with a commit and reopen Char.",
                "Open new session: no worktree picker available",
            )
        })?;
        client.command(
            id,
            snapshot.session.guard,
            Command::ConfigureOnce {
                plugin: picker.plugin.clone(),
                value: picker.current.clone(),
            },
            Uuid::new_v4(),
        )?;
        let fresh = client.open(id.session)?;
        if fresh.session.setup.started
            || !fresh.draft.is_empty()
            || fresh.session.setup.options.get(&picker.plugin) != Some(&picker.current)
        {
            return Err(Failure::new(
                "ember.changed",
                "This chat changed. Check it in the workspace before trying again.",
                "Submit new session: setup or draft changed after configuring worktree",
            ));
        }
        client
            .command(
                id,
                fresh.session.guard,
                Command::Submit(Input::Message(text)),
                Uuid::new_v4(),
            )
            .map_err(|mut e| {
                match e.site.as_str() {
                    "worktree.base.commit" => {
                        e.message = "Make a first commit in this project, then try again.".into()
                    }
                    "worktree.repository" => {
                        e.message = "Choose a Git project with a commit and reopen Char.".into()
                    }
                    site if site.starts_with("worktree.") => {
                        e.message =
                            "Couldn’t create the worktree. Check the worktree folder and try again."
                                .into()
                    }
                    site if site.starts_with("client.") || site.starts_with("rpc.") => {
                        e.message =
                            "Couldn’t confirm the start. Check the workspace before retrying."
                                .into()
                    }
                    _ => {}
                }
                e.condition = format!(
                    "Submit session {}: {} · {}",
                    id.session, e.site, e.condition
                );
                e.site = "ember.submit".into();
                e
            })?;
        Ok(id)
    }
}

const SHORTCUT: &str = "ctrl+shift+space";
const SIZE: (f32, f32) = (520., 118.);
type Target = Arc<OnceLock<Project>>;

struct Panel {
    width: Cell<f32>,
    target: Target,
    workspace: AppHandle<Window>,
    panel: AppHandle<Panel>,
    input: TextEdit,
    // The front request is in flight. Only a successful acknowledgement retires
    // its text. The editor can already contain the next, unrelated request.
    pending: VecDeque<String>,
    drafts: VecDeque<(TextEdit, Option<Failure>)>,
    started: bool,
    error: Option<Failure>,
    details: bool,
    _tray: Option<Tray>,
}

impl Panel {
    fn key(&mut self, event: &KeyEvent, tx: &mut Tx) -> bool {
        match event.key {
            Key::Escape if self.details => self.toggle(tx),
            Key::Escape | Key::Command('w') => self.panel.hide(),
            Key::Command('q') => self.workspace.quit(),
            _ => return false,
        }
        true
    }
    fn workspace(&mut self) {
        self.panel.hide();
        self.workspace.open();
    }

    fn toggle(&mut self, tx: &mut Tx) {
        self.details = !self.details;
        self.resize(tx);
    }
    fn resize(&self, tx: &mut Tx) {
        let extra = if self.details {
            132.
        } else if self.error.is_some() {
            74.
        } else {
            0.
        };
        tx.resize_window_instant((self.width.get(), SIZE.1 + extra));
    }
    fn send(&mut self, tx: &mut Tx) {
        let text = self.input.text.to_string();
        if text.trim().is_empty() {
            return;
        }
        self.input = TextEdit::new("");
        self.started = false;
        self.error = None;
        self.details = false;
        self.resize(tx);
        tx.focus("request", false);
        self.pending.push_back(text);
        if self.pending.len() == 1 {
            self.start_next();
        }
    }

    fn start_next(&self) {
        let Some(text) = self.pending.front().cloned() else {
            return;
        };
        let target = self.target.clone();
        let panel = self.panel.clone();
        std::thread::spawn(move || {
            let result = target
                .get()
                .expect("editor is mounted only after connection")
                .dispatch(text);
            panel.update(move |s, tx| {
                let sent = s.pending.pop_front().unwrap();
                match result {
                    Ok(_) => {
                        s.started =
                            s.pending.is_empty() && s.input.text.is_empty() && s.drafts.is_empty()
                    }
                    Err(error) => {
                        s.drafts.push_back((TextEdit::new(sent), Some(error)));
                        if s.input.text.is_empty() {
                            s.next_draft(tx);
                        }
                    }
                }
                s.start_next();
            });
        });
    }

    fn next_draft(&mut self, tx: &mut Tx) {
        if let Some((input, error)) = self.drafts.pop_front() {
            let previous = std::mem::replace(&mut self.input, input);
            let report = std::mem::replace(&mut self.error, error);
            if !previous.text.is_empty() {
                self.drafts.push_back((previous, report));
            }
            self.started = false;
            self.details = false;
            self.resize(tx);
            tx.focus("request", false);
        }
    }
}

fn render(s: &Panel, cx: &mut Cx<Panel>) -> El {
    s.width.set(cx.window_size().0);
    let t = &Theme::new(cx.system_dark());
    let folder = s
        .target
        .get()
        .map(|p| p.folder.as_path())
        .unwrap_or_else(|| std::path::Path::new(""));
    let name = folder.file_name().unwrap_or_default().to_string_lossy();
    if s.target.get().is_none() {
        return row()
            .w_full()
            .h_full()
            .window_drag_only()
            .center()
            .gap(14.)
            .fill(t.raised)
            .radius(22.)
            .child(icon(&EMBER, 25.))
            .child(label("Open the workspace to reconnect.", 14., 500., t.ink))
            .child(
                t.button("workspace", "Show Workspace")
                    .px(10.)
                    .fill(t.soft)
                    .child(label("Show Workspace", 13., 510., t.ink))
                    .on_press(Panel::workspace),
            );
    }
    let name = if let Some(profile) = s.target.get().and_then(|p| p.profile_label) {
        format!("{profile} · {name}").into()
    } else {
        name
    };
    let ready = !s.input.text.trim().is_empty();
    let input = text_input(&s.input, TextStyle::new(17., 450.).lh(23.))
        .key("request")
        .label("New request")
        .autofocus()
        .color(t.ink)
        .placeholder("What should we work on?", t.muted)
        .on_edit(|s: &mut Panel| &mut s.input)
        .on_input_change(|s: &mut Panel, _| s.started = false)
        .on_submit(Panel::send);
    let mut send = t
        .button("dispatch", "Start in a new worktree")
        .size(36., 36.)
        .radius(18.)
        .fill(if ready { t.ink } else { t.soft })
        .child(icon(&SEND, 20.).color(if ready { t.paper } else { t.muted }));
    if ready {
        send = send
            .help("Start in a new worktree  ↩")
            .on_press(Panel::send)
    } else {
        send = send.focusable(false).cursor(rune::Cursor::Default)
    }
    let status = if !s.pending.is_empty() {
        "Creating worktree…"
    } else if s.started {
        "Chat started"
    } else {
        "New worktree"
    };
    let top = row()
        .w_full()
        .gap(12.)
        .child(col().child(icon(&EMBER, 25.)).help("Drag to move"))
        .child(auto_grow(input, 2, 2).grow(1.).min_w(0.))
        .child(send);
    let bottom = row()
        .w_full()
        .center_y()
        .gap(6.)
        .child(
            icon(if s.started { &g::CHECK } else { &BRANCH }, 15.).color(if s.started {
                t.accent
            } else {
                t.muted
            }),
        )
        .child(
            label(name, 13., 540., t.ink)
                .truncate()
                .shrink()
                .min_w(0.)
                .help(folder.display().to_string()),
        )
        .child(label("·", 13., 500., t.muted))
        .child(if s.drafts.is_empty() {
            label(status, 13., 460., t.muted).key(if s.started { "started" } else { "status" })
        } else {
            let title = format!("{} unsent", s.drafts.len());
            t.button("unsent", "Show next unsent request")
                .help("Show next unsent request")
                .px(6.)
                .child(label(title, 13., 550., t.accent))
                .on_press(Panel::next_draft)
        })
        .child(spacer())
        .child(
            t.button("workspace", "Show Workspace")
                .px(7.)
                .child(label("Show Workspace", 13., 510., t.ink))
                .on_press(Panel::workspace),
        )
        .child(
            t.icon_button("hide", "Hide panel  Esc", &g::CLOSE)
                .on_press(|s: &mut Panel| s.panel.hide()),
        );
    let mut panel = col()
        .w_full()
        .h_full()
        .radius(22.)
        .fill(t.raised)
        .border(1., t.line)
        .window_drag_only()
        .preserve_focus_on_press(true)
        .pb(10.)
        .px(16.)
        .pt(16.)
        .gap(9.)
        .child(top)
        .child(bottom);
    if s.error.is_some() {
        panel = panel.child(
            col()
                .grow(1.)
                .min_h(0.)
                .w_full()
                .scroll(ScrollSpec::default())
                .child(failure_notice(
                    s.error.as_ref(),
                    s.details,
                    t,
                    Panel::toggle,
                    None,
                )),
        );
    }
    panel
}

fn summon(panel: &AppHandle<Panel>) {
    panel.open();
    panel.update(|_, tx| tx.focus("request", false));
}

fn tray(panel: AppHandle<Panel>, workspace: AppHandle<Window>) -> Result<Tray> {
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64">{}</svg>"#,
        EMBER.body
    );
    let fail = |reason: String| {
        Failure::new(
            "ember.tray",
            "Char couldn’t open the menu bar. Quit and reopen Char to try again.",
            reason,
        )
    };
    let (w, h, rgba) = rune::image::svg_rgba(svg.as_bytes(), 40)
        .map_err(|e| fail(format!("Render Ember: {e}")))?;
    let spec = TraySpec::new(
        "char.ember",
        "Char",
        TrayIcon::rgba(w, h, rgba).point_size(19., 19.),
    )
    .tooltip("Char · New request")
    .menu(vec![
        TrayItem::action("new", "New Request").key_equivalent(SHORTCUT.parse().unwrap()),
        TrayItem::action("workspace", "Show Workspace"),
        TrayItem::Separator,
        TrayItem::action("quit", "Quit Char"),
    ]);
    Tray::new(spec, move |event| match event {
        TrayEvent::Activate { .. } => summon(&panel),
        TrayEvent::Menu(id) => match id.as_str() {
            "new" => summon(&panel),
            "workspace" => {
                panel.hide();
                workspace.open();
            }
            "quit" => workspace.quit(),
            _ => {}
        },
        _ => {}
    })
    .map_err(|e| fail(format!("Register Char menu bar item: {e}")))
}

pub fn run(workspace: App<Window>, target: Target) {
    let headless = std::env::args().any(|a| {
        matches!(
            a.as_str(),
            "--tree" | "--snap" | "--script" | "--list-windows"
        )
    });
    rune::run_windows_with(rune::RunOptions { accessory: true }, move |_| {
        let app = App::new(AppSpec {
            on_key: Some(Panel::key),
            ..AppSpec::new("Char · New request", SIZE, || unreachable!(), render)
        })
        .windowless()
        .global_shortcut(SHORTCUT, |s, _| summon(&s.panel))
        .on_reopen(|s, visible, _| {
            if !visible {
                summon(&s.panel);
            }
            !visible
        })
        .chrome(rune::Chrome {
            drag_regions: true,
            ..Default::default()
        })
        .on_focus(|_, focused, tx| {
            if focused {
                tx.focus("request", false)
            }
        });
        let window = workspace.handle();
        let panel = app.handle();
        let tray = if headless {
            None
        } else {
            match tray(panel.clone(), window.clone()) {
                Ok(tray) => Some(tray),
                Err(e) => {
                    window.update(move |w, _| w.warn(e));
                    None
                }
            }
        };
        if target.get().is_none() && (tray.is_some() || headless) {
            let panel = panel.clone();
            let owner = window.clone();
            window.update(move |w, _| {
                w.on_recovery(move || {
                    owner.hide();
                    summon(&panel);
                })
            });
        }
        let workspace = if !headless && tray.is_none() {
            window.set_dock_icon(true);
            workspace
        } else if target.get().is_none() {
            workspace.keep_running()
        } else {
            workspace.windowless()
        };
        let app = app.with_state(Panel {
            width: Cell::new(SIZE.0),
            panel,
            workspace: window,
            target,
            input: TextEdit::new(""),
            pending: VecDeque::new(),
            drafts: VecDeque::new(),
            started: false,
            error: None,
            details: false,
            _tray: tray,
        });
        let windows: Vec<AnyWindowSpec> = vec![
            WindowSpec::from_app("workspace", workspace).into(),
            WindowSpec::from_app("ember", app)
                .options(WindowOptions::launcher_panel().always_on_top(true))
                .into(),
        ];
        windows
    });
}
