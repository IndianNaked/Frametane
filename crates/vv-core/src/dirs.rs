//! The user's folders: the XDG ones, or their Windows counterparts.

use std::path::PathBuf;

fn from_env(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
}

/// Not `HOME` on Windows: only some shells set it, and the settings would
/// change with the way Venturi is started.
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

fn folder(xdg: &str, in_home: &str, windows: &str) -> Option<PathBuf> {
    from_env(xdg).or_else(|| {
        if cfg!(windows) {
            from_env(windows)
        } else {
            home().map(|home| home.join(in_home))
        }
    })
}
