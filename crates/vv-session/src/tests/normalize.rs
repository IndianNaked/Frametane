use super::*;
use vv_core::{
    Clip, ClipSource, Interpolation, LinkGroupId, MediaId, MediaItem, MediaMeta, Rational,
    Timeline, Track,
};
use vv_media::test_support::TempDir;

const LEN: FrameIdx = 100;

struct Scene {
    dir: TempDir,
    project: Project,
    timeline: TimelineId,
}

impl Scene {
    fn new(tracks: usize) -> Self {
        let mut project = Project::default();
        let timeline = project.timelines.insert(Timeline {
            name: "T".into(),
            fps: Rational::new(25, 1),
            resolution: (64, 64),
            tracks: (0..tracks).map(|_| Track::new(TrackKind::Audio)).collect(),
            markers: Vec::new(),
            master: Default::default(),
        });
        Self {
            dir: TempDir::new("vv-session-normalize"),
            project,
            timeline,
        }
    }

    /// Four seconds of what the lavfi `source` makes.
    fn media(&mut self, name: &str, source: &str) -> MediaId {
        let path = self.dir.join(name);
        vv_media::test_support::ffmpeg(
            &["-f", "lavfi", "-i", source, "-t", "4", "-c:a", "pcm_f32le"],
            &path,
        );
        self.project.media_pool.insert(MediaItem {
            path,
            meta: MediaMeta {
                duration_frames: LEN,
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
            content_hash: self.project.media_pool.len() as u64 + 1,
            compound: None,
            folder: None,
        })
    }

    fn tone(&mut self, name: &str, volume: &str) -> MediaId {
        let source = format!("sine=frequency=1000:sample_rate=48000,volume={volume}");
        self.media(name, &source)
    }

    fn clip(
        &mut self,
        track: usize,
        media: MediaId,
        source: Range<FrameIdx>,
        start: FrameIdx,
    ) -> (usize, ClipId) {
        let id = self.project.alloc_clip_id();
        let clip = Clip::from_source_range(
            id,
            ClipSource::Media(media),
            source.start,
            source.end,
            start,
            Rational::one(),
        );
        self.tracks()[track].clips.push(clip);
        (track, id)
    }

    fn tracks(&mut self) -> &mut Vec<Track> {
        &mut self.project.timelines[self.timeline].tracks
    }

    fn edit(&mut self, (track, id): (usize, ClipId), edit: impl FnOnce(&mut Clip)) {
        let clips = &mut self.tracks()[track].clips;
        edit(clips.iter_mut().find(|c| c.id == id).unwrap());
    }

    fn normalize(&self, clips: &[(usize, ClipId)]) -> Normalization {
        let mut levels = LevelCache::default();
        normalize_clips(&self.project, self.timeline, clips, &mut levels, |_| {}).unwrap()
    }

    /// Applies `result` and measures the timeline as the export writes it.
    fn loudness_after(
        &mut self,
        result: &Normalization,
    ) -> vv_audio::loudness_meter::LoudnessReading {
        for change in &result.changes {
            for clip in self.tracks().iter_mut().flat_map(|t| &mut t.clips) {
                if clip.id == change.clip {
                    clip.effects.gain_db = change.to.clone();
                }
            }
        }
        let end = self.project.timelines[self.timeline].total_frames();
        let mut levels = LevelCache::default();
        timeline_loudness(
            &self.project,
            self.timeline,
            None,
            0..end,
            &mut levels,
            |_| {},
        )
        .unwrap()
        .reading
    }
}

fn gain(result: &Normalization, (_, id): (usize, ClipId)) -> f32 {
    let change = result.changes.iter().find(|c| c.clip == id).unwrap();
    change.to.default - change.from.default
}

#[test]
fn quiet_and_loud_clips_end_at_the_same_loudness() {
    for volume in ["0.05", "7.9"] {
        let mut scene = Scene::new(1);
        let media = scene.tone("tone.wav", volume);
        let clip = scene.clip(0, media, 0..LEN, 0);
        let result = scene.normalize(&[clip]);
        assert_eq!((result.held_back, result.silent), (0, 0));
        assert!(!result.needs_limiter);
        let after = scene.loudness_after(&result);
        assert!((after.integrated - TARGET_LUFS).abs() < 0.2, "{after:?}");
        let again = scene.normalize(&[clip]);
        assert!(
            gain(&again, clip).abs() < 0.1,
            "a second time changes nothing"
        );
    }
}

/// A tone at `volume` with a short loud click every second.
fn clicks(volume: &str) -> String {
    format!("aevalsrc='{volume}*sin(2*PI*500*t)+0.8*lt(mod(t,1),0.002)*sin(2*PI*1000*t)':s=48000")
}

#[test]
fn peaks_in_the_way_are_limited_instead_of_distorted() {
    let mut scene = Scene::new(1);
    let media = scene.media("clicks.wav", &clicks("0.1"));
    let clip = scene.clip(0, media, 0..LEN, 0);
    let result = scene.normalize(&[clip]);
    assert!(result.needs_limiter);
    assert_eq!(result.held_back, 0);
    scene.project.timelines[scene.timeline].master.effects =
        vec![AudioEffect::new(AudioEffectKind::Limiter(Limiter::DEFAULT))];
    let after = scene.loudness_after(&result);
    assert!(after.true_peak <= -0.9, "{after:?}");
    assert!((after.integrated - TARGET_LUFS).abs() < 0.5, "{after:?}");
}

#[test]
fn peaks_far_too_high_hold_the_loudness_back() {
    let mut scene = Scene::new(1);
    let media = scene.media("clicks.wav", &clicks("0.01"));
    let clip = scene.clip(0, media, 0..LEN, 0);
    let result = scene.normalize(&[clip]);
    assert_eq!(result.held_back, 1);
    assert!(gain(&result, clip) < MAX_LIMITING_DB + 3.0);
    scene.project.timelines[scene.timeline].master.effects =
        vec![AudioEffect::new(AudioEffectKind::Limiter(Limiter::DEFAULT))];
    let after = scene.loudness_after(&result);
    let (low, high) = result.held_back_lufs.unwrap();
    assert_eq!(low, high);
    assert!((after.integrated - low).abs() < 0.2, "{after:?} {low}");
}

#[test]
fn linked_clips_and_cuts_of_one_recording_keep_their_balance() {
    let mut scene = Scene::new(3);
    let (game, voice) = (scene.tone("game.wav", "2"), scene.tone("voice.wav", "0.5"));
    let music = scene.tone("music.wav", "0.1");
    let first = scene.clip(0, game, 0..50, 0);
    let second = scene.clip(0, game, 50..LEN, 50);
    let spoken = scene.clip(1, voice, 0..50, 0);
    let alone = scene.clip(2, music, 0..LEN, 0);
    for clip in [first, spoken] {
        scene.edit(clip, |c| c.linked_group = Some(LinkGroupId(7)));
    }
    let result = scene.normalize(&[first, alone, spoken, second]);
    assert_eq!(gain(&result, first), gain(&result, second));
    assert_eq!(gain(&result, first), gain(&result, spoken));
    assert!(gain(&result, alone) > gain(&result, first) + 6.0);
    assert_eq!(result.changes.len(), 4);
}

#[test]
fn volume_keyframes_keep_their_shape_and_the_track_mix_stays_out() {
    let mut scene = Scene::new(1);
    let media = scene.tone("tone.wav", "0.5");
    let clip = scene.clip(0, media, 0..LEN, 0);
    let plain = gain(&scene.normalize(&[clip]), clip);
    scene.tracks()[0].mix.gain_db = -20.0;
    scene.tracks()[0].muted = true;
    assert_eq!(gain(&scene.normalize(&[clip]), clip), plain);

    scene.edit(clip, |c| {
        c.effects.gain_db.upsert(0, -6.0, Interpolation::Linear);
        c.effects.gain_db.upsert(50, 2.0, Interpolation::Linear);
    });
    let result = scene.normalize(&[clip]);
    let values: Vec<f32> = result.changes[0]
        .to
        .keyframes()
        .iter()
        .map(|k| k.1)
        .collect();
    assert!((values[1] - values[0] - 8.0).abs() < 1e-3, "{values:?}");
}

#[test]
fn silence_is_left_alone() {
    let mut scene = Scene::new(1);
    let media = scene.media("silence.wav", "anullsrc=r=48000:cl=mono");
    let clip = scene.clip(0, media, 0..LEN, 0);
    let result = scene.normalize(&[clip]);
    assert_eq!((result.silent, result.changes.len()), (1, 0));
}
