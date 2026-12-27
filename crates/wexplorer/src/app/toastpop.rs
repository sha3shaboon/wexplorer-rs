//! Notification pop-ups ("toasts"): with explorer.exe gone Windows shows
//! none, so the shell does, from the notification store. They stack above
//! the taskbar's end, newest at the bottom, never take the focus (until a
//! reply box is clicked), stay while the mouse is over them, and go after
//! the time the toast asks for.
//!
//! A toast can carry a hero picture across its top, an app logo (round for
//! people), an inline picture, a progress bar, reply boxes with a send
//! button, lists of choices and up to five buttons. What the boxes and
//! lists hold goes to the app with the button that is pressed.

use std::time::Instant;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTONEAREST};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VIRTUAL_KEY, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::config::Edge;
use wex_core::geom::PxRect;
use wex_core::i18n::{tr, tr_fmt};
use wex_core::toast::{resolve_image, ImageSource, Notification, Toast};
use wex_core::{Point, Rect};
use wex_win::backdrop;
use wex_win::gfx::{Align, DecodeFit, Surface, TextStyle, Weight};
use wex_win::textbox::{TextBox, TextInput};
use wex_win::util::{x_of, y_of, WM_MOUSELEAVE};
use wex_win::window::{self, CreateSpec};

use super::log;
use super::motion::OpenMotion;
use super::notify;
use super::shell::{self, Mode, Shell, CLASS_TOAST};

const W: f32 = 364.0;
const PAD: f32 = 12.0;
const MAX_ON_SCREEN: usize = 3;
const TIMER_HIDE: usize = 1;
const TIMER_CARET: usize = 2;
/// Hero pictures are drawn 2:1, as Windows does.
const HERO_H: f32 = W / 2.0;
const LOGO: f32 = 48.0;
const IMAGE_MAX_H: f32 = 160.0;
const BOX_H: f32 = 34.0;
const BUTTON_H: f32 = 32.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TPart {
    Body,
    Close,
    /// A button, by its index in the toast's actions.
    Action(usize),
    /// A reply box or choice list, by its index in the toast's inputs.
    Input(usize),
    /// The send button beside reply box `n`.
    Send(usize),
}

/// The pictures a toast shows, read when it pops up.
#[derive(Default)]
struct Pics {
    hero: Option<ID2D1Bitmap1>,
    logo: Option<ID2D1Bitmap1>,
    /// With its width over its height.
    image: Option<(ID2D1Bitmap1, f32)>,
}

/// Where everything goes, in DIPs from the pop-up's top left.
#[derive(Debug, Clone, Default)]
struct Parts {
    hero: Option<Rect>,
    icon: Rect,
    app: Rect,
    close: Rect,
    logo: Option<Rect>,
    title: Rect,
    body: Rect,
    image: Option<Rect>,
    /// Title line (if any), bar, status and value line.
    progress: Option<(Option<Rect>, Rect, Rect)>,
    /// Per input: title line (if any), the box, the send button (if any).
    inputs: Vec<(Option<Rect>, Rect, Option<Rect>)>,
    /// The bottom buttons: action index, where.
    actions: Vec<(usize, Rect)>,
    height: f32,
}

/// Which pictures a toast has: hero, logo, and the inline picture's width
/// over its height.
#[derive(Debug, Clone, Copy, Default)]
struct Has {
    hero: bool,
    logo: bool,
    image: Option<f32>,
}

impl Pics {
    fn has(&self) -> Has {
        Has { hero: self.hero.is_some(), logo: self.logo.is_some(), image: self.image.as_ref().map(|i| i.1) }
    }
}

/// Lays a toast out. `body_h`: its body text's height at the width left
/// beside the logo.
fn layout(t: &Toast, body_h: f32, pics: Has) -> Parts {
    let mut p = Parts::default();
    let mut y = 0.0;
    if pics.hero {
        p.hero = Some(Rect::new(0.0, 0.0, W, HERO_H));
        y = HERO_H;
    }
    p.icon = Rect::new(PAD, y + 9.0, 22.0, 22.0);
    p.app = Rect::new(42.0, y + 10.0, W - 90.0, 20.0);
    p.close = Rect::new(W - 40.0, y + 6.0, 32.0, 28.0);
    y += 36.0;
    let tx = if pics.logo { PAD + LOGO + PAD } else { PAD };
    if pics.logo {
        p.logo = Some(Rect::new(PAD, y + 2.0, LOGO, LOGO));
    }
    p.title = Rect::new(tx, y, W - tx - PAD, 20.0);
    y += 24.0;
    p.body = Rect::new(tx, y, W - tx - PAD, body_h);
    if body_h > 0.0 {
        y += body_h + 4.0;
    }
    if let Some(l) = p.logo {
        y = y.max(l.bottom() + 8.0);
    }
    if let Some(aspect) = pics.image {
        let h = ((W - 2.0 * PAD) / aspect.max(0.1)).min(IMAGE_MAX_H);
        p.image = Some(Rect::new(PAD, y + 4.0, W - 2.0 * PAD, h));
        y += h + 12.0;
    }
    if let Some(pr) = &t.progress {
        y += 4.0;
        let title = pr.title.as_ref().map(|_| {
            let r = Rect::new(PAD, y, W - 2.0 * PAD, 18.0);
            y += 20.0;
            r
        });
        let bar = Rect::new(PAD, y + 2.0, W - 2.0 * PAD, 4.0);
        y += 10.0;
        let line = Rect::new(PAD, y, W - 2.0 * PAD, 18.0);
        y += 22.0;
        p.progress = Some((title, bar, line));
    }
    for i in &t.inputs {
        y += 4.0;
        let title = (!i.title.is_empty()).then(|| {
            let r = Rect::new(PAD, y, W - 2.0 * PAD, 18.0);
            y += 20.0;
            r
        });
        let sends = t.send_action(&i.id).is_some();
        let bw = if sends { W - 2.0 * PAD - BOX_H - 6.0 } else { W - 2.0 * PAD };
        let b = Rect::new(PAD, y, bw, BOX_H);
        let send = sends.then(|| Rect::new(W - PAD - BOX_H, y, BOX_H, BOX_H));
        p.inputs.push((title, b, send));
        y += BOX_H + 4.0;
    }
    let bottom: Vec<usize> = t.bottom_actions().map(|(k, _)| k).collect();
    if !bottom.is_empty() {
        y += 8.0;
        let n = bottom.len();
        let bw = (W - 2.0 * PAD - 8.0 * (n - 1) as f32) / n as f32;
        for (j, k) in bottom.into_iter().enumerate() {
            p.actions.push((k, Rect::new(PAD + j as f32 * (bw + 8.0), y, bw, BUTTON_H)));
        }
        y += BUTTON_H;
    }
    p.height = y + PAD;
    p
}

