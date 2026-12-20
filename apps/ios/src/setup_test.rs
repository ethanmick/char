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
fn live_worktree_and_harness_controls_through_phone_and_rpc() -> Result<()> {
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
    tap(&mut rt, "Choose harness, Scripted");
    tap(&mut rt, "Cancel");
    tap(&mut rt, "Choose harness, Scripted");
    tap(&mut rt, "Freehand");
    until(&mut rt, |w| {
        let chat = &w.phone.as_ref().unwrap().chat;
        w.slot.tree.is_some()
            && !chat.pending()
            && chat.current().is_some_and(|c| c.harness == "Freehand")
    });
    let pending = desktop.catalog()?.sessions.remove(0);
    assert_eq!(pending.harness, "local.freehand#harness");
    assert!(!pending.setup.started);
    assert!(!home.join("worktrees").exists());
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.label.as_deref() == Some("Base branch, feature"))
    );
    rt.update(|w, _| assert_eq!(w.input.text.as_str(), "hello"));
    tap(&mut rt, "Choose harness, Freehand");
    tap(&mut rt, "Scripted");
    until(&mut rt, |w| {
        let chat = &w.phone.as_ref().unwrap().chat;
        w.slot.tree.is_some()
            && !chat.pending()
            && chat.current().is_some_and(|c| c.harness == "Scripted")
    });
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
    assert!(rt.find("harness").is_none());
    let session = desktop.catalog()?.sessions.remove(0);
    assert_eq!(session.id, pending.id);
    assert_eq!(session.harness, char_scripted::ID);
    let path = session.workspace.unwrap();
    assert!(path.starts_with(home.canonicalize().unwrap().join("worktrees")));
    assert_eq!(fs::read_to_string(path.join("version")).unwrap(), "feature");
    assert_eq!(session.setup.bindings.len(), 1);
    drop(rt);
    driver.join().unwrap();
    Ok(())
}

#[test]
fn phone_tool_calls_collapse_in_place_and_fetch_full_output() -> Result<()> {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("host");
    let (runtime, mut config) = char_host::open(&home)?;
    config.default_harness = char_scripted::ID.into();
    config.tick_ms = 3;
    let owner = char_host::Owner::start(runtime, &config, &[])?;
    let _listener = owner.share(&home)?;
    let mut phone = Phone::load(
        tmp.path().join("phone"),
        Arc::new(crate::local::Local(home)),
    )?;
    phone.command()?;
    let Connection(id, token, drive) = phone.pair(&owner.handle.attach()?.runtime.to_string())?;
    let (tx, rx) = mpsc::channel();
    let driver = thread::spawn(move || {
        drive(Box::new(move |event| {
            let _ = tx.send(event);
        }))
    });
    let mut rt = Runtime::new(
        Window {
            phone: Some(phone),
            screen: Screen::New,
            ..Default::default()
        },
        render,
        (375., 667.),
        Env::new(false, 1.),
    );
    let until = |rt: &mut Runtime<Window>, ready: fn(&Chat) -> bool| {
        for _ in 0..100 {
            let event = rx.recv_timeout(Duration::from_secs(5)).unwrap();
            let mut done = false;
            rt.update(|w, _| {
                let phone = w.phone.as_mut().unwrap();
                assert!(phone.receive(id, token, event));
                assert!(phone.chat.error().is_none(), "{:?}", phone.chat.error());
                done = ready(&phone.chat);
                if phone.chat.selected.is_some() {
                    w.screen = Screen::Thread;
                }
            });
            rt.frame(0.016);
            if done {
                return;
            }
        }
        panic!("chat did not converge")
    };
    until(&mut rt, |chat| chat.hosts[0].online);
    rt.update(|w, _| w.chat().start_in(id, tmp.path().to_owned()));
    until(&mut rt, |chat| chat.selected.is_some());
    rt.update(|w, _| {
        w.chat().edit("inspect tools".into());
        w.chat().send();
    });
    until(&mut rt, |chat| {
        chat.items
            .last()
            .is_some_and(|i| i.kind == char_api::Kind::Assistant)
            && !chat.current().unwrap().busy()
    });
    for _ in 0..35 {
        rt.frame(0.016);
    }
    let elements = rt.elements();
    let tools: Vec<_> = elements
        .iter()
        .filter(|e| e.key.as_deref().is_some_and(|key| key.starts_with("tool-")))
        .collect();
    assert_eq!(tools.len(), 3);
    for (i, tool) in tools.iter().enumerate() {
        let [x, y, width, height] = tool.rect;
        assert_eq!([x, width, height], [18., 339., 44.]);
        assert_eq!(y, tools[0].rect[1] + i as f32 * 44.);
        let name = tool.label.as_deref().unwrap();
        assert!(name.starts_with("Expand") && !name.contains('\n'));
    }
    assert!(
        tools[2]
            .label
            .as_ref()
            .unwrap()
            .contains("Failed · bash · cargo test")
    );
    assert!(!elements.iter().any(|e| e.text.as_deref() == Some("Output")));
    tap(&mut rt, "Expand · Completed · zsh · Read README.md");
    // iOS accessibility can retain the first frame after the tap. The next
    // action must already sit below the result, even before the RPC returns.
    let expanded = rt.elements();
    let next = expanded.iter().find(|e| e.key == tools[1].key).unwrap();
    let panel = expanded
        .iter()
        .find(|e| e.key.as_deref().is_some_and(|k| k.starts_with("details-")))
        .unwrap();
    assert!(next.rect[1] >= panel.rect[1] + panel.rect[3]);
    until(&mut rt, |chat| {
        chat.items.iter().any(|item| {
            item.info
                .tool
                .as_ref()
                .and_then(|t| t.output.as_deref())
                .is_some_and(|s| s.ends_with("End of file"))
        })
    });
    assert!(rt.elements().iter().any(|e| {
        e.text
            .as_deref()
            .is_some_and(|s| s.ends_with("End of file"))
    }));
    tap(&mut rt, "Collapse · Completed · zsh · Read README.md");
    tap(
        &mut rt,
        "Expand · Completed · github.get_repo · Look up the repository",
    );
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("char"))
    );
    assert!(!rt.elements().iter().any(|e| {
        e.text
            .as_deref()
            .is_some_and(|s| s.ends_with("End of file"))
    }));
    drop(rt);
    driver.join().unwrap();
    Ok(())
}
