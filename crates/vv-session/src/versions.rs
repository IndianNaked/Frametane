//! Earlier states of the projects, away from the projects themselves: what a
//! damaged, deleted or badly overwritten file is brought back from.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, SystemTime};

use vv_core::Project;

const MINUTE: u64 = 60;
const HOUR: u64 = 60 * MINUTE;
const DAY: u64 = 24 * HOUR;
/// Up to each age, one version is kept for every stretch of so long.
const SPACING: [(u64, u64); 4] = [
    (HOUR, MINUTE),
    (DAY, 15 * MINUTE),
    (30 * DAY, DAY),
    (u64::MAX, 7 * DAY),
];
/// The newest ones stay whatever their age and size.
const ALWAYS: usize = 10;
const DAMAGED: usize = 3;
const MAX_BYTES: u64 = 100_000_000;

/// How a version came to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Saved,
    /// The file as it was found.
    Opened,
    /// Content of another origin that a save was about to replace.
    Replaced,
    /// Changes the user chose not to save.
    Unsaved,
    /// It cannot be opened: only there not to lose what it holds.
    Damaged,
}

const KINDS: [(Kind, &str); 5] = [
    (Kind::Saved, "saved"),
    (Kind::Opened, "opened"),
    (Kind::Replaced, "replaced"),
    (Kind::Unsaved, "unsaved"),
    (Kind::Damaged, "damaged"),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    pub file: PathBuf,
    pub at: SystemTime,
    pub kind: Kind,
    pub size: u64,
}

/// Enough to tell that a file is no longer the one last seen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Stamp {
    len: u64,
    modified: SystemTime,
}

impl Stamp {
    pub(crate) fn of(path: &Path) -> Option<Self> {
        let meta = path.metadata().ok()?;
        Some(Self {
            len: meta.len(),
            modified: meta.modified().ok()?,
        })
    }
}

enum Content {
    Bytes(Vec<u8>, Kind),
    Unsaved(Box<Project>),
}

struct Task {
    folder: PathBuf,
    at: SystemTime,
    content: Content,
}

/// Written on a thread of its own, which the last clone waits for.
#[derive(Clone)]
pub struct Versions {
    root: PathBuf,
    writer: Arc<Writer>,
    error: Arc<Mutex<Option<String>>>,
}

struct Writer {
    tasks: Option<mpsc::Sender<Task>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Writer {
    fn drop(&mut self) {
        self.tasks = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Versions {
    pub fn new(root: PathBuf) -> Self {
        let error: Arc<Mutex<Option<String>>> = Arc::default();
        let (tasks, rx) = mpsc::channel::<Task>();
        let failed = error.clone();
        let thread = std::thread::Builder::new()
            .name("versions".into())
            .spawn(move || {
                let mut failing = false;
                for task in rx {
                    let done = write(task);
                    if let Err(e) = &done
                        && !failing
                    {
                        *failed.lock().unwrap() = Some(e.to_string());
                    }
                    failing = done.is_err();
                }
            })
            .ok();
        Self {
            root,
            writer: Arc::new(Writer {
                tasks: Some(tasks),
                thread,
            }),
            error,
        }
    }

    /// `project` is where it is saved, `None` for one that never was.
    pub fn keep(&self, project: Option<&Path>, bytes: Vec<u8>, kind: Kind) {
        self.send(project, Content::Bytes(bytes, kind));
    }

    pub fn keep_project(&self, project: Option<&Path>, state: Project) {
        self.send(project, Content::Unsaved(Box::new(state)));
    }

    fn send(&self, project: Option<&Path>, content: Content) {
        if let Some(tasks) = &self.writer.tasks {
            let _ = tasks.send(Task {
                folder: folder(&self.root, project),
                at: SystemTime::now(),
                content,
            });
        }
    }

    /// Why the last version could not be kept; once.
    pub fn take_error(&self) -> Option<String> {
        self.error.lock().unwrap().take()
    }

    /// The newest first.
    pub fn list(&self, project: Option<&Path>) -> Vec<Version> {
        list(&folder(&self.root, project))
    }

    /// The project was renamed: its versions follow it.
    pub fn follow(&self, from: &Path, to: &Path) {
        let (from, to) = (folder(&self.root, Some(from)), folder(&self.root, Some(to)));
        if from == to || !from.is_dir() {
            return;
        }
        if std::fs::rename(&from, &to).is_ok() {
            return;
        }
        // Another project had that name before.
        for version in list(&from) {
            if let Some(name) = version.file.file_name() {
                let _ = std::fs::rename(&version.file, to.join(name));
            }
        }
    }
}

/// Named after the project for whoever looks for it by hand, and after its
/// whole path to tell apart two of the same name.
fn folder(root: &Path, project: Option<&Path>) -> PathBuf {
    let Some(project) = project else {
        return root.join("never saved");
    };
    let path = std::path::absolute(project).unwrap_or_else(|_| project.to_path_buf());
    let mut key = path.to_string_lossy().into_owned();
    if cfg!(windows) {
        key = key.to_lowercase();
    }
    let name: String = path
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .chars()
        .take(40)
        .collect();
    root.join(format!("{name}-{:016x}", vv_core::stable_hash(key)))
}

fn list(folder: &Path) -> Vec<Version> {
    let mut found: Vec<Version> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let file = entry.path();
            if file.extension()? != "vvproj" {
                return None;
            }
            let (millis, kind) = file.file_stem()?.to_str()?.split_once('-')?;
            let &(kind, _) = KINDS.iter().find(|(_, name)| *name == kind)?;
            let at = SystemTime::UNIX_EPOCH + Duration::from_millis(millis.parse().ok()?);
            let size = entry.metadata().ok()?.len();
            Some(Version {
                file,
                at,
                kind,
                size,
            })
        })
        .collect();
    found.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| b.file.cmp(&a.file)));
    found
}

