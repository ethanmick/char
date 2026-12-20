mod terminal;

use char_api::client::*;
use char_api::{
    Activity, Change, Command, Failure, Input, Kind, Result, Session, SessionId, Update,
};
use char_client::{
    Client,
    directory::{Directory, Host},
};
use char_host::{name, report, worktree};

use std::{
    env,
    io::{self, BufRead, IsTerminal, Write},
    path::Path,
    process::ExitCode,
    time::Duration,
};

const HELP: &str = "Enter sends or steers. Ctrl+C stops.\nCtrl+K opens commands over a draft.
Use /list to find an existing conversation.

/freehand [title] Start a new Freehand chat
/new [title]      Create a session in this folder
/worktree [base]  Isolate this new chat at HEAD or a branch
/local            Use this folder for this new chat
/archive          Archive the current session
/restore          Restore the current archived session
/list             List sessions and their status
/switch ID        Open another session
/history          Read the conversation
/draft TEXT       Save a draft without sending
/send             Send the saved draft
/steer TEXT       Redirect a reply in progress
/allow or /deny   Answer the pending request
/stop             Stop active work
/event ID TEXT    Send event text to this session
/details          Show the last error report
/quit             Exit Char";

struct App {
    client: Client,
    workspace: Workspace,
    catalog: Catalog,
    snapshot: Snapshot,
    // Updates consumed while waiting for an acknowledgement still belong to
    // the terminal or batch output loop.
    drained: Vec<Update>,
    _listener: Option<char_host::Listener>,
    local_workspace: bool,
    owner: Option<char_host::Owner>,
    host: Option<String>,
    id: SessionId,
    tick_ms: u64,
    details: String,
}

fn label(kind: Kind, harness: &str) -> &'static str {
    match kind {
        Kind::User => "You",
        Kind::Assistant => name(harness),
        Kind::Tool => "Tool",
        Kind::Steering => "Steer",
        Kind::Approval => "Request",
        Kind::Decision => "Decision",
        Kind::Event => "Event",
        Kind::Status => "Char",
    }
}

fn workspace_label(s: &Session) -> String {
    if s.setup.archived {
        if s.setup.bindings.iter().any(|b| b.retained) {
            return "Archived · worktree kept on disk".into();
        }
        return "Archived".into();
    }
    if let Some(b) = s.setup.bindings.iter().find(|b| b.plugin == worktree::ID) {
        return format!("Worktree · {}", b.folder.display());
    }
    match s.setup.options.get(worktree::ID) {
        Some(base) if base != worktree::LOCAL => format!("New worktree from {base}"),
        _ => "Local".into(),
    }
}

fn status(activity: Activity) -> &'static str {
    match activity {
        Activity::Idle => "Ready",
        Activity::Running => "Replying",
        Activity::AwaitingApproval => "Needs approval",
        Activity::Interrupted => "Interrupted",
    }
}

fn io_failure(e: io::Error) -> Failure {
    Failure::new(
        "cli.io",
        "Char lost access to the terminal. Reopen it and try again.",
        e,
    )
}

enum Panel {
    Text(String),
    Sessions,
    History,
}

impl Panel {
    fn render(&self, app: &App) -> Result<String> {
        match self {
            Self::Text(text) => Ok(text.clone()),
            Self::Sessions => {
                let rows = app
                    .catalog
                    .sessions
                    .clone()
                    .into_iter()
                    .map(|s| {
                        format!(
                            "{} #{}  {}  ·  {}  ·  {}",
                            if s.id == app.id { "›" } else { " " },
                            s.id,
                            name(&s.harness),
                            s.title,
                            if s.setup.archived {
                                "Archived"
                            } else if app.available(&s) {
                                status(s.activity)
                            } else {
                                "History only"
                            }
                        )
                    })
                    .collect::<Vec<_>>();
                Ok(format!(
                    "Open a session with /switch ID\n{}",
                    rows.join("\n")
                ))
            }
            Self::History => {
                let harness = app.current()?.harness;
                let mut rows = vec![];
                let mut cursor = None;
                loop {
                    if app.id == 0 {
                        break;
                    }
                    let page = app.client.page(app.id, cursor, 100)?.items;
                    if page.is_empty() {
                        break;
                    }
                    cursor = Some(page[0].id);
                    rows.extend(
                        page.iter()
                            .rev()
                            .map(|item| format!("{}  {}", label(item.kind, &harness), item.text)),
                    );
                }
                rows.reverse();
                Ok(if rows.is_empty() {
                    "No messages yet.".into()
                } else {
                    rows.join("\n")
                })
            }
        }
    }
}

