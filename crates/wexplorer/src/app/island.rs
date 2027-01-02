//! The island: a dark capsule at the top of the screen (or the bottom, or
//! in the taskbar) that shows what is going on and grows to show more.
//!
//! The window is the size of the largest shape (`island::envelope`), so a
//! morph never moves or resizes it: the capsule is drawn at its animated
//! rect, springing between shapes, with the content fading across. Once
//! still, the window's region is cut to the capsule so clicks around it
//! reach what is below.
//!
//! What it shows comes from the rest of the shell ([`Shell::island_sync`]
//! asks each source); passing things (volume, a notification, a charger,
//! a Bluetooth device) open it for a moment as banners.

use std::sync::Arc;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::Graphics::Gdi::{CreateRoundRectRgn, SetWindowRgn, HRGN};
use windows::Win32::System::Diagnostics::Debug::MessageBeep;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::config::Edge;
use wex_core::geom::PxRect;
use wex_core::i18n::{tr, tr_fmt, tx};
use wex_core::island::{self as model, Anchor, Dock, Form, Kind, Placement, Shape};
use wex_core::menu::MenuItem;
use wex_core::motion::{Easing, Tween, Tweens};
use wex_core::settings::Value;
use wex_core::timers::{self, Clocks};
use wex_core::toast::Notification;
use wex_core::{Color, Point, Rect};
use wex_win::gfx::Surface;
use wex_win::util::{x_of, y_of};
use wex_win::window::{self, CreateSpec};

use super::island_paint::{self as paint, MediaView, NoteView, Part, Ring, View};
use super::media::MediaCmd;
use super::osd::OsdKind;
use super::popup::{AnchorKind, Purpose};
use super::shell::{self, Shell, CLASS_ISLAND};
use super::{log, mat};

/// Clocks on the island tick (once a second while one runs).
const TIMER_TICK: usize = 1;
/// A banner or passing activity ends.
const TIMER_DEADLINE: usize = 2;
/// The pointer left an island someone opened: it closes after a moment.
const TIMER_COLLAPSE: usize = 3;
/// The pointer rested on it (open on hover).
const TIMER_HOVER: usize = 4;
/// The pointer left the sliver's glance: it shrinks back after a moment.
const TIMER_UNPOINT: usize = 5;

/// Springy, with a little overshoot: the island's own motion.
const SPRING: Easing = Easing::SPRING_ISLAND;

// Tween keys.
const X: u32 = 0;
const Y: u32 = 1;
const W: u32 = 2;
const H: u32 = 3;
const ALPHA: u32 = 4;
const FADE: u32 = 5;
const BX: u32 = 6;
const BS: u32 = 7;

/// Menu ids (see `popup::ids`).
pub const MENU_BASE: u32 = 7000;
const M_STOPWATCH: u32 = MENU_BASE + 1;
const M_FOCUS: u32 = MENU_BASE + 2;
const M_SETTINGS: u32 = MENU_BASE + 3;
const M_QUICK: u32 = MENU_BASE + 4;
const M_CENTER: u32 = MENU_BASE + 5;
const M_HUB: u32 = MENU_BASE + 6;
const M_TIMER: u32 = MENU_BASE + 10;
const M_PLACE: u32 = MENU_BASE + 30;
const TIMER_MINUTES: [u32; 7] = [1, 3, 5, 10, 15, 25, 60];
const PLACES: [(Placement, &str); 3] =
    [(Placement::Top, tx("Top")), (Placement::Bottom, tx("Bottom")), (Placement::Taskbar, tx("In the taskbar"))];

pub struct IslandWin {
    pub hwnd: HWND,
    surface: Surface,
    /// The window on screen (pixels) and its scale.
    pub win: PxRect,
    pub(super) scale: f32,
    /// Where the capsule docks, in the window's DIPs.
    dock: Dock,
    /// The placement in effect (the configured one, unless it can't be).
    pub placement: Placement,
    tw: Tweens,
    /// The shape it heads for, and the one before (whose content fades out).
    pub shape: Shape,
    pub(super) before: Shape,
    pub shown: bool,
    /// Pressable parts, as last drawn (window DIPs).
    pub hot: Vec<(Rect, Part)>,
    pub hover: Option<Part>,
    pressed: Option<Part>,
    tracking: bool,
    drag: Option<Drag>,
    /// The region is cut to the capsule (clicks around it go through).
    pub(super) fitted: bool,
}

struct Drag {
    /// Where the press was (screen pixels) and the window then.
    from: POINT,
    win0: PxRect,
    moving: bool,
}

#[derive(Debug, Default, Clone)]
pub struct IslandStats {
    pub morphs: u32,
    pub frames: u32,
    /// The forms it took, latest last (a few).
    pub forms: Vec<(Form, Option<Kind>)>,
    pub drops: u32,
    pub clicks: u32,
}

#[derive(Default)]
pub struct IslandState {
    pub win: Option<IslandWin>,
    pub model: model::Island,
    pub clocks: Clocks,
    clocks_loaded: bool,
    pub full_screen: bool,
    pub osd: Option<OsdKind>,
    pub note: Option<Notification>,
    pub device: Option<String>,
    pub power: Option<(Option<u8>, bool)>,
    pub privacy: super::privacy::InUse,
    pub(super) watcher: Option<super::privacy::Privacy>,
    pub ring: Option<Ring>,
    /// When music was last playing (paused music stays a while).
    media_seen: Option<f64>,
    art: Option<(usize, ID2D1Bitmap1)>,
    /// Connected Bluetooth devices last seen (None before the first look).
    bt_connected: Option<Vec<String>>,
    /// Seconds left of beeping for the ringing alarm.
    beeps: u32,
    /// The pointer is on it: a sliver shows the glance.
    pub pointed: bool,
    pub stats: IslandStats,
    /// Today's prayer times and their banner.
    pub prayer: super::island_hub::PrayerState,
    /// The hub's pages.
    pub hub: super::hubwin::HubState,
    /// The drop targets.
    pub drop: super::hubdrop::DropState,
}

/// A flyout that opens out of the island.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fly {
    Quick(super::flyout::Page),
    Center,
}

fn same(a: &Shape, b: &Shape) -> bool {
    a.form == b.form
        && a.primary == b.primary
        && a.secondary == b.secondary
        && a.third == b.third
        && (a.w - b.w).abs() < 0.5
        && (a.h - b.h).abs() < 0.5
}

/// Wall-clock milliseconds (timers and alarms survive a restart).
pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

impl IslandWin {
    /// The capsule now: (main, bubble and its scale, opacity).
    fn geometry(&self, now: f64) -> (Rect, Option<(Rect, f32)>, f32) {
        let main = Rect::new(
            self.tw.get(X, now, 0.0),
            self.tw.get(Y, now, 0.0),
            self.tw.get(W, now, 0.0).max(0.0),
            self.tw.get(H, now, 0.0).max(0.0),
        );
        let bs = self.tw.get(BS, now, 0.0);
        let bubble = (bs > 0.01).then(|| {
            let s = model::BUBBLE * bs.clamp(0.0, 1.2);
            let y = match self.dock.anchor {
                Anchor::Top => self.dock.edge + (model::BUBBLE - s) / 2.0,
                Anchor::Bottom => self.dock.edge - model::BUBBLE + (model::BUBBLE - s) / 2.0,
            };
            let bx = self.tw.get(BX, now, main.right());
            (Rect::new(bx + (model::BUBBLE - s) / 2.0, y, s, s), bs.clamp(0.0, 1.0))
        });
        (main, bubble, self.tw.get(ALPHA, now, 0.0).clamp(0.0, 1.0))
    }

    /// Jump to `shape` with no motion.
    fn snap(&mut self, shape: Shape) {
        self.tw.clear();
        self.head_for(shape, 0.0, false);
        self.before = shape;
    }

