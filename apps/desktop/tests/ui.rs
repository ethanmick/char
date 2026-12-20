//! Run the real desktop binary with Rune's headless element tree and an offline harness.
use serde_json::{Value, json};
use std::{fs, process::Command};

// These scenarios send real-time input through the same GPU. Keep the scripted
// window in the foreground of the test runner while its independent workers
// start. The long profile-lock test waits outside this critical section.
static RENDER: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn render(events: Value) -> Vec<Value> {
    render_sidebar(events, None)
}

fn render_sidebar(mut events: Value, source: Option<&str>) -> Vec<Value> {
    let _frame = RENDER.lock().unwrap_or_else(|e| e.into_inner());
    // The provisional native editor may be available before all TSX placements
    // are mounted. Start scripted interaction when the toolbar is available.
    events
        .as_array_mut()
        .unwrap()
        .insert(0, json!({"t":0.01,"type":"move","key":"send","wait_s":4}));
    let profile = tempfile::tempdir().unwrap();
    let home = profile.path();
    if let Some(source) = source {
        fs::create_dir(home.join("ui")).unwrap();
        fs::write(home.join("ui/Sidebar.tsx"), source).unwrap();
    }
    let script = home.join("events.json");
    let tree = home.join("tree.json");
    let config = json!({"default_harness": char_scripted::ID, "tick_ms": 2});
    fs::write(home.join("config.json"), config.to_string()).unwrap();
    fs::write(&script, events.to_string()).unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_char-desktop"))
        .env_remove("CHAR_SAFE")
        .env("CHAR_HOME", home)
        .env("CHAR_WORKSPACE", home)
        .arg("--script")
        .arg(script)
        .arg("--tree")
        .arg(&tree)
        .args(["--size", "1100x760", "--realtime", "--at", "1.5"])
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
            {"t":0.15,"type":"tap","key":"folder","wait_s":4},
            {"t":0.42,"type":"tap","x":540,"y":230},
            {"t":0.7,"type":"tap","key":"folder","wait_s":4}
        ]),
    );
    let elements = tree["elements"].as_array().unwrap();
    assert!(!elements.iter().any(|e| e["key"] == "sidebar"));
    let rect = |key| &elements.iter().find(|e| e["key"] == key).unwrap()["rect"];
    assert_eq!(rect("folder-picker")[0], rect("folder")[0]);
    for expected in ["Browse folders…", "personal/char", "work/char"] {
        assert!(
            elements.iter().any(|el| el["text"] == expected),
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
                {"t":0.35,"type":"key","name":"o","cmd":true},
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

#[test]
fn folder_popover_keeps_search_and_opens_a_saved_project() {
    let tree = picker(
        "1100x760",
        json!([
            {"t":0.1,"type":"tap","key":"folder","wait_s":4}
        ]),
    );
    let elements = tree["elements"].as_array().unwrap();
    assert!(elements.iter().any(|e| e["key"] == "search"));
    let other = elements
        .iter()
        .find(|e| e["label"] == "New chat in personal/char on This Mac")
        .unwrap();
    assert!(!other["path"].as_str().unwrap().contains("/sidebar/"));
    let tree = picker(
        "1100x760",
        json!([
            {"t":0.1,"type":"tap","key":"folder","wait_s":4},
            {"t":0.35,"type":"tap","key":other["key"]},
            {"t":0.75,"type":"key","name":"n","cmd":true}
        ]),
    );
    let elements = tree["elements"].as_array().unwrap();
    assert!(!elements.iter().any(|e| e["key"] == "folder-picker"));
    assert!(elements.iter().any(|e| {
        e["key"] == "folder" && e["label"].as_str().unwrap().contains("personal/char")
    }));
}

#[test]
fn escape_returns_to_the_existing_draft() {
    let tree = picker(
        "580x440",
        json!([
            {"t":0.1,"type":"tap","key":"input","wait_s":4},
            {"t":0.2,"type":"type","text":"Keep","every":0.01},
            {"t":0.4,"type":"key","name":"o","cmd":true},
            {"t":0.5,"type":"move","key":"folder-picker","wait_s":3},
            {"t":0.65,"type":"key","name":"Escape"},
            {"t":0.8,"type":"type","text":" typing","every":0.01}
        ]),
    );
    let elements = tree["elements"].as_array().unwrap();
    assert!(!elements.iter().any(|e| e["key"] == "folder-picker"));
    assert!(
        elements
            .iter()
            .any(|e| e["key"] == "input" && e["text"] == "Keep typing")
    );
}

#[test]
fn local_browse_requests_a_folder_and_cancel_preserves_the_draft() {
    let tree = picker(
        "580x440",
        json!([
            {"t":0.1,"type":"tap","key":"input","wait_s":4},
            {"t":0.2,"type":"type","text":"Keep this","every":0.01},
            {"t":0.4,"type":"tap","key":"folder","wait_s":4},
            {"t":0.6,"type":"tap","key":"browse"},
            {"t":0.8,"type":"file-dialog-cancel"}
        ]),
    );
    let elements = tree["elements"].as_array().unwrap();
    assert!(
        elements
            .iter()
            .any(|e| e["key"] == "input" && e["text"] == "Keep this" && e["focused"] == true)
    );
    assert!(!elements.iter().any(|e| e["key"] == "folder-picker"));
    let tree = picker(
        "580x440",
        json!([
            {"t":0.1,"type":"tap","key":"folder","wait_s":4},
            {"t":0.3,"type":"tap","key":"browse"}
        ]),
    );
    assert_eq!(tree["fileDialog"]["kind"], "folder");
}

fn picker(size: &str, events: Value) -> Value {
    let _frame = RENDER.lock().unwrap_or_else(|e| e.into_inner());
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
    let _frame = RENDER.lock().unwrap_or_else(|e| e.into_inner());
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
            {"t":0.01,"type":"move","key":"send","wait_s":4},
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
        if !installed && line.contains("fields=upsert operations=") {
            char_ui_runtime::manage(Some(&dir), Some("grouped")).unwrap();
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
    assert!(char_ui_runtime::manage(Some(&dir), Some("init")).is_err());
    char_ui_runtime::manage(Some(&dir), Some("restore")).unwrap();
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
        {"t":0.59,"type":"move","key":"search","wait_s":4},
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
fn archive_opens_a_focused_new_chat_and_keeps_the_active_sidebar() {
    let ui = render(json!([
        {"t":0.1,"type":"type","text":"Keep me","every":0.005},
        {"t":0.2,"type":"key","name":"Enter"},
        {"t":0.34,"type":"move","key":"archive","wait_s":3},
        {"t":0.4,"type":"tap","key":"new"},
        {"t":0.65,"type":"type","text":"Archive me","every":0.005},
        {"t":0.8,"type":"key","name":"Enter"},
        {"t":1.0,"type":"tap","key":"archive","wait_s":3}
    ]));
    assert!(
        ui.iter()
            .any(|e| e["key"] == "input" && e["text"] == "" && e["focused"] == true)
    );
    assert!(
        ui.iter()
            .any(|e| e["role"] == "button" && e["label"] == "Keep me")
    );
    assert!(!ui.iter().any(|e| e["key"] == "restore"
        || e["key"] == "timeline"
        || e["key"] == "archive-filter"
        || e["label"] == "Archive me"));
}

#[test]
fn clicking_search_during_archive_keeps_the_query_out_of_the_next_draft() {
    let ui = render(json!([
        {"t":0.1,"type":"type","text":"Review the launch checklist","every":0.005},
        {"t":0.32,"type":"key","name":"Enter"},
        {"t":0.53,"type":"move","key":"archive","wait_s":4},
        {"t":0.7,"type":"tap","key":"archive"},
        {"t":0.8,"type":"tap","key":"search"},
        {"t":1.2,"type":"type","text":"checklist","every":0.01}
    ]));
    assert!(
        ui.iter()
            .any(|e| e["key"] == "search" && e["focused"] == true && e["text"] == "checklist")
    );
    assert!(ui.iter().any(|e| e["key"] == "input" && e["text"] == ""));
    assert!(!ui.iter().any(|e| e["key"] == "timeline"));
}

#[test]
fn partial_override_keeps_native_selection_and_the_inherited_controls() {
    let ui = render_sidebar(
        json!([
            {"t":0.1,"type":"type","text":"Keep this","every":0.005},
            {"t":0.25,"type":"key","name":"Enter"},
            {"t":0.38,"type":"move","key":"timeline","wait_s":3},
            {"t":0.45,"type":"tap","key":"new","wait_s":2},
            {"t":0.65,"type":"tap","x":70,"y":185},
            {"t":0.84,"type":"move","key":"timeline","wait_s":3}
        ]),
        Some(
            r#"
        import React from "react";
        import { ChatSidebar, SessionRow, Text, Row, Icon } from "@char/ui";
        function Footer(){return <Row><Icon name="terminal"/><Text>My footer</Text></Row>}
        function Entry(props){return <SessionRow {...props} leading={<Text>+</Text>} subtitle={<Text>Project</Text>} />}
        export default props => <ChatSidebar {...props} rowHeight={50} parts={{Footer, SessionRow: Entry}} />
    "#,
        ),
    );
    assert!(ui.iter().any(|e| e["text"] == "My footer"));
    assert!(ui.iter().any(|e| e["text"] == "+"));
    let sidebar_rect = |text: &str| {
        let el = ui
            .iter()
            .find(|e| e["text"] == text && e["path"].as_str().unwrap().contains("/sidebar/"))
            .unwrap();
        &el["rect"]
    };
    let title = sidebar_rect("Keep this");
    let subtitle = sidebar_rect("Project");
    assert!(title[3].as_f64().unwrap() > 0.0);
    assert!(
        title[1].as_f64().unwrap() + title[3].as_f64().unwrap() <= subtitle[1].as_f64().unwrap()
    );
    assert!(ui.iter().any(|e| e["key"] == "timeline"));
    assert!(ui.iter().any(|e| e["key"] == "search"));
    assert!(
        ui.iter()
            .any(|e| e["key"] == "input" && e["focused"] == true)
    );
}

#[test]
fn native_scroll_replaces_the_mounted_range_in_a_large_list() {
    let ui = render_sidebar(
        json!([
            // Only the mounted TSX fixture has this control. The native
            // startup placeholder also has New chat and Search.
            {"t":0.1,"type":"move","key":"list-heading","wait_s":3},
            {"t":0.2,"type":"scroll","x":130,"y":300,"dy":-3800,"dur":0.4}
        ]),
        Some(
            r#"
        import React from "react";
        import { ChatSidebar, VirtualList, Text, Row } from "@char/ui";
        function Heading(){return <Row control="list-heading" height={42}><Text>Lines</Text></Row>}
        const items=Array.from({length:5000},(_,i)=>String(i));
        function List(){return <VirtualList items={items} itemKey={s=>s} renderItem={s=><Text>{"Line "+s}</Text>}/>}
        export default props=><ChatSidebar {...props} parts={{SessionList:List,Heading}}/>
    "#,
        ),
    );
    let lines: Vec<_> = ui
        .iter()
        .filter(|e| e["text"].as_str().is_some_and(|t| t.starts_with("Line ")))
        .collect();
    assert!(lines.len() <= 60);
    assert!(lines.iter().any(
        |e| e["text"] == "Line 105" && (160.0..700.0).contains(&e["rect"][1].as_f64().unwrap())
    ));
    assert!(!lines.iter().any(|e| e["text"] == "Line 0"));
}

fn ember(home: &std::path::Path, project: &std::path::Path, events: Value) -> Vec<Value> {
    let _frame = RENDER.lock().unwrap_or_else(|e| e.into_inner());
    let script = home.join("events.json");
    let tree = home.join("ember.json");
    fs::write(
        home.join("config.json"),
        json!({"default_harness":char_scripted::ID,"tick_ms":2}).to_string(),
    )
    .unwrap();
    fs::write(&script, events.to_string()).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_char-desktop"))
        .env_remove("CHAR_SAFE")
        .env("CHAR_SHELL", "ember")
        .env("CHAR_HOME", home)
        .env("CHAR_WORKSPACE", project)
        .args(["--window", "ember", "--size", "390x118", "--script"])
        .arg(script)
        .arg("--tree")
        .arg(&tree)
        .args(["--realtime", "--at", "1.6"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let frame: Value = serde_json::from_slice(&fs::read(tree).unwrap()).unwrap();
    assert_eq!(
        frame["viewport"][0], 390.0,
        "sending and expanding Details must preserve the panel width"
    );
    let elements = frame["elements"].as_array().unwrap();
    if let Some(report) = elements.iter().find(|e| {
        e["text"]
            .as_str()
            .is_some_and(|s| s.contains("ember.submit"))
    }) {
        let rect = &report["rect"];
        assert!(
            rect[1].as_f64().unwrap() + rect[3].as_f64().unwrap()
                <= frame["viewport"][1].as_f64().unwrap() - 10.,
            "the common worktree failure must fit in the expanded panel"
        );
    }
    let hide = elements.iter().find(|e| e["key"] == "hide").unwrap();
    let rect = &hide["rect"];
    assert!(rect[0].as_f64().unwrap() + rect[2].as_f64().unwrap() <= 390.);
    elements.clone()
}

#[test]
fn ember_keeps_the_workspace_draft_and_starts_each_chat_in_its_own_checkout() {
    let home = tempfile::tempdir().unwrap();
    let repo = tempfile::tempdir().unwrap();
    let path = repo.path().canonicalize().unwrap();
    for args in [
        &["init", "-q"][..],
        &["commit", "--allow-empty", "-qm", "first"],
    ] {
        let status = Command::new("git")
            .current_dir(&path)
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
            .status()
            .unwrap();
        assert!(status.success());
    }
    let draft = {
        let (mut host, _) = char_host::open(home.path()).unwrap();
        let draft = host
            .create_in(char_scripted::ID, "Prior chat", Some(&path))
            .unwrap();
        host.dispatch(draft.id, char_api::Command::SaveDraft("Untouched".into()))
            .unwrap();
        draft.id
    };
    let ui = ember(
        home.path(),
        &path,
        json!([
          {"t":0.08,"type":"type","text":"First request","every":0.005},
          {"t":0.2,"type":"key","name":"Enter"},
          {"t":0.22,"type":"ime","commit":"While starting"},
          {"t":0.24,"type":"key","name":"Enter"},
          {"t":0.4,"type":"move","key":"started","wait_s":4},
          {"t":0.45,"type":"tap","key":"workspace"},
          {"t":0.68,"shortcut":"ctrl+shift+space"},
          {"t":0.85,"type":"type","text":"Second request","every":0.005},
          {"t":1,"type":"tap","key":"dispatch"},
          {"t":1.2,"type":"move","key":"started","wait_s":4}
        ]),
    );
    assert!(
        ui.iter()
            .any(|e| e["key"] == "request" && e["focused"] == true && e["text"] == "")
    );
    let host = char_host::attach(home.path()).unwrap();
    assert_eq!(host.open(draft).unwrap().draft, "Untouched");
    let catalog = host.catalog().unwrap();
    let sessions = catalog.sessions;
    assert_eq!(sessions.len(), 4);
    let mut checkouts = std::collections::HashSet::new();
    for (s, request) in sessions
        .iter()
        .zip(["Second request", "While starting", "First request"])
    {
        assert_eq!(s.project(), Some(path.as_path()));
        let dir = s.workspace.as_ref().unwrap();
        assert_ne!(dir, &path);
        assert!(dir.join(".git").is_file() && checkouts.insert(dir));
        let items = host.page(s.id, None, 10).unwrap().items;
        assert_eq!(items[0].text, request);
        assert_eq!(items[1].kind, char_api::Kind::Assistant);
    }
    let next = host
        .create(
            host.register(&path).unwrap().id,
            char_scripted::ID,
            "Normal chat",
            char_api::client::Uuid::new_v4(),
        )
        .unwrap();
    assert!(
        !host
            .open(next.session)
            .unwrap()
            .session
            .setup
            .options
            .contains_key(char_host::worktree::ID)
    );
}

#[test]
fn ember_never_falls_back_to_local_and_preserves_text_on_failure() {
    let home = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();
    let ui = ember(
        home.path(),
        project.path(),
        json!([
          {"t":0.1,"type":"type","text":"Keep my input","every":0.005},
          {"t":0.25,"type":"key","name":"Enter"},
          {"t":0.5,"type":"move","key":"details","wait_s":4},
          {"t":0.6,"type":"key","name":"Enter"},
          {"t":0.9,"type":"tap","key":"details","wait_s":4}
        ]),
    );
    assert!(
        ui.iter()
            .any(|e| e["key"] == "request" && e["text"] == "Keep my input")
    );
    assert!(ui.iter().any(|e| e["key"] == "copy-report"));
    let host = char_host::attach(home.path()).unwrap();
    assert!(
        host.catalog()
            .unwrap()
            .sessions
            .iter()
            .all(|s| !s.setup.started)
    );
    assert_eq!(
        host.catalog().unwrap().sessions.len(),
        1,
        "only the initial workspace chat should remain after two failures"
    );
}

#[test]
fn ember_opens_a_separate_profile_only_after_an_explicit_choice() {
    let root = tempfile::tempdir().unwrap();
    let home = root.path();
    let project = tempfile::tempdir().unwrap();
    let (owner, _) = char_host::open(home).unwrap();
    let separate = home.join("ember");
    let launch = |shell: &str, events: Value| {
        let script = home.join("events.json");
        let tree = home.join("workspace.json");
        fs::write(&script, events.to_string()).unwrap();
        let result = Command::new(env!("CARGO_BIN_EXE_char-desktop"))
            .env_remove("CHAR_SAFE")
            .env("CHAR_HOME", home)
            .env("CHAR_WORKSPACE", project.path())
            .env("CHAR_SHELL", shell)
            .args(["--window", "workspace", "--size", "580x440", "--script"])
            .arg(script)
            .arg("--tree")
            .arg(&tree)
            .args(["--realtime", "--at", "0.6"])
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        serde_json::from_slice::<Value>(&fs::read(tree).unwrap()).unwrap()["elements"]
            .as_array()
            .unwrap()
            .clone()
    };

    let busy = launch(
        "ember",
        json!([
            {"t":0.1,"type":"tap","key":"retry"},
            {"t":0.25,"type":"tap","key":"details"}
        ]),
    );
    assert!(busy.iter().any(|e| e["key"] == "separate"));
    assert!(busy.iter().any(|e| e["key"] == "copy-report"));
    assert!(busy.iter().any(|e| {
        e["text"]
            .as_str()
            .is_some_and(|s| s.contains("ember.profile.busy") && s.contains("server.socket"))
    }));
    assert!(!separate.exists());

    let recovered = launch("ember", json!([{"t":0.1,"type":"tap","key":"separate"}]));
    assert!(recovered.iter().any(|e| e["text"] == "Ember profile"));
    assert!(recovered.iter().any(|e| e["key"] == "input"));
    assert!(owner.sessions().unwrap().is_empty());
    assert!(separate.join("char.sqlite3").is_file());
    let reopened = launch("ember-separate", json!([]));
    assert!(reopened.iter().any(|e| e["text"] == "Ember profile"));
    let other = char_host::attach(&separate).unwrap();
    let sessions = other.catalog().unwrap().sessions;
    assert_eq!(sessions.len(), 1);
    assert_eq!(
        sessions[0].project(),
        Some(project.path().canonicalize().unwrap().as_path())
    );
    assert!(owner.sessions().unwrap().is_empty());
}

#[test]
fn contributed_worktree_menus_apply_the_chosen_branch_and_return_focus() {
    let _frame = RENDER.lock().unwrap_or_else(|e| e.into_inner());
    let home = tempfile::tempdir().unwrap();
    let repo = tempfile::tempdir().unwrap();
    for args in [
        vec!["init", "-q", "-b", "feature"],
        vec!["commit", "--allow-empty", "-qm", "first"],
    ] {
        assert!(
            Command::new("git")
                .current_dir(repo.path())
                .args([
                    "-c",
                    "user.name=Test",
                    "-c",
                    "user.email=test@example.org",
                    "-c",
                    "commit.gpgsign=false",
                    "-c",
                    "core.hooksPath=/dev/null"
                ])
                .args(args)
                .status()
                .unwrap()
                .success()
        );
    }
    let root = home.path();
    fs::write(
        root.join("config.json"),
        json!({"default_harness":char_scripted::ID,"embedded":true}).to_string(),
    )
    .unwrap();
    fs::write(
        root.join("script.json"),
        json!([
          {"t":0.15,"type":"tap","key":"mode","wait_s":3},
          {"t":0.32,"type":"menu-pick","id":"HEAD"},
          {"t":0.48,"type":"tap","key":"base","wait_s":3},
          {"t":0.72,"type":"menu-pick","id":"refs/heads/feature"},
          {"t":0.94,"type":"ime","commit":"A draft"}
        ])
        .to_string(),
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_char-desktop"))
        .env_remove("CHAR_SAFE")
        .env_remove("CHAR_SHELL")
        .env("CHAR_HOME", root)
        .env("CHAR_WORKSPACE", repo.path())
        .arg("--script")
        .arg(root.join("script.json"))
        .arg("--tree")
        .arg(root.join("tree.json"))
        .args(["--size", "580x440", "--realtime", "--at", "1.65"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let tree: Value = serde_json::from_slice(&fs::read(root.join("tree.json")).unwrap()).unwrap();
    let ui = tree["elements"].as_array().unwrap();
    assert!(ui.iter().any(|e| {
        e["key"] == "base"
            && e["label"]
                .as_str()
                .is_some_and(|label| label.contains("Start from feature"))
    }));
    assert!(
        ui.iter()
            .any(|e| e["key"] == "input" && e["text"] == "A draft" && e["focused"] == true)
    );
    assert!(!root.join("worktrees").exists());
}

#[test]
fn freehand_switch_retains_draft_and_reopens_multiline_prompt() {
    let _frame = RENDER.lock().unwrap_or_else(|e| e.into_inner());
    let home = tempfile::tempdir().unwrap();
    let root = home.path();
    fs::write(root.join("config.json"), r#"{"embedded":true,"tick_ms":4}"#).unwrap();
    let script = root.join("events.json");
    let tree = root.join("tree.json");
    fs::write(
        &script,
        json!([
            {"t":0.05,"type":"move","key":"harness","wait_s":4},
            {"t":0.16,"type":"ime","commit":"Keep this draft"},
            {"t":0.35,"type":"tap","key":"harness"},
            {"t":0.50,"type":"menu-pick","id":"local.freehand#harness"},
            {"t":0.70,"type":"tap","key":"freehand-settings","wait_s":4},
            {"t":0.90,"type":"tap","key":"system-prompt","wait_s":3},
            {"t":1.00,"type":"key","name":"a","cmd":true},
            {"t":1.14,"type":"ime","commit":"First line"},
            {"t":1.24,"type":"key","name":"Enter"},
            {"t":1.37,"type":"ime","commit":"Second line"},
            {"t":1.48,"type":"tap","key":"save-settings"},
            {"t":1.68,"type":"tap","key":"freehand-settings","wait_s":3}
        ])
        .to_string(),
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_char-desktop"))
        .env_remove("CHAR_SAFE")
        .env("CHAR_HOME", root)
        .env("CHAR_WORKSPACE", root)
        .arg("--script")
        .arg(script)
        .arg("--tree")
        .arg(&tree)
        .args(["--size", "1100x760", "--realtime", "--at", "2.1"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let data: Value = serde_json::from_slice(&fs::read(tree).unwrap()).unwrap();
    assert!(
        data["elements"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["key"] == "system-prompt"
                && e["text"] == "First line\nSecond line"
                && e["rect"][3].as_f64().unwrap() > 250.)
    );
    let (rt, _) = char_host::open(root).unwrap();
    let s = &rt.sessions().unwrap()[0];
    assert_eq!(s.harness, "local.freehand#harness");
    assert_eq!(rt.draft(s.id).unwrap(), "Keep this draft");
}
