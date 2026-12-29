//! The commands a key can be given to, and the keys given to them.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

macro_rules! actions {
    ($($category:ident { $($action:ident $id:literal [$($keys:literal),*],)* })*) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum Category { $($category),* }

        impl Category {
            pub const ALL: &[Category] = &[$(Category::$category),*];

            fn id(self) -> String {
                match self { $(Category::$category => stringify!($category)),* }.to_lowercase()
            }

            pub fn actions(self) -> &'static [Action] {
                match self { $(Category::$category => &[$(Action::$action),*]),* }
            }
        }

        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum Action { $($($action),*),* }

        impl Action {
            pub const ALL: &[Action] = &[$($(Action::$action),*),*];

            /// Key in the settings file: must never be changed.
            pub fn id(self) -> &'static str {
                match self { $($(Action::$action => $id),*),* }
            }

            fn default_keys(self) -> &'static [&'static str] {
                match self { $($(Action::$action => &[$($keys),*]),*),* }
            }
        }
    };
}

actions! {
    Playback {
        TogglePlayback "toggle_playback" ["Space"],
        FastPlayback "fast_playback" ["A"],
        Pause "pause" [],
        PlayFromStart "play_from_start" [],
        PlayAround "play_around" ["Shift+Space"],
        Speed1x "speed_1x" [],
        Speed2x "speed_2x" [],
        Speed4x "speed_4x" [],
        Speed8x "speed_8x" [],
        ToggleScrubAudio "toggle_scrub_audio" [],
    }
    Navigation {
        StepBackward "step_backward" ["Left"],
        StepForward "step_forward" ["Right"],
        Back5Frames "back_5_frames" ["Shift+Left"],
        Forward5Frames "forward_5_frames" ["Shift+Right"],
        Back1Second "back_1_second" ["Ctrl+Left"],
        Forward1Second "forward_1_second" ["Ctrl+Right"],
        Back5Seconds "back_5_seconds" [],
        Forward5Seconds "forward_5_seconds" [],
        GoToStart "go_to_start" ["Home"],
        GoToEnd "go_to_end" ["End"],
        PreviousCut "previous_cut" ["Up"],
        NextCut "next_cut" ["Down"],
        PreviousMarker "previous_marker" ["Shift+Up"],
        NextMarker "next_marker" ["Shift+Down"],
        GoToIn "go_to_in" ["Shift+I"],
        GoToOut "go_to_out" ["Shift+O"],
        GoToSelectionStart "go_to_selection_start" [],
        GoToSelectionEnd "go_to_selection_end" [],
    }
    Marks {
        MarkIn "mark_in" ["I"],
        MarkOut "mark_out" ["O"],
        MarkSelection "mark_selection" ["X"],
        ClearIn "clear_in" ["Alt+I"],
        ClearOut "clear_out" ["Alt+O"],
        ClearInOut "clear_in_out" ["Alt+X"],
        AddMarker "add_marker" ["M"],
        DeleteMarker "delete_marker" [],
    }
    Tools {
        SelectTool "select_tool" ["V"],
        RazorTool "razor_tool" ["C"],
        SlipTool "slip_tool" ["B"],
        ToggleSnapping "toggle_snapping" ["N"],
        ToggleSelectionFollows "toggle_selection_follows" [],
    }
    Cutting {
        Split "split" ["T"],
        SplitAll "split_all" ["Shift+T"],
        TrimStartToPlayhead "trim_start_to_playhead" ["OpenBracket"],
        TrimEndToPlayhead "trim_end_to_playhead" ["CloseBracket"],
        RippleTrimStart "ripple_trim_start" ["Q"],
        RippleTrimEnd "ripple_trim_end" ["W"],
        Delete "delete" ["Delete", "Backspace"],
        RippleDelete "ripple_delete" ["IntlBackslash", "Ctrl+Delete"],
        RemoveSilences "remove_silences" [],
    }
    Edit {
        Undo "undo" ["Ctrl+Z"],
        Redo "redo" ["Ctrl+Shift+Z"],
        Copy "copy" ["Ctrl+C"],
        Cut "cut" ["Ctrl+X"],
        Paste "paste" ["Ctrl+V"],
        PasteAttributes "paste_attributes" ["Alt+V"],
        Duplicate "duplicate" ["Ctrl+D"],
        SavePreset "save_preset" [],
    }
    Selection {
        SelectAll "select_all" ["Ctrl+A"],
        Deselect "deselect" ["Ctrl+Shift+A"],
        InvertSelection "invert_selection" [],
        SelectAtPlayhead "select_at_playhead" [],
        SelectFromPlayhead "select_from_playhead" ["Alt+Y"],
        SelectToPlayhead "select_to_playhead" [],
        SelectNextClip "select_next_clip" [],
        SelectPreviousClip "select_previous_clip" [],
        SelectTrack "select_track" [],
    }
    Clips {
        ToggleDisabled "toggle_disabled" ["D"],
        NudgeLeft "nudge_left" ["Comma"],
        NudgeRight "nudge_right" ["Period"],
        NudgeLeft10 "nudge_left_10" [],
        NudgeRight10 "nudge_right_10" [],
        MoveToTrackAbove "move_to_track_above" ["Alt+Up"],
        MoveToTrackBelow "move_to_track_below" ["Alt+Down"],
        ToggleLink "toggle_link" ["Ctrl+L"],
        MakeCompound "make_compound" [],
        OpenCompound "open_compound" ["Enter"],
        ExitCompound "exit_compound" ["Alt+Left", "Mouse4"],
        ShowInPool "show_in_pool" [],
    }
    Speed {
        RetimeControls "retime_controls" ["Ctrl+R"],
        SpeedDialog "speed_dialog" [],
        ClipSpeed25 "clip_speed_25" [],
        ClipSpeed50 "clip_speed_50" [],
        ClipSpeed75 "clip_speed_75" [],
        ClipSpeed100 "clip_speed_100" [],
        ClipSpeed150 "clip_speed_150" [],
        ClipSpeed200 "clip_speed_200" [],
        ClipSpeed400 "clip_speed_400" [],
        FreezeFrame "freeze_frame" [],
    }
    Effects {
        ToggleMotionBlur "toggle_motion_blur" [],
        FadeInToPlayhead "fade_in_to_playhead" [],
        FadeOutFromPlayhead "fade_out_from_playhead" [],
        ClearFades "clear_fades" [],
        DissolveAtStart "dissolve_at_start" [],
        DissolveAtEnd "dissolve_at_end" [],
        VolumeUp "volume_up" [],
        VolumeDown "volume_down" [],
        VolumeReset "volume_reset" [],
    }
    Colors {
        ColorNone "color_none" [],
        ColorRed "color_red" [],
        ColorOrange "color_orange" [],
        ColorYellow "color_yellow" [],
        ColorGreen "color_green" [],
        ColorCyan "color_cyan" [],
        ColorBlue "color_blue" [],
        ColorIndigo "color_indigo" [],
        ColorPurple "color_purple" [],
        ColorMagenta "color_magenta" [],
        ColorRose "color_rose" [],
        ColorSlate "color_slate" [],
        ColorGray "color_gray" [],
    }
    Tracks {
        AddVideoTrack "add_video_track" [],
        AddAudioTrack "add_audio_track" [],
        MuteTracks "mute_tracks" [],
        SoloTracks "solo_tracks" [],
        MuteV1 "mute_v1" [],
        MuteV2 "mute_v2" [],
        MuteV3 "mute_v3" [],
        MuteV4 "mute_v4" [],
        MuteA1 "mute_a1" [],
        MuteA2 "mute_a2" [],
        MuteA3 "mute_a3" [],
        MuteA4 "mute_a4" [],
        SoloA1 "solo_a1" [],
        SoloA2 "solo_a2" [],
        SoloA3 "solo_a3" [],
        SoloA4 "solo_a4" [],
        LockV1 "lock_v1" [],
        LockV2 "lock_v2" [],
        LockV3 "lock_v3" [],
        LockV4 "lock_v4" [],
        LockA1 "lock_a1" [],
        LockA2 "lock_a2" [],
        LockA3 "lock_a3" [],
        LockA4 "lock_a4" [],
    }
    View {
        ZoomIn "zoom_in" ["Ctrl+Plus", "Ctrl+Equals"],
        ZoomOut "zoom_out" ["Ctrl+Minus"],
        ZoomToFit "zoom_to_fit" ["Shift+Z"],
        ShowPlayhead "show_playhead" [],
        TallerTracks "taller_tracks" [],
        ShorterTracks "shorter_tracks" [],
    }
    Player {
        FullscreenViewer "fullscreen_viewer" ["Ctrl+F"],
        ViewerZoomFit "viewer_zoom_fit" ["Z"],
        ViewerZoomActual "viewer_zoom_actual" ["Alt+Shift+Z"],
        ViewerZoomIn "viewer_zoom_in" [],
        ViewerZoomOut "viewer_zoom_out" [],
        ViewerZoom50 "viewer_zoom_50" [],
        ViewerZoom200 "viewer_zoom_200" [],
        ToggleTransformHandles "toggle_transform_handles" [],
        PreviewAuto "preview_auto" [],
        PreviewFull "preview_full" [],
        PreviewHalf "preview_half" [],
        PreviewQuarter "preview_quarter" [],
        ToggleProxies "toggle_proxies" [],
    }
    Panels {
        ToggleMediaPool "toggle_media_pool" ["Alt+1"],
        ToggleEffects "toggle_effects" ["Alt+2"],
        ToggleCurves "toggle_curves" ["Alt+3"],
        ToggleMixer "toggle_mixer" ["Alt+4"],
        ToggleColor "toggle_color" ["Alt+5"],
        ToggleProperties "toggle_properties" ["Alt+6"],
        ToggleAudioMeter "toggle_audio_meter" [],
        VideoTab "video_tab" [],
        AudioTab "audio_tab" [],
        TranscriptTab "transcript_tab" [],
        SelectionTab "selection_tab" [],
        ProjectMedia "project_media" [],
        LibraryMedia "library_media" [],
        Rename "rename" ["F2"],
    }
    File {
        NewProject "new_project" ["Ctrl+N"],
        OpenProject "open_project" ["Ctrl+O"],
        ProjectManager "project_manager" [],
        SaveProject "save_project" ["Ctrl+S"],
        SaveProjectAs "save_project_as" ["Ctrl+Shift+S"],
        ImportMedia "import_media" ["Ctrl+I"],
        ImportOtio "import_otio" [],
        Export "export" ["Ctrl+Shift+E"],
        ExportOtio "export_otio" [],
        NewTimeline "new_timeline" [],
        ProjectSettings "project_settings" [],
        OpenSettings "open_settings" ["Ctrl+Comma"],
        OpenShortcuts "open_shortcuts" [],
        Quit "quit" [],
    }
}

