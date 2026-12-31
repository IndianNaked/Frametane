//! The Stream Deck plugin, made from the list of commands: one action each,
//! with its picture. The Stream Deck app itself installs it.
#![cfg_attr(not(windows), allow(dead_code))]

use std::io;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::Icon;
use crate::keymap::{Action, Category};
use crate::stream_deck::is_toggle;

const UUID: &str = "com.frametane.deck";
const PROGRAM: &str = "frametane-streamdeck.exe";
const BACKGROUND: &str = "#17191f";

fn version() -> String {
    format!("{}.{}", env!("CARGO_PKG_VERSION"), crate::update::BUILD)
}

/// Where the Stream Deck app keeps its plugins, if it is installed.
fn plugins_folder() -> Option<PathBuf> {
    let folder = PathBuf::from(std::env::var_os("APPDATA")?).join(r"Elgato\StreamDeck");
    folder.is_dir().then(|| folder.join("Plugins"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Status {
    NoStreamDeck,
    NotInstalled,
    /// By another build: it may lack commands.
    Outdated,
    Installed,
}

pub(crate) fn status() -> Status {
    plugins_folder().map_or(Status::NoStreamDeck, |plugins| status_in(&plugins))
}

fn status_in(plugins: &Path) -> Status {
    let manifest = plugins.join(format!("{UUID}.sdPlugin/manifest.json"));
    let Ok(text) = std::fs::read_to_string(manifest) else {
        return Status::NotInstalled;
    };
    let installed = serde_json::from_str::<Value>(&text).unwrap_or_default();
    if installed["Version"] == version() {
        Status::Installed
    } else {
        Status::Outdated
    }
}

/// Opens the plugin with the Stream Deck app, which asks and installs it.
#[cfg(windows)]
pub(crate) fn install() -> Result<(), String> {
    let program = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .with_file_name(PROGRAM);
    let work = std::env::temp_dir().join("frametane-streamdeck");
    let package = pack(&work, &program).map_err(|e| e.to_string())?;
    std::process::Command::new("explorer")
        .arg(package)
        .spawn()
        .map(drop)
        .map_err(|e| e.to_string())
}

#[cfg(windows)]
fn pack(work: &Path, program: &Path) -> io::Result<PathBuf> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const ZIP: &str = "plugin.zip";

    if work.exists() {
        std::fs::remove_dir_all(work)?;
    }
    let name = format!("{UUID}.sdPlugin");
    let folder = work.join(&name);
    write_files(&folder)?;
    std::fs::copy(program, folder.join(PROGRAM)).map_err(|e| {
        let file = program.display();
        io::Error::new(e.kind(), format!("{file}: {e}"))
    })?;
    let system = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    let output = std::process::Command::new(Path::new(&system).join(r"System32\tar.exe"))
        .args(["-a", "-c", "-f", ZIP, &name])
        .current_dir(work)
        .creation_flags(CREATE_NO_WINDOW)
        .output()?;
    if !output.status.success() {
        let error = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(io::Error::other(error));
    }
    let package = work.join("Frametane.streamDeckPlugin");
    std::fs::rename(work.join(ZIP), &package)?;
    Ok(package)
}

fn write_files(folder: &Path) -> io::Result<()> {
    std::fs::create_dir_all(folder.join("keys"))?;
    let manifest = serde_json::to_string_pretty(&manifest())?;
    std::fs::write(folder.join("manifest.json"), manifest)?;
    std::fs::write(
        folder.join("plugin.png"),
        include_bytes!("../../../media/icons/png/frametane-256.png"),
    )?;
    std::fs::write(
        folder.join("plugin@2x.png"),
        include_bytes!("../../../media/icons/png/frametane-512.png"),
    )?;
    std::fs::write(folder.join("category.svg"), list_icon(Icon::Timeline, 28))?;
    for category in Category::ALL {
        for &action in category.actions() {
            let icon = icon(*category, action);
            let color = color(*category, action);
            let keys = folder.join("keys");
            let id = action.id();
            std::fs::write(keys.join(format!("{id}-list.svg")), list_icon(icon, 20))?;
            std::fs::write(
                keys.join(format!("{id}.svg")),
                key_picture(icon, BACKGROUND, color),
            )?;
            if is_toggle(action) {
                std::fs::write(
                    keys.join(format!("{id}-on.svg")),
                    key_picture(icon, color, "#ffffff"),
                )?;
            }
        }
    }
    Ok(())
}

/// Ids allow no underscore.
fn uuid(action: Action) -> String {
    format!("{UUID}.{}", action.id().replace('_', "-"))
}

fn manifest() -> Value {
    let actions: Vec<Value> = Category::ALL
        .iter()
        .flat_map(|category| category.actions().iter().map(move |&a| (category, a)))
        .map(|(category, action)| {
            let id = action.id();
            let state = |picture: String| {
                json!({
                    "Image": picture,
                    "Title": title(action),
                    "TitleAlignment": "bottom",
                    "FontSize": 10,
                    "ShowTitle": true,
                })
            };
            let mut states = vec![state(format!("keys/{id}"))];
            if is_toggle(action) {
                states.push(state(format!("keys/{id}-on")));
            }
            json!({
                "Name": action.label(),
                "Tooltip": format!("{}: {}", category.label(), action.label()),
                "UUID": uuid(action),
                "Icon": format!("keys/{id}-list"),
                "States": states,
                "Controllers": ["Keypad"],
                // The key shows what Frametane says, not what was pressed.
                "DisableAutomaticStates": true,
            })
        })
        .collect();
    json!({
        "SDKVersion": 2,
        "Software": { "MinimumVersion": "6.4" },
        "OS": [{ "Platform": "windows", "MinimumVersion": "10" }],
        "Name": "Frametane",
        "Category": "Frametane",
        "Description": "Every Frametane command as a key, without key presses.",
        "Author": "IndianNaked",
        "URL": "https://github.com/IndianNaked/Frametane",
        "UUID": UUID,
        "Version": version(),
        "CodePath": PROGRAM,
        "Icon": "plugin",
        "CategoryIcon": "category",
        "Actions": actions,
    })
}

fn list_icon(icon: Icon, size: u32) -> String {
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{size}" height="{size}" viewBox="0 0 24 24">{}</svg>"#,
        crate::icons::svg(icon, "#ffffff")
    )
}

/// The title goes under the icon.
fn key_picture(icon: Icon, background: &str, color: &str) -> String {
    format!(
        concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="144" height="144" viewBox="0 0 144 144">"#,
            r#"<rect width="144" height="144" fill="{}"/>"#,
            r#"<g transform="translate(40 16) scale(2.6667)">{}</g></svg>"#
        ),
        background,
        crate::icons::svg(icon, color)
    )
}

