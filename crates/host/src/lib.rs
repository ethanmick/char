//! Shared composition root for local clients. No window or terminal dependencies.
mod worker;
use char_api::{Failure, Result};
use char_core::{Runtime, Storage};
use char_storage_sqlite::Sqlite;
use serde::Deserialize;
use std::{
    env, fs, io,
    path::{Path, PathBuf},
};
pub use worker::connect;

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub default_harness: String,
    pub tick_ms: u64,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            default_harness: char_codex::ID.into(),
            tick_ms: 65,
        }
    }
}

fn config(home: &Path) -> Result<Config> {
    let path = home.join("config.json");
    let cfg: Config = match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| {
            Failure::new(
                "config.parse",
                "Check config.json for invalid settings.",
                format!(
                    "{:?} at line {}, column {}",
                    e.classify(),
                    e.line(),
                    e.column()
                ),
            )
        })?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => Config::default(),
        Err(e) => {
            return Err(Failure::new(
                "config.read",
                "Char couldn’t read config.json. Check its permissions.",
                e,
            ));
        }
    };
    if !(1..=1000).contains(&cfg.tick_ms) {
        return Err(Failure::new(
            "config.tick",
            "Set tick_ms in config.json between 1 and 1000.",
            "interval outside supported range",
        ));
    }
    Ok(cfg)
}

pub fn name(harness: &str) -> &'static str {
    match harness {
        char_codex::ID => "Codex",
        "local.scripted#harness" => "Scripted",
        _ => "Assistant",
    }
}

pub fn report(error: &Failure) -> String {
    format!(
        "Char {}\nOperation: {}\nCondition: {}",
        env!("CARGO_PKG_VERSION"),
        error.site,
        error.condition
    )
}

pub fn home() -> Option<PathBuf> {
    env::var_os("CHAR_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".char")))
}

pub fn open(home: &Path) -> Result<(Runtime<Sqlite>, Config)> {
    let mut dir = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        dir.mode(0o700);
    }
    dir.recursive(true)
        .create(home)
        .map_err(|e| Failure::new("profile.create", "Choose a writable folder with --home.", e))?;
    let config = config(home)?;
    let mut store = Sqlite::open(&home.join("char.sqlite3"))?;
    // Profiles created by the original CLI only recorded this in the native checkpoint.
    for s in store
        .sessions()?
        .into_iter()
        .filter(|s| s.workspace.is_none() && s.harness == char_codex::ID)
    {
        if let Some(saved) = store.archive(s.id)?
            && let Some(path) = char_codex::workspace(&saved)
        {
            store.bind_workspace(s.id, &path)?;
        }
    }
    let mut runtime = Runtime::new(store);
    runtime.register(char_codex::Codex)?;
    #[cfg(feature = "scripted")]
    runtime.register(char_scripted::Scripted)?;
    Ok((runtime, config))
}
