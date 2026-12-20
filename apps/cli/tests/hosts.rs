//! Exercise the same client against a native host, the socket and a separate CLI process.
use char_api::{client::*, *};
use char_client::Client;
use char_host::{Config, Owner};
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command as Process, Stdio},
    thread,
    time::{Duration, Instant},
};
use tempfile::tempdir;

fn start(home: &Path) -> Result<Owner> {
    let (runtime, _) = char_host::open(home)?;
    Owner::start(
        runtime,
        &Config {
            tick_ms: 2,
            default_harness: char_scripted::ID.into(),
            ..Default::default()
        },
        &[home.into()],
    )
}
fn create(client: &Client, op: Uuid) -> Result<SessionRef> {
    let c = client.catalog()?;
    client.create(c.workspaces[0].id, &c.default_harness, "Shared", op)
}
fn wait(client: &Client, id: SessionRef, activity: Activity) -> Result<Snapshot> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let s = client.open(id.session)?;
        if s.session.activity == activity {
            return Ok(s);
        }
        assert!(Instant::now() < deadline, "{:?}", s.session);
        thread::sleep(Duration::from_millis(5));
    }
}
fn submit(text: &str) -> Command {
    Command::Submit(Input::Message(text.into()))
}

#[test]
fn duplicate_work_is_reconciled_after_lost_ack_and_restart() -> Result<()> {
    let home = tempdir().unwrap();
    let ops = (Uuid::new_v4(), Uuid::new_v4());
    let id = {
        let owner = start(home.path())?;
        let _server = owner.share(home.path())?;
        let c = char_host::attach(home.path())?;
        assert!(c.catalog()?.sessions.is_empty());
        let id = create(&c, ops.0)?;
        c.command(id, Guard::default(), submit("slow"), ops.1)?;
        drop(c);
        let retry = owner.handle.attach()?;
        assert_eq!(id, create(&retry, ops.0)?);
        assert_eq!(
            retry
                .command(id, Guard::default(), submit("slow"), ops.1)?
                .change,
            Change::Duplicate
        );
        assert!(
            retry
                .command(id, Guard::default(), submit("other"), ops.1)
                .is_err()
        );
        id
    };
    let owner = start(home.path())?;
    let c = owner.handle.attach()?;
    assert_eq!(c.runtime, id.runtime);
    assert_eq!(create(&c, ops.0)?, id);
    assert_eq!(
        c.command(id, Guard::default(), submit("slow"), ops.1)?
            .change,
        Change::Duplicate
    );
    let snapshot = c.open(id.session)?;
    assert_eq!(snapshot.session.activity, Activity::Interrupted);
    assert_eq!(
        snapshot
            .page
            .items
            .iter()
            .filter(|i| i.kind == Kind::User)
            .count(),
        1
    );
    Ok(())
}

#[test]
fn two_viewers_guard_drafts_runs_and_decisions() -> Result<()> {
    let home = tempdir().unwrap();
    let owner = start(home.path())?;
    let _server = owner.share(home.path())?;
    let a = owner.handle.attach()?;
    let b = char_host::local(home.path(), home.path(), false)?;
    assert!(!b.embedded);
    let b = b.client;
    // An idle connection remains usable after hello, including on macOS.
    thread::sleep(Duration::from_millis(50));
    let id = create(&a, Uuid::new_v4())?;
    let old = b.open(id.session)?.session.guard;
    a.command(id, old, Command::SaveDraft("first".into()), Uuid::new_v4())?;
    for cmd in [Command::SaveDraft("late".into()), submit("late")] {
        assert_eq!(
            b.command(id, old, cmd, Uuid::new_v4()).unwrap_err().site,
            "draft.conflict"
        );
    }
    let draft = b.open(id.session)?;
    assert_eq!(draft.draft, "first");
    b.command(
        id,
        draft.session.guard,
        submit("permission"),
        Uuid::new_v4(),
    )?;
    let first = wait(&a, id, Activity::AwaitingApproval)?.session.guard;
    let decision =
        |client: &Client, guard| client.command(id, guard, Command::Decide(false), Uuid::new_v4());
    decision(&b, first)?;
    assert!(decision(&a, first).is_err());
    let idle = wait(&b, id, Activity::Idle)?;
    a.command(id, idle.session.guard, submit("permission"), Uuid::new_v4())?;
    let second = wait(&a, id, Activity::AwaitingApproval)?.session.guard;
    assert_ne!(second.run, first.run);
    for cmd in [
        Command::Stop,
        Command::Steer("late".into()),
        Command::Decide(true),
    ] {
        assert!(b.command(id, first, cmd, Uuid::new_v4()).is_err());
    }
    assert!(
        decision(
            &a,
            Guard {
                approval: first.approval,
                ..second
            }
        )
        .is_err()
    );
    decision(&b, second)?;
    Ok(())
}