fn color(category: Category, action: Action) -> &'static str {
    use Action::*;
    match action {
        ColorNone => "#8b92a0",
        ColorRed => "#e5484d",
        ColorOrange => "#f2762e",
        ColorYellow => "#e2b714",
        ColorGreen => "#3fae5a",
        ColorCyan => "#22b3c9",
        ColorBlue => "#3b82f6",
        ColorIndigo => "#6366f1",
        ColorPurple => "#9b5de5",
        ColorMagenta => "#d946c8",
        ColorRose => "#f0568c",
        ColorSlate => "#64748b",
        ColorGray => "#9ca3af",
        _ => match category {
            Category::Playback => "#3fae5a",
            Category::Navigation => "#3b9ae8",
            Category::Marks => "#d9a514",
            Category::Tools => "#e8743b",
            Category::Cutting => "#e5484d",
            Category::Edit => "#7c8cf8",
            Category::Selection => "#22a7bd",
            Category::Clips => "#2fa38c",
            Category::Speed => "#f0568c",
            Category::Effects => "#a566e8",
            Category::Colors => "#9ca3af",
            Category::Tracks => "#c9853a",
            Category::View => "#5b8def",
            Category::Player => "#4aa8a0",
            Category::Panels => "#7d8799",
            Category::File => "#8f9bb0",
        },
    }
}