    /// Spring towards `shape`.
    fn head_for(&mut self, shape: Shape, now: f64, animate: bool) {
        let (main, bubble) = model::frame(&shape, self.dock);
        let hidden = shape.form == Form::Hidden;
        let tw = &mut self.tw;
        let mut go = |key: u32, from: f32, to: f32, easing: Easing, secs: f32| {
            if animate {
                tw.toward(key, now, from, to, secs, easing);
            } else {
                tw.set(key, Tween::still(to));
            }
        };
        go(X, main.x, main.x, SPRING, 0.5);
        go(Y, main.y, main.y, SPRING, 0.5);
        go(W, main.w, main.w, SPRING, 0.5);
        go(H, main.h, main.h, SPRING, 0.5);
        go(ALPHA, 0.0, if hidden { 0.0 } else { 1.0 }, Easing::Standard, if hidden { 0.22 } else { 0.18 });
        let bx = bubble.map(|b| b.x).unwrap_or(main.right() - model::BUBBLE);
        go(BX, bx, bx, SPRING, 0.5);
        go(BS, 0.0, if bubble.is_some() { 1.0 } else { 0.0 }, SPRING, 0.5);
        let content_changed = self.shape.primary != shape.primary || self.shape.form != shape.form;
        if content_changed {
            self.before = self.shape;
            if animate {
                self.tw.set(FADE, Tween::new(now, 0.0, 1.0, 0.34, Easing::Standard));
            } else {
                self.tw.set(FADE, Tween::still(1.0));
            }
        }
        self.shape = shape;
    }

    /// Move everything by (dx, dy) DIPs at once (the window moved under it).
    fn shift(&mut self, dx: f32, dy: f32, now: f64) {
        for (key, d) in [(X, dx), (Y, dy), (BX, dx)] {
            let v = self.tw.get(key, now, 0.0) + d;
            self.tw.set(key, Tween::still(v));
        }
    }

    /// The capsule's rect when still, in window pixels (the region).
    fn region(&self) -> Option<(PxRect, i32)> {
        let (main, bubble) = model::frame(&self.shape, self.dock);
        let r = bubble.map(|b| main.union(b)).unwrap_or(main);
        let m = 6.0;
        let s = self.scale;
        let px = PxRect::new(
            ((r.x - m) * s).floor() as i32,
            ((r.y - m) * s).floor() as i32,
            ((r.right() + m) * s).ceil() as i32,
            ((r.bottom() + m) * s).ceil() as i32,
        );
        let radius = ((self.shape.radius() + m) * 2.0 * s) as i32;
        (self.shape.form != Form::Hidden).then_some((px, radius))
    }

    fn part_at(&self, pt: Point) -> Option<Part> {
        self.hot.iter().rev().find(|(r, _)| r.contains(pt)).map(|(_, p)| *p)
    }
}

impl Shell {
    // ---- where it goes -------------------------------------------------

    /// The primary screen in DIPs, its scale, and the taskbar slot.
    fn island_screen(&self) -> Option<(f32, model::Screen, Option<f32>)> {
        let mon = window::primary_monitor()?;
        let s = wex_win::gfx::ui_scale(mon.dpi);
        let dip = |r: PxRect| Rect::new(r.left as f32 / s, r.top as f32 / s, r.width() as f32 / s, r.height() as f32 / s);
        let tb = &self.taskbar;
        let on_screen = mon.bounds.contains((tb.rect.left + tb.rect.right) / 2, (tb.rect.top + tb.rect.bottom) / 2);
        let taskbar = match tb.edge {
            Edge::Top => Some((dip(tb.rect), true)),
            Edge::Bottom => Some((dip(tb.rect), false)),
            Edge::Left | Edge::Right => None,
        }
        .filter(|_| on_screen && !tb.collapsed && tb.rect.height() > 0);
        let slot = taskbar.and_then(|(r, _)| self.island_slot(r));
        Some((s, model::Screen { monitor: dip(mon.bounds), work: dip(mon.work), taskbar }, slot))
    }

    /// The middle of the widest free stretch of the taskbar, if the island fits there.
    fn island_slot(&self, tb: Rect) -> Option<f32> {
        let l = self.taskbar.last_layout.as_ref()?;
        let mut used: Vec<(f32, f32)> = Vec::new();
        let mut add = |r: &Rect| {
            if r.w > 0.0 && r.h > 0.0 {
                used.push((r.x, r.right()));
            }
        };
        if l.islands.is_empty() {
            add(&l.launcher);
            l.search.iter().for_each(&mut add);
            l.buttons.iter().for_each(&mut add);
            l.overflow.iter().for_each(&mut add);
            l.tray_chevron.iter().for_each(&mut add);
            l.tray.iter().for_each(&mut add);
            l.indicators.iter().for_each(&mut add);
            add(&l.clock);
        } else {
            l.islands.iter().for_each(&mut add);
        }
        used.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (mut best, mut x) = ((0.0f32, 0.0f32), 0.0f32);
        for (a, b) in used {
            if a - x > best.1 - best.0 {
                best = (x, a);
            }
            x = x.max(b);
        }
        if tb.w - x > best.1 - best.0 {
            best = (x, tb.w);
        }
        (best.1 - best.0 >= model::PILL_W + 32.0).then_some(tb.x + (best.0 + best.1) / 2.0)
    }

    /// The placement asked for, unless it can't be had (no top or bottom
    /// taskbar, or no room in it): then the top.
    fn island_placement(&self, screen: &model::Screen, slot: Option<f32>) -> Placement {
        match self.cfg.island.placement {
            Placement::Taskbar if screen.taskbar.is_none() || slot.is_none() => Placement::Top,
            p => p,
        }
    }

    /// Put the window where the island docks; it glides over if it moved.
    pub fn island_place(&mut self) {
        let Some((s, screen, slot)) = self.island_screen() else { return };
        let placement = self.island_placement(&screen, slot);
        let dock = model::dock(placement, &screen, slot);
        let env = model::envelope(dock, self.hub_biggest());
        let px = PxRect::new(
            (env.x * s).round() as i32,
            (env.y * s).round() as i32,
            (env.right() * s).round() as i32,
            (env.bottom() * s).round() as i32,
        );
        let local = Dock { cx: dock.cx - env.x, edge: dock.edge - env.y, anchor: dock.anchor };
        let dpi = window::primary_monitor().map(|m| m.dpi).unwrap_or(96);
        let animate = self.animations;
        let Some(w) = &mut self.island.win else { return };
        if w.win == px && w.dock == local && w.placement == placement && (w.scale - s).abs() < 1e-3 {
            return;
        }
        let now = mat::now();
        if (w.scale - s).abs() < 1e-3 {
            // The capsule stays where it is on screen and springs to its new place.
            w.shift((w.win.left - px.left) as f32 / s, (w.win.top - px.top) as f32 / s, now);
        }
        w.win = px;
        w.dock = local;
        w.placement = placement;
        w.scale = s;
        if w.surface.size_px() != (px.width() as u32, px.height() as u32) {
            let _ = w.surface.resize(px.width() as u32, px.height() as u32, dpi);
        }
        let shape = w.shape;
        w.head_for(shape, now, animate && w.shown);
        unsafe {
            let _ = SetWindowRgn(w.hwnd, None, true);
            let _ = SetWindowPos(w.hwnd, Some(HWND_TOPMOST), px.left, px.top, px.width(), px.height(), SWP_NOACTIVATE);
        }
        w.fitted = false;
        let zone = (self.cfg.island.enabled && self.cfg.island.drops).then_some((px.left, px.top, px.right, px.bottom));
        super::winkey::set_island_zone(zone);
        log::info(&format!("island: {} at {},{} ({}x{})", placement.name(), px.left, px.top, px.width(), px.height()));
        shell::invalidate(w.hwnd);
    }

    fn create_island(&mut self) {
        let owner = Some(self.taskbar.hwnd).filter(|h| !h.is_invalid());
        let hwnd = match window::create_window(&CreateSpec {
            class: CLASS_ISLAND,
            title: tr("Island"),
            style: WS_POPUP,
            ex_style: WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP,
            rect: PxRect::new(0, 0, 100, 40),
            owner,
        }) {
            Ok(h) => h,
            Err(e) => {
                log::error(&format!("island window: {e}"));
                return;
            }
        };
        let dpi = window::primary_monitor().map(|m| m.dpi).unwrap_or(96);
        let surface = match Surface::new(&self.gfx, hwnd, 100, 40, dpi) {
            Ok(mut s) => {
                s.set_label("island");
                s
            }
            Err(e) => {
                log::error(&format!("island surface: {e}"));
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                return;
            }
        };
        let dock = Dock { cx: 0.0, edge: 0.0, anchor: Anchor::Top };
        self.island.win = Some(IslandWin {
            hwnd,
            surface,
            win: PxRect::new(0, 0, 0, 0),
            scale: 1.0,
            dock,
            placement: Placement::Top,
            tw: Tweens::default(),
            shape: Shape::HIDDEN,
            before: Shape::HIDDEN,
            shown: false,
            hot: Vec::new(),
            hover: None,
            pressed: None,
            tracking: false,
            drag: None,
            fitted: false,
        });
        super::hubdrop::register(hwnd);
        self.island_place();
        if let Some(w) = &mut self.island.win {
            w.snap(Shape::HIDDEN);
        }
    }

