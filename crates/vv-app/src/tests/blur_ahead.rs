use super::*;
use vv_core::{BlurPreset, Clip, ClipId, ClipSource, MediaItem, Rational, Track, TrackKind};
use vv_media::test_support::TempDir;

const BUDGET: usize = 256 << 20;

/// A project with a second of video on two tracks, `own` the motion blur of
/// the clip on the top one.
fn project(name: &str, own: Option<MotionBlur>) -> (TempDir, Project, TimelineId) {
    let dir = TempDir::new(name);
    let path = dir.join("clip.mp4");
    vv_media::test_support::ffmpeg(
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x240:rate=60:duration=2",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
        ],
        &path,
    );
    let mut project = Project::default();
    let media = project.media_pool.insert(MediaItem {
        path,
        meta: vv_core::MediaMeta {
            duration_frames: 120,
            fps: Rational::new(60, 1),
            width: 320,
            height: 240,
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
    });
    let clip = |id| {
        let source = ClipSource::Media(media);
        Clip::from_source_range(ClipId(id), source, 0, 60, 0, Rational::one())
    };
    let mut tracks = vec![Track::new(TrackKind::Video), Track::new(TrackKind::Video)];
    tracks[0].clips = vec![clip(1)];
    tracks[1].clips = vec![clip(2)];
    tracks[1].clips[0].effects.motion_blur = own;
    let timeline = project.timelines.insert(vv_core::Timeline {
        name: "T".into(),
        fps: Rational::new(30, 1),
        resolution: (320, 240),
        tracks,
        markers: Vec::new(),
        master: Default::default(),
    });
    (dir, project, timeline)
}

fn without_interpolation() -> MotionBlur {
    MotionBlur {
        intensity: 3.0,
        ..BlurPreset::HighFps.settings()
    }
}

fn wait(what: &str, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(20), "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn frames_around_the_playhead_are_ready_and_a_new_setting_makes_others() {
    let (_dir, mut project, id) = project("blur-ahead-fill", Some(without_interpolation()));
    let blur = BlurAhead::spawn(&project, id, BUDGET);
    blur.set_target(10, (12, 5), false, 1, BUDGET);
    wait("not filled", || !blur.is_filling());
    assert!(blur.is_ready(&project, id, 5, 17));
    let key = |project: &Project| {
        jobs_at(project, &project.timelines[id], 10)[0]
            .stream
            .clone()
    };
    let before = key(&project);
    assert_eq!(blur.ready_ranges(&before), [(5, 21)]);

    let clip = &mut project.timelines[id].tracks[1].clips[0];
    clip.effects.motion_blur.as_mut().unwrap().intensity = 2.0;
    blur.update_project(&project, id);
    assert!(!blur.is_ready(&project, id, 10, 1));
    wait("not filled again", || !blur.is_filling());
    assert!(blur.is_ready(&project, id, 5, 17));
    // Undone, the change finds its frames again.
    assert_eq!(blur.ready_ranges(&before), [(5, 21)]);
}

#[test]
fn a_moved_clip_keeps_its_frames() {
    let (_dir, mut project, id) = project("blur-ahead-move", Some(without_interpolation()));
    let blur = BlurAhead::spawn(&project, id, BUDGET);
    blur.set_target(0, (20, 0), false, 1, BUDGET);
    wait("not filled", || !blur.is_filling());
    blur.set_paused(true);
    project.timelines[id].tracks[1].clips[0].timeline_start = 100;
    blur.update_project(&project, id);
    let cached = {
        let cache = blur.shared.cache.lock().unwrap();
        let timeline = &project.timelines[id];
        (100..120).all(|t| {
            jobs_at(&project, timeline, t)
                .iter()
                .all(|job| cache.contains(job))
        })
    };
    assert!(cached);
}

#[test]
fn the_cache_stays_within_its_budget_whatever_the_playhead_does() {
    let (_dir, project, id) = project("blur-ahead-budget", Some(without_interpolation()));
    let frame = vv_media::yuv420_frame_bytes(320, 240);
    let budget = frame * 6;
    let blur = BlurAhead::spawn(&project, id, budget);
    for playhead in [0, 25, 3, 18, 7] {
        blur.set_target(playhead, (20, 10), false, 1, budget);
        blur.jump_to(playhead);
        wait("not filled", || !blur.is_filling());
        let job = jobs_at(&project, &project.timelines[id], playhead).remove(0);
        assert!(blur.shared.cache.lock().unwrap().contains(&job));
        let bytes = blur.shared.cache.lock().unwrap().bytes;
        assert!(bytes <= budget, "{bytes} of {budget}");
    }
}

#[test]
fn a_missing_file_is_an_error_until_the_project_changes() {
    let (_dir, mut project, id) = project("blur-ahead-error", Some(without_interpolation()));
    let media = project.media_pool.keys().next().unwrap();
    let path = std::mem::replace(
        &mut project.media_pool.get_mut(media).unwrap().path,
        "no-such-file.mp4".into(),
    );
    let blur = BlurAhead::spawn(&project, id, BUDGET);
    wait("no error", || blur.error().is_some());
    assert!(!blur.is_filling());
    project.media_pool.get_mut(media).unwrap().path = path;
    blur.update_project(&project, id);
    wait("not filled", || !blur.is_filling());
    assert_eq!(blur.error(), None);
}

#[test]
fn only_the_blurred_clips_are_left_out_of_the_plain_preview() {
    let disabled = |project: &Project, id: TimelineId| -> Vec<bool> {
        let hidden = without_blurred(project);
        let tracks = &hidden.timelines[id].tracks;
        tracks.iter().map(|t| t.clips[0].disabled).collect()
    };
    let (_dir, project, id) = project("blur-ahead-hide", Some(without_interpolation()));
    assert_eq!(disabled(&project, id), [false, true]);
    let mut off = project.clone();
    let clip = &mut off.timelines[id].tracks[1].clips[0];
    clip.effects.motion_blur.as_mut().unwrap().enabled = false;
    assert_eq!(disabled(&off, id), [false, false]);
}
