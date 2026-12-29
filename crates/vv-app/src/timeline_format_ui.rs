//! Frame rate and resolution of a timeline: the fields shared by the windows
//! that ask for them, and the change on an existing timeline.

use crate::VenturiApp;
use crate::properties_panel::preview_combo;
use vv_core::{Rational, SetTimelineFormat, TimelineFormat, TimelineId, convert_frames};

pub(crate) const FPS_CHOICES: [Rational; 18] = [
    Rational::new(24000, 1001),
    Rational::new(24, 1),
    Rational::new(25, 1),
    Rational::new(30000, 1001),
    Rational::new(30, 1),
    Rational::new(48, 1),
    Rational::new(50, 1),
    Rational::new(60000, 1001),
    Rational::new(60, 1),
    Rational::new(90, 1),
    Rational::new(100, 1),
    Rational::new(120000, 1001),
    Rational::new(120, 1),
    Rational::new(144, 1),
    Rational::new(165, 1),
    Rational::new(240, 1),
    Rational::new(360, 1),
    Rational::new(480, 1),
];

const RESOLUTION_CHOICES: [((u32, u32), &str); 9] = [
    ((1280, 720), "720p"),
    ((1920, 1080), "1080p"),
    ((2560, 1440), "1440p"),
    ((3840, 2160), "4K"),
    ((2560, 1080), "21:9"),
    ((3440, 1440), "21:9"),
    ((1080, 1920), "9:16"),
    ((1080, 1080), "1:1"),
    ((1080, 1350), "4:5"),
];

const FIELD_WIDTH: f32 = 220.0;

/// The two fields being edited.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FormatEdit {
    pub format: TimelineFormat,
    custom_fps: bool,
    custom_resolution: bool,
}

impl FormatEdit {
    pub(crate) fn new(format: TimelineFormat) -> Self {
        Self {
            format,
            custom_fps: !FPS_CHOICES.contains(&format.fps),
            custom_resolution: !RESOLUTION_CHOICES
                .iter()
                .any(|(size, _)| *size == format.resolution),
        }
    }

    /// Two rows of a two-column grid, plus one for each custom value.
    pub(crate) fn rows(&mut self, ui: &mut egui::Ui, id: &str) {
        ui.label(t!("pool.timeline_fps"));
        fps_field(
            ui,
            &format!("{id}_fps"),
            &mut self.format.fps,
            &mut self.custom_fps,
        );
        ui.end_row();

        ui.label(t!("pool.timeline_resolution"));
        let mut choice = (!self.custom_resolution).then_some(self.format.resolution);
        let mut items: Vec<_> = RESOLUTION_CHOICES
            .iter()
            .map(|((w, h), name)| (Some((*w, *h)), format!("{w}×{h} ({name})"), true))
            .collect();
        items.push((None, t!("pool.resolution_custom").into_owned(), true));
        let id = format!("{id}_resolution");
        if preview_combo(ui, &id, &mut choice, &items, Some(FIELD_WIDTH), None, None) {
            self.custom_resolution = choice.is_none();
            if let Some(size) = choice {
                self.format.resolution = size;
            }
        }
        ui.end_row();

        if self.custom_resolution {
            ui.label("");
            ui.horizontal(|ui| {
                let (width, height) = &mut self.format.resolution;
                for (i, side) in [width, height].into_iter().enumerate() {
                    if i > 0 {
                        ui.label("×");
                    }
                    let field = egui::DragValue::new(side)
                        .range(vv_core::timeline_format::TIMELINE_DIMENSIONS)
                        .speed(2.0);
                    // The encoders need even sides.
                    if ui.add(field).changed() {
                        *side = (*side & !1).max(16);
                    }
                }
            });
            ui.end_row();
        }
    }
}

/// A list of rates ending with one to type.
pub(crate) fn fps_field(ui: &mut egui::Ui, id: &str, fps: &mut Rational, custom: &mut bool) {
    ui.horizontal(|ui| {
        let mut choice = (!*custom).then_some(*fps);
        let mut items: Vec<_> = FPS_CHOICES
            .iter()
            .map(|fps| (Some(*fps), format!("{} fps", fps_label(*fps)), true))
            .collect();
        items.push((None, t!("pool.resolution_custom").into_owned(), true));
        let width = if *custom { 120.0 } else { FIELD_WIDTH };
        if preview_combo(ui, id, &mut choice, &items, Some(width), None, None) {
            *custom = choice.is_none();
            if let Some(chosen) = choice {
                *fps = chosen;
            }
        }
        if *custom {
            fps_value(ui, fps);
        }
    });
}

