//! A worker chooses the ordered native bindings for each message. Rune measures
//! and materializes only mounted rows, even when the worker has stalled.

use crate::{Window, shared::*};
use char_api::{Activity, Item, Kind, ToolAction, ToolPhase, client::SessionRef};
use char_chat::Chat;
use rune::{Color, El, GrowthSpec, ScrollSpec, TextStyle, Tx, col, el, icon, row};
use rune_kit_core::{Kit, Markdown, MarkdownStyle, glyphs as g};
use serde_json::{Value, json};
use std::{cell::RefCell, collections::HashMap, sync::Arc};

/// No body, command, path, output or approval content enters the template VM.
/// Pair only exact IDs in one turn. Text-only historical tool rows stay separate.
pub(crate) fn metadata(chat: &Chat) -> Value {
    let mut starts = HashMap::new();
    let ended = finished_calls(chat.items.iter());
    for item in &chat.items {
        if matches!(item.kind, Kind::User | Kind::Event)
            && let Some(turn) = item.info.turn
            && item.info.created_ms > 0
        {
            starts.insert(turn, item.info.created_ms);
        }
    }
    let mut result = Vec::with_capacity(chat.items.len());
    for item in &chat.items {
        let kind = match item.kind {
            Kind::User => "user",
            Kind::Assistant => "assistant",
            Kind::Tool => "tool",
            Kind::Steering => "steering",
            Kind::Approval => "approval",
            Kind::Decision => "decision",
            Kind::Event => "event",
            Kind::Status => "status",
        };
        let mut data = json!({"id":item.id.to_string(),"kind":kind});
        if let Some(turn) = item.info.turn {
            data["turn"] = json!(turn.to_string());
            if let Some(start) = starts.get(&turn)
                && item.info.updated_ms >= *start
            {
                data["durationMs"] = json!(item.info.updated_ms - start);
            }
        }
        if item.info.created_ms > 0 {
            data["startedMs"] = json!(item.info.created_ms);
        }
        if let Some(tool) = &item.info.tool {
            let (kind, read) = match &tool.action {
                ToolAction::Command { read, .. } => ("command", *read),
                ToolAction::Edit { .. } => ("edit", false),
                ToolAction::Mcp { .. } => ("mcp", false),
                ToolAction::Search { .. } => ("search", false),
            };
            let paired = ended.contains(&(item.info.turn, tool.call_id.as_str()));
            let running = tool.phase == ToolPhase::Running;
            let active = chat.current().is_some_and(|thread| {
                thread.session.guard.run == item.info.turn && item.info.turn.is_some()
            });
            let phase = if running && !active && !paired {
                ToolPhase::Interrupted
            } else {
                tool.phase
            };
            data["superseded"] = json!(running && paired);
            let mut activity = json!({"callId":tool.call_id,"phase":phase,"kind":kind,"read":read,"hasOutput":tool.output.is_some()});
            if let Some(duration) = tool.duration_ms {
                activity["durationMs"] = json!(duration);
            }
            if let Some(code) = tool.exit_code {
                activity["exitCode"] = json!(code);
            }
            data["tool"] = activity;
        }
        result.push(data);
    }
    Value::Array(result)
}

