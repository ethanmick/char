//! Local Git workspaces. The only destructive operation is an unforced
//! 'git worktree remove' on a verified checkout created by this plugin.
use char_api::{Binding, Failure, Result};
use char_core::SessionHook;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

pub const IPHONE: &str = include_str!("../ui/iPhone.tsx");
pub const ID: &str = "local.git#worktree";
pub const LOCAL: &str = "local";
pub const CURRENT: &str = "HEAD";
const CREATE: &str = "Couldn’t create a worktree. Check the worktree folder or choose Local.";
const BASE: &str = "That branch is unavailable. Choose another branch or use Local.";
const VERIFY: &str =
    "The worktree is missing or has changed. Check its location before continuing.";
const RESTORE: &str =
    "Couldn’t restore this worktree. Check the repository and the original worktree location.";
const ARCHIVE: &str = "Couldn’t save the worktree’s commit. Check the repository and try again.";
const RETAIN: &str = "Char kept the worktree on disk. Check the checkout before removing it.";

pub struct Worktree {
    pub root: PathBuf,
}

// Never echo Git stderr: filters, hooks and transport errors may contain secrets.
fn git(dir: &Path, site: &'static str, message: &'static str, args: &[&str]) -> Result<String> {
    let mut cmd = Command::new("git");
    for key in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_COMMON_DIR",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_NAMESPACE",
        "GIT_PREFIX",
    ] {
        cmd.env_remove(key);
    }
    let output = cmd
        .current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .args(["-c", "core.hooksPath=/dev/null"])
        .args(args)
        .output()
        .map_err(|e| Failure::new(site, message, format!("launch git {}: {e}", args[0])))?;
    if !output.status.success() {
        return Err(Failure::new(
            site,
            message,
            format!(
                "git {} in {} returned {}",
                args[0],
                dir.display(),
                output.status
            ),
        ));
    }
    String::from_utf8(output.stdout)
        .map(|s| s.trim_end_matches('\n').to_owned())
        .map_err(|_| Failure::new(site, message, "Git returned a non-UTF8 path or ref"))
}

fn path(p: &Path) -> Result<&str> {
    p.to_str()
        .ok_or_else(|| Failure::new("worktree.path", CREATE, "non-UTF8 path"))
}

/// Resolve the local remote-tracking default without a network request.
pub fn default_base(dir: &Path) -> Option<String> {
    let target = git(
        dir,
        "worktree.default",
        BASE,
        &["symbolic-ref", "--quiet", "refs/remotes/origin/HEAD"],
    )
    .ok()?;
    if !target.starts_with("refs/remotes/origin/") {
        return None;
    }
    base_commit(dir, &target).ok()?;
    Some(target)
}

#[derive(Default)]
pub struct Branches {
    pub current: Option<String>,
    pub choices: Vec<(String, String)>,
}

pub fn branches(dir: &Path) -> Option<Branches> {
    let refs = git(
        dir,
        "worktree.branches",
        BASE,
        &[
            "for-each-ref",
            "--format=%(refname)%09%(symref)%09%(HEAD)",
            "refs/heads",
            "refs/remotes",
        ],
    )
    .ok()?;
    let mut result = Branches {
        choices: vec![(CURRENT.into(), CURRENT.into())],
        current: None,
    };
    for line in refs.lines() {
        let mut parts = line.split('\t');
        let name = parts.next()?;
        if !parts.next()?.is_empty() {
            continue;
        }
        let short = name
            .strip_prefix("refs/heads/")
            .or_else(|| name.strip_prefix("refs/remotes/"))?;
        if parts.next()? == "*" && name.starts_with("refs/heads/") {
            result.current = Some(short.to_owned());
        }
        result.choices.push((name.to_owned(), short.to_owned()));
    }
    Some(result)
}

fn base_commit(dir: &Path, base: &str) -> Result<String> {
    if base != CURRENT {
        if !base.starts_with("refs/heads/") && !base.starts_with("refs/remotes/") {
            return Err(Failure::new(
                "worktree.base",
                BASE,
                "expected a local or remote branch",
            ));
        }
        git(dir, "worktree.base.name", BASE, &["check-ref-format", base])?;
    }
    git(
        dir,
        "worktree.base.commit",
        BASE,
        &[
            "rev-parse",
            "--verify",
            "--end-of-options",
            &format!("{base}^{{commit}}"),
        ],
    )
}

