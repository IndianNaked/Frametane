use super::*;
use vv_core::{Track, TrackKind};

const FRAME: egui::Rect = egui::Rect {
    min: egui::pos2(0.0, 0.0),
    max: egui::pos2(320.0, 240.0),
};

/// Three colors filling the frame, the topmost moved to its right half.
fn app() -> VenturiApp {
    let mut app = VenturiApp::default();
    let id = app.session.project.timelines.insert(vv_core::Timeline {
        name: "T".into(),
        fps: vv_core::Rational::new(25, 1),
        resolution: (320, 240),
        tracks: Vec::new(),
        markers: Vec::new(),
        master: Default::default(),
    });
    app.timeline_id = Some(id);
    for number in 1..=3 {
        let mut clip = Clip::from_source_range(
            ClipId(number),
            ClipSource::SolidColor,
            0,
            50,
            0,
            vv_core::Rational::one(),
        );
        if number == 3 {
            *clip
                .effects
                .transform
                .track_mut(vv_core::TransformParam::PositionX) =
                vv_core::Keyframed::constant(160.0);
        }
        let mut track = Track::new(TrackKind::Video);
        track.insert_sorted(clip);
        app.session.project.timelines[id].tracks.push(track);
    }
    app
}

fn click(app: &mut VenturiApp, ctx: &egui::Context, x: f32) -> Option<u64> {
    let pos = egui::pos2(x, 120.0);
    let button = |pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let frames = [
        vec![egui::Event::PointerMoved(pos)],
        vec![button(true)],
        vec![button(false)],
    ];
    for events in frames {
        let input = egui::RawInput {
            screen_rect: Some(FRAME),
            events,
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            // The handles sense the drags of the whole viewer.
            ui.interact(FRAME, ui.id().with("handles"), egui::Sense::drag());
            app.pick_in_viewer(ui, FRAME, FRAME, &[]);
        });
        output.textures_delta.clear();
    }
    let selected = &app.timeline_state.selected;
    assert!(selected.len() < 2);
    selected.first().map(|(_, clip)| clip.0)
}

#[test]
fn clicking_again_selects_what_is_behind_and_then_starts_over() {
    let (mut app, ctx) = (app(), egui::Context::default());
    let picked: Vec<_> = (0..4).map(|_| click(&mut app, &ctx, 250.0)).collect();
    assert_eq!(picked, [Some(3), Some(2), Some(1), Some(3)]);
    assert_eq!(click(&mut app, &ctx, 50.0), Some(2), "3 is not there");
}

#[test]
fn another_place_starts_from_the_top_and_an_empty_one_selects_nothing() {
    let (mut app, ctx) = (app(), egui::Context::default());
    click(&mut app, &ctx, 250.0);
    click(&mut app, &ctx, 250.0);
    assert_eq!(click(&mut app, &ctx, 200.0), Some(3));
    let id = app.timeline_id.unwrap();
    for track in &mut app.session.project.timelines[id].tracks[..2] {
        track.locked = true;
    }
    assert_eq!(click(&mut app, &ctx, 50.0), None);
}

#[test]
fn a_title_is_only_where_its_text_is() {
    let title = TitleParams {
        position: [100.0, 50.0],
        anchor: (HAnchor::Left, VAnchor::Top),
        ..Default::default()
    };
    let metrics = vv_core::TitleMetrics {
        block: (40.0, 20.0),
        padding: 5.0,
    };
    let covers = |p| title_covers(&title, &Transform::default(), (320, 240), &metrics, p);
    assert!(covers([120.0, 40.0]) && covers([96.0, 54.0]));
    assert!(!covers([80.0, 40.0]) && !covers([120.0, 60.0]) && !covers([0.0, 0.0]));
}