    /// Take the island down (turned off).
    pub fn island_close(&mut self) {
        if let Some(w) = self.island.win.take() {
            unsafe {
                let _ = DestroyWindow(w.hwnd);
            }
        }
    }

    // ---- what it shows -------------------------------------------------

    /// Started once the shell is up: the clocks, and the sources to watch.
    pub fn island_init(&mut self) {
        self.island_load_clocks();
        self.island_load_alarms();
        self.privacy_config();
        if !self.cfg.island.enabled {
            return;
        }
        if self.cfg.island.media || self.cfg.island.activities {
            let (notify, media) = (self.controller, self.cfg.quick.media);
            self.quick.ensure_backends(notify, media);
        }
        self.island.power =
            self.indicators.as_ref().and_then(|i| i.battery).filter(|b| b.percent.is_some()).map(|b| (b.percent, b.plugged_in));
        self.island_sync();
    }

    fn clocks_file(&self) -> std::path::PathBuf {
        match &self.opts.selftest {
            Some(dir) => dir.join("timers.json"),
            None => super::paths::config_dir().join("timers.json"),
        }
    }

    fn island_load_clocks(&mut self) {
        if std::mem::replace(&mut self.island.clocks_loaded, true) {
            return;
        }
        let alarms = std::mem::take(&mut self.island.clocks.alarms);
        if let Ok(text) = std::fs::read_to_string(self.clocks_file()) {
            self.island.clocks = Clocks::from_json(&text);
        }
        if !alarms.is_empty() {
            self.island.clocks.alarms = alarms;
        }
    }

    pub fn island_save_clocks(&self) {
        let path = self.clocks_file();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Err(e) = std::fs::write(&path, self.island.clocks.to_json()) {
            log::warn(&format!("island: saving {}: {e}", path.display()));
        }
    }

    /// Alarms come from the config (`[island] alarms`); a snoozed one stays snoozed.
    fn island_load_alarms(&mut self) {
        let list = timers::parse_alarms(&self.cfg.island.alarms);
        let old = std::mem::take(&mut self.island.clocks.alarms);
        for (i, (hour, minute, days, label)) in list.into_iter().enumerate() {
            let snoozed =
                old.iter().find(|a| a.hour == hour && a.minute == minute && a.days == days && a.label == label).and_then(|a| a.snoozed);
            self.island.clocks.alarms.push(timers::Alarm { id: i as u32 + 1, hour, minute, days, label, enabled: true, snoozed });
        }
    }

    pub fn island_config_changed(&mut self) {
        self.island_load_alarms();
        self.prayer_config_changed();
        self.privacy_config();
        if !self.cfg.island.hide_full_screen {
            // Not followed while off, so not to be trusted when it is back on.
            self.island.full_screen = false;
        }
        if !self.cfg.island.enabled || !self.cfg.island.activities {
            self.island.privacy = Default::default();
        }
        if !self.cfg.island.enabled {
            self.island_close();
            return;
        }
        self.island_place();
        self.island_sync();
        // The glance's next event.
        if self.island_wants_agenda() {
            self.widgets_sync();
        }
        if let Some(w) = &self.island.win {
            shell::invalidate(w.hwnd);
        }
    }

    /// Which lasting activities are going on now.
    fn island_lasting(&mut self, now: f64) -> Vec<(Kind, bool)> {
        let c = self.cfg.island.clone();
        let media = self.quick.backends.as_ref().and_then(|b| b.media.as_ref()).and_then(|m| m.snapshot());
        if media.as_ref().is_some_and(|m| m.playing) {
            self.island.media_seen = Some(now);
        }
        let media_on = c.media && media.is_some() && self.island.media_seen.is_some_and(|t| now - t < 120.0);
        let transfer = self.island_transfer().is_some();
        let privacy = &self.island.privacy;
        vec![
            (Kind::Alarm, self.island.ring.is_some()),
            (Kind::Recording, c.activities && self.recording.is_some()),
            (Kind::Privacy, c.activities && (privacy.mic || privacy.camera)),
            (Kind::Timer, c.timers && !self.island.clocks.timers.is_empty()),
            (Kind::Focus, c.timers && self.focus_timer.running()),
            (Kind::Stopwatch, c.timers && self.island.clocks.stopwatch.active()),
            (Kind::Transfer, c.activities && transfer),
            (Kind::Download, c.activities && self.downloads.live(now)),
            (Kind::Media, media_on),
            (Kind::Awake, c.activities && self.awake_on()),
        ]
    }

    /// The first folder window's long copy: (what, how far).
    fn island_transfer(&self) -> Option<(String, f32)> {
        self.folders.iter().filter_map(|f| f.op.as_ref()).find(|op| op.shown()).map(|op| (op.title.clone(), op.progress.fraction()))
    }

    /// Bring the island up to date with what is going on.
    pub fn island_sync(&mut self) {
        if !self.cfg.island.enabled {
            return;
        }
        let now = mat::now();
        for (k, on) in self.island_lasting(now) {
            let has = self.island.model.has(k);
            if on && !has {
                self.island.model.start(k, now);
            } else if !on && has {
                self.island.model.end(k);
            }
        }
        self.island.model.tick(now);
        self.island_morph(now);
    }

    /// Something passing: open the island for a moment.
    pub fn island_banner(&mut self, k: Kind) {
        if !self.cfg.island.enabled {
            return;
        }
        let now = mat::now();
        self.island.model.start(k, now);
        self.island_morph(now);
    }

    /// Whether the island shows volume and brightness instead of their pop-up.
    pub fn island_takes_osd(&self) -> bool {
        self.cfg.island.enabled && self.cfg.island.osd && !(self.island.full_screen && self.cfg.island.hide_full_screen)
    }

    /// Volume, brightness or a short note, in the island.
    pub fn island_osd(&mut self, kind: OsdKind) {
        self.island.osd = Some(kind);
        self.island_banner(Kind::Osd);
        if let Some(w) = &self.island.win {
            shell::invalidate(w.hwnd);
        }
    }

    /// Whether a new notification arrives in the island (not the corner):
    /// ones with text boxes, and calls and alarms that wait for an answer, stay in the corner.
    pub fn island_takes(&self, n: &Notification) -> bool {
        let waits = matches!(n.toast.scenario.as_deref(), Some("incomingCall" | "alarm" | "reminder"));
        self.cfg.island.enabled
            && self.cfg.island.notifications
            && n.toast.inputs.is_empty()
            && !waits
            && !(self.island.full_screen && self.cfg.island.hide_full_screen)
    }

    pub fn island_note(&mut self, n: Notification) {
        log::info(&format!("island: notification {} from {}", n.id, n.app));
        self.island.note = Some(n);
        self.island_banner(Kind::Notification);
        if let Some(w) = &self.island.win {
            shell::invalidate(w.hwnd);
        }
    }

    /// The battery changed: a charger plugged in or out shows for a moment.
    pub fn island_power(&mut self) {
        let now = self.indicators.as_ref().and_then(|i| i.battery).filter(|b| b.percent.is_some()).map(|b| (b.percent, b.plugged_in));
        let before = std::mem::replace(&mut self.island.power, now);
        if self.cfg.island.activities && before.is_some_and(|b| now.is_some_and(|n| n.1 != b.1)) {
            self.island_banner(Kind::Power);
        }
    }

