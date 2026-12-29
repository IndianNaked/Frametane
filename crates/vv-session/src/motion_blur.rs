//! Motion blur of a clip's own frames, before they are composed: the same
//! code for the preview (`vv_app::blur_ahead`, in the background) and for the
//! export (in line).
//!
//! `blur_job` says what a clip needs at a timeline frame, `BlurPool` makes it.

mod blend;
mod cuts;
mod feed;
mod stream;

use std::sync::OnceLock;
use std::sync::mpsc;

use vv_core::{
    BlurKeep, Clip, ClipSource, FrameIdx, MediaId, MotionBlur, Project, Rational, Track,
};

pub use feed::BlurSource;
pub use stream::{BlurError, BlurPool};

/// Frames of a clip blurred in the same way: position, trim and split of the
/// clip are not part of it, so those edits keep what is already made.
#[derive(Clone, Debug, PartialEq)]
pub struct StreamKey {
    pub media: MediaId,
    pub settings: MotionBlur,
    /// `Clip::rate`.
    pub rate: Rational,
    /// Of the timeline.
    pub fps: Rational,
}

/// One blurred frame of a clip.
#[derive(Clone, Debug, PartialEq)]
pub struct BlurJob {
    pub stream: StreamKey,
    /// In timeline frames from source frame 0, like `Clip::source_offset`.
    pub frame: FrameIdx,
    /// The source frames that belong to the clip, end excluded.
    pub bounds: (FrameIdx, FrameIdx),
    /// Largest `frame` of the clip.
    pub last: FrameIdx,
}

/// `BlurJob` without what does not change its picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FrameKey {
    pub frame: FrameIdx,
    /// The bounds the exposure reaches.
    pub start: Option<FrameIdx>,
    pub end: Option<FrameIdx>,
}

impl StreamKey {
    /// Interpolated frames per timeline frame; `None` to blend only the
    /// frames of the source, when it has as many already or it is asked.
    pub(crate) fn interpolated_per_frame(&self) -> Option<i64> {
        if !self.settings.interpolate {
            return None;
        }
        let fps = self.fps.as_f64().max(1e-9);
        let per_frame = (f64::from(self.settings.target_fps) / fps).round().max(1.0);
        (per_frame > 1.0 / self.rate.as_f64().max(1e-9)).then_some(per_frame as i64)
    }

    /// How many source frames before and after the one shown a blurred frame
    /// is made of.
    pub(crate) fn reach(&self) -> FrameIdx {
        let exposed = f64::from(self.settings.intensity) / self.rate.as_f64().max(1e-9);
        // Interpolating between two frames takes one more on each side.
        (exposed / 2.0).ceil() as FrameIdx + 1
    }

    /// Whether blurring leaves the frames as they are.
    fn is_noop(&self) -> bool {
        let exposed = f64::from(self.settings.intensity) / self.rate.as_f64().max(1e-9);
        self.interpolated_per_frame().is_none() && exposed <= 1.0
    }
}

impl BlurJob {
    /// The source frame shown without the blur.
    pub(crate) fn picture(&self) -> FrameIdx {
        let (start, end) = self.bounds;
        let shown = self.stream.rate.unscale_round(self.frame);
        shown.clamp(start, (end - 1).max(start))
    }

    pub fn key(&self) -> FrameKey {
        let (start, end) = self.bounds;
        let (shown, reach) = (
            self.stream.rate.unscale_round(self.frame),
            self.stream.reach(),
        );
        FrameKey {
            frame: self.frame,
            start: (shown - reach < start).then_some(start),
            end: (shown + reach >= end).then_some(end),
        }
    }
}

/// The settings that blur the media of `clip`: its own, or those of the
/// compound clip it is in.
pub fn effective<'a>(clip: &'a Clip, inherited: Option<&'a MotionBlur>) -> Option<&'a MotionBlur> {
    match &clip.effects.motion_blur {
        Some(own) => Some(own).filter(|b| b.enabled),
        None => inherited,
    }
}

