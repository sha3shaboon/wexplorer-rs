//! Self-test of window switching (M6): Alt+Tab, Task View, virtual desktops
//! and snapping, with three Notepad windows.
//!
//! In shell mode the keys go through the keyboard hook as a user would press
//! them (SendInput). In dev mode Explorer owns those shortcuts, so the steps
//! call the commands the hook would have sent.

use std::cell::RefCell;

use wex_core::geom::PxRect;
use wex_core::keys::{Arrow, Command, DesktopKey, SwitcherKey};
use wex_core::snap::{detect, frac_rect, next, Zone, LAYOUTS};
use wex_win::{backdrop, window};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::{MonitorFromWindow, MONITOR_DEFAULTTONEAREST};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, VIRTUAL_KEY, VK_1, VK_2, VK_D, VK_DOWN, VK_ESCAPE, VK_F4, VK_LCONTROL, VK_LEFT, VK_LMENU, VK_LWIN, VK_RIGHT, VK_TAB, VK_UP, VK_Z,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetGUIThreadInfo, GetWindowThreadProcessId, IsIconic, IsWindow, IsZoomed, PostMessageW, ShowWindow, GUITHREADINFO,
    GUI_INMENUMODE, SW_RESTORE, WM_CLOSE,
};

use super::launch::{self, Origin};
use super::selftest::{click_at, key_event, send, SelfTest, QUICK, SWITCH};
use super::selftest_desk::uncover_desktop;
use super::shell::{Mode, Shell};
use super::sysactions::bring_to_front;
use super::tracker;

const AFTER: u32 = QUICK;
const ALT_TAB: u32 = 5;
const TASK_VIEW: u32 = 11;
const DESKTOPS: u32 = 14;
const SNAP: u32 = 22;
const CLEANUP: u32 = 32;
const ARROWS: [Arrow; 4] = [Arrow::Left, Arrow::Up, Arrow::Right, Arrow::Down];

#[derive(Default)]
struct Ctx {
    wins: Vec<HWND>,
    /// The window a step expects in front afterwards.
    expect: Option<HWND>,
    /// Desktops before the desktop steps, and the one we started on.
    desks_before: usize,
    start_desk: usize,
    snap_i: usize,
    snap_zone: Option<Zone>,
    snap_log: Vec<String>,
    snap_ok: bool,
}

thread_local! {
    static CTX: RefCell<Ctx> = RefCell::new(Ctx::default());
}

fn ctx<R>(f: impl FnOnce(&mut Ctx) -> R) -> R {
    CTX.with(|c| f(&mut c.borrow_mut()))
}

fn fg() -> HWND {
    unsafe { GetForegroundWindow() }
}

/// Whether the keyboard hook takes the shortcuts (shell mode with hotkeys).
fn hooked(sh: &Shell) -> bool {
    sh.mode == Mode::Shell && sh.hook_installed()
}

/// Press `keys` (down events in order, then up in reverse) through the hook,
/// or run `cmds` directly when there is no hook.
fn press(sh: &mut Shell, keys: &[VIRTUAL_KEY], cmds: &[Command]) {
    if hooked(sh) {
        let mut v: Vec<INPUT> = keys.iter().map(|&k| key_event(k, false)).collect();
        v.extend(keys.iter().rev().map(|&k| key_event(k, true)));
        send(&v);
    } else {
        for &c in cmds {
            sh.key_command(c);
        }
    }
}

/// Raw key events (true = up) through the hook, or `cmds` without one.
fn events(sh: &mut Shell, ev: &[(VIRTUAL_KEY, bool)], cmds: &[Command]) {
    if hooked(sh) {
        let v: Vec<INPUT> = ev.iter().map(|&(k, up)| key_event(k, up)).collect();
        send(&v);
    } else {
        for &c in cmds {
            sh.key_command(c);
        }
    }
}

/// Whether `hwnd`'s thread is in menu mode (Alt alone opened the menu bar).
fn in_menu_mode(hwnd: HWND) -> bool {
    let tid = unsafe { GetWindowThreadProcessId(hwnd, None) };
    let mut gi = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    unsafe { GetGUIThreadInfo(tid, &mut gi) }.is_ok() && (gi.flags & GUI_INMENUMODE).0 != 0
}

