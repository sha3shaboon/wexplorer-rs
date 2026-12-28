//! Self-test stage: Explorer's leftover gaps (M31), with two windows of a
//! test client.
//!
//! The Win keys Explorer answered: Win+T walks the taskbar, Win+Home
//! minimizes the others and brings them back, Win+, peeks at the
//! desktop while Win is held, Win+PrtScn saves the screen, Win+I and
//! Win+U open Settings, Win+P the displays page. Touchpad gestures, from
//! frames as a touchpad would report them: three fingers down shows the
//! desktop and down again brings the windows back, a tap opens search,
//! and a gesture set to something else does that. The maximize button's
//! snap layouts on hover, the snap bar while a window is dragged to the
//! top, and shake to minimize the others. The notification area's
//! microphone icon while an app uses it, the eject icon only with a
//! drive in, AutoPlay for a drive that arrives, and the wallpaper
//! slideshow and Spotlight.
//!
//! In shell mode the keys and the mouse go through the hooks as a user's
//! would. In dev mode Explorer owns Win and the mouse hook is not ours,
//! so the keys' commands are called and the pointer steps are left out.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::time::Instant;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    VIRTUAL_KEY, VK_ESCAPE, VK_HOME, VK_I, VK_LWIN, VK_OEM_COMMA, VK_P, VK_RIGHT, VK_SNAPSHOT, VK_T, VK_U,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FlashWindowEx, IsIconic, IsWindowVisible, PostMessageW, ShowWindowAsync, DBT_DEVICEARRIVAL, FLASHWINFO, FLASHW_TIMERNOFG, FLASHW_TRAY,
    HTCAPTION, SW_RESTORE, WM_CLOSE,
};

use wex_core::appbar::{AppBarMsg, ABM_GETAUTOHIDEBAR, ABM_GETSTATE, ABS_AUTOHIDE};
use wex_core::config::{Config, DesktopConfig, Edge, Indicator, SwitcherConfig};
use wex_core::gestures::{Action, Contact, Gesture, GesturesConfig, Kind};
use wex_core::hardware::Arrival;
use wex_core::keys::Command;
use wex_core::settings::PageId;
use wex_core::taskbar::NavKey;
use wex_win::backdrop;

use super::hardware::DevBroadcastVolume;
use super::selftest::{key_event, send, SelfTest, AFTER, M31};
use super::selftest_desk::{play, In};
use super::shell::{Mode, Shell};
use super::snapping::Opened;
use super::sysactions::bring_to_front;
use super::{log, reg, slideshow, tracker};

const CLIENTS: usize = 2;
const APP: &str = "C:#wex-selftest#wex-selftest.exe";

#[derive(Default)]
struct Ctx {
    wins: Vec<HWND>,
    /// The shake step began (it waits for the title bar to be reachable).
    shake_ready: bool,
    shake_at: Option<Instant>,
    nav_at: Option<usize>,
    shots_before: Vec<PathBuf>,
    /// Auto-hide: the work area before, and how often the bar had come up.
    work_before: Option<wex_core::geom::PxRect>,
    reveals: u32,
    folders_before: usize,
    pictures: Option<PathBuf>,
    /// Settings to put back: as written, and in use.
    desktop_was: Option<(DesktopConfig, DesktopConfig)>,
    switcher_was: Option<(SwitcherConfig, SwitcherConfig)>,
    gestures_was: Option<(GesturesConfig, GesturesConfig)>,
    mic_key: Option<String>,
}

thread_local! {
    static CTX: RefCell<Ctx> = RefCell::new(Ctx::default());
}

fn ctx<R>(f: impl FnOnce(&mut Ctx) -> R) -> R {
    CTX.with(|c| f(&mut c.borrow_mut()))
}

/// A setting changed as the Settings window changes it: in the config as
/// written and in the one in use. The shell rebuilds the one in use from
/// the written one (when the wallpaper's colour changes, say), so a change
/// to the one in use alone would not last.
fn set(sh: &mut Shell, f: impl Fn(&mut Config)) {
    f(&mut sh.cfg_raw);
    f(&mut sh.cfg);
}

/// Whether the desktop shows `slide`, and what it shows. In dev mode
/// Explorer keeps the desktop: the glass (drawn from the same picture) is
/// all of ours there is.
fn shows(sh: &Shell, slide: &str) -> (bool, String) {
    match &sh.desktop {
        Some(d) => {
            (d.wallpaper_path() == slide && d.wallpaper_ready(), format!("desktop {:?}, ready {}", d.wallpaper_path(), d.wallpaper_ready()))
        }
        None => {
            let glass = super::desktop::wallpaper_file(&sh.cfg);
            (glass == slide, format!("no desktop of ours; glass from {glass:?}"))
        }
    }
}

