//! Attach mode: the editor serves MCP on a local socket, and
//! `vv-app mcp --attach` pipes a client's stdio to it. Only the user can open
//! the socket; there is no network port.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::McpHandle;

#[cfg(windows)]
#[path = "socket/pipe.rs"]
mod pipe;
#[cfg(windows)]
pub(crate) use pipe::PipeListener;
#[cfg(windows)]
pub use pipe::{bridge_stdio, socket_dir};

/// Where the editors put their sockets, one per process.
#[cfg(unix)]
pub fn socket_dir() -> PathBuf {
    match std::env::var_os("XDG_RUNTIME_DIR").filter(|d| !d.is_empty()) {
        Some(runtime) => PathBuf::from(runtime).join("frametane"),
        None => std::env::temp_dir().join(format!(
            "frametane-{}",
            std::env::var("USER").unwrap_or_default()
        )),
    }
}

/// Windows keeps the pipes of every program together.
const PREFIX: &str = if cfg!(windows) {
    "frametane-mcp-"
} else {
    "mcp-"
};

fn socket_name(pid: u32) -> String {
    format!("{PREFIX}{pid}.sock")
}

fn pid_of(path: &Path) -> Option<u32> {
    path.file_name()?
        .to_str()?
        .strip_prefix(PREFIX)?
        .strip_suffix(".sock")?
        .parse()
        .ok()
}

/// The sockets in `dir` with an editor behind them, by pid. The others are
/// left over by crashed editors and get removed.
#[cfg(unix)]
pub fn live_sockets(dir: &Path) -> Vec<(u32, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut live: Vec<(u32, PathBuf)> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter_map(|path| Some((pid_of(&path)?, path)))
        .filter(|(_, path)| {
            let alive = std::os::unix::net::UnixStream::connect(path).is_ok();
            if !alive {
                let _ = std::fs::remove_file(path);
            }
            alive
        })
        .collect();
    live.sort();
    live
}

