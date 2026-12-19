//! Self-test of surface mode: turning it on draws every surface
//! larger, the taskbar collapses to a thin bar while an app is in front
//! (keeping only that strip of the screen), a synthetic finger's tap brings
//! it up, an app coming to the front sends it down, a flick scrolls
//! Settings and glides on, a long press opens a folder's menu, swipes in
//! from the screen's edges open notifications, Task View, the taskbar and
//! Start (filling the screen), apps open maximized, and the quick settings
//! tile turns it all off again.

use std::cell::RefCell;

use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, IsZoomed, PostMessageW, SetForegroundWindow, SetWindowPos, ShowWindow, WindowFromPoint, SWP_NOZORDER, SW_RESTORE,
    WM_CLOSE,
};

use wex_core::config::{Config, Follow};
use wex_core::quick::TileKind;
use wex_core::settings::{self as model, PageId, Value};

use super::edge::Side;
use super::log;
use super::selftest::{SelfTest, SURFACE};
use super::selftest_desk::uncover_desktop;
use super::shell::{Mode, Shell};
use super::surface::COLLAPSED_H;
use wex_win::touch::Play;

/// The step after every stage (stopping stand-ins, idle CPU, the report).
const AFTER: u32 = 35;

#[derive(Default)]
struct Ctx {
    raw: Option<Config>,
    folder: Option<HWND>,
    /// The expanded taskbar's height before surface mode, in pixels.
    height: i32,
    finger: Option<wex_win::touch::Finger>,
    /// How far the Settings page can scroll (DIPs).
    scroll_max: f32,
}

thread_local! {
    static CTX: RefCell<Ctx> = RefCell::new(Ctx::default());
}

fn ctx<R>(f: impl FnOnce(&mut Ctx) -> R) -> R {
    CTX.with(|c| f(&mut c.borrow_mut()))
}

