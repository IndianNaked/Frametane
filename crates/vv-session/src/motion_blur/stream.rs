//! Blurred frames of one media with the same settings, and the pool of such
//! streams kept open.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, OnceLock};

use vv_core::FrameIdx;
use vv_media::{Chroma, FrameYuv420, HwDevice};
use vv_svpflow::{Blend, Planes, Shape, Source, Unread};

use super::feed::{BlurSource, Feed, Signatures, copy, mirrored};
use super::{BlurJob, StreamKey, blend, options};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlurError {
    /// `BlurPool`'s flag was set.
    Cancelled,
    Failed(String),
}

/// Source frames the HUD is learned from, on each side of the one shown.
const LEARNED: FrameIdx = 48;
/// The HUD is learned in groups of this many frames, counted from 0.
const GROUP: FrameIdx = 12;
/// Source frames an edge is made from, besides those blurred: the HUD is
/// learned from fewer, all still decoded when the edge is reached.
const AT_EDGES: FrameIdx = 16;
/// Frames given whose memory may be used again.
const GIVEN: usize = 6;
/// Segments of an `Edges`, before it is made anew.
const SEGMENTS: usize = 512;

/// The media from its first frame to its last.
struct Whole(Arc<Feed>);

impl Source for Whole {
    fn read(&self, n: i32, planes: &mut Planes<'_>) -> Result<(), Unread> {
        self.0.write(FrameIdx::from(n), planes)
    }
}

/// A stretch of source with nothing of it past `bounds`.
#[derive(Clone, Copy)]
struct Segment {
    /// Source frame its first frame stands for.
    base: FrameIdx,
    bounds: (FrameIdx, FrameIdx),
}

/// One long made-up media, each `segment_len` frames of it a `Segment`: a
/// graph per edge would cost its creation at every cut.
struct Pieces {
    /// Where most frames are decoded already.
    whole: Arc<Feed>,
    /// The decoder for the others, once there is one.
    own: OnceLock<Option<Feed>>,
    source: BlurSource,
    cancel: Arc<AtomicBool>,
    signatures: Signatures,
    segments: Arc<Mutex<Vec<Segment>>>,
    segment_len: FrameIdx,
}

impl Source for Pieces {
    fn read(&self, n: i32, planes: &mut Planes<'_>) -> Result<(), Unread> {
        let n = FrameIdx::from(n);
        let segment = *self
            .segments
            .lock()
            .unwrap()
            .get((n / self.segment_len) as usize)
            .ok_or(Unread)?;
        let at = mirrored(segment.base + n % self.segment_len, segment.bounds);
        match self.whole.peek(at) {
            Some(frame) => copy(&frame, planes),
            None => {
                let open = || {
                    let (cancel, signatures) = (self.cancel.clone(), self.signatures.clone());
                    Feed::open(&self.source, cancel, signatures, 0).ok()
                };
                self.own
                    .get_or_init(open)
                    .as_ref()
                    .ok_or(Unread)?
                    .write(at, planes)?;
            }
        }
        Ok(())
    }
}

struct Edges {
    blend: Blend,
    segments: Arc<Mutex<Vec<Segment>>>,
}

fn gcd(a: i64, b: i64) -> i64 {
    if b == 0 { a } else { gcd(b, a % b) }
}

struct Stream {
    key: StreamKey,
    source: BlurSource,
    cancel: Arc<AtomicBool>,
    signatures: Signatures,
    feed: Arc<Feed>,
    shape: Shape,
    /// Matrix, full range, and whether there is transparency. Not looked up on
    /// each frame: the feed may have moved far ahead of the one shown.
    color: (vv_media::ColorMatrix, bool, bool),
    gpu: Option<i32>,
    whole: Option<Blend>,
    edges: Option<Edges>,
    last: Option<FrameIdx>,
    /// The last frames given, each written over once no one else holds it.
    given: VecDeque<Arc<FrameYuv420>>,
    used: u64,
}