struct Entry {
    key: String,
    item: Option<(usize, i64)>,
    body: Value,
    grouped: bool,
    retained_start: bool,
}
#[derive(PartialEq, Eq)]
struct PlanKey {
    session: Option<SessionRef>,
    count: usize,
    first: Option<i64>,
    last: Option<i64>,
    activity: Option<Activity>,
    online: bool,
    error: bool,
    older: bool,
    presentation: Revision,
    expansion: u64,
}
#[derive(Default)]
pub(crate) struct Cache {
    rows: RefCell<Option<(PlanKey, Arc<Vec<Entry>>)>>,
}
impl Cache {
    fn plan(&self, w: &Window, p: &Value, version: Revision) -> Arc<Vec<Entry>> {
        let chat = &w.chat;
        let key = PlanKey {
            session: chat.selected,
            count: chat.items.len(),
            first: chat.items.first().map(|i| i.id),
            last: chat.items.last().map(|i| i.id),
            activity: chat.current().map(|t| t.session.activity),
            online: chat.online(),
            error: chat.error().is_some(),
            older: chat.older,
            presentation: version,
            expansion: w.disclosures.revision,
        };
        let mut cache = self.rows.borrow_mut();
        if let Some((old, plan)) = &*cache
            && *old == key
        {
            return plan.clone();
        }
        let session = chat.selected.unwrap_or_default().to_string();
        let p = if p["session"].as_str() == Some(&session) {
            p
        } else {
            &Value::Null
        };
        // A worker patch is a snapshot. A missing tool binding is newer than
        // that snapshot, while an explicit null means the plugin hid the row.
        // Keep custom policies on their last complete set of tool bindings.
        let native_tools = p.is_null() || p["nativeTools"] == true;
        let mut entries = Vec::new();
        let extra = |entries: &mut Vec<Entry>, name: &str, builtin: &str| {
            let body = if p[name].is_array() {
                p[name].clone()
            } else {
                json!([{"type":builtin}])
            };
            if body.as_array().is_some_and(|a| !a.is_empty()) {
                entries.push(Entry {
                    key: name.into(),
                    item: None,
                    grouped: false,
                    retained_start: false,
                    body,
                });
            }
        };
        if key.older {
            extra(&mut entries, "history", "HistoryLoader");
        }
        // Do not change an expanded start into a historical disclosure
        // before the custom snapshot has handled its terminal record.
        let ended = finished_calls(
            chat.items
                .iter()
                .filter(|item| native_tools || p["rows"].get(item.id.to_string()).is_some()),
        );
        for (index, item) in chat.items.iter().enumerate() {
            let last = index + 1 == chat.items.len();
            if last
                && ((item.kind == Kind::Approval
                    && key.activity == Some(Activity::AwaitingApproval))
                    || (item.kind == Kind::Status && key.error))
            {
                continue;
            }
            let id = item.id;
            let item_key = id.to_string();
            let template = p["rows"].get(&item_key);
            if template == Some(&Value::Null) {
                continue;
            }
            let retained_start = item.info.tool.as_ref().is_some_and(|tool| {
                tool.phase == ToolPhase::Running
                    && ended.contains(&(item.info.turn, tool.call_id.as_str()))
            });
            if native_tools && retained_start {
                continue;
            }
            if !native_tools && item.kind == Kind::Tool && template.is_none() {
                continue;
            }
            if let Some(group) = template.and_then(|v| v["group"].as_str()) {
                let group_key = format!("group-{group}");
                if group == item_key {
                    entries.push(Entry {
                        key: group_key.clone(),
                        item: None,
                        grouped: false,
                        retained_start: false,
                        body: template.unwrap()["header"].clone(),
                    });
                }
                if !w
                    .disclosures
                    .expanded
                    .contains(&format!("{session}/{group_key}"))
                {
                    continue;
                }
            }
            let body = template
                .map(|t| t["body"].clone())
                .unwrap_or_else(|| fallback(item.kind));
            entries.push(Entry {
                key: format!("item-{id}"),
                item: Some((index, id)),
                retained_start,
                grouped: template.is_some_and(|v| v["group"].is_string()),
                body,
            });
        }
        if key.online
            && key.activity == Some(Activity::Running)
            && !chat.items.last().is_some_and(|i| i.kind == Kind::Assistant)
        {
            extra(&mut entries, "working", "WorkingIndicator");
        }
        let entries = Arc::new(entries);
        *cache = Some((key, entries.clone()));
        entries
    }
}

// A default row is needed for newly arrived messages during a worker round trip.
fn fallback(kind: Kind) -> Value {
    match kind {
        Kind::Assistant => {
            json!([{"type":"MessageBody","format":"markdown"},{"type":"CopyMessage"}])
        }
        Kind::User | Kind::Steering => json!([{"type":"MessageBody","bubble":true}]),
        Kind::Tool => json!([{"type":"ToolRow"}]),
        _ => json!([{"type":"MessageBody","color":"muted","size":13}]),
    }
}

