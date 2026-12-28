//! Task View (Win+Tab): every window on the current desktop as a large live
//! preview, and a strip of virtual desktops below them. Click a window to
//! switch to it, a desktop to go there, "+" for a new desktop; drag a window
//! onto a desktop to move it there; right-click a window for more.

use std::time::Instant;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MonitorFromWindow, MONITOR_DEFAULTTONEAREST};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetCapture, ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VIRTUAL_KEY, VK_DELETE, VK_DOWN, VK_ESCAPE,
    VK_LEFT, VK_RETURN, VK_RIGHT, VK_SPACE, VK_TAB, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::i18n::{tr, tr_fmt};
use wex_core::keys::{Arrow, DesktopKey};
use wex_core::menu::MenuItem;
use wex_core::switcher::{card_at, grid_layout, navigate, Card};
use wex_core::taskbar::wants_button;
use wex_core::{Color, Point, Rect};
use wex_win::gfx::{Align, Surface, TextStyle};
use wex_win::thumb::Thumb;
use wex_win::util::{loword, x_of, y_of, WM_MOUSELEAVE};
use wex_win::window::{self, CreateSpec};
use wex_win::{backdrop, icons};

use super::motion::OpenMotion;
use super::popup::{AnchorKind, Purpose};
use super::shell::{self, Shell, CLASS_TASKVIEW};
use super::startmenu::force_foreground;
use super::switcher::{close_rect, paint_card, thumb_rect, window_aspect, CardLook, Entry};
use super::vdesk::{Desktop, VDesks};
use super::{log, sysactions, tracker};

const TITLE_H: f32 = 30.0;
const GAP: f32 = 28.0;
const MARGIN: f32 = 48.0;
const DESK_W: f32 = 172.0;
const DESK_H: f32 = 104.0;
const STRIP_PAD: f32 = 20.0;

/// Menu ids for a window's right-click menu.
pub mod ids {
    pub const CLOSE: u32 = 1;
    pub const PIN: u32 = 2;
    pub const NEW_DESKTOP: u32 = 3;
    /// Move to desktop N: MOVE_BASE + N.
    pub const MOVE_BASE: u32 = 100;
}

struct DeskCard {
    desk: Desktop,
    label: String,
    rect: Rect,
    current: bool,
    icons: Vec<ID2D1Bitmap1>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Hit {
    Card(usize),
    CardClose(usize),
    Desk(usize),
    DeskClose(usize),
    NewDesk,
}

struct Drag {
    index: usize,
    start: Point,
    active: bool,
}

pub struct TaskView {
    pub hwnd: HWND,
    surface: Surface,
    pub entries: Vec<Entry>,
    cards: Vec<Card>,
    thumbs: Vec<Option<Thumb>>,
    desks: Vec<DeskCard>,
    new_desk: Option<Rect>,
    sel: usize,
    hover: Option<Hit>,
    drag: Option<Drag>,
    tracking: bool,
    size: (f32, f32),
    scale: f32,
}

/// The controller's timer: try the desktop manager again.
pub const TIMER_VDESK_RETRY: usize = 53;
/// How many times connecting to the desktop manager is tried.
const VDESK_TRIES: u32 = 5;

impl TaskView {
    pub fn card_count(&self) -> usize {
        self.cards.len()
    }

    pub fn thumb_count(&self) -> usize {
        self.thumbs.iter().filter(|t| t.is_some()).count()
    }

    pub fn desk_count(&self) -> usize {
        self.desks.len()
    }

    /// Center of card `i` in screen pixels (for the self-test).
    pub fn card_center(&self, i: usize) -> Option<(i32, i32)> {
        let c = self.cards.get(i)?;
        let mut r = windows::Win32::Foundation::RECT::default();
        unsafe { GetWindowRect(self.hwnd, &mut r) }.ok()?;
        Some((r.left + ((c.thumb.x + c.thumb.w / 2.0) * self.scale) as i32, r.top + ((c.thumb.y + c.thumb.h / 2.0) * self.scale) as i32))
    }

    pub fn index_of(&self, hwnd: HWND) -> Option<usize> {
        self.entries.iter().position(|e| e.hwnd == hwnd)
    }

