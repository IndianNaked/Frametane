//! What each audio stream of a file is for. Screen recorders write the full
//! mix first and its parts after it: all of them together play everything twice.

use std::collections::VecDeque;
use std::ops::ControlFlow;
use std::path::Path;

use vv_core::{StreamKind, StreamUse};

/// Enough to tell voices and games apart, and cheap to compare.
const RATE: u32 = 8000;
const BLOCK: usize = RATE as usize / 2;
/// Mean square below which a block is silent: -80 dB.
const SILENCE: f64 = 1e-8;
/// Difference allowed to lossy encoding, as a share of the block's energy.
const CODING_NOISE: f64 = 0.05;
/// Difference nobody hears, whatever the block's energy: -60 dB.
const INAUDIBLE: f64 = 1e-6;
/// Blocks that may differ more: the start and the end of a cut.
const STRAY_BLOCKS: f64 = 0.01;
const MAX_STREAMS: usize = 10;

/// Products of every pair of streams over one block.
type Gram = Vec<f64>;

struct Blocks {
    streams: usize,
    grams: Vec<Gram>,
}

/// The use of each of the `streams` audio streams of `path`; empty with less
/// than two, which leave nothing to choose.
pub fn stream_uses(path: &Path, streams: usize) -> Result<Vec<StreamUse>, crate::MediaError> {
    if !(2..=MAX_STREAMS).contains(&streams) {
        return Ok(Vec::new());
    }
    let mut pending = vec![VecDeque::new(); streams];
    let mut blocks = Blocks {
        streams,
        grams: Vec::new(),
    };
    let indices: Vec<usize> = (0..streams).collect();
    crate::decode_audio_streams_streaming(path, &indices, Some(RATE), |i, channels, chunk| {
        let channels = usize::from(channels.max(1));
        pending[i].extend(
            chunk
                .chunks_exact(channels)
                .map(|frame| frame.iter().sum::<f32>() / channels as f32),
        );
        while pending.iter().all(|p| p.len() >= BLOCK) {
            blocks.push(&mut pending);
        }
        ControlFlow::Continue(())
    })?;
    while pending.iter().any(|p| !p.is_empty()) {
        for p in &mut pending {
            p.resize(p.len().max(BLOCK), 0.0);
        }
        blocks.push(&mut pending);
    }
    Ok(blocks.uses())
}

impl Blocks {
    fn push(&mut self, pending: &mut [VecDeque<f32>]) {
        let samples: Vec<Vec<f32>> = pending
            .iter_mut()
            .map(|p| p.drain(..BLOCK).collect())
            .collect();
        let mut gram = vec![0.0; self.streams * self.streams];
        for i in 0..self.streams {
            for j in i..self.streams {
                let sum: f64 = samples[i]
                    .iter()
                    .zip(&samples[j])
                    .map(|(a, b)| f64::from(a * b))
                    .sum();
                gram[i * self.streams + j] = sum / BLOCK as f64;
                gram[j * self.streams + i] = sum / BLOCK as f64;
            }
        }
        self.grams.push(gram);
    }

    fn total(&self, i: usize, j: usize) -> f64 {
        self.grams.iter().map(|g| g[i * self.streams + j]).sum()
    }

    /// Mean square per block of `stream` minus the sum of `parts`.
    fn residuals(&self, stream: usize, parts: &[usize]) -> impl Iterator<Item = f64> {
        let n = self.streams;
        self.grams.iter().map(move |g| {
            let crossed: f64 = parts.iter().map(|&p| g[stream * n + p]).sum();
            let summed: f64 = parts
                .iter()
                .flat_map(|&a| parts.iter().map(move |&b| g[a * n + b]))
                .sum();
            g[stream * n + stream] - 2.0 * crossed + summed
        })
    }

    fn is_sum_of(&self, stream: usize, parts: &[usize]) -> bool {
        let n = self.streams;
        let stray = self
            .residuals(stream, parts)
            .zip(&self.grams)
            .filter(|(left, g)| *left > CODING_NOISE * g[stream * n + stream] + INAUDIBLE)
            .count();
        stray as f64 <= (self.grams.len() as f64 * STRAY_BLOCKS).max(1.0)
    }

    /// The same sound at any volume, as a microphone recorded twice.
    fn same_sound(&self, a: usize, b: usize) -> bool {
        let product = self.total(a, b);
        product > 0.0 && product * product > 0.9 * self.total(a, a) * self.total(b, b)
    }

    fn uses(&self) -> Vec<StreamUse> {
        let n = self.streams;
        let mut kinds = vec![StreamKind::Own; n];
        for (i, kind) in kinds.iter_mut().enumerate() {
            if self.grams.iter().all(|g| g[i * n + i] < SILENCE) {
                *kind = StreamKind::Silent;
            }
        }
        let live: Vec<usize> = (1..n).filter(|&i| kinds[i] == StreamKind::Own).collect();
        // The parts leaving the least behind, if the first stream is their sum.
        let parts = (1..1usize << live.len())
            .map(|set| -> Vec<usize> {
                (0..live.len())
                    .filter(|bit| set & (1 << bit) != 0)
                    .map(|bit| live[bit])
                    .collect()
            })
            .min_by(|a, b| {
                let left = |parts: &[usize]| self.residuals(0, parts).sum::<f64>();
                left(a).total_cmp(&left(b))
            })
            .filter(|parts| kinds[0] == StreamKind::Own && self.is_sum_of(0, parts));
        if let Some(parts) = parts {
            kinds[0] = StreamKind::Mix;
            for &i in live.iter().filter(|i| !parts.contains(i)) {
                if parts.iter().any(|&p| self.same_sound(i, p)) {
                    kinds[i] = StreamKind::Repeat;
                }
            }
        } else {
            for i in 1..n {
                let repeats = |&j: &usize| kinds[j] == StreamKind::Own && self.is_sum_of(i, &[j]);
                if kinds[i] == StreamKind::Own && (0..i).any(|j| repeats(&j)) {
                    kinds[i] = StreamKind::Repeat;
                }
            }
        }
        let all_silent = kinds.iter().all(|&k| k == StreamKind::Silent);
        kinds
            .into_iter()
            .enumerate()
            .map(|(i, kind)| StreamUse {
                kind,
                used: kind == StreamKind::Own || (all_silent && i == 0),
            })
            .collect()
    }
}

#[cfg(test)]
#[path = "tests/streams.rs"]
mod tests;