fn icon(category: Category, action: Action) -> Icon {
    use Action::*;
    match action {
        TogglePlayback | PlayFromStart | PlayAround | Speed1x => Icon::Play,
        FastPlayback | Speed2x | Speed4x | Speed8x => Icon::FastForward,
        Pause => Icon::Pause,
        ToggleScrubAudio | AudioTab | ToggleAudioMeter | AddAudioTrack => Icon::Speaker,
        MuteTracks | MuteA1 | MuteA2 | MuteA3 | MuteA4 => Icon::Muted,
        MuteV1 | MuteV2 | MuteV3 | MuteV4 => Icon::Hidden,
        SoloTracks | SoloA1 | SoloA2 | SoloA3 | SoloA4 => Icon::Headphones,
        LockV1 | LockV2 | LockV3 | LockV4 | LockA1 | LockA2 | LockA3 | LockA4 => Icon::Lock,
        VolumeUp | VolumeDown | VolumeReset | NormalizeVolume => Icon::Speaker,

        StepBackward | Back5Frames | Back1Second | Back5Seconds | NudgeLeft | NudgeLeft10
        | SelectPreviousClip | SelectToPlayhead => Icon::Left,
        StepForward | Forward5Frames | Forward1Second | Forward5Seconds | NudgeRight
        | NudgeRight10 | SelectNextClip | SelectFromPlayhead => Icon::Right,
        GoToStart | PreviousCut | GoToSelectionStart => Icon::ToStart,
        GoToEnd | NextCut | GoToSelectionEnd => Icon::ToEnd,
        PreviousMarker | NextMarker | AddMarker | DeleteMarker => Icon::Flag,
        MarkIn | GoToIn | ClearIn => Icon::MarkIn,
        MarkOut | GoToOut | ClearOut => Icon::MarkOut,
        MarkSelection | ClearInOut => Icon::Slip,

        SelectTool | SelectAll | SelectAtPlayhead | SelectTrack | SelectionTab => Icon::Select,
        ToggleSelectionFollows => Icon::Select,
        RazorTool => Icon::Razor,
        SlipTool => Icon::Slip,
        ToggleSnapping => Icon::Magnet,

        Split | SplitAll => Icon::Split,
        TrimStartToPlayhead | RippleTrimStart => Icon::TrimStart,
        TrimEndToPlayhead | RippleTrimEnd => Icon::TrimEnd,
        CloseGap => Icon::CloseGap,
        Delete | RippleDelete => Icon::Delete,
        RemoveSilences => Icon::Muted,

        Undo => Icon::Undo,
        Redo => Icon::Redo,
        Copy | Duplicate => Icon::Copy,
        Cut => Icon::Cut,
        Paste | PasteAttributes => Icon::Paste,
        SavePreset | SaveProject | SaveProjectAs => Icon::Save,
        Deselect | ToggleDisabled | ClearFades => Icon::Remove,
        InvertSelection => Icon::FlipHorizontal,

        MoveToTrackAbove | TallerTracks => Icon::Up,
        MoveToTrackBelow | ShorterTracks => Icon::Down,
        ToggleLink => Icon::Link,
        MakeCompound | OpenCompound => Icon::Projects,
        ExitCompound => Icon::Undo,
        ShowInPool | ToggleMediaPool | ProjectMedia | LibraryMedia => Icon::Media,

        FreezeFrame => Icon::Pause,
        FadeInToPlayhead => Icon::FadeIn,
        FadeOutFromPlayhead => Icon::FadeOut,
        DissolveAtStart | DissolveAtEnd => Icon::Dissolve,
        ToggleMotionBlur => Icon::Blur,

        ColorNone => Icon::Remove,
        ZoomIn | ViewerZoomIn => Icon::ZoomIn,
        ZoomOut | ViewerZoomOut => Icon::ZoomOut,
        ShowPlayhead => Icon::Timeline,
        ZoomToFit | ViewerZoomFit | FullscreenViewer => Icon::Fit,
        ToggleTransformHandles => Icon::Transform,

        ToggleEffects => Icon::Effects,
        ToggleCurves => Icon::Curves,
        ToggleMixer => Icon::Mixer,
        ToggleColor => Icon::Color,
        ToggleProperties => Icon::Properties,
        TranscriptTab | Rename => Icon::Rename,

        NewProject | AddVideoTrack => Icon::New,
        OpenProject => Icon::Folder,
        ProjectManager => Icon::Projects,
        ImportMedia | ImportOtio => Icon::Import,
        Export | ExportOtio => Icon::Export,
        NewTimeline => Icon::Timeline,
        Quit => Icon::Quit,

        _ => match category {
            Category::Speed => Icon::Gauge,
            Category::Colors => Icon::Swatch,
            Category::Player | Category::Panels => Icon::Screen,
            Category::File => Icon::Settings,
            Category::Playback => Icon::Play,
            Category::Effects => Icon::Effects,
            _ => Icon::Timeline,
        },
    }
}

/// What fits on a key: the label, or something shorter where it is long.
fn title(action: Action) -> String {
    let english = rust_i18n::locale().starts_with("en");
    match short_title(action).filter(|_| english) {
        Some(title) => title.to_owned(),
        None => wrap(&action.label()),
    }
}

