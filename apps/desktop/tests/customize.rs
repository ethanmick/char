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
    for name in ["Header", "Composer"] {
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
        serde_json::json!(["Composer"])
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
