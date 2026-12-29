//! The look and the settings: wexplorer's config file (the user's, else the
//! machine's), drawn in wexplorer's colours and Windows' light or dark mode.

use std::path::{Path, PathBuf};

use wex_core::config::{Config, Theme};
use windows::core::PCWSTR;
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_BINARY};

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

fn wallpaper_color() -> Option<Vec<u8>> {
    let path: Vec<u16> = r"Software\wexplorer".encode_utf16().chain(Some(0)).collect();
    let name: Vec<u16> = "WallpaperColor".encode_utf16().chain(Some(0)).collect();
    let mut buf = [0u8; 16];
    let mut len = buf.len() as u32;
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(path.as_ptr()),
            PCWSTR(name.as_ptr()),
            RRF_RT_REG_BINARY,
            None,
            Some(buf.as_mut_ptr() as *mut _),
            Some(&mut len),
        )
        .ok()
        .ok()?;
    }
    Some(buf[..len as usize].to_vec())
}

/// The theme to draw with: apps' light or dark mode, high contrast, the
/// shell's colour source.
pub fn resolve(raw: &Config) -> (Config, Theme) {
    // The language (M27) first: right to left follows it.
    let _ = wex_win::lang::apply(&raw.shell.language);
    let mut sys = wex_win::access::system();
    if let Some(b) = wallpaper_color().filter(|b| b.len() >= 3) {
        sys.look.wallpaper_color = Some(wex_core::Color::rgba(b[0] as f32 / 255.0, b[1] as f32 / 255.0, b[2] as f32 / 255.0, 1.0));
    }
    let cfg = wex_core::access::effective(raw, &sys);
    let theme = wex_core::access::files_theme(&cfg);
    wex_win::gfx::apply_shape(&theme);
    (cfg, theme)
}

/// Save one setting in the user's config file (the line alone: comments
/// and other lines stay).
pub fn save(path: Option<&Path>, section: &str, key: &str, value: &str) {
    let file = path.map(Path::to_path_buf).unwrap_or_else(config_file);
    let text = std::fs::read_to_string(&file).or_else(|_| std::fs::read_to_string(machine_config_file())).unwrap_or_default();
    let next = wex_core::config::set_value(&text, section, key, value);
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(&file, next);
}
