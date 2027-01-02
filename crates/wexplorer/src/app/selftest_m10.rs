//! Self-test of M10, the look and feel: folder windows draw their own title
//! bar (no system caption above it), This PC opens as tiles in groups with
//! drive usage, the copy progress card shows and cancels, Start's footer has
//! its folder shortcuts, the floating dock fits its content, the shell
//! and folder windows turn dark and light with the config, and folders
//! show as Material cards with filter chips.

use std::cell::RefCell;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, PostMessageW, WM_CLOSE, WM_LBUTTONDOWN, WM_LBUTTONUP};

use wex_core::config::{Config, TaskbarStyle, ThemeMode};
use wex_core::files::nav::THIS_PC;
use wex_core::files::{Kind as WKind, ViewMode};

use super::fm::{op_cancel_rect, op_card_rect, CmdButton, Hit, OpCard};
use super::selftest::{SelfTest, M10};
use super::selftest_desk::uncover_desktop;
use super::shell::{Kind, Shell};

/// The Settings app's stage comes next.
const AFTER: u32 = super::selftest::M11;

#[derive(Default)]
struct Ctx {
    hwnd: Option<HWND>,
    raw: Option<Config>,
    cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    /// The Start style to go back to.
    start_style: Option<wex_core::config::StartStyle>,
}

thread_local! {
    static CTX: RefCell<Ctx> = RefCell::new(Ctx::default());
}

fn ctx<R>(f: impl FnOnce(&mut Ctx) -> R) -> R {
    CTX.with(|c| f(&mut c.borrow_mut()))
}

fn window(sh: &mut Shell) -> Option<(HWND, &mut super::fm::FolderWindow)> {
    let h = ctx(|c| c.hwnd)?;
    sh.fm(h).map(|fw| (h, fw))
}

fn cards_dir() -> std::path::PathBuf {
    std::env::temp_dir().join("wex-cards")
}

/// A small picture (a diagonal blend) as a 24-bit BMP, for a thumbnail.
pub(super) fn gradient_bmp(w: u32, h: u32) -> Vec<u8> {
    let row = (w * 3).div_ceil(4) * 4;
    let size = 54 + row * h;
    let mut b = Vec::with_capacity(size as usize);
    b.extend_from_slice(b"BM");
    b.extend_from_slice(&size.to_le_bytes());
    b.extend_from_slice(&0u32.to_le_bytes());
    b.extend_from_slice(&54u32.to_le_bytes());
    b.extend_from_slice(&40u32.to_le_bytes());
    b.extend_from_slice(&(w as i32).to_le_bytes());
    b.extend_from_slice(&(h as i32).to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&24u16.to_le_bytes());
    b.extend_from_slice(&[0u8; 24]);
    for y in 0..h {
        for x in 0..w {
            let (u, v) = (x as f32 / w as f32, y as f32 / h as f32);
            // Blue-violet into pink and gold: BGR.
            b.push((230.0 - 120.0 * u) as u8);
            b.push((90.0 + 110.0 * v * u) as u8);
            b.push((110.0 + 140.0 * u) as u8);
        }
        b.resize(b.len() + (row - w * 3) as usize, 0);
    }
    b
}

