//! Trusted local desktop contributions. Only the supervisor reads the profile.
//! Worker bundles contain one placement's sources and no filesystem handles.
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{Read, Write},
    path::{Component, Path, PathBuf},
};

type Result<T> = std::result::Result<T, &'static str>;
const SOURCE_LIMIT: u64 = 512 * 1024;
const STORE_LIMIT: u64 = 1024 * 1024;

pub(super) fn read(path: &Path, limit: u64) -> Result<Option<String>> {
    let meta = match path.symlink_metadata() {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("inspect UI file: inaccessible path"),
    };
    if !meta.is_file() || meta.len() > limit {
        return Err("read UI file: expected a regular file within the size limit");
    }
    let mut text = String::new();
    fs::File::open(path)
        .and_then(|f| f.take(limit + 1).read_to_string(&mut text))
        .map_err(|_| "read UI file: inaccessible or invalid UTF-8")?;
    if text.len() as u64 > limit {
        return Err("read UI file: size limit exceeded");
    }
    Ok(Some(text))
}

fn object(path: &Path, limit: u64) -> Result<Value> {
    match read(path, limit)? {
        Some(text) => serde_json::from_str::<Value>(&text)
            .ok()
            .filter(Value::is_object)
            .ok_or("parse UI configuration: expected a JSON object"),
        None => Ok(json!({})),
    }
}

fn local_id(s: &str) -> bool {
    s.split('.').all(|segment| {
        !segment.is_empty()
            && segment
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    })
}

fn disabled(profile: &Value, id: &str) -> bool {
    profile["disabled"]
        .as_array()
        .is_some_and(|v| v.iter().any(|v| v == id))
}

struct Package {
    dir: PathBuf,
    manifest: Value,
}

fn packages(root: &Path, profile: &Value) -> Result<BTreeMap<String, Package>> {
    let mut out = BTreeMap::new();
    let dir = root.join("plugins");
    let Ok(meta) = dir.symlink_metadata() else {
        return Ok(out);
    };
    if !meta.is_dir() {
        return Err("load UI plugins: expected a directory");
    }
    for entry in dir
        .read_dir()
        .map_err(|_| "list UI plugins: inaccessible directory")?
    {
        let item = entry.map_err(|_| "read UI plugin: inaccessible directory")?;
        if !item.file_type().is_ok_and(|m| m.is_dir()) {
            continue;
        }
        let dir = item.path();
        let path = dir.join("plugin.json");
        if !path.try_exists().unwrap_or(true) {
            continue;
        }
        let manifest = object(&path, 65536)?;
        let id = manifest["id"]
            .as_str()
            .filter(|s| local_id(s) && s.contains('.') && !s.starts_with("local."))
            .ok_or("load UI plugin: invalid or reserved package ID")?
            .to_string();
        if disabled(profile, &id) {
            continue;
        }
        if manifest["sdk"] != 1 {
            return Err("load UI plugin: expected SDK version 1");
        }
        if out.insert(id, Package { dir, manifest }).is_some() {
            return Err("load UI plugin: duplicate package ID");
        }
        if out.len() > 128 {
            return Err("load UI plugins: package limit exceeded");
        }
    }
    Ok(out)
}

// Resolve paths only within the declaring package. Include only reachable
// modules so changing Composer.tsx cannot invalidate a Header.tsx mount.
fn module_path(parent: &Path, path: &str) -> Result<PathBuf> {
    let mut relative = parent.to_owned();
    for part in Path::new(path).components() {
        match part {
            Component::Normal(segment) => relative.push(segment),
            Component::CurDir => {}
            Component::ParentDir if relative.pop() => {}
            _ => return Err("resolve UI import: path outside package"),
        }
    }
    Ok(relative)
}

