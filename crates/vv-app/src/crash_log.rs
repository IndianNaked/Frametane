//! What went wrong, written to files that never leave the computer: a log per
//! run, and a report for every panic and every fault in native code.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime};

const RUNS: usize = 10;
const REPORTS: usize = 20;
const DUMPS: usize = 3;
const MAX_LOG: u64 = 5_000_000;
/// A panic repeated by a worker must not fill the folder.
const REPORTS_PER_RUN: usize = 5;
const TAIL: usize = 6000;

struct Run {
    dir: PathBuf,
    log: PathBuf,
}

static RUN: OnceLock<Run> = OnceLock::new();
static WRITTEN: AtomicUsize = AtomicUsize::new(0);

/// Held while the editor runs, and removed when it ends well.
pub(crate) struct Running {
    path: PathBuf,
    _lock: File,
    /// The log of a run that did not end well.
    pub(crate) crashed: Option<PathBuf>,
}

impl Running {
    pub(crate) fn ended(self) {
        note("exit", "closed normally");
        drop(self._lock);
        let _ = std::fs::remove_file(self.path);
    }
}

pub(crate) fn folder() -> Option<PathBuf> {
    Some(vv_core::dirs::app_data()?.join("logs"))
}

/// To call before anything that can fail.
pub(crate) fn start(dir: PathBuf) -> Option<Running> {
    std::fs::create_dir_all(&dir).ok()?;
    let crashed = crashed_runs(&dir);
    thin(&dir, "run-", "log", RUNS);
    thin(&dir, "crash-", "txt", REPORTS);
    thin(&dir, "crash-", "dmp", DUMPS);
    let name = format!("{}-{}", stamp(SystemTime::now()), std::process::id());
    let log = dir.join(format!("run-{name}.log"));
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log)
        .ok()?;
    let path = dir.join(format!("{name}.running"));
    let mut lock = File::create(&path).ok()?;
    let _ = lock.write_all(log.to_string_lossy().as_bytes());
    lock.lock_shared().ok()?;
    #[cfg(windows)]
    native::log_stderr_to(file);
    #[cfg(not(windows))]
    drop(file);
    let _ = RUN.set(Run {
        dir,
        log: log.clone(),
    });
    note("start", &about());
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        before(info);
        let thread = std::thread::current();
        let what = format!(
            "panic in thread '{}': {info}",
            thread.name().unwrap_or("unnamed")
        );
        let trace = std::backtrace::Backtrace::force_capture();
        #[cfg(windows)]
        let trace = format!("{}\n{trace}", native::stack());
        report(&what, &trace.to_string());
    }));
    #[cfg(windows)]
    native::watch_faults();
    Some(Running {
        path,
        _lock: lock,
        crashed,
    })
}

/// A line in the log, unless it is the same as the last one of its `topic`:
/// what is shown on screen can be noted on every frame.
pub(crate) fn note(topic: &'static str, text: &str) {
    static LAST: Mutex<Vec<(&str, String)>> = Mutex::new(Vec::new());
    let Ok(mut last) = LAST.lock() else { return };
    match last.iter_mut().find(|(t, _)| *t == topic) {
        Some((_, old)) if old == text => return,
        Some((_, old)) => text.clone_into(old),
        None => last.push((topic, text.to_owned())),
    }
    drop(last);
    if !text.is_empty() {
        let at = stamp(SystemTime::now());
        let line = format!("[{at} {topic}] {text}\n");
        if let Some(run) = RUN.get()
            && let Ok(mut log) = OpenOptions::new().append(true).open(&run.log)
        {
            let _ = log.write_all(line.as_bytes());
        } else if !cfg!(test) {
            eprint!("{line}");
        }
    }
}

/// To call now and then: something that complains without end starts over.
pub(crate) fn limit_size() {
    if let Some(run) = RUN.get()
        && run.log.metadata().is_ok_and(|m| m.len() > MAX_LOG)
        && let Ok(log) = OpenOptions::new().write(true).open(&run.log)
    {
        let _ = log.set_len(0);
    }
}

/// The newest report, else the newest log, to be shown in its folder.
pub(crate) fn newest() -> Option<PathBuf> {
    let dir = folder()?;
    let newest = |prefix, extension| files(&dir, prefix, extension).pop();
    newest("crash-", "txt").or_else(|| newest("run-", "log"))
}

