//! Motion blur for the preview: like `render_ahead`, a thread that keeps the
//! frames around the playhead ready, here blurred by the same code as the
//! export (`vv_session::motion_blur`). It decodes on its own: `RenderAhead`
//! is given a project without the clips this one shows (`without_blurred`).

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use vv_core::{FrameIdx, MotionBlur, Project, TimelineId};
use vv_media::FrameYuv420;
use vv_media::proxy::ProxyQuality;
use vv_session::export::ExportError;
use vv_session::frame_provider::{FrameProvider, VideoFrame};
use vv_session::motion_blur::{
    BlurError, BlurJob, BlurPool, BlurSource, FrameKey, StreamKey, jobs_at,
};

use crate::render_ahead::{RenderAhead, decode_path};

const POLL_INTERVAL: Duration = Duration::from_millis(50);

/// Timeline frames made of one stream before turning to the next playing with
/// it: enough for the frames prepared in parallel to pay off.
const CHUNK: FrameIdx = 8;

/// The playhead moved by hand this recently: only its frame is made, what is
/// around waits for it to rest.
const SCRUBBING_FOR: Duration = Duration::from_millis(150);

/// With nothing to do for this long, the streams are closed.
const REST: Duration = Duration::from_secs(10);

/// Requests a stream stays open for without being used.
const IDLE_REQUESTS: u64 = 600;

enum Command {
    Project(Box<Project>, TimelineId),
    /// Proxy and preview divisor.
    Source(Option<ProxyQuality>, u32),
    /// The decoders of the settings changed.
    Reopen,
    Wake,
}

/// Blurred frames, by stream.
#[derive(Default)]
struct Cache {
    streams: Vec<(StreamKey, BTreeMap<FrameKey, Entry>)>,
    bytes: usize,
    clock: u64,
}

struct Entry {
    frame: Arc<FrameYuv420>,
    used: u64,
}

impl Cache {
    fn frames(&self, key: &StreamKey) -> Option<&BTreeMap<FrameKey, Entry>> {
        self.streams.iter().find(|(k, _)| k == key).map(|(_, f)| f)
    }

    fn contains(&self, job: &BlurJob) -> bool {
        self.frames(&job.stream)
            .is_some_and(|frames| frames.contains_key(&job.key()))
    }

    /// The frame of `job`, or with a `stride` the nearest one it leaves.
    fn get(&self, job: &BlurJob, stride: FrameIdx) -> Option<Arc<FrameYuv420>> {
        let frames = self.frames(&job.stream)?;
        let at = |d: FrameIdx| {
            let near = BlurJob {
                frame: job.frame + d,
                ..job.clone()
            };
            frames.get(&near.key()).map(|e| e.frame.clone())
        };
        at(0).or_else(|| (1..stride).flat_map(|d| [-d, d]).find_map(at))
    }

    fn insert(&mut self, job: &BlurJob, frame: Arc<FrameYuv420>, budget: usize) {
        self.shrink(budget.saturating_sub(frame.byte_len()));
        self.clock += 1;
        self.bytes += frame.byte_len();
        let entry = Entry {
            frame,
            used: self.clock,
        };
        let at = match self.streams.iter().position(|(k, _)| *k == job.stream) {
            Some(at) => at,
            None => {
                self.streams.push((job.stream.clone(), BTreeMap::new()));
                self.streams.len() - 1
            }
        };
        if let Some(old) = self.streams[at].1.insert(job.key(), entry) {
            self.bytes -= old.frame.byte_len();
        }
    }

    /// What is not `wanted` is given up first, but only once its room is
    /// needed: a setting put back finds its frames again.
    fn keep(&mut self, wanted: &[&BlurJob]) {
        self.clock += 1;
        for job in wanted {
            let frames = self.streams.iter_mut().find(|(k, _)| *k == job.stream);
            if let Some(entry) = frames.and_then(|(_, f)| f.get_mut(&job.key())) {
                entry.used = self.clock;
            }
        }
    }

