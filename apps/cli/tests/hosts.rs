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
fn identities_and_shared_folders_are_enforced_on_every_request() -> Result<()> {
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
    let private = local.endpoint.register(b.path())?;
    let id = local.create(private.id, char_scripted::ID, "private", Uuid::new_v4())?;
    assert!(remote.endpoint.register(b.path()).is_err());
    assert!(
        remote
            .create(private.id, char_scripted::ID, "private", Uuid::new_v4())
            .is_err()
    );
    assert!(remote.open(id.session).is_err());
    assert!(remote.page(id.session, None, 1).is_err());
    assert!(
        remote
            .command(id, Guard::default(), submit("wrong"), Uuid::new_v4())
            .is_err()
    );
    assert_eq!(remote.catalog()?.sessions.len(), 1);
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
        r#"{"default_harness":"local.scripted#harness","tick_ms":3}"#,
    )
    .unwrap();
    let cli = || {
        let mut cmd = Process::new(env!("CARGO_BIN_EXE_char"));
        cmd.current_dir(home).arg("--home").arg(home);
        cmd
    };
    let server = Child(cli().arg("serve").spawn().unwrap());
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
