use super::*;
use crate::Session;
use vv_media::test_support::TempDir;

fn session(dir: &Path) -> Session {
    let mut session = Session::default();
    session.versions = Some(Versions::new(dir.join("versions")));
    session
}

fn edit(session: &mut Session, name: &str) {
    session.create_timeline(vv_core::Timeline {
        name: name.into(),
        fps: vv_core::Rational::new(60, 1),
        resolution: (64, 48),
        tracks: Vec::new(),
        markers: Vec::new(),
        master: Default::default(),
    });
}

/// Ends the session, which waits for what is still being written.
fn kept(session: Session, dir: &Path, project: Option<&Path>) -> Vec<(Kind, usize)> {
    drop(session);
    Versions::new(dir.join("versions"))
        .list(project)
        .iter()
        .map(|v| {
            let timelines = vv_core::load_project(&v.file).map_or(0, |p| p.timelines.len());
            (v.kind, timelines)
        })
        .collect()
}

#[test]
fn every_save_is_kept_and_outlives_the_project_file() {
    let dir = TempDir::new("vv-versions-save");
    let path = dir.join("p.vvproj");
    let mut session = session(&dir);
    for name in ["one", "two"] {
        edit(&mut session, name);
        session.save_to(&path).unwrap();
    }
    session.save_to(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    assert_eq!(
        kept(session, &dir, Some(&path)),
        [(Kind::Saved, 2), (Kind::Saved, 1)]
    );
}

#[test]
fn a_damaged_project_is_not_lost_nor_are_its_versions() {
    let dir = TempDir::new("vv-versions-damaged");
    let path = dir.join("p.vvproj");
    let mut first = session(&dir);
    edit(&mut first, "one");
    first.save_to(&path).unwrap();
    drop(first);
    std::fs::write(&path, b"(media_pool: garb").unwrap();

    let mut next = session(&dir);
    assert!(next.open(&path).is_err());
    let good = next.versions.as_ref().unwrap().list(Some(&path));
    next.recover(&crate::recovery::Recovered {
        file: good[0].file.clone(),
        project: Some(path.clone()),
        name: "p".into(),
        saved_at: None,
    })
    .unwrap();
    assert!(next.has_unsaved_changes());
    assert_eq!(std::fs::read(&path).unwrap(), b"(media_pool: garb");
    next.save_to(&path).unwrap();
    assert_eq!(vv_core::load_project(&path).unwrap().timelines.len(), 1);
    let kinds: Vec<_> = kept(next, &dir, Some(&path));
    assert!(kinds.contains(&(Kind::Saved, 1)) && kinds.contains(&(Kind::Damaged, 0)));
}

#[test]
fn what_another_program_wrote_is_kept_before_it_is_replaced() {
    let dir = TempDir::new("vv-versions-replaced");
    let path = dir.join("p.vvproj");
    let mut session = session(&dir);
    edit(&mut session, "one");
    session.save_to(&path).unwrap();
    let mut other = Session::default();
    for name in ["a", "b", "c"] {
        edit(&mut other, name);
    }
    vv_core::save_project(&other.project, &path).unwrap();
    edit(&mut session, "two");
    session.save_to(&path).unwrap();
    assert_eq!(
        kept(session, &dir, Some(&path)),
        [(Kind::Saved, 2), (Kind::Replaced, 3), (Kind::Saved, 1)]
    );
}

#[test]
fn saving_over_another_project_keeps_that_one() {
    let dir = TempDir::new("vv-versions-save-as");
    let (a, b) = (dir.join("a.vvproj"), dir.join("b.vvproj"));
    let mut other = Session::default();
    edit(&mut other, "x");
    edit(&mut other, "y");
    other.save_to(&b).unwrap();
    drop(other);
    let mut session = session(&dir);
    edit(&mut session, "one");
    session.save_to(&a).unwrap();
    session.save_to(&b).unwrap();
    assert_eq!(
        kept(session, &dir, Some(&b)),
        [(Kind::Saved, 1), (Kind::Replaced, 2)]
    );
}

#[test]
fn changes_given_up_are_kept_even_without_a_file() {
    let dir = TempDir::new("vv-versions-unsaved");
    let mut session = session(&dir);
    session.keep_unsaved();
    edit(&mut session, "one");
    session.keep_unsaved();
    assert_eq!(kept(session, &dir, None), [(Kind::Unsaved, 1)]);
}

#[test]
fn versions_follow_a_renamed_project() {
    let dir = TempDir::new("vv-versions-rename");
    let (a, b) = (dir.join("a.vvproj"), dir.join("b.vvproj"));
    let mut session = session(&dir);
    edit(&mut session, "one");
    session.save_to(&a).unwrap();
    drop(session);
    let versions = Versions::new(dir.join("versions"));
    versions.follow(&a, &b);
    assert!(versions.list(Some(&a)).is_empty());
    assert_eq!(versions.list(Some(&b)).len(), 1);
}

#[test]
fn old_versions_thin_out_but_some_always_stay() {
    let now = SystemTime::UNIX_EPOCH + Duration::from_secs(20_000 * DAY);
    let version = |age: u64, size, kind| Version {
        file: format!("{age}").into(),
        at: now - Duration::from_secs(age),
        kind,
        size,
    };
    // A save every 30 seconds for 60 days.
    let all: Vec<_> = (0..60 * DAY / 30)
        .map(|i| version(i * 30, 1000, Kind::Saved))
        .collect();
    let gone = excess(&all, now).len();
    let left = all.len() - gone;
    assert!((150..=230).contains(&left), "{left}");
    let huge: Vec<_> = (0..40)
        .map(|i| version(i * DAY, MAX_BYTES, Kind::Saved))
        .collect();
    assert_eq!(huge.len() - excess(&huge, now).len(), ALWAYS);
    let damaged: Vec<_> = (0..9).map(|i| version(i, 1, Kind::Damaged)).collect();
    assert_eq!(excess(&damaged, now).len(), 9 - DAMAGED);
    let pair = [version(1, 1, Kind::Saved), version(2, 1, Kind::Unsaved)];
    assert!(excess(&pair, now).is_empty());
}

#[test]
fn a_folder_that_cannot_be_written_never_stops_a_save() {
    let dir = TempDir::new("vv-versions-error");
    let file = dir.join("file");
    std::fs::write(&file, b"x").unwrap();
    let mut session = Session::default();
    session.versions = Some(Versions::new(file.join("versions")));
    edit(&mut session, "one");
    session.save_to(&dir.join("p.vvproj")).unwrap();
    let error = session.versions.as_ref().unwrap().error.clone();
    drop(session);
    assert!(error.lock().unwrap().is_some());
}
