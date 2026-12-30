use super::*;
use crate::{
    CrossTransition, Ease, History, Interpolation, MarkerId, MediaMeta, PushDirection, Track,
    TrackKind, TransitionKind,
};

const fn fps(n: i32) -> Rational {
    Rational::new(n, 1)
}

fn media(project: &mut Project, rate: Rational, frames: FrameIdx) -> MediaId {
    project.media_pool.insert(MediaItem {
        path: "clip.mp4".into(),
        meta: MediaMeta {
            duration_frames: frames,
            fps: rate,
            width: 1920,
            height: 1080,
            has_video: true,
            has_audio: true,
            sample_rate: 48_000,
            channels: 2,
            audio_streams: 1,
            file: Default::default(),
        },
        content_hash: 1,
        compound: None,
        folder: None,
    })
}

fn clip(
    project: &mut Project,
    source: ClipSource,
    source_range: std::ops::Range<FrameIdx>,
    start: FrameIdx,
    timeline_fps: Rational,
) -> Clip {
    let rate = match source {
        ClipSource::Media(id) => {
            Rational::conform_rate(timeline_fps, project.media_pool[id].meta.fps)
        }
        _ => Rational::one(),
    };
    let id = project.alloc_clip_id();
    Clip::from_source_range(
        id,
        source,
        source_range.start,
        source_range.end,
        start,
        rate,
    )
}

fn timeline(project: &mut Project, rate: Rational, clips: Vec<Clip>) -> TimelineId {
    let mut video = Track::new(TrackKind::Video);
    video.clips = clips;
    let mut audio = Track::new(TrackKind::Audio);
    audio.clips = video.clips.clone();
    for clip in &mut audio.clips {
        clip.id = project.alloc_clip_id();
    }
    let id = project.timelines.insert(Timeline {
        name: "Timeline".into(),
        fps: rate,
        resolution: (1920, 1080),
        tracks: vec![video, audio],
        markers: Vec::new(),
        master: Default::default(),
    });
    project.insert_timeline_item(id, None);
    id
}

fn set(project: &mut Project, history: &mut History, id: TimelineId, rate: i32) {
    let resolution = project.timelines[id].resolution;
    let format = TimelineFormat {
        fps: fps(rate),
        resolution,
    };
    history.do_command(project, Box::new(SetTimelineFormat::new(id, format)));
}

fn json(project: &Project) -> String {
    serde_json::to_string(&project.timelines).unwrap()
}

/// 120, 60, 59.94, 144 and 240 fps footage side by side, cut and sped up.
fn mixed(project: &mut Project) -> TimelineId {
    let mut clips = Vec::new();
    let mut at = 0;
    for (rate, speed) in [
        (fps(120), Rational::one()),
        (fps(60), Rational::new(2, 1)),
        (Rational::new(60000, 1001), Rational::one()),
        (fps(144), Rational::new(1, 2)),
        (fps(240), Rational::one()),
    ] {
        let id = media(project, rate, 2000);
        let mut c = clip(project, ClipSource::Media(id), 101..1207, at, fps(120));
        c.set_speed(speed, c.conform_rate());
        at = c.timeline_end();
        clips.push(c);
    }
    timeline(project, fps(120), clips)
}

#[test]
fn every_clip_keeps_its_seconds_and_the_cuts_stay_closed() {
    for to in [24, 30, 60, 75, 90, 144, 240] {
        let mut project = Project::default();
        let id = mixed(&mut project);
        let before = project.timelines[id].clone();
        set(&mut project, &mut History::default(), id, to);
        let after = &project.timelines[id];
        let secs = |frames: FrameIdx, rate: Rational| frames as f64 / rate.as_f64();
        let half_frame = 0.5 / f64::from(to) + 1e-9;
        for (old, new) in before.tracks.iter().zip(&after.tracks) {
            for (a, b) in old.clips.iter().zip(&new.clips) {
                let same = |a: FrameIdx, b: FrameIdx| {
                    (secs(a, before.fps) - secs(b, after.fps)).abs() <= half_frame
                };
                assert!(same(a.timeline_start, b.timeline_start), "{to} fps");
                assert!(same(a.timeline_end(), b.timeline_end()), "{to} fps");
                assert_eq!(a.speed(), b.speed());
                let source =
                    |c: &Clip, rate: Rational, frame| c.media_secs_at(frame, rate.as_f64());
                let drift = source(a, before.fps, a.timeline_start)
                    - source(b, after.fps, b.timeline_start);
                // A whole frame where the media would otherwise run out.
                assert!(drift.abs() <= 2.0 * half_frame * a.speed().as_f64());
            }
            for pair in new.clips.windows(2) {
                assert_eq!(pair[0].timeline_end(), pair[1].timeline_start);
            }
        }
        let [video, audio] = &after.tracks[..] else {
            panic!()
        };
        for (v, a) in video.clips.iter().zip(&audio.clips) {
            assert_eq!(
                (v.timeline_start, v.timeline_len, v.source_offset),
                (a.timeline_start, a.timeline_len, a.source_offset),
                "picture and sound move together"
            );
        }
    }
}