#[test]
fn owners_can_use_any_folder_but_cannot_cross_runtime_identities() -> Result<()> {
    let a = tempdir().unwrap();
    let b = tempdir().unwrap();
    let first = start(a.path())?;
    let second = start(b.path())?;
    let _listener = first.share(a.path())?;
    let local = first.handle.attach()?;
    let remote = char_host::attach(a.path())?;
    let other = second.handle.attach()?;
    let left = create(&local, Uuid::new_v4())?;
    let right = create(&other, Uuid::new_v4())?;
    assert_eq!(left.session, right.session);
    assert_ne!(left.runtime, right.runtime);
    assert!(
        remote
            .command(right, Guard::default(), submit("wrong"), Uuid::new_v4())
            .is_err()
    );
    let extra = local.register(b.path())?;
    let id = local.create(extra.id, char_scripted::ID, "Other", Uuid::new_v4())?;
    assert_eq!(remote.register(b.path())?.id, extra.id);
    assert!(remote.register(Path::new(".")).is_err());
    let child = b.path().join("a project");
    fs::create_dir(&child).unwrap();
    assert_eq!(
        remote.browse(Some(b.path().into()))?.children,
        ["a project"]
    );
    let folder = remote.register(&child)?;
    let created = remote.create(folder.id, char_scripted::ID, "Mobile", Uuid::new_v4())?;
    assert_eq!(
        local.open(created.session)?.session.workspace,
        Some(child.canonicalize().unwrap())
    );
    remote.open(id.session)?;
    remote.page(id.session, None, 1)?;
    remote.command(id, Guard::default(), submit("yes"), Uuid::new_v4())?;
    assert_eq!(remote.catalog()?.sessions.len(), 3);
    assert!(
        remote
            .endpoint
            .call(Request::Register(other.runtime, child))
            .is_err()
    );
    assert!(
        remote
            .endpoint
            .call(Request::Browse(other.runtime, None))
            .is_err()
    );
    fs::write(a.path().join("rpc/runtime"), other.runtime.to_string()).unwrap();
    assert_eq!(
        char_host::attach(a.path()).err().unwrap().site,
        "rpc.identity"
    );
    drop(_listener);
    assert!(char_host::attach(a.path()).is_err());
    assert!(char_host::open(a.path()).is_err());
    Ok(())
}

#[test]
fn slow_and_absent_viewers_do_not_drive_or_block_runs() -> Result<()> {
    let home = tempdir().unwrap();
    let owner = start(home.path())?;
    let c = owner.handle.attach()?;
    let id = create(&c, Uuid::new_v4())?;
    c.open(id.session)?;
    c.command(
        id,
        Guard::default(),
        submit(&"X".repeat(450)),
        Uuid::new_v4(),
    )?;
    thread::sleep(Duration::from_millis(200));
    let mut s = wait(&c, id, Activity::Idle)?;
    assert!(matches!(
        c.inbox.next_change(Duration::ZERO)?,
        Some(Notice::Gap)
    ));
    assert!(s.page.items.last().unwrap().text.contains(&"X".repeat(450)));
    c.command(id, s.session.guard, submit("permission"), Uuid::new_v4())?;
    drop(c);
    thread::sleep(Duration::from_millis(40));
    let c = owner.handle.attach()?;
    s = c.open(id.session)?;
    assert!(s.session.guard.approval.is_some());
    assert_eq!(s.session.activity, Activity::AwaitingApproval);
    assert_eq!(s.page.items.last().unwrap().kind, Kind::Approval);
    Ok(())
}