fn hooked(sh: &Shell) -> bool {
    sh.mode == Mode::Shell && sh.hook_installed()
}

/// Win plus `vk` through the hook, or the command it sends without one.
fn win_key(sh: &mut Shell, vk: VIRTUAL_KEY, cmd: Command) {
    if hooked(sh) {
        send(&[key_event(VK_LWIN, false), key_event(vk, false), key_event(vk, true), key_event(VK_LWIN, true)]);
    } else {
        sh.key_command(cmd);
    }
}

/// A key on its own (the taskbar has the keyboard after Win+T).
fn plain(sh: &mut Shell, vk: VIRTUAL_KEY, cmd: Command) {
    if hooked(sh) {
        send(&[key_event(vk, false), key_event(vk, true)]);
    } else {
        sh.key_command(cmd);
    }
}

fn find(sh: &Shell) -> Vec<HWND> {
    tracker::enumerate(sh.own_pid).into_iter().filter(|h| tracker::class_name(*h) == "WexTestTile").collect()
}

fn iconic(h: HWND) -> bool {
    unsafe { IsIconic(h).as_bool() }
}

fn fingers(n: u32, x: f32, y: f32) -> Vec<Contact> {
    (0..n).map(|i| Contact { id: i, x: x + i as f32 * 0.08, y }).collect()
}

/// `n` fingers moved by (dx, dy) pad widths, then lifted.
fn swipe(n: u32, dx: f32, dy: f32) -> Vec<(u64, Vec<Contact>)> {
    let mut v: Vec<(u64, Vec<Contact>)> = (0..=10u64)
        .map(|s| {
            let f = s as f32 / 10.0;
            (s * 8, fingers(n, 0.3 + dx * f, 0.3 + dy * f))
        })
        .collect();
    v.push((88, Vec::new()));
    v
}

fn tap(n: u32) -> Vec<(u64, Vec<Contact>)> {
    vec![(0, fingers(n, 0.4, 0.4)), (60, fingers(n, 0.405, 0.4)), (120, fingers(n, 0.405, 0.4)), (150, Vec::new())]
}

fn pictures_in(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir).map(|rd| rd.flatten().map(|e| e.path()).collect()).unwrap_or_default()
}

/// A small 24-bit BMP of one colour.
fn write_bmp(path: &Path, rgb: (u8, u8, u8)) -> std::io::Result<()> {
    let (w, h) = (64u32, 36u32);
    let row = (w * 3).div_ceil(4) * 4;
    let size = 54 + row * h;
    let mut b = Vec::with_capacity(size as usize);
    b.extend_from_slice(b"BM");
    b.extend_from_slice(&size.to_le_bytes());
    b.extend_from_slice(&[0, 0, 0, 0]);
    b.extend_from_slice(&54u32.to_le_bytes());
    b.extend_from_slice(&40u32.to_le_bytes());
    b.extend_from_slice(&w.to_le_bytes());
    b.extend_from_slice(&h.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&24u16.to_le_bytes());
    b.extend_from_slice(&[0; 24]);
    for _ in 0..h {
        for _ in 0..w {
            b.extend_from_slice(&[rgb.2, rgb.1, rgb.0]);
        }
        b.resize(b.len() + (row - w * 3) as usize, 0);
    }
    std::fs::write(path, b)
}