    /// Bluetooth changed: a device that connected shows for a moment.
    pub fn island_bluetooth(&mut self) {
        let Some(snap) = self.quick.backends.as_ref().map(|b| b.bluetooth.snapshot()) else { return };
        if !snap.ready {
            return;
        }
        let now: Vec<String> = snap.devices.iter().filter(|d| d.connected).map(|d| d.name.clone()).collect();
        let before = self.island.bt_connected.replace(now.clone());
        if let (Some(before), true) = (before, self.cfg.island.activities) {
            if let Some(new) = now.iter().find(|n| !before.contains(n)) {
                self.island.device = Some(new.clone());
                self.island_banner(Kind::Device);
            }
        }
    }

    /// The microphone or camera came into or out of use.
    pub fn island_privacy(&mut self) {
        let Some(now) = self.island.watcher.as_ref().map(|w| w.snapshot()) else { return };
        log::info(&format!("privacy: microphone {} camera {} location {} ({})", now.mic, now.camera, now.location, now.app));
        // The notification area's icons.
        self.taskbar.invalidate();
        if self.cfg.island.enabled && self.cfg.island.activities {
            self.island.privacy = now;
            self.island_sync();
        }
    }

    /// The window in front went full screen or came back from it.
    pub fn island_full_screen(&mut self, on: bool) {
        if self.island.full_screen != on {
            self.island.full_screen = on;
            self.island_sync();
        }
    }

