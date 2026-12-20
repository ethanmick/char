//! The native owner supplies choices, checks revisions and dispatches commands.
//! JS has no reference to Phone, transport, message history, draft or keychain.
use super::*;
use char_api::client::{MAX_VIEW_BYTES, SessionRef, ViewBundle, ViewSpec, view_digest};
use char_views::{Node, Output, Press};
use serde_json::json;
use std::sync::mpsc::SyncSender;

fn supported(spec: &ViewSpec) -> bool {
    spec.platform == "ios" && spec.sdk == 1 && spec.slot == "composer.setup"
}

#[derive(Default)]
pub(super) struct Catalog(HashMap<RuntimeId, Vec<ViewBundle>>);
impl Catalog {
    pub fn forget(&mut self, id: RuntimeId) {
        self.0.remove(&id);
    }
    pub fn observe(&mut self, chat: &mut Chat, id: RuntimeId, event: &Event) {
        match event {
            Event::Connected(c) if c.runtime == id => {
                let cache = self.0.entry(id).or_default();
                cache.retain(|b| c.views.contains(&b.spec));
                if c.views.iter().any(supported) {
                    chat.watch_views(
                        id,
                        "ios",
                        1,
                        cache.iter().map(|b| b.spec.digest.clone()).collect(),
                    );
                }
            }
            Event::Views(runtime, bundles) if *runtime == id => {
                let cache = self.0.entry(id).or_default();
                let mut next = Vec::new();
                for b in bundles.iter().filter(|b| supported(&b.spec)).take(16) {
                    if let Some(source) = &b.source {
                        if source.len() <= MAX_VIEW_BYTES && view_digest(source) == b.spec.digest {
                            next.push(b.clone());
                        }
                    } else if let Some(prev) = cache.iter().find(|prev| prev.spec == b.spec) {
                        next.push(prev.clone());
                    }
                }
                *cache = next;
            }
            _ => {}
        }
    }
}

#[derive(PartialEq, Eq)]
struct Key {
    target: SessionRef,
    setup: i64,
    digest: String,
}

#[derive(Default)]
pub struct Slot {
    key: Option<Key>,
    generation: u64,
    sender: Option<SyncSender<Press>>,
    pub tree: Option<Node>,
    pub busy: bool,
    pub failed: bool,
}

impl Slot {
    pub fn generation(&self) -> u64 {
        self.generation
    }
    pub fn clear(&mut self) {
        *self = Self {
            generation: self.generation + 1,
            ..Self::default()
        };
    }
    pub fn sync(&mut self, phone: &Phone, publish: impl Fn(u64, Output) + Send + 'static) {
        let chat = &phone.chat;
        let Some(thread) = chat
            .current()
            .filter(|t| chat.online() && !t.session.setup.started && !t.session.setup.archived)
        else {
            self.clear();
            return;
        };
        let Some(picker) = &chat.worktree else {
            self.clear();
            return;
        };
        let Some(bundle) = phone
            .views
            .0
            .get(&thread.id.runtime)
            .and_then(|list| list.iter().find(|b| b.spec.plugin == picker.plugin))
        else {
            self.clear();
            return;
        };
        let key = Key {
            target: thread.id,
            setup: thread.session.guard.setup,
            digest: bundle.spec.digest.clone(),
        };
        if self.key.as_ref() == Some(&key) {
            return;
        }
        self.clear();
        self.key = Some(key);
        let generation = self.generation;
        let props = json!({
            "value":thread.session.setup.options.get(&picker.plugin).unwrap_or(&picker.local),
            "defaultValue":picker.default_base.as_ref().unwrap_or(&picker.current),
            "local":picker.local
        });
        self.sender = char_views::mount(bundle.source.clone().unwrap(), props, move |result| {
            publish(generation, result)
        })
        .ok();
        self.failed = self.sender.is_none();
    }
    pub fn press(&mut self, generation: u64, event: Press) {
        if self.generation == generation
            && !self.busy
            && let Some(tx) = &self.sender
        {
            self.busy = tx.try_send(event).is_ok();
        }
    }
    pub fn receive(&mut self, chat: &mut Chat, generation: u64, result: Output) {
        if generation != self.generation {
            return;
        }
        let Some(key) = &self.key else { return };
        let Some(thread) = chat.current().filter(|t| {
            t.id == key.target
                && t.session.guard.setup == key.setup
                && !t.session.setup.started
                && !t.session.setup.archived
        }) else {
            return;
        };
        let pressed = std::mem::take(&mut self.busy);
        if let Ok(frame) = result {
            if let Some(value) = frame.configure {
                if pressed
                    && let Some(p) = &chat.worktree
                    && (value == p.local || p.branches.iter().any(|(id, _)| id == &value))
                {
                    if thread.session.setup.options.get(&p.plugin) != Some(&value) {
                        chat.configure(value);
                    }
                } else {
                    self.reject();
                    return;
                }
            }
            self.tree = Some(frame.tree);
        } else {
            self.reject();
        }
    }
    fn reject(&mut self) {
        self.tree = None;
        self.sender = None;
        self.failed = true;
    }
}
