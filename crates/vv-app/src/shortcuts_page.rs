//! The keyboard shortcuts page of the settings.

use std::borrow::Cow;

use crate::keymap::Category;
use crate::settings::{Action, Keymap, Shortcut};

/// What the next keys pressed are for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Capture {
    /// Replaces the `slot`-th shortcut, or adds one if `None`.
    Assign { action: Action, slot: Option<usize> },
    /// Shows the actions using them.
    Find,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Shown {
    #[default]
    All,
    Assigned,
    Unassigned,
    Changed,
}

impl Shown {
    const ALL: [Shown; 4] = [
        Shown::All,
        Shown::Assigned,
        Shown::Unassigned,
        Shown::Changed,
    ];

    fn label(self) -> Cow<'static, str> {
        match self {
            Shown::All => t!("settings.shortcuts_all"),
            Shown::Assigned => t!("settings.shortcuts_assigned"),
            Shown::Unassigned => t!("settings.shortcuts_unassigned"),
            Shown::Changed => t!("settings.shortcuts_changed"),
        }
    }
}

#[derive(Default)]
pub struct ShortcutsPage {
    capture: Option<Capture>,
    notice: Option<String>,
    query: String,
    /// Only the actions with these keys, whatever the modifiers.
    key: Option<Shortcut>,
    shown: Shown,
    confirm_restore: bool,
}

impl ShortcutsPage {
    pub fn is_capturing(&self) -> bool {
        self.capture.is_some()
    }

    pub fn stop_capturing(&mut self) {
        self.capture = None;
    }

    /// Whether the keymap changed.
    pub fn capture_key(&mut self, ctx: &egui::Context, keymap: &mut Keymap) -> bool {
        let Some(capture) = self.capture else {
            return false;
        };
        let Some(shortcut) = ctx.input(|i| i.events.iter().find_map(Shortcut::captured)) else {
            return false;
        };
        self.capture = None;
        if shortcut == Shortcut::plain(egui::Key::Escape) {
            return false;
        }
        match capture {
            Capture::Find => {
                self.key = Some(shortcut);
                false
            }
            Capture::Assign { action, slot } => {
                let stolen = keymap.assign(action, slot, shortcut);
                self.notice = (!stolen.is_empty()).then(|| {
                    t!(
                        "settings.shortcut_taken_from",
                        shortcut = shortcut,
                        actions = names(&stolen)
                    )
                    .into_owned()
                });
                true
            }
        }
    }

    fn is_filtering(&self) -> bool {
        !self.query.trim().is_empty() || self.key.is_some() || self.shown != Shown::All
    }

    fn shows(&self, keymap: &Keymap, category: Category, action: Action) -> bool {
        let shortcuts = keymap.shortcuts(action);
        let shown = match self.shown {
            Shown::All => true,
            Shown::Assigned => !shortcuts.is_empty(),
            Shown::Unassigned => shortcuts.is_empty(),
            Shown::Changed => !keymap.is_default(action),
        };
        let has_key = self
            .key
            .is_none_or(|key| shortcuts.iter().any(|s| s.key == key.key));
        if !shown || !has_key {
            return false;
        }
        let name = format!("{} {}", category.label(), action.label()).to_lowercase();
        self.query
            .to_lowercase()
            .split_whitespace()
            .all(|word| name.contains(word))
    }