enum Action {
    Show(Panel),
    Changed(Update),
    Opened,
    Quit,
}

impl App {
    #[cfg(test)]
    fn open(home: &Path) -> Result<Self> {
        Self::start(home, &Options::default())
    }

    fn start(home: &Path, opts: &Options) -> Result<Self> {
        let folder = env::current_dir()
            .map_err(io_failure)?
            .canonicalize()
            .map_err(io_failure)?;
        let mut owner = None;
        let mut listener = None;
        let mut tick_ms = 65;
        let client = if let Some(name) = &opts.host {
            char_host::remote(Directory::load(home)?.get(name)?)?
        } else if opts.attach {
            char_host::attach(home)?
        } else {
            #[cfg(not(test))]
            let local = char_host::local(home, &folder, opts.share)?;
            #[cfg(test)]
            let local = {
                let (runtime, cfg) = char_host::open(home)?;
                char_host::embed(home, &folder, runtime, cfg, opts.share)?
            };
            tick_ms = local.config.tick_ms;
            listener = local.listener;
            owner = local.owner;
            local.client
        };
        let mut catalog = client.catalog()?;
        let absolute = opts
            .workspace
            .as_deref()
            .map(Path::new)
            .filter(|p| p.is_absolute());
        let local_default =
            (opts.host.is_none() && opts.workspace.is_none() && opts.session.is_none())
                .then_some(folder.as_path());
        let mut registered = None;
        if let Some(path) = absolute.or(local_default) {
            let w = client.register(path)?;
            if !catalog.workspaces.iter().any(|x| x.id == w.id) {
                catalog.workspaces.push(w.clone());
            }
            registered = Some(w);
        }
        let workspace = if registered.is_some() {
            registered.as_ref()
        } else if let Some(requested) = &opts.workspace {
            let mut matches = catalog.workspaces.iter().filter(|w| {
                w.id.workspace.to_string() == *requested
                    || w.path == Path::new(requested)
                    || w.path.file_name() == Some(requested.as_ref())
            });
            matches.next().filter(|_| matches.next().is_none())
        } else {
            catalog
                .workspaces
                .iter()
                .find(|w| opts.host.is_none() && w.path == folder)
                .or_else(|| {
                    catalog
                        .sessions
                        .iter()
                        .find(|s| Some(s.id) == opts.session)
                        .and_then(|s| {
                            catalog
                                .workspaces
                                .iter()
                                .find(|w| Some(w.path.as_path()) == s.project())
                        })
                })
                .or_else(|| {
                    catalog
                        .workspaces
                        .first()
                        .filter(|_| catalog.workspaces.len() == 1)
                })
        }
        .ok_or_else(|| {
            Failure::new(
                "cli.workspace.select",
                "Use --workspace with an absolute host path or a known folder name.",
                "missing or ambiguous workspace",
            )
        })?
        .clone();
        let current = opts.session.or_else(|| {
            catalog
                .sessions
                .iter()
                .find(|s| {
                    !s.setup.archived
                        && s.harness == catalog.default_harness
                        && s.project() == Some(workspace.path.as_path())
                })
                .map(|s| s.id)
        });
        let snapshot = if let Some(id) = current {
            let snap = client.open(id)?;
            if opts.workspace.is_some() && snap.session.project() != Some(workspace.path.as_path())
            {
                return Err(Failure::new(
                    "cli.workspace.mismatch",
                    "Choose a session in this workspace.",
                    "session and requested workspace differ",
                ));
            }
            snap
        } else {
            // An empty attached host stays empty until the first explicit edit or creation.
            Snapshot {
                worktree: None,
                session: Session {
                    updated_ms: 0,
                    setup: Default::default(),
                    id: 0,
                    title: "New session".into(),
                    activity: Activity::Idle,
                    harness: catalog.default_harness.clone(),
                    preview: None,
                    workspace: Some(workspace.path.clone()),
                    revision: 0,
                    guard: Guard::default(),
                },
                page: Page {
                    items: vec![],
                    older: false,
                },
                draft: String::new(),
            }
        };
        let mut app = Self {
            client,
            workspace,
            catalog,
            id: snapshot.session.id,
            snapshot,
            drained: vec![],
            details: "No errors this run.".into(),
            _listener: listener,
            local_workspace: opts.host.is_none() && !opts.attach,
            owner,
            tick_ms,
            host: opts.host.clone(),
        };
        if app.id == 0 && app.local_workspace {
            app.create(None, "First session")?;
        }
        Ok(app)
    }

