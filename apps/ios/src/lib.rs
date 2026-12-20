//! Phone client model. No window, transport implementation or embedded host.
pub mod setup;
use char_api::{
    Failure, Result,
    client::{RuntimeId, Uuid},
};
use char_chat::{Chat, Driver, Event};
use char_client::directory::{Host, Pairing};
use char_ui_rune::shared::Disclosures;
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, fs, path::PathBuf, sync::Arc};

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq, Debug)]
pub struct Recent {
    pub runtime: RuntimeId,
    pub path: PathBuf,
}
#[derive(Default, Clone, Serialize, Deserialize)]
struct Saved {
    hosts: Vec<Host>,
    recent: Vec<Recent>,
    request: Option<String>,
}
impl Saved {
    fn remember(&mut self, folder: Recent) {
        self.recent.retain(|r| r != &folder);
        self.recent.insert(0, folder);
        self.recent.truncate(10);
    }
}
fn storage(e: impl ToString) -> Failure {
    Failure::new(
        "phone.settings",
        "Can’t access saved runtimes and folders. Check available storage and reopen Char.",
        e,
    )
}

pub struct Phone {
    views: setup::Catalog,
    pub chat: Chat,
    pub disclosures: Disclosures,
    path: PathBuf,
    saved: Saved,
    connector: Arc<dyn Pairing>,
    active: HashMap<RuntimeId, Uuid>,
}
pub struct Connection(pub RuntimeId, pub Uuid, pub Driver);
impl Phone {
    pub fn load(home: PathBuf, connector: Arc<dyn Pairing>) -> Result<Self> {
        fs::create_dir_all(&home).map_err(storage)?;
        let path = home.join("phone.json");
        let saved = match fs::read(&path) {
            Ok(data) => serde_json::from_slice(&data).map_err(storage)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Saved::default(),
            Err(e) => return Err(storage(e)),
        };
        Ok(Self {
            views: setup::Catalog::default(),
            path,
            saved,
            chat: Chat::default(),
            disclosures: Disclosures::default(),
            connector,
            active: HashMap::new(),
        })
    }
    fn save(&mut self, next: Saved) -> Result<()> {
        let tmp = self.path.with_extension("tmp");
        fs::write(&tmp, serde_json::to_vec(&next).map_err(storage)?).map_err(storage)?;
        fs::rename(tmp, &self.path).map_err(storage)?;
        self.saved = next;
        Ok(())
    }
    fn start(&mut self, host: Host) -> Connection {
        let token = Uuid::new_v4();
        let runtime = host.runtime;
        self.active.insert(runtime, token);
        Connection(
            runtime,
            token,
            self.chat.add_host(host, self.connector.clone()),
        )
    }
    pub fn restore(&mut self) -> Vec<Connection> {
        self.saved
            .hosts
            .clone()
            .into_iter()
            .map(|h| self.start(h))
            .collect()
    }
    pub fn command(&mut self) -> Result<String> {
        if self.saved.request.is_none() {
            let mut next = self.saved.clone();
            next.request = Some(self.connector.begin()?);
            self.save(next)?;
        }
        Ok(self
            .connector
            .command(self.saved.request.as_deref().unwrap()))
    }
    pub fn pair(&mut self, code: &str) -> Result<Connection> {
        let mut host = self
            .connector
            .finish(self.saved.request.as_deref().unwrap_or_default(), code)?;
        if self.active.contains_key(&host.runtime) {
            return Err(Failure::new(
                "phone.duplicate",
                "This runtime is already paired. Open it from Chats.",
                "duplicate runtime ID",
            ));
        }
        let mut next = self.saved.clone();
        if next.hosts.iter().any(|h| h.name == host.name) {
            host.name = format!("{} · {}", host.name, &host.runtime.to_string()[..6]);
        }
        next.hosts.push(host.clone());
        next.request = None;
        self.save(next)?;
        Ok(self.start(host))
    }
    pub fn forget(&mut self, id: RuntimeId) -> Result<()> {
        let Some(host) = self.saved.hosts.iter().find(|h| h.runtime == id).cloned() else {
            return Ok(());
        };
        let mut next = self.saved.clone();
        next.hosts.retain(|h| h.runtime != id);
        next.recent.retain(|r| r.runtime != id);
        self.connector.forget(&host)?;
        self.save(next)?;
        self.active.remove(&id);
        self.views.forget(id);
        self.chat.forget(id);
        Ok(())
    }
    pub fn recent(&self) -> &[Recent] {
        &self.saved.recent
    }
    pub fn receive(&mut self, id: RuntimeId, token: Uuid, mut event: Event) -> bool {
        if self.active.get(&id) != Some(&token) {
            return false;
        }
        let opened = if let Event::Open(target, _) = &event {
            Some(*target)
        } else {
            None
        };
        if let Event::CommandError(_, failure) = &mut event
            && failure.site == "freehand.setup"
        {
            let host = self
                .chat
                .hosts
                .iter()
                .find(|h| h.id == id)
                .map_or("the paired computer", |h| h.name.as_str());
            failure.message = format!("Set up Freehand in Char on {host}, then send again.");
        }
        self.views.observe(&mut self.chat, id, &event);
        self.disclosures.apply(&mut self.chat, event);
        if opened.is_some()
            && opened == self.chat.selected
            && !self.chat.folder.as_os_str().is_empty()
        {
            let mut next = self.saved.clone();
            next.remember(Recent {
                runtime: id,
                path: self.chat.folder.clone(),
            });
            if let Err(e) = self.save(next) {
                self.chat.global = Some(e);
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ten_distinct_runtime_paths_in_last_used_order() {
        let mut s = Saved::default();
        let a = Uuid::new_v4();
        let b = Uuid::new_v4();
        for n in 0..12 {
            s.remember(Recent {
                runtime: a,
                path: format!("/{n}").into(),
            });
        }
        for runtime in [a, b, a] {
            s.remember(Recent {
                runtime,
                path: "/7".into(),
            });
        }
        assert_eq!(s.recent.len(), 10);
        assert_eq!(s.recent[0].runtime, a);
        assert_eq!(s.recent[1].runtime, b);
        assert_eq!(s.recent[9].path, PathBuf::from("/3"));
    }
}