fn about() -> String {
    format!(
        "Frametane {} build {} on {} {}, process {}",
        env!("CARGO_PKG_VERSION"),
        crate::update::BUILD,
        std::env::consts::OS,
        std::env::consts::ARCH,
        std::process::id()
    )
}

/// Writes a report and returns where. Times are in UTC.
fn report(what: &str, trace: &str) -> Option<PathBuf> {
    let run = RUN.get()?;
    let number = WRITTEN.fetch_add(1, Ordering::Relaxed);
    if number >= REPORTS_PER_RUN {
        return None;
    }
    let at = stamp(SystemTime::now());
    let path = run
        .dir
        .join(format!("crash-{at}-{}-{number}.txt", std::process::id()));
    let mut file = File::create(&path).ok()?;
    let head = format!("{}\n{at} UTC\n\n{what}\n\n{trace}\n", about());
    let _ = file.write_all(head.as_bytes());
    let _ = file.sync_all();
    let log = std::fs::read(&run.log).unwrap_or_default();
    let log = String::from_utf8_lossy(&log[log.len().saturating_sub(TAIL)..]).into_owned();
    let _ = write!(file, "\n--- end of the log ---\n{log}");
    let _ = file.sync_all();
    Some(path)
}

/// The log of the last run whose lock is there but no longer held.
fn crashed_runs(dir: &Path) -> Option<PathBuf> {
    let mut crashed = None;
    for path in files(dir, "", "running") {
        let gone = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)
            .is_ok_and(|file| file.try_lock().is_ok());
        if gone {
            crashed = std::fs::read_to_string(&path).ok().map(PathBuf::from);
            let _ = std::fs::remove_file(&path);
        }
    }
    crashed
}

/// Sorted from the oldest: their names start with the time.
fn files(dir: &Path, prefix: &str, extension: &str) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension().is_some_and(|e| e == extension)
                && path
                    .file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with(prefix))
        })
        .collect();
    files.sort();
    files
}

fn thin(dir: &Path, prefix: &str, extension: &str, keep: usize) {
    let files = files(dir, prefix, extension);
    // One more is about to be added.
    let excess = (files.len() + 1).saturating_sub(keep);
    for path in files.iter().take(excess) {
        let _ = std::fs::remove_file(path);
    }
}

/// "2026-01-31_23-59-58", in UTC.
fn stamp(time: SystemTime) -> String {
    let secs = time
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or(Duration::ZERO)
        .as_secs();
    let (hours, minutes, seconds) = (secs / 3600 % 24, secs / 60 % 60, secs % 60);
    let date = crate::project_manager::date(time);
    format!("{date}_{hours:02}-{minutes:02}-{seconds:02}")
}

