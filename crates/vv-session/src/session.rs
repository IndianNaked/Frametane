use std::path::{Path, PathBuf};

use vv_core::{
    AddEntities, Command, CommandLabel, History, MediaFileInfo, PersistenceError, Project,
    ProjectView, Timeline, TimelineId,
};

use std::collections::HashMap;

use crate::jobs::{Jobs, Waker};
use crate::project_lock::ProjectLock;
use crate::versions::{Kind, Stamp, Versions};

/// An open document: the project, its history and where it is saved.
/// `project` and `history` are public so callers can borrow them apart;
/// every change goes through the history, which is what tells a saved
/// project from a modified one.
#[derive(Default)]
pub struct Session {
    pub project: Project,
    pub history: History,
    path: Option<PathBuf>,
    /// Of the file at `path`.
    lock: ProjectLock,
    saved_generation: u64,
    /// `project.view` as it is in the file.
    saved_view: ProjectView,
    synced_timeline_generation: u64,
    /// Bumped whenever the project is replaced.
    epoch: u64,
    /// `timeline_revision` per timeline, with the state it was computed at.
    revisions: std::sync::Mutex<HashMap<TimelineId, (ChangeMark, String)>>,
    pub(crate) waker: Waker,
    pub(crate) jobs: Jobs,
    /// Where earlier states of the project are kept.
    pub versions: Option<Versions>,
    /// The file at `path` as this session last read or wrote it.
    stamp: Option<Stamp>,
}

/// Where the project stands: equal marks mean nothing changed in between.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChangeMark {
    epoch: u64,
    generation: u64,
}

/// A save written outside the session, from `Session::begin_save` to
/// `Session::finish_save`.
pub struct PendingSave {
    path: PathBuf,
    lock: ProjectLock,
    mark: ChangeMark,
    /// Where the project was saved when this began.
    previous: Option<PathBuf>,
    versions: Option<Versions>,
    stamp: Option<Stamp>,
}

impl PendingSave {
    pub fn write(&mut self, project: &Project) -> Result<(), PersistenceError> {
        self.stamp = write_project(project, &self.path, self.versions.as_ref(), self.stamp)?;
        Ok(())
    }
}

/// Keeps what is at `path` if this session did not put it there, then
/// replaces it, and keeps the new content too.
fn write_project(
    project: &Project,
    path: &Path,
    versions: Option<&Versions>,
    stamp: Option<Stamp>,
) -> Result<Option<Stamp>, PersistenceError> {
    if let Some(versions) = versions
        && Stamp::of(path) != stamp
        && let Ok(bytes) = std::fs::read(path)
    {
        versions.keep(Some(path), bytes, Kind::Replaced);
    }
    let text = vv_core::save_project_text(project, path)?;
    if let Some(versions) = versions {
        versions.keep(Some(path), text.into_bytes(), Kind::Saved);
    }
    Ok(Stamp::of(path))
}

impl Session {
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn set_path(&mut self, path: Option<PathBuf>) {
        self.path = path;
    }

    pub fn apply(&mut self, cmd: Box<dyn Command>) {
        self.history.do_command(&mut self.project, cmd);
    }

    pub fn has_unsaved_changes(&self) -> bool {
        self.history.generation() != self.saved_generation
    }

    pub fn mark_saved(&mut self) {
        self.saved_generation = self.history.generation();
        self.saved_view = self.project.view.clone();
    }

    /// Writes the file again when only `project.view` changed since the
    /// last save. With unsaved edits it does nothing: saving the view would
    /// save them too.
    pub fn save_view(&mut self) -> Result<(), PersistenceError> {
        if self.has_unsaved_changes() || self.project.view == self.saved_view {
            return Ok(());
        }
        let Some(path) = self.path.clone() else {
            return Ok(());
        };
        // Not a version of its own, unless there is something to preserve.
        let versions = self
            .versions
            .clone()
            .filter(|_| Stamp::of(&path) != self.stamp);
        self.save_with(&path, versions.as_ref())
    }

    /// The changes are being given up: they stay among the versions.
    pub fn keep_unsaved(&self) {
        if let Some(versions) = &self.versions
            && self.has_unsaved_changes()
        {
            versions.keep_project(self.path(), self.project.clone());
        }
    }

    pub fn change_mark(&self) -> ChangeMark {
        ChangeMark {
            epoch: self.epoch,
            generation: self.history.generation(),
        }
    }

    /// Bumped each time the project is replaced (opened, new).
    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    /// A fingerprint of the timeline's content: it changes with any edit of
    /// that timeline, not with edits elsewhere. Recomputed only after the
    /// project changed.
    pub fn timeline_revision(&self, id: TimelineId) -> String {
        let mark = self.change_mark();
        let mut revisions = self.revisions.lock().unwrap();
        if let Some((at, revision)) = revisions.get(&id)
            && *at == mark
        {
            return revision.clone();
        }
        use std::hash::{Hash, Hasher};
        let bytes = self
            .project
            .timelines
            .get(id)
            .and_then(|timeline| serde_json::to_vec(timeline).ok())
            .unwrap_or_default();
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        bytes.hash(&mut hasher);
        let revision = format!("{:016x}", hasher.finish());
        revisions.insert(id, (mark, revision.clone()));
        revision
    }

    /// To take before reading the file at `path`, then hand to
    /// `install_project`. Fails if another session has it.
    pub fn lock_project(&self, path: &Path) -> Result<ProjectLock, PersistenceError> {
        ProjectLock::acquire(path, &self.lock)
    }

