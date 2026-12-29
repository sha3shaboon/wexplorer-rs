//! The look: wexplorer's config file (the user's, else the machine's),
//! drawn in wexplorer's colours. On the secure desktop there is no
//! account yet, so the machine's file decides.

use std::path::{Path, PathBuf};

use wex_core::config::{Config, Theme, ThemeMode};
use wex_core::lock::Look;

pub fn config_file() -> PathBuf {
    std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("wexplorer").join("config.toml")
}

fn machine_config_file() -> PathBuf {
    std::env::var_os("ProgramData")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"))
        .join("wexplorer")
        .join("config.toml")
}

/// The config as written (the given file, else the user's, else the
/// machine's, else defaults).
pub fn load(path: Option<&Path>) -> Config {
    let own = path.map(Path::to_path_buf).unwrap_or_else(config_file);
    let text = std::fs::read_to_string(&own).or_else(|_| {
        if path.is_none() {
            std::fs::read_to_string(machine_config_file())
        } else {
            Err(std::io::ErrorKind::NotFound.into())
        }
    });
    text.ok().and_then(|t| Config::from_toml(&t).ok()).unwrap_or_else(|| Config::default().sanitized())
}

/// What the desktop shows, as the shell saved it beside the config file
/// (the given one's folder, else the account's own).
pub fn look(path: Option<&Path>) -> Option<Look> {
    let own = path.map(Path::to_path_buf).unwrap_or_else(config_file);
    [own.parent().map(Path::to_path_buf), config_file().parent().map(Path::to_path_buf)]
        .into_iter()
        .flatten()
        .find_map(|dir| std::fs::read_to_string(dir.join(Look::FILE)).ok())
        .map(|t| Look::parse(&t))
}

/// The picture behind the lock screen: the desktop's, else Windows' own
/// wallpaper, else Windows' stock picture ("" if there is none).
pub fn wallpaper(look: Option<&Look>) -> String {
    let exists = |p: &str| !p.is_empty() && Path::new(p).is_file();
    if let Some(w) = look.map(|l| l.wallpaper.clone()).filter(|w| exists(w)) {
        return w;
    }
    let windows = crate::sys::desktop_wallpaper();
    if exists(&windows) {
        return windows;
    }
    let stock = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
        .join(r"Web\Wallpaper\Windows\img0.jpg")
        .display()
        .to_string();
    if exists(&stock) {
        stock
    } else {
        String::new()
    }
}

/// The theme to draw with, and the language (right to left follows it):
/// the desktop's colour and mode when the shell saved them.
pub fn resolve(raw: &Config, look: Option<&Look>) -> (Config, Theme) {
    let _ = wex_win::lang::apply(&raw.shell.language);
    let mut sys = wex_win::access::system();
    let mut raw = raw.clone();
    if let Some(l) = look {
        if l.color.is_some() {
            sys.look.wallpaper_color = l.color;
        }
        raw.theme.mode = if l.dark { ThemeMode::Dark } else { ThemeMode::Light };
    }
    let cfg = wex_core::access::effective(&raw, &sys);
    let theme = wex_core::access::files_theme(&cfg);
    wex_win::gfx::apply_shape(&theme);
    (cfg, theme)
}
