//! The look: wexplorer's config file (the user's, else the machine's),
//! drawn in wexplorer's colours. On the secure desktop there is no
//! account yet, so the machine's file decides.

use std::path::{Path, PathBuf};

use wex_core::config::{Config, Theme};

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

/// The theme to draw with, and the language (right to left follows it).
pub fn resolve(raw: &Config) -> (Config, Theme) {
    let _ = wex_win::lang::apply(&raw.shell.language);
    let sys = wex_win::access::system();
    let cfg = wex_core::access::effective(raw, &sys);
    let theme = wex_core::access::files_theme(&cfg);
    (cfg, theme)
}
