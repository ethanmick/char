//! Headless OpenSSH connector. The remote bridge only forwards bytes.
use char_api::{Failure, Result};
use char_client::{
    Client,
    directory::{Connector, Host},
};
use std::{
    io::{self, Write},
    process::{Child, Command, Stdio},
};

struct Pipe(Child);
impl Write for Pipe {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.0.stdin.as_mut().unwrap().write(data)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.stdin.as_mut().unwrap().flush()
    }
}
impl Drop for Pipe {
    fn drop(&mut self) {
        self.0.stdin.take();
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\"'\"'"))
}
pub struct Ssh;
impl Connector for Ssh {
    fn connect(&self, host: &Host) -> Result<Client> {
        if host.connector != "ssh"
            || host.destination.is_empty()
            || host.destination.starts_with('-')
            || !host
                .destination
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "@.-_:%".contains(c))
        {
            return Err(Failure::new(
                "ssh.destination",
                "Choose an SSH alias or user@host.",
                "unsupported connector or SSH destination",
            ));
        }
        let mut cmd = format!("{} bridge", quote(&host.executable));
        if let Some(home) = &host.profile {
            cmd.push_str(&format!(" --home {}", quote(home)))
        }
        let mut child = Command::new("ssh")
            .args([
                "-T",
                "-oBatchMode=yes",
                "-oStrictHostKeyChecking=yes",
                "-oConnectTimeout=6",
                "-oServerAliveInterval=5",
                "-oServerAliveCountMax=2",
                "-oClearAllForwardings=yes",
                "-oForwardAgent=no",
                "-oForwardX11=no",
                "--",
                &host.destination,
                &cmd,
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| Failure::new("ssh.start", "Check that OpenSSH is installed.", e))?;
        let stdout = child.stdout.take().unwrap();
        char_rpc::connect(
            stdout,
            Pipe(child),
            (!host.runtime.is_nil()).then_some(host.runtime),
        )
        .map_err(|e| {
            if e.site == "client.offline" {
                Failure::new(
                    "ssh.connect",
                    "Check SSH access, the Char executable path and sharing on the host.",
                    format!("{} · {}", host.name, e.condition),
                )
            } else {
                e
            }
        })
    }
}

mod pairing;
pub use pairing::authorize;
#[cfg(feature = "device")]
pub mod device;
