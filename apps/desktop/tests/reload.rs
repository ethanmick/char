#![cfg(feature = "scripted")]
//! A failed composer upgrade must not take work in flight or the native draft
//! with it. Use the real out-of-process workers and a disposable runtime.
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader},
    process::{Command, Stdio},
};

#[test]
fn composer_stall_leaves_the_last_editor_and_stream_live() {
    let profile = tempfile::tempdir().unwrap();
    let home = profile.path();
    let ui = home.join("ui");
    fs::create_dir(&ui).unwrap();
    let composer = ui.join("Composer.tsx");
    fs::write(&composer,r#"
      import {Composer, MessageEditor, Toolbar, SendButton, StopButton, Spacer, Text} from "@char/ui";
      export default () => <Composer>
        <MessageEditor/>
        <Toolbar><Text>First version</Text><Spacer/><StopButton/><SendButton/></Toolbar>
      </Composer>
    "#).unwrap();
    fs::write(
        home.join("config.json"),
        json!({"default_harness":char_scripted::ID,"tick_ms":100,"embedded":true}).to_string(),
    )
    .unwrap();
    let script = home.join("events.json");
    let tree = home.join("tree.json");
    fs::write(
        &script,
        json!([
            {"t":0.05,"type":"move","key":"send","wait_s":4},
            {"t":0.20,"type":"ime","commit":"slow"},
            {"t":0.35,"type":"key","name":"Enter"},
            {"t":0.50,"type":"move","key":"timeline","wait_s":3},
            {"t":0.85,"type":"ime","commit":"Native draft"},
            {"t":1.05,"type":"key","name":"ArrowLeft"},
            {"t":1.15,"type":"ime","commit":"!"},
            {"t":2.7,"type":"move","key":"details","wait_s":4},
            {"t":2.85,"type":"tap","key":"stop","wait_s":2}
        ])
        .to_string(),
    )
    .unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_char-desktop"))
        .env_remove("CHAR_SHELL")
        .env_remove("CHAR_SAFE")
        .env("CHAR_UI_TRACE", "1")
        .env("CHAR_HOME", home)
        .env("CHAR_WORKSPACE", home)
        .arg("--script")
        .arg(script)
        .arg("--tree")
        .arg(&tree)
        .args(["--size", "1100x760", "--at", "3.6", "--realtime"])
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut installed = false;
    let mut trace = String::new();
    for line in BufReader::new(child.stderr.take().unwrap()).lines() {
        let line = line.unwrap();
        if !installed
            && line.starts_with("Composer ")
            && line.contains("busy")
            && line.contains("mount=false")
        {
            fs::write(&composer, "export default function Bad(){while(true){} }").unwrap();
            installed = true;
        }
        trace.push_str(&line);
        trace.push('\n');
    }
    assert!(child.wait().unwrap().success() && installed, "{trace}");
    for region in ["Chat", "Header", "Sidebar", "Conversation", "Composer"] {
        assert_eq!(
            trace
                .matches(&format!("{region} generation=1 mount=true"))
                .count(),
            1,
            "{trace}"
        );
        assert!(
            !trace.contains(&format!("{region} generation=2")),
            "{trace}"
        );
    }
    let tree: Value = serde_json::from_slice(&fs::read(tree).unwrap()).unwrap();
    let els = tree["elements"].as_array().unwrap();
    let texts: Vec<_> = els.iter().filter_map(|el| el["text"].as_str()).collect();
    assert!(texts.contains(&"First version"), "{texts:?}");
    assert!(texts.contains(&"Native draf!t"), "{texts:?}");
    assert!(
        texts.iter().any(|t| t.starts_with("This is a slow reply.")),
        "{texts:?}"
    );
    assert!(!els.iter().any(|el| el["key"] == "stop"), "{texts:?}");
}