/// What to make for `clip` of `track` at `timeline_frame`. `None` where there
/// is nothing to blur: no motion blur on it, a still picture, a compound clip
/// (its media are blurred instead).
pub fn blur_job(
    project: &Project,
    fps: Rational,
    track: &Track,
    clip: &Clip,
    timeline_frame: FrameIdx,
    inherited: Option<&MotionBlur>,
) -> Option<BlurJob> {
    let settings = effective(clip, inherited)?;
    let ClipSource::Media(media) = clip.source else {
        return None;
    };
    let item = project.media_pool.get(media)?;
    if clip.freeze.is_some()
        || item.compound.is_some()
        || !item.meta.has_video
        || item.meta.is_image()
    {
        return None;
    }
    let mut settings = settings.sanitized();
    // Kept out of the key: they do not change the picture.
    if settings.weighting != vv_core::BlurWeighting::Custom {
        settings.custom_weights = Vec::new();
    }
    let stream = StreamKey {
        media,
        settings,
        rate: clip.rate(),
        fps,
    };
    if stream.is_noop() {
        return None;
    }
    let (from, to) = continuous_span(track, clip);
    let duration = item.meta.duration_frames.max(1);
    let start = stream.rate.unscale_round(from).clamp(0, duration - 1);
    let end = (stream.rate.unscale_round(to - 1) + 1).clamp(start + 1, duration);
    Some(BlurJob {
        stream,
        frame: timeline_frame - clip.timeline_start + clip.source_offset,
        bounds: (start, end),
        last: clip.source_offset + clip.timeline_len - 1,
    })
}

/// The stretch of source (in the units of `source_offset`) that plays without
/// a cut around `clip`: across splits, and past the trim in a crossing, which
/// shows it.
fn continuous_span(track: &Track, clip: &Clip) -> (FrameIdx, FrameIdx) {
    let continues = |left: &Clip, right: &Clip| {
        matches!((&left.source, &right.source), (ClipSource::Media(a), ClipSource::Media(b)) if a == b)
            && left.rate() == right.rate()
            && left.freeze.is_none()
            && right.freeze.is_none()
            && left.timeline_end() == right.timeline_start
            && left.source_offset + left.timeline_len == right.source_offset
    };
    let Some(at) = track.clips.iter().position(|c| c.id == clip.id) else {
        return (clip.source_offset, clip.source_offset + clip.timeline_len);
    };
    let (mut first, mut last) = (at, at);
    while first > 0 && continues(&track.clips[first - 1], &track.clips[first]) {
        first -= 1;
    }
    while last + 1 < track.clips.len() && continues(&track.clips[last], &track.clips[last + 1]) {
        last += 1;
    }
    let (first, last) = (&track.clips[first], &track.clips[last]);
    let borrowed = |crossing: Option<&vv_core::CrossTransition>| {
        let crossing = crossing?;
        Some(crossing.window(
            track.clip(crossing.left_clip)?,
            track.clip(crossing.right_clip)?,
        ))
    };
    let before = borrowed(track.crossing_into(first.id))
        .map_or(0, |window| first.timeline_start - window.start);
    let after =
        borrowed(track.crossing_from(last.id)).map_or(0, |window| window.end - last.timeline_end());
    (
        first.source_offset - before.max(0),
        last.source_offset + last.timeline_len + after.max(0),
    )
}

/// Whether interpolation is available, and why not. The first call loads the
/// library, which takes a moment: `None` until then.
pub fn availability() -> Option<&'static Result<(), String>> {
    static CHECKED: OnceLock<Result<(), String>> = OnceLock::new();
    static STARTED: OnceLock<()> = OnceLock::new();
    STARTED.get_or_init(|| {
        std::thread::spawn(|| CHECKED.get_or_init(vv_svpflow::check));
    });
    CHECKED.get()
}

/// The GPU motion blur runs on, `None` on the CPU. Blocks until it is known.
pub fn device_name() -> Option<&'static str> {
    if cpu_only() {
        return None;
    }
    vv_svpflow::gpus().first().map(|gpu| gpu.name.as_str())
}