pub(crate) fn fps_value(ui: &mut egui::Ui, fps: &mut Rational) {
    use vv_core::timeline_format::{MAX_TIMELINE_FPS, MIN_TIMELINE_FPS};
    let mut value = fps.as_f64();
    let field = egui::DragValue::new(&mut value)
        .range(MIN_TIMELINE_FPS..=MAX_TIMELINE_FPS)
        .max_decimals(3)
        .speed(0.5)
        .suffix(" fps");
    if ui.add(field).changed() {
        *fps = Rational::from_fps(value);
    }
}

pub(crate) fn fps_label(fps: Rational) -> String {
    if fps.den == 1 {
        fps.num.to_string()
    } else {
        let text = format!("{:.3}", fps.as_f64());
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    }
}

/// "Project settings" while it is open.
pub(crate) struct ProjectSettings {
    timeline: Option<TimelineId>,
    /// What the timeline had when `edit` was filled in.
    seen: Option<TimelineFormat>,
    edit: FormatEdit,
}

impl VenturiApp {
    pub(crate) fn open_project_settings(&mut self) {
        self.project_settings = Some(ProjectSettings {
            timeline: None,
            seen: None,
            edit: FormatEdit::new(TimelineFormat {
                fps: Rational::new(60, 1),
                resolution: (1920, 1080),
            }),
        });
    }

    /// The timeline's part of the project settings.
    pub(crate) fn timeline_settings_section(
        &self,
        ui: &mut egui::Ui,
        state: &mut ProjectSettings,
    ) -> Option<TimelineFormat> {
        let id = self.timeline_id?;
        let timeline = &self.session.project.timelines[id];
        let current = TimelineFormat::of(timeline);
        if state.timeline != Some(id) || state.seen != Some(current) {
            state.timeline = Some(id);
            state.seen = Some(current);
            state.edit = FormatEdit::new(current);
        }
        let name = &timeline.name;
        ui.label(egui::RichText::new(t!("project.timeline_section", name = name)).strong());
        ui.label(egui::RichText::new(t!("project.timeline_hint")).weak());
        ui.add_space(4.0);
        egui::Grid::new("project_settings_timeline")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .show(ui, |ui| state.edit.rows(ui, "project_settings"));
        let format = state.edit.format;
        if format.fps.as_f64() < current.fps.as_f64() {
            ui.label(egui::RichText::new(t!("project.timeline_slower_hint")).weak());
        }
        ui.add_space(4.0);
        let mut apply = false;
        ui.horizontal(|ui| {
            let changed = format != current;
            let button = egui::Button::new(t!("project.timeline_apply"));
            apply = ui
                .add_enabled(changed && format.is_valid_from(current), button)
                .clicked();
            if ui
                .add_enabled(changed, egui::Button::new(t!("project.timeline_reset")))
                .clicked()
            {
                state.edit = FormatEdit::new(current);
            }
        });
        apply.then_some(format)
    }

    pub(crate) fn set_timeline_format(&mut self, id: TimelineId, format: TimelineFormat) {
        let current = TimelineFormat::of(&self.session.project.timelines[id]);
        if !format.is_valid_from(current) || format == current {
            return;
        }
        self.session
            .apply(Box::new(SetTimelineFormat::new(id, format)));
        self.follow_timeline_rate();
    }

    /// The playhead and the in/out marks are in frames: after a change of the
    /// open timeline's rate, undone or made by an agent too, they stay on
    /// their second.
    pub(crate) fn follow_timeline_rate(&mut self) {
        let now = self
            .timeline_id
            .and_then(|id| Some((id, self.session.project.timelines.get(id)?.fps)));
        let before = std::mem::replace(&mut self.followed_rate, now);
        let (Some((id, from)), Some((now_id, to))) = (before, now) else {
            return;
        };
        if id != now_id || from == to {
            return;
        }
        let state = &mut self.timeline_state;
        state.playhead = convert_frames(state.playhead, from, to);
        for mark in [
            &mut state.export_marks.mark_in,
            &mut state.export_marks.mark_out,
        ] {
            *mark = mark.map(|frame| convert_frames(frame, from, to));
        }
        self.ensure_active_clip_matches_playhead(true);
    }
}

#[cfg(test)]
#[path = "tests/timeline_format_ui.rs"]
mod tests;
