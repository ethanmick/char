#![cfg(feature = "scripted")]
//! A workspace which independently binds three timelines (two to the same
//! session). The second copy must be interactive without affecting its peer.
use char_api::{Command, Input};
use serde_json::{Value, json};
use std::{fs, path::Path};

fn render(home: &Path, script: Value) -> Vec<Value> {
    render_until(home, script, "1.25")
}
fn render_until(home: &Path, script: Value, at: &str) -> Vec<Value> {
    let events = home.join("events.json");
    let tree = home.join("tree.json");
    fs::write(&events, script.to_string()).unwrap();
    let result = std::process::Command::new(env!("CARGO_BIN_EXE_char-desktop"))
        .env_remove("CHAR_SAFE")
        .env_remove("CHAR_SHELL")
        .env("CHAR_HOME", home)
        .env("CHAR_WORKSPACE", home)
        .args(["--size", "1320x760", "--script"])
        .arg(events)
        .arg("--tree")
        .arg(&tree)
        .args(["--realtime", "--at", at])
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    let tree: Value = serde_json::from_slice(&fs::read(tree).unwrap()).unwrap();
    tree["elements"].as_array().unwrap().clone()
}

#[test]
fn comparison_keeps_shared_session_copy_feedback_local_to_one_placement() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().canonicalize().unwrap();
    let home = &folder;
    fs::write(
        home.join("config.json"),
        json!({
            "default_harness": char_scripted::ID, "tick_ms": 2, "embedded": true
        })
        .to_string(),
    )
    .unwrap();
    {
        let (mut host, _) = char_host::open(home).unwrap();
        for text in ["Alpha", "Bravo"] {
            let id = host
                .create_in(char_scripted::ID, text, Some(home))
                .unwrap()
                .id;
            host.dispatch(id, Command::Submit(Input::Message(text.into())))
                .unwrap();
            while host.has_active_runs() {
                host.tick().unwrap();
            }
        }
    }
    fs::create_dir(home.join("ui")).unwrap();
    fs::write(
        home.join("ui/Chat.tsx"),
        include_str!("../../../packages/ui/Compare.tsx"),
    )
    .unwrap();
    let panes = render(home, json!([]));
    let mut copies: Vec<_> = panes
        .iter()
        .filter(|e| e["label"] == "Copy response")
        .collect();
    copies.sort_by_key(|e| e["rect"][0].as_f64().unwrap() as i32);
    assert_eq!(copies.len(), 3, "{panes:?}");
    let mut replies: Vec<_> = panes
        .iter()
        .filter(|e| e["text"].as_str().is_some_and(|s| s.starts_with("Reply 1")))
        .collect();
    replies.sort_by_key(|e| e["rect"][0].as_f64().unwrap() as i32);
    assert_eq!(replies.len(), 3);
    assert_eq!(replies[0]["text"], replies[2]["text"]);
    assert_ne!(replies[0]["text"], replies[1]["text"]);
    for (pane, copy) in copies.iter().enumerate() {
        assert_eq!((copy["rect"][0].as_f64().unwrap() / 440.) as usize, pane);
    }
    assert_ne!(copies[0]["key"], copies[2]["key"]);
    let right = &copies[2]["key"];
    let tapped = render(
        home,
        json!([{"t":0.55,"type":"tap","key":right,"wait_s":4}]),
    );
    let copied: Vec<_> = tapped
        .iter()
        .filter(|e| e["label"] == "Response copied")
        .collect();
    assert_eq!(copied.len(), 1, "{tapped:?}");
    assert_eq!(copied[0]["key"], *right);
    assert_eq!(
        tapped
            .iter()
            .filter(|e| e["label"] == "Copy response")
            .count(),
        2
    );
}

