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
    let tree = picker(
        "580x440",
        json!([
            {"t":0.15,"type":"tap","key":"new-compact"},
            {"t":0.42,"type":"tap","x":450,"y":230},
            {"t":0.7,"type":"tap","key":"new-compact"}
        ]),
    );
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

#[test]
fn find_from_picker_focuses_search_instead_of_typing_into_the_draft() {
    for size in ["580x440", "1100x760"] {
        let tree = picker(
            size,
            json!([
                {"t":0.35,"type":"key","name":"n","cmd":true},
                {"t":0.72,"type":"key","name":"f","cmd":true},
                {"t":0.85,"type":"type","text":"zzz","every":0.01}
            ]),
        );
        let elements = tree["elements"].as_array().unwrap();
        assert!(
            elements
                .iter()
                .any(|e| e["key"] == "search" && e["focused"] == true && e["text"] == "zzz"),
            "{size}"
        );
        assert!(
            elements
                .iter()
                .any(|e| e["key"] == "input" && e["text"] == ""),
            "{size}"
        );
    }
}
fn picker(size: &str, events: Value) -> Value {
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
    fs::write(&script, events.to_string()).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_char-desktop"))
        .env("CHAR_HOME", home.path())
        .env("CHAR_WORKSPACE", work)
        .arg("--script")
        .arg(script)
        .arg("--tree")
        .arg(&tree)
        .args(["--size", size, "--realtime", "--at", "1.2"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let tree: Value = serde_json::from_slice(&fs::read(tree).unwrap()).unwrap();
    tree
}

#[test]
fn live_sidebar_replacement_keeps_running_chat_draft_and_last_good_callbacks() {
    use std::io::{BufRead, BufReader};
    use std::process::Stdio;

    let profile = tempfile::tempdir().unwrap();
    let home = profile.path();
    let script = home.join("input.json");
    let tree = home.join("tree.json");
    let dir = home.join("ui");
    fs::write(
        home.join("config.json"),
        json!({"default_harness":char_scripted::ID,"tick_ms":130}).to_string(),
    )
    .unwrap();
    fs::write(
        &script,
        json!([
            {"t":0.1,"type":"type","text":"slow","every":0.02},
            {"t":0.4,"type":"key","name":"Enter"},
            {"t":0.6,"type":"type","text":"preserved draft","every":0.03},
            {"t":1.9,"type":"move","key":"details","wait_s":4},
            {"t":2.1,"type":"tap","x":58,"y":150}
        ])
        .to_string(),
    )
    .unwrap();

    let mut app = Command::new(env!("CARGO_BIN_EXE_char-desktop"))
        .env("CHAR_HOME", home)
        .env("CHAR_WORKSPACE", home)
        .env_remove("CHAR_SAFE")
        .env("CHAR_SIDEBAR_TRACE", "1")
        .arg("--script")
        .arg(script)
        .arg("--tree")
        .arg(&tree)
        .args(["--size", "1100x760", "--realtime", "--at", "2.7"])
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // Synchronize with actual worker commits, independent of GPU startup time.
    let mut installed = false;
    let mut broken = false;
    let mut trace = String::new();
    for line in BufReader::new(app.stderr.take().unwrap()).lines() {
        let line = line.unwrap();
        if !installed && line.contains("fields=upsert operations=1") {
            char_sidebar::manage(Some(&dir), Some("grouped")).unwrap();
            installed = true;
        } else if line.contains("generation=2 mount=true") {
            fs::write(dir.join("Sidebar.tsx"), "export default function (").unwrap();
            broken = true;
        }
        trace.push_str(&line);
        trace.push('\n');
    }
    assert!(app.wait().unwrap().success() && broken, "{trace}");
    assert_eq!(
        trace.matches("mount=false fields=upsert").count(),
        1,
        "{trace}"
    );
    let ui: Value = serde_json::from_slice(&fs::read(tree).unwrap()).unwrap();
    let elements = ui["elements"].as_array().unwrap();
    assert!(
        elements.iter().any(|e| e["text"] == "Show workspaces"),
        "{trace}"
    );
    assert!(
        elements
            .iter()
            .any(|e| e["key"] == "input" && e["text"] == "preserved draft")
    );
    assert!(elements.iter().any(|e| e["key"] == "stop"));
    assert!(elements.iter().any(|e| {
        e["text"]
            .as_str()
            .is_some_and(|s| s.starts_with("This is a slow reply."))
    }));
    assert!(elements.iter().any(|e| e["key"] == "details"));
    assert!(char_sidebar::manage(Some(&dir), Some("init")).is_err());
    char_sidebar::manage(Some(&dir), Some("restore")).unwrap();
    assert!(!dir.join("Sidebar.tsx").exists());
    assert!(
        fs::read_dir(dir)
            .unwrap()
            .flatten()
            .any(|f| fs::read_to_string(f.path()).unwrap() == "export default function (")
    );
}

#[test]
fn search_matches_saved_draft_previews() {
    let ui = render(json!([
        {"t":0.10,"type":"type","text":"Find the polynomial","every":0.005},
        {"t":0.40,"type":"key","name":"n","cmd":true},
        {"t":0.63,"type":"key","name":"f","cmd":true},
        {"t":0.73,"type":"type","text":"polynomial","every":0.005}
    ]));
    assert!(
        ui.iter()
            .any(|e| e["key"] == "search" && e["text"] == "polynomial")
    );
    assert!(
        ui.iter()
            .any(|e| e["label"] == "Draft · Find the polynomial")
    );
}

#[test]
fn archive_filter_hides_the_archived_chat_from_the_active_list() {
    let ui = render(json!([
        {"t":0.1,"type":"type","text":"Archive me","every":0.01},
        {"t":0.25,"type":"key","name":"Enter"},
        {"t":0.5,"type":"tap","key":"archive","wait_s":3},
        {"t":0.7,"type":"tap","key":"archive-filter","wait_s":3}
    ]));
    assert!(ui.iter().any(|e| e["key"] == "restore"));
    assert!(ui.iter().any(|e| e["label"] == "Show archived chats"));
    assert!(
        !ui.iter()
            .any(|e| e["role"] == "button" && e["label"] == "Archive me")
    );
}
