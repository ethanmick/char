//! Native composer popover. Folder paths and browsing stay on the client side
//! of the view boundary, including when the sidebar is hidden or replaced.
use super::*;
use crate::shared::*;
use char_api::client::RuntimeId;
use char_chat::Host;
use rune::{Align, Color, El, ScrollSpec, Side, TextStyle, col, el, icon, row, text_input};
use rune_kit_core::glyphs as g;
use std::path::PathBuf;

pub(super) enum Picker {
    Runtimes,
    Folders(RuntimeId),
    Browse {
        runtime: RuntimeId,
        path: Box<TextEdit>,
        error: Option<Failure>,
        details: bool,
    },
}

impl Window {
    pub(super) fn close_picker(&mut self) {
        self.picker = None;
        self.folder_clicked = false;
        self.picker_rect.set(None);
        self.choice_error = None;
        self.chat.close_browser();
    }

    fn show_folders(&mut self, runtime: RuntimeId, tx: &mut Tx) {
        // Changing pages preserves the trigger, even if it is temporarily hidden.
        self.chat.close_browser();
        self.picker = Some(Picker::Folders(runtime));
        tx.instant();
    }

    pub(super) fn dismiss_picker(&mut self, tx: &mut Tx) {
        self.close_picker();
        self.focus_composer(tx);
        tx.instant();
    }

    pub(super) fn folder(&mut self, tx: &mut Tx) {
        if self.picker.is_some() {
            self.dismiss_picker(tx);
            return;
        }
        // Retrying via the popover replaces the previous New chat busy notice.
        if self
            .chat
            .global
            .as_ref()
            .is_some_and(|e| e.site == "chat.open.busy")
        {
            self.chat.global = None;
            self.details = false;
        }
        self.drawer = false;
        self.find_on_open = false;
        // Dismissal explicitly restores focus. Do not let Rune retain a
        // previous action as the return target after a successful choice.
        tx.blur();
        self.picker = Some(match self.chat.host().filter(|h| h.online) {
            Some(h) => Picker::Folders(h.id),
            None => Picker::Runtimes,
        });
        tx.instant();
    }

    pub(super) fn finish_folder_choice(&mut self, result: Result<()>, tx: &mut Tx) {
        match result {
            Ok(()) => {
                self.chat.global = None;
                self.close_picker();
                // The selected chat is still the previous one. Only Event::Open
                // can focus the new editor without reactivating an old action.
                tx.blur();
                tx.instant();
            }
            Err(error) if self.picker.is_some() => {
                self.choice_error = Some((error, false));
                tx.focus("back-choice", false);
            }
            Err(error) => {
                self.details = false;
                self.chat.global = Some(error);
            }
        }
    }

    pub(super) fn browse_complete(&mut self, failed: bool) {
        if let Some(Picker::Browse {
            runtime,
            path,
            error,
            details,
        }) = &mut self.picker
        {
            *details = false;
            *error = if failed {
                self.chat.global.take()
            } else {
                None
            };
            if error.is_none()
                && let Some((id, folders)) = &self.chat.browsing
                && id == runtime
            {
                **path = TextEdit::new(folders.path.display().to_string());
            }
        }
    }

    fn request_listing(&mut self, runtime: RuntimeId, requested: Option<PathBuf>) {
        let Some(Picker::Browse {
            runtime: active,
            path,
            ..
        }) = &mut self.picker
        else {
            return;
        };
        if *active != runtime {
            return;
        }
        // Keep the attempted destination available for retry even when the
        // request fails before the runtime can send a Browsed event.
        if let Some(target) = &requested
            && target.to_str() != Some(path.text.as_str())
        {
            **path = TextEdit::new(target.display().to_string());
        }
        self.chat.browse(runtime, requested);
        if !self.chat.loading_folders() {
            self.browse_complete(true);
        }
    }

    fn go(&mut self, tx: &mut Tx) {
        if let Some(Picker::Browse {
            runtime,
            path,
            error,
            details,
        }) = &mut self.picker
        {
            let requested = PathBuf::from(path.text.as_str());
            if !requested.is_absolute() {
                *details = false;
                *error = Some(Failure::new(
                    "desktop.folder.remote_path",
                    "Enter a full folder path starting with /.",
                    format!("Browse folders on runtime {runtime}: path is not absolute"),
                ));
                tx.focus("remote-path", false);
                return;
            }
            let runtime = *runtime;
            self.request_listing(runtime, Some(requested));
        }
    }
}

fn line(t: &Theme) -> El {
    el().w_full().h(1.).fill(t.line)
}

fn title(name: &str, t: &Theme) -> El {
    label(name, 13., 550., t.ink).grow(1.).min_w(0.).truncate()
}

fn list(key: String, count: usize) -> El {
    col()
        .key(key)
        .w_full()
        .h(32. * count.min(7) as f32)
        .shrink()
        .min_h(0.)
        .scroll(ScrollSpec::default())
}

