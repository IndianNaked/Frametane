use super::*;
use crate::tests::app_with_av_media;

const V: usize = 0;
const A: usize = 2;

/// V1, V2, A1 at 25 fps: 0-50 and 50-100 on V1, each linked to its audio on
/// A1. V2 is empty.
fn app() -> VenturiApp {
    let kinds = [TrackKind::Video, TrackKind::Video, TrackKind::Audio];
    let (mut app, media, timeline) = app_with_av_media(&kinds, true, 1);
    for (group, start) in [(1, 0), (2, 50)] {
        for (track, id) in [(V, group), (A, group + 10)] {
            let source = ClipSource::Media(media);
            let one = vv_core::Rational::one();
            let mut clip = Clip::from_source_range(ClipId(id), source, 0, 50, start, one);
            clip.linked_group = Some(vv_core::LinkGroupId(group));
            app.session.project.timelines[timeline].tracks[track].insert_sorted(clip);
        }
    }
    app
}

fn run(app: &mut VenturiApp, action: Action) {
    app.run_command(&egui::Context::default(), action);
}

fn select(app: &mut VenturiApp, clips: &[ClipKey]) {
    app.timeline_state
        .set_selection(clips.iter().copied().collect(), None);
}

/// `(start, end)` of the clips of a track.
fn spans(app: &VenturiApp, track: usize) -> Vec<(FrameIdx, FrameIdx)> {
    app.timeline().unwrap().tracks[track]
        .clips
        .iter()
        .map(|c| (c.timeline_start, c.timeline_end()))
        .collect()
}

#[test]
fn no_command_panics_with_or_without_a_timeline() {
    // They open a system window.
    const SKIPPED: [Action; 2] = [Action::ImportOtio, Action::ExportOtio];
    let (mut empty, mut full) = (VenturiApp::default(), app());
    let (project, timeline) = (full.session.project.clone(), full.timeline_id);
    for &action in Action::ALL.iter().filter(|a| !SKIPPED.contains(a)) {
        run(&mut empty, action);
        for selection in [&[] as &[_], &[(V, ClipId(1)), (A, ClipId(11))]] {
            full.session.project = project.clone();
            full.timeline_id = timeline;
            select(&mut full, selection);
            full.timeline_state.playhead = 20;
            run(&mut full, action);
        }
    }
}

#[test]
fn the_playhead_jumps_between_cuts_and_markers() {
    let mut app = app();
    run(&mut app, Action::NextCut);
    assert_eq!(app.timeline_state.playhead, 50);
    run(&mut app, Action::GoToEnd);
    assert_eq!(app.timeline_state.playhead, 100);
    run(&mut app, Action::PreviousCut);
    assert_eq!(app.timeline_state.playhead, 50);
    app.add_marker_at_playhead();
    run(&mut app, Action::Back1Second);
    assert_eq!(app.timeline_state.playhead, 25);
    run(&mut app, Action::NextMarker);
    assert_eq!(app.timeline_state.playhead, 50);
    run(&mut app, Action::DeleteMarker);
    assert!(app.timeline().unwrap().markers.is_empty());
    run(&mut app, Action::GoToStart);
    run(&mut app, Action::Back5Frames);
    assert_eq!(app.timeline_state.playhead, 0);
}

#[test]
fn the_edges_come_to_the_playhead_in_one_step() {
    let mut app = app();
    app.timeline_state.playhead = 20;
    run(&mut app, Action::TrimStartToPlayhead);
    assert_eq!(spans(&app, V), [(20, 50), (50, 100)]);
    assert_eq!(spans(&app, A), [(20, 50), (50, 100)]);
    assert_eq!(app.session.history.position(), 1);
}

#[test]
fn a_ripple_trim_closes_the_gap() {
    let mut app = app();
    app.timeline_state.playhead = 70;
    run(&mut app, Action::RippleTrimStart);
    assert_eq!(spans(&app, V), [(0, 50), (50, 80)]);
    assert_eq!(spans(&app, A), [(0, 50), (50, 80)]);
    assert_eq!(app.timeline_state.playhead, 50);
    app.timeline_state.playhead = 40;
    run(&mut app, Action::RippleTrimEnd);
    assert_eq!(spans(&app, V), [(0, 40), (40, 70)]);
    assert_eq!(app.session.history.position(), 2);
}