    fn hit(&self, p: Point) -> Option<Hit> {
        for (i, d) in self.desks.iter().enumerate() {
            if d.rect.contains(p) {
                return Some(if self.desks.len() > 1 && desk_close(d.rect).contains(p) { Hit::DeskClose(i) } else { Hit::Desk(i) });
            }
        }
        if self.new_desk.is_some_and(|r| r.contains(p)) {
            return Some(Hit::NewDesk);
        }
        let i = card_at(&self.cards, p.x, p.y)?;
        Some(if close_rect(&self.cards[i], TITLE_H).contains(p) { Hit::CardClose(i) } else { Hit::Card(i) })
    }
}

fn desk_close(r: Rect) -> Rect {
    Rect::new(r.right() - 26.0, r.y + 4.0, 22.0, 22.0)
}

impl Shell {
    pub fn task_view_open(&self) -> bool {
        self.task_view.is_some()
    }

    /// The desktop manager, connected on first use (and again if it went away).
    pub fn vdesks(&mut self) -> Option<&VDesks> {
        if !self.cfg.switcher.virtual_desktops {
            return None;
        }
        let stale = self.vdesk.as_ref().is_some_and(|v| v.current().is_none());
        if self.vdesk.is_none() || stale {
            // After a failure, again only while the retries last, and not
            // more than every second and a half.
            let (tries, last) = self.vdesk_tries;
            let retry = tries < VDESK_TRIES && last.is_none_or(|t| t.elapsed() >= std::time::Duration::from_millis(1500));
            if self.vdesk_error.is_some() && !stale && !retry {
                return None;
            }
            let found = if self.guards.is_forced(wex_core::guard::Guard::VirtualDesktops) {
                Err("turned off for a test (WEX_BREAK)".to_owned())
            } else {
                VDesks::connect()
            };
            let before = self.guards.hidden(wex_core::guard::Guard::VirtualDesktops);
            match found {
                Ok((v, how)) => {
                    if self.vdesk_tries.0 > 0 {
                        log::info(&format!("virtual desktops connected after {} failed tries", self.vdesk_tries.0));
                    }
                    self.vdesk = Some(v);
                    self.vdesk_error = None;
                    self.vdesk_tries = (0, None);
                    self.guard(wex_core::guard::Guard::VirtualDesktops, Ok(how));
                }
                Err(e) => {
                    log::warn(&format!("virtual desktops unavailable: {e}"));
                    self.vdesk = None;
                    self.vdesk_error = Some(e.clone());
                    let forced = self.guards.is_forced(wex_core::guard::Guard::VirtualDesktops);
                    let tries = self.vdesk_tries.0 + 1;
                    self.vdesk_tries = (tries, Some(std::time::Instant::now()));
                    if !forced && tries < VDESK_TRIES {
                        // 2, 4, 8 and 16 seconds on; only the last failure
                        // turns them off (and says so).
                        unsafe {
                            windows::Win32::UI::WindowsAndMessaging::SetTimer(
                                Some(self.controller),
                                TIMER_VDESK_RETRY,
                                1000 << tries,
                                None,
                            );
                        }
                    } else {
                        self.guard(wex_core::guard::Guard::VirtualDesktops, Err(e));
                    }
                }
            }
            if before != self.guards.hidden(wex_core::guard::Guard::VirtualDesktops) {
                self.guards_changed();
            }
        }
        self.vdesk.as_ref()
    }

    pub fn toggle_task_view(&mut self) {
        if self.task_view.is_some() {
            self.close_task_view();
        } else {
            self.open_task_view();
        }
    }

    pub fn close_task_view(&mut self) {
        if let Some(tv) = self.task_view.take() {
            if unsafe { GetCapture() } == tv.hwnd {
                let _ = unsafe { ReleaseCapture() };
            }
            let hwnd = tv.hwnd;
            drop(tv);
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
        }
    }