fn collect(
    root: &Path,
    path: &Path,
    files: &mut BTreeMap<String, String>,
    depth: usize,
    candidate: Option<&str>,
) -> Result<()> {
    if depth > 32 || files.len() > 128 {
        return Err("load UI modules: dependency limit exceeded");
    }
    for ancestor in path
        .ancestors()
        .skip(1)
        .filter(|p| !p.as_os_str().is_empty())
    {
        if !root
            .join(ancestor)
            .symlink_metadata()
            .is_ok_and(|m| m.is_dir())
        {
            return Err("resolve UI import: invalid module directory");
        }
    }
    let mut names = vec![path.to_owned()];
    if path.extension().is_none() {
        names = ["tsx", "ts", "jsx", "js"]
            .iter()
            .map(|ext| path.with_extension(ext))
            .collect();
    }
    for name in names {
        let key = name.to_str().ok_or("resolve UI import: invalid filename")?;
        if !matches!(
            name.extension().and_then(|s| s.to_str()),
            Some("tsx" | "ts" | "jsx" | "js")
        ) {
            continue;
        }
        if files.contains_key(key) {
            return Ok(());
        }
        let Some(source) = (match candidate {
            Some(source) => Some(source.to_owned()),
            None => read(&root.join(&name), SOURCE_LIMIT)?,
        }) else {
            continue;
        };
        // A conservative scan for literal relative import specifiers. Sucrase
        // resolves the actual imports against these exact filenames in JS.
        let mut imports = BTreeSet::new();
        for (start, quote) in source.match_indices(['\'', '"']) {
            let tail = &source[start + 1..];
            if !tail.starts_with("./") && !tail.starts_with("../") {
                continue;
            }
            if let Some((target, _)) = tail.split_once(quote)
                && target.len() < 512
                && !target.contains(['\n', '\r'])
                && ["from", "import", "require("]
                    .iter()
                    .any(|prefix| source[..start].trim_end().ends_with(prefix))
            {
                imports.insert(module_path(name.parent().unwrap(), target)?);
            }
        }
        files.insert(key.to_owned(), source);
        if files.values().map(String::len).sum::<usize>() > 2 * 1024 * 1024 {
            return Err("load UI modules: package exceeds 2 MiB");
        }
        for dep in imports {
            collect(root, &dep, files, depth + 1, None)?;
        }
        return Ok(());
    }
    Err("resolve UI import: missing JS or TS module")
}

// Profile edits invalidate only roots that can see the changed placement.
// The complete profile remains on disk, including absent plugin IDs.
fn scoped_profile(profile: &Value, region: &str, plugins: &[Value]) -> Value {
    let builtin: &[&str] = match region {
        "Composer" => &["harness", "separator", "folder", "send", "stop"],
        "Header" => &["archive"],
        _ => &[],
    };
    let mut ids = BTreeSet::new();
    let mut commands = BTreeSet::new();
    for plugin in plugins {
        let owner = plugin["id"].as_str().unwrap();
        for entry in plugin["commands"].as_array().into_iter().flatten() {
            if let Some(id) = entry["id"].as_str() {
                commands.insert(format!("{owner}#{id}"));
            }
        }
        for entry in plugin["contributes"].as_array().into_iter().flatten() {
            if let Some(id) = entry["id"].as_str() {
                ids.insert(format!("{owner}#{id}"));
            }
        }
    }
    let visible = |value: &Value| {
        value.as_str().is_some_and(|id| {
            ids.contains(id)
                || id.strip_prefix("local.chat#").is_some_and(|name| {
                    let prefix = name.split('.').next().unwrap_or_default();
                    builtin.contains(&name)
                        || prefix.eq_ignore_ascii_case(region)
                        || region == "Composer" && matches!(prefix, "session" | "worktree")
                })
        })
    };
    let mut result = json!({});
    for key in ["hide", "disabled", "place"] {
        if let Some(entries) = profile[key].as_array() {
            let values: Vec<_> = entries
                .iter()
                .filter(|value| match key {
                    "place" => visible(&value["id"]),
                    "disabled" => {
                        visible(value) || value.as_str().is_some_and(|id| commands.contains(id))
                    }
                    _ => visible(value),
                })
                .collect();
            if !values.is_empty() {
                result[key] = json!(values);
            }
        }
    }
    if let Some(roles) = profile["replace"].as_object() {
        for (name, id) in roles {
            if visible(id) {
                result["replace"][name] = id.clone();
            }
        }
    }
    result
}

fn bundled_composer() -> [Value; 2] {
    let worktree = json!({"id":"local.worktree","contributes":[
        {"id":"setup","region":"Composer","slot":"composer.setup","entry":"Desktop.tsx"}
    ], "modules":{"Desktop.tsx":include_str!("../../../plugins/session/worktree/ui/Desktop.tsx")}});
    let mut freehand: Value = serde_json::from_str(include_str!(
        "../../../plugins/harnesses/freehand/ui/plugin.json"
    ))
    .expect("valid bundled Freehand UI manifest");
    freehand["modules"] = json!({
        "Settings.tsx": include_str!("../../../plugins/harnesses/freehand/ui/Settings.tsx"),
        "Menu.tsx": include_str!("../../../plugins/harnesses/freehand/ui/Menu.tsx"),
    });
    [worktree, freehand]
}

