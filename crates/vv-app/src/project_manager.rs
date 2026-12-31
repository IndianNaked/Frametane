//! The window before the editor: the recent projects, a new one, and the
//! work left unsaved by a crash.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use egui::{Align2, Color32, FontId, Rect, RichText, Sense, Stroke, vec2};
use vv_core::{Rational, TimelineFormat};
use vv_session::recovery::{self, Recovered};

use crate::icons::{self, Icon};
use crate::project_io::{DialogKind, ProjectSwitch, persistence_error_text};
use crate::project_posters::{self, Poster, Posters};
use crate::properties_panel::preview_combo;
use crate::timeline_format_ui::FormatEdit;
use crate::{APP_NAME, VenturiApp, theme};

const CARD_WIDTH: f32 = 264.0;
const CARD_GAP: f32 = 16.0;
const TEXT_HEIGHT: f32 = 78.0;
const MARGIN: f32 = 32.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Sort {
    #[default]
    Opened,
    Modified,
    Name,
}

/// A project of the list.
struct Entry {
    path: PathBuf,
    name: String,
    /// `None` if the file is not there.
    modified: Option<SystemTime>,
}

struct NewProject {
    name: String,
    folder: String,
    edit: FormatEdit,
    focus: bool,
}

struct Rename {
    path: PathBuf,
    name: String,
    error: Option<String>,
    focus: bool,
}

pub(crate) struct ProjectManager {
    entries: Vec<Entry>,
    search: String,
    sort: Sort,
    posters: Option<Posters>,
    ready: HashMap<PathBuf, Poster>,
    textures: HashMap<PathBuf, egui::TextureHandle>,
    recovered: Vec<Recovered>,
    /// The copy whose removal waits for a second click.
    confirm_discard: Option<PathBuf>,
    /// Where a new project goes unless another is chosen.
    folder: PathBuf,
    new: Option<NewProject>,
    rename: Option<Rename>,
}

impl ProjectManager {
    fn new(recent: &[PathBuf], recovered: Vec<Recovered>, folder: PathBuf) -> Self {
        Self {
            entries: recent.iter().map(|path| entry(path)).collect(),
            search: String::new(),
            sort: Sort::default(),
            posters: None,
            ready: HashMap::new(),
            textures: HashMap::new(),
            recovered,
            confirm_discard: None,
            folder,
            new: None,
            rename: None,
        }
    }

    pub(crate) fn set_folder(&mut self, folder: PathBuf) {
        if let Some(new) = &mut self.new {
            new.folder = folder.display().to_string();
        }
    }

    /// Indices of the entries to show, in order.
    fn shown(&self) -> Vec<usize> {
        let search = self.search.trim().to_lowercase();
        let mut shown: Vec<usize> = (0..self.entries.len())
            .filter(|&i| {
                let entry = &self.entries[i];
                search.is_empty()
                    || entry.name.to_lowercase().contains(&search)
                    || entry
                        .path
                        .to_string_lossy()
                        .to_lowercase()
                        .contains(&search)
            })
            .collect();
        match self.sort {
            Sort::Opened => {}
            Sort::Modified => {
                shown.sort_by_key(|&i| std::cmp::Reverse(self.entries[i].modified));
            }
            Sort::Name => shown.sort_by_cached_key(|&i| self.entries[i].name.to_lowercase()),
        }
        shown
    }

    fn load_posters(&mut self, ctx: &egui::Context) {
        let posters = self.posters.get_or_insert_with(|| {
            let posters = Posters::spawn(ctx.clone());
            for entry in self.entries.iter().filter(|e| e.modified.is_some()) {
                posters.enqueue(entry.path.clone());
            }
            posters
        });
        posters.drain(&mut self.ready);
        for (path, poster) in &mut self.ready {
            if let Some(image) = poster.picture.take() {
                let name = format!("poster {}", path.display());
                let texture = ctx.load_texture(name, image, egui::TextureOptions::LINEAR);
                self.textures.insert(path.clone(), texture);
            }
        }
    }
}

fn entry(path: &Path) -> Entry {
    Entry {
        name: path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default(),
        modified: path.metadata().and_then(|m| m.modified()).ok(),
        path: path.to_path_buf(),
    }
}

