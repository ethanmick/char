//! Adapter from the component vocabulary to Rune. TreeStore owns topology,
//! patch rollback and subtree versions. Window owns live editors and commands.
use super::*;
use crate::shared::*;
use char_api::client::SessionRef;
use char_sidebar::{Batch, Command, Component, Kind as Widget, Message, Op, Style, Tone};
use rune::{Color, Cursor, El, ScrollSpec, TextStyle, Tracked, col, el, icon, row, text_input};
use rune_embed::{Limits, NodeId, NodeKind, NodeProps, TreeOp, TreeStore};
use rune_kit_core::glyphs as g;
use std::{
    collections::{HashMap, HashSet},
    sync::mpsc::Sender,
};

#[derive(Default)]
pub(super) struct Sidebar {
    sender: Option<Sender<Message>>,
    projection: char_chat::sidebar::Projection,
    tree: TreeStore,
    // Rune tracks presentation changes through cached ancestors. TreeStore retains
    // text separately so a rename is still a single SetText.
    nodes: HashMap<NodeId, Tracked<Component>>,
    // Editors, native folder browsers and their ancestors read live Window state.
    live: HashSet<NodeId>,
    search: bool,
    pub(super) finding: bool,
    ranges: HashMap<NodeId, std::rc::Rc<Cell<(usize, usize)>>>,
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
        let mut updates = Vec::new();
        let mut structural = batch.mount;
        for op in batch.ops {
            match op {
                Op::Insert { parent: 0, id, .. } => {
                    structural = true;
                    ops.push(TreeOp::SetRoot {
                        id: Some(NodeId(id)),
                    });
                }
                Op::Insert { parent, id, index } => {
                    structural = true;
                    ops.push(TreeOp::InsertChild {
                        parent: NodeId(parent),
                        child: NodeId(id),
                        index,
                    });
                }
                Op::Move { parent, id, index } => ops.push(TreeOp::MoveChild {
                    parent: NodeId(parent),
                    child: NodeId(id),
                    index,
                }),
                Op::Remove { id } => {
                    structural = true;
                    ops.push(TreeOp::Remove {
                        id: NodeId(id),
                        recursive: true,
                    });
                }
                Op::Text { id, text } => ops.push(TreeOp::SetText {
                    id: NodeId(id),
                    text,
                }),
                Op::Create { id, node } => {
                    let Some(kind) = validate(&node) else {
                        return false;
                    };
                    let mut props = NodeProps::default();
                    if let Widget::Text { text, .. } = &node.kind {
                        props.text = Some(text.clone());
                    }
                    ops.push(TreeOp::Create {
                        id: NodeId(id),
                        key: None,
                        kind,
                        props,
                    });
                    updates.push((NodeId(id), node));
                }
                Op::Props { id, node } => {
                    let id = NodeId(id);
                    if validate(&node).is_none()
                        || self.nodes.get(&id).is_none_or(|old| {
                            std::mem::discriminant(&old.kind) != std::mem::discriminant(&node.kind)
                        })
                    {
                        return false;
                    }
                    if let Widget::Text { text, .. } = &node.kind {
                        ops.push(TreeOp::SetText {
                            id,
                            text: text.clone(),
                        });
                    }
                    updates.push((id, node));
                }
            }
        }
        // Stage typed presentation data until the retained tree accepts the entire patch.
        if batch.mount {
            let mut tree = TreeStore::new(Limits {
                max_depth: 32,
                max_nodes: 32_768,
                max_string_bytes: 65_536,
                ..Default::default()
            });
            if tree.apply_ops(&ops).is_err()
                || !updates
                    .iter()
                    .any(|(id, n)| Some(*id) == tree.root() && matches!(n.kind, Widget::Sidebar))
            {
                return false;
            }
            self.tree = tree;
            self.generation = batch.generation;
            self.nodes.clear();
            self.ranges.clear();
        } else if self.tree.apply_ops(&ops).is_err() {
            return false;
        }
        for (id, node) in updates {
            if let Some(old) = self.nodes.get_mut(&id) {
                Tracked::set(old, node);
            } else {
                self.nodes.insert(id, Tracked::new(node));
            }
        }
        if structural {
            self.live.clear();
            self.search = false;
            self.nodes.retain(|id, _| self.tree.contains(*id));
            self.ranges.retain(|id, _| self.tree.contains(*id));
            for (&id, node) in &self.nodes {
                match node.kind {
                    Widget::SearchInput | Widget::Browser => {
                        self.search |= matches!(node.kind, Widget::SearchInput);
                        let mut next = Some(id);
                        while let Some(key) = next {
                            self.live.insert(key);
                            next = self.tree.parent_of(key);
                        }
                    }
                    Widget::ScrollView { .. } => {
                        self.ranges
                            .entry(id)
                            .or_insert_with(|| std::rc::Rc::new(Cell::new((0, 60))));
                    }
                    _ => {}
                }
            }
        }
        if self.search {
            self.finding = false;
        }
        true
    }
}

