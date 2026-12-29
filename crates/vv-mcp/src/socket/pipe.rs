//! The Windows side of attach mode: a named pipe in place of the socket.

use std::io::{Error, ErrorKind};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::windows::named_pipe::{
    ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions,
};
use windows_sys::Win32::Foundation::{ERROR_PIPE_BUSY, LocalFree};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo,
    SDDL_REVISION_1, SE_KERNEL_OBJECT,
};
use windows_sys::Win32::Security::{
    EqualSid, GetTokenInformation, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
    SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TokenUser,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

use super::{choose, pid_of};

pub fn socket_dir() -> PathBuf {
    PathBuf::from(r"\\.\pipe\")
}

/// The editors' pipes, by pid. They go with their process: none is left over.
fn live_pipes() -> Vec<(u32, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(socket_dir()) else {
        return Vec::new();
    };
    let mut live: Vec<(u32, PathBuf)> = entries
        .flatten()
        .map(|entry| socket_dir().join(entry.file_name()))
        .filter_map(|path| Some((pid_of(&path)?, path)))
        .collect();
    live.sort();
    live
}

/// The user this process runs as. A `u64` buffer: the struct holds pointers.
struct User(Vec<u64>);

impl User {
    fn current() -> std::io::Result<Self> {
        // SAFETY: the token handle is owned at once; the buffer has the size
        // the first call asks for.
        unsafe {
            let mut token = std::ptr::null_mut();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
                return Err(Error::last_os_error());
            }
            let token = OwnedHandle::from_raw_handle(token);
            let mut len = 0;
            let raw = token.as_raw_handle();
            GetTokenInformation(raw, TokenUser, std::ptr::null_mut(), 0, &mut len);
            let mut buf = vec![0u64; (len as usize).div_ceil(8)];
            if GetTokenInformation(raw, TokenUser, buf.as_mut_ptr().cast(), len, &mut len) == 0 {
                return Err(Error::last_os_error());
            }
            Ok(Self(buf))
        }
    }

    fn sid(&self) -> PSID {
        // SAFETY: `current` filled it with a TOKEN_USER.
        unsafe { (*self.0.as_ptr().cast::<TOKEN_USER>()).User.Sid }
    }

    fn sid_text(&self) -> std::io::Result<String> {
        // SAFETY: a valid SID; the string is NUL-terminated and freed once.
        unsafe {
            let mut text = std::ptr::null_mut();
            if ConvertSidToStringSidW(self.sid(), &mut text) == 0 {
                return Err(Error::last_os_error());
            }
            let len = (0..).take_while(|&i| *text.add(i) != 0).count();
            let sid = String::from_utf16_lossy(std::slice::from_raw_parts(text, len));
            LocalFree(text.cast());
            Ok(sid)
        }
    }
}

/// Owned by the user and open to nobody else: by default everyone could read.
struct PrivateDescriptor(PSECURITY_DESCRIPTOR);

// SAFETY: a heap block only read after it is made.
unsafe impl Send for PrivateDescriptor {}

impl PrivateDescriptor {
    fn new() -> std::io::Result<Self> {
        let sid = User::current()?.sid_text()?;
        let sddl: Vec<u16> = format!("O:{sid}D:P(A;;GA;;;{sid})")
            .encode_utf16()
            .chain([0])
            .collect();
        let mut descriptor = std::ptr::null_mut();
        // SAFETY: a NUL-terminated string; the result is freed on drop.
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(Error::last_os_error());
        }
        Ok(Self(descriptor))
    }
}

impl Drop for PrivateDescriptor {
    fn drop(&mut self) {
        // SAFETY: allocated by the conversion above.
        unsafe { LocalFree(self.0) };
    }
}

/// Always has one instance of the pipe waiting, so that a client finds it.
pub(super) struct PipeListener {
    path: PathBuf,
    descriptor: PrivateDescriptor,
    waiting: NamedPipeServer,
}

