use super::*;
use char_api::{Item, ToolAction, ToolActivity, ToolPhase};
use std::collections::HashSet;

pub(crate) fn finished_calls<'a>(
    items: impl Iterator<Item = &'a Item>,
) -> HashSet<(Option<i64>, &'a str)> {
    items
        .filter_map(|item| {
            let tool = item.info.tool.as_deref()?;
            (tool.phase != ToolPhase::Running && !tool.call_id.is_empty())
                .then_some((item.info.turn, tool.call_id.as_str()))
        })
        .collect()
}

fn identity(item: &Item) -> String {
    if let (Some(turn), Some(tool)) = (item.info.turn, &item.info.tool)
        && !tool.call_id.is_empty()
    {
        return format!("tool-{turn}-{}", tool.call_id);
    }
    format!("tool-item-{}", item.id)
}

fn command_label(command: &str) -> (&str, &str) {
    let command = command.trim();
    let (word, args) = command
        .split_once(char::is_whitespace)
        .unwrap_or((command, ""));
    let shell = word.rsplit('/').next().unwrap_or(word);
    if !matches!(shell, "sh" | "bash" | "zsh" | "fish" | "pwsh") {
        return ("Command", command);
    }
    let args = args.trim_start();
    let body = args
        .strip_prefix("-lc ")
        .or_else(|| args.strip_prefix("-c "))
        .unwrap_or(args)
        .trim();
    let body = ['\'', '"']
        .into_iter()
        .find_map(|q| body.strip_prefix(q)?.strip_suffix(q))
        .unwrap_or(body);
    (shell, if body.is_empty() { command } else { body })
}

fn one_line(s: &str) -> String {
    let mut text = s.trim().chars();
    let mut line: String = text
        .by_ref()
        .take(256)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if text.next().is_some() {
        line.push('…');
    }
    line
}

fn fields(tool: &ToolActivity) -> (&str, &str) {
    let (kind, fallback) = match &tool.action {
        ToolAction::Command { command, .. } => command_label(command),
        ToolAction::Mcp { server, tool } => (tool.as_str(), server.as_str()),
        ToolAction::Edit { paths } => ("Edit", paths.first().map_or("Files", String::as_str)),
        ToolAction::Search { query } => ("Search", query.as_str()),
    };
    (
        kind,
        tool.description
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(fallback),
    )
}

fn input(tool: &ToolActivity) -> String {
    match &tool.action {
        ToolAction::Command { command, .. } => command.clone(),
        ToolAction::Mcp { server, tool: name } => {
            let mut s = format!("{server} / {name}");
            if let Some(args) = &tool.input {
                s.push('\n');
                s.push_str(args);
            }
            s
        }
        ToolAction::Edit { paths } => tool.input.clone().unwrap_or_else(|| paths.join("\n")),
        ToolAction::Search { query } => query.clone(),
    }
}

// A running call and its terminal event have different item IDs. The session,
// turn and harness call ID identify the same disclosure across both events.
#[derive(Default)]
pub struct Disclosures {
    pub(crate) expanded: HashSet<String>,
    pub(crate) revision: u64,
}
impl Disclosures {
    pub fn apply(&mut self, chat: &mut Chat, event: char_chat::Event) {
        let opening = match &event {
            char_chat::Event::Open(id, _) => Some(*id),
            _ => None,
        };
        let loaded = matches!(event, char_chat::Event::ToolDetails(..));
        let count = chat.items.len();
        chat.apply(event);
        if opening.is_some() && opening == chat.selected {
            // A fresh snapshot contains previews, even when a bound pane
            // reconnects to the same session. Reopen details on demand.
            self.expanded.clear();
            self.revision += 1;
        } else if loaded {
            self.revision += 1;
        } else if chat.items.len() == count + 1
            && let (Some(item), Some(session)) = (chat.items.last(), chat.selected)
            && let Some(id) = item.info.tool.as_ref().and_then(|tool| tool.details)
            && self
                .expanded
                .contains(&format!("{session}/{}", identity(item)))
        {
            chat.load_tool(id);
        }
    }
}