    pub fn open_task_view(&mut self) {
        let t0 = Instant::now();
        self.cancel_switcher();
        self.close_menu();
        if self.start_visible() {
            self.hide_start();
        }
        let fg = unsafe { GetForegroundWindow() };
        let mon = if fg.is_invalid() {
            let mut p = POINT::default();
            let _ = unsafe { GetCursorPos(&mut p) };
            unsafe { MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST) }
        } else {
            unsafe { MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST) }
        };
        let Some(mon) = window::monitor_info(mon) else { return };
        let rect = mon.work;
        let hwnd = match window::create_window(&CreateSpec {
            class: CLASS_TASKVIEW,
            title: tr("Task View"),
            style: WS_POPUP,
            ex_style: WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP,
            rect,
            owner: None,
        }) {
            Ok(h) => h,
            Err(e) => {
                log::error(&format!("task view window: {e}"));
                return;
            }
        };
        let surface = match Surface::with_layer(&self.gfx, hwnd, rect.width() as u32, rect.height() as u32, mon.dpi, false) {
            Ok(mut s) => {
                s.set_label("task_view");
                s
            }
            Err(e) => {
                log::error(&format!("task view surface: {e}"));
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                return;
            }
        };
        backdrop::apply(hwnd, self.cfg.taskbar.backdrop, self.cfg.theme.menu_background, self.cfg.theme.tokens.dark);
        let scale = wex_win::gfx::ui_scale(mon.dpi);
        let size = (rect.width() as f32 / scale, rect.height() as f32 / scale);
        self.task_view = Some(TaskView {
            hwnd,
            surface,
            entries: Vec::new(),
            cards: Vec::new(),
            thumbs: Vec::new(),
            desks: Vec::new(),
            new_desk: None,
            sel: 0,
            hover: None,
            drag: None,
            tracking: false,
            size,
            scale,
        });
        self.task_view_reload();
        self.paint_task_view();
        let motion = self.motion();
        if let Some(tv) = &self.task_view {
            motion.open(&tv.surface, OpenMotion::Fade);
        }
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
        force_foreground(hwnd);
        let (n, d) = self.task_view.as_ref().map(|t| (t.cards.len(), t.desks.len())).unwrap_or((0, 0));
        log::info(&format!("task view shown with {n} windows and {d} desktops in {:.1} ms", t0.elapsed().as_secs_f64() * 1000.0));
        wex_win::gfx::record_latency(wex_core::perf::lat::TASK_VIEW_OPEN, t0.elapsed().as_secs_f64() * 1000.0);
    }

    /// (Re)build the windows and desktops shown.
    fn task_view_reload(&mut self) {
        let entries = self.switchable_windows();
        // The desktops strip.
        let own = self.own_pid;
        let mut desk_info: Vec<(Desktop, String, bool, Vec<HWND>)> = Vec::new();
        if let Some(v) = self.vdesks() {
            let cur = v.current().map(|d| d.id);
            let all = v.desktops();
            let windows = all_app_windows(own);
            for (i, d) in all.iter().enumerate() {
                let on: Vec<HWND> = windows.iter().copied().filter(|&h| v.window_desktop(h) == Some(d.id)).take(5).collect();
                desk_info.push((d.clone(), d.label(i), Some(d.id) == cur, on));
            }
        }
        let icon_px = (20.0 * self.taskbar.scale()).round() as u32;
        let desks: Vec<(Desktop, String, bool, Vec<ID2D1Bitmap1>)> = desk_info
            .into_iter()
            .map(|(d, label, cur, wins)| {
                let icons = wins.into_iter().filter_map(|h| self.window_icon(tracker::id_of(h), icon_px)).collect();
                (d, label, cur, icons)
            })
            .collect();
        let gfx = self.gfx.clone();
        let Some(tv) = &mut self.task_view else { return };
        let (w, h) = tv.size;
        let strip_h = if desks.is_empty() { 0.0 } else { DESK_H + 2.0 * STRIP_PAD };
        let area = Rect::new(MARGIN, MARGIN, (w - 2.0 * MARGIN).max(1.0), (h - 2.0 * MARGIN - strip_h).max(1.0));
        let big_px = (64.0 * tv.scale).round() as u32;
        let mut entries = entries;
        for e in entries.iter_mut().filter(|e| e.minimized) {
            e.big_icon = icons::window_icon(&gfx, e.hwnd, big_px);
        }
        let aspects: Vec<f32> = entries.iter().map(|e| window_aspect(e.hwnd, e.minimized)).collect();
        let cards = grid_layout(&aspects, area, TITLE_H, GAP, area.h * 0.62);
        tv.thumbs.clear();
        tv.thumbs = entries
            .iter()
            .zip(&cards)
            .map(|(e, c)| {
                if e.minimized {
                    return None;
                }
                let t = Thumb::register(tv.hwnd, e.hwnd)?;
                t.place(thumb_rect(&t, c.thumb, tv.scale), 255);
                Some(t)
            })
            .collect();
        // Desktop cards, centered, with "+" at the end.
        let n = desks.len() as f32;
        let total = n * DESK_W + n * 16.0 + 64.0;
        let mut x = (w - total) / 2.0;
        let y = h - strip_h + STRIP_PAD;
        tv.desks = desks
            .into_iter()
            .map(|(desk, label, current, icons)| {
                let rect = Rect::new(x, y, DESK_W, DESK_H);
                x += DESK_W + 16.0;
                DeskCard { desk, label, rect, current, icons }
            })
            .collect();
        tv.new_desk = (!tv.desks.is_empty()).then(|| Rect::new(x, y + (DESK_H - 64.0) / 2.0, 64.0, 64.0));
        tv.sel = tv.sel.min(cards.len().saturating_sub(1));
        tv.entries = entries;
        tv.cards = cards;
        tv.hover = None;
    }

    fn paint_task_view(&mut self) {
        let glyphs = self.glyph_font();
        let theme = self.cfg.theme.clone();
        let Some(tv) = &mut self.task_view else { return };
        shell::validate_paint(tv.hwnd);
        let (w, h) = tv.size;
        let hover = tv.hover;
        let dragging = tv.drag.as_ref().filter(|d| d.active).map(|d| d.index);
        let label = TextStyle::new(&theme.font_family, theme.font_size).align(Align::Center);
        let glyph = TextStyle::new(&glyphs, 10.0).align(Align::Center);
        let plus = TextStyle::new(&glyphs, 16.0).align(Align::Center);
        let empty = TextStyle::new(&theme.font_family, wex_core::design::ty::snap(theme.font_size * 1.4)).align(Align::Center);
        let (cards, entries, desks, new_desk, sel) = (&tv.cards, &tv.entries, &tv.desks, tv.new_desk, tv.sel);
        let has_thumb: Vec<bool> = tv.thumbs.iter().map(|t| t.is_some()).collect();
        let r = tv.surface.draw(|p| {
            p.clear(Color::TRANSPARENT);
            // Frosted: the blurred wallpaper under a tint, so the windows
            // behind step back and only the thumbnails speak.
            let all = Rect::new(0.0, 0.0, w, h);
            let t = &theme.tokens;
            if !theme.high_contrast && p.backdrop(all, 0.0) {
                p.fill_rect(all, t.flyout.with_alpha(0.55));
            } else {
                p.fill_rect(all, t.smoke.with_alpha((t.smoke.a + 0.3).min(0.85)));
            }
            if cards.is_empty() {
                p.text(tr("No open windows on this desktop"), Rect::new(0.0, MARGIN, w, h / 2.0), &empty, theme.foreground_dim);
            }
            for (i, (c, e)) in cards.iter().zip(entries).enumerate() {
                let hovered = matches!(hover, Some(Hit::Card(j) | Hit::CardClose(j)) if j == i);
                let look = CardLook {
                    title: &e.title,
                    icon: e.icon.as_ref(),
                    big_icon: e.big_icon.as_ref(),
                    selected: i == sel,
                    hovered: hovered && dragging.is_none(),
                    close_hot: hover == Some(Hit::CardClose(i)),
                    no_preview: !has_thumb.get(i).copied().unwrap_or(false),
                };
                paint_card(p, c, &look, TITLE_H, &theme, &glyphs);
            }
            for (i, d) in desks.iter().enumerate() {
                let hot = matches!(hover, Some(Hit::Desk(j) | Hit::DeskClose(j)) if j == i);
                p.fill_round(d.rect, theme.corner_radius + 2.0, if hot { theme.menu_hover } else { theme.input_background });
                if d.current {
                    p.stroke_round(d.rect.inset(1.0, 1.0), theme.corner_radius + 2.0, theme.accent, 2.0);
                }
                let s = 20.0;
                let total = d.icons.len() as f32 * (s + 6.0) - 6.0;
                let mut x = d.rect.x + (d.rect.w - total) / 2.0;
                for icon in &d.icons {
                    p.icon(icon, Rect::new(x, d.rect.y + 26.0, s, s), 1.0);
                    x += s + 6.0;
                }
                p.text(&d.label, Rect::new(d.rect.x + 8.0, d.rect.bottom() - 34.0, d.rect.w - 16.0, 26.0), &label, theme.foreground);
                if hot && desks.len() > 1 {
                    let c = desk_close(d.rect);
                    if hover == Some(Hit::DeskClose(i)) {
                        p.fill_round(c, 4.0, Color::parse("#C42B1C").unwrap_or(theme.error));
                    }
                    p.text("\u{E8BB}", c, &glyph, theme.foreground);
                }
            }
            if let Some(r) = new_desk {
                p.fill_round(r, r.w / 2.0, if hover == Some(Hit::NewDesk) { theme.menu_hover } else { theme.input_background });
                p.text("\u{E710}", r, &plus, theme.foreground);
            }
        });
        if let Err(e) = r {
            self.render_failed("task view", &e);
        }
    }

    /// Switch to the window of card `i` and close Task View.
    fn task_view_activate(&mut self, i: usize) {
        let Some(h) = self.task_view.as_ref().and_then(|t| t.entries.get(i)).map(|e| e.hwnd) else { return };
        self.close_task_view();
        sysactions::bring_to_front(h);
    }

    fn task_view_close_window(&mut self, i: usize) {
        let Some(h) = self.task_view.as_ref().and_then(|t| t.entries.get(i)).map(|e| e.hwnd) else { return };
        sysactions::close(h);
        if let Some(tv) = &mut self.task_view {
            tv.entries.remove(i);
            tv.thumbs.clear();
        }
        // Let it go away before relisting.
        unsafe {
            let _ = SetTimer(self.task_view.as_ref().map(|t| t.hwnd), 1, 150, None);
        }
    }

    /// Go to desktop `d` (closing Task View).
    fn task_view_switch_desktop(&mut self, i: usize) {
        let Some(d) = self.task_view.as_ref().and_then(|t| t.desks.get(i)).map(|d| d.desk.clone()) else { return };
        self.close_task_view();
        if let Some(v) = self.vdesks() {
            v.switch(&d);
        }
    }

    fn task_view_new_desktop(&mut self) {
        if let Some(v) = self.vdesks() {
            v.create();
        }
        self.task_view_reload();
        self.paint_task_view();
    }

    fn task_view_remove_desktop(&mut self, i: usize) {
        let desks: Vec<Desktop> = self.task_view.as_ref().map(|t| t.desks.iter().map(|d| d.desk.clone()).collect()).unwrap_or_default();
        if desks.len() < 2 || i >= desks.len() {
            return;
        }
        let fallback = if i == 0 { desks[1].clone() } else { desks[i - 1].clone() };
        if let Some(v) = self.vdesks() {
            v.remove(&desks[i], &fallback);
        }
        self.task_view_reload();
        self.paint_task_view();
    }

    fn task_view_move_to(&mut self, card: usize, desk: usize) {
        let Some(tv) = &self.task_view else { return };
        let (Some(h), Some(d)) = (tv.entries.get(card).map(|e| e.hwnd), tv.desks.get(desk).map(|d| d.desk.clone())) else { return };
        if tv.desks[desk].current {
            return;
        }
        let moved = self.vdesks().is_some_and(|v| v.move_window(h, &d));
        log::info(&format!("moved {:?} to {}: {moved}", tracker::title(h), d.label(desk)));
        self.task_view_reload();
        self.paint_task_view();
    }

    /// Win+Ctrl+Left/Right/D/F4.
    pub fn desktop_key(&mut self, k: DesktopKey) {
        self.close_task_view();
        let Some(v) = self.vdesks() else { return };
        let all = v.desktops();
        let Some(cur) = v.current_index() else { return };
        let ok = match k {
            DesktopKey::Left => cur > 0 && v.switch(&all[cur - 1]),
            DesktopKey::Right => cur + 1 < all.len() && v.switch(&all[cur + 1]),
            DesktopKey::New => v.create().is_some_and(|d| v.switch(&d)),
            DesktopKey::Close => {
                let fallback = if cur > 0 { all.get(cur - 1) } else { all.get(1) };
                fallback.is_some_and(|f| v.remove(&all[cur], f))
            }
        };
        log::info(&format!("desktop {k:?}: {ok}; now {:?} of {}", v.current_index().map(|i| i + 1), v.count()));
    }

    /// A Task View window's right-click menu.
    fn task_view_menu(&mut self, i: usize, at: (i32, i32)) {
        let Some(h) = self.task_view.as_ref().and_then(|t| t.entries.get(i)).map(|e| e.hwnd) else { return };
        let desks: Vec<(String, bool)> =
            self.task_view.as_ref().map(|t| t.desks.iter().map(|d| (d.label.clone(), d.current)).collect()).unwrap_or_default();
        let pinned = self.vdesks().is_some_and(|v| v.is_pinned(h));
        let mut items = Vec::new();
        if !desks.is_empty() {
            let mut sub: Vec<MenuItem> = desks
                .iter()
                .enumerate()
                .filter(|(_, d)| !d.1)
                .map(|(k, d)| MenuItem::action(ids::MOVE_BASE + k as u32, d.0.clone()))
                .collect();
            sub.push(MenuItem::action(ids::NEW_DESKTOP, tr("New desktop")));
            items.push(MenuItem::submenu(tr("Move to"), sub));
            items.push(MenuItem::action(ids::PIN, tr("Show this window on all desktops")).checked(pinned));
        }
        items.push(MenuItem::action(ids::CLOSE, tr("Close")));
        self.show_menu(Purpose::TaskViewWindow(h.0 as isize), items, at, AnchorKind::AtPoint);
    }

    pub fn task_view_menu_command(&mut self, hwnd: isize, id: u32) {
        let h = HWND(hwnd as *mut _);
        match id {
            ids::CLOSE => {
                if let Some(i) = self.task_view.as_ref().and_then(|t| t.index_of(h)) {
                    self.task_view_close_window(i);
                } else {
                    sysactions::close(h);
                }
            }
            ids::PIN => {
                if let Some(v) = self.vdesks() {
                    let on = v.is_pinned(h);
                    v.set_pinned(h, !on);
                }
                self.task_view_reload();
                self.paint_task_view();
            }
            ids::NEW_DESKTOP => {
                let moved = self.vdesks().and_then(|v| v.create().map(|d| v.move_window(h, &d)));
                log::info(&format!("moved {:?} to a new desktop: {moved:?}", tracker::title(h)));
                self.task_view_reload();
                self.paint_task_view();
            }
            n if n >= ids::MOVE_BASE => {
                if let Some(card) = self.task_view.as_ref().and_then(|t| t.index_of(h)) {
                    self.task_view_move_to(card, (n - ids::MOVE_BASE) as usize);
                }
            }
            _ => {}
        }
        if let Some(tv) = &self.task_view {
            force_foreground(tv.hwnd);
        }
    }

    fn task_view_key(&mut self, vk: VIRTUAL_KEY) {
        let Some(tv) = &mut self.task_view else { return };
        let n = tv.cards.len();
        let arrow = match vk {
            VK_LEFT => Some(Arrow::Left),
            VK_RIGHT => Some(Arrow::Right),
            VK_UP => Some(Arrow::Up),
            VK_DOWN => Some(Arrow::Down),
            _ => None,
        };
        if let Some(a) = arrow {
            tv.sel = navigate(&tv.cards, tv.sel, a);
            wex_win::uia::focus_changed(tv.hwnd, wex_core::a11y::id(1, tv.sel));
            return self.paint_task_view();
        }
        match vk {
            VK_TAB if n > 0 => {
                tv.sel = (tv.sel + 1) % n;
                wex_win::uia::focus_changed(tv.hwnd, wex_core::a11y::id(1, tv.sel));
                self.paint_task_view();
            }
            VK_RETURN | VK_SPACE if n > 0 => {
                let i = tv.sel;
                self.task_view_activate(i);
            }
            VK_DELETE if n > 0 => {
                let i = tv.sel;
                self.task_view_close_window(i);
            }
            VK_ESCAPE => self.close_task_view(),
            _ => {}
        }
    }

    pub fn task_view_message(&mut self, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        let point = |tv: &TaskView| Point::new(x_of(lp) as f32 / tv.scale, y_of(lp) as f32 / tv.scale);
        match msg {
            WM_PAINT => {
                self.paint_task_view();
                Some(LRESULT(0))
            }
            WM_TIMER => {
                unsafe {
                    let _ = KillTimer(Some(hwnd), wp.0);
                }
                self.task_view_reload();
                self.paint_task_view();
                Some(LRESULT(0))
            }
            WM_ACTIVATE => {
                // Clicking elsewhere closes it, like Start (not our own menu).
                let menu_open = self.menu.is_some();
                if loword(wp) == WA_INACTIVE && !menu_open {
                    let next = HWND(lp.0 as *mut _);
                    let ours = self.menu.as_ref().is_some_and(|m| m.hwnd == next);
                    if !ours {
                        // Close after this message: destroying the window inside its own activation change is fragile.
                        unsafe {
                            let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                        }
                    }
                }
                None
            }
            WM_CLOSE => {
                self.close_task_view();
                Some(LRESULT(0))
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                self.task_view_key(VIRTUAL_KEY(wp.0 as u16));
                Some(LRESULT(0))
            }
            WM_MOUSEMOVE => {
                let Some(tv) = &mut self.task_view else { return Some(LRESULT(0)) };
                let p = point(tv);
                if !tv.tracking {
                    let mut t = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    unsafe {
                        let _ = TrackMouseEvent(&mut t);
                    }
                    tv.tracking = true;
                }
                if let Some(d) = &mut tv.drag {
                    if !d.active && ((p.x - d.start.x).abs() > 6.0 || (p.y - d.start.y).abs() > 6.0) {
                        d.active = true;
                    }
                    if d.active {
                        // The preview follows the mouse, at half size.
                        let i = d.index;
                        if let (Some(Some(t)), Some(c)) = (tv.thumbs.get(i), tv.cards.get(i)) {
                            let r = Rect::new(p.x - c.thumb.w / 4.0, p.y - c.thumb.h / 4.0, c.thumb.w / 2.0, c.thumb.h / 2.0);
                            t.place(thumb_rect(t, r, tv.scale), 200);
                        }
                    }
                }
                let hit = tv.hit(p);
                if hit != tv.hover {
                    tv.hover = hit;
                    self.paint_task_view();
                }
                Some(LRESULT(0))
            }
            WM_MOUSELEAVE => {
                if let Some(tv) = &mut self.task_view {
                    tv.tracking = false;
                    if tv.drag.is_none() {
                        tv.hover = None;
                    }
                }
                self.paint_task_view();
                Some(LRESULT(0))
            }
            WM_LBUTTONDOWN => {
                let Some(tv) = &mut self.task_view else { return Some(LRESULT(0)) };
                let p = point(tv);
                if let Some(Hit::Card(i)) = tv.hit(p) {
                    tv.drag = Some(Drag { index: i, start: p, active: false });
                    unsafe { SetCapture(hwnd) };
                }
                Some(LRESULT(0))
            }
            WM_LBUTTONUP => {
                let Some(tv) = &mut self.task_view else { return Some(LRESULT(0)) };
                let p = point(tv);
                let drag = tv.drag.take();
                if unsafe { GetCapture() } == hwnd {
                    let _ = unsafe { ReleaseCapture() };
                }
                let hit = tv.hit(p);
                match (drag, hit) {
                    (Some(d), Some(Hit::Desk(k) | Hit::DeskClose(k))) if d.active => self.task_view_move_to(d.index, k),
                    (Some(d), _) if d.active => {
                        // Dropped elsewhere: put the preview back.
                        self.task_view_reload();
                        self.paint_task_view();
                    }
                    (_, Some(Hit::Card(i))) => self.task_view_activate(i),
                    (_, Some(Hit::CardClose(i))) => self.task_view_close_window(i),
                    (_, Some(Hit::Desk(k))) => self.task_view_switch_desktop(k),
                    (_, Some(Hit::DeskClose(k))) => self.task_view_remove_desktop(k),
                    (_, Some(Hit::NewDesk)) => self.task_view_new_desktop(),
                    (_, None) => self.close_task_view(),
                }
                Some(LRESULT(0))
            }
            WM_RBUTTONUP => {
                let Some(tv) = &self.task_view else { return Some(LRESULT(0)) };
                if let Some(Hit::Card(i) | Hit::CardClose(i)) = tv.hit(point(tv)) {
                    let mut pt = POINT { x: x_of(lp), y: y_of(lp) };
                    let _ = unsafe { windows::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut pt) };
                    self.task_view_menu(i, (pt.x, pt.y));
                }
                Some(LRESULT(0))
            }
            _ => None,
        }
    }
}