fn setup_editors(home: &Path, draft: &str, tick_ms: u64) -> (i64, char_api::client::SessionRef) {
    fs::write(
        home.join("config.json"),
        json!({
            "default_harness": char_scripted::ID, "tick_ms": tick_ms, "embedded": true
        })
        .to_string(),
    )
    .unwrap();
    let (primary, other) = {
        let (mut host, _) = char_host::open(home).unwrap();
        let other = host
            .create_in(char_scripted::ID, "Other", Some(home))
            .unwrap();
        let primary = host
            .create_in(char_scripted::ID, "Primary", Some(home))
            .unwrap();
        host.dispatch(primary.id, Command::SaveDraft(draft.into()))
            .unwrap();
        (
            primary.id,
            char_api::client::SessionRef {
                runtime: host.storage().runtime_id().unwrap(),
                session: other.id,
            },
        )
    };
    fs::create_dir(home.join("ui")).unwrap();
    fs::write(
        home.join("ui/Chat.tsx"),
        r#"
        import React from "react";
        import { Workspace, Main, Conversation, Region, Composer, MessageEditor,
            Box, Spacer, Toolbar, SendButton, StopButton, useRegion } from "@char/ui";
        export default function Comparison() {
            const { sessions } = useRegion();
            if (sessions.length < 2) return null;
            return <Workspace pt={40}>
                <Main px={18} pb={16}>
                    <Region name="Conversation" />
                    <Region name="Composer" />
                </Main>
                <Main px={18} pb={16}>
                    <Conversation session={sessions[1]} />
                    <Composer session={sessions[1]}>
                        <Box pt={3} px={6}><MessageEditor /></Box>
                        <Toolbar><Spacer /><StopButton /><SendButton /></Toolbar>
                    </Composer>
                </Main>
            </Workspace>;
        }
    "#,
    )
    .unwrap();
    (primary, other)
}

#[test]
fn secondary_composer_submits_only_to_its_bound_session() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().canonicalize().unwrap();
    let (primary, other) = setup_editors(&home, "Private draft", 2);
    let key = format!("input-{other}");
    let result = render(
        &home,
        json!([
            {"t":0.30,"type":"tap","key":key,"wait_s":4},
            {"t":0.40,"type":"ime","commit":"Bound request"},
            {"t":0.50,"type":"key","name":"Enter"}
        ]),
    );
    assert!(
        result
            .iter()
            .any(|e| e["key"] == "input" && e["text"] == "Private draft")
    );
    assert!(result.iter().any(|e| e["key"] == key && e["text"] == ""));
    let reply = result
        .iter()
        .find(|e| e["text"] == "Reply 1 · You said “Bound request”")
        .unwrap();
    assert!(reply["rect"][0].as_f64().unwrap() >= 660.);
    let (host, _) = char_host::open(&home).unwrap();
    assert_eq!(host.draft(primary).unwrap(), "Private draft");
    assert!(host.history(primary, None, 10).unwrap().is_empty());
    assert_eq!(
        host.history(other.session, None, 10).unwrap()[0].text,
        "Bound request"
    );
}

#[test]
fn escape_after_blur_never_cancels_another_pane() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().canonicalize().unwrap();
    let (_, other) = setup_editors(&home, "slow", 100);
    let key = format!("input-{other}");
    let other_stop = format!("stop-{other}");
    let result = render_until(
        &home,
        json!([
            {"t":0.15,"type":"tap","key":"input","wait_s":3},
            {"t":0.25,"type":"key","name":"Enter"},
            {"t":0.40,"type":"move","key":"stop","wait_s":3},
            {"t":0.55,"type":"tap","key":key,"wait_s":3},
            {"t":0.70,"type":"ime","commit":"slow"},
            {"t":0.80,"type":"key","name":"Enter"},
            {"t":1.00,"type":"move","key":other_stop,"wait_s":3},
            {"t":1.20,"type":"key","name":"Escape"},
            {"t":1.35,"type":"key","name":"Escape"},
            {"t":1.65,"type":"move","key":format!("send-{other}"),"wait_s":3},
            {"t":1.85,"type":"key","name":"Escape"}
        ]),
        "2.25",
    );
    assert!(result.iter().any(|e| e["key"] == "stop"));
    assert!(!result.iter().any(|e| e["key"] == other_stop));
}