    /// Whether the keymap changed.
    pub fn show(&mut self, ui: &mut egui::Ui, keymap: &mut Keymap) -> bool {
        let mut changed = false;
        ui.label(t!("settings.shortcuts_hint"));
        self.filters(ui);
        if let Some(notice) = &self.notice {
            ui.colored_label(egui::Color32::YELLOW, notice);
        }
        ui.separator();
        let filtering = self.is_filtering();
        let mut any = false;
        egui::ScrollArea::vertical()
            .max_height(ui.available_height() - 36.0)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for &category in Category::ALL {
                    let actions: Vec<Action> = category
                        .actions()
                        .iter()
                        .copied()
                        .filter(|&action| self.shows(keymap, category, action))
                        .collect();
                    if actions.is_empty() {
                        continue;
                    }
                    any = true;
                    // Its own id while filtering: what is folded stays so after it.
                    let title = egui::RichText::new(category.label()).strong();
                    egui::CollapsingHeader::new(title)
                        .id_salt(("shortcut_category", category as usize, filtering))
                        .default_open(true)
                        .show(ui, |ui| {
                            for action in actions {
                                changed |= self.row(ui, keymap, action);
                            }
                        });
                }
                if !any {
                    ui.weak(t!("settings.shortcuts_none_found"));
                }
            });
        ui.separator();
        changed | self.restore_button(ui, keymap)
    }

    fn filters(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.query)
                    .hint_text(t!("settings.shortcuts_search"))
                    .desired_width(200.0),
            );
            let finding = self.capture == Some(Capture::Find);
            let text = match self.key {
                _ if finding => t!("settings.press_a_key"),
                Some(key) => key.to_string().into(),
                None => t!("settings.shortcuts_find_key"),
            };
            if ui
                .selectable_label(finding || self.key.is_some(), text)
                .on_hover_text(t!("settings.shortcuts_find_key_hint"))
                .clicked()
            {
                self.capture = (!finding).then_some(Capture::Find);
            }
            if self.key.is_some() && ui.small_button("x").clicked() {
                self.key = None;
            }
        });
        ui.horizontal(|ui| {
            for shown in Shown::ALL {
                ui.selectable_value(&mut self.shown, shown, shown.label());
            }
        });
    }

    fn row(&mut self, ui: &mut egui::Ui, keymap: &mut Keymap, action: Action) -> bool {
        const NAME_WIDTH: f32 = 250.0;
        let mut changed = false;
        ui.push_id(action.id(), |ui| {
            ui.horizontal(|ui| {
                ui.allocate_ui_with_layout(
                    egui::vec2(NAME_WIDTH, 20.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.set_min_width(NAME_WIDTH);
                        ui.add(egui::Label::new(action.label()).truncate());
                    },
                );
                changed |= self.bindings(ui, keymap, action);
                if !keymap.is_default(action)
                    && ui
                        .small_button("↺")
                        .on_hover_text(t!("settings.shortcut_reset"))
                        .clicked()
                {
                    let stolen = keymap.reset(action);
                    self.notice = (!stolen.is_empty()).then(|| {
                        t!(
                            "settings.shortcut_reset_took",
                            action = action.label(),
                            actions = names(&stolen)
                        )
                        .into_owned()
                    });
                    self.capture = None;
                    changed = true;
                }
            });
        });
        changed
    }

    fn bindings(&mut self, ui: &mut egui::Ui, keymap: &mut Keymap, action: Action) -> bool {
        let capture = self.capture;
        let waiting = |slot| capture == Some(Capture::Assign { action, slot });
        let mut remove = None;
        for (slot, shortcut) in keymap.shortcuts(action).iter().enumerate() {
            let text = if waiting(Some(slot)) {
                t!("settings.press_a_key").into_owned()
            } else {
                shortcut.to_string()
            };
            if ui.button(text).clicked() {
                self.capture = Some(Capture::Assign {
                    action,
                    slot: Some(slot),
                });
            }
            if ui
                .small_button("x")
                .on_hover_text(t!("settings.remove"))
                .clicked()
            {
                remove = Some(slot);
            }
        }
        let add = if waiting(None) {
            t!("settings.press_a_key")
        } else {
            "+".into()
        };
        if ui
            .small_button(add)
            .on_hover_text(t!("settings.add_shortcut"))
            .clicked()
        {
            self.capture = Some(Capture::Assign { action, slot: None });
        }
        if let Some(slot) = remove {
            keymap.remove(action, slot);
            self.capture = None;
            return true;
        }
        false
    }

    /// On the second click: there can be a lot to lose.
    fn restore_button(&mut self, ui: &mut egui::Ui, keymap: &mut Keymap) -> bool {
        let text = if self.confirm_restore {
            egui::RichText::new(t!("settings.restore_defaults_confirm")).color(crate::theme::ERROR)
        } else {
            egui::RichText::new(t!("settings.restore_defaults"))
        };
        let button = ui.button(text);
        if button.clicked() && self.confirm_restore {
            *keymap = Keymap::default();
            self.capture = None;
            self.notice = None;
            self.confirm_restore = false;
            return true;
        }
        if button.clicked() {
            self.confirm_restore = true;
        } else if button.clicked_elsewhere() {
            self.confirm_restore = false;
        }
        false
    }
}

fn names(actions: &[Action]) -> String {
    let names: Vec<Cow<str>> = actions.iter().map(|a| a.label()).collect();
    names.join(", ")
}

#[cfg(test)]
#[path = "tests/shortcuts_page.rs"]
mod tests;
