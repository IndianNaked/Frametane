use super::*;
use vv_core::{BlurPreset, ClipId, MediaItem, Timeline, TimelineId, TrackKind};
use vv_media::test_support::TempDir;

/// What a frame of `footage` shows.
#[derive(Clone, Copy)]
pub(super) enum Shot {
    /// A bright box over a dark background, 16 pixels on at each frame.
    BoxMoving,
    Dark,
    Bright,
}

const SIZE: (usize, usize) = (640, 360);

/// A 60 fps video with `shots`, one per frame.
pub(super) fn footage(name: &str, shots: &[Shot]) -> (TempDir, std::path::PathBuf) {
    let dir = TempDir::new(name);
    let raw = dir.join("raw.yuv");
    let (w, h) = SIZE;
    let mut data = Vec::with_capacity(w * h * 3 / 2 * shots.len());
    for (n, shot) in shots.iter().enumerate() {
        for y in 0..h {
            for x in 0..w {
                let texture = ((x / 8 * 37) ^ (y / 8 * 91)) as u8 % 24;
                let left = 40 + n * 16 % (w - 120);
                data.push(match shot {
                    Shot::Dark => 30 + texture,
                    Shot::Bright => 200 - texture,
                    Shot::BoxMoving
                        if (left..left + 80).contains(&x) && (100..260).contains(&y) =>
                    {
                        225 - texture
                    }
                    Shot::BoxMoving => 20 + texture,
                });
            }
        }
        data.extend(std::iter::repeat_n(128, w * h / 2));
    }
    std::fs::write(&raw, data).unwrap();
    let path = dir.join("footage.mp4");
    let raw = raw.to_string_lossy().into_owned();
    vv_media::test_support::ffmpeg(
        &[
            "-f", "rawvideo", "-pix_fmt", "yuv420p", "-s", "640x360", "-r", "60", "-i", &raw,
            "-c:v", "libx264", "-qp", "6", "-g", "30",
        ],
        &path,
    );
    (dir, path)
}

/// Says why a test did not run without Open-SVPFlow.
pub(super) fn needs_library() -> bool {
    match vv_svpflow::check() {
        Ok(()) => false,
        Err(e) => {
            eprintln!("skipped: {e}");
            true
        }
    }
}

pub(super) fn item(duration: FrameIdx) -> MediaItem {
    MediaItem {
        path: "a.mp4".into(),
        meta: vv_core::MediaMeta {
            duration_frames: duration,
            fps: Rational::new(60, 1),
            width: 1920,
            height: 1080,
            has_video: true,
            has_audio: false,
            sample_rate: 0,
            channels: 0,
            audio_streams: 0,
            file: Default::default(),
        },
        content_hash: 1,
        compound: None,
        folder: None,
    }
}

fn track(clips: Vec<Clip>) -> Track {
    Track {
        id: vv_core::TrackId::fresh(),
        kind: TrackKind::Video,
        clips,
        muted: false,
        solo: false,
        locked: false,
        crossings: Vec::new(),
        mix: Default::default(),
        armed: false,
    }
}

fn timeline(tracks: Vec<Track>) -> Timeline {
    Timeline {
        name: "t".into(),
        fps: Rational::new(60, 1),
        resolution: (1920, 1080),
        tracks,
        markers: Vec::new(),
        master: Default::default(),
    }
}

fn clip(id: u64, media: MediaId, source: (FrameIdx, FrameIdx), start: FrameIdx) -> Clip {
    let mut clip = Clip::from_source_range(
        ClipId(id),
        ClipSource::Media(media),
        source.0,
        source.1,
        start,
        Rational::one(),
    );
    clip.effects.motion_blur = Some(MotionBlur::default());
    clip
}

fn project(tracks: impl FnOnce(MediaId) -> Vec<Track>) -> (Project, TimelineId) {
    let mut project = Project::default();
    let media = project.media_pool.insert(item(600));
    let id = project.timelines.insert(timeline(tracks(media)));
    (project, id)
}

fn only_job(project: &Project, id: TimelineId, frame: FrameIdx) -> BlurJob {
    let mut jobs = jobs_at(project, &project.timelines[id], frame);
    assert_eq!(jobs.len(), 1);
    jobs.remove(0)
}

#[test]
fn a_trim_changes_only_the_frames_that_reach_it() {
    let (project, id) = project(|m| vec![track(vec![clip(1, m, (100, 200), 0)])]);
    let mut trimmed = project.clone();
    trimmed.timelines[id].tracks[0].clips[0] = clip(1, media_of(&project, id), (100, 190), 0);
    let key = |p: &Project, frame| only_job(p, id, frame).key();
    assert_eq!(key(&project, 50), key(&trimmed, 50));
    assert_ne!(key(&project, 89), key(&trimmed, 89));
    assert_eq!(key(&project, 0).start, Some(100));
    assert_eq!(key(&project, 50).start, None);
}

fn media_of(project: &Project, id: TimelineId) -> MediaId {
    match project.timelines[id].tracks[0].clips[0].source {
        ClipSource::Media(media) => media,
        _ => unreachable!(),
    }
}

#[test]
fn a_split_is_not_a_cut_but_a_jump_is() {
    let (project, id) = project(|m| {
        vec![track(vec![
            clip(1, m, (100, 150), 0),
            clip(2, m, (150, 200), 50),
            clip(3, m, (300, 350), 100),
        ])]
    });
    assert_eq!(only_job(&project, id, 49).bounds, (100, 200));
    assert_eq!(only_job(&project, id, 50).bounds, (100, 200));
    assert_eq!(only_job(&project, id, 99).bounds, (100, 200));
    assert_eq!(only_job(&project, id, 100).bounds, (300, 350));
}

