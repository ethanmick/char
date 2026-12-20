//! Adapter from the component vocabulary to Rune. TreeStore owns topology,
//! patch rollback and subtree versions. Window owns live editors and commands.
use super::*;
use crate::shared::*;
use char_api::client::SessionRef;
use char_ui_runtime::{Batch, Command, Component, Kind as Widget, Message, Op, Style, Tone};
use rune::{Color, Cursor, El, ScrollSpec, TextStyle, Tracked, col, el, icon, row, text_input};
use rune_embed::{Limits, NodeId, NodeKind, NodeProps, TreeOp, TreeStore};
use rune_kit_core::glyphs as g;
use std::{
    collections::{HashMap, HashSet},
    sync::mpsc::Sender,
};

#[derive(Default)]
pub(super) struct View {
    pub(super) follows_selection: bool,
    pub(super) has_histories: Cell<bool>,
    pub(super) name: &'static str,
    pub(super) previous: std::cell::RefCell<serde_json::Value>,
    sender: Option<Sender<Message>>,
    projection: char_chat::sidebar::Projection,
    catalog: Option<Sender<Message>>,
    tree: TreeStore,
    fields: HashMap<NodeId, TextEdit>,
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
    pub(super) generation: u64,
}

pub(super) type Sidebar = View;
impl View {
    pub(super) fn start(
        name: &'static str,
        default: &'static str,
        path: Option<std::path::PathBuf>,
        handle: rune::AppHandle<Window>,
    ) -> Self {
        let sender = char_ui_runtime::start(name, default, path, move |update| {
            handle.update(move |w, _| match update {
                Ok(mut batch) => {
                    let mount = batch.mount;
                    let keys = std::mem::take(&mut batch.shortcuts);
                    let ack = batch.accepted.clone();
                    let view = if name == "Sidebar" {
                        &mut w.sidebar
                    } else {
                        w.regions.get_mut(name).unwrap()
                    };
                    let was_following = view.follows_selection;
                    let ok = view.apply(batch);
                    let follows = view.follows_selection;
                    if ok
                        && (follows != was_following
                            || (mount && name != "Sidebar" && !w.panes.is_empty()))
                    {
                        w.projected_items.set(None);
                        w.projected.set(None);
                    }
                    if ok {
                        if mount && char_ui_runtime::workspace_root(name) {
                            w.menu_shortcuts = keys;
                        }
                        if mount
                            && w.chat.global.as_ref().is_some_and(|e| {
                                e.site == "desktop.view"
                                    && e.condition.starts_with(&format!("{name}.tsx:"))
                            })
                        {
                            w.chat.global = None;
                            w.details = false;
                        }
                        if name != "Sidebar" {
                            w.refresh_panes();
                        }
                    }
                    let _ = ack.send(ok);
                }
                Err(condition) => {
                    w.details = false;
                    let mut error = Failure::new(
                        "desktop.view",
                        "Couldn’t load this change. Fix the view or restore its default.",
                        format!("{name}.tsx: {condition}"),
                    );
                    error.message = format!(
                        "Couldn’t update the {}. Check your changes or restore the default.",
                        name.to_lowercase()
                    );
                    w.chat.global = Some(error);
                }
            });
        });
        Self {
            name,
            sender: Some(sender),
            ..Default::default()
        }
    }
    pub(super) fn update(&self, delta: serde_json::Value) {
        if let Some(tx) = &self.sender {
            let _ = tx.send(Message::Update(delta));
        }
    }
    // Read the actual workspace order so moving Sidebar in Chat.tsx also
    // moves the divider, drawer and toggle, without scripting window chrome.
    pub(super) fn sidebar_on_right(&self) -> Option<bool> {
        let (id, _) = self
            .widgets()
            .find(|(_, kind)| matches!(kind,Widget::Mount{name,..} if name=="Sidebar"))?;
        let parent = self.tree.parent_of(id)?;
        Some(self.tree.children_of(parent)?.first() != Some(&id))
    }
    pub(super) fn widgets(&self) -> impl Iterator<Item = (NodeId, &Widget)> {
        self.nodes.iter().map(|(id, n)| (*id, &n.kind))
    }
    pub(super) fn connect_catalog(&mut self, target: &View) {
        self.catalog = target.sender.clone();
    }
    pub fn sync(
        &mut self,
        chat: &Chat,
        query: &str,
        choosing: bool,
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
                .update(chat, query, choosing, catalog, changed)
        {
            if let Some(other) = &self.catalog {
                let mut changes = serde_json::Map::new();
                for key in ["upsert", "order", "selected", "hosts"] {
                    if let Some(v) = data.get(key) {
                        changes.insert(key.into(), v.clone());
                    }
                }
                if !changes.is_empty() {
                    let _ = other.send(Message::Update(serde_json::Value::Object(changes)));
                }
            }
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
            if let Op::Create { node, .. } | Op::Props { node, .. } = &op
                && matches!(node.kind, Widget::Mount { .. })
                && !char_ui_runtime::workspace_root(self.name)
            {
                return false;
            }
            match op {
                Op::Store { .. } => return false,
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
                || !updates.iter().any(|(id, n)| {
                    Some(*id) == tree.root()
                        && if self.name.is_empty() || self.name == "Sidebar" {
                            matches!(n.kind, Widget::Sidebar)
                        } else {
                            matches!(n.kind, Widget::Region)
                        }
                })
            {
                return false;
            }
            self.tree = tree;
            self.generation = batch.generation;
            self.nodes.clear();
            self.fields.clear();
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
            self.fields.retain(|id, _| self.tree.contains(*id));
            self.search = false;
            self.nodes.retain(|id, _| self.tree.contains(*id));
            self.ranges.retain(|id, _| self.tree.contains(*id));
            for (&id, node) in &self.nodes {
                if let Widget::TextInput { initial, .. } = &node.kind {
                    self.fields
                        .entry(id)
                        .or_insert_with(|| TextEdit::new(initial.clone().unwrap_or_default()));
                }
                match node.kind {
                    Widget::TextInput { .. }
                    | Widget::SearchInput
                    | Widget::Browser
                    | Widget::Mount { .. }
                    | Widget::Editor { .. }
                    | Widget::Conversation { .. }
                    | Widget::Protection => {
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
        if self.name != "Sidebar" {
            self.follows_selection = self
                .nodes
                .values()
                .any(|n| matches!(n.kind, Widget::Conversation { session: None, .. }));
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
        "send" => &SEND,
        "down" => &g::CHEVRON_DOWN,
        "right" => &g::CHEVRON_RIGHT,
        "copy" => &g::COPY,
        "check" => &g::CHECK,
        "sidebar" => &SIDE,
        _ => return None,
    })
}

fn validate(node: &Component) -> Option<NodeKind> {
    let s = &node.style;
    if [
        s.width,
        s.grow,
        s.gap,
        s.px,
        s.pt,
        s.radius,
        s.py,
        s.pb,
        s.max_width,
    ]
    .into_iter()
    .flatten()
    .any(|v| !(0.0..=4096.).contains(&v))
        || s.height.is_some_and(|v| !(0.0..=16_000_000.).contains(&v))
    {
        return None;
    }
    let size_ok = |size: &Option<f32>| size.is_none_or(|n| (1.0..=128.).contains(&n));
    Some(match &node.kind {
        Widget::Sidebar | Widget::Region => NodeKind::Col,
        Widget::Mount { name, .. }
            if !char_ui_runtime::workspace_root(name)
                && char_ui_runtime::REGIONS.iter().any(|(n, _)| n == name) =>
        {
            NodeKind::Box
        }
        Widget::Editor { .. }
        | Widget::Conversation { .. }
        | Widget::Protection
        | Widget::Spinner
        | Widget::Markdown { .. } => NodeKind::Box,
        Widget::Menu {
            label,
            options,
            command,
            ..
        } if !label.is_empty()
            && !options.is_empty()
            && matches!(command, None | Some(Command::Configure | Command::Harness)) =>
        {
            NodeKind::Row
        }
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
        Widget::TextInput { label, .. } if !label.trim().is_empty() => NodeKind::Box,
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
    if s.full {
        e = e.w_full();
    }
    if s.fill_height {
        e = e.h_full();
    }
    if s.wrap {
        e = e.flex_wrap();
    }
    if s.drag {
        e = e.window_drag();
    }
    if s.align {
        e = e.center();
    }
    if s.justify {
        e = e.justify_center();
    }
    if s.multiline {
        e = e.wrap_anywhere();
    }
    if s.selectable {
        e = e.selectable(true);
    }
    if let Some(v) = s.max_width {
        e = e.max_w(v);
    }
    if let Some(v) = s.py {
        e = e.py(v);
    }
    if let Some(v) = s.pb {
        e = e.pb(v);
    }
    if let Some(v) = &s.help {
        e = e.help(v.clone());
    }
    if s.shadow {
        e = e
            .border(1., Color::srgb(if t.dark { 0x4b4a46 } else { 0xd9d7d1 }))
            .shadow(4., 16., Color::srgb(0x171510).alpha(0.065));
    }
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
        .on_input_press(|w: &mut Window, _, _| {
            w.preserve_search();
            false
        })
        .on_focus_change(|w: &mut Window, gained, _| {
            if gained {
                w.last_editor = None;
            }
        })
        .on_edit(|w: &mut Window| &mut w.search)
        .on_input_change(|w: &mut Window, _| {
            w.preserve_search();
            w.sync_sidebar();
        })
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
            rail = rail.child(cached(w, t, side, id, false, width));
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

pub(super) fn session_ref(target: &str) -> Option<SessionRef> {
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

pub(super) fn dispatch(w: &mut Window, tx: &mut Tx, command: Command, target: &str) {
    let thread = w.chat.current();
    let online = w.chat.online();
    let busy = thread.is_some_and(|c| c.busy());
    let archived = thread.is_some_and(|c| c.session.setup.archived);
    w.view_revision.set(w.view_revision.get() + 1);
    match command {
        Command::Send if !target.is_empty() => w.submit_bound(&format!("input-{target}"), tx),
        Command::Stop if !target.is_empty() => {
            if let Some(p) = w.pane_mut(&format!("input-{target}"))
                && p.chat.online()
                && p.chat.current().is_some_and(|c| c.busy())
            {
                p.chat.stop();
            }
        }
        Command::Send if w.chat.can_send() => w.send(tx),
        Command::Stop if busy && online => w.chat.stop(),
        Command::Archive if online && !busy && !archived && !w.chat.items.is_empty() => {
            w.chat.archive()
        }
        Command::Restore if online && archived => w.chat.restore(),
        Command::Folder if !w.customizing => w.folder(tx),
        Command::Toggle => w.toggle(tx),
        Command::Find => {
            w.preserve_search();
            w.sidebar.finding |= w.choosing;
            w.choosing = false;
            w.hidden = false;
            w.drawer = w.narrow.get();
            w.sync_sidebar();
            tx.focus("search", false);
        }
        Command::CopyPath => {
            if let Some(c) = thread
                && c.session.setup.origin.is_some()
                && let Some(path) = &c.session.workspace
            {
                tx.copy(path.display().to_string());
                w.copied_path = true;
            }
        }
        Command::Harness if online && !archived => {
            if target == "settings" && w.chat.local_session() && w.chat.supports(char_freehand::ID)
            {
                w.open_settings();
            } else if target == "usage" && w.chat.local_session() {
                if let Err(e) = char_freehand::auth::open_url("https://chatgpt.com/settings/usage")
                {
                    w.warn(e)
                }
            } else if !busy {
                w.chat.choose_harness(target)
            }
        }
        Command::Configure if online && !busy && !archived => {
            if let Some(p) = &w.chat.worktree
                && (p.local == target
                    || p.current == target
                    || p.branches.iter().any(|(id, _)| id == target))
            {
                w.chat.configure(target.into());
            }
        }
        Command::Prompt
            if online
                && !archived
                && w.chat.current().is_some_and(|c| c.available)
                && !w.chat.conflict() =>
        {
            let input = format!("{}{}", w.input.text.as_str(), target);
            w.input = TextEdit::new(input.clone());
            w.chat.edit(input);
            w.sync_sidebar();
            tx.focus("input", false);
        }
        Command::New => w.new_chat(tx),
        Command::Clear => {
            w.search = TextEdit::new("");
            w.sync_sidebar();
            tx.focus("search", false);
        }
        Command::Select => {
            let Some(id) = session_ref(target) else {
                return;
            };
            if w.chat.hosts.iter().any(|h| h.id == id.runtime && h.online)
                && w.chat
                    .threads
                    .iter()
                    .any(|c| c.id == id && !c.session.setup.archived)
            {
                w.drawer = false;
                w.find_on_open = false;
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

pub(super) fn mount(w: &Window, t: &Theme, name: &str, width: f32, mut parent: El) -> El {
    let Some(side) = w.regions.get(name) else {
        return parent;
    };
    if let Some(root) = side.tree.root() {
        for &id in side.tree.children_of(root).unwrap_or_default() {
            parent = parent.child(cached(w, t, side, id, false, width));
        }
    }
    parent
}
fn cached(w: &Window, t: &Theme, side: &View, id: NodeId, selected: bool, width: f32) -> El {
    let tree = &side.tree;
    let key = format!("{}-{}", side.name, id.0);
    let Some(node) = side.nodes.get(&id) else {
        return el();
    };
    let key = if let Some(control) = &node.style.control {
        control.clone()
    } else if let Widget::Pressable {
        command, target, ..
    } = &node.kind
    {
        let target = target.as_deref().unwrap_or_default();
        match command {
            Some(Command::New) => "new".into(),
            Some(Command::Clear) => "clear".into(),
            Some(Command::Select) => format!("session-{target}-{}", id.0),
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
                let text = label(
                    title(side, id, target.as_deref(), active),
                    size.unwrap_or(13.),
                    weight.unwrap_or(if strong { 540. } else { 420. }),
                    color(t, tint.unwrap_or(Tone::Muted)),
                );
                if node.style.multiline {
                    text
                } else {
                    text.truncate()
                }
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
            Widget::TextInput {
                label, placeholder, ..
            } => {
                let region = side.name;
                let generation = side.generation;
                text_input(&side.fields[&id], TextStyle::new(14., 400.))
                    .key(key.clone())
                    .label(label.clone())
                    .color(t.ink)
                    .placeholder(placeholder.clone().unwrap_or_default(), t.muted)
                    .on_focus_change(|w: &mut Window, gained, _| {
                        if gained {
                            w.last_editor = None;
                        }
                    })
                    .on_edit_opt(move |w: &mut Window| {
                        let view = if region == "Sidebar" {
                            &mut w.sidebar
                        } else {
                            w.regions.get_mut(region)?
                        };
                        if view.generation == generation {
                            view.fields.get_mut(&id)
                        } else {
                            None
                        }
                    })
                    .on_input_change(move |w: &mut Window, _| {
                        let view = if region == "Sidebar" {
                            &w.sidebar
                        } else {
                            &w.regions[region]
                        };
                        if let Some(sender) = &view.sender
                            && let Some(input) = view.fields.get(&id)
                        {
                            let _ = sender.send(Message::Choose(
                                generation,
                                id.0,
                                input.text.to_string(),
                            ));
                        }
                    })
            }
            Widget::Editor {
                session: Some(session),
                label,
                placeholder,
            } => view::bound_editor(
                w,
                t,
                session,
                placeholder.as_deref().unwrap_or("Ask anything…"),
                label.as_deref().unwrap_or("Message"),
            ),
            Widget::Editor { .. } if !view::editable(w) => return el(),
            Widget::Editor {
                placeholder, label, ..
            } => view::editor(
                w,
                t,
                placeholder.as_deref().unwrap_or("Ask anything…"),
                label.as_deref().unwrap_or("Message"),
            ),
            Widget::Protection => {
                w.visible.borrow_mut().insert("protection".into());
                notice::<Window>(&w.chat, w.details, t)
            }
            Widget::Spinner => rune_kit_core::Spinner::new()
                .size(15.)
                .color(t.accent)
                .build(&rune_kit_core::Kit::neutral(t.dark)),
            Widget::Markdown { source } => rune_kit_core::Markdown::new(source)
                .selectable(true)
                .wrap_anywhere(true)
                .build(&rune_kit_core::Kit::neutral(t.dark)),
            Widget::Conversation {
                presentation,
                session,
                ..
            } => {
                let pane = if session.is_some() {
                    w.pane(&format!("{}-{}", side.name, id.0))
                } else {
                    Some(w)
                };
                let Some(pane) = pane else { return el() };
                if pane.chat.loading() {
                    return label("Loading…", 13., 480., t.muted);
                }
                if !pane.pane_id.is_empty()
                    && let Some(err) = pane.chat.error()
                {
                    let scope = pane.pane_id.clone();
                    let visible = pane.details;
                    return scoped_failure(
                        Some(err),
                        visible,
                        t,
                        move |w: &mut Window, _| w.set_scoped_details(&scope, !visible),
                        None,
                        &pane.pane_id,
                    );
                }
                return crate::conversation::render(
                    pane,
                    t,
                    presentation,
                    (side.generation, id.0, Tracked::version(node)),
                );
            }
            Widget::Mount { name, .. } => return view::region(w, t, name, width),
            Widget::Menu {
                editor,
                label,
                value,
                options,
                command,
            } => {
                let menu = rune::PopupMenu::picker(options.clone(), value);
                let action = *command;
                let sender = side.sender.clone();
                let generation = side.generation;
                let region = side.name;
                let anchor = key.clone();
                let scope = editor
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .map(|id| format!("input-{id}"))
                    .unwrap_or_default();
                let focus = editor.as_ref().map(|_| {
                    if scope.is_empty() {
                        "input".to_owned()
                    } else {
                        scope.clone()
                    }
                });
                let binding = w.pane(&scope).map(|p| (p.observer_epoch, p.binding()));
                t.button(key.clone(), label.clone())
                    .on_press(move |_: &mut Window, tx: &mut Tx| {
                        let sender = sender.clone();
                        let scope = scope.clone();
                        let focus = focus.clone();
                        tx.popup_menu(
                            menu.clone(),
                            anchor.clone(),
                            move |w: &mut Window, picked, tx| {
                                if !w.valid(region, generation) {
                                    return;
                                }
                                let Some(pane) = w.pane_mut(&scope) else {
                                    return;
                                };
                                if (focus.is_some() || action.is_some())
                                    && binding != Some((pane.observer_epoch, pane.binding()))
                                {
                                    return;
                                }
                                if let Some(key) = &focus {
                                    tx.focus(key.clone(), false);
                                }
                                if let Some(value) = picked {
                                    if let Some(cmd) = action {
                                        dispatch(pane, tx, cmd, value)
                                    } else if let Some(sender) = &sender {
                                        let _ = sender.send(Message::Choose(
                                            generation,
                                            id.0,
                                            value.into(),
                                        ));
                                    }
                                }
                            },
                        )
                    })
            }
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
                if *command == Some(Command::Stop) && !disabled {
                    w.visible.borrow_mut().insert(
                        target
                            .as_ref()
                            .map_or_else(|| "stop".into(), |s| format!("stop-{s}")),
                    );
                }
                let target = target.clone().unwrap_or_default();
                let name = label
                    .clone()
                    .or_else(|| bound_title(side, id, &target, active))
                    .unwrap_or_else(|| "Select chat".into());
                let mut button = t
                    .button(key.clone(), name.clone())
                    .help_when_truncated(name);
                if matches!(command, Some(Command::Folder | Command::CopyPath)) {
                    let help = if *command == Some(Command::Folder) {
                        format!("{} · New chat in folder  ⌘O", w.chat.folder.display())
                    } else {
                        w.chat
                            .current()
                            .and_then(|c| c.session.workspace.as_ref())
                            .map_or_else(
                                || "Copy path".into(),
                                |p| format!("{} · Copy path", p.display()),
                            )
                    };
                    button = button.help(help);
                }
                if *disabled {
                    button = button
                        .opacity(0.58)
                        .focusable(false)
                        .cursor(Cursor::Default)
                } else if let Some(action) = *command {
                    let generation = side.generation;
                    let region = side.name;
                    let pane =
                        if !target.is_empty() && matches!(action, Command::Send | Command::Stop) {
                            format!("input-{target}")
                        } else {
                            String::new()
                        };
                    let binding = w.pane(&pane).and_then(Window::binding);
                    button = button.on_press(move |w: &mut Window, tx: &mut Tx| {
                        if w.valid(region, generation)
                            && (region == "Sidebar"
                                || binding == w.pane(&pane).and_then(Window::binding))
                        {
                            dispatch(w, tx, action, &target)
                        }
                    });
                } else {
                    let generation = side.generation;
                    let sender = side.sender.clone();
                    button = button.on_press(move |_: &mut Window| {
                        if let Some(sender) = &sender {
                            let _ = sender.send(Message::Click(generation, id.0));
                        }
                    });
                }
                button
            }
            Widget::Region | Widget::Sidebar => return el(),
        };
        for &child in tree.children_of(id).unwrap_or_default() {
            if let Some(Widget::Mount { name, .. }) = side.nodes.get(&child).map(|n| &n.kind)
                && char_ui_runtime::workspace_root(side.name)
                && name != "Sidebar"
            {
                result = view::attach(w, t, name, width, result);
            } else {
                result = result.child(cached(w, t, side, child, active, width));
            }
        }
        if node.style.control.is_some() {
            result = result.key(key.clone());
        }
        styled(result, t, &node.style)
    };
    if side.name != "Sidebar" || side.live.contains(&id) {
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
