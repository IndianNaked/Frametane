//! The notice of a newer build, in a corner and out of the way of the editing.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};

use crate::update::{self, Release, Staged};
use crate::{VenturiApp, theme};

enum Stage {
    Checking(Receiver<Result<Option<Release>, String>>),
    UpToDate,
    Available(Release),
    Downloading {
        release: Release,
        done: Receiver<Result<Staged, String>>,
        /// Share downloaded, as the bits of an `f32`.
        share: Arc<AtomicU32>,
        cancelled: Arc<AtomicBool>,
    },
    Ready(Release, Staged),
    Failed(String),
}

pub(crate) struct Updater {
    stage: Stage,
    /// Not shown while it only looks for one, unless the user asked.
    shown: bool,
}

impl Updater {
    pub(crate) fn failed(error: String) -> Self {
        Self {
            stage: Stage::Failed(error),
            shown: true,
        }
    }

    fn check(ctx: &egui::Context, shown: bool) -> Self {
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(update::check());
            ctx.request_repaint();
        });
        Self {
            stage: Stage::Checking(rx),
            shown,
        }
    }

    fn poll(&mut self) {
        let ended = || "the worker ended".to_owned();
        let next = match &self.stage {
            Stage::Checking(rx) => match rx.try_recv() {
                Ok(Ok(Some(release))) => {
                    self.shown = true;
                    Stage::Available(release)
                }
                Ok(Ok(None)) => Stage::UpToDate,
                Ok(Err(e)) => Stage::Failed(e),
                Err(TryRecvError::Disconnected) => Stage::Failed(ended()),
                Err(TryRecvError::Empty) => return,
            },
            Stage::Downloading { release, done, .. } => match done.try_recv() {
                Ok(Ok(staged)) => Stage::Ready(release.clone(), staged),
                Ok(Err(e)) => Stage::Failed(e),
                Err(TryRecvError::Disconnected) => Stage::Failed(ended()),
                Err(TryRecvError::Empty) => return,
            },
            _ => return,
        };
        if let Stage::Failed(error) = &next {
            crate::crash_log::note("update", error);
        }
        self.stage = next;
    }

    fn download(&mut self, ctx: &egui::Context, release: Release) {
        let Some(folder) = update::installed() else {
            return;
        };
        let (tx, done) = mpsc::channel();
        let share = Arc::new(AtomicU32::new(0));
        let cancelled = Arc::new(AtomicBool::new(false));
        self.stage = Stage::Downloading {
            release: release.clone(),
            done,
            share: Arc::clone(&share),
            cancelled: Arc::clone(&cancelled),
        };
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = update::download(&release, &folder, |now| {
                share.store(now.to_bits(), Ordering::Relaxed);
                !cancelled.load(Ordering::Relaxed)
            });
            let _ = tx.send(result);
            ctx.request_repaint();
        });
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Act {
    Download,
    Restart,
    Later,
    Retry,
}

impl VenturiApp {
    /// At startup, if the settings allow it.
    pub(crate) fn look_for_update(&mut self, ctx: &egui::Context) {
        if self.updater.is_none() && self.settings.check_updates && update::installed().is_some() {
            self.updater = Some(Updater::check(ctx, false));
        }
    }

    /// Asked by the user: what was found or downloaded already is shown again.
    pub(crate) fn check_for_update(&mut self, ctx: &egui::Context) {
        match &mut self.updater {
            Some(updater) if !matches!(updater.stage, Stage::UpToDate | Stage::Failed(_)) => {
                updater.shown = true;
            }
            _ => self.updater = Some(Updater::check(ctx, true)),
        }
    }