fn glyph(name: &str) -> Option<&'static rune::Icon> {
    Some(match name {
        "new" => &PEN,
        "chat" => &BUBBLE,
        "archive" => &ARCHIVE,
        "close" => &g::CLOSE,
        "folder" => &g::FOLDER,
        "search" => &g::SEARCH,
        "ember" => &EMBER,
        "terminal" => &TERMINAL,
        "branch" => &BRANCH,
        _ => return None,
    })
}

fn validate(node: &Component) -> Option<NodeKind> {
    let s = &node.style;
    if [s.width, s.grow, s.gap, s.px, s.pt, s.radius]
        .into_iter()
        .flatten()
        .any(|v| !(0.0..=4096.).contains(&v))
        || s.height.is_some_and(|v| !(0.0..=16_000_000.).contains(&v))
    {
        return None;
    }
    let size_ok = |size: &Option<f32>| size.is_none_or(|n| (1.0..=128.).contains(&n));
    Some(match &node.kind {
        Widget::Sidebar => NodeKind::Col,
        Widget::Box { direction: None } => NodeKind::Col,
        Widget::Box { direction: Some(d) } if d == "row" => NodeKind::Row,
        Widget::Box { direction: Some(d) } if d == "column" => NodeKind::Col,
        Widget::ScrollView { row_height }
            if row_height.is_none_or(|h| (16.0..=512.).contains(&h)) =>
        {
            NodeKind::Col
        }
        Widget::Text { size, weight, .. }
            if size_ok(size) && weight.is_none_or(|w| (1.0..=1000.).contains(&w)) =>
        {
            NodeKind::Text
        }
        Widget::Icon { icon, size, .. } if glyph(icon).is_some() && size_ok(size) => NodeKind::Box,
        Widget::SearchInput | Widget::Browser => NodeKind::Box,
        Widget::Pressable {
            command,
            target,
            label,
            ..
        } => {
            if matches!(
                command,
                Some(
                    Command::Select
                        | Command::Workspace
                        | Command::Retry
                        | Command::Details
                        | Command::Browse
                )
            ) && target.as_ref().is_none_or(|v| v.is_empty())
            {
                return None;
            }
            if *command != Some(Command::Select)
                && label.as_ref().is_none_or(|v| v.trim().is_empty())
            {
                return None;
            }
            NodeKind::Row
        }
        _ => return None,
    })
}

fn color(t: &Theme, tone: Tone) -> Color {
    match tone {
        Tone::Ink => t.ink,
        Tone::Muted => t.muted,
        Tone::Accent => t.accent,
        Tone::Raised => t.raised,
        Tone::Soft => t.soft,
        Tone::Rail => t.rail,
        Tone::Paper => t.paper,
        Tone::Line => t.line,
    }
}

fn styled(mut e: El, t: &Theme, s: &Style) -> El {
    if let Some(v) = s.height {
        e = e.h(v)
    }
    if let Some(v) = s.width {
        e = e.w(v)
    }
    if let Some(v) = s.grow {
        e = e.grow(v).min_w(0.).min_h(0.)
    }
    if let Some(v) = s.gap {
        e = e.gap(v)
    }
    if let Some(v) = s.px {
        e = e.px(v)
    }
    if let Some(v) = s.pt {
        e = e.pt(v)
    }
    if let Some(v) = s.radius {
        e = e.radius(v)
    }
    if let Some(v) = s.fill {
        e = e.fill(color(t, v))
    }
    if s.border {
        e = e.border(1., t.line)
    }
    if s.center {
        e = e.center_y()
    }
    e
}

fn search(w: &Window, t: &Theme) -> El {
    text_input(&w.search, TextStyle::new(13., 420.))
        .key("search")
        .label("Search chats")
        .grow(1.)
        .min_w(0.)
        .color(t.ink)
        .placeholder("Search chats", t.muted)
        .on_edit(|w: &mut Window| &mut w.search)
        .on_input_change(|w: &mut Window, _| w.sync_sidebar())
}

