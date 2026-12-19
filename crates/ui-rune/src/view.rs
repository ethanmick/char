use super::*;
use crate::shared::*;
use char_api::Activity;
use rune::{
    Color, Cursor, Cx, El, ScrollSpec, TextStyle, auto_grow, col, el, icon, row, text_input,
};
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
fn sidebar(w: &Window, t: &Theme, width: f32) -> El {
    let search = text_input(&w.search, TextStyle::new(13., 420.))
        .key("search")
        .label("Search chats")
        .grow(1.)
        .min_w(0.)
        .color(t.ink)
        .placeholder("Search chats", t.muted)
        .on_edit(|w: &mut Window| &mut w.search);
    let mut find = row()
        .h(34.)
        .center_y()
        .gap(8.)
        .px(10.)
        .radius(8.)
        .child(icon(&g::SEARCH, 16.).color(t.muted))
        .child(search);
    if !w.search.text.is_empty() {
        find = find.child(
            t.icon_button("clear", "Clear search", &g::CLOSE)
                .size(22., 22.)
                .on_press(|w: &mut Window| w.search = TextEdit::new("")),
        );
    }
    let mut list = col()
        .grow(1.)
        .min_h(0.)
        .key("sessions")
        .scroll(ScrollSpec::default())
        .gap(3.);
    let query = w.search.text.trim().to_lowercase();
    let mut count = 0;
    for (index, host) in w.chat.hosts.iter().enumerate() {
        let runtime = host.id;
        if w.chat.multi() {
            let mut group = row()
                .key(format!("host-{runtime}"))
                .px(10.)
                .h(32.)
                .center_y()
                .gap(6.)
                .child(
                    label(&host.name, 12., 560., t.muted)
                        .grow(1.)
                        .min_w(0.)
                        .truncate(),
                );
            if !host.online {
                group = if w.chat.stopped_owner(runtime) {
                    group.child(
                        t.button("local-stopped", "Show why local work stopped")
                            .help("Show why local work stopped")
                            .child(label("Stopped · Details", 12., 520., t.accent))
                            .on_press(move |w: &mut Window| {
                                if w.chat.selected.is_none_or(|id| id.runtime != runtime) {
                                    w.chat.show_stopped_owner(runtime);
                                }
                                w.drawer = false;
                                w.details = true;
                            }),
                    )
                } else if host.error.is_some() {
                    group.child(
                        t.button(
                            format!("retry-{index}"),
                            format!("Reconnect to {}", host.name),
                        )
                        .help("Offline · Retry connection")
                        .child(label("Offline · Retry", 12., 520., t.accent))
                        .on_press(move |w: &mut Window| w.chat.retry(runtime)),
                    )
                } else {
                    group.child(label("Connecting…", 12., 440., t.muted))
                };
            }
            list = list.child(group);
        }
        if w.choosing {
            for ws in &host.workspaces {
                let id = ws.id;
                let path = ws.path.display().to_string();
                let name = host.workspace_name(&ws.path);
                let mut button = t
                    .button(
                        format!("workspace-{}", id.workspace),
                        format!("New chat on {} in {path}", host.name),
                    )
                    .help(path.clone())
                    .px(10.)
                    .h(35.)
                    .gap(9.)
                    .child(icon(&g::FOLDER, 16.).color(t.muted))
                    .child(
                        label(name, 13., 420., if host.online { t.ink } else { t.muted })
                            .grow(1.)
                            .min_w(0.)
                            .truncate(),
                    );
                if host.online {
                    button = button.on_press(move |w: &mut Window| w.chat.create(id));
                } else {
                    button = button.cursor(Cursor::Default).focusable(false);
                }
                list = list.child(button);
            }
            if index == 0 && host.online {
                list = list.child(
                    t.button("other-folder", "Choose another folder on this Mac")
                        .px(10.)
                        .gap(9.)
                        .child(icon(&g::FOLDER, 16.).color(t.muted))
                        .child(label("Other folder…", 13., 420., t.ink).grow(1.))
                        .on_press(Window::local_folder),
                );
            } else if host.online {
                list = list.child(
                    t.button(
                        format!("browse-{runtime}"),
                        format!("Browse folders on {}", host.name),
                    )
                    .px(10.)
                    .gap(9.)
                    .child(icon(&g::FOLDER, 16.).color(t.muted))
                    .child(label("Browse folders…", 13., 420., t.ink).grow(1.))
                    .on_press(move |w: &mut Window| w.chat.browse(runtime, None)),
                );
            }
            continue;
        }
        let before = count;
        for chat in w.chat.threads.iter().filter(|thread| {
            thread.id.runtime == runtime && thread.session.setup.archived == w.archived
        }) {
            let id = chat.id;
            let mut title = chat.title();
            if title == "New chat" && chat.session.preview.is_none() {
                if chat.session.workspace.is_none() {
                    title = format!("Chat #{}", id.session);
                } else if w.chat.selected == Some(id) && !w.chat.draft.is_empty() {
                    title = "Draft".into()
                } else if !chat.busy() {
                    continue;
                }
            }
            if !title.to_lowercase().contains(&query) {
                continue;
            }
            count += 1;
            let active = w.chat.selected == Some(id);
            let mut entry = t
                .button(format!("session-{id}"), title.clone())
                .help_when_truncated(title.clone())
                .px(10.)
                .h(35.)
                .gap(9.)
                .fill(if active { t.soft } else { t.rail })
                .child(icon(&BUBBLE, 16.).color(if active { t.ink } else { t.muted }))
                .child(
                    label(title, 13., if active { 540. } else { 420. }, t.ink)
                        .truncate()
                        .grow(1.)
                        .min_w(0.),
                );
            let status = match chat.session.activity {
                Activity::AwaitingApproval => Some("Review"),
                Activity::Running => Some("Working"),
                Activity::Interrupted => Some("Stopped"),
                Activity::Idle => None,
            };
            if !host.online {
                entry = entry.opacity(0.58).focusable(false).cursor(Cursor::Default);
            } else if let Some(st) = status {
                entry = entry.child(label(
                    st,
                    11.,
                    520.,
                    if chat.busy() { t.accent } else { t.muted },
                ));
            } else if w.chat.unread.contains(&id) {
                entry = entry.child(el().size(7., 7.).radius(4.).fill(t.accent));
            }
            if host.online {
                entry = entry.on_press(move |w: &mut Window, tx: &mut Tx| {
                    w.drawer = false;
                    w.chat.select(id);
                    tx.focus("input", false);
                });
            }
            list = list.child(entry);
        }
        if w.chat.multi() && count == before && host.online && query.is_empty() {
            list = list.child(label("No chats yet", 13., 420., t.muted).px(10.));
        }
    }
    if count == 0 && !w.choosing && (!w.chat.multi() || !query.is_empty()) {
        list = list.child(
            label(
                if query.is_empty() {
                    "No chats yet"
                } else {
                    "No matching chats"
                },
                13.,
                420.,
                t.muted,
            )
            .px(10.),
        )
    }
    if w.choosing && w.chat.browsing.is_some() {
        list = folder_list::<Window>(&w.chat, t);
    }
    let mut heading = row()
        .pt(10.)
        .px(10.)
        .center_y()
        .child(label(
            if w.archived { "Archived" } else { "Chats" },
            12.,
            560.,
            t.muted,
        ))
        .child(spacer());
    if w.archived || w.chat.threads.iter().any(|c| c.session.setup.archived) {
        let name = if w.archived {
            "Show chats"
        } else {
            "Show archived chats"
        };
        heading = heading.child(
            t.icon_button(
                "archive-filter",
                name,
                if w.archived { &BUBBLE } else { &ARCHIVE },
            )
            .on_press(|w: &mut Window| w.archived = !w.archived),
        );
    } else {
        heading = heading.h(42.);
    }
    col()
        .key("sidebar")
        .h_full()
        .w(width)
        .fill(t.rail)
        .px(12.)
        .gap(4.)
        .child(row().h(50.).window_drag())
        .child(if !w.chat.multi() && !w.chat.online() {
            el().h(36.)
        } else {
            t.button("new", if w.choosing { "Cancel" } else { "New chat" })
                .h(36.)
                .fill(t.raised)
                .border(1., t.line)
                .shadow(1., 2., Color::srgb(0).alpha(0.035))
                .gap(9.)
                .px(10.)
                .child(icon(if w.choosing { &g::CLOSE } else { &PEN }, 17.).color(t.ink))
                .child(label(
                    if w.choosing { "Cancel" } else { "New chat" },
                    13.,
                    540.,
                    t.ink,
                ))
                .child(spacer())
                .child(label("⌘N", 12., 440., t.muted))
                .on_press(Window::new_chat)
        })
        .child(if w.choosing {
            row().px(10.).h(34.).center_y().child(
                label(
                    w.chat
                        .browsing
                        .as_ref()
                        .and_then(|(id, _)| w.chat.hosts.iter().find(|h| h.id == *id))
                        .map_or("Choose a workspace", |h| h.name.as_str()),
                    13.,
                    540.,
                    t.ink,
                )
                .truncate(),
            )
        } else {
            find
        })
        .child(
            if w.chat.multi()
                && (w.choosing
                    || (!w.archived && !w.chat.threads.iter().any(|t| t.session.setup.archived)))
            {
                el().h(3.)
            } else {
                heading
            },
        )
        .child(list)
        .child(
            row()
                .px(9.)
                .h(56.)
                .center_y()
                .gap(6.)
                .child(icon(&EMBER, 22.))
                .child(label("Char", 14., 640., t.ink)),
        )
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
        .on_input_change(|s: &mut Window, _| s.chat.edit(s.input.text.to_string()))
        .on_submit(Window::send);
    let mut controls = row()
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
    let options = [
        (picker.local.as_str(), "Local · Use this folder"),
        (picker.current.as_str(), "Worktree · Start from a commit"),
    ];
    let selected_mode = if isolated {
        picker.current.clone()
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
        return col()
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
                    .child(label("Couldn’t open Char", 21., 570., t.ink))
                    .child(
                        col()
                            .w((width - 64.).min(530.))
                            .child(notice::<Window>(&w.chat, w.details, t)),
                    )
                    .child(
                        t.button("retry", "Retry")
                            .px(18.)
                            .fill(t.ink)
                            .child(label("Retry", 13., 540., t.paper))
                            .on_press(Window::retry),
                    ),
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
    let col_w = (width - side - 64.).min(754.);
    let mut root = row().w_full().h_full().fill(t.paper);
    let shelf = || {
        row()
            .h_full()
            .w(rail + 1.)
            .child(sidebar(w, t, rail))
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
        content = content.child(transcript::<Window>(&w.chat, w.copied, t, col_w));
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
