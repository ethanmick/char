//! A small terminal client. Selection, scrolling and the insertion point live here.
use super::*;
use crossterm::{
    cursor::{Hide, MoveTo, Show},
    event::{
        self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode, KeyEventKind,
        KeyModifiers,
    },
    execute, queue,
    style::{Attribute, Print, SetAttribute},
    terminal::{self, Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen},
};
use std::time::Instant;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

struct Terminal;
impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = execute!(
            io::stdout(),
            Show,
            DisableBracketedPaste,
            LeaveAlternateScreen
        );
        let _ = terminal::disable_raw_mode();
    }
}

struct View {
    draft: String,
    unsaved: bool,
    version: i64,
    command: Option<String>,
    cursor: usize,
    notice: Option<Panel>,
    scroll: usize,
}

fn clean(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

fn clipped(text: &str, width: usize) -> String {
    let mut remaining = width;
    clean(text)
        .chars()
        .take_while(|c| {
            let w = c.width().unwrap_or(0);
            if w > remaining {
                return false;
            }
            remaining -= w;
            true
        })
        .collect()
}

fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = vec![];
    for raw in text.lines() {
        let mut line = String::new();
        let mut used = 0;
        for word in clean(raw).split_inclusive(' ') {
            if used > 0 && used + word.trim_end().width() > width {
                lines.push(std::mem::take(&mut line));
                used = 0;
            }
            for c in word.chars() {
                let n = c.width().unwrap_or(0);
                if used + n > width {
                    if c == ' ' {
                        continue;
                    }
                    lines.push(std::mem::take(&mut line));
                    used = 0;
                }
                line.push(c);
                used += n;
            }
        }
        lines.push(line);
    }
    lines
}

impl View {
    fn load(app: &App) -> Result<Self> {
        let draft = if app.current()?.setup.archived {
            String::new()
        } else {
            app.snapshot.draft.clone()
        };
        Ok(Self {
            cursor: draft.len(),
            draft,
            unsaved: false,
            version: app.snapshot.session.guard.draft,
            command: None,
            notice: None,
            scroll: 0,
        })
    }

    fn save(&mut self, app: &mut App) -> Result<()> {
        if self.unsaved {
            if self.version != app.snapshot.session.guard.draft {
                return Err(Failure::new(
                    "cli.draft.conflict",
                    "The draft changed elsewhere. Copy your edits and press Ctrl+G to reload.",
                    "saved version differs from local edit base",
                ));
            }
            app.dispatch(Command::SaveDraft(self.draft.clone()))?;
            self.version = app.snapshot.session.guard.draft;
            self.unsaved = false;
        }
        Ok(())
    }

    fn reset(&mut self) {
        self.command = None;
        self.cursor = self.draft.len();
        self.notice = None;
        self.scroll = 0;
    }