    fn shrink(&mut self, budget: usize) {
        if self.bytes <= budget {
            return;
        }
        let mut oldest: Vec<(u64, usize, FrameKey)> = self
            .streams
            .iter()
            .enumerate()
            .flat_map(|(i, (_, frames))| frames.iter().map(move |(k, e)| (e.used, i, *k)))
            .collect();
        oldest.sort_unstable();
        for (_, stream, key) in oldest {
            if self.bytes <= budget {
                break;
            }
            if let Some(entry) = self.streams[stream].1.remove(&key) {
                self.bytes -= entry.frame.byte_len();
            }
        }
        self.streams.retain(|(_, frames)| !frames.is_empty());
    }

    fn clear(&mut self) {
        self.streams.clear();
        self.bytes = 0;
    }
}

struct Shared {
    cache: Mutex<Cache>,
    playhead: AtomicI64,
    /// The user's moves of the playhead.
    jumps: AtomicU64,
    stopped: AtomicBool,
    paused: AtomicBool,
    playing: AtomicBool,
    stride: AtomicI64,
    budget: AtomicUsize,
    /// Timeline frames to keep ready.
    ahead: AtomicI64,
    behind: AtomicI64,
    /// Projects sent and not yet taken.
    updates: AtomicUsize,
    /// Fails what the worker is making; only for the frames it prepares, so
    /// that a scrub always gets to show some.
    cancel: Arc<AtomicBool>,
    preparing: AtomicBool,
    caught_up: AtomicBool,
    error: Mutex<Option<String>>,
    on_cpu: AtomicBool,
}

impl Shared {
    fn cancel_preparing(&self) {
        if self.preparing.load(Ordering::Acquire) {
            self.cancel.store(true, Ordering::Release);
        }
    }

    /// The work of a cycle started at `jumps` is for another place by now.
    fn obsolete(&self, jumps: u64) -> bool {
        self.stopped.load(Ordering::Relaxed)
            || self.paused.load(Ordering::Relaxed)
            || self.jumps.load(Ordering::Relaxed) != jumps
            || self.updates.load(Ordering::Relaxed) > 0
    }
}

/// See the module docs. Made the first time a clip has motion blur.
pub struct BlurAhead {
    shared: Arc<Shared>,
    tx: mpsc::Sender<Command>,
    handle: Option<JoinHandle<()>>,
    /// A frame asked for since `take_missing` was not there.
    missing: bool,
}

impl BlurAhead {
    pub fn spawn(project: &Project, timeline: TimelineId, budget: usize) -> Self {
        let shared = Arc::new(Shared {
            cache: Mutex::default(),
            playhead: AtomicI64::new(0),
            jumps: AtomicU64::new(0),
            stopped: AtomicBool::new(false),
            paused: AtomicBool::new(false),
            playing: AtomicBool::new(false),
            stride: AtomicI64::new(1),
            budget: AtomicUsize::new(budget),
            ahead: AtomicI64::new(60),
            behind: AtomicI64::new(0),
            updates: AtomicUsize::new(0),
            cancel: Arc::default(),
            preparing: AtomicBool::new(false),
            caught_up: AtomicBool::new(false),
            error: Mutex::default(),
            on_cpu: AtomicBool::new(false),
        });
        let (tx, rx) = mpsc::channel();
        let theirs = shared.clone();
        let project = project.clone();
        let handle = std::thread::Builder::new()
            .name("motion blur".into())
            .spawn(move || Worker::new(&theirs, project, timeline).run(&rx))
            .expect("thread");
        Self {
            shared,
            tx,
            handle: Some(handle),
            missing: false,
        }
    }

    fn send(&self, command: Command) {
        self.shared.caught_up.store(false, Ordering::Relaxed);
        let _ = self.tx.send(command);
    }

