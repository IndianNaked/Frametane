//! Stream Deck keys: they run commands as the keyboard shortcuts do, without
//! any key press, and show which ones are on.
#![cfg_attr(not(windows), allow(dead_code))]

use std::collections::{BTreeMap, BTreeSet};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use vv_core::TrackKind;

use super::*;
use crate::settings::PreviewResolution;
use timeline_ui::TimelineTool;

/// A window that was not being drawn does not catch up on old presses.
const STALE: Duration = Duration::from_secs(2);
const REPEAT_AFTER: Duration = Duration::from_millis(400);
const REPEAT_EVERY: Duration = Duration::from_millis(60);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Press {
    Down(Action),
    Up(Action),
    AllUp,
}

#[derive(Deserialize)]
struct Line {
    down: Option<String>,
    up: Option<String>,
}

fn read(line: &str) -> Option<Press> {
    let line: Line = serde_json::from_str(line).ok()?;
    match (line.down, line.up) {
        (Some(id), _) => Action::from_id(&id).map(Press::Down),
        (_, Some(id)) => Action::from_id(&id).map(Press::Up),
        _ => None,
    }
}

/// What the deck does in one frame.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Pressed {
    pub(crate) pressed: BTreeSet<Action>,
    /// Also those pressed and released since the last frame.
    pub(crate) down: BTreeSet<Action>,
}

/// The keys held down, with when each is next to repeat.
#[derive(Default)]
struct Keys(BTreeMap<Action, Instant>);

impl Keys {
    fn advance(
        &mut self,
        presses: impl IntoIterator<Item = (Instant, Press)>,
        now: Instant,
    ) -> Pressed {
        let mut frame = Pressed::default();
        for (at, press) in presses {
            match press {
                Press::Down(action) => {
                    if now.duration_since(at) < STALE {
                        frame.pressed.insert(action);
                        self.0.insert(action, now + REPEAT_AFTER);
                    }
                }
                Press::Up(action) => {
                    self.0.remove(&action);
                }
                Press::AllUp => self.0.clear(),
            }
        }
        for (&action, next) in &mut self.0 {
            if action.repeats() && now >= *next {
                frame.pressed.insert(action);
                *next = now + REPEAT_EVERY;
            }
        }
        frame.down = self
            .0
            .keys()
            .copied()
            .chain(frame.pressed.iter().copied())
            .collect();
        frame
    }

    fn next_repeat(&self) -> Option<Instant> {
        let repeating = self.0.iter().filter(|(action, _)| action.repeats());
        repeating.map(|(_, &next)| next).min()
    }
}

pub(crate) struct StreamDeck {
    #[cfg(windows)]
    server: vv_mcp::DeckServer,
    presses: mpsc::Receiver<(Instant, Press)>,
    keys: Keys,
}

/// What the plugin is told: see `EditorState` in `vv-streamdeck`.
#[derive(Serialize)]
struct State {
    focused: bool,
    toggles: BTreeMap<&'static str, bool>,
}

impl VenturiApp {
    /// Served from when the plugin is installed: nobody else connects.
    pub(crate) fn serve_stream_deck(&mut self, ctx: &egui::Context) {
        #[cfg(windows)]
        {
            if self.stream_deck.is_some() {
                return;
            }
            let (sender, presses) = mpsc::channel();
            let ctx = ctx.clone();
            let server = vv_mcp::DeckServer::start(move |message| {
                let press = match message {
                    vv_mcp::FromDeck::Line(line) => read(&line),
                    vv_mcp::FromDeck::Left => Some(Press::AllUp),
                };
                if let Some(press) = press {
                    let _ = sender.send((Instant::now(), press));
                    ctx.request_repaint();
                }
            });
            match server {
                Ok(server) => {
                    self.stream_deck = Some(StreamDeck {
                        server,
                        presses,
                        keys: Keys::default(),
                    });
                }
                Err(e) => eprintln!("vv-app: Stream Deck: {e}"),
            }
        }
        #[cfg(not(windows))]
        let _ = ctx;
    }

    pub(crate) fn stream_deck_presses(&mut self, ctx: &egui::Context) -> Pressed {
        let Some(deck) = &mut self.stream_deck else {
            return Pressed::default();
        };
        let now = Instant::now();
        let pressed = deck.keys.advance(deck.presses.try_iter(), now);
        if let Some(next) = deck.keys.next_repeat() {
            ctx.request_repaint_after(next.saturating_duration_since(now));
        }
        pressed
    }

