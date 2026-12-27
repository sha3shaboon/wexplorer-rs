//! Self-test stage: what a PC goes through in a day (M25).
//!
//! A CI machine can't sleep, and nobody can plug a monitor into it, so this
//! stage gives the shell what Windows gives it at those moments and checks
//! it comes through:
//!
//! * sleep and wake (`WM_POWERBROADCAST`): the clock shows the time now,
//!   even if it was stale, and the taskbar is drawn again;
//! * a change of resolution (a real one, through `ChangeDisplaySettingsExW`,
//!   not saved): the taskbar and the desktop follow the new screen, and
//!   follow it back;
//! * light and dark switched in Windows (the registry values and the
//!   `ImmersiveColorSet` broadcast, as Settings sends them): the shell
//!   follows, and follows back;
//! * unlocking (`WM_WTSSESSION_CHANGE`, as after a lock, a switch to
//!   another user or a remote connection): the clock is fresh again;
//! * low memory: the shell drops the pictures it keeps to draw faster and
//!   draws again without them.
//!
//! Shell mode only: with Explorer there, its taskbar would answer too.

use std::cell::RefCell;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::{
    ChangeDisplaySettingsExW, EnumDisplaySettingsW, CDS_FULLSCREEN, CDS_TYPE, DEVMODEW, DISP_CHANGE_SUCCESSFUL, ENUM_CURRENT_SETTINGS,
    ENUM_DISPLAY_SETTINGS_MODE,
};
use windows::Win32::System::Registry::{RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_DWORD, RRF_RT_REG_DWORD};
use windows::Win32::UI::WindowsAndMessaging::{
    SendMessageTimeoutW, SendMessageW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_POWERBROADCAST, WM_SETTINGCHANGE, WM_WTSSESSION_CHANGE,
};

use wex_core::config::ThemeMode;

use super::log;
use super::selftest::{SelfTest, COMPAT as AFTER, DAILY};
use super::shell::{Mode, Shell};

const PERSONALIZE: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");

#[derive(Default)]
struct Ctx {
    resumes: u32,
    paints: u32,
    returns: u32,
    trims: u32,
    dropped: usize,
    screen: (u32, u32),
    mode: Option<(u32, u32)>,
    theme: Option<ThemeMode>,
    light: Option<(u32, u32)>,
    dark: bool,
}

thread_local! {
    static CTX: RefCell<Ctx> = RefCell::new(Ctx::default());
}