    /// Call it together with taking the copy of `project` to write.
    pub fn begin_save(&self, path: &Path) -> Result<PendingSave, PersistenceError> {
        Ok(PendingSave {
            path: path.to_path_buf(),
            lock: self.lock_project(path)?,
            mark: self.change_mark(),
            previous: self.path.clone(),
            versions: self.versions.clone(),
            stamp: self.stamp.filter(|_| self.path.as_deref() == Some(path)),
        })
    }

    /// The copy was written: the session counts as saved only if nothing
    /// changed since. Ignored if it has moved on to another project or file.
    pub fn finish_save(&mut self, save: PendingSave) {
        let PendingSave {
            path,
            lock,
            mark,
            previous,
            stamp,
            ..
        } = save;
        if mark.epoch != self.epoch {
            return;
        }
        if previous != self.path {
            // Another path to the same file: it now holds the older copy.
            if lock.is_same(&self.lock) {
                self.saved_generation = mark.generation;
                self.stamp = stamp;
            }
            return;
        }
        self.path = Some(path);
        self.stamp = stamp;
        self.lock = lock;
        if mark == self.change_mark() {
            self.mark_saved();
        } else {
            self.saved_generation = mark.generation;
        }
    }

    pub fn save_to(&mut self, path: &Path) -> Result<(), PersistenceError> {
        self.save_with(path, self.versions.clone().as_ref())
    }

    fn save_with(
        &mut self,
        path: &Path,
        versions: Option<&Versions>,
    ) -> Result<(), PersistenceError> {
        let lock = self.lock_project(path)?;
        let stamp = self.stamp.filter(|_| self.path.as_deref() == Some(path));
        self.stamp = write_project(&self.project, path, versions, stamp)?;
        self.path = Some(path.to_path_buf());
        self.lock = lock;
        self.mark_saved();
        Ok(())
    }

    pub fn open(&mut self, path: &Path) -> Result<(), PersistenceError> {
        let lock = self.lock_project(path)?;
        let project = vv_core::load_project(path)?;
        self.replace_project(project, Some((path.to_path_buf(), lock)));
        Ok(())
    }

    /// Opens the copy of unsaved work, as unsaved changes of its project. If
    /// another session has that project, as a project never saved.
    pub fn recover(&mut self, copy: &crate::recovery::Recovered) -> Result<(), PersistenceError> {
        let project = vv_core::load_project(&copy.file)?;
        let file = copy
            .project
            .clone()
            .and_then(|path| Some((path.clone(), self.lock_project(&path).ok()?)));
        self.replace_project(project, file);
        // Not a generation the history can reach.
        self.saved_generation = u64::MAX;
        Ok(())
    }

    pub fn new_project(&mut self) {
        self.replace_project(Project::default(), None);
    }

    /// Starts over on `project` (opened from `file`, or new): empty history,
    /// nothing unsaved. Fills in the media fields older projects lack.
    pub fn replace_project(&mut self, mut project: Project, file: Option<(PathBuf, ProjectLock)>) {
        complete_legacy_media(&mut project);
        self.install_project(project, file);
    }

    /// Like `replace_project`, for a project `complete_legacy_media` already
    /// went through (it reads the media files: slow, better done first).
    pub fn install_project(&mut self, project: Project, file: Option<(PathBuf, ProjectLock)>) {
        self.drop_project_jobs();
        self.project = project;
        self.history = History::default();
        // The new history counts from 0 again.
        self.synced_timeline_generation = self.history.generation();
        (self.path, self.lock) = match file {
            Some((path, lock)) => (Some(path), lock),
            None => Default::default(),
        };
        self.stamp = None;
        if let (Some(versions), Some(path)) = (&self.versions, &self.path) {
            let stamp = Stamp::of(path);
            if let Ok(bytes) = std::fs::read(path) {
                versions.keep(Some(path), bytes, Kind::Opened);
                self.stamp = stamp;
            }
        }
        self.epoch += 1;
        self.mark_saved();
    }

    /// Adds a timeline and its media pool entry, through which it can be
    /// used as a clip in other timelines.
    pub fn create_timeline(&mut self, timeline: Timeline) -> TimelineId {
        let mut add = AddEntities::new(CommandLabel::NewTimeline);
        let (id, _) = add.timeline(&mut self.project, timeline, None);
        self.apply(Box::new(add));
        id
    }

    /// Keeps the media pool entry of `timeline_id` (its duration, video and
    /// audio presence) in step with its content after edits. Only once per
    /// history change: resyncing gives the entry a new `content_hash`.
    pub fn sync_timeline_media(&mut self, timeline_id: TimelineId) {
        let generation = self.history.generation();
        if generation == self.synced_timeline_generation {
            return;
        }
        self.synced_timeline_generation = generation;
        let Some(media_id) = self
            .project
            .media_pool
            .iter()
            .find(|(_, item)| item.compound == Some(timeline_id))
            .map(|(id, _)| id)
        else {
            return;
        };
        self.project.sync_compound_meta(media_id);
    }
}

/// Fills in the media fields that projects saved by older versions lack,
/// reading the files while they are still reachable.
pub fn complete_legacy_media(project: &mut Project) {
    for item in project.media_pool.values_mut() {
        if item.compound.is_some() {
            continue;
        }
        // Projects saved before `MediaMeta::audio_streams`.
        if item.meta.has_audio && item.meta.audio_streams == 0 {
            item.meta.audio_streams =
                vv_media::audio_streams(&item.path).map_or(1, |s| s.len() as u16);
        }
        // Projects saved before `MediaMeta::file`.
        if item.meta.file == MediaFileInfo::default()
            && let Ok(file) = vv_media::probe_file_info(&item.path)
        {
            item.meta.file = file;
        }
    }
}

#[cfg(test)]
#[path = "tests/session.rs"]
mod tests;