fn title(h: HWND) -> String {
    tracker::title(h)
}

fn work_of(h: HWND) -> Option<(PxRect, i32)> {
    let m = window::monitor_info(unsafe { MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) })?;
    Some((m.work, (8.0 * m.dpi as f32 / 96.0) as i32))
}

fn zone_of(h: HWND) -> Option<Zone> {
    let (work, tol) = work_of(h)?;
    let seen = backdrop::visible_bounds(h)?;
    Some(detect(work, seen, unsafe { IsZoomed(h).as_bool() }, unsafe { IsIconic(h).as_bool() }, tol))
}

fn near(a: PxRect, b: PxRect, tol: i32) -> bool {
    (a.left - b.left).abs() <= tol && (a.top - b.top).abs() <= tol && (a.right - b.right).abs() <= tol && (a.bottom - b.bottom).abs() <= tol
}

pub fn step(sh: &mut Shell, st: &mut SelfTest) {
    let s = st.step - SWITCH;
    match s {
        0 => {
            uncover_desktop();
            ctx(|c| *c = Ctx::default());
            for _ in 0..3 {
                launch::spawn(launch::request("notepad.exe", "", Origin::SelfTest), sh.controller);
            }
            st.next();
        }
        1 => {
            let found: Vec<HWND> = SelfTest::find_notepads(sh).into_iter().map(tracker::hwnd_of).collect();
            if found.len() >= 3 && st.waited(1500) {
                ctx(|c| c.wins = found[..3].to_vec());
                st.next();
            } else if st.waited(20_000) {
                st.check("switch_windows_open", false, format!("{} Notepad windows after 20 s", found.len()));
                st.goto(AFTER);
            }
        }
        // Use the windows in order, so the most recent is the third.
        2..=4 if st.waited(500) => {
            let h = ctx(|c| c.wins[(s - 2) as usize]);
            bring_to_front(h);
            st.next();
        }
        ALT_TAB if st.waited(600) => {
            let (a, b, c) = ctx(|x| (x.wins[0], x.wins[1], x.wins[2]));
            let order: Vec<HWND> = sh.switchable_windows().iter().map(|e| e.hwnd).take(3).collect();
            st.check(
                "mru_order",
                order == [c, b, a],
                format!(
                    "first three {:?}; expected {:?}",
                    order.iter().map(|h| h.0 as isize).collect::<Vec<_>>(),
                    [c, b, a].map(|h| h.0 as isize)
                ),
            );
            // A quick tap goes back to the previous window without showing anything.
            ctx(|x| x.expect = Some(b));
            press(sh, &[VK_LMENU, VK_TAB], &[Command::SwitcherOpen { back: false }, Command::SwitcherCommit]);
            st.next();
        }
        6 if st.waited(700) => {
            let want = ctx(|x| x.expect).unwrap_or_default();
            let now = fg();
            st.check("alt_tab_quick_switch", now == want, format!("front {:?}, expected {:?}", title(now), title(want)));
            st.check("alt_tab_no_menu_mode", !in_menu_mode(now), "releasing Alt did not open the app's menu bar");
            // Held: Alt down, Tab, and the switcher shows after its delay.
            events(sh, &[(VK_LMENU, false), (VK_TAB, false), (VK_TAB, true)], &[Command::SwitcherOpen { back: false }]);
            st.next();
        }
        7 => {
            let shown = sh.switch.as_ref().is_some_and(|w| w.visible());
            if shown && st.waited(sh.cfg.switcher.show_delay_ms + 500) {
                let w = sh.switch.as_ref().expect("shown");
                let (cards, thumbs, n) = (w.card_count(), w.thumb_count(), w.entries.len());
                st.check("alt_tab_switcher_shows", cards == n && n >= 3, format!("{cards} cards for {n} windows"));
                st.check("alt_tab_thumbnails", thumbs >= 3, format!("{thumbs} live thumbnails"));
                st.check("alt_tab_no_focus_steal", Some(fg()) != w.ui_hwnd(), "the switcher never takes the focus");
                st.shot(sh, "m6-alttab");
                // One more Tab, then let go of Alt: the third window in the list.
                let want = w.entries.get((w.sel + 1) % n).map(|e| e.hwnd);
                ctx(|x| x.expect = want);
                events(
                    sh,
                    &[(VK_TAB, false), (VK_TAB, true), (VK_LMENU, true)],
                    &[Command::Switcher(SwitcherKey::Next), Command::SwitcherCommit],
                );
                st.next();
            } else if st.waited(4000) {
                st.check(
                    "alt_tab_switcher_shows",
                    false,
                    format!("switcher state {:?} after 4 s", sh.switch.as_ref().map(|w| (w.entries.len(), w.visible()))),
                );
                events(sh, &[(VK_LMENU, true)], &[Command::SwitcherCancel]);
                st.goto(SWITCH + TASK_VIEW);
            }
        }
        8 if st.waited(700) => {
            let want = ctx(|x| x.expect).unwrap_or_default();
            let now = fg();
            st.check(
                "alt_tab_held_selects",
                now == want && sh.switch.is_none(),
                format!("front {:?}, expected {:?}", title(now), title(want)),
            );
            st.check("alt_tab_release_no_menu_mode", !in_menu_mode(now), "");
            ctx(|x| x.expect = Some(now));
            // Esc while held puts everything back.
            events(
                sh,
                &[(VK_LMENU, false), (VK_TAB, false), (VK_TAB, true), (VK_ESCAPE, false), (VK_ESCAPE, true), (VK_LMENU, true)],
                &[Command::SwitcherOpen { back: false }, Command::SwitcherCancel],
            );
            st.next();
        }
        9 if st.waited(700) => {
            let want = ctx(|x| x.expect).unwrap_or_default();
            let now = fg();
            st.check("alt_tab_escape_cancels", now == want && sh.switch.is_none(), format!("front {:?}", title(now)));
            st.check("alt_tab_escape_no_menu_mode", !in_menu_mode(now), "");
            // Two Tabs with Alt held: choosing, so no waiting.
            events(
                sh,
                &[(VK_LMENU, false), (VK_TAB, false), (VK_TAB, true), (VK_TAB, false), (VK_TAB, true)],
                &[Command::SwitcherOpen { back: false }, Command::Switcher(SwitcherKey::Next)],
            );
            st.next();
        }
        10 => {
            let at = sh.switch.as_ref().and_then(|w| w.shown_ms.filter(|_| w.visible()));
            let wait = sh.quick_taps.wait_ms(sh.cfg.switcher.show_delay_ms);
            if at.is_some() || st.waited(3000) {
                st.check(
                    "alt_tab_second_tab_shows_at_once",
                    at.is_some_and(|ms| ms < wait as f64),
                    format!("shown {at:?} ms after the first Tab (the wait: {wait} ms, {} quick taps known)", sh.quick_taps.known()),
                );
                events(sh, &[(VK_ESCAPE, false), (VK_ESCAPE, true), (VK_LMENU, true)], &[Command::SwitcherCancel]);
                st.goto(SWITCH + TASK_VIEW);
            }
        }
        TASK_VIEW if st.waited(300) => {
            sh.cancel_switcher();
            press(sh, &[VK_LWIN, VK_TAB], &[Command::TaskView]);
            st.next();
        }
        12 => {
            if sh.task_view_open() && st.waited(800) {
                let tv = sh.task_view.as_ref().expect("open");
                let (cards, thumbs, desks) = (tv.card_count(), tv.thumb_count(), tv.desk_count());
                let n = tv.entries.len();
                st.check("task_view_opens", cards == n && n >= 3, format!("{cards} cards for {n} windows; {desks} desktops shown"));
                st.check("task_view_thumbnails", thumbs >= 3, format!("{thumbs} live thumbnails"));
                let detail = match (&sh.vdesk, &sh.vdesk_error) {
                    (Some(v), _) => format!("{} desktops (build {})", v.count(), v.build),
                    (None, Some(e)) => format!("virtual desktops unavailable: {e}"),
                    (None, None) => "not connected".to_owned(),
                };
                st.check("task_view_desktops", sh.vdesk.is_none() || desks >= 1, detail);
                st.shot(sh, "m6-taskview");
                // Click a window that is not in front.
                let front = ctx(|x| x.expect).unwrap_or_default();
                let target = ctx(|x| x.wins.iter().copied().find(|&h| h != front));
                let at = target.and_then(|t| tv.index_of(t)).and_then(|i| tv.card_center(i));
                match (target, at) {
                    (Some(t), Some((x, y))) => {
                        ctx(|c| c.expect = Some(t));
                        click_at(x, y);
                        st.next();
                    }
                    _ => {
                        st.check("task_view_click_activates", false, "no card for a Notepad window");
                        sh.close_task_view();
                        st.goto(SWITCH + DESKTOPS);
                    }
                }
            } else if st.waited(5000) {
                st.check("task_view_opens", false, "no Task View after 5 s");
                st.goto(SWITCH + DESKTOPS);
            }
        }
        13 if st.waited(800) => {
            let want = ctx(|x| x.expect).unwrap_or_default();
            let now = fg();
            st.check(
                "task_view_click_activates",
                now == want && !sh.task_view_open(),
                format!("front {:?}, expected {:?}", title(now), title(want)),
            );
            sh.close_task_view();
            st.goto(SWITCH + DESKTOPS);
        }
        DESKTOPS => {
            let state = sh.vdesks().map(|v| (v.count(), v.current_index()));
            match state {
                Some((n, Some(cur))) => {
                    ctx(|c| {
                        c.desks_before = n;
                        c.start_desk = cur;
                    });
                    press(sh, &[VK_LWIN, VK_LCONTROL, VK_D], &[Command::Desktop(DesktopKey::New)]);
                    st.next();
                }
                _ => {
                    let why = sh.vdesk_error.clone().unwrap_or_else(|| "no current desktop".to_owned());
                    // Only builds with a known layout are expected to work.
                    let known = wex_core::guard::vdesk_layout(super::vdesk::windows_build()).is_some_and(|(_, known)| known)
                        && !sh.guards.is_forced(wex_core::guard::Guard::VirtualDesktops);
                    st.check("virtual_desktops", !known, format!("skipped: {why}"));
                    st.goto(SWITCH + SNAP);
                }
            }
        }
        15 if st.waited(1200) => {
            let n0 = ctx(|c| c.desks_before);
            let (n, cur) = sh.vdesks().map(|v| (v.count(), v.current_index())).unwrap_or((0, None));
            st.check("desktop_new", n == n0 + 1 && cur == Some(n0), format!("{n} desktops (was {n0}), on {cur:?}"));
            // Move the first Notepad here, then go back.
            let w = ctx(|c| c.wins[0]);
            let moved = sh.vdesks().and_then(|v| v.current().map(|d| (v.move_window(w, &d), v.window_desktop(w) == Some(d.id))));
            st.check("desktop_move_window", moved == Some((true, true)), format!("{moved:?}"));
            press(sh, &[VK_LWIN, VK_LCONTROL, VK_LEFT], &[Command::Desktop(DesktopKey::Left)]);
            st.next();
        }
        16 if st.waited(1200) => {
            let n0 = ctx(|c| c.desks_before);
            let cur = sh.vdesks().and_then(|v| v.current_index());
            st.check("desktop_switch_left", cur == Some(n0 - 1), format!("on {cur:?}"));
            press(sh, &[VK_LWIN, VK_LCONTROL, VK_RIGHT], &[Command::Desktop(DesktopKey::Right)]);
            st.next();
        }
        17 if st.waited(1200) => {
            let n0 = ctx(|c| c.desks_before);
            let cur = sh.vdesks().and_then(|v| v.current_index());
            st.check("desktop_switch_right", cur == Some(n0), format!("on {cur:?}"));
            press(sh, &[VK_LWIN, VK_LCONTROL, VK_F4], &[Command::Desktop(DesktopKey::Close)]);
            st.next();
        }
        18 if st.waited(1500) => {
            let (n0, start) = ctx(|c| (c.desks_before, c.start_desk));
            let w = ctx(|c| c.wins[0]);
            let (n, cur, here) = sh
                .vdesks()
                .map(|v| (v.count(), v.current_index(), v.current().map(|d| v.window_desktop(w) == Some(d.id))))
                .unwrap_or((0, None, None));
            st.check("desktop_close", n == n0 && cur.is_some(), format!("{n} desktops (was {n0}), on {cur:?}"));
            st.check(
                "desktop_close_keeps_windows",
                unsafe { IsWindow(Some(w)).as_bool() } && here == Some(true),
                format!("window on the current desktop: {here:?}"),
            );
            // Back where we started, in case the fallback was another one.
            if cur != Some(start) {
                if let Some(v) = sh.vdesks() {
                    if let Some(d) = v.desktops().get(start) {
                        v.switch(d);
                    }
                }
            }
            st.goto(SWITCH + SNAP);
        }
        SNAP if st.waited(500) => {
            let w = ctx(|c| c.wins[1]);
            unsafe {
                let _ = ShowWindow(w, SW_RESTORE);
            }
            bring_to_front(w);
            ctx(|c| {
                c.snap_i = 0;
                c.snap_ok = true;
            });
            st.next();
        }
        // Win+Left, Win+Up, Win+Right, Win+Down: each lands where the rules say.
        23 if st.waited(600) => {
            let (w, i) = ctx(|c| (c.wins[1], c.snap_i));
            if let Some(z) = ctx(|c| c.snap_zone.take()) {
                let got = zone_of(w);
                let ok = got == Some(z);
                ctx(|c| {
                    c.snap_ok &= ok;
                    c.snap_log.push(format!("{:?}: {got:?} (expected {z:?})", ARROWS[i - 1]));
                });
            }
            if i == ARROWS.len() {
                let (ok, log) = ctx(|c| (c.snap_ok, c.snap_log.join("; ")));
                st.check("snap_keys", ok, log);
                st.next();
            } else {
                let a = ARROWS[i];
                let cur = zone_of(w).unwrap_or(Zone::Restored);
                let want = if i == 0 { Zone::Left } else { next(cur, a).zone };
                ctx(|c| {
                    c.snap_zone = Some(want);
                    c.snap_i += 1;
                });
                if fg() != w {
                    bring_to_front(w);
                }
                let vk = match a {
                    Arrow::Left => VK_LEFT,
                    Arrow::Right => VK_RIGHT,
                    Arrow::Up => VK_UP,
                    Arrow::Down => VK_DOWN,
                };
                press(sh, &[VK_LWIN, vk], &[Command::Snap(a)]);
                st.restart();
            }
        }
        24 if st.waited(300) => {
            let w = ctx(|c| c.wins[1]);
            unsafe {
                let _ = ShowWindow(w, SW_RESTORE);
            }
            bring_to_front(w);
            st.next();
        }
        25 if st.waited(500) => {
            press(sh, &[VK_LWIN, VK_Z], &[Command::SnapLayouts]);
            st.next();
        }
        26 => {
            if sh.snap_flyout_open() && st.waited(500) {
                st.check("snap_layouts_opens", true, "");
                st.shot(sh, "m6-snap");
                // Layout 2, zone 1: the left part of the 2/3 + 1/3 split.
                send(&[key_event(VK_2, false), key_event(VK_2, true), key_event(VK_1, false), key_event(VK_1, true)]);
                st.next();
            } else if st.waited(4000) {
                st.check("snap_layouts_opens", false, "no flyout after 4 s");
                st.goto(SWITCH + CLEANUP);
            }
        }
        27 if st.waited(700) => {
            let w = ctx(|c| c.wins[1]);
            let want = work_of(w).map(|(work, _)| frac_rect(work, LAYOUTS[1][0]));
            let seen = backdrop::visible_bounds(w);
            let ok = matches!((want, seen), (Some(a), Some(b)) if near(a, b, 10));
            st.check("snap_layouts_places", ok && !sh.snap_flyout_open(), format!("window {seen:?}, zone {want:?}"));
            st.goto(SWITCH + CLEANUP);
        }
        CLEANUP => {
            sh.close_snap_flyout();
            sh.close_assist();
            sh.close_task_view();
            sh.cancel_switcher();
            for h in ctx(|c| c.wins.clone()) {
                unsafe {
                    let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
            st.next();
        }
        33 => {
            let left = ctx(|c| c.wins.iter().filter(|&&h| unsafe { IsWindow(Some(h)).as_bool() }).count());
            if left == 0 || st.waited(8000) {
                st.goto(AFTER);
            }
        }
        _ => {}
    }
}
