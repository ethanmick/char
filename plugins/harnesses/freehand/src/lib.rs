//! A foreground Bash loop with a model-editable working transcript.
pub mod auth;
mod bash;
mod context;
mod responses;
use char_api::{Capabilities, Failure, Input, Result, Session};
use char_core::{Archive, Harness, Output, Run};
use context::Context;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

pub const ID: &str = "local.freehand#harness";
pub const MODEL: &str = "gpt-6.3-astra";
pub const PROMPT: &str = include_str!("prompt.md");
const FORMAT: &str = "freehand/context-v1";

#[derive(Default, Copy, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum Mode {
    #[default]
    ChatGPT,
    Api,
}
#[derive(Serialize, Deserialize)]
pub struct Settings {
    pub mode: Mode,
    pub prompt: String,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            mode: Mode::ChatGPT,
            prompt: PROMPT.trim().into(),
        }
    }
}
impl Settings {
    pub fn load(home: &Path) -> Result<Self> {
        let path = home.join("settings.json");
        match fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(io),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(io(e)),
        }
    }
    pub fn save(&self, home: &Path) -> Result<()> {
        let _lock = auth::lock(home)?;
        self.write(home)
    }
    /// Billing-only commands must preserve edits made while the browser was open.
    pub fn set_mode(home: &Path, mode: Mode) -> Result<()> {
        let _lock = auth::lock(home)?;
        let mut settings = Self::load(home)?;
        settings.mode = mode;
        settings.write(home)
    }
    fn write(&self, home: &Path) -> Result<()> {
        atomic(
            &home.join("settings.json"),
            &serde_json::to_vec_pretty(self).map_err(io)?,
        )
    }
}
fn io(e: impl ToString) -> Failure {
    Failure::new(
        "freehand.profile",
        "Freehand couldn’t access its session data. Check the Char profile and available disk space.",
        e,
    )
}
fn private_dir(path: &Path) -> Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)
        .map_err(io)
}
fn read(path: &Path) -> Result<Vec<u8>> {
    match fs::read(path) {
        Ok(data) => Ok(data),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(io(e)),
    }
}
fn atomic(path: &Path, data: &[u8]) -> Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(path.parent().unwrap()).map_err(io)?;
    file.write_all(data).map_err(io)?;
    file.persist(path).map_err(io)?;
    Ok(())
}
fn stopped() -> Failure {
    Failure::new(
        "freehand.worker",
        "Freehand stopped unexpectedly. Check the last command before continuing.",
        "worker disconnected",
    )
}

pub struct Freehand(pub PathBuf);
#[cfg(test)]
mod tests;
impl Harness for Freehand {
    fn id(&self) -> &'static str {
        ID
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            streaming: true,
            steering: true,
            cancellation: true,
            approvals: false,
            resume: true,
        }
    }
    fn prepare(
        &self,
        s: &Session,
        input: &Input,
        archive: Option<Archive>,
    ) -> Result<Box<dyn Run>> {
        let settings = Settings::load(&self.0)?;
        let mode = settings.mode;
        if !auth::configured(&self.0, mode) {
            return Err(Failure::new(
                "freehand.setup",
                match mode {
                    Mode::ChatGPT => {
                        "Connect your ChatGPT plan in Freehand settings, then send again."
                    }
                    Mode::Api => "Add an OpenAI API key in Freehand settings, then send again.",
                },
                "no saved credential for selected billing method",
            ));
        }
        Ok(Box::new(self.prepare_loop(s, input, archive, settings)?))
    }
}
impl Freehand {
    fn prepare_loop(
        &self,
        s: &Session,
        input: &Input,
        archive: Option<Archive>,
        settings: Settings,
    ) -> Result<Loop> {
        let cwd = s.workspace.clone().ok_or_else(|| io("missing workspace"))?;
        let (tx, rx) = mpsc::sync_channel(16);
        let cancel = Arc::new(AtomicBool::new(false));
        let job = Job {
            home: self.0.clone(),
            dir: self.0.join("sessions").join(s.id.to_string()),
            cwd,
            tx,
            cancel: cancel.clone(),
            run: s.revision + 1,
            recovered: vec![],
            interrupted: false,
            settings,
            input: input.text().to_owned(),
            archive,
            #[cfg(test)]
            test_url: None,
        };
        Ok(Loop {
            job: Some(job),
            rx,
            cancel,
            ack: None,
            pending: vec![],
        })
    }
}

