//! Session metadata for the desktop workspace. No transcript, draft contents,
//! credentials, or error reports cross the script boundary.
use super::*;
use serde_json::{Value, json};

#[derive(Default)]
pub struct Projection {
    hosts: Value,
    rows: HashMap<SessionRef, Value>,
    order: Vec<SessionRef>,
    selected: Option<SessionRef>,
    multi: bool,
    choosing: bool,
    archived: bool,
    query: String,
    has_draft: bool,
    browsing: Option<RuntimeId>,
}

fn summary(chat: &Chat, thread: &Thread, query: &str) -> Option<Value> {
    let id = thread.id;
    let s = &thread.session;
    let mut title = thread.title();
    let mut matches_draft = false;
    // SQLite synthesizes a live preview for unsent drafts. The native editor
    // already displays it. Never send each keystroke to the worker.
    if s.preview
        .as_deref()
        .is_some_and(|v| v.starts_with("Draft · "))
        && title.starts_with("Draft · ")
    {
        // Search the native preview without exposing its contents.
        matches_draft = !query.is_empty() && title.to_lowercase().contains(query);
        title = "Draft".into();
    }
    if title == "New chat" && s.preview.is_none() {
        if s.workspace.is_none() {
            title = format!("Chat #{}", id.session);
        } else if Some(id) == chat.selected && !chat.draft.is_empty() {
            title = "Draft".into();
        } else if !thread.busy() {
            return None;
        }
    }
    let host = chat.hosts.iter().find(|h| h.id == id.runtime)?;
    let workspace = s
        .workspace
        .as_deref()
        .map(|path| host.workspace_name(path))
        .unwrap_or_default();
    // Workspace IDs belong to one runtime. Keep the source project's stable
    // registration distinct from both the checkout and its display suffix.
    let project = s
        .project()
        .and_then(|path| host.workspaces.iter().find(|w| w.path == path))
        .map(|w| format!("{}/{}", w.id.runtime, w.id.workspace));
    let project_name = s
        .project()
        .map(|path| host.workspace_name(path))
        .unwrap_or_default();
    let activity = match s.activity {
        Activity::AwaitingApproval => "review",
        Activity::Running => "working",
        Activity::Interrupted => "stopped",
        Activity::Idle => "idle",
    };
    Some(json!({"id":id.to_string(),"title":title,"host":id.runtime,
        "project": project, "projectName": project_name, "created": s.id, "recent": s.updated_ms,
        "harness":s.harness,"matchesDraft":matches_draft,"archived":s.setup.archived,"workspace":workspace,"activity":activity,"unread":chat.unread.contains(&id)}))
}

impl Projection {
    pub fn update(
        &mut self,
        chat: &Chat,
        query: &str,
        choosing: bool,
        archived: bool,
        catalog: bool,
        changed: Option<SessionRef>,
    ) -> Option<Value> {
        let browsing = chat
            .browsing
            .as_ref()
            .map(|(id, _)| *id)
            .filter(|_| choosing);
        if !catalog
            && browsing == self.browsing
            && changed.is_none()
            && self.query == query
            && self.choosing == choosing
            && self.archived == archived
            && self.selected == chat.selected
            && self.has_draft != chat.draft.is_empty()
        {
            return None;
        }
        let mut delta = json!({});
        let searching = self.query != query;
        if searching {
            self.query = query.into();
            delta["query"] = json!(query);
        }
        if browsing != self.browsing {
            self.browsing = browsing;
            delta["browsing"] = json!(browsing);
        }
        let picker_changed = self.choosing != choosing;
        if picker_changed {
            self.choosing = choosing;
            delta["choosing"] = json!(choosing);
        }
        if self.archived != archived {
            self.archived = archived;
            delta["archived"] = json!(archived);
        }
        if self.multi != chat.multi() {
            self.multi = chat.multi();
            delta["multi"] = json!(self.multi);
        }
        let selection = self.selected != chat.selected;
        let draft = self.has_draft != !chat.draft.is_empty();
        self.has_draft = !chat.draft.is_empty();
        let old = self.selected;
        if selection {
            self.selected = chat.selected;
            delta["selected"] = json!(self.selected.map(|id| id.to_string()));
        }
        if catalog || picker_changed {
            let hosts = Value::Array(
                chat.hosts
                    .iter()
                    .map(|h| {
                        let state = if h.online {
                            "online"
                        } else if chat.stopped_owner(h.id) {
                            "stopped"
                        } else if h.error.is_some() {
                            "offline"
                        } else {
                            "connecting"
                        };
                        let mut host = json!({"id":h.id,"name":h.name,"state":state,"online":h.online});
                        if choosing {
                            host["workspaces"] = Value::Array(h.workspaces.iter().map(|ws|
                                json!({"id":format!("{}/{}",h.id,ws.id.workspace),"name":h.workspace_name(&ws.path)})
                            ).collect());
                        }
                        host
                    })
                    .collect(),
            );
            if self.hosts != hosts {
                self.hosts = hosts.clone();
                delta["hosts"] = hosts;
            }
        }
        let mut reorder = catalog;
        let mut upsert = Vec::new();
        if catalog || selection || draft || changed.is_some() || searching {
            let needle = query.trim().to_lowercase();
            for thread in &chat.threads {
                let id = thread.id;
                if !(catalog
                    || (searching
                        && thread
                            .session
                            .preview
                            .as_deref()
                            .is_some_and(|v| v.starts_with("Draft · ")))
                    || changed == Some(id)
                    || (selection && Some(id) == old)
                    || ((selection || draft) && Some(id) == chat.selected))
                {
                    continue;
                }
                if let Some(mut row) = summary(chat, thread, &needle) {
                    // Streaming updates the durable response time. A later
                    // draft save or search must not leak those token updates
                    // into the sidebar. Reorder when the run changes state.
                    if thread.busy()
                        && let Some(previous) = self.rows.get(&id)
                        && previous["activity"] == row["activity"]
                    {
                        row["recent"] = previous["recent"].clone();
                    }
                    if self.rows.get(&id) != Some(&row) {
                        reorder |= self.rows.insert(id, row.clone()).is_none();
                        upsert.push(row);
                    }
                } else {
                    reorder |= self.rows.remove(&id).is_some();
                }
            }
        }
        if !upsert.is_empty() {
            delta["upsert"] = Value::Array(upsert);
        }
        if reorder {
            let order: Vec<_> = chat
                .threads
                .iter()
                .map(|t| t.id)
                .filter(|id| self.rows.contains_key(id))
                .collect();
            if self.order != order {
                delta["order"] = json!(order.iter().map(ToString::to_string).collect::<Vec<_>>());
                self.order = order;
            }
            if catalog && self.rows.len() != self.order.len() {
                let ids: HashSet<_> = self.order.iter().copied().collect();
                self.rows.retain(|id, _| ids.contains(id));
            }
        }
        (!delta.as_object().unwrap().is_empty()).then_some(delta)
    }
}
