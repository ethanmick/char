mod terminal;

use char_api::{
    Activity, Change, Command, Failure, Input, Kind, Result, Session, SessionId, Update,
};
use char_core::Runtime;
use char_storage_sqlite::Sqlite;
use serde::Deserialize;
use std::{
    env, fs,
    io::{self, BufRead, IsTerminal, Write},
    path::{Path, PathBuf},
    process::ExitCode,
    time::Duration,
};

const HELP: &str = "Enter sends or steers. Ctrl+C stops.\nCtrl+K opens commands over a draft.
Use /list to find an existing conversation.

/new [title]      Create a session in this folder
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

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Config {
    default_harness: String,
    tick_ms: u64,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            default_harness: char_codex::ID.into(),
            tick_ms: 65,
        }
    }
}

fn config(home: &Path) -> Result<Config> {
    let path = home.join("config.json");
    let cfg: Config = match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| {
            Failure::new(
                "config.parse",
                "Check config.json for invalid settings.",
                format!(
                    "{:?} at line {}, column {}",
                    e.classify(),
                    e.line(),
                    e.column()
                ),
            )
        })?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => Config::default(),
        Err(e) => {
            return Err(Failure::new(
                "config.read",
                "Char couldn’t read config.json. Check its permissions.",
                e,
            ));
        }
    };
    if !(1..=1000).contains(&cfg.tick_ms) {
        return Err(Failure::new(
            "config.tick",
            "Set tick_ms in config.json between 1 and 1000.",
            "interval outside supported range",
        ));
    }
    Ok(cfg)
}

struct App {
    runtime: Runtime<Sqlite>,
    id: SessionId,
    config: Config,
    details: String,
}

fn name(harness: &str) -> &'static str {
    match harness {
        char_codex::ID => "Codex",
        "local.scripted#harness" => "Scripted",
        _ => "Assistant",
    }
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

fn status(activity: Activity) -> &'static str {
    match activity {
        Activity::Idle => "Ready",
        Activity::Running => "Replying",
        Activity::AwaitingApproval => "Needs approval",
        Activity::Interrupted => "Interrupted",
    }
}

