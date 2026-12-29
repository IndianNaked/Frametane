//! Safe binding to Open-SVPFlow's C API: frames of a source interpolated
//! along their motion and blended back down, in one GPU pass.
//!
//! The libraries are loaded at run time from the program's folder, so
//! Frametane starts without them and only motion blur is missing.

mod ffi;

use std::ffi::{CStr, CString};
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::sync::{Arc, OnceLock};

/// Overrides the folder the libraries are loaded from.
pub const DIR_ENV: &str = "FRAMETANE_SVPFLOW_DIR";

struct Library {
    api: ffi::Api,
    context: ffi::Handle,
}

// SAFETY: the context is only passed to calls the library allows from any thread.
unsafe impl Send for Library {}
unsafe impl Sync for Library {}

fn folder() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os(DIR_ENV) {
        return Some(dir.into());
    }
    let exe = std::env::current_exe().ok()?;
    let beside = exe.parent()?;
    let name = libloading::library_filename("open_svpflow");
    // Tests run from `deps`, examples from `examples`, below the binaries.
    beside
        .ancestors()
        .take(5)
        .find(|dir| dir.join(&name).is_file())
        .map(Path::to_path_buf)
}

fn library() -> Result<&'static Library, String> {
    static LIBRARY: OnceLock<Result<Library, String>> = OnceLock::new();
    LIBRARY
        .get_or_init(|| {
            let dir = folder().ok_or("Open-SVPFlow is not installed next to Frametane")?;
            let path = dir.join(libloading::library_filename("open_svpflow"));
            // SAFETY: Open-SVPFlow's own library, whose initializers do nothing.
            let api = unsafe {
                let library = libloading::Library::new(&path)
                    .map_err(|e| format!("{}: {e}", path.display()))?;
                ffi::Api::load(library).map_err(|e| e.to_string())?
            };
            let dir = CString::new(dir.to_string_lossy().as_bytes()).map_err(|e| e.to_string())?;
            // SAFETY: a valid string, for the length of the call.
            let context = unsafe { (api.create)(dir.as_ptr()) };
            if context.is_null() {
                return Err(last_error(&api));
            }
            Ok(Library { api, context })
        })
        .as_ref()
        .map_err(Clone::clone)
}

fn last_error(api: &ffi::Api) -> String {
    // SAFETY: a string of this thread, valid until its next failing call.
    unsafe { CStr::from_ptr((api.error)()) }
        .to_string_lossy()
        .into_owned()
}

/// Why motion blur is not available at all, if so.
pub fn check() -> Result<(), String> {
    library().map(|_| ())
}

/// Caps the library's threads; 0 uses all the cores.
pub fn set_threads(count: usize) {
    if let Ok(library) = library() {
        // SAFETY: no requirements.
        unsafe { (library.api.set_threads)(count as i32) };
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gpu {
    /// For `gpuid` in the options.
    pub index: i32,
    pub name: String,
    pub vendor_id: u32,
}

/// The GPUs the library can use, best first; empty: only the CPU.
pub fn gpus() -> &'static [Gpu] {
    static GPUS: OnceLock<Vec<Gpu>> = OnceLock::new();
    GPUS.get_or_init(|| {
        let Ok(library) = library() else {
            return Vec::new();
        };
        // SAFETY: a null `out` asks for the count.
        let count = unsafe { (library.api.gpu_info)(0, null_mut()) };
        (0..count)
            .filter_map(|rank| {
                // SAFETY: plain numbers and arrays, zero is a valid value.
                let mut info: ffi::GpuInfo = unsafe { std::mem::zeroed() };
                info.size = size_of::<ffi::GpuInfo>() as u32;
                // SAFETY: `info` is writable and says its size.
                let found = unsafe { (library.api.gpu_info)(rank, &raw mut info) } != 0;
                let usable = info.flags & ffi::GPU_USABLE == ffi::GPU_USABLE;
                (found && usable && info.index >= 0).then(|| Gpu {
                    index: info.index,
                    // SAFETY: the library ends the name with a zero.
                    name: unsafe { CStr::from_ptr(info.name.as_ptr()) }
                        .to_string_lossy()
                        .trim()
                        .to_owned(),
                    vendor_id: info.vendor_id,
                })
            })
            .collect()
    })
}

/// A frame its source could not give.
#[derive(Debug)]
pub struct Unread;

/// Where the library reads its input: called from its threads, one frame at a
/// time, mostly in order.
pub trait Source: Send + Sync + 'static {
    /// Writes frame `n` as planar 8-bit 4:2:0. An error fails the frames that
    /// need it.
    fn read(&self, n: i32, planes: &mut Planes<'_>) -> Result<(), Unread>;
}

/// A frame to fill in.
pub struct Planes<'a> {
    data: [*mut u8; 3],
    strides: [usize; 3],
    sizes: [(usize, usize); 3],
    _frame: std::marker::PhantomData<&'a mut [u8]>,
}

