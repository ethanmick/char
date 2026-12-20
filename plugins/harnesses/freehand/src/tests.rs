use super::*;
use char_api::{Change, Command, Kind, ToolPhase};
use char_core::{Runtime, Storage};
use char_storage_sqlite::Sqlite;
use std::{
    io::{BufRead, BufReader},
    net::TcpListener,
};

struct Mock(Freehand, String);
impl Harness for Mock {
    fn id(&self) -> &'static str {
        ID
    }
    fn capabilities(&self) -> Capabilities {
        self.0.capabilities()
    }
    fn prepare(&self, s: &Session, i: &Input, a: Option<Archive>) -> Result<Box<dyn Run>> {
        let mut run = self.0.prepare_loop(s, i, a, Settings::load(&self.0.0)?)?;
        run.job.as_mut().unwrap().test_url = Some(self.1.clone());
        Ok(Box::new(run))
    }
}
fn mock(home: &Path, listener: &TcpListener) -> Runtime<Sqlite> {
    auth::seed(home);
    let mut rt = Runtime::new(Sqlite::open(&home.join("char.sqlite3")).unwrap());
    rt.register(Mock(
        Freehand(home.into()),
        format!("http://{}/v1/responses", listener.local_addr().unwrap()),
    ))
    .unwrap();
    rt
}
fn server(listener: TcpListener, replies: Vec<Value>) -> thread::JoinHandle<Vec<Value>> {
    thread::spawn(move || {
        let mut requests = vec![];
        for reply in replies {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(&stream);
            let mut size = 0;
            let mut bearer = None;
            loop {
                let mut line = String::new();
                assert_ne!(reader.read_line(&mut line).unwrap(), 0);
                if line == "\r\n" {
                    break;
                }
                if let Some(v) = line
                    .to_ascii_lowercase()
                    .strip_prefix("authorization: bearer ")
                {
                    bearer = Some(v.trim().to_string());
                }
                if let Some(n) = line.to_lowercase().strip_prefix("content-length: ") {
                    size = n.trim().parse().unwrap()
                }
            }
            let mut data = vec![0; size];
            reader.read_exact(&mut data).unwrap();
            let mut request: Value = serde_json::from_slice(&data).unwrap();
            assert!(!request.to_string().contains("test-plan"));
            request["_mock_bearer"] = json!(bearer.unwrap());
            requests.push(request);
            let (status, body) = if reply.is_array() {
                let event = json!({"type":"response.completed","response":{"status":"completed","output":reply,"usage":{"input_tokens":45,"output_tokens":11}}});
                ("200 OK", format!("data: {event}\n\n"))
            } else if reply.is_string() {
                ("200 OK", reply.as_str().unwrap().to_owned())
            } else {
                ("400 Bad Request", reply.to_string())
            };
            write!(stream,"HTTP/1.1 {status}\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap()
        }
        requests
    })
}
fn answer() -> Value {
    json!([{"type":"message","role":"assistant","content":[{"type":"output_text","text":"Finished"}]}])
}
fn shell(cmd: &str, timeout: u32) -> Value {
    json!([{"type":"function_call","name":"bash","call_id":"unique","namespace":"functions","arguments":json!({"command":cmd,"timeout_s":timeout,"description":"Run test"}).to_string()}])
}
fn start(rt: &mut Runtime<Sqlite>, id: i64, text: &str) {
    rt.dispatch(id, Command::Submit(Input::Message(text.into())))
        .unwrap();
}
fn drive(rt: &mut Runtime<Sqlite>, mut on: impl FnMut(&mut Runtime<Sqlite>, Change) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(12);
    while rt.has_active_runs() {
        assert!(Instant::now() < deadline, "worker did not finish");
        for u in rt.tick().unwrap() {
            if on(rt, u.change) {
                return;
            }
        }
        thread::sleep(Duration::from_millis(3));
    }
}
fn finish(rt: &mut Runtime<Sqlite>) {
    drive(rt, |_, change| {
        if let Change::Failed(e) = change {
            panic!("{e:?}")
        }
        false
    })
}
#[test]
fn edited_context_steering_and_restart_keep_timeline_and_never_replay_calls() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    fs::write(dir.join("AGENTS.md"), "do not inject").unwrap();
    fs::write(dir.join("CLAUDE.md"), "do not inject").unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let server = server(
        listener.try_clone().unwrap(),
        vec![
            shell(
                r#"printf '%s' '{"items":[{"role":"user","content":"retained"}]}' > "$CHAR_CONTEXT"; echo run >> calls; echo stdout; echo stderr >&2"#,
                120,
            ),
            answer(),
            answer(),
        ],
    );
    let mut rt = mock(dir, &listener);
    let id = rt.create_in(ID, "test", Some(dir)).unwrap().id;
    start(&mut rt, id, "discard this");
    drive(&mut rt, |rt, c| {
        if let Change::Tool(t) = c
            && t.phase == ToolPhase::Running
        {
            assert_eq!(t.description.as_deref(), Some("Run test"));
            rt.dispatch(id, Command::Steer("corrected".into())).unwrap();
        }
        false
    });
    assert!(
        rt.history(id, None, 20)
            .unwrap()
            .iter()
            .any(|i| i.kind == Kind::User && i.text == "discard this")
    );
    assert!(rt.storage().archive(id).unwrap().is_some());
    drop(rt);
    fs::remove_file(dir.join(format!("sessions/{id}/transcript.json"))).unwrap();
    Settings {
        prompt: String::new(),
        mode: Mode::ChatGPT,
    }
    .save(dir)
    .unwrap();
    let mut rt = mock(dir, &listener);
    start(&mut rt, id, "resume");
    finish(&mut rt);
    let req = server.join().unwrap();
    assert_eq!(req[0]["_mock_bearer"], "test-plan");
    assert_eq!(req[0]["model"], MODEL);
    assert_eq!(req[0]["reasoning"]["effort"], "high");
    assert_eq!(req[0]["tools"].as_array().unwrap().len(), 1);
    assert_eq!(req[0]["tools"][0]["tools"][0]["name"], "bash");
    assert_eq!(req[0]["stream"], true);
    assert_eq!(req[0]["store"], false);
    assert!(!req[0].to_string().contains("do not inject"));
    assert_eq!(req[2]["instructions"], "");
    for r in &req[1..] {
        let s = r["input"].to_string();
        assert!(!s.contains("discard this"));
        assert!(
            s.contains("retained")
                && s.contains("stdout")
                && s.contains("stderr")
                && s.contains("context 45")
        );
        assert_eq!(s.matches("corrected").count(), 1)
    }
    assert_eq!(fs::read_to_string(dir.join("calls")).unwrap(), "run\n");
}
#[test]
fn invalid_edits_revert_without_reexecuting_bash() {
    for (edit, reject) in [("oops", false), ("42", false), ("[{}]", true)] {
        let tmp = tempfile::tempdir().unwrap();
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut rt = mock(tmp.path(), &l);
        let mut sequence = vec![shell(
            &format!("echo '{edit}' > \"$CHAR_CONTEXT\"; echo mark >> ran"),
            120,
        )];
        if reject {
            sequence.push(json!({"error":{"code":"invalid_request_error"}}))
        }
        sequence.push(answer());
        let server = server(l, sequence);
        let id = rt.create_in(ID, "test", Some(tmp.path())).unwrap().id;
        start(&mut rt, id, "preserve");
        finish(&mut rt);
        let req = server.join().unwrap();
        assert!(
            req.last().unwrap()["input"]
                .to_string()
                .contains("preserve")
        );
        assert_eq!(
            fs::read_to_string(tmp.path().join("ran")).unwrap(),
            "mark\n"
        );
    }
}
#[test]
fn cancel_or_crash_during_command_never_replays_and_recovers_steering() {
    let tmp = tempfile::tempdir().unwrap();
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut rt = mock(tmp.path(), &l);
    let server = server(
        l.try_clone().unwrap(),
        vec![
            shell(
                r#"echo "$$" > pid && mv pid started; while [ ! -f release ]; do sleep 0.05; done; touch leaked"#,
                120,
            ),
            answer(),
        ],
    );
    let id = rt.create_in(ID, "test", Some(tmp.path())).unwrap().id;
    start(&mut rt, id, "original");
    drive(
        &mut rt,
        |_, c| matches!(c,Change::Tool(t) if t.phase==ToolPhase::Running),
    );
    rt.tick().unwrap();
    // Wait for Bash itself. The Running notice precedes login shell startup.
    let deadline = Instant::now() + Duration::from_secs(10);
    while !tmp.path().join("started").exists() {
        assert!(
            Instant::now() < deadline,
            "Bash did not reach the cancellation barrier"
        );
        thread::sleep(Duration::from_millis(10));
    }
    let pid = nix::unistd::Pid::from_raw(
        fs::read_to_string(tmp.path().join("started"))
            .unwrap()
            .trim()
            .parse()
            .unwrap(),
    );
    rt.dispatch(id, Command::Steer("recover me".into()))
        .unwrap();
    drop(rt);
    // Check the shell directly, well before its 120-second execution timeout.
    let killed_by = Instant::now() + Duration::from_secs(3);
    while nix::sys::signal::kill(pid, None) != Err(nix::errno::Errno::ESRCH) {
        assert!(Instant::now() < killed_by, "Bash survived runtime shutdown");
        thread::sleep(Duration::from_millis(10));
    }
    let mut rt = mock(tmp.path(), &l);
    start(&mut rt, id, "continue");
    finish(&mut rt);
    let req = server.join().unwrap();
    let last = req[1]["input"].to_string();
    assert!(last.contains("outcome is unknown"));
    assert_eq!(last.matches("recover me").count(), 1);
    // The resumed worker acquired the session lock after its predecessor exited.
    // A surviving child would now leave evidence instead of hanging the test.
    fs::write(tmp.path().join("release"), "").unwrap();
    thread::sleep(Duration::from_millis(1100));
    assert!(!tmp.path().join("leaked").exists())
}
#[test]
fn timeout_and_large_unicode_output() {
    let tmp = tempfile::tempdir().unwrap();
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut rt = mock(tmp.path(), &l);
    let server = server(
        l,
        vec![shell("printf '♥%.0s' {1..40500}; sleep 5", 1), answer()],
    );
    let id = rt.create_in(ID, "test", Some(tmp.path())).unwrap().id;
    start(&mut rt, id, "timeout");
    finish(&mut rt);
    let req = server.join().unwrap();
    let last = req[1]["input"].to_string();
    assert!(last.contains("killed after 1s timeout") && last.contains("full output:"));
    assert_eq!(
        req[1]["input"][2]["output"]
            .as_str()
            .unwrap()
            .matches('♥')
            .count(),
        40000
    );
}
#[test]
fn incomplete_stream_never_runs_commands() {
    let tmp = tempfile::tempdir().unwrap();
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut rt = mock(tmp.path(), &l);
    let event = json!({"type":"response.output_item.done","item":shell("touch bad",10)[0]});
    let server = server(l, vec![json!(format!("data: {event}\n\n"))]);
    let id = rt.create_in(ID, "test", Some(tmp.path())).unwrap().id;
    start(&mut rt, id, "go");
    drive(&mut rt, |_, _| false);
    server.join().unwrap();
    assert_eq!(
        rt.session(id).unwrap().activity,
        char_api::Activity::Interrupted
    );
    assert!(!tmp.path().join("bad").exists())
}

