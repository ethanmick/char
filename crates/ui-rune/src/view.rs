use super::*;
use crate::shared::*;
use char_api::Activity;
use rune::{Color, Cx, El, TextStyle, auto_grow, col, el, icon, row};

impl Conversation for Window {
    fn disclosures(&mut self, key: &str) -> Option<(&mut Chat, &mut Disclosures)> {
        let pane = self.pane_mut(key)?;
        Some((&mut pane.chat, &mut pane.disclosures))
    }
    fn chat(&mut self) -> &mut Chat {
        &mut self.chat
    }
    fn scoped_chat(&mut self, key: &str) -> Option<&mut Chat> {
        self.pane_mut(key).map(|p| &mut p.chat)
    }
    fn set_scoped_details(&mut self, key: &str, visible: bool) {
        if let Some(pane) = self.pane_mut(key) {
            pane.details = visible;
        }
    }
    fn copied(&mut self, id: i64) {
        self.copied = Some(id);
    }
    fn toggle_details(&mut self) {
        self.details = !self.details;
    }
    fn hide_details(&mut self) {
        self.details = false;
    }
}
pub(super) fn editor(w: &Window, t: &Theme, placeholder: &str, name: &str) -> El {
    let input = crate::shell::editor(
        &w.input,
        t,
        "input",
        "Message",
        placeholder,
        TextStyle::new(15., 400.).lh(23.),
    )
    .label(name.to_owned())
    .w_full()
    .on_focus_change(|w: &mut Window, gained, _| {
        if gained {
            w.last_editor = None;
        }
    })
    .on_edit(|w: &mut Window| &mut w.input)
    .on_input_change(|w: &mut Window, _| {
        // A keyboard shortcut can return focus while the drawer covers the draft.
        w.drawer = false;
        w.chat.edit(w.input.text.to_string());
        w.sync_sidebar();
    })
    .on_submit(Window::send);
    auto_grow(input, 2, 6).on_press(|_: &mut Window, tx: &mut Tx| tx.focus("input", false))
}

// Explicit composers own an independent observer and native editor. Never
// substitute the navigation selection when that observer has disappeared.
pub(super) fn bound_editor(
    w: &Window,
    t: &Theme,
    session: &str,
    placeholder: &str,
    name: &str,
) -> El {
    let key = format!("input-{session}");
    let Some(pane) = w.pane(&key) else {
        return el();
    };
    let chat = &pane.chat;
    if chat.loading() {
        return label("Loading…", 13., 480., t.muted);
    }
    let mut content = col().w_full();
    if chat.error().is_some()
        || chat
            .current()
            .is_some_and(|c| c.session.activity == Activity::AwaitingApproval)
    {
        content = content.child(scoped_notice::<Window>(chat, pane.details, t, &key));
    }
    if !editable(pane) {
        return content.child(label(
            if chat.online() {
                "This chat is read-only."
            } else {
                "Offline · Last known state"
            },
            13.,
            480.,
            t.muted,
        ));
    }
    let focus = session.to_owned();
    let edit = key.clone();
    let change = key.clone();
    let input = rune::text_input(&pane.input, TextStyle::new(15., 400.).lh(23.))
        .key(key.clone())
        .label(name.to_owned())
        .color(t.ink)
        .w_full()
        .placeholder(placeholder.to_owned(), t.muted)
        .on_focus_change(move |w: &mut Window, gained, _| {
            if gained {
                w.last_editor = Some(focus.clone());
            }
        })
        .on_edit_opt(move |w: &mut Window| w.pane_mut(&edit).map(|p| &mut p.input))
        .on_input_change(move |w: &mut Window, _| {
            if let Some(p) = w.pane_mut(&change) {
                let before = p.chat.can_send();
                p.chat.edit(p.input.text.to_string());
                if before != p.chat.can_send() {
                    w.projected.set(None);
                }
            }
        })
        .on_submit(move |w: &mut Window, tx: &mut Tx| w.submit_bound(&key, tx));
    content.child(auto_grow(input, 2, 6))
}