pub fn load(path: Option<&Path>, region: &str, default: &str) -> Result<String> {
    bundle(path, region, default, None, None)
}

// Preview uses the same dependency resolution without publishing the candidate.
pub(super) fn bundle(
    path: Option<&Path>,
    region: &str,
    default: &str,
    candidate: Option<&str>,
    settings: Option<&Value>,
) -> Result<String> {
    let root = path.and_then(Path::parent);
    let profile = match (settings, root) {
        (Some(value), _) => value.clone(),
        (_, Some(root)) => profile(root)?,
        _ => json!({}),
    };
    let mut modules = BTreeMap::new();
    let mut plugins = Vec::new();
    let mut keys = Vec::new();
    let entry = format!("{region}.tsx");
    if let (Some(root), Some(path)) = (root, path)
        && (candidate.is_some() || path.try_exists().unwrap_or(true))
    {
        collect(root, Path::new(&entry), &mut modules, 0, candidate)?;
    } else {
        modules.insert(entry.clone(), default.to_owned());
    }
    if region == "Composer" {
        plugins.extend(
            bundled_composer()
                .into_iter()
                .filter(|plugin| !disabled(&profile, plugin["id"].as_str().unwrap())),
        );
    }
    if let Some(root) = root {
        let packages = packages(root, &profile)?;
        if super::workspace_root(region) {
            keys = bindings(&profile, &packages)?;
        }
        for (id, package) in packages {
            let mut files = BTreeMap::new();
            let mut contributions = Vec::new();
            let mut seen = BTreeSet::new();
            for item in package.manifest["contributes"]
                .as_array()
                .into_iter()
                .flatten()
            {
                let name = item["id"]
                    .as_str()
                    .filter(|s| local_id(s))
                    .ok_or("load contribution: invalid local ID")?;
                if !seen.insert(name) {
                    return Err("load contribution: duplicate local ID");
                }
                if item["region"] != region {
                    continue;
                }
                let qualified = format!("{id}#{name}");
                let hidden = profile["hide"]
                    .as_array()
                    .is_some_and(|v| v.iter().any(|item| item == &qualified));
                if hidden || disabled(&profile, &qualified) {
                    continue;
                }
                if let Some(part) = item["part"].as_str()
                    && item["mode"] != "wrap"
                    && profile["replace"][part] != qualified
                {
                    // Inactive implementations never evaluate or displace the
                    // selected one. A missing optional package stays dormant.
                    continue;
                }
                if let Some(entry) = item["entry"].as_str() {
                    let file = module_path(Path::new(""), entry)?;
                    collect(&package.dir, &file, &mut files, 0, None)?;
                }
                contributions.push(item);
            }
            let commands = &package.manifest["commands"];
            if !contributions.is_empty() || !commands.is_null() {
                plugins.push(json!({"id":id,"contributes":contributions,"commands":commands,"modules":files}));
            }
        }
    }
    let profile = scoped_profile(&profile, region, &plugins);
    let bundle = json!({"region":region, "entry":entry, "modules":modules, "plugins":plugins,"profile":profile,"shortcuts":keys});
    let encoded = format!("\0char:{bundle}");
    if encoded.len() > 4 * 1024 * 1024 {
        return Err("load UI: combined bundle exceeds 4 MiB");
    }
    Ok(encoded)
}

pub(super) fn stamp(path: Option<&Path>) -> Option<std::time::SystemTime> {
    path?
        .parent()?
        .join("preferences.json")
        .symlink_metadata()
        .ok()?
        .modified()
        .ok()
}

pub fn preferences(path: Option<&Path>) -> Value {
    path.and_then(Path::parent)
        .and_then(|dir| object(&dir.join("preferences.json"), STORE_LIMIT).ok())
        .unwrap_or_else(|| json!({}))
}

