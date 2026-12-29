//! The part of `open_svpflow.h` in use.

use std::ffi::{c_char, c_int, c_void};

#[repr(C)]
#[derive(Clone, Copy)]
pub struct VideoInfo {
    pub format: i32,
    pub width: i32,
    pub height: i32,
    pub fps_num: i64,
    pub fps_den: i64,
    pub num_frames: i32,
}

/// `OSVP_YUV420P8`.
pub const YUV420P8: i32 = 0;

pub const GPU_USABLE: u32 = 0b111;

#[repr(C)]
pub struct GpuInfo {
    pub size: u32,
    pub index: i32,
    pub vendor_id: u32,
    pub compute_units: u32,
    pub unified_memory: i32,
    pub flags: u32,
    pub name: [c_char; 256],
    pub driver: [c_char; 128],
    pub uuid: [u8; 16],
    pub pci: [u32; 4],
}

pub type Handle = *mut c_void;
pub type Read = unsafe extern "C" fn(Handle, i32, *const *mut u8, *const isize) -> i32;
pub type Release = unsafe extern "C" fn(Handle);

macro_rules! api {
    ($($name:ident = $symbol:literal: fn($($arg:ty),*) $(-> $ret:ty)?;)+) => {
        /// The functions, resolved once; the library is never unloaded.
        pub struct Api {
            $(pub $name: unsafe extern "C" fn($($arg),*) $(-> $ret)?,)+
            _library: libloading::Library,
        }

        impl Api {
            /// # Safety
            /// `library` must be Open-SVPFlow's C API.
            pub unsafe fn load(library: libloading::Library) -> Result<Self, libloading::Error> {
                Ok(Self {
                    $($name: unsafe { *library.get($symbol)? },)+
                    _library: library,
                })
            }
        }
    };
}

api! {
    error = b"osvp_error\0": fn() -> *const c_char;
    set_threads = b"osvp_set_threads\0": fn(c_int);
    gpu_info = b"osvp_gpu_info\0": fn(i32, *mut GpuInfo) -> i32;
    create = b"osvp_create\0": fn(*const c_char) -> Handle;
    source = b"osvp_source\0": fn(Handle, *const VideoInfo, Read, Option<Release>, Handle) -> Handle;
    smooth_fps_blend = b"osvp_smooth_fps_blend\0": fn(
        Handle, Handle, *const c_char, *const c_char, *const c_char, i32,
        *const f64, i32, i64, i64, f64
    ) -> Handle;
    clip_info = b"osvp_clip_info\0": fn(Handle, *mut VideoInfo);
    clip_free = b"osvp_clip_free\0": fn(Handle);
    clip_set_end = b"osvp_clip_set_end\0": fn(Handle, i32);
    get_frame_step = b"osvp_get_frame_step\0": fn(Handle, i32, i32) -> Handle;
    frame_data = b"osvp_frame_data\0": fn(Handle, i32) -> *const u8;
    frame_stride = b"osvp_frame_stride\0": fn(Handle, i32) -> isize;
    frame_free = b"osvp_frame_free\0": fn(Handle);
}
