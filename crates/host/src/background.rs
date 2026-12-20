//! Auto-start uses the invoking binary, including the copy inside Char.app.
//! The child alone opens SQLite. Its readiness pipe carries one result, never
//! application traffic. The profile lock arbitrates simultaneous cold starts.
use super::*;
use std::{
    io::{BufRead, BufReader, Write},
    os::unix::process::CommandExt,
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

const STARTUP_TIMEOUT: Duration = Duration::from_secs(15);
const ENTRY: &str = "--char-runtime";

fn launch_error(reason: impl ToString) -> Failure {
    Failure::new(
        "runtime.launch",
        "Couldn’t start the local runtime. Reopen Char and try again.",
        reason,
    )
}

fn start(home: &Path, remote: bool) -> Result<()> {
    let mut child = Command::new(env::current_exe().map_err(launch_error)?)
        .arg(ENTRY)
        .arg(std::path::absolute(home).map_err(launch_error)?)
        .args(remote.then_some("--share"))
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map_err(launch_error)?;
    let pipe = child.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut line = String::new();
        let ready = BufReader::new(pipe)
            .read_line(&mut line)
            .map_err(launch_error)
            .and_then(|_| serde_json::from_str::<Result<()>>(&line).map_err(launch_error)?);
        let _ = tx.send(ready);
        let _ = child.wait();
    });
    // A timeout may mean slow recovery. Never kill an owner or replay work.
    rx.recv_timeout(STARTUP_TIMEOUT).map_err(launch_error)?
}

pub fn runtime_entry() -> bool {
    let mut args = env::args_os().skip(1);
    if args.next().as_deref() != Some(std::ffi::OsStr::new(ENTRY)) {
        return false;
    }
    let started = args
        .next()
        .ok_or_else(|| launch_error("missing profile"))
        .and_then(|home| {
            server::start_server(
                Path::new(&home),
                args.next().is_some_and(|a| a == "--share"),
                true,
            )
        });
    let ready = started.as_ref().map(|_| ()).map_err(Clone::clone);
    if let Ok(msg) = serde_json::to_string(&ready) {
        let _ = writeln!(io::stdout().lock(), "{msg}");
    }
    if let Ok((owner, _listener)) = started {
        let _ = owner.wait();
    }
    true
}

pub(crate) fn connect(home: &Path, remote: bool) -> Result<char_client::Client> {
    match attach(home) {
        Ok(c) => return Ok(c),
        Err(e) if e.site != "server.socket" => return Err(e),
        Err(_) => {}
    }
    // A competing process can acquire the lock before publishing its socket.
    // Retry discovery without ever opening a second runtime in this client.
    match start(home, remote) {
        Err(e) if e.site == "profile.lock" => {
            let deadline = Instant::now() + STARTUP_TIMEOUT;
            loop {
                match attach(home) {
                    Err(e) if e.site == "server.socket" && Instant::now() < deadline => {
                        thread::sleep(Duration::from_millis(25))
                    }
                    Err(e) if e.site == "server.socket" => {
                        return Err(Failure::new(
                            "runtime.busy",
                            "Char is using this profile but isn’t accepting connections. Let its work finish, quit it and retry.",
                            format!("Open local profile: locked. {} · {}", e.site, e.condition),
                        ));
                    }
                    result => return result,
                }
            }
        }
        Err(e) => Err(e),
        Ok(()) => attach(home),
    }
}
