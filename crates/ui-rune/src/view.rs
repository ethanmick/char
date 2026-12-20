use super::*;
use crate::shared::*;
use char_api::Activity;
use rune::{Color, Cursor, Cx, El, TextStyle, auto_grow, col, el, icon, row, text_input};
use rune_kit_core::{Kit, glyphs as g};
impl Conversation for Window {
    fn chat(&mut self) -> &mut Chat {
        &mut self.chat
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
fn composer(w: &Window, t: &Theme, width: f32) -> El {
    let Some(thread) = w.chat.current() else {
        return el();
    };
    if !w.chat.online() {
        let host = w.chat.host().unwrap();
        let id = host.id;
        if w.chat.stopped_owner(id) {
            return row().center().child(
                label(
                    "Local work stopped. Reopen Char to check your sessions.",
                    14.,
                    480.,
                    t.muted,
                )
                .wrap_anywhere(),
            );
        }
        return row()
            .center()
            .gap(12.)
            .child(
                label(
                    format!("{} offline · Last known state", host.name),
                    13.,
                    480.,
                    t.muted,
                )
                .truncate(),
            )
            .child(
                t.button("reconnect", "Retry connection")
                    .px(8.)
                    .child(label("Retry", 13., 540., t.ink))
                    .on_press(move |w: &mut Window| w.chat.retry(id)),
            );
    }
    if thread.session.workspace.is_none() {
        return row().center().child(label(
            format!("This chat has no folder. To continue, quit Char and run\nchar bind --session {} --workspace /path/to/project", thread.id.session),
            14., 480., t.muted,
        ).wrap_anywhere().selectable(true));
    }
    if let Some(progress) = w.chat.progress() {
        return row()
            .center()
            .h(56.)
            .gap(8.)
            .fill(t.rail)
            .radius(14.)
            .child(
                rune_kit_core::Spinner::new()
                    .size(15.)
                    .color(t.accent)
                    .build(&Kit::neutral(t.dark)),
            )
            .child(label(progress, 14., 480., t.ink));
    }
    if thread.session.setup.archived {
        let note = if thread.session.setup.bindings.iter().any(|b| b.retained) {
            "Archived · Worktree kept on disk"
        } else {
            "Chat archived"
        };
        return row()
            .center_y()
            .gap(12.)
            .padding(12.)
            .fill(t.rail)
            .radius(14.)
            .child(icon(&ARCHIVE, 17.).color(t.muted))
            .child(label(note, 14., 480., t.ink).grow(1.).min_w(0.))
            .child(
                t.button("restore", "Restore chat")
                    .px(12.)
                    .fill(t.ink)
                    .child(label("Restore chat", 13., 540., t.paper))
                    .on_press(|w: &mut Window| w.chat.restore()),
            );
    }
    if !thread.available {
        return row().center().child(label(
            "This chat is read-only. Start a new chat to continue.",
            14.,
            480.,
            t.muted,
        ));
    }
    let busy = thread.busy();
    let can = w.chat.can_send();
    let input = text_input(&w.input, TextStyle::new(15., 400.).lh(23.))
        .key("input")
        .autofocus()
        .label("Message")
        .color(t.ink)
        .w_full()
        .placeholder(
            if thread.session.activity == Activity::AwaitingApproval {
                "Review the request above…"
            } else if busy {
                "Steer this reply…"
            } else {
                "Ask anything…"
            },
            t.muted,
        )
        .on_edit(|s: &mut Window| &mut s.input)
        .on_input_change(|s: &mut Window, _| {
            s.chat.edit(s.input.text.to_string());
            s.sync_sidebar()
        })
        .on_submit(Window::send);
    let mut controls = row()
        .flex_wrap()
        .center_y()
        .gap(7.)
        .w_full()
        .child(
            row()
                .px(6.)
                .center_y()
                .gap(6.)
                .child(icon(&TERMINAL, 16.).color(t.muted))
                .child(
                    label(&thread.harness, 13., 510., t.ink)
                        .max_w(110.)
                        .truncate(),
                ),
        )
        .child(el().h(14.).w(1.).fill(t.line))
        .child(folder(
            w,
            t,
            if w.chat.worktree.is_some() || thread.session.setup.origin.is_some() {
                width * 0.23
            } else {
                width * 0.47
            },
        ));
    controls = workspace_controls(w, t, width, controls).child(spacer());

    if busy {
        controls = controls.child(
            t.button("stop", "Stop reply")
                .help("Stop reply  Esc")
                .w(33.)
                .h(33.)
                .radius(17.)
                .fill(t.soft)
                .child(el().size(12., 12.).radius(3.).fill(t.ink))
                .on_press(|w: &mut Window| w.chat.stop()),
        );
    }
    if can || !busy {
        let title = if busy { "Steer" } else { "Send" };
        let mut send = t
            .button("send", title)
            .help(format!("{title}  ↩"))
            .w(34.)
            .h(34.)
            .radius(17.)
            .fill(if can { t.ink } else { t.soft })
            .child(icon(&SEND, 19.).color(if can { t.paper } else { t.muted }));
        if can {
            send = send.on_press(Window::send)
        } else {
            send = send.focusable(false).cursor(Cursor::Default)
        }
        controls = controls.child(send);
    }
    col()
        .key("composer")
        .radius(19.)
        .w_full()
        .fill(t.raised)
        .border(
            1.,
            if t.dark {
                Color::srgb(0x4b4a46)
            } else {
                Color::srgb(0xd9d7d1)
            },
        )
        .shadow(4., 16., Color::srgb(0x171510).alpha(0.065))
        .padding(12.)
        .gap(10.)
        .child(col().px(6.).pt(3.).child(
            auto_grow(input, 2, 6).on_press(|_: &mut Window, tx: &mut Tx| tx.focus("input", false)),
        ))
        .child(controls)
}

fn workspace_controls(w: &Window, t: &Theme, width: f32, mut row: El) -> El {
    let session = &w.chat.current().unwrap().session;
    if session.setup.started {
        if session.setup.origin.is_some()
            && let Some(path) = &session.workspace
        {
            let path = path.display().to_string();
            let name = if w.copied_path {
                "Path copied"
            } else {
                "Worktree"
            };
            row = row.child(
                t.button("worktree-path", "Copy worktree path")
                    .px(6.)
                    .help(format!("{path} · Copy path"))
                    .child(icon(&BRANCH, 16.).color(t.muted))
                    .child(label(name, 13., 480., t.ink))
                    .on_press(move |w: &mut Window, tx: &mut Tx| {
                        tx.copy(path.clone());
                        w.copied_path = true;
                    }),
            );
        }
        return row;
    }
    let Some(picker) = &w.chat.worktree else {
        return row;
    };
    let choice = session
        .setup
        .options
        .get(&picker.plugin)
        .map(String::as_str)
        .unwrap_or(&picker.local);
    let isolated = choice != picker.local;
    let mode = if isolated { "Worktree" } else { "Local" };
    let default_base = picker.default_base.as_ref().unwrap_or(&picker.current);
    let options = [
        (picker.local.as_str(), "Local · Use this folder"),
        (default_base.as_str(), "Worktree · Start from a commit"),
    ];
    let selected_mode = if isolated {
        default_base.clone()
    } else {
        picker.local.clone()
    };
    let menu = rune::PopupMenu::picker(options, &selected_mode);
    row = row.child(
        t.button("mode", format!("Workspace: {mode}"))
            .px(6.)
            .gap(6.)
            .help("Work locally or start in a separate Git worktree")
            .child(label(mode, 13., 480., t.ink))
            .child(icon(&g::CHEVRON_DOWN, 14.).color(t.muted))
            .on_press(move |_: &mut Window, tx: &mut Tx| {
                let selected_mode = selected_mode.clone();
                tx.popup_menu(menu.clone(), "mode", move |w: &mut Window, picked, tx| {
                    tx.focus("input", false);
                    if let Some(id) = picked
                        && id != selected_mode
                    {
                        w.chat.configure(id.to_owned());
                    }
                })
            }),
    );
    if isolated && !picker.branches.is_empty() {
        let base = picker
            .branches
            .iter()
            .find(|(id, _)| id == choice)
            .map(|(_, name)| name.as_str())
            .unwrap_or("Choose branch");
        let menu = rune::PopupMenu::picker(
            picker.branches.iter().map(|(id, label)| {
                let name = if id == &picker.current {
                    "HEAD · Current checkout when you send".to_owned()
                } else {
                    label.clone()
                };
                (id.clone(), name)
            }),
            choice,
        );
        let help = if choice == picker.current {
            "HEAD · Uses the current commit when you send. Uncommitted changes stay here."
                .to_owned()
        } else {
            format!("Start from {base} · Committed files only")
        };
        row = row.child(
            t.button("base", format!("Base branch: {help}"))
                .px(6.)
                .gap(6.)
                .max_w((width * 0.77 - 280.).clamp(96., 230.))
                .help(help)
                .child(icon(&BRANCH, 16.).color(t.muted))
                .child(label(base, 13., 480., t.ink).shrink().truncate())
                .child(icon(&g::CHEVRON_DOWN, 14.).color(t.muted))
                .on_press(move |_: &mut Window, tx: &mut Tx| {
                    tx.popup_menu(menu.clone(), "base", |w: &mut Window, picked, tx| {
                        tx.focus("input", false);
                        if let Some(id) = picked {
                            w.chat.configure(id.to_owned());
                        }
                    })
                }),
        );
    }
    row
}

fn folder(w: &Window, t: &Theme, width: f32) -> El {
    let path = &w.chat.folder;
    let host = w.chat.host().unwrap();
    let folder = host.workspace_name(path);
    let name = if w.chat.multi() {
        format!("{} · {}", host.name, folder)
    } else {
        folder
    };
    t.button(
        "folder",
        format!("{} · Start a chat in another folder", name),
    )
    .px(6.)
    .gap(6.)
    .max_w(width)
    .help(format!("{} · New chat in folder  ⌘O", path.display()))
    .child(icon(&g::FOLDER, 16.).color(t.muted))
    .child(label(name, 13., 480., t.ink).shrink().truncate())
    .child(icon(&g::CHEVRON_DOWN, 14.).color(t.muted))
    .on_press(Window::folder)
}

pub fn render(w: &Window, cx: &mut Cx<Window>) -> El {
    let t = &Theme::new(cx.system_dark());
    let (width, height) = cx.window_size();
    if !w.chat.connected() {
        let busy = w.can_separate();
        let title = if busy {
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
    let rail = if narrow {
        238.
    } else {
        (width * 0.222).clamp(213., 264.)
    };
    let side = if !narrow && !w.hidden { rail + 1. } else { 0. };
    let gutter = if width < 500. { 12. } else { 32. };
    let col_w = (width - side - 2. * gutter).min(754.);
    let mut root = row().w_full().h_full().fill(t.paper);
    let shelf = || {
        row()
            .h_full()
            .w(rail + 1.)
            .child(sidebar::render(w, t, rail))
            .child(el().w(1.).h_full().fill(t.line))
    };
    if side > 0. {
        root = root.child(shelf());
    }
    let mut bar = row()
        .window_drag()
        .w_full()
        .h(52.)
        .center_y()
        .gap(10.)
        .px(20.);
    if side == 0. {
        bar = bar.child(el().w(94.));
    }
    if w.chat.dev_copy {
        bar = bar.child(label("Dev copy", 13., 510., t.muted));
    } else if w.profile == Profile::Separate {
        bar = bar.child(label("Ember profile", 13., 510., t.muted));
    }
    if let Some(c) = w.chat.current()
        && !w.chat.items.is_empty()
    {
        bar = bar.child(
            label(c.title(), 13., 550., t.ink)
                .min_w(0.)
                .grow(1.)
                .truncate(),
        );
    } else {
        bar = bar.child(spacer());
    }
    if let Some(c) = w.chat.current()
        && w.chat.online()
        && !c.busy()
        && !c.session.setup.archived
        && !w.chat.items.is_empty()
    {
        bar = bar.child(
            t.icon_button("archive", "Archive chat", &ARCHIVE)
                .on_press(|w: &mut Window| w.chat.archive()),
        );
    }
    if side == 0. && (w.chat.multi() || w.chat.online()) {
        bar = bar.child(
            t.icon_button("new-compact", "New chat  ⌘N", &PEN)
                .on_press(Window::new_chat),
        );
    }
    let mut main = col().h_full().grow(1.).min_w(0.).child(bar);
    let mut content = col().key("reading").w(col_w).h_full().pb(24.).gap(10.);
    let welcome = w.chat.items.is_empty();
    if welcome {
        content = content.child(spacer());
        if (height > 520. || w.chat.error().is_none()) && w.chat.progress().is_none() {
            content = content.child(
                col()
                    .center()
                    .gap(14.)
                    .pb(17.)
                    .child(icon(&EMBER, 48.))
                    .child(label("What should we work on?", 27., 580., t.ink)),
            );
        }
    } else {
        // Sidebar commits and input edits must not rebuild Markdown or lose selection.
        let version = (
            w.timeline_version,
            w.chat.selected,
            w.copied,
            col_w.to_bits(),
            t.dark,
            w.chat.older,
            w.chat.online(),
            w.chat.error().is_some(),
            w.chat.current().map(|c| c.session.activity as u8),
        );
        content = content.child(rune::memo("timeline", version, || {
            transcript::<Window>(&w.chat, w.copied, t, col_w)
        }));
    }
    if w.chat.current().is_none() {
        content = content.child(
            t.button("pick-workspace", "Choose a workspace")
                .px(14.)
                .fill(t.soft)
                .child(label("Choose a workspace", 14., 520., t.ink))
                .on_press(Window::new_chat),
        );
    }
    content = content
        .child(notice::<Window>(&w.chat, w.details, t))
        .child(composer(w, t, col_w));
    if welcome {
        content = content.child(el().grow(1.35));
    }
    main = main.child(row().grow(1.).min_h(0.).justify_center().child(content));
    root = root.child(main);
    if narrow && w.drawer {
        root = root
            .child(
                el().key("scrim")
                    .pin(Some(0.), Some(0.), Some(0.), Some(0.))
                    .fill(Color::srgb(0x101010).alpha(0.19))
                    .on_press(Window::toggle),
            )
            .child(shelf().absolute(0., 0.));
    }
    root.child(
        t.icon_button("toggle", "Toggle sidebar  ⌘B", &SIDE)
            .absolute(
                if side > 0. || narrow && w.drawer {
                    rail - 43.
                } else {
                    80.
                },
                10.,
            )
            .on_press(Window::toggle),
    )
}