struct Child(std::process::Child);
impl Drop for Child {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn serve_and_bridge_use_the_same_profile_without_starting_another_owner() -> Result<()> {
    let home = tempdir().unwrap();
    let home = home.path();
    fs::write(
        home.join("config.json"),
        serde_json::json!({"default_harness":char_scripted::ID,"tick_ms":3}).to_string(),
    )
    .unwrap();
    let cli = || {
        let mut cmd = Process::new(env!("CARGO_BIN_EXE_char"));
        cmd.current_dir(home).arg("--home").arg(home);
        cmd
    };
    let server = Child(cli().args(["serve", "--share"]).spawn().unwrap());
    let deadline = Instant::now() + Duration::from_secs(5);
    while !home.join("rpc/char.sock").exists() {
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(10));
    }
    let mut send = cli().stdin(Stdio::piped()).spawn().unwrap();
    send.stdin
        .take()
        .unwrap()
        .write_all(b"permission\n/wait\n/quit\n")
        .unwrap();
    assert!(send.wait().unwrap().success());
    let mut bridge = Child(
        cli()
            .arg("bridge")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let client = char_rpc::connect(
        bridge.0.stdout.take().unwrap(),
        bridge.0.stdin.take().unwrap(),
        None,
    )?;
    let session = client.catalog()?.sessions.remove(0);
    assert_eq!(session.activity, Activity::AwaitingApproval);
    let id = client.target(session.id);
    client.command(id, session.guard, Command::Decide(false), Uuid::new_v4())?;
    drop(client);
    assert!(bridge.0.wait().unwrap().success());
    let c = char_host::attach(home)?;
    assert_eq!(
        wait(&c, id, Activity::Idle)?
            .page
            .items
            .last()
            .unwrap()
            .text,
        "Read skipped."
    );
    drop(server);
    assert!(char_host::attach(home).is_err());
    Ok(())
}

#[test]
fn directory_first_use_creates_a_private_profile() -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let base = tempdir().unwrap();
    let home = base.path().join("profile");
    char_client::directory::Directory::default().save(&home)?;
    assert_eq!(home.metadata().unwrap().permissions().mode() & 0o777, 0o700);
    Ok(())
}

#[test]
fn serve_rejects_relative_suggestions() {
    let home = tempdir().unwrap();
    let config = r#"{"workspaces":["."]}"#;
    fs::write(home.path().join("config.json"), config).unwrap();
    let mut child = Child(
        Process::new(env!("CARGO_BIN_EXE_char"))
            .args(["serve", "--details", "--home"])
            .arg(home.path())
            .current_dir("/")
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        assert!(!home.path().join("rpc/char.sock").exists());
        if let Some(status) = child.0.try_wait().unwrap() {
            assert!(!status.success());
            break;
        }
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(10));
    }
    let error = std::io::read_to_string(child.0.stderr.take().unwrap()).unwrap();
    assert!(error.contains("config.workspaces"), "{error}");
}

#[test]
fn only_the_profile_owner_can_bind_legacy_history_once() -> Result<()> {
    use char_core::Storage;
    let home = tempdir().unwrap();
    let folder = tempdir().unwrap();
    let id = {
        let mut store = char_storage_sqlite::Sqlite::open(&home.path().join("char.sqlite3"))?;
        store.create_in(char_scripted::ID, "Original", None)?.id
    };
    let bind = || {
        Process::new(env!("CARGO_BIN_EXE_char"))
            .args(["bind", "--session", &id.to_string(), "--home"])
            .arg(home.path())
            .arg("--workspace")
            .arg(folder.path())
            .arg("--details")
            .output()
            .unwrap()
    };
    {
        let owner = start(home.path())?;
        let _server = owner.share(home.path())?;
        let c = owner.handle.attach()?;
        let error = c
            .command(
                c.target(id),
                Guard::default(),
                submit("work"),
                Uuid::new_v4(),
            )
            .unwrap_err();
        assert_eq!(error.site, "host.unbound");
        assert!(error.message.contains("char bind"));
        assert!(
            char_host::attach(home.path())?
                .open(id)?
                .session
                .workspace
                .is_none()
        );
        assert!(!bind().status.success());
    }
    assert!(bind().status.success());
    assert!(!bind().status.success());
    let owner = start(home.path())?;
    let c = owner.handle.attach()?;
    let s = c.open(id)?;
    assert_eq!(
        s.session.workspace,
        Some(folder.path().canonicalize().unwrap())
    );
    c.command(
        c.target(id),
        s.session.guard,
        submit("work"),
        Uuid::new_v4(),
    )?;
    Ok(())
}

