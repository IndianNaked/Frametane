use super::*;
use crate::project_io::{ProjectSwitch, UnsavedChoice};

fn frame(app: &mut VenturiApp) {
    let mut output = egui::Context::default().run_ui(egui::RawInput::default(), |ui| {
        app.show_update_notice(ui.ctx());
    });
    output.textures_delta.clear();
}

#[test]
fn looking_at_startup_shows_nothing_unless_there_is_news() {
    let (tx, rx) = mpsc::channel();
    let mut app = VenturiApp::default();
    app.updater = Some(Updater {
        stage: Stage::Checking(rx),
        shown: false,
    });
    frame(&mut app);
    tx.send(Err("offline".into())).unwrap();
    frame(&mut app);
    let updater = app.updater.as_ref().unwrap();
    assert!(matches!(updater.stage, Stage::Failed(_)) && !updater.shown);
}

#[test]
fn a_build_that_is_no_release_does_not_look_for_one() {
    let mut app = VenturiApp::default();
    app.look_for_update(&egui::Context::default());
    assert!(app.updater.is_none());
}

#[test]
fn staying_in_the_project_gives_up_the_restart() {
    let mut app = VenturiApp::default();
    app.restart_to_update = true;
    app.pending_project_switch = Some(ProjectSwitch::Quit);
    app.resolve_unsaved_changes(UnsavedChoice::Cancel);
    assert!(!app.restart_to_update && !app.quit_confirmed);
}
