//! Exercise the desktop's application boundary without a renderer or a model.
use char_api::{Activity, Kind, Result};
use char_chat::{Chat, Event, ThreadDisplay};
use std::{
    path::Path,
    sync::mpsc::{self, Receiver},
    thread,
    time::Duration,
};

struct Client {
    chat: Chat,
    events: Receiver<Event>,
    worker: thread::JoinHandle<()>,
}
impl Client {
    fn open(home: &Path, folder: &Path) -> Result<Self> {
        let (mut runtime, _) = char_host::open(home)?;
        if runtime.capabilities(char_scripted::ID).is_err() {
            runtime.register(char_scripted::Scripted)?;
        }
        let (client, first, driver) = char_host::connect(
            runtime,
            char_scripted::ID.into(),
            folder.into(),
            Duration::from_millis(4),
            char_host::name,
        )?;
        let chat = Chat::attach(client, folder.into(), first);
        let (tx, events) = mpsc::channel();
        let worker = thread::spawn(move || {
            driver(Box::new(move |event| {
                let _ = tx.send(event);
            }))
        });
        Ok(Self {
            chat,
            events,
            worker,
        })
    }

    fn until(&mut self, ready: impl Fn(&Chat) -> bool) {
        for _ in 0..200 {
            if ready(&self.chat) {
                return;
            }
            let event = self
                .events
                .recv_timeout(Duration::from_secs(3))
                .expect("no response from host");
            self.chat.apply(event);
            assert!(self.chat.error().is_none(), "{:?}", self.chat.error());
        }
        panic!("script never settled")
    }

    fn close(mut self) {
        self.chat.disconnect();
        self.worker.join().unwrap();
    }
}

#[test]
fn sessions_keep_their_folder_drafts_and_approvals_when_switching() -> Result<()> {
    let home = tempfile::tempdir().unwrap();
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let mut client = Client::open(home.path(), a.path())?;
    let first = client.chat.selected.unwrap();
    client.chat.edit("permission".into());
    client.chat.send();
    client.until(|c| c.current().unwrap().session.activity == Activity::AwaitingApproval);
    client.chat.new_chat(b.path().into());
    client.until(|c| c.selected != Some(first));
    let second = client.chat.selected.unwrap();
    assert_eq!(client.chat.folder, b.path());
    client.chat.edit("draft in B".into());
    client.chat.select(first);
    client.until(|c| c.selected == Some(first));
    assert_eq!(client.chat.folder, a.path());
    assert_eq!(client.chat.items.last().unwrap().kind, Kind::Approval);
    client.chat.decide(false);
    client.until(|c| !c.current().unwrap().busy());
    assert_eq!(client.chat.items.last().unwrap().text, "Read skipped.");
    client.close();
    let reopened = Client::open(home.path(), b.path())?;
    assert_eq!(reopened.chat.selected, Some(second));
    assert_eq!(reopened.chat.draft, "draft in B");
    assert!(reopened.chat.items.is_empty());
    reopened.close();
    Ok(())
}

#[test]
fn work_continues_offscreen_and_does_not_leak_into_the_active_chat() -> Result<()> {
    let home = tempfile::tempdir().unwrap();
    let mut client = Client::open(home.path(), home.path())?;
    let first = client.chat.selected.unwrap();
    client.chat.edit("slow".into());
    client.chat.send();
    client.until(|c| c.items.len() >= 2);
    client.chat.edit("focus".into());
    client.chat.send();
    client.until(|c| c.items.iter().any(|i| i.kind == Kind::Steering));
    client.chat.new_chat(home.path().into());
    client.until(|c| c.selected != Some(first) && c.unread.contains(&first));
    assert!(client.chat.items.is_empty());
    client.chat.select(first);
    client.until(|c| c.selected == Some(first));
    assert!(client.chat.items.last().unwrap().text.contains("focus"));
    assert!(!client.chat.unread.contains(&first));
    client.chat.edit("slow".into());
    client.chat.send();
    client.until(|c| c.current().unwrap().busy());
    client.chat.stop();
    client.until(|c| !c.pending && !c.current().unwrap().busy());
    assert_eq!(client.chat.items.last().unwrap().text, "Stopped");
    client.close();
    Ok(())
}
