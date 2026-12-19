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
        let cfg = char_host::Config {
            default_harness: char_scripted::ID.into(),
            tick_ms: 4,
            ..Default::default()
        };
        let local = char_host::embed(home, folder, runtime, cfg, false)?;
        let (routes, catalog, snapshot, driver) =
            char_host::workspace(local, folder, Default::default())?;
        let chat = Chat::attach(routes, catalog, snapshot);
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
    assert_eq!(client.chat.folder, b.path().canonicalize().unwrap());
    client.chat.edit("draft in B".into());
    client.chat.select(first);
    client.until(|c| c.selected == Some(first));
    assert_eq!(client.chat.folder, a.path().canonicalize().unwrap());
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

#[test]
fn routing_survives_a_host_restart_and_keeps_equal_ids_separate() -> Result<()> {
    use char_client::directory::{Connector, Directory, Host};
    use std::sync::Arc;

    struct Socket(std::path::PathBuf);
    impl Connector for Socket {
        fn connect(&self, _: &Host) -> Result<char_client::Client> {
            char_host::attach(&self.0)
        }
    }
    fn launch(home: &Path) -> Result<char_host::Owner> {
        let (mut runtime, _) = char_host::open(home)?;
        if runtime.capabilities(char_scripted::ID).is_err() {
            runtime.register(char_scripted::Scripted)?;
        }
        let config = char_host::Config {
            default_harness: char_scripted::ID.into(),
            tick_ms: 3,
            ..Default::default()
        };
        char_host::Owner::start(runtime, &config, &[home.into()])
    }
    let laptop = tempfile::tempdir().unwrap();
    let mini = tempfile::tempdir().unwrap();
    let local = launch(laptop.path())?;
    let remote = launch(mini.path())?;
    let listener = remote.share(mini.path())?;
    let first = local.handle.attach()?;
    let catalog = first.catalog()?;
    let host = Host {
        name: "Mini".into(),
        runtime: remote.handle.attach()?.runtime,
        connector: "fixture".into(),
        destination: String::new(),
        executable: String::new(),
        profile: None,
    };
    let runtime = host.runtime;
    let (routes, driver) = char_client::routes::route(
        first,
        true,
        Directory(vec![host]),
        Arc::new(Socket(mini.path().into())),
        None,
        || panic!("local host remained live"),
    );
    let chat = Chat::attach(routes, catalog, None);
    let (tx, events) = mpsc::channel();
    let worker = thread::spawn(move || {
        driver(Box::new(move |event| {
            let _ = tx.send(event);
        }))
    });
    let mut c = Client {
        chat,
        events,
        worker,
    };
    c.until(|chat| chat.hosts[1].online);
    assert!(c.chat.threads.is_empty());
    c.chat.create(c.chat.hosts[0].workspaces[0].id);
    c.until(|chat| chat.current().is_some());
    let local_id = c.chat.selected.unwrap();
    c.chat.create(c.chat.hosts[1].workspaces[0].id);
    c.until(|chat| chat.selected != Some(local_id));
    let remote_id = c.chat.selected.unwrap();
    assert_ne!(local_id, remote_id);
    assert_eq!(local_id.session, remote_id.session);
    c.chat.edit("perm".into());
    c.chat.edit("permission".into());
    c.chat.send();
    c.until(|chat| chat.current().unwrap().session.activity == Activity::AwaitingApproval);
    drop(listener);
    drop(remote);
    while c.chat.hosts[1].online {
        c.chat
            .apply(c.events.recv_timeout(Duration::from_secs(3)).unwrap());
    }
    assert!(!c.chat.online());
    c.chat.decide(true);
    assert!(!c.chat.pending);
    assert_eq!(c.chat.items.last().unwrap().kind, Kind::Approval);
    c.chat.select(local_id);
    c.until(|chat| chat.selected == Some(local_id));
    assert!(c.chat.items.is_empty());
    let remote = launch(mini.path())?;
    let _listener = remote.share(mini.path())?;
    c.chat.retry(runtime);
    c.until(|chat| chat.hosts[1].online);
    c.chat.select(remote_id);
    c.until(|chat| chat.selected == Some(remote_id));
    assert_eq!(
        c.chat.current().unwrap().session.activity,
        Activity::Interrupted
    );
    assert!(!c.chat.items.iter().any(|item| item.kind == Kind::Decision));
    c.close();
    Ok(())
}
