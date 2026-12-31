use super::*;

fn set(actions: &[Action]) -> BTreeSet<Action> {
    actions.iter().copied().collect()
}

#[test]
fn only_known_commands_are_read() {
    let down = Press::Down(Action::SplitAll);
    assert_eq!(read(r#"{"down":"split_all"}"#), Some(down));
    assert_eq!(read(r#"{"up":"undo"}"#), Some(Press::Up(Action::Undo)));
    for line in ["", "{}", "[]", r#"{"down":"format_disk"}"#, r#"{"down":3}"#] {
        assert_eq!(read(line), None);
    }
}

#[test]
fn a_tap_between_two_frames_counts_once() {
    let (mut keys, now) = (Keys::default(), Instant::now());
    let tap = [
        (now, Press::Down(Action::StepForward)),
        (now, Press::Up(Action::StepForward)),
    ];
    let frame = keys.advance(tap, now);
    assert_eq!(frame.pressed, set(&[Action::StepForward]));
    assert_eq!(frame.down, set(&[Action::StepForward]));
    assert_eq!(keys.advance([], now), Pressed::default());
}

#[test]
fn a_held_key_repeats_only_where_that_is_of_use() {
    let (mut keys, start) = (Keys::default(), Instant::now());
    let down = [Action::VolumeUp, Action::Split].map(|a| (start, Press::Down(a)));
    keys.advance(down, start);
    assert!(
        keys.advance([], start + REPEAT_AFTER / 2)
            .pressed
            .is_empty()
    );
    assert_eq!(keys.next_repeat(), Some(start + REPEAT_AFTER));
    let frame = keys.advance([], start + REPEAT_AFTER);
    assert_eq!(frame.pressed, set(&[Action::VolumeUp]));
    assert_eq!(frame.down, set(&[Action::VolumeUp, Action::Split]));
    keys.advance([(start, Press::AllUp)], start + REPEAT_AFTER);
    assert_eq!(keys.next_repeat(), None);
}

#[test]
fn an_old_press_is_forgotten() {
    let (mut keys, start) = (Keys::default(), Instant::now());
    let frame = keys.advance([(start, Press::Down(Action::Delete))], start + STALE);
    assert_eq!(frame, Pressed::default());
}

#[test]
fn the_toggles_are_those_with_a_second_picture() {
    let told: BTreeSet<Action> = VenturiApp::default()
        .toggles()
        .into_iter()
        .map(|(action, _)| action)
        .collect();
    let pictured = Action::ALL.iter().copied().filter(|&a| is_toggle(a));
    assert_eq!(told, pictured.collect());
}

#[cfg(windows)]
#[test]
fn a_key_runs_its_command_even_while_typing() {
    use std::io::Write;
    let mut app = VenturiApp::default();
    let ctx = egui::Context::default();
    app.serve_stream_deck(&ctx);
    let pipe = format!(r"\\.\pipe\frametane-deck-{}", std::process::id());
    let mut pipe = std::fs::OpenOptions::new().write(true).open(pipe).unwrap();
    pipe.write_all(b"{\"down\":\"razor_tool\"}\n{\"down\":\"slip_tool\"}\n")
        .unwrap();
    pipe.write_all(b"{\"down\":\"toggle_snapping\"}\n").unwrap();

    let snapping = app.snapping_enabled;
    let mut text = String::new();
    let deadline = Instant::now() + Duration::from_secs(1);
    while app.snapping_enabled == snapping && Instant::now() < deadline {
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            ui.text_edit_singleline(&mut text).request_focus();
            app.handle_shortcuts(ui);
        });
        output.textures_delta.clear();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_ne!(app.snapping_enabled, snapping);
    assert_ne!(app.timeline_state.tool, TimelineTool::Select);
}