pub(super) fn render(w: &Window, t: &Theme, width: f32) -> El {
    let side = &w.sidebar;
    let mut rail = col()
        .key("sidebar")
        .h_full()
        .w(width)
        .fill(t.rail)
        .px(12.)
        .gap(4.)
        .child(row().h(50.).window_drag());
    if let Some(root) = side.tree.root() {
        // Cmd+F can dismiss the picker before the worker's commit arrives.
        if !side.search && !w.choosing && side.finding {
            rail = rail.child(row().h(34.).child(search(w, t)));
        }
        for &id in side.tree.children_of(root).unwrap_or_default() {
            rail = rail.child(cached(w, t, id, false));
        }
    } else {
        rail = rail.child(
            t.button("new", "New chat")
                .child(label("New chat", 13., 540., t.ink))
                .on_press(Window::new_chat),
        );
        if !w.choosing {
            rail = rail.child(row().h(34.).child(search(w, t)))
        }
    }
    rail
}

fn session_ref(target: &str) -> Option<SessionRef> {
    let (runtime, session) = target.rsplit_once('-')?;
    Some(SessionRef {
        runtime: runtime.parse().ok()?,
        session: session.parse().ok()?,
    })
}

fn title(side: &Sidebar, id: NodeId, target: Option<&str>, active: bool) -> String {
    let text = side
        .tree
        .props_of(id)
        .and_then(|p| p.text.as_deref())
        .unwrap_or_default();
    if !active
        && text == "Draft"
        && let Some(saved) = target
            .and_then(session_ref)
            .and_then(|id| side.draft_titles.get(&id))
    {
        return saved.to_string();
    }
    text.to_owned()
}

fn bound_title(side: &Sidebar, id: NodeId, target: &str, active: bool) -> Option<String> {
    if let Widget::Text {
        target: Some(key), ..
    } = &side.nodes.get(&id)?.kind
        && key == target
    {
        return Some(title(side, id, Some(target), active));
    }
    side.tree
        .children_of(id)?
        .iter()
        .find_map(|&child| bound_title(side, child, target, active))
}

fn dispatch(w: &mut Window, tx: &mut Tx, command: Command, target: &str) {
    match command {
        Command::New => w.new_chat(tx),
        Command::Clear => {
            w.search = TextEdit::new("");
            w.sync_sidebar();
            tx.focus("search", false);
        }
        Command::ArchiveFilter => {
            w.archived = !w.archived;
            w.sync_sidebar();
        }
        Command::Select => {
            let Some(id) = session_ref(target) else {
                return;
            };
            if w.chat.hosts.iter().any(|h| h.id == id.runtime && h.online)
                && w.chat.threads.iter().any(|c| c.id == id)
            {
                w.drawer = false;
                w.chat.select(id);
                tx.focus("input", false);
            }
        }
        Command::Workspace => {
            if w.choosing
                && let Some((host, workspace)) = target.split_once('/')
                && let Some(h) = w
                    .chat
                    .hosts
                    .iter()
                    .find(|h| h.online && h.id.to_string() == host)
                && let Some(ws) = h
                    .workspaces
                    .iter()
                    .find(|ws| ws.id.workspace.to_string() == workspace)
            {
                w.chat.create(ws.id)
            }
        }
        _ => {
            let Some((i, h)) = w
                .chat
                .hosts
                .iter()
                .enumerate()
                .find(|(_, h)| h.id.to_string() == target)
            else {
                return;
            };
            let runtime = h.id;
            match command {
                Command::Browse if w.choosing && h.online => {
                    if i == 0 {
                        w.local_folder(tx)
                    } else {
                        w.chat.browse(runtime, None)
                    }
                }
                Command::Retry if !h.online && h.error.is_some() => w.chat.retry(runtime),
                Command::Details if w.chat.stopped_owner(runtime) => {
                    if w.chat.selected.is_none_or(|id| id.runtime != runtime) {
                        w.chat.show_stopped_owner(runtime)
                    }
                    w.drawer = false;
                    w.details = true;
                }
                _ => {}
            }
        }
    }
}

fn visible_range(offset: f32, height: f32, pitch: f32) -> (usize, usize) {
    // Move in blocks. Keep at least one block above and below the viewport.
    let first = (offset / pitch).floor() as usize;
    let visible = (height / pitch).ceil() as usize + 1;
    ((first / 12).saturating_sub(1) * 12, (visible + 36).max(60))
}