#[derive(Serialize, Deserialize)]
struct Checkout {
    root: PathBuf,
    common: PathBuf,
    key: String,
    commit: String,
}

impl Checkout {
    fn read(binding: &Binding) -> Result<Self> {
        serde_json::from_str(&binding.data).map_err(|e| Failure::new("worktree.binding", VERIFY, e))
    }
    fn encode(&self) -> Result<String> {
        serde_json::to_string(self).map_err(|e| Failure::new("worktree.encode", CREATE, e))
    }
    fn add(&self, message: &'static str) -> Result<()> {
        if self.root.symlink_metadata().is_ok() {
            return Err(Failure::new(
                "worktree.occupied",
                message,
                "destination already exists",
            ));
        }
        git(
            &self.common,
            "worktree.add",
            message,
            &[
                "worktree",
                "add",
                "--detach",
                "--",
                path(&self.root)?,
                &self.commit,
            ],
        )?;
        let admin = self.admin()?;
        fs::write(admin.join("char-owner"), &self.key)
            .map_err(|e| Failure::new("worktree.mark", message, e))
    }
    fn admin(&self) -> Result<PathBuf> {
        let admin = PathBuf::from(git(
            &self.root,
            "worktree.identity",
            VERIFY,
            &["rev-parse", "--absolute-git-dir"],
        )?);
        if admin.parent() != Some(&self.common.join("worktrees"))
            || self.root.canonicalize().ok().as_ref() != Some(&self.root)
            || !self.root.join(".git").is_file()
            || fs::read_to_string(admin.join("gitdir"))
                .unwrap_or_default()
                .trim_end_matches('\n')
                != path(&self.root.join(".git"))?
        {
            return Err(Failure::new(
                "worktree.identity",
                VERIFY,
                "linked checkout registration does not match the saved directory",
            ));
        }
        Ok(admin)
    }
    fn verify(&self, folder: &Path) -> Result<PathBuf> {
        let admin = self.admin()?;
        if fs::read_to_string(admin.join("char-owner")).ok().as_ref() != Some(&self.key)
            || !folder.starts_with(&self.root)
            || !folder.is_dir()
            || folder.canonicalize().ok().as_deref() != Some(folder)
        {
            return Err(Failure::new(
                "worktree.owner",
                VERIFY,
                "owner marker or working folder mismatch",
            ));
        }
        Ok(admin)
    }
    fn clean(&self) -> Result<bool> {
        let admin = self.verify(&self.root)?;
        if [
            "locked",
            "MERGE_HEAD",
            "CHERRY_PICK_HEAD",
            "REVERT_HEAD",
            "rebase-apply",
            "rebase-merge",
            "sequencer",
            "BISECT_LOG",
            "index.lock",
        ]
        .iter()
        .any(|f| admin.join(f).exists())
        {
            return Ok(false);
        }
        let status = git(
            &self.root,
            "worktree.status",
            RETAIN,
            &[
                "status",
                "--porcelain=v1",
                "--ignored=matching",
                "--untracked-files=normal",
                "--ignore-submodules=none",
            ],
        )?;
        if !status.is_empty() {
            return Ok(false);
        }
        // status can hide changes to assume-unchanged and skip-worktree files.
        let index = git(&self.root, "worktree.index", RETAIN, &["ls-files", "-v"])?;
        Ok(index.lines().all(|entry| entry.starts_with("H ")))
    }
    fn remove(&self) -> Result<()> {
        if !self.clean()? || base_commit(&self.root, CURRENT)? != self.commit {
            return Err(Failure::new(
                "worktree.changed",
                RETAIN,
                "checkout changed before removal",
            ));
        }
        git(
            &self.common,
            "worktree.remove",
            RETAIN,
            &["worktree", "remove", "--", path(&self.root)?],
        )?;
        if let Some(parent) = self.root.parent() {
            let _ = fs::remove_dir(parent);
        }
        Ok(())
    }
}

