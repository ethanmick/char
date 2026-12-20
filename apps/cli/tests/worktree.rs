//! Exercise real Git and SQLite with no network, sign-in, or live agent.
use char_api::{Binding, Command, Failure, Input, Result};
use char_core::{Runtime, SessionHook};
use char_host::worktree;
use char_scripted::ID;
use char_storage_sqlite::Sqlite;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command as Process,
};
use tempfile::TempDir;

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Process::new("git")
        .current_dir(dir)
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.org",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=/dev/null",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{args:?} {out:?}");
    String::from_utf8(out.stdout).unwrap().trim().into()
}

fn project() -> (TempDir, PathBuf) {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().canonicalize().unwrap().join("Project A");
    fs::create_dir_all(p.join("src")).unwrap();
    git(&p, &["init", "-b", "main"]);
    fs::write(p.join(".gitignore"), ".env\n").unwrap();
    fs::write(p.join("src/file"), "old").unwrap();
    git(&p, &["add", "."]);
    git(&p, &["commit", "-m", "initial"]);
    git(&p, &["branch", "previous"]);
    fs::write(p.join("src/file"), "new").unwrap();
    git(&p, &["commit", "-am", "update"]);
    (d, p)
}
fn open(d: &TempDir) -> Runtime<Sqlite> {
    let (mut rt, _) = char_host::open(d.path()).unwrap();
    if rt.capabilities(ID).is_err() {
        rt.register(char_scripted::Scripted).unwrap();
    }
    rt
}
fn choose(value: &str) -> Command {
    Command::Configure {
        plugin: worktree::ID.into(),
        value: value.into(),
    }
}
fn send() -> Command {
    Command::Submit(Input::Message("hello".into()))
}
fn finish(rt: &mut Runtime<Sqlite>) {
    for _ in 0..100 {
        if rt.tick().unwrap().is_empty() {
            return;
        }
    }
    panic!("scripted harness did not finish");
}

#[test]
fn choices_are_per_project_and_only_the_first_submit_creates_a_checkout() -> Result<()> {
    let (d, p) = project();
    let custom = d.path().canonicalize().unwrap().join("Shared folder");
    fs::create_dir(&custom).unwrap();
    fs::write(custom.join("keep"), "original").unwrap();
    fs::write(
        d.path().join("config.json"),
        r#"{"worktree_root":"Shared folder"}"#,
    )
    .unwrap();
    let mut rt = open(&d);
    let folder = p.join("src");
    let a = rt.create_in(ID, "a", Some(&folder))?.id;
    rt.dispatch(a, choose("refs/heads/previous"))?;
    rt.dispatch(a, Command::SaveDraft("hello".into()))?;
    assert_eq!(fs::read_dir(&custom).unwrap().count(), 1);
    drop(rt);
    let mut rt = open(&d);
    let b = rt.create_in(ID, "b", Some(&folder))?;
    assert_eq!(b.setup.options[worktree::ID], "HEAD");
    let other = rt.create_in(ID, "other", Some(d.path()))?;
    assert!(other.setup.options.is_empty());
    rt.dispatch(a, send())?;
    rt.dispatch(b.id, send())?;
    assert!(rt.dispatch(a, Command::Archive).is_err());
    let first = rt.session(a)?;
    assert_eq!(first.project(), Some(folder.as_path()));
    let a_dir = first.workspace.unwrap();
    let b_dir = rt.session(b.id)?.workspace.unwrap();
    assert_ne!(a_dir, b_dir);
    assert!(a_dir.starts_with(&custom));
    assert_eq!(fs::read_to_string(a_dir.join("file")).unwrap(), "old");
    assert_eq!(fs::read_to_string(b_dir.join("file")).unwrap(), "new");
    assert_eq!(git(&a_dir, &["branch", "--show-current"]), "");
    assert_eq!(git(&p, &["branch", "--show-current"]), "main");
    finish(&mut rt);
    assert!(rt.dispatch(a, choose("local")).is_err());
    rt.dispatch(a, send())?;
    finish(&mut rt);
    assert_eq!(rt.session(a)?.workspace, Some(a_dir));
    assert_eq!(fs::read_dir(&custom).unwrap().count(), 3);
    let local = rt.create_in(ID, "local", Some(&folder))?.id;
    rt.dispatch(local, choose("local"))?;
    rt.dispatch(local, send())?;
    assert_eq!(
        rt.session(local)?.workspace.as_deref(),
        Some(folder.as_path())
    );
    assert_eq!(
        rt.create_in(ID, "next", Some(&folder))?.setup.options[worktree::ID],
        "local"
    );
    assert_eq!(fs::read_to_string(custom.join("keep")).unwrap(), "original");
    Ok(())
}