    fn draw(&mut self, app: &App) -> Result<()> {
        let (cols, rows) = terminal::size().map_err(io_failure)?;
        let width = usize::from(cols.saturating_sub(1).max(1));
        let mut out = io::stdout().lock();
        if cols < 26 || rows < 7 {
            execute!(
                out,
                Clear(ClearType::All),
                MoveTo(0, 0),
                Print("Enlarge window")
            )
            .map_err(io_failure)?;
            return Ok(());
        }
        let session = app.current()?;
        let mut title = format!(
            "{}  #{}  {}  ·  {}",
            name(&session.harness),
            session.id,
            if app.available(&session) {
                status(session.activity)
            } else {
                "History only"
            },
            format_args!("{}  ·  {}", workspace_label(&session), session.title)
        );
        if !app.local_workspace
            && let Some(path) = session.workspace.as_deref()
        {
            let host = app.host.as_deref().unwrap_or("Local");
            let mut folder = path.display().to_string();
            if host.width() + folder.width() + 32 > width {
                folder = char_client::workspace_name(&app.catalog.workspaces, path);
            }
            title = format!("{host} · {folder}  {title}");
        }
        if title.width() > width {
            title = format!("{}…", clipped(&title, width - 1));
        }
        let mut lines = vec![];
        if let Some(notice) = &self.notice {
            lines.extend(wrap(&notice.render(app)?, width));
        } else {
            for item in &app.snapshot.page.items {
                lines.extend(wrap(
                    &format!("{}  {}", label(item.kind, &session.harness), item.text),
                    width,
                ));
            }
            if session.workspace.is_none() {
                lines.extend(wrap(&char_host::unbound(session.id).message, width));
            } else if lines.is_empty() {
                if session.setup.archived {
                    lines.extend(wrap("Use /restore to continue this chat.", width));
                } else if !app.available(&session) {
                    lines.extend(wrap(
                        "This harness is unavailable. Use /new to start a conversation.",
                        width,
                    ));
                } else if session.harness == char_freehand::ID {
                    lines.extend(wrap("Freehand · GPT-6.3 Astra · High\n\nBash runs without a sandbox or approval prompts. Connect your ChatGPT plan with char freehand login on the runtime host.",width));
                } else if name(&session.harness) == "Codex" {
                    let cwd = session.project().unwrap_or_else(|| Path::new("."));
                    if session
                        .setup
                        .options
                        .get(worktree::ID)
                        .is_some_and(|v| v != worktree::LOCAL)
                    {
                        lines.extend(wrap("Sending creates a separate Git worktree from committed files. Use /local to work here.",width));
                    } else {
                        lines.extend(wrap(&format!("Working in {}\n\nSend a message to use your ChatGPT sign-in. Codex can edit this workspace.",cwd.display()),width));
                    }
                } else {
                    lines.extend(wrap("Scripted chat · offline\n\nType a message or try an example.\n  slow        Steer or stop a reply\n  permission  Review a request",width));
                }
            }
        }
        let height = usize::from(rows - 6);
        self.scroll = self.scroll.min(lines.len().saturating_sub(height));
        let start = if self.notice.is_some() {
            self.scroll
        } else {
            lines.len().saturating_sub(height + self.scroll)
        };
        let body = &lines[start..lines.len().min(start + height)];
        let hint = if self.notice.is_some() {
            "Esc back  PgUp/PgDn scroll"
        } else if self.command.is_some() {
            "Enter run  Esc back"
        } else if session.workspace.is_none() {
            "Ctrl+K commands   Ctrl+D quit"
        } else if session.setup.archived {
            "/restore   /list   /history"
        } else if !app.available(&session) {
            "/new   /list   /history"
        } else if self.unsaved {
            "Unsaved  Ctrl+R retry"
        } else {
            match session.activity {
                Activity::AwaitingApproval if !self.draft.is_empty() => "Ctrl+K then allow or deny",
                Activity::AwaitingApproval => "/allow  /deny  Ctrl+C stop",
                Activity::Running => "Enter steer  Ctrl+C stop",
                _ if !self.draft.is_empty() => "Draft saved  Ctrl+K commands",
                _ if width < 34 => "/new  /help  Ctrl+D quit",
                _ => "/new   /list   /help   Ctrl+D quit",
            }
        };
        let field = self.command.as_ref().unwrap_or(&self.draft);
        let mut left = self.cursor;
        let mut caret = 2;
        for (i, c) in field[..self.cursor].char_indices().rev() {
            let cells = c.width().unwrap_or(0);
            if caret + cells >= width {
                break;
            }
            left = i;
            caret += cells;
        }
        let prompt = format!("› {}", &field[left..]);
        let first = |s: &str| clipped(s, width);
        queue!(
            out,
            Hide,
            MoveTo(0, 0),
            Clear(ClearType::All),
            SetAttribute(Attribute::Bold),
            Print(first(&title)),
            SetAttribute(Attribute::Reset)
        )
        .map_err(io_failure)?;
        for (i, line) in body.iter().enumerate() {
            queue!(out, MoveTo(0, i as u16 + 2), Print(line)).map_err(io_failure)?;
        }
        queue!(
            out,
            MoveTo(0, rows - 3),
            Print("─".repeat(width)),
            MoveTo(0, rows - 2),
            Print(first(&prompt)),
            MoveTo(0, rows - 1),
            Print(first(hint)),
            MoveTo(caret as u16, rows - 2),
            Show
        )
        .map_err(io_failure)?;
        out.flush().map_err(io_failure)
    }

