//! Notification pop-ups ("toasts"): with explorer.exe gone Windows shows
//! none, so the shell does, from the notification store. They stack above
//! the taskbar's end, newest at the bottom, never take the focus, stay while
//! the mouse is over them, and go after the time the toast asks for.

use std::time::Instant;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTONEAREST};
use windows::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::config::Edge;
use wex_core::geom::PxRect;
use wex_core::toast::Notification;
use wex_core::{Point, Rect};
use wex_win::backdrop;
use wex_win::gfx::{Align, Surface, TextStyle, Weight};
use wex_win::util::{x_of, y_of, WM_MOUSELEAVE};
use wex_win::window::{self, CreateSpec};

use super::log;
use super::motion::OpenMotion;
use super::notify;
use super::shell::{self, Mode, Shell, CLASS_TOAST};

const W: f32 = 364.0;
const MAX_ON_SCREEN: usize = 3;
const TIMER_HIDE: usize = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TPart {
    Body,
    Close,
    Action(usize),
}

pub struct ToastPopup {
    pub hwnd: HWND,
    surface: Surface,
    pub n: Notification,
    app: String,
    height: f32,
    body_h: f32,
    hover: Option<TPart>,
    tracking: bool,
    /// How long it stays (None: until dismissed: reminders, alarms, calls).
    ms: Option<u64>,
}

fn body_text(n: &Notification) -> String {
    let mut body = n.toast.body.join("\n");
    if let Some(a) = &n.toast.attribution {
        body = if body.is_empty() { a.clone() } else { format!("{body}\n{a}") };
    }
    body
}

fn action_rects(t: &ToastPopup) -> Vec<Rect> {
    let acts = t.n.toast.actions.len().min(3);
    if acts == 0 {
        return Vec::new();
    }
    let inner = W - 24.0;
    let bw = (inner - 8.0 * (acts - 1) as f32) / acts as f32;
    let y = t.height - 12.0 - 32.0;
    (0..acts).map(|k| Rect::new(12.0 + k as f32 * (bw + 8.0), y, bw, 32.0)).collect()
}

fn close_rect() -> Rect {
    Rect::new(W - 40.0, 6.0, 32.0, 28.0)
}

impl Shell {
    /// Pop-ups are ours to show in shell mode (explorer shows its own
    /// otherwise), and in the self-test.
    pub fn toasts_enabled(&self) -> bool {
        self.cfg.quick.notification_popups && (self.mode == Mode::Shell || self.selftest.is_some())
    }

    /// The store changed: find what is new, count it, and pop it up.
    pub fn on_notifications_changed(&mut self) {
        let Some(store) = &self.quick.notifications else { return };
        let snap = store.snapshot();
        if !snap.ready {
            return;
        }
        let list = store.visible();
        let live: std::collections::HashSet<i64> = snap.list.iter().map(|n| n.id).collect();
        if !std::mem::replace(&mut self.quick.primed, true) {
            // What is in the store at start was there before us: not new.
            self.quick.seen = live;
            log::info(&format!("notifications: {} in the store, read in {:.1} ms", snap.list.len(), snap.read_ms));
            return;
        }
        let fresh: Vec<Notification> = list.iter().filter(|n| !self.quick.seen.contains(&n.id)).cloned().collect();
        self.quick.seen.extend(fresh.iter().map(|n| n.id));
        self.quick.seen.retain(|id| live.contains(id));
        // Pop-ups of notifications that are gone (the app took them back) go too.
        let gone: Vec<i64> = self.quick.toasts.iter().map(|t| t.n.id).filter(|id| !live.contains(id)).collect();
        self.close_toasts_of(&gone);
        if !fresh.is_empty() {
            log::info(&format!("notifications: {} new ({:.1} ms read)", fresh.len(), snap.read_ms));
        }
        if self.center_is_open() {
            self.refresh_center();
        } else if !fresh.is_empty() {
            self.quick.unread += fresh.len();
            self.taskbar.invalidate();
            if self.toasts_enabled() && !self.quick.focus {
                // Oldest first, so the newest lands at the bottom.
                for n in fresh.iter().take(MAX_ON_SCREEN).rev() {
                    self.show_toast(n.clone());
                }
            }
        }
        if self.quick.unread > list.len() {
            self.quick.unread = list.len();
            self.taskbar.invalidate();
        }
    }

