//! The YouTube window: the one-time setup, the sign-in and an upload.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use egui::RichText;
use jiff::civil::{Date, DateTime, Time, Weekday};
use jiff::tz::TimeZone;
use jiff::{ToSpan, Zoned};
use vv_session::export::ExportProgress;

use crate::youtube::{
    self, Account, Client, MAX_THUMBNAIL_BYTES, Servers, SignIn, Store, Uploaded, Video, Visibility,
};
use crate::{VenturiApp, theme};

const WIDTH: f32 = 470.0;
const LOOK_EVERY: Duration = Duration::from_millis(150);
const MAX_TITLE: usize = 100;
const MAX_DESCRIPTION_BYTES: usize = 5000;
const MAX_TAGS: usize = 500;

const KEY_PAGE: &str = "https://console.cloud.google.com/auth/overview/personal";
const API_PAGE: &str = "https://console.cloud.google.com/apis/library/youtube.googleapis.com";
const TERMS: &str = "https://www.youtube.com/t/terms";
const PRIVACY: &str = "http://www.google.com/policies/privacy";

/// Work on a thread, stopped when dropped.
struct Job<T> {
    rx: Receiver<Result<T, String>>,
    cancel: Arc<AtomicBool>,
    /// Share done, as the bits of an `f32`.
    share: Arc<AtomicU32>,
    /// The connection is lost for now.
    waiting: Arc<AtomicBool>,
}

impl<T: Send + 'static> Job<T> {
    fn start(
        ctx: &egui::Context,
        work: impl FnOnce(&AtomicBool, &dyn Fn(f32, bool)) -> Result<T, String> + Send + 'static,
    ) -> Self {
        let (tx, rx) = mpsc::channel();
        let job = Self {
            rx,
            cancel: Default::default(),
            share: Default::default(),
            waiting: Default::default(),
        };
        let (cancel, share, waiting) = (job.cancel.clone(), job.share.clone(), job.waiting.clone());
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(work(&cancel, &|done, stuck| {
                share.store(done.to_bits(), Ordering::Relaxed);
                waiting.store(stuck, Ordering::Relaxed);
            }));
            ctx.request_repaint();
        });
        job
    }

    fn poll(&self) -> Option<Result<T, String>> {
        match self.rx.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err("the worker ended".into())),
        }
    }
}

