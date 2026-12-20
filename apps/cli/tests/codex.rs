//! Real CLI, real SQLite, isolated executable search path. No account or network.
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{self, BufRead, Write},
    path::Path,
    process::{Command, Stdio},
};

fn emit(packet: Value) {
    println!("{packet}");
    io::stdout().flush().unwrap();
}

fn server() {
    let scenario = env::var("SCENARIO").unwrap_or_default();
    let mut turns = 0;
    for line in io::stdin().lock().lines() {
        let msg: Value = serde_json::from_str(&line.unwrap()).unwrap();
        let id = &msg["id"];
        let method = msg["method"].as_str().unwrap_or("answer");
        let params = &msg["params"];
        writeln!(
            fs::OpenOptions::new()
                .append(true)
                .create(true)
                .open(env::var_os("TEST_REQUESTS").unwrap())
                .unwrap(),
            "{method}"
        )
        .unwrap();
        let reply = |result: Value| emit(json!({"id":id,"result":result}));
        match method {
            "initialize" => reply(json!({})),
            "initialized" => {}
            "account/read" => {
                assert!(env::var_os("OPENAI_API_KEY").is_none());
                let auth = match scenario.as_str() {
                    "api" => json!({"type":"apiKey"}),
                    "signed-out" => Value::Null,
                    _ => json!({"type":"chatgpt","email":"do-not-store@example.org"}),
                };
                let user = if scenario == "switched" {
                    "new-user"
                } else {
                    "test-user"
                };
                reply(json!({"account":auth,"requiresOpenaiAuth":true,"userId":user}));
            }
            "thread/start" | "thread/resume" => {
                if scenario == "worktree" {
                    let cwd = env::current_dir().unwrap();
                    assert!(cwd.join(".git").is_file());
                    assert_eq!(params["cwd"], json!(cwd));
                    assert_eq!(fs::read_to_string("tracked").unwrap(), "isolated");
                }
                if method == "thread/resume" {
                    assert_eq!(params["threadId"], "thread-1");
                    if scenario == "expired" {
                        emit(
                            json!({"id":id,"error":{"code":-32600,"message":"private diagnostic"}}),
                        );
                        continue;
                    }
                }
                assert_eq!(params["approvalPolicy"], "never");
                assert_eq!(params["sandbox"], "danger-full-access");
                let mut result = json!({
                    "thread": {"id":"thread-1"}, "modelProvider":"openai", "cwd":params["cwd"],
                    "sandbox":{"type":"dangerFullAccess"}, "approvalPolicy":"never"
                });
                match scenario.as_str() {
                    "sandboxed" => result["sandbox"]["type"] = json!("workspaceWrite"),
                    "interactive" => result["approvalPolicy"] = json!("on-request"),
                    _ => {}
                }
                reply(result);
            }
            "turn/start" => {
                turns += 1;
                assert_eq!(turns, 1);
                reply(json!({"turn":{"id":"t"}}));
                match params["input"][0]["text"].as_str().unwrap() {
                    item @ ("commandExecution" | "fileChange") => {
                        emit(
                            json!({"id":"request-9","method":format!("item/{item}/requestApproval"),
                            "params":{"threadId":"thread-1","turnId":"t","itemId":"cmd",
                            "command":"echo sample","cwd":"/tmp","reason":"test"}}),
                        );
                    }
                    "steer" => {}
                    "partial" => {
                        emit(json!({"method":"item/agentMessage/delta",
                            "params":{"threadId":"thread-1","turnId":"t","itemId":"1","delta":"Partial reply"}}));
                        break;
                    }
                    "disconnect" => break,
                    _ => finish("Hello"),
                }
            }
            "turn/steer" => {
                assert_eq!(params["expectedTurnId"], "t");
                reply(json!({}));
                if scenario != "stop" {
                    finish(params["input"][0]["text"].as_str().unwrap());
                }
            }
            "answer" => {
                assert_eq!(id, "request-9");
                assert_eq!(msg["error"]["code"], -32601);
                finish("Continued");
            }
            "turn/interrupt" => {
                assert_eq!(params["turnId"], "t");
                break;
            }
            _ => panic!("unexpected method"),
        }
    }
}

fn finish(text: &str) {
    let notify = |method: &str, params: Value| emit(json!({"method":method,"params":params}));
    notify(
        "item/agentMessage/delta",
        json!({"threadId":"other","turnId":"t","itemId":"1","delta":"foreign"}),
    );
    notify(
        "item/started",
        json!({"threadId":"thread-1","turnId":"t","item":{"type":"commandExecution","command":"echo sample"}}),
    );
    for chunk in [text, "!"] {
        notify(
            "item/agentMessage/delta",
            json!({"threadId":"thread-1","turnId":"t","itemId":"1","delta":chunk}),
        );
    }
    notify(
        "item/completed",
        json!({"threadId":"thread-1","turnId":"t","item":{"id":"1","type":"agentMessage","text":format!("{text}!")}}),
    );
    notify(
        "turn/completed",
        json!({"threadId":"thread-1","turn":{"id":"t","status":"completed"}}),
    );
}