/// A second pair of clips after a gap of 10 frames.
fn app_with_a_later_clip() -> VenturiApp {
    let mut app = app();
    let timeline = app.timeline_id.unwrap();
    for track in [V, A] {
        let tracks = &mut app.session.project.timelines[timeline].tracks;
        let mut clip = tracks[track].clips[1].clone();
        clip.id = ClipId(clip.id.0 + 100);
        clip.linked_group = Some(vv_core::LinkGroupId(3));
        clip.timeline_start = 110;
        tracks[track].insert_sorted(clip);
    }
    app
}

#[test]
fn the_gap_of_a_trim_closes_and_the_next_one_stays() {
    for (edge, playhead, starts) in [
        (
            Action::TrimEndToPlayhead,
            20,
            [(0, 20), (20, 70), (80, 130)],
        ),
        (
            Action::TrimStartToPlayhead,
            70,
            [(0, 50), (50, 80), (90, 140)],
        ),
    ] {
        let mut app = app_with_a_later_clip();
        app.timeline_state.playhead = playhead;
        run(&mut app, edge);
        run(&mut app, Action::CloseGap);
        assert_eq!(spans(&app, V), starts);
        assert_eq!(spans(&app, A), starts);
        assert_eq!(app.timeline_state.playhead, starts[1].0);
        assert_eq!(app.session.history.position(), 2);
        run(&mut app, Action::CloseGap);
        assert_eq!(spans(&app, V), starts, "pressed again it does nothing");
    }
}

#[test]
fn the_gap_of_a_dragged_edge_closes() {
    let mut app = app_with_a_later_clip();
    app.apply_to_timeline(PendingAction::Trim {
        trims: vec![
            (ClipId(1), V, TrimEdge::End, 30),
            (ClipId(11), A, TrimEdge::End, 30),
        ],
        overwritten: Vec::new(),
    });
    app.timeline_state.playhead = 105;
    run(&mut app, Action::CloseGap);
    assert_eq!(spans(&app, V), [(0, 30), (30, 80), (90, 140)]);
    assert_eq!(spans(&app, A), [(0, 30), (30, 80), (90, 140)]);
}

#[test]
fn the_gap_of_a_deleted_piece_closes_wherever_the_playhead_is() {
    let mut app = app_with_a_later_clip();
    select(&mut app, &[(V, ClipId(1)), (A, ClipId(11))]);
    app.delete_selected();
    app.timeline_state.playhead = 105;
    run(&mut app, Action::CloseGap);
    assert_eq!(spans(&app, V), [(0, 50), (60, 110)]);
    assert_eq!(spans(&app, A), [(0, 50), (60, 110)]);
}

#[test]
fn without_a_trim_the_gap_is_the_one_pointed_at() {
    let closed = [(0, 50), (50, 100), (100, 150)];
    let point: [fn(&mut VenturiApp); 3] = [
        |app| select(app, &[(V, ClipId(2)), (A, ClipId(12))]),
        |app| app.timeline_state.playhead = 105,
        |app| app.timeline_state.selected_gap = Some((V, 100, 110)),
    ];
    for point in point {
        let mut app = app_with_a_later_clip();
        point(&mut app);
        run(&mut app, Action::CloseGap);
        assert_eq!(spans(&app, V), closed);
        assert_eq!(spans(&app, A), closed);
    }
}

#[test]
fn a_nudge_stops_at_the_start() {
    let mut app = app();
    select(&mut app, &[(V, ClipId(1)), (A, ClipId(11))]);
    run(&mut app, Action::NudgeLeft);
    assert_eq!(app.session.history.position(), 0);
    select(&mut app, &[(V, ClipId(2)), (A, ClipId(12))]);
    run(&mut app, Action::NudgeRight10);
    assert_eq!(spans(&app, V), [(0, 50), (60, 110)]);
    assert_eq!(spans(&app, A), [(0, 50), (60, 110)]);
}