    pub fn update_project(&self, project: &Project, timeline: TimelineId) {
        self.shared.updates.fetch_add(1, Ordering::Relaxed);
        *self.shared.error.lock().unwrap() = None;
        self.send(Command::Project(Box::new(project.clone()), timeline));
    }

    pub fn set_source(&self, proxy: Option<ProxyQuality>, divisor: u32) {
        self.send(Command::Source(proxy, divisor));
    }

    pub fn reopen_decoders(&self) {
        self.send(Command::Reopen);
    }

    /// The playhead, `ahead` and `behind` of it how many frames to keep.
    pub fn set_target(
        &self,
        playhead: FrameIdx,
        (ahead, behind): (FrameIdx, FrameIdx),
        playing: bool,
        stride: FrameIdx,
        budget: usize,
    ) {
        let set = |atomic: &AtomicI64, value| atomic.swap(value, Ordering::Relaxed) != value;
        let shared = &self.shared;
        shared.playing.store(playing, Ordering::Relaxed);
        let mut changed = set(&shared.playhead, playhead);
        changed |= set(&shared.ahead, ahead.max(1));
        changed |= set(&shared.behind, behind.max(0));
        changed |= set(&shared.stride, stride.max(1));
        changed |= shared.budget.swap(budget, Ordering::Relaxed) != budget;
        if changed {
            self.send(Command::Wake);
        }
    }

    /// The user moved the playhead: what was being prepared is dropped.
    pub fn jump_to(&self, playhead: FrameIdx) {
        self.shared.playhead.store(playhead, Ordering::Relaxed);
        self.shared.jumps.fetch_add(1, Ordering::Relaxed);
        self.shared.cancel_preparing();
        self.send(Command::Wake);
    }

    pub fn set_paused(&self, paused: bool) {
        if self.shared.paused.swap(paused, Ordering::Relaxed) != paused {
            if paused {
                self.shared.cancel_preparing();
            }
            self.send(Command::Wake);
        }
    }

    pub fn is_filling(&self) -> bool {
        !self.shared.caught_up.load(Ordering::Relaxed)
            && !self.shared.paused.load(Ordering::Relaxed)
            && self.error().is_none()
    }

    /// Why there is no motion blur, until the project changes.
    pub fn error(&self) -> Option<String> {
        self.shared.error.lock().unwrap().clone()
    }

    pub fn is_on_cpu(&self) -> bool {
        self.shared.on_cpu.load(Ordering::Relaxed)
    }

    pub fn take_missing(&mut self) -> bool {
        std::mem::take(&mut self.missing)
    }

    /// Whether playback from `frame` has `count` frames ready.
    pub fn is_ready(
        &self,
        project: &Project,
        timeline: TimelineId,
        frame: FrameIdx,
        count: FrameIdx,
    ) -> bool {
        if !self.is_filling() {
            return true;
        }
        let Some(timeline) = project.timelines.get(timeline) else {
            return true;
        };
        let stride = self.shared.stride.load(Ordering::Relaxed);
        let cache = self.shared.cache.lock().unwrap();
        (frame..frame + count).step_by(stride as usize).all(|t| {
            jobs_at(project, timeline, t)
                .iter()
                .all(|job| cache.get(job, stride).is_some())
        })
    }

    /// Frames ready of `key`, in timeline frames from source frame 0, both
    /// ends included.
    pub fn ready_ranges(&self, key: &StreamKey) -> Vec<(FrameIdx, FrameIdx)> {
        let cache = self.shared.cache.lock().unwrap();
        let stride = self.shared.stride.load(Ordering::Relaxed);
        let mut ranges: Vec<(FrameIdx, FrameIdx)> = Vec::new();
        for frame in cache.frames(key).into_iter().flat_map(|f| f.keys()) {
            match ranges.last_mut() {
                Some((_, end)) if frame.frame <= *end + stride => *end = frame.frame,
                _ => ranges.push((frame.frame, frame.frame)),
            }
        }
        ranges
    }
}

