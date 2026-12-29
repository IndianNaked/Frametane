# Motion blur

A per-clip effect made by [Open-SVPFlow](https://github.com/Z1xus/open-svpflow)
(Apache-2.0): the frames between those recorded are interpolated, then blended
as a camera shutter would. It is set in the clip inspector (**Motion Blur**),
or with the `motion_blur` value of the MCP tool `set_clip_properties`.

## How it works

- A clip is blurred on its own, before any compositing. Frames past a trim, a
  split that is not contiguous, or a cut found inside the clip never get in:
  next to them the clip's own frames are played back and forth.
- The blended rate is the timeline's; duration, speed and audio do not change.
  The interpolated rate is rounded to a multiple of the timeline's.
- Four rates, each on its own: the footage's, the timeline's, the one it is
  interpolated to (**Target FPS**) and the export's. All the frames of the
  footage inside the exposure are used, however slow the timeline: 120 fps
  footage on a 60 fps timeline blends every one of them.
- The exposure is a share of a frame on screen. An export at another rate than
  the timeline's is therefore blurred for that rate: a 120 fps timeline exported
  at 60 gets twice the blur its preview shows. To see it first, change the frame
  rate of the timeline.
- Preview, single frames and export run the same code
  (`vv-session/src/motion_blur`) and give the same frames. The preview makes
  them ahead of the playhead in a thread of its own (`vv-app/src/blur_ahead.rs`)
  and keeps them in a cache, up to three quarters of the preview's cache budget.
  Playing into frames not ready, it stops for a moment under a **preparing**
  badge instead of showing them without blur. A preview resolution under 100%,
  or proxies, blur a smaller picture, under a **draft** badge.
- `SmoothFpsBlend` interpolates and blends in one pass on the GPU (OpenCL): the
  interpolated frames are never stored.

## What crosses the bus

It is **not zero-copy**. The library takes and gives frames in system memory:
each source frame is decoded, downloaded if the GPU decoded it, uploaded by the
library, and each blurred frame is downloaded and uploaded again to be
composited. AMD's OpenCL driver on Windows cannot share memory with Vulkan.
With the default settings the motion search runs on the CPU, the interpolation
and the blend on the GPU.

## Limits

- Windows only for now: elsewhere there is no setup of the library, though
  `FRAMETANE_SVPFLOW_DIR` can point to one. Without it a blurred clip is
  previewed sharp, under a badge that says so, and the export stops with an
  error.
- Tested on an AMD RX 9070 XT only. NVIDIA and Intel GPUs use the same OpenCL
  code, untested here.
- Without a usable GPU it runs on the CPU, many times slower: 7 fps instead of
  80 in the same 1080p60 export. `FRAMETANE_BLUR_DEVICE=cpu` forces it.
- A seek to a frame not in the cache decodes from the keyframe before it: with
  the keyframes 2-4 seconds apart of most recordings, 0.1-0.5 s in 1080p, up to
  about 0.8 s in 4K. Proxies shorten it.
- Memory: a blurred 1080p clip takes about 4 GB in all, a 4K one about 9 GB,
  and 2.4-4.9 GB of video memory. The decoders and the GPU buffers are let go
  after ten seconds with nothing to blur.
- Clips with different settings each need a stream; during an export up to four
  stay open, and more than that in turn at the same frames are slow.
- The very first use compiles the GPU kernels, for some seconds. The driver
  keeps them.
- 8 bits per channel: 10-bit footage is blurred in 8.
- Stills, titles and freeze frames are not blurred. The movement given by
  keyframes (position, scale) is not either: only that in the footage.
- The intensity is not keyframable.