fn close(h: Option<HWND>) {
    if let Some(h) = h {
        unsafe {
            let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}

/// A point of a window (DIPs) on the screen (pixels).
fn screen_of(h: HWND, x: f32, y: f32) -> (i32, i32) {
    let s = wex_win::gfx::ui_scale(wex_win::window::dpi_of_window(h));
    let mut p = POINT { x: (x * s) as i32, y: (y * s) as i32 };
    unsafe {
        let _ = ClientToScreen(h, &mut p);
    }
    (p.x, p.y)
}

fn dip_of(dpi: u32) -> f32 {
    wex_win::gfx::ui_scale(dpi)
}

/// Play a gesture with a finger of its own, on its own thread (so it
/// arrives as a real one would, while this thread goes on).
fn play(g: Play) {
    let h = wex_win::touch::play(g);
    std::thread::spawn(move || match h.join() {
        Ok(Ok(how)) => log::info(&format!("self-test: touch {g:?} {how}")),
        Ok(Err(e)) => log::warn(&format!("self-test: touch {g:?}: {e}")),
        Err(_) => log::warn(&format!("self-test: touch {g:?} panicked")),
    });
}

/// A quick swipe.
fn swipe(from: (i32, i32), to: (i32, i32)) {
    log::info(&format!("self-test: swipe {from:?} -> {to:?}, starting on {}", class_at(from)));
    play(Play::Drag { from, to, steps: 8, step_ms: 12 });
}

/// The class of the window at a screen point (for the log).
fn class_at(p: (i32, i32)) -> String {
    let h = unsafe { WindowFromPoint(POINT { x: p.0, y: p.1 }) };
    let mut buf = [0u16; 64];
    let n = unsafe { GetClassNameW(h, &mut buf) }.max(0) as usize;
    String::from_utf16_lossy(&buf[..n])
}

fn near(a: i32, b: i32) -> bool {
    (a - b).abs() <= 2
}

pub fn step(sh: &mut Shell, st: &mut SelfTest) {
    let s = st.step - SURFACE;
    match s {
        0 => {
            ctx(|c| *c = Ctx::default());
            uncover_desktop();
            sh.close_menu();
            sh.hide_start();
            sh.close_flyout();
            let h = sh.taskbar.rect.height();
            ctx(|c| {
                c.raw = Some(sh.cfg_raw.clone());
                c.height = h;
            });
            // From Settings' model, as the Surface mode page writes it.
            let ok = model::find("surface.mode").is_some_and(|m| sh.set_setting(m, Value::Str("on".into())));
            st.check("surface_mode_written", ok && sh.cfg_raw.surface.mode == Follow::On, format!("{:?}", sh.cfg_raw.surface.mode));
            st.next();
        }
        1 if st.waited(1500) => {
            let zoom = wex_win::gfx::ui_zoom();
            let scale = sh.taskbar.scale();
            let want = sh.taskbar.dpi as f32 / 96.0 * 1.25;
            st.check(
                "surface_mode_zooms",
                sh.cfg.surface.active && (zoom - 1.25).abs() < 1e-3 && (scale - want).abs() < 1e-3,
                format!("active {}, zoom {zoom}, taskbar scale {scale} (want {want})", sh.cfg.surface.active),
            );
            // Expanded, the taskbar is a quarter taller.
            sh.set_taskbar_collapsed(false);
            let (before, now) = (ctx(|c| c.height), sh.taskbar.rect.height());
            let want = (before as f32 * 1.25).round() as i32;
            st.check("surface_taskbar_larger", (now - want).abs() <= 3, format!("{before} px -> {now} px (want about {want})"));
            st.shot(sh, "surface-desktop");
            // An app in front: the taskbar goes down to a thin bar.
            let home = super::paths::user_profile().display().to_string();
            let h = sh.open_folder_window(&home);
            ctx(|c| c.folder = h);
            if let Some(h) = h {
                unsafe {
                    let _ = SetForegroundWindow(h);
                }
            }
            st.next();
        }
        2 if st.waited(1500) => {
            let tb = &sh.taskbar;
            let thin = (COLLAPSED_H * tb.scale()).round() as i32;
            let collapsed = tb.collapsed && near(tb.rect.height(), thin) && tb.rect == tb.band;
            st.check(
                "surface_taskbar_collapses",
                collapsed,
                format!("collapsed {}, {} px (want {thin}), band {:?}", tb.collapsed, tb.rect.height(), tb.band),
            );
            if sh.mode == Mode::Shell {
                // Apps get the screen down to the thin bar.
                let work = wex_win::window::primary_monitor().map(|m| m.work);
                let ok = work.is_some_and(|w| near(w.bottom, sh.taskbar.band.top) || near(w.top, sh.taskbar.band.bottom));
                st.check("surface_work_area_thin", ok, format!("work {work:?}, strip {:?}", sh.taskbar.band));
            }
            let folder = ctx(|c| c.folder).and_then(|h| sh.fm(h)).map(|f| f.surface.scale());
            let dpi = ctx(|c| c.folder).map(wex_win::window::dpi_of_window).unwrap_or(96);
            st.check(
                "surface_folder_window_zoomed",
                folder.is_some_and(|s| (s - dpi as f32 / 96.0 * 1.25).abs() < 1e-3),
                format!("scale {folder:?} at {dpi} dpi"),
            );
            // Opened in surface mode, the folder window fills the screen.
            let zoomed = ctx(|c| c.folder).is_some_and(|h| unsafe { IsZoomed(h).as_bool() });
            st.check("surface_app_opens_maximized", zoomed, "");
            st.shot(sh, "surface-collapsed");
            // A finger taps the thin bar.
            let r = sh.taskbar.rect;
            let (x, y) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
            match wex_win::touch::Finger::new() {
                Ok(mut f) => {
                    if let Err(e) = f.tap(x, y) {
                        log::warn(&format!("self-test: touch tap: {e}"));
                    }
                    ctx(|c| c.finger = Some(f));
                }
                Err(e) => log::warn(&format!("self-test: no synthetic touch: {e}")),
            }
            st.next();
        }
        3 if st.waited(1200) => {
            let has_finger = ctx(|c| c.finger.is_some());
            let tb = &sh.taskbar;
            st.check(
                "surface_tap_expands_taskbar",
                has_finger && !tb.collapsed && tb.rect.height() > tb.band.height(),
                format!("finger {has_finger}, collapsed {}, {} px over a {} px strip", tb.collapsed, tb.rect.height(), tb.band.height()),
            );
            st.shot(sh, "surface-expanded");
            // An app coming to the front sends it down again.
            if let Some(h) = ctx(|c| c.folder) {
                sh.on_foreground(h);
            }
            st.next();
        }
        4 if st.waited(800) => {
            st.check("surface_app_collapses_taskbar", sh.taskbar.collapsed, "");
            // Settings and quick settings, larger.
            sh.open_settings(Some(PageId::Surface));
            st.next();
        }
        5 if st.waited(1500) => {
            st.shot(sh, "surface-settings");
            // A long page, in a window short enough that it scrolls.
            if let Some(h) = sh.settings.first().map(|w| w.hwnd) {
                sh.settings_go(h, PageId::Personalization);
                unsafe {
                    let _ = ShowWindow(h, SW_RESTORE);
                }
                // Placed clear of the screen's edges and the taskbar, so the
                // finger lands on the page, not on a resize border.
                let k = wex_win::gfx::ui_scale(wex_win::window::dpi_of_window(h));
                let (w, hh) = ((700.0 * k) as i32, (440.0 * k) as i32);
                unsafe {
                    let _ = SetWindowPos(h, None, 24, 24, w, hh, SWP_NOZORDER);
                }
            }
            st.next();
        }
        6 if st.waited(1000) => {
            // A quick flick up the page.
            let sw = sh.settings.first();
            let max = sw.map(|w| w.max_scroll()).unwrap_or(0.0);
            let from = sw.map(|w| {
                let c = w.frame.content;
                screen_of(w.hwnd, c.x + c.w / 2.0, c.y + c.h * 0.6)
            });
            let dip = sw.map(|w| wex_win::gfx::ui_scale(wex_win::window::dpi_of_window(w.hwnd))).unwrap_or(1.0);
            let dist = (80.0 * dip) as i32;
            let mut ok = false;
            if let Some((x, y)) = from {
                play(Play::Drag { from: (x, y), to: (x, y - dist), steps: 6, step_ms: 12 });
                ok = true;
            }
            log::info(&format!("self-test: flicked Settings from {from:?} by {dist} px (page scrolls {max} DIPs): {ok}"));
            ctx(|c| c.scroll_max = max);
            st.next();
        }
        7 if st.waited(1500) => {
            let max = ctx(|c| c.scroll_max);
            let scroll = sh.settings.first().map(|w| w.scroll).unwrap_or(0.0);
            st.check("surface_drag_scrolls", max > 0.0 && scroll > 0.0, format!("scrolled {scroll} of {max} DIPs"));
            // The finger moved 80 DIPs: a flick glides on past that.
            st.check(
                "surface_flick_glides",
                scroll > 100.0 || (max > 0.0 && scroll >= max - 1.0),
                format!("scrolled {scroll} of {max} DIPs"),
            );
            close(sh.settings.first().map(|w| w.hwnd));
            if let Some(h) = ctx(|c| c.folder) {
                unsafe {
                    let _ = SetForegroundWindow(h);
                }
            }
            st.next();
        }
        8 if st.waited(1000) => {
            // A long press on the folder's empty space: its menu.
            let at = ctx(|c| c.folder).and_then(|h| sh.fm(h).map(|f| (h, f.frame.items)));
            let mut ok = false;
            if let Some((h, r)) = at {
                // On the first file, away from the scroll bar.
                let (x, y) = screen_of(h, r.x + r.w * 0.4, r.y + 20.0);
                play(Play::Hold { at: (x, y), ms: 700 });
                ok = true;
            }
            log::info(&format!("self-test: long press on the folder: {ok}"));
            st.next();
        }
        // The menu waits for the shell extensions' entries (up to a second).
        9 if sh.menu.is_some() && st.waited(300) || st.waited(3000) => {
            st.check("surface_long_press_menu", sh.menu.is_some(), "");
            st.shot(sh, "surface-long-press");
            sh.close_menu();
            // In from the right edge of the screen: notifications. (Only in shell
            // mode: with Explorer running, Windows hands swipes in from the edges
            // to Explorer before any window sees them.)
            let edges = sh.mode == Mode::Shell;
            if !edges {
                log::info("self-test: Explorer has the screen's edges in dev mode; edge swipes are checked in shell mode");
            }
            if let Some(m) = wex_win::window::primary_monitor().filter(|_| edges) {
                let y = (m.work.top + m.work.bottom) / 2;
                swipe((m.bounds.right - 2, y), (m.bounds.right - 2 - (120.0 * dip_of(m.dpi)) as i32, y));
            }
            st.next();
        }
        10 if st.waited(1500) => {
            let edges = sh.mode == Mode::Shell;
            if edges {
                let swiped = sh.edges.swipes.contains(&Side::Right);
                st.check("surface_edge_swipe_opens_center", swiped && sh.quick.center.is_some(), format!("swipes {:?}", sh.edges.swipes));
                st.shot(sh, "surface-edge-center");
            }
            sh.close_center();
            // In from the left edge: Task View.
            if let Some(m) = wex_win::window::primary_monitor().filter(|_| edges) {
                let y = (m.work.top + m.work.bottom) / 2;
                swipe((m.bounds.left + 1, y), (m.bounds.left + 1 + (120.0 * dip_of(m.dpi)) as i32, y));
            }
            st.next();
        }
        11 if st.waited(1500) => {
            if sh.mode == Mode::Shell {
                let swiped = sh.edges.swipes.contains(&Side::Left);
                st.check("surface_edge_swipe_opens_task_view", swiped && sh.task_view.is_some(), format!("swipes {:?}", sh.edges.swipes));
            }
            sh.close_task_view();
            if let Some(h) = ctx(|c| c.folder) {
                sh.on_foreground(h);
            }
            st.next();
        }
        12 if st.waited(1000) => {
            // Up from the thin bar: the taskbar.
            let r = sh.taskbar.rect;
            let collapsed = sh.taskbar.collapsed;
            let (x, y) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
            swipe((x, y), (x, y - (90.0 * sh.taskbar.scale()) as i32));
            log::info(&format!("self-test: swiped up from the taskbar (collapsed {collapsed})"));
            st.next();
        }
        13 if st.waited(1000) => {
            st.check("surface_swipe_up_shows_taskbar", !sh.taskbar.collapsed, format!("swipes {:?}", sh.edges.swipes));
            // Up again, from the whole taskbar: Start.
            let r = sh.taskbar.rect;
            let (x, y) = ((r.left + r.right) / 2 + (60.0 * sh.taskbar.scale()) as i32, r.bottom - 4);
            swipe((x, y), (x, y - (110.0 * sh.taskbar.scale()) as i32));
            st.next();
        }
        14 if st.waited(1500) => {
            st.check("surface_swipe_up_opens_start", sh.start_visible(), format!("swipes {:?}", sh.edges.swipes));
            // Start fills the screen above the taskbar.
            let work = wex_win::window::primary_monitor().map(|m| m.work);
            let start = sh.start.as_ref().map(|s| (s.rect, s.layout.full, s.layout.columns));
            st.check(
                "surface_start_full_screen",
                start.zip(work).is_some_and(|((r, full, _), w)| full && r.left == w.left && r.right == w.right && r.top == w.top),
                format!("start {start:?}, work {work:?}"),
            );
            st.shot(sh, "surface-swipe-start");
            sh.hide_start();
            sh.open_quick_settings(None, super::flyout::Page::Main);
            st.next();
        }
        15 if st.waited(1200) => {
            let on = sh.quick_view().tiles.iter().any(|t| t.kind == TileKind::Surface && t.on);
            st.check("surface_quick_tile_on", on, "");
            st.shot(sh, "surface-quick-settings");
            sh.quick_tile(TileKind::Surface);
            st.next();
        }
        16 if st.waited(1500) => {
            // This VM is no tablet: off is what Auto gives, so the tile writes auto.
            let (raw, cfg) = (&sh.cfg_raw.surface, &sh.cfg.surface);
            st.check(
                "surface_quick_tile_off",
                !cfg.active && raw.mode == Follow::Auto && wex_win::gfx::ui_zoom() == 1.0,
                format!("active {}, mode {:?}, zoom {}", cfg.active, raw.mode, wex_win::gfx::ui_zoom()),
            );
            let (before, now) = (ctx(|c| c.height), sh.taskbar.rect.height());
            st.check("surface_taskbar_back", !sh.taskbar.collapsed && near(before, now), format!("{before} px -> {now} px"));
            sh.close_flyout();
            close(ctx(|c| c.folder.take()));
            ctx(|c| c.finger = None);
            st.next();
        }
        17 if st.waited(800) => {
            if let Some(raw) = ctx(|c| c.raw.take()) {
                if sh.cfg_raw.surface != raw.surface {
                    sh.set_config(raw);
                }
            }
            st.goto(AFTER);
        }
        _ => {}
    }
}
