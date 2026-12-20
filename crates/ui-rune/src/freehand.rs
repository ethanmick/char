//! Native settings keep credentials out of the workspace JS projection.
use super::*;
use crate::shared::*;
use char_freehand::{Mode, PROMPT, Settings, auth};
use rune::{El, ScrollSpec, TextStyle, col, row, text_input};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

pub(super) struct Panel {
    dir: PathBuf,
    mode: Mode,
    prompt: TextEdit,
    key: TextEdit,
    email: Option<String>,
    has_key: bool,
    accounts: Vec<(String, String)>,
    busy: Option<&'static str>,
    cancel: Arc<AtomicBool>,
    error: Option<Failure>,
    details: bool,
    connected: bool,
}
impl Drop for Panel {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed)
    }
}
enum Action {
    Load,
    Login(Option<String>),
    Logout,
    Save,
    RemoveKey,
}
impl Window {
    pub(super) fn freehand_dir(&self) -> Option<PathBuf> {
        let home = std::env::var_os("CHAR_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".char")))?;
        Some(
            if self.profile == Profile::Separate {
                home.join("ember")
            } else {
                home
            }
            .join("freehand"),
        )
    }
    pub(super) fn refresh_mode(&mut self) {
        if let Some(dir) = self.freehand_dir()
            && let Ok(s) = Settings::load(&dir)
        {
            self.freehand_api = s.mode == Mode::Api;
            self.freehand_ready = auth::configured(&dir, s.mode);
        }
    }
    pub(super) fn open_settings(&mut self) {
        let Some(dir) = self.freehand_dir() else {
            return;
        };
        let settings = match Settings::load(&dir) {
            Ok(s) => s,
            Err(e) => return self.warn(e),
        };
        self.settings = Some(Panel {
            dir,
            mode: settings.mode,
            prompt: TextEdit::new(settings.prompt).with_return_inserts_newline(true),
            key: TextEdit::new("").secure(),
            email: None,
            has_key: false,
            accounts: vec![],
            cancel: Arc::default(),
            busy: None,
            error: None,
            details: false,
            connected: false,
        });
        self.account_action(Action::Load)
    }
    fn account_action(&mut self, action: Action) {
        let Some(handle) = self.handle.clone() else {
            return;
        };
        let Some(p) = &mut self.settings else { return };
        if p.busy.is_some() {
            return;
        }
        p.error = None;
        p.details = false;
        p.busy = Some(match action {
            Action::Login(_) => "Continue in your browser…",
            Action::Load => "Checking account…",
            Action::Logout => "Signing out…",
            Action::Save => "Saving…",
            Action::RemoveKey => "Removing key…",
        });
        let dir = p.dir.clone();
        let cancel = p.cancel.clone();
        let settings = Settings {
            mode: p.mode,
            prompt: p.prompt.text.to_string(),
        };
        let key = if matches!(action, Action::Save) && p.mode == Mode::Api {
            p.key.text.to_string()
        } else {
            String::new()
        };
        thread::spawn(move || {
            let run = || -> Result<_> {
                match action {
                    Action::Login(ref choice) => {
                        auth::login(&dir, &cancel, choice.as_deref())?;
                    }
                    Action::Logout => auth::sign_out(&dir)?,
                    Action::RemoveKey => auth::set_key(&dir, "")?,
                    Action::Save => {
                        if settings.mode == Mode::Api {
                            if !key.trim().is_empty() {
                                auth::set_key(&dir, &key)?
                            } else if !auth::account(&dir)?.has_key {
                                return Err(Failure::new(
                                    "freehand.settings.api",
                                    "Enter an OpenAI API key to use API credits.",
                                    "Save settings without a stored key or input",
                                ));
                            }
                        }
                        settings.save(&dir)?;
                    }
                    Action::Load => (),
                }
                auth::account(&dir)
            };
            let result = run();
            handle.update(move |w, tx| {
                let Some(panel) = &mut w.settings else { return };
                if !Arc::ptr_eq(&panel.cancel, &cancel) {
                    return;
                }
                panel.busy = None;
                match result {
                    Err(e) => panel.error = Some(e),
                    Ok(account) => {
                        panel.email = account.email;
                        panel.has_key = account.has_key;
                        panel.accounts = account.choices;
                        panel.connected = matches!(action, Action::Login(_));
                        if matches!(action, Action::Save) {
                            w.close_settings(tx)
                        }
                    }
                }
            });
        });
    }
    pub(super) fn close_settings(&mut self, tx: &mut Tx) {
        self.settings = None;
        let previous = self.freehand_api;
        self.refresh_mode();
        if (self.freehand_ready || self.freehand_api != previous)
            && self
                .chat
                .error()
                .is_some_and(|e| e.site == "freehand.setup")
        {
            self.chat.dismiss();
        }
        self.projected.set(None);
        tx.focus("input", false)
    }
}
impl Panel {
    pub(super) fn render(&self, t: &Theme, width: f32, height: f32) -> El {
        let button = |id: &'static str, name: &'static str| {
            t.button(id, name)
                .px(12.)
                .child(label(name, 13., 520., t.ink))
        };
        let plan = self.mode == Mode::ChatGPT;
        let choice = |id, name, mode| {
            button(id, name)
                .fill(if self.mode == mode { t.raised } else { t.rail })
                .on_press(move |w: &mut Window| {
                    if let Some(p) = &mut w.settings
                        && p.busy.is_none()
                    {
                        p.mode = mode;
                        p.error = None
                    }
                })
        };
        let mut provider = row().center_y().gap(8.);
        if let Some(busy) = self.busy {
            provider = provider.child(label(busy, 13., 460., t.muted))
        } else if plan {
            if let Some(email) = &self.email {
                provider = provider
                    .child(label(email, 14., 480., t.ink).grow(1.).min_w(0.))
                    .child(
                        button("manage-usage", "Manage usage").on_press(|w: &mut Window| {
                            if let Err(e) = auth::open_url("https://chatgpt.com/settings/usage")
                                && let Some(p) = &mut w.settings
                            {
                                p.error = Some(e)
                            }
                        }),
                    )
                    .child(
                        button("logout", "Sign out")
                            .on_press(|w: &mut Window| w.account_action(Action::Logout)),
                    )
            } else {
                provider = provider.child(
                    button("login", "Continue with ChatGPT")
                        .fill(t.soft)
                        .on_press(|w: &mut Window, tx: &mut Tx| {
                            let Some(p) = w.settings.as_ref() else { return };
                            if p.accounts.is_empty() {
                                w.account_action(Action::Login(None));
                            } else {
                                let mut options = p.accounts.clone();
                                options.push(("new".into(), "Use another account…".into()));
                                let cancel = p.cancel.clone();
                                tx.popup_menu(
                                    rune::PopupMenu::picker(options, ""),
                                    "login",
                                    move |w: &mut Window, picked, _| {
                                        if let Some(choice) = picked
                                            && !cancel.load(Ordering::Relaxed)
                                        {
                                            w.account_action(Action::Login(Some(
                                                choice.to_owned(),
                                            )));
                                        }
                                    },
                                );
                            }
                        }),
                )
            }
        } else {
            provider = provider.child(
                col()
                    .grow(1.)
                    .min_w(0.)
                    .padding(9.)
                    .radius(8.)
                    .fill(t.rail)
                    .child(
                        text_input(&self.key, TextStyle::new(14., 420.))
                            .w_full()
                            .key("api-key")
                            .label("OpenAI API key")
                            .color(t.ink)
                            .placeholder(
                                if self.has_key {
                                    "Key saved · Paste a new key to replace it"
                                } else {
                                    "OpenAI API key"
                                },
                                t.muted,
                            )
                            .on_edit_opt(|w: &mut Window| Some(&mut w.settings.as_mut()?.key)),
                    ),
            );
            if self.has_key {
                provider = provider.child(
                    button("remove-key", "Remove key")
                        .on_press(|w: &mut Window| w.account_action(Action::RemoveKey)),
                )
            }
        }
        let prompt_height =
            (height - 395. - if self.error.is_some() { 76. } else { 0. }).clamp(88., 390.);
        let prompt = text_input(&self.prompt, TextStyle::new(14., 420.).lh(21.))
            .w_full()
            .min_h(prompt_height - 28.)
            .key("system-prompt")
            .label("System prompt")
            .color(t.ink)
            .placeholder("No system prompt", t.muted)
            .on_edit_opt(|w: &mut Window| Some(&mut w.settings.as_mut()?.prompt));
        let mut content = col()
            .w_full()
            .gap(12.)
            .child(
                row()
                    .center_y()
                    .child(label("Freehand", 24., 590., t.ink))
                    .child(spacer())
                    .child(label("GPT-6.3 Astra · High", 14., 480., t.muted)),
            )
            .child(
                label(
                    "Bash runs with your full access, without a sandbox or approval prompts.",
                    14.,
                    420.,
                    t.muted,
                )
                .wrap_anywhere(),
            )
            .child(
                row().pt(8.).child(
                    row()
                        .padding(3.)
                        .gap(2.)
                        .radius(10.)
                        .fill(t.rail)
                        .child(choice("plan", "ChatGPT plan", Mode::ChatGPT))
                        .child(choice("api", "API credits", Mode::Api)),
                ),
            )
            .child(provider);
        if self.connected && plan {
            content = content.child(label(
                "Connected. Save to use your ChatGPT plan.",
                13.,
                480.,
                t.ink,
            ))
        }
        if self.error.is_some() {
            content = content.child(failure_notice(
                self.error.as_ref(),
                self.details,
                t,
                |w: &mut Window, _| {
                    if let Some(p) = &mut w.settings {
                        p.details = !p.details
                    }
                },
                None,
            ))
        }
        content=content.child(row().center_y().child(label("System prompt",15.,550.,t.ink)).child(spacer())
                .child(button("reset-prompt","Restore default").on_press(|w:&mut Window|{
                    if let Some(p)=&mut w.settings{p.prompt=TextEdit::new(PROMPT.trim()).with_return_inserts_newline(true)}
                })))
            .child(col().key("prompt-scroll").padding(14.).radius(12.).fill(t.rail).h(prompt_height).scroll(ScrollSpec::default()).child(prompt).on_press(|_:&mut Window,tx:&mut Tx|tx.focus("system-prompt",false)))
            .child(label("Use {transcript_path} for the editable context file. Changes apply on the next turn.",13.,420.,t.muted).wrap_anywhere());
        let width = (width - 64.).min(648.);
        col()
            .w_full()
            .h_full()
            .fill(t.paper)
            .center()
            .child(row().w_full().h(52.).window_drag())
            .child(
                col()
                    .w(width)
                    .grow(1.)
                    .min_h(0.)
                    .key("settings-body")
                    .scroll(ScrollSpec::default())
                    .child(content),
            )
            .child(
                row()
                    .w(width)
                    .py(18.)
                    .center_y()
                    .gap(8.)
                    .child(spacer())
                    .child(button("cancel-settings", "Cancel").on_press(Window::close_settings))
                    .child(
                        t.button("save-settings", "Save")
                            .px(20.)
                            .fill(if self.busy.is_none() { t.ink } else { t.muted })
                            .child(label("Save", 13., 550., t.paper))
                            .on_press(|w: &mut Window| w.account_action(Action::Save)),
                    ),
            )
    }
}