pub(crate) fn recovery_dir() -> Option<PathBuf> {
    Some(vv_core::dirs::app_data()?.join("recovery"))
}

/// The earlier states of every project.
pub(crate) fn versions() -> Option<vv_session::versions::Versions> {
    if cfg!(test) {
        return None;
    }
    let root = vv_core::dirs::app_data()?.join("versions");
    Some(vv_session::versions::Versions::new(root))
}

/// Unsaved work of the project at `path`, if a crash left any.
pub(crate) fn recovery_of(path: &Path) -> Option<Recovered> {
    if cfg!(test) {
        return None;
    }
    recovery::recoverable(&recovery_dir()?)
        .into_iter()
        .find(|copy| copy.project.as_deref() == Some(path))
}

pub(crate) fn default_folder() -> PathBuf {
    let home = vv_core::dirs::home().unwrap_or_default();
    let documents = home.join("Documents");
    let base = if documents.is_dir() { documents } else { home };
    base.join(APP_NAME)
}

/// Why `name` cannot be a file, on any of the systems a project may move to.
fn name_error(name: &str) -> Option<String> {
    let reserved = |stem: &str| {
        let stem = stem.to_ascii_uppercase();
        matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            || ["COM", "LPT"].iter().any(|port| {
                stem.strip_prefix(port)
                    .is_some_and(|n| n.len() == 1 && n.chars().all(|c| c.is_ascii_digit()))
            })
    };
    if name.is_empty() {
        return Some(t!("manager.name_empty").into_owned());
    }
    let bad = name
        .chars()
        .any(|c| c.is_control() || r#"<>:"/\|?*"#.contains(c))
        || name.ends_with('.')
        || name.starts_with('.')
        || reserved(name.split('.').next().unwrap_or_default());
    bad.then(|| t!("manager.name_invalid").into_owned())
}

/// "5 minutes ago" for what is recent, else the date.
pub(crate) fn when(time: SystemTime, now: SystemTime) -> String {
    let secs = now.duration_since(time).unwrap_or(Duration::ZERO).as_secs();
    match secs {
        0..60 => t!("manager.just_now").into_owned(),
        60..3600 => t!("manager.minutes_ago", count = secs / 60).into_owned(),
        3600..86400 => t!("manager.hours_ago", count = secs / 3600).into_owned(),
        86400..172_800 => t!("manager.yesterday").into_owned(),
        172_800..1_209_600 => t!("manager.days_ago", count = secs / 86400).into_owned(),
        _ => date(time),
    }
}

/// Year-month-day, in UTC.
pub(crate) fn date(time: SystemTime) -> String {
    let days = time
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() / 86400) as i64;
    // Days to civil, from the year 0 of a calendar whose years start in March.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted + 2) / 5 + 1;
    let month = if shifted < 10 {
        shifted + 3
    } else {
        shifted - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!("{year}-{month:02}-{day:02}")
}

/// The folder alone while the file is not there: Explorer would open Documents.
/// It also needs backslashes. A file name cannot hold quotes.
#[cfg(windows)]
fn explorer_argument(path: &Path) -> String {
    let path: PathBuf = path.components().collect();
    match path.parent() {
        Some(folder) if !path.exists() => format!("\"{}\"", folder.display()),
        _ => format!("/select,\"{}\"", path.display()),
    }
}

pub(crate) fn show_in_folder(path: &Path) {
    #[cfg(windows)]
    let command = {
        use std::os::windows::process::CommandExt;
        let mut command = std::process::Command::new("explorer");
        command.raw_arg(explorer_argument(path));
        command
    };
    #[cfg(target_os = "macos")]
    let command = {
        let mut command = std::process::Command::new("open");
        command.arg("-R").arg(path);
        command
    };
    #[cfg(not(any(windows, target_os = "macos")))]
    let command = {
        let mut command = std::process::Command::new("xdg-open");
        command.arg(path.parent().unwrap_or(path));
        command
    };
    let mut command = command;
    if let Err(e) = command.spawn() {
        eprintln!("[project_manager] opening the folder failed: {e}");
    }
}

/// What a click asks for, done once the window is drawn.
enum Act {
    Open(PathBuf),
    OpenDialog,
    Rename(PathBuf),
    Versions(PathBuf),
    Remove(PathBuf),
    Create,
    PickFolder,
    CommitRename,
    Recover(Recovered),
    Discard(Recovered),
    Skip,
    Settings,
    About,
}

impl VenturiApp {
    pub(crate) fn open_project_manager(&mut self) {
        let recovered = recovery_dir()
            .filter(|_| !cfg!(test))
            .map(|dir| recovery::recoverable(&dir))
            .unwrap_or_default();
        self.project_manager = Some(ProjectManager::new(
            &self.settings.recent_projects,
            recovered,
            self.settings
                .projects_dir
                .clone()
                .unwrap_or_else(default_folder),
        ));
    }

    /// `false` when it is the editor's turn.
    pub(crate) fn show_project_manager(&mut self, ui: &mut egui::Ui) -> bool {
        // Opened, imported into or made by an agent: there is a project.
        let project = &self.session.project;
        if self.session.path().is_some()
            || !project.timelines.is_empty()
            || !project.media_pool.is_empty()
        {
            self.project_manager = None;
        }
        let Some(mut manager) = self.project_manager.take() else {
            return false;
        };
        manager.load_posters(ui.ctx());
        let mut act = None;
        egui::CentralPanel::default()
            .frame(egui::Frame::central_panel(ui.style()).inner_margin(MARGIN))
            .show(ui, |ui| {
                self.manager_header(ui, &mut act);
                ui.add_space(20.0);
                manager.toolbar(ui, &mut act);
                if let Some(error) = &self.project_error {
                    ui.add_space(8.0);
                    ui.colored_label(theme::ERROR, error);
                }
                if let Some(log) = &self.crashed {
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.weak(t!("manager.crashed"));
                        if ui.link(t!("manager.crashed_log")).clicked() {
                            show_in_folder(&crate::crash_log::newest().unwrap_or(log.clone()));
                        }
                    });
                }
                manager.recovery_list(ui, &mut act);
                ui.add_space(16.0);
                manager.grid(ui, &mut act);
            });
        manager.new_project_window(ui.ctx(), &mut act);
        manager.rename_window(ui.ctx(), &mut act);
        self.project_manager = Some(manager);
        if let Some(act) = act {
            self.project_manager_act(act);
            ui.ctx().request_repaint();
        }

        self.show_settings_dialog(ui.ctx());
        self.show_about_dialog(ui.ctx());
        self.show_versions_window(ui.ctx());
        self.show_update_notice(ui.ctx());
        self.show_export_progress(ui);
        self.show_import_warnings(ui);
        self.show_otio_import_progress(ui);
        true
    }

    fn manager_header(&mut self, ui: &mut egui::Ui, act: &mut Option<Act>) {
        let icon = self.about_icon(ui.ctx());
        ui.horizontal(|ui| {
            if let Some(icon) = &icon {
                ui.add(egui::Image::new(icon).fit_to_exact_size(vec2(44.0, 44.0)));
            }
            ui.add_space(4.0);
            ui.vertical(|ui| {
                ui.label(RichText::new(APP_NAME).size(24.0).strong());
                ui.label(RichText::new(t!("manager.subtitle")).weak());
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if icons::icon_button(ui, Icon::Info, false, t!("menu.about")).clicked() {
                    *act = Some(Act::About);
                }
                if icons::icon_button(ui, Icon::Settings, false, t!("menu.settings")).clicked() {
                    *act = Some(Act::Settings);
                }
                if ui
                    .button(t!("manager.skip"))
                    .on_hover_text(t!("manager.skip_hint"))
                    .clicked()
                {
                    *act = Some(Act::Skip);
                }
            });
        });
    }

    fn project_manager_act(&mut self, act: Act) {
        self.project_error = None;
        match act {
            Act::Open(path) => self.request_project_switch(ProjectSwitch::OpenPath(path)),
            Act::OpenDialog => self.request_project_switch(ProjectSwitch::Open),
            Act::Rename(path) => {
                if let Some(manager) = &mut self.project_manager {
                    manager.rename = Some(Rename {
                        name: entry(&path).name,
                        path,
                        error: None,
                        focus: true,
                    });
                }
            }
            Act::Versions(path) => self.open_versions(Some(path)),
            Act::Remove(path) => {
                self.settings.recent_projects.retain(|p| *p != path);
                self.persist_settings();
                project_posters::forget(&path);
                if let Some(manager) = &mut self.project_manager {
                    manager.entries.retain(|e| e.path != path);
                }
            }
            Act::Create => self.create_project(),
            Act::PickFolder => {
                let start = self
                    .project_manager
                    .as_ref()
                    .and_then(|m| m.new.as_ref())
                    .map(|new| PathBuf::from(&new.folder));
                self.spawn_file_dialog(DialogKind::ProjectFolder, move |dialog| {
                    match start.filter(|dir| dir.is_dir()) {
                        Some(dir) => dialog.set_directory(dir),
                        None => dialog,
                    }
                    .pick_folder()
                });
            }
            Act::CommitRename => self.commit_rename(),
            Act::Recover(copy) => self.recover_project(&copy),
            Act::Discard(copy) => {
                self.give_up_copy(&copy);
                if let Some(manager) = &mut self.project_manager {
                    manager.recovered.retain(|c| *c != copy);
                }
            }
            Act::Skip => self.project_manager = None,
            Act::Settings => self.open_settings(crate::settings_dialog::Section::General),
            Act::About => self.about_open = true,
        }
    }

    /// Makes the project of the form and saves it before anything is edited.
    fn create_project(&mut self) {
        let Some(new) = self.project_manager.as_ref().and_then(|m| m.new.as_ref()) else {
            return;
        };
        let folder = PathBuf::from(new.folder.trim());
        let path = folder.join(format!("{}.vvproj", new.name.trim()));
        let format = new.edit.format;
        if new.problem().is_some() {
            return;
        }
        if let Err(e) = std::fs::create_dir_all(&folder) {
            self.project_error = Some(t!("manager.folder_failed", error = e).into_owned());
            return;
        }
        self.new_project();
        self.create_timeline("Timeline 1".into(), format.fps, format.resolution);
        self.reset_for_replaced_project();
        self.save_project_to(&path);
        if self.session.path().is_none() {
            // The form stays, with the reason on it.
            let error = self.project_error.take();
            self.new_project();
            self.project_error = error;
            return;
        }
        if folder != default_folder() || self.settings.projects_dir.is_some() {
            self.settings.projects_dir = Some(folder);
            self.persist_settings();
        }
    }

    fn commit_rename(&mut self) {
        let Some(manager) = &mut self.project_manager else {
            return;
        };
        let Some(rename) = &mut manager.rename else {
            return;
        };
        let name = rename.name.trim();
        if name_error(name).is_some() {
            return;
        }
        match vv_session::rename_project(&rename.path, name) {
            Ok(new) => {
                let old = rename.path.clone();
                if let Some(versions) = &self.session.versions {
                    versions.follow(&old, &new);
                }
                manager.rename = None;
                project_posters::forget(&old);
                for path in &mut self.settings.recent_projects {
                    if *path == old {
                        path.clone_from(&new);
                    }
                }
                if let Some(texture) = manager.textures.remove(&old) {
                    manager.textures.insert(new.clone(), texture);
                }
                if let Some(poster) = manager.ready.remove(&old) {
                    manager.ready.insert(new.clone(), poster);
                }
                for shown in &mut manager.entries {
                    if shown.path == old {
                        *shown = entry(&new);
                    }
                }
                self.persist_settings();
            }
            Err(vv_session::RenameError::Exists) => {
                rename.error = Some(t!("manager.name_taken").into_owned());
            }
            Err(vv_session::RenameError::Project(e)) => {
                rename.error = Some(persistence_error_text(&e));
            }
        }
    }

    pub(crate) fn recover_project(&mut self, copy: &Recovered) {
        match self.session.recover(copy) {
            Ok(()) => {
                self.project_manager = None;
                self.reset_for_replaced_project();
                if let Some(auto_save) = &mut self.auto_save {
                    auto_save.adopt(&self.session, copy);
                }
            }
            Err(e) => {
                let error = persistence_error_text(&e);
                self.project_error = Some(t!("project.open_failed", error = error).into_owned());
            }
        }
    }

    fn give_up_copy(&self, copy: &Recovered) {
        if let Some(versions) = &self.session.versions
            && let Ok(bytes) = std::fs::read(&copy.file)
        {
            let kind = vv_session::versions::Kind::Unsaved;
            versions.keep(copy.project.as_deref(), bytes, kind);
        }
        recovery::discard(&copy.file);
    }

    pub(crate) fn show_recovery_offer(&mut self, ui: &mut egui::Ui) {
        let Some(copy) = self.recovery_offer.clone() else {
            return;
        };
        let mut recover = None;
        egui::Modal::new(egui::Id::new("recovery_offer")).show(ui.ctx(), |ui| {
            ui.set_max_width(420.0);
            ui.heading(t!("manager.recovery_offer"));
            let saved = copy.saved_at.map(|at| when(at, SystemTime::now()));
            ui.label(t!(
                "manager.recovery_offer_detail",
                time = saved.unwrap_or_default()
            ));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if icons::button(ui, Icon::Recover, t!("manager.recover")).clicked() {
                    recover = Some(true);
                }
                if ui.button(t!("manager.keep_saved")).clicked() {
                    recover = Some(false);
                }
            });
        });
        match recover {
            Some(true) => self.recover_project(&copy),
            Some(false) => self.give_up_copy(&copy),
            None => return,
        }
        self.recovery_offer = None;
    }
}

