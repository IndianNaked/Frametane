//! The user's folders: the XDG ones, or their Windows counterparts.

use std::path::{Path, PathBuf};

fn from_env(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
}

/// Not `HOME` on Windows: only some shells set it, and the settings would
/// change with the way Frametane is started.
pub fn home() -> Option<PathBuf> {
    from_env(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
}

/// `$XDG_CONFIG_HOME`, else `~/.config` or `%APPDATA%`.
pub fn config() -> Option<PathBuf> {
    folder("XDG_CONFIG_HOME", ".config", "APPDATA")
}

/// `$XDG_DATA_HOME`, else `~/.local/share` or `%LOCALAPPDATA%`.
pub fn data() -> Option<PathBuf> {
    folder("XDG_DATA_HOME", ".local/share", "LOCALAPPDATA")
}

/// `$XDG_CACHE_HOME`, else `~/.cache` or `%LOCALAPPDATA%`.
pub fn cache() -> Option<PathBuf> {
    folder("XDG_CACHE_HOME", ".cache", "LOCALAPPDATA")
}

/// The name of this app's folder in each of those.
pub const APP: &str = "frametane";
const FORMER: &str = "venturi";

pub fn app_config() -> Option<PathBuf> {
    Some(config()?.join(APP))
}

pub fn app_data() -> Option<PathBuf> {
    Some(data()?.join(APP))
}

pub fn app_cache() -> Option<PathBuf> {
    Some(cache()?.join(APP))
}

/// The first start under the new name takes over the settings, library and
/// caches of Venturi, which keeps its own.
pub fn adopt_former_folders() {
    let mut done = Vec::new();
    for base in [config(), data(), cache()].into_iter().flatten() {
        if done.contains(&base) {
            continue;
        }
        if let Err(e) = adopt(&base.join(FORMER), &base.join(APP)) {
            eprintln!("[dirs] taking over {}: {e}", base.display());
        }
        done.push(base);
    }
}

fn adopt(former: &Path, new: &Path) -> std::io::Result<()> {
    if new.exists() || !former.is_dir() {
        return Ok(());
    }
    // Complete or not at all: a half copy would never be finished.
    let partial = new.with_extension("partial");
    if partial.exists() {
        std::fs::remove_dir_all(&partial)?;
    }
    link_tree(former, &partial)?;
    std::fs::rename(&partial, new)
}

/// Media and models can be many GB: their files are never edited in place,
/// so both folders can hold the same one.
fn link_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    const SMALL: u64 = 1 << 20;
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let (entry, target) = entry.map(|e| (e.path(), to.join(e.file_name())))?;
        let meta = entry.metadata()?;
        if meta.is_dir() {
            link_tree(&entry, &target)?;
        } else if meta.is_file()
            && (meta.len() < SMALL || std::fs::hard_link(&entry, &target).is_err())
        {
            std::fs::copy(&entry, &target)?;
        }
    }
    Ok(())
}

fn folder(xdg: &str, in_home: &str, windows: &str) -> Option<PathBuf> {
    from_env(xdg).or_else(|| {
        if cfg!(windows) {
            from_env(windows)
        } else {
            home().map(|home| home.join(in_home))
        }
    })
}

#[cfg(test)]
#[path = "tests/dirs.rs"]
mod tests;
