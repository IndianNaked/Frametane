//! Keeps a project from being open twice, where one save would overwrite
//! the other's.

use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use vv_core::PersistenceError;

/// Released when the last clone goes. Not `held` where the folder does not
/// allow a lock: not being able to lock never stops the user from working.
#[derive(Clone, Default)]
pub struct ProjectLock {
    /// Where the path led when it was taken.
    project: Option<PathBuf>,
    held: Option<Arc<Held>>,
}

/// The lock is the system's, so one left by a crash does not count. It is not
/// on the project file, which a save may replace with another.
struct Held {
    lock_path: PathBuf,
    file: File,
}

impl Drop for Held {
    fn drop(&mut self) {
        // Still locked here: no other Frametane can be relying on this file.
        if is_lock_file(&self.file, &self.lock_path) {
            let _ = std::fs::remove_file(&self.lock_path);
        }
    }
}

impl ProjectLock {
    /// Both are of one file, whether or not it could be locked.
    pub(crate) fn is_same(&self, other: &Self) -> bool {
        self.project.is_some() && self.project == other.project
    }

    /// `current` is returned again if it is already the lock of `path`.
    pub(crate) fn acquire(path: &Path, current: &Self) -> Result<Self, PersistenceError> {
        let Some(project) = real_path(path) else {
            return Ok(Self::default());
        };
        if current.held.is_some() && current.project.as_ref() == Some(&project) {
            return Ok(current.clone());
        }
        let held = Self::hold(&project)?;
        Ok(Self {
            project: Some(project),
            held,
        })
    }

    fn hold(project: &Path) -> Result<Option<Arc<Held>>, PersistenceError> {
        let Some(name) = project.file_name() else {
            return Ok(None);
        };
        // LibreOffice's naming, which Nextcloud does not sync.
        let lock_path = project.with_file_name(format!(".~lock.{}#", name.to_string_lossy()));
        // Bounded for filesystems whose file identities are not stable.
        for _ in 0..10 {
            // Never written to: it could be a symlink to some other file.
            let Ok(file) = OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(false)
                .open(&lock_path)
            else {
                return Ok(None);
            };
            match file.try_lock() {
                Ok(()) => {}
                Err(TryLockError::WouldBlock) => return Err(PersistenceError::AlreadyOpen),
                Err(TryLockError::Error(_)) => return Ok(None),
            }
            // Its previous owner may have removed it before we locked it.
            if !is_file_at(&file, &lock_path) {
                continue;
            }
            return Ok(Some(Arc::new(Held { lock_path, file })));
        }
        Ok(None)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum RenameError {
    #[error("there is already a file with that name")]
    Exists,
    #[error(transparent)]
    Project(#[from] PersistenceError),
}

/// Gives the project file `path` another name in its folder. Fails if it is
/// open somewhere.
pub fn rename_project(path: &Path, name: &str) -> Result<PathBuf, RenameError> {
    let new = path.with_file_name(format!("{name}.vvproj"));
    if new == path {
        return Ok(new);
    }
    // On Windows a name that only changes case leads to the same file.
    let same = matches!((new.canonicalize(), path.canonicalize()), (Ok(a), Ok(b)) if a == b);
    if new.exists() && !same {
        return Err(RenameError::Exists);
    }
    let _old = ProjectLock::acquire(path, &ProjectLock::default())?;
    std::fs::rename(path, &new).map_err(PersistenceError::from)?;
    Ok(new)
}

/// `path` without symlinks, even if the file does not exist yet.
fn real_path(path: &Path) -> Option<PathBuf> {
    let path = vv_core::resolve_links(path);
    let dir = match path.parent()? {
        dir if dir.as_os_str().is_empty() => Path::new("."),
        dir => dir,
    };
    Some(dir.canonicalize().ok()?.join(path.file_name()?))
}

/// `path` is still `file` and not something else in its place. Ours are
/// empty: one with content was somebody's before we locked it. Never true
/// where files cannot be told apart: a lock file left behind does no harm.
fn is_lock_file(file: &File, path: &Path) -> bool {
    cfg!(any(unix, windows))
        && file.metadata().is_ok_and(|m| m.len() == 0)
        && std::fs::symlink_metadata(path).is_ok_and(|m| m.is_file())
        && is_file_at(file, path)
}

#[cfg(unix)]
fn is_file_at(file: &File, path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (file.metadata(), std::fs::metadata(path)) {
        (Ok(a), Ok(b)) => (a.dev(), a.ino()) == (b.dev(), b.ino()),
        _ => false,
    }
}

#[cfg(windows)]
fn is_file_at(file: &File, path: &Path) -> bool {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
    };
    let id = |file: &File| {
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: an open file's handle, and a struct the call fills.
        let ok = unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } != 0;
        ok.then_some((
            info.dwVolumeSerialNumber,
            info.nFileIndexHigh,
            info.nFileIndexLow,
        ))
    };
    match (id(file), File::open(path).ok().as_ref().and_then(id)) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

#[cfg(not(any(unix, windows)))]
fn is_file_at(_file: &File, _path: &Path) -> bool {
    true
}

#[cfg(test)]
#[path = "tests/project_lock.rs"]
mod tests;