impl Stream {
    fn open(
        key: &StreamKey,
        source: &BlurSource,
        frames: FrameIdx,
        cancel: Arc<AtomicBool>,
        signatures: Signatures,
    ) -> Result<Self, BlurError> {
        let margin = at_edge(key.reach());
        let feed = Feed::open(source, cancel.clone(), signatures.clone(), margin)
            .map_err(BlurError::Failed)?;
        let first = feed.get(0).ok_or_else(|| {
            if feed.cancelled() {
                BlurError::Cancelled
            } else {
                BlurError::Failed(format!("{} does not decode", source.path.display()))
            }
        })?;
        let shape = Shape {
            width: first.width,
            height: first.height,
            // The rate the source plays at on the timeline: speed included.
            fps: (
                i64::from(key.fps.num) * i64::from(key.rate.den),
                i64::from(key.fps.den) * i64::from(key.rate.num),
            ),
            frames: frames.clamp(2, 1 << 24) as i32,
        };
        let gpu = (!super::cpu_only())
            .then(|| vv_svpflow::gpus().first().map(|gpu| gpu.index))
            .flatten();
        Ok(Self {
            key: key.clone(),
            source: source.clone(),
            cancel,
            signatures,
            feed: Arc::new(feed),
            shape,
            color: (first.matrix, first.full_range, first.alpha.is_some()),
            gpu,
            whole: None,
            edges: None,
            last: None,
            given: VecDeque::new(),
            used: 0,
        })
    }

    /// A graph over `source`, on the CPU if the GPU refuses it.
    fn graph<S: Source + Clone>(&mut self, shape: Shape, source: S) -> Result<Blend, BlurError> {
        let size = (shape.width, shape.height);
        if let Some(gpu) = self.gpu {
            match Blend::new(shape, source.clone(), &options(&self.key, Some(gpu), size)) {
                Ok(blend) => return Ok(blend),
                Err(e) => {
                    eprintln!("motion blur on the GPU failed, on the CPU from now on: {e}");
                    self.gpu = None;
                }
            }
        }
        Blend::new(shape, source, &options(&self.key, None, size)).map_err(BlurError::Failed)
    }

    fn error(&self, what: String) -> BlurError {
        if self.feed.cancelled() {
            BlurError::Cancelled
        } else {
            BlurError::Failed(what)
        }
    }

    /// `job`, with those after it up to `until` (every `step`) started
    /// meanwhile.
    fn frame(
        &mut self,
        job: &BlurJob,
        step: FrameIdx,
        until: FrameIdx,
    ) -> Result<Arc<FrameYuv420>, BlurError> {
        self.last = Some(job.frame);
        if self.key.interpolated_per_frame().is_none() {
            self.blended(job).map(Arc::new)
        } else {
            self.interpolated(job, step, until)
        }
    }

    fn bounds(&self, job: &BlurJob) -> (FrameIdx, FrameIdx) {
        if self.key.settings.detect_cuts {
            self.feed.scene(job.picture(), self.key.reach(), job.bounds)
        } else {
            job.bounds
        }
    }

    fn blended(&mut self, job: &BlurJob) -> Result<FrameYuv420, BlurError> {
        let bounds = self.bounds(job);
        let shares = blend::exposure(&self.key.settings, self.key.rate, job.frame);
        let mut frames = Vec::with_capacity(shares.len());
        for (at, share) in shares {
            let frame = self.feed.get(mirrored(at, bounds));
            frames.push((
                frame.ok_or_else(|| self.error("the media does not decode".into()))?,
                share,
            ));
        }
        let mut out = blend::blend(&frames, self.key.settings.gamma);
        out.alpha = self.alpha(job);
        Ok(out)
    }

    /// Transparency is not blurred: that of the frame shown.
    fn alpha(&self, job: &BlurJob) -> Option<Vec<u8>> {
        self.feed.get(job.picture())?.alpha.clone()
    }

    fn interpolated(
        &mut self,
        job: &BlurJob,
        step: FrameIdx,
        until: FrameIdx,
    ) -> Result<Arc<FrameYuv420>, BlurError> {
        let key = job.key();
        let made = if key.start.is_none() && key.end.is_none() {
            let made = self.whole(job.frame, step, until)?;
            let bounds = self.bounds(job);
            let reach = self.key.reach();
            // Looked for only now: the frames around have just been decoded.
            if bounds.0 > job.picture() - reach || bounds.1 <= job.picture() + reach {
                self.edge(job, bounds)?
            } else {
                made
            }
        } else {
            let bounds = self.bounds(job);
            self.edge(job, bounds)?
        };
        let (matrix, full_range, has_alpha) = self.color;
        let [mut y, mut u, mut v] = self.spare_planes();
        made.copy_plane(0, &mut y);
        made.copy_plane(1, &mut u);
        made.copy_plane(2, &mut v);
        let frame = Arc::new(FrameYuv420 {
            width: self.shape.width,
            height: self.shape.height,
            y,
            chroma: Chroma::Planar { u, v },
            chroma_width: self.shape.width / 2,
            chroma_height: self.shape.height / 2,
            matrix,
            full_range,
            alpha: has_alpha.then(|| self.alpha(job)).flatten(),
        });
        self.given.push_back(frame.clone());
        if self.given.len() > GIVEN {
            self.given.pop_front();
        }
        Ok(frame)
    }