impl Planes<'_> {
    /// The rows of `plane`, without their padding.
    pub fn rows(&mut self, plane: usize) -> impl Iterator<Item = &mut [u8]> {
        let (data, stride, (width, height)) =
            (self.data[plane], self.strides[plane], self.sizes[plane]);
        // SAFETY: the library allocated `height` rows of `stride >= width`
        // bytes, not aliased for the length of the call; rows do not overlap.
        (0..height)
            .map(move |y| unsafe { std::slice::from_raw_parts_mut(data.add(y * stride), width) })
    }
}

/// The frames of a source, all with the same size and rate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shape {
    pub width: u32,
    pub height: u32,
    /// Frames per second, `num / den`.
    pub fps: (i64, i64),
    pub frames: i32,
}

impl Shape {
    fn planes(&self) -> [(usize, usize); 3] {
        let (w, h) = (self.width as usize, self.height as usize);
        [(w, h), (w / 2, h / 2), (w / 2, h / 2)]
    }
}

/// How a `Blend` is made: the library's own option strings.
#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    pub super_: String,
    pub analyse: String,
    pub smooth: String,
    /// Motion search on a half-size frame.
    pub half_analysis: bool,
    /// One per interpolated frame around the one shown, an odd number.
    pub weights: Vec<f64>,
    pub gamma: f64,
    /// Rate of the blended frames.
    pub fps: (i64, i64),
}

struct Cell<S> {
    source: S,
    sizes: [(usize, usize); 3],
}

unsafe extern "C" fn read<S: Source>(
    user: ffi::Handle,
    n: i32,
    planes: *const *mut u8,
    strides: *const isize,
) -> i32 {
    let read = std::panic::AssertUnwindSafe(|| {
        // SAFETY: `user` is the `Cell<S>` of `Blend::new`, alive until
        // `release`; the header gives both arrays three elements.
        let (cell, data, strides) = unsafe {
            (
                &*user.cast::<Cell<S>>(),
                *planes.cast::<[*mut u8; 3]>(),
                *strides.cast::<[isize; 3]>(),
            )
        };
        cell.source.read(
            n,
            &mut Planes {
                data,
                strides: strides.map(isize::unsigned_abs),
                sizes: cell.sizes,
                _frame: std::marker::PhantomData,
            },
        )
    });
    match std::panic::catch_unwind(read) {
        Ok(Ok(())) => 0,
        _ => 1,
    }
}

unsafe extern "C" fn release<S: Source>(user: ffi::Handle) {
    // SAFETY: the box `Blend::new` leaked, released once.
    drop(unsafe { Box::from_raw(user.cast::<Cell<S>>()) });
}

/// A source interpolated and blended: frames by index at `Options::fps`.
pub struct Blend {
    library: &'static Library,
    clip: ffi::Handle,
    shape: Shape,
}

// SAFETY: the library allows requests on a clip from any thread.
unsafe impl Send for Blend {}
unsafe impl Sync for Blend {}

