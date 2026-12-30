//! Selecting clips by clicking on them in the viewer: the one on top first,
//! then, clicking again, the ones behind it.

use std::collections::BTreeSet;

use vv_core::{Clip, ClipId, ClipSource, HAnchor, TitleParams, Transform, VAnchor};
use vv_session::frame_provider;

use crate::viewer_overlay::frame_to_clip;
use crate::{PanelTarget, VenturiApp, eyedropper};

/// Further than this it is a click on something else.
const SAME_PLACE: f32 = 8.0;

/// What a click selects among `stack`, the topmost first.
fn next_pick<T: Copy + PartialEq>(stack: &[T], last: Option<T>) -> Option<T> {
    let next = last
        .and_then(|last| stack.iter().position(|c| *c == last))
        .map_or(0, |i| (i + 1) % stack.len());
    stack.get(next).copied()
}

/// Whether the text or its background is at `p`, in timeline pixels from the
/// center of the frame, Y up. `block` is the size of the text.
fn title_covers(
    title: &TitleParams,
    transform: &Transform,
    timeline_size: (u32, u32),
    metrics: &vv_core::TitleMetrics,
    p: [f32; 2],
) -> bool {
    let p = frame_to_clip(transform, p);
    let (w, h) = metrics.block;
    let center = [
        title.position[0]
            + match title.anchor.0 {
                HAnchor::Left => w / 2.0,
                HAnchor::Center => 0.0,
                HAnchor::Right => -w / 2.0,
            },
        title.position[1]
            + match title.anchor.1 {
                VAnchor::Top => -h / 2.0,
                VAnchor::Middle => 0.0,
                VAnchor::Bottom => h / 2.0,
            },
    ];
    let covers = |center: [f32; 2], size: [f32; 2]| {
        (0..2).all(|axis| (p[axis] - center[axis]).abs() <= size[axis] / 2.0)
    };
    let around = metrics.padding * 2.0;
    let padded = [w + around, h + around];
    if covers(center, padded) {
        return true;
    }
    let bg = &title.background;
    let axis = |share: f32, frame: u32, text: f32| {
        if share > 0.0 {
            share * frame as f32
        } else {
            text
        }
    };
    bg.enabled
        && covers(
            [center[0] + bg.center[0], center[1] + bg.center[1]],
            [
                axis(bg.width, timeline_size.0, padded[0]),
                axis(bg.height, timeline_size.1, padded[1]),
            ],
        )
}

impl VenturiApp {
    pub(crate) fn pick_in_viewer(
        &mut self,
        ui: &egui::Ui,
        frame_rect: egui::Rect,
        area: egui::Rect,
        video_targets: &[PanelTarget],
    ) {
        let masking = video_targets.first().is_some_and(|target| {
            self.mask_focus
                .is_some_and(|(clip, _)| clip == target.clip_id)
        });
        if self.browsing.is_some() || self.is_timeline_playing() || masking {
            return;
        }
        let response = ui.interact(area, ui.id().with("viewer_pick"), egui::Sense::click());
        if response.clicked()
            && let Some(pos) = response.interact_pointer_pos()
        {
            self.pick_at(frame_rect, pos);
        }
    }

    fn pick_at(&mut self, frame_rect: egui::Rect, pos: egui::Pos2) {
        let Some(timeline_id) = self.timeline_id else {
            return;
        };
        let timeline = &self.session.project.timelines[timeline_id];
        let scale = frame_rect.width() / timeline.resolution.0.max(1) as f32;
        let offset = pos - frame_rect.center();
        let stack = self.clips_under([offset.x / scale, -offset.y / scale]);
        let last = self
            .viewer_pick
            .filter(|(at, clip)| {
                at.distance(pos) <= SAME_PLACE
                    && self.timeline_state.selected.iter().any(|(_, c)| c == clip)
            })
            .and_then(|(_, clip)| stack.iter().copied().find(|(_, c)| *c == clip));
        let Some(key) = next_pick(&stack, last) else {
            self.viewer_pick = None;
            self.timeline_state.clear_selection();
            return;
        };
        self.viewer_pick = Some((pos, key.1));
        let timeline = &self.session.project.timelines[timeline_id];
        let selected: BTreeSet<_> = timeline
            .linked_members(key.0, key.1)
            .into_iter()
            .filter(|(track, _)| !timeline.is_locked(*track))
            .chain([key])
            .collect();
        self.timeline_state.set_selection(selected, Some(key));
        self.media_pool_state.focused = false;
    }

    /// The clips seen at `p` (timeline pixels from the center, Y up), the
    /// topmost first.
    fn clips_under(&self, p: [f32; 2]) -> Vec<(usize, ClipId)> {
        let Some(timeline_id) = self.timeline_id else {
            return Vec::new();
        };
        let project = &self.session.project;
        let timeline = &project.timelines[timeline_id];
        let playhead = self.timeline_state.playhead;
        let covers = |clip: &Clip| {
            let frame = clip.source_frame_at(playhead);
            let transform = clip.effects.transform.value_at(frame);
            if transform.opacity <= 0.0 || matches!(clip.source, ClipSource::Adjustment) {
                return false;
            }
            let size = timeline.resolution;
            if let Some(title) = &clip.effects.title
                && matches!(clip.source, ClipSource::Text)
            {
                let title = title.at(frame);
                let metrics = vv_render::text::title_metrics(&title);
                return title_covers(&title, &transform, size, &metrics, p);
            }
            let source = frame_provider::clip_source_size(project, clip, size);
            eyedropper::source_point(&transform, size, source, p).is_some()
        };
        timeline
            .active_video_clips_at(playhead)
            .into_iter()
            .rev()
            .filter(|(track, clip)| !timeline.is_locked(*track) && covers(clip))
            .map(|(track, clip)| (track, clip.id))
            .collect()
    }
}

#[cfg(test)]
#[path = "tests/viewer_pick.rs"]
mod tests;