#[test]
fn the_speed_of_a_clip_changes_the_rate_its_frames_play_at() {
    let (mut project, id) = project(|m| vec![track(vec![clip(1, m, (0, 100), 0)])]);
    let clip = &mut project.timelines[id].tracks[0].clips[0];
    clip.set_speed(Rational::new(1, 2), Rational::one());
    let slow = only_job(&project, id, 60);
    assert_eq!(slow.stream.rate, Rational::new(2, 1));
    assert_eq!(slow.picture(), 30);
    assert_eq!(slow.stream.interpolated_per_frame(), Some(16));
}

#[test]
fn stills_freezes_and_other_clips_are_left_alone() {
    let (mut project, id) = project(|m| {
        let mut frozen = clip(1, m, (0, 50), 0);
        frozen.freeze = Some(5);
        let mut plain = clip(2, m, (0, 50), 50);
        plain.effects.motion_blur = None;
        let mut off = clip(3, m, (0, 50), 100);
        off.effects.motion_blur.as_mut().unwrap().enabled = false;
        vec![track(vec![frozen, plain, off])]
    });
    for frame in [10, 60, 110] {
        assert!(jobs_at(&project, &project.timelines[id], frame).is_empty());
    }
    // Nothing to blend: 60 fps footage at 60, without interpolation.
    let clip = &mut project.timelines[id].tracks[0].clips[1];
    clip.effects.motion_blur = Some(BlurPreset::HighFps.settings());
    assert!(jobs_at(&project, &project.timelines[id], 60).is_empty());
}

#[test]
fn a_compound_clip_blurs_the_media_in_it_that_have_no_settings_of_their_own() {
    let mut project = Project::default();
    let media = project.media_pool.insert(item(600));
    let mut own = clip(1, media, (0, 100), 0);
    own.effects.motion_blur = Some(BlurPreset::Montage.settings());
    let mut plain = clip(2, media, (200, 300), 0);
    plain.effects.motion_blur = None;
    let nested = project
        .timelines
        .insert(timeline(vec![track(vec![own]), track(vec![plain])]));
    let compound = project.media_pool.insert(MediaItem {
        compound: Some(nested),
        ..item(100)
    });
    let outer =
        project
            .timelines
            .insert(timeline(vec![track(vec![clip(3, compound, (0, 100), 0)])]));
    let jobs = jobs_at(&project, &project.timelines[outer], 50);
    let intensities: Vec<f32> = jobs.iter().map(|j| j.stream.settings.intensity).collect();
    assert_eq!(intensities, [1.6, 1.0]);
    assert!(is_used(&project, outer));
    project.timelines[outer].tracks[0].clips[0]
        .effects
        .motion_blur = None;
    assert_eq!(jobs_at(&project, &project.timelines[outer], 50).len(), 1);
}

#[test]
fn both_sides_of_a_crossing_are_blurred_past_their_trim() {
    let (mut project, id) = project(|m| {
        vec![track(vec![
            clip(1, m, (100, 150), 0),
            clip(2, m, (300, 350), 50),
        ])]
    });
    let track = &mut project.timelines[id].tracks[0];
    track.crossings.push(vv_core::CrossTransition {
        left_clip: ClipId(1),
        right_clip: ClipId(2),
        transition: vv_core::Transition {
            kind: vv_core::TransitionKind::CrossDissolve,
            duration: 20,
            direction: vv_core::PushDirection::Right,
            ease: vv_core::Ease::None,
            curve: 0.0,
        },
    });
    let jobs = jobs_at(&project, &project.timelines[id], 55);
    assert_eq!(jobs.len(), 2);
    assert_eq!((jobs[0].picture(), jobs[1].picture()), (155, 305));
    assert_eq!(jobs[0].bounds, (100, 160));
    assert_eq!(jobs[1].bounds, (290, 350));
}

#[test]
fn a_timeline_changed_to_another_rate_is_blurred_as_one_made_at_it() {
    use vv_core::Command;
    for (footage, from, to) in [(120, 120, 60), (240, 240, 60), (240, 60, 30), (60, 30, 60)] {
        let at = |rate: i32| {
            let fps = Rational::new(rate, 1);
            let mut project = Project::default();
            let mut media = item(1200);
            media.meta.fps = Rational::new(footage, 1);
            let media = project.media_pool.insert(media);
            let mut clip = Clip::from_source_range(
                ClipId(1),
                ClipSource::Media(media),
                0,
                1200,
                0,
                Rational::conform_rate(fps, Rational::new(footage, 1)),
            );
            clip.effects.motion_blur = Some(MotionBlur::default());
            let id = project.timelines.insert(Timeline {
                fps,
                ..timeline(vec![track(vec![clip])])
            });
            (project, id)
        };
        let (mut changed, id) = at(from);
        let format = vv_core::TimelineFormat {
            fps: Rational::new(to, 1),
            resolution: (1920, 1080),
        };
        vv_core::SetTimelineFormat::new(id, format).apply(&mut changed);
        let (made, made_id) = at(to);
        let frame = i64::from(to);
        let job = only_job(&changed, id, frame);
        assert_eq!(job.key(), only_job(&made, made_id, frame).key());
        let off = (job.picture() - i64::from(footage)).abs();
        assert!(off <= i64::from(footage / to) / 2, "one second in: {off}");
    }
}