    /// The memory of a frame given before: on Windows new memory costs more
    /// than filling it.
    fn spare_planes(&mut self) -> [Vec<u8>; 3] {
        let free = self
            .given
            .iter_mut()
            .position(|f| Arc::get_mut(f).is_some());
        let frame = free
            .and_then(|at| self.given.remove(at))
            .and_then(Arc::into_inner);
        match frame.map(|f| (f.y, f.chroma)) {
            Some((y, Chroma::Planar { u, v })) => [y, u, v],
            _ => Default::default(),
        }
    }

    fn whole(
        &mut self,
        frame: FrameIdx,
        step: FrameIdx,
        until: FrameIdx,
    ) -> Result<vv_svpflow::Frame, BlurError> {
        if self.whole.is_none() {
            let blend = self.graph(self.shape, Arc::new(Whole(self.feed.clone())))?;
            self.whole = Some(blend);
        }
        let blend = self.whole.as_ref().expect("just made");
        blend.set_end(until.max(frame).min(i64::from(i32::MAX)) as i32);
        self.request(blend, frame, step)
    }

    fn request(
        &self,
        blend: &Blend,
        frame: FrameIdx,
        step: FrameIdx,
    ) -> Result<vv_svpflow::Frame, BlurError> {
        let get = || blend.frame(frame as i32, step as i32);
        // A frame started before a cancellation has failed with it: only a
        // second failure is one of its own.
        get()
            .or_else(|e| if self.feed.cancelled() { Err(e) } else { get() })
            .map_err(|e| self.error(e))
    }

    /// `job` from the frames of `bounds` alone.
    fn edge(
        &mut self,
        job: &BlurJob,
        bounds: (FrameIdx, FrameIdx),
    ) -> Result<vv_svpflow::Frame, BlurError> {
        let rate = self.key.rate;
        let (num, den) = (i64::from(rate.num), i64::from(rate.den));
        // Where both a group and a timeline frame start on a source frame.
        let grid = GROUP / gcd(GROUP, den) * den;
        let margin = self.key.reach() + LEARNED + GROUP;
        let segment_len = (2 * margin + 3 * grid - 1) / grid * grid;
        let full = |edges: &Edges| edges.segments.lock().unwrap().len() >= segments(segment_len);
        if self.edges.as_ref().is_none_or(full) {
            if let Some(old) = self.edges.take() {
                super::drop_elsewhere(old.blend);
            }
            let table = Arc::new(Mutex::new(Vec::new()));
            let shape = Shape {
                frames: (segment_len * segments(segment_len) as FrameIdx) as i32,
                ..self.shape
            };
            let pieces = Arc::new(Pieces {
                whole: self.feed.clone(),
                own: OnceLock::new(),
                source: self.source.clone(),
                cancel: self.cancel.clone(),
                signatures: self.signatures.clone(),
                segments: table.clone(),
                segment_len,
            });
            self.edges = Some(Edges {
                blend: self.graph(shape, pieces)?,
                segments: table,
            });
        }
        let edges = self.edges.as_ref().expect("just made");
        let shown = job.picture();
        let bounds = nearest(shown, bounds, at_edge(self.key.reach()));
        let index = {
            let mut segments = edges.segments.lock().unwrap();
            let fits = |s: &Segment| {
                s.bounds == bounds
                    && s.base + margin <= shown
                    && shown + margin < s.base + segment_len
            };
            segments.iter().rposition(fits).unwrap_or_else(|| {
                segments.push(Segment {
                    base: (shown - margin).div_euclid(grid) * grid,
                    bounds,
                });
                segments.len() - 1
            })
        };
        let base = edges.segments.lock().unwrap()[index].base;
        let start = index as FrameIdx * segment_len;
        let frame = (start - base) / den * num + job.frame;
        self.request(&edges.blend, frame, 0)
    }
}

/// How many frames next to an edge its blur is made from.
fn at_edge(reach: FrameIdx) -> FrameIdx {
    2 * reach + AT_EDGES
}

