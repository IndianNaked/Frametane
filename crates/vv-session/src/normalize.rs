//! Volume normalization: the gain that brings clips to the loudness online
//! platforms play at.

use std::ops::Range;

use vv_core::{
    AudioEffect, AudioEffectKind, ChannelStrip, ClipId, ClipSource, FrameIdx, GAIN_DB_MAX,
    GAIN_DB_MIN, Keyframed, Limiter, Project, TimelineId, TrackKind,
};

use crate::analysis::timeline_loudness;
use crate::audio_render::LevelCache;
use crate::export::ExportError;

/// What YouTube turns louder videos down to; quieter ones it leaves quiet.
pub const TARGET_LUFS: f32 = -14.0;
/// The most a peak may go over the limiter's ceiling: held down further, the
/// sound around it audibly ducks.
const MAX_LIMITING_DB: f32 = 15.0;
/// The first measure, then through the limiter, which takes some loudness away.
const PASSES: usize = 3;

pub struct GainChange {
    pub clip: ClipId,
    /// The gain measured with: a clip whose gain is another by now changed meanwhile.
    pub from: Keyframed<f32>,
    pub to: Keyframed<f32>,
}

#[derive(Default)]
pub struct Normalization {
    pub changes: Vec<GainChange>,
    /// The gains push peaks too high for a master without a limiter.
    pub needs_limiter: bool,
    /// Clips that could not reach `TARGET_LUFS`, and the quietest and loudest
    /// of their groups.
    pub held_back: usize,
    pub held_back_lufs: Option<(f32, f32)>,
    /// Clips silent or too short to measure.
    pub silent: usize,
}

/// The gains that bring `clips` to `TARGET_LUFS`, each clip heard without its
/// track's mix. `progress` gets the fraction done; `levels.cancel` stops it.
pub fn normalize_clips(
    project: &Project,
    timeline: TimelineId,
    clips: &[(usize, ClipId)],
    levels: &mut LevelCache,
    mut progress: impl FnMut(f32),
) -> Result<Normalization, ExportError> {
    let groups = groups(project, timeline, clips);
    let total: f32 = groups.iter().map(|g| length(&g.range) as f32).sum();
    let mut project = project.clone();
    let original = project.timelines[timeline].clone();
    let mut result = Normalization::default();
    let mut done = 0.0;
    for group in groups {
        let alone = &mut project.timelines[timeline];
        *alone = original.clone();
        alone.master = ChannelStrip::default();
        for track in &mut alone.tracks {
            track.clips.retain(|clip| group.clips.contains(&clip.id));
            track
                .clips
                .iter_mut()
                .for_each(|clip| clip.disabled = false);
            track.crossings.clear();
            track.mix = ChannelStrip::default();
            (track.muted, track.solo) = (false, false);
        }
        let own = length(&group.range) as f32;
        let gains: Vec<(ClipId, Keyframed<f32>)> = original
            .tracks
            .iter()
            .flat_map(|track| &track.clips)
            .filter(|clip| group.clips.contains(&clip.id))
            .map(|clip| (clip.id, clip.effects.gain_db.clone()))
            .collect();
        let highest = gains
            .iter()
            .map(|(_, gain)| highest(gain))
            .fold(GAIN_DB_MIN, f32::max);
        let mut change = 0.0;
        let mut most = GAIN_DB_MAX - highest;
        let mut lufs = f32::NEG_INFINITY;
        for pass in 0..PASSES {
            let reading =
                timeline_loudness(&project, timeline, None, group.range.clone(), levels, |f| {
                    progress((done + own * (pass as f32 + f) / PASSES as f32) / total.max(1.0))
                })?
                .reading;
            lufs = reading.integrated;
            if !lufs.is_finite() {
                break;
            }
            let ceiling = Limiter::DEFAULT.ceiling_db;
            if pass == 0 {
                most = most.min(ceiling + MAX_LIMITING_DB - reading.true_peak);
            }
            let next = (change + TARGET_LUFS - lufs).min(most);
            if pass > 0 && (pass == PASSES - 1 || (next - change).abs() < 0.1) {
                break;
            }
            change = next;
            if reading.true_peak + change <= ceiling {
                lufs += change;
                break;
            }
            result.needs_limiter = true;
            let alone = &mut project.timelines[timeline];
            alone.master.effects =
                vec![AudioEffect::new(AudioEffectKind::Limiter(Limiter::DEFAULT))];
            for clip in alone.tracks.iter_mut().flat_map(|track| &mut track.clips) {
                if let Some((_, gain)) = gains.iter().find(|(id, _)| *id == clip.id) {
                    clip.effects.gain_db = shifted(gain, change);
                }
            }
        }
        done += own;
        if !lufs.is_finite() {
            result.silent += group.clips.len();
            continue;
        }
        if TARGET_LUFS - lufs > 1.0 {
            let (low, high) = result.held_back_lufs.unwrap_or((lufs, lufs));
            result.held_back += group.clips.len();
            result.held_back_lufs = Some((low.min(lufs), high.max(lufs)));
        }
        result
            .changes
            .extend(gains.into_iter().map(|(clip, from)| GainChange {
                clip,
                to: shifted(&from, change),
                from,
            }));
    }
    Ok(result)
}

fn shifted(gain: &Keyframed<f32>, change: f32) -> Keyframed<f32> {
    let mut gain = gain.clone();
    gain.map_values(|db| (db + change).clamp(GAIN_DB_MIN, GAIN_DB_MAX));
    gain
}

fn highest(gain: &Keyframed<f32>) -> f32 {
    gain.keyframes()
        .iter()
        .map(|k| k.1)
        .reduce(f32::max)
        .unwrap_or(gain.default)
}

fn length(range: &Range<FrameIdx>) -> FrameIdx {
    range.end - range.start
}

struct Group {
    clips: Vec<ClipId>,
    range: Range<FrameIdx>,
}

/// The clips that must change together: linked ones, to keep the balance of a
/// voice and its game, and those of one recording, to keep its cuts inaudible.
fn groups(project: &Project, timeline: TimelineId, clips: &[(usize, ClipId)]) -> Vec<Group> {
    let timeline = &project.timelines[timeline];
    let mut groups: Vec<Vec<&vv_core::Clip>> = Vec::new();
    for &(track, id) in clips {
        if timeline.tracks.get(track).map(|t| t.kind) != Some(TrackKind::Audio) {
            continue;
        }
        let Some(clip) = timeline.clip(track, id) else {
            continue;
        };
        let belongs = |other: &&vv_core::Clip| {
            let linked = clip.linked_group.is_some() && clip.linked_group == other.linked_group;
            linked
                || matches!((&clip.source, &other.source),
                    (ClipSource::Media(a), ClipSource::Media(b)) if a == b)
        };
        let (joined, apart): (Vec<_>, Vec<_>) =
            groups.into_iter().partition(|g| g.iter().any(belongs));
        groups = apart;
        groups.push(joined.into_iter().flatten().chain([clip]).collect());
    }
    groups
        .into_iter()
        .map(|clips| Group {
            range: clips.iter().map(|c| c.timeline_start).min().unwrap()
                ..clips.iter().map(|c| c.timeline_end()).max().unwrap(),
            clips: clips.iter().map(|c| c.id).collect(),
        })
        .collect()
}

#[cfg(test)]
#[path = "tests/normalize.rs"]
mod tests;
