use super::*;
use char_api::{ToolAction, ToolActivity, ToolPhase};
use nix::{
    sys::signal::{Signal, killpg},
    unistd::Pid,
};
use std::{
    fs::File,
    io::{Seek, SeekFrom, Write},
    os::unix::process::{CommandExt, ExitStatusExt},
    process::{Command, Stdio},
};

pub fn spec() -> Value {
    json!({"type":"namespace","name":"functions","description":"Local commands","tools":[{
        "type":"function","name":"bash","strict":false,
        "description":"Run a foreground bash command (bash -lc) in the session working directory. Returns combined stdout+stderr and the exit code. The process group is killed after timeout_s seconds (default 120).",
        "parameters":{"type":"object","properties":{
            "command":{"type":"string"},
            "timeout_s":{"type":"integer","description":"Seconds before the command is killed (1–86400)"},
            "description":{"type":"string","description":"Required: a clear, concise description of what this command does, in active voice and in the person's language. Never use words like 'complex' or 'risk'; just describe what it does. Use plain words, not internal reasoning. Do not echo the command's text, flags or file paths: the person often reads this description without seeing the command. For simple commands (git, npm, standard CLI tools), keep it brief (about 5–10 English words, or similarly concise in the person's language): ls → 'List files in current directory'; git status → 'Show working tree status'; npm install → 'Install package dependencies'. For commands harder to parse at a glance (pipes, obscure flags, etc.), add enough context to clarify what they do: find . -name '*.tmp' -delete → 'Find and delete temporary files recursively'; git reset --hard origin/main → 'Discard all local changes and match remote main'; curl -s url | jq '.data[]' → 'Fetch JSON from URL and extract data array elements'."}
        },"required":["command","description"],"additionalProperties":false}
    }]})
}
fn preview(path: &Path) -> std::io::Result<String> {
    let mut f = File::open(path)?;
    let size = f.metadata()?.len();
    let mut data = Vec::new();
    (&mut f).take(2_000_000).read_to_end(&mut data)?;
    if size > 4_000_000 {
        write!(
            data,
            "\n…[{} bytes omitted here; full output: {}]…\n",
            size - 4_000_000,
            path.display()
        )?;
        f.seek(SeekFrom::End(-2_000_000))?;
    }
    f.take(2_000_000).read_to_end(&mut data)?;
    let s = String::from_utf8_lossy(&data);
    let n = s.chars().count();
    if n <= 40000 {
        return Ok(s.into_owned());
    }
    let head = s.char_indices().nth(20000).unwrap().0;
    let tail = s.char_indices().rev().nth(19999).unwrap().0;
    Ok(format!(
        "{}\n…[{} chars truncated; full output: {}]…\n{}",
        &s[..head],
        n - 40000,
        path.display(),
        &s[tail..]
    ))
}

fn execute(job: &Job, command: &str, timeout: u64) -> std::io::Result<(i64, String)> {
    let dir = std::path::absolute(&job.dir)?;
    let path = dir
        .join("output")
        .join(format!("{}.txt", char_api::client::Uuid::new_v4()));
    let file = File::create_new(&path)?;
    let start = Instant::now();
    let mut child = Command::new("bash")
        .args(["-lc", command])
        .current_dir(&job.cwd)
        .env_remove("OPENAI_API_KEY")
        .env_remove("CODEX_API_KEY")
        .env("CHAR_CONTEXT", dir.join("transcript.json"))
        .env("FREEHAND_SESSION", &dir)
        .process_group(0)
        .stdin(Stdio::null())
        .stderr(file.try_clone()?)
        .stdout(file)
        .spawn()?;
    let pg = Pid::from_raw(child.id() as i32);
    let mut timeout_hit = false;
    let status = loop {
        if let Some(s) = child.try_wait()? {
            break s;
        }
        timeout_hit = start.elapsed() >= Duration::from_secs(timeout);
        if timeout_hit || job.cancelled() {
            let _ = killpg(pg, Signal::SIGKILL);
            break child.wait()?;
        }
        thread::sleep(Duration::from_millis(20));
    };
    // No background jobs. Clean up descendants that retained the foreground group.
    let _ = killpg(pg, Signal::SIGKILL);
    let code = status
        .code()
        .unwrap_or_else(|| -status.signal().unwrap_or(1)) as i64;
    let mut text = preview(&path)?;
    if text.trim().is_empty() {
        text.clear()
    } else if !text.ends_with('\n') {
        text.push('\n')
    }
    text += &if timeout_hit {
        format!("[killed after {timeout}s timeout]")
    } else {
        format!("[exit {code}, {:.1}s]", start.elapsed().as_secs_f64())
    };
    Ok((code, text))
}
pub fn run(job: &Job, call: &Value) -> Result<String> {
    if call["name"] != "bash" {
        return Ok("Unknown tool. Only bash is available.".into());
    }
    let args = serde_json::from_str::<Value>(call["arguments"].as_str().unwrap_or_default())
        .unwrap_or_default();
    let Some(cmd) = args["command"].as_str() else {
        return Ok("bash: missing command".into());
    };
    let timeout = if args["timeout_s"].is_null() {
        120
    } else {
        args["timeout_s"].as_u64().unwrap_or_default()
    };
    if !(1..=86400).contains(&timeout) {
        return Ok(
            "bash: timeout_s must be between 1 and 86400 seconds; the command was not run".into(),
        );
    }
    let mut activity = ToolActivity {
        call_id: call["call_id"].as_str().unwrap_or_default().into(),
        phase: ToolPhase::Running,
        action: ToolAction::Command {
            command: cmd.into(),
            read: false,
        },
        exit_code: None,
        duration_ms: None,
        description: args["description"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.chars().take(256).collect()),
        input: None,
        details: None,
        output: None,
    };
    job.sync(Output::Activity(Box::new(activity.clone())))?;
    let start = Instant::now();
    let (code, text) = execute(job, cmd, timeout).unwrap_or_else(|e| (-1, format!("bash: {e}")));
    activity.exit_code = Some(code);
    activity.duration_ms = Some(start.elapsed().as_millis() as u64);
    activity.phase = if code == 0 {
        ToolPhase::Completed
    } else {
        ToolPhase::Failed
    };
    activity.output = Some(text.clone());
    job.emit(Output::Activity(Box::new(activity)))?;
    Ok(text)
}