/// `FRAMETANE_BLUR_DEVICE=cpu`, to compare or to work around a driver.
pub(crate) fn cpu_only() -> bool {
    std::env::var("FRAMETANE_BLUR_DEVICE").is_ok_and(|d| d.eq_ignore_ascii_case("cpu"))
}

/// Lists the jobs of a timeline frame by composing it without any picture:
/// the same walk as the real composition, so nothing can be missing.
#[derive(Default)]
struct Recorder {
    jobs: Vec<BlurJob>,
    inherited: Option<MotionBlur>,
    depth: u32,
}

impl crate::frame_provider::FrameProvider for Recorder {
    fn frame_for(
        &mut self,
        _project: &Project,
        _clip: &Clip,
        _timeline_frame: FrameIdx,
    ) -> Result<Option<std::sync::Arc<vv_media::FrameYuv420>>, crate::export::ExportError> {
        Ok(None)
    }

    fn inherited_blur(&self) -> Option<&MotionBlur> {
        self.inherited.as_ref()
    }

    fn blurred_frame(
        &mut self,
        _project: &Project,
        _clip: &Clip,
        _timeline_frame: FrameIdx,
        job: BlurJob,
    ) -> Result<Option<crate::frame_provider::VideoFrame>, crate::export::ExportError> {
        self.jobs.push(job);
        Ok(None)
    }

    fn compound_texture(
        &mut self,
        project: &Project,
        nested: &vv_core::Timeline,
        local_frame: FrameIdx,
        blur: Option<&MotionBlur>,
    ) -> Result<Option<vv_render::PooledTexture>, crate::export::ExportError> {
        if self.depth < vv_core::MAX_COMPOUND_DEPTH {
            self.depth += 1;
            let outer = std::mem::replace(&mut self.inherited, blur.cloned());
            self.record(project, nested, local_frame);
            self.inherited = outer;
            self.depth -= 1;
        }
        Ok(None)
    }
}

impl Recorder {
    fn record(&mut self, project: &Project, timeline: &vv_core::Timeline, frame: FrameIdx) {
        for (track, clip) in timeline.active_video_clips_at(frame) {
            let _ = crate::frame_provider::track_layers_at(
                project,
                timeline,
                track,
                clip,
                frame,
                timeline.resolution,
                self,
            );
        }
    }
}

/// Every blurred frame the composition of `frame` needs, compound clips
/// included, from the bottom track up.
pub fn jobs_at(project: &Project, timeline: &vv_core::Timeline, frame: FrameIdx) -> Vec<BlurJob> {
    let mut recorder = Recorder::default();
    recorder.record(project, timeline, frame);
    recorder.jobs
}

/// Whether anything on `timeline`, or in its compound clips, is blurred.
pub fn is_used(project: &Project, timeline: vv_core::TimelineId) -> bool {
    fn within(project: &Project, timeline: vv_core::TimelineId, depth: u32) -> bool {
        let Some(timeline) = project.timelines.get(timeline) else {
            return false;
        };
        depth < vv_core::MAX_COMPOUND_DEPTH
            && timeline.visible_video_clips().any(|(_, clip)| {
                clip.effects.active_motion_blur().is_some()
                    || matches!(clip.source, ClipSource::Media(id) if project
                        .media_pool
                        .get(id)
                        .and_then(|item| item.compound)
                        .is_some_and(|nested| within(project, nested, depth + 1)))
            })
    }
    within(project, timeline, 0)
}