impl Picker {
    pub(super) fn render(&self, w: &Window, t: &Theme, width: f32, height: f32) -> El {
        let panel = col()
            .key("folder-picker")
            .role("dialog")
            .label("Choose a folder")
            .w(308.)
            .max_h(346.)
            .padding(6.)
            .gap(4.)
            .radius(13.)
            .fill(t.raised)
            .border(1., t.line)
            .shadow(6., 22., Color::srgb(0x101010).alpha(0.18))
            .modal_tx(true, Window::dismiss_picker)
            .on_escape(Window::dismiss_picker);
        let panel = if let Some(rect) = w.picker_rect.get() {
            panel.anchored_rect_fit(rect, Side::Top, Align::Start, 6.)
        } else {
            panel.absolute((width - 308.) / 2., (height - 346.) / 2.)
        };
        if let Some((error, details)) = &w.choice_error {
            let back = t
                .button("back-choice", "Back to folder selection")
                .w_full()
                .px(6.)
                .child(icon(&g::CHEVRON_LEFT, 15.).color(t.muted))
                .child(title("Back to folders", t))
                .on_press(|w: &mut Window| {
                    w.choice_error = None;
                });
            return panel.child(back).child(
                col()
                    .key("choice-error")
                    .shrink()
                    .min_h(0.)
                    .scroll(ScrollSpec::default())
                    .child(scoped_failure(
                        Some(error),
                        *details,
                        t,
                        |w: &mut Window, _| {
                            if let Some((_, details)) = &mut w.choice_error {
                                *details = !*details;
                            }
                        },
                        None,
                        "choice",
                    )),
            );
        }
        let runtime = match self {
            Self::Runtimes => None,
            Self::Folders(id) | Self::Browse { runtime: id, .. } => {
                w.chat.hosts.iter().find(|h| h.id == *id && h.online)
            }
        };
        let Some(host) = runtime else {
            let mut rows = list("runtimes".into(), w.chat.hosts.len());
            for (i, h) in w.chat.hosts.iter().enumerate() {
                let id = h.id;
                let mut entry = t
                    .button(format!("runtime-{i}"), &h.name)
                    .px(9.)
                    .w_full()
                    .child(
                        label(&h.name, 13., 460., t.ink)
                            .truncate()
                            .grow(1.)
                            .min_w(0.),
                    );
                if h.online {
                    entry = entry
                        .child(icon(&g::CHEVRON_RIGHT, 15.).color(t.muted))
                        .on_press(move |w: &mut Window, tx: &mut Tx| w.show_folders(id, tx));
                } else if w.chat.stopped_owner(id) {
                    entry = entry
                        .child(label("Stopped · Details", 12., 500., t.accent))
                        .on_press(move |w: &mut Window, tx: &mut Tx| {
                            w.close_picker();
                            renderer::dispatch(
                                w,
                                tx,
                                char_ui_runtime::Command::Details,
                                &id.to_string(),
                            );
                        });
                } else if h.error.is_some() {
                    entry = entry
                        .label(format!("Reconnect to {}", h.name))
                        .child(label("Offline · Retry", 12., 500., t.accent))
                        .on_press(move |w: &mut Window| w.chat.retry(id));
                } else {
                    entry = entry
                        .focusable(false)
                        .child(label("Connecting…", 12., 460., t.muted));
                }
                rows = rows.child(entry);
            }
            return panel
                .child(
                    row()
                        .center_y()
                        .px(9.)
                        .h(32.)
                        .child(title("Choose a runtime", t)),
                )
                .child(line(t))
                .child(rows);
        };
        match self {
            Self::Browse {
                path,
                error,
                details,
                ..
            } => Self::browser(panel, w, t, host, path, error.as_ref(), *details),
            _ => Self::folders(panel, w, t, host),
        }
    }

