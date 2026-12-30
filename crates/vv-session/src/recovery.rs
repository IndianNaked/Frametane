//! Copies of the unsaved work, to get it back after a crash. They never
//! touch the project's own file: only a save does.

use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant, SystemTime};

use serde::{Deserialize, Serialize};
use vv_core::{PersistenceError, Project};

use crate::session::{ChangeMark, Session};

/// The changes are copied once no other follows for this long, without waiting
/// for the interval.
const SETTLED: Duration = Duration::from_secs(2);

/// Work left by a session that did not end well.
#[derive(Debug, Clone, PartialEq)]
pub struct Recovered {
    pub file: PathBuf,
    /// Where the project was saved, if it was.
    pub project: Option<PathBuf>,
    pub name: String,
    pub saved_at: Option<SystemTime>,
}

#[derive(Serialize, Deserialize)]
struct Label {
    project: Option<PathBuf>,
    name: String,
}

enum Task {
    Adopt(PathBuf),
    Write(Box<Project>, Label),
    Clear,
}

/// Keeps the copy of one session, written on a thread of its own.
pub struct AutoSave {
    dir: PathBuf,
    interval: Option<Duration>,
    waiting: Option<Waiting>,
    /// Since when the project's own file is behind.
    unsaved_since: Option<Instant>,
    /// What the copy holds.
    written: Option<ChangeMark>,
    writer: Option<Writer>,
    error: Arc<Mutex<Option<String>>>,
}

/// There is something to write.
struct Waiting {
    since: Instant,
    mark: ChangeMark,
    settling_since: Instant,
}

impl Waiting {
    fn left(&self, interval: Duration) -> Duration {
        let settled = SETTLED.saturating_sub(self.settling_since.elapsed());
        settled.min(interval.saturating_sub(self.since.elapsed()))
    }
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

impl AutoSave {
    pub fn new(dir: PathBuf, interval: Option<Duration>) -> Self {
        Self {
            dir,
            interval,
            waiting: None,
            unsaved_since: None,
            written: None,
            writer: None,
            error: Arc::default(),
        }
    }

    /// `None` turns it off and removes the copy.
    pub fn set_interval(&mut self, interval: Option<Duration>) {
        self.interval = interval;
        if interval.is_none() {
            self.clear();
        }
    }

    /// To call often: it copies the project when it is time to.
    pub fn tick(&mut self, session: &Session, name: &str) {
        if self.is_due(session) {
            self.write(session, name);
        }
    }

    /// Whether the project's own file has been behind for the interval.
    /// Then it counts from now.
    pub fn is_project_due(&mut self, session: &Session) -> bool {
        if !session.has_unsaved_changes() {
            self.unsaved_since = None;
            return false;
        }
        let since = self.unsaved_since.get_or_insert_with(Instant::now);
        let due = self.interval.is_some_and(|i| since.elapsed() >= i);
        if due {
            *since = Instant::now();
        }
        due
    }

    /// Time until `is_project_due`, if there are changes.
    pub fn project_due_in(&self) -> Option<Duration> {
        let since = self.unsaved_since?;
        Some(self.interval?.saturating_sub(since.elapsed()))
    }

    fn is_due(&mut self, session: &Session) -> bool {
        if !session.has_unsaved_changes() {
            self.clear();
            return false;
        }
        let Some(interval) = self.interval else {
            return false;
        };
        let mark = session.change_mark();
        if self.written == Some(mark) {
            self.waiting = None;
            return false;
        }
        let now = Instant::now();
        let waiting = self.waiting.get_or_insert(Waiting {
            since: now,
            mark,
            settling_since: now,
        });
        if waiting.mark != mark {
            waiting.mark = mark;
            waiting.settling_since = now;
        }
        waiting.left(interval).is_zero()
    }

    /// Time until the next copy, if one is due.
    pub fn next_in(&self) -> Option<Duration> {
        Some(self.waiting.as_ref()?.left(self.interval?))
    }

    /// Goes on with the copy the session was just recovered from: until the
    /// work is saved, it is the only one there is.
    pub fn adopt(&mut self, session: &Session, copy: &Recovered) {
        self.waiting = None;
        self.written = Some(session.change_mark());
        self.send(Task::Adopt(copy.file.clone()));
    }

    fn write(&mut self, session: &Session, name: &str) {
        self.waiting = None;
        self.written = Some(session.change_mark());
        let label = Label {
            project: session.path().map(Path::to_path_buf),
            name: name.to_owned(),
        };
        self.send(Task::Write(Box::new(session.project.clone()), label));
    }

    /// The work is saved, or given up: nothing is left to recover.
    pub fn clear(&mut self) {
        self.waiting = None;
        if self.written.take().is_some() {
            self.send(Task::Clear);
        }
    }

