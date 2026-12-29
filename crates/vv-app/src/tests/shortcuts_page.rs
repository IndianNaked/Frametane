use super::*;

fn found(page: &ShortcutsPage, keymap: &Keymap) -> Vec<Action> {
    Category::ALL
        .iter()
        .flat_map(|&c| c.actions().iter().map(move |&a| (c, a)))
        .filter(|&(c, a)| page.shows(keymap, c, a))
        .map(|(_, a)| a)
        .collect()
}

fn press(page: &mut ShortcutsPage, keymap: &mut Keymap, keys: &[egui::Key]) -> bool {
    let ctx = egui::Context::default();
    let mut input = egui::RawInput::default();
    input
        .events
        .extend(keys.iter().map(|&key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }));
    let mut changed = false;
    let mut output = ctx.run_ui(input, |ui| changed = page.capture_key(ui.ctx(), keymap));
    output.textures_delta.clear();
    changed
}

fn recording(action: Action, add: bool) -> ShortcutsPage {
    ShortcutsPage {
        capture: Some(Capture::Record { action, add }),
        ..Default::default()
    }
}

#[test]
fn the_search_finds_by_the_words_of_the_name() {
    let keymap = Keymap::default();
    let mut page = ShortcutsPage::default();
    assert_eq!(found(&page, &keymap).len(), Action::ALL.len());
    page.query = "  TOOL razor ".into();
    assert_eq!(found(&page, &keymap), [Action::RazorTool]);
}

#[test]
fn find_by_key_shows_every_action_of_that_key() {
    let mut keymap = Keymap::default();
    let mut page = ShortcutsPage {
        capture: Some(Capture::Find),
        ..Default::default()
    };
    assert!(!press(&mut page, &mut keymap, &[egui::Key::T]));
    assert!(!page.is_capturing());
    assert_eq!(keymap, Keymap::default());
    assert_eq!(found(&page, &keymap), [Action::Split, Action::SplitAll]);
}

#[test]
fn a_taken_key_moves_and_is_reported() {
    let mut keymap = Keymap::default();
    let mut page = ShortcutsPage {
        capture: Some(Capture::Record {
            action: Action::MuteV1,
            add: false,
        }),
        ..Default::default()
    };
    assert!(press(&mut page, &mut keymap, &[egui::Key::C]));
    assert!(page.notice.is_some());
    page.shown = Shown::Changed;
    assert_eq!(found(&page, &keymap), [Action::RazorTool, Action::MuteV1]);
}

#[test]
fn a_recorded_key_replaces_the_others_unless_adding() {
    let mut keymap = Keymap::default();
    assert_eq!(keymap.shortcuts(Action::Delete).len(), 2);
    let mut page = recording(Action::Delete, false);
    assert!(press(&mut page, &mut keymap, &[egui::Key::F9]));
    let f9 = Shortcut::plain(egui::Key::F9);
    assert_eq!(keymap.shortcuts(Action::Delete), &[f9]);

    let mut page = recording(Action::Delete, true);
    assert!(press(&mut page, &mut keymap, &[egui::Key::F10]));
    let f10 = Shortcut::plain(egui::Key::F10);
    assert_eq!(keymap.shortcuts(Action::Delete), &[f9, f10]);
}

#[test]
fn escape_and_delete_unbind() {
    for key in [egui::Key::Escape, egui::Key::Delete] {
        let mut keymap = Keymap::default();
        let mut page = recording(Action::Split, false);
        assert!(press(&mut page, &mut keymap, &[key]));
        assert!(!page.is_capturing());
        assert!(keymap.shortcuts(Action::Split).is_empty());
        assert!(!keymap.shortcuts(Action::Delete).is_empty());
    }
}

#[test]
fn the_windows_key_is_not_recorded() {
    let mut keymap = Keymap::default();
    let mut page = recording(Action::Split, false);
    let windows = egui::Key::SuperLeft;
    assert!(!press(&mut page, &mut keymap, &[windows]));
    assert!(!press(&mut page, &mut keymap, &[windows, egui::Key::K]));
    assert!(page.is_capturing());
    assert_eq!(keymap, Keymap::default());
}
