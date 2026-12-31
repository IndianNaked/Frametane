use super::*;
use vv_session::export::ExportError;

fn window(file: &str, export: Option<Arc<Mutex<ExportProgress>>>) -> YouTube {
    YouTube {
        open: true,
        // Never the user's own.
        store: Some(Store::default()),
        form: Some(Form::new(Path::new(file), export)),
        ..Default::default()
    }
}

fn options(window: &mut YouTube) -> &mut youtube::Options {
    &mut window.store.as_mut().unwrap().options
}

#[test]
fn the_local_time_is_sent_as_utc_and_must_be_ahead() {
    let new_york = TimeZone::get("America/New_York").unwrap();
    let now: Zoned = "2027-01-10T12:00[America/New_York]".parse().unwrap();
    let at = |month, hour| {
        let date = jiff::civil::date(2027, month, 10);
        publish_at(date, Time::constant(hour, 30, 0, 0), new_york.clone(), &now)
    };
    assert_eq!(at(1, 18).as_deref(), Some("2027-01-10T23:30:00Z"));
    assert_eq!(at(7, 18).as_deref(), Some("2027-07-10T22:30:00Z"));
    assert_eq!(at(1, 11), None);
}

#[test]
fn a_form_youtube_would_refuse_is_stopped_here() {
    let file = std::env::current_exe().unwrap();
    let mut window = window(&file.display().to_string(), None);
    assert!(window.video().is_ok());
    let form = |window: &mut YouTube, title: &str| {
        window.form.as_mut().unwrap().title = title.into();
    };
    form(&mut window, "  ");
    assert!(window.video().is_err());
    form(&mut window, &"a".repeat(101));
    assert!(window.video().is_err());
    form(&mut window, "a < b");
    assert!(window.video().is_err());
    form(&mut window, &"\u{e8}".repeat(100));
    assert!(window.video().is_ok());
    options(&mut window).tags = "a".repeat(501);
    assert!(window.video().is_err());
    options(&mut window).tags.clear();
    window.form.as_mut().unwrap().file = "missing.mp4".into();
    assert!(window.video().is_err());
}

#[test]
fn an_upload_waits_for_its_export_and_drops_with_it() {
    let progress = Arc::new(Mutex::new(ExportProgress::default()));
    let mut window = window("out.mp4", Some(progress.clone()));
    assert!(window.video().is_ok(), "the file is still to be written");
    window.form.as_mut().unwrap().stage = Stage::Armed;
    let ctx = egui::Context::default();
    window.poll(&ctx);
    assert!(window.holds_quit());
    {
        let mut progress = progress.lock().unwrap();
        progress.done = true;
        progress.error = Some(ExportError::Cancelled);
    }
    window.poll(&ctx);
    let form = window.form.as_ref().unwrap();
    assert!(matches!(form.stage, Stage::Editing) && form.error.is_some());
    assert!(!window.holds_quit());
}