    fn submit(&mut self, app: &mut App) -> Result<bool> {
        if self.notice.is_some() {
            self.reset();
            return Ok(false);
        }
        let sending = self.command.is_none();
        let line = self.command.take().unwrap_or_else(|| self.draft.clone());
        self.reset();
        if sending || !matches!(line.as_str(), "/details" | "/help" | "/list" | "/history") {
            self.save(app)?;
        }
        if line.trim().is_empty() {
            return Ok(false);
        }
        let result = if sending {
            app.message(&line)
        } else {
            app.command(&line)
        };
        match result? {
            Action::Quit => return Ok(true),
            Action::Opened => *self = Self::load(app)?,
            Action::Show(text) => self.notice = Some(text),
            Action::Changed(update) => {
                *self = Self::load(app)?;
                if update.change == Change::Duplicate {
                    self.notice = Some(Panel::Text("Event already recorded.".into()));
                }
            }
        }
        Ok(false)
    }

    fn input(&mut self, app: &mut App, event: Event) -> Result<bool> {
        use KeyCode::*;
        let key = match &event {
            Event::Key(k) if k.kind != KeyEventKind::Release => k,
            Event::Paste(_) => &event::KeyEvent::new(Null, KeyModifiers::NONE),
            _ => return Ok(false),
        };
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            Char('d') if ctrl => {
                self.save(app)?;
                return Ok(true);
            }
            Char('g') if ctrl && self.unsaved => {
                app.select(app.id)?;
                *self = Self::load(app)?;
            }
            Char('r') if ctrl && self.unsaved => {
                self.reset();
                self.save(app)?;
            }
            Esc => self.reset(),
            Char('c') if ctrl => {
                self.reset();
                if matches!(
                    app.current()?.activity,
                    Activity::Running | Activity::AwaitingApproval
                ) {
                    app.command("/stop")?;
                }
            }
            PageUp | PageDown => {
                if (key.code == PageDown) == self.notice.is_some() {
                    self.scroll = self.scroll.saturating_add(5);
                } else {
                    self.scroll = self.scroll.saturating_sub(5);
                }
            }
            Enter => return self.submit(app),
            Char('k') if ctrl => {
                self.reset();
                self.command = Some("/".into());
                self.cursor = 1;
            }
            Char('/')
                if self.command.is_none() && (self.draft.is_empty() || self.notice.is_some()) =>
            {
                self.reset();
                self.command = Some("/".into());
                self.cursor = 1;
            }
            _ if self.command.is_none() && app.snapshot.session.workspace.is_none() => {
                return Err(char_host::unbound(app.id));
            }
            _ if self.command.is_none() && app.current()?.setup.archived => {}
            _ => {
                self.notice = None;
                self.scroll = 0;
                let field = self.command.as_mut().unwrap_or(&mut self.draft);
                let prev = field[..self.cursor]
                    .char_indices()
                    .next_back()
                    .map_or(0, |(i, _)| i);
                let next = self.cursor
                    + field[self.cursor..]
                        .chars()
                        .next()
                        .map_or(0, char::len_utf8);
                match key.code {
                    Left => self.cursor = prev,
                    Right => self.cursor = next,
                    Home => self.cursor = 0,
                    End => self.cursor = field.len(),
                    Backspace => {
                        field.drain(prev..self.cursor);
                        self.cursor = prev;
                    }
                    Delete => {
                        field.drain(self.cursor..next);
                    }
                    Char(c) if !ctrl && !c.is_control() => {
                        field.insert(self.cursor, c);
                        self.cursor += c.len_utf8();
                    }
                    Null => {
                        if let Event::Paste(text) = &event {
                            let text = clean(text);
                            field.insert_str(self.cursor, &text);
                            self.cursor += text.len();
                        }
                    }
                    _ => return Ok(false),
                }
                if self.command.as_ref().is_some_and(String::is_empty) {
                    self.reset();
                }
                if self.command.is_none() && !matches!(key.code, Left | Right | Home | End) {
                    self.unsaved = true;
                    self.save(app)?;
                }
            }
        }
        Ok(false)
    }
}