impl SessionHook for Worktree {
    fn id(&self) -> &'static str {
        ID
    }
    fn remember(&self, project: Option<&Path>, value: &str) -> String {
        if value == LOCAL {
            return LOCAL.into();
        }
        project
            .and_then(default_base)
            .unwrap_or_else(|| CURRENT.into())
    }

    fn prepare(&self, folder: &Path, value: Option<&str>) -> Result<Option<Binding>> {
        let Some(base) = value.filter(|v| *v != LOCAL) else {
            return Ok(None);
        };
        let source = PathBuf::from(git(
            folder,
            "worktree.repository",
            "Choose a Git project with a commit or use Local.",
            &["rev-parse", "--show-toplevel"],
        )?);
        let common = PathBuf::from(git(
            folder,
            "worktree.common",
            CREATE,
            &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        )?);
        let commit = base_commit(folder, base)?;
        let io = |site: &'static str, operation: &'static str, dir: &Path| {
            let path = dir.to_path_buf();
            move |e: std::io::Error| {
                Failure::new(site, CREATE, format!("{operation} {}: {e}", path.display()))
            }
        };
        let relative = folder
            .canonicalize()
            .map_err(io("worktree.source", "Resolve project folder", folder))?
            .strip_prefix(&source)
            .map_err(|e| Failure::new("worktree.subfolder", CREATE, e))?
            .to_owned();
        fs::create_dir_all(&self.root).map_err(io(
            "worktree.directory",
            "Create worktree root",
            &self.root,
        ))?;
        let root = self.root.canonicalize().map_err(io(
            "worktree.root",
            "Resolve worktree root",
            &self.root,
        ))?;
        let parent = tempfile::Builder::new()
            .prefix("chat-")
            .rand_bytes(12)
            .tempdir_in(&root)
            .map_err(io("worktree.allocate", "Allocate chat directory in", &root))?
            .keep();
        let checkout = Checkout {
            key: path(parent.file_name().unwrap().as_ref())?.to_owned(),
            root: parent.join(source.file_name().unwrap_or("project".as_ref())),
            common,
            commit,
        };
        let data = checkout.encode()?;
        if let Err(e) = checkout.add(CREATE) {
            let _ = fs::remove_dir(parent);
            return Err(e);
        }
        let mut folder = checkout.root.clone();
        if !relative.as_os_str().is_empty() {
            folder.push(relative);
        }
        if checkout.verify(&folder).is_err() {
            checkout.remove()?;
            return Err(Failure::new(
                "worktree.subfolder",
                "This folder isn’t on that branch. Choose another branch or the project root.",
                "selected subdirectory missing or symlinked",
            ));
        }
        Ok(Some(Binding {
            plugin: ID.into(),
            folder,
            data,
            retained: false,
        }))
    }

    fn verify(&self, b: &Binding) -> Result<()> {
        Checkout::read(b)?.verify(&b.folder).map(|_| ())
    }
    fn rollback(&self, b: &Binding) -> Result<()> {
        Checkout::read(b)?.remove()
    }
    fn archive(&self, b: &mut Binding) -> Result<Option<PathBuf>> {
        let mut checkout = Checkout::read(b)?;
        b.retained = !checkout.clean()?;
        if !b.retained {
            checkout.commit = base_commit(&checkout.root, CURRENT)?;
            let pin = format!("refs/char/archives/{}/{}", checkout.key, checkout.commit);
            git(
                &checkout.root,
                "worktree.pin",
                ARCHIVE,
                &["update-ref", "--no-deref", &pin, &checkout.commit],
            )?;
            b.data = checkout.encode()?;
            return Ok(Some(checkout.root));
        }
        Ok(None)
    }
    fn cleanup(&self, b: &Binding) -> Result<()> {
        Checkout::read(b)?.remove()
    }
    fn restore(&self, b: &Binding) -> Result<()> {
        let checkout = Checkout::read(b)?;
        if !b.retained && !checkout.root.exists() {
            let parent = checkout.root.parent().ok_or_else(|| {
                Failure::new("worktree.parent", RESTORE, "missing worktree parent")
            })?;
            fs::create_dir_all(parent).map_err(|e| Failure::new("worktree.restore", RESTORE, e))?;
            if parent.canonicalize().ok().as_deref() != Some(parent) {
                return Err(Failure::new(
                    "worktree.restore",
                    RESTORE,
                    "worktree parent redirected",
                ));
            }
            checkout.add(RESTORE)?;
        }
        self.verify(b)
    }
}
