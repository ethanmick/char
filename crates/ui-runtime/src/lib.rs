//! The desktop host owns the live view. A replacement cannot displace it
//! until its first commit passes native validation.
pub mod manage;
pub mod registry;
mod worker;
pub use worker::{NOTICES, main as worker_main};

use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use worker::Worker;

pub const DEFAULT: &str = include_str!("../../../plugins/workspaces/chat/src/Sidebar.tsx");
pub fn workspace_root(name: &str) -> bool {
    matches!(name, "Chat" | "Customize")
}

pub const REGIONS: &[(&str, &str)] = &[
    ("Sidebar", DEFAULT),
    (
        "Customize",
        include_str!("../../../plugins/workspaces/chat/src/Customize.tsx"),
    ),
    (
        "Chat",
        include_str!("../../../plugins/workspaces/chat/src/Chat.tsx"),
    ),
    (
        "Composer",
        include_str!("../../../plugins/workspaces/chat/src/Composer.tsx"),
    ),
    (
        "Notices",
        include_str!("../../../plugins/workspaces/chat/src/Notices.tsx"),
    ),
    (
        "Header",
        include_str!("../../../plugins/workspaces/chat/src/Header.tsx"),
    ),
    (
        "Welcome",
        include_str!("../../../plugins/workspaces/chat/src/Welcome.tsx"),
    ),
    (
        "Conversation",
        include_str!("../../../plugins/workspaces/chat/src/Conversation.tsx"),
    ),
];
pub const TYPES: &str = concat!(
    include_str!("../../../packages/ui/ui.d.ts"),
    "\n",
    include_str!("../../../packages/ui/workspace.d.ts"),
    "\n",
    include_str!("../../../packages/ui/conversation.d.ts")
);
pub const GROUPED: &str = include_str!("../../../packages/ui/Grouped.tsx");

#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
pub enum Op {
    Store {
        changes: Value,
    },
    Create {
        id: u32,
        #[serde(flatten)]
        node: Component,
    },
    Props {
        id: u32,
        #[serde(flatten)]
        node: Component,
    },
    Text {
        id: u32,
        text: String,
    },
    Insert {
        parent: u32,
        id: u32,
        index: Option<usize>,
    },
    Move {
        parent: u32,
        id: u32,
        index: usize,
    },
    Remove {
        id: u32,
    },
}
#[derive(Debug, Deserialize, PartialEq)]
pub struct Component {
    #[serde(flatten)]
    pub kind: Kind,
    #[serde(flatten)]
    pub style: Style,
}

#[derive(Debug, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct Style {
    pub height: Option<f32>,
    pub width: Option<f32>,
    pub grow: Option<f32>,
    pub gap: Option<f32>,
    pub px: Option<f32>,
    pub pt: Option<f32>,
    pub radius: Option<f32>,
    pub fill: Option<Tone>,
    pub border: bool,
    pub center: bool,
    pub pb: Option<f32>,
    pub py: Option<f32>,
    pub full: bool,
    #[serde(rename = "fillHeight")]
    pub fill_height: bool,
    #[serde(rename = "maxWidth")]
    pub max_width: Option<f32>,
    pub wrap: bool,
    pub drag: bool,
    pub align: bool,
    pub justify: bool,
    pub shadow: bool,
    pub help: Option<String>,
    pub control: Option<String>,
    pub multiline: bool,
    pub selectable: bool,
}

#[derive(Debug, Deserialize, PartialEq, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum Tone {
    Ink,
    Muted,
    Accent,
    Raised,
    Soft,
    Rail,
    Paper,
    Line,
}

#[derive(Debug, Deserialize, PartialEq, Clone, Copy)]
#[serde(rename_all = "kebab-case")]
pub enum Command {
    New,
    Clear,
    ArchiveFilter,
    Select,
    Retry,
    Details,
    Workspace,
    Browse,
    Send,
    Stop,
    Archive,
    Restore,
    Folder,
    Toggle,
    Find,
    CopyPath,
    Configure,
    Prompt,
}