fn report(error: &Failure) -> String {
    format!(
        "Char {}\nOperation: {}\nCondition: {}",
        env!("CARGO_PKG_VERSION"),
        error.site,
        error.condition
    )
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
                    .runtime
                    .sessions()?
                    .into_iter()
                    .map(|s| {
                        format!(
                            "{} #{}  {}  ·  {}  ·  {}",
                            if s.id == app.id { "›" } else { " " },
                            s.id,
                            name(&s.harness),
                            s.title,
                            if app.available(&s) {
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
                    let page = app.runtime.history(app.id, cursor, 100)?;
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
    fn open(home: &Path) -> Result<Self> {
        let mut dir = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            dir.mode(0o700);
        }
        dir.recursive(true).create(home).map_err(|e| {
            Failure::new("profile.create", "Choose a writable folder with --home.", e)
        })?;
        let config = config(home)?;
        let mut runtime = Runtime::new(Sqlite::open(&home.join("char.sqlite3"))?);
        runtime.register(char_codex::Codex)?;
        #[cfg(any(test, feature = "scripted"))]
        runtime.register(char_scripted::Scripted)?;
        let id = match runtime
            .sessions()?
            .into_iter()
            .find(|s| s.harness == config.default_harness)
        {
            Some(s) => s.id,
            None => runtime.create(&config.default_harness, "First session")?.id,
        };
        Ok(Self {
            runtime,
            id,
            config,
            details: "No errors this run.".into(),
        })
    }

    fn available(&self, s: &Session) -> bool {
        self.runtime.capabilities(&s.harness).is_ok()
    }

    fn current(&self) -> Result<Session> {
        self.runtime.session(self.id)
    }

    fn message(&mut self, text: &str) -> Result<Action> {
        let command = match self.current()?.activity {
            Activity::Running | Activity::AwaitingApproval => Command::Steer(text.into()),
            _ => Command::Submit(Input::Message(text.into())),
        };
        self.runtime.dispatch(self.id, command).map(Action::Changed)
    }

    fn command(&mut self, line: &str) -> Result<Action> {
        let (name, arg) = line.split_once(' ').unwrap_or((line, ""));
        let arg = arg.trim();
        let cmd = match name {
            "/help" => return Ok(Action::Show(Panel::Text(help()))),
            #[cfg(feature = "scripted")]
            "/scripted" => {
                self.id = self
                    .runtime
                    .create(
                        char_scripted::ID,
                        if arg.is_empty() { "Offline test" } else { arg },
                    )?
                    .id;
                return Ok(Action::Opened);
            }
            "/details" => return Ok(Action::Show(Panel::Text(self.details.clone()))),
            "/quit" => return Ok(Action::Quit),
            "/new" => {
                self.id = self
                    .runtime
                    .create(
                        &self.config.default_harness,
                        if arg.is_empty() { "New session" } else { arg },
                    )?
                    .id;
                return Ok(Action::Opened);
            }
            "/switch" => {
                let id = arg.parse().map_err(|_| {
                    Failure::new(
                        "cli.switch",
                        "Use /switch followed by a session number from /list.",
                        "expected integer ID",
                    )
                })?;
                self.id = self.runtime.session(id)?.id;
                return Ok(Action::Opened);
            }
            "/list" => return Ok(Action::Show(Panel::Sessions)),
            "/history" => return Ok(Action::Show(Panel::History)),
            "/draft" => Command::SaveDraft(arg.into()),
            "/send" => Command::Submit(Input::Message(self.runtime.draft(self.id)?)),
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
        self.runtime.dispatch(self.id, cmd).map(Action::Changed)
    }

    fn wait(&mut self) -> Result<()> {
        let harness = self.current()?.harness;
        let mut error = None;
        let mut streaming = false;
        while self
            .runtime
            .sessions()?
            .iter()
            .any(|s| s.activity == Activity::Running)
        {
            let updates = self.runtime.tick()?;
            if updates.is_empty() {
                std::thread::sleep(Duration::from_millis(15));
            }
            for u in updates {
                if let Change::Failed(e) = u.change {
                    error = Some(e);
                    continue;
                }
                if u.session != self.id {
                    continue;
                }
                match u.change {
                    Change::Delta(text) => {
                        if !streaming {
                            print!("{}  ", name(&harness));
                            streaming = true;
                        }
                        print!("{text}");
                        io::stdout().flush().map_err(io_failure)?;
                    }
                    Change::Added(kind, text) => {
                        if streaming {
                            println!();
                            streaming = false;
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
        }
        if streaming {
            println!()
        }
        if let Some(e) = error {
            return Err(e);
        }
        Ok(())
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
            match self.command(&line) {
                Ok(Action::Quit) => return Ok(ExitCode::from(failed as u8)),
                Ok(Action::Opened) => println!("#{}  {}", self.id, self.current()?.title),
                Ok(Action::Show(panel)) => println!("{}", panel.render(self)?),
                Ok(Action::Changed(update)) => match update.change {
                    Change::Duplicate => println!("Event already recorded."),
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
        if self
            .runtime
            .sessions()?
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

fn run() -> Result<ExitCode> {
    let mut home = env::var_os("CHAR_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".char")));
    let mut args = env::args_os().skip(1);
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--help" | "-h") => {
                println!(
                    "Char · Codex with ChatGPT\n\nUsage: char [--home DIR] [--details]\n\n{}\n\nPiped input accepts /wait to finish active replies.",
                    help()
                );
                return Ok(ExitCode::SUCCESS);
            }
            Some("--home") => home = args.next().map(PathBuf::from),
            Some("--details") => {}
            _ => {
                return Err(Failure::new(
                    "cli.args",
                    "Use char --help for available options.",
                    "unknown argument",
                ));
            }
        }
    }
    let mut app = App::open(&home.ok_or_else(|| {
        Failure::new(
            "profile.path",
            "Choose a profile folder with --home DIR.",
            "missing home",
        )
    })?)?;
    if io::stdin().is_terminal() && io::stdout().is_terminal() {
        terminal::run(&mut app)?;
        Ok(ExitCode::SUCCESS)
    } else {
        app.batch()
    }
}

fn main() -> ExitCode {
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