fn rail(width: f32) -> f32 {
    if width < 815. {
        238.
    } else {
        (width * 0.222).clamp(213., 264.)
    }
}
fn shelf(w: &Window, t: &Theme, width: f32) -> El {
    let bar = row().h_full().w(width + 1.);
    let line = el().w(1.).h_full().fill(t.line);
    let side = renderer::render(w, t, width);
    if w.right_rail.get() {
        bar.child(line).child(side)
    } else {
        bar.child(side).child(line)
    }
}
pub(super) fn region(w: &Window, t: &Theme, name: &str, width: f32) -> El {
    if name == "Sidebar" {
        w.visible.borrow_mut().insert("sidebar".into());
        if w.narrow.get() || w.hidden {
            return el();
        }
        return shelf(w, t, rail(f32::from_bits(w.dimensions.get().0)));
    }
    attach(w, t, name, width, col())
}
pub(super) fn attach(w: &Window, t: &Theme, name: &str, width: f32, parent: El) -> El {
    w.visible.borrow_mut().insert(name.to_owned());
    if w.regions.get(name).is_some_and(|v| v.generation > 0) {
        return renderer::mount(w, t, name, width, parent);
    }
    // Safe native bindings remain usable during startup and worker failure.
    match name {
        "Notices" => {
            w.visible.borrow_mut().insert("protection".into());
            parent.child(notice::<Window>(&w.chat, w.details, t))
        }
        "Composer" if editable(w) => parent.child(editor(w, t, "Ask anything…", "Message")),
        "Conversation" => parent.child(crate::conversation::render(
            w,
            t,
            &serde_json::Value::Null,
            (0, 0, 0),
        )),
        "Header" => parent.child(row().window_drag().h(52.)),
        _ => parent,
    }
}
pub(super) fn editable(w: &Window) -> bool {
    w.chat.online()
        && w.chat.progress().is_none()
        && w.chat.current().is_some_and(|c| {
            c.available && !c.session.setup.archived && c.session.workspace.is_some()
        })
}

