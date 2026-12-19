use std::{
    io::Write,
    process::{Command, Stdio},
};
use tempfile::TempDir;

fn run(dir: &TempDir, input: &str, success: bool) -> String {
    let mut child = Command::new(env!("CARGO_BIN_EXE_char"))
        .args(["--home", dir.path().to_str().unwrap(), "--details"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.success(), success, "{out:?}");
    format!(
        "{}{}",
        String::from_utf8(out.stdout).unwrap(),
        String::from_utf8(out.stderr).unwrap()
    )
}

#[cfg(feature = "scripted")]
#[test]
fn pipe_uses_the_same_saved_sessions_across_processes() {
    let dir = TempDir::new().unwrap();
    std::fs::write(
        dir.path().join("config.json"),
        r#"{"default_harness":"local.scripted#harness"}"#,
    )
    .unwrap();
    run(
        &dir,
        "hello\n/wait\n/draft pending\n/new Review\npermission\n/wait\n/deny\n",
        true,
    );
    let output = run(&dir, "/list\n/history\n/switch 1\n/send\n", true);
    assert!(output.contains("#2  Scripted  ·  Review"));
    assert!(output.contains("Read skipped."));
    assert!(output.contains("Reply 2 · You said “pending”"));
    assert!(!output.contains("Reply 3"));
}

#[test]
fn config_errors_are_separate_and_omit_private_values() {
    let dir = TempDir::new().unwrap();
    let file = dir.path().join("config.json");
    std::fs::write(&file, r#"{"secret":"never-print-me"}"#).unwrap();
    let out = run(&dir, "", false);
    assert!(out.contains("config.parse"));
    assert!(!out.contains("never-print-me"));
    std::fs::write(&file, r#"{"default_harness":"missing","tick_ms":10}"#).unwrap();
    assert!(run(&dir, "", false).contains("harness.lookup"));
    std::fs::write(&file, r#"{"tick_ms":1}"#).unwrap();
    assert!(run(&dir, "/list", true).contains("#1  Codex"));
}
