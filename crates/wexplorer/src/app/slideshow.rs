//! The wallpaper slideshow and Windows Spotlight on the desktop, which
//! Explorer drove: without it, Windows' own setting stays on one picture.
//! Whoever reads the wallpaper (the desktop, the glass, the lock screen)
//! reads the picture shown now through [`super::desktop::wallpaper_file`].

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use windows::Win32::System::Registry::{HKEY_CURRENT_USER, KEY_READ};
use windows::Win32::UI::Shell::{Common::ITEMIDLIST, SHGetPathFromIDListW};
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

use wex_core::slideshow::{self, IniRoot, Rotation, Source, WindowsBackground};

use super::shell::Shell;
use super::{log, reg};

pub const TIMER_SLIDESHOW: usize = 52;

/// The picture the slideshow shows now ("" when there is none).
static SLIDE: Mutex<String> = Mutex::new(String::new());

/// The slideshow's picture, if one is showing.
pub fn current_slide() -> Option<String> {
    let s = SLIDE.lock().ok()?;
    (!s.is_empty()).then(|| s.clone())
}

fn set_slide(path: &str) {
    if let Ok(mut s) = SLIDE.lock() {
        *s = path.to_string();
    }
}

#[derive(Default)]
pub struct Slides {
    source: Option<Source>,
    rotation: Option<Rotation>,
}

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_default()
}

/// Windows' Personalization > Background.
fn windows_background() -> WindowsBackground {
    let kind = reg::open(HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Explorer\Wallpapers", KEY_READ)
        .and_then(|k| k.dword("BackgroundType"));
    let show = reg::open(HKEY_CURRENT_USER, r"Control Panel\Personalization\Desktop Slideshow", KEY_READ);
    let interval_ms = show.as_ref().and_then(|k| k.dword("Interval"));
    let shuffle = show.as_ref().and_then(|k| k.dword("Shuffle")).map(|v| v != 0);
    let folder = if kind == Some(2) { slideshow_folder() } else { None };
    WindowsBackground { kind, folder, interval_ms, shuffle }
}

/// The folder in slideshow.ini, or Pictures when it can't be read.
fn slideshow_folder() -> Option<String> {
    let ini = Path::new(&env("APPDATA")).join(r"Microsoft\Windows\Themes\slideshow.ini");
    let text = std::fs::read(&ini).ok().map(|b| {
        // Usually UTF-16 with a byte order mark.
        if b.starts_with(&[0xFF, 0xFE]) {
            let w: Vec<u16> = b[2..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            String::from_utf16_lossy(&w)
        } else {
            String::from_utf8_lossy(&b).into_owned()
        }
    });
    let from_ini = text.as_deref().and_then(slideshow::ini_root).and_then(|root| match root {
        IniRoot::Path(p) => Some(p),
        IniRoot::Pidl(mut bytes) => {
            // The list ends in a zero-length item.
            bytes.extend_from_slice(&[0, 0, 0, 0]);
            let mut buf = [0u16; 260];
            let ok = unsafe { SHGetPathFromIDListW(bytes.as_ptr() as *const ITEMIDLIST, &mut buf) }.as_bool();
            let n = buf.iter().position(|&c| c == 0).unwrap_or(0);
            (ok && n > 0).then(|| String::from_utf16_lossy(&buf[..n]))
        }
    });
    from_ini.or_else(|| Some(Path::new(&env("USERPROFILE")).join("Pictures").to_string_lossy().into_owned()))
}

/// Pictures in `dir` and its folders (a few levels, a few thousand files).
fn pictures(dir: &Path, depth: u32, out: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        if out.len() >= 5000 {
            return;
        }
        let Ok(kind) = e.file_type() else { continue };
        let path = e.path();
        if kind.is_dir() {
            if depth > 0 {
                pictures(&path, depth - 1, out);
            }
        } else if slideshow::is_image(&e.file_name().to_string_lossy()) {
            out.push(path.to_string_lossy().into_owned());
        }
    }
}

fn head(path: &Path) -> Vec<u8> {
    let mut buf = vec![0u8; 64 * 1024];
    let n = std::fs::File::open(path).and_then(|mut f| f.read(&mut buf)).unwrap_or(0);
    buf.truncate(n);
    buf
}

/// Spotlight's desktop pictures, and its lock screen's wide ones, that
/// Windows has already downloaded; Windows' own Spotlight picture if none.
fn spotlight_pictures() -> Vec<String> {
    let local = PathBuf::from(env("LOCALAPPDATA")).join("Packages");
    let mut out = Vec::new();
    let mut iris = Vec::new();
    pictures(&local.join(r"MicrosoftWindows.Client.CBS_cw5n1h2txyewy\LocalCache\Microsoft\IrisService"), 3, &mut iris);
    out.extend(iris.into_iter().filter(|p| slideshow::is_spotlight_picture(&head(Path::new(p)))));
    let assets = local.join(r"Microsoft.Windows.ContentDeliveryManager_cw5n1h2txyewy\LocalState\Assets");
    if let Ok(entries) = std::fs::read_dir(&assets) {
        for e in entries.flatten() {
            let big = e.metadata().map(|m| m.len() > 150 * 1024).unwrap_or(false);
            if big && slideshow::is_spotlight_picture(&head(&e.path())) {
                out.push(e.path().to_string_lossy().into_owned());
            }
        }
    }
    if out.is_empty() {
        pictures(&Path::new(&env("WINDIR")).join(r"Web\Wallpaper\Spotlight"), 0, &mut out);
    }
    out
}

fn saved_path() -> PathBuf {
    super::paths::state_dir().join("slideshow.txt")
}

fn seed() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(7)
}

