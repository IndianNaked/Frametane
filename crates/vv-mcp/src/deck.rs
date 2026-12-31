//! The pipe of the Stream Deck plugin. Lines of JSON both ways: the state of
//! the window at every change, and the keys pressed. Only the user can open it.

use std::path::PathBuf;
use std::sync::Arc;

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::windows::named_pipe::NamedPipeServer;
use tokio::sync::{oneshot, watch};

use crate::socket::{PipeListener, accept_or_stop, socket_dir};

/// A client sends short lines: more than this is not one of ours.
const LONGEST_LINE: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FromDeck {
    Line(String),
    /// The keys it held are released.
    Left,
}

type Receive = Arc<dyn Fn(FromDeck) + Send + Sync>;

/// Serves until dropped.
pub struct DeckServer {
    state: watch::Sender<String>,
    shutdown: Option<oneshot::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl DeckServer {
    /// On a pipe named after this process.
    pub fn start(receive: impl Fn(FromDeck) + Send + Sync + 'static) -> std::io::Result<Self> {
        let name = format!("frametane-deck-{}", std::process::id());
        Self::start_at(socket_dir().join(name), Arc::new(receive))
    }

    fn start_at(path: PathBuf, receive: Receive) -> std::io::Result<Self> {
        let (state, states) = watch::channel(String::new());
        let (shutdown, mut stop) = oneshot::channel();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let mut listener = {
            let _context = runtime.enter();
            PipeListener::bind(&path)?
        };
        let thread = std::thread::spawn(move || {
            runtime.block_on(async {
                while let Some(client) =
                    accept_or_stop(async || listener.accept().await, &mut stop).await
                {
                    let (states, receive) = (states.clone(), receive.clone());
                    tokio::spawn(async move {
                        let _ = serve(client, states, &receive).await;
                        receive(FromDeck::Left);
                    });
                }
            });
        });
        Ok(Self {
            state,
            shutdown: Some(shutdown),
            thread: Some(thread),
        })
    }

    /// Sent to every client if it is not what they have.
    pub fn publish(&self, state: String) {
        self.state.send_if_modified(|current| {
            let changed = *current != state;
            *current = state;
            changed
        });
    }
}

impl Drop for DeckServer {
    fn drop(&mut self) {
        if let Some(shutdown) = self.shutdown.take() {
            let _ = shutdown.send(());
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

async fn serve(
    client: NamedPipeServer,
    mut states: watch::Receiver<String>,
    receive: &Receive,
) -> std::io::Result<()> {
    let (from_client, mut to_client) = tokio::io::split(client);
    let mut from_client = BufReader::with_capacity(LONGEST_LINE, from_client);
    let mut line = Vec::new();
    states.mark_changed();
    loop {
        tokio::select! {
            changed = states.changed() => {
                if changed.is_err() {
                    return Ok(());
                }
                let state = states.borrow_and_update().clone();
                if !state.is_empty() {
                    to_client.write_all(format!("{state}\n").as_bytes()).await?;
                }
            }
            read = from_client.fill_buf() => {
                let bytes = read?;
                if bytes.is_empty() {
                    return Ok(());
                }
                let end = bytes.iter().position(|&b| b == b'\n');
                let used = end.map_or(bytes.len(), |end| end + 1);
                line.extend_from_slice(&bytes[..used]);
                from_client.consume(used);
                if line.len() > LONGEST_LINE {
                    return Ok(());
                }
                if end.is_some() {
                    receive(FromDeck::Line(String::from_utf8_lossy(&line).trim().to_owned()));
                    line.clear();
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "tests/deck.rs"]
mod tests;
