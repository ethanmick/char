//! Composition only. A different desktop renderer takes the same Chat and Driver.
use char_api::{Failure, Result};
use char_chat::{Chat, Driver};
use std::{path::PathBuf, time::Duration};

fn start() -> Result<(Chat, Driver)> {
    let home = char_host::home().ok_or_else(|| {
        Failure::new(
            "desktop.profile",
            "Set CHAR_HOME to a writable folder and reopen Char.",
            "no home directory",
        )
    })?;
    let (runtime, config) = char_host::open(&home)?;
    let folder = std::env::var_os("CHAR_WORKSPACE")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::current_dir()
                .ok()
                .filter(|p| p.parent().is_some())
        })
        .or_else(|| {
            // A locally bundled app opened from Finder starts at the filesystem root.
            let exe = std::env::current_exe().ok()?;
            let repo = exe.ancestors().nth(5)?;
            repo.join("apps/desktop/Cargo.toml")
                .is_file()
                .then(|| repo.to_path_buf())
        })
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Documents")))
        .ok_or_else(|| {
            Failure::new(
                "desktop.workspace",
                "Open Char from your project folder.",
                "missing working directory",
            )
        })?;
    let folder = folder.canonicalize().map_err(|e| {
        Failure::new(
            "desktop.workspace",
            "Open Char from a folder you can access.",
            e,
        )
    })?;
    let (client, first, driver) = char_host::connect(
        runtime,
        config.default_harness,
        folder.clone(),
        Duration::from_millis(config.tick_ms),
        char_host::name,
    )?;
    Ok((Chat::attach(client, folder, first), driver))
}

fn main() {
    char_ui_rune::run(start);
}