#[test]
fn archiving_pins_detached_commits_and_restores_at_the_same_path() -> Result<()> {
    let (d, p) = project();
    let mut rt = open(&d);
    let id = rt.create_in(ID, "a", Some(&p))?.id;
    rt.dispatch(id, choose("HEAD"))?;
    rt.dispatch(id, send())?;
    finish(&mut rt);
    let dir = rt.session(id)?.workspace.unwrap();
    fs::write(dir.join("src/file"), "saved").unwrap();
    git(&dir, &["commit", "-am", "save"]);
    let head = git(&dir, &["rev-parse", "HEAD"]);
    rt.dispatch(id, Command::SaveDraft("continue".into()))?;
    rt.dispatch(id, Command::Archive)?;
    assert!(!dir.exists());
    assert_eq!(
        rt.dispatch(id, Command::Archive).unwrap_err().site,
        "session.archive.already"
    );
    assert!(rt.dispatch(id, send()).is_err());
    assert_eq!(
        git(&p, &["for-each-ref", "--format=%(objectname)", "refs/char"]),
        head
    );
    drop(rt);
    let mut rt = open(&d);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("unrelated"), "keep").unwrap();
    assert!(rt.dispatch(id, Command::Restore).is_err());
    assert!(rt.session(id)?.setup.archived);
    assert_eq!(fs::read_to_string(dir.join("unrelated")).unwrap(), "keep");
    fs::rename(&dir, d.path().join("moved")).unwrap();
    rt.dispatch(id, Command::Restore)?;
    assert_eq!(
        rt.dispatch(id, Command::Restore).unwrap_err().site,
        "session.restore.active"
    );
    assert_eq!(rt.draft(id)?, "continue");
    assert_eq!(git(&dir, &["rev-parse", "HEAD"]), head);
    rt.dispatch(id, send())?;
    finish(&mut rt);
    assert!(rt.history(id, None, 1)?[0].text.contains("Reply 2"));
    assert_eq!(fs::read_to_string(p.join("src/file")).unwrap(), "new");
    Ok(())
}

#[test]
fn archive_preserves_edits_untracked_and_ignored_files() -> Result<()> {
    let (d, p) = project();
    let mut rt = open(&d);
    let id = rt.create_in(ID, "a", Some(&p))?.id;
    rt.dispatch(id, choose("HEAD"))?;
    rt.dispatch(id, send())?;
    finish(&mut rt);
    let dir = rt.session(id)?.workspace.unwrap();
    for name in [".env", "notes", "src/file"] {
        let file = dir.join(name);
        fs::write(&file, "private").unwrap();
        rt.dispatch(id, Command::Archive)?;
        assert!(rt.session(id)?.setup.bindings[0].retained);
        rt.dispatch(id, Command::Restore)?;
        assert_eq!(fs::read_to_string(&file).unwrap(), "private");
        fs::remove_file(&file).unwrap();
    }
    Ok(())
}

struct Reject;
impl SessionHook for Reject {
    fn id(&self) -> &'static str {
        "reject"
    }
    fn order(&self) -> i32 {
        10
    }
    fn prepare(&self, folder: &Path, _: Option<&str>) -> Result<Option<Binding>> {
        assert!(
            folder.join(".git").is_file(),
            "hook must see the new worktree"
        );
        Err(Failure::new("test.reject", "Stopped.", "test"))
    }
}

#[test]
fn setup_failure_never_dispatches_or_eats_the_draft_and_rolls_back() -> Result<()> {
    let (d, p) = project();
    let mut rt = Runtime::new(Sqlite::open(&d.path().join("db")).unwrap());
    rt.register(char_scripted::Scripted)?;
    rt.register_hook(Reject)?;
    rt.register_hook(worktree::Worktree {
        root: d.path().join("trees"),
    })?;
    let id = rt.create_in(ID, "a", Some(&p))?.id;
    rt.dispatch(id, Command::SaveDraft("hello".into()))?;
    for (base, site) in [
        ("refs/heads/missing", "worktree.base.commit"),
        ("--help", "worktree.base"),
        ("HEAD", "test.reject"),
    ] {
        rt.dispatch(id, choose(base))?;
        assert_eq!(rt.dispatch(id, send()).unwrap_err().site, site);
        assert!(rt.history(id, None, 10)?.is_empty());
        assert_eq!(rt.draft(id)?, "hello");
        assert!(!rt.session(id)?.setup.started);
        assert!(rt.tick()?.is_empty());
    }
    assert_eq!(
        git(&p, &["worktree", "list", "--porcelain"])
            .matches("worktree ")
            .count(),
        1
    );
    Ok(())
}

