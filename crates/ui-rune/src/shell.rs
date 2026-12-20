//! Native shells receive a workspace lifecycle and a typed command entry
//! point. They have no access to the workspace's selected session or editor.
use crate::{
    Profile, Window,
    shared::{SEND, Theme},
};
use char_api::{
    Failure, Result,
    client::{SessionRef, Uuid},
};
use rune::{
    AnyWindowSpec, App, AppHandle, Cursor, El, TextEdit, TextStyle, WindowSpec, icon, text_input,
};
use std::{
    path::PathBuf,
    sync::{Arc, OnceLock},
};

pub enum Command {
    StartWorktree { text: String, operation: Uuid },
}

pub struct Project {
    pub profile_label: Option<&'static str>,
    pub folder: PathBuf,
    pub dispatch: Box<dyn Fn(Command) -> Result<SessionRef> + Send + Sync>,
}
pub type Target = Arc<OnceLock<Project>>;

/// The app publishes a target after connecting, including after recovery.
/// Background shells can keep working without a visible workspace window.
#[derive(Clone, Copy)]
pub struct Registration {
    pub id: &'static str,
    pub alias: &'static str,
    pub background: bool,
    pub connection_failure: fn(Profile, Failure) -> Failure,
    pub launch: fn(Workspace, Target),
}

pub const DESKTOP: Registration = Registration {
    id: "local.desktop#shell",
    alias: "desktop",
    background: false,
    connection_failure: |_, e| e,
    launch: |workspace, _| workspace.0.run(),
};

pub struct Workspace(App<Window>);

impl Workspace {
    pub fn new(app: App<Window>) -> Self {
        Self(app)
    }
    pub fn handle(&self) -> WorkspaceHandle {
        WorkspaceHandle(self.0.handle())
    }

    /// A failed tray registration must always leave a visible way back in.
    pub fn window(self, mode: WindowMode) -> AnyWindowSpec {
        let app = match mode {
            WindowMode::Visible => self.0,
            WindowMode::KeepRunning => self.0.keep_running(),
            WindowMode::Hidden => self.0.windowless(),
        };
        WindowSpec::from_app("workspace", app).into()
    }
}

pub enum WindowMode {
    Visible,
    KeepRunning,
    Hidden,
}

#[derive(Clone)]
pub struct WorkspaceHandle(AppHandle<Window>);
impl WorkspaceHandle {
    pub fn open(&self) {
        self.0.open()
    }
    pub fn hide(&self) {
        self.0.hide()
    }
    pub fn quit(&self) {
        self.0.quit()
    }
    pub fn set_dock_icon(&self, visible: bool) {
        self.0.set_dock_icon(visible)
    }
    pub fn warn(&self, failure: Failure) {
        self.0.update(move |w, _| w.warn(failure));
    }
    pub fn on_recovery(&self, f: impl FnOnce() + Send + 'static) {
        self.0.update(move |w, _| w.on_recovery(f));
    }
}

pub fn editor(
    input: &TextEdit,
    theme: &Theme,
    key: &'static str,
    label: &'static str,
    placeholder: impl Into<String>,
    style: TextStyle,
) -> El {
    text_input(input, style)
        .key(key)
        .label(label)
        .autofocus()
        .color(theme.ink)
        .placeholder(placeholder, theme.muted)
}

pub fn send_button(
    theme: &Theme,
    key: &'static str,
    title: &str,
    enabled: bool,
    size: f32,
    icon_size: f32,
) -> El {
    let button = theme
        .button(key, title)
        .size(size, size)
        .radius(size / 2.)
        .fill(if enabled { theme.ink } else { theme.soft })
        .child(icon(&SEND, icon_size).color(if enabled { theme.paper } else { theme.muted }));
    if enabled {
        button
    } else {
        button.focusable(false).cursor(Cursor::Default)
    }
}