    fn show_toast(&mut self, n: Notification) {
        let t0 = Instant::now();
        let tb = self.taskbar.rect;
        let Some(mon) = window::monitor_info(unsafe {
            MonitorFromPoint(POINT { x: tb.right - 4, y: (tb.top + tb.bottom) / 2 }, MONITOR_DEFAULTTONEAREST)
        }) else {
            return;
        };
        let theme = &self.cfg.theme;
        let body = body_text(&n);
        let body_st = TextStyle::new(&theme.font_family, theme.font_size).wrapped();
        let body_h =
            if body.is_empty() { 0.0 } else { self.gfx.measure_wrapped(&body, &body_st, W - 24.0).1.min(theme.font_size * 1.35 * 3.0) };
        let mut height = 12.0 + 20.0 + 4.0 + 20.0 + if body_h > 0.0 { body_h + 4.0 } else { 0.0 } + 12.0;
        if !n.toast.actions.is_empty() {
            height += 40.0;
        }
        let s = wex_win::gfx::ui_scale(mon.dpi);
        let (w, h) = ((W * s).ceil() as i32, (height * s).ceil() as i32);
        let hwnd = match window::create_window(&CreateSpec {
            class: CLASS_TOAST,
            title: "Notification",
            style: WS_POPUP,
            ex_style: WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP,
            rect: PxRect::new(0, 0, w, h),
            owner: None,
        }) {
            Ok(h) => h,
            Err(e) => {
                log::error(&format!("toast window: {e}"));
                return;
            }
        };
        let surface = match Surface::new(&self.gfx, hwnd, w as u32, h as u32, mon.dpi) {
            Ok(s) => s,
            Err(e) => {
                log::error(&format!("toast surface: {e}"));
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                return;
            }
        };
        backdrop::round_corners(hwnd, false);
        backdrop::apply(hwnd, self.cfg.taskbar.backdrop, self.cfg.theme.menu_background, self.cfg.theme.tokens.dark);
        let ms = n.toast.popup_ms();
        let app = notify::app_display_name(&n.app, &self.catalog.apps);
        self.quick.toasts.push(ToastPopup { hwnd, surface, n, app, height, body_h, hover: None, tracking: false, ms });
        while self.quick.toasts.len() > MAX_ON_SCREEN {
            let old = self.quick.toasts.remove(0);
            unsafe {
                let _ = DestroyWindow(old.hwnd);
            }
        }
        if let Some(ms) = ms {
            unsafe { SetTimer(Some(hwnd), TIMER_HIDE, ms as u32, None) };
        }
        self.position_toasts();
        self.paint_toast(hwnd);
        let motion = self.motion();
        if let Some(t) = self.quick.toasts.iter().find(|t| t.hwnd == hwnd) {
            motion.open(&t.surface, OpenMotion::Slide);
        }
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
        log::info(&format!("toast shown in {:.1} ms", t0.elapsed().as_secs_f64() * 1000.0));
    }

    pub(super) fn position_toasts(&self) {
        let tb = self.taskbar.rect;
        let Some(mon) = window::monitor_info(unsafe {
            MonitorFromPoint(POINT { x: tb.right - 4, y: (tb.top + tb.bottom) / 2 }, MONITOR_DEFAULTTONEAREST)
        }) else {
            return;
        };
        let s = wex_win::gfx::ui_scale(mon.dpi);
        let gap = (12.0 * s) as i32;
        let edge = self.taskbar.edge;
        // A side taskbar: the toasts stack up from the bottom beside it.
        let bottom_edge = edge != Edge::Top;
        let mut y = match edge {
            Edge::Bottom => tb.top - gap,
            Edge::Top => tb.bottom + gap,
            Edge::Left | Edge::Right => mon.work.bottom - gap,
        };
        for t in self.quick.toasts.iter().rev() {
            let (w, h) = t.surface.size_px();
            let (w, h) = (w as i32, h as i32);
            let x = match edge {
                Edge::Left => tb.right + gap,
                Edge::Right => tb.left - gap - w,
                _ => mon.bounds.right.min(tb.right) - gap - w,
            };
            let top = if bottom_edge { y - h } else { y };
            unsafe {
                let _ = SetWindowPos(t.hwnd, Some(HWND_TOPMOST), x, top, w, h, SWP_NOACTIVATE);
            }
            y = if bottom_edge { top - gap / 2 } else { top + h + gap / 2 };
        }
    }

    pub fn close_toast(&mut self, hwnd: HWND) {
        if let Some(i) = self.quick.toasts.iter().position(|t| t.hwnd == hwnd) {
            let t = self.quick.toasts.remove(i);
            self.retire(t.hwnd, t.surface, OpenMotion::Slide);
            self.position_toasts();
        }
    }

    pub fn close_toasts_of(&mut self, ids: &[i64]) {
        let hwnds: Vec<HWND> = self.quick.toasts.iter().filter(|t| ids.contains(&t.n.id)).map(|t| t.hwnd).collect();
        for h in hwnds {
            self.close_toast(h);
        }
    }