#[test]
fn overflow_only_compacts_older_items_without_exposing_summary_as_reply() {
    let tmp = tempfile::tempdir().unwrap();
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut rt = mock(tmp.path(), &l);
    let summary = json!([{"type":"message","role":"assistant","content":[{"type":"output_text","text":"summary only"}]}]);
    let server = server(
        l,
        vec![
            answer(),
            json!({"error":{"code":"context_length_exceeded"}}),
            summary.clone(),
            summary,
            answer(),
        ],
    );
    let id = rt.create_in(ID, "test", Some(tmp.path())).unwrap().id;
    start(&mut rt, id, &"♥".repeat(300_000));
    finish(&mut rt);
    start(&mut rt, id, "keep this request");
    finish(&mut rt);
    let req = server.join().unwrap();
    assert_eq!(req[2]["tools"], json!([]));
    assert_eq!(req[3]["tools"], json!([]));
    for r in &req[2..4] {
        assert!(r["input"][0]["content"][0]["text"].as_str().unwrap().len() <= 640_000);
    }
    assert!(req[4]["input"].to_string().contains("summary only"));
    assert!(req[4]["input"].to_string().contains("keep this request"));
    assert!(
        !rt.history(id, None, 100)
            .unwrap()
            .iter()
            .any(|i| i.text == "summary only")
    );
}

