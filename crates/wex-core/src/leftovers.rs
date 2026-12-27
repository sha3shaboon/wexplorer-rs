//! Windows' own shell pop-ups that are left over once wexplorer is the
//! shell. The Store-app host (`ShellAppRuntime.exe`) starts Windows' shell
//! experience hosts, which can still show their quick settings, action
//! center, calendar, toast banners and volume pop-up on their own. wexplorer
//! draws every one of those itself, so in shell mode any window those
//! hosts show is a leftover, and the shell hides it.

/// The programs whose windows wexplorer replaces wholesale.
pub const HOSTS: &[&str] = &["ShellExperienceHost.exe", "ShellHost.exe"];

/// The class of Windows' modern pop-ups, its toast banner among them.
pub const CORE_WINDOW: &str = "Windows.UI.Core.CoreWindow";

/// The self-test's stand-in for a leftover pop-up (any program).
pub const STAND_IN_CLASS: &str = "WexStandInSystemPopup";

/// A window that has just been shown.
#[derive(Debug, Clone, Copy)]
pub struct Shown<'a> {
    /// The image name of its process (`ShellExperienceHost.exe`).
    pub process: &'a str,
    pub class: &'a str,
    pub title: &'a str,
    /// Top-level (no parent window).
    pub top_level: bool,
    /// Its size in pixels.
    pub width: i32,
    pub height: i32,
    /// Its screen's scale (1.0 at 96 DPI).
    pub scale: f32,
    /// Its right and bottom edges sit within a toast's margin of its
    /// screen's work area corner (bottom right, or bottom left right to left).
    pub at_corner: bool,
}

/// Whether `w` has the shape of Windows' toast banner, in any language:
/// a modern pop-up from a program in Windows' own folder, banner-sized
/// (about 364 by 100 to 400 DIP), at the work area's corner. Whatever
/// shows it, the shell's own toasts already showed the message.
pub fn is_toast_banner(w: &Shown) -> bool {
    if w.class != CORE_WINDOW || !w.at_corner {
        return false;
    }
    let p = w.process.replace('/', "\\").to_ascii_lowercase();
    let windows_own = p.contains("\\windows\\systemapps\\") || p.contains("\\windows\\system32\\");
    let scale = if w.scale > 0.0 { w.scale } else { 1.0 };
    let (dw, dh) = (w.width as f32 / scale, w.height as f32 / scale);
    windows_own && (300.0..=420.0).contains(&dw) && (48.0..=480.0).contains(&dh)
}

/// Whether `w` is a leftover to hide. `replaced`: the shell draws these
/// pop-ups now (shell mode, with the option on). `banners`: Windows' toast
/// banner is recognised and hidden too (M26 can turn that off).
pub fn is_leftover(w: &Shown, replaced: bool, banners: bool) -> bool {
    if !replaced || !w.top_level || w.width <= 1 || w.height <= 1 {
        return false;
    }
    if w.class == STAND_IN_CLASS || (banners && is_toast_banner(w)) {
        return true;
    }
    let name = w.process.rsplit(['\\', '/']).next().unwrap_or(w.process);
    HOSTS.iter().any(|h| h.eq_ignore_ascii_case(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(process: &str, class: &str) -> Shown<'static> {
        let leak = |s: &str| -> &'static str { Box::leak(s.to_owned().into_boxed_str()) };
        Shown {
            process: leak(process),
            class: leak(class),
            title: "",
            top_level: true,
            width: 300,
            height: 200,
            scale: 1.0,
            at_corner: false,
        }
    }

    #[test]
    fn leftovers() {
        assert!(is_leftover(&w(r"C:\Windows\SystemApps\X\ShellExperienceHost.exe", "Windows.UI.Core.CoreWindow"), true, true));
        assert!(is_leftover(&w("shellhost.exe", "ControlCenterWindow"), true, true));
        assert!(!is_leftover(&w("ShellExperienceHost.exe", "Windows.UI.Core.CoreWindow"), false, true));
        assert!(!is_leftover(&w("notepad.exe", "Notepad"), true, true));
        assert!(!is_leftover(&w("TextInputHost.exe", "Windows.UI.Core.CoreWindow"), true, true));
        assert!(is_leftover(&w("wexplorer.exe", STAND_IN_CLASS), true, true));
        let mut child = w("ShellHost.exe", "x");
        child.top_level = false;
        assert!(!is_leftover(&child, true, true));
        let mut tiny = w("ShellHost.exe", "x");
        tiny.width = 0;
        assert!(!is_leftover(&tiny, true, true));
    }

    #[test]
    fn toast_banner_by_shape_in_any_language() {
        let host = r"C:\Windows\SystemApps\MicrosoftWindows.Client.CBS_cw5n1h2txyewy\SomeNewHost.exe";
        // 364 x 152 DIP at 150 %, at the corner, any title.
        let banner = Shown { title: "Nouvelle notification", width: 546, height: 228, scale: 1.5, at_corner: true, ..w(host, CORE_WINDOW) };
        assert!(is_toast_banner(&banner));
        assert!(is_leftover(&banner, true, true));
        assert!(!is_leftover(&banner, true, false), "off when its guard is hidden");
        assert!(!is_leftover(&banner, false, true));
        // Not at the corner, too big, or not Windows' own: kept.
        assert!(!is_toast_banner(&Shown { at_corner: false, ..banner }));
        assert!(!is_toast_banner(&Shown { width: 1200, ..banner }));
        let store_app = r"C:\Program Files\WindowsApps\Some.App\App.exe";
        assert!(!is_toast_banner(&Shown { process: store_app, ..banner }));
        assert!(!is_toast_banner(&Shown { class: "Chrome_WidgetWin_1", ..banner }));
    }
}