impl Shell {
    /// Work out the wallpaper's source again (at start, when the config
    /// or Windows' wallpaper changes), keeping the rotation if it is the same.
    pub fn slideshow_config(&mut self) {
        let d = &self.cfg.desktop;
        let source = slideshow::source(&d.wallpaper, &d.slideshow, d.slideshow_minutes, d.shuffle, &windows_background());
        if self.slides.source.as_ref() == Some(&source) && self.slides.rotation.is_some() {
            return;
        }
        let minutes = match &source {
            Source::Picture => {
                let was = current_slide().is_some();
                self.slides = Slides { source: Some(source), rotation: None };
                set_slide("");
                unsafe {
                    let _ = KillTimer(Some(self.controller), TIMER_SLIDESHOW);
                }
                if was {
                    self.wallpaper_changed();
                }
                return;
            }
            Source::Slideshow { minutes, .. } => *minutes,
            Source::Spotlight => slideshow::SPOTLIGHT_MINUTES,
        };
        let (files, shuffle) = match &source {
            Source::Slideshow { folder, shuffle, .. } => {
                let mut v = Vec::new();
                pictures(Path::new(&wex_win::util::expand_env(folder)), 3, &mut v);
                (v, *shuffle)
            }
            _ => (spotlight_pictures(), true),
        };
        let saved = std::fs::read_to_string(saved_path()).ok();
        let rotation = Rotation::new(files, shuffle, seed(), saved.as_deref().map(str::trim));
        log::info(&format!("slideshow: {source:?}, {} pictures, every {minutes} min", rotation.len()));
        set_slide(rotation.current().unwrap_or(""));
        self.slides = Slides { source: Some(source), rotation: Some(rotation) };
        unsafe {
            let _ = SetTimer(Some(self.controller), TIMER_SLIDESHOW, minutes.saturating_mul(60_000), None);
        }
        self.wallpaper_changed();
    }

    /// Whether the desktop's menu offers "Next desktop background".
    pub fn slideshow_on(&self) -> bool {
        self.slides.rotation.as_ref().is_some_and(|r| r.len() > 1)
    }

    /// The timer, or "Next desktop background".
    pub fn next_slide(&mut self) {
        let shuffle = match &self.slides.source {
            Some(Source::Slideshow { shuffle, .. }) => *shuffle,
            _ => true,
        };
        let Some(r) = &mut self.slides.rotation else { return };
        let Some(next) = r.advance(shuffle).map(str::to_string) else { return };
        set_slide(&next);
        let _ = std::fs::write(saved_path(), &next);
        self.wallpaper_changed();
    }

    fn wallpaper_changed(&mut self) {
        if let Some(d) = &mut self.desktop {
            d.reload_wallpaper(&self.cfg);
        }
        self.reload_glass();
    }
}