/// Top-level app windows on any desktop (windows on other desktops are
/// cloaked, which the taskbar's test would reject).
impl Shell {
    pub fn task_view_a11y(&mut self) -> Option<wex_core::a11y::Tree> {
        use wex_core::a11y::{id, Node, Role, Tree};
        let tv = self.task_view.as_ref()?;
        let origin = wex_win::window::window_rect(tv.hwnd);
        let px = |r: Rect| super::a11y::to_px(origin, tv.scale, r);
        let mut t = Tree::new(Role::Window, tr("Task view"), origin);
        let span = tv.cards.iter().map(|c| c.frame).reduce(|a, b| a.union(b)).unwrap_or_default();
        let list = t.add(0, Node::new(id(9, 0), Role::List, tr("Windows"), px(span)));
        for (i, (e, card)) in tv.entries.iter().zip(&tv.cards).enumerate() {
            let name = if e.minimized { format!("{}, minimized", e.title) } else { e.title.clone() };
            let item =
                t.add(list, Node::item(id(1, i), Role::ListItem, name, px(card.frame)).with_selected(tv.sel == i).with_focus(tv.sel == i));
            t.add(item, Node::button(id(2, i), tr("Close window"), px(close_rect(card, TITLE_H))));
        }
        let span = tv.desks.iter().map(|d| d.rect).chain(tv.new_desk).reduce(|a, b| a.union(b)).unwrap_or_default();
        let desks = t.add(0, Node::new(id(9, 1), Role::List, tr("Desktops"), px(span)));
        for (i, d) in tv.desks.iter().enumerate() {
            let item = t.add(desks, Node::item(id(3, i), Role::ListItem, d.label.clone(), px(d.rect)).with_selected(d.current));
            if tv.desks.len() > 1 {
                t.add(item, Node::button(id(4, i), tr_fmt("Close {name}", &[("name", &d.label)]), px(desk_close(d.rect))));
            }
        }
        if let Some(r) = tv.new_desk {
            t.add(desks, Node::button(id(5, 0), tr("New desktop"), px(r)));
        }
        Some(t)
    }

