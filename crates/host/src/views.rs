//! Only installed plugin entry points can be served. Never resolve a path from a request.
use super::worktree;
use char_api::client::*;
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

struct Entry {
    path: Option<PathBuf>,
    bundled: &'static str,
    view: ViewBundle,
}

impl Entry {
    fn read(&self) -> Option<String> {
        let Some(path) = self.path.as_ref() else {
            return Some(self.bundled.into());
        };
        match fs::symlink_metadata(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(self.bundled.into()),
            Ok(m) if m.is_file() && m.len() <= MAX_VIEW_BYTES as u64 => {
                let mut source = String::new();
                fs::File::open(path)
                    .ok()?
                    .take(MAX_VIEW_BYTES as u64 + 1)
                    .read_to_string(&mut source)
                    .ok()?;
                (source.len() <= MAX_VIEW_BYTES).then_some(source)
            }
            _ => None,
        }
    }
}

pub(super) struct Registry(Vec<Entry>);
impl Registry {
    pub fn new(dir: Option<&Path>) -> Self {
        let bundled = worktree::IPHONE;
        let mut result = Self(vec![Entry {
            path: dir.map(|p| p.join("Worktree.ios.tsx")),
            bundled,
            view: ViewBundle {
                spec: ViewSpec {
                    plugin: worktree::ID.into(),
                    platform: "ios".into(),
                    slot: "composer.setup".into(),
                    sdk: 1,
                    digest: view_digest(bundled),
                },
                source: Some(bundled.into()),
            },
        }]);
        result.refresh();
        result
    }
    pub fn catalog(&self) -> Vec<ViewSpec> {
        self.0.iter().map(|e| e.view.spec.clone()).collect()
    }
    pub fn bundles(&self, platform: &str, sdk: u16, known: &[String]) -> Vec<ViewBundle> {
        self.0
            .iter()
            .filter(|e| e.view.spec.platform == platform && e.view.spec.sdk == sdk)
            .map(|e| ViewBundle {
                spec: e.view.spec.clone(),
                source: if known.contains(&e.view.spec.digest) {
                    None
                } else {
                    e.view.source.clone()
                },
            })
            .collect()
    }
    pub fn refresh(&mut self) -> bool {
        let mut changed = false;
        for entry in &mut self.0 {
            if let Some(source) = entry.read()
                && entry.view.source.as_ref() != Some(&source)
            {
                entry.view.spec.digest = view_digest(&source);
                entry.view.source = Some(source);
                changed = true;
            }
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cache_and_compatibility_are_explicit() {
        let views = Registry::new(None);
        let catalog = views.catalog();
        let spec = &catalog[0];
        assert!(views.bundles("desktop", 1, &[]).is_empty());
        assert!(views.bundles("ios", 2, &[]).is_empty());
        let full = views.bundles("ios", 1, &[]);
        assert_eq!(full[0].source.as_deref(), Some(worktree::IPHONE));
        let cached = views.bundles("ios", 1, std::slice::from_ref(&spec.digest));
        assert!(cached[0].source.is_none());
        assert_eq!(&cached[0].spec, spec);
    }
}