    /// The shape for now, and a morph to it if it changed.
    pub(super) fn island_morph(&mut self, now: f64) {
        self.island_place();
        let placement = self.island.win.as_ref().map(|w| w.placement).unwrap_or(self.cfg.island.placement);
        let idle = self.cfg.island.idle;
        let mut shape = self.island.model.shape_as(now, idle.rest(placement, self.island.pointed), idle.strip());
        if self.island.full_screen && self.cfg.island.hide_full_screen {
            shape = Shape::HIDDEN;
        }
        if shape.form != Form::Hidden && self.island.win.as_ref().is_none_or(|w| !unsafe { IsWindow(Some(w.hwnd)) }.as_bool()) {
            self.island.win = None;
            self.create_island();
        }
        let animate = self.animations;
        self.island_schedule(now);
        let Some(w) = &mut self.island.win else { return };
        if same(&w.shape, &shape) {
            return;
        }
        if !w.shown && shape.form != Form::Hidden {
            w.snap(Shape::HIDDEN);
            w.shown = true;
            unsafe {
                let _ = SetWindowRgn(w.hwnd, None, false);
                let _ = SetWindowPos(w.hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
            }
            w.fitted = false;
        }
        w.head_for(shape, now, animate);
        if w.fitted {
            unsafe {
                let _ = SetWindowRgn(w.hwnd, None, true);
            }
            w.fitted = false;
        }
        let st = &mut self.island.stats;
        st.morphs += 1;
        st.forms.push((shape.form, shape.primary));
        if st.forms.len() > 16 {
            st.forms.remove(0);
        }
        log::info(&format!(
            "island: {:?} {:?}{}",
            shape.form,
            shape.primary,
            shape.secondary.map(|s| format!(" + {s:?}")).unwrap_or_default()
        ));
        shell::invalidate(w.hwnd);
    }

    /// Timers for what changes on its own: clocks ticking, banners ending.
    fn island_schedule(&mut self, now: f64) {
        let Some(hwnd) = self.island.win.as_ref().map(|w| w.hwnd) else { return };
        let c = &self.island.clocks;
        let ticking = c.timers.iter().any(|t| t.running())
            || c.stopwatch.running()
            || self.focus_timer.running()
            || self.recording.is_some()
            || self.island.ring.is_some()
            || self.island.model.has(Kind::Transfer)
            || self.island.model.has(Kind::Download);
        unsafe {
            if ticking {
                let fast = self.island.model.opened(now) == Some(Kind::Stopwatch) && c.stopwatch.running();
                SetTimer(Some(hwnd), TIMER_TICK, if fast { 100 } else { 1000 }, None);
            } else {
                let _ = KillTimer(Some(hwnd), TIMER_TICK);
            }
            match self.island.model.next_deadline() {
                Some(t) => {
                    SetTimer(Some(hwnd), TIMER_DEADLINE, (((t - now) * 1000.0).ceil().max(10.0)) as u32, None);
                }
                None => {
                    let _ = KillTimer(Some(hwnd), TIMER_DEADLINE);
                }
            }
        }
    }

    /// Once a second while something counts: timers that ran out ring,
    /// focus ends, and the clocks move on.
    fn island_tick(&mut self) {
        let ms = now_ms();
        let done = self.island.clocks.take_done(ms);
        if !done.is_empty() {
            let t = &done[0];
            let sub = if t.label.is_empty() {
                tr_fmt("{time} timer", &[("time", &timers::clock(t.total as i64 * 1000, false))])
            } else {
                t.label.clone()
            };
            self.island_ring(Ring { title: tr("Time's up").into(), sub, alarm: None });
            self.island_save_clocks();
        }
        if self.focus_timer.ends.is_some_and(|e| e <= std::time::Instant::now()) && self.cfg.island.enabled && self.cfg.island.timers {
            // The desktop's focus widget tells the end too (it checks each minute).
            log::info("focus timer: done");
            self.focus_timer.ends = None;
            self.widgets.mark_focus_done();
            self.focus_changed();
            self.island_ring(Ring { title: tr("Focus done").into(), sub: tr("Time for a break").into(), alarm: None });
        }
        if self.island.ring.is_some() && self.island.beeps > 0 {
            self.island.beeps -= 1;
            if self.island.beeps % 2 == 0 {
                unsafe {
                    let _ = MessageBeep(MB_ICONASTERISK);
                }
            }
        }
        self.island_sync();
        if let Some(w) = &self.island.win {
            shell::invalidate(w.hwnd);
        }
    }

    /// Each minute: alarms that are due ring.
    pub fn island_minute(&mut self) {
        if let Some(w) = self.island.win.as_ref().filter(|w| matches!(w.shape.form, Form::Glance | Form::Card | Form::Hub)) {
            shell::invalidate(w.hwnd);
        }
        self.prayer_minute();
        if !self.cfg.island.enabled || !self.cfg.island.timers || self.island.clocks.alarms.is_empty() {
            return;
        }
        let st = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        let weekday = ((st.wDayOfWeek + 6) % 7) as u8;
        let rang = self.island.clocks.ring(weekday, st.wHour as u8, st.wMinute as u8, now_ms());
        let Some(a) = rang.first().cloned() else { return };
        log::info(&format!("island: alarm {} rings", a.time_text(false)));
        let sub = if a.label.is_empty() { a.days_text() } else { a.label.clone() };
        let h12 = super::taskbar::time_text(windows::Win32::Globalization::TIME_NOSECONDS).chars().any(|c| c.is_alphabetic());
        self.island_ring(Ring { title: a.time_text(h12), sub, alarm: Some(a.id) });
        // An alarm for once is done: it leaves the config.
        let once: Vec<_> = rang.iter().filter(|a| a.days == 0 && !a.enabled).collect();
        if !once.is_empty() {
            let keep: Vec<String> = self
                .island
                .clocks
                .alarms
                .iter()
                .filter(|x| !once.iter().any(|o| o.id == x.id))
                .map(|x| timers::alarm_text(x.hour, x.minute, x.days, &x.label))
                .collect();
            self.island_set_alarms(&keep.join("; "));
        }
    }

    /// Write the alarms setting (and apply it).
    pub fn island_set_alarms(&mut self, text: &str) {
        if let Some(s) = wex_core::settings::find("island.alarms") {
            self.set_setting(s, Value::Str(text.to_string()));
        }
    }

    pub(super) fn island_ring(&mut self, r: Ring) {
        self.island.ring = Some(r);
        self.island.beeps = 60;
        unsafe {
            let _ = MessageBeep(MB_ICONASTERISK);
        }
        let now = mat::now();
        self.island.model.start(Kind::Alarm, now);
        self.island.model.open(Some(Kind::Alarm));
        self.island_morph(now);
    }

    /// What there is to draw.
    pub(super) fn island_view(&mut self) -> View {
        let theme = &self.cfg.theme;
        let ms = now_ms();
        let media = self.quick.backends.as_ref().and_then(|b| b.media.as_ref()).and_then(|m| m.snapshot());
        let art = media.as_ref().and_then(|m| m.art.clone());
        let key = art.as_ref().map(|a| Arc::as_ptr(a) as usize);
        if key != self.island.art.as_ref().map(|a| a.0) {
            self.island.art = art.and_then(|bytes| {
                let img = wex_win::gfx::decode_image_bytes(&bytes, wex_win::gfx::DecodeFit::Cover(192, 192)).ok()?;
                Some((Arc::as_ptr(&bytes) as usize, self.gfx.bitmap_from_pixels(&img).ok()?))
            });
        }
        let media = media.map(|m| MediaView {
            app: super::notify::app_display_name(&m.app, &self.catalog.apps),
            title: m.title,
            artist: m.artist,
            playing: m.playing,
            can_prev: m.can_prev,
            can_next: m.can_next,
            art: self.island.art.as_ref().map(|a| a.1.clone()),
        });
        let note = self.island.note.as_ref().map(|n| NoteView {
            app: super::notify::app_display_name(&n.app, &self.catalog.apps),
            title: n.toast.title.clone(),
            body: n.toast.body.join("\n"),
            actions: n.toast.actions.iter().filter(|a| a.input.is_none()).map(|a| a.content.clone()).collect(),
        });
        let c = &self.island.clocks;
        let timer = c.leading_timer(ms).cloned();
        let focus = self.focus_timer.running().then(|| (self.focus_timer.left().as_millis() as i64, super::focus::MINUTES as i64 * 60_000));
        View {
            family: theme.font_family.clone(),
            accent: theme.accent,
            now_ms: ms,
            t: mat::now(),
            media,
            osd: self.island.osd.clone(),
            note,
            more_timers: c.timers.len().saturating_sub(1),
            timer,
            stopwatch: c.stopwatch.clone(),
            focus,
            transfer: self.island_transfer(),
            download: self.downloads.progress.clone(),
            recording: self.recording.as_ref().map(|r| r.elapsed().as_millis() as i64),
            privacy: (self.island.privacy.mic, self.island.privacy.camera, self.island.privacy.app.clone()),
            power: self.island.power,
            device: self.island.device.clone(),
            ring: self.island.ring.clone(),
            awake: self.awake_view(),
            prayer: self.island.prayer.banner.clone(),
            hub: self.hub_view(),
            drop: self.hub_drop_view(self.island.win.as_ref().map(|w| w.dock.anchor).unwrap_or(Anchor::Top)),
            look: self.cfg.island.look,
            glance: self.island_glance(),
        }
    }

    /// The glance: the time, the weather and what is next.
    fn island_glance(&self) -> paint::Glance {
        let time = super::taskbar::time_text(windows::Win32::Globalization::TIME_NOSECONDS);
        let h12 = time.chars().any(|c| c.is_alphabetic());
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
        // What is next today (or soon): not a week ahead.
        let next = self.wdata.agenda.iter().find(|e| e.end > now && e.start < now + 18 * 3600).map(|e| {
            let when = if e.all_day { tr("All day").to_owned() } else { super::board::hm(super::wdata::utc_to_local(e.start), h12) };
            (e.summary.clone(), when)
        });
        paint::Glance {
            time,
            date: mat::weekday_date(),
            weather: self
                .weather
                .forecast
                .as_ref()
                .filter(|_| self.cfg.weather.enabled)
                .map(|f| (f.symbol(), f.degrees(), f.word().to_owned(), f.range())),
            next,
        }
    }

    /// Whether the island may show the glance (so it wants the agenda).
    pub fn island_wants_agenda(&self) -> bool {
        let placement = self.island.win.as_ref().map(|w| w.placement).unwrap_or(self.cfg.island.placement);
        self.cfg.island.enabled && self.cfg.island.idle.rest(placement, true) == model::Rest::Glance
    }

    // ---- drawing -------------------------------------------------------

    pub fn paint_island(&mut self) {
        let t0 = std::time::Instant::now();
        let view = self.island_view();
        let now = mat::now();
        // Frost in light mode is light glass with dark ink.
        paint::set_light(view.look == model::Look::Frost && !self.cfg.theme.tokens.dark);
        let Some(w) = &mut self.island.win else { return };
        shell::validate_paint(w.hwnd);
        let (main, bubble, alpha) = w.geometry(now);
        let fade = w.tw.get(FADE, now, 1.0);
        let (shape, before, hover, anchor) = (w.shape, w.before, w.hover, w.dock.anchor);
        let look = view.look;
        let rim = shape.primary.map(|k| view.color(k));
        let mut hot = Vec::new();
        let r = w.surface.draw(|p| {
            p.clear(Color::TRANSPARENT);
            if alpha <= 0.0 {
                return;
            }
            if look == model::Look::Capsules && shape.form == Form::Strip {
                // A capsule for each, splitting apart as the strip grows.
                let laid = placed(&shape, main, anchor);
                let k = main.w / shape.w.max(1.0);
                for (kind, seg) in model::segments(&shape, laid) {
                    let x = main.x + (seg.x - laid.x) * k;
                    let r = Rect::new(x, main.y, seg.w * k.min(1.0), main.h);
                    paint::capsule(p, look, r, alpha, Some(view.color(kind)));
                }
            } else if let (Form::Drop, Some(d)) = (shape.form, view.drop.as_ref()) {
                super::hub_paint::drop_backdrop(p, d, look, placed(&shape, main, anchor), main, alpha);
            } else if let (Form::Hub, Some(h)) = (shape.form, view.hub.as_ref()) {
                // The hub's own glass: the rail or the deck's neighbours split off.
                super::hub_paint::backdrop(p, h, look, placed(&shape, main, anchor), main, alpha);
            } else {
                paint::capsule(p, look, main, alpha, rim);
            }
            if p.push_round_clip(main, (main.h / 2.0).min(28.0), 1.0) {
                if !same(&before, &shape) {
                    let out = (1.0 - fade * 2.6).max(0.0) * alpha;
                    if out > 0.0 {
                        content(p, &view, &before, main, anchor, out, None, &mut Vec::new());
                    }
                }
                let inn = if same(&before, &shape) { 1.0 } else { ((fade - 0.2) / 0.8).clamp(0.0, 1.0) } * alpha;
                content(p, &view, &shape, main, anchor, inn, hover, &mut hot);
                p.pop_layer();
            }
            if let (Some((b, s)), Some(k)) = (bubble, shape.secondary.or(before.secondary)) {
                paint::bubble(p, &view, k, b, alpha * s, &mut hot);
            }
        });
        let drop_hits: Vec<(Rect, Part)> = hot.iter().filter(|(_, p)| matches!(p, Part::Drop(_))).copied().collect();
        w.hot = hot;
        self.island.stats.frames += 1;
        let hwnd = w.hwnd;
        if let Err(e) = r {
            self.render_failed("island", &e);
            return;
        }
        self.record_paint(t0);
        if shape.form == Form::Drop {
            self.hub_drop_painted(&drop_hits);
        }
        let Some(w) = &mut self.island.win else { return };
        let moving = w.tw.running(now);
        // Expanded, some things move on their own: the music's bars, the
        // recording dot, a ringing alarm.
        let alive = shape.form == Form::Expanded
            && match shape.primary {
                Some(Kind::Media) => view.media.as_ref().is_some_and(|m| m.playing),
                Some(Kind::Recording | Kind::Alarm) => true,
                _ => false,
            };
        if moving || (alive && self.animations) {
            shell::invalidate(hwnd);
            return;
        }
        if shape.form == Form::Hidden {
            if w.shown {
                w.shown = false;
                unsafe {
                    let _ = ShowWindow(hwnd, SW_HIDE);
                }
            }
        } else if !w.fitted && w.drag.is_none() && !self.island.drop.near {
            if let Some((r, radius)) = w.region() {
                unsafe {
                    let rgn: HRGN = CreateRoundRectRgn(r.left, r.top, r.right, r.bottom, radius, radius);
                    // The window owns the region from here.
                    let _ = SetWindowRgn(hwnd, Some(rgn), true);
                }
                w.fitted = true;
            }
        }
    }

    // ---- input ---------------------------------------------------------

    pub fn island_message(&mut self, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        if self.island.win.as_ref().map(|w| w.hwnd) != Some(hwnd) {
            return None;
        }
        let scale = self.island.win.as_ref().map(|w| w.scale).unwrap_or(1.0);
        let pt = Point::new(x_of(lp) as f32 / scale, y_of(lp) as f32 / scale);
        match msg {
            WM_PAINT => self.paint_island(),
            WM_ERASEBKGND => return Some(LRESULT(1)),
            WM_MOUSEACTIVATE => return Some(LRESULT(MA_NOACTIVATE as isize)),
            WM_NCHITTEST => {
                // Around the capsule, clicks fall through to our own windows
                // below (the taskbar); the region does it for the rest.
                let w = self.island.win.as_ref()?;
                let mut p = POINT { x: x_of(lp), y: y_of(lp) };
                unsafe {
                    let _ = windows::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut p);
                }
                let at = Point::new(p.x as f32 / scale, p.y as f32 / scale);
                let over = w.drag.is_some() || w.part_at(at).is_some() || self.island.drop.near || self.island.model.dropping();
                return Some(LRESULT(if over { HTCLIENT as isize } else { HTTRANSPARENT as isize }));
            }
            WM_MOUSEMOVE => self.island_mouse_move(hwnd, pt),
            wex_win::util::WM_MOUSELEAVE => {
                let open = self.island.model.opened_by_person()
                    || self.island.model.card_open()
                    || (self.island.model.hub_open() && !self.island.hub.typing);
                if self.island.pointed {
                    unsafe {
                        SetTimer(Some(hwnd), TIMER_UNPOINT, 450, None);
                    }
                }
                if let Some(w) = &mut self.island.win {
                    w.tracking = false;
                    if w.hover.take().is_some() {
                        shell::invalidate(hwnd);
                    }
                }
                unsafe {
                    let _ = KillTimer(Some(hwnd), TIMER_HOVER);
                    if open {
                        let ms = if self.cfg.island.expand_on_hover { 700 } else { 2500 };
                        SetTimer(Some(hwnd), TIMER_COLLAPSE, ms, None);
                    }
                }
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                let Some(w) = &mut self.island.win else { return None };
                w.pressed = w.part_at(pt);
                let mut from = POINT::default();
                unsafe {
                    let _ = GetCursorPos(&mut from);
                    SetCapture(hwnd);
                }
                w.drag = Some(Drag { from, win0: w.win, moving: false });
            }
            WM_LBUTTONUP => {
                unsafe {
                    let _ = ReleaseCapture();
                }
                let Some(w) = &mut self.island.win else { return None };
                let drag = w.drag.take();
                let pressed = w.pressed.take();
                if drag.as_ref().is_some_and(|d| d.moving) {
                    self.island_drop();
                } else if let Some(part) = pressed.filter(|p| w.part_at(pt) == Some(*p)) {
                    self.island_click(part, Some(pt));
                }
            }
            WM_CAPTURECHANGED => {
                let Some(w) = &mut self.island.win else { return None };
                if w.drag.take().is_some_and(|d| d.moving) {
                    self.island_drop();
                }
            }
            WM_RBUTTONUP => self.island_menu(Some(pt)),
            WM_TIMER if super::hubdrop::is_timer(wp.0) => self.hub_drop_timer(wp.0),
            super::fileops::WM_WEX_FILEOP => {
                let done = unsafe { Box::from_raw(lp.0 as *mut super::fileops::FileOpDone) };
                self.hub_fileop_done(*done);
            }
            WM_MOUSEWHEEL if self.island.model.hub_open() => {
                // Over the hub, the wheel turns the pages.
                let delta = ((wp.0 >> 16) & 0xFFFF) as u16 as i16;
                self.hub_step(if delta > 0 { -1 } else { 1 });
            }
            WM_KEYDOWN | WM_SYSKEYDOWN if self.island.hub.typing => {
                self.hub_key(hwnd, windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY(wp.0 as u16));
            }
            WM_CHAR if self.island.hub.typing => {
                self.hub_char(hwnd, wp.0 as u16);
            }
            WM_ACTIVATE if (wp.0 & 0xFFFF) as u32 == WA_INACTIVE => self.hub_stop_typing(),
            WM_MOUSEWHEEL => {
                // The wheel over the island turns the volume.
                let delta = ((wp.0 >> 16) & 0xFFFF) as u16 as i16;
                self.volume_step(if delta > 0 { 0.02 } else { -0.02 });
                if let Some(v) = self.indicators.as_ref().and_then(|i| i.volume) {
                    self.show_osd(OsdKind::Volume { level: v.level, muted: v.muted });
                }
            }
            WM_TIMER => {
                match wp.0 {
                    TIMER_TICK => self.island_tick(),
                    TIMER_DEADLINE => {
                        unsafe {
                            let _ = KillTimer(Some(hwnd), TIMER_DEADLINE);
                        }
                        let now = mat::now();
                        if self.island.model.tick(now) {
                            // A notification that showed and went stays in the center.
                            if !self.island.model.has(Kind::Notification) {
                                self.island.note = None;
                            }
                            // The call to prayer still playing keeps its banner (and Silence).
                            if !self.island.model.has(Kind::Prayer) && !self.prayer_keep() {
                                self.island.prayer.banner = None;
                            }
                        }
                        self.island_morph(now);
                    }
                    TIMER_COLLAPSE => {
                        unsafe {
                            let _ = KillTimer(Some(hwnd), TIMER_COLLAPSE);
                        }
                        if self.island.model.hub_open() {
                            if !self.island.hub.typing {
                                self.hub_close();
                            }
                        } else if self.island.model.opened(mat::now()) != Some(Kind::Alarm) {
                            self.island.model.open(None);
                            self.island_morph(mat::now());
                        }
                    }
                    TIMER_UNPOINT => {
                        unsafe {
                            let _ = KillTimer(Some(hwnd), TIMER_UNPOINT);
                        }
                        if !self.island.model.card_open() {
                            self.island.pointed = false;
                            self.island_morph(mat::now());
                        }
                    }
                    TIMER_HOVER => {
                        unsafe {
                            let _ = KillTimer(Some(hwnd), TIMER_HOVER);
                        }
                        let now = mat::now();
                        if let Some(k) =
                            self.island.win.as_ref().and_then(|w| w.shape.primary).filter(|_| self.island.model.opened(now).is_none())
                        {
                            self.island.model.open(Some(k));
                            self.island_morph(now);
                        }
                    }
                    _ => return None,
                }
            }
            WM_DISPLAYCHANGE | WM_DPICHANGED => self.island_place(),
            _ => return None,
        }
        Some(LRESULT(0))
    }