#[test]
fn a_clip_goes_up_a_track_and_its_audio_stays() {
    let mut app = app();
    select(&mut app, &[(V, ClipId(2)), (A, ClipId(12))]);
    run(&mut app, Action::MoveToTrackAbove);
    assert_eq!(spans(&app, V), [(0, 50)]);
    assert_eq!(spans(&app, 1), [(50, 100)]);
    assert_eq!(spans(&app, A).len(), 2);
    assert!(app.timeline_state.selected.contains(&(1, ClipId(2))));
    run(&mut app, Action::MoveToTrackAbove);
    assert_eq!(app.session.history.position(), 1, "no track over V2");
}

#[test]
fn a_duplicate_goes_after_the_selection() {
    let mut app = app();
    select(&mut app, &[(V, ClipId(2)), (A, ClipId(12))]);
    run(&mut app, Action::Duplicate);
    assert_eq!(spans(&app, V), [(0, 50), (50, 100), (100, 150)]);
    assert_eq!(spans(&app, A), [(0, 50), (50, 100), (100, 150)]);
}

#[test]
fn linked_clips_come_apart_and_back() {
    let mut app = app();
    let clips = [(V, ClipId(1)), (A, ClipId(11))];
    select(&mut app, &clips);
    run(&mut app, Action::ToggleLink);
    assert!(
        clips
            .iter()
            .all(|&c| app.clip(c).unwrap().linked_group.is_none())
    );
    select(&mut app, &clips);
    run(&mut app, Action::ToggleLink);
    assert!(
        clips
            .iter()
            .all(|&c| app.clip(c).unwrap().linked_group.is_some())
    );
}

#[test]
fn the_volume_changes_on_the_audio_only() {
    let mut app = app();
    select(&mut app, &[(V, ClipId(1)), (A, ClipId(11))]);
    run(&mut app, Action::VolumeDown);
    run(&mut app, Action::VolumeDown);
    let gain = |app: &VenturiApp, clip| app.clip(clip).unwrap().effects.gain_db.default;
    assert_eq!(gain(&app, (A, ClipId(11))), -2.0);
    assert_eq!(gain(&app, (V, ClipId(1))), 0.0);
    run(&mut app, Action::VolumeReset);
    assert_eq!(gain(&app, (A, ClipId(11))), 0.0);
}

#[test]
fn a_track_is_found_by_its_number() {
    let mut app = app();
    run(&mut app, Action::LockV2);
    run(&mut app, Action::MuteA1);
    run(&mut app, Action::MuteA2);
    let tracks = &app.timeline().unwrap().tracks;
    assert!(tracks[1].locked && tracks[A].muted);
    run(&mut app, Action::MuteA1);
    assert!(!app.timeline().unwrap().tracks[A].muted);
}

#[test]
fn the_next_clip_is_selected_with_its_audio() {
    let mut app = app();
    select(&mut app, &[(V, ClipId(1)), (A, ClipId(11))]);
    run(&mut app, Action::SelectNextClip);
    let expected = BTreeSet::from([(V, ClipId(2)), (A, ClipId(12))]);
    assert_eq!(app.timeline_state.selected, expected);
}

#[test]
fn locked_clips_are_left_alone() {
    let mut app = app();
    let timeline = app.timeline_id.unwrap();
    app.session.project.timelines[timeline].tracks[V].locked = true;
    app.timeline_state.playhead = 20;
    run(&mut app, Action::TrimEndToPlayhead);
    run(&mut app, Action::SplitAll);
    assert_eq!(spans(&app, V), [(0, 50), (50, 100)]);
}

#[test]
fn a_preset_keeps_its_keys_from_a_new_default() {
    let press = |app: &mut VenturiApp| {
        let ctx = egui::Context::default();
        let mut input = egui::RawInput::default();
        input.events.push(egui::Event::Key {
            key: egui::Key::N,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        let mut output = ctx.run_ui(input, |ui| app.handle_shortcuts(ui));
        output.textures_delta.clear();
    };
    let mut app = app();
    let before = app.snapping_enabled;
    press(&mut app);
    assert_ne!(app.snapping_enabled, before);
    let format = crate::paste_attributes::TimelineFormat {
        fps: vv_core::Rational::new(25, 1),
        resolution: (320, 240),
    };
    let mut preset = crate::library::AttributePreset::new("p".into(), format, None, None);
    preset.shortcut = Some(crate::settings::Shortcut::plain(egui::Key::N));
    app.library.presets.push(("p".into(), preset));
    press(&mut app);
    assert_ne!(app.snapping_enabled, before, "the preset got the key");
}
