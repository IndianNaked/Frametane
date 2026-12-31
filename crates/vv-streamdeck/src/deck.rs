//! What each key does and shows, apart from any connection.
#![cfg_attr(not(windows), allow(dead_code))]

use std::collections::{BTreeMap, HashMap};

use serde::Deserialize;
use serde_json::{Value, json};

/// Process id of a Frametane window.
pub type Editor = u32;

/// What a Frametane window says of itself, at every change.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct EditorState {
    #[serde(default)]
    pub focused: bool,
    /// The commands that are on or off, by id.
    #[serde(default)]
    pub toggles: HashMap<String, bool>,
}

#[derive(Debug, PartialEq)]
pub enum Output {
    ToStreamDeck(Value),
    ToEditor(Editor, Value),
}

#[derive(Default)]
pub struct Deck {
    /// Command of each visible key, by its Stream Deck context.
    keys: BTreeMap<String, String>,
    /// Which editor each held key was sent to.
    held: HashMap<String, Editor>,
    /// The one used last at the end.
    editors: Vec<(Editor, EditorState)>,
}

#[derive(Deserialize)]
struct Event {
    event: String,
    #[serde(default)]
    action: String,
    #[serde(default)]
    context: String,
}

/// `com.frametane.deck.split-all` is `split_all`: action ids have no `_`.
fn command_of(action: &str) -> Option<String> {
    let (_, name) = action.rsplit_once('.')?;
    Some(name.replace('-', "_"))
}

impl Deck {
    pub fn stream_deck_said(&mut self, text: &str) -> Vec<Output> {
        let Ok(event) = serde_json::from_str::<Event>(text) else {
            return Vec::new();
        };
        let Some(command) = command_of(&event.action) else {
            return Vec::new();
        };
        match event.event.as_str() {
            "willAppear" => {
                self.keys.insert(event.context.clone(), command);
                self.show(&event.context).into_iter().collect()
            }
            "willDisappear" => {
                self.keys.remove(&event.context);
                // Its release would never come.
                self.release(&event.context, &command)
            }
            "keyDown" => match self.editors.last() {
                Some(&(editor, _)) => {
                    self.held.insert(event.context, editor);
                    vec![Output::ToEditor(editor, json!({ "down": command }))]
                }
                None => vec![Output::ToStreamDeck(
                    json!({ "event": "showAlert", "context": event.context }),
                )],
            },
            "keyUp" => {
                let mut outputs = self.release(&event.context, &command);
                // The Stream Deck app may have changed the picture by itself.
                outputs.extend(self.show(&event.context));
                outputs
            }
            _ => Vec::new(),
        }
    }

    pub fn editor_said(&mut self, editor: Editor, state: EditorState) -> Vec<Output> {
        let current = self.editors.iter().position(|&(e, _)| e == editor);
        match current {
            Some(index) if !state.focused => self.editors[index].1 = state,
            _ => {
                if let Some(index) = current {
                    self.editors.remove(index);
                }
                // A window just opened in the background is not the one in use.
                let index = if state.focused { self.editors.len() } else { 0 };
                self.editors.insert(index, (editor, state));
            }
        }
        self.show_all()
    }

    pub fn editor_left(&mut self, editor: Editor) -> Vec<Output> {
        self.editors.retain(|&(e, _)| e != editor);
        self.held.retain(|_, e| *e != editor);
        self.show_all()
    }

    fn release(&mut self, context: &str, command: &str) -> Vec<Output> {
        self.held
            .remove(context)
            .map(|editor| Output::ToEditor(editor, json!({ "up": command })))
            .into_iter()
            .collect()
    }

    fn show_all(&self) -> Vec<Output> {
        self.keys.keys().filter_map(|key| self.show(key)).collect()
    }

    /// Lights the key of a command that is on.
    fn show(&self, context: &str) -> Option<Output> {
        let command = self.keys.get(context)?;
        let on = match self.editors.last() {
            Some((_, state)) => *state.toggles.get(command)?,
            None => false,
        };
        Some(Output::ToStreamDeck(json!({
            "event": "setState",
            "context": context,
            "payload": { "state": u8::from(on) },
        })))
    }
}

#[cfg(test)]
#[path = "tests/deck.rs"]
mod tests;