// Independent workers may write disjoint preferences concurrently. Serialize
// read-modify-rename across processes without ever locking the renamed inode.
pub fn save(path: Option<&Path>, changes: &Value) -> Result<()> {
    let Some(root) = path.and_then(Path::parent) else {
        return Ok(());
    };
    fs::create_dir_all(root).map_err(|_| "save preferences: cannot create profile UI directory")?;
    let lock = fs::File::options()
        .create(true)
        .append(true)
        .open(root.join(".preferences.lock"))
        .map_err(|_| "save preferences: cannot open lock")?;
    lock.lock()
        .map_err(|_| "save preferences: cannot lock store")?;
    let file = root.join("preferences.json");
    let mut store = object(&file, STORE_LIMIT)?;
    for (key, value) in changes
        .as_object()
        .ok_or("save preferences: invalid action")?
    {
        if key.len() > 512 || !key.contains('#') {
            return Err("save preferences: invalid key");
        }
        if value.is_null() {
            store.as_object_mut().unwrap().remove(key);
        } else {
            store[key] = value.clone();
        }
    }
    let bytes =
        serde_json::to_vec_pretty(&store).map_err(|_| "save preferences: invalid record")?;
    if bytes.len() as u64 > STORE_LIMIT {
        return Err("save preferences: store exceeds 1 MiB");
    }
    let tmp = root.join(format!(".preferences.{}.tmp", std::process::id()));
    let mut output =
        fs::File::create_new(&tmp).map_err(|_| "save preferences: cannot create temporary file")?;
    output
        .write_all(&bytes)
        .and_then(|_| output.sync_all())
        .and_then(|_| fs::rename(&tmp, &file))
        .map_err(|_| {
            let _ = fs::remove_file(&tmp);
            "save preferences: failed atomic write"
        })
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, serde::Serialize)]
pub struct Shortcut {
    pub key: String,
    pub command: String,
    pub target: Option<String>,
}

fn bindings(profile: &Value, packages: &BTreeMap<String, Package>) -> Result<Vec<Shortcut>> {
    let mut keys = BTreeMap::new();
    let mut commands = BTreeMap::new();
    for (owner, p) in packages {
        for action in p.manifest["commands"].as_array().into_iter().flatten() {
            let id = action["id"]
                .as_str()
                .filter(|s| local_id(s))
                .ok_or("load UI commands: invalid ID")?;
            if commands.insert(format!("{owner}#{id}"), action).is_some() {
                return Err("load UI commands: duplicate ID");
            }
        }
    }
    // Package order is lexical. A personal override wins over any default.
    for (owner, source) in packages
        .iter()
        .map(|(id, p)| (Some(id), &p.manifest))
        .chain([(None, profile)])
    {
        for input in source["shortcuts"].as_array().into_iter().flatten() {
            let mut shortcut: Shortcut = serde_json::from_value(input.clone())
                .map_err(|_| "load shortcuts: expected key and command")?;
            if let Some(owner) = owner
                && !shortcut.command.contains('#')
            {
                shortcut.command = format!("{owner}#{}", shortcut.command);
            }
            if disabled(profile, &shortcut.command) {
                continue;
            }
            if let Some(alias) = commands.get(&shortcut.command) {
                let Some(command) = alias["command"].as_str() else {
                    continue;
                };
                shortcut.command = command.into();
                shortcut.target = alias["target"]
                    .as_str()
                    .map(str::to_owned)
                    .or(shortcut.target);
            }
            if let Some(command) = shortcut.command.strip_prefix("local.chat#") {
                shortcut.command = command.to_owned();
            }
            if !shortcut.command.contains('#')
                && !disabled(profile, &format!("local.chat#{}", shortcut.command))
            {
                keys.insert(shortcut.key.clone(), shortcut);
            }
        }
    }
    Ok(keys.into_values().collect())
}

pub fn shortcuts(path: Option<&Path>) -> Result<Vec<Shortcut>> {
    let Some(root) = path.and_then(Path::parent) else {
        return Ok(vec![]);
    };
    let profile = profile(root)?;
    bindings(&profile, &packages(root, &profile)?)
}

pub fn profile(root: &Path) -> Result<Value> {
    object(&root.join("profile.json"), 65536)
}

