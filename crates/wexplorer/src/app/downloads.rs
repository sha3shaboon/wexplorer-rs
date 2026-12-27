//! The download manager (M23) in the shell: wex-downloads.exe tells the
//! controller how its downloads are going and when one finishes. The
//! island shows them, its taskbar button fills up, and a toast offers to
//! open the file or show it in its folder. The palette's `download <link>`
//! and Start start it.

use wex_core::i18n::tr;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, FindWindowW, IsWindow, SendMessageTimeoutW, ASFW_ANY, SMTO_ABORTIFHUNG, WM_COPYDATA,
};
use windows_core::PCWSTR;

use wex_core::downloads::{self as dl, Finished, Progress};

use super::log;
use super::shell::Shell;

/// The toasts' app: ours, like the capture toasts.
pub const LOCAL_APP: &str = "wexplorer.downloads";
/// How long a paused island stays after the last download moved.
const PAUSED_STAYS: f64 = 300.0;

#[derive(Default)]
pub struct State {
    pub progress: Option<Progress>,
    /// When something last moved (the paint clock).
    pub moved: f64,
    pub finished: u32,
}

impl State {
    /// Whether the island shows the downloads now.
    pub fn live(&self, now: f64) -> bool {
        let Some(p) = &self.progress else { return false };
        if !unsafe { IsWindow(Some(HWND(p.hwnd as *mut _))) }.as_bool() {
            return false;
        }
        p.active > 0 || (p.paused && now - self.moved < PAUSED_STAYS)
    }

    /// The taskbar button of `hwnd` fills up: 0..1, `None` for a size not
    /// known, and whether it is paused.
    pub fn bar_for(&self, hwnd: u64, now: f64) -> Option<(Option<f32>, bool)> {
        let p = self.progress.as_ref().filter(|p| p.hwnd == hwnd)?;
        self.live(now).then(|| (p.fraction(), p.paused && p.active == 0))
    }
}

/// The download manager, next to wexplorer.exe.
pub fn exe() -> std::path::PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("wex-downloads.exe"))).unwrap_or_else(|| "wex-downloads.exe".into())
}

fn window() -> Option<HWND> {
    let class: Vec<u16> = dl::WINDOW_CLASS.encode_utf16().chain(Some(0)).collect();
    unsafe { FindWindowW(PCWSTR(class.as_ptr()), PCWSTR::null()) }.ok().filter(|h| !h.0.is_null())
}

/// Tell the download manager something (pause or resume all, show).
fn tell(kind: usize) -> bool {
    let Some(h) = window() else { return false };
    let cds = COPYDATASTRUCT { dwData: kind, cbData: 0, lpData: std::ptr::null_mut() };
    let mut res = 0usize;
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        SendMessageTimeoutW(h, WM_COPYDATA, WPARAM(0), LPARAM(&cds as *const _ as isize), SMTO_ABORTIFHUNG, 2000, Some(&mut res));
    }
    res != 0
}

impl Shell {
    /// `WM_COPYDATA` from wex-downloads. False when it isn't one of its.
    pub fn downloads_copydata(&mut self, cds: &COPYDATASTRUCT) -> Option<bool> {
        let bytes = super::trayhost::copydata_bytes(cds);
        match cds.dwData {
            dl::COPYDATA_PROGRESS => {
                let p = Progress::decode(bytes)?;
                let now = super::mat::now();
                let moved = self.downloads.progress.as_ref().is_none_or(|o| o.done != p.done || o.active != p.active);
                if p.active > 0 && moved {
                    self.downloads.moved = now;
                }
                let was = self.downloads.live(now);
                self.downloads.progress = Some(p);
                if was != self.downloads.live(now) {
                    log::info(&format!("downloads: {}", if was { "all stopped" } else { "started" }));
                }
                self.island_sync();
                if let Some(w) = &self.island.win {
                    super::shell::invalidate(w.hwnd);
                }
                super::shell::invalidate(self.taskbar.hwnd);
                Some(true)
            }
            dl::COPYDATA_FINISHED => {
                let f = Finished::decode(bytes)?;
                self.downloads.finished += 1;
                log::info(&format!("downloads: finished {} ({} bytes)", f.path, f.size));
                let name = std::path::Path::new(&f.path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                self.show_local_toast_from(
                    LOCAL_APP,
                    tr("Download finished"),
                    &format!("{name} \u{b7} {}", dl::fmt_bytes(f.size)),
                    None,
                    &format!("open:{}", f.path),
                    &[("Open", format!("open:{}", f.path)), ("Show in folder", format!("folder:{}", f.path))],
                );
                Some(true)
            }
            _ => None,
        }
    }

    /// The island's buttons and the palette.
    pub fn downloads_pause_all(&mut self, pause: bool) {
        let ok = tell(if pause { dl::COPYDATA_PAUSE_ALL } else { dl::COPYDATA_RESUME_ALL });
        log::info(&format!("downloads: {} all ({})", if pause { "pause" } else { "resume" }, if ok { "done" } else { "not running" }));
    }

    /// Open the download manager (the running one, or start it), with a
    /// link to add.
    pub fn open_downloads(&mut self, link: Option<&str>) {
        if link.is_none() && tell(dl::COPYDATA_SHOW) {
            return;
        }
        let args = link.map(|l| format!("\"{}\"", l.replace('"', "%22"))).unwrap_or_default();
        let exe = exe();
        log::info(&format!("downloads: starting {}{}", exe.display(), if link.is_some() { " with a link" } else { "" }));
        self.launch(super::launch::request(&exe.to_string_lossy(), &args, super::launch::Origin::Menu));
    }
}
