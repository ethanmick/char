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
        Ok(Self::drive(chat, driver))
    }

    fn drive(chat: Chat, driver: char_chat::Driver) -> Self {
        let (tx, events) = mpsc::channel();
        let worker = thread::spawn(move || {
            driver(Box::new(move |event| {
                let _ = tx.send(event);
            }))
        });
        Self {
            chat,
            events,
            worker,
        }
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
fn independent_panes_can_follow_the_same_session_then_diverge() -> Result<()> {
    let home = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let mut primary = Client::open(home.path(), project.path())?;
    let first = primary.chat.selected.unwrap();
    let (chat, driver) = primary.chat.observe(first)?;
    let mut pane = Client::drive(chat, driver);
    pane.until(|c| !c.loading());
    assert_eq!(pane.chat.selected, Some(first));
    primary.chat.edit("permission".into());
    pane.until(|c| c.draft == "permission");
    primary.chat.send();
    for view in [&mut primary, &mut pane] {
        view.until(|c| c.current().unwrap().session.activity == Activity::AwaitingApproval);
    }
    assert_eq!(primary.chat.items, pane.chat.items);
    // Selecting a different session in the second pane leaves the first
    // approval actionable. Only the bound conversation receives its answer.
    pane.chat.new_chat(other.path().into());
    pane.until(|c| c.selected != Some(first));
    let second = pane.chat.selected.unwrap();
    assert_eq!(first.runtime, second.runtime);
    pane.chat.edit("other draft".into());
    primary.until(|c| c.host().unwrap().workspaces.len() == 2);
    assert_eq!(primary.chat.selected, Some(first));
    assert!(primary.chat.draft.is_empty());
    primary.chat.decide(false);
    primary.until(|c| !c.current().unwrap().busy());
    pane.until(|c| c.unread.contains(&first));
    assert_eq!(pane.chat.selected, Some(second));
    assert!(pane.chat.items.is_empty());
    assert_eq!(pane.chat.draft, "other draft");
    let (chat, driver) = primary.chat.observe(second)?;
    let mut mirror = Client::drive(chat, driver);
    mirror.until(|c| c.draft == "other draft");
    mirror.close();
    pane.chat.send();
    pane.until(|c| !c.current().unwrap().busy() && !c.items.is_empty());
    assert_eq!(primary.chat.items.last().unwrap().text, "Read skipped.");
    pane.chat.archive();
    pane.until(|c| !c.pending() && !c.loading());
    assert_eq!(pane.chat.selected, Some(second));
    assert!(pane.chat.current().unwrap().session.setup.archived);
    assert_eq!(primary.chat.selected, Some(first));
    pane.close();
    primary.close();
    Ok(())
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
    client.until(|c| !c.pending() && !c.current().unwrap().busy());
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
    c.chat.edit("permission".into());
    c.chat.send();
    c.until(|chat| chat.current().unwrap().session.activity == Activity::AwaitingApproval);
    // Hold the remote open until after we have answered the local request.
    c.chat.create(c.chat.hosts[1].workspaces[0].id);
    c.chat.decide(false);
    assert!(c.chat.pending());
    let mut late = None;
    while late.is_none() || c.chat.current().unwrap().busy() {
        let event = c.events.recv_timeout(Duration::from_secs(3)).unwrap();
        if matches!(&event, Event::Open(id, _) if id.runtime == runtime) {
            late = Some(event);
        } else {
            c.chat.apply(event);
        }
    }
    c.chat.apply(late.unwrap());
    assert_eq!(c.chat.selected, Some(local_id));
    assert_eq!(c.chat.items.last().unwrap().text, "Read skipped.");
    let remote_id = c
        .chat
        .threads
        .iter()
        .find(|t| t.id.runtime == runtime)
        .unwrap()
        .id;
    c.chat.select(remote_id);
    c.until(|chat| chat.selected == Some(remote_id));
    assert_ne!(local_id, remote_id);
    assert_eq!(local_id.session, remote_id.session);
    let (chat, driver) = c.chat.observe(remote_id)?;
    let mut remote_view = Client::drive(chat, driver);
    remote_view.until(|chat| !chat.loading());
    assert_eq!(remote_view.chat.hosts.len(), 1);
    assert_eq!(remote_view.chat.hosts[0].id, runtime);
    assert!(remote_view.chat.observe(local_id).is_err());
    c.chat.edit("perm".into());
    c.chat.edit("permission".into());
    c.chat.send();
    // A pending send on the Mini must not prevent opening another runtime.
    c.chat.select(local_id);
    c.until(|chat| chat.selected == Some(local_id));
    c.until(|chat| {
        chat.threads
            .iter()
            .any(|t| t.id == remote_id && t.session.activity == Activity::AwaitingApproval)
    });
    remote_view
        .until(|chat| chat.current().unwrap().session.activity == Activity::AwaitingApproval);
    assert_eq!(remote_view.chat.items.last().unwrap().kind, Kind::Approval);
    assert_eq!(c.chat.selected, Some(local_id));
    remote_view.close();
    c.chat.select(remote_id);
    c.until(|chat| chat.selected == Some(remote_id));
    drop(listener);
    drop(remote);
    while c.chat.hosts[1].online {
        c.chat
            .apply(c.events.recv_timeout(Duration::from_secs(3)).unwrap());
    }
    assert!(!c.chat.online());
    c.chat.decide(true);
    assert!(!c.chat.pending());
    assert_eq!(c.chat.items.last().unwrap().kind, Kind::Approval);
    c.chat.select(local_id);
    c.until(|chat| chat.selected == Some(local_id));
    assert_eq!(c.chat.items.last().unwrap().text, "Read skipped.");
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
    // A background owner failure stays discoverable without blocking the Mini.
    c.chat.apply(Event::Offline(
        local_id.runtime,
        char_api::Failure::new("sqlite.commit", "Database unavailable.", "test fault"),
    ));
    assert!(
        c.chat
            .error()
            .unwrap()
            .message
            .contains("Local work stopped")
    );
    c.chat.dismiss();
    assert!(c.chat.error().is_none());
    c.chat.show_stopped_owner(local_id.runtime);
    assert_eq!(c.chat.error().unwrap().site, "sqlite.commit");
    c.chat.dismiss();
    c.chat.edit("still connected".into());
    c.chat.send();
    c.until(|chat| chat.items.iter().any(|item| item.text == "still connected"));
    c.until(|chat| !chat.current().unwrap().busy());
    let folder = c.chat.folder.clone();
    c.chat.archive();
    c.until(|chat| chat.selected != Some(remote_id));
    assert_eq!(c.chat.selected.unwrap().runtime, runtime);
    assert_eq!(c.chat.folder, folder);
    assert!(c.chat.items.is_empty());
    c.close();
    Ok(())
}

#[test]
fn moved_project_after_archive_leaves_the_workspace_chooser_usable() -> Result<()> {
    let home = tempfile::tempdir().unwrap();
    let project = home.path().join("Project");
    let moved = home.path().join("Moved");
    std::fs::create_dir(&project).unwrap();
    let mut client = Client::open(home.path(), &project)?;
    client.chat.edit("Archive me".into());
    client.chat.send();
    client.until(|c| !c.pending() && !c.current().unwrap().busy());
    std::fs::rename(project, &moved).unwrap();
    client.chat.archive();
    while client.chat.error().is_none() {
        client
            .chat
            .apply(client.events.recv_timeout(Duration::from_secs(3)).unwrap());
    }
    assert_eq!(client.chat.error().unwrap().site, "host.workspace");
    assert!(client.chat.selected.is_none() && client.chat.items.is_empty());
    assert!(client.chat.folder.as_os_str().is_empty());
    client.chat.new_chat(moved.clone());
    client.until(|c| c.current().is_some());
    assert_eq!(client.chat.folder, moved.canonicalize().unwrap());
    client.close();
    Ok(())
}

#[test]
fn losing_the_host_while_opening_the_replacement_keeps_the_error_visible() -> Result<()> {
    let home = tempfile::tempdir().unwrap();
    let mut client = Client::open(home.path(), home.path())?;
    let id = client.chat.selected.unwrap();
    client.chat.edit("Archive me".into());
    client.chat.send();
    client.until(|c| !c.pending() && !c.current().unwrap().busy());
    client.chat.archive();
    client.until(|c| c.loading() && c.current().unwrap().session.setup.archived);
    client.chat.apply(Event::Offline(
        id.runtime,
        char_api::Failure::new("test.offline", "Host offline.", "fixture"),
    ));
    assert!(client.chat.selected.is_none() && client.chat.items.is_empty());
    assert_eq!(client.chat.error().unwrap().site, "test.offline");
    assert!(
        client
            .chat
            .error()
            .unwrap()
            .message
            .contains("Local work stopped")
    );
    client.close();
    Ok(())
}

#[test]
fn committed_archive_keeps_a_cleanup_warning_visible_in_the_new_chat() -> Result<()> {
    for open_fails in [false, true] {
        let home = tempfile::tempdir().unwrap();
        let mut client = Client::open(home.path(), home.path())?;
        let id = client.chat.selected.unwrap();
        client.chat.edit("Archive me".into());
        client.chat.send();
        client.until(|c| !c.pending() && !c.current().unwrap().busy());
        client.chat.archive();
        while client.chat.selected == Some(id) {
            let mut event = client.events.recv_timeout(Duration::from_secs(3)).unwrap();
            if let Event::Changed(_, session, change, _) = &mut event
                && session.setup.archived
            {
                *change = Some(char_api::Change::CleanupFailed(char_api::Failure::new(
                    "test.cleanup",
                    "Cleanup failed.",
                    "fixture",
                )));
            }
            if open_fails && matches!(event, Event::Open(..)) {
                event = Event::OpenError(
                    id.runtime,
                    char_api::Failure::new("host.workspace", "Choose a folder.", "fixture"),
                );
            }
            client.chat.apply(event);
        }
        if open_fails {
            assert_eq!(client.chat.error().unwrap().site, "host.workspace");
            client.chat.dismiss();
        }
        assert_eq!(client.chat.error().unwrap().site, "test.cleanup");
        client.chat.dismiss();
        assert!(client.chat.error().is_none());
        client.close();
    }
    Ok(())
}

#[test]
fn failed_navigation_from_an_archived_chat_keeps_the_selection() -> Result<()> {
    let home = tempfile::tempdir().unwrap();
    let mut client = Client::open(home.path(), home.path())?;
    let id = client.chat.selected.unwrap();
    client.chat.edit("Still readable".into());
    client.chat.send();
    client.until(|c| !c.pending() && !c.current().unwrap().busy());
    client.chat.archive();
    client.until(|c| c.selected != Some(id));
    client.chat.select(id);
    client.until(|c| c.selected == Some(id));
    assert!(client.chat.current().unwrap().session.setup.archived);
    let items = client.chat.items.clone();
    client.chat.new_chat(home.path().join("missing"));
    while client.chat.error().is_none() {
        client
            .chat
            .apply(client.events.recv_timeout(Duration::from_secs(3)).unwrap());
    }
    assert_eq!(client.chat.selected, Some(id));
    assert_eq!(client.chat.items, items);
    assert!(
        !client
            .chat
            .error()
            .unwrap()
            .message
            .contains("Chat archived.")
    );
    client.chat.dismiss();
    client.chat.new_chat(home.path().join("missing"));
    client.chat.apply(Event::Offline(
        id.runtime,
        char_api::Failure::new("test.offline", "Host offline.", "fixture"),
    ));
    assert_eq!(client.chat.selected, Some(id));
    assert_eq!(client.chat.items, items);
    client.close();
    Ok(())
}

#[test]
fn edits_after_send_wait_for_the_accepted_draft_version() -> Result<()> {
    for wait_for_save in [false, true] {
        let home = tempfile::tempdir().unwrap();
        let mut c = Client::open(home.path(), home.path())?;
        c.chat.edit("first".into());
        if wait_for_save {
            c.until(|c| c.current().unwrap().session.guard.draft == 1);
        }
        c.chat.send();
        assert!(c.chat.draft.is_empty());
        c.chat.edit("n".into());
        c.chat.edit("next".into());
        c.until(|c| !c.pending() && c.current().unwrap().session.guard.draft == 3);
        assert_eq!(c.chat.draft, "next");
        assert_eq!(c.chat.items[0].text, "first");
        c.close();
        let c = Client::open(home.path(), home.path())?;
        assert_eq!(c.chat.draft, "next");
        assert!(!c.chat.conflict());
        c.close();
    }
    Ok(())
}

#[test]
fn failed_control_does_not_interrupt_a_save() -> Result<()> {
    let home = tempfile::tempdir().unwrap();
    let mut c = Client::open(home.path(), home.path())?;
    c.chat.stop(); // Idle, so this request will be rejected.
    c.chat.edit("keep this".into());
    while c.chat.pending() {
        c.chat
            .apply(c.events.recv_timeout(Duration::from_secs(3)).unwrap());
    }
    assert!(c.chat.error().is_some());
    assert!(!c.chat.conflict());
    c.chat.dismiss();
    c.until(|c| c.current().unwrap().session.guard.draft == 1);
    assert_eq!(c.chat.draft, "keep this");
    c.close();
    Ok(())
}

#[test]
fn worktree_configuration_survives_restarts_and_new_chat_uses_the_project() -> Result<()> {
    let home = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();
    let folder = project.path().canonicalize().unwrap();
    for args in [
        &["init", "-b", "main"][..],
        &["commit", "--allow-empty", "-m", "initial"],
        &["branch", "feature"],
    ] {
        assert!(
            std::process::Command::new("git")
                .current_dir(&folder)
                .args([
                    "-c",
                    "user.name=Test",
                    "-c",
                    "user.email=test@example.org",
                    "-c",
                    "commit.gpgsign=false",
                    "-c",
                    "core.hooksPath=/dev/null"
                ])
                .args(args)
                .output()
                .unwrap()
                .status
                .success()
        );
    }
    let mut client = Client::open(home.path(), &folder)?;
    let project_id = client.chat.host().unwrap().workspaces[0].id;
    let id = client.chat.selected.unwrap();
    assert_eq!(
        client
            .chat
            .worktree
            .as_ref()
            .unwrap()
            .current_branch
            .as_deref(),
        Some("main")
    );
    let base = client
        .chat
        .worktree
        .as_ref()
        .unwrap()
        .branches
        .iter()
        .find(|(_, name)| name == "feature")
        .unwrap()
        .0
        .clone();
    client.chat.configure(base.clone());
    client.until(|c| !c.pending());
    client.chat.edit("review".into());
    client.close();
    let mut client = Client::open(home.path(), &folder)?;
    assert_eq!(
        client.chat.current().unwrap().session.setup.options[char_host::worktree::ID],
        base
    );
    assert!(!home.path().join("worktrees").exists());
    client.chat.send();
    client.until(|c| !c.pending() && !c.current().unwrap().busy());
    assert_eq!(client.chat.folder, folder);
    let cwd = client
        .chat
        .current()
        .unwrap()
        .session
        .workspace
        .clone()
        .unwrap();
    assert_ne!(cwd, folder);
    let mut projection = char_chat::sidebar::Projection::default();
    let snapshot = projection
        .update(&client.chat, "", false, true, None)
        .unwrap();
    let row = &snapshot["upsert"][0];
    assert_eq!(
        row["project"],
        format!("{}/{}", project_id.runtime, project_id.workspace)
    );
    assert_eq!(
        row["projectName"],
        folder.file_name().unwrap().to_string_lossy().as_ref()
    );
    assert_eq!(row["created"], id.session);
    assert!(row["recent"].as_i64().unwrap() > 0);
    assert!(!snapshot.to_string().contains(folder.to_str().unwrap()));
    client.chat.new_chat(client.chat.folder.clone());
    client.until(|c| c.selected != Some(id));
    let next = &client.chat.current().unwrap().session;
    assert_eq!(next.setup.options[char_host::worktree::ID], "HEAD");
    assert_eq!(next.workspace.as_ref(), Some(&folder));
    client.chat.select(id);
    client.until(|c| c.selected == Some(id));
    client.chat.archive();
    client.until(|c| c.selected != Some(id));
    assert_eq!(client.chat.folder, folder);
    assert_eq!(client.chat.selected.unwrap().runtime, id.runtime);
    assert!(client.chat.items.is_empty() && client.chat.draft.is_empty());
    assert!(!cwd.exists());
    let delta = projection
        .update(&client.chat, "", false, false, Some(id))
        .unwrap();
    assert_eq!(delta["order"], serde_json::json!([]));
    client.chat.select(id);
    client.until(|c| c.selected == Some(id));
    assert!(client.chat.current().unwrap().session.setup.archived);
    client.chat.restore();
    client.until(|c| !c.pending());
    assert!(cwd.exists());
    client.close();
    Ok(())
}
