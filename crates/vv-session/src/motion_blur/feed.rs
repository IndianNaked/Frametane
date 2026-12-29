//! The decoded frames a blur is made from: a decoder of its own, and the last
//! frames it gave.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use vv_core::FrameIdx;
use vv_media::{Chroma, Decoder, FrameYuv420, HwDevice};
use vv_svpflow::{Planes, Unread};

use super::cuts::Signature;

/// Decoded frames a feed keeps, at most.
const MAX_BYTES: usize = 256 << 20;
/// But never fewer frames than these.
const MIN_FRAMES: usize = 32;
/// A frame this far ahead is reached decoding, not seeking.
const DECODE_AHEAD: FrameIdx = 60;
/// Frames decoded before they are asked for, playing on.
const READ_AHEAD: FrameIdx = 12;
/// Frames converted before the one a seek is for: those just before are often
/// asked for next.
const LEAD: FrameIdx = 30;
/// Frames around a cut are let go once the decoder is this far from them.
const CUT_KEPT: FrameIdx = 180;
/// How often a wait looks at the cancellation flag, which wakes no one.
const CANCEL_POLL: Duration = Duration::from_millis(4);

/// Where and how to decode a media.
#[derive(Clone)]
pub struct BlurSource {
    pub path: PathBuf,
    pub hw: Vec<HwDevice>,
    pub hw_priority: vv_media::HwPriority,
    /// Frames scaled down to fit it: a draft.
    pub max_size: Option<(u32, u32)>,
}

impl PartialEq for BlurSource {
    fn eq(&self, other: &Self) -> bool {
        self.path == other.path && self.max_size == other.max_size
    }
}

/// The signatures of a media's frames, shared by its feeds.
pub(super) type Signatures = Arc<Mutex<HashMap<FrameIdx, Signature>>>;

/// A decoder on its own thread, so that frames are decoded while those before
/// are blurred.
pub(super) struct Feed {
    shared: Arc<Shared>,
    cancel: Arc<AtomicBool>,
    signatures: Signatures,
    thread: Option<JoinHandle<()>>,
}

/// To hand the decoder to its thread.
struct AnyThread(Decoder);

// SAFETY: FFmpeg's contexts are bound to no thread; this one is used only by
// the thread it is moved to.
unsafe impl Send for AnyThread {}

struct Shared {
    state: Mutex<State>,
    /// A frame came out, or the state changed for those waiting for one.
    decoded: Condvar,
    /// There is something to decode.
    asked: Condvar,
}

#[derive(Default)]
struct State {
    /// What the decoder gives next.
    next: FrameIdx,
    /// The last frame it gave since the last seek.
    given: Option<FrameIdx>,
    /// The first frame, where the picture starts after the media does.
    start: FrameIdx,
    /// First index past the last frame, once seen.
    end: Option<FrameIdx>,
    /// The last seek found nothing where it was for: the end is close.
    near_end: bool,
    frames: BTreeMap<FrameIdx, Arc<FrameYuv420>>,
    /// Those around the last cuts, needed again long after they were decoded.
    around_cuts: BTreeMap<FrameIdx, Arc<FrameYuv420>>,
    /// How many of them on each side of a cut.
    margin: FrameIdx,
    last_cut: Option<FrameIdx>,
    /// Frames being waited for, with how many wait.
    waiting: BTreeMap<FrameIdx, usize>,
    /// The latest frame asked for.
    reached: FrameIdx,
    failed: bool,
    stop: bool,
    /// Frames let go, their memory good for new ones.
    evicted: Vec<Arc<FrameYuv420>>,
    device: Option<HwDevice>,
}

impl State {
    fn leave(&mut self, index: FrameIdx) {
        if let Some(count) = self.waiting.get_mut(&index) {
            *count -= 1;
            if *count == 0 {
                self.waiting.remove(&index);
            }
        }
    }

    fn find(&self, index: FrameIdx) -> Option<&Arc<FrameYuv420>> {
        self.frames
            .get(&index)
            .or_else(|| self.around_cuts.get(&index))
    }

    /// After `keep` of `index`: `cut` is the one just found, if any.
    fn keep_around_cuts(&mut self, index: FrameIdx, cut: Option<FrameIdx>) {
        self.around_cuts
            .retain(|at, _| (at - index).abs() <= CUT_KEPT);
        if let Some(cut) = cut {
            let before = self.frames.range(cut - self.margin..=index);
            self.around_cuts
                .extend(before.map(|(at, frame)| (*at, frame.clone())));
            self.last_cut = Some(cut);
        } else if let Some(frame) = self.frames.get(&index)
            && let Some(cut) = self.last_cut
            && (cut..cut + self.margin).contains(&index)
        {
            self.around_cuts.insert(index, frame.clone());
        }
    }