fn dimension(v: &Value, key: &str, default: f32, min: f32, max: f32) -> f32 {
    v[key]
        .as_f64()
        .map_or(default, |n| (n as f32).clamp(min, max))
}
fn color(v: &Value, t: &Theme) -> Color {
    match v["color"].as_str() {
        Some("muted") => t.muted,
        Some("accent") => t.accent,
        Some("soft") => t.soft,
        Some("paper") => t.paper,
        Some("line") => t.line,
        Some("raised") => t.raised,
        Some("rail") => t.rail,
        _ => t.ink,
    }
}
struct Row<'a> {
    entry: &'a Entry,
    window: &'a Window,
    item: Option<&'a Item>,
    live: bool,
    theme: &'a Theme,
    session: Option<SessionRef>,
}
impl Row<'_> {
    fn body(&self, node: &Value, item: &Item) -> El {
        let t = self.theme;
        let kit = Kit::neutral(t.dark);
        let size = dimension(node, "size", 15., 9., 48.);
        let weight = dimension(node, "weight", 400., 100., 900.);
        let ink = color(node, t);
        let highlights: Vec<_> = node["highlights"]
            .as_array()
            .into_iter()
            .flatten()
            .take(16)
            .filter_map(Value::as_str)
            .filter(|s| !s.is_empty() && s.len() <= 256)
            .flat_map(|s| item.text.match_indices(s).map(|(i, s)| i..i + s.len()))
            .take(256)
            .collect();
        let body = if node["format"] == "markdown" {
            let style = MarkdownStyle::from_kit(&kit)
                .body_font(TextStyle::new(size, weight).lh((size * 1.53).round()))
                .text(ink);
            Markdown::new(&item.text)
                .key(format!("markdown-{}", item.id))
                .autolink(node["autolink"] != false)
                .html_as_text(node["htmlAsText"] == true)
                .hard_breaks(node["hardBreaks"] == true)
                .style(style)
                .selectable(true)
                .wrap_anywhere(true)
                .streaming(self.live)
                .streaming_motion(true)
                .highlights(highlights)
                .on_link_tx(|_: &mut Window, url, tx| {
                    if url.starts_with("https://") || url.starts_with("http://") {
                        let _ = tx.open_url(url);
                    }
                })
                .build(&kit)
        } else {
            label(&item.text, size, weight, ink)
                .wrap_anywhere()
                .selectable(true)
                .text_highlights(highlights.into_iter().map(|r| kit.find_highlight(r, false)))
        };
        if node["bubble"] == true {
            col().w_full().items_end().child(
                col()
                    .max_w_frac(0.85)
                    .radius(17.)
                    .px(16.)
                    .py(11.)
                    .fill(t.soft)
                    .child(body),
            )
        } else if node["terminal"] == true {
            row()
                .gap(8.)
                .center_y()
                .child(icon(&TERMINAL, 15.).color(t.muted))
                .child(body.grow(1.).min_w(0.))
        } else {
            body
        }
    }
    fn toggle(&self, key: String, name: &str) -> El {
        let pane = self.window.pane_id.clone();
        let session = self.session;
        let t = self.theme;
        let handle = format!("{}/{key}", session.unwrap_or_default());
        let opened = self.window.disclosures.expanded.contains(&handle);
        t.button(
            if pane.is_empty() {
                key
            } else {
                format!("{key}-{pane}")
            },
            format!("{} {name}", if opened { "Collapse" } else { "Expand" }),
        )
        .px(6.)
        .child(
            icon(
                if opened {
                    &g::CHEVRON_DOWN
                } else {
                    &g::CHEVRON_RIGHT
                },
                14.,
            )
            .color(t.muted),
        )
        .child(label(name, 13., 500., t.muted).truncate())
        .on_press(move |root: &mut Window| {
            if let Some(w) = root.pane_mut(&pane)
                && w.chat.selected == session
            {
                if !w.disclosures.expanded.remove(&handle) {
                    w.disclosures.expanded.insert(handle.clone());
                }
                w.disclosures.revision += 1;
            }
        })
    }
    fn nodes(&self, nodes: &Value, depth: usize) -> Vec<El> {
        if depth > 8 {
            return vec![];
        }
        let t = self.theme;
        let session = self.session;
        let mut result = Vec::new();
        for node in nodes.as_array().into_iter().flatten().take(32) {
            let pane = self.window.pane_id.clone();
            let name = node["label"].as_str().filter(|s| s.len() <= 256);
            match (node["type"].as_str(), self.item) {
                (Some("Box"), _) => {
                    let container = if node["direction"] == "row" {
                        row().center_y()
                    } else {
                        col()
                    };
                    result.push(
                        container
                            .gap(dimension(node, "gap", 4., 0., 64.))
                            .px(dimension(node, "px", 0., 0., 64.))
                            .py(dimension(node, "py", 0., 0., 64.))
                            .children(self.nodes(&node["children"], depth + 1)),
                    );
                }
                (Some("Text"), _) => {
                    if let Some(text) = node["text"].as_str().filter(|s| s.len() <= 4096) {
                        result.push(
                            label(
                                text,
                                dimension(node, "size", 13., 9., 48.),
                                dimension(node, "weight", 400., 100., 900.),
                                color(node, t),
                            )
                            .wrap_anywhere(),
                        );
                    }
                }
                (Some("MessageBody"), Some(item)) => result.push(self.body(node, item)),
                (Some("CopyMessage"), Some(item)) if !self.live => {
                    let id = item.id;
                    let key = if pane.is_empty() {
                        format!("copy-{id}")
                    } else {
                        format!("copy-{pane}-{id}")
                    };
                    result.push(
                        row().child(
                            t.icon_button(
                                &key,
                                if self.window.copied == Some(id) {
                                    "Response copied"
                                } else {
                                    name.unwrap_or("Copy response")
                                },
                                if self.window.copied == Some(id) {
                                    &g::CHECK
                                } else {
                                    &g::COPY
                                },
                            )
                            .size(26., 26.)
                            .on_press(
                                move |root: &mut Window, tx: &mut Tx| {
                                    if let Some(w) = root.pane_mut(&pane)
                                        && w.chat.selected == session
                                        && let Some(item) = w.chat.items.iter().find(|i| i.id == id)
                                    {
                                        tx.copy(item.text.clone());
                                        w.copied = Some(id);
                                    }
                                },
                            ),
                        ),
                    );
                }
                (Some("GroupToggle"), None) => result
                    .push(row().child(
                        self.toggle(self.entry.key.clone(), name.unwrap_or("Show details")),
                    )),
                (Some("ToolRow"), Some(item)) if item.kind == Kind::Tool => result.push(
                    ToolRow {
                        theme: self.theme,
                        chat: &self.window.chat,
                        disclosures: &self.window.disclosures,
                        pane: Some(&self.window.pane_id),
                        retained_start: self.entry.retained_start,
                    }
                    .render::<Window>(item),
                ),
                (Some("ToolCommand"), Some(item)) => {
                    if let Some(tool) = item.info.tool.as_ref()
                        && let ToolAction::Command { command, .. } = &tool.action
                    {
                        result.push(
                            label(command, 13., 400., t.ink)
                                .font(TextStyle::new(13., 400.).mono().lh(20.))
                                .wrap_anywhere()
                                .selectable(true),
                        );
                    }
                }
                (Some("ToolOutput"), Some(item)) => {
                    if let Some(output) = item.info.tool.as_ref().and_then(|t| t.output.as_ref()) {
                        let key = format!("output-{}", item.id);
                        let show = self
                            .window
                            .disclosures
                            .expanded
                            .contains(&format!("{}/{key}", session.unwrap_or_default()));
                        result.push(row().child(self.toggle(key, name.unwrap_or("Output"))));
                        if show {
                            result.push(
                                col().w_full().padding(10.).radius(8.).fill(t.rail).child(
                                    label(output, 13., 400., t.ink)
                                        .font(TextStyle::new(13., 400.).mono().lh(20.))
                                        .wrap_anywhere()
                                        .selectable(true),
                                ),
                            );
                        }
                    }
                }
                (Some("HistoryLoader"), None) if self.entry.key == "history" => {
                    let name = name.unwrap_or("Load earlier messages");
                    result.push(
                        t.button(scoped_key("earlier", &pane), name)
                            .child(label(name, 13., 520., t.muted))
                            .on_press(move |root: &mut Window| {
                                if let Some(w) = root.pane_mut(&pane)
                                    && w.chat.selected == session
                                {
                                    w.chat.earlier();
                                }
                            }),
                    );
                }
                (Some("WorkingIndicator"), None) if self.entry.key == "working" => {
                    // The tool supplies its own spinner. Keep the overall label steady
                    // between calls instead of flashing a second progress indicator.
                    let mut bar = row().center_y().gap(8.);
                    if !self
                        .window
                        .chat
                        .items
                        .last()
                        .is_some_and(|item| item.kind == Kind::Tool)
                    {
                        bar = bar.child(
                            rune_kit_core::Spinner::new()
                                .size(15.)
                                .color(t.accent)
                                .build(&Kit::neutral(t.dark)),
                        );
                    }
                    result.push(bar.child(label(name.unwrap_or("Working…"), 13., 500., t.muted)));
                }
                _ => {}
            }
        }
        result
    }
}

