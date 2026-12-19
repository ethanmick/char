//! Run the real desktop binary with Rune's headless element tree and an offline harness.
use serde_json::{Value, json};
use std::{fs, process::Command};

fn render(events: Value) -> Vec<Value> {
    let profile = tempfile::tempdir().unwrap();
    let home = profile.path();
    let script = home.join("events.json");
    let tree = home.join("tree.json");
    let config = json!({"default_harness": char_scripted::ID, "tick_ms": 2});
    fs::write(home.join("config.json"), config.to_string()).unwrap();
    fs::write(&script, events.to_string()).unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_char-desktop"))
        .env("CHAR_HOME", home)
        .env("CHAR_WORKSPACE", home)
        .arg("--script")
        .arg(script)
        .arg("--tree")
        .arg(&tree)
        .args(["--size", "1100x760", "--realtime", "--at", "1"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let tree: Value = serde_json::from_slice(&fs::read(tree).unwrap()).unwrap();
    let elements = tree["elements"].as_array().unwrap();
    assert!(
        !elements.iter().any(|e| e["key"] == "details"),
        "unexpected error banner"
    );
    elements.clone()
}

#[test]
fn new_chat_opens_a_blank_composer_and_keeps_the_previous_chat() {
    let ui = render(json!([
        {"t": 0.1, "type": "type", "text": "First chat", "every": 0.01},
        {"t": 0.3, "type": "tap", "key": "send"},
        {"t": 0.5, "type": "move", "key": "timeline", "wait_s": 3},
        {"t": 0.6, "type": "tap", "key": "new"}
    ]));
    assert!(
        ui.iter()
            .any(|e| e["role"] == "button" && e["label"] == "First chat")
    );
    assert!(!ui.iter().any(|e| e["key"] == "timeline"));
    assert!(
        ui.iter()
            .any(|e| e["key"] == "input" && e["text"] == "" && e["focused"] == true)
    );
}

#[test]
fn enter_sends_a_message_and_renders_the_reply() {
    let ui = render(json!([
        {"t": 0.1, "type": "type", "text": "Hello", "every": 0.01},
        {"t": 0.3, "type": "key", "name": "Enter"},
        // The first response gets a copy button once streaming finishes.
        {"t": 0.5, "type": "move", "key": "copy--2", "wait_s": 3}
    ]));
    let transcript: Vec<_> = ui
        .iter()
        .filter(|e| e["path"].as_str().unwrap().contains("/timeline/"))
        .filter_map(|e| e["text"].as_str())
        .collect();
    assert_eq!(transcript, ["Hello", "Reply 1 · You said “Hello”"]);
    assert!(ui.iter().any(|e| e["key"] == "input" && e["text"] == ""));
}

#[test]
fn dismissing_and_reopening_the_compact_picker_distinguishes_sibling_checkouts() {
    let home = tempfile::tempdir().unwrap();
    let work = home.path().join("work/char");
    let personal = home.path().join("personal/char");
    fs::create_dir_all(&work).unwrap();
    fs::create_dir_all(&personal).unwrap();
    fs::write(
        home.path().join("config.json"),
        json!({"share":true,"workspaces":[work,personal],"default_harness":char_scripted::ID})
            .to_string(),
    )
    .unwrap();
    let script = home.path().join("script.json");
    let tree = home.path().join("tree.json");
    fs::write(
        &script,
        json!([
            {"t":0.15,"type":"tap","key":"new-compact"},
            {"t":0.42,"type":"tap","x":450,"y":230},
            {"t":0.7,"type":"tap","key":"new-compact"}
        ])
        .to_string(),
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_char-desktop"))
        .env("CHAR_HOME", home.path())
        .env("CHAR_WORKSPACE", work)
        .arg("--script")
        .arg(script)
        .arg("--tree")
        .arg(&tree)
        .args(["--size", "580x440", "--realtime", "--at", "1.2"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let tree: Value = serde_json::from_slice(&fs::read(tree).unwrap()).unwrap();
    for expected in ["Choose a workspace", "personal/char", "work/char"] {
        assert!(
            tree["elements"]
                .as_array()
                .unwrap()
                .iter()
                .any(|el| el["text"] == expected),
            "{expected}"
        );
    }
}