#[test]
fn oversized_page_and_single_item_leave_rpc_connected() -> Result<()> {
    let home = tempdir().unwrap();
    let owner = start(home.path())?;
    let _server = owner.share(home.path())?;
    let c = char_host::attach(home.path())?;
    let id = create(&c, Uuid::new_v4())?;
    let db = rusqlite::Connection::open(home.path().join("char.sqlite3")).unwrap();
    db.execute(
        "INSERT INTO items(session,kind,body) VALUES(?1,'tool',?2),(?1,'tool','latest')",
        rusqlite::params![id.session, "x".repeat(8 * 1024 * 1024)],
    )
    .unwrap();
    let s = c.open(id.session)?;
    assert!(s.page.older);
    assert_eq!(s.page.items.len(), 1);
    assert_eq!(s.page.items[0].text, "latest");
    assert_eq!(
        c.page(id.session, Some(s.page.items[0].id), 50)
            .unwrap_err()
            .site,
        "rpc.size"
    );
    assert_eq!(c.catalog()?.sessions.len(), 1);
    let other = create(&c, Uuid::new_v4())?;
    db.execute("INSERT INTO items(session,kind,body) SELECT ?1,kind,body FROM items WHERE session=?2 ORDER BY id LIMIT 1",
        [other.session, id.session]).unwrap();
    let error = c.open(other.session).unwrap_err();
    assert_eq!(error.site, "rpc.size");
    assert!(error.condition.contains("Open"));
    assert!(error.message.contains("on the host"));
    c.command(
        id,
        Guard::default(),
        Command::SaveDraft("active".into()),
        Uuid::new_v4(),
    )?;
    loop {
        match c.inbox.next_change(Duration::from_secs(3))? {
            Some(Notice::Changed { session, draft, .. })
                if session.id == id.session && session.revision == 1 =>
            {
                assert_eq!(draft.as_deref(), Some("active"));
                break;
            }
            Some(_) => continue,
            None => panic!("lost previous subscription"),
        }
    }
    Ok(())
}

