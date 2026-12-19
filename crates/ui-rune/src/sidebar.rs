//! Adapter from the component vocabulary to Rune. TreeStore owns topology,
//! patch rollback and subtree versions. Window owns live editors and commands.
use super::*;
use crate::shared::*;
use char_api::client::SessionRef;
use char_sidebar::{Batch, Component, Message, Op};
use rune::{Color, Cursor, El, ScrollSpec, TextStyle, Tracked, col, el, icon, row, text_input};
use rune_embed::{Limits, NodeId, NodeKind, NodeProps, TreeOp, TreeStore};
use rune_kit_core::glyphs as g;
use std::{collections::HashMap, sync::mpsc::Sender};

#[derive(Default)]
pub(super) struct Sidebar {
    sender: Option<Sender<Message>>,
    projection: char_chat::sidebar::Projection,
    tree: TreeStore,
    // Private titles are absent from the worker tree. Track them separately
    // so even an unchanged JSX subtree observes a new saved draft preview.
    draft_titles: HashMap<SessionRef, Tracked<String>>,
    generation: u64,
}

impl Sidebar {
    pub fn start(&mut self, path: Option<std::path::PathBuf>, handle: rune::AppHandle<Window>) {
        self.sender = Some(char_sidebar::start(path, move |update| {
            handle.update(move |w, _| match update {
                Ok(batch) => {
                    let mount = batch.mount;
                    let ack = batch.accepted.clone();
                    let ok = w.sidebar.apply(batch);
                    if ok
                        && mount
                        && w.chat
                            .global
                            .as_ref()
                            .is_some_and(|e| e.site == "desktop.sidebar")
                    {
                        w.chat.global = None;
                        w.details = false;
                    }
                    let _ = ack.send(ok);
                }
                Err(condition) => {
                    w.details = false;
                    w.chat.global = Some(Failure::new(
                        "desktop.sidebar",
                        "Couldn’t load the sidebar change. Fix Sidebar.tsx or restore the default.",
                        condition,
                    ));
                }
            });
        }));
    }
    pub fn sync(
        &mut self,
        chat: &Chat,
        query: &str,
        choosing: bool,
        archived: bool,
        catalog: bool,
        changed: Option<SessionRef>,
    ) {
        if catalog {
            self.draft_titles.clear();
        }
        if catalog || changed.is_some() {
            for thread in &chat.threads {
                if !catalog && Some(thread.id) != changed {
                    continue;
                }
                let title = thread.title();
                if title == "Draft" || title.starts_with("Draft · ") {
                    let current = self.draft_titles.entry(thread.id).or_default();
                    Tracked::set(current, title);
                } else {
                    self.draft_titles.remove(&thread.id);
                }
            }
        }
        if let Some(tx) = &self.sender
            && let Some(data) = self
                .projection
                .update(chat, query, choosing, archived, catalog, changed)
        {
            let _ = tx.send(Message::Update(data));
        }
    }
    fn apply(&mut self, batch: Batch) -> bool {
        if !batch.mount && batch.generation != self.generation {
            return false;
        }
        let mut ops = Vec::with_capacity(batch.ops.len());
        for op in batch.ops {
            match op {
                Op::Insert { parent: 0, id, .. } => ops.push(TreeOp::SetRoot {
                    id: Some(NodeId(id)),
                }),
                Op::Insert { parent, id, index } => ops.push(TreeOp::InsertChild {
                    parent: NodeId(parent),
                    child: NodeId(id),
                    index,
                }),
                Op::Move { parent, id, index } => ops.push(TreeOp::MoveChild {
                    parent: NodeId(parent),
                    child: NodeId(id),
                    index,
                }),
                Op::Remove { id } => ops.push(TreeOp::Remove {
                    id: NodeId(id),
                    recursive: true,
                }),
                Op::Text { id, text } => ops.push(TreeOp::SetText {
                    id: NodeId(id),
                    text,
                }),
                Op::Create { id, node } => {
                    let Some((tag, kind, props)) = native(node) else {
                        return false;
                    };
                    ops.push(TreeOp::Create {
                        id: NodeId(id),
                        key: Some(tag.into()),
                        kind,
                        props,
                    });
                }
                Op::Props { id, node } => {
                    let Some((tag, _, props)) = native(node) else {
                        return false;
                    };
                    let id = NodeId(id);
                    if self.tree.node_key(id) != Some(tag) {
                        ops.push(TreeOp::SetKey {
                            id,
                            key: Some(tag.into()),
                        });
                    }
                    ops.push(TreeOp::SetProps { id, props });
                }
            }
        }
        if batch.mount {
            let mut tree = TreeStore::new(Limits {
                max_depth: 32,
                max_nodes: 32_768,
                max_string_bytes: 65_536,
                ..Default::default()
            });
            if tree.apply_ops(&ops).is_err()
                || tree.root().and_then(|id| tree.node_key(id)) != Some("Sidebar")
            {
                return false;
            }
            self.tree = tree;
            self.generation = batch.generation;
            true
        } else {
            self.tree.apply_ops(&ops).is_ok()
        }
    }
}