#[derive(Debug, Deserialize, PartialEq)]
#[serde(tag = "type")]
pub enum Kind {
    Sidebar,
    Region,
    Mount {
        name: String,
        session: Option<String>,
    },
    Editor {
        session: Option<String>,
        placeholder: Option<String>,
        label: Option<String>,
    },
    Conversation {
        placement: String,
        presentation: Value,
        session: Option<String>,
    },
    Spinner,
    Protection,
    Markdown {
        source: String,
    },
    Menu {
        editor: Option<String>,
        label: String,
        value: String,
        options: Vec<(String, String)>,
        command: Option<Command>,
    },
    Box {
        direction: Option<String>,
    },
    ScrollView {
        #[serde(rename = "rowHeight")]
        row_height: Option<f32>,
    },
    SearchInput,
    TextInput {
        label: String,
        placeholder: Option<String>,
        initial: Option<String>,
    },
    Browser,
    Pressable {
        command: Option<Command>,
        target: Option<String>,
        label: Option<String>,
        active: bool,
        disabled: bool,
    },
    Text {
        text: String,
        target: Option<String>,
        size: Option<f32>,
        weight: Option<f32>,
        color: Option<Tone>,
    },
    Icon {
        icon: String,
        size: Option<f32>,
        color: Option<Tone>,
    },
}

pub struct Batch {
    pub shortcuts: Vec<registry::Shortcut>,
    pub generation: u64,
    pub mount: bool,
    pub ops: Vec<Op>,
    pub accepted: mpsc::Sender<bool>,
}

pub enum Message {
    Update(Value),
    Click(u64, u32),
    Choose(u64, u32, String),
    Range(u64, u32, usize, usize),
}

#[derive(Default)]
struct Model {
    sessions: HashMap<String, Value>,
    fields: serde_json::Map<String, Value>,
}
impl Model {
    fn merge(&mut self, delta: &Value) {
        for (field, v) in delta.as_object().unwrap() {
            if field == "upsert" {
                for s in v.as_array().unwrap() {
                    self.sessions
                        .insert(s["id"].as_str().unwrap().into(), s.clone());
                }
            } else {
                self.fields.insert(field.clone(), v.clone());
            }
        }
        if let Some(order) = delta["order"].as_array() {
            let mut old = std::mem::take(&mut self.sessions);
            for id in order.iter().filter_map(Value::as_str) {
                if let Some(row) = old.remove(id) {
                    self.sessions.insert(id.into(), row);
                }
            }
        }
    }
    fn snapshot(&self) -> Value {
        let mut fields = self.fields.clone();
        fields.insert(
            "upsert".into(),
            Value::Array(self.sessions.values().cloned().collect()),
        );
        Value::Object(fields)
    }
}

type Publish = dyn Fn(Result<Batch, &'static str>) + Send;
fn commit(
    worker: &mut Worker,
    generation: u64,
    mount: bool,
    data: &Value,
    publish: &Publish,
    path: Option<&Path>,
    region: &str,
) -> Result<(), &'static str> {
    let mut ops = worker.step(data)?;
    for op in &ops {
        if let Op::Store { changes } = op {
            if mount {
                return Err("Save preferences: updates during mount are not allowed");
            }
            registry::save(path, changes)?;
        }
    }
    ops.retain(|op| !matches!(op, Op::Store { .. }));
    if (region == "Sidebar" && std::env::var_os("CHAR_SIDEBAR_TRACE").is_some())
        || std::env::var_os("CHAR_UI_TRACE").is_some()
    {
        eprintln!(
            "{region} generation={generation} mount={mount} fields={} operations={}",
            data.as_object()
                .unwrap()
                .keys()
                .cloned()
                .collect::<Vec<_>>()
                .join(","),
            ops.len()
        );
    }
    if !mount && ops.is_empty() {
        return Ok(());
    }
    let (accepted, ack) = mpsc::channel();
    publish(Ok(Batch {
        shortcuts: if mount && workspace_root(region) {
            registry::shortcuts(path).unwrap_or_default()
        } else {
            vec![]
        },
        generation,
        mount,
        ops,
        accepted,
    }));
    if ack.recv() != Ok(true) {
        return Err("apply view patch: invalid native tree");
    }
    Ok(())
}