    fn available(&self, s: &Session) -> bool {
        s.workspace.is_some() && self.catalog.harnesses.contains_key(&s.harness)
    }
    fn current(&self) -> Result<Session> {
        Ok(self.snapshot.session.clone())
    }
    fn select(&mut self, id: SessionId) -> Result<()> {
        let snapshot = self.client.open(id)?;
        if !self.local_workspace
            && let Some(w) = self
                .catalog
                .workspaces
                .iter()
                .find(|w| Some(w.path.as_path()) == snapshot.session.project())
        {
            self.workspace = w.clone();
        }
        self.id = id;
        self.snapshot = snapshot;
        self.catalog = self.client.catalog()?;
        Ok(())
    }
    fn create(&mut self, harness: Option<&str>, title: &str) -> Result<()> {
        let id = self.client.create(
            self.workspace.id,
            harness.unwrap_or(&self.catalog.default_harness),
            title,
            Uuid::new_v4(),
        )?;
        self.select(id.session)
    }

    fn observe(&mut self, notice: Notice) -> Result<Option<Update>> {
        if let Notice::Stopped(e) = notice {
            return Err(e);
        }
        if let Notice::Warning(e) = notice {
            return Ok(Some(Update {
                session: self.id,
                revision: self.snapshot.session.revision,
                change: Change::Failed(e),
            }));
        }
        if let Notice::Delta {
            session,
            revision,
            text,
        } = notice
        {
            if session != self.id || revision <= self.snapshot.session.revision {
                return Ok(None);
            }
            if revision != self.snapshot.session.revision + 1 {
                return self.observe(Notice::Gap);
            }
            let change = Change::Delta(text);
            self.snapshot.session.revision = revision;
            char_client::append(&mut self.snapshot.page.items, &change);
            return Ok(Some(Update {
                session,
                revision,
                change,
            }));
        }
        let Notice::Changed {
            tool,
            session,
            change,
            draft,
        } = notice
        else {
            if self.id != 0 {
                self.select(self.id)?
            } else {
                self.catalog = self.client.catalog()?
            }
            return Ok(Some(Update {
                session: self.id,
                revision: self.snapshot.session.revision,
                change: Change::Checkpoint,
            }));
        };
        let session = *session;
        let id = session.id;
        let revision = session.revision;
        if let Some(s) = self.catalog.sessions.iter_mut().find(|s| s.id == id) {
            if revision >= s.revision {
                *s = session.clone();
            }
        } else {
            self.catalog.sessions.insert(0, session.clone());
        }
        if id == self.id {
            if revision <= self.snapshot.session.revision {
                return Ok(None);
            }
            if revision != self.snapshot.session.revision + 1 || change.is_none() {
                self.select(id)?;
            } else {
                self.snapshot.session = session;
                if let Some(draft) = draft {
                    self.snapshot.draft = draft
                }
                if let Some(c) = &change {
                    char_client::append(&mut self.snapshot.page.items, c);
                    if let (Some(tool), Some(item)) = (tool, self.snapshot.page.items.last_mut()) {
                        item.info.tool = Some(tool);
                    }
                }
            }
        }
        Ok(Some(Update {
            session: id,
            revision,
            change: change.unwrap_or(Change::Checkpoint),
        }))
    }
    fn changes(&mut self) -> Result<Vec<Update>> {
        let mut updates = std::mem::take(&mut self.drained);
        while let Some(event) = self.client.inbox.next_change(Duration::ZERO)? {
            if let Some(update) = self.observe(event)? {
                updates.push(update)
            }
        }
        Ok(updates)
    }
    fn dispatch(&mut self, command: Command) -> Result<Action> {
        if self.id == 0 {
            if !matches!(
                command,
                Command::Submit(_) | Command::SaveDraft(_) | Command::Configure { .. }
            ) {
                return Err(Failure::new(
                    "cli.empty",
                    "Open an existing session first.",
                    "control on empty selection",
                ));
            }
            self.create(None, "First session")?;
        }
        if self.snapshot.session.workspace.is_none() {
            return Err(char_host::unbound(self.id));
        }
        if matches!(command, Command::Submit(_))
            && self.local_workspace
            && self.current()?.project() != Some(self.workspace.path.as_path())
        {
            return Err(Failure::new(
                "cli.workspace",
                "Reopen Char in this session’s original folder or use /new here.",
                "outside original workspace",
            ));
        }
        let update = self
            .client
            .command(
                self.client.target(self.id),
                self.snapshot.session.guard,
                command,
                Uuid::new_v4(),
            )
            .map_err(|e| self.client.inbox.failure().unwrap_or(e))?;
        while self.snapshot.session.revision < update.revision {
            let Some(event) = self.client.inbox.next_change(Duration::from_secs(20))? else {
                return Err(char_client::offline("missing accepted revision"));
            };
            if let Some(observed) = self.observe(event)?
                && (observed.session != update.session
                    || observed.revision != update.revision
                    || observed.change != update.change)
            {
                self.drained.push(observed);
            }
        }
        if let Change::CleanupFailed(error) = update.change {
            return Err(error);
        }
        Ok(Action::Changed(update))
    }
    fn message(&mut self, text: &str) -> Result<Action> {
        let command = match self.current()?.activity {
            Activity::Running | Activity::AwaitingApproval => Command::Steer(text.into()),
            _ => Command::Submit(Input::Message(text.into())),
        };
        self.dispatch(command)
    }

