//! The program behind Frametane's Stream Deck plugin: the Stream Deck app
//! starts it and talks to it over a WebSocket, and it passes the keys on to
//! the Frametane windows over their named pipes.

#![windows_subsystem = "windows"]

mod deck;
#[cfg(windows)]
mod windows;

fn main() {
    #[cfg(windows)]
    windows::run();
}