pub fn inspect(root: &Path) -> Result<Value> {
    let profile = profile(root)?;
    let packages = packages(root, &profile)?;
    let shortcuts = bindings(&profile, &packages)?;
    let manifests: Vec<_> = packages.values().map(|p| &p.manifest).collect();
    let mut placements = json!({
        "composer.leading":["local.chat#harness","local.chat#separator","local.chat#folder"],
        "composer.trailing":["local.chat#stop","local.chat#send"],
        "header.actions":["local.chat#archive"],
        "customize.prompts":["local.chat#customize.harness","local.chat#customize.group"]
    });
    for plugin in bundled_composer() {
        let owner = plugin["id"].as_str().unwrap();
        for item in plugin["contributes"].as_array().unwrap() {
            let point = item["slot"].as_str().or(item["part"].as_str()).unwrap();
            let id = item["id"].as_str().unwrap();
            let qualified = json!(format!("{owner}#{id}"));
            if let Some(group) = placements[point].as_array_mut() {
                group.push(qualified);
            } else {
                placements[point] = json!([qualified]);
            }
        }
    }
    Ok(json!({
        "sdk":1,
        "bundledPlacements":placements,
        "slots":["workspace.inspector","customize.actions","customize.tools","customize.prompts","header.actions","welcome.prompts","composer.attachments","composer.above","composer.setup",
                 "composer.leading","composer.trailing","composer.below","sidebar.actions","sidebar.footer",
                 "sidebar.session.leading","sidebar.session.trailing","sidebar.pinned","sidebar.filter","conversation.before","conversation.after",
                 "notices.before","notices.after","conversation.filter","conversation.highlights"],
        "parts":["customize.Welcome","customize.Editor","sidebar.NewChat","sidebar.SearchField",
                 "sidebar.SessionList","sidebar.Heading","sidebar.Footer","sidebar.GroupHeader","sidebar.HostRow",
                 "sidebar.SessionTitle","sidebar.groupBy",
                 "sidebar.sortBy","sidebar.parentOf","sidebar.SessionRow","sidebar.Leading","sidebar.Trailing","header.Title","welcome.Greeting",
                 "composer.Editor","composer.Toolbar","composer.Harness","worktree.Mode","worktree.Branch","worktree.Path",
                 "session.offline","session.progress","session.archived","session.stopped","session.unbound",
                 "session.unavailable","conversation.assistantMessage","conversation.userMessage",
                 "conversation.toolCall","conversation.toolGroup","conversation.messageGroup",
                 "conversation.assistantBody","conversation.steeringMessage","conversation.messageActions",
                 "conversation.statusMessage","conversation.historyLoader","conversation.workingIndicator",
                 "conversation.groupBy","conversation.rollup"],
        "profile":profile, "plugins":manifests, "shortcuts":shortcuts
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scoped_placement_changes_leave_neighbor_sources_byte_identical() {
        let profile = json!({
            "hide":["local.chat#archive"],
            "place":[{"id":"org.example.app#name","slot":"header.actions"}],
            "replace":{"header.Title":"org.example.app#title"}
        });
        let entries =
            [json!({"id":"org.example.app","contributes":[{"id":"name"},{"id":"title"}]})];
        assert_eq!(scoped_profile(&profile, "Header", &entries), profile);
        assert_eq!(scoped_profile(&profile, "Composer", &[]), json!({}));
        assert_eq!(scoped_profile(&profile, "Sidebar", &[]), json!({}));
    }

    #[test]
    fn exact_owners_override_shortcuts_and_respect_disabled_commands() {
        let packages = BTreeMap::from_iter(["org.one", "org.two"].into_iter().map(|id| {
            (
                id.to_owned(),
                Package {
                    dir: PathBuf::new(),
                    manifest: json!({
                        "commands":[{"id":"start","command":"local.chat#prompt","target":id}],
                        "shortcuts":[{"key":"Mod+J","command":"start"}]
                    }),
                },
            )
        }));
        let mut profile = json!({"shortcuts":[{"key":"Mod+J","command":"org.one#start"}]});
        let keys = bindings(&profile, &packages).unwrap();
        assert_eq!(keys.len(), 1);
        assert_eq!(keys[0].command, "prompt");
        assert_eq!(keys[0].target.as_deref(), Some("org.one"));
        profile["disabled"] = json!(["org.one#start"]);
        assert_eq!(
            bindings(&profile, &packages).unwrap()[0].target.as_deref(),
            Some("org.two")
        );
    }

    #[test]
    fn imports_are_relative_and_cannot_escape_the_package() {
        assert!(module_path(Path::new("actions"), "../../other.ts").is_err());
        assert!(module_path(Path::new(""), "/other.ts").is_err());
        assert_eq!(
            module_path(Path::new("actions"), "../shared.ts").unwrap(),
            Path::new("shared.ts")
        );
    }
}