pub fn run(app: &mut App) -> Result<()> {
    terminal::enable_raw_mode().map_err(io_failure)?;
    let _terminal = Terminal;
    execute!(io::stdout(), EnterAlternateScreen, EnableBracketedPaste).map_err(io_failure)?;
    let mut view = View::load(app)?;
    let interval = Duration::from_millis(app.tick_ms);
    let mut next = Instant::now() + interval;
    let mut dirty = true;
    loop {
        if dirty {
            view.draw(app)?;
            dirty = false;
        }
        if event::poll(next.saturating_duration_since(Instant::now())).map_err(io_failure)? {
            let ev = event::read().map_err(io_failure)?;
            match view.input(app, ev) {
                Ok(true) => break,
                Ok(false) => {}
                Err(e) => {
                    app.details = report(&e);
                    let message = if view.unsaved && e.site.ends_with("draft.conflict") {
                        "The draft changed elsewhere. Copy your edits and press Ctrl+G to reload."
                    } else if view.unsaved {
                        "Draft unsaved. Ctrl+R to retry."
                    } else {
                        &e.message
                    };
                    view.notice = Some(Panel::Text(format!(
                        "{message}\n\n/details   Show error report"
                    )));
                }
            }
            dirty = true;
        }
        if Instant::now() >= next {
            for update in app.changes()? {
                if update.session == app.id && !view.unsaved {
                    view.version = app.snapshot.session.guard.draft;
                }
                if update.session == app.id && !view.unsaved && view.draft != app.snapshot.draft {
                    view.draft = app.snapshot.draft.clone();
                    if view.command.is_none() {
                        view.cursor = view.draft.len();
                    }
                }
                if let Change::Failed(error) = update.change {
                    app.details = report(&error);
                    if update.session == app.id {
                        if view.draft.is_empty() && !view.unsaved {
                            view.draft = app.snapshot.draft.clone();
                            if view.command.is_none() {
                                view.cursor = view.draft.len();
                            }
                        }
                        view.scroll = 0;
                        view.notice = Some(Panel::Text(format!(
                            "{}\n\n/details   Show error report",
                            error
                        )));
                    }
                }
                dirty |= update.session == app.id || matches!(view.notice, Some(Panel::Sessions));
            }
            next = Instant::now() + interval;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use event::{KeyCode, KeyEvent};

    fn press(code: KeyCode) -> Event {
        Event::Key(KeyEvent::new(code, KeyModifiers::NONE))
    }

    #[test]
    fn open_list_tracks_background_work_and_preserves_drafts() -> Result<()> {
        let dir = tempfile::tempdir().unwrap();
        // "slow" streams one chunk per tick. Leave room for disk I/O on CI.
        std::fs::write(
            dir.path().join("config.json"),
            r#"{"default_harness":"local.scripted#harness","tick_ms":10}"#,
        )
        .unwrap();
        let mut app = App::open(dir.path())?;
        app.message("slow")?;
        app.command("/new Other")?;
        let mut view = View::load(&app)?;
        view.input(&mut app, Event::Paste("draft 文".into()))?;
        view.command = Some("/list".into());
        view.submit(&mut app)?;
        let list = view.notice.as_ref().unwrap();
        assert!(list.render(&app)?.contains("Replying"));
        for _ in 0..500 {
            app.changes()?;
            if list.render(&app)?.contains("First session  ·  Ready") {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let sessions = list.render(&app)?;
        assert!(sessions.contains("First session  ·  Ready"), "{sessions}");
        view.input(&mut app, press(KeyCode::Enter))?;
        assert_eq!(view.draft, "draft 文");
        assert!(app.snapshot.page.items.is_empty());
        Ok(())
    }

    #[test]
    fn failed_save_keeps_edits_until_retry() -> Result<()> {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("config.json"),
            r#"{"default_harness":"local.scripted#harness"}"#,
        )
        .unwrap();
        let mut app = App::open(dir.path())?;
        let mut view = View::load(&app)?;
        let db = rusqlite::Connection::open(dir.path().join("char.sqlite3")).unwrap();
        db.execute_batch("BEGIN IMMEDIATE").unwrap();
        assert!(view.input(&mut app, press(KeyCode::Char('x'))).is_err());
        view.input(&mut app, press(KeyCode::Esc))?;
        assert!(view.unsaved);
        assert_eq!(view.draft, "x");
        let quit = Event::Key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::CONTROL));
        assert!(view.input(&mut app, quit.clone()).is_err());
        assert!(app.snapshot.draft.is_empty());
        db.execute_batch("ROLLBACK").unwrap();
        assert!(view.input(&mut app, quit)?);
        drop(app);
        let reopened = App::open(dir.path())?;
        assert_eq!(reopened.snapshot.draft, "x");
        Ok(())
    }
}
