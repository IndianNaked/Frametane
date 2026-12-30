use super::*;
use vv_media::test_support::TempDir;

const DIR: &str = "FRAMETANE_CRASH_TEST_DIR";
const HOW: &str = "FRAMETANE_CRASH_TEST_HOW";

/// Runs `ends_as_told` alone in a process of its own.
fn run(dir: &Path, how: &str) {
    let done = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "crash_log::tests::ends_as_told"])
        .env(DIR, dir)
        .env(HOW, how)
        .output()
        .unwrap();
    assert_eq!(done.status.success(), how == "well", "{done:?}");
}

#[test]
fn ends_as_told() {
    let Some(dir) = std::env::var_os(DIR) else {
        return;
    };
    let running = start(dir.into()).unwrap();
    note("test", "the last thing before the end");
    match std::env::var(HOW).unwrap().as_str() {
        "well" => running.ended(),
        "killed" => std::process::abort(),
        "fault" => {
            // SAFETY: it is not: the crash is the point.
            unsafe { std::hint::black_box(8 as *const u32).read_volatile() };
        }
        _ => panic!("told to"),
    }
}

fn text(dir: &Path, prefix: &str, extension: &str) -> String {
    let found = files(dir, prefix, extension);
    assert_eq!(found.len(), 1, "{found:?}");
    std::fs::read_to_string(&found[0]).unwrap()
}

#[test]
fn a_run_that_ends_well_leaves_only_its_log() {
    let dir = TempDir::new("vv-crash-well");
    run(&dir, "well");
    assert!(text(&dir, "run-", "log").contains("closed normally"));
    assert_eq!(dir.read_dir().unwrap().count(), 1);
    assert!(crashed_runs(&dir).is_none());
}

#[test]
fn a_panic_is_reported_with_the_log_and_the_stack() {
    let dir = TempDir::new("vv-crash-panic");
    run(&dir, "panic");
    let report = text(&dir, "crash-", "txt");
    assert!(report.contains("told to"), "{report}");
    assert!(report.contains("the last thing before the end"), "{report}");
    #[cfg(windows)]
    assert!(report.contains(".exe+0x"), "{report}");
    assert_eq!(crashed_runs(&dir), files(&dir, "run-", "log").pop());
    assert!(crashed_runs(&dir).is_none(), "told once");
}

#[cfg(windows)]
#[test]
fn a_fault_in_native_code_is_reported_with_a_dump() {
    let dir = TempDir::new("vv-crash-fault");
    run(&dir, "fault");
    let report = text(&dir, "crash-", "txt");
    assert!(report.contains("access violation (0xc0000005)"), "{report}");
    let dump = files(&dir, "crash-", "dmp").pop().unwrap();
    assert!(std::fs::read(dump).unwrap().starts_with(b"MDMP"));
}

#[test]
fn a_run_that_was_killed_is_noticed() {
    let dir = TempDir::new("vv-crash-killed");
    run(&dir, "killed");
    assert!(crashed_runs(&dir).is_some());
}

#[test]
fn only_the_newest_files_stay() {
    let dir = TempDir::new("vv-crash-thin");
    for day in 10..30 {
        std::fs::write(dir.join(format!("run-2026-01-{day}.log")), b"").unwrap();
    }
    thin(&dir, "run-", "log", RUNS);
    let left = files(&dir, "run-", "log");
    assert_eq!(left.len(), RUNS - 1);
    assert!(left[0].ends_with("run-2026-01-21.log"));
}

#[test]
fn times_sort_as_text() {
    let at = SystemTime::UNIX_EPOCH + Duration::from_secs(86_400 + 3_661);
    assert_eq!(stamp(at), "1970-01-02_01-01-01");
}
