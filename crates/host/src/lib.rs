//! Shared composition root for local clients. No window or terminal dependencies.
mod background;
pub use background::runtime_entry;
mod server;
mod views;
mod worker;
use char_api::{Failure, Result};
use char_core::{Runtime, Storage};
use char_storage_sqlite::Sqlite;
pub use char_worktree as worktree;
use serde::Deserialize;
pub use server::*;
use std::{
    env, fs, io,
    path::{Path, PathBuf},
};
pub use worker::{Handle, Owner};

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    #[serde(skip)]
    pub ui_dir: Option<PathBuf>,
    pub default_harness: String,
    pub worktree_root: Option<PathBuf>,
    pub tick_ms: u64,
    pub share: bool,
    pub idle_seconds: u64,
    pub embedded: bool,
    pub snapshot_through: Option<i64>,
    pub workspaces: Vec<PathBuf>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            ui_dir: None,
            default_harness: char_codex::ID.into(),
            worktree_root: None,
            tick_ms: 65,
            share: false,
            idle_seconds: 3,
            embedded: false,
            snapshot_through: None,
            workspaces: vec![],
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
        char_freehand::ID => "Freehand",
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
    open_profile(home, config(home)?, None)
}

fn open_profile(
    home: &Path,
    mut config: Config,
    instructions: Option<String>,
) -> Result<(Runtime<Sqlite>, Config)> {
    let mut dir = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        dir.mode(0o700);
    }
    dir.recursive(true)
        .create(home)
        .map_err(|e| Failure::new("profile.create", "Choose a writable folder with --home.", e))?;
    config.ui_dir = Some(home.join("ui"));
    let store = Sqlite::open(&home.join("char.sqlite3"))?;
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
    // A copied checkpoint still refers to the real native harness thread.
    let customizing = instructions.is_some();
    if config.snapshot_through.is_none() {
        runtime.register(char_codex::Codex { instructions })?;
        // The customization assistant requires its own injected instructions.
        if !customizing {
            runtime.register(char_freehand::Freehand(home.join("freehand")))?;
        }
    }
    #[cfg(feature = "scripted")]
    runtime.register(char_scripted::Scripted)?;
    if customizing {
        // The UI profile is always edited in place. Never run project
        // checkout hooks or inherit a project's worktree preference here.
        if runtime.capabilities(&config.default_harness).is_err() {
            config.default_harness = runtime.harnesses().into_keys().next().ok_or_else(|| {
                Failure::new(
                    "customize.harness",
                    "No assistant is available. Open Char with an installed harness and retry.",
                    "Choose customization harness: empty registry",
                )
            })?;
        }
        return Ok((runtime, config));
    }
    let root = match config.worktree_root.as_deref() {
        None => home.join("worktrees"),
        Some(path) if path.is_absolute() => path.to_owned(),
        Some(path) if path.starts_with("~") && env::var_os("HOME").is_some() => {
            PathBuf::from(env::var_os("HOME").unwrap()).join(path.strip_prefix("~").unwrap())
        }
        Some(path) => home.join(path),
    };
    runtime.register_hook(worktree::Worktree { root })?;
    Ok((runtime, config))
}

/// A private local owner with the same installed harnesses. No socket, remote
/// host directory, project catalog or access to the primary transcript store.
pub fn customization(home: &Path, instructions: String) -> Result<Local> {
    let parent = config(home)?;
    let cfg = Config {
        default_harness: parent.default_harness,
        snapshot_through: parent.snapshot_through,
        tick_ms: parent.tick_ms,
        ..Config::default()
    };
    let home = home.join("customize");
    let (runtime, config) = open_profile(&home, cfg, Some(instructions))?;
    let owner = Owner::start(runtime, &config, &[])?;
    Ok(Local {
        home,
        client: owner.handle.attach()?,
        config,
        embedded: true,
        listener: None,
        owner: Some(owner),
    })
}

pub fn unbound(id: char_api::SessionId) -> Failure {
    Failure {
        site: "host.unbound".into(),
        message: format!(
            "This chat has no folder. Quit Char, then run the following command.\nchar bind --session {id} --workspace /path/to/project"
        ),
        condition: format!("session {id} has no workspace binding"),
    }
}

/// Only a local profile owner holding the exclusive lock can bind legacy history.
pub fn bind(home: &Path, id: char_api::SessionId, folder: &Path) -> Result<PathBuf> {
    let invalid = || {
        Failure::new(
            "host.bind.folder",
            "Choose the original project folder using its absolute path.",
            "binding requires an accessible directory with an absolute path",
        )
    };
    if !folder.is_absolute() || !folder.is_dir() {
        return Err(invalid());
    }
    let folder = folder.canonicalize().map_err(|_| invalid())?;
    let (runtime, _) = open(home)?;
    if runtime.session(id)?.workspace.is_some() {
        return Err(Failure::new(
            "host.bind.existing",
            "This chat already has a folder. Start a new chat to work elsewhere.",
            format!("session {id} already bound"),
        ));
    }
    runtime.storage().bind_workspace(id, &folder)?;
    Ok(folder)
}

/// Select the launch folder only for interactive desktop startup. Attaching and
/// discovering hosts never creates a session.
pub fn workspace(
    local: Local,
    folder: &Path,
    dir: char_client::directory::Directory,
) -> Result<(
    char_client::routes::Routes,
    char_api::client::Catalog,
    Option<char_api::client::Snapshot>,
    char_client::routes::Driver,
)> {
    use char_api::client::*;
    let Local {
        home,
        client,
        owner,
        listener,
        embedded,
        ..
    } = local;
    let mut catalog = client.catalog()?;
    let selected = {
        let workspace = client.register(folder)?;
        let id = match catalog.sessions.iter().find(|s| {
            !s.setup.archived
                && s.harness == catalog.default_harness
                && s.project() == Some(workspace.path.as_path())
        }) {
            Some(s) => s.id,
            None => {
                client
                    .create(
                        workspace.id,
                        &catalog.default_harness,
                        "New chat",
                        Uuid::new_v4(),
                    )?
                    .session
            }
        };
        catalog = client.catalog()?;
        Some(id)
    };
    let snapshot = selected.map(|id| client.open(id)).transpose()?;
    // A second view needs an independent native observer even when the
    // embedded owner has no listening socket. It must never start an owner.
    let native = owner.as_ref().map(|owner| owner.handle.clone());
    let (routes, drive) = char_client::routes::route(
        client,
        embedded,
        dir,
        std::sync::Arc::new(char_ssh::Ssh),
        snapshot
            .as_ref()
            .map(|s| (s.session.id, s.session.revision)),
        move || match &native {
            Some(handle) => handle.attach(),
            None => attach(&home),
        },
    );
    Ok((
        routes,
        catalog,
        snapshot,
        Box::new(move |publish| {
            drive(publish);
            drop(listener);
            drop(owner);
        }),
    ))
}
