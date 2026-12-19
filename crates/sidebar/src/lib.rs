//! The desktop host owns the live view. A replacement cannot displace it
//! until its first commit passes native validation.
mod worker;
pub use worker::{NOTICES, main as worker_main};

use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use worker::Worker;

pub const DEFAULT: &str = include_str!("../../../plugins/workspaces/chat/src/Sidebar.tsx");
pub const TYPES: &str = include_str!("../../../packages/ui/ui.d.ts");
pub const GROUPED: &str = include_str!("../../../packages/ui/Grouped.tsx");

#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
pub enum Op {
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
}

#[derive(Debug, Deserialize, PartialEq)]
#[serde(tag = "type")]
pub enum Kind {
    Sidebar,
    Box {
        direction: Option<String>,
    },
    ScrollView {
        #[serde(rename = "rowHeight")]
        row_height: Option<f32>,
    },
    SearchInput,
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
    pub generation: u64,
    pub mount: bool,
    pub ops: Vec<Op>,
    pub accepted: mpsc::Sender<bool>,
}

pub enum Message {
    Update(Value),
    Click(u64, u32),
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
) -> Result<(), &'static str> {
    let ops = worker.step(data)?;
    if std::env::var_os("CHAR_SIDEBAR_TRACE").is_some() {
        eprintln!(
            "sidebar generation={generation} mount={mount} fields={} operations={}",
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
        generation,
        mount,
        ops,
        accepted,
    }));
    if ack.recv() != Ok(true) {
        return Err("apply sidebar patch: invalid native tree");
    }
    Ok(())
}

fn read(path: &Path) -> Result<Option<String>, &'static str> {
    match fs::metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Ok(m) if m.is_file() && m.len() <= 512 * 1024 => fs::read_to_string(path)
            .map(Some)
            .map_err(|_| "read Sidebar.tsx: invalid UTF-8 or inaccessible file"),
        _ => Err("read Sidebar.tsx: expected an accessible file up to 512 KiB"),
    }
}

pub fn start(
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
        let mut live = None;
        let mut generation = 0;
        let mut previous = None;
        let mut next_check = Instant::now();
        let mut pending = None;
        loop {
            if Instant::now() >= next_check {
                next_check = Instant::now() + Duration::from_millis(250);
                let source = path.as_deref().map(read).unwrap_or(Ok(None));
                if previous.as_ref() != Some(&source) || live.is_none() {
                    previous = Some(source.clone());
                    let candidate = source
                        .as_ref()
                        .map(|s| s.as_deref().unwrap_or(DEFAULT))
                        .map_err(|e| *e);
                    match candidate.and_then(|source| {
                        let mut worker = Worker::new(source)?;
                        commit(
                            &mut worker,
                            generation + 1,
                            true,
                            &model.snapshot(),
                            &publish,
                        )?;
                        Ok(worker)
                    }) {
                        Ok(worker) => {
                            generation += 1;
                            live = Some(worker);
                        }
                        Err(e) => {
                            if live.is_none() {
                                let fallback = Worker::new(DEFAULT).and_then(|mut w| {
                                    commit(
                                        &mut w,
                                        generation + 1,
                                        true,
                                        &model.snapshot(),
                                        &publish,
                                    )?;
                                    Ok(w)
                                });
                                if let Ok(worker) = fallback {
                                    generation += 1;
                                    live = Some(worker);
                                } else {
                                    publish(Err("start bundled sidebar: worker unavailable"));
                                    return;
                                }
                            }
                            publish(Err(e));
                        }
                    }
                }
            }
            let message = pending.take().map(Ok).unwrap_or_else(|| {
                rx.recv_timeout(next_check.saturating_duration_since(Instant::now()))
            });
            let delta = match message {
                Ok(Message::Update(data)) => {
                    model.merge(&data);
                    data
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
                Ok(Message::Click(..) | Message::Range(..))
                | Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            };
            if let Some(worker) = &mut live
                && let Err(e) = commit(worker, generation, false, &delta, &publish)
            {
                drop(live.take());
                // A failed callback may have mutated local hook state. Recover from the
                // bundled source and wait for another edit before trying the override.
                match Worker::new(DEFAULT).and_then(|mut w| {
                    commit(&mut w, generation + 1, true, &model.snapshot(), &publish)?;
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

/// Export, inspect or retire a user override without overwriting their edits.
pub fn manage(dir: Option<&Path>, action: Option<&str>) -> std::io::Result<()> {
    let root = dir.ok_or_else(|| std::io::Error::other("Set CHAR_HOME to your Char profile."))?;
    let path = root.join("Sidebar.tsx");
    match action {
        Some("init" | "grouped") => {
            fs::create_dir_all(root)?;
            let source = if action == Some("grouped") {
                GROUPED
            } else {
                DEFAULT
            };
            for (p, content) in [(root.join("char-ui.d.ts"), TYPES), (path.clone(), source)] {
                use std::io::Write;
                match fs::File::create_new(&p) {
                    Ok(mut f) => f.write_all(content.as_bytes())?,
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && p != path => {}
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                        return Err(std::io::Error::other(format!(
                            "{} already exists. Edit it or run sidebar restore to archive it.",
                            p.display()
                        )));
                    }
                    Err(e) => return Err(e),
                }
            }
            println!("{}", path.display());
        }
        Some("restore") => {
            if path.try_exists()? {
                let name = format!(
                    "Sidebar-{}.tsx.bak",
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_nanos()
                );
                let backup = root.join(name);
                fs::rename(path, &backup)?;
                println!("Saved {}", backup.display());
            }
            println!("Using the bundled sidebar.");
        }
        Some("notices") => println!("{NOTICES}"),
        _ => {
            return Err(std::io::Error::other(
                "Use sidebar init, grouped, restore or notices.",
            ));
        }
    }
    Ok(())
}