// Keep the native presentation values in the same retained record as the node.
// Text-bearing controls are leaves so renames use Rune's SetText fast path.
fn native(node: Component) -> Option<(&'static str, NodeKind, NodeProps)> {
    use Component::*;
    let mut p = NodeProps::default();
    let (tag, kind) = match node {
        Sidebar => ("Sidebar", NodeKind::Col),
        ScrollView => ("ScrollView", NodeKind::Col),
        Row => ("Row", NodeKind::Row),
        Column => ("Column", NodeKind::Col),
        NewChat => ("NewChat", NodeKind::Box),
        ArchiveFilter => ("ArchiveFilter", NodeKind::Box),
        SearchField => ("SearchField", NodeKind::Box),
        WorkspacePicker => ("WorkspacePicker", NodeKind::Box),
        Footer => ("Footer", NodeKind::Box),
        SessionRow {
            target,
            text,
            active,
            disabled,
            status,
        } => {
            p.test_id = Some(target);
            p.text = Some(text);
            p.label = Some(status);
            p.font_weight = Some(if active { 540. } else { 420. });
            p.disabled = disabled;
            ("SessionRow", NodeKind::Text)
        }
        HostRow {
            target,
            text,
            status,
        } => {
            p.test_id = Some(target);
            p.text = Some(text);
            p.label = Some(status);
            ("HostRow", NodeKind::Text)
        }
        Button { text } => {
            p.text = Some(text);
            ("Button", NodeKind::Text)
        }
        Text { text, variant } => {
            p.text = Some(text);
            (
                match variant.as_deref() {
                    Some("heading") => "Heading",
                    Some("section") => "Section",
                    None | Some("muted") => "Text",
                    _ => return None,
                },
                NodeKind::Text,
            )
        }
        Icon { icon } => (
            match icon.as_str() {
                "chat" => "chat",
                "folder" => "folder",
                "search" => "search",
                "new" => "new",
                _ => return None,
            },
            NodeKind::Box,
        ),
    };
    Some((tag, kind, p))
}

pub(super) fn render(w: &Window, t: &Theme, width: f32) -> El {
    let tree = &w.sidebar.tree;
    let mut rail = col()
        .key("sidebar")
        .h_full()
        .w(width)
        .fill(t.rail)
        .px(12.)
        .gap(4.)
        .child(row().h(50.).window_drag());
    if let Some(root) = tree.root() {
        for &id in tree.children_of(root).unwrap_or_default() {
            rail = rail.child(match tree.node_key(id) {
                Some("ArchiveFilter") => archive_filter(w, t),
                Some("SearchField") => search(w, t),
                Some("NewChat") => new_chat(w, t),
                // Cmd+F can close the picker before React's next commit. Mount
                // the same native editor immediately so focus and the first
                // keystroke never land in the composer during that round trip.
                Some("WorkspacePicker") if !w.choosing => search(w, t),
                Some("WorkspacePicker") => picker(w, t),
                _ => cached(w, t, id),
            });
        }
    } else {
        // Keyboard commands work during the initial asynchronous mount.
        rail = rail.child(new_chat(w, t)).child(if w.choosing {
            picker(w, t)
        } else {
            search(w, t)
        });
    }
    rail
}

fn cached(w: &Window, t: &Theme, id: NodeId) -> El {
    let side = &w.sidebar;
    let tree = &side.tree;
    let tag = tree.node_key(id).unwrap_or_default();
    let Some(p) = tree.props_of(id) else {
        return el();
    };
    let target = p.test_id.as_deref().unwrap_or_default();
    let key = match tag {
        "SessionRow" => format!("session-{target}"),
        "HostRow" => format!("host-{target}"),
        "ScrollView" => "sessions".into(),
        _ => format!("sidebar-{}", id.0),
    };
    // A draft can be nested under any number of custom rows and columns.
    // Regions propagate the leaf's tracked reads through those ancestors.
    rune::region_with(
        key,
        (side.generation, id.0, tree.subtree_version(id), t.dark),
        || {
            let text = p.text.as_deref().unwrap_or_default();
            match tag {
                "ScrollView" | "Column" | "Row" => {
                    let mut list = match tag {
                        "ScrollView" => col()
                            .grow(1.)
                            .min_h(0.)
                            .scroll(ScrollSpec::default())
                            .gap(3.),
                        "Column" => col().gap(4.),
                        _ => row().gap(6.).center_y(),
                    };
                    for &child in tree.children_of(id).unwrap_or_default() {
                        list = list.child(cached(w, t, child));
                    }
                    list
                }
                "HostRow" => w
                    .chat
                    .hosts
                    .iter()
                    .enumerate()
                    .find(|(_, h)| h.id.to_string() == target)
                    .map_or_else(el, |(index, h)| host_row(w, t, index, h)),
                "SessionRow" => session(w, t, p, target, text.to_owned()),
                "Heading" => row()
                    .pt(19.)
                    .pb(6.)
                    .px(10.)
                    .child(label(text, 12., 560., t.muted).truncate()),
                "Section" => row().px(10.).h(32.).center_y().child(
                    label(text, 12., 560., t.muted)
                        .min_w(0.)
                        .grow(1.)
                        .truncate(),
                ),
                "Text" => label(text, 13., 420., t.muted).px(10.).truncate(),
                "Button" => {
                    let generation = side.generation;
                    t.button(format!("sidebar-{}", id.0), text)
                        .px(10.)
                        .child(label(text, 13., 520., t.ink).grow(1.).min_w(0.).truncate())
                        .on_press(move |w: &mut Window| {
                            if let Some(tx) = &w.sidebar.sender {
                                let _ = tx.send(Message::Click(generation, id.0));
                            }
                        })
                }
                "Footer" => footer(t),
                "chat" | "folder" | "new" | "search" => icon(
                    match tag {
                        "chat" => &BUBBLE,
                        "folder" => &g::FOLDER,
                        "new" => &PEN,
                        _ => &g::SEARCH,
                    },
                    16.,
                )
                .color(t.muted),
                _ => el(),
            }
        },
    )
}
fn archive_filter(w: &Window, t: &Theme) -> El {
    let (heading, name, glyph) = if w.archived {
        ("Archived", "Show chats", &BUBBLE)
    } else {
        ("Chats", "Show archived chats", &ARCHIVE)
    };
    row()
        .pt(10.)
        .px(10.)
        .center_y()
        .child(label(heading, 12., 560., t.muted))
        .child(spacer())
        .child(
            t.icon_button("archive-filter", name, glyph)
                .on_press(|w: &mut Window| {
                    w.archived = !w.archived;
                    w.sync_sidebar();
                }),
        )
}