    /// The editor is closing, and the user chose what to do with the work.
    pub fn end(mut self) {
        self.clear();
    }

    /// The editor is closing without the user having been asked, as when the
    /// system shuts down: the copy stays, up to the last change.
    pub fn interrupted(mut self, session: &Session, name: &str) {
        if self.interval.is_some() && self.written != Some(session.change_mark()) {
            self.write(session, name);
        }
    }

    /// Why the last copy failed; once.
    pub fn take_error(&self) -> Option<String> {
        self.error.lock().unwrap().take()
    }

    fn send(&mut self, task: Task) {
        let writer = self.writer.get_or_insert_with(|| {
            let (tasks, rx) = mpsc::channel();
            let (dir, error) = (self.dir.clone(), self.error.clone());
            let thread = std::thread::spawn(move || run(&dir, &rx, &error));
            Writer {
                tasks: Some(tasks),
                thread: Some(thread),
            }
        });
        if let Some(tasks) = &writer.tasks {
            let _ = tasks.send(task);
        }
    }
}

fn run(dir: &Path, tasks: &mpsc::Receiver<Task>, error: &Mutex<Option<String>>) {
    let mut slot: Option<Slot> = None;
    let mut failing = false;
    while let Ok(mut task) = tasks.recv() {
        // Of the copies only the latest counts.
        while matches!(task, Task::Write(..)) {
            match tasks.try_recv() {
                Ok(newer) => task = newer,
                Err(_) => break,
            }
        }
        match task {
            Task::Adopt(file) => slot = Slot::take(file).ok(),
            Task::Clear => slot = None,
            Task::Write(project, label) => {
                let written = match &slot {
                    Some(slot) => slot.write(&project, &label),
                    None => Slot::create(dir)
                        .map_err(PersistenceError::from)
                        .and_then(|new| slot.insert(new).write(&project, &label)),
                };
                if let Err(e) = &written
                    && !failing
                {
                    *error.lock().unwrap() = Some(e.to_string());
                }
                failing = written.is_err();
            }
        }
    }
    // The session ended with work in the copy: it stays, to be recovered.
    if let Some(slot) = slot {
        slot.keep();
    }
}

/// The files of a copy: `<name>.vvproj`, what it is a copy of in
/// `<name>.json`, and `<name>.lock`, held while its session lives.
struct Slot {
    file: PathBuf,
    lock: Option<File>,
}

impl Slot {
    fn create(dir: &Path) -> std::io::Result<Self> {
        std::fs::create_dir_all(dir)?;
        let now = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default();
        let file = dir.join(format!(
            "{:x}-{}.vvproj",
            now.as_nanos(),
            std::process::id()
        ));
        Self::take(file)
    }

    fn take(file: PathBuf) -> std::io::Result<Self> {
        let lock = File::create(file.with_extension("lock"))?;
        // Without locks a second editor could offer the work of this one.
        lock.try_lock()?;
        Ok(Self {
            file,
            lock: Some(lock),
        })
    }

    fn write(&self, project: &Project, label: &Label) -> Result<(), PersistenceError> {
        vv_core::save_project(project, &self.file)?;
        let label = serde_json::to_vec(label).map_err(std::io::Error::from)?;
        vv_core::write_atomic(&self.file.with_extension("json"), &label)?;
        Ok(())
    }

    fn keep(mut self) {
        self.lock = None;
        std::mem::forget(self);
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.lock = None;
        discard(&self.file);
    }
}

/// The copies in `dir` whose session is gone, the newest first.
pub fn recoverable(dir: &Path) -> Vec<Recovered> {
    let mut found: Vec<Recovered> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == "vvproj"))
        .filter(|path| !in_use(path))
        .map(|file| {
            // The work is worth more than knowing whose it was.
            let label = std::fs::read(file.with_extension("json"))
                .ok()
                .and_then(|label| serde_json::from_slice(&label).ok())
                .unwrap_or_else(|| Label {
                    project: None,
                    name: String::new(),
                });
            let saved_at = file.metadata().and_then(|m| m.modified()).ok();
            Recovered {
                file,
                project: label.project,
                name: label.name,
                saved_at,
            }
        })
        .collect();
    found.sort_by_key(|r| std::cmp::Reverse(r.saved_at));
    found
}

fn in_use(file: &Path) -> bool {
    OpenOptions::new()
        .write(true)
        .open(file.with_extension("lock"))
        .is_ok_and(|lock| lock.try_lock().is_err())
}

pub fn discard(file: &Path) {
    for path in [
        file.to_path_buf(),
        file.with_extension("json"),
        file.with_extension("lock"),
    ] {
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(test)]
#[path = "tests/recovery.rs"]
mod tests;