impl<T> Drop for Job<T> {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pick {
    Key,
    Video,
    Thumbnail,
}

enum Stage {
    Editing,
    /// Uploads as soon as the export is over.
    Armed,
    Uploading(Job<Uploaded>),
    Done(Uploaded),
}

struct Form {
    file: String,
    title: String,
    thumbnail: Option<PathBuf>,
    date: Date,
    time: Time,
    /// The first day of the month the calendar shows.
    month: Date,
    /// The export that writes the file.
    export: Option<Arc<Mutex<ExportProgress>>>,
    stage: Stage,
    error: Option<String>,
}

impl Form {
    fn new(file: &Path, export: Option<Arc<Mutex<ExportProgress>>>) -> Self {
        let date = Zoned::now().date().tomorrow().unwrap_or(Date::MAX);
        let title = file.file_stem().unwrap_or_default().to_string_lossy();
        Self {
            file: file.display().to_string(),
            title: title.chars().take(MAX_TITLE).collect(),
            thumbnail: None,
            date,
            time: Time::constant(18, 0, 0, 0),
            month: date.first_of_month(),
            export,
            stage: Stage::Editing,
            error: None,
        }
    }
}

#[derive(Default)]
pub(crate) struct YouTube {
    open: bool,
    /// Read when the window first opens.
    store: Option<Store>,
    form: Option<Form>,
    sign_in: Option<Job<Account>>,
    sign_in_url: String,
    key_id: String,
    key_secret: String,
    error: Option<String>,
    picking: Option<(Pick, Receiver<Option<PathBuf>>)>,
    /// Closing the app was asked for during an upload.
    quitting: bool,
    quit: bool,
}

/// The UTC time of `date` and `time` on this computer's clock.
fn publish_at(date: Date, time: Time, zone: TimeZone, now: &Zoned) -> Option<String> {
    let at = DateTime::from_parts(date, time).to_zoned(zone).ok()?;
    (at > *now).then(|| at.timestamp().strftime("%Y-%m-%dT%H:%M:%SZ").to_string())
}

fn american() -> bool {
    rust_i18n::locale().starts_with("en")
}

fn time_text(time: Time) -> String {
    let format = if american() { "%-I:%M %p" } else { "%H:%M" };
    time.strftime(format).to_string()
}

fn month_text(date: Date) -> String {
    let months = t!("youtube.months");
    let name = months.split(' ').nth(date.month() as usize - 1);
    format!("{} {}", name.unwrap_or_default(), date.year())
}

fn date_text(date: Date) -> String {
    let (days, months) = (t!("youtube.days"), t!("youtube.months"));
    let name = |names: &str, index: i8| {
        let name = names.split(' ').nth(index as usize);
        name.unwrap_or_default().to_owned()
    };
    let weekday = name(&days, date.weekday().to_sunday_zero_offset());
    let month = name(&months, date.month() - 1);
    let (day, year) = (date.day(), date.year());
    if american() {
        format!("{weekday}, {month} {day}, {year}")
    } else {
        format!("{weekday} {day} {month} {year}")
    }
}

fn calendar(ui: &mut egui::Ui, month: &mut Date, chosen: &mut Date, today: Date) {
    let first_day = if american() {
        Weekday::Sunday
    } else {
        Weekday::Monday
    };
    ui.horizontal(|ui| {
        let back = egui::Button::new("<");
        if ui.add_enabled(*month > today, back).clicked() {
            *month = month.saturating_sub(1.month());
        }
        ui.add_sized([150.0, 18.0], egui::Label::new(month_text(*month)));
        if ui.button(">").clicked() {
            *month = month.saturating_add(1.month());
        }
    });
    egui::Grid::new("youtube_calendar")
        .spacing([4.0, 4.0])
        .show(ui, |ui| {
            let names = t!("youtube.days");
            let names: Vec<&str> = names.split(' ').collect();
            for column in 0..7 {
                let day = (first_day.to_sunday_zero_offset() + column) % 7;
                ui.weak(*names.get(day as usize).unwrap_or(&""));
            }
            ui.end_row();
            let lead = month.weekday().since(first_day);
            for _ in 0..lead {
                ui.label("");
            }
            for day in 1..=month.days_in_month() {
                let date = month.with().day(day).build().unwrap_or(*month);
                let button = egui::Button::new(day.to_string())
                    .min_size(egui::vec2(28.0, 0.0))
                    .selected(date == *chosen);
                if ui.add_enabled(date >= today, button).clicked() {
                    *chosen = date;
                }
                if (lead + day) % 7 == 0 {
                    ui.end_row();
                }
            }
        });
}

fn categories() -> [(u32, std::borrow::Cow<'static, str>); 15] {
    [
        (20, t!("youtube.category_gaming")),
        (24, t!("youtube.category_entertainment")),
        (23, t!("youtube.category_comedy")),
        (22, t!("youtube.category_people")),
        (1, t!("youtube.category_film")),
        (10, t!("youtube.category_music")),
        (17, t!("youtube.category_sports")),
        (28, t!("youtube.category_science")),
        (26, t!("youtube.category_howto")),
        (27, t!("youtube.category_education")),
        (25, t!("youtube.category_news")),
        (2, t!("youtube.category_cars")),
        (15, t!("youtube.category_pets")),
        (19, t!("youtube.category_travel")),
        (29, t!("youtube.category_nonprofits")),
    ]
}

fn visibility_text(visibility: Visibility) -> std::borrow::Cow<'static, str> {
    match visibility {
        Visibility::Public => t!("youtube.public"),
        Visibility::Unlisted => t!("youtube.unlisted"),
        Visibility::Private => t!("youtube.private"),
        Visibility::Scheduled => t!("youtube.scheduled"),
    }
}

impl YouTube {
    fn show_window(&mut self, file: &Path, export: Option<Arc<Mutex<ExportProgress>>>) {
        self.store.get_or_insert_with(Store::load);
        self.open = true;
        // An upload under way is not thrown away for another.
        if !self.busy() {
            self.form = Some(Form::new(file, export));
        }
    }