impl PipeListener {
    /// Inside a tokio runtime.
    pub(super) fn bind(path: &Path) -> std::io::Result<Self> {
        let descriptor = PrivateDescriptor::new()?;
        let waiting = instance(path, &descriptor, true)?;
        Ok(Self {
            path: path.to_path_buf(),
            descriptor,
            waiting,
        })
    }

    pub(super) async fn accept(&mut self) -> std::io::Result<NamedPipeServer> {
        self.waiting.connect().await?;
        let next = instance(&self.path, &self.descriptor, false)?;
        Ok(std::mem::replace(&mut self.waiting, next))
    }
}

fn instance(
    path: &Path,
    descriptor: &PrivateDescriptor,
    first: bool,
) -> std::io::Result<NamedPipeServer> {
    let mut attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor.0,
        bInheritHandle: 0,
    };
    // SAFETY: valid attributes, read during the call only.
    unsafe {
        ServerOptions::new()
            .first_pipe_instance(first)
            .create_with_security_attributes_raw(path, (&raw mut attributes).cast())
    }
}

/// Inside a tokio runtime. Refuses a pipe another user made under our name.
async fn connect(path: &Path) -> std::io::Result<NamedPipeClient> {
    let mut tries = 0;
    let client = loop {
        match ClientOptions::new().open(path) {
            // Between two clients the editor is making its next instance.
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) && tries < 100 => {
                tries += 1;
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            opened => break opened?,
        }
    };
    let user = User::current()?;
    // SAFETY: the owner points into the descriptor, freed after its last use.
    let ours = unsafe {
        let (mut owner, mut descriptor) = (std::ptr::null_mut(), std::ptr::null_mut());
        let failed = GetSecurityInfo(
            client.as_raw_handle(),
            SE_KERNEL_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &mut owner,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut descriptor,
        );
        let ours = failed == 0 && EqualSid(owner, user.sid()) != 0;
        LocalFree(descriptor);
        ours
    };
    if !ours {
        return Err(Error::new(
            ErrorKind::PermissionDenied,
            format!("{} belongs to another user", path.display()),
        ));
    }
    Ok(client)
}

/// `vv-app mcp --attach [--pid N]`: connects stdin/stdout to the pipe of a
/// running editor, until either side closes.
pub fn bridge_stdio(pid: Option<u32>) -> std::io::Result<()> {
    let path = choose(&live_pipes(), pid)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let result = runtime.block_on(async {
        let client = connect(&path).await?;
        bridge(client, tokio::io::stdin(), tokio::io::stdout()).await
    });
    // Its thread may be blocked reading stdin.
    runtime.shutdown_background();
    result
}

/// How long the editor may still answer once the client closed its input: a
/// pipe cannot be closed in one direction only, as the Unix socket is.
const LAST_REPLIES: Duration = Duration::from_secs(1);

async fn bridge(
    client: NamedPipeClient,
    input: impl tokio::io::AsyncRead + Unpin,
    mut output: impl tokio::io::AsyncWrite + Unpin,
) -> std::io::Result<()> {
    let (mut from_pipe, mut to_pipe) = tokio::io::split(client);
    let mut input = Some(input);
    let (mut typed, mut replied) = (vec![0u8; 64 * 1024], vec![0u8; 64 * 1024]);
    loop {
        let closed = input.is_none();
        tokio::select! {
            read = async { input.as_mut().unwrap().read(&mut typed).await }, if !closed => {
                match read? {
                    0 => input = None,
                    n => to_pipe.write_all(&typed[..n]).await?,
                }
            }
            read = from_pipe.read(&mut replied) => match read {
                Ok(0) => return Ok(()),
                Ok(n) => {
                    output.write_all(&replied[..n]).await?;
                    output.flush().await?;
                }
                Err(e) if e.kind() == ErrorKind::BrokenPipe => return Ok(()),
                Err(e) => return Err(e),
            },
            _ = tokio::time::sleep(LAST_REPLIES), if closed => return Ok(()),
        }
    }
}

#[cfg(test)]
#[path = "../tests/socket/pipe.rs"]
mod tests;