#[test]
fn billing_requires_explicit_selection_and_does_not_fall_back() {
    let tmp = tempfile::tempdir().unwrap();
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut rt = mock(tmp.path(), &l);
    let failure = json!({"type":"response.failed","response":{"error":{"code":"subscription_sharing_usage_limit_exceeded"}}});
    let server = server(l, vec![json!(format!("data: {failure}\n\n")), answer()]);
    let id = rt.create_in(ID, "plan", Some(tmp.path())).unwrap().id;
    start(&mut rt, id, "plan request");
    drive(&mut rt, |_, _| false);
    assert_eq!(
        rt.session(id).unwrap().activity,
        char_api::Activity::Interrupted
    );
    Settings {
        mode: Mode::Api,
        prompt: "Custom".into(),
    }
    .save(tmp.path())
    .unwrap();
    start(&mut rt, id, "wrong account");
    drive(&mut rt, |_, _| false);
    assert_eq!(rt.draft(id).unwrap(), "wrong account");
    let other = rt.create_in(ID, "api", Some(tmp.path())).unwrap().id;
    start(&mut rt, other, "api request");
    finish(&mut rt);
    let requests = server.join().unwrap();
    assert_eq!(requests[0]["_mock_bearer"], "test-plan");
    assert_eq!(requests[1]["_mock_bearer"], "test-api");
    assert_eq!(requests[1]["instructions"], "Custom");
    assert!(!requests[1]["input"].to_string().contains("plan request"));
}