    /// Whether closing the app must wait for the user's word.
    pub(crate) fn holds_quit(&self) -> bool {
        self.busy() && !self.quit
    }

    pub(crate) fn ask_before_quit(&mut self) {
        (self.open, self.quitting) = (true, true);
    }

    fn busy(&self) -> bool {
        let stage = self.form.as_ref().map(|f| &f.stage);
        matches!(stage, Some(Stage::Uploading(_) | Stage::Armed))
    }

    fn save(&mut self) {
        if let Some(store) = &self.store {
            self.error = store.save().err();
        }
    }

    fn pick(&mut self, ctx: &egui::Context, pick: Pick) {
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let dialog = rfd::FileDialog::new();
            let dialog = match pick {
                Pick::Key => dialog.add_filter("json", &["json"]),
                Pick::Video => dialog.add_filter("video", &["mp4", "mov", "mkv", "webm", "avi"]),
                Pick::Thumbnail => dialog.add_filter("jpg, png", &["jpg", "jpeg", "png"]),
            };
            let _ = tx.send(dialog.pick_file());
            ctx.request_repaint();
        });
        self.picking = Some((pick, rx));
    }

    fn picked(&mut self, pick: Pick, path: PathBuf) {
        match (pick, &mut self.form) {
            (Pick::Key, _) => {
                let text = std::fs::read_to_string(&path).unwrap_or_default();
                match Client::from_json(&text) {
                    Some(client) => self.set_client(client),
                    None => self.error = Some(t!("youtube.wrong_key_file").into_owned()),
                }
            }
            (Pick::Video, _) => self.form = Some(Form::new(&path, None)),
            (Pick::Thumbnail, Some(form)) => {
                let size = std::fs::metadata(&path).map_or(0, |m| m.len());
                if size > MAX_THUMBNAIL_BYTES {
                    form.error = Some(t!("youtube.thumbnail_too_big").into_owned());
                } else {
                    form.thumbnail = Some(path);
                }
            }
            (Pick::Thumbnail, None) => {}
        }
    }

    fn set_client(&mut self, client: Client) {
        if let Some(store) = &mut self.store {
            store.client = Some(client);
            store.account = None;
        }
        self.key_id.clear();
        self.key_secret.clear();
        self.save();
    }

    fn poll(&mut self, ctx: &egui::Context) {
        if let Some((pick, rx)) = &self.picking {
            let pick = *pick;
            match rx.try_recv() {
                Ok(chosen) => {
                    self.picking = None;
                    if let Some(path) = chosen {
                        self.picked(pick, path);
                    }
                }
                Err(TryRecvError::Disconnected) => self.picking = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        if let Some(result) = self.sign_in.as_ref().and_then(Job::poll) {
            self.sign_in = None;
            match result {
                Ok(account) => {
                    if let Some(store) = &mut self.store {
                        store.account = Some(account);
                    }
                    self.save();
                }
                Err(error) => self.error = Some(error),
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        let Some(form) = &mut self.form else {
            return;
        };
        if let Stage::Uploading(job) = &form.stage
            && let Some(result) = job.poll()
        {
            form.stage = match result {
                Ok(uploaded) => Stage::Done(uploaded),
                Err(error) => {
                    crate::crash_log::note("youtube", &error);
                    form.error = Some(error);
                    Stage::Editing
                }
            };
        }
        let over = form.export.as_ref().and_then(|export| {
            let export = export.lock().unwrap();
            export.done.then(|| export.error.is_none())
        });
        match over {
            Some(true) => {
                form.export = None;
                if matches!(form.stage, Stage::Armed) {
                    self.start_upload(ctx);
                }
            }
            Some(false) => {
                form.export = None;
                form.stage = Stage::Editing;
                form.error = Some(t!("youtube.export_failed").into_owned());
            }
            None => {}
        }
    }

    /// What is wrong with the form, or the video to upload.
    fn video(&self) -> Result<Video, String> {
        let (Some(form), Some(store)) = (&self.form, &self.store) else {
            return Err(String::new());
        };
        let options = store.options.clone();
        let title = form.title.trim();
        let tags = youtube::tags(&options.tags);
        let file = PathBuf::from(form.file.trim());
        let wrong = if title.is_empty() {
            Some(t!("youtube.error_no_title"))
        } else if title.chars().count() > MAX_TITLE {
            Some(t!("youtube.error_long_title", max = MAX_TITLE))
        } else if options.description.len() > MAX_DESCRIPTION_BYTES {
            Some(t!(
                "youtube.error_long_description",
                max = MAX_DESCRIPTION_BYTES
            ))
        } else if [title, &options.description]
            .iter()
            .any(|t| t.contains(['<', '>']))
        {
            Some(t!("youtube.error_brackets"))
        } else if youtube::tags_length(&tags) > MAX_TAGS {
            Some(t!("youtube.error_long_tags", max = MAX_TAGS))
        } else if form.export.is_none() && !file.is_file() {
            Some(t!("youtube.error_no_file"))
        } else {
            None
        };
        if let Some(wrong) = wrong {
            return Err(wrong.into_owned());
        }
        let publish_at = match options.visibility {
            Visibility::Scheduled => Some(
                publish_at(form.date, form.time, TimeZone::system(), &Zoned::now())
                    .ok_or_else(|| t!("youtube.error_past").into_owned())?,
            ),
            _ => None,
        };
        Ok(Video {
            file,
            title: title.to_owned(),
            options,
            publish_at,
            thumbnail: form.thumbnail.clone(),
        })
    }

    fn start_upload(&mut self, ctx: &egui::Context) {
        let video = self.video();
        let signed_in = self
            .store
            .as_ref()
            .and_then(|s| s.client.clone().zip(s.account.clone()));
        self.save();
        let Some(form) = &mut self.form else {
            return;
        };
        form.error = None;
        form.stage = match (video, signed_in) {
            (Err(error), _) => {
                form.error = Some(error);
                Stage::Editing
            }
            (_, None) => Stage::Editing,
            (Ok(_), _) if form.export.is_some() => Stage::Armed,
            (Ok(video), Some((client, account))) => {
                Stage::Uploading(Job::start(ctx, move |cancel, progress| {
                    let servers = Servers::default();
                    youtube::upload(&client, &account, &video, &servers, cancel, progress)
                }))
            }
        };
    }

    fn sign_in(&mut self, ctx: &egui::Context, client: Client) {
        self.error = None;
        match SignIn::new(client, Servers::default()) {
            Ok(sign_in) => {
                self.sign_in_url = sign_in.url.clone();
                ctx.open_url(egui::OpenUrl::new_tab(&sign_in.url));
                self.sign_in = Some(Job::start(ctx, move |cancel, _| sign_in.finish(cancel)));
            }
            Err(error) => self.error = Some(error),
        }
    }

    fn sign_out(&mut self, ctx: &egui::Context) {
        if let Some(account) = self.store.as_mut().and_then(|s| s.account.take()) {
            // Forgotten here at once, whatever Google answers.
            drop(Job::start(ctx, move |_, _| {
                youtube::revoke(&account, &Servers::default())
            }));
        }
        self.save();
    }

    pub(crate) fn show(&mut self, ctx: &egui::Context) {
        self.poll(ctx);
        if self.busy() || self.sign_in.is_some() {
            ctx.request_repaint_after(LOOK_EVERY);
        }
        if !self.open {
            return;
        }
        let mut open = true;
        egui::Window::new(t!("youtube.title"))
            .id(egui::Id::new("youtube"))
            .open(&mut open)
            .resizable(false)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.content_rect().center())
            .show(ctx, |ui| {
                ui.set_width(WIDTH);
                let height = (ctx.content_rect().height() - 120.0).max(200.0);
                egui::ScrollArea::vertical()
                    .max_height(height)
                    .min_scrolled_height(height)
                    .show(ui, |ui| self.contents(ui));
            });
        // An upload goes on with its window closed; the menu brings it back.
        if !open {
            self.open = false;
            self.quitting = false;
            self.sign_in = None;
            self.error = None;
            self.save();
        }
    }

    fn contents(&mut self, ui: &mut egui::Ui) {
        if self.quitting {
            self.quit_question(ui);
        }
        let store = self.store.get_or_insert_with(Store::load);
        match (store.client.clone(), store.account.clone()) {
            (None, _) => self.setup(ui),
            (Some(client), None) => self.signed_out(ui, client),
            (Some(_), Some(account)) => {
                self.account_row(ui, &account);
                ui.separator();
                self.upload_section(ui);
            }
        }
        if let Some(error) = &self.error {
            ui.colored_label(theme::ERROR, error);
        }
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.weak(t!("youtube.agree"));
            ui.hyperlink_to(t!("youtube.terms"), TERMS);
            ui.weak("·");
            ui.hyperlink_to(t!("youtube.privacy"), PRIVACY);
        });
    }

    fn quit_question(&mut self, ui: &mut egui::Ui) {
        if !self.busy() {
            self.quitting = false;
            return;
        }
        ui.colored_label(egui::Color32::YELLOW, t!("youtube.quit_question"));
        ui.horizontal(|ui| {
            if ui.button(t!("youtube.keep_uploading")).clicked() {
                self.quitting = false;
            }
            if ui.button(t!("youtube.quit_anyway")).clicked() {
                self.quit = true;
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
        });
        ui.separator();
    }

    fn setup(&mut self, ui: &mut egui::Ui) {
        ui.label(t!("youtube.setup_intro"));
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.label("1.");
            ui.hyperlink_to(t!("youtube.setup_key"), KEY_PAGE);
        });
        ui.label(t!("youtube.setup_key_hint"));
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.label("2.");
            ui.hyperlink_to(t!("youtube.setup_api"), API_PAGE);
        });
        ui.label(t!("youtube.setup_api_hint"));
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label("3.");
            let button = egui::Button::new(t!("youtube.setup_file"));
            if ui.add_enabled(self.picking.is_none(), button).clicked() {
                self.pick(ui.ctx(), Pick::Key);
            }
        });
        ui.collapsing(t!("youtube.setup_paste"), |ui| {
            egui::Grid::new("youtube_key")
                .num_columns(2)
                .show(ui, |ui| {
                    ui.label(t!("youtube.client_id"));
                    ui.text_edit_singleline(&mut self.key_id);
                    ui.end_row();
                    ui.label(t!("youtube.client_secret"));
                    ui.add(egui::TextEdit::singleline(&mut self.key_secret).password(true));
                    ui.end_row();
                });
            let client = Client::new(&self.key_id, &self.key_secret);
            let save = egui::Button::new(t!("youtube.setup_save"));
            if ui.add_enabled(client.is_some(), save).clicked()
                && let Some(client) = client
            {
                self.set_client(client);
            }
        });
        ui.add_space(4.0);
        ui.weak(t!("youtube.setup_safe"));
    }

    fn signed_out(&mut self, ui: &mut egui::Ui, client: Client) {
        if self.sign_in.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(t!("youtube.signing_in"));
            });
            ui.horizontal(|ui| {
                if ui.button(t!("youtube.copy_link")).clicked() {
                    ui.ctx().copy_text(self.sign_in_url.clone());
                }
                if ui.button(t!("common.cancel")).clicked() {
                    self.sign_in = None;
                }
            });
            return;
        }
        ui.label(t!("youtube.sign_in_intro"));
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if ui.button(t!("youtube.sign_in")).clicked() {
                self.sign_in(ui.ctx(), client);
            }
            if ui.button(t!("youtube.other_key")).clicked()
                && let Some(store) = &mut self.store
            {
                store.client = None;
            }
        });
    }

    fn account_row(&mut self, ui: &mut egui::Ui, account: &Account) {
        ui.horizontal(|ui| {
            ui.label(t!("youtube.channel"));
            ui.strong(&account.channel);
            let out = egui::Button::new(t!("youtube.sign_out"));
            if ui.add_enabled(!self.busy(), out).clicked() {
                self.sign_out(ui.ctx());
            }
        });
    }

    fn upload_section(&mut self, ui: &mut egui::Ui) {
        let form = self
            .form
            .get_or_insert_with(|| Form::new(Path::new(""), None));
        match &form.stage {
            Stage::Editing => self.edit_section(ui),
            Stage::Armed => {
                ui.strong(form.title.trim());
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(t!("youtube.armed"));
                });
                if ui.button(t!("youtube.edit_again")).clicked() {
                    form.stage = Stage::Editing;
                }
            }
            Stage::Uploading(job) => {
                ui.strong(form.title.trim());
                let share = f32::from_bits(job.share.load(Ordering::Relaxed));
                ui.add(
                    egui::ProgressBar::new(share)
                        .show_percentage()
                        .animate(true),
                );
                if job.waiting.load(Ordering::Relaxed) {
                    ui.colored_label(egui::Color32::YELLOW, t!("youtube.reconnecting"));
                } else {
                    ui.weak(t!("youtube.uploading_hint"));
                }
                if ui.button(t!("youtube.cancel_upload")).clicked() {
                    job.cancel.store(true, Ordering::Relaxed);
                }
            }
            Stage::Done(_) => self.done_section(ui),
        }
    }

    fn done_section(&mut self, ui: &mut egui::Ui) {
        let (Some(form), Some(store)) = (&mut self.form, &self.store) else {
            return;
        };
        let Stage::Done(uploaded) = &form.stage else {
            return;
        };
        ui.strong(form.title.trim());
        let text = match store.options.visibility {
            Visibility::Scheduled => t!(
                "youtube.done_scheduled",
                date = date_text(form.date),
                time = time_text(form.time)
            ),
            _ => t!("youtube.done"),
        };
        ui.colored_label(egui::Color32::from_rgb(110, 205, 120), format!("✔ {text}"));
        if let Some(error) = &uploaded.thumbnail_error {
            let text = t!("youtube.thumbnail_failed", error = error);
            ui.colored_label(egui::Color32::YELLOW, text);
        }
        let link = format!("https://youtu.be/{}", uploaded.id);
        ui.horizontal(|ui| {
            if ui.button(t!("youtube.copy_video_link")).clicked() {
                ui.ctx().copy_text(link.clone());
            }
            ui.hyperlink_to(
                t!("youtube.open_studio"),
                format!("https://studio.youtube.com/video/{}/edit", uploaded.id),
            );
        });
        if ui.button(t!("youtube.another")).clicked() {
            *form = Form::new(Path::new(""), None);
        }
    }

    fn edit_section(&mut self, ui: &mut egui::Ui) {
        let mut pick = None;
        let picking = self.picking.is_some();
        let (Some(form), Some(store)) = (&mut self.form, &mut self.store) else {
            return;
        };
        let options = &mut store.options;
        ui.horizontal(|ui| {
            ui.label(t!("youtube.file"));
            if form.export.is_some() {
                ui.label(RichText::new(t!("youtube.file_exporting")).weak());
                return;
            }
            let name = Path::new(&form.file).file_name().unwrap_or_default();
            ui.add(egui::Label::new(name.to_string_lossy()).truncate())
                .on_hover_text(&form.file);
            let browse = egui::Button::new(t!("export.browse"));
            if ui.add_enabled(!picking, browse).clicked() {
                pick = Some(Pick::Video);
            }
        });
        ui.add_space(4.0);
        ui.label(t!("youtube.video_title"));
        ui.add(egui::TextEdit::singleline(&mut form.title).desired_width(f32::INFINITY));
        ui.label(t!("youtube.description"));
        ui.add(
            egui::TextEdit::multiline(&mut options.description)
                .desired_rows(4)
                .desired_width(f32::INFINITY),
        );
        ui.label(t!("youtube.tags"));
        ui.add(
            egui::TextEdit::singleline(&mut options.tags)
                .hint_text(t!("youtube.tags_hint"))
                .desired_width(f32::INFINITY),
        );
        ui.add_space(6.0);
        egui::Grid::new("youtube_options")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                ui.label(t!("youtube.category"));
                let categories = categories();
                let current = categories.iter().find(|c| c.0 == options.category);
                egui::ComboBox::from_id_salt("youtube_category")
                    .width(200.0)
                    .selected_text(current.map_or("", |c| &c.1))
                    .show_ui(ui, |ui| {
                        for (id, name) in &categories {
                            ui.selectable_value(&mut options.category, *id, name.as_ref());
                        }
                    });
                ui.end_row();

                ui.label(t!("youtube.thumbnail"));
                ui.horizontal(|ui| {
                    let choose = egui::Button::new(t!("export.browse"));
                    if ui.add_enabled(!picking, choose).clicked() {
                        pick = Some(Pick::Thumbnail);
                    }
                    match &form.thumbnail {
                        Some(path) => {
                            let name = path.file_name().unwrap_or_default().to_string_lossy();
                            let remove = ui.button(t!("youtube.remove")).clicked();
                            ui.add(egui::Label::new(name).truncate());
                            if remove {
                                form.thumbnail = None;
                            }
                        }
                        None => {
                            ui.weak(t!("youtube.thumbnail_auto"));
                        }
                    }
                });
                ui.end_row();

                ui.label(t!("youtube.visibility"));
                egui::ComboBox::from_id_salt("youtube_visibility")
                    .width(200.0)
                    .selected_text(visibility_text(options.visibility))
                    .show_ui(ui, |ui| {
                        for choice in [
                            Visibility::Public,
                            Visibility::Scheduled,
                            Visibility::Unlisted,
                            Visibility::Private,
                        ] {
                            let text = visibility_text(choice);
                            ui.selectable_value(&mut options.visibility, choice, text);
                        }
                    });
                ui.end_row();
            });
        if options.visibility == Visibility::Scheduled {
            ui.group(|ui| {
                let today = Zoned::now().date();
                calendar(ui, &mut form.month, &mut form.date, today);
                ui.horizontal(|ui| {
                    ui.strong(date_text(form.date));
                    egui::ComboBox::from_id_salt("youtube_time")
                        .width(90.0)
                        .selected_text(time_text(form.time))
                        .show_ui(ui, |ui| {
                            for quarter in 0..96i8 {
                                let time = Time::constant(quarter / 4, quarter % 4 * 15, 0, 0);
                                ui.selectable_value(&mut form.time, time, time_text(time));
                            }
                        });
                    ui.weak(t!("youtube.local_time"));
                });
            });
        }
        ui.add_space(4.0);
        ui.checkbox(&mut options.notify_subscribers, t!("youtube.notify"));
        ui.checkbox(&mut options.made_for_kids, t!("youtube.for_kids"));
        ui.checkbox(&mut options.paid_promotion, t!("youtube.paid"));
        ui.checkbox(&mut options.altered_content, t!("youtube.altered"))
            .on_hover_text(t!("youtube.altered_hint"));
        ui.add_space(6.0);
        if let Some(error) = &form.error {
            ui.colored_label(theme::ERROR, error);
        }
        let text = match (form.export.is_some(), options.visibility) {
            (true, _) => t!("youtube.upload_after_export"),
            (_, Visibility::Scheduled) => t!("youtube.upload_and_schedule"),
            _ => t!("youtube.upload"),
        };
        let upload = egui::Button::new(RichText::new(text).color(egui::Color32::WHITE))
            .fill(theme::ACCENT_FILL);
        if ui.add(upload).clicked() {
            self.start_upload(ui.ctx());
        }
        if let Some(pick) = pick {
            self.pick(ui.ctx(), pick);
        }
    }
}

impl VenturiApp {
    /// Opens the window for the video in `file`, or an empty one.
    pub(crate) fn open_youtube(&mut self, file: &Path) {
        self.youtube.show_window(file, None);
    }

    /// As `open_youtube`, for the file the export under way writes.
    pub(crate) fn open_youtube_for_export(&mut self, file: &Path) {
        let export = self.export.as_ref().map(|state| state.progress.clone());
        self.youtube.show_window(file, export);
    }
}

#[cfg(test)]
#[path = "tests/youtube_window.rs"]
mod tests;