impl Category {
    pub fn label(self) -> Cow<'static, str> {
        t!(format!("action_category.{}", self.id()))
    }
}

impl Action {
    pub fn label(self) -> Cow<'static, str> {
        t!(format!("action.{}", self.id()))
    }

    pub fn default_shortcuts(self) -> Vec<Shortcut> {
        self.default_keys()
            .iter()
            .filter_map(|keys| Shortcut::from_config(keys))
            .collect()
    }

    /// The defaults before `KEYMAP_VERSION` 1, where they changed.
    fn former_default(self) -> Option<Shortcut> {
        match self {
            Action::RippleDelete => Some(Shortcut::plain(egui::Key::IntlBackslash)),
            Action::ExitCompound => Some(Shortcut {
                alt: true,
                ..Shortcut::plain(egui::Key::ArrowLeft)
            }),
            _ => None,
        }
    }

    /// Whether holding the keys down does it again.
    pub fn repeats(self) -> bool {
        use Action::*;
        matches!(
            self,
            Back5Frames
                | Forward5Frames
                | Back1Second
                | Forward1Second
                | Back5Seconds
                | Forward5Seconds
                | PreviousCut
                | NextCut
                | PreviousMarker
                | NextMarker
                | NudgeLeft
                | NudgeRight
                | NudgeLeft10
                | NudgeRight10
                | SelectNextClip
                | SelectPreviousClip
                | VolumeUp
                | VolumeDown
                | TallerTracks
                | ShorterTracks
                | ViewerZoomIn
                | ViewerZoomOut
        )
    }

    pub fn from_id(id: &str) -> Option<Action> {
        Action::ALL.iter().copied().find(|a| a.id() == id)
    }
}