impl NewProject {
    fn problem(&self) -> Option<String> {
        let name = self.name.trim();
        if let Some(error) = name_error(name) {
            return Some(error);
        }
        let folder = Path::new(self.folder.trim());
        if !folder.is_absolute() {
            return Some(t!("manager.folder_invalid").into_owned());
        }
        folder
            .join(format!("{name}.vvproj"))
            .exists()
            .then(|| t!("manager.name_taken").into_owned())
    }
}

/// "Name", or "Name 2" and on if the folder has it already.
fn free_name(folder: &Path, name: &str) -> String {
    (1..)
        .map(|n| {
            if n == 1 {
                name.to_owned()
            } else {
                format!("{name} {n}")
            }
        })
        .find(|name| !folder.join(format!("{name}.vvproj")).exists())
        .unwrap_or_default()
}

impl ProjectManager {
    fn toolbar(&mut self, ui: &mut egui::Ui, act: &mut Option<Act>) {
        ui.horizontal(|ui| {
            if big_button(ui, Icon::New, &t!("manager.create"), true).clicked() {
                let folder = self.folder.clone();
                self.new = Some(NewProject {
                    name: free_name(&folder, &t!("manager.default_name")),
                    folder: folder.display().to_string(),
                    edit: FormatEdit::new(TimelineFormat {
                        fps: Rational::new(60, 1),
                        resolution: (1920, 1080),
                    }),
                    focus: true,
                });
            }
            if big_button(ui, Icon::Folder, &t!("manager.open"), false).clicked() {
                *act = Some(Act::OpenDialog);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let items: Vec<_> = [
                    (Sort::Opened, t!("manager.sort_opened")),
                    (Sort::Modified, t!("manager.sort_modified")),
                    (Sort::Name, t!("manager.sort_name")),
                ]
                .into_iter()
                .map(|(sort, label)| (sort, label.into_owned(), true))
                .collect();
                preview_combo(
                    ui,
                    "manager_sort",
                    &mut self.sort,
                    &items,
                    Some(130.0),
                    None,
                    None,
                );
                let field = egui::TextEdit::singleline(&mut self.search)
                    .hint_text(t!("manager.search"))
                    .desired_width(200.0);
                ui.add(field);
                let size = egui::Vec2::splat(16.0);
                let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                let color = ui.visuals().weak_text_color();
                icons::paint(ui.painter(), Icon::Search, rect.center(), 15.0, color);
            });
        });
    }

    fn recovery_list(&mut self, ui: &mut egui::Ui, act: &mut Option<Act>) {
        if self.recovered.is_empty() {
            return;
        }
        ui.add_space(16.0);
        egui::Frame::group(ui.style())
            .stroke(Stroke::new(1.0, theme::ACCENT))
            .corner_radius(8.0)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(t!("manager.recovered_title")).strong());
                ui.label(RichText::new(t!("manager.recovered_hint")).weak());
                for copy in &self.recovered {
                    ui.horizontal(|ui| {
                        if copy.name.is_empty() {
                            ui.label(t!("project.untitled"));
                        } else {
                            ui.label(&copy.name);
                        }
                        if let Some(at) = copy.saved_at {
                            ui.weak(when(at, SystemTime::now()));
                        }
                        if icons::button(ui, Icon::Recover, t!("manager.recover")).clicked() {
                            *act = Some(Act::Recover(copy.clone()));
                        }
                        let asked = self.confirm_discard.as_ref() == Some(&copy.file);
                        let text = if asked {
                            t!("manager.discard_confirm")
                        } else {
                            t!("manager.discard")
                        };
                        if ui.button(text).clicked() {
                            if asked {
                                *act = Some(Act::Discard(copy.clone()));
                            } else {
                                self.confirm_discard = Some(copy.file.clone());
                            }
                        }
                    });
                }
            });
    }

    fn grid(&mut self, ui: &mut egui::Ui, act: &mut Option<Act>) {
        let shown = self.shown();
        if shown.is_empty() {
            ui.add_space(60.0);
            ui.vertical_centered(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(56.0, 56.0), Sense::hover());
                let color = ui.visuals().weak_text_color();
                icons::paint(ui.painter(), Icon::Projects, rect.center(), 48.0, color);
                ui.add_space(8.0);
                ui.label(RichText::new(if self.entries.is_empty() {
                    t!("manager.empty")
                } else {
                    t!("manager.no_match")
                }));
            });
            return;
        }
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                // Room for the scroll bar, which would cover the last card.
                let width = ui.available_width() - 10.0;
                let columns = ((width + CARD_GAP) / (CARD_WIDTH + CARD_GAP))
                    .floor()
                    .max(1.0);
                let card_width = ((width + CARD_GAP) / columns - CARD_GAP).max(120.0);
                let size = vec2(card_width, card_width * 9.0 / 16.0 + TEXT_HEIGHT);
                ui.spacing_mut().item_spacing = egui::Vec2::splat(CARD_GAP);
                for row in shown.chunks(columns as usize) {
                    ui.horizontal(|ui| {
                        for &index in row {
                            self.card(ui, index, size, act);
                        }
                    });
                }
            });
    }

    fn card(&self, ui: &mut egui::Ui, index: usize, size: egui::Vec2, act: &mut Option<Act>) {
        let entry = &self.entries[index];
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        let missing = entry.modified.is_none();
        let picture = Rect::from_min_size(rect.min, vec2(size.x, size.x * 9.0 / 16.0));
        // On top of the card, so its clicks are not the card's.
        let more_rect = Rect::from_center_size(
            egui::pos2(rect.right() - 18.0, picture.bottom() + 20.0),
            vec2(26.0, 24.0),
        );
        let more = ui.interact(more_rect, response.id.with("more"), Sense::click());
        if ui.is_rect_visible(rect) {
            self.paint_card(ui, entry, rect, picture, &response);
            let color = if more.hovered() {
                ui.visuals().strong_text_color()
            } else {
                ui.visuals().weak_text_color()
            };
            icons::paint(ui.painter(), Icon::More, more_rect.center(), 16.0, color);
        }
        let menu = |ui: &mut egui::Ui, act: &mut Option<Act>| {
            if icons::menu_item(ui, !missing, Some(Icon::Folder), t!("manager.open_project"))
                .clicked()
            {
                *act = Some(Act::Open(entry.path.clone()));
                ui.close();
            }
            if icons::menu_item(ui, !missing, Some(Icon::Rename), t!("manager.rename")).clicked() {
                *act = Some(Act::Rename(entry.path.clone()));
                ui.close();
            }
            let text = t!("manager.show_in_folder");
            if icons::menu_item(ui, !missing, Some(Icon::Search), text).clicked() {
                show_in_folder(&entry.path);
                ui.close();
            }
            if icons::menu_item(ui, true, Some(Icon::Recover), t!("versions.menu")).clicked() {
                *act = Some(Act::Versions(entry.path.clone()));
                ui.close();
            }
            ui.separator();
            if icons::button(ui, Icon::Remove, t!("manager.remove"))
                .on_hover_text(t!("manager.remove_hint"))
                .clicked()
            {
                *act = Some(Act::Remove(entry.path.clone()));
                ui.close();
            }
        };
        egui::Popup::menu(&more).show(|ui| menu(ui, act));
        response.context_menu(|ui| menu(ui, act));
        let label = &entry.name;
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, !missing, label));
        let response = response.on_hover_text(entry.path.display().to_string());
        if response.clicked() {
            *act = Some(if missing {
                Act::Versions(entry.path.clone())
            } else {
                Act::Open(entry.path.clone())
            });
        }
    }

    fn paint_card(
        &self,
        ui: &egui::Ui,
        entry: &Entry,
        rect: Rect,
        picture: Rect,
        response: &egui::Response,
    ) {
        const ROUND: u8 = 8;
        let missing = entry.modified.is_none();
        let visuals = ui.visuals();
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        painter.rect_filled(rect, ROUND, visuals.faint_bg_color);
        let top = egui::CornerRadius {
            nw: ROUND,
            ne: ROUND,
            sw: 0,
            se: 0,
        };
        painter.rect_filled(picture, top, visuals.extreme_bg_color);
        match self.textures.get(&entry.path) {
            Some(texture) => {
                let [width, height] = texture.size();
                let fitted = vec2(width as f32, height as f32);
                let scale = (picture.width() / fitted.x).min(picture.height() / fitted.y);
                let shown = Rect::from_center_size(picture.center(), fitted * scale);
                let full = shown.width() > picture.width() - 1.0;
                egui::Image::new(texture)
                    .corner_radius(if full { top } else { egui::CornerRadius::ZERO })
                    .paint_at(ui, shown);
            }
            None => icons::paint(
                &painter,
                Icon::Media,
                picture.center(),
                36.0,
                visuals.weak_text_color().gamma_multiply(0.6),
            ),
        }
        let left = rect.left() + 12.0;
        let line = |y: f32, text: String, size: f32, color: Color32, width: f32| {
            let mut job =
                egui::text::LayoutJob::simple_singleline(text, FontId::proportional(size), color);
            job.wrap = egui::text::TextWrapping::truncate_at_width(width);
            let galley = painter.layout_job(job);
            painter.galley(egui::pos2(left, picture.bottom() + y), galley, color);
        };
        let width = rect.width() - 24.0;
        let weak = visuals.weak_text_color();
        let name_color = if missing {
            weak
        } else {
            visuals.strong_text_color()
        };
        line(10.0, entry.name.clone(), 15.0, name_color, width - 24.0);
        let details = self.ready.get(&entry.path).and_then(|p| p.details);
        match (entry.modified, details) {
            (None, _) => line(
                31.0,
                t!("manager.missing").into_owned(),
                12.0,
                theme::ERROR,
                width,
            ),
            (Some(time), details) => {
                let mut text = when(time, SystemTime::now());
                if let Some(details) = details {
                    text = format!("{text} · {}", project_posters::details_text(&details));
                }
                line(31.0, text, 12.0, weak, width);
            }
        }
        let folder = entry.path.parent().unwrap_or(&entry.path);
        line(50.0, folder.display().to_string(), 12.0, weak, width);
        let border = if response.hovered() && !missing || response.has_focus() {
            Stroke::new(1.5, theme::ACCENT)
        } else {
            visuals.widgets.noninteractive.bg_stroke
        };
        painter.rect_stroke(rect, ROUND, border, egui::StrokeKind::Inside);
    }

    fn new_project_window(&mut self, ctx: &egui::Context, act: &mut Option<Act>) {
        let Some(new) = &mut self.new else {
            return;
        };
        let mut open = true;
        let mut cancel = false;
        egui::Window::new(t!("manager.create"))
            .id(egui::Id::new("manager_new_project"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                let problem = new.problem();
                let mut enter = false;
                egui::Grid::new("manager_new_project_grid")
                    .num_columns(2)
                    .spacing([12.0, 10.0])
                    .show(ui, |ui| {
                        ui.label(t!("manager.name"));
                        let field =
                            ui.add(egui::TextEdit::singleline(&mut new.name).desired_width(320.0));
                        if std::mem::take(&mut new.focus) {
                            field.request_focus();
                        }
                        enter |= field.lost_focus();
                        ui.end_row();

                        ui.label(t!("manager.folder"));
                        ui.horizontal(|ui| {
                            let field = egui::TextEdit::singleline(&mut new.folder);
                            enter |= ui.add(field.desired_width(288.0)).lost_focus();
                            if icons::icon_button(ui, Icon::Folder, false, t!("manager.browse"))
                                .clicked()
                            {
                                *act = Some(Act::PickFolder);
                            }
                        });
                        ui.end_row();

                        new.edit.rows(ui, "manager_new_project");
                    });
                ui.label(RichText::new(t!("manager.format_hint")).weak());
                if let Some(problem) = &problem {
                    ui.colored_label(theme::ERROR, problem);
                }
                ui.add_space(8.0);
                let ready = problem.is_none() && new.edit.format.is_valid();
                enter &= ui.input(|i| i.key_pressed(egui::Key::Enter));
                ui.horizontal(|ui| {
                    let create = icons::menu_item(ui, ready, Some(Icon::New), t!("manager.create"));
                    if create.clicked() || enter && ready {
                        *act = Some(Act::Create);
                    }
                    cancel = ui.button(t!("common.cancel")).clicked();
                });
            });
        if !open || cancel {
            self.new = None;
        }
    }

    fn rename_window(&mut self, ctx: &egui::Context, act: &mut Option<Act>) {
        let Some(rename) = &mut self.rename else {
            return;
        };
        let mut open = true;
        let mut cancel = false;
        egui::Window::new(t!("manager.rename_title"))
            .id(egui::Id::new("manager_rename"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                let field =
                    ui.add(egui::TextEdit::singleline(&mut rename.name).desired_width(320.0));
                if std::mem::take(&mut rename.focus) {
                    field.request_focus();
                }
                if field.changed() {
                    rename.error = None;
                }
                let problem = name_error(rename.name.trim()).or_else(|| rename.error.clone());
                if let Some(problem) = &problem {
                    ui.colored_label(theme::ERROR, problem);
                }
                ui.add_space(8.0);
                let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                ui.horizontal(|ui| {
                    let ready = problem.is_none();
                    let text = t!("manager.rename_apply");
                    if ui.add_enabled(ready, egui::Button::new(text)).clicked() || enter && ready {
                        *act = Some(Act::CommitRename);
                    }
                    cancel = ui.button(t!("common.cancel")).clicked();
                });
            });
        if !open || cancel {
            self.rename = None;
        }
    }
}