type Revision = (u64, u32, u64);

pub(crate) fn render(w: &Window, t: &Theme, presentation: &Value, revision: Revision) -> El {
    let entries = w.transcript.plan(w, presentation, revision);
    let keys = entries.clone();
    let session = w.chat.selected;
    let pane = w.pane_id.clone();
    let timeline = if pane.is_empty() {
        "timeline".to_string()
    } else {
        format!("timeline-{pane}")
    };
    let name = format!("messages-{}", session.unwrap_or_default());
    let dark = t.dark;
    let run = w.chat.current().and_then(|t| t.session.guard.run);
    let last_is_tool = w.chat.items.last().is_some_and(|m| m.kind == Kind::Tool);
    let gap = dimension(presentation, "gap", 16., 0., 80.);
    let key_version = (
        revision,
        w.disclosures.revision,
        w.chat.older,
        w.chat.items.len(),
        w.chat.error().is_some(),
        w.chat.online(),
        w.chat.current().map(|t| t.session.activity as u8),
    );
    let list = col()
        .key(name)
        .w_full()
        .py(18.)
        .gap(gap)
        .growth(GrowthSpec::default())
        .virtual_rows(
            entries.len(),
            60.,
            move |_: &Window, i| format!("row-{}", keys[i].key).into(),
            move |root: &Window, i| {
                let Some(w) = root.pane(&pane).filter(|w| w.chat.selected == session) else {
                    return el();
                };
                let entry = &entries[i];
                let item = entry
                    .item
                    .and_then(|(index, id)| w.chat.items.get(index).filter(|m| m.id == id));
                if entry.item.is_some() && item.is_none() {
                    return el();
                }
                let live = item.is_some_and(|m| {
                    m.kind == Kind::Assistant && Some(m.id) == w.chat.items.last().map(|v| v.id)
                }) && w
                    .chat
                    .current()
                    .is_some_and(|t| t.session.activity == Activity::Running);
                // A sibling's patch changes the presentation revision but
                // should not invalidate unchanged Markdown and tool controls.
                let version = (
                    (revision.0, revision.1, session, &w.pane_id),
                    (&entry.body, entry.grouped),
                    dark,
                    live,
                    entry.retained_start,
                    entry.key == "working" && last_is_tool,
                    item.is_some_and(|m| m.kind == Kind::Tool && run == m.info.turn),
                    w.disclosures.revision,
                    w.copied == item.map(|m| m.id),
                    item.map(|m| (m.text.len(), m.info.updated_ms)),
                );
                rune::memo(format!("row-{}", entry.key), version, || {
                    let row = Row {
                        entry,
                        window: w,
                        item,
                        live,
                        theme: &Theme::new(dark),
                        session,
                    };
                    // An exit fade would retain the start over its replacement
                    // when a completion shares a commit with user input.
                    let container = if item.is_some_and(|m| m.kind == Kind::Tool) {
                        col().transition(rune::Transition::none())
                    } else {
                        col()
                    };
                    container
                        .w_full()
                        .gap(5.)
                        .px(if entry.grouped { 16. } else { 0. })
                        .children(row.nodes(&entry.body, 0))
                })
            },
        )
        .virtual_rows_version(key_version);
    col()
        .key(timeline)
        .grow(1.)
        .min_h(0.)
        .w_full()
        .scroll(ScrollSpec::stick_bottom())
        // Rune 82d76081 auto-retains unobserved virtual scrollports. Its
        // wheel-only transforms jump when interleaved with editor commits.
        // Keep virtual rows, but make layout own each timeline offset until
        // the retained path passes the mixed wheel + typing replay.
        .on_scroll_offset(|_| {})
        .child(list)
}