/// Saved with the keys, to tell a default that changed from a choice.
pub const KEYMAP_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trigger {
    Key(egui::Key),
    /// The side buttons of a mouse.
    Mouse4,
    Mouse5,
}

impl From<egui::Key> for Trigger {
    fn from(key: egui::Key) -> Self {
        Trigger::Key(key)
    }
}

impl Trigger {
    fn name(self) -> &'static str {
        match self {
            Trigger::Key(key) => key.name(),
            Trigger::Mouse4 => "Mouse4",
            Trigger::Mouse5 => "Mouse5",
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        match name {
            "Mouse4" => Some(Trigger::Mouse4),
            "Mouse5" => Some(Trigger::Mouse5),
            _ => egui::Key::from_name(name).map(Trigger::Key),
        }
    }
}

/// `ctrl` is Cmd on macOS (`Modifiers::command`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shortcut {
    pub key: Trigger,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

impl Shortcut {
    pub fn plain(key: impl Into<Trigger>) -> Self {
        Self {
            key: key.into(),
            ctrl: false,
            shift: false,
            alt: false,
        }
    }

    pub fn ctrl(key: impl Into<Trigger>) -> Self {
        Self {
            ctrl: true,
            ..Self::plain(key)
        }
    }

    pub fn from_event(key: egui::Key, modifiers: egui::Modifiers) -> Self {
        Self {
            key: Trigger::Key(key),
            ctrl: modifiers.command,
            shift: modifiers.shift,
            alt: modifiers.alt,
        }
    }