    fn is_past_end(&self, index: FrameIdx) -> bool {
        self.end.is_some_and(|end| index >= end)
    }

    /// The frame to decode towards, if any.
    fn aim(&self) -> Option<FrameIdx> {
        // Those waiting may not have woken yet for a frame that is there.
        let missing = |index: &FrameIdx| {
            *index >= self.start && !self.is_past_end(*index) && self.find(*index).is_none()
        };
        let waited = self.waiting.keys().copied().filter(missing);
        if let Some(index) = waited.min_by_key(|&index| {
            // What the decoder is about to give, before going back.
            (index < self.next, index)
        }) {
            return Some(index);
        }
        let ahead = self.next <= self.reached + READ_AHEAD && self.next >= self.reached - 1;
        (ahead && !self.is_past_end(self.next)).then_some(self.next)
    }

    fn capacity(&self) -> FrameIdx {
        let bytes = self
            .frames
            .values()
            .next()
            .map_or(1, |f| f.byte_len().max(1));
        (MAX_BYTES / bytes).max(MIN_FRAMES) as FrameIdx
    }

    fn keep(&mut self, index: FrameIdx, frame: Arc<FrameYuv420>) {
        self.frames.insert(index, frame);
        while self.frames.len() as FrameIdx > self.capacity() {
            let (first, last) = (
                *self.frames.first_key_value().expect("not empty").0,
                *self.frames.last_key_value().expect("not empty").0,
            );
            // The farthest from the frame just decoded.
            let farthest = if index - first >= last - index {
                self.frames.pop_first()
            } else {
                self.frames.pop_last()
            };
            self.evicted.extend(farthest.map(|(_, frame)| frame));
        }
    }
}

/// The decoder of `source`, giving even sizes: the planes are 4:2:0.
fn open(source: &BlurSource, hw: &[HwDevice]) -> Result<Decoder, String> {
    let mut decoder =
        Decoder::open_with(&source.path, hw, source.hw_priority).map_err(|e| e.to_string())?;
    let native = (decoder.width(), decoder.height());
    let even = (native.0 & !1, native.1 & !1);
    decoder.set_max_size(
        source
            .max_size
            .map(|(w, h)| (w.min(even.0), h.min(even.1)))
            .or((even != native).then_some(even)),
    );
    Ok(decoder)
}

/// `open` on the GPU if it is quick enough at it: the frames are needed in
/// system memory, and downloading them can cost more than it saves. Only a
/// trial tells, one for each media.
fn open_fastest(source: &BlurSource) -> Result<Decoder, String> {
    const WARM_UP: usize = 4;
    const TRIAL: usize = 16;
    /// How much slower the GPU may be: the CPU has the motion to look for.
    const WORTH: u32 = 2;
    static ON_GPU: LazyLock<Mutex<HashMap<PathBuf, bool>>> = LazyLock::new(Mutex::default);
    let hw: Vec<HwDevice> = match source.hw.as_slice() {
        [] => return open(source, &[]),
        _ if cfg!(windows) => vec![HwDevice::D3d11],
        // Frames on the compositor's device would take turns with it.
        hw => hw
            .iter()
            .filter(|d| !matches!(d, HwDevice::VulkanShared(_)))
            .cloned()
            .collect(),
    };
    let known = ON_GPU.lock().unwrap().get(&source.path).copied();
    if let Some(on_gpu) = known {
        return open(source, if on_gpu { &hw } else { &[] });
    }
    let trial = |hw: &[HwDevice]| -> Option<(Duration, bool)> {
        let mut decoder = open(source, hw).ok()?;
        for _ in 0..WARM_UP {
            decoder.next_frame().ok()??;
        }
        let start = Instant::now();
        for _ in 0..TRIAL {
            decoder.next_frame().ok()??;
        }
        Some((start.elapsed(), decoder.hw_device().is_some()))
    };
    // One after the other: together they would slow each other down.
    let on_gpu = match trial(&hw) {
        Some((gpu, true)) => trial(&[]).is_none_or(|(cpu, _)| gpu < cpu * WORTH),
        _ => false,
    };
    ON_GPU.lock().unwrap().insert(source.path.clone(), on_gpu);
    open(source, if on_gpu { &hw } else { &[] })
}