    pub fn close_all_toasts(&mut self) {
        for t in self.quick.toasts.drain(..) {
            unsafe {
                let _ = DestroyWindow(t.hwnd);
            }
        }
    }

    /// Notification ids popped up right now (for the self-test).
    pub fn toast_ids(&self) -> Vec<i64> {
        self.quick.toasts.iter().map(|t| t.n.id).collect()
    }

    fn paint_toast(&mut self, hwnd: HWND) {
        let theme = self.cfg.theme.clone();
        let Some(t) = self.quick.toasts.iter_mut().find(|t| t.hwnd == hwnd) else { return };
        shell::validate_paint(hwnd);
        let actions = action_rects(t);
        let (w, h) = t.surface.size_dip();
        let hover = t.hover;
        let title = if t.n.toast.title.is_empty() { t.app.clone() } else { t.n.toast.title.clone() };
        let body = body_text(&t.n);
        let app = t.app.clone();
        let body_h = t.body_h;
        let labels: Vec<String> = t.n.toast.actions.iter().map(|a| a.content.clone()).collect();
        let aumid = t.n.app.clone();
        let r = t.surface.draw(|p| {
            use super::mat;
            use wex_core::symbols;
            let tk = &theme.tokens;
            let m = &tk.m;
            let family = theme.font_family.as_str();
            let fs = theme.font_size;
            let bounds = Rect::new(0.0, 0.0, w, h);
            let big = 24.0;
            let tint = if p.backdrop(bounds, big) { tk.flyout } else { tk.solid(tk.flyout) };
            p.fill_round(bounds, big, tint);
            if hover == Some(TPart::Body) {
                p.fill_round(bounds, big, m.on_surface.with_alpha(0.03));
            }
            // The app: its symbol in a small tonal square, then its name.
            let at = mat::tint_of(tk, &app.to_lowercase());
            let ir = Rect::new(12.0, 9.0, 22.0, 22.0);
            p.fill_round(ir, 7.0, at.container);
            let sym = symbols::for_app(&app, &aumid).unwrap_or(symbols::NOTIFICATIONS);
            p.text(&sym.to_string(), ir, &mat::sym_filled(14.0), at.on_container);
            let small = mat::text(family, fs - 1.5, Weight::Normal);
            p.text(&app, Rect::new(42.0, 10.0, w - 90.0, 20.0), &small, m.on_surface_variant);
            let cr = close_rect();
            if hover.is_some() {
                if hover == Some(TPart::Close) {
                    p.fill_circle(cr.x + cr.w / 2.0, cr.y + cr.h / 2.0, cr.w / 2.0, m.on_surface.with_alpha(0.08));
                }
                p.text(&symbols::CLOSE.to_string(), cr, &mat::sym(16.0), m.on_surface_variant);
            }
            p.text(&title, Rect::new(12.0, 36.0, w - 24.0, 20.0), &mat::text(family, fs + 1.0, Weight::Medium), m.on_surface);
            if body_h > 0.0 {
                p.text(&body, Rect::new(12.0, 60.0, w - 24.0, body_h + 2.0), &TextStyle::new(family, fs).wrapped(), m.on_surface_variant);
            }
            for (k, r) in actions.iter().enumerate() {
                let (bg, fg) = if k == 0 { (m.primary, m.on_primary) } else { (m.secondary_container, m.on_secondary_container) };
                p.fill_round(*r, r.h / 2.0, bg);
                if hover == Some(TPart::Action(k)) {
                    p.fill_round(*r, r.h / 2.0, fg.with_alpha(0.08));
                }
                p.text(&labels[k], *r, &mat::text(family, fs - 1.5, Weight::Medium).align(Align::Center), fg);
            }
            p.stroke_round(bounds.inset(0.5, 0.5), big - 0.5, m.outline_variant.with_alpha(if tk.dark { 0.35 } else { 0.5 }), 1.0);
        });
        if let Err(e) = r {
            self.render_failed("toast", &e);
        }
    }

    fn hit_toast(&self, hwnd: HWND, pt: Point) -> Option<TPart> {
        let t = self.quick.toasts.iter().find(|t| t.hwnd == hwnd)?;
        if close_rect().contains(pt) {
            return Some(TPart::Close);
        }
        if let Some(k) = action_rects(t).iter().position(|r| r.contains(pt)) {
            return Some(TPart::Action(k));
        }
        Some(TPart::Body)
    }

