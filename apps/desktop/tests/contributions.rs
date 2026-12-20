//! Headless test against the packaged host command, registry, workers and Rune.
#![cfg(feature = "scripted")]

use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};

fn render(home: &Path, events: Value) -> Vec<Value> {
    let script = home.join("script.json");
    let tree = home.join("tree.json");
    fs::write(&script, events.to_string()).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_char-desktop"))
        .env("CHAR_HOME", home)
        .env("CHAR_WORKSPACE", home)
        .env_remove("CHAR_SAFE")
        .env_remove("CHAR_SHELL")
        .arg("--script")
        .arg(script)
        .arg("--tree")
        .arg(&tree)
        .args(["--size", "1100x760", "--realtime", "--at", "1.8"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let tree: Value = serde_json::from_slice(&fs::read(tree).unwrap()).unwrap();
    let ui = tree["elements"].as_array().unwrap();
    assert!(!ui.iter().any(|item| item["key"] == "details"), "{ui:?}");
    ui.clone()
}

#[test]
fn one_plugin_spans_regions_and_shortcuts_without_claiming_the_editor() {
    let profile = tempfile::tempdir().unwrap();
    let home = profile.path();
    fs::write(
        home.join("config.json"),
        json!({"default_harness":char_scripted::ID,"tick_ms":5}).to_string(),
    )
    .unwrap();
    let root = home.join("ui");
    let dir = root.join("plugins/tasks");
    fs::create_dir_all(dir.join("shared")).unwrap();
    fs::write(dir.join("plugin.json"),json!({
        "id":"org.example.tasks","sdk":1,
        "commands":[{"id":"ticket","command":"local.chat#prompt","title":"Add ticket","target":"TASK-1 "}],
        "shortcuts":[{"key":"Mod+J","command":"ticket"}],
        "contributes":[
            {"id":"toggle","region":"Header","slot":"header.actions","entry":"Toggle.tsx"},
            {"id":"display","region":"Composer","slot":"composer.above","entry":"Display.tsx"}
        ]
    }).to_string()).unwrap();
    fs::write(
        dir.join("shared/ticket.ts"),
        r#"
      import {useStore} from "@char/ui";
      export const useTicket = () => useStore("show",false);
    "#,
    )
    .unwrap();
    fs::write(dir.join("Toggle.tsx"),r#"
      import {Button} from "@char/ui";
      import {useTicket} from "./shared/ticket";
      export default function Toggle(){
        const [show,setShow] = useTicket();
        return <Button control="toggle-ticket" onClick={()=>setShow(!show)}>{show?"Hide":"Show"}</Button>;
      }
    "#).unwrap();
    fs::write(dir.join("Display.tsx"),r#"
      import {Button} from "@char/ui";
      import {useTicket} from "./shared/ticket";
      export default function Display(){
        const [show] = useTicket();
        return show && <Button control="add-ticket" command="org.example.tasks#ticket">Add ticket</Button>;
      }
    "#).unwrap();
    let ui = render(
        home,
        json!([
            {"t":0.25,"type":"tap","key":"toggle-ticket","wait_s":3},
            {"t":0.85,"type":"tap","key":"add-ticket","wait_s":3},
            {"t":1.3,"type":"key","name":"j","cmd":true}
        ]),
    );
    assert!(
        ui.iter()
            .any(|item| item["key"] == "input" && item["text"] == "TASK-1 TASK-1 "),
        "{ui:?}"
    );
    let store = fs::read_to_string(root.join("preferences.json")).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&store).unwrap()["org.example.tasks#show"],
        true
    );
    fs::write(
        root.join("profile.json"),
        r#"{"disabled":["org.example.tasks"]}"#,
    )
    .unwrap();
    let ui = render(home, json!([{"t":0.6,"type":"key","name":"j","cmd":true}]));
    assert!(
        ui.iter()
            .all(|item| item["key"] != "add-ticket" && item["key"] != "toggle-ticket")
    );
    assert!(
        ui.iter()
            .any(|item| item["key"] == "input" && item["text"] == "TASK-1 TASK-1 ")
    );
    fs::remove_file(root.join("profile.json")).unwrap();
    let ui = render(home, json!([]));
    assert!(ui.iter().any(|item| item["key"] == "add-ticket"));
}

#[test]
fn freehand_settings_follow_composer_placements_independently_of_the_harness_picker() {
    let profile = tempfile::tempdir().unwrap();
    let home = profile.path();
    fs::write(
        home.join("config.json"),
        json!({"default_harness":"local.freehand#harness","embedded":true}).to_string(),
    )
    .unwrap();
    fs::create_dir(home.join("ui")).unwrap();
    let configure = |settings: Value| {
        fs::write(home.join("ui/profile.json"), settings.to_string()).unwrap();
    };

    configure(json!({"place":[{"id":"local.freehand#settings","slot":"composer.above"}]}));
    let moved = render(home, json!([]));
    let top = |key: &str| {
        moved.iter().find(|e| e["key"] == key).unwrap()["rect"][1]
            .as_f64()
            .unwrap()
    };
    assert!(top("freehand-settings") < top("composer"));
    assert_eq!(
        moved
            .iter()
            .filter(|e| e["key"] == "freehand-settings")
            .count(),
        1
    );

    configure(json!({"hide":["local.freehand#settings"]}));
    let menu = render(
        home,
        json!([
            {"t":0.25,"type":"tap","key":"harness","wait_s":4},
            {"t":0.55,"type":"menu-pick","id":"settings"},
            {"t":0.85,"type":"tap","key":"cancel-settings","wait_s":3}
        ]),
    );
    assert!(
        menu.iter()
            .any(|e| e["key"] == "input" && e["focused"] == true)
    );
    assert!(menu.iter().all(|e| e["key"] != "freehand-settings"));

    configure(json!({"disabled":["local.freehand"]}));
    let disabled = render(home, json!([]));
    assert!(disabled.iter().all(|e| e["key"] != "freehand-settings"));
    assert!(disabled.iter().any(|e| e["key"] == "harness"
        && e["label"] == "Harness: Freehand"
        && e["help"] == "Choose a harness"));
}

#[test]
fn exported_composer_keeps_only_the_contributed_freehand_row() {
    let profile = tempfile::tempdir().unwrap();
    let home = profile.path();
    fs::write(
        home.join("config.json"),
        json!({"default_harness":"local.freehand#harness","embedded":true}).to_string(),
    )
    .unwrap();
    fs::create_dir(home.join("ui")).unwrap();
    // Before the plugin owned this row, ui init Composer exported both the
    // inline condition and a slot below it. Keep the user's editor override.
    fs::write(
        home.join("ui/Composer.tsx"),
        r#"
      import {Composer, HarnessLabel, MessageEditor, Row, Text, Slot, useRegion} from "@char/ui";
      export default function CustomComposer() {
        const {session} = useRegion();
        if (!session) return null;
        return <>
          <Composer>
            <MessageEditor placeholder="Custom draft" />
            {session.chooseHarness ? <Text>Legacy picker</Text> : <HarnessLabel />}
          </Composer>
          {session.harnessId === "local.freehand#harness" && session.freehandSettings && (
            <Row control="freehand-info"><Text>Legacy settings</Text></Row>
          )}
          <Slot name="composer.below" session={session} />
        </>;
      }
    "#,
    )
    .unwrap();
    let ui = render(home, json!([]));
    assert!(ui.iter().any(|e| e["key"] == "freehand-settings"));
    assert!(
        ui.iter()
            .any(|e| e["key"] == "harness" && e["label"] == "Harness: Freehand")
    );
    assert!(ui.iter().all(|e| e["text"] != "Legacy settings"));
}
