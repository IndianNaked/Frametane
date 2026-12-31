//! The icon set: one weight of line and one 24×24 grid for the whole
//! interface, drawn as shapes so it is sharp at every scale.

use egui::{Color32, Painter, Pos2, Rect, Stroke, Vec2, pos2, vec2};

const GRID: f32 = 24.0;
const LINE: f32 = 1.9;

type P = (f32, f32);

enum Part {
    Line(&'static [P]),
    Loop(&'static [P]),
    Fill(&'static [P]),
    /// Center, radius.
    Ring(P, f32),
    Dot(P, f32),
    /// Center, radius, from and to in degrees, clockwise from the right.
    Arc(P, f32, f32, f32),
    /// Min, max, corner radius.
    Box(P, P, f32),
    FillBox(P, P, f32),
}

use Part::*;

macro_rules! icons {
    ($($name:ident: [$($part:expr),* $(,)?],)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub(crate) enum Icon { $($name),* }

        impl Icon {
            #[cfg(test)]
            pub(crate) const ALL: &[Icon] = &[$(Icon::$name),*];

            fn parts(self) -> &'static [Part] {
                match self { $(Icon::$name => const { &[$($part),*] }),* }
            }
        }
    };
}

icons! {
    // Panels.
    Media: [
        Box((3.0, 8.0), (17.0, 20.0), 2.0),
        Line(&[(7.0, 4.0), (19.0, 4.0), (21.0, 6.0), (21.0, 16.0)]),
        Fill(&[(8.0, 11.0), (13.0, 14.0), (8.0, 17.0)]),
    ],
    Effects: [
        Loop(&[
            (10.0, 5.0), (12.0, 11.0), (18.0, 13.0), (12.0, 15.0),
            (10.0, 21.0), (8.0, 15.0), (2.0, 13.0), (8.0, 11.0),
        ]),
        Line(&[(19.0, 2.5), (19.0, 7.5)]),
        Line(&[(16.5, 5.0), (21.5, 5.0)]),
    ],
    Curves: [
        Line(&[
            (4.0, 19.0), (8.0, 18.6), (10.4, 17.0), (12.0, 12.0),
            (13.6, 7.0), (16.0, 5.4), (20.0, 5.0),
        ]),
        Dot((4.0, 19.0), 2.4),
        Dot((20.0, 5.0), 2.4),
    ],
    Mixer: [
        Line(&[(5.0, 3.0), (5.0, 21.0)]),
        Line(&[(12.0, 3.0), (12.0, 21.0)]),
        Line(&[(19.0, 3.0), (19.0, 21.0)]),
        FillBox((2.0, 13.0), (8.0, 17.0), 1.2),
        FillBox((9.0, 6.0), (15.0, 10.0), 1.2),
        FillBox((16.0, 11.0), (22.0, 15.0), 1.2),
    ],
    Color: [
        Ring((9.0, 9.0), 5.8),
        Ring((15.0, 9.0), 5.8),
        Ring((12.0, 14.8), 5.8),
    ],
    Properties: [
        Line(&[(3.0, 5.0), (21.0, 5.0)]),
        Line(&[(3.0, 12.0), (21.0, 12.0)]),
        Line(&[(3.0, 19.0), (21.0, 19.0)]),
        Dot((15.5, 5.0), 2.8),
        Dot((7.5, 12.0), 2.8),
        Dot((13.0, 19.0), 2.8),
    ],
    Eyedropper: [
        Line(&[(3.0, 21.0), (5.0, 16.0), (13.0, 8.0), (16.0, 11.0), (8.0, 19.0), (3.0, 21.0)]),
        Line(&[(11.0, 6.0), (18.0, 13.0)]),
        Dot((18.0, 6.0), 3.6),
    ],
    // Timeline tools.
    Select: [
        Loop(&[
            (6.0, 3.0), (6.0, 19.0), (10.2, 15.2), (13.0, 21.4), (16.0, 20.0),
            (13.2, 14.0), (19.0, 14.0),
        ]),
    ],
    Razor: [
        Loop(&[
            (5.5, 5.0), (18.5, 5.0), (18.5, 7.5), (21.5, 7.5), (21.5, 16.5), (18.5, 16.5),
            (18.5, 19.0), (5.5, 19.0), (5.5, 16.5), (2.5, 16.5), (2.5, 7.5), (5.5, 7.5),
        ]),
        Line(&[(7.0, 12.0), (17.0, 12.0)]),
        Dot((12.0, 12.0), 2.2),
    ],
    Slip: [
        Line(&[(7.0, 4.0), (3.0, 4.0), (3.0, 20.0), (7.0, 20.0)]),
        Line(&[(17.0, 4.0), (21.0, 4.0), (21.0, 20.0), (17.0, 20.0)]),
        Line(&[(8.5, 12.0), (15.5, 12.0)]),
        Fill(&[(6.0, 12.0), (10.0, 8.5), (10.0, 15.5)]),
        Fill(&[(18.0, 12.0), (14.0, 8.5), (14.0, 15.5)]),
    ],
    Magnet: [
        Arc((12.0, 13.0), 7.0, 0.0, 180.0),
        Line(&[(5.0, 13.0), (5.0, 8.0)]),
        Line(&[(19.0, 13.0), (19.0, 8.0)]),
        FillBox((2.8, 3.0), (7.2, 7.0), 0.8),
        FillBox((16.8, 3.0), (21.2, 7.0), 0.8),
    ],
    Transform: [
        Box((5.0, 5.0), (19.0, 19.0), 0.0),
        FillBox((2.8, 2.8), (7.2, 7.2), 0.8),
        FillBox((16.8, 2.8), (21.2, 7.2), 0.8),
        FillBox((2.8, 16.8), (7.2, 21.2), 0.8),
        FillBox((16.8, 16.8), (21.2, 21.2), 0.8),
        Dot((12.0, 12.0), 1.8),
    ],
    // Files and projects.
    Projects: [
        Box((3.0, 3.0), (10.5, 10.5), 1.8),
        Box((13.5, 3.0), (21.0, 10.5), 1.8),
        Box((3.0, 13.5), (10.5, 21.0), 1.8),
        Box((13.5, 13.5), (21.0, 21.0), 1.8),
    ],
    New: [
        Line(&[(12.0, 4.0), (12.0, 20.0)]),
        Line(&[(4.0, 12.0), (20.0, 12.0)]),
    ],
    Folder: [
        Loop(&[
            (3.0, 5.5), (9.5, 5.5), (12.0, 8.5), (21.0, 8.5), (21.0, 19.5), (3.0, 19.5),
        ]),
    ],
    Recent: [
        Ring((12.0, 12.0), 8.8),
        Line(&[(12.0, 6.8), (12.0, 12.0), (15.8, 14.4)]),
    ],
    Save: [
        Loop(&[
            (4.0, 4.0), (16.5, 4.0), (20.0, 7.5), (20.0, 20.0), (4.0, 20.0),
        ]),
        Line(&[(8.0, 4.0), (8.0, 9.0), (15.0, 9.0), (15.0, 4.0)]),
        Line(&[(8.0, 20.0), (8.0, 14.0), (16.0, 14.0), (16.0, 20.0)]),
    ],
    Import: [
        Line(&[(12.0, 3.0), (12.0, 14.5)]),
        Line(&[(7.0, 9.8), (12.0, 14.8), (17.0, 9.8)]),
        Line(&[(4.0, 15.5), (4.0, 20.5), (20.0, 20.5), (20.0, 15.5)]),
    ],
    Export: [
        Line(&[(12.0, 15.0), (12.0, 3.5)]),
        Line(&[(7.0, 8.2), (12.0, 3.2), (17.0, 8.2)]),
        Line(&[(4.0, 15.5), (4.0, 20.5), (20.0, 20.5), (20.0, 15.5)]),
    ],
    Quit: [
        Line(&[(10.0, 4.0), (4.0, 4.0), (4.0, 20.0), (10.0, 20.0)]),
        Line(&[(9.5, 12.0), (20.5, 12.0)]),
        Line(&[(16.0, 7.5), (20.5, 12.0), (16.0, 16.5)]),
    ],
    Rename: [
        Loop(&[(4.0, 20.0), (5.0, 15.5), (16.0, 4.5), (19.5, 8.0), (8.5, 19.0)]),
        Line(&[(13.5, 7.0), (17.0, 10.5)]),
    ],
    Remove: [
        Line(&[(5.5, 5.5), (18.5, 18.5)]),
        Line(&[(18.5, 5.5), (5.5, 18.5)]),
    ],
    More: [
        Dot((5.0, 12.0), 2.1),
        Dot((12.0, 12.0), 2.1),
        Dot((19.0, 12.0), 2.1),
    ],
    Search: [
        Ring((10.5, 10.5), 6.8),
        Line(&[(15.5, 15.5), (21.0, 21.0)]),
    ],
    Recover: [
        Arc((12.0, 12.5), 8.0, -60.0, 210.0),
        Fill(&[(18.6, 1.6), (18.0, 9.0), (12.2, 5.2)]),
        Line(&[(12.0, 8.5), (12.0, 13.0), (15.0, 14.8)]),
    ],
    // Editing.
    Undo: [
        Line(&[(8.5, 4.0), (3.8, 8.7), (8.5, 13.4)]),
        Line(&[
            (4.0, 8.7), (14.0, 8.7), (17.4, 9.8), (19.6, 12.2), (20.0, 14.5),
            (19.2, 17.2), (17.0, 19.2), (14.0, 20.0), (8.0, 20.0),
        ]),
    ],
    Redo: [
        Line(&[(15.5, 4.0), (20.2, 8.7), (15.5, 13.4)]),
        Line(&[
            (20.0, 8.7), (10.0, 8.7), (6.6, 9.8), (4.4, 12.2), (4.0, 14.5),
            (4.8, 17.2), (7.0, 19.2), (10.0, 20.0), (16.0, 20.0),
        ]),
    ],
    Cut: [
        Ring((6.0, 18.0), 2.8),
        Ring((18.0, 18.0), 2.8),
        Line(&[(7.6, 15.6), (17.0, 3.0)]),
        Line(&[(16.4, 15.6), (7.0, 3.0)]),
    ],
    Copy: [
        Box((8.5, 8.5), (20.5, 20.5), 1.8),
        Line(&[(15.5, 5.0), (15.5, 3.5), (3.5, 3.5), (3.5, 15.5), (5.0, 15.5)]),
    ],
    Paste: [
        Line(&[(8.0, 5.0), (5.0, 5.0), (5.0, 21.0), (19.0, 21.0), (19.0, 5.0), (16.0, 5.0)]),
        Box((8.0, 3.0), (16.0, 7.0), 1.0),
    ],
    Delete: [
        Line(&[(3.5, 6.5), (20.5, 6.5)]),
        Line(&[(9.0, 6.0), (9.0, 3.2), (15.0, 3.2), (15.0, 6.0)]),
        Line(&[(5.8, 6.8), (6.8, 21.0), (17.2, 21.0), (18.2, 6.8)]),
        Line(&[(10.0, 10.5), (10.0, 17.0)]),
        Line(&[(14.0, 10.5), (14.0, 17.0)]),
    ],
    // Application.
    Timeline: [
        Box((2.5, 4.0), (14.0, 9.0), 1.0),
        Box((9.0, 14.0), (21.5, 19.0), 1.0),
        Line(&[(17.5, 2.0), (17.5, 11.0)]),
        Line(&[(5.5, 12.0), (5.5, 22.0)]),
    ],
    Settings: [
        Ring((12.0, 12.0), 3.2),
        Loop(&[
            (10.2, 2.8), (13.8, 2.8), (14.5, 5.6), (16.6, 6.8), (19.4, 6.0), (21.2, 9.1),
            (19.1, 11.1), (19.1, 12.9), (21.2, 14.9), (19.4, 18.0), (16.6, 17.2),
            (14.5, 18.4), (13.8, 21.2), (10.2, 21.2), (9.5, 18.4), (7.4, 17.2),
            (4.6, 18.0), (2.8, 14.9), (4.9, 12.9), (4.9, 11.1), (2.8, 9.1), (4.6, 6.0),
            (7.4, 6.8), (9.5, 5.6),
        ]),
    ],
    Info: [
        Ring((12.0, 12.0), 8.8),
        Dot((12.0, 7.8), 1.4),
        Line(&[(12.0, 11.4), (12.0, 16.8)]),
    ],
    // Keys of the Stream Deck.
    Play: [Fill(&[(6.0, 3.5), (20.5, 12.0), (6.0, 20.5)])],
    Pause: [
        FillBox((5.5, 4.0), (10.0, 20.0), 1.0),
        FillBox((14.0, 4.0), (18.5, 20.0), 1.0),
    ],
    FastForward: [
        Fill(&[(3.0, 5.0), (12.0, 12.0), (3.0, 19.0)]),
        Fill(&[(12.0, 5.0), (21.0, 12.0), (12.0, 19.0)]),
    ],
    Left: [Line(&[(15.5, 4.5), (8.0, 12.0), (15.5, 19.5)])],
    Right: [Line(&[(8.5, 4.5), (16.0, 12.0), (8.5, 19.5)])],
    ToStart: [
        Line(&[(5.0, 4.5), (5.0, 19.5)]),
        Fill(&[(19.5, 4.5), (19.5, 19.5), (8.0, 12.0)]),
    ],
    ToEnd: [
        Line(&[(19.0, 4.5), (19.0, 19.5)]),
        Fill(&[(4.5, 4.5), (16.0, 12.0), (4.5, 19.5)]),
    ],
    Flag: [
        Line(&[(5.5, 3.0), (5.5, 21.5)]),
        Fill(&[(6.5, 3.5), (20.0, 8.5), (6.5, 13.5)]),
    ],
    MarkIn: [
        Line(&[(12.0, 3.5), (6.0, 3.5), (6.0, 20.5), (12.0, 20.5)]),
        Fill(&[(10.5, 8.0), (18.0, 12.0), (10.5, 16.0)]),
    ],
    MarkOut: [
        Line(&[(12.0, 3.5), (18.0, 3.5), (18.0, 20.5), (12.0, 20.5)]),
        Fill(&[(13.5, 8.0), (13.5, 16.0), (6.0, 12.0)]),
    ],
    Speaker: [
        Loop(&[(3.0, 9.0), (7.0, 9.0), (12.0, 4.5), (12.0, 19.5), (7.0, 15.0), (3.0, 15.0)]),
        Arc((12.0, 12.0), 4.5, -50.0, 50.0),
        Arc((12.0, 12.0), 8.5, -50.0, 50.0),
    ],
    Muted: [
        Loop(&[(3.0, 9.0), (7.0, 9.0), (12.0, 4.5), (12.0, 19.5), (7.0, 15.0), (3.0, 15.0)]),
        Line(&[(15.5, 9.0), (21.5, 15.0)]),
        Line(&[(21.5, 9.0), (15.5, 15.0)]),
    ],
    Hidden: [
        Loop(&[
            (2.5, 12.0), (6.5, 7.6), (12.0, 5.8), (17.5, 7.6), (21.5, 12.0), (17.5, 16.4),
            (12.0, 18.2), (6.5, 16.4),
        ]),
        Ring((12.0, 12.0), 2.8),
        Line(&[(4.5, 20.0), (19.5, 4.0)]),
    ],
    Headphones: [
        Arc((12.0, 13.0), 8.5, 180.0, 360.0),
        FillBox((2.5, 13.0), (7.0, 20.5), 1.4),
        FillBox((17.0, 13.0), (21.5, 20.5), 1.4),
    ],
    Lock: [
        FillBox((4.5, 11.0), (19.5, 21.0), 1.8),
        Arc((12.0, 8.0), 4.6, 180.0, 360.0),
        Line(&[(7.4, 8.0), (7.4, 11.5)]),
        Line(&[(16.6, 8.0), (16.6, 11.5)]),
    ],
    Split: [
        Box((2.5, 7.0), (9.5, 17.0), 1.2),
        Box((14.5, 7.0), (21.5, 17.0), 1.2),
        Line(&[(12.0, 2.5), (12.0, 21.5)]),
    ],
    TrimStart: [
        Line(&[(6.0, 3.0), (6.0, 21.0)]),
        FillBox((9.5, 7.0), (21.5, 17.0), 1.2),
    ],
    TrimEnd: [
        Line(&[(18.0, 3.0), (18.0, 21.0)]),
        FillBox((2.5, 7.0), (14.5, 17.0), 1.2),
    ],
    CloseGap: [
        FillBox((2.5, 6.0), (7.0, 18.0), 1.0),
        Line(&[(21.0, 12.0), (11.0, 12.0)]),
        Line(&[(15.0, 7.5), (10.5, 12.0), (15.0, 16.5)]),
    ],
    FadeIn: [
        Fill(&[(3.0, 19.0), (21.0, 5.0), (21.0, 19.0)]),
    ],
    FadeOut: [
        Fill(&[(3.0, 5.0), (21.0, 19.0), (3.0, 19.0)]),
    ],
    Dissolve: [
        Box((3.0, 5.0), (21.0, 19.0), 1.4),
        Line(&[(3.5, 5.5), (20.5, 18.5)]),
        Line(&[(3.5, 18.5), (20.5, 5.5)]),
    ],
    Blur: [
        Ring((15.5, 12.0), 5.5),
        Line(&[(2.5, 8.0), (8.5, 8.0)]),
        Line(&[(4.5, 12.0), (7.5, 12.0)]),
        Line(&[(2.5, 16.0), (8.5, 16.0)]),
    ],
    Gauge: [
        Arc((12.0, 13.5), 9.0, 160.0, 380.0),
        Line(&[(12.0, 13.5), (16.5, 8.5)]),
        Dot((12.0, 13.5), 2.0),
    ],
    Swatch: [Dot((12.0, 12.0), 9.0)],
    ZoomIn: [
        Ring((10.5, 10.5), 6.8),
        Line(&[(15.5, 15.5), (21.0, 21.0)]),
        Line(&[(7.5, 10.5), (13.5, 10.5)]),
        Line(&[(10.5, 7.5), (10.5, 13.5)]),
    ],
    ZoomOut: [
        Ring((10.5, 10.5), 6.8),
        Line(&[(15.5, 15.5), (21.0, 21.0)]),
        Line(&[(7.5, 10.5), (13.5, 10.5)]),
    ],
    Fit: [
        Line(&[(3.5, 9.0), (3.5, 4.0), (8.5, 4.0)]),
        Line(&[(15.5, 4.0), (20.5, 4.0), (20.5, 9.0)]),
        Line(&[(20.5, 15.0), (20.5, 20.0), (15.5, 20.0)]),
        Line(&[(8.5, 20.0), (3.5, 20.0), (3.5, 15.0)]),
    ],
    Screen: [
        Box((2.5, 4.0), (21.5, 16.5), 1.6),
        Line(&[(8.0, 20.5), (16.0, 20.5)]),
    ],
    // Small controls.
    Up: [Line(&[(5.0, 15.5), (12.0, 8.5), (19.0, 15.5)])],
    Down: [Line(&[(5.0, 8.5), (12.0, 15.5), (19.0, 8.5)])],
    Reset: [
        Arc((12.0, 12.5), 7.6, -140.0, 150.0),
        Fill(&[(3.0, 3.4), (10.2, 5.6), (4.8, 11.0)]),
    ],
    Link: [
        Line(&[
            (10.5, 7.5), (13.6, 4.4), (16.4, 3.6), (19.2, 4.8), (20.4, 7.6), (19.6, 10.4), (16.5, 13.5),
        ]),
        Line(&[
            (13.5, 16.5), (10.4, 19.6), (7.6, 20.4), (4.8, 19.2), (3.6, 16.4), (4.4, 13.6), (7.5, 10.5),
        ]),
        Line(&[(9.0, 15.0), (15.0, 9.0)]),
    ],
    FlipHorizontal: [
        Line(&[(12.0, 3.0), (12.0, 21.0)]),
        Fill(&[(9.0, 6.0), (9.0, 18.0), (2.5, 18.0)]),
        Loop(&[(15.0, 6.0), (15.0, 18.0), (21.5, 18.0)]),
    ],
    FlipVertical: [
        Line(&[(3.0, 12.0), (21.0, 12.0)]),
        Fill(&[(6.0, 9.0), (18.0, 9.0), (18.0, 2.5)]),
        Loop(&[(6.0, 15.0), (18.0, 15.0), (18.0, 21.5)]),
    ],
    AlignLeft: [
        Line(&[(4.0, 3.0), (4.0, 21.0)]),
        FillBox((7.0, 6.0), (20.0, 10.0), 0.8),
        FillBox((7.0, 14.0), (14.0, 18.0), 0.8),
    ],
    AlignCenter: [
        Line(&[(12.0, 3.0), (12.0, 21.0)]),
        FillBox((4.0, 6.0), (20.0, 10.0), 0.8),
        FillBox((7.5, 14.0), (16.5, 18.0), 0.8),
    ],
    AlignRight: [
        Line(&[(20.0, 3.0), (20.0, 21.0)]),
        FillBox((4.0, 6.0), (17.0, 10.0), 0.8),
        FillBox((10.0, 14.0), (17.0, 18.0), 0.8),
    ],
    AlignTop: [
        Line(&[(3.0, 4.0), (21.0, 4.0)]),
        FillBox((6.0, 7.0), (10.0, 20.0), 0.8),
        FillBox((14.0, 7.0), (18.0, 14.0), 0.8),
    ],
    AlignMiddle: [
        Line(&[(3.0, 12.0), (21.0, 12.0)]),
        FillBox((6.0, 4.0), (10.0, 20.0), 0.8),
        FillBox((14.0, 7.5), (18.0, 16.5), 0.8),
    ],
    AlignBottom: [
        Line(&[(3.0, 20.0), (21.0, 20.0)]),
        FillBox((6.0, 4.0), (10.0, 17.0), 0.8),
        FillBox((14.0, 10.0), (18.0, 17.0), 0.8),
    ],
}

/// The icon as the content of an SVG of the size of the grid.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn svg(icon: Icon, color: &str) -> String {
    let points = |points: &[P]| -> String {
        let pairs: Vec<String> = points.iter().map(|(x, y)| format!("{x},{y}")).collect();
        pairs.join(" ")
    };
    let stroke = format!(
        r#"fill="none" stroke="{color}" stroke-width="{LINE}" stroke-linecap="round" stroke-linejoin="round""#
    );
    let shape = |part: &Part| match *part {
        Line(line) => format!(r#"<polyline points="{}" {stroke}/>"#, points(line)),
        Loop(line) => format!(r#"<polygon points="{}" {stroke}/>"#, points(line)),
        Fill(corners) => format!(r#"<polygon points="{}" fill="{color}"/>"#, points(corners)),
        Ring((x, y), r) => format!(r#"<circle cx="{x}" cy="{y}" r="{r}" {stroke}/>"#),
        Dot((x, y), r) => format!(r#"<circle cx="{x}" cy="{y}" r="{r}" fill="{color}"/>"#),
        Arc((x, y), r, from, to) => {
            let at = |degrees: f32| {
                let (sin, cos) = degrees.to_radians().sin_cos();
                format!("{:.3} {:.3}", x + r * cos, y + r * sin)
            };
            let large = u8::from((to - from).abs() > 180.0);
            format!(
                r#"<path d="M{} A{r} {r} 0 {large} 1 {}" {stroke}/>"#,
                at(from),
                at(to)
            )
        }
        Box(min, max, r) | FillBox(min, max, r) => {
            let (width, height) = (max.0 - min.0, max.1 - min.1);
            let paint = match part {
                Box(..) => stroke.clone(),
                _ => format!(r#"fill="{color}""#),
            };
            format!(
                r#"<rect x="{}" y="{}" width="{width}" height="{height}" rx="{r}" {paint}/>"#,
                min.0, min.1
            )
        }
    };
    icon.parts().iter().map(shape).collect()
}

pub(crate) fn paint(painter: &Painter, icon: Icon, center: Pos2, size: f32, color: Color32) {
    let scale = size / GRID;
    let origin = center - Vec2::splat(size / 2.0);
    let at = |(x, y): P| origin + vec2(x, y) * scale;
    let points = |points: &[P]| points.iter().map(|p| at(*p)).collect::<Vec<_>>();
    // Thinner than a pixel it would only fade.
    let stroke = Stroke::new((LINE * scale).max(1.15), color);
    for part in icon.parts() {
        match *part {
            Line(line) => {
                painter.add(egui::Shape::line(points(line), stroke));
            }
            Loop(line) => {
                painter.add(egui::Shape::closed_line(points(line), stroke));
            }
            Fill(corners) => {
                painter.add(egui::Shape::convex_polygon(
                    points(corners),
                    color,
                    Stroke::NONE,
                ));
            }
            Ring(center, r) => {
                painter.circle_stroke(at(center), r * scale, stroke);
            }
            Dot(center, r) => {
                painter.circle_filled(at(center), r * scale, color);
            }
            Arc(center, r, from, to) => {
                let center = at(center);
                let arc = (0..=24)
                    .map(|i| {
                        let angle = (from + (to - from) * i as f32 / 24.0).to_radians();
                        center + r * scale * vec2(angle.cos(), angle.sin())
                    })
                    .collect();
                painter.add(egui::Shape::line(arc, stroke));
            }
            Box(min, max, r) => {
                painter.rect_stroke(
                    Rect::from_min_max(at(min), at(max)),
                    r * scale,
                    stroke,
                    egui::StrokeKind::Middle,
                );
            }
            FillBox(min, max, r) => {
                painter.rect_filled(Rect::from_min_max(at(min), at(max)), r * scale, color);
            }
        }
    }
}

/// Button with `icon` before its text, in the text's color.
pub(crate) fn button(
    ui: &mut egui::Ui,
    icon: Icon,
    text: impl Into<egui::WidgetText>,
) -> egui::Response {
    menu_item(ui, true, Some(icon), text)
}

/// Like `button`; without an icon the text keeps the place of the others'.
pub(crate) fn menu_item(
    ui: &mut egui::Ui,
    enabled: bool,
    icon: Option<Icon>,
    text: impl Into<egui::WidgetText>,
) -> egui::Response {
    let response = ui.add_enabled(enabled, egui::Button::new((gap(ui), text.into())));
    paint_in_gap(ui, icon, enabled, &response);
    response
}

pub(crate) fn submenu(
    ui: &mut egui::Ui,
    icon: Option<Icon>,
    text: impl Into<egui::WidgetText>,
    content: impl FnOnce(&mut egui::Ui),
) -> egui::Response {
    let response = ui.menu_button((gap(ui), text.into()), content).response;
    paint_in_gap(ui, icon, ui.is_enabled(), &response);
    response
}

fn gap(ui: &egui::Ui) -> egui::Atom<'static> {
    let size = ui.text_style_height(&egui::TextStyle::Button);
    egui::Atom::custom(egui::Id::new("icon"), Vec2::splat(size))
}

fn paint_in_gap(ui: &egui::Ui, icon: Option<Icon>, enabled: bool, response: &egui::Response) {
    let Some(icon) = icon.filter(|_| ui.is_rect_visible(response.rect)) else {
        return;
    };
    let size = ui.text_style_height(&egui::TextStyle::Button);
    let left = response.rect.left() + ui.spacing().button_padding.x;
    let center = pos2(left + size / 2.0, response.rect.center().y);
    let mut color = ui.style().interact(response).text_color();
    if !enabled {
        color = color.gamma_multiply(ui.visuals().disabled_alpha());
    }
    paint(ui.painter(), icon, center, size, color);
}

/// Square button with only an icon; `hint` names it.
pub(crate) fn icon_button(
    ui: &mut egui::Ui,
    icon: Icon,
    selected: bool,
    hint: impl Into<egui::WidgetText>,
) -> egui::Response {
    square(ui, icon, selected).on_hover_text(hint)
}

/// `icon_button` as a widget, for `add_enabled`.
pub(crate) struct IconButton(pub Icon);

impl egui::Widget for IconButton {
    fn ui(self, ui: &mut egui::Ui) -> egui::Response {
        square(ui, self.0, false)
    }
}

fn square(ui: &mut egui::Ui, icon: Icon, selected: bool) -> egui::Response {
    let side = ui.spacing().interact_size.y;
    let (rect, response) = ui.allocate_exact_size(vec2(side + 6.0, side), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let visuals = ui.style().interact_selectable(&response, selected);
        let painter = ui.painter();
        painter.rect_filled(rect, visuals.corner_radius, visuals.weak_bg_fill);
        let color = visuals.fg_stroke.color;
        paint(painter, icon, rect.center(), side * 0.75, color);
    }
    response
}

#[cfg(test)]
#[path = "tests/icons.rs"]
mod tests;