pub fn render(w: &Window, cx: &mut Cx<Window>) -> El {
    let t = &Theme::new(cx.system_dark());
    let (width, height) = cx.window_size();
    if let Some(panel) = &w.settings {
        return panel.render(t, width, height);
    }
    if !w.chat.connected() {
        let busy = w.can_separate();
        let title = if w.customizing {
            "Couldn’t open Customize"
        } else if busy {
            "Char is already running"
        } else {
            "Couldn’t open Char"
        };
        let mut actions = row().center().gap(10.).child(
            t.button("retry", "Retry")
                .px(18.)
                .fill(if busy { t.soft } else { t.ink })
                .child(label(
                    "Retry",
                    13.,
                    540.,
                    if busy { t.ink } else { t.paper },
                ))
                .on_press(Window::retry),
        );
        if busy {
            actions = actions.child(
                t.button("separate", "Open Separate Profile")
                    .px(14.)
                    .fill(t.ink)
                    .child(label("Open Separate Profile", 13., 540., t.paper))
                    .on_press(Window::separate),
            );
        }
        return col()
            .key("startup")
            .w_full()
            .h_full()
            .fill(t.paper)
            .child(row().h(52.).window_drag())
            .child(
                col()
                    .grow(1.)
                    .center()
                    .gap(16.)
                    .child(icon(&EMBER, 42.))
                    .child(label(title, 21., 570., t.ink))
                    .child(col().w((width - 64.).min(530.)).child(failure_notice(
                        w.chat.error(),
                        w.details,
                        t,
                        |w: &mut Window, _| w.toggle_details(),
                        None,
                    )))
                    .child(actions),
            )
            .child(el().h(52.));
    }
    let narrow = width < 815.;
    w.narrow.set(narrow);
    w.dimensions.set((width.to_bits(), height.to_bits()));
    let rail = rail(width);
    let side = match w.regions.get(w.root()) {
        Some(v) if v.generation > 0 => v.sidebar_on_right(),
        _ => Some(false),
    };
    let right = side == Some(true);
    w.right_rail.set(right);
    let sidebar_visible = !narrow && !w.hidden && side.is_some();
    let content = (width - if sidebar_visible { rail + 1. } else { 0. } - 64.).min(754.);
    w.project(width, height, content, sidebar_visible);
    w.visible.borrow_mut().clear();
    if w.picker.is_none() {
        w.folder_trigger.borrow_mut().take();
    }
    let mut root = col().w_full().h_full().fill(t.paper);
    if w.regions.get(w.root()).is_some_and(|v| v.generation > 0) {
        root = renderer::mount(w, t, w.root(), content, root);
    } else {
        let mut main = col()
            .grow(1.)
            .px(32.)
            .pb(24.)
            .child(row().h(52.).window_drag());
        if !w.chat.items.is_empty() {
            main = attach(w, t, "Conversation", content, main)
        } else {
            main = main.child(spacer());
        }
        main = attach(w, t, "Notices", content, main);
        main = attach(w, t, "Composer", content, main);
        root = root.child(
            row()
                .grow(1.)
                .w_full()
                .child(region(w, t, "Sidebar", content))
                .child(main),
        );
    }
    let visible = w.visible.borrow();
    let protected = w.chat.error().is_some()
        || w.chat
            .current()
            .is_some_and(|c| c.session.activity == Activity::AwaitingApproval);
    if protected && !visible.contains("protection") {
        root = root.child(notice::<Window>(&w.chat, w.details, t));
    }
    if w.chat.online() && w.chat.current().is_some_and(|c| c.busy()) && !visible.contains("stop") {
        root = root.child(
            t.button("stop", "Stop reply")
                .px(12.)
                .fill(t.soft)
                .child(label("Stop reply", 13., 540., t.ink))
                .on_press(|w: &mut Window| w.chat.stop()),
        );
    }
    for (key, pane) in &w.panes {
        let Some(id) = key.strip_prefix("input-") else {
            continue;
        };
        let stop = format!("stop-{id}");
        if pane.chat.online()
            && pane.chat.current().is_some_and(|c| c.busy())
            && !visible.contains(&stop)
        {
            let target = id.to_owned();
            let name = format!("Stop reply · {}", pane.chat.current().unwrap().title());
            root = root.child(
                t.button(stop, name.clone())
                    .px(12.)
                    .fill(t.soft)
                    .child(label(name, 13., 540., t.ink).truncate())
                    .on_press(move |w: &mut Window, tx: &mut Tx| {
                        renderer::dispatch(w, tx, char_ui_runtime::Command::Stop, &target)
                    }),
            );
        }
    }
    if let Some(profile) = if w.chat.dev_copy {
        Some("Dev copy")
    } else if w.profile == Profile::Separate {
        Some("Ember profile")
    } else {
        None
    } {
        root = root.child(label(profile, 12., 520., t.muted).absolute(
            if !sidebar_visible || right {
                120.
            } else {
                rail + 20.
            },
            2.,
        ));
    }
    if narrow && w.drawer {
        root = root
            .child(
                el().key("scrim")
                    .pin(Some(0.), Some(0.), Some(0.), Some(0.))
                    .fill(Color::srgb(0x101010).alpha(0.19))
                    .on_press(Window::toggle),
            )
            .child(shelf(w, t, rail).absolute(if right { width - rail - 1. } else { 0. }, 0.));
    }
    if visible.contains("sidebar") || w.drawer || w.regions.is_empty() {
        root = root.child(
            t.icon_button("toggle", "Toggle sidebar  ⌘B", &SIDE)
                .absolute(
                    if right && (sidebar_visible || w.drawer) {
                        width - 43.
                    } else if sidebar_visible || w.drawer {
                        rail - 43.
                    } else {
                        80.
                    },
                    10.,
                )
                .on_press(Window::toggle),
        );
    }
    if let Some(picker) = &w.picker {
        // A progress or archive notice can temporarily unmount the toolbar.
        // Retain the last measured position until the trigger returns.
        if let Some(key) = w.folder_trigger.borrow().as_deref()
            && let Some(rect) = cx.window_layout(key)
        {
            w.picker_rect.set(Some(rect));
        }
        root = root.child(picker.render(w, t, width, height));
    }
    root
}