#[test]
fn failed_poll_reports_the_database_cause_to_native_and_socket_clients() -> Result<()> {
    let home = tempdir().unwrap();
    let owner = start(home.path())?;
    let _server = owner.share(home.path())?;
    let a = owner.handle.attach()?;
    let b = char_host::attach(home.path())?;
    let id = create(&a, Uuid::new_v4())?;
    b.open(id.session)?;
    let db = rusqlite::Connection::open(home.path().join("char.sqlite3")).unwrap();
    db.execute_batch(
        "CREATE TRIGGER fail_poll BEFORE INSERT ON items WHEN new.kind='assistant'
        BEGIN SELECT RAISE(ABORT,'test failed poll'); END;",
    )
    .unwrap();
    a.command(id, Guard::default(), submit("hello"), Uuid::new_v4())?;
    for c in [a, b] {
        let error = loop {
            match c.inbox.next_change(Duration::from_secs(3)) {
                Err(e) | Ok(Some(Notice::Stopped(e))) => break e,
                Ok(Some(_)) => continue,
                Ok(None) => panic!("worker failure was not reported"),
            }
        };
        assert_eq!(error.site, "sqlite.commit");
        assert!(error.condition.contains("test failed poll"));
    }
    assert_eq!(owner.wait().unwrap_err().site, "sqlite.commit");
    let deadline = Instant::now() + Duration::from_secs(2);
    while home.path().join("rpc/char.sock").exists() {
        assert!(
            Instant::now() < deadline,
            "stale listener after worker failure"
        );
        thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}

#[test]
fn pairing_installs_one_scoped_key_in_a_temporary_account() -> Result<()> {
    // Public test data only. Never use the developer's SSH directory.
    let profile = tempdir().unwrap();
    let account = tempdir().unwrap();
    let owner = start(profile.path())?;
    let _listener = owner.share(profile.path())?;
    let public = "AAAAC3NzaC1lZDI1NTE5AAAAIAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
    let host_key = account.path().join("host.pub");
    fs::write(&host_key, format!("ssh-ed25519 {public}")).unwrap();
    let dir = account.path().join(".ssh");
    fs::create_dir(&dir).unwrap();
    let keys = dir.join("authorized_keys");
    fs::write(&keys, "# existing line").unwrap();
    let pair = |key: &str| {
        Process::new(env!("CARGO_BIN_EXE_char"))
            .env("HOME", account.path())
            .args([
                "pair",
                key,
                "--host",
                "studio.local",
                "--port",
                "2222",
                "--home",
            ])
            .arg(profile.path())
            .arg("--host-key")
            .arg(&host_key)
            .output()
            .unwrap()
    };
    assert!(!pair("invalid").status.success());
    assert_eq!(fs::read_to_string(&keys).unwrap(), "# existing line");
    let code = pair(public);
    assert!(code.status.success(), "{:?}", code.stderr);
    assert!(code.stdout.starts_with(b"char1-"));
    assert_eq!(code.stdout, pair(public).stdout);
    let file = fs::read_to_string(keys).unwrap();
    assert_eq!(file.lines().count(), 2);
    assert!(file.starts_with("# existing line\nrestrict,command=\""));
    assert!(file.contains(" bridge --home "));
    assert!(file.ends_with(&format!("char-{}\n", owner.handle.attach()?.runtime)));
    Ok(())
}

#[cfg(feature = "scripted")]
#[test]
fn first_launch_race_shares_one_private_owner_and_approval_survives_all_clients() -> Result<()> {
    let root = tempdir().unwrap();
    let home = root.path();
    fs::write(
        home.join("config.json"),
        serde_json::json!({
            "default_harness":char_scripted::ID,"tick_ms":5,"idle_seconds":1,
            "workspaces":[home]
        })
        .to_string(),
    )
    .unwrap();
    let cli = || {
        let mut cmd = Process::new(env!("CARGO_BIN_EXE_char"));
        cmd.current_dir(home)
            .arg("--home")
            .arg(home)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        cmd
    };
    assert!(!cli().arg("--attach").status().unwrap().success());
    let clients: Vec<_> = (0..4)
        .map(|_| cli().arg("workspaces").spawn().unwrap())
        .collect();
    for child in clients {
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "{out:?}");
    }
    assert!(home.join("rpc/local.sock").exists());
    assert!(!home.join("rpc/char.sock").exists());
    assert!(!cli().arg("bridge").status().unwrap().success());
    assert!(!cli().arg("--share").status().unwrap().success());
    let c = char_host::attach(home)?;
    assert!(c.catalog()?.sessions.is_empty());
    let id = create(&c, Uuid::new_v4())?;
    c.command(id, Guard::default(), submit("permission"), Uuid::new_v4())?;
    drop(c);
    thread::sleep(Duration::from_millis(1450));
    let viewer = char_host::attach(home)?;
    assert_eq!(viewer.runtime, id.runtime);
    let live = wait(&viewer, id, Activity::AwaitingApproval)?;
    viewer.command(
        id,
        live.session.guard,
        Command::Decide(false),
        Uuid::new_v4(),
    )?;
    wait(&viewer, id, Activity::Idle)?;
    drop(viewer);
    let deadline = Instant::now() + Duration::from_secs(5);
    while home.join("rpc/local.sock").exists() {
        assert!(
            Instant::now() < deadline,
            "runtime didn't stop after going idle"
        );
        thread::sleep(Duration::from_millis(40));
    }
    assert!(cli().arg("workspaces").status().unwrap().success());
    let c = char_host::attach(home)?;
    assert_eq!(c.runtime, id.runtime);
    assert_eq!(c.open(id.session)?.session.activity, Activity::Idle);
    Ok(())
}

#[test]
fn concurrent_launch_waits_for_slow_owner_publication() -> Result<()> {
    let home = tempdir().unwrap();
    let owner = start(home.path())?;
    // Hold the real profile lock during the gap between recovery and bind.
    let mut contender = Process::new(env!("CARGO_BIN_EXE_char"))
        .arg("--home")
        .arg(home.path())
        .arg("workspaces")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    thread::sleep(Duration::from_millis(1800));
    assert!(
        contender.try_wait().unwrap().is_none(),
        "contender gave up before publication"
    );
    let _listener = owner.share(home.path())?;
    let out = contender.wait_with_output().unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(
        String::from_utf8_lossy(&out.stdout)
            .contains(home.path().file_name().unwrap().to_str().unwrap())
    );
    Ok(())
}