pub fn start(
    region: &'static str,
    default: &'static str,
    path: Option<PathBuf>,
    publish: impl Fn(Result<Batch, &'static str>) + Send + 'static,
) -> mpsc::Sender<Message> {
    let (send, rx) = mpsc::channel();
    thread::spawn(move || {
        let Ok(Message::Update(first)) = rx.recv() else {
            return;
        };
        let mut model = Model::default();
        model.merge(&first);
        // The workspace receives both the navigation catalog and the initial
        // window projection. Give the first render both even on a cold start.
        while workspace_root(region) && !model.fields.contains_key("session") {
            let Ok(Message::Update(next)) = rx.recv() else {
                return;
            };
            model.merge(&next);
        }
        let root = if region == "Sidebar" {
            "Sidebar"
        } else {
            "Region"
        };
        let fallback =
            || registry::load(None, region, default).and_then(|src| Worker::new(&src, root));
        let snapshot = |model: &Model| {
            let mut data = model.snapshot();
            data["preferences"] = registry::preferences(path.as_deref());
            data
        };
        let mut live = None;
        let mut generation = 0;
        let mut previous = None;
        let mut next_check = Instant::now();
        let mut preference_stamp = registry::stamp(path.as_deref());
        let mut pending = None;
        loop {
            let mut store_update = None;
            if Instant::now() >= next_check {
                // Other mounted regions and other Char clients share a profile.
                // Do not reload views or reset component-local state on a write.
                let stamp = registry::stamp(path.as_deref());
                if stamp != preference_stamp {
                    preference_stamp = stamp;
                    store_update = Some(Message::Update(json!({
                        "preferences":registry::preferences(path.as_deref())
                    })));
                }
                next_check = Instant::now() + Duration::from_millis(250);
                let source = registry::load(path.as_deref(), region, default);
                if previous.as_ref() != Some(&source) || live.is_none() {
                    previous = Some(source.clone());
                    let candidate = source.as_ref().map(String::as_str).map_err(|e| *e);
                    match candidate.and_then(|source| {
                        let mut worker = Worker::new(source, root)?;
                        commit(
                            &mut worker,
                            generation + 1,
                            true,
                            &snapshot(&model),
                            &publish,
                            path.as_deref(),
                            region,
                        )?;
                        Ok(worker)
                    }) {
                        Ok(worker) => {
                            generation += 1;
                            live = Some(worker);
                        }
                        Err(e) => {
                            if live.is_none() {
                                let fallback = fallback().and_then(|mut w| {
                                    commit(
                                        &mut w,
                                        generation + 1,
                                        true,
                                        &snapshot(&model),
                                        &publish,
                                        path.as_deref(),
                                        region,
                                    )?;
                                    Ok(w)
                                });
                                if let Ok(worker) = fallback {
                                    generation += 1;
                                    live = Some(worker);
                                } else {
                                    publish(Err("start bundled view: worker unavailable"));
                                    return;
                                }
                            }
                            publish(Err(e));
                        }
                    }
                }
            }
            let message = store_update
                .or_else(|| pending.take())
                .map(Ok)
                .unwrap_or_else(|| {
                    rx.recv_timeout(next_check.saturating_duration_since(Instant::now()))
                });
            let delta = match message {
                Ok(Message::Update(data)) => {
                    model.merge(&data);
                    data
                }
                Ok(Message::Choose(g, id, value)) if g == generation => {
                    json!({"click":{"id":id,"value":value}})
                }
                Ok(Message::Click(g, id)) if g == generation => json!({"click":id}),
                Ok(Message::Range(g, id, mut start, mut count)) if g == generation => {
                    // Skip superseded scroll positions without reordering a click, a model
                    // change or another viewport's request.
                    while let Ok(next) = rx.try_recv() {
                        match next {
                            Message::Range(other, view, s, c) if (other, view) == (g, id) => {
                                start = s;
                                count = c;
                            }
                            other => {
                                pending = Some(other);
                                break;
                            }
                        }
                    }
                    json!({"range":{"id":id,"start":start,"count":count}})
                }
                Ok(Message::Click(..) | Message::Choose(..) | Message::Range(..))
                | Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            };
            if let Some(worker) = &mut live
                && let Err(e) = commit(
                    worker,
                    generation,
                    false,
                    &delta,
                    &publish,
                    path.as_deref(),
                    region,
                )
            {
                drop(live.take());
                // A failed callback may have mutated local hook state. Recover from the
                // bundled source and wait for another edit before trying the override.
                match fallback().and_then(|mut w| {
                    commit(
                        &mut w,
                        generation + 1,
                        true,
                        &snapshot(&model),
                        &publish,
                        path.as_deref(),
                        region,
                    )?;
                    Ok(w)
                }) {
                    Ok(worker) => {
                        generation += 1;
                        live = Some(worker);
                        publish(Err(e));
                    }
                    Err(e) => {
                        publish(Err(e));
                        break;
                    }
                }
            }
        }
    });
    send
}

/// Retain the original developer commands for existing profiles and scripts.
pub use manage::sidebar as manage;
