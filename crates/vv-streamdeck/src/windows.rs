//! The connections: one to the Stream Deck app, one to each Frametane window.

use std::collections::HashMap;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::windows::named_pipe::ClientOptions;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio_tungstenite::tungstenite::Message;

use crate::deck::{Deck, Editor, EditorState, Output};

const PIPES: &str = r"\\.\pipe\";
const PREFIX: &str = "frametane-deck-";
const LOOK_EVERY: Duration = Duration::from_millis(1000);

enum FromEditor {
    Said(Editor, EditorState),
    Left(Editor),
}

/// The value after `-name` in the command line of the Stream Deck app.
fn argument(name: &str) -> Option<String> {
    let mut args = std::env::args().skip_while(|arg| arg.trim_start_matches('-') != name);
    args.nth(1)
}

pub fn run() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build();
    if let Ok(runtime) = runtime {
        runtime.block_on(serve());
    }
}

/// Until the Stream Deck app closes the connection.
async fn serve() -> Option<()> {
    let (port, uuid) = (argument("port")?, argument("pluginUUID")?);
    let register = serde_json::json!({ "event": argument("registerEvent")?, "uuid": uuid });
    let url = format!("ws://127.0.0.1:{port}");
    let (mut socket, _) = tokio_tungstenite::connect_async(url).await.ok()?;
    socket
        .send(Message::text(register.to_string()))
        .await
        .ok()?;

    let mut deck = Deck::default();
    let mut editors: HashMap<Editor, UnboundedSender<String>> = HashMap::new();
    let (to_us, mut from_editors) = unbounded_channel();
    let mut look = tokio::time::interval(LOOK_EVERY);
    loop {
        let outputs = tokio::select! {
            message = socket.next() => match message?.ok()? {
                Message::Text(text) => deck.stream_deck_said(&text),
                Message::Close(_) => return None,
                _ => Vec::new(),
            },
            Some(message) = from_editors.recv() => match message {
                FromEditor::Said(editor, state) => deck.editor_said(editor, state),
                FromEditor::Left(editor) => {
                    editors.remove(&editor);
                    deck.editor_left(editor)
                }
            },
            _ = look.tick() => {
                for editor in running_editors() {
                    editors.entry(editor).or_insert_with(|| {
                        let (to_editor, lines) = unbounded_channel();
                        tokio::spawn(talk(editor, lines, to_us.clone()));
                        to_editor
                    });
                }
                Vec::new()
            }
        };
        for output in outputs {
            match output {
                Output::ToStreamDeck(value) => {
                    socket.send(Message::text(value.to_string())).await.ok()?;
                }
                Output::ToEditor(editor, value) => {
                    if let Some(lines) = editors.get(&editor) {
                        let _ = lines.send(format!("{value}\n"));
                    }
                }
            }
        }
    }
}

fn running_editors() -> Vec<Editor> {
    let Ok(pipes) = std::fs::read_dir(PIPES) else {
        return Vec::new();
    };
    pipes
        .flatten()
        .filter_map(|pipe| {
            let name = pipe.file_name();
            name.to_str()?.strip_prefix(PREFIX)?.parse().ok()
        })
        .collect()
}

async fn talk(
    editor: Editor,
    mut lines: UnboundedReceiver<String>,
    to_us: UnboundedSender<FromEditor>,
) {
    if let Ok(pipe) = ClientOptions::new().open(format!("{PIPES}{PREFIX}{editor}")) {
        let (from_pipe, mut to_pipe) = tokio::io::split(pipe);
        let mut states = BufReader::new(from_pipe).lines();
        loop {
            tokio::select! {
                state = states.next_line() => {
                    let Ok(Some(state)) = state else { break };
                    if let Ok(state) = serde_json::from_str(&state) {
                        let _ = to_us.send(FromEditor::Said(editor, state));
                    }
                }
                Some(line) = lines.recv() => {
                    if to_pipe.write_all(line.as_bytes()).await.is_err() {
                        break;
                    }
                }
            }
        }
    }
    let _ = to_us.send(FromEditor::Left(editor));
}
