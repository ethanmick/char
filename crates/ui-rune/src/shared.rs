mod tool;
use char_api::{Activity, Kind, ToolPhase};
use char_chat::Chat;
use rune::{Color, Cursor, El, Icon, ScrollSpec, TextStyle, Tx, col, el, icon, row, text};
use rune_kit_core::{Kit, Markdown, MarkdownStyle, glyphs as g};
pub use tool::Disclosures;
pub(crate) use tool::{ToolRow, finished_calls};
pub trait Conversation: 'static {
    fn disclosures(&mut self, pane: &str) -> Option<(&mut Chat, &mut Disclosures)>;
    fn chat(&mut self) -> &mut Chat;
    fn scoped_chat(&mut self, key: &str) -> Option<&mut Chat> {
        if key.is_empty() {
            Some(self.chat())
        } else {
            None
        }
    }
    fn set_scoped_details(&mut self, key: &str, visible: bool) {
        if key.is_empty() {
            if visible {
                self.toggle_details()
            } else {
                self.hide_details()
            }
        }
    }
    fn copied(&mut self, id: i64);
    fn toggle_details(&mut self);
    fn hide_details(&mut self);
}
pub static EMBER: Icon = Icon {
    name: "char-ember",
    view: 64.,
    body: r##"
<path fill="#f45126" d="M37 2c4 13-5 19-4 27 7-2 11-8 12-13 10 9 14 21 9 32-4 9-12 14-23 14C17 62 7 53 7 40 7 24 24 18 37 2Z"/>
<path fill="#ff9038" d="M26 20c-2 15 7 16 11 23 4-2 7-7 8-11 7 17-3 30-15 30-12 0-19-9-19-18 0-10 6-16 15-24Z"/>
<path fill="#ffc354" d="M31 36c-1 9 10 11 9 18-1 5-5 8-10 8-6 0-10-5-10-10 0-6 6-9 11-16Z"/>"##,
};
macro_rules! symbol {
    ($id:ident, $paths:literal) => {pub static $id:Icon=Icon{name:stringify!($id),view:24.,body:concat!(r#"<g fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.75">"#,$paths,"</g>")};};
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

symbol!(
    BRANCH,
    r#"<circle cx="6" cy="5" r="2.5"/><circle cx="18" cy="5" r="2.5"/><circle cx="6" cy="19" r="2.5"/><path d="M6 8v8M18 8c0 7-12 2-12 8"/>"#
);
symbol!(
    ARCHIVE,
    r#"<rect x="2.5" y="4" width="19" height="4" rx="1"/><path d="M4 8v11a1 1 0 0 0 1 1h14a1 1 0 0 0 1-1V8m-10 4h4"/>"#
);

pub struct Theme {
    pub dark: bool,
    pub paper: Color,
    pub rail: Color,
    pub raised: Color,
    pub ink: Color,
    pub muted: Color,
    pub line: Color,
    pub soft: Color,
    pub accent: Color,
}
impl Theme {
    pub fn target(&self, size: f32) -> f32 {
        if cfg!(target_os = "ios") {
            size.max(44.)
        } else {
            size
        }
    }

    pub fn new(dark: bool) -> Self {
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
    pub fn button(&self, key: impl Into<String>, name: impl Into<String>) -> El {
        row()
            .key(key.into())
            .label(name.into())
            .role("button")
            .focusable(true)
            .center()
            .gap(7.)
            .cursor(Cursor::Pointer)
            .h(self.target(32.))
            .radius(8.)
            .hover(self.ink.alpha(0.06))
            .press(self.ink.alpha(0.1))
            .press_scale(0.97)
    }
    pub fn icon_button(&self, key: &str, name: &str, glyph: &'static Icon) -> El {
        self.button(key, name)
            .help(name.to_owned())
            .w(self.target(32.))
            .child(icon(glyph, 17.).color(self.muted))
    }
}

pub fn label(s: impl Into<String>, n: f32, w: f32, color: Color) -> El {
    text(s.into())
        .font(TextStyle::new(n, w).lh((n * 1.43).round()))
        .color(color)
}
pub fn spacer() -> El {
    el().grow(1.).min_w(0.)
}

pub fn transcript<W: Conversation>(
    chat: &Chat,
    disclosures: &Disclosures,
    copied: Option<i64>,
    t: &Theme,
    width: f32,
) -> El {
    let kit = Kit::neutral(t.dark);
    let style = MarkdownStyle::from_kit(&kit)
        .body_font(TextStyle::new(15., 400.).lh(23.))
        .text(t.ink);

    let mut list = col()
        .key(format!("messages-{}", chat.selected.unwrap_or_default()))
        .w_full()
        .py(18.)
        .gap(16.);
    if chat.older {
        list = list.child(
            t.button("earlier", "Load earlier messages")
                .child(label("Load earlier messages", 13., 520., t.muted))
                .on_press(|w: &mut W| w.chat().earlier()),
        );
    }
    let busy = chat
        .current()
        .is_some_and(|c| c.session.activity == Activity::Running);
    let ended = finished_calls(chat.items.iter());
    let mut tools = None;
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
                    .on_link_tx(|_: &mut W, url, tx| {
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
                                if copied == Some(id) {
                                    &g::CHECK
                                } else {
                                    &g::COPY
                                },
                            )
                            .size(t.target(26.), t.target(26.))
                            .on_press(move |w: &mut W, tx: &mut Tx| {
                                if let Some(m) = w.chat().items.iter().find(|m| m.id == id) {
                                    tx.copy(m.text.clone());
                                    w.copied(id);
                                }
                            }),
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
            Kind::Tool => {
                if item.info.tool.as_ref().is_some_and(|tool| {
                    tool.phase == ToolPhase::Running
                        && ended.contains(&(item.info.turn, tool.call_id.as_str()))
                }) {
                    continue;
                }
                let row = ToolRow {
                    theme: t,
                    chat,
                    disclosures,
                    pane: None,
                    retained_start: false,
                }
                .render::<W>(item);
                // Keep the normal gap around messages, with adjacent 44 pt targets inside a run.
                let stack = tools
                    .take()
                    .unwrap_or_else(|| col().key(format!("calls-{}", item.id)).w_full());
                tools = Some(stack.child(row.key(key)));
                continue;
            }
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
        if let Some(stack) = tools.take() {
            list = list.child(stack);
        }
        list = list.child(body.key(key));
    }
    if let Some(stack) = tools {
        list = list.child(stack);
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

pub fn global_notice<W: Conversation>(chat: &Chat, details: bool, t: &Theme) -> El {
    errors::<W>(chat.global_error(), details, false, chat.connected(), t, "")
}
pub(crate) fn scoped_key(control: &str, key: &str) -> String {
    if key.is_empty() {
        control.to_owned()
    } else {
        format!("{control}-{key}")
    }
}
fn errors<W: Conversation>(
    error: Option<&char_api::Failure>,
    details: bool,
    reload: bool,
    dismiss: bool,
    t: &Theme,
    key: &str,
) -> El {
    let target = key.to_owned();
    let action = if reload {
        Some(
            t.button(scoped_key("reload", key), "Reload host draft")
                .px(8.)
                .child(label("Reload draft", 13., 550., t.ink))
                .on_press(move |w: &mut W| {
                    if let Some(c) = w.scoped_chat(&target) {
                        c.reload()
                    }
                }),
        )
    } else if dismiss {
        Some(
            t.icon_button(&scoped_key("dismiss", key), "Dismiss", &g::CLOSE)
                .on_press(move |w: &mut W| {
                    if let Some(c) = w.scoped_chat(&target) {
                        c.dismiss();
                    }
                    w.set_scoped_details(&target, false);
                }),
        )
    } else {
        None
    };
    let scope = key.to_owned();
    scoped_failure(
        error,
        details,
        t,
        move |w: &mut W, _| w.set_scoped_details(&scope, !details),
        action,
        key,
    )
}

pub fn failure_notice<W: 'static>(
    error: Option<&char_api::Failure>,
    details: bool,
    t: &Theme,
    toggle: fn(&mut W, &mut Tx),
    action: Option<El>,
) -> El {
    scoped_failure(error, details, t, toggle, action, "")
}

pub(crate) fn scoped_failure<W: 'static>(
    error: Option<&char_api::Failure>,
    details: bool,
    t: &Theme,
    toggle: impl Fn(&mut W, &mut Tx) + 'static,
    action: Option<El>,
    key: &str,
) -> El {
    let mut n = col().key(scoped_key("notices", key)).w_full().gap(7.);
    let panel = || col().radius(13.).padding(12.).gap(6.).fill(t.rail);
    if let Some(e) = error {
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
                t.button(scoped_key("details", key), "Details")
                    .px(8.)
                    .child(label("Details", 13., 550., t.ink))
                    .on_press(toggle),
            );
        if let Some(action) = action {
            bar = bar.child(action);
        }
        let mut card = panel().child(bar);
        if details {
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
                        t.icon_button(&scoped_key("copy-report", key), "Copy report", &g::COPY)
                            .on_press(move |_: &mut W, tx: &mut Tx| tx.copy(report.clone())),
                    ),
            );
        }
        n = n.child(card);
    }
    n
}
pub fn notice<W: Conversation>(chat: &Chat, details: bool, t: &Theme) -> El {
    scoped_notice::<W>(chat, details, t, "")
}

pub fn scoped_notice<W: Conversation>(chat: &Chat, details: bool, t: &Theme, key: &str) -> El {
    let mut n = errors::<W>(
        chat.error(),
        details,
        chat.global_error().is_none() && chat.conflict() && chat.online(),
        chat.global_error().is_some() || chat.connected() && chat.host().is_none_or(|h| h.online),
        t,
        key,
    );
    let panel = || col().radius(13.).padding(12.).gap(6.).fill(t.rail);
    if chat.online()
        && let Some(c) = chat.current()
        && c.session.activity == Activity::AwaitingApproval
        && let Some(item) = chat.items.iter().rev().find(|i| i.kind == Kind::Approval)
    {
        let mut actions = row().gap(8.).justify_end();
        for (yes, title) in [(false, "Decline"), (true, "Allow once")] {
            let target = key.to_owned();
            let expected = (c.id, c.session.guard.approval);
            actions = actions.child(
                t.button(scoped_key(if yes { "allow" } else { "deny" }, key), title)
                    .px(12.)
                    .fill(if yes { t.ink } else { t.raised })
                    .child(label(title, 13., 540., if yes { t.paper } else { t.ink }))
                    .on_press(move |w: &mut W| {
                        if let Some(chat) = w.scoped_chat(&target)
                            && chat
                                .current()
                                .is_some_and(|c| (c.id, c.session.guard.approval) == expected)
                        {
                            chat.decide(yes);
                        }
                    }),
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

/// Both renderers send paths to the selected runtime, never the local picker.
pub fn folder_list<W: Conversation>(chat: &Chat, t: &Theme) -> El {
    let Some((runtime, folders)) = &chat.browsing else {
        return el();
    };
    let id = *runtime;
    let path = folders.path.clone();
    let mut choose = t
        .button("choose", "Use this folder")
        .h(if cfg!(target_os = "ios") { 50. } else { 34. })
        .radius(if cfg!(target_os = "ios") { 16. } else { 8. })
        .fill(t.ink)
        .w_full()
        .child(label(
            if chat.loading_folders() {
                "Loading…"
            } else {
                "Use this folder"
            },
            15.,
            560.,
            t.paper,
        ));
    if !chat.loading_folders() {
        choose = choose.on_press(move |w: &mut W| w.chat().start_in(id, path.clone()));
    }
    col()
        .grow(1.)
        .min_h(0.)
        .gap(10.)
        .child(
            label(folders.path.display().to_string(), 14., 480., t.muted)
                .px(if cfg!(target_os = "ios") { 0. } else { 10. })
                .wrap_anywhere()
                .max_h(88.)
                .scroll(ScrollSpec::default()),
        )
        .child(directory_entries::<W>(
            runtime,
            folders,
            t,
            |w, id, path| w.chat().browse(id, Some(path)),
        ))
        .child(choose)
}

pub(crate) fn directory_entries<W: Conversation>(
    runtime: &char_api::client::RuntimeId,
    folders: &char_api::client::Folders,
    t: &Theme,
    visit: fn(&mut W, char_api::client::RuntimeId, std::path::PathBuf),
) -> El {
    let id = *runtime;
    let path = &folders.path;
    let mut list = col()
        .key(format!("folders-{id}-{}", path.display()))
        .w_full()
        .grow(1.)
        .min_h(0.)
        .scroll(ScrollSpec::default());
    let entry = |key: String, name: &str, glyph: &'static Icon| {
        t.button(key, name.to_owned())
            .w_full()
            .h(t.target(if cfg!(target_os = "ios") { 38. } else { 32. }))
            .px(6.)
            .child(icon(glyph, 18.).color(t.muted))
            .child(
                label(
                    name,
                    if cfg!(target_os = "ios") { 15. } else { 13. },
                    460.,
                    t.ink,
                )
                .truncate()
                .grow(1.)
                .min_w(0.),
            )
            .child(icon(&g::CHEVRON_RIGHT, 15.).color(t.muted))
    };
    if let Some(parent) = path.parent() {
        let parent = parent.to_path_buf();
        list = list.child(
            entry("up".into(), "Parent folder", &g::CHEVRON_UP)
                .on_press(move |w: &mut W| visit(w, id, parent.clone())),
        );
    }
    for (i, name) in folders.children.iter().enumerate() {
        let child = path.join(name);
        list = list.child(
            entry(format!("dir-{i}"), name, &g::FOLDER)
                .on_press(move |w: &mut W| visit(w, id, child.clone())),
        );
    }
    list
}
