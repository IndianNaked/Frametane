//! Newer builds, published on GitHub: found, downloaded beside the running one
//! and swapped with it once it has closed. The build replaced stays in
//! `previous-build`, ready to run.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::Duration;

use sha2::{Digest, Sha256};

/// Goes up with every release: the N of its tag, `windows-<version>-N`.
pub(crate) const BUILD: u32 = 10;

const REPOSITORY: &str = "IndianNaked/Frametane";
const GITHUB_API: &str = "https://api.github.com";
const PROGRAM: &str = "frametane.exe";
const PREVIOUS: &str = "previous-build";
const WORK: &str = ".update";
const PACKAGE: &str = "package.zip";
/// The argument telling the build started again why it is still the old one.
pub(crate) const FAILED_ARGUMENT: &str = "--update-failed=";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Build {
    version: (u32, u32, u32),
    pub(crate) number: u32,
}

impl Build {
    pub(crate) fn current() -> Self {
        Self::from_tag(&format!("windows-{}-{BUILD}", env!("CARGO_PKG_VERSION")))
            .expect("the version is x.y.z")
    }

    fn from_tag(tag: &str) -> Option<Self> {
        let (version, number) = tag.strip_prefix("windows-")?.split_once('-')?;
        let mut parts = version.split('.').map(|p| p.parse().ok());
        let version = (parts.next()??, parts.next()??, parts.next()??);
        parts.next().is_none().then_some(Self {
            version,
            number: number.parse().ok()?,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Release {
    pub(crate) build: Build,
    /// Lines of "What's new", without their markup.
    pub(crate) news: Vec<String>,
    url: String,
    size: u64,
    sha256: String,
}

pub(crate) fn releases_page() -> String {
    format!("https://github.com/{REPOSITORY}/releases/latest")
}

/// The folder to update: `None` for a build that is not a release package.
pub(crate) fn installed() -> Option<PathBuf> {
    let program = std::env::current_exe().ok()?;
    let folder = program.parent()?;
    let is_release = cfg!(windows)
        && program.file_name()?.eq_ignore_ascii_case(PROGRAM)
        && folder.file_name() != Some(PREVIOUS.as_ref());
    is_release.then(|| folder.to_path_buf())
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        // The tests serve from this computer.
        .https_only(!cfg!(test))
        .user_agent("Frametane")
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_per_read(Some(Duration::from_secs(60)))
        .build()
        .into()
}

/// The latest release, if newer than this build.
pub(crate) fn check() -> Result<Option<Release>, String> {
    let latest = latest_release(GITHUB_API)?;
    Ok(latest.filter(|release| release.build > Build::current()))
}

fn latest_release(api: &str) -> Result<Option<Release>, String> {
    let text = agent()
        .get(format!("{api}/repos/{REPOSITORY}/releases/latest"))
        .header("Accept", "application/vnd.github+json")
        .call()
        .and_then(|mut response| response.body_mut().read_to_string())
        .map_err(|e| e.to_string())?;
    let json = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    Ok(read_release(&json))
}

/// `None` for a release without a package this build can check and install.
fn read_release(json: &serde_json::Value) -> Option<Release> {
    let ours = format!("https://github.com/{REPOSITORY}/releases/download/");
    let build = Build::from_tag(json["tag_name"].as_str()?)?;
    let package = json["assets"].as_array()?.iter().find(|asset| {
        let name = asset["name"].as_str().unwrap_or_default();
        name.starts_with("Frametane-") && name.ends_with("-windows-x64.zip")
    })?;
    let url = package["browser_download_url"].as_str()?;
    let sha256 = package["digest"].as_str()?.strip_prefix("sha256:")?;
    (url.starts_with(&ours) && sha256.len() == 64).then(|| Release {
        build,
        news: news(json["body"].as_str().unwrap_or_default()),
        url: url.to_owned(),
        size: package["size"].as_u64().unwrap_or(0),
        sha256: sha256.to_lowercase(),
    })
}

/// What the release itself brings: the notes repeat older ones after it.
fn news(notes: &str) -> Vec<String> {
    notes
        .lines()
        .map(str::trim)
        .skip_while(|line| *line != "## What's new")
        .skip(1)
        .take_while(|line| !line.starts_with("## ") && !line.starts_with("From build"))
        .filter(|line| !line.is_empty())
        .map(|line| {
            let line = line.strip_prefix("- ").unwrap_or(line);
            line.replace("**", "").replace('`', "")
        })
        .collect()
}

/// A build ready to take the place of the one in `folder`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Staged {
    folder: PathBuf,
    files: PathBuf,
}

/// Downloads `release` beside the build in `folder`; `on_progress(share)` stops
/// it by returning `false`.
pub(crate) fn download(
    release: &Release,
    folder: &Path,
    mut on_progress: impl FnMut(f32) -> bool,
) -> Result<Staged, String> {
    let text = |e: io::Error| e.to_string();
    let work = folder.join(WORK);
    fs::create_dir_all(&work).map_err(text)?;
    // Another window may be updating the same folder.
    let lock = File::create(work.join("lock")).map_err(text)?;
    lock.try_lock().map_err(|e| e.to_string())?;
    let files = work.join("new");
    if files.exists() {
        fs::remove_dir_all(&files).map_err(text)?;
    }
    fs::create_dir(&files).map_err(text)?;

    let package = work.join(PACKAGE);
    let response = agent()
        .get(&release.url)
        .call()
        .map_err(|e| e.to_string())?;
    let mut body = response.into_body().into_reader();
    let mut file = File::create(&package).map_err(text)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1 << 18];
    let mut done = 0u64;
    loop {
        let read = body.read(&mut buffer).map_err(text)?;
        if read == 0 {
            break;
        }
        done += read as u64;
        if done > release.size || !on_progress(done as f32 / release.size as f32) {
            break;
        }
        hasher.update(&buffer[..read]);
        file.write_all(&buffer[..read]).map_err(text)?;
    }
    file.sync_all().map_err(text)?;
    drop(file);
    let hash: String = hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if done != release.size || hash != release.sha256 {
        let _ = fs::remove_file(&package);
        return Err(t!("update.damaged").into_owned());
    }
    extract(&work)?;
    let _ = fs::remove_file(&package);
    let files = package_root(&files).ok_or_else(|| t!("update.damaged").into_owned())?;
    Ok(Staged {
        folder: folder.to_path_buf(),
        files,
    })
}

/// With the tar of Windows, which reads zip files too.
fn extract(work: &Path) -> Result<(), String> {
    let system = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    let mut tar = Command::new(Path::new(&system).join(r"System32\tar.exe"));
    // Relative names: tar misreads some characters of a full path.
    tar.args(["-xf", PACKAGE, "-C", "new"])
        .current_dir(work)
        .stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        tar.creation_flags(CREATE_NO_WINDOW);
    }
    let output = tar.output().map_err(|e| format!("tar.exe: {e}"))?;
    if output.status.success() {
        return Ok(());
    }
    Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
}

/// The package holds a single folder with the program in it.
fn package_root(files: &Path) -> Option<PathBuf> {
    let mut entries = fs::read_dir(files).ok()?.flatten();
    let root = entries.next()?.path();
    (entries.next().is_none() && root.join(PROGRAM).is_file()).then_some(root)
}

/// Swaps the staged files with the ones in use, which Windows lets move but not
/// overwrite. All of them or none.
fn install(staged: &Staged) -> io::Result<()> {
    let previous = staged.folder.join(PREVIOUS);
    if previous.exists() {
        fs::remove_dir_all(&previous)?;
    }
    fs::create_dir(&previous)?;
    let mut names: Vec<_> = fs::read_dir(&staged.files)?
        .map(|entry| Ok(entry?.file_name()))
        .collect::<io::Result<_>>()?;
    // The program last: interrupted before it, the old one still starts.
    names.sort_by_key(|name| (name == PROGRAM, name.clone()));

    let mut moved: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut swap = || {
        for name in &names {
            let place = staged.folder.join(name);
            if place.exists() {
                let kept = previous.join(name);
                vv_core::patiently(|| fs::rename(&place, &kept))?;
                moved.push((place.clone(), kept));
            }
            let new = staged.files.join(name);
            vv_core::patiently(|| fs::rename(&new, &place))?;
            moved.push((new, place));
        }
        Ok(())
    };
    let result = swap();
    if result.is_err() {
        for (from, to) in moved.iter().rev() {
            let _ = vv_core::patiently(|| fs::rename(to, from));
        }
    } else {
        let _ = fs::remove_dir_all(staged.folder.join(WORK));
    }
    result
}

/// What to install once the window has closed, and the arguments to start with.
static ON_EXIT: Mutex<Option<(Staged, Vec<PathBuf>)>> = Mutex::new(None);

pub(crate) fn install_on_exit(staged: Staged, arguments: Vec<PathBuf>) {
    *ON_EXIT.lock().unwrap() = Some((staged, arguments));
}

/// To call last: starts the build again, new or, on an error, still the old one.
pub(crate) fn finish() {
    let Some((staged, mut arguments)) = ON_EXIT.lock().unwrap().take() else {
        return;
    };
    if let Err(error) = install(&staged) {
        arguments.push(format!("{FAILED_ARGUMENT}{error}").into());
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Console::{
            STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, SetStdHandle,
        };
        // Inherited, the new build would write in the log of this one.
        for stream in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
            // SAFETY: a plain call.
            unsafe { SetStdHandle(stream, std::ptr::null_mut()) };
        }
    }
    let _ = Command::new(staged.folder.join(PROGRAM))
        .args(arguments)
        .current_dir(&staged.folder)
        .spawn();
}

#[cfg(test)]
#[path = "tests/update.rs"]
mod tests;