pub fn step(sh: &mut Shell, st: &mut SelfTest) {
    let n = st.step - DAILY;
    match n {
        0 => {
            if sh.mode != Mode::Shell {
                st.goto(AFTER);
                return;
            }
            sh.close_flyout();
            sh.hide_start();
            // A clock left stale by the sleep.
            sh.taskbar.clock = ("00:00".into(), String::new());
            CTX.with(|c| {
                let mut c = c.borrow_mut();
                c.resumes = sh.stats.resumes;
                c.paints = sh.stats.paints;
            });
            unsafe {
                SendMessageW(sh.controller, WM_POWERBROADCAST, Some(WPARAM(0x0004)), Some(LPARAM(0)));
                SendMessageW(sh.controller, WM_POWERBROADCAST, Some(WPARAM(0x0012)), Some(LPARAM(0)));
            }
            st.next();
        }
        1 if st.waited(600) => {
            let (resumes, paints) = CTX.with(|c| (c.borrow().resumes, c.borrow().paints));
            let now = super::taskbar::time_text(windows::Win32::Globalization::TIME_NOSECONDS);
            let clock = sh.taskbar.clock.0.clone();
            st.check(
                "daily_resume_refreshes",
                sh.stats.resumes == resumes + 1 && clock == now && sh.stats.paints > paints,
                format!(
                    "resumes {} -> {}, clock {clock:?} (now {now:?}), {} frames since",
                    resumes,
                    sh.stats.resumes,
                    sh.stats.paints - paints
                ),
            );
            st.shot(sh, "m25-after-resume");
            st.next();
        }
        // A new resolution, as when a screen is swapped or a projector joins.
        2 => {
            let now = current_mode();
            let target = now.and_then(|(w, h)| other_mode(w, h));
            match (now, target) {
                (Some(now), Some(dm)) => {
                    let to = (dm.dmPelsWidth, dm.dmPelsHeight);
                    let r = unsafe { ChangeDisplaySettingsExW(PCWSTR::null(), Some(&dm), None, CDS_FULLSCREEN, None) };
                    if r == DISP_CHANGE_SUCCESSFUL {
                        log::info(&format!("selftest: resolution {}x{} -> {}x{}", now.0, now.1, to.0, to.1));
                        CTX.with(|c| {
                            let mut c = c.borrow_mut();
                            c.screen = now;
                            c.mode = Some(to);
                        });
                        st.next();
                    } else {
                        st.check("daily_resolution_follows", false, format!("ChangeDisplaySettingsEx {}x{}: {r:?}", to.0, to.1));
                        st.goto(DAILY + 5);
                    }
                }
                _ => {
                    log::info("selftest: no other display mode to switch to; the resolution change is not checked");
                    st.goto(DAILY + 5);
                }
            }
        }
        3 => {
            let to = CTX.with(|c| c.borrow().mode).unwrap_or_default();
            let r = sh.taskbar.rect;
            let follows = r.right - r.left == to.0 as i32 && r.bottom == to.1 as i32;
            if follows || st.waited(8000) {
                let desk = sh.desktop.as_ref().map(|d| {
                    let mut r = windows::Win32::Foundation::RECT::default();
                    unsafe {
                        let _ = windows::Win32::UI::WindowsAndMessaging::GetWindowRect(d.hwnd, &mut r);
                    }
                    (r.right - r.left, r.bottom - r.top)
                });
                st.check("daily_resolution_follows", follows, format!("screen {}x{}, taskbar {r:?}, desktop {desk:?}", to.0, to.1));
                st.shot(sh, "m25-new-resolution");
                // Back to the mode in the registry.
                let back = unsafe { ChangeDisplaySettingsExW(PCWSTR::null(), None, None, CDS_TYPE(0), None) };
                log::info(&format!("selftest: resolution restored: {back:?}"));
                st.next();
            }
        }
        4 => {
            let was = CTX.with(|c| c.borrow().screen);
            let r = sh.taskbar.rect;
            let back = r.right - r.left == was.0 as i32 && r.bottom == was.1 as i32;
            if back || st.waited(8000) {
                st.check("daily_resolution_restored", back, format!("screen {}x{}, taskbar {r:?}", was.0, was.1));
                st.next();
            }
        }
        // Light and dark, switched in Windows' settings.
        5 => {
            let (Some(apps), Some(system)) = (read_dword("AppsUseLightTheme"), read_dword("SystemUsesLightTheme")) else {
                log::info("selftest: no light/dark values in the registry; the switch is not checked");
                st.goto(DAILY + 8);
                return;
            };
            let mut raw = sh.cfg_raw.clone();
            CTX.with(|c| {
                let mut c = c.borrow_mut();
                c.theme = Some(raw.theme.mode);
                c.light = Some((apps, system));
                c.dark = sh.cfg.theme.tokens.dark;
            });
            raw.theme.mode = ThemeMode::Auto;
            sh.set_config(raw);
            let flip = u32::from(system == 0);
            write_dword("AppsUseLightTheme", flip);
            write_dword("SystemUsesLightTheme", flip);
            broadcast_color_set();
            st.next();
        }
        6 => {
            let (system, was_dark) = CTX.with(|c| (c.borrow().light.map(|l| l.1).unwrap_or(0), c.borrow().dark));
            // Light for the shell once the system's value says so.
            let want_dark = system != 0;
            let dark = sh.cfg.theme.tokens.dark;
            if dark == want_dark || st.waited(4000) {
                st.check("daily_theme_follows", dark == want_dark, format!("dark {was_dark} -> {dark}, wanted {want_dark}"));
                st.shot(sh, "m25-theme-switched");
                let (apps, system) = CTX.with(|c| c.borrow().light).unwrap_or((0, 0));
                write_dword("AppsUseLightTheme", apps);
                write_dword("SystemUsesLightTheme", system);
                broadcast_color_set();
                st.next();
            }
        }
        7 => {
            let system = CTX.with(|c| c.borrow().light.map(|l| l.1).unwrap_or(0));
            let want_dark = system == 0;
            let dark = sh.cfg.theme.tokens.dark;
            if dark == want_dark || st.waited(4000) {
                st.check("daily_theme_restored", dark == want_dark, format!("dark {dark}, wanted {want_dark}"));
                if let Some(mode) = CTX.with(|c| c.borrow().theme) {
                    let mut raw = sh.cfg_raw.clone();
                    raw.theme.mode = mode;
                    sh.set_config(raw);
                }
                st.next();
            }
        }
        // Unlocked (or switched back to, or connected to remotely).
        8 => {
            sh.taskbar.clock = ("00:00".into(), String::new());
            CTX.with(|c| c.borrow_mut().returns = sh.stats.session_returns);
            unsafe {
                SendMessageW(sh.controller, WM_WTSSESSION_CHANGE, Some(WPARAM(0x7)), Some(LPARAM(0)));
                SendMessageW(sh.controller, WM_WTSSESSION_CHANGE, Some(WPARAM(0x8)), Some(LPARAM(0)));
            }
            st.next();
        }
        9 if st.waited(400) => {
            let returns = CTX.with(|c| c.borrow().returns);
            let now = super::taskbar::time_text(windows::Win32::Globalization::TIME_NOSECONDS);
            let clock = sh.taskbar.clock.0.clone();
            st.check(
                "daily_unlock_refreshes",
                sh.stats.session_returns == returns + 1 && clock == now,
                format!("returns {returns} -> {}, clock {clock:?} (now {now:?})", sh.stats.session_returns),
            );
            st.next();
        }
        // Memory runs low: what is kept to draw faster goes, and the shell
        // draws on without it.
        10 => {
            let trims = sh.stats.memory_trims;
            let dropped = sh.trim_memory("self-test");
            CTX.with(|c| {
                let mut c = c.borrow_mut();
                c.trims = trims;
                c.dropped = dropped;
                c.paints = sh.stats.paints;
            });
            sh.taskbar.invalidate();
            if let Some(h) = sh.desktop.as_ref().map(|d| d.hwnd) {
                super::shell::invalidate(h);
            }
            st.next();
        }
        11 if st.waited(800) => {
            let (trims, dropped, paints) = CTX.with(|c| (c.borrow().trims, c.borrow().dropped, c.borrow().paints));
            st.check(
                "daily_low_memory_trims",
                sh.stats.memory_trims == trims + 1 && sh.stats.paints > paints,
                format!("{dropped} kept pictures dropped; {} frames drawn since", sh.stats.paints - paints),
            );
            st.shot(sh, "m25-after-trim");
            st.next();
        }
        12 => st.goto(AFTER),
        _ => {}
    }
}