/// MCP served on a Unix socket until dropped; every connection is a client
/// session feeding the same `McpHandle`.
pub struct SocketServer {
    path: PathBuf,
    clients: Arc<AtomicUsize>,
    shutdown: Option<tokio::sync::oneshot::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl SocketServer {
    /// Serves on `socket_dir()`, named after this process.
    #[cfg(unix)]
    pub fn start(handle: McpHandle) -> std::io::Result<Self> {
        let dir = socket_dir();
        std::fs::create_dir_all(&dir)?;
        restrict(&dir, 0o700)?;
        live_sockets(&dir);
        Self::start_at(handle, dir.join(socket_name(std::process::id())))
    }

    #[cfg(unix)]
    pub fn start_at(handle: McpHandle, path: PathBuf) -> std::io::Result<Self> {
        let _ = std::fs::remove_file(&path);
        let listener = std::os::unix::net::UnixListener::bind(&path)?;
        restrict(&path, 0o600)?;
        listener.set_nonblocking(true)?;
        let clients = Arc::new(AtomicUsize::new(0));
        let (shutdown, stop) = tokio::sync::oneshot::channel();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let thread = std::thread::spawn({
            let clients = clients.clone();
            move || runtime.block_on(accept(listener, handle, clients, stop))
        });
        Ok(Self {
            path,
            clients,
            shutdown: Some(shutdown),
            thread: Some(thread),
        })
    }

    /// Serves on a named pipe, named after this process.
    #[cfg(windows)]
    pub fn start(handle: McpHandle) -> std::io::Result<Self> {
        Self::start_at(handle, socket_dir().join(socket_name(std::process::id())))
    }

    #[cfg(windows)]
    pub fn start_at(handle: McpHandle, path: PathBuf) -> std::io::Result<Self> {
        let clients = Arc::new(AtomicUsize::new(0));
        let (shutdown, stop) = tokio::sync::oneshot::channel();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let listener = {
            let _context = runtime.enter();
            pipe::PipeListener::bind(&path)?
        };
        let thread = std::thread::spawn({
            let clients = clients.clone();
            move || runtime.block_on(accept(listener, handle, clients, stop))
        });
        Ok(Self {
            path,
            clients,
            shutdown: Some(shutdown),
            thread: Some(thread),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// MCP clients connected right now.
    pub fn clients(&self) -> usize {
        self.clients.load(Ordering::Relaxed)
    }
}

impl Drop for SocketServer {
    fn drop(&mut self) {
        if let Some(shutdown) = self.shutdown.take() {
            let _ = shutdown.send(());
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        #[cfg(unix)]
        let _ = std::fs::remove_file(&self.path);
    }
}

#[cfg(unix)]
fn restrict(path: &Path, mode: u32) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
}

pub(crate) async fn accept_or_stop<T>(
    mut next: impl AsyncFnMut() -> std::io::Result<T>,
    stop: &mut tokio::sync::oneshot::Receiver<()>,
) -> Option<T> {
    loop {
        tokio::select! {
            _ = &mut *stop => return None,
            result = next() => if let Ok(stream) = result { return Some(stream); },
        }
        // Out of file descriptors, accept fails again at once.
        tokio::select! {
            _ = &mut *stop => return None,
            _ = tokio::time::sleep(std::time::Duration::from_millis(100)) => {}
        }
    }
}

#[cfg(unix)]
struct SocketListener(tokio::net::UnixListener);

#[cfg(unix)]
impl SocketListener {
    async fn accept(&mut self) -> std::io::Result<tokio::net::UnixStream> {
        self.0.accept().await.map(|(stream, _)| stream)
    }
}

async fn accept(
    #[cfg(unix)] listener: std::os::unix::net::UnixListener,
    #[cfg(windows)] mut listener: pipe::PipeListener,
    handle: McpHandle,
    clients: Arc<AtomicUsize>,
    mut stop: tokio::sync::oneshot::Receiver<()>,
) {
    use rmcp::ServiceExt;
    #[cfg(unix)]
    let Ok(mut listener) = tokio::net::UnixListener::from_std(listener).map(SocketListener) else {
        return;
    };
    loop {
        let Some(stream) = accept_or_stop(async || listener.accept().await, &mut stop).await else {
            return;
        };
        let server = crate::VenturiServer::new(handle.clone());
        let (clients, handle) = (clients.clone(), handle.clone());
        clients.fetch_add(1, Ordering::Relaxed);
        handle.notify();
        tokio::spawn(async move {
            if let Ok(service) = server.serve(stream).await {
                let _ = service.waiting().await;
            }
            clients.fetch_sub(1, Ordering::Relaxed);
            handle.notify();
        });
    }
}

/// The editor to attach to: the one asked for, or the only one.
fn choose(live: &[(u32, PathBuf)], pid: Option<u32>) -> std::io::Result<PathBuf> {
    use std::io::{Error, ErrorKind};
    match (pid, live) {
        (Some(pid), _) => live
            .iter()
            .find(|(p, _)| *p == pid)
            .map(|(_, path)| path.clone())
            .ok_or_else(|| {
                Error::new(
                    ErrorKind::NotFound,
                    format!("no Frametane window with pid {pid} is serving MCP"),
                )
            }),
        (None, [(_, path)]) => Ok(path.clone()),
        (None, []) => Err(Error::new(
            ErrorKind::NotFound,
            "no Frametane window is serving MCP: enable it in Settings > Integrations, \
             or start Frametane with --mcp",
        )),
        (None, several) => {
            let pids: Vec<String> = several.iter().map(|(pid, _)| pid.to_string()).collect();
            Err(Error::new(
                ErrorKind::InvalidInput,
                format!(
                    "several Frametane windows serve MCP (pids {}): choose one with --pid",
                    pids.join(", ")
                ),
            ))
        }
    }
}

/// `vv-app mcp --attach [--pid N]`: connects stdin/stdout to the socket of
/// a running editor, until either side closes.
#[cfg(unix)]
pub fn bridge_stdio(pid: Option<u32>) -> std::io::Result<()> {
    let path = choose(&live_sockets(&socket_dir()), pid)?;
    let stream = std::os::unix::net::UnixStream::connect(&path)?;
    let mut to_socket = stream.try_clone()?;
    std::thread::spawn(move || {
        let _ = pump(&mut std::io::stdin().lock(), &mut to_socket);
        let _ = to_socket.shutdown(std::net::Shutdown::Write);
    });
    let mut from_socket = stream;
    pump(&mut from_socket, &mut std::io::stdout().lock())
}

/// Forwards each read as soon as it arrives. Not `io::copy`: between two
/// file descriptors it may use `splice`, which held the replies back when
/// stdout was a pipe to `podman exec`.
#[cfg(unix)]
fn pump(from: &mut impl std::io::Read, to: &mut impl std::io::Write) -> std::io::Result<()> {
    let mut buffer = [0u8; 64 * 1024];
    loop {
        match from.read(&mut buffer) {
            Ok(0) => return Ok(()),
            Ok(n) => {
                to.write_all(&buffer[..n])?;
                to.flush()?;
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
}

#[cfg(all(test, unix))]
#[path = "tests/socket.rs"]
mod tests;
