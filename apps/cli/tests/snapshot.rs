//! Copy the same database a running app owns, including uncheckpointed WAL rows.
use rusqlite::Connection;
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
};
use tempfile::tempdir;

fn copy(base: &Path, source: &Path) -> PathBuf {
    let out = Command::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../scripts/dev"))
        .arg("dev-db")
        .env("HOME", base)
        .env("CHAR_HOME", source)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    PathBuf::from(String::from_utf8(out.stdout).unwrap().trim())
        .parent()
        .unwrap()
        .to_owned()
}

#[test]
fn live_snapshot_includes_wal_and_recovery_is_private() {
    let root = tempdir().unwrap();
    let home = root.path().join("profile #1");
    let (owner, _) = char_host::open(&home).unwrap();
    let real = owner.storage().runtime_id().unwrap();
    let db = Connection::open(home.join("char.sqlite3")).unwrap();
    db.execute_batch(
        "PRAGMA wal_autocheckpoint=0;
        INSERT INTO sessions(id,harness,title,draft,activity,run_id) VALUES
        (1,'local.codex#harness','Fixture','untouched','running',31);
        INSERT INTO items(session,kind,body) VALUES(1,'user','sent');
        INSERT INTO deliveries(item,status) VALUES(1,'pending');",
    )
    .unwrap();
    assert!(home.join("char.sqlite3-wal").metadata().unwrap().len() > 0);
    fs::write(home.join("hosts.json"), "never copy").unwrap();
    let isolated = copy(root.path(), &home);
    assert_eq!(
        isolated.metadata().unwrap().permissions().mode() & 0o777,
        0o700
    );
    assert!(!isolated.join("hosts.json").exists());
    assert!(!isolated.join("rpc").exists());
    let (mut sandbox, cfg) = char_host::open(&isolated).unwrap();
    assert_ne!(sandbox.storage().runtime_id().unwrap(), real);
    assert_eq!(cfg.snapshot_through, Some(1));
    assert!(sandbox.capabilities("local.codex#harness").is_err());
    assert_eq!(sandbox.draft(1).unwrap(), "untouched");
    assert_eq!(
        sandbox.session(1).unwrap().activity,
        char_api::Activity::Interrupted
    );
    sandbox
        .dispatch(1, char_api::Command::SaveDraft("changed".into()))
        .unwrap();
    assert_eq!(owner.draft(1).unwrap(), "untouched");
    assert_eq!(owner.session(1).unwrap().guard.run, Some(31));
    assert_eq!(
        db.query_row("SELECT status FROM deliveries", [], |r| r
            .get::<_, String>(0))
            .unwrap(),
        "pending"
    );
    let other = copy(root.path(), &home);
    assert_ne!(other, isolated);
    assert_eq!(
        char_host::open(&other).unwrap().0.draft(1).unwrap(),
        "untouched"
    );
}

#[test]
fn existing_schema_is_copied_before_the_candidate_migrates() {
    let root = tempdir().unwrap();
    let home = root.path().join("old");
    fs::create_dir(&home).unwrap();
    let db = Connection::open(home.join("char.sqlite3")).unwrap();
    db.execute_batch(include_str!(
        "../../../crates/storage-sqlite/migrations/001.sql"
    ))
    .unwrap();
    db.execute_batch("INSERT INTO sessions(harness,title) VALUES('local.codex#harness','Old');")
        .unwrap();
    let copy = copy(root.path(), &home);
    let version = |db: &Connection| {
        db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap()
    };
    let target = Connection::open(copy.join("char.sqlite3")).unwrap();
    assert_eq!(version(&target), 1);
    let (host, _) = char_host::open(&copy).unwrap();
    assert_eq!(host.session(1).unwrap().title, "Old");
    assert!(version(&target) > 1);
    target.execute_batch("DROP TABLE sessions").unwrap();
    assert_eq!(version(&db), 1);
    assert_eq!(
        db.query_row("SELECT count(*) FROM sessions", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        1
    );
}

#[test]
fn copied_worktree_bindings_cannot_reach_the_original_checkout() {
    use char_api::{Binding, Command, Setup, client::Uuid};
    // macOS TMPDIR plus the snapshot suffix can exceed sockaddr_un.sun_path.
    let root = tempfile::tempdir_in("/tmp").unwrap();
    let home = root.path().join("source");
    let (_owner, _) = char_host::open(&home).unwrap();
    let db = Connection::open(home.join("char.sqlite3")).unwrap();
    let setup = Setup {
        started: true,
        bindings: vec![Binding {
            plugin: char_host::worktree::ID.into(),
            folder: home.clone(),
            data: "must never be decoded by the Git hook".into(),
            retained: false,
        }],
        ..Default::default()
    };
    db.execute(
        "INSERT INTO sessions(harness,title,workspace,setup) VALUES (?1,'Imported',?2,?3)",
        rusqlite::params![
            char_scripted::ID,
            home.to_str().unwrap(),
            serde_json::to_string(&setup).unwrap()
        ],
    )
    .unwrap();
    let isolated = copy(root.path(), &home);
    let (runtime, cfg) = char_host::open(&isolated).unwrap();
    let host = char_host::embed(&isolated, &home, runtime, cfg, true).unwrap();
    assert!(!isolated.join("rpc/char.sock").exists());
    let error = host
        .client
        .command(
            host.client.target(1),
            Default::default(),
            Command::Archive,
            Uuid::new_v4(),
        )
        .unwrap_err();
    assert_eq!(error.site, "dev.binding");
    assert!(!host.client.open(1).unwrap().session.setup.archived);
}

#[test]
fn absent_source_never_creates_an_empty_database() {
    let root = tempdir().unwrap();
    let out = Command::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../scripts/dev"))
        .arg("dev-db")
        .env("HOME", root.path())
        .env("CHAR_HOME", root.path())
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(out.stdout.is_empty());
    assert!(!root.path().join("char.sqlite3").exists());
}
