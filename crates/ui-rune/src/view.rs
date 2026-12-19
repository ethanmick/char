use super::*;
use char_api::Activity;
use rune::{
    Color, Cursor, Cx, El, Icon, ScrollSpec, TextStyle, auto_grow, col, el, icon, row, text,
    text_input,
};
use rune_kit_core::{Kit, Markdown, MarkdownStyle, glyphs as g};

static EMBER: Icon = Icon {
    name: "char-ember",
    view: 64.,
    body: r##"
<path fill="#f45126" d="M37 2c4 13-5 19-4 27 7-2 11-8 12-13 10 9 14 21 9 32-4 9-12 14-23 14C17 62 7 53 7 40 7 24 24 18 37 2Z"/>
<path fill="#ff9038" d="M26 20c-2 15 7 16 11 23 4-2 7-7 8-11 7 17-3 30-15 30-12 0-19-9-19-18 0-10 6-16 15-24Z"/>
<path fill="#ffc354" d="M31 36c-1 9 10 11 9 18-1 5-5 8-10 8-6 0-10-5-10-10 0-6 6-9 11-16Z"/>"##,
};
macro_rules! symbol {
    ($id:ident, $paths:literal) => {static $id:Icon=Icon{name:stringify!($id),view:24.,body:concat!(r#"<g fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.75">"#,$paths,"</g>")};};
}
symbol!(
    SIDE,
    r#"<rect x="3" y="4" width="18" height="16" rx="3"/><path d="M9 4v16"/>"#
);
symbol!(
    PEN,
    r#"<path d="M12 5H6a2 2 0 0 0-2 2v11a2 2 0 0 0 2 2h11a2 2 0 0 0 2-2v-6M10 11l8-8 3 3-8 8-4 1z"/>"#
);
symbol!(
    SEND,
    r#"<path stroke-width="2.35" d="M12 20V4m-7 7 7-7 7 7"/>"#
);
symbol!(
    TERMINAL,
    r#"<rect x="2.5" y="4" width="19" height="16" rx="3"/><path d="m7 9 3 3-3 3m6 0h4"/>"#
);
symbol!(
    BUBBLE,
    r#"<path d="M5 17a8 8 0 0 1-2-5.5C3 7 7 4 12 4s9 3 9 7.5-4 7.5-9 7.5c-1.2 0-2.4-.2-3.4-.5L4 20z"/>"#
);

struct Theme {
    dark: bool,
    paper: Color,
    rail: Color,
    raised: Color,
    ink: Color,
    muted: Color,
    line: Color,
    soft: Color,
    accent: Color,
}
impl Theme {
    fn new(dark: bool) -> Self {
        let c = |a, b| Color::srgb(if dark { b } else { a });
        Self {
            dark,
            paper: c(0xfffefd, 0x20201f),
            rail: c(0xf6f5f2, 0x191918),
            raised: c(0xffffff, 0x2b2b29),
            ink: c(0x242422, 0xf2f1ef),
            muted: c(0x706e68, 0xb9b7b1),
            line: c(0xe5e3de, 0x3f3f3b),
            soft: c(0xedece8, 0x343431),
            accent: c(0xd34b1f, 0xff9260),
        }
    }
    fn button(&self, key: impl Into<String>, name: impl Into<String>) -> El {
        row()
            .key(key.into())
            .label(name.into())
            .role("button")
            .focusable(true)
            .center()
            .gap(7.)
            .cursor(Cursor::Pointer)
            .h(32.)
            .radius(8.)
            .hover(self.ink.alpha(0.06))
            .press(self.ink.alpha(0.1))
            .press_scale(0.97)
    }
    fn icon_button(&self, key: &str, name: &str, glyph: &'static Icon) -> El {
        self.button(key, name)
            .help(name.to_owned())
            .w(32.)
            .child(icon(glyph, 17.).color(self.muted))
    }
}

fn label(s: impl Into<String>, n: f32, w: f32, color: Color) -> El {
    text(s.into())
        .font(TextStyle::new(n, w).lh((n * 1.43).round()))
        .color(color)
}
fn spacer() -> El {
    el().grow(1.).min_w(0.)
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
            if index == 0 && w.chat.embedded() && host.online {
                list = list.child(
                    t.button("other-folder", "Choose another folder on this Mac")
                        .px(10.)
                        .gap(9.)
                        .child(icon(&g::FOLDER, 16.).color(t.muted))
                        .child(label("Other folder…", 13., 420., t.ink).grow(1.))
                        .on_press(Window::local_folder),
                );
            }
            continue;
        }
        let before = count;
        for chat in w
            .chat
            .threads
            .iter()
            .filter(|thread| thread.id.runtime == runtime)
        {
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
            row()
                .px(10.)
                .h(34.)
                .center_y()
                .child(label("Choose a workspace", 13., 540., t.ink))
        } else {
            find
        })
        .child(if w.chat.multi() {
            el().h(3.)
        } else {
            row()
                .pt(19.)
                .pb(6.)
                .px(10.)
                .child(label("Chats", 12., 560., t.muted))
        })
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

fn transcript(w: &Window, t: &Theme, width: f32) -> El {
    let kit = Kit::neutral(t.dark);
    let style = MarkdownStyle::from_kit(&kit)
        .body_font(TextStyle::new(15., 400.).lh(23.))
        .text(t.ink);
    let chat = &w.chat;
    let mut list = col()
        .key(format!("messages-{}", chat.selected.unwrap_or_default()))
        .w_full()
        .py(18.)
        .gap(16.);
    if chat.older {
        list = list.child(
            t.button("earlier", "Load earlier messages")
                .child(label("Load earlier messages", 13., 520., t.muted))
                .on_press(|w: &mut Window| w.chat.earlier()),
        );
    }
    let busy = chat
        .current()
        .is_some_and(|c| c.session.activity == Activity::Running);
    for (i, item) in chat.items.iter().enumerate() {
        let last = i + 1 == chat.items.len();
        let key = format!("item-{}", item.id);
        let body = match item.kind {
            Kind::Assistant => {
                let live = last && busy;
                let md = Markdown::new(&item.text)
                    .style(style.clone())
                    .selectable(true)
                    .wrap_anywhere(true)
                    .streaming(live)
                    .streaming_motion(true)
                    .on_link_tx(|_: &mut Window, url, tx| {
                        if url.starts_with("https://") || url.starts_with("http://") {
                            let _ = tx.open_url(url);
                        }
                    })
                    .build(&kit);
                let mut response = col().w_full().gap(5.).child(md);
                if !live {
                    let id = item.id;
                    response = response.child(
                        row().child(
                            t.icon_button(
                                &format!("copy-{id}"),
                                "Copy response",
                                if w.copied == Some(id) {
                                    &g::CHECK
                                } else {
                                    &g::COPY
                                },
                            )
                            .size(26., 26.)
                            .on_press(
                                move |w: &mut Window, tx: &mut Tx| {
                                    if let Some(m) = w.chat.items.iter().find(|m| m.id == id) {
                                        tx.copy(m.text.clone());
                                        w.copied = Some(id);
                                    }
                                },
                            ),
                        ),
                    );
                }
                response
            }
            Kind::User | Kind::Steering => col().w_full().items_end().child(
                col()
                    .max_w(width * 0.85)
                    .radius(17.)
                    .px(16.)
                    .py(11.)
                    .fill(t.soft)
                    .child(
                        label(&item.text, 15., 400., t.ink)
                            .wrap_anywhere()
                            .selectable(true),
                    ),
            ),
            Kind::Tool => row()
                .gap(8.)
                .center_y()
                .child(icon(&TERMINAL, 15.).color(t.muted))
                .child(
                    label(&item.text, 12., 460., t.muted)
                        .grow(1.)
                        .min_w(0.)
                        .wrap_anywhere()
                        .selectable(true),
                ),
            Kind::Approval
                if last
                    && chat
                        .current()
                        .is_some_and(|c| c.session.activity == Activity::AwaitingApproval) =>
            {
                continue;
            }
            Kind::Status if last && chat.error().is_some() => continue,
            _ => label(&item.text, 13., 470., t.muted)
                .wrap_anywhere()
                .selectable(true),
        };
        list = list.child(body.key(key));
    }
    if chat.online() && busy && !chat.items.last().is_some_and(|i| i.kind == Kind::Assistant) {
        list = list.child(
            row()
                .center_y()
                .gap(8.)
                .child(
                    rune_kit_core::Spinner::new()
                        .size(15.)
                        .color(t.accent)
                        .build(&kit),
                )
                .child(label("Working…", 13., 500., t.muted)),
        );
    }
    col()
        .key("timeline")
        .grow(1.)
        .min_h(0.)
        .w_full()
        .scroll(ScrollSpec::stick_bottom())
        .child(list)
}

fn notice(w: &Window, t: &Theme) -> El {
    let mut n = col().key("notices").w_full().gap(7.);
    let panel = || col().radius(13.).padding(12.).gap(6.).fill(t.rail);
    if let Some(e) = w.chat.error() {
        let mut bar = row()
            .center_y()
            .gap(8.)
            .child(
                label(&e.message, 13., 460., t.ink)
                    .grow(1.)
                    .min_w(0.)
                    .wrap_anywhere(),
            )
            .child(
                t.button("details", "Details")
                    .px(8.)
                    .child(label("Details", 13., 550., t.ink))
                    .on_press(|w: &mut Window| w.details = !w.details),
            );
        if w.chat.conflict() && w.chat.online() {
            bar = bar.child(
                t.button("reload", "Reload host draft")
                    .px(8.)
                    .child(label("Reload draft", 13., 550., t.ink))
                    .on_press(|w: &mut Window| w.chat.reload()),
            );
        } else if w.chat.connected() && w.chat.host().is_none_or(|h| h.online) {
            bar = bar.child(t.icon_button("dismiss", "Dismiss", &g::CLOSE).on_press(
                |w: &mut Window| {
                    w.chat.dismiss();
                    w.details = false;
                },
            ));
        }
        let mut card = panel().child(bar);
        if w.details {
            let report = format!(
                "Char {} · {}\n{}",
                env!("CARGO_PKG_VERSION"),
                e.site,
                e.condition
            );
            card = card.child(
                row()
                    .center_y()
                    .gap(6.)
                    .child(
                        label(&report, 12., 420., t.muted)
                            .grow(1.)
                            .min_w(0.)
                            .wrap_anywhere()
                            .selectable(true),
                    )
                    .child(
                        t.icon_button("copy-report", "Copy report", &g::COPY)
                            .on_press(move |_: &mut Window, tx: &mut Tx| tx.copy(report.clone())),
                    ),
            );
        }
        n = n.child(card);
    }
    if w.chat.online()
        && let Some(c) = w.chat.current()
        && c.session.activity == Activity::AwaitingApproval
        && let Some(item) = w.chat.items.iter().rev().find(|i| i.kind == Kind::Approval)
    {
        let mut actions = row().gap(8.).justify_end();
        for (yes, title) in [(false, "Decline"), (true, "Allow once")] {
            actions = actions.child(
                t.button(if yes { "allow" } else { "deny" }, title)
                    .px(12.)
                    .fill(if yes { t.ink } else { t.raised })
                    .child(label(title, 13., 540., if yes { t.paper } else { t.ink }))
                    .on_press(move |w: &mut Window| w.chat.decide(yes)),
            );
        }
        n = n.child(
            panel()
                .child(
                    col().max_h(92.).scroll(ScrollSpec::default()).child(
                        label(&item.text, 14., 470., t.ink)
                            .selectable(true)
                            .wrap_anywhere(),
                    ),
                )
                .child(actions),
        );
    }
    n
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
        .child(folder(w, t, width * 0.47))
        .child(spacer());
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
                    .child(col().w((width - 64.).min(530.)).child(notice(w, t)))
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
        if height > 520. || w.chat.error().is_none() {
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
        content = content.child(transcript(w, t, col_w));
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
    content = content.child(notice(w, t)).child(composer(w, t, col_w));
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
