//! A real socket and two simultaneous viewers, with a deterministic pairing adapter.
use char_api::{
    Result,
    client::{RuntimeId, Uuid},
};
use char_chat::ThreadDisplay;
use char_client::{
    Client,
    directory::{Connector, Host, Pairing},
};
use char_ios::{Connection, Phone};
use std::{
    path::PathBuf,
    sync::{Arc, mpsc},
    thread,
    time::Duration,
};

struct Local(PathBuf);
impl Connector for Local {
    fn connect(&self, _: &Host) -> Result<Client> {
        char_host::attach(&self.0)
    }
}
impl Pairing for Local {
    fn begin(&self) -> Result<String> {
        Ok(Uuid::new_v4().to_string())
    }
    fn command(&self, request: &str) -> String {
        request.into()
    }
    fn finish(&self, _: &str, code: &str) -> Result<Host> {
        Ok(Host {
            runtime: code.parse::<RuntimeId>().unwrap(),
            name: "Test".into(),
            connector: "socket".into(),
            destination: String::new(),
            executable: String::new(),
            profile: None,
        })
    }
    fn forget(&self, _: &Host) -> Result<()> {
        Ok(())
    }
}

#[test]
fn pairing_starts_no_work_and_observes_another_clients_decision() -> Result<()> {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("host");
    let phone_home = tmp.path().join("phone");
    let connector = Arc::new(Local(home.clone()));
    let (runtime, _) = char_host::open(&home)?;
    let owner = char_host::Owner::start(
        runtime,
        &char_host::Config {
            default_harness: char_scripted::ID.into(),
            tick_ms: 3,
            ..Default::default()
        },
        &[],
    )?;
    let _listener = owner.share(&home)?;
    let desktop = owner.handle.attach()?;
    let mut p = Phone::load(phone_home.clone(), connector.clone())?;
    let pending = p.command()?;
    drop(p);
    let mut p = Phone::load(phone_home.clone(), connector.clone())?;
    assert_eq!(p.command()?, pending);
    let Connection(id, token, drive) = p.pair(&desktop.runtime.to_string())?;
    let (tx, rx) = mpsc::channel();
    let worker = thread::spawn(move || {
        drive(Box::new(move |e| {
            let _ = tx.send(e);
        }))
    });
    let until = |p: &mut Phone, ready: fn(&Phone) -> bool| {
        for _ in 0..100 {
            if ready(p) {
                return;
            }
            assert!(p.receive(id, token, rx.recv_timeout(Duration::from_secs(3)).unwrap()));
            assert!(p.chat.error().is_none(), "{:?}", p.chat.error());
        }
        panic!("client did not converge")
    };
    until(&mut p, |p| p.chat.hosts[0].online);
    assert!(desktop.catalog()?.sessions.is_empty());
    let folder = tmp.path().join("project");
    std::fs::create_dir(&folder).unwrap();
    p.chat.browse(id, Some(tmp.path().into()));
    until(&mut p, |p| p.chat.browsing.is_some());
    assert!(
        p.chat
            .browsing
            .as_ref()
            .unwrap()
            .1
            .children
            .contains(&"project".into())
    );
    p.chat.start_in(id, folder.clone());
    until(&mut p, |p| p.chat.selected.is_some());
    p.chat.edit("permission".into());
    p.chat.send();
    until(&mut p, |p| {
        p.chat.current().unwrap().session.guard.approval.is_some()
    });
    let target = p.chat.selected.unwrap();
    let snap = desktop.open(target.session)?;
    assert_eq!(snap.session.workspace, Some(folder.canonicalize().unwrap()));
    desktop.command(
        target,
        snap.session.guard,
        char_api::Command::Decide(false),
        Uuid::new_v4(),
    )?;
    until(&mut p, |p| !p.chat.current().unwrap().busy());
    assert_eq!(p.chat.items.last().unwrap().text, "Read skipped.");
    drop(p);
    worker.join().unwrap();
    let mut restored = Phone::load(phone_home.clone(), connector.clone())?;
    assert_eq!(restored.restore().len(), 1);
    assert_eq!(restored.recent()[0].path, folder.canonicalize().unwrap());
    restored.forget(id)?;
    let mut clean = Phone::load(phone_home, connector)?;
    assert!(clean.restore().is_empty() && clean.recent().is_empty());
    assert_eq!(desktop.catalog()?.sessions.len(), 1);
    Ok(())
}