fn current_mode() -> Option<(u32, u32)> {
    let mut dm = DEVMODEW { dmSize: std::mem::size_of::<DEVMODEW>() as u16, ..Default::default() };
    unsafe { EnumDisplaySettingsW(PCWSTR::null(), ENUM_CURRENT_SETTINGS, &mut dm) }.as_bool().then_some((dm.dmPelsWidth, dm.dmPelsHeight))
}

/// Another mode of the main display, at least 800 wide, the closest in
/// size to the current one.
fn other_mode(w: u32, h: u32) -> Option<DEVMODEW> {
    let mut best: Option<DEVMODEW> = None;
    for i in 0.. {
        let mut dm = DEVMODEW { dmSize: std::mem::size_of::<DEVMODEW>() as u16, ..Default::default() };
        if !unsafe { EnumDisplaySettingsW(PCWSTR::null(), ENUM_DISPLAY_SETTINGS_MODE(i), &mut dm) }.as_bool() {
            break;
        }
        if (dm.dmPelsWidth, dm.dmPelsHeight) == (w, h) || dm.dmPelsWidth < 800 || dm.dmPelsHeight < 600 || dm.dmBitsPerPel < 24 {
            continue;
        }
        let far = |d: &DEVMODEW| (d.dmPelsWidth as i64 - w as i64).abs() + (d.dmPelsHeight as i64 - h as i64).abs();
        if best.as_ref().is_none_or(|b| far(&dm) < far(b)) {
            best = Some(dm);
        }
    }
    best
}

fn read_dword(name: &str) -> Option<u32> {
    let name = wex_win::util::wide(name);
    let mut v = 0u32;
    let mut len = 4u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PERSONALIZE,
            PCWSTR(name.as_ptr()),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut v as *mut u32 as *mut _),
            Some(&mut len),
        )
    };
    r.is_ok().then_some(v)
}

fn write_dword(name: &str, v: u32) {
    let name = wex_win::util::wide(name);
    unsafe {
        let _ = RegSetKeyValueW(HKEY_CURRENT_USER, PERSONALIZE, PCWSTR(name.as_ptr()), REG_DWORD.0, Some(&v as *const u32 as *const _), 4);
    }
}

/// What Settings sends when light and dark change.
fn broadcast_color_set() {
    unsafe {
        let _ = SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(w!("ImmersiveColorSet").as_ptr() as isize),
            SMTO_ABORTIFHUNG,
            1000,
            None,
        );
    }
}
