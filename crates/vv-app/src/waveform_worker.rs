//! Waveform generation on a dedicated thread, one at a time: decoding the
//! audio of a long file takes seconds.

use std::path::PathBuf;
use std::sync::mpsc;

use vv_core::StreamUse;

use crate::worker::Worker;

struct Job {
    path: PathBuf,
    content_hash: u64,
    audio_streams: usize,
    num_peaks: usize,
    /// Its streams are still to be compared.
    compare: bool,
}

pub struct WaveformWorker {
    worker: Worker<Job>,
    /// `(content_hash, stream_index)` of the waveforms ready on disk.
    ready_rx: mpsc::Receiver<(u64, usize)>,
    /// Per `content_hash`.
    uses_rx: mpsc::Receiver<(u64, Vec<StreamUse>)>,
}

impl WaveformWorker {
    pub fn spawn() -> Self {
        let (ready_tx, ready_rx) = mpsc::channel();
        let (uses_tx, uses_rx) = mpsc::channel();
        let worker = Worker::spawn(move |rx: mpsc::Receiver<Job>| {
            while let Ok(job) = rx.recv() {
                if job.compare {
                    match vv_media::stream_uses(&job.path, job.audio_streams) {
                        Ok(uses) => drop(uses_tx.send((job.content_hash, uses))),
                        Err(e) => eprintln!(
                            "[waveform_worker] audio of {} not compared: {e}",
                            job.path.display()
                        ),
                    }
                }
                for key in generate(&job) {
                    if ready_tx.send(key).is_err() {
                        return;
                    }
                }
            }
        });
        Self {
            worker,
            ready_rx,
            uses_rx,
        }
    }

    /// Waveforms completed since the last call.
    pub fn drain_ready(&self) -> Vec<(u64, usize)> {
        self.ready_rx.try_iter().collect()
    }

    /// What the streams compared since the last call are for.
    pub fn drain_uses(&self) -> Vec<(u64, Vec<StreamUse>)> {
        self.uses_rx.try_iter().collect()
    }

    /// Queues generation of the waveforms of all audio streams of `path`
    /// that are not already on disk — non-blocking, returns immediately.
    pub fn enqueue(
        &self,
        path: PathBuf,
        content_hash: u64,
        audio_streams: usize,
        num_peaks: usize,
        compare: bool,
    ) {
        self.worker.send(Job {
            path,
            content_hash,
            audio_streams,
            num_peaks,
            compare,
        });
    }
}

/// Generates the missing waveforms of `job` in one pass; returns the keys
/// of those ready on disk.
fn generate(job: &Job) -> Vec<(u64, usize)> {
    let (ready, missing): (Vec<usize>, Vec<usize>) = (0..job.audio_streams)
        .partition(|&i| vv_media::waveform::waveform_exists(job.content_hash, i));
    let mut ready: Vec<(u64, usize)> = ready.into_iter().map(|i| (job.content_hash, i)).collect();
    if missing.is_empty() {
        return ready;
    }
    match vv_media::generate_waveforms(&job.path, job.content_hash, &missing, job.num_peaks) {
        Ok(waveforms) => ready.extend(
            missing
                .iter()
                .zip(waveforms)
                .filter(|(_, w)| w.is_some())
                .map(|(&i, _)| (job.content_hash, i)),
        ),
        Err(e) => eprintln!(
            "[waveform_worker] generation failed for {}: {e}",
            job.path.display()
        ),
    }
    ready
}
