use super::*;
use vv_media::test_support::TempDir;

fn manager(app: &VenturiApp) -> &ProjectManager {
    app.project_manager.as_ref().unwrap()
}

fn form(app: &mut VenturiApp, folder: &Path, name: &str, fps: i32) {
    app.project_manager.as_mut().unwrap().new = Some(NewProject {
        name: name.into(),
        folder: folder.display().to_string(),
        edit: FormatEdit::new(TimelineFormat {
            fps: Rational::new(fps, 1),
            resolution: (2560, 1440),
        }),
        focus: false,
    });
}

fn at_the_manager(recent: &[PathBuf]) -> VenturiApp {
    let mut app = VenturiApp::default();
    app.settings.recent_projects = recent.to_vec();
    app.open_project_manager();
    app
}

fn run_frame(app: &mut VenturiApp) -> bool {
    let mut shown = false;
    let mut output = egui::Context::default().run_ui(egui::RawInput::default(), |ui| {
        shown = app.show_project_manager(ui);
    });
    output.textures_delta.clear();
    shown
}

#[test]
fn a_new_project_is_saved_with_its_timeline_and_opens_the_editor() {
    let dir = TempDir::new("vv-manager-create");
    let folder = dir.join("new folder");
    let mut app = at_the_manager(&[]);
    assert!(run_frame(&mut app));
    form(&mut app, &folder, "Montage", 144);
    app.project_manager_act(Act::Create);
    let path = folder.join("Montage.vvproj");
    assert_eq!(app.session.path(), Some(path.as_path()));
    assert!(!app.has_unsaved_changes());
    assert_eq!(app.settings.recent_projects, std::slice::from_ref(&path));
    assert!(!run_frame(&mut app));

    let saved = vv_core::load_project(&path).unwrap();
    let timeline = saved.timelines.values().next().unwrap();
    assert_eq!(timeline.fps, Rational::new(144, 1));
    assert_eq!(timeline.resolution, (2560, 1440));
}

#[test]
fn a_new_project_never_replaces_one_there_is() {
    let dir = TempDir::new("vv-manager-taken");
    let path = dir.join("Montage.vvproj");
    std::fs::write(&path, b"mine").unwrap();
    let mut app = at_the_manager(&[]);
    form(&mut app, &dir, "Montage", 60);
    app.project_manager_act(Act::Create);
    assert_eq!(std::fs::read(&path).unwrap(), b"mine");
    assert!(app.session.path().is_none() && app.project_manager.is_some());
    assert_eq!(free_name(&dir, "Montage"), "Montage 2");
}

#[test]
fn removing_from_the_list_leaves_the_file() {
    let dir = TempDir::new("vv-manager-remove");
    let path = dir.join("a.vvproj");
    vv_core::save_project(&vv_core::Project::default(), &path).unwrap();
    let mut app = at_the_manager(std::slice::from_ref(&path));
    app.project_manager_act(Act::Remove(path.clone()));
    assert!(app.settings.recent_projects.is_empty() && manager(&app).entries.is_empty());
    assert!(path.exists());
}

#[test]
fn a_rename_moves_the_file_and_never_over_another() {
    let dir = TempDir::new("vv-manager-rename");
    let paths = ["a", "b"].map(|name| dir.join(format!("{name}.vvproj")));
    for path in &paths {
        vv_core::save_project(&vv_core::Project::default(), path).unwrap();
    }
    let mut app = at_the_manager(&paths);
    let rename = |app: &mut VenturiApp, name: &str| {
        app.project_manager_act(Act::Rename(paths[0].clone()));
        let form = app.project_manager.as_mut().unwrap().rename.as_mut();
        form.unwrap().name = name.into();
        app.project_manager_act(Act::CommitRename);
    };
    rename(&mut app, "b");
    assert!(manager(&app).rename.as_ref().unwrap().error.is_some());
    assert!(paths[0].exists());
    rename(&mut app, "x/y");
    assert!(paths[0].exists());
    rename(&mut app, "Final");
    let new = dir.join("Final.vvproj");
    assert!(new.exists() && !paths[0].exists());
    assert_eq!(app.settings.recent_projects, [new, paths[1].clone()]);
    assert_eq!(manager(&app).entries[0].name, "Final");
}

#[test]
fn a_project_open_elsewhere_is_not_renamed() {
    let dir = TempDir::new("vv-manager-rename-open");
    let path = dir.join("a.vvproj");
    let mut other = vv_session::Session::default();
    other.save_to(&path).unwrap();
    assert!(vv_session::rename_project(&path, "b").is_err());
    assert!(path.exists());
    drop(other);
    assert!(vv_session::rename_project(&path, "A").is_ok());
}