/// The library's option strings for `key`, on GPU `gpu` or on the CPU.
/// The values are those Interpolini settled on for each choice.
fn options(key: &StreamKey, gpu: Option<i32>, size: (u32, u32)) -> vv_svpflow::Options {
    use vv_core::{BlurAlgorithm, BlurSearch, BlurTuning};
    let s = &key.settings;
    let on_gpu = gpu.is_some();
    let gpuid = gpu.map_or(String::new(), |id| format!("gpuid:[{id}],"));
    let animation = s.tuning == BlurTuning::Animation;
    let coarse = animation || s.search == BlurSearch::Fastest;
    let quick = coarse || s.search == BlurSearch::Faster;
    let fast = if s.accelerated { "fast:1," } else { "" };

    let pel = if s.search == BlurSearch::Medium {
        ""
    } else {
        "pel:1,"
    };
    let cores = std::thread::available_parallelism().map_or(8, usize::from) / 2;
    let search_on_gpu = on_gpu
        && !animation
        && (matches!(s.search, BlurSearch::Medium | BlurSearch::Fast) || cores < 6);
    let lean = if search_on_gpu { "lean:true," } else { "" };
    let block = match s.search {
        _ if coarse => 32,
        BlurSearch::Medium if on_gpu => 8,
        _ => 16,
    };
    let overlap = match s.search {
        _ if coarse => 0,
        BlurSearch::Faster if on_gpu => 1,
        _ => 2,
    };
    let coarse_search = match s.tuning {
        BlurTuning::Animation => "type:2,distance:-6,satd:false,",
        BlurTuning::Weak => "distance:-1,trymany:true,",
        BlurTuning::Film => "distance:-10,",
    };
    let distance = if s.search == BlurSearch::Faster && !animation {
        ""
    } else {
        "distance:0,"
    };
    let refine = match s.tuning {
        _ if quick => "",
        BlurTuning::Weak => ",refine:[{thsad:250,search:{distance:-1,satd:true}}]",
        _ => ",refine:[{thsad:250}]",
    };
    let exact = if (s.accelerated && on_gpu && !animation) || s.search == BlurSearch::Medium {
        "exact:false,"
    } else {
        ""
    };
    let algorithm = match s.algorithm {
        BlurAlgorithm::Sharp => 2,
        BlurAlgorithm::Standard => 13,
        BlurAlgorithm::Smooth => 23,
    };
    let keep = match s.keep {
        BlurKeep::Nothing => String::new(),
        BlurKeep::Hud => format!(",peel:{{limit:{}}}", s.hud_limit),
        BlurKeep::Still => format!(
            ",still:{{limit:{},edge:{},tolerance:{}}}",
            s.still_limit, s.still_edge, s.still_tolerance
        ),
    };
    let scene = if s.tuning == BlurTuning::Weak {
        "blend:true,mode:0,limits:{blocks:50}"
    } else {
        "blend:false,mode:0"
    };
    let adaptive = if s.accelerated { "adaptive:true," } else { "" };
    let dedup = if s.skip_repeats { ",dedup:0.5" } else { "" };
    let per_frame = key.interpolated_per_frame().unwrap_or(1);
    let (num, den) = (i64::from(key.fps.num) * per_frame, key.fps.den);
    vv_svpflow::Options {
        super_: format!("{{{pel}{lean}{fast}gpu:{}}}", u8::from(on_gpu)),
        analyse: format!(
            "{{{gpuid}{exact}{fast}block:{{w:{block},overlap:{overlap}}},main:{{search:{{{distance}coarse:{{{coarse_search}bad:{{sad:2000}}}}}}}}{refine}}}"
        ),
        smooth: format!(
            "{{{gpuid}{fast}{adaptive}rate:{{num:{num},den:{den},abs:true}},algo:{algorithm},mask:{{cover:80,area:0,area_sharp:1.2{keep}}},scene:{{{scene}}}{dedup}}}"
        ),
        half_analysis: s.half_analysis && size.0.is_multiple_of(4) && size.1.is_multiple_of(4),
        weights: s.weights(per_frame as f64),
        gamma: f64::from(s.gamma),
        fps: (i64::from(key.fps.num), i64::from(key.fps.den)),
    }
}

/// Drops `value` on another thread: closing a decoder or a GPU graph may wait
/// for work it no longer needs.
fn drop_elsewhere<T: Send + 'static>(value: T) {
    static BIN: OnceLock<mpsc::Sender<Box<dyn Send>>> = OnceLock::new();
    let bin = BIN.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Box<dyn Send>>();
        std::thread::spawn(move || rx.into_iter().for_each(drop));
        tx
    });
    let _ = bin.send(Box::new(value));
}

#[cfg(test)]
#[path = "tests/motion_blur.rs"]
mod tests;