impl Blend {
    pub fn new<S: Source>(shape: Shape, source: S, options: &Options) -> Result<Self, String> {
        let library = library()?;
        let api = &library.api;
        let text = |s: &str| CString::new(s).map_err(|e| e.to_string());
        let (super_, analyse, smooth) = (
            text(&options.super_)?,
            text(&options.analyse)?,
            text(&options.smooth)?,
        );
        let info = ffi::VideoInfo {
            format: ffi::YUV420P8,
            width: shape.width as i32,
            height: shape.height as i32,
            fps_num: shape.fps.0,
            fps_den: shape.fps.1,
            num_frames: shape.frames,
        };
        let cell: ffi::Handle = Box::into_raw(Box::new(Cell {
            source,
            sizes: shape.planes(),
        }))
        .cast();
        // SAFETY: `cell` lives until the library calls `release`, which it
        // does with the clip; without a clip it never does.
        let input = unsafe {
            (api.source)(
                library.context,
                &raw const info,
                read::<S>,
                Some(release::<S>),
                cell,
            )
        };
        if input.is_null() {
            let error = last_error(api);
            unsafe { release::<S>(cell) };
            return Err(error);
        }
        // SAFETY: valid strings and weights for the length of the call; the
        // new clip keeps what it needs of `input`.
        let clip = unsafe {
            (api.smooth_fps_blend)(
                library.context,
                input,
                super_.as_ptr(),
                analyse.as_ptr(),
                smooth.as_ptr(),
                i32::from(options.half_analysis),
                options.weights.as_ptr(),
                options.weights.len() as i32,
                options.fps.0,
                options.fps.1,
                options.gamma,
            )
        };
        let error = clip.is_null().then(|| last_error(api));
        // SAFETY: ours, not used again.
        unsafe { (api.clip_free)(input) };
        if let Some(error) = error {
            return Err(error);
        }
        let mut out = info;
        // SAFETY: a valid clip and a writable struct.
        unsafe { (api.clip_info)(clip, &raw mut out) };
        Ok(Self {
            library,
            clip,
            shape: Shape {
                width: out.width as u32,
                height: out.height as u32,
                fps: (out.fps_num, out.fps_den),
                frames: out.num_frames,
            },
        })
    }

    pub fn shape(&self) -> Shape {
        self.shape
    }

    /// The last frame `frame` may prepare ahead of being asked.
    pub fn set_end(&self, last: i32) {
        // SAFETY: a valid clip.
        unsafe { (self.library.api.clip_set_end)(self.clip, last) };
    }

    /// Frame `n`, blocking; the next ones, every `step`, are started
    /// meanwhile (0: none, dropping those already started).
    pub fn frame(&self, n: i32, step: i32) -> Result<Frame, String> {
        // SAFETY: a valid clip.
        let raw = unsafe { (self.library.api.get_frame_step)(self.clip, n, step) };
        if raw.is_null() {
            return Err(last_error(&self.library.api));
        }
        Ok(Frame {
            api: &self.library.api,
            raw,
            sizes: self.shape.planes(),
        })
    }
}

impl Drop for Blend {
    fn drop(&mut self) {
        // SAFETY: ours; frames handed out keep their own reference.
        unsafe { (self.library.api.clip_free)(self.clip) };
    }
}

pub struct Frame {
    api: &'static ffi::Api,
    raw: ffi::Handle,
    sizes: [(usize, usize); 3],
}

// SAFETY: a finished frame is immutable.
unsafe impl Send for Frame {}
unsafe impl Sync for Frame {}

impl Frame {
    /// `plane` without the padding of its rows, in place of what is in `out`.
    pub fn copy_plane(&self, plane: usize, out: &mut Vec<u8>) {
        let (width, height) = self.sizes[plane];
        // SAFETY: the library allocated `height` rows of `stride` bytes.
        let (data, stride) = unsafe {
            (
                (self.api.frame_data)(self.raw, plane as i32),
                (self.api.frame_stride)(self.raw, plane as i32) as usize,
            )
        };
        out.clear();
        out.reserve_exact(width * height);
        for y in 0..height {
            out.extend_from_slice(unsafe {
                std::slice::from_raw_parts(data.add(y * stride), width)
            });
        }
    }
}

impl Drop for Frame {
    fn drop(&mut self) {
        // SAFETY: ours, once.
        unsafe { (self.api.frame_free)(self.raw) };
    }
}

/// Sources are often shared with whoever feeds them.
impl<S: Source> Source for Arc<S> {
    fn read(&self, n: i32, planes: &mut Planes<'_>) -> Result<(), Unread> {
        (**self).read(n, planes)
    }
}