    /// The shortcut a key press in the capture UI stands for. A modifier
    /// alone is not one: egui reports it as a key press of its own, which
    /// would end the capture before the rest of the combination.
    pub fn captured(event: &egui::Event) -> Option<Self> {
        use egui::Key::*;
        match event {
            egui::Event::Key {
                key:
                    ShiftLeft | ShiftRight | ControlLeft | ControlRight | AltLeft | AltRight | SuperLeft
                    | SuperRight,
                ..
            } => None,
            egui::Event::Key {
                key,
                pressed: true,
                repeat: false,
                modifiers,
                ..
            } => Some(Self::from_event(*key, *modifiers)),
            egui::Event::PointerButton {
                button,
                pressed: true,
                modifiers,
                ..
            } => {
                let key = match button {
                    egui::PointerButton::Extra1 => Trigger::Mouse4,
                    egui::PointerButton::Extra2 => Trigger::Mouse5,
                    _ => return None,
                };
                Some(Self {
                    ctrl: modifiers.command,
                    shift: modifiers.shift,
                    alt: modifiers.alt,
                    ..Self::plain(key)
                })
            }
            egui::Event::Copy => Some(Self::ctrl(C)),
            egui::Event::Cut => Some(Self::ctrl(X)),
            egui::Event::Paste(_) => Some(Self::ctrl(V)),
            _ => None,
        }
    }

    fn shifted(self) -> Self {
        Self {
            shift: true,
            ..self
        }
    }

    fn modifiers(self) -> egui::Modifiers {
        egui::Modifiers {
            alt: self.alt,
            shift: self.shift,
            command: self.ctrl,
            ..Default::default()
        }
    }

    fn modifiers_match(self, current: egui::Modifiers) -> bool {
        // On symbols Shift may only be needed to produce the key ("+" on US
        // layouts): there it is ignored if the shortcut does not ask for it.
        if is_symbol(self.key) {
            current.matches_logically(self.modifiers()) && (self.alt || !current.alt)
        } else {
            current.matches_exact(self.modifiers())
        }
    }

    /// Ctrl+C/X/V arrive from eframe as `Copy`/`Cut`/`Paste` events,
    /// not as key presses.
    fn clipboard_event(self) -> Option<fn(&egui::Event) -> bool> {
        if !self.ctrl || self.shift || self.alt {
            return None;
        }
        match self.key {
            Trigger::Key(egui::Key::C) => Some(|e| matches!(e, egui::Event::Copy)),
            Trigger::Key(egui::Key::X) => Some(|e| matches!(e, egui::Event::Cut)),
            Trigger::Key(egui::Key::V) => Some(|e| matches!(e, egui::Event::Paste(_))),
            _ => None,
        }
    }

