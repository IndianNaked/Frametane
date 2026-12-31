use super::*;
use vv_core::{Clip, ClipId, ClipSource, MediaItem, MediaMeta, Rational, Track};
use vv_media::test_support::{TempDir, ffmpeg};

const QUIET: &str = "sine=frequency=1000:sample_rate=48000:duration=4,volume=0.1";

/// Four seconds of `source` on A1, at 25 fps.
fn app(dir: &TempDir, source: &str) -> (VenturiApp, ClipKey) {
    let path = dir.join("tone.wav");
    ffmpeg(&["-f", "lavfi", "-i", source], &path);
    let mut app = VenturiApp::default();
    let project = &mut app.session.project;
    let media = project.media_pool.insert(MediaItem {
        path,
        meta: MediaMeta {
            duration_frames: 100,
            fps: Rational::new(25, 1),
            width: 0,
            height: 0,
            has_video: false,
            has_audio: true,
            sample_rate: 48_000,
            channels: 1,
            audio_streams: 1,
            file: Default::default(),
        },
        content_hash: 1,
        compound: None,
        folder: None,
    });
    let id: ClipId = project.alloc_clip_id();
    let source = ClipSource::Media(media);
    let mut audio = Track::new(TrackKind::Audio);
    audio.clips.push(Clip::from_source_range(
        id,
        source,
        0,
        100,
        0,
        Rational::one(),
    ));
    app.timeline_id = Some(project.timelines.insert(vv_core::Timeline {
        name: "T".into(),
        fps: Rational::new(25, 1),
        resolution: (64, 64),
        tracks: vec![audio],
        markers: Vec::new(),
        master: Default::default(),
    }));
    (app, (0, id))
}

fn gain(app: &VenturiApp, (track, id): ClipKey) -> f32 {
    let timeline = &app.session.project.timelines[app.timeline_id.unwrap()];
    timeline.clip(track, id).unwrap().effects.gain_db.default
}

fn frame(app: &mut VenturiApp, ctx: &egui::Context) {
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        app.show_normalize_volume(ui.ctx());
    });
    output.textures_delta.clear();
}

fn wait(app: &mut VenturiApp, ctx: &egui::Context) {
    let start = std::time::Instant::now();
    while matches!(app.normalize_volume, Some(NormalizeVolume::Measuring(_))) {
        assert!(start.elapsed().as_secs() < 30);
        std::thread::sleep(std::time::Duration::from_millis(5));
        frame(app, ctx);
    }
}

#[test]
fn the_measured_gain_is_one_undo_step() {
    let dir = TempDir::new("vv-app-normalize");
    let (mut app, clip) = app(&dir, QUIET);
    let ctx = egui::Context::default();
    app.normalize_volume(&ctx, &[clip]);
    wait(&mut app, &ctx);
    assert!(app.normalize_volume.is_none(), "nothing to tell");
    assert!(gain(&app, clip) > 10.0, "{}", gain(&app, clip));
    app.session.history.undo(&mut app.session.project);
    assert_eq!(gain(&app, clip), 0.0);
}

#[test]
fn a_gain_changed_during_the_measure_wins() {
    let dir = TempDir::new("vv-app-normalize");
    let (mut app, clip) = app(&dir, QUIET);
    let ctx = egui::Context::default();
    app.normalize_volume(&ctx, &[clip]);
    let timeline = app.timeline_id.unwrap();
    app.session
        .apply(Box::new(vv_core::set_clip_gain(timeline, 0, clip.1, -3.0)));
    wait(&mut app, &ctx);
    assert_eq!(gain(&app, clip), -3.0);
}

#[test]
fn a_limiter_is_added_once_and_undone_with_the_gain() {
    let dir = TempDir::new("vv-app-normalize");
    let spikes =
        "aevalsrc='0.1*sin(2*PI*500*t)+0.8*lt(mod(t,1),0.002)*sin(2*PI*1000*t)':s=48000:d=4";
    let (mut app, clip) = app(&dir, spikes);
    let ctx = egui::Context::default();
    let limiters = |app: &VenturiApp| {
        let timeline = &app.session.project.timelines[app.timeline_id.unwrap()];
        timeline.master.effects.len()
    };
    app.normalize_volume(&ctx, &[clip]);
    wait(&mut app, &ctx);
    assert!(matches!(
        app.normalize_volume,
        Some(NormalizeVolume::Message(_))
    ));
    assert_eq!(limiters(&app), 1);
    app.normalize_volume(&ctx, &[clip]);
    wait(&mut app, &ctx);
    assert_eq!(limiters(&app), 1);
    let session = &mut app.session;
    for _ in 0..2 {
        session.history.undo(&mut session.project);
    }
    assert_eq!((limiters(&app), gain(&app, clip)), (0, 0.0));
}