#[cfg(test)]
mod tests {
    use super::*;
    use char_api::{ItemInfo, ToolActivity};

    #[test]
    fn large_transcript_mounts_visible_rows_and_reuses_the_plan_while_streaming() {
        use rune::{Env, Runtime};
        let mut w = Window::default();
        w.chat.selected = Some(SessionRef::default());
        w.chat.items = (1..=5_000)
            .map(|id| Item {
                id,
                kind: Kind::Assistant,
                text: format!("Reply {id}\n\n{}", "word ".repeat((id % 80) as usize)),
                info: Default::default(),
            })
            .collect();
        let plan = w.transcript.plan(&w, &Value::Null, (0, 0, 0));
        w.chat.items.last_mut().unwrap().text.push_str("updated");
        let streamed = w.transcript.plan(&w, &Value::Null, (0, 0, 0));
        assert!(Arc::ptr_eq(&plan, &streamed));
        let mut rt = Runtime::new(
            w,
            |w, _| render(w, &Theme::new(true), &Value::Null, (0, 0, 0)),
            (600., 480.),
            Env::new(true, 1.),
        );
        rt.frame(0.);
        rt.frame(0.016);
        let elems = rt.elements();
        let copies = elems
            .iter()
            .filter(|e| e.label.as_deref() == Some("Copy response"))
            .count();
        assert!(copies > 0 && copies < 50, "{copies} copy controls");
        assert!(
            elems
                .iter()
                .any(|e| e.text.as_deref().is_some_and(|s| s.contains("updated")))
        );
    }