    /// `repeats`: also while the keys are held down.
    fn triggered(self, input: &egui::InputState, repeats: bool) -> bool {
        if let Some(is_event) = self.clipboard_event()
            && input.events.iter().any(is_event)
        {
            return true;
        }
        let pressed = match self.key {
            Trigger::Mouse4 => input.pointer.button_pressed(egui::PointerButton::Extra1),
            Trigger::Mouse5 => input.pointer.button_pressed(egui::PointerButton::Extra2),
            Trigger::Key(key) if repeats => input.key_pressed(key),
            Trigger::Key(wanted) => input.events.iter().any(|e| {
                matches!(e, egui::Event::Key { key, pressed: true, repeat: false, .. } if *key == wanted)
            }),
        };
        pressed && self.modifiers_match(input.modifiers)
    }

    pub fn pressed(self, input: &egui::InputState) -> bool {
        self.triggered(input, true)
    }

    pub fn down(self, input: &egui::InputState) -> bool {
        let down = match self.key {
            Trigger::Key(key) => input.key_down(key),
            Trigger::Mouse4 => input.pointer.button_down(egui::PointerButton::Extra1),
            Trigger::Mouse5 => input.pointer.button_down(egui::PointerButton::Extra2),
        };
        down && self.modifiers_match(input.modifiers)
    }

    /// Settings file format, e.g. `Ctrl+Shift+S`.
    pub fn to_config(self) -> String {
        self.join(self.key.name())
    }

    pub fn from_config(text: &str) -> Option<Self> {
        let mut parts: Vec<&str> = text.split('+').collect();
        // "Ctrl++": the last "+" is the key, not a separator.
        let key_name = if text.ends_with("++") {
            parts.truncate(parts.len() - 2);
            "+"
        } else {
            parts.pop()?
        };
        let mut shortcut = Self::plain(Trigger::from_name(key_name)?);
        for part in parts {
            match part {
                "Ctrl" => shortcut.ctrl = true,
                "Shift" => shortcut.shift = true,
                "Alt" => shortcut.alt = true,
                _ => return None,
            }
        }
        Some(shortcut)
    }

    fn join(self, key: &str) -> String {
        let mut text = String::new();
        for (on, name) in [
            (self.ctrl, "Ctrl+"),
            (self.shift, "Shift+"),
            (self.alt, "Alt+"),
        ] {
            if on {
                text.push_str(name);
            }
        }
        text.push_str(key);
        text
    }
}

impl Serialize for Shortcut {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_config())
    }
}

impl<'de> Deserialize<'de> for Shortcut {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::from_config(&text)
            .ok_or_else(|| serde::de::Error::custom(format!("unknown shortcut {text:?}")))
    }
}

impl std::fmt::Display for Shortcut {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let key: Cow<str> = match self.key {
            Trigger::Mouse4 => t!("key.mouse4"),
            Trigger::Mouse5 => t!("key.mouse5"),
            Trigger::Key(key) => match key {
                egui::Key::IntlBackslash => "<".into(),
                egui::Key::Minus => "-".into(),
                egui::Key::ArrowLeft => "⬅".into(),
                egui::Key::ArrowRight => "➡".into(),
                egui::Key::ArrowUp => "⬆".into(),
                egui::Key::ArrowDown => "⬇".into(),
                egui::Key::Space => t!("key.space"),
                egui::Key::Delete => t!("key.delete"),
                key => key.symbol_or_name().into(),
            },
        };
        f.write_str(&self.join(&key))
    }
}