fn cached(w: &Window, t: &Theme, id: NodeId, selected: bool) -> El {
    let side = &w.sidebar;
    let tree = &side.tree;
    let key = format!("sidebar-{}", id.0);
    let Some(node) = side.nodes.get(&id) else {
        return el();
    };
    let key = if let Widget::Pressable {
        command, target, ..
    } = &node.kind
    {
        let target = target.as_deref().unwrap_or_default();
        match command {
            Some(Command::New) => "new".into(),
            Some(Command::Clear) => "clear".into(),
            Some(Command::ArchiveFilter) => "archive-filter".into(),
            Some(Command::Select) => format!("session-{target}"),
            Some(Command::Workspace) => format!("workspace-{target}"),
            Some(Command::Details) => "local-stopped".into(),
            Some(Command::Retry) => format!("retry-{target}"),
            Some(Command::Browse) => format!("browse-{target}"),
            _ => key.clone(),
        }
    } else {
        key
    };
    let build = || {
        let mut active = selected;
        let mut result = match &node.kind {
            Widget::Box { direction } if direction.as_deref() == Some("row") => row(),
            Widget::Box { .. } => col(),
            Widget::Text {
                target,
                size,
                weight,
                color: tint,
                ..
            } => {
                let strong = active && target.is_some();
                label(
                    title(side, id, target.as_deref(), active),
                    size.unwrap_or(13.),
                    weight.unwrap_or(if strong { 540. } else { 420. }),
                    color(t, tint.unwrap_or(Tone::Muted)),
                )
                .truncate()
            }
            Widget::Icon {
                icon: name,
                size,
                color: tint,
            } => {
                let e = icon(glyph(name).unwrap(), size.unwrap_or(16.));
                if name == "ember" {
                    e
                } else {
                    e.color(color(
                        t,
                        tint.unwrap_or(if active { Tone::Ink } else { Tone::Muted }),
                    ))
                }
            }
            Widget::SearchInput => search(w, t),
            Widget::Browser => folder_list::<Window>(&w.chat, t),
            Widget::ScrollView { row_height } => {
                let mut list = col()
                    .key(key.clone())
                    .grow(1.)
                    .min_h(0.)
                    .scroll(ScrollSpec::default())
                    .gap(3.);
                if let Some(pitch) = *row_height
                    && let Some(sender) = side.sender.clone()
                {
                    let generation = side.generation;
                    let previous = side.ranges[&id].clone();
                    list = list.on_scroll_offset(move |at| {
                        let range = visible_range(at.offset[1], at.viewport[1], pitch);
                        if previous.replace(range) != range {
                            let _ = sender.send(Message::Range(generation, id.0, range.0, range.1));
                        }
                    });
                }
                list
            }
            Widget::Pressable {
                command,
                target,
                label,
                active: is_active,
                disabled,
            } => {
                active = *is_active;
                let target = target.clone().unwrap_or_default();
                let name = label
                    .clone()
                    .or_else(|| bound_title(side, id, &target, active))
                    .unwrap_or_else(|| "Select chat".into());
                let mut button = t
                    .button(key.clone(), name.clone())
                    .help_when_truncated(name);
                if *disabled {
                    button = button
                        .opacity(0.58)
                        .focusable(false)
                        .cursor(Cursor::Default)
                } else if let Some(action) = *command {
                    button = button.on_press(move |w: &mut Window, tx: &mut Tx| {
                        dispatch(w, tx, action, &target)
                    });
                } else {
                    let generation = side.generation;
                    button = button.on_press(move |w: &mut Window| {
                        if let Some(sender) = &w.sidebar.sender {
                            let _ = sender.send(Message::Click(generation, id.0));
                        }
                    });
                }
                button
            }
            Widget::Sidebar => return el(),
        };
        for &child in tree.children_of(id).unwrap_or_default() {
            result = result.child(cached(w, t, child, active));
        }
        styled(result, t, &node.style)
    };
    if side.live.contains(&id) {
        build()
    } else {
        rune::region_with(
            key.clone(),
            (
                side.generation,
                id.0,
                tree.subtree_version(id),
                Tracked::version(node),
                t.dark,
                selected,
            ),
            build,
        )
    }
}

#[cfg(test)]
#[path = "sidebar_tests.rs"]
mod tests;
