//! Blending the frames of the source as they are, on the CPU: with no motion
//! to search there is nothing worth sending to the GPU.

use std::sync::Arc;

use vv_core::{FrameIdx, MotionBlur, Rational};
use vv_media::{Chroma, FrameYuv420};

/// Steps per source frame the exposure is sampled at.
const STEPS: f64 = 16.0;

/// The source frames exposed at `frame` (timeline frames from source frame
/// 0), each with its share: a frame the shutter covers in part counts in part.
pub(super) fn exposure(
    settings: &MotionBlur,
    rate: Rational,
    frame: FrameIdx,
) -> Vec<(FrameIdx, f64)> {
    let per_frame = 1.0 / rate.as_f64().max(1e-9);
    let center = frame as f64 * per_frame;
    let weights = settings.weights(per_frame * STEPS);
    let middle = (weights.len() / 2) as f64;
    let mut shares: Vec<(FrameIdx, f64)> = Vec::new();
    for (i, weight) in weights.into_iter().enumerate() {
        let at = (center + (i as f64 - middle) / STEPS).round() as FrameIdx;
        match shares.last_mut() {
            Some((last, share)) if *last == at => *share += weight,
            _ => shares.push((at, weight)),
        }
    }
    shares
}

/// `frames`, all of the same size, by their shares (which sum to 1).
pub(super) fn blend(frames: &[(Arc<FrameYuv420>, f64)], gamma: f32) -> FrameYuv420 {
    let first = &frames[0].0;
    let luma: Vec<(&[u8], f32)> = frames
        .iter()
        .map(|(f, share)| (&f.y[..], *share as f32))
        .collect();
    let chroma = |pick: fn(&Chroma) -> Option<&Vec<u8>>| -> Option<Vec<u8>> {
        let planes: Option<Vec<(&[u8], f32)>> = frames
            .iter()
            .map(|(f, share)| Some((&pick(&f.chroma)?[..], *share as f32)))
            .collect();
        Some(blend_plane(&planes?, 1.0))
    };
    let interleaved = chroma(|c| match c {
        Chroma::Interleaved(uv) => Some(uv),
        Chroma::Planar { .. } => None,
    });
    let planar = || {
        let u = chroma(|c| match c {
            Chroma::Planar { u, .. } => Some(u),
            Chroma::Interleaved(_) => None,
        })?;
        let v = chroma(|c| match c {
            Chroma::Planar { v, .. } => Some(v),
            Chroma::Interleaved(_) => None,
        })?;
        Some(Chroma::Planar { u, v })
    };
    FrameYuv420 {
        width: first.width,
        height: first.height,
        y: blend_plane(&luma, gamma),
        chroma: interleaved
            .map(Chroma::Interleaved)
            .or_else(planar)
            // A decoder that changed layout midway: rather its color than none.
            .unwrap_or_else(|| first.chroma.clone()),
        chroma_width: first.chroma_width,
        chroma_height: first.chroma_height,
        matrix: first.matrix,
        full_range: first.full_range,
        alpha: None,
    }
}

fn blend_plane(planes: &[(&[u8], f32)], gamma: f32) -> Vec<u8> {
    let len = planes[0].0.len();
    let mut out = vec![0; len];
    let threads = std::thread::available_parallelism()
        .map_or(4, usize::from)
        .min(8);
    let chunk = len.div_ceil(threads).max(1 << 16);
    let curve: Vec<f32> = (0..256)
        .map(|v| (v as f32 / 255.0).powf(gamma) * 255.0)
        .collect();
    std::thread::scope(|scope| {
        for (i, out) in out.chunks_mut(chunk).enumerate() {
            let curve = &curve;
            scope.spawn(move || {
                let mut sums = [0f32; 4096];
                for (j, out) in out.chunks_mut(sums.len()).enumerate() {
                    let at = i * chunk + j * sums.len();
                    let sums = &mut sums[..out.len()];
                    sums.fill(0.0);
                    for (plane, share) in planes {
                        let Some(from) = plane.get(at..at + out.len()) else {
                            continue;
                        };
                        if gamma == 1.0 {
                            for (sum, &v) in sums.iter_mut().zip(from) {
                                *sum += f32::from(v) * share;
                            }
                        } else {
                            for (sum, &v) in sums.iter_mut().zip(from) {
                                *sum += curve[usize::from(v)] * share;
                            }
                        }
                    }
                    for (out, &sum) in out.iter_mut().zip(sums.iter()) {
                        let v = if gamma == 1.0 {
                            sum
                        } else {
                            (sum / 255.0).powf(1.0 / gamma) * 255.0
                        };
                        *out = (v + 0.5) as u8;
                    }
                }
            });
        }
    });
    out
}

#[cfg(test)]
#[path = "../tests/motion_blur/blend.rs"]
mod tests;
