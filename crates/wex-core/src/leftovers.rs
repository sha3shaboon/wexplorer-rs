//! Windows' own shell pop-ups that are left over once wexplorer is the
//! shell. The Store-app host (`ShellAppRuntime.exe`) starts Windows' shell
//! experience hosts, which can still show their quick settings, action
//! center, calendar, toast banners and volume pop-up on their own. wexplorer
//! draws every one of those itself, so in shell mode any window those
//! hosts show is a leftover, and the shell hides it.

/// The programs whose windows wexplorer replaces wholesale.
pub const HOSTS: &[&str] = &["ShellExperienceHost.exe", "ShellHost.exe"];

/// Windows' toast banner, by its class and (English) title: whatever
/// program shows it, the shell's own toasts already showed the message.
pub const TOAST_BANNER: (&str, &str) = ("Windows.UI.Core.CoreWindow", "New notification");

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
}

/// Whether `w` is a leftover to hide. `replaced`: the shell draws these
/// pop-ups now (shell mode, with the option on).
pub fn is_leftover(w: &Shown, replaced: bool) -> bool {
    if !replaced || !w.top_level || w.width <= 1 || w.height <= 1 {
        return false;
    }
    if w.class == STAND_IN_CLASS || (w.class, w.title) == TOAST_BANNER {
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
        Shown { process: leak(process), class: leak(class), title: "", top_level: true, width: 300, height: 200 }
    }

    #[test]
    fn leftovers() {
        assert!(is_leftover(&w(r"C:\Windows\SystemApps\X\ShellExperienceHost.exe", "Windows.UI.Core.CoreWindow"), true));
        assert!(is_leftover(&w("shellhost.exe", "ControlCenterWindow"), true));
        assert!(!is_leftover(&w("ShellExperienceHost.exe", "Windows.UI.Core.CoreWindow"), false));
        assert!(!is_leftover(&w("notepad.exe", "Notepad"), true));
        assert!(!is_leftover(&w("TextInputHost.exe", "Windows.UI.Core.CoreWindow"), true));
        assert!(is_leftover(&w("wexplorer.exe", STAND_IN_CLASS), true));
        // Windows' toast banner, from whichever host shows it.
        let banner = Shown { title: TOAST_BANNER.1, ..w("SomeHost.exe", TOAST_BANNER.0) };
        assert!(is_leftover(&banner, true));
        assert!(!is_leftover(&banner, false));
        assert!(!is_leftover(&Shown { title: "Calculator", ..w("SomeHost.exe", TOAST_BANNER.0) }, true));
        let mut child = w("ShellHost.exe", "x");
        child.top_level = false;
        assert!(!is_leftover(&child, true));
        let mut tiny = w("ShellHost.exe", "x");
        tiny.width = 0;
        assert!(!is_leftover(&tiny, true));
    }
}