fn write(task: Task) -> Result<(), vv_core::PersistenceError> {
    let Task {
        folder,
        at,
        content,
    } = task;
    let mut millis = at
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let mut path = |kind: Kind| {
        loop {
            let name = KINDS.iter().find(|(k, _)| *k == kind).map_or("", |k| k.1);
            let path = folder.join(format!("{millis:013}-{name}.vvproj"));
            if !path.exists() {
                return path;
            }
            millis += 1;
        }
    };
    std::fs::create_dir_all(&folder)?;
    match content {
        Content::Unsaved(project) => vv_core::save_project(&project, &path(Kind::Unsaved))?,
        Content::Bytes(bytes, kind) => {
            let same = list(&folder).first().is_some_and(|last| {
                last.size == bytes.len() as u64
                    && std::fs::read(&last.file).is_ok_and(|old| old == bytes)
            });
            if same {
                return Ok(());
            }
            // A save has just been checked.
            let opens = kind == Kind::Saved
                || std::str::from_utf8(&bytes)
                    .is_ok_and(|text| vv_core::parse_project(text).is_ok());
            let kind = if opens { kind } else { Kind::Damaged };
            vv_core::write_atomic(&path(kind), &bytes)?;
        }
    }
    for version in excess(&list(&folder), SystemTime::now()) {
        let _ = std::fs::remove_file(&version.file);
    }
    Ok(())
}

/// Which of `versions`, the newest first, are not worth their space.
fn excess(versions: &[Version], now: SystemTime) -> Vec<&Version> {
    let (damaged, good): (Vec<_>, Vec<_>) = versions.iter().partition(|v| v.kind == Kind::Damaged);
    let mut excess: Vec<&Version> = damaged.into_iter().skip(DAMAGED).collect();
    let mut seen = std::collections::HashSet::new();
    let mut bytes = 0;
    for (index, version) in good.into_iter().enumerate() {
        let age = now.duration_since(version.at).unwrap_or_default().as_secs();
        let spacing = SPACING
            .iter()
            .find(|(up_to, _)| age < *up_to)
            .map_or(7 * DAY, |s| s.1);
        let since_epoch = version
            .at
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        // Given up work apart: a save of the same minute is not a copy of it.
        let unsaved = version.kind == Kind::Unsaved;
        let first = seen.insert((spacing, since_epoch / spacing, unsaved));
        if index < ALWAYS || first && bytes + version.size <= MAX_BYTES {
            bytes += version.size;
        } else {
            excess.push(version);
        }
    }
    excess
}

#[cfg(test)]
#[path = "tests/versions.rs"]
mod tests;