impl Drop for BlurAhead {
    fn drop(&mut self) {
        self.shared.stopped.store(true, Ordering::Relaxed);
        self.shared.cancel.store(true, Ordering::Release);
        let _ = self.tx.send(Command::Wake);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// A frame to make, with where it goes on the timeline.
struct Wanted {
    at: FrameIdx,
    lane: usize,
    job: BlurJob,
}

struct Worker<'a> {
    shared: &'a Shared,
    pool: BlurPool,
    project: Project,
    timeline: TimelineId,
    proxy: Option<ProxyQuality>,
    divisor: u32,
}

impl<'a> Worker<'a> {
    fn new(shared: &'a Shared, project: Project, timeline: TimelineId) -> Self {
        Self {
            shared,
            pool: BlurPool::new(shared.cancel.clone()),
            project,
            timeline,
            proxy: None,
            divisor: 1,
        }
    }

    fn run(mut self, rx: &mpsc::Receiver<Command>) {
        let mut last_jump = (0, None::<Instant>);
        let mut again = false;
        let mut busy = Instant::now();
        loop {
            let wait = if again { Duration::ZERO } else { POLL_INTERVAL };
            let first = match rx.recv_timeout(wait) {
                Ok(command) => Some(command),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            let idle = first.is_none() && !again && self.shared.caught_up.load(Ordering::Relaxed);
            for command in first.into_iter().chain(rx.try_iter()) {
                self.apply(command);
            }
            if self.shared.stopped.load(Ordering::Relaxed) {
                return;
            }
            if !idle {
                busy = Instant::now();
            } else if busy.elapsed() > REST {
                self.pool.close_idle(0);
            }
            if idle || self.shared.paused.load(Ordering::Relaxed) {
                again = false;
                continue;
            }
            let jumps = self.shared.jumps.load(Ordering::Relaxed);
            if jumps != last_jump.0 {
                last_jump = (jumps, Some(Instant::now()));
            }
            let scrubbing = last_jump.1.is_some_and(|at| at.elapsed() < SCRUBBING_FOR)
                && !self.shared.playing.load(Ordering::Relaxed);
            let done = self.cycle(jumps, scrubbing);
            again = !done && !scrubbing;
            if !done || scrubbing {
                continue;
            }
            // Unless something changed meanwhile: its command is on its way.
            if !self.shared.obsolete(jumps) {
                self.shared.caught_up.store(true, Ordering::Relaxed);
            }
        }
    }

    fn apply(&mut self, command: Command) {
        match command {
            Command::Project(project, timeline) => {
                self.shared.updates.fetch_sub(1, Ordering::Relaxed);
                let mut cache = self.shared.cache.lock().unwrap();
                // Another project's media have the same ids.
                let same = |id| {
                    let file = |p: &Project| {
                        let item = p.media_pool.get(id)?;
                        Some((item.path.clone(), item.content_hash))
                    };
                    file(&self.project) == file(&project)
                };
                let mut gone = 0;
                cache.streams.retain(|(key, frames)| {
                    let keep = same(key.media);
                    if !keep {
                        gone += frames.values().map(|e| e.frame.byte_len()).sum::<usize>();
                    }
                    keep
                });
                cache.bytes -= gone;
                drop(cache);
                self.project = *project;
                self.timeline = timeline;
            }
            Command::Source(proxy, divisor) => {
                if (proxy, divisor) != (self.proxy, self.divisor) {
                    (self.proxy, self.divisor) = (proxy, divisor);
                    self.shared.cache.lock().unwrap().clear();
                    self.pool.clear();
                }
            }
            Command::Reopen => self.pool.clear(),
            Command::Wake => {}
        }
    }

    fn wanted(&self, frames: impl Iterator<Item = FrameIdx>) -> Vec<Wanted> {
        let Some(timeline) = self.project.timelines.get(self.timeline) else {
            return Vec::new();
        };
        let mut wanted: Vec<Wanted> = Vec::new();
        for at in frames {
            let first = wanted.len();
            for job in jobs_at(&self.project, timeline, at) {
                let same = |w: &&Wanted| w.job.stream == job.stream;
                let lane = wanted[first..].iter().filter(same).count();
                wanted.push(Wanted { at, lane, job });
            }
        }
        wanted
    }

    /// Makes what is missing around the playhead, the nearest first. `false`
    /// if it was interrupted.
    fn cycle(&mut self, jumps: u64, scrubbing: bool) -> bool {
        let shared = self.shared;
        let load = |atomic: &AtomicI64| atomic.load(Ordering::Relaxed);
        let (playhead, stride) = (load(&shared.playhead), load(&shared.stride));
        let end = if scrubbing {
            playhead + 1
        } else {
            playhead + load(&shared.ahead)
        };
        let mut ahead = self.wanted((playhead..end).step_by(stride as usize));
        let mut behind = if scrubbing {
            Vec::new()
        } else {
            self.wanted(((playhead - load(&shared.behind)).max(0)..playhead).rev())
        };
        let shown = ahead.iter().take_while(|w| w.at == playhead).count();
        // One more, to be ready for the next clip.
        self.pool.set_most(shown + 1);
        let budget = shared.budget.load(Ordering::Relaxed);
        let mut bytes = 0;
        let mut fits = |w: &Wanted| {
            bytes += self.frame_bytes(&w.job);
            bytes <= budget
        };
        // Whatever the budget, the frame shown.
        let kept = ahead.iter().take_while(|w| fits(w) || w.at == playhead);
        let kept = kept.count();
        ahead.truncate(kept);
        let kept = behind.iter().take_while(|w| fits(w)).count();
        behind.truncate(kept);
        {
            let jobs: Vec<&BlurJob> = ahead.iter().chain(&behind).map(|w| &w.job).collect();
            let mut cache = shared.cache.lock().unwrap();
            cache.keep(&jobs);
            cache.shrink(budget);
            ahead.retain(|w| !cache.contains(&w.job));
            behind.retain(|w| !cache.contains(&w.job));
        }
        // Within a chunk each stream goes on alone, forwards.
        ahead.sort_by_key(|w| ((w.at - playhead) / CHUNK, w.job.stream.media, w.lane, w.at));
        behind.sort_by_key(|w| {
            let chunk = (playhead - 1 - w.at) / CHUNK;
            (chunk, w.job.stream.media, w.lane, w.at)
        });
        for (missing, until) in [(ahead, end - 1), (behind, playhead - 1)] {
            for wanted in missing {
                if shared.obsolete(jumps) {
                    return false;
                }
                let live = load(&shared.playhead);
                let passed = shared.playing.load(Ordering::Relaxed) && wanted.at < live;
                if passed {
                    continue;
                }
                if !self.make(&wanted, live, stride, until, scrubbing) {
                    return false;
                }
            }
        }
        self.pool.close_idle(IDLE_REQUESTS);
        true
    }

    fn frame_bytes(&self, job: &BlurJob) -> usize {
        let Some(item) = self.project.media_pool.get(job.stream.media) else {
            return 0;
        };
        vv_media::yuv420_frame_bytes(
            item.meta.width / self.divisor,
            item.meta.height / self.divisor,
        )
    }

    /// `false` if it was cancelled.
    fn make(
        &mut self,
        wanted: &Wanted,
        playhead: FrameIdx,
        stride: FrameIdx,
        until: FrameIdx,
        scrubbing: bool,
    ) -> bool {
        let shared = self.shared;
        let job = &wanted.job;
        let Some(item) = self.project.media_pool.get(job.stream.media) else {
            return true;
        };
        let size = (
            item.meta.width / self.divisor,
            item.meta.height / self.divisor,
        );
        let source = BlurSource {
            path: decode_path(item, self.proxy).0,
            hw: crate::hw_decode::devices(),
            hw_priority: vv_media::HwPriority::Normal,
            max_size: (self.divisor > 1).then_some((size.0.max(2), size.1.max(2))),
        };
        shared.cancel.store(false, Ordering::Release);
        shared
            .preparing
            .store(wanted.at != playhead, Ordering::Release);
        let until = job.last.min(job.frame + (until - wanted.at));
        let step = if scrubbing { 0 } else { stride };
        let made = self.pool.frame(
            job,
            &source,
            item.meta.duration_frames,
            wanted.lane,
            step,
            until,
        );
        shared.preparing.store(false, Ordering::Release);
        shared.on_cpu.store(!self.pool.on_gpu(), Ordering::Relaxed);
        match made {
            Ok(frame) => {
                let budget = shared.budget.load(Ordering::Relaxed);
                shared.cache.lock().unwrap().insert(job, frame, budget);
                true
            }
            Err(BlurError::Cancelled) => false,
            Err(BlurError::Failed(error)) => {
                eprintln!("motion blur: {error}");
                let mut shown = shared.error.lock().unwrap();
                // Not one of a project already replaced.
                if shared.updates.load(Ordering::Relaxed) == 0 {
                    *shown = Some(error);
                }
                true
            }
        }
    }
}

/// The frames of the viewer: blurred ones from `blur`, all others from
/// `plain`.
pub struct Blurred<'a> {
    pub plain: &'a mut RenderAhead,
    pub blur: Option<&'a mut BlurAhead>,
}

impl FrameProvider for Blurred<'_> {
    fn frame_for(
        &mut self,
        project: &Project,
        clip: &vv_core::Clip,
        timeline_frame: FrameIdx,
    ) -> Result<Option<Arc<FrameYuv420>>, ExportError> {
        self.plain.frame_for(project, clip, timeline_frame)
    }

