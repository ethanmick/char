use super::*;
use char_client::{
    Client,
    directory::{Connector, Host},
};
use std::{
    io,
    net::Shutdown,
    os::unix::{
        fs::{DirBuilderExt, FileTypeExt, PermissionsExt},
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
        "Enable sharing in the owning app or start char serve, then reconnect.",
        reason,
    )
}
fn socket(home: &Path) -> PathBuf {
    home.join("rpc/char.sock")
}
fn connect(home: &Path) -> Result<UnixStream> {
    UnixStream::connect(socket(home)).map_err(unavailable)
}
pub fn attach(home: &Path) -> Result<Client> {
    let stream = connect(home)?;
    let id = fs::read_to_string(home.join("rpc/runtime"))
        .map_err(unavailable)?
        .parse()
        .map_err(unavailable)?;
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
    let mut stream = connect(home)?;
    let mut input = stream.try_clone().map_err(unavailable)?;
    thread::spawn(move || {
        let _ = pump(io::stdin().lock(), &mut input);
        let _ = input.shutdown(Shutdown::Write);
    });
    pump(&mut stream, io::stdout().lock()).map_err(unavailable)?;
    Ok(())
}
pub struct Listener {
    path: PathBuf,
    alive: Arc<()>,
    thread: Option<thread::JoinHandle<()>>,
}
impl Drop for Listener {
    fn drop(&mut self) {
        drop(std::mem::take(&mut self.alive));
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        let _ = fs::remove_file(&self.path);
    }
}
impl Owner {
    pub fn share(&self, home: &Path) -> Result<Listener> {
        let dir = home.join("rpc");
        match fs::DirBuilder::new().mode(0o700).create(&dir) {
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(unavailable(e)),
            _ => {}
        }
        let meta = dir.symlink_metadata().map_err(unavailable)?;
        if !meta.is_dir()
            || meta.permissions().mode() & 0o077 != 0
            || home.metadata().map_err(unavailable)?.permissions().mode() & 0o022 != 0
        {
            return Err(Failure::new(
                "server.private",
                "Restrict the profile and its rpc folder to your account.",
                "unsafe profile or socket directory permissions",
            ));
        }
        let path = socket(home);
        // Only the profile lock holder may remove a stale socket.
        if path
            .symlink_metadata()
            .is_ok_and(|m| m.file_type().is_socket())
        {
            if UnixStream::connect(&path).is_ok() {
                return Err(unavailable("socket already active"));
            }
            fs::remove_file(&path).map_err(unavailable)?;
        }
        fs::write(dir.join("runtime"), self.handle.runtime.to_string()).map_err(unavailable)?;
        let listener = UnixListener::bind(&path).map_err(unavailable)?;
        listener.set_nonblocking(true).map_err(unavailable)?;
        let handle = self.handle.clone();
        let alive = Arc::new(());
        let weak = Arc::downgrade(&alive);
        let thread = thread::spawn(move || {
            while weak.strong_count() > 0 {
                match listener.accept() {
                    Ok((socket, _)) => {
                        let handle = handle.clone();
                        thread::spawn(move || {
                            let _ = char_rpc::serve(socket, || handle.restricted());
                        });
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(30))
                    }
                    Err(_) => break,
                }
            }
        });
        Ok(Listener {
            path,
            alive,
            thread: Some(thread),
        })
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
    match open(home) {
        Err(e) if e.site == "profile.lock" => {
            let client = attach(home)?;
            Ok(Local {
                home: home.into(),
                client,
                config: config(home)?,
                embedded: false,
                listener: None,
                owner: None,
            })
        }
        Err(e) => Err(e),
        Ok((runtime, cfg)) => embed(home, folder, runtime, cfg, share),
    }
}
pub fn embed(
    home: &Path,
    folder: &Path,
    runtime: Runtime<Sqlite>,
    cfg: Config,
    share: bool,
) -> Result<Local> {
    let sharing = share || cfg.share;
    let paths = if sharing {
        cfg.shared_folders(folder)
    } else {
        vec![]
    };
    let owner = Owner::start(runtime, &cfg, &paths)?;
    let listener = sharing.then(|| owner.share(home)).transpose()?;
    Ok(Local {
        home: home.into(),
        client: owner.handle.attach()?,
        config: cfg,
        embedded: true,
        listener,
        owner: Some(owner),
    })
}
pub fn serve(home: &Path, folder: &Path) -> Result<()> {
    let (runtime, cfg) = open(home)?;
    let owner = Owner::start(runtime, &cfg, &cfg.shared_folders(folder))?;
    let _listener = owner.share(home)?;
    eprintln!("Serving Char profile {}", owner.handle.runtime);
    owner.wait()
}