pub struct ToastPopup {
    pub hwnd: HWND,
    surface: Surface,
    pub n: Notification,
    app: String,
    pics: Pics,
    parts: Parts,
    hover: Option<TPart>,
    tracking: bool,
    /// How long it stays (None: until dismissed: reminders, alarms, calls).
    ms: Option<u64>,
    /// One per input: a text box for reply boxes (None for choice lists).
    boxes: Vec<Option<TextBox>>,
    /// The chosen entry of each choice list (unused for reply boxes).
    choice: Vec<usize>,
    /// The reply box with the keyboard focus.
    focus: Option<usize>,
    focused: bool,
    caret_on: bool,
}

impl ToastPopup {
    /// What the reply boxes and choice lists hold, for the app.
    fn user_inputs(&self) -> Vec<(String, String)> {
        self.n
            .toast
            .inputs
            .iter()
            .enumerate()
            .map(|(j, i)| {
                let v = match self.boxes.get(j).and_then(|b| b.as_ref()) {
                    Some(b) => b.edit.text().to_owned(),
                    None => i.choices.get(self.choice.get(j).copied().unwrap_or(0)).map(|c| c.0.clone()).unwrap_or_default(),
                };
                (i.id.clone(), v)
            })
            .collect()
    }

    /// Keep it up while it is used: hovered or typed in.
    fn busy(&self) -> bool {
        self.tracking || (self.focused && self.focus.is_some())
    }
}

fn body_text(n: &Notification) -> String {
    let mut body = n.toast.body.join("\n");
    if let Some(a) = &n.toast.attribution {
        body = if body.is_empty() { a.clone() } else { format!("{body}\n{a}") };
    }
    body
}

/// Reads a toast picture (local files only), shrunk to `w` x `h` pixels.
fn picture(gfx: &wex_win::gfx::Gfx, src: Option<&str>, dirs: &(Option<String>, Option<String>), w: u32, h: u32) -> Option<ID2D1Bitmap1> {
    let src = src?;
    match resolve_image(src, dirs.0.as_deref(), dirs.1.as_deref())? {
        ImageSource::File(path) => match wex_win::gfx::decode_image(&path, DecodeFit::Cover(w, h)) {
            Ok(img) => gfx.bitmap_from_pixels(&img).ok(),
            Err(e) => {
                log::warn(&format!("toast picture {path}: {e}"));
                None
            }
        },
        ImageSource::Web(url) => {
            log::info(&format!("toast picture on the web, not fetched: {url}"));
            None
        }
    }
}

