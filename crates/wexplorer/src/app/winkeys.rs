//! Windows' own Win shortcuts that Explorer used to answer: Win+1..9 on
//! the taskbar's apps, Win+T and Win+B into the taskbar, Win+M and
//! Win+Home, Win+, (peek at the desktop), Win+P and Win+K, Win+I and
//! Win+U, Win+PrtScn, and the Copilot key.

use windows::core::PCWSTR;
use windows::Win32::System::Registry::{RegCloseKey, RegOpenKeyExW, HKEY, HKEY_CLASSES_ROOT, KEY_READ};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, ShowWindowAsync, SW_MINIMIZE};

use wex_core::keys::AppKey;
use wex_core::settings::PageId;
use wex_core::taskbar::NavSection;

use super::flyout::Page;
use super::launch::Origin;
use super::shell::Shell;
use super::{log, tracker};

impl Shell {
    /// Win+n (Shift: a new one, Ctrl: its last window, Alt: its jump
    /// list): the taskbar's nth app, counting from the left.
    pub fn taskbar_app_key(&mut self, slot: u8, how: AppKey) {
        let i = slot as usize;
        let groups = self.groups();
        let Some(g) = groups.get(i).cloned() else { return };
        self.taskbar_nav_end();
        match how {
            AppKey::Open => self.click_group(i, true),
            AppKey::New => self.launch_group(i),
            AppKey::Last => match self.mru.sort(&g.windows).first() {
                Some(&id) => self.activate_window(id),
                None => self.click_group(i, true),
            },
            AppKey::JumpList => {
                let at = self.taskbar.last_layout.as_ref().and_then(|l| l.buttons.get(i).copied()).map(|r| {
                    let p = self.taskbar.to_screen(r);
                    ((p.left + p.right) / 2, (p.top + p.bottom) / 2)
                });
                if let Some(at) = at {
                    self.open_group_menu(i, at);
                }
            }
        }
    }

    pub fn focus_taskbar(&mut self, tray: bool) {
        self.taskbar_focus(if tray { NavSection::Tray } else { NavSection::Apps });
    }

    /// Win+Home: every window but the one in front goes down; again, they
    /// come back.
    pub fn minimize_others(&mut self) {
        if self.restore_shown() {
            return;
        }
        let fg = tracker::id_of(unsafe { GetForegroundWindow() });
        self.desktop_shown = self.model.items().iter().filter(|i| !i.minimized && i.id != fg).map(|i| i.id).collect();
        for &id in &self.desktop_shown {
            unsafe {
                let _ = ShowWindowAsync(tracker::hwnd_of(id), SW_MINIMIZE);
            }
        }
    }

    /// Win+, held: the desktop comes up over the windows (nothing moves),
    /// and goes back down when Win does.
    pub fn peek_desktop(&mut self, on: bool) {
        // The taskbars are topmost, so they stay over it.
        if let Some(d) = &mut self.desktop {
            d.peek(on);
        }
    }

    /// Win+P and Win+K: the displays page of quick settings (project to,
    /// or cast to, a screen).
    pub fn project_page(&mut self) {
        self.open_quick_settings(None, Page::Project);
    }

    /// Win+I (Settings) and Win+U (its Accessibility page).
    pub fn open_settings_key(&mut self, accessibility: bool) {
        self.taskbar_nav_end();
        self.open_settings(accessibility.then_some(PageId::Accessibility));
    }

    /// The Copilot key: Copilot when it is installed, else search.
    pub fn copilot_key(&mut self) {
        if protocol_registered("ms-copilot") {
            log::info("Copilot key: ms-copilot:");
            self.launch_simple("ms-copilot:", "", Origin::Menu);
        } else {
            log::info("Copilot key: no Copilot app; opening search");
            self.show_start(true);
        }
    }
}

/// A URL scheme some app answers (HKCR\<scheme> holds "URL Protocol").
fn protocol_registered(scheme: &str) -> bool {
    let name: Vec<u16> = scheme.encode_utf16().chain(Some(0)).collect();
    let mut key = HKEY::default();
    let ok = unsafe { RegOpenKeyExW(HKEY_CLASSES_ROOT, PCWSTR(name.as_ptr()), Some(0), KEY_READ, &mut key) }.is_ok();
    if ok {
        unsafe {
            let _ = RegCloseKey(key);
        }
    }
    ok
}