    fn island_mouse_move(&mut self, hwnd: HWND, pt: Point) {
        let hover_open = self.cfg.island.expand_on_hover;
        // On a sliver: it grows into the glance under the pointer.
        let sliver = self.island.win.as_ref().is_some_and(|w| w.shape.form == Form::Pill && w.drag.is_none());
        unsafe {
            let _ = KillTimer(Some(hwnd), TIMER_UNPOINT);
        }
        if sliver && !self.island.pointed {
            self.island.pointed = true;
            self.island_morph(mat::now());
        }
        let Some(w) = &mut self.island.win else { return };
        if let Some(d) = &mut w.drag {
            let mut now = POINT::default();
            unsafe {
                let _ = GetCursorPos(&mut now);
            }
            let (dx, dy) = (now.x - d.from.x, now.y - d.from.y);
            if !d.moving && dx.abs().max(dy.abs()) as f32 > 6.0 * w.scale {
                d.moving = true;
                w.pressed = None;
                unsafe {
                    let _ = SetWindowRgn(hwnd, None, true);
                }
                w.fitted = false;
            }
            if d.moving {
                let r = PxRect::new(d.win0.left + dx, d.win0.top + dy, d.win0.right + dx, d.win0.bottom + dy);
                w.win = r;
                unsafe {
                    let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), r.left, r.top, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE);
                }
                return;
            }
        }
        let hover = w.part_at(pt);
        if w.hover != hover {
            w.hover = hover;
            shell::invalidate(hwnd);
        }
        if !w.tracking {
            w.tracking = true;
            let mut tme = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            unsafe {
                let _ = TrackMouseEvent(&mut tme);
                let _ = KillTimer(Some(hwnd), TIMER_COLLAPSE);
                if hover_open && matches!(w.shape.form, Form::Compact | Form::Split) {
                    SetTimer(Some(hwnd), TIMER_HOVER, 350, None);
                }
            }
        }
    }

    /// Dropped after a drag: it docks where it was let go.
    pub(super) fn island_drop(&mut self) {
        let Some((s, screen, _)) = self.island_screen() else { return };
        let Some(w) = &self.island.win else { return };
        let (main, _, _) = w.geometry(mat::now());
        let y = w.win.top as f32 / s + main.y + main.h / 2.0;
        let to = model::drop_placement(y, &screen);
        self.island.stats.drops += 1;
        log::info(&format!("island: dropped at y {y:.0}: {}", to.name()));
        if to != self.cfg.island.placement {
            self.island_set_placement(to);
        } else {
            self.island_place();
        }
    }

    pub fn island_set_placement(&mut self, to: Placement) {
        match wex_core::settings::find("island.placement") {
            Some(s) => {
                if !self.set_setting(s, Value::Str(to.name().into())) {
                    self.island_place();
                }
            }
            None => self.island_place(),
        }
    }

    /// A part was pressed (or invoked through UI Automation).
    pub fn island_click(&mut self, part: Part, _at: Option<Point>) {
        self.island.stats.clicks += 1;
        let now = mat::now();
        let ms = now_ms();
        let shape = self.island.win.as_ref().map(|w| w.shape).unwrap_or(Shape::HIDDEN);
        log::info(&format!("island: {part:?} on {:?} {:?}", shape.form, shape.primary));
        let media = |sh: &Shell, c: MediaCmd| {
            if let Some(m) = sh.quick.backends.as_ref().and_then(|b| b.media.as_ref()) {
                m.send(c);
            }
        };
        let timer_id = self.island.clocks.leading_timer(ms).map(|t| t.id);
        let mut clocks_changed = false;
        match part {
            Part::Body => match (shape.form, shape.primary) {
                (Form::Pill, _) | (Form::Hidden, _) => self.island_flyout(Fly::Quick(super::flyout::Page::Main)),
                (Form::Glance, _) if self.hub_on() => self.hub_open(),
                (Form::Glance, _) => self.island.model.open_card(true),
                (Form::Card, _) => {
                    self.island.model.open_card(false);
                    self.island.pointed = false;
                }
                (Form::Expanded, Some(Kind::Osd)) => self.island_flyout(Fly::Quick(super::flyout::Page::Sound)),
                (Form::Compact | Form::Split, Some(k)) => self.island.model.open(Some(k)),
                (Form::Expanded, Some(Kind::Notification)) => self.island_note_open(None),
                (Form::Expanded, Some(Kind::Alarm)) => {}
                (Form::Expanded, _) => {
                    self.island.model.open(None);
                    if self.island.model.opened(now).is_some() {
                        // A banner: let it go now.
                        if let Some(k) = shape.primary.filter(|k| k.lasts().is_some()) {
                            self.island.model.end(k);
                        }
                    }
                }
                _ => {}
            },
            Part::Bubble => self.island.model.open(shape.secondary),
            Part::Prev => media(self, MediaCmd::Prev),
            Part::Toggle => media(self, MediaCmd::TogglePlay),
            Part::Next => media(self, MediaCmd::Next),
            Part::TimerToggle => {
                if let Some(t) = timer_id.and_then(|id| self.island.clocks.timer_mut(id)) {
                    if t.running() {
                        t.pause(ms);
                    } else {
                        t.resume(ms);
                    }
                    clocks_changed = true;
                }
            }
            Part::TimerAdd => {
                if let Some(t) = timer_id.and_then(|id| self.island.clocks.timer_mut(id)) {
                    t.add(60, ms);
                    clocks_changed = true;
                }
            }
            Part::TimerStop => {
                if let Some(id) = timer_id {
                    self.island.clocks.remove_timer(id);
                    clocks_changed = true;
                }
            }
            Part::SwToggle => {
                self.island.clocks.stopwatch.toggle(ms);
                clocks_changed = true;
            }
            Part::SwLap => self.island.clocks.stopwatch.lap(ms),
            Part::SwReset => {
                self.island.clocks.stopwatch.reset();
                self.island.model.open(None);
                clocks_changed = true;
            }
            Part::AwakeMore => self.keep_awake_more(),
            Part::AwakeStop => self.keep_awake_for_off(),
            Part::FocusStop => {
                self.focus_timer.ends = None;
                self.focus_changed();
                self.island.model.open(None);
            }
            Part::Snooze => {
                if let Some(id) = self.island.ring.as_ref().and_then(|r| r.alarm) {
                    self.island.clocks.snooze(id, 9, ms);
                }
                self.island_dismiss();
            }
            Part::Dismiss => self.island_dismiss(),
            Part::NoteAction(i) => self.island_note_open(Some(i)),
            Part::NoteClose => {
                self.island.note = None;
                self.island.model.end(Kind::Notification);
            }
            Part::Cancel => {
                if let Some(op) = self.folders.iter().filter_map(|f| f.op.as_ref()).find(|op| op.shown()) {
                    op.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                }
            }
            Part::StopRecording => self.stop_recording(),
            Part::DownloadsToggle => {
                let paused = self.downloads.progress.as_ref().is_some_and(|p| p.paused && p.active == 0);
                self.downloads_pause_all(!paused);
            }
            Part::DownloadsOpen => self.open_downloads(None),
            Part::Weather => {
                self.island.model.open_card(false);
                self.open_weather_menu();
            }
            Part::Agenda => {
                self.island.model.open_card(false);
                self.open_center();
            }
            Part::Open(k) => self.island.model.open(Some(k)),
            Part::PrayerSilence => self.prayer_silence(),
            Part::PrayerDone => self.prayer_done(),
            Part::HubPage(_)
            | Part::HubPrev
            | Part::HubNext
            | Part::HubBody
            | Part::ShelfItem(_)
            | Part::ShelfAll
            | Part::ShelfClear
            | Part::Clip(_)
            | Part::ClipsOpen
            | Part::NoteEdit
            | Part::FocusToggle
            | Part::TimerFor(_)
            | Part::BtSettings => {
                self.hub_click(part, _at);
            }
            Part::Drop(_) => {}
        }
        if clocks_changed {
            self.island_save_clocks();
        }
        self.island_sync();
        self.island_morph(mat::now());
        if let Some(w) = &self.island.win {
            shell::invalidate(w.hwnd);
        }
    }

    /// Open a flyout out of the island (or close it if it is open).
    pub fn island_flyout(&mut self, what: Fly) {
        let open = match what {
            Fly::Quick(_) => self.flyout.is_some(),
            Fly::Center => self.center_is_open(),
        };
        if open {
            self.close_flyout();
            self.close_center();
            return;
        }
        let Some(w) = &self.island.win else { return };
        let (main, bubble) = model::frame(&w.shape, w.dock);
        let r = bubble.map(|b| main.union(b)).unwrap_or(main);
        let s = w.scale;
        let px = PxRect::new(
            w.win.left + (r.x * s).round() as i32,
            w.win.top + (r.y * s).round() as i32,
            w.win.left + (r.right() * s).round() as i32,
            w.win.top + (r.bottom() * s).round() as i32,
        );
        log::info(&format!("island: {what:?} out of the island at {px:?}"));
        self.island.model.open(None);
        self.island_morph(mat::now());
        self.from_island = Some(px);
        match what {
            Fly::Quick(page) => self.open_quick_settings(None, page),
            Fly::Center => self.open_center(),
        }
        self.from_island = None;
    }

    fn island_dismiss(&mut self) {
        self.island.ring = None;
        self.island.beeps = 0;
        self.island.model.end(Kind::Alarm);
    }

    /// Open the notification's app (or press its button `button`).
    fn island_note_open(&mut self, button: Option<usize>) {
        let Some(n) = self.island.note.take() else { return };
        self.island.model.end(Kind::Notification);
        let b =
            button.and_then(|i| n.toast.actions.iter().filter(|a| a.input.is_none()).nth(i)).map(|a| (a.arguments.clone(), a.activation));
        log::info(&format!("island: notification {} opened{}", n.id, b.as_ref().map(|b| format!(" with {}", b.0)).unwrap_or_default()));
        super::notify::activate_async(n.clone(), b, Vec::new());
        self.after_toast_opened(&n);
    }

    // ---- menu ----------------------------------------------------------

    pub fn island_menu(&mut self, at: Option<Point>) {
        let Some(w) = &self.island.win else { return };
        let (scale, win) = (w.scale, w.win);
        let pt = at
            .map(|p| (win.left + (p.x * scale) as i32, win.top + (p.y * scale) as i32))
            .unwrap_or(((win.left + win.right) / 2, win.top + (40.0 * scale) as i32));
        let sw = &self.island.clocks.stopwatch;
        let timers = TIMER_MINUTES
            .iter()
            .enumerate()
            .map(|(i, m)| {
                MenuItem::action(
                    M_TIMER + i as u32,
                    if *m >= 60 { tr_fmt("{n} hour", &[("n", &(m / 60))]) } else { tr_fmt("{n} minutes", &[("n", m)]) },
                )
            })
            .collect();
        let places = PLACES
            .iter()
            .enumerate()
            .map(|(i, (p, label))| MenuItem::action(M_PLACE + i as u32, tr(label)).checked(self.cfg.island.placement == *p))
            .collect();
        let mut items = vec![
            MenuItem::action(M_QUICK, tr("Quick settings")),
            MenuItem::action(M_CENTER, tr("Notifications and calendar")),
            MenuItem::Separator,
            MenuItem::submenu(tr("Timer"), timers),
            MenuItem::action(M_STOPWATCH, if sw.running() { tr("Stop the stopwatch") } else { tr("Start the stopwatch") }),
            MenuItem::action(M_FOCUS, if self.focus_timer.running() { tr("End focus") } else { tr("Focus for 25 minutes") }),
            self.awake_menu(),
            MenuItem::Separator,
            MenuItem::submenu(tr("Position"), places),
            MenuItem::action(M_SETTINGS, tr("Island settings")),
        ];
        if self.hub_on() {
            items.insert(0, MenuItem::action(M_HUB, tr("Open pages")));
        }
        self.show_menu(Purpose::Island, items, pt, AnchorKind::AtPoint);
    }

    pub fn island_menu_command(&mut self, id: u32) {
        if self.awake_menu_command(id) {
            return;
        }
        let ms = now_ms();
        match id {
            M_STOPWATCH => {
                self.island.clocks.stopwatch.toggle(ms);
                self.island_save_clocks();
            }
            M_FOCUS => {
                self.focus_timer.toggle();
                log::info(&format!("focus timer: {}", if self.focus_timer.running() { "started" } else { "stopped" }));
                self.focus_changed();
            }
            M_QUICK => self.island_flyout(Fly::Quick(super::flyout::Page::Main)),
            M_CENTER => self.island_flyout(Fly::Center),
            M_HUB => self.hub_open(),
            M_SETTINGS => {
                self.open_settings(Some(wex_core::settings::PageId::Island));
            }
            n if (M_TIMER..M_TIMER + TIMER_MINUTES.len() as u32).contains(&n) => {
                let minutes = TIMER_MINUTES[(n - M_TIMER) as usize];
                self.island_start_timer(minutes * 60, "");
            }
            n if (M_PLACE..M_PLACE + PLACES.len() as u32).contains(&n) => {
                self.island_set_placement(PLACES[(n - M_PLACE) as usize].0);
            }
            _ => {}
        }
        self.island_sync();
    }

    /// Start a countdown (the menu, the palette's "timer 10m").
    pub fn island_start_timer(&mut self, secs: u32, label: &str) {
        let id = self.island.clocks.add_timer(secs, label, now_ms());
        log::info(&format!("island: timer {id} for {secs} s"));
        self.island_save_clocks();
        self.island_sync();
    }

    // ---- accessibility -------------------------------------------------

    pub fn island_a11y(&mut self) -> Option<wex_core::a11y::Tree> {
        use wex_core::a11y::{id, Node, Role, Tree};
        let view = self.island_view();
        let w = self.island.win.as_ref()?;
        let origin = window::window_rect(w.hwnd);
        let name = match (w.shape.primary, w.shape.form) {
            (Some(k), _) => view.describe(k),
            (None, Form::Hub) => {
                let page = self.hub_page().map(|p| p.name()).unwrap_or_default();
                tr_fmt("Island pages, {page}", &[("page", &page)])
            }
            (None, Form::Glance | Form::Card) => {
                let g = &view.glance;
                let mut s = g.time.clone();
                if let Some((_, deg, word, _)) = &g.weather {
                    s = format!("{s}, {deg} {word}");
                }
                match &g.next {
                    Some((what, when)) => format!("{s}, {} {when}: {what}", tr("Next")),
                    None => format!("{s}, {}", g.date),
                }
            }
            (None, _) => tr("Island").into(),
        };
        let mut t = Tree::new(Role::Pane, &name, origin);
        for (r, part) in &w.hot {
            let label = match part {
                Part::Body => name.clone(),
                Part::Bubble => w.shape.secondary.map(|k| view.describe(k)).unwrap_or_default(),
                Part::NoteAction(i) => self
                    .island
                    .note
                    .as_ref()
                    .and_then(|n| n.toast.actions.iter().filter(|a| a.input.is_none()).nth(*i))
                    .map(|a| a.content.clone())
                    .unwrap_or_else(|| part.name()),
                p => p.name(),
            };
            t.add(0, Node::item(id(1, part.code()), Role::Button, label, super::a11y::to_px(origin, w.scale, *r)));
        }
        Some(t)
    }

    pub fn island_a11y_act(&mut self, node: u32, action: wex_core::a11y::Action) {
        if !matches!(action, wex_core::a11y::Action::Invoke) {
            return;
        }
        let (_, code) = wex_core::a11y::split_id(node);
        let part = self.island.win.as_ref().and_then(|w| w.hot.iter().find(|(_, p)| p.code() == code).map(|(_, p)| *p));
        if let Some(p) = part {
            self.island_click(p, None);
        }
    }

    /// What it shows now (self-test): its form and main activity, and the window rect.
    pub fn island_now(&self) -> Option<(Shape, PxRect, Vec<Part>)> {
        let w = self.island.win.as_ref()?;
        Some((w.shape, w.win, w.hot.iter().map(|h| h.1).collect()))
    }

    /// Whether the capsule has stopped moving.
    pub fn island_still(&self) -> bool {
        self.island.win.as_ref().is_none_or(|w| !w.tw.running(mat::now()))
    }
}

