//! Self-test stage: the taskbar's own styles and clean edges (M33).
//!
//! The lens is one capsule in the middle; the shelf has no bar, its clock
//! at the start and the apps in the middle; the rail rests as a hairline,
//! grows when the pointer comes onto it and rests again once it leaves.
//! See-through taskbars have square corners and no frame line from the
//! window manager, and so does a pop-up; a Files window has its first
//! frame drawn before it is shown. Maximized, Files and Notepad fill
//! their monitor's work area exactly, with no black strips along their
//! edges. The config is put back at the end.

use std::cell::RefCell;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, SetCursorPos, ShowWindow, SW_MAXIMIZE, WM_CLOSE};

use wex_core::config::{Config, Edge, TaskbarStyle};

use super::launch::{self, Origin};
use super::selftest::{SelfTest, AFTER, M33};
use super::shell::Shell;
use super::tracker;

/// DWM's "no colour" for a window's frame line.
const NO_COLOR: u32 = 0xFFFF_FFFE;
/// DWM's corner preference: do not round.
const SQUARE: u32 = 1;

#[derive(Default)]
struct Ctx {
    raw: Option<Config>,
    files: Option<HWND>,
    notepads_before: Vec<HWND>,
    notepad: Option<HWND>,
}

thread_local! {
    static CTX: RefCell<Ctx> = RefCell::new(Ctx::default());
}

fn ctx<R>(f: impl FnOnce(&mut Ctx) -> R) -> R {
    CTX.with(|c| f(&mut c.borrow_mut()))
}

fn notepads(sh: &Shell) -> Vec<HWND> {
    SelfTest::find_notepads(sh).into_iter().map(tracker::hwnd_of).collect()
}

/// A maximized window: on its monitor's work area exactly, and how many
/// pixels in a 3-pixel strip inside each edge are black, as a detail line.
fn maximized_ok(hwnd: HWND) -> (bool, String) {
    let Some(mon) = wex_win::window::monitor_of_window(hwnd) else { return (false, "no monitor".into()) };
    let Some(b) = wex_win::backdrop::visible_bounds(hwnd) else { return (false, "no bounds".into()) };
    let zoomed = unsafe { windows::Win32::UI::WindowsAndMessaging::IsZoomed(hwnd) }.as_bool();
    let fits = b == mon.work;
    let px = wex_win::capture::capture_pixels(b).unwrap_or_default();
    let (w, h) = (b.width() as usize, b.height() as usize);
    let black = |x: usize, y: usize| px.get(y * w + x).is_some_and(|p| (p >> 16) & 0xFF < 6 && (p >> 8) & 0xFF < 6 && p & 0xFF < 6);
    let mut edges = [0usize; 4];
    if px.len() == w * h && w > 8 && h > 8 {
        for d in 0..3 {
            for x in 0..w {
                edges[0] += black(x, d) as usize;
                edges[1] += black(x, h - 1 - d) as usize;
            }
            for y in 0..h {
                edges[2] += black(d, y) as usize;
                edges[3] += black(w - 1 - d, y) as usize;
            }
        }
    }
    // More than a tenth of an edge's strip black: a hole, not a dark pixel.
    let holes = edges[0] * 10 > w * 3 || edges[1] * 10 > w * 3 || edges[2] * 10 > h * 3 || edges[3] * 10 > h * 3;
    (
        zoomed && fits && !holes && !px.is_empty(),
        format!("zoomed {zoomed}, bounds {b:?}, work {:?}, black at top/bottom/left/right {edges:?}", mon.work),
    )
}

fn put_style(sh: &mut Shell, style: TaskbarStyle) {
    let mut raw = ctx(|c| c.raw.clone()).unwrap_or_else(|| sh.cfg_raw.clone());
    raw.taskbar.position = Edge::Bottom;
    raw.taskbar.style = style;
    sh.set_config(raw);
    sh.position_taskbar();
}

/// The pointer well away from the taskbar.
fn pointer_away(sh: &Shell) {
    let b = sh.taskbar.band;
    unsafe {
        let _ = SetCursorPos((b.left + b.right) / 2, b.top - 300);
    }
}

/// No frame line, if DWM says (older builds do not answer: not a fault).
fn frameless(hwnd: HWND) -> (bool, String) {
    match wex_win::backdrop::border_color(hwnd) {
        Some(c) => (c == NO_COLOR, format!("border {c:#x}")),
        None => (true, "border colour not reported".into()),
    }
}

fn square(hwnd: HWND) -> (bool, String) {
    match wex_win::backdrop::corner_preference(hwnd) {
        Some(c) => (c == SQUARE, format!("corners {c}")),
        None => (true, "corners not reported".into()),
    }
}

/// The taskbar's frame checks, as one detail line.
fn frame_ok(sh: &Shell) -> (bool, String) {
    let (a, da) = frameless(sh.taskbar.hwnd);
    let (b, db) = square(sh.taskbar.hwnd);
    (a && b, format!("{da}, {db}"))
}