fn big_button(ui: &mut egui::Ui, icon: Icon, text: &str, primary: bool) -> egui::Response {
    let font = FontId::proportional(15.0);
    let painter = ui.painter();
    let galley = painter.layout_no_wrap(text.to_owned(), font, Color32::PLACEHOLDER);
    let size = vec2(galley.size().x + 52.0, 38.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        let visuals = ui.style().interact(&response);
        let (fill, color) = match (primary, response.hovered()) {
            (true, false) => (theme::ACCENT_FILL, Color32::WHITE),
            (true, true) => (theme::ACCENT, Color32::WHITE),
            (false, _) => (visuals.weak_bg_fill, visuals.text_color()),
        };
        let painter = ui.painter();
        painter.rect_filled(rect, 6.0, fill);
        if response.has_focus() {
            let stroke = Stroke::new(1.5, theme::ACCENT);
            painter.rect_stroke(rect, 6.0, stroke, egui::StrokeKind::Outside);
        }
        let center = egui::pos2(rect.left() + 23.0, rect.center().y);
        icons::paint(painter, icon, center, 17.0, color);
        let at = egui::pos2(rect.left() + 38.0, rect.center().y - galley.size().y / 2.0);
        painter.galley(at, galley, color);
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, text));
    response
}

#[cfg(test)]
#[path = "tests/project_manager.rs"]
mod tests;
