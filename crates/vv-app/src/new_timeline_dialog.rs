//! Settings window of a new timeline (name, frame rate, resolution).

use super::*;
use crate::timeline_format_ui::FormatEdit;

pub(crate) struct NewTimelineDialog {
    pub name: String,
    pub edit: FormatEdit,
}

impl NewTimelineDialog {
    pub(crate) fn new(name: String, fps: vv_core::Rational, resolution: (u32, u32)) -> Self {
        Self {
            name,
            edit: FormatEdit::new(vv_core::TimelineFormat { fps, resolution }),
        }
    }
}

pub(crate) enum NewTimelineAction {
    None,
    Cancel,
    Create,
}

impl VenturiApp {
    pub(crate) fn show_new_timeline_dialog(&mut self, ctx: &egui::Context) {
        let Some(dialog) = &mut self.new_timeline_dialog else {
            return;
        };
        let mut action = NewTimelineAction::None;
        let mut open = true;
        egui::Window::new(t!("pool.new_timeline_title"))
            .id(egui::Id::new("new_timeline_dialog"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(360.0)
            .show(ctx, |ui| {
                egui::Grid::new("new_timeline_grid")
                    .num_columns(2)
                    .spacing([12.0, 8.0])
                    .show(ui, |ui| {
                        ui.label(t!("pool.timeline_name"));
                        let name_edit = ui
                            .add(egui::TextEdit::singleline(&mut dialog.name).desired_width(220.0));
                        if name_edit.lost_focus()
                            && ui.input(|i| i.key_pressed(egui::Key::Enter))
                            && !dialog.name.trim().is_empty()
                        {
                            action = NewTimelineAction::Create;
                        }
                        ui.end_row();

                        dialog.edit.rows(ui, "new_timeline");
                    });
                ui.separator();
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            !dialog.name.trim().is_empty(),
                            egui::Button::new(t!("pool.create_timeline")),
                        )
                        .clicked()
                    {
                        action = NewTimelineAction::Create;
                    }
                    if ui.button(t!("common.cancel")).clicked() {
                        action = NewTimelineAction::Cancel;
                    }
                });
            });
        if !open {
            action = NewTimelineAction::Cancel;
        }
        match action {
            NewTimelineAction::None => {}
            NewTimelineAction::Cancel => self.new_timeline_dialog = None,
            NewTimelineAction::Create => {
                let dialog = self.new_timeline_dialog.take().expect("just checked");
                let id = self.create_timeline(
                    dialog.name.trim().to_string(),
                    dialog.edit.format.fps,
                    dialog.edit.format.resolution,
                );
                self.open_timeline(id);
            }
        }
    }

    /// Default settings of a new timeline: those of the current one, so
    /// the second timeline of a project matches the first.
    pub(crate) fn open_new_timeline_dialog(&mut self) {
        let (fps, resolution) = match self.timeline_id {
            Some(id) => {
                let tl = &self.session.project.timelines[id];
                (tl.fps, tl.resolution)
            }
            None => (vv_core::Rational::new(25, 1), (1920, 1080)),
        };
        self.new_timeline_dialog = Some(NewTimelineDialog::new(
            self.session.project.alloc_timeline_name(),
            fps,
            resolution,
        ));
    }
}