#[test]
fn archive_keeps_a_clean_checkout_used_by_another_session() -> Result<()> {
    let (d, p) = project();
    let mut rt = open(&d);
    let id = rt.create_in(ID, "a", Some(&p))?.id;
    rt.dispatch(id, choose("HEAD"))?;
    rt.dispatch(id, send())?;
    finish(&mut rt);
    let dir = rt.session(id)?.workspace.unwrap();
    let shared = rt.create_in(ID, "local", Some(&dir.join("src")))?;
    rt.dispatch(shared.id, send())?;
    rt.dispatch(id, Command::Archive)?;
    assert!(rt.session(id)?.setup.bindings[0].retained);
    assert!(dir.join("src/file").exists());
    Ok(())
}

#[test]
fn shared_host_rejects_stale_workspace_choices_and_replays_one_receipt() -> Result<()> {
    use char_api::client::Uuid;
    let (d, p) = project();
    let owner = char_host::Owner::start(
        open(&d),
        &char_host::Config::default(),
        std::slice::from_ref(&p),
    )?;
    let _listener = owner.share(d.path())?;
    let local = owner.handle.attach()?;
    let remote = char_host::attach(d.path())?;
    let workspace = local.catalog()?.workspaces[0].id;
    let id = local.create(workspace, ID, "shared", Uuid::new_v4())?;
    let old = remote.open(id.session)?;
    assert!(
        old.worktree
            .unwrap()
            .branches
            .iter()
            .any(|(_, name)| name == "previous")
    );
    local.command(
        id,
        old.session.guard,
        choose("refs/heads/previous"),
        Uuid::new_v4(),
    )?;
    let op = Uuid::new_v4();
    assert_eq!(
        remote
            .command(id, old.session.guard, send(), op)
            .unwrap_err()
            .site,
        "session.setup.changed"
    );
    assert!(!d.path().join("worktrees").exists());
    let guard = remote.open(id.session)?.session.guard;
    remote.command(id, guard, send(), op)?;
    assert_eq!(
        local.command(id, guard, send(), op)?.change,
        char_api::Change::Duplicate
    );
    let session = remote.open(id.session)?.session;
    assert_eq!(session.project(), Some(p.as_path()));
    assert_eq!(
        fs::read_to_string(session.workspace.unwrap().join("src/file")).unwrap(),
        "old"
    );
    assert_eq!(fs::read_dir(d.path().join("worktrees")).unwrap().count(), 1);
    Ok(())
}

#[test]
fn worktree_start_rolls_back_a_failed_first_message_and_replays_one_receipt() -> Result<()> {
    use char_api::client::Uuid;
    let (home, folder) = project();
    let mut runtime = open(&home);
    let db = rusqlite::Connection::open(home.path().join("char.sqlite3")).unwrap();
    db.execute_batch(
        "CREATE TRIGGER reject_message BEFORE INSERT ON items
        BEGIN SELECT RAISE(ABORT,'test first message rollback'); END;",
    )
    .unwrap();
    let op = Uuid::new_v4();
    let start = |rt: &mut Runtime<Sqlite>, text: &str| {
        rt.start_once(
            op,
            ID,
            &folder,
            (worktree::ID, worktree::CURRENT),
            text.into(),
        )
    };
    assert_eq!(
        start(&mut runtime, "one").unwrap_err().site,
        "sqlite.commit"
    );
    assert!(runtime.sessions()?.is_empty());
    assert!(!runtime.has_active_runs());
    assert_eq!(
        git(&folder, &["worktree", "list", "--porcelain"])
            .matches("worktree ")
            .count(),
        1
    );
    db.execute_batch("DROP TRIGGER reject_message").unwrap();
    let session = start(&mut runtime, "one")?;
    finish(&mut runtime);
    drop(runtime);
    let mut runtime = open(&home);
    assert_eq!(start(&mut runtime, "one")?, session);
    assert_eq!(
        start(&mut runtime, "another").unwrap_err().site,
        "operation.conflict"
    );
    assert_eq!(runtime.sessions()?.len(), 1);
    assert!(!runtime.has_active_runs());
    assert_eq!(runtime.session(session)?.project(), Some(folder.as_path()));
    assert_eq!(
        git(&folder, &["worktree", "list", "--porcelain"])
            .matches("worktree ")
            .count(),
        2
    );
    Ok(())
}