    pub fn task_view_a11y_act(&mut self, node: u32, action: wex_core::a11y::Action) {
        use wex_core::a11y::Action;
        let (cat, i) = wex_core::a11y::split_id(node);
        match (cat, action) {
            (1, Action::Invoke) => self.task_view_activate(i),
            (1, Action::Select | Action::Focus) => {
                if let Some(tv) = self.task_view.as_mut() {
                    tv.sel = i.min(tv.cards.len().saturating_sub(1));
                }
                self.paint_task_view();
            }
            (2, Action::Invoke) => self.task_view_close_window(i),
            (3, Action::Invoke | Action::Select) => self.task_view_switch_desktop(i),
            (4, Action::Invoke) => self.task_view_remove_desktop(i),
            (5, Action::Invoke) => self.task_view_new_desktop(),
            _ => {}
        }
    }
}

fn all_app_windows(own_pid: u32) -> Vec<HWND> {
    unsafe extern "system" fn cb(hwnd: HWND, lp: LPARAM) -> windows::core::BOOL {
        let v = unsafe { &mut *(lp.0 as *mut Vec<HWND>) };
        v.push(hwnd);
        true.into()
    }
    let mut all: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut all as *mut _ as isize));
    }
    all.retain(|&h| {
        let mut t = tracker::traits(h, own_pid);
        t.cloaked = false;
        wants_button(&t)
    });
    all
}