    /// To be called while the UI has the session.
    pub(crate) fn publish_to_stream_deck(&self, ctx: &egui::Context) {
        #[cfg(windows)]
        if let Some(deck) = &self.stream_deck {
            let state = State {
                focused: ctx.input(|i| i.focused),
                toggles: self
                    .toggles()
                    .into_iter()
                    .map(|(action, on)| (action.id(), on))
                    .collect(),
            };
            if let Ok(state) = serde_json::to_string(&state) {
                deck.server.publish(state);
            }
        }
        #[cfg(not(windows))]
        let _ = ctx;
    }

    /// The commands that are on or off, and which they are.
    fn toggles(&self) -> Vec<(Action, bool)> {
        use Action::*;
        let tool = self.timeline_state.tool;
        let panels = &self.settings.panels;
        let resolution = self.settings.preview_resolution;
        let mut toggles = vec![
            (TogglePlayback, self.is_timeline_playing()),
            (ToggleScrubAudio, self.scrub_audio),
            (SelectTool, tool == TimelineTool::Select),
            (RazorTool, tool == TimelineTool::Razor),
            (SlipTool, tool == TimelineTool::Slip),
            (ToggleSnapping, self.snapping_enabled),
            (ToggleSelectionFollows, self.selection_follows_playhead),
            (FullscreenViewer, self.viewer_fullscreen),
            (ToggleTransformHandles, self.show_transform_overlay),
            (PreviewAuto, resolution == PreviewResolution::Auto),
            (PreviewFull, resolution == PreviewResolution::Full),
            (PreviewHalf, resolution == PreviewResolution::Half),
            (PreviewQuarter, resolution == PreviewResolution::Quarter),
            (ToggleProxies, self.settings.proxy_enabled),
            (ToggleMediaPool, panels.media_pool_open),
            (ToggleEffects, panels.effects_open),
            (ToggleCurves, panels.keyframe_editor_open),
            (ToggleMixer, panels.mixer_open),
            (ToggleColor, panels.color_window_open),
            (ToggleProperties, panels.inspector_open),
            (ToggleAudioMeter, self.audiometer_enabled),
        ];
        let timeline = self
            .timeline_id
            .and_then(|id| self.session.project.timelines.get(id));
        let mut tracks = |kind, actions: &[Action], on: fn(&vv_core::Track) -> bool| {
            for (rank, &action) in actions.iter().enumerate() {
                let track = timeline.and_then(|t| t.tracks_of_kind(kind).nth(rank));
                toggles.push((action, track.is_some_and(|(_, track)| on(track))));
            }
        };
        let (video, audio) = (TrackKind::Video, TrackKind::Audio);
        tracks(video, &[MuteV1, MuteV2, MuteV3, MuteV4], |t| t.muted);
        tracks(audio, &[MuteA1, MuteA2, MuteA3, MuteA4], |t| t.muted);
        tracks(audio, &[SoloA1, SoloA2, SoloA3, SoloA4], |t| t.solo);
        tracks(video, &[LockV1, LockV2, LockV3, LockV4], |t| t.locked);
        tracks(audio, &[LockA1, LockA2, LockA3, LockA4], |t| t.locked);
        toggles
    }
}

/// Whether the key has a second picture, for when it is on.
pub(crate) fn is_toggle(action: Action) -> bool {
    use Action::*;
    matches!(
        action,
        TogglePlayback
            | ToggleScrubAudio
            | SelectTool
            | RazorTool
            | SlipTool
            | ToggleSnapping
            | ToggleSelectionFollows
            | FullscreenViewer
            | ToggleTransformHandles
            | PreviewAuto
            | PreviewFull
            | PreviewHalf
            | PreviewQuarter
            | ToggleProxies
            | ToggleMediaPool
            | ToggleEffects
            | ToggleCurves
            | ToggleMixer
            | ToggleColor
            | ToggleProperties
            | ToggleAudioMeter
            | MuteV1
            | MuteV2
            | MuteV3
            | MuteV4
            | MuteA1
            | MuteA2
            | MuteA3
            | MuteA4
            | SoloA1
            | SoloA2
            | SoloA3
            | SoloA4
            | LockV1
            | LockV2
            | LockV3
            | LockV4
            | LockA1
            | LockA2
            | LockA3
            | LockA4
    )
}

#[cfg(test)]
#[path = "tests/stream_deck.rs"]
mod tests;
