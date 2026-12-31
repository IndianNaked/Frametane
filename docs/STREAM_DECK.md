# Stream Deck

Frametane has a plugin for the Elgato Stream Deck app (Windows, 6.4 or later).
Every command of **Settings > Keyboard shortcuts** is an action of its own, and
runs in Frametane directly: no key is pressed, so shortcuts can change and
another program can be in front.

## Install

1. In Frametane, open **Settings > Integrations** and choose **Install the
   plugin**. The Stream Deck app asks to confirm.
2. In the Stream Deck app, drag commands from the **Frametane** group onto the
   keys. Titles and pictures can be changed as for any other action.

After an update with new commands the same page offers **Update the plugin**.

## What the keys do

- Commands that turn on and off (tools, snapping, playback, panels, mute, solo,
  lock) light up while they are on, however they were changed.
- Holding a key repeats the commands that repeat on the keyboard, such as the
  nudges and the volume.
- With several Frametane windows, the one used last gets the key. With none, the
  key shows a warning.
- Open menus and the project manager ignore the keys, as they do shortcuts.

Dials and the touch strip of the Stream Deck + have no actions yet.

## How it works

`frametane-streamdeck.exe` (`crates/vv-streamdeck`) is started by the Stream Deck
app and connects to the named pipe `frametane-deck-<pid>` of each window, which
only the same Windows user can open. No network port is opened by Frametane.
Lines of JSON go both ways: `{"down":"split"}` and `{"up":"split"}` to the window,
and its state back, `{"focused":true,"toggles":{"razor_tool":false,…}}`.

The manifest and the pictures are made from the list of commands in `keymap.rs`
by `crates/vv-app/src/stream_deck_plugin.rs`: a new command is an action with
nothing else to do. A new command that turns on and off also goes in `toggles`
and `is_toggle` in `stream_deck.rs`.