fn seek(decoder: &mut Decoder, index: FrameIdx, first: FrameIdx) -> Option<()> {
    let secs = index as f64 / decoder.fps().as_f64().max(1e-9);
    decoder.seek_to_time(secs).ok()?;
    decoder.skip_before(first);
    Some(())
}

/// The thread of a `Feed`.
fn decode(shared: &Shared, mut decoder: Decoder, signatures: &Signatures) {
    let lock = || shared.state.lock().unwrap();
    let mut state = lock();
    loop {
        if state.stop {
            return;
        }
        let Some(aim) = state.aim().filter(|_| !state.failed) else {
            state = shared.asked.wait(state).unwrap();
            continue;
        };
        let far = aim > state.next.saturating_add(DECODE_AHEAD) && !state.near_end;
        let seeks = aim < state.next || far;
        // Going back a little is an edge, played backwards past it: on the way
        // there will be many more such steps, each from the keyframe before.
        let backwards = (aim..aim.saturating_add(DECODE_AHEAD)).contains(&state.next);
        let lead = match backwards {
            true => (state.capacity() * 3 / 4).clamp(LEAD, DECODE_AHEAD - 1),
            false => LEAD,
        };
        if seeks {
            // Until a frame comes out, where the decoder is stays unknown.
            (state.next, state.given) = (FrameIdx::MAX, None);
        }
        let evicted = std::mem::take(&mut state.evicted);
        drop(state);
        for frame in evicted {
            decoder.recycle(frame);
        }
        let mut from = if backwards { (aim - lead).max(0) } else { aim };
        let mut near_end = false;
        let step = loop {
            if seeks && seek(&mut decoder, from, from.min(aim - lead)).is_none() {
                break Err(());
            }
            match decoder.next_frame() {
                Err(_) => break Err(()),
                // The media ends before the length its container says.
                Ok(None) if seeks && from > 0 => {
                    from = (from - DECODE_AHEAD).max(0);
                    near_end = true;
                }
                Ok(step) => break Ok(step),
            }
        };
        let mut cut = None;
        if let Ok(Some((at, frame))) = &step {
            sign(signatures, *at, frame);
            cut = Some(at - 1).filter(|&n| is_cut_at(signatures, n));
        }
        state = lock();
        if seeks {
            state.near_end = near_end;
        }
        state.device = decoder.hw_device().cloned();
        match step {
            Ok(Some((at, frame))) => {
                if state.given.is_none() && at > aim {
                    state.start = at;
                }
                state.keep(at, frame);
                state.keep_around_cuts(at, cut);
                (state.next, state.given) = (at + 1, Some(at));
            }
            Ok(None) => match state.given {
                Some(last) => {
                    state.end = Some(last + 1);
                    state.next = FrameIdx::MAX;
                }
                None => state.failed = true,
            },
            Err(()) => state.failed = true,
        }
        shared.decoded.notify_all();
    }
}

/// Whether the media cuts between `n - 1` and `n`, as far as it is known.
fn is_cut_at(signatures: &Signatures, n: FrameIdx) -> bool {
    let known = signatures.lock().unwrap();
    super::cuts::is_cut([n - 2, n - 1, n, n + 1].map(|i| known.get(&i).copied()))
}

fn sign(signatures: &Signatures, index: FrameIdx, frame: &FrameYuv420) {
    if signatures.lock().unwrap().contains_key(&index) {
        return;
    }
    let new = Signature::of(&frame.y, frame.width as usize, frame.height as usize);
    signatures.lock().unwrap().insert(index, new);
}

