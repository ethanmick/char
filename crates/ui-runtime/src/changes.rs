//! A preview is a private, single-file proposal. The active profile is never
//! used as a scratchpad. Both install directions check the expected content.
use super::{REGIONS, region, registry};
use crate::{Op, Worker};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::{self, Error, Read, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Deserialize, Serialize)]
struct Change {
    file: String,
    before: Option<String>,
    after: String,
}

fn target(name: &str) -> io::Result<(String, u64)> {
    if matches!(name, "profile" | "profile.json") {
        Ok(("profile.json".into(), 65536))
    } else {
        Ok((format!("{}.tsx", region(name)?.0), 512 * 1024))
    }
}

fn history(root: &Path) -> io::Result<PathBuf> {
    let dir = root.join(".changes");
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.recursive(true).create(&dir)?;
    if !dir.symlink_metadata()?.is_dir() {
        return Err(Error::other("Expected a private change directory."));
    }
    Ok(dir)
}

fn validate(root: &Path, file: &str, after: &str) -> io::Result<()> {
    let settings = if file == "profile.json" {
        let profile: Value = serde_json::from_str(after)?;
        if !profile.is_object() {
            return Err(Error::other("Expected a profile object."));
        }
        Some(profile)
    } else {
        None
    };
    for &(name, default) in REGIONS {
        let entry = format!("{name}.tsx");
        if settings.is_none() && entry != file {
            continue;
        }
        let bundle = registry::bundle(
            Some(&root.join(entry)),
            name,
            default,
            settings.is_none().then_some(after),
            settings.as_ref(),
        )
        .map_err(Error::other)?;
        let kind = if name == "Sidebar" {
            "Sidebar"
        } else {
            "Region"
        };
        let mut worker = Worker::new(&bundle, kind).map_err(Error::other)?;
        let patch = worker.step(&json!({
            "upsert":[], "hosts":[], "order":[], "items":[], "query":"", "preferences":{},
            "session":{"id":"preview","number":1,"title":"Example","harness":"Assistant","activity":"idle"},
            "worktree":{"local":"local","value":"local","current":"HEAD","base":"HEAD",
                        "currentBranch":"main","branches":[["HEAD","HEAD"],["refs/heads/main","main"]]},
            "width":416, "state":"ready", "folder":"Example", "canCreate":true,
            "compact":true,"hasMessages":false,"canSend":false,"busy":false
        })).map_err(|reason| Error::other(format!("{name}: {reason}")))?;
        if patch.iter().any(|op| matches!(op, Op::Store { .. })) {
            return Err(Error::other(
                "A view cannot save preferences during preview.",
            ));
        }
    }
    Ok(())
}

pub(super) fn preview(root: &Path, name: &str) -> io::Result<()> {
    let (file, limit) = target(name)?;
    let before = registry::read(&root.join(&file), limit).map_err(Error::other)?;
    let mut after = String::new();
    io::stdin().take(limit + 1).read_to_string(&mut after)?;
    if after.len() as u64 > limit || before.as_ref() == Some(&after) {
        return Err(Error::other("The proposal is too large or unchanged."));
    }
    validate(root, &file, &after)?;
    let change = Change {
        file,
        before,
        after,
    };
    let id = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos()
        .to_string();
    let path = history(root)?.join(format!("{id}.json"));
    let mut out = File::create_new(path)?;
    serde_json::to_writer(&mut out, &change)?;
    out.sync_all()?;
    println!("{}", json!({"id":id,"preview":change}));
    Ok(())
}

pub(super) fn install(root: &Path, id: &str, undo: bool) -> io::Result<()> {
    let id = id
        .parse::<u128>()
        .map_err(|_| Error::other("Expected a preview ID."))?;
    let dir = history(root)?;
    let lock = File::open(&dir)?;
    lock.lock()?;
    let source = registry::read(&dir.join(format!("{id}.json")), 8 * 1024 * 1024)
        .map_err(Error::other)?
        .ok_or_else(|| Error::other("Unknown preview ID."))?;
    let change: Change = serde_json::from_str(&source)?;
    let (file, limit) = target(&change.file)?;
    let path = root.join(&file);
    let (expected, replacement) = if undo {
        (Some(&change.after), change.before.as_ref())
    } else {
        (change.before.as_ref(), Some(&change.after))
    };
    if registry::read(&path, limit).map_err(Error::other)?.as_ref() != expected {
        return Err(Error::other(
            "The file has changed. Inspect it and prepare a fresh preview.",
        ));
    }
    if let Some(content) = replacement {
        if content.len() as u64 > limit {
            return Err(Error::other("Change exceeds the file size limit."));
        }
        let tmp = dir.join(format!("{id}.{}.tmp", std::process::id()));
        let mut out = File::create_new(&tmp)?;
        out.write_all(content.as_bytes())
            .and_then(|_| out.sync_all())
            .and_then(|_| fs::rename(&tmp, &path))
            .inspect_err(|_| {
                let _ = fs::remove_file(&tmp);
            })?;
    } else {
        fs::remove_file(path)?;
    }
    println!(
        "{} {file} ({id})",
        if undo { "Reverted" } else { "Applied" }
    );
    Ok(())
}