fn close(h: HWND) {
    unsafe {
        let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
}

/// A point on `h`'s title bar that the pointer would grab `h` by: on top
/// there, and its caption.
fn caption_point(sh: &Shell, h: HWND) -> Option<(i32, i32)> {
    let r = backdrop::visible_bounds(h)?;
    [14, 8, 20].into_iter().find_map(|dy| {
        (r.left + 60..(r.left + 260).min(r.right - 160))
            .step_by(10)
            .map(|x| (x, r.top + dy))
            .find(|p| super::windrag::hit_at(*p, sh.own_pid) == Some((h, Some(HTCAPTION))))
    })
}

/// What is at `h`'s title bar instead of it, for a failure's detail.
fn over_caption(sh: &Shell, h: HWND) -> String {
    let Some(r) = backdrop::visible_bounds(h) else { return "no bounds".into() };
    let p = (r.left + 90, r.top + 14);
    match super::windrag::hit_at(p, sh.own_pid) {
        Some((w, hit)) => format!("at {p:?}: {:?} {:?} (hit {hit:?})", tracker::class_name(w), tracker::title(w)),
        None => format!("at {p:?}: nothing"),
    }
}

/// The maximize button of `h`, found as the pointer would find it.
fn max_button(sh: &Shell, h: HWND) -> Option<(i32, i32)> {
    let r = backdrop::visible_bounds(h)?;
    (r.top + 4..r.top + 40).step_by(4).find_map(|y| {
        (r.left.max(r.right - 260)..r.right)
            .rev()
            .step_by(3)
            .find(|x| super::windrag::max_button_at((*x, y), sh.own_pid) == Some(h))
            .map(|x| (x, y))
    })
}

fn has_view(sh: &Shell, kind: Indicator) -> Option<String> {
    sh.hardware_views().into_iter().find(|v| v.kind == kind).map(|v| v.tooltip)
}

pub fn step(sh: &mut Shell, st: &mut SelfTest) {
    let s = st.step - M31;
    match s {
        0 => {
            ctx(|c| *c = Ctx::default());
            for _ in 0..CLIENTS {
                st.start_client("tile");
            }
            st.next();
        }
        1 => {
            let found = find(sh);
            if found.len() >= CLIENTS && st.waited(1200) {
                ctx(|c| c.wins = found[..CLIENTS].to_vec());
                bring_to_front(found[0]);
                st.next();
            } else if st.waited(20_000) {
                st.check("m31_windows_open", false, format!("{} test windows after 20 s", found.len()));
                st.goto(M31 + 31);
            }
        }
        // Win+T: the taskbar has the keyboard.
        2 if st.waited(800) => {
            win_key(sh, VK_T, Command::FocusTaskbar);
            st.next();
        }
        3 if st.waited(700) => {
            let at = sh.taskbar.nav.map(|n| n.index);
            st.check("win_t_focuses_the_taskbar", at.is_some(), format!("{:?}", sh.taskbar.nav));
            ctx(|c| c.nav_at = at);
            plain(sh, VK_RIGHT, Command::TaskbarNav(NavKey::Next));
            st.next();
        }
        4 if st.waited(600) => {
            let (was, now) = (ctx(|c| c.nav_at), sh.taskbar.nav.map(|n| n.index));
            st.check("taskbar_arrow_moves_focus", now.is_some() && now != was, format!("{was:?} -> {now:?}"));
            plain(sh, VK_ESCAPE, Command::TaskbarNav(NavKey::Leave));
            st.next();
        }
        5 if st.waited(600) => {
            st.check("taskbar_escape_gives_the_keyboard_back", sh.taskbar.nav.is_none(), format!("{:?}", sh.taskbar.nav));
            if let Some(&h) = ctx(|c| c.wins.first().copied()).as_ref() {
                bring_to_front(h);
            }
            st.next();
        }
        // Win+Home: the others go down, and come back.
        6 if st.waited(700) => {
            win_key(sh, VK_HOME, Command::MinimizeOthers);
            st.next();
        }
        7 if st.waited(1200) => {
            let w = ctx(|c| c.wins.clone());
            st.check(
                "win_home_minimizes_the_others",
                !iconic(w[0]) && iconic(w[1]),
                format!("front {}, other {}", iconic(w[0]), iconic(w[1])),
            );
            win_key(sh, VK_HOME, Command::MinimizeOthers);
            st.next();
        }
        8 if st.waited(1200) => {
            let w = ctx(|c| c.wins.clone());
            st.check("win_home_again_brings_them_back", !iconic(w[1]), format!("other minimized: {}", iconic(w[1])));
            // Win+,: held down, the desktop is over the windows.
            if hooked(sh) {
                play(vec![In::KeyDown(VK_LWIN), In::KeyDown(VK_OEM_COMMA), In::KeyUp(VK_OEM_COMMA), In::Wait(1500), In::KeyUp(VK_LWIN)]);
            } else {
                sh.key_command(Command::PeekStart);
            }
            st.next();
        }
        9 if st.waited(800) => {
            // In dev mode Explorer keeps the desktop, and peeking is its own.
            if sh.desktop.is_some() {
                let on = sh.desktop.as_ref().is_some_and(|d| d.peeking());
                st.check("win_comma_peeks_at_the_desktop", on, "");
            } else {
                log::info("m31: no desktop of ours (dev mode): the Win+, peek is left out");
            }
            if !hooked(sh) {
                sh.key_command(Command::PeekEnd);
            }
            st.next();
        }
        10 if st.waited(1400) => {
            if let Some(d) = &sh.desktop {
                st.check("letting_go_of_win_ends_the_peek", !d.peeking(), "");
            }
            // Win+PrtScn: the screen, saved.
            let dir = super::snip::screenshots_dir(&sh.cfg.capture);
            ctx(|c| c.shots_before = pictures_in(&dir));
            win_key(sh, VK_SNAPSHOT, Command::ScreenshotSave);
            st.next();
        }
        11 if st.waited(2500) => {
            let dir = super::snip::screenshots_dir(&sh.cfg.capture);
            let before = ctx(|c| std::mem::take(&mut c.shots_before));
            let new: Vec<PathBuf> = pictures_in(&dir).into_iter().filter(|p| !before.contains(p)).collect();
            let size = new.first().and_then(|p| wex_win::gfx::decode_image(&p.to_string_lossy(), wex_win::gfx::DecodeFit::Original).ok());
            st.check(
                "win_prtscn_saves_the_screen",
                size.as_ref().is_some_and(|i| i.width >= 640 && i.height >= 400),
                format!("{new:?} {:?}", size.map(|i| (i.width, i.height))),
            );
            for p in new {
                let _ = std::fs::remove_file(p);
            }
            let toasts: Vec<HWND> = sh.quick.toasts.iter().filter(|t| t.n.app == super::snip::LOCAL_APP).map(|t| t.hwnd).collect();
            for h in toasts {
                sh.close_toast(h);
            }
            // Win+I: our Settings.
            win_key(sh, VK_I, Command::Settings);
            st.next();
        }
        12 if st.waited(1500) => {
            st.check("win_i_opens_settings", !sh.settings.is_empty(), format!("{} windows", sh.settings.len()));
            win_key(sh, VK_U, Command::Accessibility);
            st.next();
        }
        13 if st.waited(1500) => {
            let pages: Vec<PageId> = sh.settings.iter().map(|w| w.page).collect();
            st.check("win_u_opens_accessibility", pages.contains(&PageId::Accessibility), format!("{pages:?}"));
            for h in sh.settings.iter().map(|w| w.hwnd).collect::<Vec<_>>() {
                close(h);
            }
            win_key(sh, VK_P, Command::Project);
            st.next();
        }
        14 if st.waited(1200) => {
            st.check("win_p_opens_the_displays_page", sh.flyout_is_open(), "");
            sh.close_flyout();
            st.next();
        }
        // Touchpad: three fingers down shows the desktop, again brings it back.
        15 if st.waited(800) => {
            ctx(|c| c.gestures_was = Some((sh.cfg_raw.gestures.clone(), sh.cfg.gestures.clone())));
            set(sh, |c| c.gestures.enabled = true);
            let g = sh.touchpad_frames(&swipe(3, 0.0, 0.3));
            st.check("three_fingers_down_is_found", g == Some(Gesture { fingers: 3, kind: Kind::Down }), format!("{g:?}"));
            st.next();
        }
        16 if st.waited(1200) => {
            let w = ctx(|c| c.wins.clone());
            st.check(
                "three_fingers_down_shows_the_desktop",
                w.iter().all(|h| iconic(*h)),
                format!("{:?}", w.iter().map(|h| iconic(*h)).collect::<Vec<_>>()),
            );
            sh.touchpad_frames(&swipe(3, 0.0, 0.3));
            st.next();
        }
        17 if st.waited(1200) => {
            let w = ctx(|c| c.wins.clone());
            st.check("three_fingers_down_again_brings_them_back", w.iter().all(|h| !iconic(*h)), "");
            let g = sh.touchpad_frames(&tap(3));
            st.check("three_finger_tap_is_found", g == Some(Gesture { fingers: 3, kind: Kind::Tap }), format!("{g:?}"));
            st.next();
        }
        18 if st.waited(1200) => {
            let open = sh.start.as_ref().is_some_and(|s| unsafe { IsWindowVisible(s.hwnd).as_bool() });
            st.check("three_finger_tap_opens_search", open, "");
            sh.hide_start();
            // Set to something else, it does that.
            set(sh, |c| c.gestures.three_tap = Action::Notifications);
            sh.touchpad_frames(&tap(3));
            st.next();
        }
        19 if st.waited(1200) => {
            st.check("a_gesture_does_what_it_is_set_to", sh.center_is_open(), "three-finger tap set to notifications");
            sh.close_center();
            if let Some((raw, used)) = ctx(|c| c.gestures_was.take()) {
                sh.cfg_raw.gestures = raw;
                sh.cfg.gestures = used;
            }
            if !hooked(sh) {
                log::info("m31: no hooks (dev mode): snap layouts on hover, the snap bar and shake are left out");
                return st.goto(M31 + 25);
            }
            // Snap layouts from resting on the maximize button.
            ctx(|c| c.switcher_was = Some((sh.cfg_raw.switcher.clone(), sh.cfg.switcher.clone())));
            set(sh, |c| {
                c.switcher.snap = true;
                c.switcher.snap_hover = true;
                c.switcher.snap_bar = true;
            });
            sh.windrag_config();
            bring_to_front(ctx(|c| c.wins[0]));
            st.next();
        }
        // In front by now, with the centre gone from over it.
        20 if st.waited(800) => {
            let w = ctx(|c| c.wins.clone());
            match max_button(sh, w[0]) {
                Some((x, y)) => {
                    play(vec![In::Move(x - 40, y + 60), In::Wait(100), In::Move(x, y)]);
                    st.next();
                }
                None => {
                    st.check("snap_hover_finds_the_maximize_button", false, "no HTMAXBUTTON on the test window");
                    st.goto(M31 + 23);
                }
            }
        }
        21 if st.waited(1500) => {
            let opened = sh.snap_flyout.as_ref().map(|f| f.opened);
            st.check("resting_on_maximize_opens_snap_layouts", matches!(opened, Some(Opened::Hover(..))), format!("{opened:?}"));
            st.shot(sh, "31a-snap-hover");
            let r = backdrop::visible_bounds(ctx(|c| c.wins[0])).unwrap_or_default();
            play(vec![In::Move((r.left + r.right) / 2, r.bottom + 200)]);
            st.next();
        }
        22 if st.waited(1500) => {
            st.check("leaving_closes_snap_layouts", sh.snap_flyout.is_none(), "");
            st.next();
        }
        // The snap bar: a window dragged to the top.
        23 => {
            sh.close_snap_flyout();
            let w = ctx(|c| c.wins.clone());
            bring_to_front(w[0]);
            // Another window over its title bar (one an earlier step left
            // open) would be dragged instead: wait for it to be on top.
            let Some((cx, cy)) = caption_point(sh, w[0]) else {
                if st.waited(3000) {
                    st.check(
                        "dragging_to_the_top_shows_the_snap_bar",
                        false,
                        format!("title bar not reachable: {}", over_caption(sh, w[0])),
                    );
                    st.goto(M31 + 25);
                }
                return;
            };
            let Some(r) = backdrop::visible_bounds(w[0]) else { return st.goto(M31 + 25) };
            let (mx, my) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
            let mon = wex_win::window::all_monitors()
                .iter()
                .map(|m| m.bounds)
                .find(|b| mx >= b.left && mx < b.right && my >= b.top && my < b.bottom)
                .unwrap_or(r);
            let top = ((mon.left + mon.right) / 2, mon.top + 6);
            let mut script = vec![In::Move(cx, cy), In::Wait(100), In::Down, In::Wait(150)];
            for k in 1..=12 {
                script.push(In::Move(cx + (top.0 - cx) * k / 12, cy + (top.1 - cy) * k / 12));
                script.push(In::Wait(30));
            }
            script.extend([In::Wait(1600), In::Move(top.0, top.1 + 300), In::Wait(300), In::Up]);
            play(script);
            st.next();
        }
        24 if st.waited(1500) => {
            let opened = sh.snap_flyout.as_ref().map(|f| f.opened);
            st.check(
                "dragging_to_the_top_shows_the_snap_bar",
                matches!(opened, Some(Opened::Bar(..))),
                format!("{opened:?} (drag {})", sh.windrag.note),
            );
            st.shot(sh, "31b-snap-bar");
            st.next();
        }
        25 if st.waited(1600) => {
            if hooked(sh) {
                if !ctx(|c| c.shake_ready) {
                    st.check("the_snap_bar_goes_with_the_drag", sh.snap_flyout.is_none(), "");
                    ctx(|c| c.shake_ready = true);
                    ctx(|c| c.shake_at = Some(Instant::now()));
                }
                // Shake: the others go down.
                set(sh, |c| c.switcher.shake = true);
                let w = ctx(|c| c.wins.clone());
                bring_to_front(w[0]);
                let at = caption_point(sh, w[0]);
                if at.is_none() && ctx(|c| c.shake_at).is_some_and(|t| t.elapsed().as_millis() < 3000) {
                    return;
                }
                if at.is_none() {
                    log::info(&format!("m31: shake: title bar not reachable: {}", over_caption(sh, w[0])));
                }
                if let Some((cx, cy)) = at {
                    let mut script = vec![In::Move(cx, cy), In::Wait(100), In::Down, In::Wait(150)];
                    for k in 0..8 {
                        let x = if k % 2 == 0 { cx + 110 } else { cx - 110 };
                        script.extend([In::Move((x + cx) / 2, cy), In::Wait(30), In::Move(x, cy), In::Wait(30)]);
                    }
                    script.extend([In::Move(cx, cy), In::Wait(200), In::Up]);
                    play(script);
                }
            }
            st.next();
        }
        26 if st.waited(1800) => {
            let w = ctx(|c| c.wins.clone());
            if hooked(sh) {
                st.check(
                    "shaking_a_window_minimizes_the_others",
                    iconic(w[1]) && !iconic(w[0]),
                    format!("other minimized: {}", iconic(w[1])),
                );
                // Every window the shake put down comes back (Files and
                // the terminal too), as a second shake would do: later
                // stages, the idle check among them, start from the
                // desktop as it was.
                if !sh.restore_shown() {
                    unsafe {
                        let _ = ShowWindowAsync(w[1], SW_RESTORE);
                    }
                }
            }
            if let Some((raw, used)) = ctx(|c| c.switcher_was.take()) {
                sh.cfg_raw.switcher = raw;
                sh.cfg.switcher = used;
                sh.windrag_config();
            }
            // The microphone icon while an app uses it.
            set(sh, |c| c.hardware.privacy = true);
            let path = format!(r"{}\microphone\NonPackaged\{APP}", super::privacy::STORE);
            let made = reg::create(windows::Win32::System::Registry::HKEY_CURRENT_USER, &path, false).is_some_and(|(k, _)| {
                k.set_binary("LastUsedTimeStart", &133_000_000_000_000_000u64.to_le_bytes())
                    && k.set_binary("LastUsedTimeStop", &0u64.to_le_bytes())
            });
            ctx(|c| c.mic_key = Some(path));
            // A fresh watcher, so that it watches the key made now.
            sh.island.watcher = None;
            sh.privacy_config();
            st.check("consent_store_written", made, "");
            st.next();
        }
        27 if st.waited(2000) => {
            let tip = has_view(sh, Indicator::Microphone);
            st.check("microphone_icon_while_in_use", tip.as_deref().is_some_and(|t| t.contains("wex-selftest")), format!("{tip:?}"));
            st.shot(sh, "31c-privacy-icon");
            if let Some(p) = ctx(|c| c.mic_key.take()) {
                reg::delete_tree(windows::Win32::System::Registry::HKEY_CURRENT_USER, &p);
            }
            st.next();
        }
        28 if st.waited(2000) => {
            st.check("microphone_icon_goes_when_done", has_view(sh, Indicator::Microphone).is_none(), "");
            // No drive in on the runner: no eject icon.
            let t0 = Instant::now();
            sh.refresh_removable();
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            let shown = has_view(sh, Indicator::Eject).is_some();
            st.check(
                "eject_icon_only_with_a_drive",
                shown == !sh.removable.is_empty() && ms < 2000.0,
                format!("{} drives, icon {shown}, found in {ms:.0} ms", sh.removable.len()),
            );
            // AutoPlay: C: "arrives".
            ctx(|c| c.folders_before = sh.folders.len());
            let b = DevBroadcastVolume::arrived(1 << 2);
            sh.device_change(WPARAM(DBT_DEVICEARRIVAL as usize), LPARAM(&b as *const DevBroadcastVolume as isize));
            st.next();
        }
        29 if st.waited(1500) => {
            let want = sh.autoplay_choice();
            let toast = sh.quick.toasts.iter().find(|t| t.n.toast.launch == "drive:C:\\").map(|t| (t.hwnd, t.n.toast.actions.clone()));
            let opened = sh.folders.len() > ctx(|c| c.folders_before);
            let (ok, detail) = match want {
                Arrival::Ask => {
                    let ok = !sh.toasts_enabled() || toast.as_ref().is_some_and(|(_, a)| a.iter().any(|a| a.arguments == "drive:C:\\"));
                    (ok, format!("asks: toast {:?}", toast.as_ref().map(|(_, a)| a.iter().map(|a| a.content.clone()).collect::<Vec<_>>())))
                }
                Arrival::OpenFolder => (opened, "Windows says open the folder".to_string()),
                Arrival::Nothing => (toast.is_none() && !opened, "Windows says take no action".to_string()),
            };
            st.check("autoplay_follows_the_settings", ok, detail);
            match toast {
                Some((h, _)) => {
                    st.shot(sh, "31d-autoplay");
                    // Its "Open folder" button.
                    sh.local_toast_action("drive:C:\\");
                    sh.close_toast(h);
                }
                // Toasts are off: what the button would do.
                None if want == Arrival::Ask => sh.local_toast_action("drive:C:\\"),
                None => {}
            }
            st.next();
        }
        30 if st.waited(2000) => {
            let before = ctx(|c| c.folders_before);
            if sh.autoplay_choice() != Arrival::Nothing {
                st.check(
                    "autoplay_opens_the_drive",
                    sh.folders.len() > before,
                    format!("{} -> {} Files windows", before, sh.folders.len()),
                );
            }
            for h in sh.folders.iter().skip(before).map(|f| f.hwnd).collect::<Vec<_>>() {
                close(h);
            }
            st.next();
        }
        // The slideshow: three pictures of our own, in order.
        31 => {
            let dir = st.dir.join("slideshow");
            let _ = std::fs::create_dir_all(&dir);
            let ok = [("a.bmp", (200, 40, 40)), ("b.bmp", (40, 200, 40)), ("c.bmp", (40, 40, 200))]
                .iter()
                .all(|(n, c)| write_bmp(&dir.join(n), *c).is_ok());
            let _ = std::fs::remove_file(super::paths::state_dir().join("slideshow.txt"));
            ctx(|c| {
                c.desktop_was = Some((sh.cfg_raw.desktop.clone(), sh.cfg.desktop.clone()));
                c.pictures = Some(dir.clone());
            });
            let folder = dir.to_string_lossy().into_owned();
            set(sh, |c| {
                c.desktop.slideshow = folder.clone();
                c.desktop.slideshow_minutes = 60;
                c.desktop.shuffle = false;
            });
            sh.slideshow_config();
            st.check("slideshow_pictures_written", ok, format!("{dir:?}"));
            st.next();
        }
        32 if st.waited(1500) => {
            let slide = slideshow::current_slide().unwrap_or_default();
            let shown = shows(sh, &slide);
            st.check("slideshow_shows_the_first_picture", slide.ends_with("a.bmp") && shown.0, format!("{slide} {}", shown.1));
            st.check("desktop_menu_offers_next_background", sh.slideshow_on(), "");
            sh.next_slide();
            st.next();
        }
        33 if st.waited(1500) => {
            let slide = slideshow::current_slide().unwrap_or_default();
            let shown = shows(sh, &slide);
            st.check("next_background_moves_on", slide.ends_with("b.bmp") && shown.0, format!("{slide} {}", shown.1));
            // Spotlight: its pictures on this PC, or Windows' wallpaper.
            set(sh, |c| {
                c.desktop.slideshow.clear();
                c.desktop.wallpaper = wex_core::slideshow::SPOTLIGHT.into();
            });
            sh.slideshow_config();
            st.next();
        }
        34 if st.waited(2000) => {
            // A Spotlight picture on this PC, else Windows' wallpaper; in
            // dev mode, that the glass has a picture to draw from.
            let slide = slideshow::current_slide();
            let ready = match &sh.desktop {
                Some(d) => d.wallpaper_ready(),
                None => std::path::Path::new(&super::desktop::wallpaper_file(&sh.cfg)).is_file(),
            };
            log::info(&format!("m31: Spotlight picture {slide:?}"));
            st.check("spotlight_shows_a_picture", ready, format!("{slide:?}"));
            if let Some((raw, used)) = ctx(|c| c.desktop_was.take()) {
                sh.cfg_raw.desktop = raw;
                sh.cfg.desktop = used;
            }
            sh.slideshow_config();
            st.next();
        }
        35 if st.waited(1500) => {
            st.check("slideshow_off_puts_the_wallpaper_back", slideshow::current_slide().is_none(), "");
            let _ = std::fs::remove_file(super::paths::state_dir().join("slideshow.txt"));
            st.next();
        }
        // Taskbar auto-hide: out of sight, the screen all the windows', and
        // up at the edge, with Start and for an app asking for attention.
        36 if st.waited(800) => {
            let mon = wex_win::window::primary_monitor();
            ctx(|c| c.work_before = mon.map(|m| m.work));
            set(sh, |c| c.taskbar.auto_hide = true);
            sh.position_taskbar();
            sh.sync_bars();
            if let Some(m) = mon {
                play(vec![In::Move((m.bounds.left + m.bounds.right) / 2, (m.bounds.top + m.bounds.bottom) / 2)]);
            }
            st.next();
        }
        37 if st.waited(2500) => {
            let tb = &sh.taskbar;
            let shown = unsafe { IsWindowVisible(tb.hwnd).as_bool() };
            st.check(
                "autohide_taskbar_goes_out_of_sight",
                tb.autohide.on && tb.autohide.hidden && !shown,
                format!("on {}, hidden {}, window shown {shown}", tb.autohide.on, tb.autohide.hidden),
            );
            let edge = super::shellreg::abe_of(tb.edge);
            if sh.mode == Mode::Shell {
                let m = wex_win::window::primary_monitor();
                st.check(
                    "autohide_windows_get_the_whole_screen",
                    m.is_some_and(|m| m.work == m.bounds),
                    format!("{:?}", m.map(|m| (m.work, m.bounds))),
                );
                let state = sh.appbar_message(&AppBarMsg { message: ABM_GETSTATE, ..Default::default() });
                let bar = sh.appbar_message(&AppBarMsg { message: ABM_GETAUTOHIDEBAR, edge, ..Default::default() });
                st.check(
                    "autohide_apps_are_told",
                    state as u32 & ABS_AUTOHIDE != 0 && bar == sh.taskbar.hwnd.0 as isize,
                    format!("state {state:#x}, the auto-hide bar on that edge {bar:#x}"),
                );
            } else {
                let band = sh.taskbar.band;
                st.check("autohide_keeps_no_space", band.width() == 0 || band.height() == 0, format!("{band:?}"));
            }
            if hooked(sh) {
                // To the screen's edge under the bar.
                let r = sh.taskbar.rect;
                let (x, y) = match sh.taskbar.edge {
                    Edge::Bottom => ((r.left + r.right) / 2, sh.taskbar.autohide.screen.bottom - 1),
                    Edge::Top => ((r.left + r.right) / 2, sh.taskbar.autohide.screen.top),
                    Edge::Left => (sh.taskbar.autohide.screen.left, (r.top + r.bottom) / 2),
                    Edge::Right => (sh.taskbar.autohide.screen.right - 1, (r.top + r.bottom) / 2),
                };
                ctx(|c| c.reveals = sh.taskbar.autohide.reveals);
                play(vec![In::Move(x, y)]);
                st.next();
            } else {
                st.goto(M31 + 39);
            }
        }
        38 if st.waited(1200) => {
            let tb = &sh.taskbar;
            let shown = unsafe { IsWindowVisible(tb.hwnd).as_bool() };
            st.check(
                "autohide_pointer_at_the_edge_brings_it_up",
                !tb.autohide.hidden && shown && tb.autohide.reveals > ctx(|c| c.reveals),
                format!("hidden {}, window shown {shown}, came up {} times", tb.autohide.hidden, tb.autohide.reveals),
            );
            if let Some(m) = wex_win::window::primary_monitor() {
                play(vec![In::Move((m.bounds.left + m.bounds.right) / 2, (m.bounds.top + m.bounds.bottom) / 2)]);
            }
            st.next();
        }
        39 if st.waited(2500) => {
            st.check("autohide_goes_again_once_the_pointer_leaves", sh.taskbar.autohide.hidden, "");
            // The Win key: Start, and the bar with it.
            if hooked(sh) {
                send(&[key_event(VK_LWIN, false), key_event(VK_LWIN, true)]);
            } else {
                sh.show_start(false);
            }
            st.next();
        }
        40 if st.waited(1200) => {
            let tb = &sh.taskbar;
            let start = sh.start.as_ref().filter(|s| s.visible).map(|s| wex_win::window::window_rect(s.hwnd));
            let clear = start.is_some_and(|s| match tb.edge {
                Edge::Bottom => s.bottom <= tb.rect.top,
                Edge::Top => s.top >= tb.rect.bottom,
                Edge::Left => s.left >= tb.rect.right,
                Edge::Right => s.right <= tb.rect.left,
            });
            st.check(
                "autohide_start_brings_it_up_above_the_bar",
                !tb.autohide.hidden && clear,
                format!("hidden {}, Start {start:?}, bar {:?}", tb.autohide.hidden, tb.rect),
            );
            sh.hide_start();
            // The first window in front, so the other can ask for attention.
            if let Some(h) = ctx(|c| c.wins.first().copied()) {
                bring_to_front(h);
            }
            st.next();
        }
        41 if st.waited(2500) => {
            st.check("autohide_goes_again_once_start_closes", sh.taskbar.autohide.hidden, "");
            // An app asks for attention.
            let w = ctx(|c| c.wins.last().copied());
            ctx(|c| c.reveals = sh.taskbar.autohide.reveals);
            if let Some(h) = w {
                let fi = FLASHWINFO {
                    cbSize: std::mem::size_of::<FLASHWINFO>() as u32,
                    hwnd: h,
                    dwFlags: FLASHW_TRAY | FLASHW_TIMERNOFG,
                    uCount: 0,
                    dwTimeout: 0,
                };
                unsafe {
                    let _ = FlashWindowEx(&fi);
                }
            }
            st.next();
        }
        42 if st.waited(1500) => {
            let tb = &sh.taskbar;
            let have = ctx(|c| !c.wins.is_empty());
            st.check(
                "autohide_comes_up_when_an_app_asks_for_attention",
                !have || (!tb.autohide.hidden && tb.autohide.reveals > ctx(|c| c.reveals)),
                format!("client {have}, hidden {}, came up {} times", tb.autohide.hidden, tb.autohide.reveals),
            );
            if let Some(h) = ctx(|c| c.wins.last().copied()) {
                bring_to_front(h);
            }
            set(sh, |c| c.taskbar.auto_hide = false);
            sh.position_taskbar();
            sh.sync_bars();
            st.next();
        }
        43 if st.waited(1500) => {
            let tb = &sh.taskbar;
            let shown = unsafe { IsWindowVisible(tb.hwnd).as_bool() };
            let work = wex_win::window::primary_monitor().map(|m| m.work);
            let before = ctx(|c| c.work_before);
            st.check(
                "autohide_off_gives_the_space_back",
                !tb.autohide.on && shown && (sh.mode != Mode::Shell || work == before),
                format!("shown {shown}, work area {work:?}, before {before:?}"),
            );
            for h in ctx(|c| c.wins.clone()) {
                close(h);
            }
            st.next();
        }
        44 if st.waited(800) => st.goto(AFTER),
        _ => {}
    }
}
