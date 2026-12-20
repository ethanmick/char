use super::*;
use char_client::{
    Client,
    directory::{Connector, Host},
};
use std::{
    io,
    net::Shutdown,
    os::unix::{
        fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt},
        net::{UnixListener, UnixStream},
    },
    sync::Arc,
    thread,
    time::Duration,
};

pub fn remote(host: &Host) -> Result<Client> {
    char_ssh::Ssh.connect(host)
}

fn unavailable(reason: impl ToString) -> Failure {
    Failure::new(
        "server.socket",
        "Couldn’t connect to the local runtime. Check the profile and try again.",
        reason,
    )
}
fn socket(home: &Path) -> PathBuf {
    home.join("rpc/char.sock")
}
fn local_socket(home: &Path) -> PathBuf {
    home.join("rpc/local.sock")
}

// Only an explicitly shared owner binds char.sock. Keep old SSH bridge
// binaries and forced phone commands from reaching local-only owners.
fn remote_stream(home: &Path) -> Result<UnixStream> {
    UnixStream::connect(socket(home)).map_err(|e| {
        Failure::new(
            "server.remote",
            "Start Char with remote access enabled on the host, then reconnect.",
            format!("connect to remote bridge socket: {e}"),
        )
    })
}
pub fn attach(home: &Path) -> Result<Client> {
    let stream = UnixStream::connect(local_socket(home)).or_else(|local_error| {
        UnixStream::connect(socket(home)).map_err(|shared_error| {
            unavailable(format!(
                "Connect to local.sock: {local_error}. Connect to char.sock: {shared_error}."
            ))
        })
    })?;
    handshake(home, stream)
}
fn handshake(home: &Path, stream: UnixStream) -> Result<Client> {
    let id = fs::read_to_string(home.join("rpc/runtime"))
        .map_err(|e| unavailable(format!("Read runtime identity: {e}")))?
        .parse()
        .map_err(|e| unavailable(format!("Parse runtime identity: {e}")))?;
    char_rpc::local(stream, id)
}
// Explicit read/write also works on SSH pipes where Linux splice can hold
// a pipe lock while waiting on the other half of a duplex connection.
fn pump(mut source: impl io::Read, mut dest: impl io::Write) -> io::Result<()> {
    let mut block = [0u8; 16384];
    loop {
        let n = source.read(&mut block)?;
        if n == 0 {
            return Ok(());
        }
        dest.write_all(&block[..n])?;
        dest.flush()?;
    }
}
pub fn bridge(home: &Path) -> Result<()> {
    let mut stream = remote_stream(home)?;
    let mut input = stream.try_clone().map_err(unavailable)?;
    thread::spawn(move || {
        let _ = pump(io::stdin().lock(), &mut input);
        let _ = input.shutdown(Shutdown::Write);
    });
    pump(&mut stream, io::stdout().lock()).map_err(unavailable)?;
    Ok(())
}
pub struct Listener {
    alive: Arc<()>,
    thread: Option<thread::JoinHandle<()>>,
}
impl Drop for Listener {
    fn drop(&mut self) {
        drop(std::mem::take(&mut self.alive));
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
impl Owner {
    pub fn share(&self, home: &Path) -> Result<Listener> {
        self.listen_on(home, true)
    }
    fn listen_on(&self, home: &Path, remote: bool) -> Result<Listener> {
        let setup = |step: &'static str| {
            move |e: io::Error| {
                Failure::new(
                    "server.listen",
                    "Couldn’t start the local runtime. Check the profile folder permissions and try again.",
                    format!("{step}: {e}"),
                )
            }
        };
        let dir = home.join("rpc");
        match fs::DirBuilder::new().mode(0o700).create(&dir) {
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists => {
                return Err(setup("Create rpc folder")(e));
            }
            _ => {}
        }
        let meta = dir
            .symlink_metadata()
            .map_err(setup("Read rpc folder permissions"))?;
        if !meta.is_dir()
            || meta.permissions().mode() & 0o077 != 0
            || home
                .metadata()
                .map_err(setup("Read profile permissions"))?
                .permissions()
                .mode()
                & 0o022
                != 0
        {
            return Err(Failure::new(
                "server.private",
                "Restrict the profile and its rpc folder to your account.",
                "unsafe profile or socket directory permissions",
            ));
        }
        let path = if remote {
            socket(home)
        } else {
            local_socket(home)
        };
        // Only the profile lock holder may remove a stale socket.
        if path
            .symlink_metadata()
            .is_ok_and(|m| m.file_type().is_socket())
        {
            if UnixStream::connect(&path).is_ok() {
                return Err(unavailable("Publish endpoint: socket already active"));
            }
            fs::remove_file(&path).map_err(setup("Remove stale socket"))?;
        }
        fs::write(dir.join("runtime"), self.handle.runtime.to_string())
            .map_err(setup("Publish runtime identity"))?;
        let listener = UnixListener::bind(&path).map_err(|e| {
            if e.kind() == io::ErrorKind::InvalidInput {
                Failure::new(
                    "server.bind.path",
                    "Char couldn’t use this profile path. Choose a shorter path and reopen Char.",
                    format!(
                        "Bind runtime socket ({} bytes): {e}",
                        path.as_os_str().len()
                    ),
                )
            } else {
                setup("Bind runtime socket")(e)
            }
        })?;
        let ino = path
            .symlink_metadata()
            .map_err(setup("Read bound socket identity"))?
            .ino();
        listener
            .set_nonblocking(true)
            .map_err(setup("Configure runtime listener"))?;
        let handle = self.handle.clone();
        let alive = Arc::new(());
        let weak = Arc::downgrade(&alive);
        let thread = thread::spawn(move || {
            listen(
                || weak.strong_count() > 0 && handle.alive.strong_count() > 0,
                || {
                    let (socket, _) = listener.accept()?;
                    let handle = handle.clone();
                    thread::Builder::new().spawn(move || {
                        let _ = char_rpc::serve(socket, || handle.attach());
                    })?;
                    Ok(())
                },
                |error| handle.warn(error),
            );
            // Unlink while the bound listener still exists, including when a
            // failed embedded owner is waiting for the window to close.
            if path.symlink_metadata().is_ok_and(|m| m.ino() == ino) {
                let _ = fs::remove_file(&path);
            }
        });
        Ok(Listener {
            alive,
            thread: Some(thread),
        })
    }
}
// Keep polling even after resource exhaustion. Bound the retry rate and
// report a persistent failure once per outage, including to a headless owner.
fn listen(
    mut alive: impl FnMut() -> bool,
    mut accept: impl FnMut() -> io::Result<()>,
    mut warn: impl FnMut(Failure),
) {
    let mut failures = 0u32;
    while alive() {
        match accept() {
            Ok(()) => failures = 0,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                failures = 0;
                thread::sleep(Duration::from_millis(30));
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => {
                failures = failures.saturating_add(1);
                if failures == 1 {
                    eprintln!("Char sharing: accept failed ({e}). Retrying.");
                }
                if failures == 3 {
                    let error = Failure::new(
                        "server.accept",
                        "Char can’t accept new connections. It will keep retrying. If this continues, restart sharing after active work finishes.",
                        e,
                    );
                    eprintln!("{error}\n{}", report(&error));
                    warn(error);
                }
                thread::sleep(Duration::from_millis(50 * failures.min(10) as u64));
            }
        }
    }
}

/// Drop the listener before releasing the profile lock.
pub struct Local {
    pub home: PathBuf,
    pub client: Client,
    pub config: Config,
    pub embedded: bool,
    pub listener: Option<Listener>,
    pub owner: Option<Owner>,
}
pub fn local(home: &Path, folder: &Path, share: bool) -> Result<Local> {
    let cfg = config(home)?;
    let remote = share || cfg.share;
    if cfg.embedded || env::var("CHAR_RUNTIME").as_deref() == Ok("embedded") {
        match open(home) {
            Err(e) if e.site == "profile.lock" => {}
            Err(e) => return Err(e),
            Ok((runtime, cfg)) => return embed(home, folder, runtime, cfg, share),
        }
    }
    let client = background::connect(home, remote)?;
    if share {
        handshake(home, remote_stream(home)?)?;
    }
    Ok(Local {
        home: home.into(),
        client,
        config: cfg,
        embedded: false,
        listener: None,
        owner: None,
    })
}
pub fn embed(
    home: &Path,
    _folder: &Path,
    runtime: Runtime<Sqlite>,
    cfg: Config,
    share: bool,
) -> Result<Local> {
    let sharing = (share || cfg.share) && cfg.snapshot_through.is_none();
    let owner = Owner::start(runtime, &cfg, &cfg.workspaces)?;
    let listener = Some(owner.listen_on(home, sharing)?);
    Ok(Local {
        home: home.into(),
        client: owner.handle.attach()?,
        config: cfg,
        embedded: true,
        listener,
        owner: Some(owner),
    })
}
pub(crate) fn start_server(home: &Path, share: bool, automatic: bool) -> Result<(Owner, Listener)> {
    let (runtime, cfg) = open(home)?;
    if runtime.capabilities(&cfg.default_harness).is_err() {
        return Err(Failure::new(
            "harness.lookup",
            "Select an installed default harness in config.json.",
            "start runtime: unknown default harness",
        ));
    }
    let idle = (automatic && cfg.idle_seconds > 0).then(|| Duration::from_secs(cfg.idle_seconds));
    let owner = Owner::with_idle(runtime, &cfg, &cfg.workspaces, idle)?;
    let listener = owner.listen_on(home, (share || cfg.share) && cfg.snapshot_through.is_none())?;
    Ok((owner, listener))
}

pub fn serve(home: &Path, share: bool) -> Result<()> {
    let (owner, _listener) = start_server(home, share, false)?;
    eprintln!("Serving Char profile {}", owner.handle.runtime);
    owner.wait()
}

/// Used by both executables so a Mac running only Char.app can pair a phone.
pub fn pair(args: impl Iterator<Item = String>) -> Result<String> {
    let usage = || {
        Failure::new(
            "pair.args",
            "Use pair DEVICE_KEY [--host ADDRESS] [--port PORT] [--home DIR].",
            "missing key, invalid port or unknown option",
        )
    };
    let mut args = args.filter(|s| s != "--details");
    let key = args.next().ok_or_else(usage)?;
    let mut home = home().ok_or_else(usage)?;
    let mut address = None;
    let mut port = 22;
    let mut public = PathBuf::from("/etc/ssh/ssh_host_ed25519_key.pub");
    while let Some(flag) = args.next() {
        let value = args.next().ok_or_else(usage)?;
        match flag.as_str() {
            "--home" => home = value.into(),
            "--host" => address = Some(value),
            "--port" => port = value.parse().map_err(|_| usage())?,
            "--host-key" => public = value.into(),
            _ => return Err(usage()),
        }
    }
    char_ssh::authorize(
        handshake(&home, remote_stream(&home)?)?.runtime,
        &home,
        &key,
        address,
        port,
        &public,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn accept_retries_and_reports_a_persistent_error() {
        let accepted = std::cell::Cell::new(false);
        let mut attempts = 0;
        let mut warnings = vec![];
        listen(
            || !accepted.get(),
            || {
                attempts += 1;
                if attempts <= 4 {
                    return Err(io::Error::other("descriptor limit"));
                }
                accepted.set(true);
                Ok(())
            },
            |e| warnings.push(e),
        );
        assert!(accepted.get());
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].site, "server.accept");
    }
}