#[test]
fn the_list_is_searched_and_sorted() {
    let dir = TempDir::new("vv-manager-list");
    let paths = ["Zeta", "alpha", "Mid"].map(|name| dir.join(format!("{name}.vvproj")));
    for (age, path) in paths.iter().enumerate() {
        let file = std::fs::File::create(path).unwrap();
        let time = SystemTime::now() - Duration::from_secs(1000 - 100 * age as u64);
        file.set_modified(time).unwrap();
    }
    let mut app = at_the_manager(&paths);
    let manager = app.project_manager.as_mut().unwrap();
    assert_eq!(manager.shown(), [0, 1, 2]);
    manager.sort = Sort::Name;
    assert_eq!(manager.shown(), [1, 2, 0]);
    manager.sort = Sort::Modified;
    assert_eq!(manager.shown(), [2, 1, 0]);
    manager.search = "ALPHA ".into();
    assert_eq!(manager.shown(), [1]);
}

#[test]
fn leaving_the_editor_for_the_manager_asks_about_unsaved_work() {
    let mut app = VenturiApp::default();
    app.ensure_timeline();
    app.request_project_switch(ProjectSwitch::Manager);
    assert!(app.project_manager.is_none());
    app.resolve_unsaved_changes(crate::project_io::UnsavedChoice::Discard);
    assert!(app.project_manager.is_some() && app.timeline_id.is_none());
    assert!(run_frame(&mut app));
    app.ensure_timeline();
    assert!(
        !run_frame(&mut app),
        "a project appeared: the editor's turn"
    );
}

#[test]
fn a_poster_shows_the_project_and_is_made_again_when_it_changes() {
    let dir = TempDir::new("vv-manager-poster");
    let path = dir.join("a.vvproj");
    let mut app = VenturiApp::default();
    let id = app.create_timeline("T".into(), Rational::new(120, 1), (1920, 1080));
    let mut clip = vv_core::Clip::from_source_range(
        vv_core::ClipId(900),
        vv_core::ClipSource::SolidColor,
        0,
        240,
        0,
        Rational::one(),
    );
    clip.effects.color = Some(vv_core::Keyframed::constant(vv_core::Rgba::gray(1.0)));
    app.session.apply(Box::new(vv_core::InsertClip {
        timeline: id,
        track_index: 0,
        clip,
    }));
    app.session.save_to(&path).unwrap();
    let ctx = egui::Context::default();
    let posters = Posters::spawn(ctx);
    posters.enqueue(path.clone());
    let mut ready = HashMap::new();
    while ready.is_empty() {
        posters.drain(&mut ready);
        std::thread::sleep(Duration::from_millis(5));
    }
    let poster = ready.remove(&path).unwrap();
    let text = project_posters::details_text(&poster.details.unwrap());
    assert_eq!(text, "1920×1080 · 120 fps · 0:02");
    let picture = poster.picture.unwrap();
    assert_eq!(picture.size, [480, 270]);
    assert!(picture.pixels[1000].r() > 200);
    project_posters::forget(&path);
}

#[test]
fn names_that_are_not_files_are_refused() {
    for bad in ["", "a/b", "a:b", "con", "COM1.x", "a.", "..", "a\nb"] {
        assert!(name_error(bad).is_some(), "{bad:?}");
    }
    for good in ["My project", "clip.final", "Ünïcode 剪辑", "console"] {
        assert!(name_error(good).is_none(), "{good:?}");
    }
}

#[test]
fn dates_are_those_of_the_calendar() {
    let at = |days: u64| date(SystemTime::UNIX_EPOCH + Duration::from_secs(days * 86400));
    assert_eq!(at(0), "1970-01-01");
    assert_eq!(at(11_016), "2000-02-29");
    assert_eq!(at(20_816), "2026-12-29");
}

#[cfg(windows)]
#[test]
fn explorer_selects_the_file_or_opens_its_folder() {
    let file = std::env::current_exe().unwrap();
    let slashes = file.display().to_string().replace('\\', "/");
    assert_eq!(
        explorer_argument(Path::new(&slashes)),
        format!("/select,\"{}\"", file.display())
    );
    let folder = file.parent().unwrap();
    assert_eq!(
        explorer_argument(&folder.join("not yet.mp4")),
        format!("\"{}\"", folder.display())
    );
}
