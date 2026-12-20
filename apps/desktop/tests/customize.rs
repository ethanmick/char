//! Installed host commands may inspect or archive local UI overrides without
//! opening the user's session database or running any extension code.
use std::{fs, path::Path, process::Command};

fn desktop(home: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_char-desktop"));
    cmd.env_remove("CHAR_SAFE")
        .env_remove("CHAR_SHELL")
        .env("CHAR_HOME", home)
        .arg("ui");
    cmd
}

fn inspect(mut cmd: Command) -> serde_json::Value {
    let result = cmd.arg("inspect").output().unwrap();
    assert!(result.status.success(), "{result:?}");
    serde_json::from_slice(&result.stdout).unwrap()
}

#[test]
fn installed_views_can_be_edited_and_restored_independently() {
    let home = tempfile::tempdir().unwrap();
    let host = || desktop(home.path());
    let dir = home.path().join("ui");
    let views = inspect(host());
    assert!(
        views["regions"]
            .as_array()
            .unwrap()
            .contains(&"Chat".into())
    );
    assert!(
        views["commands"]
            .as_array()
            .unwrap()
            .contains(&"local.chat#send".into())
    );
    assert_eq!(views["activeShell"], "local.desktop#shell");
    assert!(!dir.exists());
    for name in ["Header", "Composer", "Customize"] {
        let result = host().args(["init", name]).output().unwrap();
        assert!(result.status.success(), "{result:?}");
        let source = host().args(["show", name]).output().unwrap();
        assert_eq!(
            fs::read(dir.join(format!("{name}.tsx"))).unwrap(),
            source.stdout
        );
    }
    let header = dir.join("Header.tsx");
    fs::write(&header, "preserve local edits").unwrap();
    assert!(
        !host()
            .args(["init", "header"])
            .output()
            .unwrap()
            .status
            .success()
    );
    assert!(
        !host()
            .args(["restore", "../something"])
            .output()
            .unwrap()
            .status
            .success()
    );
    assert!(
        host()
            .args(["restore", "header"])
            .output()
            .unwrap()
            .status
            .success()
    );
    assert!(!header.exists());
    let backup = fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.extension().is_some_and(|ext| ext == "bak"))
        .unwrap();
    assert_eq!(fs::read_to_string(backup).unwrap(), "preserve local edits");
    assert_eq!(
        inspect(host())["overrides"],
        serde_json::json!(["Customize", "Composer"])
    );
    assert!(!home.path().join("char.sqlite3").exists());
}