/// The `len` frames of `bounds` next to the edge closest to `shown`.
fn nearest(
    shown: FrameIdx,
    (start, end): (FrameIdx, FrameIdx),
    len: FrameIdx,
) -> (FrameIdx, FrameIdx) {
    if shown - start < end - shown {
        (start, end.min(start.saturating_add(len)))
    } else {
        (start.max(end.saturating_sub(len)), end)
    }
}

/// Segments an `Edges` has room for: the library counts interpolated frames
/// in 32 bits.
fn segments(segment_len: FrameIdx) -> usize {
    ((1 << 22) / segment_len).clamp(4, SEGMENTS as FrameIdx) as usize
}

/// The streams kept open, the least used going first.
pub struct BlurPool {
    streams: Vec<Stream>,
    /// By file and decoded size.
    signatures: HashMap<(std::path::PathBuf, Option<(u32, u32)>), Signatures>,
    /// Set from another thread, makes the frame in progress fail soon.
    cancel: Arc<AtomicBool>,
    most: usize,
    clock: u64,
}

impl BlurPool {
    pub fn new(cancel: Arc<AtomicBool>) -> Self {
        Self {
            streams: Vec::new(),
            signatures: HashMap::new(),
            cancel,
            most: 4,
            clock: 0,
        }
    }

    pub fn clear(&mut self) {
        self.signatures.clear();
        super::drop_elsewhere(std::mem::take(&mut self.streams));
    }

    /// How many streams stay open: each takes a decoder, and hundreds of MB of
    /// system and GPU memory.
    pub fn set_most(&mut self, most: usize) {
        self.most = most.max(1);
    }

    /// Closes the streams not asked for in the last `frames` requests.
    pub fn close_idle(&mut self, frames: u64) {
        let oldest = self.clock.saturating_sub(frames);
        let (kept, idle) = std::mem::take(&mut self.streams)
            .into_iter()
            .partition(|s| s.used >= oldest);
        self.streams = kept;
        if !idle.is_empty() {
            super::drop_elsewhere(idle);
        }
    }

    /// Whether every stream runs on the GPU.
    pub fn on_gpu(&self) -> bool {
        self.streams.iter().all(|s| s.gpu.is_some())
    }

    /// The decoders of the streams open.
    pub fn decoders(&self) -> impl Iterator<Item = Option<HwDevice>> {
        self.streams.iter().map(|s| s.feed.device())
    }

    /// Makes `job` from `source`, a media of `frames` frames. `lane` counts the
    /// jobs of the same stream at the same timeline frame, each going on from
    /// its own last frame. The jobs following it every `step` frames, up to
    /// `until`, are started meanwhile.
    pub fn frame(
        &mut self,
        job: &BlurJob,
        source: &BlurSource,
        frames: FrameIdx,
        lane: usize,
        step: FrameIdx,
        until: FrameIdx,
    ) -> Result<Arc<FrameYuv420>, BlurError> {
        self.clock += 1;
        let same: Vec<usize> = (0..self.streams.len())
            .filter(|&i| self.streams[i].key == job.stream && self.streams[i].source == *source)
            .collect();
        let goes_on = |&&i: &&usize| {
            self.streams[i]
                .last
                .is_some_and(|last| (0..=step.max(1)).contains(&(job.frame - last)))
        };
        let at = same.iter().find(goes_on).or(same.get(lane)).copied();
        let at = match at {
            Some(at) => at,
            None => {
                while self.streams.len() >= self.most.max(lane + 1) {
                    let oldest = (0..self.streams.len())
                        .min_by_key(|&i| self.streams[i].used)
                        .expect("not empty");
                    super::drop_elsewhere(self.streams.swap_remove(oldest));
                }
                let signatures = self
                    .signatures
                    .entry((source.path.clone(), source.max_size))
                    .or_default()
                    .clone();
                self.streams.push(Stream::open(
                    &job.stream,
                    source,
                    frames,
                    self.cancel.clone(),
                    signatures,
                )?);
                self.streams.len() - 1
            }
        };
        self.streams[at].used = self.clock;
        self.streams[at].frame(job, step, until)
    }
}

impl Drop for BlurPool {
    fn drop(&mut self) {
        self.cancel
            .store(true, std::sync::atomic::Ordering::Relaxed);
        self.clear();
    }
}

#[cfg(test)]
#[path = "../tests/motion_blur/stream.rs"]
mod tests;
