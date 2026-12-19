use crate::Client;
use char_api::{Failure, Result, client::*};
use serde::{Deserialize, Serialize};
use std::{fs, path::Path};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Host {
    pub name: String,
    pub runtime: RuntimeId,
    pub connector: String,
    pub destination: String,
    pub executable: String,
    pub profile: Option<String>,
}
pub trait Connector: Send + Sync {
    fn connect(&self, host: &Host) -> Result<Client>;
}
#[derive(Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Directory(pub Vec<Host>);
fn invalid(reason: impl ToString) -> Failure {
    Failure::new(
        "hosts.config",
        "Check hosts.json for duplicate names, profiles or invalid entries.",
        reason,
    )
}
impl Directory {
    pub fn load(home: &Path) -> Result<Self> {
        let bytes = match fs::read(home.join("hosts.json")) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(invalid(e)),
        };
        let hosts: Vec<Host> = serde_json::from_slice(&bytes)
            .map_err(|e| invalid(format!("line {} column {}", e.line(), e.column())))?;
        let mut dir = Self::default();
        for host in hosts {
            dir.add(host)?;
        }
        Ok(dir)
    }
    pub fn add(&mut self, host: Host) -> Result<()> {
        if host.name.trim().is_empty()
            || host.name == "This Mac"
            || host.name.chars().any(char::is_control)
            || host.runtime.is_nil()
            || self
                .0
                .iter()
                .any(|h| h.runtime == host.runtime || h.name == host.name)
        {
            return Err(invalid("invalid or duplicate host"));
        }
        self.0.push(host);
        Ok(())
    }
    pub fn get(&self, name: &str) -> Result<&Host> {
        self.0.iter().find(|h| h.name == name).ok_or_else(|| {
            Failure::new(
                "hosts.lookup",
                "Use char hosts to see saved names.",
                "no matching host",
            )
        })
    }
    pub fn save(&self, home: &Path) -> Result<()> {
        let mut dir = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            dir.mode(0o700);
        }
        dir.recursive(true).create(home).map_err(invalid)?;
        let tmp = home.join(format!("hosts-{}.tmp", Uuid::new_v4()));
        fs::write(&tmp, serde_json::to_vec_pretty(self).map_err(invalid)?).map_err(invalid)?;
        fs::rename(tmp, home.join("hosts.json")).map_err(invalid)
    }
}

/// Pairing setup belongs to the transport, never to the chat workspace.
pub trait Pairing: Connector {
    fn begin(&self) -> Result<String>;
    fn command(&self, request: &str) -> String;
    fn finish(&self, request: &str, response: &str) -> Result<Host>;
    fn forget(&self, host: &Host) -> Result<()>;
}
