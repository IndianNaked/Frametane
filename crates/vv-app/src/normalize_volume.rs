//! "Normalize volume": measures clips in the background and sets their gain,
//! with a window for the wait and for what could not be done.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use super::*;
use crate::timeline_ui::ClipKey;
use vv_core::{AudioEffect, AudioEffectKind, Limiter};
use vv_session::audio_render::LevelCache;
use vv_session::normalize::{Normalization, TARGET_LUFS, normalize_clips};

pub(crate) enum NormalizeVolume {
    Measuring(Job),
    /// Something the user should know once it is over.
    Message(String),
}

pub(crate) struct Job {
    timeline: TimelineId,
    epoch: u64,
    rx: mpsc::Receiver<Result<Normalization, String>>,
    cancel: Arc<AtomicBool>,
    /// Fraction done, as bits.
    progress: Arc<AtomicU32>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

fn message(result: &Normalization, limiter_added: bool) -> Option<String> {
    let mut lines = Vec::new();
    if limiter_added {
        lines.push(t!("normalize.limiter_added"));
    }
    if let Some((low, high)) = result.held_back_lufs {
        let (low, high) = (format!("{low:.1}"), format!("{high:.1}"));
        let lufs = if low == high {
            low
        } else {
            format!("{low} / {high}")
        };
        lines.push(t!(
            "normalize.held_back",
            count = result.held_back,
            lufs = lufs,
            target = format!("{TARGET_LUFS:.0}")
        ));
    }
    if result.silent > 0 {
        lines.push(t!("normalize.silent", count = result.silent));
    }
    (!lines.is_empty()).then(|| lines.join("\n\n"))
}

impl VenturiApp {
    /// Normalizes the audio clips of `picked`, or with none the audio linked
    /// to its video clips.
    pub(crate) fn normalize_volume(&mut self, ctx: &egui::Context, picked: &[ClipKey]) {
        let Some(timeline_id) = self.timeline_id else {
            return;
        };
        let project = &self.session.project;
        let timeline = &project.timelines[timeline_id];
        let mut clips: Vec<ClipKey> = picked
            .iter()
            .copied()
            .filter(|&(track, _)| {
                timeline
                    .tracks
                    .get(track)
                    .is_some_and(|t| t.kind == TrackKind::Audio)
            })
            .collect();
        if clips.is_empty() {
            clips = vv_session::silence::audio_targets(project, timeline_id, picked);
        }
        clips.retain(|&(track, _)| !timeline.tracks[track].locked);
        if clips.is_empty() {
            return;
        }
        let project = project.clone();
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(AtomicU32::new(0));
        let (stop, done, ctx) = (cancel.clone(), progress.clone(), ctx.clone());
        std::thread::spawn(move || {
            let mut levels = LevelCache::on_disk();
            levels.cancel = Some(stop);
            let result = normalize_clips(&project, timeline_id, &clips, &mut levels, |fraction| {
                done.store(fraction.to_bits(), Ordering::Relaxed)
            });
            let _ = tx.send(result.map_err(|e| e.to_string()));
            ctx.request_repaint();
        });
        self.normalize_volume = Some(NormalizeVolume::Measuring(Job {
            timeline: timeline_id,
            epoch: self.session.epoch(),
            rx,
            cancel,
            progress,
        }));
    }

    /// Returns whether it put a limiter on the master.
    fn apply_normalization(&mut self, timeline_id: TimelineId, result: &Normalization) -> bool {
        let Some(timeline) = self.session.project.timelines.get(timeline_id) else {
            return false;
        };
        let limited = timeline
            .master
            .effects
            .iter()
            .any(|e| e.enabled && matches!(e.kind, AudioEffectKind::Limiter(_)));
        let mut commands: Vec<Box<dyn vv_core::Command>> = Vec::new();
        for (track_index, track) in timeline.tracks.iter().enumerate() {
            for clip in &track.clips {
                let Some(change) = result.changes.iter().find(|c| c.clip == clip.id) else {
                    continue;
                };
                if clip.effects.gain_db == change.from && change.to != change.from {
                    commands.push(Box::new(vv_core::set_clip_gain_curve(
                        timeline_id,
                        track_index,
                        clip.id,
                        change.to.clone(),
                    )));
                }
            }
        }
        let add_limiter = result.needs_limiter && !limited && !commands.is_empty();
        if add_limiter {
            commands.push(Box::new(vv_core::AddAudioEffect::new(
                timeline_id,
                vv_core::MixerChannel::Master,
                AudioEffect::new(AudioEffectKind::Limiter(Limiter::DEFAULT)),
            )));
        }
        if !commands.is_empty() {
            self.session.apply(Box::new(vv_core::CompositeCommand::new(
                vv_core::CommandLabel::NormalizeVolume,
                commands,
            )));
        }
        add_limiter
    }

    pub(crate) fn show_normalize_volume(&mut self, ctx: &egui::Context) {
        if let Some(NormalizeVolume::Measuring(job)) = &self.normalize_volume {
            let (timeline, same_project) = (job.timeline, job.epoch == self.session.epoch());
            let finished = match job.rx.try_recv() {
                Ok(result) => Some(result),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(mpsc::TryRecvError::Disconnected) => {
                    Some(Err("the measure stopped unexpectedly".into()))
                }
            };
            if !same_project {
                self.normalize_volume = None;
            } else if let Some(result) = finished {
                let message = match result {
                    Ok(result) => {
                        let limiter_added = self.apply_normalization(timeline, &result);
                        message(&result, limiter_added)
                    }
                    Err(error) => Some(t!("normalize.failed", error = error).into_owned()),
                };
                self.normalize_volume = message.map(NormalizeVolume::Message);
            }
        }
        let Some(state) = &self.normalize_volume else {
            return;
        };
        let mut close = false;
        egui::Window::new(t!("normalize.title"))
            .id(egui::Id::new("normalize_volume"))
            .collapsible(false)
            .resizable(false)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.content_rect().center())
            .show(ctx, |ui| {
                ui.set_width(360.0);
                let button = match state {
                    NormalizeVolume::Measuring(job) => {
                        ui.label(t!("normalize.measuring"));
                        let fraction = f32::from_bits(job.progress.load(Ordering::Relaxed));
                        ui.add(egui::ProgressBar::new(fraction.min(1.0)).show_percentage());
                        ctx.request_repaint_after(std::time::Duration::from_millis(100));
                        t!("common.cancel")
                    }
                    NormalizeVolume::Message(text) => {
                        ui.label(text);
                        t!("common.close")
                    }
                };
                ui.add_space(4.0);
                close = ui.button(button).clicked();
            });
        if close {
            self.normalize_volume = None;
        }
    }
}

#[cfg(test)]
#[path = "tests/normalize_volume.rs"]
mod tests;