type Ack = mpsc::Sender<Vec<String>>;
enum Event {
    Show(Output),
    Sync(Output, Ack),
    Next(bool, Ack),
}
struct Loop {
    job: Option<Job>,
    rx: mpsc::Receiver<Event>,
    cancel: Arc<AtomicBool>,
    ack: Option<Ack>,
    pending: Vec<String>,
}
impl Run for Loop {
    fn recover(&mut self, store: &dyn char_core::Storage, id: i64) -> Result<()> {
        let job = self.job.as_mut().unwrap();
        // A stop leaves the session idle, but the last status still marks
        // a turn whose queued corrections may not have reached the model.
        if !store
            .history(id, None, 1)?
            .last()
            .is_some_and(|item| item.kind == char_api::Kind::Status)
        {
            return Ok(());
        }
        job.interrupted = true;
        let mut before = None;
        'pages: loop {
            let page = store.history(id, before, 32)?;
            if page.is_empty() {
                break;
            }
            before = Some(page[0].id);
            for item in page.into_iter().rev() {
                match item.kind {
                    char_api::Kind::User | char_api::Kind::Event => break 'pages,
                    char_api::Kind::Steering => job.recovered.push((item.info.turn, item.text)),
                    _ => (),
                }
            }
        }
        job.recovered.reverse();
        Ok(())
    }
    fn poll(&mut self) -> Output {
        if let Some(job) = self.job.take() {
            thread::spawn(move || {
                if let Err(e) = job.run() {
                    let _ = job.emit(Output::Failed(e));
                }
            });
        }
        // A second poll means the previous checkpoint committed successfully.
        if let Some(ack) = self.ack.take() {
            let _ = ack.send(vec![]);
        }
        match self.rx.try_recv() {
            Ok(Event::Show(o)) => o,
            Ok(Event::Sync(o, ack)) => {
                self.ack = Some(ack);
                o
            }
            Ok(Event::Next(more, ack)) => {
                if !more && self.pending.is_empty() {
                    return Output::Complete(None);
                }
                let _ = ack.send(std::mem::take(&mut self.pending));
                Output::Pending
            }
            Err(mpsc::TryRecvError::Empty) => Output::Pending,
            Err(_) => Output::Failed(stopped()),
        }
    }
    fn steer(&mut self, text: &str) {
        self.pending.push(text.into())
    }
    fn decide(&mut self, _: bool) {}
    fn cancel(&mut self) {
        self.cancel.store(true, Ordering::Relaxed)
    }
}
impl Drop for Loop {
    fn drop(&mut self) {
        self.cancel()
    }
}
struct Job {
    home: PathBuf,
    dir: PathBuf,
    cwd: PathBuf,
    tx: mpsc::SyncSender<Event>,
    cancel: Arc<AtomicBool>,
    settings: Settings,
    input: String,
    archive: Option<Archive>,
    run: i64,
    recovered: Vec<(Option<i64>, String)>,
    interrupted: bool,
    #[cfg(test)]
    test_url: Option<String>,
}
impl Job {
    fn endpoint(&self) -> &str {
        #[cfg(test)]
        if let Some(url) = &self.test_url {
            return url;
        }
        responses::ENDPOINT
    }
    fn credential(&self, rejected: Option<&str>) -> Result<(String, String)> {
        auth::credential(&self.home, self.settings.mode, rejected)
    }
    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
    fn emit(&self, o: Output) -> Result<()> {
        self.tx.send(Event::Show(o)).map_err(|_| stopped())
    }
    fn sync(&self, o: Output) -> Result<()> {
        let (tx, rx) = mpsc::channel();
        self.tx.send(Event::Sync(o, tx)).map_err(|_| stopped())?;
        rx.recv().map_err(|_| stopped())?;
        if self.cancelled() {
            return Err(stopped());
        }
        Ok(())
    }
    fn checkpoint(&self, c: &Context) -> Result<()> {
        self.sync(Output::Snapshot(Archive {
            format: FORMAT.into(),
            bytes: serde_json::to_vec(c).map_err(io)?,
        }))
    }
    fn run(&self) -> Result<()> {
        let mut ctx: Context = match &self.archive {
            None => Context::default(),
            Some(a) if a.format == FORMAT => serde_json::from_slice(&a.bytes).map_err(io)?,
            _ => return Err(io("unknown archive format")),
        };
        let (_, account) = match self.credential(None) {
            Err(e) => return self.emit(Output::Rejected(e)),
            Ok(c) => c,
        };
        if !ctx.account.is_empty() && ctx.account != account {
            return self.emit(Output::Rejected(Failure::new(
                "freehand.account.changed",
                "Restore the original billing account or start a new chat.",
                "credential binding differs from checkpoint",
            )));
        }
        ctx.account = account;
        if ctx.cache.is_empty() {
            ctx.cache = char_api::client::Uuid::new_v4().to_string()
        }
        private_dir(&self.dir.join("output"))?;
        let session_lock = fs::File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.dir.join("run.lock"))
            .map_err(io)?;
        session_lock.lock().map_err(io)?;
        if self.cancelled() {
            return Err(stopped());
        }
        let path = std::path::absolute(&self.dir)
            .map_err(io)?
            .join("transcript.json");
        let prompt = self
            .settings
            .prompt
            .replace("{transcript_path}", &path.to_string_lossy());
        ctx.resume(&path, self.interrupted)?;
        for (index, (run, text)) in self.recovered.iter().enumerate() {
            if *run != Some(ctx.run) || index >= ctx.steered {
                ctx.user(text)
            }
        }
        ctx.run = self.run;
        ctx.steered = 0;
        ctx.user(&self.input);
        ctx.publish(self, &path)?;
        let mut compacted = false;
        loop {
            let start = Instant::now();
            let resp = match self.request(&ctx, &ctx.body(&prompt)) {
                Err(e)
                    if matches!(
                        e.site.as_str(),
                        "freehand.responses.invalid" | "freehand.responses.overflow"
                    ) && ctx.restore() =>
                {
                    ctx.publish(self, &path)?;
                    if compacted {
                        return Err(e);
                    }
                    continue;
                }
                Err(e) if e.site == "freehand.responses.overflow" && !compacted => {
                    if !ctx.compact(self, &path)? {
                        return Err(e);
                    }
                    compacted = true;
                    ctx.publish(self, &path)?;
                    continue;
                }
                r => r?,
            };
            compacted = false;
            let more = ctx.accept(self, resp, &path, start)?;
            ctx.publish(self, &path)?;
            let (tx, rx) = mpsc::channel();
            self.tx.send(Event::Next(more, tx)).map_err(|_| stopped())?;
            let Ok(pending) = rx.recv() else {
                return Ok(());
            };
            if !pending.is_empty() {
                for text in pending {
                    ctx.user(&text);
                    ctx.steered += 1;
                }
                ctx.publish(self, &path)?;
            }
        }
    }
}