fn shift_down() -> bool {
    unsafe { GetKeyState(VK_SHIFT.0 as i32) < 0 }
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
        self.guard_notifications(snap.error.as_deref(), snap.list.len());
        if self.guards.hidden(wex_core::guard::Guard::NotificationStore) {
            return;
        }
        let live: std::collections::HashSet<i64> = snap.list.iter().map(|n| n.id).collect();
        if !std::mem::replace(&mut self.quick.primed, true) {
            // What is in the store at start was there before us: not new.
            self.quick.seen = live;
            log::info(&format!("notifications: {} in the store, read in {:.1} ms", snap.list.len(), snap.read_ms));
            return;
        }
        let mut fresh: Vec<Notification> = list.iter().filter(|n| !self.quick.seen.contains(&n.id)).cloned().collect();
        self.quick.seen.extend(fresh.iter().map(|n| n.id));
        self.quick.seen.retain(|id| live.contains(id));
        // A pop-up whose toast the app changed (progress) shows the change;
        // a new toast with the same tag replaces its pop-up in place.
        let mut updated = Vec::new();
        for t in &self.quick.toasts {
            let same_id = list.iter().find(|n| n.id == t.n.id && n.toast != t.n.toast);
            let same_tag = fresh.iter().find(|n| !t.n.tag.is_empty() && n.app == t.n.app && n.tag == t.n.tag && n.group == t.n.group);
            if let Some(n) = same_id.or(same_tag) {
                updated.push((t.hwnd, n.clone()));
            }
        }
        fresh.retain(|n| !updated.iter().any(|(_, u)| u.id == n.id));
        let replaced: Vec<i64> = updated.iter().map(|(_, n)| n.id).collect();
        for (hwnd, n) in updated {
            self.update_toast(hwnd, n);
        }
        // Pop-ups of notifications that are gone (the app took them back) go too.
        let gone: Vec<i64> = self.quick.toasts.iter().map(|t| t.n.id).filter(|id| !live.contains(id) && !replaced.contains(id)).collect();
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
                    if self.island_takes(n) {
                        self.island_note(n.clone());
                    } else {
                        self.show_toast(n.clone());
                    }
                }
            }
        }
        if self.quick.unread > list.len() {
            self.quick.unread = list.len();
            self.taskbar.invalidate();
        }
    }

    /// Reads a toast's pictures and lays it out: (pictures, parts).
    fn toast_look(&self, n: &Notification, scale: f32) -> (Pics, Parts) {
        let t = &n.toast;
        let dirs = notify::package_dirs(&n.app);
        let px = |d: f32| (d * scale).ceil() as u32;
        let gfx = &self.gfx;
        let mut pics = Pics {
            hero: picture(gfx, t.hero.as_deref(), &dirs, px(W), px(HERO_H)),
            logo: picture(gfx, t.app_logo.as_deref(), &dirs, px(LOGO), px(LOGO)),
            image: None,
        };
        if let Some(b) = picture(gfx, t.image.as_deref(), &dirs, px(W - 2.0 * PAD), px(IMAGE_MAX_H)) {
            let s = unsafe { b.GetSize() };
            pics.image = Some((b, s.width / s.height.max(1.0)));
        }
        let theme = &self.cfg.theme;
        let body = body_text(n);
        let tx = if pics.logo.is_some() { PAD + LOGO + PAD } else { PAD };
        let body_st = TextStyle::new(&theme.font_family, theme.font_size).wrapped();
        let body_h =
            if body.is_empty() { 0.0 } else { self.gfx.measure_wrapped(&body, &body_st, W - tx - PAD).1.min(theme.font_size * 1.35 * 3.0) };
        let parts = layout(t, body_h, pics.has());
        (pics, parts)
    }

    fn toast_boxes(&self, hwnd: HWND, t: &Toast) -> (Vec<Option<TextBox>>, Vec<usize>) {
        let theme = &self.cfg.theme;
        let boxes = t
            .inputs
            .iter()
            .enumerate()
            .map(|(j, i)| {
                i.is_text().then(|| {
                    let mut b = TextBox::new(TextStyle::new(&theme.font_family, theme.font_size));
                    b.placeholder = if i.placeholder.is_empty() { tr("Type a reply").into() } else { i.placeholder.clone() };
                    b.edit.set_text(&i.default);
                    b.a11y = Some((hwnd, wex_core::a11y::id(4, j)));
                    b
                })
            })
            .collect();
        let choice = t.inputs.iter().map(|i| i.choices.iter().position(|c| c.0 == i.default).unwrap_or(0)).collect();
        (boxes, choice)
    }

    fn show_toast(&mut self, n: Notification) {
        let t0 = Instant::now();
        let tb = self.taskbar.rect;
        let Some(mon) = window::monitor_info(unsafe {
            MonitorFromPoint(POINT { x: tb.right - 4, y: (tb.top + tb.bottom) / 2 }, MONITOR_DEFAULTTONEAREST)
        }) else {
            return;
        };
        let s = wex_win::gfx::ui_scale(mon.dpi);
        let (pics, parts) = self.toast_look(&n, s);
        let (w, h) = ((W * s).ceil() as i32, (parts.height * s).ceil() as i32);
        let hwnd = match window::create_window(&CreateSpec {
            class: CLASS_TOAST,
            title: tr("Notification"),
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
            Ok(mut s) => {
                s.set_label("toast");
                s
            }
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
        let app = if n.app == super::snip::LOCAL_APP {
            tr("Screen capture").to_owned()
        } else if n.app == super::downloads::LOCAL_APP {
            tr("Downloads").to_owned()
        } else {
            notify::app_display_name(&n.app, &self.catalog.apps)
        };
        let (boxes, choice) = self.toast_boxes(hwnd, &n.toast);
        let pictures = [pics.hero.is_some(), pics.logo.is_some(), pics.image.is_some()].iter().filter(|b| **b).count();
        self.quick.toasts.push(ToastPopup {
            hwnd,
            surface,
            n,
            app,
            pics,
            parts,
            hover: None,
            tracking: false,
            ms,
            boxes,
            choice,
            focus: None,
            focused: false,
            caret_on: false,
        });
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
        log::info(&format!("toast shown in {:.1} ms ({pictures} pictures)", t0.elapsed().as_secs_f64() * 1000.0));
    }

    /// A toast of our own (screenshots, recordings): `launch` is what the
    /// body does, each action a (label, arguments) pair, both handled by
    /// [`Shell::local_toast_action`].
    pub fn show_local_toast(&mut self, title: &str, body: &str, image: Option<String>, launch: &str, actions: &[(&str, String)]) {
        self.show_local_toast_from(super::snip::LOCAL_APP, title, body, image, launch, actions)
    }

    /// One of ours, shown as `app` (capture or downloads).
    pub fn show_local_toast_from(
        &mut self,
        app: &str,
        title: &str,
        body: &str,
        image: Option<String>,
        launch: &str,
        actions: &[(&str, String)],
    ) {
        if !self.toasts_enabled() {
            log::info(&format!("capture toast not shown (toasts are off): {title}"));
            return;
        }
        self.quick.local_toast_id -= 1;
        let toast = Toast {
            launch: launch.to_owned(),
            title: title.to_owned(),
            body: if body.is_empty() { Vec::new() } else { vec![body.to_owned()] },
            image,
            actions: actions
                .iter()
                .map(|(label, args)| wex_core::toast::Action {
                    content: (*label).to_owned(),
                    arguments: args.clone(),
                    activation: Default::default(),
                    input: None,
                    style: Default::default(),
                })
                .collect(),
            ..Default::default()
        };
        let n = Notification {
            id: self.quick.local_toast_id,
            app: app.to_owned(),
            arrival: 0,
            tag: String::new(),
            group: String::new(),
            toast,
        };
        self.show_toast(n);
    }

    /// The app changed the toast a pop-up shows: show the new one in its
    /// place, keeping what was typed.
    fn update_toast(&mut self, hwnd: HWND, n: Notification) {
        let Some(scale) = self.quick.toasts.iter().find(|t| t.hwnd == hwnd).map(|t| t.surface.scale()) else { return };
        let (pics, parts) = self.toast_look(&n, scale);
        let (boxes, choice) = self.toast_boxes(hwnd, &n.toast);
        let Some(t) = self.quick.toasts.iter_mut().find(|t| t.hwnd == hwnd) else { return };
        let same_inputs = t.n.toast.inputs == n.toast.inputs;
        t.n = n;
        t.pics = pics;
        t.parts = parts;
        if !same_inputs {
            t.boxes = boxes;
            t.choice = choice;
            t.focus = None;
        }
        let (w, _) = t.surface.size_px();
        let h = (t.parts.height * scale).ceil() as u32;
        let dpi = (scale * 96.0).round() as u32;
        if let Err(e) = t.surface.resize(w, h, dpi) {
            log::warn(&format!("toast resize: {e}"));
        }
        self.position_toasts();
        self.paint_toast(hwnd);
        log::info("toast updated in place");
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

    /// What the self-test looks at on a pop-up: (pictures shown, has a
    /// progress bar, reply boxes, height in DIPs).
    pub fn toast_shape(&self, id: i64) -> Option<(usize, bool, usize, f32)> {
        let t = self.quick.toasts.iter().find(|t| t.n.id == id)?;
        let pics = [t.pics.hero.is_some(), t.pics.logo.is_some(), t.pics.image.is_some()].iter().filter(|b| **b).count();
        Some((pics, t.parts.progress.is_some(), t.boxes.iter().flatten().count(), t.parts.height))
    }

    /// The pop-up of notification `id`, and the middle of reply box `input`
    /// in screen pixels (for the self-test's clicks).
    pub fn toast_input_point(&self, id: i64, input: usize) -> Option<(HWND, i32, i32)> {
        let t = self.quick.toasts.iter().find(|t| t.n.id == id)?;
        let r = t.parts.inputs.get(input)?.1;
        let o = window::window_rect(t.hwnd);
        let s = t.surface.scale();
        Some((t.hwnd, o.left + ((r.x + r.w / 2.0) * s) as i32, o.top + ((r.y + r.h / 2.0) * s) as i32))
    }

    fn paint_toast(&mut self, hwnd: HWND) {
        let theme = self.cfg.theme.clone();
        let Some(t) = self.quick.toasts.iter_mut().find(|t| t.hwnd == hwnd) else { return };
        shell::validate_paint(hwnd);
        let (w, h) = t.surface.size_dip();
        let hover = t.hover;
        let title = if t.n.toast.title.is_empty() { t.app.clone() } else { t.n.toast.title.clone() };
        let body = body_text(&t.n);
        let toast = t.n.toast.clone();
        let app = t.app.clone();
        let aumid = t.n.app.clone();
        let parts = t.parts.clone();
        let (focus, focused, caret_on) = (t.focus, t.focused, t.caret_on);
        let choice = t.choice.clone();
        let ToastPopup { surface, boxes, pics, .. } = t;
        let r = surface.draw(|p| {
            use super::mat;
            use wex_core::symbols;
            let tk = &theme.tokens;
            let m = &tk.m;
            let family = theme.font_family.as_str();
            let fs = theme.font_size;
            let bounds = Rect::new(0.0, 0.0, w, h);
            let big = wex_core::design::shape::SURFACE - 4.0;
            let tint = if p.backdrop(bounds, big) { tk.flyout } else { tk.solid(tk.flyout) };
            p.fill_round(bounds, big, tint);
            if hover == Some(TPart::Body) {
                p.fill_round(bounds, big, tk.subtle_hover.with_alpha(tk.subtle_hover.a * 0.5));
            }
            if let (Some(r), Some(b)) = (parts.hero, &pics.hero) {
                // Rounded at the top with the pop-up, square below.
                if p.push_round_clip(Rect::new(r.x, r.y, r.w, r.h + big), big, 1.0) {
                    p.push_clip(r);
                    p.bitmap_cover(b, r, 1.0);
                    p.pop_clip();
                    p.pop_layer();
                }
            }
            // The app: its symbol on a small quiet square, then its name.
            let at = mat::tint_of(tk, &app.to_lowercase());
            p.fill_round(parts.icon, 6.0, at.container);
            let sym = symbols::for_app(&app, &aumid).unwrap_or(symbols::NOTIFICATIONS);
            p.text(&sym.to_string(), parts.icon, &mat::sym(14.0), at.on_container);
            let small = mat::text(family, fs - 1.5, Weight::Normal);
            p.text(&app, parts.app, &small, m.on_surface_variant);
            let cr = parts.close;
            if hover.is_some() {
                if hover == Some(TPart::Close) {
                    p.fill_circle(cr.x + cr.w / 2.0, cr.y + cr.h / 2.0, cr.w / 2.0, tk.subtle_hover.with_alpha(tk.subtle_hover.a * 1.4));
                }
                p.text(&symbols::CLOSE.to_string(), cr, &mat::sym(16.0), m.on_surface_variant);
            }
            if let (Some(r), Some(b)) = (parts.logo, &pics.logo) {
                let radius = if toast.logo_circle { r.w / 2.0 } else { 12.0 };
                if p.push_round_clip(r, radius, 1.0) {
                    p.bitmap_cover(b, r, 1.0);
                    p.pop_layer();
                }
            }
            p.text(&title, parts.title, &mat::text(family, fs + 0.5, Weight::SemiBold), m.on_surface);
            if parts.body.h > 0.0 {
                let br = Rect::new(parts.body.x, parts.body.y, parts.body.w, parts.body.h + 2.0);
                p.text(&body, br, &TextStyle::new(family, fs).wrapped(), m.on_surface_variant);
            }
            if let (Some(r), Some((b, _))) = (parts.image, &pics.image) {
                if p.push_round_clip(r, wex_core::design::shape::CARD, 1.0) {
                    p.bitmap_cover(b, r, 1.0);
                    p.pop_layer();
                }
            }
            if let (Some((tr, bar, line)), Some(pr)) = (parts.progress, &toast.progress) {
                if let (Some(tr), Some(t)) = (tr, &pr.title) {
                    p.text(t, tr, &mat::text(family, fs - 0.5, Weight::Medium), m.on_surface);
                }
                p.fill_round(bar, bar.h / 2.0, tk.control);
                match pr.value {
                    Some(v) => {
                        let done = Rect::new(bar.x, bar.y, (bar.w * v).max(bar.h), bar.h);
                        p.fill_round(done, bar.h / 2.0, tk.accent);
                    }
                    None => {
                        // Not known: a moving third of the bar.
                        let phase = (mat::now() % 1.6) as f32 / 1.6;
                        let x = bar.x + (bar.w * 1.33) * phase - bar.w * 0.33;
                        let seg = Rect::new(x.max(bar.x), bar.y, (x + bar.w / 3.0).min(bar.right()) - x.max(bar.x), bar.h);
                        if seg.w > 0.0 {
                            p.fill_round(seg, bar.h / 2.0, tk.accent);
                        }
                    }
                }
                let st = mat::text(family, fs - 1.5, Weight::Normal);
                p.text(&pr.status, line, &st, m.on_surface_variant);
                p.text(&pr.value_text, line, &st.clone().align(Align::Trailing), m.on_surface_variant);
            }
            for (j, (title_r, box_r, send_r)) in parts.inputs.iter().enumerate() {
                let Some(input) = toast.inputs.get(j) else { continue };
                if let Some(tr) = title_r {
                    p.text(&input.title, *tr, &mat::text(family, fs - 1.5, Weight::Medium), m.on_surface_variant);
                }
                match boxes.get_mut(j).and_then(|b| b.as_mut()) {
                    Some(b) => {
                        let on = focused && focus == Some(j);
                        let fr = wex_core::design::shape::CONTROL;
                        p.fill_round(*box_r, fr, if on { tk.control_hover } else { tk.control });
                        let edge = if on {
                            tk.accent
                        } else if hover == Some(TPart::Input(j)) {
                            m.outline
                        } else {
                            tk.control_stroke
                        };
                        p.stroke_round(box_r.inset(0.5, 0.5), fr - 0.5, edge, 1.0);
                        let inner = Rect::new(box_r.x + 6.0, box_r.y, box_r.w - 12.0, box_r.h);
                        b.paint_text(p, inner, &theme, on, caret_on);
                    }
                    None => {
                        let fr = wex_core::design::shape::CONTROL;
                        p.fill_round(*box_r, fr, tk.control);
                        p.stroke_round(box_r.inset(0.5, 0.5), fr - 0.5, tk.control_stroke, 1.0);
                        if hover == Some(TPart::Input(j)) {
                            p.fill_round(*box_r, fr, tk.subtle_hover);
                        }
                        let shown = input.choices.get(choice.get(j).copied().unwrap_or(0)).map(|c| c.1.as_str()).unwrap_or("");
                        let tr = Rect::new(box_r.x + 16.0, box_r.y, box_r.w - 48.0, box_r.h);
                        p.text(shown, tr, &mat::text(family, fs, Weight::Normal), m.on_surface);
                        let ch = Rect::new(box_r.right() - 36.0, box_r.y, 28.0, box_r.h);
                        p.text(&symbols::EXPAND_MORE.to_string(), ch, &mat::sym(18.0), m.on_surface_variant);
                    }
                }
                if let Some(sr) = send_r {
                    let has_text = boxes.get(j).and_then(|b| b.as_ref()).is_some_and(|b| !b.edit.text().trim().is_empty());
                    let (bg, fg) = if has_text { (tk.accent, tk.text_on_accent) } else { (tk.control, m.on_surface_variant) };
                    p.fill_circle(sr.x + sr.w / 2.0, sr.y + sr.h / 2.0, sr.w / 2.0, bg);
                    if hover == Some(TPart::Send(j)) {
                        p.fill_circle(sr.x + sr.w / 2.0, sr.y + sr.h / 2.0, sr.w / 2.0, tk.subtle_hover);
                    }
                    p.text(&symbols::SEND.to_string(), *sr, &mat::sym(18.0), fg);
                }
            }
            for (k, r) in &parts.actions {
                let first = parts.actions.first().map(|a| a.0) == Some(*k);
                let style = toast.actions.get(*k).map(|a| a.style).unwrap_or_default();
                let (bg, fg) = mat::button_colors(tk, style, first);
                let rr = wex_core::design::shape::CONTROL.min(r.h / 2.0);
                p.fill_round(*r, rr, bg);
                if bg == tk.control {
                    p.stroke_round(r.inset(0.5, 0.5), rr - 0.5, tk.control_stroke, 1.0);
                }
                if hover == Some(TPart::Action(*k)) {
                    p.fill_round(*r, rr, tk.subtle_hover);
                }
                let label = toast.actions.get(*k).map(|a| a.content.as_str()).unwrap_or("");
                p.text(label, *r, &mat::text(family, fs - 1.5, Weight::SemiBold).align(Align::Center), fg);
            }
            p.stroke_round_gradient(bounds.inset(0.5, 0.5), big - 0.5, tk.rim, tk.stroke, 1.0);
        });
        let spinning = toast.progress.as_ref().is_some_and(|p| p.value.is_none());
        if let Err(e) = r {
            self.render_failed("toast", &e);
        } else if spinning && self.animations {
            // The indeterminate bar moves: draw again soon.
            unsafe { SetTimer(Some(hwnd), TIMER_CARET + 1, 33, None) };
        }
    }

    fn hit_toast(&self, hwnd: HWND, pt: Point) -> Option<TPart> {
        let t = self.quick.toasts.iter().find(|t| t.hwnd == hwnd)?;
        let p = &t.parts;
        if p.close.contains(pt) {
            return Some(TPart::Close);
        }
        if let Some((k, _)) = p.actions.iter().find(|(_, r)| r.contains(pt)) {
            return Some(TPart::Action(*k));
        }
        for (j, (_, b, send)) in p.inputs.iter().enumerate() {
            if send.is_some_and(|s| s.contains(pt)) {
                return Some(TPart::Send(j));
            }
            if b.contains(pt) {
                return Some(TPart::Input(j));
            }
        }
        Some(TPart::Body)
    }

    /// Start or stop hiding a pop-up after `ms`, as it is used.
    fn toast_timer(&self, hwnd: HWND) {
        let Some(t) = self.quick.toasts.iter().find(|t| t.hwnd == hwnd) else { return };
        unsafe {
            if t.busy() || t.ms.is_none() {
                let _ = KillTimer(Some(hwnd), TIMER_HIDE);
            } else {
                SetTimer(Some(hwnd), TIMER_HIDE, 3000, None);
            }
        }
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
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                if let Some(TPart::Input(j)) = self.hit_toast(hwnd, pt) {
                    self.toast_focus_input(hwnd, j, Some((pt, msg == WM_LBUTTONDBLCLK)));
                }
            }
            WM_LBUTTONUP => {
                let part = self.hit_toast(hwnd, pt);
                if let Some(t) = self.quick.toasts.iter_mut().find(|t| t.hwnd == hwnd) {
                    for b in t.boxes.iter_mut().flatten() {
                        b.mouse_up();
                    }
                }
                if !matches!(part, Some(TPart::Input(_))) {
                    self.toast_click(hwnd, part);
                }
            }
            WM_RBUTTONUP => self.close_toast(hwnd),
            WM_MOUSEMOVE => {
                let part = self.hit_toast(hwnd, pt);
                let gfx = &self.gfx;
                let Some(t) = self.quick.toasts.iter_mut().find(|t| t.hwnd == hwnd) else { return Some(LRESULT(0)) };
                if !t.tracking {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    unsafe {
                        let _ = TrackMouseEvent(&mut tme);
                    }
                    t.tracking = true;
                }
                let mut redraw = t.hover != part;
                t.hover = part;
                if let Some(b) = t.focus.and_then(|j| t.boxes.get_mut(j)).and_then(|b| b.as_mut()) {
                    if b.is_dragging() && b.mouse_move(gfx, pt) != TextInput::None {
                        redraw = true;
                    }
                }
                if redraw {
                    shell::invalidate(hwnd);
                }
                self.toast_timer(hwnd);
            }
            WM_MOUSELEAVE => {
                if let Some(t) = self.quick.toasts.iter_mut().find(|t| t.hwnd == hwnd) {
                    t.tracking = false;
                    t.hover = None;
                    shell::invalidate(hwnd);
                }
                self.toast_timer(hwnd);
            }
            WM_SETFOCUS | WM_KILLFOCUS => {
                let on = msg == WM_SETFOCUS;
                if let Some(t) = self.quick.toasts.iter_mut().find(|t| t.hwnd == hwnd) {
                    t.focused = on;
                    t.caret_on = on;
                }
                unsafe {
                    if on {
                        SetTimer(Some(hwnd), TIMER_CARET, GetCaretBlinkTime().max(200), None);
                    } else {
                        let _ = KillTimer(Some(hwnd), TIMER_CARET);
                    }
                }
                shell::invalidate(hwnd);
                self.toast_timer(hwnd);
            }
            WM_KEYDOWN => return self.toast_key(hwnd, VIRTUAL_KEY(wp.0 as u16)).then_some(LRESULT(0)),
            WM_CHAR => {
                let t = self.quick.toasts.iter_mut().find(|t| t.hwnd == hwnd)?;
                if let Some(b) = t.focus.and_then(|j| t.boxes.get_mut(j)).and_then(|b| b.as_mut()) {
                    if b.char(wp.0 as u16) != TextInput::None {
                        t.caret_on = true;
                        shell::invalidate(hwnd);
                    }
                }
            }
            WM_TIMER if wp.0 == TIMER_HIDE => {
                let busy = self.quick.toasts.iter().find(|t| t.hwnd == hwnd).is_some_and(|t| t.busy());
                if !busy {
                    self.close_toast(hwnd);
                }
            }
            WM_TIMER if wp.0 == TIMER_CARET => {
                if let Some(t) = self.quick.toasts.iter_mut().find(|t| t.hwnd == hwnd) {
                    t.caret_on = !t.caret_on;
                    if t.focus.is_some() {
                        shell::invalidate(hwnd);
                    }
                }
            }
            WM_TIMER if wp.0 == TIMER_CARET + 1 => {
                unsafe {
                    let _ = KillTimer(Some(hwnd), TIMER_CARET + 1);
                }
                shell::invalidate(hwnd);
            }
            _ => return None,
        }
        Some(LRESULT(0))
    }

    /// Puts the keyboard in reply box `j` (or opens the next choice of a
    /// choice list). `click`: where, and whether it was a double click.
    fn toast_focus_input(&mut self, hwnd: HWND, j: usize, click: Option<(Point, bool)>) {
        let gfx = &self.gfx;
        let Some(t) = self.quick.toasts.iter_mut().find(|t| t.hwnd == hwnd) else { return };
        match t.boxes.get_mut(j) {
            Some(Some(b)) => {
                if let Some((pt, double)) = click {
                    b.mouse_down(gfx, pt, shift_down(), double);
                }
                t.focus = Some(j);
                t.caret_on = true;
                // The pop-up never activates on a click; typing needs it.
                unsafe {
                    let _ = SetForegroundWindow(hwnd);
                    let _ = SetFocus(Some(hwnd));
                }
            }
            Some(None) => {
                let n = t.n.toast.inputs.get(j).map_or(1, |i| i.choices.len().max(1));
                if let Some(c) = t.choice.get_mut(j) {
                    *c = (*c + 1) % n;
                }
            }
            None => return,
        }
        shell::invalidate(hwnd);
        self.toast_timer(hwnd);
    }

    /// A key in a pop-up with the keyboard focus. True if it was used.
    fn toast_key(&mut self, hwnd: HWND, vk: VIRTUAL_KEY) -> bool {
        let Some(t) = self.quick.toasts.iter_mut().find(|t| t.hwnd == hwnd) else { return false };
        let Some(j) = t.focus else { return false };
        let Some(b) = t.boxes.get_mut(j).and_then(|b| b.as_mut()) else { return false };
        match b.key(hwnd, vk) {
            TextInput::Submit => {
                let id = t.n.toast.inputs.get(j).map(|i| i.id.clone()).unwrap_or_default();
                if let Some(k) = t.n.toast.send_action(&id) {
                    self.toast_click(hwnd, Some(TPart::Action(k)));
                }
            }
            TextInput::Cancel => self.close_toast(hwnd),
            TextInput::None => return false,
            _ => {
                t.caret_on = true;
                shell::invalidate(hwnd);
            }
        }
        true
    }

    /// A click on a part of a toast (or the same asked through UI Automation).
    fn toast_click(&mut self, hwnd: HWND, part: Option<TPart>) {
        let part = match part {
            Some(TPart::Send(j)) => {
                let k = self.quick.toasts.iter().find(|t| t.hwnd == hwnd).and_then(|t| {
                    let id = &t.n.toast.inputs.get(j)?.id;
                    t.n.toast.send_action(id)
                });
                match k {
                    Some(k) => Some(TPart::Action(k)),
                    None => return,
                }
            }
            Some(TPart::Input(j)) => return self.toast_focus_input(hwnd, j, None),
            other => other,
        };
        let Some((n, inputs)) = self.quick.toasts.iter().find(|t| t.hwnd == hwnd).map(|t| (t.n.clone(), t.user_inputs())) else {
            return;
        };
        self.close_toast(hwnd);
        if n.app == super::snip::LOCAL_APP || n.app == super::downloads::LOCAL_APP {
            // Ours: nothing to tell an app, nothing in the store.
            let args = match part {
                Some(TPart::Body) => Some(n.toast.launch.clone()),
                Some(TPart::Action(k)) => n.toast.actions.get(k).map(|a| a.arguments.clone()),
                _ => None,
            };
            if let Some(args) = args.filter(|a| !a.is_empty()) {
                log::info(&format!("capture toast: {args}"));
                self.local_toast_action(&args);
            }
            return;
        }
        match part {
            Some(TPart::Close) | None => {}
            Some(TPart::Body) => {
                notify::activate_async(n.clone(), None, inputs);
                self.after_toast_opened(&n);
            }
            Some(TPart::Action(k)) => {
                let b = n.toast.actions.get(k).map(|a| (a.arguments.clone(), a.activation));
                if let Some((args, _)) = &b {
                    log::info(&format!("notification {}: button {k} ({args}) with {} input(s)", n.id, inputs.len()));
                    self.quick.last_reply = Some(super::quickhost::Reply { id: n.id, args: args.clone(), inputs: inputs.clone() });
                }
                notify::activate_async(n.clone(), b, inputs);
                self.after_toast_opened(&n);
            }
            Some(TPart::Send(_) | TPart::Input(_)) => {}
        }
    }

    pub fn toast_a11y(&mut self, hwnd: HWND) -> Option<wex_core::a11y::Tree> {
        use wex_core::a11y::{id, Node, Role, Tree};
        let t = self.quick.toasts.iter().find(|t| t.hwnd == hwnd)?;
        let origin = wex_win::window::window_rect(hwnd);
        let scale = t.surface.scale();
        let px = |r: Rect| super::a11y::to_px(origin, scale, r);
        let body = body_text(&t.n).replace('\n', ". ");
        let name = tr_fmt("New notification from {app}", &[("app", &t.app)]);
        let mut tree = Tree::new(Role::Window, name, origin);
        let text = if body.is_empty() { t.n.toast.title.clone() } else { format!("{}. {body}", t.n.toast.title) };
        let (_, h) = t.surface.size_dip();
        tree.add(0, Node::item(id(1, 0), Role::Button, text, px(Rect::new(0.0, 0.0, W, h))).with_help(tr("Open")));
        tree.add(0, Node::button(id(2, 0), tr("Dismiss"), px(t.parts.close)));
        if let (Some((_, bar, _)), Some(pr)) = (t.parts.progress, &t.n.toast.progress) {
            let label = [pr.title.clone().unwrap_or_default(), pr.status.clone(), pr.value_text.clone()]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(", ");
            let mut n = Node::new(id(6, 0), Role::Slider, if label.is_empty() { tr("Progress").into() } else { label }, px(bar));
            if let Some(v) = pr.value {
                n = n.with_range(v as f64 * 100.0, 0.0, 100.0, 1.0);
            }
            n.disabled = true;
            tree.add(0, n);
        }
        for (j, (_, b, send)) in t.parts.inputs.iter().enumerate() {
            let Some(input) = t.n.toast.inputs.get(j) else { continue };
            let label = if input.title.is_empty() { input.placeholder.clone() } else { input.title.clone() };
            let focused = t.focused && t.focus == Some(j);
            match t.boxes.get(j).and_then(|b| b.as_ref()) {
                Some(tb) => {
                    let n = Node {
                        focusable: true,
                        ..Node::new(id(4, j), Role::Edit, if label.is_empty() { tr("Reply").into() } else { label }, px(*b))
                    }
                    .with_text(tb.edit.text(), true, tb.sel_chars())
                    .with_focus(focused);
                    tree.add(0, n);
                }
                None => {
                    let shown = input.choices.get(t.choice.get(j).copied().unwrap_or(0)).map(|c| c.1.clone()).unwrap_or_default();
                    tree.add(0, Node::button(id(4, j), format!("{label}: {shown}"), px(*b)).with_help(tr("Next choice")));
                }
            }
            if let Some(s) = send {
                let label =
                    t.n.toast.send_action(&input.id).and_then(|k| t.n.toast.actions.get(k)).map(|a| a.content.clone()).unwrap_or_default();
                tree.add(0, Node::button(id(5, j), if label.is_empty() { tr("Send").into() } else { label }, px(*s)));
            }
        }
        for (k, r) in &t.parts.actions {
            let label = t.n.toast.actions.get(*k).map(|a| a.content.clone()).unwrap_or_default();
            tree.add(0, Node::button(id(3, *k), label, px(*r)));
        }
        Some(tree)
    }

    pub fn toast_a11y_act(&mut self, hwnd: HWND, node: u32, action: wex_core::a11y::Action) {
        use wex_core::a11y::Action;
        let (cat, k) = wex_core::a11y::split_id(node);
        if cat == 4 {
            let Some(t) = self.quick.toasts.iter_mut().find(|t| t.hwnd == hwnd) else { return };
            if let Some(Some(b)) = t.boxes.get_mut(k) {
                match action {
                    Action::SetValue(v) => b.edit.set_text(&v),
                    Action::SelectText(s, e) => b.select_chars(s, e),
                    Action::Focus => return self.toast_focus_input(hwnd, k, None),
                    _ => return,
                }
                shell::invalidate(hwnd);
                return;
            }
        }
        if !matches!(action, Action::Invoke) {
            return;
        }
        let part = match cat {
            1 => TPart::Body,
            2 => TPart::Close,
            3 => TPart::Action(k),
            4 => TPart::Input(k),
            5 => TPart::Send(k),
            _ => return,
        };
        self.toast_click(hwnd, Some(part));
    }

    pub(super) fn after_toast_opened(&mut self, n: &Notification) {
        if let Some(store) = &mut self.quick.notifications {
            store.dismiss(std::slice::from_ref(n));
        }
        self.quick.unread = self.quick.unread.saturating_sub(1);
        self.taskbar.invalidate();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wex_core::toast::parse_toast;

    #[test]
    fn layout_grows_with_parts() {
        let plain = parse_toast(r#"<toast><visual><binding template="ToastGeneric"><text>T</text></binding></visual></toast>"#).unwrap();
        let p = layout(&plain, 0.0, Has::default());
        assert!(p.hero.is_none() && p.logo.is_none() && p.image.is_none());
        assert!(p.progress.is_none() && p.inputs.is_empty() && p.actions.is_empty());
        let base = p.height;
        let rich = parse_toast(
            r#"<toast><visual><binding template="ToastGeneric"><text>T</text><text>B</text>
            <progress title="Up" value="0.5" status="s"/></binding></visual>
            <actions><input id="r" type="text"/><action content="Send" arguments="s" hint-inputId="r"/>
            <action content="A" arguments="a"/><action content="B" arguments="b"/></actions></toast>"#,
        )
        .unwrap();
        let p = layout(&rich, 20.0, Has::default());
        assert!(p.height > base + 20.0 + BOX_H + BUTTON_H);
        let (title, bar, _) = p.progress.unwrap();
        assert!(title.is_some() && bar.h == 4.0);
        assert!(p.inputs[0].2.is_some(), "a send button beside the box");
        assert_eq!(p.actions.iter().map(|a| a.0).collect::<Vec<_>>(), vec![1, 2]);
        // Buttons split the width and stay inside it.
        assert!(p.actions[1].1.right() <= W - PAD + 0.01);
        // Pictures: the hero on top, the logo beside the text, the inline
        // picture full width (capped in height).
        let p = layout(&plain, 0.0, Has { hero: true, logo: true, image: Some(0.5) });
        assert_eq!(p.hero, Some(Rect::new(0.0, 0.0, W, HERO_H)));
        assert!(p.icon.y > HERO_H);
        assert!(p.title.x > PAD + LOGO);
        let img = p.image.unwrap();
        assert_eq!((img.w, img.h), (W - 2.0 * PAD, IMAGE_MAX_H));
        assert!(img.y >= p.logo.unwrap().bottom());
        assert!(p.height > img.bottom());
    }
}