    #[test]
    fn gfm_tables_tasks_and_strikethrough_use_the_native_parser() {
        use rune_kit_core::markdown::{Block, Style, parse};
        let blocks = parse("|a|b|\n|---|---|\n|one|two|\n\n- [x] task\n\n~~done~~");
        assert!(matches!(&blocks[0], Block::Table(_)));
        assert!(matches!(&blocks[1], Block::List { .. }));
        assert!(
            matches!(&blocks[2],Block::Para(inline) if inline.spans.iter().any(|(_,_,style)|*style==Style::Strike))
        );
    }

    fn tool(id: i64, phase: ToolPhase) -> Item {
        let activity = ToolActivity {
            input: None,
            description: None,
            details: None,
            call_id: "one".into(),
            phase,
            action: ToolAction::Command {
                command: "cat README.md".into(),
                read: true,
            },
            duration_ms: None,
            exit_code: None,
            output: (phase == ToolPhase::Completed).then(|| "result".into()),
        };
        Item {
            id,
            kind: Kind::Tool,
            text: activity.summary(),
            info: ItemInfo {
                turn: Some(1),
                tool: Some(Box::new(activity)),
                ..Default::default()
            },
        }
    }

    #[test]
    fn completion_frame_replaces_start_before_worker_replies() {
        use rune::{Env, Runtime};
        let mut window = Window::default();
        window.chat.selected = Some(SessionRef::default());
        window.chat.items.push(tool(1, ToolPhase::Running));
        window
            .disclosures
            .expanded
            .insert(format!("{}/tool-1-one", SessionRef::default()));
        // Hold the worker at its running snapshot through the completion frame.
        let mut rt = Runtime::new(
            window,
            |w, _| {
                let snapshot = json!({
                    "session": SessionRef::default().to_string(),
                    "nativeTools": true,
                    "rows": {"1":{"body":fallback(Kind::Tool)}}
                });
                render(w, &Theme::new(true), &snapshot, (1, 1, 1))
            },
            (600., 480.),
            Env::new(true, 1.),
        );
        rt.frame(0.);
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.key.as_deref() == Some("row-item-1"))
        );
        rt.update(|w, _| w.chat.items.push(tool(2, ToolPhase::Completed)));
        rt.frame(0.016);
        let elements = rt.elements();
        assert!(elements.iter().any(|e| e.text.as_deref() == Some("result")));
        for (key, expected) in [
            ("row-item-1", false),
            ("row-item-2", true),
            ("tool-2", true),
        ] {
            assert_eq!(
                elements.iter().any(|e| e.key.as_deref() == Some(key)),
                expected,
                "{key}"
            );
        }
    }

    #[test]
    fn custom_rollup_never_flashes_an_unbound_tool_or_loses_a_retained_start() {
        let mut w = Window::default();
        w.chat.selected = Some(SessionRef::default());
        w.chat.items = vec![tool(1, ToolPhase::Running), tool(2, ToolPhase::Completed)];
        let mut snapshot = json!({
            "session": SessionRef::default().to_string(),
            "nativeTools": false,
            "rows": {"1":{"body":fallback(Kind::Tool)}}
        });
        let keys = |v, snapshot: &Value| {
            w.transcript
                .plan(&w, snapshot, (1, 1, v))
                .iter()
                .map(|row| row.key.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(keys(1, &snapshot), ["item-1"]);
        assert!(!w.transcript.plan(&w, &snapshot, (1, 1, 1))[0].retained_start);
        snapshot["rows"]["2"] = json!({"body":fallback(Kind::Tool)});
        assert_eq!(keys(2, &snapshot), ["item-1", "item-2"]);
        snapshot["rows"]["2"] = Value::Null;
        assert_eq!(keys(3, &snapshot), ["item-1"]);
        assert_eq!(keys(4, &Value::Null), ["item-2"]);
    }

    #[test]
    fn metadata_pairs_one_turn_and_does_not_expose_content() {
        let mut chat = Chat::default();
        for (id, turn, phase) in [
            (1, 1, ToolPhase::Running),
            (2, 2, ToolPhase::Running),
            (3, 2, ToolPhase::Completed),
        ] {
            let tool = ToolActivity {
                description: None,
                input: None,
                details: None,
                call_id: "one".into(),
                phase,
                action: ToolAction::Command {
                    command: "private-command".into(),
                    read: true,
                },
                duration_ms: Some(36),
                exit_code: None,
                output: Some("private-result".into()),
            };
            chat.items.push(Item {
                id,
                kind: Kind::Tool,
                text: "private-text".into(),
                info: ItemInfo {
                    turn: Some(turn),
                    tool: Some(Box::new(tool)),
                    ..Default::default()
                },
            });
        }
        let data = metadata(&chat);
        assert!(!data.to_string().contains("private-"));
        assert_eq!(data[0]["tool"]["phase"], "interrupted");
        assert_eq!(data[0]["superseded"], false);
        assert_eq!(data[1]["superseded"], true);
        assert_eq!(data[2]["tool"]["read"], true);
        assert_eq!(data[2]["tool"]["durationMs"], 36);
    }
}