fn short_title(action: Action) -> Option<&'static str> {
    use Action::*;
    Some(match action {
        FastPlayback => "Fast play",
        PlayFromStart => "Play from\nstart",
        PlayAround => "Play from\n-2 s",
        ToggleScrubAudio => "Scrub\nsound",
        Back5Frames => "-5 frames",
        Forward5Frames => "+5 frames",
        Back1Second => "-1 s",
        Forward1Second => "+1 s",
        Back5Seconds => "-5 s",
        Forward5Seconds => "+5 s",
        GoToIn => "Go to in",
        GoToOut => "Go to out",
        GoToSelectionStart => "Selection\nstart",
        GoToSelectionEnd => "Selection\nend",
        MarkSelection => "Mark\nselection",
        ClearInOut => "Clear\nin/out",
        DeleteMarker => "Delete\nmarker",
        SelectTool => "Select",
        RazorTool => "Razor",
        SlipTool => "Slip",
        ToggleSnapping => "Snapping",
        ToggleSelectionFollows => "Selection\nfollows",
        Split => "Split",
        SplitAll => "Split all",
        TrimStartToPlayhead => "Trim start",
        TrimEndToPlayhead => "Trim end",
        RippleTrimStart => "Ripple\nstart",
        RippleTrimEnd => "Ripple\nend",
        CloseGap => "Close gap",
        RemoveSilences => "Remove\nsilences",
        Duplicate => "Duplicate",
        SavePreset => "Save\npreset",
        SelectAll => "Select all",
        InvertSelection => "Invert\nselection",
        SelectAtPlayhead => "Select\nhere",
        SelectFromPlayhead => "Select\nforward",
        SelectToPlayhead => "Select\nbackward",
        SelectNextClip => "Next clip",
        SelectPreviousClip => "Previous\nclip",
        SelectTrack => "Select\ntrack",
        ToggleDisabled => "Disable\nclip",
        NudgeLeft => "Nudge -1",
        NudgeRight => "Nudge +1",
        NudgeLeft10 => "Nudge -10",
        NudgeRight10 => "Nudge +10",
        MoveToTrackAbove => "Track up",
        MoveToTrackBelow => "Track\ndown",
        MakeCompound => "Compound",
        OpenCompound => "Open\ncompound",
        ExitCompound => "Parent\ntimeline",
        ShowInPool => "Show in\nmedia",
        SpeedDialog => "Speed...",
        FreezeFrame => "Freeze",
        ToggleMotionBlur => "Motion\nblur",
        FadeInToPlayhead => "Fade in",
        FadeOutFromPlayhead => "Fade out",
        ClearFades => "No fades",
        DissolveAtStart => "Dissolve\nstart",
        DissolveAtEnd => "Dissolve\nend",
        VolumeUp => "Volume\n+1 dB",
        VolumeDown => "Volume\n-1 dB",
        VolumeReset => "Volume\n0 dB",
        NormalizeVolume => "Normalize\nvolume",
        AddVideoTrack => "Add video\ntrack",
        AddAudioTrack => "Add audio\ntrack",
        MuteTracks => "Mute\ntrack",
        SoloTracks => "Solo\ntrack",
        ZoomIn => "Zoom in",
        ZoomOut => "Zoom out",
        ZoomToFit => "Fit all",
        ShowPlayhead => "Show\nplayhead",
        FullscreenViewer => "Fullscreen",
        ViewerZoomFit => "Player fit",
        ViewerZoomActual => "Player\n100%",
        ViewerZoomIn => "Player\nzoom in",
        ViewerZoomOut => "Player\nzoom out",
        ViewerZoom50 => "Player\n50%",
        ViewerZoom200 => "Player\n200%",
        ToggleTransformHandles => "Transform\nhandles",
        PreviewAuto => "Preview\nauto",
        PreviewFull => "Preview\nfull",
        PreviewHalf => "Preview\nhalf",
        PreviewQuarter => "Preview\nquarter",
        ToggleProxies => "Proxies",
        VideoTab => "Video tab",
        AudioTab => "Audio tab",
        TranscriptTab => "Transcript",
        SelectionTab => "Selection\ntab",
        ProjectMedia => "Project\nmedia",
        LibraryMedia => "Library",
        Rename => "Rename",
        ImportOtio => "Import\nOTIO",
        ExportOtio => "Export\nOTIO",
        ProjectSettings => "Frame rate",
        OpenShortcuts => "Shortcuts",
        _ => return None,
    })
}

/// The Stream Deck app does not wrap titles.
fn wrap(text: &str) -> String {
    const WIDTH: usize = 11;
    let mut lines: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        match lines.last_mut() {
            Some(line) if line.chars().count() + 1 + word.chars().count() <= WIDTH => {
                line.push(' ');
                line.push_str(word);
            }
            _ => lines.push(word.to_owned()),
        }
    }
    lines.truncate(3);
    lines.join("\n")
}

#[cfg(test)]
#[path = "tests/stream_deck_plugin.rs"]
mod tests;