fn run(dir: &Path, scenario: &str, lines: &str, success: bool) -> (String, String) {
    fs::write(dir.join("requests"), "").unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_char"))
        .current_dir(dir)
        .env("TEST_REQUESTS", dir.join("requests"))
        .env(
            "PATH",
            if scenario == "worktree" {
                let path = env::var_os("PATH").unwrap();
                env::join_paths(std::iter::once(dir.to_owned()).chain(env::split_paths(&path)))
                    .unwrap()
            } else {
                dir.as_os_str().to_owned()
            },
        )
        .env("CHAR_HOME", dir.join("profile"))
        .env("OPENAI_API_KEY", "not-a-key")
        // Each fake App Server scenario requires a different process environment.
        .env("CHAR_RUNTIME", "embedded")
        .env("SCENARIO", scenario)
        .arg("--details")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(lines.as_bytes()).unwrap();
    if scenario == "stop" {
        // Wait for an active turn before stopping, or the CLI may cancel during setup.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
        while !fs::read_to_string(dir.join("requests"))
            .unwrap()
            .contains("turn/steer")
        {
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        stdin.write_all(b"/stop\n").unwrap();
    }
    if scenario == "between-lines" {
        // Wait for the worker to record both the partial reply and failure,
        // while the CLI blocks on stdin. The next dispatch must surface both.
        let db = rusqlite::Connection::open(dir.join("profile/char.sqlite3")).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
        loop {
            let done: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM items WHERE body='Partial reply') AND EXISTS(SELECT 1 FROM sessions WHERE activity='interrupted')",
                [], |r| r.get(0)).unwrap();
            if done {
                break;
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        stdin.write_all(b"/draft note\n").unwrap();
    }
    drop(stdin);
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.success(), success, "{output:?}");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        !text.contains("foreign") && !text.contains("private diagnostic"),
        "{text}"
    );
    (text, fs::read_to_string(dir.join("requests")).unwrap())
}

fn main() {
    if env::args().nth(1).as_deref() == Some("app-server") {
        return server();
    }
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    fs::copy(
        env::current_exe().unwrap(),
        dir.join(format!("codex{}", env::consts::EXE_SUFFIX)),
    )
    .unwrap();

    for scenario in ["api", "signed-out"] {
        let (text, requests) = run(dir, scenario, "hello\n", false);
        assert!(text.contains("codex login"), "{text}");
        assert!(!requests.contains("thread/"));
        let db = rusqlite::Connection::open(dir.join("profile/char.sqlite3")).unwrap();
        let draft: String = db
            .query_row("SELECT draft FROM sessions", [], |r| r.get(0))
            .unwrap();
        assert_eq!(draft, "hello");
    }
    let (text, requests) = run(dir, "", "hello\n", true);
    assert_eq!(text.matches("Hello!").count(), 1);
    assert!(text.contains("echo sample") && requests.contains("thread/start"));
    let (text, requests) = run(dir, "", "steer\n/steer redirected\n", true);
    assert!(text.contains("redirected!") && requests.contains("thread/resume"));
    for item in ["commandExecution", "fileChange"] {
        let (text, requests) = run(dir, "", &format!("{item}\n"), true);
        assert!(
            requests.contains("answer") && text.contains("Continued!"),
            "{text}"
        );
        assert!(!text.contains("/allow or /deny"), "{text}");
    }
    let (_, requests) = run(dir, "stop", "steer\n/steer more\n", true);
    assert!(requests.contains("turn/interrupt"));
    for scenario in ["sandboxed", "interactive"] {
        let (text, requests) = run(dir, scenario, "prompt\n", false);
        assert!(text.contains("approval policy mismatch"), "{text}");
        assert!(!requests.contains("turn/start"));
    }
    let (_, requests) = run(dir, "switched", "prompt\n", false);
    assert!(!requests.contains("thread/"));
    let (_, requests) = run(dir, "expired", "prompt\n", false);
    assert!(!requests.contains("thread/start") && !requests.contains("turn/start"));
    run(dir, "", "disconnect\n", false);
    let (text, requests) = run(dir, "", "/history\n", true);
    assert!(requests.is_empty() && text.contains("Hello!") && text.contains("disconnected"));
    let (text, _) = run(dir, "between-lines", "partial\n", false);
    assert_eq!(text.matches("Partial reply").count(), 1, "{text}");
    assert!(
        text.contains("disconnected") && text.contains("Draft saved."),
        "{text}"
    );
    fs::write(dir.join("tracked"), "isolated").unwrap();
    for args in [
        &["init", "-b", "main"][..],
        &["add", "tracked"],
        &["commit", "-m", "initial"],
    ] {
        assert!(
            Command::new("git")
                .current_dir(dir)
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
                .output()
                .unwrap()
                .status
                .success()
        );
    }
    fs::write(dir.join("tracked"), "draft").unwrap();
    let (_, requests) = run(
        dir,
        "worktree",
        "/new Parallel\n/worktree main\nhello\n/wait\n/archive\n",
        true,
    );
    assert!(requests.contains("thread/start"));
    let (_, requests) = run(dir, "worktree", "/switch 2\n/restore\nhello\n", true);
    assert!(requests.contains("thread/resume"));
    assert_eq!(fs::read_to_string(dir.join("tracked")).unwrap(), "draft");
    println!("Codex CLI integration passed with simulated App Server");
}
