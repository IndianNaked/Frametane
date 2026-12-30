//! Changing the frame rate and the resolution of a timeline that already has
//! an edit on it: every clip keeps its seconds and its look.

use std::collections::BTreeSet;

use crate::mask::MaskParam;
use crate::{
    Clip, ClipSource, Command, CommandLabel, EffectStack, FrameIdx, MediaId, MediaItem, Project,
    Rational, Timeline, TimelineId, TransformParam, Transition, convert_frames,
};

pub const MIN_TIMELINE_FPS: f64 = 1.0;
pub const MAX_TIMELINE_FPS: f64 = 1000.0;
pub const TIMELINE_DIMENSIONS: std::ops::RangeInclusive<u32> = 16..=16384;

/// Longest side of a texture, and so of a decoded frame: every desktop GPU
/// has it, and asking the device for more would shut some out.
pub const MAX_TEXTURE_SIDE: u32 = 8192;

/// `size` scaled down with its aspect until both sides fit `max_side`.
pub fn size_within((width, height): (u32, u32), max_side: u32) -> (u32, u32) {
    let longest = width.max(height);
    if longest <= max_side {
        return (width, height);
    }
    let fit = |v: u32| {
        let scaled = v as f64 * max_side as f64 / longest as f64;
        ((scaled / 2.0).round() as u32 * 2).clamp(2, max_side)
    };
    (fit(width), fit(height))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimelineFormat {
    pub fps: Rational,
    pub resolution: (u32, u32),
}

impl TimelineFormat {
    pub fn of(timeline: &Timeline) -> Self {
        Self {
            fps: timeline.fps,
            resolution: timeline.resolution,
        }
    }

    pub fn has_valid_fps(&self) -> bool {
        self.fps.num > 0
            && self.fps.den > 0
            && (MIN_TIMELINE_FPS..=MAX_TIMELINE_FPS).contains(&self.fps.as_f64())
    }

    /// Whether a timeline at `current` can change to it: the size of an odd
    /// footage it was made from is no obstacle to a new rate.
    pub fn is_valid_from(&self, current: Self) -> bool {
        self.is_valid() || self.has_valid_fps() && self.resolution == current.resolution
    }

    pub fn is_valid(&self) -> bool {
        let (width, height) = self.resolution;
        self.has_valid_fps()
            && [width, height]
                .iter()
                .all(|v| TIMELINE_DIMENSIONS.contains(v) && v.is_multiple_of(2))
    }
}

/// Also changes the rate of the compound clips inside the timeline that had
/// the same one: left behind, they would repeat or drop frames, and be
/// blurred for the old rate.
#[derive(Debug)]
pub struct SetTimelineFormat {
    timeline: TimelineId,
    format: TimelineFormat,
    old: Option<Before>,
}

#[derive(Debug)]
struct Before {
    timelines: Vec<(TimelineId, Timeline)>,
    media: Vec<(MediaId, MediaItem)>,
}

impl SetTimelineFormat {
    pub fn new(timeline: TimelineId, format: TimelineFormat) -> Self {
        Self {
            timeline,
            format,
            old: None,
        }
    }
}

impl Command for SetTimelineFormat {
    fn label(&self) -> CommandLabel {
        CommandLabel::TimelineFormat
    }

    fn apply(&mut self, project: &mut Project) {
        let Some(from) = project.timelines.get(self.timeline).map(TimelineFormat::of) else {
            return;
        };
        let retimed = same_rate_inside(project, self.timeline);
        let media: Vec<MediaId> = project
            .media_pool
            .iter()
            .filter(|(_, item)| item.compound.is_some_and(|t| retimed.contains(&t)))
            .map(|(id, _)| id)
            .collect();
        let uses =
            |clip: &Clip| matches!(clip.source, ClipSource::Media(id) if media.contains(&id));
        self.old = Some(Before {
            timelines: project
                .timelines
                .iter()
                .filter(|(id, timeline)| {
                    retimed.contains(id) || timeline.tracks.iter().flat_map(|t| &t.clips).any(uses)
                })
                .map(|(id, timeline)| (id, timeline.clone()))
                .collect(),
            media: media
                .iter()
                .map(|&id| (id, project.media_pool[id].clone()))
                .collect(),
        });

        let to = self.format;
        rescale_picture(project, self.timeline, from.resolution, to.resolution);
        for &id in &retimed {
            project.timelines[id].retime(to.fps);
            if let Some(playhead) = project.view.playheads.get_mut(&id) {
                *playhead = convert_frames(*playhead, from.fps, to.fps);
            }
        }
        for &id in &media {
            project.sync_compound_meta(id);
        }
        project.follow_source_rate(&media, from.fps, to.fps);
        for &id in &retimed {
            project.settle(id);
        }
        // The lengths may have changed by a frame.
        for &id in &media {
            project.sync_compound_meta(id);
        }
    }

    fn undo(&self, project: &mut Project) {
        let Some(old) = &self.old else {
            return;
        };
        for (id, timeline) in &old.timelines {
            let now = project.timelines[*id].fps;
            if let Some(playhead) = project.view.playheads.get_mut(id) {
                *playhead = convert_frames(*playhead, now, timeline.fps);
            }
            project.timelines[*id] = timeline.clone();
        }
        for (id, item) in &old.media {
            if let Some(current) = project.media_pool.get_mut(*id) {
                *current = item.clone();
            }
        }
    }
}

/// `root` and the timelines nested in it that have its frame rate, followed
/// only through such timelines.
fn same_rate_inside(project: &Project, root: TimelineId) -> BTreeSet<TimelineId> {
    let fps = project.timelines[root].fps;
    let mut found = BTreeSet::from([root]);
    let mut pending = vec![root];
    while let Some(id) = pending.pop() {
        for clip in project.timelines[id].tracks.iter().flat_map(|t| &t.clips) {
            let ClipSource::Media(media) = clip.source else {
                continue;
            };
            let nested = project.media_pool.get(media).and_then(|m| m.compound);
            if let Some(nested) = nested
                && project.timelines.get(nested).is_some_and(|t| t.fps == fps)
                && found.insert(nested)
            {
                pending.push(nested);
            }
        }
    }
    found
}

impl Timeline {
    /// To another frame rate. The rates of the clips are left to
    /// `Project::settle`, which knows their media.
    fn retime(&mut self, to: Rational) {
        let from = std::mem::replace(&mut self.fps, to);
        if from == to {
            return;
        }
        for track in &mut self.tracks {
            for clip in &mut track.clips {
                let rate = clip.conform_rate();
                clip.retime(from, to, rate);
            }
            for crossing in &mut track.crossings {
                // Down: a longer one could ask for more media than there is.
                let duration = crossing.transition.duration;
                let exact = duration as f64 * to.as_f64() / from.as_f64();
                crossing.transition.duration = (exact + 1e-6).floor().max(2.0) as FrameIdx;
            }
        }
        for marker in &mut self.markers {
            let end = convert_frames(marker.end(), from, to);
            marker.start = convert_frames(marker.start, from, to);
            marker.duration = match marker.duration {
                0 => 0,
                _ => (end - marker.start).max(1),
            };
        }
    }
}

impl Project {
    /// The clips of `media`, whose own frames went from `from` to `to` fps.
    fn follow_source_rate(&mut self, media: &[MediaId], from: Rational, to: Rational) {
        if from == to {
            return;
        }
        for clip in self
            .timelines
            .values_mut()
            .flat_map(|t| &mut t.tracks)
            .flat_map(|t| &mut t.clips)
        {
            if matches!(clip.source, ClipSource::Media(id) if media.contains(&id)) {
                clip.effects.rescale_keyframe_times(from, to);
                clip.freeze = clip.freeze.map(|frame| convert_frames(frame, from, to));
            }
        }
        for &id in media {
            self.conform_clips_of(id);
        }
    }

    /// Gives the clips of a retimed timeline their new rates, and undoes what
    /// the rounding of their edges may have broken: a clip reaching past the
    /// end of its media, or one shorter than a frame over the next.
    fn settle(&mut self, id: TimelineId) {
        let fps = self.timelines[id].fps;
        for track in &mut self.timelines[id].tracks {
            let mut free_from = 0;
            for clip in &mut track.clips {
                let item = match clip.source {
                    ClipSource::Media(media) => self.media_pool.get(media),
                    _ => None,
                };
                if let Some(item) = item {
                    clip.conform(Rational::conform_rate(fps, item.meta.fps));
                    if clip.freeze.is_none() && !item.meta.is_image() {
                        let end = clip.rate().scale_round(item.meta.duration_frames);
                        let over = clip.source_offset + clip.timeline_len - end;
                        if over == 1 {
                            clip.source_offset = (clip.source_offset - 1).max(0);
                        }
                    }
                }
                let late = free_from - clip.timeline_start;
                if late > 0 {
                    clip.timeline_start += late;
                    clip.source_offset += late.min(clip.timeline_len - 1);
                    clip.timeline_len = (clip.timeline_len - late).max(1);
                }
                free_from = clip.timeline_end();
            }
        }
    }
}

/// The values in pixels of a timeline follow its size, and those in pixels of
/// its picture do in the clips that show it.
fn rescale_picture(project: &mut Project, id: TimelineId, from: (u32, u32), to: (u32, u32)) {
    if from == to {
        return;
    }
    let ratio = |a: u32, b: u32| b as f32 / a.max(1) as f32;
    let scale = [ratio(from.0, to.0), ratio(from.1, to.1)];
    project.timelines[id].resolution = to;
    for clip in project.timelines[id]
        .tracks
        .iter_mut()
        .flat_map(|t| &mut t.clips)
    {
        // A mask is drawn on the picture as it is fitted in the frame.
        let picture = match clip.source {
            ClipSource::Media(media) => project
                .media_pool
                .get(media)
                .map(|m| (m.meta.width, m.meta.height))
                .filter(|(w, h)| *w > 0 && *h > 0),
            _ => None,
        };
        let mask_scale = picture.map_or(scale, |(w, h)| {
            let fit = |frame: (u32, u32)| ratio(w, frame.0).min(ratio(h, frame.1));
            [fit(to) / fit(from); 2]
        });
        clip.effects.rescale_pixels(scale, mask_scale);
    }
    let shows = |source: &ClipSource| {
        matches!(source, ClipSource::Media(media) if project
            .media_pool
            .get(*media)
            .is_some_and(|m| m.compound == Some(id)))
    };
    for clip in project
        .timelines
        .values_mut()
        .flat_map(|t| &mut t.tracks)
        .flat_map(|t| &mut t.clips)
        .filter(|c| shows(&c.source))
    {
        clip.effects.rescale_crop(scale[0], scale[1]);
    }
}

impl EffectStack {
    /// For a timeline whose size changed by `scale` per axis.
    fn rescale_pixels(&mut self, scale: [f32; 2], mask_scale: [f32; 2]) {
        let [x, y] = scale;
        let mean = (x * y).sqrt();
        for (param, k) in [
            (TransformParam::PositionX, x),
            (TransformParam::AnchorX, x),
            (TransformParam::PositionY, y),
            (TransformParam::AnchorY, y),
        ] {
            self.transform.track_mut(param).map_values(|v| v * k);
        }
        for filter in self.filters.iter_mut().filter(|f| f.kind.sizes_in_pixels()) {
            filter.radius.map_values(|v| v * mean);
            filter.grow.map_values(|v| v * mean);
            filter.offset[0].map_values(|v| v * x);
            filter.offset[1].map_values(|v| v * y);
        }
        if let Some(title) = &mut self.title {
            title.size *= mean;
            title.line_spacing *= mean;
            title.position = [title.position[0] * x, title.position[1] * y];
            title.background.outline_width *= mean;
            let center = &mut title.background.center;
            *center = [center[0] * x, center[1] * y];
        }
        let [x, y] = mask_scale;
        let mean = (x * y).sqrt();
        for mask in &mut self.masks {
            for (param, k) in [
                (MaskParam::CenterX, x),
                (MaskParam::CenterY, y),
                (MaskParam::Width, x),
                (MaskParam::Height, y),
                (MaskParam::Roundness, mean),
                (MaskParam::Feather, mean),
                (MaskParam::Expansion, mean),
            ] {
                mask.track_mut(param).map_values(|v| v * k);
            }
            mask.path.map_values(|path| {
                let mut path = path.clone();
                for point in &mut path.points {
                    for p in [
                        &mut point.point,
                        &mut point.in_handle,
                        &mut point.out_handle,
                    ] {
                        *p = [p[0] * x, p[1] * y];
                    }
                }
                path
            });
        }
    }
}

/// `transition` on a timeline that went from `from` to `to` fps.
pub(crate) fn retime_transition(
    transition: &mut Option<Transition>,
    from: Rational,
    to: Rational,
    len: FrameIdx,
) {
    if let Some(t) = transition {
        t.duration = convert_frames(t.duration, from, to).clamp(1, len.max(1));
    }
}

#[cfg(test)]
#[path = "tests/timeline_format.rs"]
mod tests;