pub(crate) struct ToolRow<'a> {
    pub theme: &'a Theme,
    pub chat: &'a Chat,
    pub disclosures: &'a Disclosures,
    // The phone has a single touch transcript. Desktop panes scope their own controls.
    pub pane: Option<&'a str>,
    pub retained_start: bool,
}
impl ToolRow<'_> {
    pub(crate) fn render<W: Conversation>(&self, item: &Item) -> El {
        let t = self.theme;
        let tool = item.info.tool.as_deref();
        let (kind, summary, phase) = if let Some(tool) = tool {
            let (kind, summary) = fields(tool);
            let active = self.chat.current().is_some_and(|thread| {
                item.info.turn.is_some() && thread.session.guard.run == item.info.turn
            });
            let phase = if tool.phase == ToolPhase::Running && !active && !self.retained_start {
                ToolPhase::Interrupted
            } else {
                tool.phase
            };
            (kind, summary, Some(phase))
        } else {
            // Text-only history predates call IDs. Don't infer pairs or live activity.
            match item.text.split_once(" · ") {
                Some((status, action)) => {
                    let (kind, summary) = command_label(action);
                    let phase = match status {
                        "completed" => Some(ToolPhase::Completed),
                        "failed" => Some(ToolPhase::Failed),
                        "interrupted" => Some(ToolPhase::Interrupted),
                        _ => None,
                    };
                    (kind, summary, phase)
                }
                None => ("Tool", item.text.as_str(), None),
            }
        };
        let (status, mark) = match phase {
            // With rollup disabled the start is a historical event. Its
            // terminal sibling owns the outcome and the live disclosure.
            Some(ToolPhase::Running) if self.retained_start => {
                ("Started", icon(&g::CLOCK, 15.).color(t.muted))
            }
            Some(ToolPhase::Running) => (
                "Running",
                rune_kit_core::Spinner::new()
                    .size(15.)
                    .color(t.accent)
                    .build(&Kit::neutral(t.dark)),
            ),
            Some(ToolPhase::Completed) => ("Completed", icon(&g::CHECK, 15.).color(t.muted)),
            Some(ToolPhase::Failed) => ("Failed", icon(&g::CIRCLE_X, 15.).color(t.accent)),
            Some(ToolPhase::Interrupted) => ("Interrupted", icon(&g::WARNING, 15.).color(t.accent)),
            None => ("Recorded", icon(&TERMINAL, 15.).color(t.muted)),
        };
        let session = self.chat.selected;
        let touch = self.pane.is_none();
        let pane = self.pane.unwrap_or_default().to_owned();
        let disclosure = if self.retained_start {
            format!("tool-start-{}", item.id)
        } else {
            identity(item)
        };
        let handle = format!("{}/{disclosure}", session.unwrap_or_default());
        let open = self.disclosures.expanded.contains(&handle);
        let details = tool.and_then(|tool| tool.details);
        let kind = one_line(kind);
        let summary = one_line(summary);
        let action = if open { "Collapse" } else { "Expand" };
        let key = scoped_key(&format!("tool-{}", item.id), &pane);
        let item_id = item.id;
        let details_key = scoped_key(&format!("details-{}", item.id), &pane);
        let button = t
            .button(key, format!("{action} · {status} · {kind} · {summary}"))
            .w_full()
            .px(6.)
            .h(if touch { 44. } else { 28. })
            .child(mark.help(status))
            .child(
                col()
                    .px(5.)
                    .py(1.)
                    .radius(4.)
                    .fill(t.soft)
                    .max_w_frac(0.45)
                    .child(
                        label(&kind, 11., 550., t.ink)
                            .font(TextStyle::new(11., 550.).mono().lh(16.))
                            .truncate(),
                    ),
            )
            .child(
                label(summary, if touch { 14. } else { 13. }, 450., t.muted)
                    .truncate()
                    .grow(1.)
                    .min_w(0.),
            )
            .child(
                icon(
                    if open {
                        &g::CHEVRON_DOWN
                    } else {
                        &g::CHEVRON_RIGHT
                    },
                    14.,
                )
                .color(t.muted),
            )
            .on_press(move |root: &mut W, tx: &mut Tx| {
                if let Some((chat, disclosures)) = root.disclosures(&pane)
                    && chat.selected == session
                {
                    if touch {
                        // iOS can cache accessibility frames mid-animation, leaving
                        // the next button's activation point inside this result.
                        tx.instant();
                    }
                    if !disclosures.expanded.remove(&handle) {
                        disclosures.expanded.insert(handle.clone());
                        if touch {
                            // Keep the header reachable when a tall result moves the bottom edge.
                            tx.scroll_into_view(format!("item-{item_id}"));
                        }
                        if let Some(id) = details {
                            chat.load_tool(id);
                        }
                    }
                    disclosures.revision += 1;
                }
            });
        // Keep the button at the same path while toggling so keyboard focus stays put.
        let row = col().w_full().gap(4.).child(button);
        if !open {
            return row;
        }
        let body = |s: String| {
            label(s, 12., 400., t.ink)
                .font(TextStyle::new(12., 400.).mono().lh(18.))
                .wrap_anywhere()
                .selectable(true)
        };
        let mut panel = col().w_full().gap(6.);
        if let Some(tool) = tool {
            let mut info = status.to_string();
            if let Some(exit) = tool.exit_code {
                info.push_str(&format!(" · Exit {exit}"));
            }
            if let Some(ms) = tool.duration_ms {
                info.push_str(&format!(" · {ms} ms"));
            }
            if details.is_some() {
                info.push_str(" · Preview");
            }
            panel = panel
                .child(label(info, 12., 500., t.muted).wrap_anywhere())
                .child(label("Input", 12., 550., t.muted))
                .child(body(input(tool)));
            if let Some(output) = tool.output.as_ref().filter(|s| !s.is_empty()) {
                panel = panel
                    .child(label("Output", 12., 550., t.muted))
                    .child(body(output.clone()));
            }
        } else {
            panel = panel.child(body(item.text.clone()));
        }
        let viewport = col()
            .key(details_key)
            .w_full()
            .max_h(260.)
            .scroll(ScrollSpec::default())
            .scroll_edge_fade(10.)
            .child(panel);
        row.child(
            col()
                .w_full()
                .padding(12.)
                .radius(8.)
                .fill(t.rail)
                .child(viewport),
        )
    }
}
