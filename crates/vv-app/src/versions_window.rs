//! The earlier states of a project, to go back to one of them.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use vv_session::recovery::Recovered;
use vv_session::versions::{Kind, Version};

use crate::icons::{self, Icon};
use crate::project_io::persistence_error_text;
use crate::project_manager::{show_in_folder, when};
use crate::{VenturiApp, theme};

pub(crate) struct VersionsWindow {
    /// `None`: the work that never had a file.
    project: Option<PathBuf>,
    versions: Vec<Version>,
    /// Opening the project itself failed.
    instead: bool,
}

fn kind_text(kind: Kind) -> String {
    match kind {
        Kind::Saved => t!("versions.saved"),
        Kind::Opened => t!("versions.opened"),
        Kind::Replaced => t!("versions.replaced"),
        Kind::Unsaved => t!("versions.unsaved"),
        Kind::Damaged => t!("versions.damaged"),
    }
    .into_owned()
}

fn name_of(project: Option<&Path>) -> String {
    project
        .and_then(Path::file_stem)
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| t!("project.untitled").into_owned())
}

impl VenturiApp {
    pub(crate) fn open_versions(&mut self, project: Option<PathBuf>) {
        let versions = self.session.versions.as_ref();
        self.versions_window = Some(VersionsWindow {
            versions: versions.map_or_else(Vec::new, |v| v.list(project.as_deref())),
            project,
            instead: false,
        });
    }

    /// The project at `path` could not be opened.
    pub(crate) fn offer_versions_instead(&mut self, path: PathBuf) {
        self.open_versions(Some(path));
        self.versions_window = self.versions_window.take().filter(|window| {
            let mut kinds = window.versions.iter().map(|v| v.kind);
            kinds.any(|kind| kind != Kind::Damaged)
        });
        if let Some(window) = &mut self.versions_window {
            window.instead = true;
        }
    }

    pub(crate) fn show_versions_window(&mut self, ctx: &egui::Context) {
        let Some(window) = &self.versions_window else {
            return;
        };
        let mut open = true;
        let mut chosen = None;
        let name = name_of(window.project.as_deref());
        egui::Window::new(t!("versions.title", name = name))
            .id(egui::Id::new("versions_window"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                ui.set_width(460.0);
                if window.versions.is_empty() {
                    ui.label(t!("versions.none"));
                    return;
                }
                if window.instead {
                    ui.colored_label(theme::ERROR, t!("versions.damaged_file"));
                    ui.add_space(4.0);
                }
                ui.weak(t!("versions.explain"));
                ui.separator();
                let row = ui.spacing().interact_size.y;
                egui::ScrollArea::vertical().max_height(360.0).show_rows(
                    ui,
                    row,
                    window.versions.len(),
                    |ui, rows| {
                        for version in &window.versions[rows] {
                            ui.horizontal(|ui| {
                                ui.set_width(ui.available_width());
                                ui.label(when(version.at, SystemTime::now()));
                                ui.weak(kind_text(version.kind));
                                let right = egui::Layout::right_to_left(egui::Align::Center);
                                ui.with_layout(right, |ui| {
                                    let good = version.kind != Kind::Damaged;
                                    let button = egui::Button::new(t!("versions.open"));
                                    if ui.add_enabled(good, button).clicked() {
                                        chosen = Some(version.clone());
                                    }
                                    ui.weak(format!("{} KB", version.size.div_ceil(1000)));
                                });
                            });
                        }
                    },
                );
                ui.separator();
                if icons::button(ui, Icon::Folder, t!("versions.show_folder")).clicked() {
                    show_in_folder(&window.versions[0].file);
                }
            });
        let project = window.project.clone();
        if !open {
            self.versions_window = None;
        }
        if let Some(version) = chosen {
            self.open_version(project, &version);
        }
    }

    /// As unsaved changes of its project, whose file stays as it is.
    fn open_version(&mut self, project: Option<PathBuf>, version: &Version) {
        self.session.keep_unsaved();
        let copy = Recovered {
            file: version.file.clone(),
            name: name_of(project.as_deref()),
            project,
            saved_at: Some(version.at),
        };
        // Not `recover_project`: that takes the file over, and removes it once
        // the work is saved.
        match self.session.recover(&copy) {
            Ok(()) => {
                self.project_manager = None;
                self.versions_window = None;
                self.reset_for_replaced_project();
            }
            Err(e) => {
                let error = persistence_error_text(&e);
                self.project_error = Some(t!("project.open_failed", error = error).into_owned());
            }
        }
    }
}

#[cfg(test)]
#[path = "tests/versions_window.rs"]
mod tests;