    fn command(&mut self, line: &str) -> Result<Action> {
        let (name, arg) = line.split_once(' ').unwrap_or((line, ""));
        let arg = arg.trim();
        let cmd = match name {
            "/help" => return Ok(Action::Show(Panel::Text(help()))),
            #[cfg(feature = "scripted")]
            "/scripted" => {
                self.create(
                    Some(char_scripted::ID),
                    if arg.is_empty() { "Offline test" } else { arg },
                )?;
                return Ok(Action::Opened);
            }
            "/details" => return Ok(Action::Show(Panel::Text(self.details.clone()))),
            "/quit" => return Ok(Action::Quit),
            "/freehand" => {
                self.create(
                    Some(char_freehand::ID),
                    if arg.is_empty() { "New session" } else { arg },
                )?;
                return Ok(Action::Opened);
            }
            "/new" => {
                self.create(None, if arg.is_empty() { "New session" } else { arg })?;
                return Ok(Action::Opened);
            }
            "/worktree" | "/local" => {
                let value = match (name, arg) {
                    ("/local", "") => worktree::LOCAL.into(),
                    ("/local", _) => {
                        return Err(Failure::new(
                            "cli.local",
                            "Use /local without a branch.",
                            "unexpected argument",
                        ));
                    }
                    (_, "" | "HEAD") => worktree::CURRENT.into(),
                    (_, branch) if branch.starts_with("refs/") => branch.into(),
                    (_, branch) => self
                        .snapshot
                        .worktree
                        .as_ref()
                        .map(|p| p.branches.clone())
                        .and_then(|refs| {
                            refs.into_iter()
                                .find(|(_, short)| short == branch)
                                .map(|(r, _)| r)
                        })
                        .unwrap_or_else(|| format!("refs/heads/{branch}")),
                };
                Command::Configure {
                    plugin: worktree::ID.into(),
                    value,
                }
            }
            "/archive" => Command::Archive,
            "/restore" => Command::Restore,
            "/switch" => {
                let id = arg.parse().map_err(|_| {
                    Failure::new(
                        "cli.switch",
                        "Use /switch followed by a session number from /list.",
                        "expected integer ID",
                    )
                })?;
                self.select(id)?;
                return Ok(Action::Opened);
            }
            "/list" => return Ok(Action::Show(Panel::Sessions)),
            "/history" => return Ok(Action::Show(Panel::History)),
            "/draft" => Command::SaveDraft(arg.into()),
            "/send" => Command::Submit(Input::Message(self.snapshot.draft.clone())),
            "/stop" => Command::Stop,
            "/allow" | "/deny" => Command::Decide(name == "/allow"),
            "/steer" => Command::Steer(arg.into()),
            "/event" => {
                let (key, text) = arg.split_once(' ').ok_or_else(|| {
                    Failure::new(
                        "cli.event",
                        "Use /event ID TEXT to send event text to this session.",
                        "missing key or text",
                    )
                })?;
                Command::Submit(Input::Event {
                    source: "cli".into(),
                    key: key.into(),
                    text: text.into(),
                })
            }
            _ if name.starts_with('/') => {
                return Err(Failure::new(
                    "cli.command",
                    "Unknown command. Use /help to see the available commands.",
                    "unrecognized slash command",
                ));
            }
            _ => return self.message(line),
        };
        self.dispatch(cmd)
    }

