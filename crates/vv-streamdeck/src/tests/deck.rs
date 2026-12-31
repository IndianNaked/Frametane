use super::*;

fn event(name: &str, action: &str, context: &str) -> String {
    json!({ "event": name, "action": format!("com.frametane.deck.{action}"), "context": context })
        .to_string()
}

fn state(focused: bool, toggles: &[(&str, bool)]) -> EditorState {
    EditorState {
        focused,
        toggles: toggles.iter().map(|&(id, on)| (id.into(), on)).collect(),
    }
}

fn lit(context: &str, state: u8) -> Output {
    Output::ToStreamDeck(
        json!({ "event": "setState", "context": context, "payload": { "state": state } }),
    )
}

#[test]
fn a_key_goes_to_the_window_used_last() {
    let mut deck = Deck::default();
    deck.editor_said(1, state(true, &[]));
    deck.editor_said(2, state(false, &[]));
    assert_eq!(
        deck.stream_deck_said(&event("keyDown", "split-all", "k")),
        [Output::ToEditor(1, json!({ "down": "split_all" }))]
    );
    deck.editor_said(1, state(false, &[]));
    deck.editor_said(2, state(true, &[]));
    assert_eq!(
        deck.stream_deck_said(&event("keyUp", "split-all", "k")),
        [Output::ToEditor(1, json!({ "up": "split_all" }))],
        "released where it was pressed"
    );
    deck.editor_said(2, state(false, &[]));
    assert_eq!(
        deck.stream_deck_said(&event("keyDown", "undo", "k")),
        [Output::ToEditor(2, json!({ "down": "undo" }))],
        "also with another program in front"
    );
}

#[test]
fn without_frametane_the_key_warns() {
    let mut deck = Deck::default();
    deck.editor_said(1, state(true, &[]));
    deck.editor_left(1);
    assert_eq!(
        deck.stream_deck_said(&event("keyDown", "undo", "k")),
        [Output::ToStreamDeck(
            json!({ "event": "showAlert", "context": "k" })
        )]
    );
}

#[test]
fn keys_show_what_is_on() {
    let mut deck = Deck::default();
    deck.stream_deck_said(&event("willAppear", "toggle-snapping", "a"));
    deck.stream_deck_said(&event("willAppear", "split", "b"));
    let on = [("toggle_snapping", true)];
    assert_eq!(deck.editor_said(1, state(true, &on)), [lit("a", 1)]);
    assert_eq!(
        deck.stream_deck_said(&event("keyUp", "toggle-snapping", "a")),
        [lit("a", 1)]
    );
    assert_eq!(deck.editor_left(1), [lit("a", 0), lit("b", 0)]);
}

#[test]
fn a_key_that_goes_away_while_held_is_released() {
    let mut deck = Deck::default();
    deck.editor_said(1, state(true, &[]));
    deck.stream_deck_said(&event("willAppear", "volume-up", "k"));
    deck.stream_deck_said(&event("keyDown", "volume-up", "k"));
    assert_eq!(
        deck.stream_deck_said(&event("willDisappear", "volume-up", "k")),
        [Output::ToEditor(1, json!({ "up": "volume_up" }))]
    );
}

#[test]
fn noise_is_ignored() {
    let mut deck = Deck::default();
    for text in [
        "",
        "{}",
        "[1]",
        r#"{"event":"deviceDidConnect","device":"x"}"#,
    ] {
        assert!(deck.stream_deck_said(text).is_empty());
    }
}