#[test]
fn undo_and_redo_are_exact() {
    let mut project = Project::default();
    let id = mixed(&mut project);
    let before = json(&project);
    let mut history = History::default();
    set(&mut project, &mut history, id, 60);
    let after = json(&project);
    assert_ne!(before, after);
    history.undo(&mut project);
    assert_eq!(json(&project), before);
    history.redo(&mut project);
    assert_eq!(json(&project), after);
}

#[test]
fn a_clip_never_reaches_past_its_media() {
    for (rate, to, frames) in [
        (120, 60, 1001),
        (60, 144, 333),
        (240, 60, 1003),
        (144, 60, 997),
    ] {
        let mut project = Project::default();
        let m = media(&mut project, fps(rate), frames);
        let c = clip(&mut project, ClipSource::Media(m), 7..frames, 3, fps(120));
        let id = timeline(&mut project, fps(120), vec![c]);
        set(&mut project, &mut History::default(), id, to);
        let c = &project.timelines[id].tracks[0].clips[0];
        assert!(
            c.source_out() <= frames,
            "{rate} to {to}: {}",
            c.source_out()
        );
    }
}

#[test]
fn keyframes_of_media_stay_on_their_picture_and_of_titles_on_their_second() {
    let mut project = Project::default();
    let m = media(&mut project, fps(120), 1200);
    let mut footage = clip(&mut project, ClipSource::Media(m), 0..600, 0, fps(120));
    let mut title = clip(&mut project, ClipSource::Text, 0..600, 600, fps(120));
    for c in [&mut footage, &mut title] {
        let zoom = c.effects.transform.track_mut(TransformParam::ZoomX);
        zoom.upsert(120, 2.0, Interpolation::Linear);
        zoom.upsert(360, 1.0, Interpolation::Linear);
    }
    let id = timeline(&mut project, fps(120), vec![footage, title]);
    set(&mut project, &mut History::default(), id, 60);
    let clips = &project.timelines[id].tracks[0].clips;
    let at = |c: &Clip| -> Vec<FrameIdx> {
        let zoom = c.effects.transform.track(TransformParam::ZoomX);
        zoom.keyframes().iter().map(|k| k.0).collect()
    };
    assert_eq!(at(&clips[0]), [120, 360], "in frames of the footage");
    assert_eq!(at(&clips[1]), [60, 180], "in frames of the timeline");
}

#[test]
fn fades_transitions_and_markers_keep_their_seconds() {
    let mut project = Project::default();
    let m = media(&mut project, fps(60), 1200);
    let mut a = clip(&mut project, ClipSource::Media(m), 60..360, 0, fps(120));
    let b = clip(&mut project, ClipSource::Media(m), 500..800, 600, fps(120));
    let transition = |duration| Transition {
        kind: TransitionKind::Push,
        duration,
        direction: PushDirection::Right,
        ease: Ease::None,
        curve: 0.0,
    };
    a.fade_in = 60;
    a.effects.transition_in = Some(transition(30));
    let crossing = CrossTransition {
        left_clip: a.id,
        right_clip: b.id,
        transition: transition(24),
    };
    let id = timeline(&mut project, fps(120), vec![a, b]);
    project.timelines[id].tracks[0].crossings = vec![crossing];
    project.timelines[id].markers = vec![crate::Marker {
        id: MarkerId(0),
        start: 240,
        duration: 120,
        note: String::new(),
        color: crate::Marker::default_color(),
    }];
    project.view.playheads.insert(id, 480);
    let mut history = History::default();
    set(&mut project, &mut history, id, 60);
    let tl = &project.timelines[id];
    let a = &tl.tracks[0].clips[0];
    assert_eq!(a.fade_in, 30);
    assert_eq!(a.effects.transition_in.as_ref().unwrap().duration, 15);
    assert_eq!(tl.tracks[0].crossings[0].transition.duration, 12);
    assert!(tl.tracks[0].crossing_at(300).is_some());
    assert_eq!((tl.markers[0].start, tl.markers[0].duration), (120, 60));
    assert_eq!(project.view.playheads[&id], 240);
    history.undo(&mut project);
    assert_eq!(project.view.playheads[&id], 480);
}

#[test]
fn clips_shorter_than_a_frame_do_not_overlap() {
    let mut project = Project::default();
    let m = media(&mut project, fps(240), 1000);
    let clips = (0..8)
        .map(|i| clip(&mut project, ClipSource::Media(m), i..i + 1, i, fps(240)))
        .collect();
    let id = timeline(&mut project, fps(240), clips);
    set(&mut project, &mut History::default(), id, 60);
    for track in &project.timelines[id].tracks {
        assert!(track.clips.iter().all(|c| c.timeline_len >= 1));
        for pair in track.clips.windows(2) {
            assert!(pair[0].timeline_end() <= pair[1].timeline_start);
        }
    }
}