/// The content of `shape` over the capsule now at `cur`: laid out at the
/// shape's own size, centred on the capsule and held to its docked edge.
#[allow(clippy::too_many_arguments)]
fn content(
    p: &mut wex_win::gfx::Painter,
    v: &View,
    shape: &Shape,
    cur: Rect,
    anchor: Anchor,
    alpha: f32,
    hover: Option<Part>,
    hot: &mut Vec<(Rect, Part)>,
) {
    let r = placed(shape, cur, anchor);
    let Some(k) = shape.primary else {
        match shape.form {
            Form::Pill => {
                paint::pill(p, cur, alpha);
                hot.push((cur, Part::Body));
            }
            Form::Glance => paint::glance(p, v, r, alpha, hover, hot),
            Form::Card => paint::card(p, v, r, alpha, hover, hot),
            Form::Hub => {
                if let Some(h) = &v.hub {
                    super::hub_paint::hub(p, v, h, r, alpha, hover, hot);
                }
            }
            Form::Drop => {
                if let Some(d) = &v.drop {
                    super::hub_paint::drops(p, v, d, r, alpha, hot);
                }
            }
            _ => {}
        }
        return;
    };
    match shape.form {
        Form::Expanded => paint::expanded(p, v, k, r, alpha, hover, hot),
        Form::Strip => paint::strip(p, v, shape, r, alpha, hover, hot),
        _ => paint::compact(p, v, k, r, alpha, hot),
    }
}

/// `shape` at its own size over the capsule now at `cur`: centred on it
/// and held to its docked edge.
fn placed(shape: &Shape, cur: Rect, anchor: Anchor) -> Rect {
    let x = cur.x + (cur.w - shape.w) / 2.0;
    let y = match anchor {
        Anchor::Top => cur.y,
        Anchor::Bottom => cur.bottom() - shape.h,
    };
    Rect::new(x, y, shape.w, shape.h)
}
