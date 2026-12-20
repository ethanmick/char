//! Trusted, in-process plugins. The runtime controls order, persistence and
//! dispatch. A plugin sees directories and its own options, never the prompt.
use super::*;
use char_api::Binding;
use std::path::Path;

pub trait SessionHook: Send {
    fn id(&self) -> &'static str;
    fn order(&self) -> i32 {
        0
    }
    fn remember(&self, _project: Option<&Path>, value: &str) -> String {
        value.to_owned()
    }
    fn prepare(&self, folder: &Path, value: Option<&str>) -> Result<Option<Binding>>;
    fn rollback(&self, _binding: &Binding) -> Result<()> {
        Ok(())
    }
    fn verify(&self, _binding: &Binding) -> Result<()> {
        Ok(())
    }
    /// Save recovery information first. Cleanup may only run after SQLite commits.
    /// Return the directory that would be removed so the runtime can protect other chats.
    fn archive(&self, _binding: &mut Binding) -> Result<Option<std::path::PathBuf>> {
        Ok(None)
    }
    fn cleanup(&self, _binding: &Binding) -> Result<()> {
        Ok(())
    }
    fn restore(&self, binding: &Binding) -> Result<()> {
        self.verify(binding)
    }
}

impl<S: Storage> Runtime<S> {
    pub fn register_hook(&mut self, hook: impl SessionHook + 'static) -> Result<()> {
        if self.hooks.iter().any(|h| h.id() == hook.id()) {
            return Err(invalid("duplicate session hook"));
        }
        self.hooks.push(Box::new(hook));
        self.hooks.sort_by_key(|h| h.order());
        Ok(())
    }

    fn hook(&self, id: &str) -> Result<&dyn SessionHook> {
        self.hooks
            .iter()
            .find(|h| h.id() == id)
            .map(Box::as_ref)
            .ok_or_else(|| {
                Failure::new(
                    "session.plugin",
                    "A session plugin is unavailable. Restore it before continuing.",
                    id,
                )
            })
    }

    pub(super) fn configure(
        &mut self,
        session: &mut Session,
        plugin: String,
        value: String,
    ) -> Result<i64> {
        if session.setup.started {
            return Err(Failure::new(
                "session.configure",
                "Start a new chat to change the workspace.",
                "first input already accepted",
            ));
        }
        if plugin == "char.harness" {
            self.harness(&value)?;
            return self
                .store
                .write(session.id, session.activity, Write::Harness(&value));
        }
        let choice = self.hook(&plugin)?.remember(session.project(), &value);
        session.setup.options.insert(plugin.clone(), value);
        self.store.write(
            session.id,
            session.activity,
            Write::Setup(&session.setup, Some((&plugin, &choice))),
        )
    }

    pub(super) fn set_archived(
        &mut self,
        session: &mut Session,
        archived: bool,
    ) -> Result<(i64, Change)> {
        if session.setup.archived == archived {
            return Err(if archived {
                Failure::new(
                    "session.archive.already",
                    "This chat is already archived. Use /restore to continue.",
                    "archive requested for an archived chat",
                )
            } else {
                Failure::new(
                    "session.restore.active",
                    "This chat is already active.",
                    "restore requested for an active chat",
                )
            });
        }
        if self.runs.contains_key(&session.id) {
            return Err(Failure::new(
                "session.archive",
                "Wait for the reply to finish or stop it first.",
                "archive requested while a reply is running",
            ));
        }
        let setup = &mut session.setup;
        if archived {
            for b in setup.bindings.iter_mut().rev() {
                if let Some(root) = self.hook(&b.plugin)?.archive(b)? {
                    b.retained = self.store.sessions()?.iter().any(|other| {
                        other.id != session.id
                            && [other.project(), other.workspace.as_deref()]
                                .into_iter()
                                .flatten()
                                .any(|path| path.starts_with(&root))
                    });
                }
            }
        } else {
            for b in &setup.bindings {
                self.hook(&b.plugin)?.restore(b)?;
            }
        }
        setup.archived = archived;
        let revision = self
            .store
            .write(session.id, session.activity, Write::Setup(setup, None))?;
        if archived {
            for b in setup.bindings.iter().rev() {
                if !b.retained
                    && let Err(error) = self.hook(&b.plugin)?.cleanup(b)
                {
                    // Archive already committed. The caller must refresh the session even on error.
                    return Ok((revision, Change::CleanupFailed(error)));
                }
            }
        }
        Ok((revision, Change::SetupChanged))
    }

    fn prepare_session(&self, session: &mut Session) -> Result<()> {
        let setup = &mut session.setup;
        if setup.started {
            for b in &setup.bindings {
                self.hook(&b.plugin)?.verify(b)?;
            }
            return Ok(());
        }
        for key in setup.options.keys() {
            self.hook(key)?;
        }
        for hook in &self.hooks {
            let value = setup.options.get(hook.id()).map(String::as_str);
            let Some(folder) = session.workspace.as_deref() else {
                if value.is_some() {
                    return Err(invalid("session has no folder"));
                }
                continue;
            };
            if let Some(binding) = hook.prepare(folder, value)? {
                setup.origin.get_or_insert_with(|| folder.to_owned());
                session.workspace = Some(binding.folder.clone());
                setup.bindings.push(binding);
            }
        }
        setup.started = true;
        Ok(())
    }

    /// Prepare the checkout and harness before publishing a session. The first
    /// message, receipt, binding and session are committed together. No project
    /// preference is changed and failed setup cannot leave an empty chat.
    pub fn start_once(
        &mut self,
        operation: OperationId,
        harness: &str,
        folder: &Path,
        option: (&str, &str),
        text: String,
    ) -> Result<SessionId> {
        let path = folder
            .to_str()
            .ok_or_else(|| invalid("workspace encoding"))?;
        let receipt = Receipt::new(
            operation,
            &["start", harness, path, option.0, option.1, &text],
        );
        if let Some((id, _)) = self.store.lookup(&receipt)? {
            return Ok(id);
        }
        nonempty(&text)?;
        self.harness(harness)?;
        let mut session = self.store.plan(harness, "New chat", folder)?;
        let id = session.id;
        session
            .setup
            .options
            .insert(option.0.into(), option.1.into());
        self.begin(session, &Input::Message(text), None, Some(&receipt), true)?;
        Ok(id)
    }

    pub(super) fn begin(
        &mut self,
        mut session: Session,
        input: &Input,
        archive: Option<Archive>,
        receipt: Option<&Receipt>,
        create: bool,
    ) -> Result<i64> {
        let fresh = !session.setup.started;
        let result = (|| {
            self.prepare_session(&mut session)?;
            let mut run = self
                .harness(&session.harness)?
                .prepare(&session, input, archive)?;
            if session.activity == Activity::Interrupted {
                run.recover(&self.store, session.id)?;
            }
            let rev = self.store.write(
                session.id,
                Activity::Running,
                Write::Begin {
                    input,
                    setup: &session.setup,
                    receipt,
                    create: create.then_some(&session),
                },
            )?;
            self.runs.insert(session.id, run);
            Ok(rev)
        })();
        if fresh && result.is_err() {
            let mut failure = None;
            for binding in session.setup.bindings.iter().rev() {
                if let Err(error) = self.hook(&binding.plugin)?.rollback(binding) {
                    failure.get_or_insert(error);
                }
            }
            if let Some(error) = failure {
                return Err(error);
            }
        }
        result
    }
}