    fn video_frame_for(
        &mut self,
        project: &Project,
        clip: &vv_core::Clip,
        timeline_frame: FrameIdx,
    ) -> Result<Option<VideoFrame>, ExportError> {
        self.plain.video_frame_for(project, clip, timeline_frame)
    }

    fn blurred_frame(
        &mut self,
        project: &Project,
        clip: &vv_core::Clip,
        timeline_frame: FrameIdx,
        job: BlurJob,
    ) -> Result<Option<VideoFrame>, ExportError> {
        let blur = self.blur.as_mut().filter(|blur| blur.error().is_none());
        let Some(blur) = blur else {
            return self.plain.video_frame_for(project, clip, timeline_frame);
        };
        let stride = blur.shared.stride.load(Ordering::Relaxed);
        let frame = blur.shared.cache.lock().unwrap().get(&job, stride);
        blur.missing |= frame.is_none();
        Ok(frame.map(VideoFrame::Cpu))
    }
}

/// `project` for `RenderAhead`: the clips shown blurred are disabled, or it
/// would decode them for nothing.
pub fn without_blurred(project: &Project) -> Project {
    fn hides(blur: &Option<MotionBlur>) -> bool {
        blur.as_ref().is_some_and(|b| b.enabled)
    }
    let mut project = project.clone();
    let shown: Vec<_> = project
        .timelines
        .iter()
        .flat_map(|(id, timeline)| {
            let project = &project;
            timeline
                .tracks
                .iter()
                .enumerate()
                .flat_map(move |(track, t)| t.clips.iter().map(move |c| (track, t, c)))
                .filter(move |(_, track, clip)| {
                    hides(&clip.effects.motion_blur)
                        && vv_session::motion_blur::blur_job(
                            project,
                            timeline.fps,
                            track,
                            clip,
                            clip.timeline_start,
                            None,
                        )
                        .is_some()
                })
                .map(move |(track, _, clip)| (id, track, clip.id))
        })
        .collect();
    for (timeline, track, clip) in shown {
        if let Some(clip) = project.timelines[timeline].clip_mut(track, clip) {
            clip.disabled = true;
        }
    }
    project
}

#[cfg(test)]
#[path = "tests/blur_ahead.rs"]
mod tests;
