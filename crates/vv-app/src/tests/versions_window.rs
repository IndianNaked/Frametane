use super::*;
use vv_media::test_support::TempDir;
use vv_session::versions::Versions;

fn app(dir: &Path) -> VenturiApp {
    let mut app = VenturiApp::default();
    app.session.versions = Some(Versions::new(dir.join("versions")));
    app
}

fn wait_for(app: &VenturiApp, project: Option<&Path>, count: usize) -> Vec<Version> {
    for _ in 0..500 {
        let found = app.session.versions.as_ref().unwrap().list(project);
        if found.len() >= count {
            return found;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("not {count} versions");
}

#[test]
fn a_damaged_project_offers_its_versions_and_goes_back_to_one() {
    let dir = TempDir::new("vv-versions-window");
    let path = dir.join("p.vvproj");
    let mut app = app(&dir);
    app.ensure_timeline();
    app.save_project_to(&path);
    wait_for(&app, Some(&path), 1);
    app.new_project();
    std::fs::write(&path, vec![0; 500]).unwrap();
    app.load_project_from(path.clone());
    let window = app.versions_window.as_ref().unwrap();
    assert!(window.instead && app.project_error.is_some());

    let version = window.versions[0].clone();
    app.open_version(Some(path.clone()), &version);
    assert!(app.versions_window.is_none());
    assert_eq!(app.session.project.timelines.len(), 1);
    assert_eq!(app.session.path(), Some(path.as_path()));
    assert!(app.has_unsaved_changes());
    app.save_project_to(&path);
    assert_eq!(vv_core::load_project(&path).unwrap().timelines.len(), 1);
    assert!(version.file.exists());
}

#[test]
fn a_file_without_versions_offers_none() {
    let dir = TempDir::new("vv-versions-window-none");
    let mut app = app(&dir);
    app.load_project_from(dir.join("nothing.vvproj"));
    assert!(app.versions_window.is_none() && app.project_error.is_some());
}

#[test]
fn not_saving_or_going_back_keeps_what_was_open() {
    let dir = TempDir::new("vv-versions-window-unsaved");
    let mut app = app(&dir);
    app.ensure_timeline();
    app.session.recover(&copy_of(&app, &dir)).unwrap();
    app.request_project_switch(crate::project_io::ProjectSwitch::New);
    app.resolve_unsaved_changes(crate::project_io::UnsavedChoice::Discard);
    assert!(app.session.project.timelines.is_empty());
    let found = wait_for(&app, None, 1);
    assert_eq!(found[0].kind, Kind::Unsaved);

    app.open_version(None, &found[0]);
    assert_eq!(app.session.project.timelines.len(), 1);
    app.open_version(None, &found[0]);
    wait_for(&app, None, 2);
}

fn copy_of(app: &VenturiApp, dir: &Path) -> Recovered {
    let file = dir.join("copy.vvproj");
    vv_core::save_project(&app.session.project, &file).unwrap();
    Recovered {
        file,
        project: None,
        name: String::new(),
        saved_at: None,
    }
}