pub fn step(sh: &mut Shell, st: &mut SelfTest) {
    let s = st.step - M33;
    match s {
        0 => {
            ctx(|c| *c = Ctx { raw: Some(sh.cfg_raw.clone()), ..Default::default() });
            sh.hide_start();
            sh.close_flyout();
            pointer_away(sh);
            put_style(sh, TaskbarStyle::Lens);
            st.next();
        }
        1 if st.waited(1200) => {
            let l = sh.taskbar.last_layout.clone().unwrap_or_default();
            let w = sh.taskbar.rect.width() as f32 / sh.taskbar.scale();
            let one = l.islands.len() == 1;
            let centred = l.islands.first().is_some_and(|r| (r.x - (w - r.right())).abs() <= 2.0);
            let holds = l.islands.first().is_some_and(|r| r.x <= l.launcher.x && l.clock.right() <= r.right() + 0.5);
            st.check(
                "lens_is_one_capsule_in_the_middle",
                one && centred && holds,
                format!("islands {:?} in {w} DIP, start {:?}, clock {:?}", l.islands, l.launcher, l.clock),
            );
            let (ok, why) = frame_ok(sh);
            st.check("lens_has_no_frame_line", ok, why);
            st.shot(sh, "m33-lens");
            put_style(sh, TaskbarStyle::Shelf);
            st.next();
        }
        2 if st.waited(1200) => {
            let l = sh.taskbar.last_layout.clone().unwrap_or_default();
            let w = sh.taskbar.rect.width() as f32 / sh.taskbar.scale();
            let clock_first = l.clock.w > 0.0 && (l.clock.x - wex_core::taskbar::SHELF_EDGE).abs() <= 1.0;
            let mid = l.launcher.x + (l.buttons.last().map_or(l.launcher.right(), |b| b.right()) - l.launcher.x) / 2.0;
            let apps_mid = (mid - w / 2.0).abs() <= 48.0;
            st.check(
                "shelf_has_the_clock_first_and_the_apps_in_the_middle",
                l.islands.is_empty() && clock_first && apps_mid,
                format!("clock {:?}, start {:?}, apps' middle {mid} of {w}, islands {}", l.clock, l.launcher, l.islands.len()),
            );
            let (ok, why) = frame_ok(sh);
            st.check("shelf_has_no_frame_line", ok, why);
            st.shot(sh, "m33-shelf");
            put_style(sh, TaskbarStyle::Rail);
            st.next();
        }
        3 if st.waited(1500) => {
            let h = sh.taskbar.rect.height() as f32 / sh.taskbar.scale();
            let reserve = sh.taskbar.band;
            st.check(
                "rail_rests_as_a_hairline",
                sh.taskbar.collapsed && h <= super::surface::RAIL_REST_H + 1.0,
                format!("collapsed {}, {h} DIP high, band {reserve:?}", sh.taskbar.collapsed),
            );
            st.shot(sh, "m33-rail-rest");
            // The pointer onto it.
            let r = sh.taskbar.rect;
            unsafe {
                let _ = SetCursorPos((r.left + r.right) / 2, r.bottom - 2);
            }
            sh.rail_touched();
            st.next();
        }
        4 if st.waited(450) => {
            let h = sh.taskbar.rect.height() as f32 / sh.taskbar.scale();
            st.check(
                "rail_grows_under_the_pointer",
                !sh.taskbar.collapsed && h > super::surface::RAIL_REST_H * 3.0,
                format!("collapsed {}, {h} DIP high", sh.taskbar.collapsed),
            );
            st.shot(sh, "m33-rail-grown");
            pointer_away(sh);
            st.next();
        }
        5 if st.waited(2000) => {
            st.check("rail_rests_when_the_pointer_leaves", sh.taskbar.collapsed, format!("collapsed {}", sh.taskbar.collapsed));
            put_style(sh, TaskbarStyle::Islands);
            st.next();
        }
        6 if st.waited(1200) => {
            let (ok, why) = frame_ok(sh);
            st.check("islands_have_no_frame_line", ok, why);
            st.shot(sh, "m33-islands");
            sh.toggle_quick_settings();
            st.next();
        }
        7 if st.waited(700) => {
            let fly = sh.flyout.as_ref().map(|f| f.hwnd);
            let (ok, why) = fly.map_or((false, "quick settings did not open".into()), frameless);
            st.check("popup_has_no_frame_line", ok, why);
            sh.close_flyout();
            let h = sh.open_folder_window("C:\\");
            ctx(|c| c.files = h);
            st.next();
        }
        8 if st.waited(1000) => {
            let h = ctx(|c| c.files);
            let drew = h.and_then(|h| sh.fm(h).map(|w| w.surface.drew_before_shown()));
            st.check("files_draws_before_it_shows", drew == Some(true), format!("{drew:?}"));
            if let Some(h) = h {
                unsafe {
                    let _ = ShowWindow(h, SW_MAXIMIZE);
                }
            }
            ctx(|c| c.notepads_before = notepads(sh));
            launch::spawn(launch::request("notepad.exe", "", Origin::SelfTest), sh.controller);
            st.next();
        }
        9 if st.waited(1500) => {
            let h = ctx(|c| c.files);
            let (ok, why) = h.map_or((false, "no Files window".into()), maximized_ok);
            st.check("files_maximizes_to_the_work_area", ok, why);
            st.shot(sh, "m33-files-maximized");
            if let Some(h) = h {
                unsafe {
                    let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
            let before = ctx(|c| c.notepads_before.clone());
            let new = notepads(sh).into_iter().find(|h| !before.contains(h));
            if let Some(n) = new {
                super::sysactions::bring_to_front(n);
                unsafe {
                    let _ = ShowWindow(n, SW_MAXIMIZE);
                }
            }
            ctx(|c| c.notepad = new);
            st.next();
        }
        10 if st.waited(1500) => {
            let n = ctx(|c| c.notepad);
            let (ok, why) = n.map_or((false, "Notepad did not open".into()), maximized_ok);
            st.check("notepad_maximizes_to_the_work_area", ok, why);
            st.shot(sh, "m33-notepad-maximized");
            if let Some(n) = n {
                unsafe {
                    let _ = PostMessageW(Some(n), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
            if let Some(raw) = ctx(|c| c.raw.take()) {
                sh.set_config(raw);
                sh.position_taskbar();
            }
            st.next();
        }
        11 if st.waited(800) => st.goto(AFTER),
        _ => {}
    }
}
