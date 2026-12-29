use super::*;
use vv_core::FrameIdx;

fn app_at(fps: Rational) -> (VenturiApp, TimelineId) {
    let mut app = VenturiApp::default();
    let id = app.create_timeline("T".into(), fps, (1920, 1080));
    app.timeline_id = Some(id);
    let mut clip = vv_core::Clip::from_source_range(
        vv_core::ClipId(900),
        vv_core::ClipSource::SolidColor,
        0,
        1200,
        0,
        Rational::one(),
    );
    clip.effects.color = Some(vv_core::Keyframed::constant(vv_core::Rgba::gray(0.5)));
    app.session.apply(Box::new(vv_core::InsertClip {
        timeline: id,
        track_index: 0,
        clip,
    }));
    app.follow_timeline_rate();
    (app, id)
}

fn place(app: &VenturiApp) -> (FrameIdx, Option<FrameIdx>, Option<FrameIdx>) {
    let state = &app.timeline_state;
    let marks = &state.export_marks;
    (state.playhead, marks.mark_in, marks.mark_out)
}

#[test]
fn the_playhead_and_the_marks_stay_on_their_second_through_undo() {
    let (mut app, id) = app_at(Rational::new(120, 1));
    app.timeline_state.playhead = 960;
    app.timeline_state.export_marks.mark_in = Some(120);
    app.timeline_state.export_marks.mark_out = Some(1080);
    app.set_timeline_format(
        id,
        TimelineFormat {
            fps: Rational::new(60, 1),
            resolution: (1280, 720),
        },
    );
    assert_eq!(app.session.project.timelines[id].total_frames(), 600);
    assert_eq!(place(&app), (480, Some(60), Some(540)));
    app.undo();
    assert_eq!(place(&app), (960, Some(120), Some(1080)));
    app.redo();
    assert_eq!(place(&app), (480, Some(60), Some(540)));
}

#[test]
fn an_unchanged_or_invalid_format_adds_no_undo_step() {
    let (mut app, id) = app_at(Rational::new(60, 1));
    let generation = app.session.history.generation();
    let current = TimelineFormat::of(&app.session.project.timelines[id]);
    app.set_timeline_format(id, current);
    app.set_timeline_format(
        id,
        TimelineFormat {
            fps: Rational::new(0, 1),
            ..current
        },
    );
    assert_eq!(app.session.history.generation(), generation);
}

#[test]
fn a_rate_or_size_out_of_the_lists_is_shown_as_custom() {
    let edit = |fps, resolution| FormatEdit::new(TimelineFormat { fps, resolution });
    let listed = edit(Rational::new(144, 1), (3840, 2160));
    assert!(!listed.custom_fps && !listed.custom_resolution);
    let other = edit(Rational::new(75, 1), (1600, 900));
    assert!(other.custom_fps && other.custom_resolution);
}

#[test]
fn rates_are_written_without_useless_zeros() {
    let label = |num, den| fps_label(Rational::new(num, den));
    assert_eq!(label(60, 1), "60");
    assert_eq!(label(60000, 1001), "59.94");
    assert_eq!(label(24000, 1001), "23.976");
    assert_eq!(label(25, 2), "12.5");
}
