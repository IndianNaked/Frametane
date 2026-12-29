use super::*;

fn found(page: &ShortcutsPage, keymap: &Keymap) -> Vec<Action> {
    Category::ALL
        .iter()
        .flat_map(|&c| c.actions().iter().map(move |&a| (c, a)))
        .filter(|&(c, a)| page.shows(keymap, c, a))
        .map(|(_, a)| a)
        .collect()
}

fn press(page: &mut ShortcutsPage, keymap: &mut Keymap, key: egui::Key) -> bool {
    let ctx = egui::Context::default();
    let mut input = egui::RawInput::default();
    input.events.push(egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    let mut changed = false;
    let mut output = ctx.run_ui(input, |ui| changed = page.capture_key(ui.ctx(), keymap));
    output.textures_delta.clear();
    changed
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
    assert!(!press(&mut page, &mut keymap, egui::Key::T));
    assert!(!page.is_capturing());
    assert_eq!(keymap, Keymap::default());
    assert_eq!(found(&page, &keymap), [Action::Split, Action::SplitAll]);
}

#[test]
fn a_taken_key_moves_and_is_reported() {
    let mut keymap = Keymap::default();
    let mut page = ShortcutsPage {
        capture: Some(Capture::Assign {
            action: Action::MuteV1,
            slot: None,
        }),
        ..Default::default()
    };
    assert!(press(&mut page, &mut keymap, egui::Key::C));
    assert!(page.notice.is_some());
    page.shown = Shown::Changed;
    assert_eq!(found(&page, &keymap), [Action::RazorTool, Action::MuteV1]);
}

#[test]
fn escape_cancels() {
    let mut keymap = Keymap::default();
    let mut page = ShortcutsPage {
        capture: Some(Capture::Assign {
            action: Action::Split,
            slot: Some(0),
        }),
        ..Default::default()
    };
    assert!(!press(&mut page, &mut keymap, egui::Key::Escape));
    assert!(!page.is_capturing());
    assert_eq!(keymap, Keymap::default());
}