#[test]
fn streamed_text_is_not_duplicated_and_late_steering_gets_another_call() {
    let tmp = tempfile::tempdir().unwrap();
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut rt = mock(tmp.path(), &l);
    let delta =
        |text: &str| json!({"type":"response.output_text.delta","output_index":0,"delta":text});
    let done =
        json!({"type":"response.completed","response":{"status":"completed","output":answer()}});
    let server = server(
        l,
        vec![
            json!(format!(
                "data: {}\n\ndata: {}\n\ndata: {done}\n\n",
                delta("Fin"),
                delta("ished")
            )),
            answer(),
        ],
    );
    let id = rt.create_in(ID, "stream", Some(tmp.path())).unwrap().id;
    start(&mut rt, id, "first");
    drive(&mut rt, |rt, c| {
        if matches!(c, Change::Delta(_)) {
            rt.dispatch(id, Command::Steer("one more".into())).unwrap();
        }
        false
    });
    assert_eq!(
        server.join().unwrap()[1]["input"]
            .to_string()
            .matches("one more")
            .count(),
        1
    );
    let versions: Vec<_> = rt
        .history(id, None, 50)
        .unwrap()
        .into_iter()
        .filter(|i| i.kind == Kind::Assistant)
        .map(|i| i.text)
        .collect();
    assert_eq!(versions, ["Finished", "Finished"]);
}

#[test]
fn stop_preserves_steering_and_adopts_edits_alongside_pending_tool() {
    let tmp = tempfile::tempdir().unwrap();
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut rt = mock(tmp.path(), &l);
    let server = server(l.try_clone().unwrap(), vec![shell("sleep 5", 30), answer()]);
    let id = rt.create_in(ID, "test", Some(tmp.path())).unwrap().id;
    start(&mut rt, id, "original text");
    drive(
        &mut rt,
        |_, c| matches!(c,Change::Tool(t) if t.phase==ToolPhase::Running),
    );
    rt.dispatch(id, Command::Steer("pending correction".into()))
        .unwrap();
    rt.dispatch(id, Command::Stop).unwrap();
    let history = rt.history(id, None, 20).unwrap();
    assert!(history.iter().any(|i| {
        i.info
            .tool
            .as_ref()
            .is_some_and(|t| t.phase == ToolPhase::Interrupted)
    }));
    let file = tmp.path().join(format!("sessions/{id}/transcript.json"));
    fs::write(
        file,
        r#"{"items":[{"role":"user","content":"edited after stop"}]}"#,
    )
    .unwrap();
    start(&mut rt, id, "resume");
    finish(&mut rt);
    let req = server.join().unwrap();
    let last = req[1]["input"].to_string();
    assert_eq!(last.matches("pending correction").count(), 1);
    assert!(!last.contains("original text"));
    assert!(last.contains("edited after stop"));
    assert!(last.contains("outcome is unknown"));
}

