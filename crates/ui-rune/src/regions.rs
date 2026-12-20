//! Bind independently replaceable desktop roots to native application state.
//! Send changed metadata only. Editors, transcript text and diagnostics stay native.
use super::*;
use char_api::{Activity, client::SessionRef};
use char_ui_runtime::{Command, Kind as Widget, registry::Shortcut};
use serde_json::{Value, json};
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq)]
pub(super) struct ProjectionKey {
    revision: u64,
    width: u32,
    height: u32,
    sidebar_visible: bool,
    right: bool,
    can_send: bool,
    copied: bool,
    error: bool,
    progress: bool,
}

pub(super) fn projected_title(thread: &char_chat::Thread) -> String {
    let title = thread.title();
    if title.starts_with("Draft · ") {
        "Draft".to_owned()
    } else {
        title
    }
}

impl Window {
    pub(super) fn root(&self) -> &'static str {
        if self.customizing {
            "Customize"
        } else {
            "Chat"
        }
    }

    pub(super) fn mount_views(&mut self, handle: rune::AppHandle<Window>) {
        for &(name, default) in char_ui_runtime::REGIONS {
            if char_ui_runtime::workspace_root(name) && name != self.root() {
                continue;
            }
            let path = self.ui_dir.as_ref().map(|p| p.join(format!("{name}.tsx")));
            let view = renderer::View::start(name, default, path, handle.clone());
            if name == "Sidebar" {
                self.sidebar = view;
            } else {
                self.regions.insert(name, view);
            }
        }
        self.sidebar.connect_catalog(&self.regions[self.root()]);
        self.projected.set(None);
        self.projected_items.set(None);
    }

    pub(super) fn binding(&self) -> Option<(SessionRef, Option<i64>, i64)> {
        self.chat
            .current()
            .map(|c| (c.id, c.session.guard.run, c.session.guard.setup))
    }
    pub(super) fn valid(&self, region: &str, generation: u64) -> bool {
        if region == "Sidebar" {
            self.sidebar.generation == generation
        } else {
            self.regions
                .get(region)
                .is_some_and(|v| v.generation == generation)
        }
    }

    pub(crate) fn pane(&self, key: &str) -> Option<&Self> {
        if key.is_empty() {
            Some(self)
        } else {
            self.panes.get(key)
        }
    }
    pub(crate) fn pane_mut(&mut self, key: &str) -> Option<&mut Self> {
        if key.is_empty() {
            Some(self)
        } else {
            self.panes.get_mut(key)
        }
    }

    // Each placement gets its own observer. Replacing a placement releases only
    // that subscription. A late event cannot update the new pane in its place.
    pub(super) fn refresh_panes(&mut self) {
        let Some(handle) = self.handle.clone() else {
            return;
        };
        let mut desired = HashMap::new();
        for view in self.regions.values() {
            for (id, node) in view.widgets() {
                if let Widget::Conversation {
                    session: Some(session),
                    ..
                } = node
                    && let Some(target) = renderer::session_ref(session)
                {
                    desired.insert(format!("{}-{}", view.name, id.0), target);
                } else if let Widget::Editor {
                    session: Some(session),
                    ..
                } = node
                    && let Some(target) = renderer::session_ref(session)
                {
                    desired.insert(format!("input-{session}"), target);
                }
            }
        }
        let before = self.panes.len();
        self.panes
            .retain(|key, pane| desired.get(key) == pane.chat.selected.as_ref());
        if before != self.panes.len() {
            self.projected_items.set(None);
            self.projected.set(None);
        }
        for (key, id) in desired {
            if self.panes.contains_key(&key) {
                continue;
            }
            let (chat, driver) = match self.chat.observe(id) {
                Ok(pair) => pair,
                Err(e) => {
                    self.chat.global = Some(e);
                    continue;
                }
            };
            self.observer_epoch += 1;
            let epoch = self.observer_epoch;
            let pane = Self {
                chat,
                pane_id: key.clone(),
                observer_epoch: epoch,
                ..Default::default()
            };
            self.panes.insert(key.clone(), pane);
            let handle = handle.clone();
            thread::spawn(move || {
                driver(Box::new(move |event| {
                    let key = key.clone();
                    handle.update(move |w, _| {
                        if let Some(pane) = w.panes.get_mut(&key)
                            && pane.observer_epoch == epoch
                        {
                            let structural = matches!(
                                event,
                                Event::Open(..)
                                    | Event::Changed(
                                        _,
                                        _,
                                        Some(Change::Finished | Change::Failed(_)),
                                        _
                                    )
                            );
                            let before = pane.chat.items.len();
                            let changes_state = !matches!(event, Event::Delta(..));
                            let editor = key.starts_with("input-") && changes_state;
                            let before_send = editor && pane.chat.can_send();
                            let draft = is_draft_update(&event);
                            pane.apply_chat_event(event);
                            if editor {
                                if pane.input.text.as_str() != pane.chat.draft {
                                    pane.input = TextEdit::new(pane.chat.draft.clone());
                                }
                                if !draft || before_send != pane.chat.can_send() {
                                    w.projected.set(None);
                                }
                            }

                            if structural || pane.chat.items.len() != before {
                                w.projected_items.set(None);
                                w.projected.set(None);
                            }
                        }
                    });
                }))
            });
        }
    }

    pub(super) fn project(&self, width: f32, height: f32, content: f32, sidebar_visible: bool) {
        let chat = &self.chat;
        let signature = ProjectionKey {
            revision: self.view_revision.get(),
            width: width.to_bits(),
            height: height.to_bits(),
            sidebar_visible,
            right: self.right_rail.get(),
            can_send: chat.can_send(),
            copied: self.copied_path,
            error: chat.error().is_some(),
            progress: chat.progress().is_some(),
        };
        if self.projected.replace(Some(signature)) == Some(signature) {
            return;
        }
        let current = chat.current();
        // A failed archive handoff can leave the welcome screen without a
        // selection. A single local host still owns the folder picker.
        let host = chat
            .host()
            .or_else(|| chat.hosts.first().filter(|_| !chat.multi()));
        let can_create = chat.multi() || host.is_some_and(|h| h.online);
        let busy = current.is_some_and(|c| c.busy());
        let archived = current.is_some_and(|c| c.session.setup.archived);
        let has_messages = !chat.items.is_empty();
        let session = current.map(|c| {
            let title = projected_title(c);
            json!({"id":c.id.to_string(),"number":c.id.session,"title":title,"harness":c.harness,
                "harnessId":c.session.harness,
                "archived":archived,"activity":c.session.activity,"hasMessages":has_messages})
        });
        let state = match current {
            None if !can_create && host.is_some_and(|h| chat.stopped_owner(h.id)) => "stopped",
            None if !can_create && host.is_some() => "offline",
            None => "empty",
            Some(_) if !chat.online() => {
                if host.is_some_and(|h| chat.stopped_owner(h.id)) {
                    "stopped"
                } else {
                    "offline"
                }
            }
            Some(c) if c.session.workspace.is_none() => "unbound",
            Some(_) if chat.progress().is_some() => "progress",
            Some(_) if archived => "archived",
            Some(c) if !c.available => "unavailable",
            _ => "ready",
        };
        let folder = host.map(|h| {
            let name = h.workspace_name(&chat.folder);
            if chat.multi() {
                format!("{} · {name}", h.name)
            } else {
                name
            }
        });
        let common = json!({"session":session,"busy":busy,"hasMessages":has_messages,"compact":self.narrow.get(),"sidebarVisible":sidebar_visible,"rightSidebar":self.right_rail.get(),
            "short":height<=520.,"width":content,"hasError":chat.error().is_some(),"state":state,
            "host":host.map(|h|json!({"name":h.name,"id":h.id})),
            "canArchive":chat.online() && !busy && !archived && has_messages,
            "canCreate":can_create,"approval":current.is_some_and(|c|c.session.activity==Activity::AwaitingApproval),
            "progress":chat.progress(),"folder":folder,"isolated":current.is_some_and(|c|c.session.setup.origin.is_some()),
            "retained":current.is_some_and(|c|c.session.setup.bindings.iter().any(|b|b.retained))});
        let editors:serde_json::Map<_,_>=self.panes.iter().filter_map(|(key,p)|{
            let id=key.strip_prefix("input-")?;
            Some((id.to_string(),json!({"busy":p.chat.current().is_some_and(|c|c.busy()),"canSend":p.chat.can_send(),"approval":p.chat.current().is_some_and(|c|c.session.activity==Activity::AwaitingApproval)})))
        }).collect();
        let refresh = self.projected_items.replace(Some(self.item_revision.get()))
            != Some(self.item_revision.get());
        for (&name, view) in &self.regions {
            let mut data = common.clone();
            if name == self.root()
                || name == "Composer"
                || view
                    .widgets()
                    .any(|(_, node)| matches!(node, Widget::Editor { .. }))
            {
                data["editors"] = Value::Object(editors.clone());
                data["canSend"] = json!(chat.can_send());
            }
            if name == "Composer" {
                // Old Composer exports use session.chooseHarness and session.freehandSettings
                // to bypass HarnessLabel and draw a second row. Keep both inputs on the region.
                data["harnessChoices"] = json!(chat.harness_choices());
                data["freehand"] = if chat.local_session()
                    && chat.supports(char_freehand::ID)
                    && self.freehand_dir().is_some()
                {
                    json!({"connected": self.freehand_ready, "billing": if self.freehand_api {
                        "API credits"
                    } else {
                        "ChatGPT plan"
                    }})
                } else {
                    Value::Null
                };
                data["copiedPath"] = json!(self.copied_path);
                data["worktree"]=json!(chat.worktree.as_ref().and_then(|p|{
                    let setup=&current?.session.setup;
                    if setup.started {return None}
                    Some(json!({"value":setup.options.get(&p.plugin).unwrap_or(&p.local),"local":p.local,
                        "base":p.default_base.as_ref().unwrap_or(&p.current),"current":p.current,
                        "currentBranch":p.current_branch,"branches":p.branches}))
                }));
            }
            let mut previous = view.previous.borrow_mut();
            let mut delta = serde_json::Map::new();
            for (key, value) in data.as_object().unwrap() {
                if previous.get(key) != Some(value) {
                    delta.insert(key.clone(), value.clone());
                }
            }
            *previous = data;
            if refresh {
                // Project each observer's own page and live IDs. Two views of
                // the same session must not share filters or cursor boundaries.
                let histories: serde_json::Map<_, _> = view
                    .widgets()
                    .filter_map(|(id, node)| {
                        let Widget::Conversation {
                            placement,
                            session: Some(session),
                            ..
                        } = node
                        else {
                            return None;
                        };
                        let pane = self.panes.get(&format!("{name}-{}", id.0))?;
                        let items = crate::conversation::metadata(&pane.chat);
                        Some((
                            placement.clone(),
                            json!({ "session": session, "items": items }),
                        ))
                    })
                    .collect();
                let had_histories = view.has_histories.replace(!histories.is_empty());
                if !histories.is_empty() || had_histories {
                    delta.insert("histories".into(), Value::Object(histories));
                }
                if view.follows_selection {
                    delta.insert("items".into(), crate::conversation::metadata(chat));
                }
            }
            if !delta.is_empty() {
                view.update(Value::Object(delta));
            }
        }
    }
}

pub(super) fn shortcut(e: &KeyEvent, overrides: &[Shortcut]) -> Option<(Command, String)> {
    let key = match &e.key {
        Key::Command(c) => format!(
            "Mod+{}{}",
            if e.mods.shift { "Shift+" } else { "" },
            c.to_ascii_uppercase()
        ),
        Key::Text(s) if e.mods.ctrl => format!(
            "Ctrl+{}{}",
            if e.mods.shift { "Shift+" } else { "" },
            s.to_uppercase()
        ),
        _ => return None,
    };
    if let Some(binding) = overrides.iter().find(|b| b.key.eq_ignore_ascii_case(&key)) {
        let cmd = Command::ALL
            .iter()
            .find(|(id, _)| *id == binding.command)?
            .1;
        return Some((cmd, binding.target.clone().unwrap_or_default()));
    }
    let cmd = match key.as_str() {
        "Mod+N" => Command::New,
        "Mod+O" => Command::Folder,
        "Mod+B" => Command::Toggle,
        "Mod+F" => Command::Find,
        _ => return None,
    };
    Some((cmd, String::new()))
}
