//! Launch the installed CLI. Keep all protocol traffic off the terminal.
use char_api::{Failure, Result};
use serde_json::Value;
use std::{
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver, SyncSender, TryRecvError},
    thread,
    time::Duration,
};

pub(crate) struct Server {
    child: Child,
    incoming: Receiver<Value>,
    outgoing: Option<SyncSender<Value>>,
}

fn disconnected() -> Failure {
    Failure::new(
        "codex.stdio",
        "Codex disconnected. Check your session before retrying.",
        "app-server protocol stream closed or invalid",
    )
}

impl Server {
    pub fn start(cwd: &Path) -> Result<Self> {
        let mut command = Command::new("codex");
        // Finder launches apps with a minimal PATH. Extend it only for this child.
        #[cfg(target_os = "macos")]
        if let Some(home) = std::env::var_os("HOME") {
            let path = std::env::var_os("PATH").unwrap_or_default();
            let paths = std::env::split_paths(&path).chain([
                Path::new(&home).join(".local/bin"),
                Path::new(&home).join(".cargo/bin"),
                "/opt/homebrew/bin".into(),
                "/usr/local/bin".into(),
            ]);
            if let Ok(path) = std::env::join_paths(paths) {
                command.env("PATH", path);
            }
        }
        let mut child = command
            .args(["app-server", "--listen", "stdio://"])
            .current_dir(cwd)
            .env_remove("OPENAI_API_KEY")
            .env_remove("CODEX_API_KEY")
            .env_remove("OPENAI_BASE_URL")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|err| {
                Failure::new(
                    "codex.launch",
                    "Couldn’t start Codex. Check that the Codex CLI is installed and on your PATH.",
                    err,
                )
            })?;
        let stdout = child.stdout.take().unwrap();
        let mut stdin = child.stdin.take().unwrap();
        let (tx, incoming) = mpsc::sync_channel(128);
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                let Ok(packet) = serde_json::from_str(&line) else {
                    break;
                };
                if tx.send(packet).is_err() {
                    break;
                }
            }
        });
        let (outgoing, rx) = mpsc::sync_channel::<Value>(32);
        thread::spawn(move || {
            for packet in rx {
                if writeln!(stdin, "{packet}")
                    .and_then(|_| stdin.flush())
                    .is_err()
                {
                    break;
                }
            }
        });
        Ok(Self {
            child,
            incoming,
            outgoing: Some(outgoing),
        })
    }

    pub fn send(&self, packet: Value) -> Result<()> {
        self.outgoing
            .as_ref()
            .unwrap()
            .try_send(packet)
            .map_err(|_| disconnected())
    }

    pub fn check_alive(&mut self) -> Result<()> {
        match self.child.try_wait() {
            Ok(None) => Ok(()),
            _ => Err(disconnected()),
        }
    }

    pub fn read(&self) -> Result<Option<Value>> {
        match self.incoming.try_recv() {
            Ok(packet) => Ok(Some(packet)),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(disconnected()),
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        // Closing stdin lets the server flush the rollout and release its writer lock.
        self.outgoing.take();
        for _ in 0..50 {
            if let Ok(Some(_)) = self.child.try_wait() {
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