impl Feed {
    /// `margin`: how many frames on each side of a cut are kept for longer.
    pub(super) fn open(
        source: &BlurSource,
        cancel: Arc<AtomicBool>,
        signatures: Signatures,
        margin: FrameIdx,
    ) -> Result<Self, String> {
        let decoder = AnyThread(open_fastest(source)?);
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                margin,
                ..State::default()
            }),
            decoded: Condvar::new(),
            asked: Condvar::new(),
        });
        let (theirs, signed) = (shared.clone(), signatures.clone());
        let thread = std::thread::Builder::new()
            .name("motion blur decoder".into())
            .spawn(move || {
                let decoder = decoder;
                decode(&theirs, decoder.0, &signed);
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            shared,
            cancel,
            signatures,
            thread: Some(thread),
        })
    }

    pub(super) fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.shared.state.lock().unwrap()
    }

    pub(super) fn device(&self) -> Option<HwDevice> {
        self.state().device.clone()
    }

    /// Frame `index`, or the last one past the end. `None` if it was
    /// cancelled, or the media does not decode.
    pub(super) fn get(&self, index: FrameIdx) -> Option<Arc<FrameYuv420>> {
        let mut state = self.state();
        let mut index = index.max(0);
        let mut waiting = None;
        let frame = loop {
            if let Some(end) = state.end {
                index = index.min((end - 1).max(0));
            }
            index = index.max(state.start);
            if let Some(frame) = state.find(index) {
                break Some(frame.clone());
            }
            if state.failed || self.cancelled() {
                break None;
            }
            if waiting != Some(index) {
                if let Some(old) = waiting.replace(index) {
                    state.leave(old);
                }
                *state.waiting.entry(index).or_default() += 1;
                self.shared.asked.notify_one();
            }
            state = self
                .shared
                .decoded
                .wait_timeout(state, CANCEL_POLL)
                .unwrap()
                .0;
        };
        if let Some(index) = waiting {
            state.leave(index);
        }
        state.reached = index;
        self.shared.asked.notify_one();
        frame
    }

    fn signature(&self, index: FrameIdx) -> Option<Signature> {
        if index < 0 {
            return None;
        }
        let known = |feed: &Self| feed.signatures.lock().unwrap().get(&index).copied();
        known(self).or_else(|| {
            self.get(index)?;
            known(self)
        })
    }

    /// The stretch of `bounds` around `shown` without a cut, looking no
    /// farther than `reach`.
    pub(super) fn scene(
        &self,
        shown: FrameIdx,
        reach: FrameIdx,
        (start, end): (FrameIdx, FrameIdx),
    ) -> (FrameIdx, FrameIdx) {
        // A cut "at" `n` is between `n - 1` and `n`.
        let cut_at =
            |n: FrameIdx| super::cuts::is_cut([n - 2, n - 1, n, n + 1].map(|i| self.signature(i)));
        let from = (shown - reach).max(start);
        let to = (shown + reach).min(end - 1);
        (
            (from + 1..=shown)
                .rev()
                .find(|&n| cut_at(n))
                .unwrap_or(start),
            (shown + 1..=to).find(|&n| cut_at(n)).unwrap_or(end),
        )
    }

    /// Frame `index` if it is decoded already.
    pub(super) fn peek(&self, index: FrameIdx) -> Option<Arc<FrameYuv420>> {
        self.state().find(index).cloned()
    }

    pub(super) fn write(&self, index: FrameIdx, planes: &mut Planes<'_>) -> Result<(), Unread> {
        copy(&*self.get(index).ok_or(Unread)?, planes);
        Ok(())
    }
}

pub(super) fn copy(frame: &FrameYuv420, planes: &mut Planes<'_>) {
    for (row, from) in planes.rows(0).zip(frame.y.chunks(frame.width as usize)) {
        row.copy_from_slice(from);
    }
    let width = frame.chroma_width as usize;
    match &frame.chroma {
        Chroma::Planar { u, v } => {
            for (plane, data) in [(1, u), (2, v)] {
                for (row, from) in planes.rows(plane).zip(data.chunks(width)) {
                    row.copy_from_slice(from);
                }
            }
        }
        Chroma::Interleaved(uv) => {
            for (plane, offset) in [(1, 0), (2, 1)] {
                for (row, from) in planes.rows(plane).zip(uv.chunks(width * 2)) {
                    for (to, pair) in row.iter_mut().zip(from.as_chunks::<2>().0) {
                        *to = pair[offset];
                    }
                }
            }
        }
    }
}

impl Drop for Feed {
    fn drop(&mut self) {
        self.state().stop = true;
        self.shared.asked.notify_one();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Frame `n` of a clip that has only those of `bounds`, played back and forth
/// past them: the blur at an edge is as long as elsewhere, and made of the
/// clip's own frames.
pub(super) fn mirrored(n: FrameIdx, (start, end): (FrameIdx, FrameIdx)) -> FrameIdx {
    let len = end - start;
    if len <= 1 {
        return start;
    }
    let at = (n - start).rem_euclid(2 * (len - 1));
    start + at.min(2 * (len - 1) - at)
}

#[cfg(test)]
#[path = "../tests/motion_blur/feed.rs"]
mod tests;
