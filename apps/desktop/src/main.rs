//! Composition only. A different desktop renderer takes the same Chat and Driver.
use char_api::{Failure, Result};
use char_chat::{Chat, Driver};
use char_ui_rune::{
    Profile,
    shell::{self, Command, Project, Registration, Target, Workspace},
};
use std::path::PathBuf;

const SHELLS: &[Registration] = &[shell::DESKTOP, char_ember::SHELL];

fn select_shell(
    root: Option<&std::path::Path>,
    name: Option<&str>,
) -> Result<(Registration, Profile)> {
    let problem = |reason| {
        Failure::new(
            "desktop.shell.select",
            "Char opened the desktop. Check your shell setting and reopen Char.",
            reason,
        )
    };
    let Some(root) = root else {
        return Ok((shell::DESKTOP, Profile::Standard));
    };
    if name == Some("ember-separate") {
        return Ok((char_ember::SHELL, Profile::Separate));
    }
    let profile = char_ui_runtime::registry::profile(root).map_err(problem)?;
    let id = match (name, profile.get("shell")) {
        (Some(id), _) => id,
        (_, Some(value)) => value
            .as_str()
            .ok_or_else(|| problem("Read profile shell: expected a contribution ID"))?,
        _ => shell::DESKTOP.id,
    };
    let shell = SHELLS
        .iter()
        .find(|s| s.id == id || (name.is_some() && s.alias == id))
        .ok_or_else(|| problem("Select shell: no matching native registration"))?;
    if shell.id != shell::DESKTOP.id
        && profile["disabled"].as_array().is_some_and(|entries| {
            entries
                .iter()
                .any(|v| v == shell.id || v == shell.id.split('#').next().unwrap())
        })
    {
        return Err(problem("Select shell: contribution or package disabled"));
    }
    Ok((*shell, Profile::Standard))
}

fn connect(shell: Registration, target: &Target, profile: Profile) -> Result<(Chat, Driver)> {
    let home = char_host::home().ok_or_else(|| {
        Failure::new(
            "desktop.profile",
            "Set CHAR_HOME to a writable folder and reopen Char.",
            "no home directory",
        )
    })?;

    let home = match profile {
        Profile::Standard => home,
        Profile::Separate => home.join("ember"),
    };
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
    let local = char_host::local(&home, &folder, false)
        .map_err(|e| (shell.connection_failure)(profile, e))?;
    let dev_copy = local.config.snapshot_through.is_some();
    let owner = local.owner.as_ref().map(|o| o.handle.clone());
    let runtime = local.client.runtime;
    let dir = char_client::directory::Directory::load(&home)?;
    let (routes, catalog, first, driver) = char_host::workspace(local, &folder, dir)?;
    let _ = target.set(Project {
        profile_label: if dev_copy {
            Some("Dev copy")
        } else if profile == Profile::Separate {
            Some("Ember profile")
        } else {
            None
        },
        folder: folder.clone(),
        dispatch: Box::new(move |command| {
            let client = match &owner {
                Some(handle) => handle.attach()?,
                None => char_host::attach(&home)?,
            };
            if client.runtime != runtime {
                return Err(char_client::unexpected());
            }
            let workspace = client.register(&folder)?;
            match command {
                Command::StartWorktree { text, operation } => {
                    client.start_worktree(workspace.id, text, operation)
                }
            }
        }),
    });
    let mut chat = Chat::attach(routes, catalog, first);
    chat.dev_copy = dev_copy;
    Ok((chat, driver))
}

fn customize() -> Result<(Chat, Driver)> {
    let problem = |e: std::io::Error| {
        Failure::new(
            "customize.workspace",
            "Char couldn’t open your UI folder. Check its permissions and retry.",
            format!("Prepare customization workspace: {e}"),
        )
    };
    let home =
        char_host::home().ok_or_else(|| problem(std::io::Error::other("missing profile path")))?;
    let ui = home.join("ui");
    let instructions = char_ui_runtime::manage::agent(&ui).map_err(problem)?;
    let local = char_host::customization(&home, instructions).map_err(|mut failure| {
        match failure.site.as_str() {
            "profile.create" | "profile.open" => {
                failure.message =
                    "Check that Char can save chats in your customize folder, then retry.".into()
            }
            "profile.lock" => {
                failure.message =
                    "Quit the other copy of Char when its work finishes, then retry.".into()
            }
            _ => {}
        }
        failure.condition = format!(
            "Open customization history: {} · {}",
            failure.site, failure.condition
        );
        failure.site = "desktop.customize.open".into();
        failure
    })?;
    std::fs::create_dir_all(&ui).map_err(problem)?;
    let folder = ui.canonicalize().map_err(problem)?;
    let (routes, catalog, first, driver) =
        char_host::workspace(local, &folder, Default::default())?;
    Ok((Chat::attach(routes, catalog, first), driver))
}

fn main() {
    if char_host::runtime_entry() {
        return;
    }
    let first = std::env::args_os().nth(1);
    if matches!(
        first.as_deref().and_then(std::ffi::OsStr::to_str),
        Some("--view-worker" | "--sidebar-worker")
    ) {
        char_ui_runtime::worker_main();
        return;
    }
    let ui = char_host::home().map(|home| home.join("ui"));
    if first.as_deref() == Some(std::ffi::OsStr::new("ui")) {
        let selected = select_shell(
            ui.as_deref()
                .filter(|_| std::env::var_os("CHAR_SAFE").is_none()),
            std::env::var("CHAR_SHELL").ok().as_deref(),
        )
        .map_or(shell::DESKTOP.id, |(shell, _)| shell.id);
        let shells: Vec<_> = SHELLS.iter().map(|s| s.id).collect();
        let args: Vec<_> = std::env::args().skip(2).collect();
        if let Err(error) = char_ui_runtime::manage::run(ui.as_deref(), &args, &shells, selected) {
            eprintln!("Couldn’t complete the UI command. {error}");
            std::process::exit(1);
        }
        return;
    }
    if first.as_deref() == Some(std::ffi::OsStr::new("sidebar")) {
        let mut args = std::env::args().skip(2);
        let action = args.next().filter(|_| args.next().is_none());
        if let Err(e) = char_ui_runtime::manage(ui.as_deref(), action.as_deref()) {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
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
    let ui = ui.filter(|_| std::env::var_os("CHAR_SAFE").is_none());
    let choice = select_shell(ui.as_deref(), std::env::var("CHAR_SHELL").ok().as_deref());
    let (shell, profile) = choice
        .as_ref()
        .copied()
        .unwrap_or((shell::DESKTOP, Profile::Standard));
    let path = ui.filter(|_| profile == Profile::Standard);
    let target = Target::default();
    let shared = target.clone();
    let workspace = char_ui_rune::workspace(
        move |profile| connect(shell, &shared, profile),
        path.clone(),
        shell.background.then_some(profile),
    );
    let workspace = if shell.id == shell::DESKTOP.id {
        char_ui_rune::with_customize(workspace, customize, path)
    } else {
        workspace
    };
    let workspace = Workspace::new(workspace);
    if let Err(failure) = choice
        && target.get().is_some()
    {
        workspace.handle().warn(failure);
    }
    (shell.launch)(workspace, target);
}
