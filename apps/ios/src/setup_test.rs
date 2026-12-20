//! Render the real phone composer and dispatch taps against a disposable socket runtime.
use super::*;
use rune::{Env, Runtime};
use std::{
    fs,
    process::Command,
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

fn tap(rt: &mut Runtime<Window>, label: &str) {
    for _ in 0..35 {
        rt.frame(0.016);
    }
    let elements = rt.elements();
    let item = elements
        .iter()
        .find(|e| e.label.as_deref() == Some(label))
        .unwrap_or_else(|| {
            panic!(
                "Missing {label}: {:?}",
                elements
                    .iter()
                    .filter_map(|e| e.label.as_ref())
                    .collect::<Vec<_>>()
            )
        });
    let [x, y, width, height] = item.rect;
    assert!(
        width > 0. && height > 0. && x >= 0. && x + width <= 394. && y >= 0. && y + height <= 853.,
        "{label}: {:?}",
        item.rect
    );
    let (x, y) = rt.find(item.key.as_ref().unwrap()).unwrap();
    rt.pointer_down(x, y);
    rt.frame(0.016);
    rt.pointer_up(x, y);
    rt.frame(0.016);
}

#[test]
fn live_worktree_control_through_phone_and_rpc() -> Result<()> {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("host");
    let repo = tmp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .current_dir(&repo)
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
    };
    git(&["init", "-b", "trunk"]);
    fs::write(repo.join("version"), "trunk").unwrap();
    git(&["add", "."]);
    git(&["commit", "-m", "default"]);
    git(&["update-ref", "refs/remotes/origin/trunk", "HEAD"]);
    git(&[
        "symbolic-ref",
        "refs/remotes/origin/HEAD",
        "refs/remotes/origin/trunk",
    ]);
    git(&["switch", "-c", "feature"]);
    fs::write(repo.join("version"), "feature").unwrap();
    git(&["commit", "-am", "feature"]);

    let (runtime, mut config) = char_host::open(&home)?;
    config.default_harness = char_scripted::ID.into();
    let owner = char_host::Owner::start(runtime, &config, &[])?;
    let _listener = owner.share(&home)?;
    let desktop = owner.handle.attach()?;
    let mut phone = Phone::load(
        tmp.path().join("phone"),
        Arc::new(crate::local::Local(home.clone())),
    )?;
    phone.command()?;
    let Connection(id, token, drive) = phone.pair(&desktop.runtime.to_string())?;
    let (tx, rx) = mpsc::channel();
    let (frame_tx, frames) = mpsc::channel();
    let driver = thread::spawn(move || {
        drive(Box::new(move |event| {
            let _ = tx.send(event);
        }))
    });
    let window = Window {
        phone: Some(phone),
        screen: Screen::New,
        ..Default::default()
    };
    let mut rt = Runtime::new(window, render, (393., 852.), Env::new(true, 1.));
    // Pump the two independent event streams just like AppHandle::update.
    let until = |rt: &mut Runtime<Window>, ready: fn(&Window) -> bool| {
        let start = Instant::now();
        loop {
            let mut done = false;
            rt.update(|w, _| {
                let p = w.phone.as_mut().unwrap();
                while let Ok(event) = rx.try_recv() {
                    assert!(p.receive(id, token, event));
                    if p.chat.selected.is_some() {
                        w.screen = Screen::Thread;
                    }
                    let tx = frame_tx.clone();
                    w.slot.sync(p, move |generation, frame| {
                        let _ = tx.send((generation, frame));
                    });
                }
                while let Ok((generation, frame)) = frames.try_recv() {
                    w.slot.receive(&mut p.chat, generation, frame);
                }
                assert!(p.chat.error().is_none(), "{:?}", p.chat.error());
                done = ready(w);
            });
            rt.frame(0.016);
            if done {
                break;
            }
            assert!(
                start.elapsed() < Duration::from_secs(6),
                "waiting for UI: {:?}",
                rt.elements()
                    .iter()
                    .filter_map(|e| e.label.as_ref())
                    .collect::<Vec<_>>()
            );
            thread::sleep(Duration::from_millis(10));
        }
    };
    until(&mut rt, |w| w.phone.as_ref().unwrap().chat.hosts[0].online);
    rt.update(|w, _| w.chat().start_in(id, repo));
    until(&mut rt, |w| w.slot.tree.is_some());
    let file = home.join("ui/Worktree.ios.tsx");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, "invalid syntax !").unwrap();
    until(&mut rt, |w| w.slot.failed);
    assert!(rt.find("input").is_some());
    fs::write(
        &file,
        char_host::worktree::IPHONE.replace("label=\"Worktree\"", "label=\"Isolate\""),
    )
    .unwrap();
    until(&mut rt, |w| w.slot.tree.is_some());
    tap(&mut rt, "Isolate, off");
    until(&mut rt, |w| {
        w.slot.tree.is_some() && !w.slot.busy && !w.phone.as_ref().unwrap().chat.pending()
    });
    tap(&mut rt, "Base branch, origin/trunk");
    tap(&mut rt, "feature");
    until(&mut rt, |w| {
        w.slot.tree.is_some() && !w.slot.busy && !w.phone.as_ref().unwrap().chat.pending()
    });
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.label.as_deref() == Some("Base branch, feature"))
    );
    assert!(!home.join("worktrees").exists());
    rt.update(|w, _| {
        w.input = TextEdit::new("hello".to_string());
        w.chat().edit("hello".into());
    });
    rt.frame(0.016);
    tap(&mut rt, "Send");
    until(&mut rt, |w| {
        w.phone
            .as_ref()
            .unwrap()
            .chat
            .current()
            .unwrap()
            .session
            .setup
            .started
    });
    let session = desktop.catalog()?.sessions.remove(0);
    let path = session.workspace.unwrap();
    assert!(path.starts_with(home.canonicalize().unwrap().join("worktrees")));
    assert_eq!(fs::read_to_string(path.join("version")).unwrap(), "feature");
    assert_eq!(session.setup.bindings.len(), 1);
    drop(rt);
    driver.join().unwrap();
    Ok(())
}
