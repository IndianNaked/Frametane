use super::*;
use egui::Key;

fn key(key: Key, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

fn mouse(button: egui::PointerButton) -> egui::Event {
    egui::Event::PointerButton {
        pos: egui::Pos2::ZERO,
        button,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    }
}

/// The actions `keymap` commands in the first frame of `event` and in the
/// next, where the key is still held down.
fn commanded_twice(
    keymap: &Keymap,
    modifiers: egui::Modifiers,
    event: egui::Event,
) -> [Vec<Action>; 2] {
    let ctx = egui::Context::default();
    [(); 2].map(|()| {
        let mut input = egui::RawInput::default();
        input.events = vec![egui::Event::ModifiersChanged(modifiers), event.clone()];
        let mut found = Vec::new();
        let mut output = ctx.run_ui(input, |ui| {
            found = ui.input(|i| {
                let all = Action::ALL.iter().copied();
                all.filter(|&a| keymap.commanded(a, i)).collect()
            });
        });
        output.textures_delta.clear();
        found
    })
}

fn commanded(keymap: &Keymap, modifiers: egui::Modifiers, event: egui::Event) -> Vec<Action> {
    let [first, _] = commanded_twice(keymap, modifiers, event);
    first
}

fn saved(entries: &[(&str, &[&str])]) -> BTreeMap<String, Vec<String>> {
    entries
        .iter()
        .map(|(id, keys)| (id.to_string(), keys.iter().map(|k| k.to_string()).collect()))
        .collect()
}

#[test]
fn every_action_has_its_own_id_and_valid_default_keys() {
    let mut ids = std::collections::BTreeSet::new();
    for &action in Action::ALL {
        assert!(ids.insert(action.id()), "{} used twice", action.id());
        assert_eq!(Action::from_id(action.id()), Some(action));
        assert_eq!(
            action.default_shortcuts().len(),
            action.default_keys().len(),
            "{}",
            action.id()
        );
    }
}

#[test]
fn every_category_label_is_translated() {
    for locale in rust_i18n::available_locales!() {
        for category in Category::ALL {
            let key = format!("action_category.{}", category.id());
            assert!(
                crate::_rust_i18n_try_translate(&locale, &key).is_some(),
                "{locale}: {key}"
            );
        }
    }
}

#[test]
fn an_old_default_is_updated_and_a_choice_is_kept() {
    let old = saved(&[
        ("ripple_delete", &["IntlBackslash"]),
        ("exit_compound", &["Alt+Up"]),
        ("split", &["C"]),
    ]);
    let keymap = Keymap::from_saved(old.clone(), 0);
    assert_eq!(
        keymap.shortcuts(Action::RippleDelete),
        Action::RippleDelete.default_shortcuts()
    );
    assert_eq!(keymap.shortcuts(Action::ExitCompound).len(), 1);
    assert_eq!(keymap.shortcuts(Action::Split), &[Shortcut::plain(Key::C)]);
    assert!(
        keymap.shortcuts(Action::RazorTool).is_empty(),
        "a new default never takes a key in use"
    );

    let keymap = Keymap::from_saved(old, KEYMAP_VERSION);
    assert_eq!(keymap.shortcuts(Action::RippleDelete).len(), 1);
}

#[test]
fn a_saved_keymap_loads_the_same() {
    let mut keymap = Keymap::default();
    keymap.assign(Action::RazorTool, None, Shortcut::plain(Trigger::Mouse5));
    keymap.remove(Action::Split, 0);
    assert_eq!(
        Keymap::from_saved(keymap.to_saved(), KEYMAP_VERSION),
        keymap
    );
}

#[test]
fn a_side_button_of_the_mouse_is_a_shortcut() {
    let none = egui::Modifiers::NONE;
    let back = mouse(egui::PointerButton::Extra1);
    assert_eq!(
        commanded(&Keymap::default(), none, back),
        [Action::ExitCompound]
    );
    assert_eq!(
        Shortcut::captured(&mouse(egui::PointerButton::Extra2)),
        Some(Shortcut::plain(Trigger::Mouse5))
    );
    assert_eq!(
        Shortcut::captured(&mouse(egui::PointerButton::Primary)),
        None
    );
}

#[test]
fn held_keys_repeat_only_steps() {
    let keymap = Keymap::default();
    let none = egui::Modifiers::NONE;
    assert_eq!(
        commanded_twice(&keymap, none, key(Key::N, none)),
        [vec![Action::ToggleSnapping], vec![]]
    );
    assert_eq!(
        commanded_twice(&keymap, none, key(Key::Period, none)),
        [vec![Action::NudgeRight], vec![Action::NudgeRight]]
    );
}

#[test]
fn shift_on_a_symbol_goes_to_the_action_that_asks_for_it() {
    let mut keymap = Keymap::default();
    let shift = egui::Modifiers::SHIFT;
    assert_eq!(
        commanded(&keymap, shift, key(Key::Comma, shift)),
        [Action::NudgeLeft]
    );
    let with_shift = Shortcut::plain(Key::Comma).shifted();
    keymap.assign(Action::NudgeLeft10, None, with_shift);
    assert_eq!(
        commanded(&keymap, shift, key(Key::Comma, shift)),
        [Action::NudgeLeft10]
    );
}

#[test]
fn a_reset_takes_the_default_keys_back() {
    let mut keymap = Keymap::default();
    keymap.assign(Action::Split, Some(0), Shortcut::plain(Key::C));
    assert!(!keymap.is_default(Action::RazorTool));
    assert_eq!(keymap.reset(Action::RazorTool), [Action::Split]);
    assert!(keymap.is_default(Action::RazorTool));
    assert!(keymap.shortcuts(Action::Split).is_empty());
}