#[test]
fn restoring_exact_previous_transcript_is_a_new_edit() {
    let tmp = tempfile::tempdir().unwrap();
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut rt = mock(tmp.path(), &l);
    let server = server(l, vec![answer(), answer()]);
    let id = rt.create_in(ID, "test", Some(tmp.path())).unwrap().id;
    start(&mut rt, id, "first");
    let file = tmp.path().join(format!("sessions/{id}/transcript.json"));
    let mut original = None;
    drive(&mut rt, |_, c| {
        if matches!(c, Change::Added(Kind::Assistant, _)) {
            original = Some(fs::read(&file).unwrap());
        }
        false
    });
    let previous = original.unwrap();
    assert_ne!(previous, fs::read(&file).unwrap());
    fs::write(file, previous).unwrap();
    start(&mut rt, id, "next");
    finish(&mut rt);
    let req = server.join().unwrap();
    let input = req[1]["input"].to_string();
    assert!(input.contains("first") && input.contains("next"));
    assert!(!input.contains("Finished"));
}

#[test]
fn legacy_pending_snapshot_recovers_only_the_unpublished_tail() {
    let mut legacy = serde_json::to_value(Context::default()).unwrap();
    legacy.as_object_mut().unwrap().remove("published_len");
    legacy["items"] = json!([context::message("user", "old"), shell("pwd", 120)[0]]);
    legacy["pending"] = json!(["unique"]);
    legacy["published"] = json!(vec![0; 32]);
    let mut ctx: Context = serde_json::from_value(legacy).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("transcript.json");
    fs::write(&path, r#"[{"role":"user","content":"new"}]"#).unwrap();
    ctx.resume(&path, true).unwrap();
    let input = ctx.body("")["input"].to_string();
    assert!(!input.contains("\"old\""));
    assert!(input.contains("new") && input.contains("outcome is unknown"));
    assert_eq!(input.matches("\"type\":\"function_call\"").count(), 1)
}

#[test]
fn previous_publication_marker_only_protects_interrupted_writes() {
    use sha2::{Digest, Sha256};
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("transcript.json");
    let before = br#"{"items":[{"role":"user","content":"previous"}]}"#;
    fs::write(&path, before).unwrap();
    let mut archive = serde_json::to_value(Context::default()).unwrap();
    archive.as_object_mut().unwrap().remove("before_write");
    archive["replaced"] = json!(Sha256::digest(before).as_slice());
    archive["published"] = json!(vec![1; 32]);
    archive["items"] = json!([context::message("user", "pending correction")]);
    for interrupted in [true, false] {
        let mut ctx: Context = serde_json::from_value(archive.clone()).unwrap();
        ctx.resume(&path, interrupted).unwrap();
        let sent = ctx.body("")["input"].to_string();
        assert_eq!(sent.contains("pending correction"), interrupted);
        assert_eq!(sent.contains("previous"), !interrupted);
        assert!(
            serde_json::to_value(&ctx)
                .unwrap()
                .get("replaced")
                .is_none()
        );
    }
}

#[test]
fn billing_only_updates_keep_the_latest_prompt() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let mut panel = Settings::load(dir).unwrap();
    for mode in [Mode::Api, Mode::ChatGPT] {
        panel.prompt.push_str("\nA newer preference.");
        panel.save(dir).unwrap();
        Settings::set_mode(dir, mode).unwrap();
        let saved = Settings::load(dir).unwrap();
        assert!(saved.mode == mode);
        assert_eq!(saved.prompt, panel.prompt);
    }
}
