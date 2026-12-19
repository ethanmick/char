//! The invitation contains public identities and routing data only. OpenSSH
//! authenticates a distinct device key for each profile, even on the same Mac.
use base64::{Engine, engine::general_purpose::STANDARD};
use char_api::{Failure, Result, client::RuntimeId};
use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    io::Write,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::Path,
    process::Command,
};

#[derive(Serialize, Deserialize)]
pub(super) struct Invitation {
    pub runtime: RuntimeId,
    pub address: String,
    pub port: u16,
    pub user: String,
    pub server: String,
    pub device: String,
}

fn invalid(e: impl ToString) -> Failure {
    Failure::new(
        "ssh.pair",
        "Check the pairing command, SSH host key and account permissions, then try again.",
        e,
    )
}
fn key(blob: &str) -> Result<&str> {
    let bytes = STANDARD
        .decode(blob)
        .map_err(|_| invalid("invalid public key encoding"))?;
    if bytes.len() != 51 || !bytes.starts_with(b"\0\0\0\x0bssh-ed25519\0\0\0\x20") {
        return Err(invalid("expected an Ed25519 public key"));
    }
    Ok(blob)
}
fn output(cmd: &str, args: &[&str]) -> Result<String> {
    let out = Command::new(cmd).args(args).output().map_err(invalid)?;
    let value = String::from_utf8(out.stdout)
        .map_err(invalid)?
        .trim()
        .to_owned();
    if !out.status.success() || value.is_empty() {
        return Err(invalid(format!("{cmd} returned no identity")));
    }
    Ok(value)
}
fn address() -> Result<String> {
    if cfg!(target_os = "macos")
        && let Ok(local) = output("scutil", &["--get", "LocalHostName"])
    {
        return Ok(format!("{local}.local"));
    }
    output("hostname", &[])
}
fn quoted(path: &Path) -> Result<String> {
    let s = path.to_str().ok_or_else(|| invalid("non-UTF8 path"))?;
    if s.contains(['\n', '\r', '"', '\\']) {
        return Err(invalid("unsupported character in bridge or profile path"));
    }
    Ok(super::quote(s))
}
pub fn authorize(
    runtime: RuntimeId,
    profile: &Path,
    device: &str,
    host: Option<String>,
    port: u16,
    host_key: &Path,
) -> Result<String> {
    let device = key(device)?;
    let host_key = fs::read_to_string(host_key).map_err(invalid)?;
    let mut fields = host_key.split_whitespace();
    if fields.next() != Some("ssh-ed25519") || port == 0 {
        return Err(invalid("expected Ed25519 host key and nonzero port"));
    }
    let server = key(fields.next().unwrap_or_default())?;
    let invitation = Invitation {
        runtime,
        address: host.map_or_else(address, Ok)?,
        port,
        user: output("id", &["-un"])?,
        server: server.into(),
        device: device.into(),
    };
    if invitation.address.is_empty() || invitation.address.chars().any(char::is_whitespace) {
        return Err(invalid("empty host or whitespace in address"));
    }
    let code = STANDARD.encode(serde_json::to_vec(&invitation).map_err(invalid)?);
    let exe = quoted(&env::current_exe().map_err(invalid)?)?;
    let profile = quoted(&profile.canonicalize().map_err(invalid)?)?;
    let entry = format!(
        "restrict,command=\"{exe} bridge --home {profile}\" ssh-ed25519 {device} char-{runtime}"
    );
    let dir = std::path::PathBuf::from(env::var_os("HOME").ok_or_else(|| invalid("missing HOME"))?)
        .join(".ssh");
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)
        .map_err(invalid)?;
    let path = dir.join("authorized_keys");
    let mut file = fs::OpenOptions::new()
        .append(true)
        .create(true)
        .mode(0o600)
        .open(&path)
        .map_err(invalid)?;
    file.lock().map_err(invalid)?;
    let contents = fs::read_to_string(&path).map_err(invalid)?;
    if !contents.lines().any(|l| l == entry) {
        if contents
            .lines()
            .any(|l| l.split_whitespace().any(|f| f == device))
        {
            return Err(invalid("device key already installed for another command"));
        }
        let sep = if contents.is_empty() || contents.ends_with('\n') {
            ""
        } else {
            "\n"
        };
        writeln!(file, "{sep}{entry}").map_err(invalid)?;
    }
    Ok(format!("char1-{code}"))
}