    fn print_updates(&self, updates: Vec<Update>, streaming: &mut bool) -> Result<()> {
        let harness = self.current()?.harness;
        let mut error = None;
        for u in updates {
            if let Change::Failed(e) = u.change {
                error = Some(e);
                continue;
            }
            if u.session != self.id {
                continue;
            }
            if matches!(u.change, Change::Added(Kind::Assistant, _)) && *streaming {
                println!();
                *streaming = false;
            }
            match u.change {
                Change::Delta(text) | Change::Added(Kind::Assistant, text) => {
                    if !*streaming {
                        print!("{}  ", name(&harness));
                        *streaming = true;
                    }
                    print!("{text}");
                    io::stdout().flush().map_err(io_failure)?;
                }
                Change::Added(kind, text) => {
                    if *streaming {
                        println!();
                        *streaming = false;
                    }
                    let suffix = if kind == Kind::Approval {
                        "  /allow or /deny"
                    } else {
                        ""
                    };
                    println!("{}  {text}{suffix}", label(kind, &harness));
                }
                _ => {}
            }
        }
        if let Some(e) = error {
            return Err(e);
        }
        Ok(())
    }

    fn wait(&mut self) -> Result<()> {
        let mut streaming = false;
        let mut result = Ok(());
        while self
            .catalog
            .sessions
            .iter()
            .filter(|s| self.owner.is_some() || s.id == self.id)
            .any(|s| s.activity == Activity::Running)
        {
            let changes = self.changes()?;
            if changes.is_empty() {
                std::thread::sleep(Duration::from_millis(15));
            }
            if let Err(e) = self.print_updates(changes, &mut streaming) {
                result = Err(e);
            }
        }
        if streaming {
            println!();
        }
        result
    }

    fn batch(&mut self) -> Result<ExitCode> {
        let mut failed = false;
        for line in io::stdin().lock().lines() {
            let line = line.map_err(io_failure)?;
            if line.trim().is_empty() {
                continue;
            }
            if line == "/wait" {
                self.wait()?;
                continue;
            }
            let result = self.command(&line);
            let drained = std::mem::take(&mut self.drained);
            let mut streaming = false;
            let printed = self.print_updates(drained, &mut streaming);
            if streaming {
                println!();
            }
            if let Err(e) = printed {
                self.details = report(&e);
                eprintln!("{}  /details", e);
                failed = true;
            }
            match result {
                Ok(Action::Quit) => return Ok(ExitCode::from(failed as u8)),
                Ok(Action::Opened) => println!("#{}  {}", self.id, self.current()?.title),
                Ok(Action::Show(panel)) => println!("{}", panel.render(self)?),
                Ok(Action::Changed(update)) => match update.change {
                    Change::Duplicate => println!("Event already recorded."),
                    Change::SetupChanged => println!("{}", workspace_label(&self.current()?)),
                    Change::DraftSaved => println!("Draft saved."),
                    Change::Added(kind, text) => {
                        println!("{}  {text}", label(kind, &self.current()?.harness))
                    }
                    _ => {}
                },
                Err(e) => {
                    self.details = report(&e);
                    eprintln!("{}  /details", e);
                    failed = true;
                }
            }
        }
        self.wait()?;
        if self.owner.is_some()
            && self
                .catalog
                .sessions
                .iter()
                .any(|s| s.activity == Activity::AwaitingApproval)
        {
            return Err(Failure::new(
                "cli.approval.eof",
                "Work stopped and the approval expired. Check the result before retrying interactively.",
                "input ended before a decision",
            ));
        }
        Ok(ExitCode::from(failed as u8))
    }
}