#[test]
fn a_compound_of_the_same_rate_follows_and_another_does_not() {
    let mut project = Project::default();
    let m = media(&mut project, fps(120), 1200);
    let inside = clip(&mut project, ClipSource::Media(m), 0..600, 0, fps(120));
    let follows = timeline(&mut project, fps(120), vec![inside]);
    let inside = clip(&mut project, ClipSource::Media(m), 0..600, 0, fps(24));
    let stays = timeline(&mut project, fps(24), vec![inside]);
    let item = |project: &Project, id| {
        let found = project
            .media_pool
            .iter()
            .find(|(_, i)| i.compound == Some(id));
        found.unwrap().0
    };
    let (a, b) = (item(&project, follows), item(&project, stays));
    let mut first = clip(&mut project, ClipSource::Media(a), 0..600, 0, fps(120));
    let zoom = first.effects.transform.track_mut(TransformParam::ZoomX);
    zoom.upsert(240, 2.0, Interpolation::Linear);
    let second = clip(&mut project, ClipSource::Media(b), 0..120, 600, fps(120));
    let id = timeline(&mut project, fps(120), vec![first, second]);
    let before = json(&project);
    let mut history = History::default();
    set(&mut project, &mut history, id, 60);

    assert_eq!(project.timelines[follows].fps, fps(60));
    assert_eq!(project.timelines[stays].fps, fps(24));
    assert_eq!(project.media_pool[a].meta.fps, fps(60));
    assert_eq!(project.media_pool[a].meta.duration_frames, 300);
    let clips = &project.timelines[id].tracks[0].clips;
    assert_eq!((clips[0].timeline_len, clips[0].source_len()), (300, 300));
    let zoom = clips[0].effects.transform.track(TransformParam::ZoomX);
    assert_eq!(zoom.keyframes()[0].0, 120, "two seconds in, still");
    assert_eq!((clips[1].timeline_start, clips[1].timeline_len), (300, 300));
    assert_eq!(clips[1].source_len(), 120);
    history.undo(&mut project);
    assert_eq!(json(&project), before);
    assert_eq!(project.media_pool[a].meta.fps, fps(120));
}

#[test]
fn the_picture_follows_the_size_of_the_frame() {
    let mut project = Project::default();
    let mut title = clip(&mut project, ClipSource::Text, 0..60, 0, fps(60));
    title.effects.title = Some(crate::TitleParams {
        position: [100.0, 50.0],
        ..Default::default()
    });
    title
        .effects
        .transform
        .track_mut(TransformParam::PositionX)
        .default = 300.0;
    title.effects.masks = vec![crate::ClipMask::new(
        crate::MaskShape::Ellipse,
        (1920, 1080),
    )];
    let id = timeline(&mut project, fps(60), vec![title]);
    let before = json(&project);
    let mut history = History::default();
    let format = TimelineFormat {
        fps: fps(60),
        resolution: (3840, 2160),
    };
    history.do_command(&mut project, Box::new(SetTimelineFormat::new(id, format)));
    let c = &project.timelines[id].tracks[0].clips[0];
    let title = c.effects.title.as_ref().unwrap();
    assert_eq!((title.size, title.position), (192.0, [200.0, 100.0]));
    assert_eq!(
        c.effects.transform.track(TransformParam::PositionX).default,
        600.0
    );
    let width = c.effects.masks[0].track(MaskParam::Width);
    assert_eq!(width.default, 1920.0);
    assert_eq!(c.timeline_len, 60);
    history.undo(&mut project);
    assert_eq!(json(&project), before);
}

#[test]
fn odd_sizes_and_absurd_rates_are_refused() {
    let format = |rate, resolution| TimelineFormat {
        fps: rate,
        resolution,
    };
    assert!(format(fps(240), (1920, 1080)).is_valid());
    assert!(format(Rational::new(60000, 1001), (1080, 1920)).is_valid());
    assert!(!format(fps(60), (1921, 1080)).is_valid());
    assert!(!format(fps(60), (1920, 0)).is_valid());
    let odd = format(fps(60), (1921, 1080));
    assert!(format(fps(120), (1921, 1080)).is_valid_from(odd));
    assert!(!format(fps(120), (1923, 1080)).is_valid_from(odd));
    assert!(!format(fps(0), (1920, 1080)).is_valid());
    assert!(!format(Rational::new(60, 0), (1920, 1080)).is_valid());
}

#[test]
fn size_within_keeps_the_aspect_and_what_already_fits() {
    assert_eq!(size_within((1921, 1081), 8192), (1921, 1081));
    assert_eq!(size_within((8192, 8192), 8192), (8192, 8192));
    assert_eq!(size_within((8487, 7042), 8192), (8192, 6798));
    assert_eq!(size_within((7042, 8487), 8192), (6798, 8192));
    assert_eq!(size_within((100_000, 1), 8192), (8192, 2));
}