    pub(crate) fn show_update_notice(&mut self, ctx: &egui::Context) {
        let Some(updater) = &mut self.updater else {
            return;
        };
        updater.poll();
        if !updater.shown {
            return;
        }
        let title = match &updater.stage {
            Stage::Available(r) | Stage::Downloading { release: r, .. } | Stage::Ready(r, _) => {
                t!("update.available", build = r.build.number)
            }
            _ => t!("update.title"),
        };
        let busy = self.preview_paused_for_export;
        let mut act = None;
        egui::Window::new(title)
            .id(egui::Id::new("update_notice"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-16.0, -16.0))
            .show(ctx, |ui| {
                ui.set_width(340.0);
                act = notice(ui, &updater.stage, busy);
            });
        match act {
            Some(Act::Download) => {
                if let Stage::Available(release) = &updater.stage {
                    let release = release.clone();
                    updater.download(ctx, release);
                }
            }
            Some(Act::Restart) => {
                self.restart_to_update = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Some(Act::Later) => {
                if let Stage::Downloading {
                    release, cancelled, ..
                } = &updater.stage
                {
                    cancelled.store(true, Ordering::Relaxed);
                    updater.stage = Stage::Available(release.clone());
                }
                updater.shown = false;
            }
            Some(Act::Retry) => self.updater = Some(Updater::check(ctx, true)),
            None => {}
        }
    }

    /// The window is closing for good.
    pub(crate) fn install_update_on_exit(&mut self) {
        if !self.restart_to_update {
            return;
        }
        let Some(Stage::Ready(_, staged)) = self.updater.take().map(|u| u.stage) else {
            return;
        };
        let borrowed = self.mcp_borrow_session();
        let mut arguments: Vec<_> = self.session.path().map(Into::into).into_iter().collect();
        if borrowed == Some(true) {
            self.mcp_return_session();
        }
        if self.mcp_forced {
            arguments.push("--mcp".into());
        }
        update::install_on_exit(staged, arguments);
    }
}

fn notice(ui: &mut egui::Ui, stage: &Stage, exporting: bool) -> Option<Act> {
    let mut act = None;
    let mut buttons = |ui: &mut egui::Ui, main: Option<(String, Act, bool)>, other: String| {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if let Some((text, does, enabled)) = main {
                let button = ui.add_enabled(enabled, egui::Button::new(text));
                if button
                    .on_disabled_hover_text(t!("update.exporting"))
                    .clicked()
                {
                    act = Some(does);
                }
            }
            if ui.button(other).clicked() {
                act = Some(Act::Later);
            }
        });
    };
    match stage {
        Stage::Checking(_) => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(t!("update.checking"));
            });
            buttons(ui, None, t!("common.close").into_owned());
        }
        Stage::UpToDate => {
            ui.label(t!("update.none", build = update::BUILD));
            buttons(ui, None, t!("common.close").into_owned());
        }
        Stage::Available(release) => {
            egui::ScrollArea::vertical()
                .max_height(220.0)
                .show(ui, |ui| {
                    for line in &release.news {
                        ui.label(format!("• {line}"));
                    }
                });
            let main = (t!("update.install").into_owned(), Act::Download, true);
            buttons(ui, Some(main), t!("update.later").into_owned());
        }
        Stage::Downloading { share, .. } => {
            let share = f32::from_bits(share.load(Ordering::Relaxed));
            ui.label(t!("update.downloading"));
            ui.add(egui::ProgressBar::new(share).show_percentage());
            buttons(ui, None, t!("common.cancel").into_owned());
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(200));
        }
        Stage::Ready(..) => {
            ui.label(t!("update.ready"));
            let main = (t!("update.restart").into_owned(), Act::Restart, !exporting);
            buttons(ui, Some(main), t!("update.later").into_owned());
        }
        Stage::Failed(error) => {
            ui.colored_label(theme::ERROR, t!("update.failed", error = error));
            ui.hyperlink_to(t!("update.by_hand"), update::releases_page());
            let main = (t!("update.retry").into_owned(), Act::Retry, true);
            buttons(ui, Some(main), t!("common.close").into_owned());
        }
    }
    act
}

#[cfg(test)]
#[path = "tests/update_window.rs"]
mod tests;
