//! Self-test of surface mode, step 1: turning it on draws every surface
//! larger, the taskbar collapses to a thin bar while an app is in front
//! (keeping only that strip of the screen), a synthetic finger's tap brings
//! it up, an app coming to the front sends it down, and the quick settings
//! tile turns it all off again.

use std::cell::RefCell;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, SetForegroundWindow, WM_CLOSE};

use wex_core::config::{Config, Follow};
use wex_core::quick::TileKind;
use wex_core::settings::{self as model, PageId, Value};

use super::log;
use super::selftest::{SelfTest, SURFACE};
use super::selftest_desk::uncover_desktop;
use super::shell::{Mode, Shell};
use super::surface::COLLAPSED_H;

/// The step after every stage (stopping stand-ins, idle CPU, the report).
const AFTER: u32 = 35;

#[derive(Default)]
struct Ctx {
    raw: Option<Config>,
    folder: Option<HWND>,
    /// The expanded taskbar's height before surface mode, in pixels.
    height: i32,
    finger: Option<wex_win::touch::Finger>,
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
            let h = sh.settings.first().map(|w| w.hwnd);
            close(h);
            sh.open_quick_settings(None, super::flyout::Page::Main);
            st.next();
        }
        6 if st.waited(1200) => {
            let on = sh.quick_view().tiles.iter().any(|t| t.kind == TileKind::Surface && t.on);
            st.check("surface_quick_tile_on", on, "");
            st.shot(sh, "surface-quick-settings");
            sh.quick_tile(TileKind::Surface);
            st.next();
        }
        7 if st.waited(1500) => {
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
        8 if st.waited(800) => {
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
