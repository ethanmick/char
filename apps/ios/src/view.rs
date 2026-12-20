//! Rune navigation and touch presentation only.
use char_api::{
    Activity, Result,
    client::{RuntimeId, SessionRef},
};
use char_chat::{Chat, Event, ThreadDisplay};
use char_ios::{Connection, Phone, setup::Slot};
use char_ui_rune::shared::*;
use char_views::{Kind, Node, Press};
use rune::{
    App, AppHandle, AppSpec, Cx, El, ScrollSpec, TextEdit, TextStyle, Tx, auto_grow, col, el, icon,
    row, text_input,
};
use rune_kit_core::glyphs as g;
use serde_json::json;
use std::thread;

#[derive(Default, Clone, Copy, PartialEq)]
enum Screen {
    #[default]
    Chats,
    Pair,
    New,
    Thread,
    Manage,
    Forget(RuntimeId),
}
enum Picker {
    Branch(u64, u32, String),
    Harness(SessionRef, i64),
}
#[derive(Default)]
struct Window {
    phone: Option<Phone>,
    failure: Chat,
    handle: Option<AppHandle<Window>>,
    screen: Screen,
    input: TextEdit,
    command: String,
    code: TextEdit,
    did_copy: bool,
    details: bool,
    copied: Option<i64>,
    opening: bool,
    slot: Slot,
    picker: Option<Picker>,
    query: TextEdit,
}
impl Conversation for Window {
    fn disclosures(&mut self, _: &str) -> Option<(&mut Chat, &mut Disclosures)> {
        let phone = self.phone.as_mut()?;
        Some((&mut phone.chat, &mut phone.disclosures))
    }
    fn chat(&mut self) -> &mut Chat {
        self.phone
            .as_mut()
            .map(|p| &mut p.chat)
            .unwrap_or(&mut self.failure)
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
impl Window {
    fn go(&mut self, screen: Screen, tx: &mut Tx) {
        tx.blur();
        tx.instant();
        self.details = false;
        self.opening = false;
        self.chat().global = None;
        self.chat().close_browser();
        self.picker = None;
        self.screen = screen;
        if screen == Screen::Pair {
            self.command.clear();
            self.did_copy = false;
            self.code = TextEdit::default();
            match self.phone.as_mut().unwrap().command() {
                Ok(cmd) => self.command = cmd,
                Err(e) => self.chat().global = Some(e),
            }
        }
    }
    fn connect(&self, Connection(id, token, drive): Connection) {
        let handle = self.handle.clone().unwrap();
        thread::spawn(move || {
            drive(Box::new(move |event| {
                handle.update(move |w, tx| {
                    let phone = w.phone.as_mut().unwrap();
                    #[cfg(all(target_abi = "sim", debug_assertions))]
                    let connected = matches!(&event, Event::Connected(..));
                    let opened = matches!(&event, Event::Open(..));
                    let failed = matches!(&event, Event::OpenError(..) | Event::Offline(..));
                    if !phone.receive(id, token, event) {
                        return;
                    }
                    #[cfg(all(target_abi = "sim", debug_assertions))]
                    if connected
                        && phone.chat.selected.is_none()
                        && let Some(path) = std::env::var_os("CHAR_SIM_DEMO")
                    {
                        w.opening = true;
                        phone
                            .chat
                            .start_in(id, std::path::PathBuf::from(path).join("example"));
                    }
                    let handle = w.handle.clone().unwrap();
                    let generation = w.slot.generation();
                    w.slot.sync(phone, move |generation, result| {
                        handle.update(move |w, _| {
                            if let Some(phone) = &mut w.phone {
                                w.slot.receive(&mut phone.chat, generation, result);
                            }
                        });
                    });
                    let stale = match &w.picker {
                        Some(Picker::Branch(..)) => w.slot.generation() != generation,
                        Some(Picker::Harness(target, setup)) => {
                            !can_pick(&phone.chat, *target, *setup)
                        }
                        None => false,
                    };
                    if stale {
                        w.picker = None;
                        tx.blur();
                    }
                    if phone.chat.draft != w.input.text.as_str() {
                        w.input = TextEdit::new(phone.chat.draft.clone());
                    }
                    if phone
                        .chat
                        .current()
                        .is_some_and(|t| t.session.activity == Activity::AwaitingApproval)
                        && w.screen == Screen::Thread
                    {
                        tx.blur();
                    }
                    if failed && phone.chat.global.is_some() {
                        w.opening = false;
                    }
                    if opened && w.opening && phone.chat.selected.is_some_and(|s| s.runtime == id) {
                        w.copied = None;
                        w.go(Screen::Thread, tx);
                        tx.scroll_to_bottom("timeline");
                    }
                });
            }))
        });
    }
    fn pair(&mut self, tx: &mut Tx) {
        let code = self.code.text.to_string();
        if code.trim().is_empty() {
            tx.read_clipboard(|w: &mut Window, clip, tx| w.complete(clip.text(), tx));
        } else {
            self.complete(&code, tx);
        }
    }
    fn complete(&mut self, code: &str, tx: &mut Tx) {
        match self.phone.as_mut().unwrap().pair(code) {
            Ok(connection) => {
                self.connect(connection);
                self.code = TextEdit::default();
                self.go(Screen::Chats, tx);
            }
            Err(e) => self.chat().global = Some(e),
        }
    }
    fn send(&mut self, tx: &mut Tx) {
        if self.slot.busy || !self.chat().can_send() {
            return;
        }
        self.chat().send();
        tx.blur();
        self.input = TextEdit::new(self.chat().draft.clone());
        tx.scroll_to_bottom("timeline");
    }
}
fn primary(t: &Theme, key: &str, title: &str) -> El {
    t.button(key, title)
        .w_full()
        .h(50.)
        .radius(16.)
        .fill(t.ink)
        .child(label(title, 16., 580., t.paper))
}
fn line(t: &Theme, key: String, title: &str, subtitle: &str, glyph: &'static rune::Icon) -> El {
    let mut body = col().grow(1.).min_w(0.);
    body = body.child(label(title, 16., 520., t.ink).truncate());
    if !subtitle.is_empty() {
        body = body.child(label(subtitle, 13., 430., t.muted).truncate());
    }
    t.button(key, format!("{title} {subtitle}"))
        .h(if subtitle.is_empty() { 48. } else { 61. })
        .w_full()
        .gap(12.)
        .child(icon(glyph, 19.).color(t.muted))
        .child(body)
        .child(icon(&g::CHEVRON_RIGHT, 15.).color(t.muted))
}
fn group(t: &Theme, title: &str) -> El {
    col()
        .pt(12.)
        .pb(4.)
        .child(label(title, 14., 600., t.muted).truncate())
}
fn pairing(w: &Window, t: &Theme) -> El {
    let body = |s: &str| label(s, 16., 430., t.muted).wrap_anywhere();
    if w.command.is_empty() {
        return primary(t, "again", "Try again")
            .on_press(|w: &mut Window, tx: &mut Tx| w.go(Screen::Pair, tx));
    }
    let copy = t
        .button("copy", "Copy command")
        .h(48.)
        .w_full()
        .radius(15.)
        .fill(t.soft)
        .child(icon(if w.did_copy { &g::CHECK } else { &g::COPY }, 18.).color(t.ink))
        .child(label(
            if w.did_copy {
                "Command copied"
            } else {
                "Copy command"
            },
            16.,
            550.,
            t.ink,
        ))
        .on_press(|w: &mut Window, tx: &mut Tx| {
            tx.copy(w.command.clone());
            w.did_copy = true;
        });
    let field = text_input(&w.code, TextStyle::new(16., 420.))
        .key("code")
        .single_line()
        .autocorrect(false)
        .autocapitalize(rune::Autocapitalize::None)
        .py(12.)
        .label("Pairing code")
        .w_full()
        .h(48.)
        .px(14.)
        .color(t.ink)
        .placeholder("Pairing code", t.muted)
        .radius(14.)
        .border(1., t.line)
        .fill(t.raised)
        .on_edit(|w: &mut Window| &mut w.code)
        .on_submit(Window::pair);
    let form = col()
        .w_full()
        .max_w(460.)
        .py(8.)
        .gap(10.)
        .child(
            row()
                .center_y()
                .gap(9.)
                .child(icon(&EMBER, 36.))
                .child(label("Pair a runtime", 26., 650., t.ink)),
        )
        .child(body(
            "Pair only a computer you trust. It can supply plugin code to this iPhone. The phone can open all its chats and use any folder.",
        ))
        .child(group(t, "1    On your computer"))
        .child(body(
            "With SSH enabled and Char sharing, run this command in Terminal. Copy the code it prints.",
        ))
        .child(copy)
        .child(
            label(&w.command, 13., 440., t.muted)
                .wrap_anywhere()
                .selectable(true),
        )
        .child(group(t, "2    On this iPhone"))
        .child(field)
        .child(
            primary(
                t,
                "paste",
                if w.code.text.is_empty() {
                    "Paste pairing code"
                } else {
                    "Pair runtime"
                },
            )
            .on_press(Window::pair),
        );
    col()
        .grow(1.)
        .min_h(0.)
        .items_center()
        .scroll(ScrollSpec::default())
        .child(form)
}
fn library(p: &Phone, t: &Theme, new: bool, split: bool) -> El {
    let chat = &p.chat;
    if new && chat.browsing.is_some() {
        return folder_list::<Window>(chat, t);
    }
    let mut list = col()
        .key(if new { "new-list" } else { "host-list" })
        .grow(1.)
        .min_h(0.)
        .scroll(ScrollSpec::default());
    if new
        && p.recent()
            .iter()
            .any(|r| chat.hosts.iter().any(|h| h.id == r.runtime && h.online))
    {
        list = list.child(group(t, "Recent folders"));
        for (i, r) in p.recent().iter().enumerate() {
            let id = r.runtime;
            let path = r.path.clone();
            if let Some(host) = chat.hosts.iter().find(|h| h.id == id && h.online) {
                let name = host.workspace_name(&path);
                list = list.child(
                    line(
                        t,
                        format!("recent-{i}"),
                        &name,
                        &format!("{} · {}", host.name, path.display()),
                        &g::FOLDER,
                    )
                    .on_press(move |w: &mut Window| {
                        w.opening = true;
                        w.chat().start_in(id, path.clone());
                    }),
                );
            }
        }
    }
    if new && chat.loading_folders() {
        list = list.child(label("Loading folders…", 15., 460., t.muted));
    }
    for host in &chat.hosts {
        let id = host.id;
        list = list.child(group(t, &host.name));
        if !host.online {
            if let Some(err) = &host.error {
                let error = err.clone();
                list = list.child(
                    line(
                        t,
                        format!("offline-{new}-{id}"),
                        "Offline · Retry",
                        "Check the connection or view details",
                        &TERMINAL,
                    )
                    .on_press(move |w: &mut Window| {
                        w.chat().retry(id);
                        w.chat().global = Some(error.clone());
                    }),
                );
            } else {
                list = list.child(label("Connecting…", 15., 450., t.muted));
            }
            continue;
        }
        if new {
            list = list.child(
                line(t, format!("browse-{id}"), "Browse folders", "", &g::FOLDER).on_press(
                    move |w: &mut Window| {
                        w.opening = true;
                        w.chat().browse(id, None);
                    },
                ),
            );
            for ws in &host.workspaces {
                let path = ws.path.clone();
                if p.recent().iter().any(|r| r.runtime == id && r.path == path) {
                    continue;
                }
                list = list.child(
                    line(
                        t,
                        format!("known-{}", ws.id.workspace),
                        &host.workspace_name(&path),
                        &path.display().to_string(),
                        &g::FOLDER,
                    )
                    .on_press(move |w: &mut Window| {
                        w.opening = true;
                        w.chat().start_in(id, path.clone());
                    }),
                );
            }
        } else {
            let mut empty = true;
            for thread in chat.threads.iter().filter(|th| th.id.runtime == id) {
                empty = false;
                let target = thread.id;
                let path = thread
                    .session
                    .workspace
                    .as_ref()
                    .map(|f| host.workspace_name(f))
                    .unwrap_or_else(|| "History".into());
                let status = match thread.session.activity {
                    Activity::AwaitingApproval => "Approval needed · ",
                    Activity::Running => "Working · ",
                    Activity::Interrupted => "Interrupted · ",
                    _ => "",
                };
                list = list.child(
                    line(
                        t,
                        format!("chat-{target}"),
                        &thread.title(),
                        &format!("{status}{path}"),
                        &BUBBLE,
                    )
                    .px(if split { 10. } else { 0. })
                    .fill(if split && chat.selected == Some(target) {
                        t.soft
                    } else {
                        t.paper.alpha(0.)
                    })
                    .on_press(move |w: &mut Window, tx: &mut Tx| {
                        if w.chat().selected == Some(target) {
                            w.go(Screen::Thread, tx);
                        } else {
                            w.opening = true;
                            w.chat().select(target);
                        }
                    }),
                );
            }
            if empty {
                list = list.child(label("No chats yet", 16., 440., t.muted));
            }
        }
    }
    list
}
fn conversation(w: &Window, phone: &Phone, t: &Theme, width: f32, typing: bool) -> El {
    let chat = &phone.chat;
    let Some(th) = chat.current() else {
        return el();
    };
    let id = th.id.runtime;
    let mut page = col().grow(1.).min_h(0.).gap(8.);
    if chat.items.is_empty() && chat.draft.is_empty() {
        page = page.child(
            col()
                .grow(1.)
                .min_h(0.)
                .center()
                .gap(12.)
                .child(icon(&EMBER, 42.))
                .child(label("What should we work on?", 21., 590., t.ink).wrap_anywhere()),
        );
    } else {
        page = page.child(transcript::<Window>(
            chat,
            &phone.disclosures,
            w.copied,
            t,
            width,
        ));
    }
    page = page.child(notice::<Window>(chat, w.details, t));
    if !chat.online() {
        return page.child(
            primary(t, "retry", "Offline · Reconnect")
                .on_press(move |w: &mut Window| w.chat().retry(id)),
        );
    }
    if th.session.activity == Activity::AwaitingApproval {
        return page.child(
            t.button("stop", "Stop")
                .child(label("Stop", 15., 520., t.muted))
                .on_press(|w: &mut Window| w.chat().stop()),
        );
    }
    if !th.available {
        return page.child(label("Read-only chat", 15., 450., t.muted));
    }
    match &w.picker {
        Some(Picker::Branch(generation, id, title)) if *generation == w.slot.generation() => {
            return choices(w, chat, t, *generation, *id, title);
        }
        Some(Picker::Harness(target, setup)) if can_pick(chat, *target, *setup) => {
            return harness_choices(chat, t, *target, *setup);
        }
        _ => (),
    }
    let input = text_input(&w.input, TextStyle::new(17., 400.).lh(23.))
        .key("input")
        .label("Message")
        .color(t.ink)
        .w_full()
        .placeholder(
            if th.busy() {
                "Steer this reply…"
            } else {
                "Ask anything…"
            },
            t.muted,
        )
        .on_edit(|w: &mut Window| &mut w.input)
        .on_input_change(|w: &mut Window, _| {
            let text = w.input.text.to_string();
            w.chat().edit(text);
        })
        .on_submit(Window::send);
    let mut controls = row().w_full().center_y().gap(6.);
    if chat.can_choose_harness() && !w.slot.busy {
        let (target, setup) = (th.id, th.session.guard.setup);
        controls = controls
            .child(
                t.button("harness", format!("Choose harness, {}", th.harness))
                    .h(44.)
                    .px(10.)
                    .min_w(0.)
                    .shrink()
                    .fill(t.soft)
                    .child(icon(&TERMINAL, 16.).color(t.muted))
                    .child(
                        label(&th.harness, 14., 510., t.ink)
                            .truncate()
                            .min_w(0.)
                            .shrink(),
                    )
                    .child(icon(&g::CHEVRON_DOWN, 14.).color(t.muted))
                    .on_press(move |w: &mut Window, tx: &mut Tx| {
                        if !w.slot.busy && can_pick(w.chat(), target, setup) {
                            tx.blur();
                            w.picker = Some(Picker::Harness(target, setup));
                        }
                    }),
            )
            .child(spacer());
    } else {
        controls = controls.child(
            label(&th.harness, 14., 510., t.muted)
                .truncate()
                .grow(1.)
                .min_w(0.),
        );
    }
    if typing {
        controls = controls.child(
            t.icon_button("hide-keyboard", "Hide keyboard", &g::CHEVRON_DOWN)
                .on_press(|_: &mut Window, tx: &mut Tx| tx.blur()),
        );
    }
    if th.busy() {
        controls = controls.child(
            t.button("stop", "Stop")
                .w(44.)
                .radius(22.)
                .fill(t.soft)
                .child(el().size(14., 14.).radius(3.).fill(t.ink))
                .on_press(|w: &mut Window| w.chat().stop()),
        );
    }
    let can = chat.can_send() && !w.slot.busy;
    if can || !th.busy() {
        let mut send = t
            .button("send", if th.busy() { "Steer" } else { "Send" })
            .w(44.)
            .radius(22.)
            .fill(if can { t.ink } else { t.soft })
            .child(icon(&SEND, 21.).color(if can { t.paper } else { t.muted }));
        if can {
            send = send.on_press(Window::send);
        } else {
            send = send.focusable(false);
        }
        controls = controls.child(send);
    }
    page.child(
        col()
            .radius(22.)
            .fill(t.raised)
            .border(1., t.line)
            .padding(10.)
            .gap(5.)
            .child(setup(w, chat, t).key("composer-setup"))
            .child(col().padding(6.).child(auto_grow(input, 1, 4)))
            .child(controls),
    )
}
fn chats(p: &Phone, t: &Theme, split: bool) -> El {
    let bar = row()
        .h(48.)
        .gap(8.)
        .center_y()
        .child(icon(&EMBER, 30.))
        .child(label("Chats", 25., 650., t.ink))
        .child(spacer())
        .child(
            t.icon_button("add", "Pair a runtime", &g::PLUS)
                .on_press(|w: &mut Window, tx: &mut Tx| w.go(Screen::Pair, tx)),
        );
    col()
        .grow(1.)
        .min_h(0.)
        .gap(6.)
        .child(bar)
        .child(library(p, t, false, split))
        .child(
            line(t, "manage".into(), "Manage runtimes", "", &TERMINAL)
                .on_press(|w: &mut Window, tx: &mut Tx| w.go(Screen::Manage, tx)),
        )
        .child(
            primary(t, "new", "New chat")
                .on_press(|w: &mut Window, tx: &mut Tx| w.go(Screen::New, tx)),
        )
}
fn render(w: &Window, cx: &mut Cx<Window>) -> El {
    let t = &Theme::new(cx.system_dark());
    let [top, right, bottom, left] = cx.safe_area();
    let (window_width, height) = cx.window_size();
    let available = window_width - left - right;
    let split = available >= 636. && height >= 500. && w.screen != Screen::Pair;
    let rail = (available * 0.33).clamp(250., 326.);
    let width = available - 36. - if split { rail + 1. } else { 0. };
    let pad_top = (top + 4.).max(16.);
    let pad_bottom = (bottom.max(cx.keyboard_inset()) + 6.).max(16.);
    let mut root = col()
        .grow(1.)
        .min_w(0.)
        .h_full()
        .fill(t.paper)
        .pt(pad_top)
        .pb(pad_bottom)
        .pl(if split { 18. } else { left + 18. })
        .pr(right + 18.)
        .gap(8.);
    let Some(p) = &w.phone else {
        return root.child(global_notice::<Window>(&w.failure, w.details, t));
    };
    let chat = &p.chat;
    let screen = if split && w.screen == Screen::Chats {
        if chat.current().is_some() {
            Screen::Thread
        } else {
            Screen::New
        }
    } else {
        w.screen
    };
    let mut bar = row().h(48.).center_y().gap(8.);
    if screen != Screen::Chats && !chat.hosts.is_empty() {
        if !split
            || chat.browsing.is_some()
            || matches!(screen, Screen::Manage | Screen::Forget(_))
            || (screen == Screen::New && chat.current().is_some())
        {
            bar = bar.child(t.icon_button("back", "Back", &g::CHEVRON_LEFT).on_press(
                |w: &mut Window, tx: &mut Tx| {
                    if w.picker.take().is_some() {
                        tx.blur();
                    } else if w.chat().browsing.is_some() {
                        w.go(Screen::New, tx);
                    } else {
                        w.go(Screen::Chats, tx);
                    }
                },
            ));
        }
        if screen == Screen::Thread {
            let host = chat.host().unwrap();
            bar = bar
                .child(
                    col()
                        .grow(1.)
                        .min_w(0.)
                        .child(label(chat.current().unwrap().title(), 17., 600., t.ink).truncate())
                        .child(
                            label(
                                format!("{} · {}", host.name, host.workspace_name(&chat.folder)),
                                13.,
                                450.,
                                t.muted,
                            )
                            .truncate(),
                        ),
                )
                .child(if split {
                    el()
                } else {
                    t.icon_button("compose", "New chat", &PEN)
                        .on_press(|w: &mut Window, tx: &mut Tx| w.go(Screen::New, tx))
                });
        } else {
            let title = match screen {
                Screen::New => chat
                    .browsing
                    .as_ref()
                    .and_then(|(id, _)| chat.hosts.iter().find(|h| h.id == *id))
                    .map_or("New chat", |h| h.name.as_str()),
                Screen::Pair => "Char",
                _ => "Runtimes",
            };
            bar = bar.child(label(title, 21., 610., t.ink).truncate().min_w(0.).grow(1.));
        }
    }
    if screen != Screen::Chats && !chat.hosts.is_empty() {
        root = root.child(bar);
    }
    if screen != Screen::Thread && chat.global.is_some() {
        root = root.child(global_notice::<Window>(chat, w.details, t));
    }
    let detail = match screen {
        Screen::Chats => root.child(chats(p, t, false)),
        Screen::New => root.child(library(p, t, true, split)),
        Screen::Pair => root.child(pairing(w, t)),
        Screen::Thread => root.child(conversation(w, p, t, width, cx.keyboard_inset() > 0.)),
        Screen::Manage => {
            let mut list = col().grow(1.).min_h(0.).scroll(ScrollSpec::default());
            for h in &chat.hosts {
                let id = h.id;
                list = list.child(
                    line(
                        t,
                        format!("manage-{id}"),
                        &h.name,
                        "Forget this runtime",
                        &TERMINAL,
                    )
                    .on_press(move |w: &mut Window, tx: &mut Tx| w.go(Screen::Forget(id), tx)),
                );
            }
            root.child(list).child(
                primary(t, "add-runtime", "Pair a runtime")
                    .on_press(|w: &mut Window, tx: &mut Tx| w.go(Screen::Pair, tx)),
            )
        }
        Screen::Forget(id) => {
            let host = chat.hosts.iter().find(|h| h.id == id).unwrap();
            root.child(label(format!("Forget {}?",host.name),23.,600.,t.ink).wrap_anywhere())
                .child(label("This removes the key and recent folders from this iPhone. Work continues on the computer.",16.,420.,t.muted).wrap_anywhere())
                .child(primary(t,"forget","Forget runtime").on_press(move |w:&mut Window,tx:&mut Tx|{
                    if w.chat().selected.is_some_and(|s|s.runtime==id){w.slot.clear();}
                    match w.phone.as_mut().unwrap().forget(id){
                        Ok(())=>{let empty=w.chat().hosts.is_empty();w.go(if empty{Screen::Pair}else{Screen::Chats},tx);}
                        Err(e)=>w.chat().global=Some(e),
                    }
                }))
        }
    };
    let mut layout = row().w_full().h_full().fill(t.paper);
    if split {
        layout = layout
            .child(
                col()
                    .h_full()
                    .w(rail + left)
                    .pt(pad_top)
                    .pb(pad_bottom)
                    .pl(left + 14.)
                    .pr(14.)
                    .fill(t.rail)
                    .child(chats(p, t, true)),
            )
            .child(el().w(1.).h_full().fill(t.line));
    }
    layout.child(detail)
}
pub fn run(start: fn() -> Result<Phone>) {
    let app = App::new(AppSpec::new("Char", (393., 852.), Window::default, render));
    let mut w = Window {
        handle: Some(app.handle()),
        ..Default::default()
    };
    match start() {
        Ok(mut phone) => {
            let hosts = phone.restore();
            if hosts.is_empty() {
                w.screen = Screen::Pair;
                match phone.command() {
                    Ok(c) => w.command = c,
                    Err(e) => phone.chat.global = Some(e),
                }
            }
            w.phone = Some(phone);
            for c in hosts {
                w.connect(c);
            }
        }
        Err(e) => w.failure.global = Some(e),
    }
    app.with_state(w).run();
}

fn setup(w: &Window, chat: &Chat, t: &Theme) -> El {
    let Some(th) = chat.current() else {
        return el();
    };
    if th.session.setup.started {
        return if th.session.setup.origin.is_some() {
            row()
                .gap(6.)
                .px(6.)
                .center_y()
                .child(icon(&BRANCH, 15.).color(t.muted))
                .child(label("Worktree", 13., 530., t.muted))
        } else {
            el()
        };
    }
    let Some(p) = &chat.worktree else { return el() };
    if let Some(tree) = &w.slot.tree {
        return col()
            .max_h(112.)
            .scroll(ScrollSpec::default())
            .child(component(w, t, tree));
    }
    let base = th.session.setup.options.get(&p.plugin).unwrap_or(&p.local);
    let mut panel = row().center_y().px(6.).gap(8.);
    if w.slot.failed {
        panel = panel.child(
            label("Couldn’t load controls", 13., 480., t.accent)
                .truncate()
                .shrink(),
        );
    }
    if base != &p.local {
        let local = p.local.clone();
        panel = panel
            .child(
                label(
                    format!("Worktree · {}", choice_name(chat, base)),
                    13.,
                    500.,
                    t.ink,
                )
                .truncate()
                .shrink(),
            )
            .child(
                t.button("use-local", "Use Local")
                    .child(label("Use Local", 14., 560., t.accent))
                    .on_press(move |w: &mut Window| w.chat().configure(local.clone())),
            );
    }
    panel
}

fn choice_name(chat: &Chat, value: &str) -> String {
    chat.worktree
        .as_ref()
        .and_then(|p| p.branches.iter().find(|(id, _)| id == value))
        .map(|(_, name)| name.clone())
        .unwrap_or_else(|| value.into())
}

fn component(w: &Window, t: &Theme, node: &Node) -> El {
    let generation = w.slot.generation();
    let id = node.id;
    let key = format!("setup-{generation}-{id}");
    let enabled = !w.slot.busy && !w.phone.as_ref().unwrap().chat.pending();
    let mut view = match &node.kind {
        Kind::View => col().w_full().gap(4.),
        Kind::Box { direction, gap } => {
            let group = if direction.as_deref() == Some("row") {
                row().center_y()
            } else {
                col()
            };
            group.w_full().gap(gap.unwrap_or(6.).clamp(0., 20.))
        }
        Kind::Text { text } => return label(text, 14., 510., t.ink).truncate().min_w(0.).shrink(),
        Kind::Pressable { label: title } => {
            let mut button = t.button(key, title).h(44.).px(10.).fill(t.soft);
            if enabled {
                button = button.on_press(move |w: &mut Window| {
                    w.slot.press(generation, Press(id, json!(null)))
                });
            }
            button
        }
        Kind::Toggle {
            label: title,
            value,
        } => {
            let on = *value;
            let track = row()
                .w(38.)
                .h(24.)
                .radius(12.)
                .center_y()
                .px(3.)
                .fill(if on { t.accent } else { t.muted.alpha(0.45) })
                .child(if on { spacer() } else { el() })
                .child(
                    el().size(18., 18.)
                        .radius(9.)
                        .fill(rune::Color::srgb(0xffffff)),
                );
            let mut button = t
                .button(key, format!("{title}, {}", if on { "on" } else { "off" }))
                .h(44.)
                .px(6.)
                .gap(8.)
                .child(track)
                .child(label(title, 14., 530., t.ink).truncate());
            if enabled {
                button = button.on_press(move |w: &mut Window| {
                    w.slot.press(generation, Press(id, json!(!on)))
                });
            }
            return button;
        }
        Kind::Picker {
            label: title,
            value,
        } => {
            let name = choice_name(&w.phone.as_ref().unwrap().chat, value);
            let title = title.clone();
            let mut button = t
                .button(key, format!("{title}, {name}"))
                .h(44.)
                .px(8.)
                .min_w(0.)
                .shrink()
                .grow(1.)
                .fill(t.soft)
                .child(icon(&BRANCH, 15.).color(t.muted))
                .child(label(name, 14., 510., t.ink).min_w(0.).shrink().truncate())
                .child(icon(&g::CHEVRON_DOWN, 14.).color(t.muted));
            if enabled {
                button = button.on_press(move |w: &mut Window, tx: &mut Tx| {
                    tx.blur();
                    w.query = TextEdit::default();
                    w.picker = Some(Picker::Branch(generation, id, title.clone()));
                });
            }
            return button;
        }
    };
    for child in &node.children {
        view = view.child(component(w, t, child));
    }
    view
}

fn can_pick(chat: &Chat, target: SessionRef, setup: i64) -> bool {
    chat.can_choose_harness()
        && chat
            .current()
            .is_some_and(|c| c.id == target && c.session.guard.setup == setup)
}

fn harness_choices(chat: &Chat, t: &Theme, target: SessionRef, setup: i64) -> El {
    let current = &chat.current().unwrap().session.harness;
    let mut list = col()
        .key("harness-choices")
        .min_h(0.)
        .grow(1.)
        .scroll(ScrollSpec::default());
    for (id, name) in chat.harness_choices() {
        let selected = current == id;
        let mut option = t
            .button(
                format!("harness-{id}"),
                if selected {
                    format!("{name}, selected")
                } else {
                    name.to_owned()
                },
            )
            .h(48.)
            .px(8.)
            .w_full()
            .child(icon(&TERMINAL, 16.).color(t.muted))
            .child(label(name, 16., 510., t.ink).truncate().min_w(0.).grow(1.));
        if selected {
            option = option.child(icon(&g::CHECK, 18.).color(t.accent));
        }
        let value = id.to_owned();
        list = list.child(option.on_press(move |w: &mut Window, tx: &mut Tx| {
            w.picker = None;
            tx.blur();
            if !selected && can_pick(w.chat(), target, setup) {
                w.chat().choose_harness(&value);
            }
        }));
    }
    col()
        .grow(1.)
        .min_h(0.)
        .gap(10.)
        .child(picker_header(t, "Harness"))
        .child(
            label(
                "Choose before sending your first message. This chat keeps the harness you select.",
                15.,
                440.,
                t.muted,
            )
            .wrap_anywhere(),
        )
        .child(list)
}
fn picker_header(t: &Theme, title: &str) -> El {
    row()
        .center_y()
        .child(label(title, 21., 620., t.ink))
        .child(spacer())
        .child(
            t.button("cancel-picker", "Cancel")
                .h(44.)
                .px(8.)
                .child(label("Cancel", 16., 540., t.accent))
                .on_press(|w: &mut Window, tx: &mut Tx| {
                    w.picker = None;
                    tx.blur();
                }),
        )
}

fn choices(w: &Window, chat: &Chat, t: &Theme, generation: u64, id: u32, title: &str) -> El {
    let Some(p) = &chat.worktree else { return el() };
    let selected = chat.current().unwrap().session.setup.options.get(&p.plugin);
    let query = w.query.text.to_string().to_lowercase();
    let search = text_input(&w.query, TextStyle::new(16., 430.))
        .key("choice-search")
        .label("Search branches")
        .single_line()
        .autocorrect(false)
        .autocapitalize(rune::Autocapitalize::None)
        .h(44.)
        .w_full()
        .px(12.)
        .radius(12.)
        .fill(t.soft)
        .color(t.ink)
        .placeholder("Search branches", t.muted)
        .on_edit(|w: &mut Window| &mut w.query);
    let mut list = col()
        .key(format!("choices-{query}"))
        .min_h(0.)
        .grow(1.)
        .scroll(ScrollSpec::default());
    let mut count = 0;
    for (i, (value, name)) in p
        .branches
        .iter()
        .enumerate()
        .filter(|(_, (_, name))| name.to_lowercase().contains(&query))
    {
        if count == 100 {
            list = list.child(label(
                "Refine your search to see more branches.",
                14.,
                450.,
                t.muted,
            ));
            break;
        }
        count += 1;
        let active = selected == Some(value);
        let default = p.default_base.as_ref().unwrap_or(&p.current) == value;
        let value = value.clone();
        let mut item = t
            .button(format!("choice-{i}"), name)
            .h(48.)
            .w_full()
            .px(8.)
            .child(icon(&BRANCH, 16.).color(t.muted))
            .child(label(name, 16., 510., t.ink).truncate().min_w(0.).grow(1.));
        if default {
            item = item.child(label("Default", 13., 450., t.muted));
        }
        if active {
            item = item.child(icon(&g::CHECK, 18.).color(t.accent));
        }
        list = list.child(item.on_press(move |w: &mut Window, tx: &mut Tx| {
            w.picker = None;
            tx.blur();
            if !active {
                w.slot.press(generation, Press(id, json!(value)));
            }
        }));
    }
    if count == 0 {
        list = list.child(label("No matching branches", 15., 450., t.muted));
    }
    col()
        .grow(1.)
        .min_h(0.)
        .gap(10.)
        .child(picker_header(t, title))
        .child(search)
        .child(list)
}

#[cfg(test)]
#[path = "setup_test.rs"]
mod setup_test;