fn is_symbol(key: Trigger) -> bool {
    use egui::Key::*;
    let Trigger::Key(key) = key else {
        return false;
    };
    matches!(
        key,
        Plus | Minus
            | Equals
            | Colon
            | Semicolon
            | Comma
            | Period
            | Slash
            | Backslash
            | Pipe
            | Questionmark
            | Exclamationmark
            | Quote
            | Backtick
            | OpenBracket
            | CloseBracket
            | OpenCurlyBracket
            | CloseCurlyBracket
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Keymap {
    /// Shared: the interface clones the keymap at every frame.
    bindings: Arc<BTreeMap<Action, Vec<Shortcut>>>,
}

impl Default for Keymap {
    fn default() -> Self {
        Self {
            bindings: Arc::new(
                Action::ALL
                    .iter()
                    .map(|&a| (a, a.default_shortcuts()))
                    .collect(),
            ),
        }
    }
}

impl Keymap {
    pub fn shortcuts(&self, action: Action) -> &[Shortcut] {
        self.bindings.get(&action).map_or(&[], Vec::as_slice)
    }

    pub fn pressed(&self, action: Action, input: &egui::InputState) -> bool {
        self.triggered(action, input, true)
    }

    /// As `pressed`, but keys held down count again only where that is of use.
    pub fn commanded(&self, action: Action, input: &egui::InputState) -> bool {
        self.triggered(action, input, action.repeats())
    }

    fn triggered(&self, action: Action, input: &egui::InputState, repeats: bool) -> bool {
        self.shortcuts(action).iter().any(|s| {
            s.triggered(input, repeats)
                && (s.shift || !input.modifiers.shift || !self.is_bound(s.shifted()))
        })
    }

    /// Whether some action has exactly these keys.
    fn is_bound(&self, shortcut: Shortcut) -> bool {
        self.bindings.values().any(|keys| keys.contains(&shortcut))
    }

    pub fn down(&self, action: Action, input: &egui::InputState) -> bool {
        self.shortcuts(action).iter().any(|s| s.down(input))
    }

    /// `"text (shortcut)"`, or just `"text"` if the action has none.
    pub fn menu_label(&self, text: &str, action: Action) -> String {
        match self.shortcuts(action).first() {
            Some(shortcut) => format!("{text} ({shortcut})"),
            None => text.to_owned(),
        }
    }

    /// Assigns `shortcut` to `action` (replacing `slot`, or in addition if
    /// `None`), removing it from any other action. Returns the actions it
    /// was taken away from.
    pub fn assign(
        &mut self,
        action: Action,
        slot: Option<usize>,
        shortcut: Shortcut,
    ) -> Vec<Action> {
        let mut stolen = Vec::new();
        let bindings = Arc::make_mut(&mut self.bindings);
        for (&other, shortcuts) in bindings.iter_mut() {
            if other != action && shortcuts.contains(&shortcut) {
                shortcuts.retain(|s| *s != shortcut);
                stolen.push(other);
            }
        }
        let shortcuts = bindings.entry(action).or_default();
        match slot.filter(|&i| i < shortcuts.len()) {
            Some(i) => shortcuts[i] = shortcut,
            None => shortcuts.push(shortcut),
        }
        let mut seen = Vec::new();
        shortcuts.retain(|s| {
            let first = !seen.contains(s);
            seen.push(*s);
            first
        });
        stolen
    }

    pub fn remove(&mut self, action: Action, slot: usize) {
        if let Some(shortcuts) = Arc::make_mut(&mut self.bindings).get_mut(&action)
            && slot < shortcuts.len()
        {
            shortcuts.remove(slot);
        }
    }

    pub fn is_default(&self, action: Action) -> bool {
        self.shortcuts(action) == action.default_shortcuts()
    }

    /// Gives `action` its default keys back, taking them from the actions
    /// using them, which are returned.
    pub fn reset(&mut self, action: Action) -> Vec<Action> {
        Arc::make_mut(&mut self.bindings).insert(action, Vec::new());
        action
            .default_shortcuts()
            .into_iter()
            .flat_map(|shortcut| self.assign(action, None, shortcut))
            .collect()
    }

    /// The keymap of a settings file, `version` that of its defaults. An
    /// action it does not name gets its default keys, unless others use them.
    pub fn from_saved(saved: BTreeMap<String, Vec<String>>, version: u32) -> Self {
        let mut saved: BTreeMap<Action, Vec<Shortcut>> = saved
            .iter()
            .filter_map(|(id, keys)| {
                let keys = keys.iter().filter_map(|k| Shortcut::from_config(k));
                Some((Action::from_id(id)?, keys.collect()))
            })
            .collect();
        if version < 1 {
            saved.retain(|action, keys| {
                action
                    .former_default()
                    .is_none_or(|former| *keys != [former])
            });
        }
        let used: Vec<Shortcut> = saved.values().flatten().copied().collect();
        for &action in Action::ALL {
            saved.entry(action).or_insert_with(|| {
                let mut keys = action.default_shortcuts();
                keys.retain(|key| !used.contains(key));
                keys
            });
        }
        Self {
            bindings: Arc::new(saved),
        }
    }

    pub fn to_saved(&self) -> BTreeMap<String, Vec<String>> {
        self.bindings
            .iter()
            .map(|(action, keys)| {
                (
                    action.id().to_owned(),
                    keys.iter().map(|k| k.to_config()).collect(),
                )
            })
            .collect()
    }
}

#[cfg(test)]
#[path = "tests/keymap.rs"]
mod tests;