fn help() -> String {
    #[cfg(feature = "scripted")]
    return format!("{HELP}\n/scripted [title] Open an offline test session");
    #[cfg(not(feature = "scripted"))]
    HELP.into()
}

#[derive(Default, PartialEq)]
struct Options {
    host: Option<String>,
    workspace: Option<String>,
    session: Option<i64>,
    share: bool,
    attach: bool,
    bin: Option<String>,
    profile: Option<String>,
}
fn usage() -> Failure {
    Failure::new(
        "cli.args",
        "Use char --help for available options.",
        "invalid argument or missing value",
    )
}
fn run() -> Result<ExitCode> {
    if env::args().nth(1).as_deref() == Some("pair") {
        println!("{}", char_host::pair(env::args().skip(2))?);
        return Ok(ExitCode::SUCCESS);
    }
    let mut home = char_host::home();
    let mut opts = Options::default();
    let mut args = env::args().skip(1);
    let mut positional = vec![];
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or_else(usage);
        match arg.as_str() {
            "--help" | "-h" => {
                println!("Char · Codex and Freehand

char [--home DIR] [--share | --attach | --host NAME] [--workspace PATH_OR_ID] [--session ID] [--details]
char freehand login [new|ACCOUNT_ID] [--home DIR]
char freehand accounts|logout|api-key [--home DIR]
char serve [--home DIR] [--share]
char bind --session ID --workspace ABSOLUTE_PATH [--home DIR]
char bridge [--home DIR]
char pair DEVICE_KEY [--host ADDRESS] [--port PORT] [--home DIR] [--host-key PATH]
char hosts [add NAME SSH_DESTINATION [--bin PATH] [--profile DIR] | remove NAME]
char workspaces [--host NAME]

{}\n\nPiped input accepts /wait to finish active replies.",help());
                return Ok(ExitCode::SUCCESS);
            }
            "--home" => home = Some(value()?.into()),
            "--host" => opts.host = Some(value()?),
            "--workspace" => opts.workspace = Some(value()?),
            "--session" => opts.session = Some(value()?.parse().map_err(|_| usage())?),
            "--share" => opts.share = true,
            "--attach" => opts.attach = true,
            "--bin" => opts.bin = Some(value()?),
            "--profile" => opts.profile = Some(value()?),
            "--details" => {}
            s if s.starts_with('-') => return Err(usage()),
            _ => positional.push(arg),
        }
    }
    let home = home.ok_or_else(usage)?;
    if [opts.share, opts.attach, opts.host.is_some()]
        .into_iter()
        .filter(|v| *v)
        .count()
        > 1
    {
        return Err(usage());
    }
    let words: Vec<_> = positional.iter().map(String::as_str).collect();
    match words.as_slice() {
        // The installed desktop reads CHAR_HOME and owns its UI SDK and views.
        // Parse CLI flags first so a profile override never becomes a view argument.
        #[cfg(target_os = "macos")]
        ["ui", ..] | ["sidebar", _]
            if opts == Options::default() && !home.as_os_str().is_empty() =>
        {
            use std::os::unix::process::CommandExt;
            let desktop = "/Applications/Char.app/Contents/MacOS/char";
            let error = std::process::Command::new(desktop)
                .env("CHAR_HOME", &home)
                .args(&words)
                .exec();
            return Err(Failure::new(
                "cli.desktop.exec",
                "Couldn’t run the desktop command. Install Char.app in Applications and try again.",
                format!("Execute {desktop}: {error}"),
            ));
        }
        ["freehand", action, extra @ ..]
            if opts.host.is_none()
                && !opts.attach
                && (extra.is_empty() || (*action == "login" && extra.len() == 1)) =>
        {
            use char_freehand::{Mode, Settings, auth};
            let dir = home.join("freehand");
            let mut settings = Settings::load(&dir)?;
            match *action {
                "login" => {
                    auth::login(
                        &dir,
                        &std::sync::atomic::AtomicBool::new(false),
                        extra.first().copied(),
                    )?;
                    settings.mode = Mode::ChatGPT;
                    settings.save(&dir)?;
                    println!(
                        "Using ChatGPT plan. Manage usage at https://chatgpt.com/settings/usage"
                    );
                }
                "accounts" => {
                    for (id, label) in auth::account(&dir)?.choices {
                        println!("{id}  {label}");
                    }
                }
                "logout" => auth::sign_out(&dir)?,
                "api-key" if !io::stdin().is_terminal() => {
                    let mut key = String::new();
                    io::stdin().read_line(&mut key).map_err(io_failure)?;
                    if key.trim().is_empty() {
                        return Err(usage());
                    }
                    auth::set_key(&dir, &key)?;
                    settings.mode = Mode::Api;
                    settings.save(&dir)?;
                    println!("Using OpenAI API credits.");
                }
                _ => return Err(usage()),
            }
        }
        ["serve"] if opts.host.is_none() && !opts.attach => char_host::serve(&home, opts.share)?,
        ["bind"] if opts.host.is_none() && !opts.attach && !opts.share => {
            let id = opts.session.ok_or_else(usage)?;
            let path = Path::new(opts.workspace.as_deref().ok_or_else(usage)?);
            let folder = char_host::bind(&home, id, path)?;
            println!("Bound session #{id} to {}", folder.display());
        }
        ["bridge"] if opts.host.is_none() => char_host::bridge(&home)?,
        ["hosts", "add", name, destination] => {
            let mut dir = Directory::load(&home)?;
            let mut host = Host {
                name: name.to_string(),
                runtime: Uuid::nil(),
                connector: "ssh".into(),
                destination: destination.to_string(),
                executable: opts.bin.unwrap_or_else(|| "char".into()),
                profile: opts.profile,
            };
            host.runtime = char_host::remote(&host)?.runtime;
            dir.add(host)?;
            dir.save(&home)?;
            println!("Added {name}");
        }
        ["hosts", "remove", name] => {
            let mut dir = Directory::load(&home)?;
            dir.get(name)?;
            dir.0.retain(|h| h.name != *name);
            dir.save(&home)?;
        }
        ["hosts"] => {
            for host in Directory::load(&home)?.0 {
                println!("{}  {}  {}", host.name, host.destination, host.runtime);
            }
        }
        ["workspaces"] => {
            let catalog = if let Some(name) = opts.host {
                char_host::remote(Directory::load(&home)?.get(&name)?)?.catalog()?
            } else if opts.attach {
                char_host::attach(&home)?.catalog()?
            } else {
                let local = char_host::local(&home, Path::new("."), opts.share)?;
                local.client.catalog()?
            };
            for workspace in catalog.workspaces {
                println!("{}  {}", workspace.id.workspace, workspace.path.display())
            }
        }
        [] => {
            let mut app = App::start(&home, &opts)?;
            if io::stdin().is_terminal() && io::stdout().is_terminal() {
                terminal::run(&mut app)?;
            } else {
                return app.batch();
            }
        }
        _ => return Err(usage()),
    }
    Ok(ExitCode::SUCCESS)
}
fn main() -> ExitCode {
    if char_host::runtime_entry() {
        return ExitCode::SUCCESS;
    }
    run().unwrap_or_else(|e| {
        eprintln!("{e}");
        if env::args_os().any(|arg| arg == "--details") {
            eprintln!("{}", report(&e));
        } else {
            eprintln!(
                "Details available with --details. Do not replay submitted work for diagnostics."
            );
        }
        ExitCode::FAILURE
    })
}