#[test]
fn profiles_choose_the_shell_and_safe_mode_preserves_the_profile() {
    let home = tempfile::tempdir().unwrap();
    let host = || desktop(home.path());
    let dir = home.path().join("ui");
    fs::create_dir(&dir).unwrap();
    let path = dir.join("profile.json");
    let content = r#"{"shell":"local.ember#shell"}"#;
    fs::write(&path, content).unwrap();
    assert_eq!(inspect(host())["activeShell"], "local.ember#shell");
    let mut standard = host();
    standard.env("CHAR_SHELL", "desktop");
    assert_eq!(inspect(standard)["activeShell"], "local.desktop#shell");
    let mut safe = host();
    safe.env("CHAR_SAFE", "1").env("CHAR_SHELL", "ember");
    assert_eq!(inspect(safe)["activeShell"], "local.desktop#shell");
    assert_eq!(fs::read_to_string(&path).unwrap(), content);
    fs::write(
        &path,
        r#"{"shell":"local.ember#shell","disabled":["local.ember"]}"#,
    )
    .unwrap();
    assert_eq!(inspect(host())["activeShell"], "local.desktop#shell");
    fs::write(&path, r#"{"shell":"example.missing#shell"}"#).unwrap();
    assert_eq!(inspect(host())["activeShell"], "local.desktop#shell");
}

#[test]
fn installed_agent_reference_is_available_without_a_checkout_or_profile() {
    let dir = tempfile::tempdir().unwrap();
    let host = || desktop(dir.path());
    let output = host()
        .args(["docs", "docs/ui-composition.md"])
        .output()
        .unwrap();
    assert_eq!(
        output.stdout,
        include_bytes!("../../../docs/ui-composition.md")
    );
    assert!(
        !host()
            .args(["docs", "../config.json"])
            .output()
            .unwrap()
            .status
            .success()
    );
    let guide = String::from_utf8(host().arg("agent").output().unwrap().stdout).unwrap();
    assert!(guide.contains("ui inspect") && guide.contains("ui undo"));
    assert!(guide.contains(dir.path().to_str().unwrap()));
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn proposals_preserve_existing_files_and_reject_stale_apply_and_undo() {
    use std::{io::Write, process::Stdio};
    let dir = tempfile::tempdir().unwrap();
    let host = || desktop(dir.path());
    let preview = |name, text: &str| {
        let mut child = host()
            .args(["preview", name])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(text.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    };
    let run = |action: &str, id: &str| host().args([action, id]).output().unwrap().status.success();
    assert!(!preview("Customize", "broken <").status.success());
    assert!(!preview("profile", "[]").status.success());
    assert!(!preview("../config.json", "{}").status.success());
    for (name, before, after) in [
        (
            "profile.json",
            Some("{}"),
            r#"{"hide":["local.chat#harness"]}"#,
        ),
        (
            "Customize.tsx",
            None,
            include_str!("../../../plugins/workspaces/chat/src/Customize.tsx"),
        ),
    ] {
        let ui = dir.path().join("ui");
        fs::create_dir_all(&ui).unwrap();
        let file = ui.join(name);
        if let Some(content) = before {
            fs::write(&file, content).unwrap();
        }
        let output = preview(name, after);
        assert!(output.status.success(), "{output:?}");
        let info: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let id = info["id"].as_str().unwrap();
        assert_eq!(fs::read_to_string(&file).ok().as_deref(), before);
        fs::write(&file, "another edit").unwrap();
        assert!(!run("apply", id));
        assert_eq!(fs::read_to_string(&file).unwrap(), "another edit");
        match before {
            Some(content) => fs::write(&file, content).unwrap(),
            None => fs::remove_file(&file).unwrap(),
        }
        assert!(run("apply", id));
        assert_eq!(fs::read_to_string(&file).unwrap(), after);
        fs::write(&file, "newer edit").unwrap();
        assert!(!run("undo", id));
        assert_eq!(fs::read_to_string(&file).unwrap(), "newer edit");
        fs::write(&file, after).unwrap();
        assert!(run("undo", id));
        assert_eq!(fs::read_to_string(&file).ok().as_deref(), before);
    }
}

#[cfg(feature = "scripted")]
#[test]
fn floating_chat_uses_profile_plugins_and_keeps_the_project_draft_separate() {
    use serde_json::{Value, json};
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    fs::write(
        home.join("config.json"),
        json!({"default_harness":char_scripted::ID,"embedded":true,"tick_ms":2}).to_string(),
    )
    .unwrap();
    let package = home.join("ui/plugins/example");
    fs::create_dir_all(&package).unwrap();
    fs::write(package.join("plugin.json"), json!({
        "id":"org.example.customize","sdk":1,
        "commands":[{"id":"example","command":"local.chat#prompt","title":"Example","target":"Show the branch"}],
        "shortcuts":[{"key":"Mod+J","command":"example"}],
        "contributes":[{"id":"start","region":"Customize","slot":"customize.prompts","command":"example"}]
    }).to_string()).unwrap();
    let render = |window: &str, events: Value| {
        let script = home.join("events.json");
        let tree = home.join("tree.json");
        fs::write(&script, events.to_string()).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_char-desktop"))
            .env_remove("CHAR_SAFE")
            .env_remove("CHAR_SHELL")
            .env("CHAR_HOME", home)
            .env("CHAR_WORKSPACE", home)
            .args([
                "--window",
                window,
                "--realtime",
                "--at",
                "1.5",
                "--size",
                "480x620",
                "--script",
            ])
            .arg(&script)
            .arg("--tree")
            .arg(&tree)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let data: Value = serde_json::from_slice(&fs::read(tree).unwrap()).unwrap();
        data["elements"].as_array().unwrap().clone()
    };
    let main = render(
        "main",
        json!([
            {"t":0.05,"type":"move","key":"send","wait_s":4},
            {"t":0.2,"type":"ime","commit":"Private draft"}
        ]),
    );
    assert!(!home.join("customize").exists());
    assert!(!main.iter().any(|e| e["label"] == "Example"));
    let panel = render(
        "customize",
        json!([
            {"t":0.05,"type":"move","key":"suggest-group","wait_s":4},
            {"t":0.20,"type":"key","name":"j","cmd":true},
            // The prompt focuses the editor while the suggestions collapse.
            // Submit there instead of targeting Send during the layout change.
            {"t":0.42,"type":"key","name":"Enter"},
            {"t":0.65,"type":"move","key":"copy--2","wait_s":4}
        ]),
    );
    assert!(
        panel
            .iter()
            .any(|e| e["text"] == "Reply 1 · You said “Show the branch”")
    );
    assert!(!panel.iter().any(|e| e["text"] == "Private draft"));
    let main = render(
        "main",
        json!([{"t":0.1,"type":"move","key":"send","wait_s":4}]),
    );
    assert!(
        main.iter()
            .any(|e| e["key"] == "input" && e["text"] == "Private draft")
    );
    assert!(!main.iter().any(|e| e["key"] == "timeline"));
}

#[cfg(feature = "scripted")]
#[test]
fn customize_falls_back_only_to_an_installed_harness_in_a_dev_copy() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("config.json"),
        r#"{"default_harness":"missing","snapshot_through":10,"share":true}"#,
    )
    .unwrap();
    let local = char_host::customization(dir.path(), "Test".into()).unwrap();
    let catalog = local.client.catalog().unwrap();
    assert_eq!(catalog.default_harness, char_scripted::ID);
    assert_eq!(catalog.harnesses.len(), 1);
    assert!(local.listener.is_none());
    assert!(!dir.path().join("char.sqlite3").exists());
}

#[test]
fn sidebar_rejects_trailing_arguments_before_writing() {
    let home = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_char-desktop"))
        .env("CHAR_HOME", home.path())
        .args(["sidebar", "init", "--home"])
        .arg(home.path().join("other"))
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(!home.path().join("ui").exists());
}