    pub fn toast_message(&mut self, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        if !self.quick.toasts.iter().any(|t| t.hwnd == hwnd) {
            return None;
        }
        let scale = self.quick.toasts.iter().find(|t| t.hwnd == hwnd).map(|t| t.surface.scale()).unwrap_or(1.0);
        let pt = Point::new(x_of(lp) as f32 / scale, y_of(lp) as f32 / scale);
        match msg {
            WM_PAINT => self.paint_toast(hwnd),
            WM_MOUSEACTIVATE => return Some(LRESULT(MA_NOACTIVATE as isize)),
            WM_LBUTTONUP => {
                let part = self.hit_toast(hwnd, pt);
                self.toast_click(hwnd, part);
            }
            WM_RBUTTONUP => self.close_toast(hwnd),
            WM_MOUSEMOVE => {
                let part = self.hit_toast(hwnd, pt);
                if let Some(t) = self.quick.toasts.iter_mut().find(|t| t.hwnd == hwnd) {
                    if !t.tracking {
                        let mut tme = TRACKMOUSEEVENT {
                            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: hwnd,
                            dwHoverTime: 0,
                        };
                        unsafe {
                            let _ = TrackMouseEvent(&mut tme);
                            // Stay while the mouse is over it.
                            let _ = KillTimer(Some(hwnd), TIMER_HIDE);
                        }
                        t.tracking = true;
                    }
                    if t.hover != part {
                        t.hover = part;
                        shell::invalidate(hwnd);
                    }
                }
            }
            WM_MOUSELEAVE => {
                if let Some(t) = self.quick.toasts.iter_mut().find(|t| t.hwnd == hwnd) {
                    t.tracking = false;
                    t.hover = None;
                    if t.ms.is_some() {
                        unsafe { SetTimer(Some(hwnd), TIMER_HIDE, 3000, None) };
                    }
                    shell::invalidate(hwnd);
                }
            }
            WM_TIMER if wp.0 == TIMER_HIDE => self.close_toast(hwnd),
            _ => return None,
        }
        Some(LRESULT(0))
    }

    /// A click on a part of a toast (or the same asked through UI Automation).
    fn toast_click(&mut self, hwnd: HWND, part: Option<TPart>) {
        let n = self.quick.toasts.iter().find(|t| t.hwnd == hwnd).map(|t| t.n.clone());
        self.close_toast(hwnd);
        let Some(n) = n else { return };
        match part {
            Some(TPart::Close) | None => {}
            Some(TPart::Body) => {
                notify::activate_async(n.clone(), None);
                self.after_toast_opened(&n);
            }
            Some(TPart::Action(k)) => {
                let b = n.toast.actions.get(k).map(|a| (a.arguments.clone(), a.activation));
                notify::activate_async(n.clone(), b);
                self.after_toast_opened(&n);
            }
        }
    }

    pub fn toast_a11y(&mut self, hwnd: HWND) -> Option<wex_core::a11y::Tree> {
        use wex_core::a11y::{id, Node, Role, Tree};
        let t = self.quick.toasts.iter().find(|t| t.hwnd == hwnd)?;
        let origin = wex_win::window::window_rect(hwnd);
        let scale = t.surface.scale();
        let px = |r: Rect| super::a11y::to_px(origin, scale, r);
        let body = body_text(&t.n).replace('\n', ". ");
        let name = format!("New notification from {}", t.app);
        let mut tree = Tree::new(Role::Window, name, origin);
        let text = if body.is_empty() { t.n.toast.title.clone() } else { format!("{}. {body}", t.n.toast.title) };
        let (_, h) = t.surface.size_dip();
        tree.add(0, Node::item(id(1, 0), Role::Button, text, px(Rect::new(0.0, 0.0, W, h))).with_help("Open"));
        tree.add(0, Node::button(id(2, 0), "Dismiss", px(close_rect())));
        for (k, r) in action_rects(t).iter().enumerate() {
            let label = t.n.toast.actions.get(k).map(|a| a.content.clone()).unwrap_or_default();
            tree.add(0, Node::button(id(3, k), label, px(*r)));
        }
        Some(tree)
    }

    pub fn toast_a11y_act(&mut self, hwnd: HWND, node: u32, action: wex_core::a11y::Action) {
        use wex_core::a11y::Action;
        if !matches!(action, Action::Invoke) {
            return;
        }
        let part = match wex_core::a11y::split_id(node) {
            (1, _) => TPart::Body,
            (2, _) => TPart::Close,
            (3, k) => TPart::Action(k),
            _ => return,
        };
        self.toast_click(hwnd, Some(part));
    }

    fn after_toast_opened(&mut self, n: &Notification) {
        if let Some(store) = &mut self.quick.notifications {
            store.dismiss(std::slice::from_ref(n));
        }
        self.quick.unread = self.quick.unread.saturating_sub(1);
        self.taskbar.invalidate();
    }
}
