use super::*;
use vv_core::{CommandLabel, CompositeCommand};
use vv_media::test_support::TempDir;

const NOW: Option<Duration> = Some(Duration::ZERO);

fn edited() -> Session {
    let mut session = Session::default();
    edit(&mut session);
    session
}

fn edit(session: &mut Session) {
    session.create_timeline(vv_core::Timeline {
        name: "T".into(),
        fps: vv_core::Rational::new(60, 1),
        resolution: (64, 48),
        tracks: Vec::new(),
        markers: Vec::new(),
        master: Default::default(),
    });
}

#[test]
fn unsaved_work_is_found_after_its_session_ended_and_only_then() {
    let dir = TempDir::new("vv-recovery");
    let session = edited();
    let mut auto = AutoSave::new(dir.to_path_buf(), NOW);
    auto.tick(&session, "Montage");
    while !dir
        .read_dir()
        .unwrap()
        .flatten()
        .any(|e| e.path().extension().is_some_and(|e| e == "json"))
    {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(recoverable(&dir).is_empty(), "its session still runs");
    drop(auto);
    let found = recoverable(&dir);
    assert_eq!(found.len(), 1);
    assert_eq!(
        (found[0].name.as_str(), &found[0].project),
        ("Montage", &None)
    );

    let mut next = Session::default();
    next.recover(&found[0]).unwrap();
    assert_eq!(next.project.timelines.len(), 1);
    assert!(next.has_unsaved_changes());

    let mut auto = AutoSave::new(dir.to_path_buf(), NOW);
    auto.adopt(&next, &found[0]);
    auto.tick(&next, "Montage");
    drop(auto);
    assert_eq!(recoverable(&dir), found, "a second crash loses nothing");
    let mut auto = AutoSave::new(dir.to_path_buf(), NOW);
    auto.adopt(&next, &found[0]);
    auto.end();
    assert_eq!(dir.read_dir().unwrap().count(), 0);
}

#[test]
fn nothing_is_left_once_the_work_is_saved() {
    let dir = TempDir::new("vv-recovery-saved");
    let project = dir.join("p.vvproj");
    let copies = dir.join("copies");
    let mut session = edited();
    let mut auto = AutoSave::new(copies.clone(), NOW);
    auto.tick(&session, "p");
    session.save_to(&project).unwrap();
    auto.tick(&session, "p");
    auto.end();
    assert!(recoverable(&copies).is_empty());
    assert_eq!(copies.read_dir().map_or(0, Iterator::count), 0);
}

#[test]
fn the_recovered_work_goes_back_to_its_project() {
    let dir = TempDir::new("vv-recovery-path");
    let path = dir.join("p.vvproj");
    let copies = dir.join("copies");
    let mut session = edited();
    session.save_to(&path).unwrap();
    edit(&mut session);
    let mut auto = AutoSave::new(copies.clone(), NOW);
    auto.tick(&session, "p");
    drop(auto);
    drop(session);
    let mut next = Session::default();
    next.recover(&recoverable(&copies)[0]).unwrap();
    assert_eq!(next.path(), Some(path.as_path()));
    assert_eq!(next.project.timelines.len(), 2);
    assert_eq!(vv_core::load_project(&path).unwrap().timelines.len(), 1);
    // An edit and its undo do not make it look saved.
    let nothing = CompositeCommand::new(CommandLabel::Transform, Vec::new());
    next.apply(Box::new(nothing));
    next.history.undo(&mut next.project);
    assert!(next.has_unsaved_changes());
}

#[test]
fn a_copy_waits_for_the_interval_and_is_not_repeated() {
    let dir = TempDir::new("vv-recovery-wait");
    let mut session = edited();
    let mut auto = AutoSave::new(dir.to_path_buf(), Some(Duration::from_secs(60)));
    auto.tick(&session, "p");
    let left = auto.next_in().unwrap();
    assert!(left > SETTLED / 2 && left <= SETTLED, "{left:?}");
    assert!(auto.written.is_none());
    let long_ago = Instant::now().checked_sub(SETTLED * 2).unwrap();
    auto.waiting.as_mut().unwrap().settling_since = long_ago;
    edit(&mut session);
    auto.tick(&session, "p");
    assert!(auto.written.is_none(), "still editing");
    auto.waiting.as_mut().unwrap().settling_since = long_ago;
    auto.tick(&session, "p");
    assert_eq!(auto.written, Some(session.change_mark()));
    edit(&mut session);
    auto.set_interval(NOW);
    auto.tick(&session, "p");
    assert_eq!(auto.written, Some(session.change_mark()));
    auto.tick(&session, "p");
    assert!(auto.next_in().is_none());
    auto.set_interval(None);
    auto.end();
    assert_eq!(dir.read_dir().unwrap().count(), 0);
}

#[test]
fn a_folder_that_cannot_be_written_is_reported_once() {
    let dir = TempDir::new("vv-recovery-error");
    let file = dir.join("file");
    std::fs::write(&file, b"x").unwrap();
    let mut session = edited();
    let mut auto = AutoSave::new(file.join("copies"), NOW);
    auto.tick(&session, "p");
    while auto.error.lock().unwrap().is_none() {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(auto.take_error().is_some());
    edit(&mut session);
    auto.tick(&session, "p");
    let error = auto.error.clone();
    drop(auto);
    assert!(error.lock().unwrap().is_none());
}

#[test]
fn a_copy_without_its_label_is_still_offered() {
    let dir = TempDir::new("vv-recovery-label");
    let mut auto = AutoSave::new(dir.to_path_buf(), NOW);
    auto.tick(&edited(), "p");
    drop(auto);
    let label = recoverable(&dir)[0].file.with_extension("json");
    std::fs::write(&label, b"\0\0\0").unwrap();
    assert_eq!(recoverable(&dir).len(), 1);
    std::fs::remove_file(&label).unwrap();
    let mut next = Session::default();
    next.recover(&recoverable(&dir)[0]).unwrap();
    assert_eq!(next.project.timelines.len(), 1);
}

#[test]
fn an_interrupted_session_leaves_its_last_change() {
    let dir = TempDir::new("vv-recovery-interrupted");
    let mut session = edited();
    let mut auto = AutoSave::new(dir.to_path_buf(), NOW);
    auto.tick(&session, "p");
    edit(&mut session);
    auto.interrupted(&session, "p");
    let copy = vv_core::load_project(&recoverable(&dir)[0].file).unwrap();
    assert_eq!(copy.timelines.len(), 2);
}

#[test]
fn the_project_is_due_once_per_interval() {
    let dir = TempDir::new("vv-recovery-project");
    let session = edited();
    let mut auto = AutoSave::new(dir.to_path_buf(), Some(Duration::from_secs(60)));
    assert!(!auto.is_project_due(&session));
    auto.unsaved_since = Instant::now().checked_sub(Duration::from_secs(61));
    assert!(auto.is_project_due(&session));
    assert!(!auto.is_project_due(&session));
}