    fn folders(panel: El, w: &Window, t: &Theme, host: &Host) -> El {
        let id = host.id;
        let header = if w.chat.hosts.len() > 1 {
            t.button(
                "switch-runtime",
                format!("Change runtime, currently {}", host.name),
            )
            .w_full()
            .px(9.)
            .child(title(&host.name, t))
            .child(icon(&g::CHEVRON_DOWN, 15.).color(t.muted))
            .on_press(|w: &mut Window, tx: &mut Tx| {
                w.picker = Some(Self::Runtimes);
                tx.instant();
            })
        } else {
            row().center_y().px(9.).h(32.).child(title(&host.name, t))
        };
        let mut panel = panel.child(header).child(line(t));
        if !host.workspaces.is_empty() {
            let mut rows = list(format!("folders-{id}"), host.workspaces.len());
            for (i, ws) in host.workspaces.iter().enumerate() {
                let target = ws.id;
                let name = host.workspace_name(&ws.path);
                let current =
                    w.chat.selected.is_some_and(|s| s.runtime == id) && ws.path == w.chat.folder;
                let mut entry = t
                    .button(
                        format!("workspace-{i}"),
                        format!("New chat in {name} on {}", host.name),
                    )
                    .help(ws.path.display().to_string())
                    .w_full()
                    .px(9.)
                    .child(icon(&g::FOLDER, 16.).color(t.muted))
                    .child(label(name, 13., 460., t.ink).grow(1.).min_w(0.).truncate())
                    .on_press(move |w: &mut Window, tx: &mut Tx| {
                        let result = w.chat.try_create(target);
                        w.finish_folder_choice(result, tx);
                    });
                if current {
                    entry = entry.child(icon(&g::CHECK, 16.).color(t.ink));
                }
                rows = rows.child(entry);
            }
            panel = panel.child(rows).child(line(t).key("browse-divider"));
        }
        panel.child(
            t.button("browse", format!("Browse folders on {}", host.name))
                .px(9.)
                .w_full()
                .child(icon(&g::PLUS, 16.).color(t.muted))
                .child(label("Browse folders…", 13., 480., t.ink).grow(1.))
                .on_press(move |w: &mut Window, tx: &mut Tx| {
                    if w.chat.is_local(id) {
                        w.local_folder(id, tx);
                    } else {
                        w.picker = Some(Self::Browse {
                            runtime: id,
                            path: Box::default(),
                            error: None,
                            details: false,
                        });
                        w.request_listing(id, None);
                        tx.instant();
                    }
                }),
        )
    }

    fn browser(
        panel: El,
        w: &Window,
        t: &Theme,
        host: &Host,
        path: &TextEdit,
        error: Option<&Failure>,
        details: bool,
    ) -> El {
        let id = host.id;
        let back = t
            .button("back-folders", "Back to saved folders")
            .px(6.)
            .w_full()
            .child(icon(&g::CHEVRON_LEFT, 15.).color(t.muted))
            .child(title(&host.name, t))
            .on_press(move |w: &mut Window, tx: &mut Tx| w.show_folders(id, tx));
        let field = text_input(path, TextStyle::new(13., 420.))
            .single_line()
            .key("remote-path")
            .label("Absolute folder path")
            .help(path.text.to_string())
            .color(t.ink)
            .placeholder("/path/to/folder", t.muted)
            .grow(1.)
            .min_w(0.)
            .on_edit_opt(|w: &mut Window| match &mut w.picker {
                Some(Self::Browse { path, .. }) => Some(path.as_mut()),
                _ => None,
            })
            .on_input_change(|w: &mut Window, _| {
                if let Some(Self::Browse { error, details, .. }) = &mut w.picker {
                    *error = None;
                    *details = false;
                    // A slow listing must not replace a path the user has begun typing.
                    if w.chat.loading_folders() {
                        w.chat.close_browser();
                    }
                }
            })
            .on_submit(Window::go);
        // Header, path and action plus five or seven full rows.
        let compact = f32::from_bits(w.dimensions.get().1) <= 520.;
        let mut panel = panel
            .h(if compact { 280. } else { 344. })
            .child(back)
            .child(
                row()
                    .center_y()
                    .px(9.)
                    .h(32.)
                    .radius(8.)
                    .fill(t.rail)
                    .border(1., t.line)
                    .child(field),
            );
        if w.chat.loading_folders() {
            return panel.child(col().grow(1.).center().child(label(
                "Loading folders…",
                13.,
                460.,
                t.muted,
            )));
        }
        if error.is_some() {
            panel = panel.child(
                col()
                    .grow(1.)
                    .min_h(0.)
                    .scroll(ScrollSpec::default())
                    .child(scoped_failure(
                        error,
                        details,
                        t,
                        |w: &mut Window, _| {
                            if let Some(Self::Browse { details, .. }) = &mut w.picker {
                                *details = !*details;
                            }
                        },
                        None,
                        "folder",
                    )),
            );
        } else if let Some((runtime, folders)) = &w.chat.browsing
            && *runtime == id
            && folders.path.to_str() == Some(path.text.as_str())
        {
            let selected = folders.path.clone();
            return panel
                .child(directory_entries::<Window>(
                    runtime,
                    folders,
                    t,
                    |w, id, path| w.request_listing(id, Some(path)),
                ))
                .child(
                    t.button("choose", "Use this folder")
                        .w_full()
                        .fill(t.ink)
                        .child(label("Use this folder", 13., 540., t.paper))
                        .on_press(move |w: &mut Window, tx: &mut Tx| {
                            let result = w.chat.try_start_in(id, selected.clone());
                            w.finish_folder_choice(result, tx);
                        }),
                );
        } else {
            panel = panel.child(col().grow(1.).center().child(label(
                "Enter a full folder path starting with /",
                13.,
                460.,
                t.muted,
            )));
        }
        panel.child(
            t.button("go", "Open folder")
                .w_full()
                .fill(t.ink)
                .child(label("Open folder", 13., 540., t.paper))
                .on_press(Window::go),
        )
    }
}
