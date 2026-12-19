//! Composition only. A different desktop renderer takes the same Chat and Driver.
use char_api::{Failure, Result};
use char_chat::{Chat, Driver};
use std::path::PathBuf;

fn start() -> Result<(Chat, Driver)> {
    let home = char_host::home().ok_or_else(|| {
        Failure::new(
            "desktop.profile",
            "Set CHAR_HOME to a writable folder and reopen Char.",
            "no home directory",
        )
    })?;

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
    let local = char_host::local(&home, &folder, false)?;
    let dir = char_client::directory::Directory::load(&home)?;
    let (routes, catalog, first, driver) = char_host::workspace(local, &folder, dir)?;
    Ok((Chat::attach(routes, catalog, first), driver))
}
fn main() {
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("pair")) {
        match char_host::pair(std::env::args().skip(2)) {
            Ok(code) => println!("{code}"),
            Err(e) => {
                eprintln!("{e}\n{}", char_host::report(&e));
                std::process::exit(1);
            }
        }
        return;
    }
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref() == Some(std::ffi::OsStr::new("bridge")) {
        let home = if args.next().as_deref() == Some(std::ffi::OsStr::new("--home")) {
            args.next().map(PathBuf::from)
        } else {
            char_host::home()
        };
        let Some(home) = home else {
            std::process::exit(2)
        };
        if let Err(e) = char_host::bridge(&home) {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
    char_ui_rune::run(start);
}