fn search(w: &Window, t: &Theme) -> El {
    let search = text_input(&w.search, TextStyle::new(13., 420.))
        .key("search")
        .label("Search chats")
        .grow(1.)
        .min_w(0.)
        .color(t.ink)
        .placeholder("Search chats", t.muted)
        .on_edit(|w: &mut Window| &mut w.search)
        .on_input_change(|w: &mut Window, _| w.sync_sidebar());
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
                .on_press(|w: &mut Window| {
                    w.search = TextEdit::new("");
                    w.sync_sidebar()
                }),
        );
    }
    find
}
fn new_chat(w: &Window, t: &Theme) -> El {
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
}
fn footer(t: &Theme) -> El {
    row()
        .px(9.)
        .h(56.)
        .center_y()
        .gap(6.)
        .child(icon(&EMBER, 22.))
        .child(label("Char", 14., 640., t.ink))
}
fn host_row(w: &Window, t: &Theme, index: usize, host: &char_chat::Host) -> El {
    let runtime = host.id;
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
    group
}
fn picker(w: &Window, t: &Theme) -> El {
    let mut list = col()
        .grow(1.)
        .min_h(0.)
        .key("sessions")
        .scroll(ScrollSpec::default())
        .gap(3.);
    for (index, host) in w.chat.hosts.iter().enumerate() {
        let runtime = host.id;
        list = list.child(host_row(w, t, index, host));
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
    }
    if w.choosing && w.chat.browsing.is_some() {
        list = folder_list::<Window>(&w.chat, t);
    }
    col()
        .grow(1.)
        .min_h(0.)
        .gap(4.)
        .child(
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
            ),
        )
        .child(el().h(3.))
        .child(list)
}
fn session(w: &Window, t: &Theme, p: &NodeProps, target: &str, mut title: String) -> El {
    let Some((host, session)) = target
        .split_at_checked(36)
        .and_then(|(a, b)| b.strip_prefix('-').map(|b| (a, b)))
    else {
        return el();
    };
    let (Ok(runtime), Ok(session)) = (host.parse(), session.parse()) else {
        return el();
    };
    let id = SessionRef { runtime, session };
    let active = p.font_weight == Some(540.);
    // Keep saved drafts distinguishable off the active row without passing
    // unsent text to JSX.
    if !active
        && title == "Draft"
        && let Some(saved) = w.sidebar.draft_titles.get(&id)
    {
        title = saved.to_string();
    }
    let state = p.label.as_deref().unwrap_or_default();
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

    let status = match state {
        "review" => Some("Review"),
        "working" => Some("Working"),
        "stopped" => Some("Stopped"),
        _ => None,
    };
    if p.disabled {
        entry = entry.opacity(0.58).focusable(false).cursor(Cursor::Default);
    } else if let Some(st) = status {
        entry = entry.child(label(
            st,
            11.,
            520.,
            if state != "stopped" {
                t.accent
            } else {
                t.muted
            },
        ));
    } else if state == "unread" {
        entry = entry.child(el().size(7., 7.).radius(4.).fill(t.accent));
    }
    if !p.disabled {
        entry = entry.on_press(move |w: &mut Window, tx: &mut Tx| {
            if !w.chat.hosts.iter().any(|h| h.id == id.runtime && h.online)
                || !w.chat.threads.iter().any(|c| c.id == id)
            {
                return;
            }
            w.drawer = false;
            w.chat.select(id);
            tx.focus("input", false);
        });
    }
    entry
}

#[cfg(test)]
#[path = "sidebar_tests.rs"]
mod tests;