#[cfg(windows)]
mod native {
    use std::ffi::c_void;
    use std::fs::File;
    use std::os::windows::ffi::OsStringExt;
    use std::os::windows::io::{AsRawHandle, IntoRawHandle};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicPtr, AtomicU32, Ordering};

    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE, SetStdHandle};
    use windows_sys::Win32::System::Diagnostics::Debug::{
        EXCEPTION_POINTERS, MINIDUMP_EXCEPTION_INFORMATION, MiniDumpWithThreadInfo,
        MiniDumpWriteDump, RtlCaptureStackBackTrace, SetUnhandledExceptionFilter,
    };
    use windows_sys::Win32::System::LibraryLoader::{
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
        GetModuleFileNameW, GetModuleHandleExW,
    };
    use windows_sys::Win32::System::Threading::{
        CreateEventW, GetCurrentProcess, GetCurrentProcessId, GetCurrentThreadId, INFINITE,
        SetEvent, WaitForSingleObject,
    };

    static FAULT: AtomicPtr<EXCEPTION_POINTERS> = AtomicPtr::new(std::ptr::null_mut());
    static THREAD: AtomicU32 = AtomicU32::new(0);
    static ASKED: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
    static DONE: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

    /// Without a console or a redirection the messages would go nowhere.
    pub(super) fn log_stderr_to(log: File) {
        // SAFETY: plain calls; the handle given away is never closed.
        unsafe {
            let current = GetStdHandle(STD_ERROR_HANDLE);
            if current.is_null() || current as isize == -1 {
                SetStdHandle(STD_ERROR_HANDLE, log.into_raw_handle() as HANDLE);
            }
        }
    }

    /// "module.dll+0x1234": found again in the symbols kept with each build.
    fn place(address: *const c_void) -> String {
        let mut module = std::ptr::null_mut();
        let mut name = [0u16; 1024];
        // SAFETY: the address is only looked up, never read.
        let length = unsafe {
            let flags = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS
                | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
            if GetModuleHandleExW(flags, address.cast(), &mut module) == 0 {
                return format!("{address:p}");
            }
            GetModuleFileNameW(module, name.as_mut_ptr(), name.len() as u32)
        };
        let path = PathBuf::from(std::ffi::OsString::from_wide(&name[..length as usize]));
        let file = path.file_name().unwrap_or_default().to_string_lossy();
        format!("{file}+{:#x}", address as usize - module as usize)
    }

    pub(super) fn stack() -> String {
        let mut frames = [std::ptr::null_mut(); 62];
        // SAFETY: the array has room for the count passed.
        let count = unsafe {
            RtlCaptureStackBackTrace(
                0,
                frames.len() as u32,
                frames.as_mut_ptr(),
                std::ptr::null_mut(),
            )
        };
        let places = frames[..count as usize].iter().map(|f| place(*f));
        places.collect::<Vec<_>>().join("\n")
    }

    /// The faulting thread may have no stack left: another one does the work.
    pub(super) fn watch_faults() {
        // SAFETY: events that live as long as the process.
        unsafe {
            let event = || CreateEventW(std::ptr::null(), 0, 0, std::ptr::null());
            ASKED.store(event(), Ordering::Release);
            DONE.store(event(), Ordering::Release);
            if ASKED.load(Ordering::Acquire).is_null() || DONE.load(Ordering::Acquire).is_null() {
                return;
            }
        }
        let watcher = std::thread::Builder::new().name("crash log".into());
        let started = watcher.spawn(|| {
            // SAFETY: the event was made above.
            unsafe { WaitForSingleObject(ASKED.load(Ordering::Acquire), INFINITE) };
            write();
            // SAFETY: as above.
            unsafe { SetEvent(DONE.load(Ordering::Acquire)) };
        });
        if started.is_ok() {
            // SAFETY: the filter only touches statics and events.
            unsafe { SetUnhandledExceptionFilter(Some(filter)) };
        }
    }

    unsafe extern "system" fn filter(info: *const EXCEPTION_POINTERS) -> i32 {
        const CONTINUE_SEARCH: i32 = 0;
        const PATIENCE_MS: u32 = 15_000;
        let first = FAULT
            .compare_exchange(
                std::ptr::null_mut(),
                info.cast_mut(),
                Ordering::AcqRel,
                Ordering::Relaxed,
            )
            .is_ok();
        // SAFETY: the events were made before this was installed.
        unsafe {
            if first {
                THREAD.store(GetCurrentThreadId(), Ordering::Release);
                SetEvent(ASKED.load(Ordering::Acquire));
            }
            WaitForSingleObject(DONE.load(Ordering::Acquire), PATIENCE_MS);
        }
        CONTINUE_SEARCH
    }

    fn write() {
        let info = FAULT.load(Ordering::Acquire);
        // SAFETY: the faulting thread waits, and what it passed stays valid.
        let (code, address) = unsafe {
            let record = &*(*info).ExceptionRecord;
            (record.ExceptionCode as u32, record.ExceptionAddress)
        };
        let meaning = match code {
            0xC000_0005 => "access violation",
            0xC000_00FD => "stack overflow",
            0xC000_001D => "illegal instruction",
            0xC000_0374 => "heap corruption",
            0xE06D_7363 => "C++ exception",
            _ => "exception",
        };
        let thread = THREAD.load(Ordering::Acquire);
        let what = format!(
            "{meaning} ({code:#010x}) at {} in thread {thread}",
            place(address)
        );
        let Some(report) = super::report(&what, "The .dmp file beside this one has the stacks.")
        else {
            return;
        };
        let Ok(dump) = File::create(report.with_extension("dmp")) else {
            return;
        };
        let exception = MINIDUMP_EXCEPTION_INFORMATION {
            ThreadId: thread,
            ExceptionPointers: info,
            ClientPointers: 0,
        };
        // SAFETY: our own process, an open file, and the waiting thread's data.
        unsafe {
            MiniDumpWriteDump(
                GetCurrentProcess(),
                GetCurrentProcessId(),
                dump.as_raw_handle() as HANDLE,
                MiniDumpWithThreadInfo,
                &exception,
                std::ptr::null(),
                std::ptr::null(),
            );
        }
        let _ = dump.sync_all();
    }
}

#[cfg(test)]
#[path = "tests/crash_log.rs"]
mod tests;
