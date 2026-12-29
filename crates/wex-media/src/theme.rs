//! The look and the settings: wexplorer's config file (the user's, else the
//! machine's), drawn in wexplorer's colours (the wallpaper's colour the
//! shell found, else Windows' accent) and Windows' light or dark mode.

use std::path::PathBuf;

use wex_core::config::{Config, Theme};
use windows::Win32::System::Registry::HKEY_CURRENT_USER;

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

/// The config as written (the user's file, else the machine's, else defaults).
pub fn load(path: Option<&std::path::Path>) -> Config {
    let own = path.map(|p| p.to_path_buf()).unwrap_or_else(config_file);
    let text = std::fs::read_to_string(&own).or_else(|_| {
        if path.is_none() {
            std::fs::read_to_string(machine_config_file())
        } else {
            Err(std::io::ErrorKind::NotFound.into())
        }
    });
    text.ok().and_then(|t| Config::from_toml(&t).ok()).unwrap_or_else(|| Config::default().sanitized())
}

/// The theme to draw with: apps' light or dark mode, high contrast, the
/// shell's colour source.
pub fn resolve(raw: &Config) -> (Config, Theme) {
    // The language (M27) first: right to left follows it.
    let _ = wex_win::lang::apply(&raw.shell.language);
    let mut sys = wex_win::access::system();
    if let Some(b) = reg_binary(r"Software\wexplorer", "WallpaperColor") {
        if b.len() >= 3 {
            sys.look.wallpaper_color = Some(wex_core::Color::rgba(b[0] as f32 / 255.0, b[1] as f32 / 255.0, b[2] as f32 / 255.0, 1.0));
        }
    }
    let cfg = wex_core::access::effective(raw, &sys);
    let theme = wex_core::access::files_theme(&cfg);
    wex_win::gfx::apply_shape(&theme);
    (cfg, theme)
}

/// Save one `[media]` setting in the user's config file (the line alone:
/// comments and other lines stay).
pub fn save(path: Option<&std::path::Path>, key: &str, value: &str) {
    let file = path.map(|p| p.to_path_buf()).unwrap_or_else(config_file);
    let text = std::fs::read_to_string(&file).or_else(|_| std::fs::read_to_string(machine_config_file())).unwrap_or_default();
    let next = wex_core::config::set_value(&text, "media", key, value);
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(&file, next);
}

fn reg_binary(path: &str, name: &str) -> Option<Vec<u8>> {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{RegGetValueW, RRF_RT_REG_BINARY};
    let (p, n) = (wex_win::util::wide(path), wex_win::util::wide(name));
    let mut buf = vec![0u8; 64];
    let mut len = buf.len() as u32;
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(p.as_ptr()),
            PCWSTR(n.as_ptr()),
            RRF_RT_REG_BINARY,
            None,
            Some(buf.as_mut_ptr() as *mut _),
            Some(&mut len),
        )
        .ok()
        .ok()?;
    }
    buf.truncate(len as usize);
    Some(buf)
}