pub fn step(sh: &mut Shell, st: &mut SelfTest) {
    let s = st.step - M10;
    match s {
        0 => {
            uncover_desktop();
            ctx(|c| *c = Ctx::default());
            sh.close_menu();
            sh.hide_start();
            let home = super::paths::user_profile().display().to_string();
            let h = sh.open_folder_window(&home);
            ctx(|c| c.hwnd = h);
            if h.is_none() {
                st.check("m10_folder_window_opens", false, "");
                return st.goto(M10 + 20);
            }
            st.next();
        }
        1 if st.waited(1500) => {
            let Some((h, fw)) = window(sh) else { return st.goto(M10 + 20) };
            // The client area starts at the window's top: no system caption.
            let (mut wr, mut origin) = (RECT::default(), POINT::default());
            unsafe {
                let _ = GetWindowRect(h, &mut wr);
                let _ = ClientToScreen(h, &mut origin);
            }
            let caption = fw.frame.caption;
            st.check(
                "folder_window_draws_its_own_title_bar",
                origin.y == wr.top && caption.iter().all(|r| r.w > 0.0 && r.y < 40.0),
                format!("window top {}, client top {}, buttons {caption:?}", wr.top, origin.y),
            );
            // Tonal glass: Material tints over blurred backdrops everywhere.
            let t = &sh.cfg.theme;
            st.check(
                "glass_surfaces",
                !t.solid && t.menu_background.a < 0.8 && sh.cfg.taskbar.background.a < 0.8 && t.files.content.a < 1.0,
                format!(
                    "menus {:.2}, taskbar {:.2}, folder content {:.2}, folder backdrop {:?}",
                    t.menu_background.a,
                    sh.cfg.taskbar.background.a,
                    t.files.content.a,
                    super::fm::folder_backdrop(&sh.cfg)
                ),
            );
            // The blur is wexplorer's own: a blurred copy of the wallpaper under every
            // surface, so glass shows even where Windows' blur is off (as on CI).
            let picture = sh.gfx.glass.borrow().as_ref().map(|g| {
                let s = unsafe { g.bitmap.GetPixelSize() };
                (s.width, s.height, g.pieces.len())
            });
            st.check(
                "glass_over_blurred_wallpaper",
                t.wallpaper_glass
                    && sh.glass_ready
                    && picture.is_some_and(|(w, h, n)| w > 1 && h > 1 && n > 0)
                    && sh.cfg.taskbar.backdrop == wex_core::config::Backdrop::None,
                format!("picture {picture:?}, ready {}, system backdrop {:?}", sh.glass_ready, sh.cfg.taskbar.backdrop),
            );
            sh.fm_go(h, THIS_PC, None);
            st.next();
        }
        2 => {
            let Some((_, fw)) = window(sh) else { return st.goto(M10 + 20) };
            let loading = fw.tab().loading;
            if loading && !st.waited(10_000) {
                return;
            }
            let t = fw.tab();
            let headers = t.layout.group_headers().len();
            let drives = t.shown.iter().filter(|&&i| t.all[i].key.ends_with(":\\") && t.all[i].key.len() == 3).count();
            st.check(
                "this_pc_tiles_in_groups",
                fw.mode == ViewMode::Tiles && headers >= 2 && drives >= 1,
                format!("mode {:?}, {headers} groups, {drives} drives, {} items", fw.mode, t.shown.len()),
            );
            st.next();
        }
        3 if st.waited(800) => {
            let Some((_, fw)) = window(sh) else { return st.goto(M10 + 20) };
            let measured = fw.drive_space.values().filter(|v| v.is_some()).count();
            st.check("this_pc_shows_drive_usage", measured >= 1, format!("{measured} drives measured"));
            st.shot(sh, "m10-this-pc");
            let Some((_, fw)) = window(sh) else { return st.goto(M10 + 20) };
            // A copy that has run for two seconds, a third done.
            let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let mut progress = wex_core::files::progress::Progress::new();
            for k in 0..=20 {
                let t = k as f32 * 0.1;
                progress.add(t, t / 6.0 + if k % 3 == 0 { 0.004 } else { 0.0 });
            }
            fw.op = Some(OpCard {
                title: "Copying to Downloads".into(),
                started: Instant::now() - Duration::from_secs(2),
                progress,
                cancel: cancel.clone(),
            });
            ctx(|c| c.cancel = Some(cancel));
            let h = fw.hwnd;
            super::shell::invalidate(h);
            st.next();
        }
        4 if st.waited(600) => {
            let Some((_, fw)) = window(sh) else { return st.goto(M10 + 20) };
            let card = op_card_rect(&fw.frame);
            st.check("progress_card_shows", fw.op.as_ref().is_some_and(|o| o.shown()) && card.w > 0.0, format!("{card:?}"));
            st.shot(sh, "m10-progress-card");
            let Some((h, fw)) = window(sh) else { return st.goto(M10 + 20) };
            // Press Cancel the way the mouse does.
            let c = op_cancel_rect(&fw.frame);
            let s = fw.scale();
            let (x, y) = (((c.x + c.w / 2.0) * s) as i32, ((c.y + c.h / 2.0) * s) as i32);
            let lp = LPARAM(((y as isize & 0xFFFF) << 16) | (x as isize & 0xFFFF));
            unsafe {
                let _ = PostMessageW(Some(h), WM_LBUTTONDOWN, WPARAM(1), lp);
                let _ = PostMessageW(Some(h), WM_LBUTTONUP, WPARAM(0), lp);
            }
            st.next();
        }
        5 if st.waited(500) => {
            let Some((_, fw)) = window(sh) else { return st.goto(M10 + 20) };
            let flag = ctx(|c| c.cancel.take()).is_some_and(|c| c.load(std::sync::atomic::Ordering::SeqCst));
            let title = fw.op.as_ref().map(|o| o.title.clone()).unwrap_or_default();
            st.check("progress_card_cancels", flag, format!("title {title:?}"));
            fw.op = None;
            let h = fw.hwnd;
            super::shell::invalidate(h);
            // These checks are of the Classic Start (side panel, folder
            // shortcuts, the sparkle); the styles have their own.
            ctx(|c| c.start_style = Some(sh.cfg_raw.start.style));
            let mut raw = sh.cfg_raw.clone();
            raw.start.style = wex_core::config::StartStyle::Classic;
            sh.apply_config(raw, false);
            sh.show_start(false);
            st.next();
        }
        6 if st.waited(700) => {
            let places = sh.start.as_ref().map_or(0, |s| s.layout.places.len());
            let tree = sh.start.as_ref().map(|s| s.hwnd).and_then(|h| sh.a11y_tree(Kind::Start, h));
            let named = tree.as_ref().is_some_and(|t| t.find_by_name("Documents").is_some() && t.find_by_name("Power").is_some());
            st.check("start_footer_has_folder_shortcuts", places >= 1 && named, format!("{places} places"));
            // The islands taskbar: weather, the dock and status float apart.
            let l = sh.taskbar.last_layout.clone().unwrap_or_default();
            let apart = l.islands.windows(2).all(|w| w[0].right() < w[1].x);
            st.check(
                "taskbar_islands",
                sh.cfg.taskbar.style == TaskbarStyle::Islands && l.islands.len() >= 2 && apart && l.bell.is_some(),
                format!("islands {:?}", l.islands),
            );
            // The weather was fetched (or the reason it was not is known).
            let w = &sh.weather;
            st.check(
                "weather_fetched",
                w.forecast.is_some() || w.error.is_some(),
                format!(
                    "{:?} at {:?}, error {:?}",
                    w.forecast.as_ref().map(|f| format!("{} {}, {}", f.degrees(), f.word(), f.outlook())),
                    w.place,
                    w.error
                ),
            );
            // The Material Start: a side panel (today, recent files) and
            // lock | restart | power.
            let side = sh.start.as_ref().map_or(0.0, |s| s.layout.side.w);
            let parts = tree
                .as_ref()
                .is_some_and(|t| ["Lock", "Restart", "Another colour style", "Jump back in"].iter().all(|n| t.find_by_name(n).is_some()));
            st.check("start_material_layout", side > 200.0 && parts, format!("side panel {side:.0} DIPs"));
            st.shot(sh, "m10-start");
            // The sparkle switches the colour style and keeps Start open.
            let before = sh.cfg.theme.scheme;
            let primary = sh.cfg.theme.tokens.m.primary;
            sh.start_activate(super::startmenu::Target::Sparkle, false);
            let after = sh.cfg.theme.scheme;
            let saved = std::fs::read_to_string(&sh.cfg_path).unwrap_or_default().contains(&format!("scheme = \"{}\"", after.key()));
            st.check(
                "sparkle_cycles_colour_style",
                after == before.next() && saved && sh.start_visible(),
                format!("{before:?} -> {after:?}, primary {primary:?} -> {:?}, saved {saved}", sh.cfg.theme.tokens.m.primary),
            );
            // Back to where it was (the style cycles through five).
            for _ in 0..4 {
                sh.start_activate(super::startmenu::Target::Sparkle, false);
            }
            sh.hide_start();
            if let Some(style) = ctx(|c| c.start_style.take()) {
                let mut raw = sh.cfg_raw.clone();
                raw.start.style = style;
                sh.apply_config(raw, false);
            }
            // The floating dock.
            let raw = sh.cfg_raw.clone();
            ctx(|c| c.raw = Some(raw.clone()));
            let mut dock = raw;
            dock.taskbar.style = TaskbarStyle::Dock;
            sh.set_config(dock);
            st.next();
        }
        7 if st.waited(1200) => {
            let (r, band) = (sh.taskbar.rect, sh.taskbar.band);
            let inside = r.left > band.left && r.right < band.right && r.top >= band.top && r.bottom <= band.bottom;
            st.check(
                "dock_floats_centered",
                inside && ((r.left - band.left) - (band.right - r.right)).abs() <= 2,
                format!("dock {r:?} in {band:?}"),
            );
            st.shot(sh, "m10-dock");
            let mut dark = ctx(|c| c.raw.clone()).unwrap_or_default();
            dark.theme.mode = ThemeMode::Dark;
            sh.set_config(dark);
            st.next();
        }
        8 if st.waited(1200) => {
            let (t, f) = (&sh.cfg.theme.tokens, &sh.cfg.theme.files);
            st.check("dark_mode_everywhere", t.dark && f.dark && !sh.cfg.theme.high_contrast, "");
            st.shot(sh, "m10-dark");
            let mut light = ctx(|c| c.raw.clone()).unwrap_or_default();
            light.theme.mode = ThemeMode::Light;
            sh.set_config(light);
            st.next();
        }
        9 if st.waited(1200) => {
            let (t, f) = (&sh.cfg.theme.tokens, &sh.cfg.theme.files);
            st.check("light_mode_everywhere", !t.dark && !f.dark, "");
            st.shot(sh, "m10-light");
            // The Material folder: cards, folders above files, filter chips.
            let dir = cards_dir();
            let _ = std::fs::remove_dir_all(&dir);
            for d in ["Brand system", "Research"] {
                let _ = std::fs::create_dir_all(dir.join(d));
            }
            let _ = std::fs::write(dir.join("Hero shot.bmp"), gradient_bmp(160, 100));
            let _ = std::fs::write(dir.join("Launch film.mp4"), [0u8; 2048]);
            let _ = std::fs::write(dir.join("Tokens.json"), "{ \"primary\": \"#4f5bd5\" }\r\n");
            let _ = std::fs::write(dir.join("Notes.txt"), "Cards, chips and springs.\r\n");
            let Some((h, _)) = window(sh) else { return st.goto(M10 + 20) };
            let cards = ViewMode::ALL.iter().position(|m| *m == ViewMode::Cards).unwrap_or(0) as u32;
            sh.fm_command(h, super::fm::cmd::VIEW_BASE + cards);
            sh.fm_go(h, &dir.display().to_string(), None);
            st.next();
        }
        10 => {
            let Some((h, fw)) = window(sh) else { return st.goto(M10 + 20) };
            if (fw.tab().loading || fw.tab().shown.len() < 6) && !st.waited(8000) {
                return;
            }
            let t = fw.tab();
            let (mode, groups, cols, n) = (fw.mode, t.layout.groups.clone(), t.layout.cols, t.shown.len());
            let chips = fw.frame.chips.len();
            let count = |sh: &mut Shell, k: WKind| {
                sh.fm_set_kind(h, k);
                sh.fm(h).map_or(0, |fw| fw.tab().shown.len())
            };
            let images = count(sh, WKind::Images);
            let folders = count(sh, WKind::Folders);
            let all = count(sh, WKind::All);
            st.check(
                "folder_cards_and_chips",
                mode == ViewMode::Cards && groups == [0, 2] && cols >= 2 && chips == 6 && n == 6 && images == 1 && folders == 2 && all == 6,
                format!("mode {mode:?}, groups {groups:?}, {cols} columns, {chips} chips, {n} items; images {images}, folders {folders}, all {all}"),
            );
            super::shell::invalidate(h);
            st.next();
        }
        11 if st.waited(900) => {
            st.shot(sh, "m10-files-cards");
            // Select the first file: the selection bar takes the chips' place.
            let Some((h, fw)) = window(sh) else { return st.goto(M10 + 20) };
            fw.tab_mut().sel.only(2);
            let Some(i) = sh.folders.iter().position(|f| f.hwnd == h) else { return st.goto(M10 + 20) };
            let fw = &sh.folders[i];
            let actions: Vec<CmdButton> = fw.actions(false).into_iter().map(|a| a.0).collect();
            let chip = fw.frame.chips.get(1).map(|c| {
                let r = c.1;
                wex_core::Point::new(r.x + r.w / 2.0, r.y + r.h / 2.0)
            });
            let over_chip = chip.map(|p| sh.fm_hit(fw, p));
            let clear = sh.fm_hit(fw, {
                let r = fw.frame.clear_sel;
                wex_core::Point::new(r.x + r.w / 2.0, r.y + r.h / 2.0)
            });
            let want = [CmdButton::Select, CmdButton::Cut, CmdButton::Copy, CmdButton::Rename, CmdButton::Delete];
            st.check(
                "folder_selection_bar",
                want.iter().all(|c| actions.contains(c)) && !matches!(over_chip, Some(Hit::Chip(_))) && clear == Hit::ClearSel,
                format!("actions {actions:?}; over a chip {over_chip:?}; clear {clear:?}"),
            );
            super::shell::invalidate(h);
            st.next();
        }
        12 if st.waited(900) => {
            st.shot(sh, "m10-files-selected");
            if let Some((h, _)) = window(sh) {
                sh.fm_command(h, super::fm::cmd::SELECT_NONE);
                let details = ViewMode::ALL.iter().position(|m| *m == ViewMode::Details).unwrap_or(0) as u32;
                sh.fm_command(h, super::fm::cmd::VIEW_BASE + details);
            }
            let _ = std::fs::remove_dir_all(cards_dir());
            st.goto(M10 + 20);
        }
        20 => {
            if let Some(raw) = ctx(|c| c.raw.take()) {
                sh.set_config(raw);
            }
            if let Some(h) = ctx(|c| c.hwnd.take()) {
                unsafe {
                    let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
            st.next();
        }
        21 if st.waited(800) => {
            st.check(
                "m10_settings_restored",
                sh.cfg.taskbar.style == sh.cfg_raw.taskbar.style && sh.cfg_raw.theme.mode == ThemeMode::Auto,
                "",
            );
            st.goto(AFTER);
        }
        _ => {}
    }
}
