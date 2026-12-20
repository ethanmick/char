#![cfg(feature = "scripted")]
//! Exercise the script worker, native variable rows, structured tool notices
//! over a real local socket, and the runtime's compiled-in offline harness.
use serde_json::{Value, json};
use std::{fs, process::Command};

fn render(profile: &str, input: &str, extra: Vec<Value>) -> Vec<Value> {
    // Like the other desktop suites, keep real-time input on one GPU window
    // and wait for the mounted composer before entering the harness command.
    static RENDER: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _frame = RENDER.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    fs::write(
        home.join("config.json"),
        json!({
            "default_harness":char_scripted::ID, "tick_ms":3
        })
        .to_string(),
    )
    .unwrap();
    fs::create_dir(home.join("ui")).unwrap();
    if !profile.is_empty() {
        fs::write(home.join("ui/Conversation.tsx"), profile).unwrap();
    }
    let mut events = vec![
        json!({"t":0.01,"type":"move","key":"send","wait_s":4}),
        json!({"t":0.2,"type":"type","text":input,"every":0.01}),
        json!({"t":0.4,"type":"key","name":"Enter"}),
    ];
    events.extend(extra);
    let script = home.join("events.json");
    let tree = home.join("tree.json");
    fs::write(&script, serde_json::to_vec(&events).unwrap()).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_char-desktop"))
        .env_remove("CHAR_SAFE")
        .env_remove("CHAR_SHELL")
        .env("CHAR_HOME", home)
        .env("CHAR_WORKSPACE", home)
        .arg("--script")
        .arg(script)
        .arg("--tree")
        .arg(&tree)
        .args(["--realtime", "--at", "2.0", "--size", "1100x760"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let tree: Value = serde_json::from_slice(&fs::read(tree).unwrap()).unwrap();
    let nodes = tree["elements"].as_array().unwrap();
    assert!(!nodes.iter().any(|e| e["key"] == "details"));
    nodes.clone()
}

#[test]
fn collapse_tools_then_disclose_one_native_result() {
    let tree = render(
        r#"
        import React from "react";
        import { Conversation, ToolCommand, ToolOutput, PlainText, CopyMessage, Text } from "@char/ui";
        const Response = ({item,highlights}) => <>
          {item.durationMs != null && <Text>Timed response</Text>}
          <PlainText highlights={highlights}/>
          <CopyMessage />
        </>;
        const Terminal = () => <><ToolCommand/><ToolOutput/></>;
        export default () => <Conversation groupBy={item=>item.kind==="tool"?"tools":null}
           highlights={()=>["Complete"]} parts={{AssistantMessage:Response,ToolCall:Terminal}} />;
    "#,
        "tools",
        vec![
            json!({"t":0.8,"type":"tap","key":"group--3","wait_s":4}),
            json!({"t":1.45,"type":"tap","key":"output--3","wait_s":4}),
        ],
    );
    for text in [
        "cat README.md",
        "echo ready",
        "2 tool calls",
        "Simulated output",
        "Timed response",
        "**Complete** · No commands were executed.",
    ] {
        assert_eq!(
            tree.iter().filter(|e| e["text"] == text).count(),
            1,
            "{text}"
        );
    }
    assert!(
        tree.iter()
            .any(|e| e["role"] == "mark" && e["text"] == "Complete")
    );
}

#[test]
fn groups_consecutive_assistant_messages_under_one_heading() {
    let tree = render(
        r#"
        import React from "react";
        import { Conversation } from "@char/ui";
        export default () => <Conversation groupBy={item=>item.kind==="assistant"?"Agent":null}/>;
    "#,
        "messages",
        vec![json!({"t":0.95,"type":"tap","key":"group--2","wait_s":4})],
    );
    for text in ["Agent · 2", "First note", "Second note"] {
        assert!(tree.iter().any(|e| e["text"] == text), "{text}");
    }
}

#[test]
fn default_tools_are_independent_one_line_disclosures() {
    let tree = render("", "inspect tools", vec![]);
    let buttons: Vec<_> = tree
        .iter()
        .filter(|e| e["key"].as_str().is_some_and(|s| s.starts_with("tool-")))
        .collect();
    assert_eq!(buttons.len(), 3);
    for (button, label) in buttons.iter().zip([
        "Completed · zsh · Read README.md",
        "Completed · github.get_repo · Look up the repository",
        "Failed · bash · cargo test",
    ]) {
        let text = button["label"].as_str().unwrap();
        assert!(
            text.starts_with("Expand") && text.contains(label) && !text.contains('\n'),
            "{text}"
        );
    }
    assert!(!tree.iter().any(|e| e["text"] == "Output"
        || e["text"] == "Simulated test failure"
        || e["text"] == "/bin/zsh -lc 'cat README.md'"
        || e["key"].as_str().is_some_and(|s| s.starts_with("group-"))));
}

#[test]
fn opening_a_tool_loads_the_input_and_output_beyond_the_history_preview() {
    let tree = render(
        "",
        "inspect tools",
        vec![json!({"t":0.9,"type":"tap","key":"tool--3","wait_s":4})],
    );
    assert!(
        tree.iter()
            .any(|e| e["text"] == "/bin/zsh -lc 'cat README.md'")
    );
    assert!(tree.iter().any(|e| {
        e["text"]
            .as_str()
            .is_some_and(|text| text.ends_with("End of file"))
    }));
}

#[test]
fn swapping_disclosures_with_the_same_open_count_updates_both_rows() {
    let tree = render(
        r#"
        import {Conversation} from "@char/ui";
        export default () => <Conversation/>;
    "#,
        "tools",
        vec![
            json!({"t":0.8,"type":"tap","key":"tool--3","wait_s":3}),
            // Space must close the same disclosure, not open its neighbor.
            json!({"t":1.05,"type":"type","text":" "}),
            json!({"t":1.36,"type":"tap","key":"tool--5","wait_s":3}),
        ],
    );
    assert!(
        tree.iter()
            .any(|e| e["key"] == "tool--5" && e["focused"] == true)
    );
    for (key, action) in [("tool--3", "Expand"), ("tool--5", "Collapse")] {
        assert!(
            tree.iter()
                .any(|e| e["key"] == key
                    && e["label"].as_str().is_some_and(|s| s.starts_with(action)))
        );
    }
    assert_eq!(
        tree.iter()
            .filter(|e| e["text"] == "Simulated output")
            .count(),
        1
    );
}

#[test]
fn retained_starts_are_historical_and_expand_independently_of_results() {
    let tree = render(
        r#"import { Conversation } from "@char/ui";
        export default () => <Conversation rollup={() => true} />;"#,
        "tools",
        vec![json!({"t":0.85,"type":"tap","key":"tool--2","wait_s":4})],
    );
    for (key, prefix) in [
        ("tool--2", "Collapse · Started"),
        ("tool--3", "Expand · Completed"),
    ] {
        assert!(
            tree.iter()
                .any(|e| e["key"] == key
                    && e["label"].as_str().is_some_and(|s| s.starts_with(prefix)))
        );
    }
    assert!(!tree.iter().any(|e| e["text"] == "Simulated output"));
}
