//! Installed-host development commands. Inspection reads metadata only and
//! never starts the runtime or evaluates plugin code.
use super::{Command, NOTICES, REGIONS, TYPES, registry};
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

impl Command {
    pub const ALL: &'static [(&'static str, Command)] = &[
        ("new", Self::New),
        ("clear", Self::Clear),
        ("archive-filter", Self::ArchiveFilter),
        ("select", Self::Select),
        ("retry", Self::Retry),
        ("details", Self::Details),
        ("workspace", Self::Workspace),
        ("browse", Self::Browse),
        ("send", Self::Send),
        ("stop", Self::Stop),
        ("archive", Self::Archive),
        ("restore", Self::Restore),
        ("folder", Self::Folder),
        ("toggle", Self::Toggle),
        ("find", Self::Find),
        ("copy-path", Self::CopyPath),
        ("configure", Self::Configure),
        ("prompt", Self::Prompt),
    ];
}

fn region(input: &str) -> io::Result<(&'static str, &'static str)> {
    let name = input.strip_suffix(".tsx").unwrap_or(input);
    REGIONS
        .iter()
        .copied()
        .find(|(id, _)| id.eq_ignore_ascii_case(name))
        .ok_or_else(|| {
            io::Error::other("Unknown view. Run ui inspect for the installed view names.")
        })
}

fn init(root: &Path, input: &str) -> io::Result<PathBuf> {
    let (name, source) = region(input)?;
    export(root, name, source)
}

fn export(root: &Path, name: &str, source: &str) -> io::Result<PathBuf> {
    let path = root.join(format!("{name}.tsx"));
    fs::create_dir_all(root)?;
    let types = root.join("char-ui.d.ts");
    match fs::File::create_new(&types) {
        Ok(mut file) => file.write_all(TYPES.as_bytes())?,
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
        Err(e) => return Err(e),
    }
    fs::File::create_new(&path)
        .map_err(|e| {
            if e.kind() == io::ErrorKind::AlreadyExists {
                io::Error::other(format!(
                    "{name}.tsx already exists. Edit it or run ui restore {name} to archive it."
                ))
            } else {
                e
            }
        })?
        .write_all(source.as_bytes())?;
    Ok(path)
}

fn restore(root: &Path, input: &str) -> io::Result<Option<PathBuf>> {
    let (name, _) = region(input)?;
    let path = root.join(format!("{name}.tsx"));
    match path.symlink_metadata() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
        Ok(meta) if !meta.is_file() => {
            return Err(io::Error::other(
                "Only regular files can be archived. Check the view path.",
            ));
        }
        Ok(_) => (),
    }
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let backup = root.join(format!("{name}-{stamp}.tsx.bak"));
    fs::rename(path, &backup)?;
    Ok(Some(backup))
}

fn inspect(root: &Path, shells: &[&str], active: &str) -> io::Result<Value> {
    let mut data = registry::inspect(root).map_err(io::Error::other)?;
    let mut overrides = vec![];
    for &(name, _) in REGIONS {
        let file = root.join(format!("{name}.tsx"));
        match file.symlink_metadata() {
            Ok(metadata) if metadata.is_file() => overrides.push(name),
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => (),
        }
    }
    data["directory"] = json!(root);
    data["regions"] = json!(REGIONS.iter().map(|(name, _)| name).collect::<Vec<_>>());
    data["overrides"] = json!(overrides);
    data["shells"] = json!(shells);
    data["activeShell"] = json!(active);
    data["commands"] = json!(
        Command::ALL
            .iter()
            .map(|(name, _)| format!("local.chat#{name}"))
            .collect::<Vec<_>>()
    );
    Ok(data)
}

pub fn sidebar(dir: Option<&Path>, action: Option<&str>) -> io::Result<()> {
    let args = match action {
        Some("grouped") => {
            let root =
                dir.ok_or_else(|| io::Error::other("Set CHAR_HOME to your Char profile."))?;
            println!("{}", export(root, "Sidebar", super::GROUPED)?.display());
            return Ok(());
        }
        Some(action @ ("init" | "restore")) => vec![action.to_owned(), "Sidebar".to_owned()],
        Some("notices") => vec!["notices".to_owned()],
        _ => {
            return Err(io::Error::other(
                "Use sidebar init, grouped, restore or notices.",
            ));
        }
    };
    run(dir, &args, &[], "")
}

pub fn run(dir: Option<&Path>, args: &[String], shells: &[&str], active: &str) -> io::Result<()> {
    let root = dir.ok_or_else(|| io::Error::other("Set CHAR_HOME to your Char profile."))?;
    match args {
        [action, view] if action == "init" => println!("{}", init(root, view)?.display()),
        [action, view] if action == "restore" => {
            if let Some(backup) = restore(root, view)? {
                println!("Saved {}", backup.display());
            }
            println!("Using the bundled {}.", region(view)?.0);
        }
        [action, view] if action == "show" => print!("{}", region(view)?.1),
        [action] if action == "inspect" => println!(
            "{}",
            serde_json::to_string_pretty(&inspect(root, shells, active)?)?
        ),
        [action] if action == "types" => print!("{TYPES}"),
        [action] if action == "notices" => println!("{NOTICES}"),
        _ => {
            return Err(io::Error::other(
                "Use ui inspect, init <view>, show <view>, restore <view>, types or notices.",
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn listed_commands_and_regions_are_real() {
        for (name, command) in Command::ALL {
            assert_eq!(
                serde_json::from_value::<Command>(json!(name)).unwrap(),
                *command
            );
        }
        for &(name, source) in REGIONS {
            assert!(source.contains("export default"));
            assert_eq!(region(&format!("{name}.tsx")).unwrap().1, source);
        }
        assert!(region("../Chat").is_err());
    }
}
