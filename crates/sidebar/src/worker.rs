//! Only the worker process evaluates user code. No filesystem, network, module
//! loader or application objects are installed in its JavaScript context.
use rquickjs::{Context, Function, Runtime};
use serde_json::{Value, json};
use std::{
    io::{self, BufRead, BufReader, Read, Write},
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

const SDK: &str = include_str!(concat!(env!("OUT_DIR"), "/react.js"));
pub const NOTICES: &str = include_str!(concat!(env!("OUT_DIR"), "/notices.txt"));
const LIMIT: u64 = 8 * 1024 * 1024;
type Result<T> = std::result::Result<T, &'static str>;

// Never forward a plugin exception, source, props, or stack to a report.
// The subprocess emits only these controlled codes.
fn classify(ctx: &rquickjs::Ctx<'_>, fallback: &'static str) -> &'static str {
    let error = ctx.catch();
    match error.as_exception().and_then(|e| e.message()).as_deref() {
        Some("Invalid TSX") => "syntax",
        Some("Unknown module") => "import",
        Some("Missing default export") => "export",
        Some("Button callback failed") => "callback",
        Some("Expected one direct Sidebar child") => "placement",
        Some("Expected a Sidebar" | "Expected one Sidebar root") => "root",
        Some("Unknown native component") => "component",
        Some("Use Text for strings") => "text",
        Some("Unexpected child") => "child",
        Some("Missing click handler") => "handler",
        _ => fallback,
    }
}

fn run() -> Result<()> {
    let runtime = Runtime::new().map_err(|_| "create JavaScript runtime")?;
    runtime.set_memory_limit(128 * 1024 * 1024);
    runtime.set_max_stack_size(2 * 1024 * 1024);
    let context = Context::full(&runtime).map_err(|_| "create JavaScript context")?;
    let mut input = io::stdin().lock().lines();
    let source: String = serde_json::from_str(
        &input
            .next()
            .ok_or("missing source")?
            .map_err(|_| "read source")?,
    )
    .map_err(|_| "decode source")?;
    context.with(|ctx| {
        ctx.eval::<(), _>(SDK)
            .map_err(|_| "load bundled renderer")?;
        ctx.globals()
            .set("source", source)
            .map_err(|_| "set source")?;
        let step: Function = ctx
            .eval("((step) => data => JSON.stringify(step(JSON.parse(data))))(Char.mount(source))")
            .map_err(|_| classify(&ctx, "module"))?;
        println!("ready");
        for line in input {
            let response: String = step
                .call((line.map_err(|_| "read update")?,))
                .map_err(|_| classify(&ctx, "render"))?;
            println!("{response}");
        }
        Ok(())
    })
}

pub fn main() {
    if let Err(condition) = run() {
        println!("{}", json!({"error":condition}));
    }
}

pub(super) struct Worker {
    child: Child,
    input: ChildStdin,
    replies: mpsc::Receiver<String>,
}
impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Worker {
    pub fn new(source: &str) -> Result<Self> {
        let mut child = Command::new(std::env::current_exe().map_err(|_| "locate executable")?)
            .arg("--sidebar-worker")
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "launch sidebar worker")?;
        let input = child.stdin.take().unwrap();
        let mut output = BufReader::new(child.stdout.take().unwrap());
        let (tx, replies) = mpsc::sync_channel(1);
        thread::spawn(move || {
            loop {
                let mut line = String::new();
                if (&mut output).take(LIMIT).read_line(&mut line).is_err()
                    || !line.ends_with('\n')
                    || tx.send(line).is_err()
                {
                    break;
                }
            }
        });
        let mut worker = Self {
            child,
            input,
            replies,
        };
        writeln!(worker.input, "{}", json!(source)).map_err(|_| "send source")?;
        // Never write a large snapshot into a pipe while an override is still
        // compiling. A non-terminating module must also hit the response deadline.
        if worker.reply()?.trim() != "ready" {
            return Err("start worker: missing handshake");
        }
        Ok(worker)
    }

    pub fn step(&mut self, delta: &Value) -> Result<Vec<super::Op>> {
        writeln!(self.input, "{delta}").map_err(|_| "send sidebar update")?;
        let line = self.reply()?;
        serde_json::from_str(&line).map_err(|_| "decode patch: invalid component or properties")
    }

    fn reply(&self) -> Result<String> {
        let line = self
            .replies
            .recv_timeout(Duration::from_secs(2))
            .map_err(|e| match e {
                mpsc::RecvTimeoutError::Timeout => "sidebar worker exceeded the 2 second deadline",
                _ => "sidebar worker closed or exceeded the 8 MiB reply limit",
            })?;
        if line.starts_with('{') {
            let report: Value = serde_json::from_str(&line).map_err(|_| "decode worker failure")?;
            return Err(match report["error"].as_str() {
                Some("syntax") => "Transform Sidebar.tsx: invalid TSX syntax.",
                Some("import") => "Resolve imports: only react and @char/ui are available.",
                Some("export") => "Load Sidebar.tsx: expected a default exported function.",
                Some("callback") => "Invoke Button.onClick: handler threw or returned a promise.",
                Some("placement") => {
                    "Validate layout: a direct Sidebar control was nested or repeated."
                }
                Some("root") => "Validate root: expected exactly one Sidebar.",
                Some("component") => "Validate layout: unknown native component.",
                Some("text") => "Validate content: wrap strings in Text.",
                Some("child") => "Validate layout: a leaf control received children.",
                Some("handler") => "Validate Button: expected an onClick function.",
                Some("module") => "Initialize Sidebar.tsx: exception during module evaluation.",
                Some("render") => "Render Sidebar.tsx: component threw during a React update.",
                _ => "Initialize sidebar worker: failed to start the embedded renderer.",
            });
        }
        Ok(line)
    }
}
