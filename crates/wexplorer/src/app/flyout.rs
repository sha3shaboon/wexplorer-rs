//! Quick settings: the flyout that Win+A and the network, volume and
//! battery indicators open. Toggle tiles (Wi-Fi, Bluetooth, airplane mode,
//! night light, dark mode, focus, energy saver, project, accessibility),
//! brightness and volume sliders, the media session that is playing, and
//! pages for Wi-Fi networks, sound outputs and display projection.
//!
//! Replaces the quick settings of `ShellExperienceHost.exe`, which does not
//! run without explorer.exe.

use std::time::Instant;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTONEAREST};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VIRTUAL_KEY, VK_DOWN, VK_END,
    VK_ESCAPE, VK_HOME, VK_LEFT, VK_RIGHT, VK_SHIFT, VK_SPACE, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::config::{Edge, Theme};
use wex_core::geom::PxRect;
use wex_core::i18n::{tr, tr_fmt};
use wex_core::quick::{self, QuickLayout, QuickMetrics, TileKind, TileState};
use wex_core::wifi::Security;
use wex_core::{Color, Point, Rect};
use wex_win::audio::{Output, VolumeState};
use wex_win::backdrop;
use wex_win::gfx::{Align, Painter, Surface, TextStyle, Weight};
use wex_win::textbox::{TextBox, TextInput};
use wex_win::util::{loword, x_of, y_of, WM_MOUSELEAVE};
use wex_win::window::{self, CreateSpec};

use super::bluetooth::BtSnapshot;
use super::indicators::{battery_glyph, BatteryState};
use super::launch::Origin;
use super::log;
use super::mat;
use super::media::{MediaCmd, MediaSnapshot};
use super::motion::OpenMotion;
use super::shell::{self, Shell, CLASS_FLYOUT, TIMER_CARET};
use super::sysset::{self, Topology};
use super::wlan::WlanSnapshot;
use wex_core::a11y::id;
use wex_core::design::Tokens;
use wex_core::motion::{dur, stagger_in, Easing, Tween, Tweens};
use wex_core::quick::SliderRow;
use wex_core::symbols;

const STEP: f32 = 0.02;
const HEADER_H: f32 = 56.0;
const FOOTER_H: f32 = 48.0;
const ROW_H: f32 = 56.0;
const PAGE_MIN_H: f32 = 420.0;

/// Tween keys (hover lifts use the parts' UI Automation ids).
const ON: u32 = 9;
const ENTER: u32 = 10;
const ENTER_HEAD: u32 = 11 << 24;
const ENTER_SLIDERS: u32 = (11 << 24) + 1;
const ENTER_MEDIA: u32 = (11 << 24) + 2;
const ENTER_FOOTER: u32 = (11 << 24) + 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Main,
    Wifi,
    Sound,
    Project,
    Bluetooth,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Drag {
    Volume,
    Brightness,
}

/// What is under the mouse.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    Tile(usize),
    TileChevron(usize),
    VolumeIcon,
    VolumeTrack,
    VolumeChevron,
    BrightnessTrack,
    Settings,
    Battery,
    MediaPrev,
    MediaToggle,
    MediaNext,
    Back,
    Switch,
    Row(usize),
    RowButton(usize),
    /// The second button of an open row (a Bluetooth device's Remove).
    RowButton2(usize),
    Password,
    More,
    Edit,
    Cast,
    Power,
}

/// Settings read from the registry, re-read on open and after a change.
#[derive(Debug, Clone, Copy, Default)]
struct SysState {
    dark: Option<bool>,
    night: Option<bool>,
    saver: bool,
    topology: Option<Topology>,
}

pub struct Flyout {
    pub hwnd: HWND,
    /// How it opened (and so how it closes).
    motion: OpenMotion,
    surface: Surface,
    pub page: Page,
    drag: Option<Drag>,
    hover: Option<Part>,
    tracking: bool,
    scroll: f32,
    /// The Wi-Fi network whose row is open, by SSID bytes.
    expanded: Option<Vec<u8>>,
    password: Option<TextBox>,
    caret_on: bool,
    outputs: Vec<Output>,
    sys: SysState,
    /// Where the flyout hangs from: its right edge, and the edge it grows from (screen px).
    right: i32,
    edge_y: i32,
    work: PxRect,
    dpi: u32,
    height: f32,
    tweens: Tweens,
    shown_hover: Option<Part>,
    /// The tiles' states as last drawn (a change animates).
    tiles_on: Vec<bool>,
    playing: Option<bool>,
}

/// Everything a paint shows, gathered before the flyout is borrowed.
pub(super) struct View {
    pub(super) tiles: Vec<TileState>,
    volume: Option<VolumeState>,
    brightness: Option<f32>,
    media: Option<MediaSnapshot>,
    media_app: String,
    battery: Option<BatteryState>,
    wlan: WlanSnapshot,
    wifi_on: Option<bool>,
    bt: BtSnapshot,
    bt_on: Option<bool>,
    glyph_font: String,
}

struct MainLayout {
    q: QuickLayout,
}

fn main_layout(v: &View) -> MainLayout {
    let kinds: Vec<TileKind> = v.tiles.iter().map(|t| t.kind).collect();
    MainLayout { q: quick::quick_layout(&kinds, true, true, v.brightness.is_some(), v.media.is_some(), &QuickMetrics::default()) }
}

/// Previous, play/pause and next along the media card's bottom.
/// Previous, play and next on the media card; left to right even on a
/// surface mirrored for a right-to-left language.
fn media_buttons(card: Rect, mirrored: bool) -> [Rect; 3] {
    let y = card.bottom() - 14.0 - 44.0;
    let cx = card.x + card.w / 2.0;
    wex_core::i18n::transport_order(
        [
            Rect::new(cx - 32.0 - 20.0 - 44.0, y, 44.0, 44.0),
            Rect::new(cx - 32.0, y, 64.0, 44.0),
            Rect::new(cx + 32.0 + 20.0, y, 44.0, 44.0),
        ],
        mirrored,
    )
}

fn battery_rect(q: &QuickLayout) -> Rect {
    q.battery
}

/// A slider: a soft pill filled with the accent up to the level, the
/// symbol riding inside at the start.
fn slider(p: &mut Painter, row: SliderRow, level: f32, active: bool, icon: char, t: &Tokens, lift: f32) {
    let m = &t.m;
    let tr = row.track;
    let radius = tr.h / 2.0;
    p.fill_round(tr, radius, t.control);
    if lift > 0.0 {
        p.fill_round(tr, radius, t.subtle_hover.with_alpha(t.subtle_hover.a * lift.min(1.0)));
    }
    let tx = row.thumb_x(level).clamp(tr.x, tr.right());
    let fill = if active { t.accent } else { m.on_surface_variant.with_alpha(0.45) };
    let done = Rect::new(tr.x, tr.y, (tx - tr.x).max(tr.h).min(tr.w), tr.h);
    p.fill_round(done, radius, fill);
    // The knob: a small round mark at the end of the fill.
    let knob = (tr.h * 0.36).round();
    p.fill_circle(
        done.right() - tr.h / 2.0,
        tr.y + tr.h / 2.0,
        knob / 2.0 + 1.0 * lift.min(1.0),
        t.text_on_accent.with_alpha(if active { 0.9 } else { 0.6 }),
    );
    let over = done.w >= row.icon.right() - tr.x;
    p.text(&icon.to_string(), row.icon, &mat::sym(19.0), if over && active { t.text_on_accent } else { m.on_surface_variant });
}

/// A row of a list page, with the parts an open row adds.
struct RowGeom {
    index: usize,
    rect: Rect,
    password: Option<Rect>,
    button: Option<Rect>,
    /// Left of `button`: an open row's second action.
    button2: Option<Rect>,
}

fn list_rows(heights: &[(bool, bool)], width: f32, scroll: f32, bottom: f32) -> Vec<RowGeom> {
    let mut y = HEADER_H - scroll;
    let mut out = Vec::new();
    for (i, &(open, pw)) in heights.iter().enumerate() {
        let mut h = ROW_H;
        let password = (open && pw).then(|| {
            let r = Rect::new(52.0, y + h - 4.0, width - 52.0 - 16.0, 34.0);
            h += 40.0;
            r
        });
        let button = open.then(|| {
            let r = Rect::new(width - 16.0 - 112.0, y + h - 2.0, 112.0, 32.0);
            h += 40.0;
            r
        });
        let button2 = button.map(|b| Rect::new(b.x - 8.0 - b.w, b.y, b.w, b.h));
        let rect = Rect::new(0.0, y, width, h);
        if rect.bottom() > HEADER_H && rect.y < bottom {
            out.push(RowGeom { index: i, rect, password, button, button2 });
        }
        y += h;
    }
    out
}

/// Black or white, whichever reads on `bg`.
pub fn on_color(bg: Color) -> Color {
    let black = Color::rgba(0.0, 0.0, 0.0, 0.92);
    if bg.contrast(black) >= bg.contrast(Color::WHITE) {
        black
    } else {
        Color::WHITE
    }
}

fn glyph(code: u32) -> String {
    char::from_u32(code).unwrap_or('?').to_string()
}

fn draw_switch(p: &mut Painter, r: Rect, on: bool, enabled: bool, theme: &Theme) {
    let r = Rect::new(r.right() - 40.0, r.y + (r.h - 20.0) / 2.0, 40.0, 20.0);
    wex_win::calm::switch(p, r, on, wex_win::calm::State::default().off(!enabled), &theme.tokens);
}

fn security_text(sec: Security, connected: bool, saved: bool) -> String {
    let s = match sec {
        Security::Open => tr("Open"),
        Security::Unsupported => tr("Not supported here"),
        _ => tr("Secured"),
    };
    if connected {
        tr_fmt("Connected, {security}", &[("security", &s.to_lowercase())])
    } else if saved {
        tr_fmt("{security}, saved", &[("security", &s)])
    } else {
        s.to_owned()
    }
}

fn focus_file() -> std::path::PathBuf {
    super::paths::state_dir().join("focus")
}

/// "Do not disturb": no notification pop-ups (kept between sessions).
pub fn load_focus() -> bool {
    focus_file().exists()
}

impl Flyout {
    /// Frames drawn since it opened.
    pub fn frames_since_shown(&self) -> u32 {
        self.surface.frames_since_shown()
    }
}

impl Shell {
    pub fn flyout_is_open(&self) -> bool {
        self.flyout.is_some()
    }

    pub fn quick_settings_page(&self) -> Option<Page> {
        self.flyout.as_ref().map(|f| f.page)
    }

    /// Win+A: open quick settings at the right end of the taskbar, or close it.
    pub fn toggle_quick_settings(&mut self) {
        if self.close_flyout() {
            return;
        }
        self.open_quick_settings(None, Page::Main);
    }

    /// Open quick settings at `page`, its right edge at `anchor`'s (or at
    /// the taskbar's end).
    pub fn open_quick_settings(&mut self, anchor: Option<PxRect>, page: Page) {
        let t0 = Instant::now();
        self.close_menu();
        self.close_flyout();
        self.hide_start();
        self.close_center();
        let notify = self.controller;
        let media = self.cfg.quick.media;
        let backends = self.quick.ensure_backends(notify, media);
        backends.radios.refresh();
        backends.wlan.refresh();
        backends.brightness.refresh();
        if let Some(m) = &backends.media {
            m.refresh();
        }
        let tb = self.taskbar.rect;
        let island = self.from_island.take();
        let anchor = anchor.or(island).unwrap_or(PxRect::new(tb.right - 1, tb.top, tb.right, tb.bottom));
        let center = ((anchor.left + anchor.right) / 2, (tb.top + tb.bottom) / 2);
        let Some(mon) = window::monitor_info(unsafe { MonitorFromPoint(POINT { x: center.0, y: center.1 }, MONITOR_DEFAULTTONEAREST) })
        else {
            return;
        };
        let s = wex_win::gfx::ui_scale(mon.dpi);
        let gap = (12.0 * s) as i32;
        let w = (QuickMetrics::default().width * s).ceil() as i32;
        // It hangs from its right edge and grows away from `edge_y`.
        let (right, edge_y) = match self.taskbar.edge {
            Edge::Bottom => ((anchor.right + (4.0 * s) as i32).min(mon.bounds.right - gap), tb.top - gap),
            Edge::Top => ((anchor.right + (4.0 * s) as i32).min(mon.bounds.right - gap), tb.bottom + gap),
            // Beside a side taskbar, growing up from the bottom of the screen.
            Edge::Left => (tb.right + gap + w, mon.work.bottom - gap),
            Edge::Right => (tb.left - gap, mon.work.bottom - gap),
        };
        // Out of the island: centred under it (or over it, at the bottom).
        let (right, edge_y) = match island {
            Some(r) => {
                let right = ((r.left + r.right) / 2 + w / 2).clamp(mon.work.left + w + gap, mon.work.right - gap);
                let below = (r.top + r.bottom) / 2 < (mon.work.top + mon.work.bottom) / 2;
                (right, if below { r.bottom + gap } else { r.top - gap })
            }
            None => (right, edge_y),
        };
        let rect = PxRect::new(right - w, edge_y - 10, right, edge_y);
        let hwnd = match window::create_window(&CreateSpec {
            class: CLASS_FLYOUT,
            title: tr("Quick settings"),
            style: WS_POPUP,
            ex_style: WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP,
            rect,
            owner: None,
        }) {
            Ok(h) => h,
            Err(e) => {
                log::error(&format!("quick settings window: {e}"));
                return;
            }
        };
        let surface = match Surface::new(&self.gfx, hwnd, w as u32, 10, mon.dpi) {
            Ok(mut s) => {
                s.set_label("quick_settings");
                s
            }
            Err(e) => {
                log::error(&format!("quick settings surface: {e}"));
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                return;
            }
        };
        backdrop::round_corners(hwnd, false);
        backdrop::apply(hwnd, self.cfg.taskbar.backdrop, self.cfg.theme.menu_background, self.cfg.theme.tokens.dark);
        self.flyout = Some(Flyout {
            hwnd,
            surface,
            page: Page::Main,
            drag: None,
            hover: None,
            tracking: false,
            scroll: 0.0,
            expanded: None,
            password: None,
            caret_on: false,
            outputs: Vec::new(),
            sys: SysState::default(),
            right,
            edge_y,
            work: mon.work,
            dpi: mon.dpi,
            height: 0.0,
            tweens: Tweens::default(),
            shown_hover: None,
            tiles_on: Vec::new(),
            playing: None,
            motion: OpenMotion::Rise { x: 1.0 },
        });
        if self.animations {
            // The header fades in, the tiles pop in one after another, the
            // sliders fill up, the media card and the footer rise.
            let now = mat::now();
            let n = self.quick_tiles().len();
            if let Some(f) = &mut self.flyout {
                let tw = &mut f.tweens;
                tw.set(ENTER_HEAD, Tween::new(now, 0.0, 1.0, dur::CONTENT, Easing::EmphasizedDecelerate));
                for i in 0..n {
                    tw.set(id(ENTER, i), Tween::new(now, 0.0, 1.0, dur::CONTENT, Easing::SPRING).after(stagger_in(i)));
                }
                tw.set(ENTER_SLIDERS, Tween::new(now, 0.0, 1.0, dur::CONTENT, Easing::EmphasizedDecelerate).after(0.06));
                tw.set(ENTER_MEDIA, Tween::new(now, 0.0, 1.0, dur::CONTENT, Easing::EmphasizedDecelerate).after(0.09));
                tw.set(ENTER_FOOTER, Tween::new(now, 0.0, 1.0, dur::CONTENT, Easing::EmphasizedDecelerate).after(dur::STAGGER_MAX));
            }
        }
        self.refresh_sys_state();
        self.quick_page(page);
        if let (Some(f), Some(r)) = (&mut self.flyout, island) {
            let at = window::window_rect(f.hwnd);
            let (x, y) = ((r.left - at.left) as f32, (r.top - at.top) as f32);
            f.motion = OpenMotion::Morph { x, y, w: r.width() as f32, h: r.height() as f32 };
        }
        self.retire_overlapping(window::window_rect(hwnd));
        if let Some(f) = &self.flyout {
            self.motion().open(&f.surface, f.motion);
        }
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
            let _ = SetFocus(Some(hwnd));
        }
        log::info(&format!("quick settings open in {:.1} ms", t0.elapsed().as_secs_f64() * 1000.0));
        wex_win::gfx::record_latency(wex_core::perf::lat::QUICK_OPEN, t0.elapsed().as_secs_f64() * 1000.0);
    }

    fn refresh_sys_state(&mut self) {
        let sys = SysState {
            dark: sysset::dark_mode(),
            night: sysset::night_light(),
            saver: sysset::energy_saver().0,
            topology: sysset::topology(),
        };
        if let Some(f) = &mut self.flyout {
            f.sys = sys;
        }
    }

    pub fn close_flyout(&mut self) -> bool {
        if self.flyout.as_ref().is_some_and(|f| f.page == Page::Bluetooth) {
            if let Some(b) = &self.quick.backends {
                b.bluetooth.page(false);
            }
        }
        match self.flyout.take() {
            Some(f) => {
                unsafe {
                    let _ = KillTimer(Some(f.hwnd), TIMER_CARET);
                }
                self.retire(f.hwnd, f.surface, f.motion);
                true
            }
            None => false,
        }
    }

    /// Something the flyout shows changed: fit it to its content and redraw.
    pub fn refresh_flyout(&mut self) {
        if self.flyout.is_none() {
            return;
        }
        let view = self.quick_view();
        let Some(f) = &mut self.flyout else { return };
        let main_h = main_layout(&view).q.height;
        let h = match f.page {
            Page::Main => main_h,
            _ => main_h.max(PAGE_MIN_H),
        };
        if (h - f.height).abs() > 0.5 {
            f.height = h;
            let s = wex_win::gfx::ui_scale(f.dpi);
            let (w, hp) = ((QuickMetrics::default().width * s).ceil() as i32, (h * s).ceil() as i32);
            let hp = hp.min(f.work.bottom - f.work.top - (24.0 * s) as i32);
            let y = if f.edge_y > (f.work.top + f.work.bottom) / 2 { f.edge_y - hp } else { f.edge_y };
            let y = y.max(f.work.top);
            unsafe {
                let _ = SetWindowPos(f.hwnd, None, f.right - w, y, w, hp, SWP_NOZORDER | SWP_NOACTIVATE);
            }
            if let Err(e) = f.surface.resize(w as u32, hp as u32, f.dpi) {
                log::error(&format!("quick settings resize: {e}"));
            }
        }
        shell::invalidate(f.hwnd);
    }

    pub fn quick_page(&mut self, page: Page) {
        // Without a working way to switch outputs, the list is not offered.
        let outputs = if page == Page::Sound && !self.guards.hidden(wex_core::guard::Guard::AudioOutput) {
            wex_win::audio::outputs()
        } else {
            Vec::new()
        };
        let was = self.flyout.as_ref().map(|f| f.page);
        if let Some(b) = &self.quick.backends {
            match page {
                Page::Wifi => b.wlan.scan(),
                Page::Bluetooth => b.bluetooth.page(true),
                Page::Project => b.bluetooth.find_displays(),
                _ => {}
            }
            if was == Some(Page::Bluetooth) && page != Page::Bluetooth {
                b.bluetooth.page(false);
            }
        }
        if let Some(f) = &mut self.flyout {
            f.page = page;
            f.scroll = 0.0;
            f.expanded = None;
            f.password = None;
            f.hover = None;
            f.outputs = outputs;
            unsafe {
                let _ = KillTimer(Some(f.hwnd), TIMER_CARET);
            }
        }
        self.refresh_sys_state();
        self.refresh_flyout();
    }

    /// The configured tiles, less those whose undocumented piece failed its
    /// check (M26): they hide rather than show a switch that does nothing.
    pub(super) fn quick_tiles(&self) -> Vec<TileKind> {
        use wex_core::guard::Guard;
        quick::tiles_from_config(&self.cfg.quick.tiles)
            .into_iter()
            .filter(|k| match k {
                TileKind::Airplane => !self.guards.hidden(Guard::Airplane),
                TileKind::NightLight => !self.guards.hidden(Guard::NightLight),
                _ => true,
            })
            .collect()
    }

    pub(super) fn quick_view(&self) -> View {
        let b = self.quick.backends.as_ref();
        let radios = b.map(|b| b.radios.snapshot()).unwrap_or_default();
        let wlan = b.map(|b| b.wlan.snapshot()).unwrap_or_default();
        let brightness = b.and_then(|b| b.brightness.snapshot().level);
        let media = b.and_then(|b| b.media.as_ref()).and_then(|m| m.snapshot());
        let sys = self.flyout.as_ref().map(|f| f.sys).unwrap_or_default();
        let connected = wlan.networks.iter().find(|n| n.connected).map(|n| n.name.clone());
        let bt = b.map(|b| b.bluetooth.snapshot()).unwrap_or_default();
        let tiles = self
            .quick_tiles()
            .into_iter()
            .map(|kind| {
                let (on, available, detail) = match kind {
                    TileKind::Wifi => (
                        radios.wifi == Some(true),
                        radios.wifi.is_some() || wlan.adapter,
                        if radios.wifi == Some(true) { connected.clone() } else { None },
                    ),
                    TileKind::Bluetooth => (
                        radios.bluetooth == Some(true),
                        radios.bluetooth.is_some(),
                        bt.devices.iter().find(|d| d.connected && radios.bluetooth == Some(true)).map(|d| d.name.clone()),
                    ),
                    TileKind::Airplane => (radios.airplane == Some(true), radios.airplane.is_some(), None),
                    TileKind::NightLight => (sys.night == Some(true), true, None),
                    TileKind::DarkMode => (sys.dark == Some(true), sys.dark.is_some(), None),
                    TileKind::Focus => (self.quick.focus, true, None),
                    TileKind::EnergySaver => (sys.saver, true, None),
                    TileKind::Project | TileKind::Accessibility => (false, true, None),
                    TileKind::Surface => (self.cfg.surface.active, true, None),
                    TileKind::Awake => {
                        let left = self.awake_view().and_then(|v| v.0);
                        (self.awake_on(), true, left.map(|_| self.awake.label(super::startmenu::unix_now())))
                    }
                };
                TileState { kind, on, available, detail }
            })
            .collect();
        let ind = self.indicators.as_ref();
        let media_app = media.as_ref().map(|m| super::notify::app_display_name(&m.app, &self.catalog.apps)).unwrap_or_default();
        View {
            media_app,
            tiles,
            volume: ind.and_then(|i| i.volume),
            brightness,
            media,
            battery: ind.and_then(|i| i.battery),
            wlan,
            wifi_on: radios.wifi,
            bt,
            bt_on: radios.bluetooth,
            glyph_font: ind.map(|i| i.glyph_font.clone()).unwrap_or_else(|| "Segoe MDL2 Assets".into()),
        }
    }

    fn paint_flyout(&mut self) {
        let view = self.quick_view();
        let theme = self.cfg.theme.clone();
        let animations = self.animations;
        let today = format!(
            "{} \u{00B7} {}",
            mat::date_as(&mat::weekday_date_picture(true)),
            super::taskbar::time_text(windows::Win32::Globalization::TIME_NOSECONDS)
        );
        let Some(f) = &mut self.flyout else { return };
        shell::validate_paint(f.hwnd);
        // Hover lifts, tiles turning on and off, play and pause: springs.
        let now = mat::now();
        let (secs, ease, out) = mat::hover_motion(animations);
        if f.shown_hover != f.hover {
            if let Some(h) = f.shown_hover {
                f.tweens.toward(part_node(h), now, 1.0, 0.0, secs, out);
            }
            if let Some(h) = f.hover {
                f.tweens.toward(part_node(h), now, 0.0, 1.0, secs, ease);
            }
            f.shown_hover = f.hover;
        }
        for (i, t) in view.tiles.iter().enumerate() {
            let v = if t.on { 1.0 } else { 0.0 };
            match f.tiles_on.get(i).copied() {
                Some(was) if was != t.on => f.tweens.toward(id(ON, i), now, 1.0 - v, v, secs * 1.4, ease),
                Some(_) => {}
                None => f.tweens.set(id(ON, i), Tween::still(v)),
            }
        }
        f.tiles_on = view.tiles.iter().map(|t| t.on).collect();
        if let Some(md) = &view.media {
            let v = if md.playing { 1.0 } else { 0.0 };
            match f.playing {
                Some(was) if was != md.playing => f.tweens.toward(id(ON, 999), now, 1.0 - v, v, secs * 1.4, ease),
                Some(_) => {}
                None => f.tweens.set(id(ON, 999), Tween::still(v)),
            }
            f.playing = Some(md.playing);
        }
        let (w, h) = f.surface.size_dip();
        let page = f.page;
        let hover = f.hover;
        let scroll = f.scroll;
        let expanded = f.expanded.clone();
        let caret_on = f.caret_on;
        let outputs = f.outputs.clone();
        let topology = f.sys.topology;
        let password = &mut f.password;
        let tweens = &f.tweens;
        let get = |k: u32, d: f32| tweens.get(k, now, d);
        let lift = |part: Part| get(part_node(part), if hover == Some(part) { 1.0 } else { 0.0 }).clamp(0.0, 1.3);
        let t = &theme.tokens;
        let m = &t.m;
        let family = theme.font_family.as_str();
        let fs = theme.font_size;
        let s = |c: char| c.to_string();
        let playing = view.media.as_ref().is_some_and(|md| md.playing) && page == Page::Main;
        let r = f.surface.draw(|p| {
            // Tonal over glass, big rounded corners.
            let bounds = Rect::new(0.0, 0.0, w, h);
            let big = wex_core::design::shape::SURFACE;
            let tint = if p.backdrop(bounds, big) { t.flyout } else { t.solid(t.flyout) };
            p.fill_round(bounds, big, tint);
            let g = |size: f32| TextStyle::new(&view.glyph_font, size).align(Align::Center);
            let text = TextStyle::new(&theme.font_family, theme.font_size);
            let small = TextStyle::new(&theme.font_family, wex_core::design::ty::snap(theme.font_size - 1.0));
            let hover_bg = theme.foreground.with_alpha(0.06);
            let hover_on = |part: Part| hover == Some(part);
            match page {
                Page::Main => {
                    let l = main_layout(&view);
                    let q = &l.q;
                    let head = get(ENTER_HEAD, 1.0);
                    // Header: the title, today, edit and settings.
                    let hy = (1.0 - head) * 10.0;
                    p.text(
                        tr("Quick settings"),
                        Rect::new(q.title.x, q.title.y + hy, q.title.w, q.title.h),
                        &mat::text(family, wex_core::design::ty::BODY_LARGE, Weight::SemiBold),
                        m.on_surface.with_alpha(head),
                    );
                    p.text(&today, Rect::new(q.date.x, q.date.y + hy, q.date.w, q.date.h), &small, m.on_surface_variant.with_alpha(head));
                    for (part, r, icon) in [(Part::Edit, q.edit, symbols::EDIT), (Part::Settings, q.settings, symbols::SETTINGS)] {
                        let lf = lift(part);
                        if lf > 0.0 {
                            p.fill_circle(
                                r.x + r.w / 2.0,
                                r.y + r.h / 2.0,
                                r.w / 2.0,
                                t.subtle_hover.with_alpha(t.subtle_hover.a * 1.4 * lf.min(1.0)),
                            );
                        }
                        p.text(&s(icon), r, &mat::sym(18.0), m.on_surface_variant.mix(m.on_surface, lf.min(1.0)).with_alpha(head));
                    }

                    // Tiles: pills that pop in, turn colour and square their corners when on.
                    for (i, (tile, r)) in view.tiles.iter().zip(&q.tiles).enumerate() {
                        let enter = get(id(ENTER, i), 1.0);
                        if enter <= 0.001 {
                            continue;
                        }
                        let on = get(id(ON, i), if tile.on { 1.0 } else { 0.0 }).clamp(0.0, 1.0);
                        let on = if tile.available { on } else { 0.0 };
                        let alpha = if tile.available { 1.0 } else { 0.45 };
                        let bg = t.group.mix(t.accent, on);
                        let fg = m.on_surface.mix(t.text_on_accent, on).with_alpha(alpha * enter.min(1.0));
                        let k = mat::lerp(0.92, 1.0, enter);
                        let b = mat::scaled(r.button, k);
                        let radius = wex_core::design::shape::CONTROL + 2.0;
                        p.fill_round(b, radius, bg.with_alpha(bg.a * enter.min(1.0)));
                        if on < 0.5 {
                            p.stroke_round(b.inset(0.5, 0.5), radius - 0.5, t.stroke.with_alpha(t.stroke.a * (1.0 - on * 2.0)), 1.0);
                        }
                        let lf = lift(Part::Tile(i)).max(lift(Part::TileChevron(i)));
                        if lf > 0.0 {
                            p.fill_round(b, radius, t.subtle_hover.with_alpha(t.subtle_hover.a * 1.2 * lf.min(1.0)));
                        }
                        let glyph = if on > 0.5 { mat::sym_filled(20.0) } else { mat::sym(20.0) };
                        p.text(&s(tile.kind.symbol()), r.icon, &glyph, fg);
                        let detail = tile
                            .detail
                            .clone()
                            .or_else(|| tile.kind.is_toggle().then(|| if tile.on { tr("On") } else { tr("Off") }.to_owned()));
                        // The name whole where a step smaller makes it fit.
                        let mut name_st = mat::text(family, fs - 0.5, Weight::SemiBold);
                        for size in [fs - 1.5, fs - 2.5] {
                            if p.gfx.measure(tile.kind.label(), &name_st).0 <= r.label.w {
                                break;
                            }
                            name_st = mat::text(family, size, Weight::SemiBold);
                        }
                        match detail {
                            Some(d) => {
                                p.text(tile.kind.label(), Rect::new(r.label.x, r.label.y, r.label.w, 20.0), &name_st, fg);
                                p.text(&d, Rect::new(r.label.x, r.label.y + 19.0, r.label.w, 18.0), &small, fg.with_alpha(fg.a * 0.8));
                            }
                            None => p.text(tile.kind.label(), r.label, &name_st, fg),
                        }
                        if let Some(c) = r.chevron {
                            p.line(c.x, c.y + 16.0, c.x, c.bottom() - 16.0, fg.with_alpha(fg.a * 0.25), 1.0);
                            p.text(
                                &s(symbols::CHEVRON_RIGHT),
                                Rect::new(c.x - 2.0 + 2.0 * lift(Part::TileChevron(i)), c.y, c.w, c.h),
                                &mat::sym(20.0),
                                fg,
                            );
                        }
                    }

                    // Sliders: thick bars that fill up to a thumb, growing in on open.
                    let grow = get(ENTER_SLIDERS, 1.0);
                    if let (Some(row), Some(level)) = (q.brightness, view.brightness) {
                        slider(p, row, level * grow, true, symbols::BRIGHTNESS_6, t, lift(Part::BrightnessTrack));
                    }
                    if let Some(row) = q.volume {
                        match view.volume {
                            Some(v) => {
                                let icon = if v.muted {
                                    symbols::VOLUME_OFF
                                } else if v.level < 0.5 {
                                    symbols::VOLUME_DOWN
                                } else {
                                    symbols::VOLUME_UP
                                };
                                slider(p, row, v.level * grow, !v.muted, icon, t, lift(Part::VolumeTrack));
                            }
                            None => {
                                p.fill_round(row.track, row.track.h / 2.0, t.control);
                                p.text(&s(symbols::VOLUME_OFF), row.icon, &mat::sym(20.0), m.on_surface_variant);
                                let track = Rect::new(row.icon.right(), row.track.y, row.track.w - row.icon.w, row.track.h);
                                p.text(tr("No audio output device"), track, &small, m.on_surface_variant);
                            }
                        }
                        if let Some(c) = row.chevron {
                            let lf = lift(Part::VolumeChevron);
                            p.fill_round(c, c.h / 2.0, t.control);
                            if lf > 0.0 {
                                p.fill_round(c, c.h / 2.0, t.subtle_hover.with_alpha(t.subtle_hover.a * lf.min(1.0)));
                            }
                            p.text(&s(symbols::SPEAKER), c, &mat::sym(19.0), m.on_surface);
                        }
                    }

                    // The media card: a turning cookie, the title, a wave while it plays.
                    if let (Some(card), Some(md)) = (q.media, &view.media) {
                        let e = get(ENTER_MEDIA, 1.0);
                        let c = Rect::new(card.x, card.y + (1.0 - e) * 18.0, card.w, card.h);
                        let a = e.clamp(0.0, 1.0);
                        let card_r = wex_core::design::shape::CARD;
                        p.fill_round(c, card_r, t.group.with_alpha(t.group.a * a));
                        p.stroke_round(c.inset(0.5, 0.5), card_r - 0.5, t.stroke.with_alpha(t.stroke.a * a), 1.0);
                        let on = m.on_surface.with_alpha(a);
                        let art = Rect::new(c.x + 16.0, c.y + 16.0, 52.0, 52.0);
                        p.fill_round(art, wex_core::design::shape::CONTROL, t.group_hover.with_alpha(t.group_hover.a * a));
                        p.text(&s(symbols::MUSIC_NOTE), art, &mat::sym(24.0), t.text_secondary.with_alpha(a));
                        let chip_st = mat::text(family, fs - 2.0, Weight::Medium);
                        let app = if view.media_app.is_empty() { "Media" } else { view.media_app.as_str() };
                        let cw = (p.gfx.measure(app, &chip_st).0 + 22.0).min(120.0);
                        let chip = Rect::new(c.right() - 16.0 - cw, c.y + 18.0, cw, 26.0);
                        p.stroke_round(chip.inset(0.5, 0.5), 13.0, t.control_stroke.with_alpha(t.control_stroke.a * a), 1.0);
                        p.text(app, chip.inset(11.0, 0.0), &chip_st, m.on_surface_variant.with_alpha(a));
                        let tx = art.right() + 12.0;
                        let tw = (chip.x - 8.0 - tx).max(0.0);
                        let title = if md.title.is_empty() { "Unknown title" } else { md.title.as_str() };
                        p.text(title, Rect::new(tx, c.y + 20.0, tw, 22.0), &mat::text(family, fs + 0.5, Weight::SemiBold), on);
                        if !md.artist.is_empty() {
                            p.text(
                                &md.artist,
                                Rect::new(tx, c.y + 42.0, c.right() - 16.0 - tx, 18.0),
                                &small,
                                m.on_surface_variant.with_alpha(a),
                            );
                        }
                        let wy = c.y + 84.0;
                        if md.playing {
                            let pts = quick::wave(c.x + 20.0, c.right() - 20.0, wy, 3.0, 20.0, -(now * 5.0) as f32);
                            p.polyline(&pts, t.accent.with_alpha(a), 2.0);
                        } else {
                            p.line(c.x + 20.0, wy, c.right() - 20.0, wy, t.divider.with_alpha(t.divider.a * 2.0 * a), 2.0);
                        }
                        let bts = media_buttons(c, p.mirrored());
                        for (r, icon, enabled, part) in [
                            (bts[0], symbols::SKIP_PREVIOUS, md.can_prev, Part::MediaPrev),
                            (bts[2], symbols::SKIP_NEXT, md.can_next, Part::MediaNext),
                        ] {
                            let lf = if enabled { lift(part) } else { 0.0 };
                            if lf > 0.0 {
                                p.fill_circle(r.x + r.w / 2.0, r.y + r.h / 2.0, r.h / 2.0, on.with_alpha(0.1 * lf));
                            }
                            p.text(&s(icon), r, &mat::sym(24.0), if enabled { on } else { on.with_alpha(0.38 * a) });
                        }
                        // Play/pause: the one accent button.
                        let tr = mat::scaled(bts[1], 1.0 + 0.05 * lift(Part::MediaToggle));
                        p.fill_round(tr, tr.h / 2.0, t.accent.with_alpha(a));
                        let icon = if md.playing { symbols::PAUSE } else { symbols::PLAY_ARROW };
                        p.text(&s(icon), tr, &mat::sym_filled(24.0), t.text_on_accent.with_alpha(if md.can_toggle { a } else { 0.38 * a }));
                    }

                    // Footer: the battery pill, project and power.
                    let fe = get(ENTER_FOOTER, 1.0).clamp(0.0, 1.0);
                    if let Some(bat) = view.battery {
                        let green = theme.tokens.tints[3];
                        let pct = bat.percent.map(|v| format!("{v}%")).unwrap_or_else(|| tr("Battery").into());
                        let text = if bat.plugged_in { format!("{pct} \u{00B7} plugged in") } else { pct };
                        let st = mat::text(family, fs - 1.0, Weight::Normal);
                        let bw = (p.gfx.measure(&text, &st).0 + 52.0).min(q.battery.w);
                        let br = Rect::new(q.battery.x, q.battery.y, bw, q.battery.h);
                        if lift(Part::Battery) > 0.0 {
                            p.fill_round(br, br.h / 2.0, t.subtle_hover.with_alpha(t.subtle_hover.a * 1.4 * lift(Part::Battery).min(1.0)));
                        }
                        let bc = if bat.plugged_in { green.fill } else { m.on_surface };
                        p.text(&glyph(battery_glyph(bat)), Rect::new(br.x + 10.0, br.y, 24.0, br.h), &g(15.0), bc.with_alpha(fe));
                        p.text(&text, Rect::new(br.x + 38.0, br.y, br.w - 46.0, br.h), &st, m.on_surface_variant.with_alpha(fe));
                    }
                    for (part, r, icon, bg, fg) in [
                        (Part::Cast, q.cast, symbols::CAST, t.group, m.on_surface),
                        (Part::Power, q.power, symbols::POWER_SETTINGS_NEW, t.group, m.on_surface),
                    ] {
                        let lf = lift(part);
                        let radius = r.h / 2.0;
                        p.fill_round(r, radius, bg.with_alpha(bg.a * fe));
                        if lf > 0.0 {
                            p.fill_round(r, radius, t.subtle_hover.with_alpha(t.subtle_hover.a * 1.4 * lf.min(1.0)));
                        }
                        p.text(&s(icon), r, &mat::sym(19.0), fg.with_alpha(fe));
                    }
                }
                _ => {
                    let title = match page {
                        Page::Wifi => "Wi-Fi",
                        Page::Sound => tr("Sound output"),
                        Page::Bluetooth => tr("Bluetooth"),
                        _ => tr("Project"),
                    };
                    let back = Rect::new(12.0, 12.0, 32.0, 32.0);
                    if hover_on(Part::Back) {
                        p.fill_round(back, 6.0, hover_bg);
                    }
                    p.text(&glyph(0xE72B), back, &g(14.0), theme.foreground);
                    let st = TextStyle::new(&theme.font_family, wex_core::design::ty::snap(theme.font_size + 3.0)).weight(Weight::SemiBold);
                    p.text(title, Rect::new(52.0, 12.0, w - 140.0, 32.0), &st, theme.foreground);
                    let radio = match page {
                        Page::Wifi => view.wifi_on,
                        Page::Bluetooth => view.bt_on,
                        _ => None,
                    };
                    if let Some(on) = radio {
                        draw_switch(p, Rect::new(w - 20.0 - 44.0, 18.0, 44.0, 20.0), on, true, &theme);
                    }
                    let list_bottom = h - FOOTER_H;
                    p.push_clip(Rect::new(0.0, HEADER_H, w, list_bottom - HEADER_H));
                    match page {
                        Page::Wifi => {
                            let nets = &view.wlan.networks;
                            let shape: Vec<(bool, bool)> = nets
                                .iter()
                                .map(|n| {
                                    let open = expanded.as_deref() == Some(&n.ssid[..]);
                                    (open, open && !n.connected && n.profile.is_none() && n.security.needs_password())
                                })
                                .collect();
                            if view.wifi_on == Some(false) {
                                p.text(tr("Wi-Fi is off"), Rect::new(20.0, HEADER_H + 8.0, w - 40.0, 24.0), &text, theme.foreground_dim);
                            } else if !view.wlan.adapter {
                                p.text(
                                    tr("No Wi-Fi adapter"),
                                    Rect::new(20.0, HEADER_H + 8.0, w - 40.0, 24.0),
                                    &text,
                                    theme.foreground_dim,
                                );
                            } else if nets.is_empty() {
                                p.text(
                                    tr("Looking for networks…"),
                                    Rect::new(20.0, HEADER_H + 8.0, w - 40.0, 24.0),
                                    &text,
                                    theme.foreground_dim,
                                );
                            }
                            for row in list_rows(&shape, w, scroll, list_bottom) {
                                let n = &nets[row.index];
                                let open = shape[row.index].0;
                                let rr = row.rect.inset(8.0, 2.0);
                                if open {
                                    p.fill_round(rr, 6.0, theme.foreground.with_alpha(0.06));
                                } else if hover_on(Part::Row(row.index)) {
                                    p.fill_round(rr, 6.0, hover_bg);
                                }
                                let top = Rect::new(0.0, row.rect.y, w, ROW_H);
                                p.text(
                                    &glyph(quick::wifi_glyph(n.signal)),
                                    Rect::new(12.0, top.y, 40.0, ROW_H),
                                    &g(16.0),
                                    theme.foreground,
                                );
                                if n.security.needs_password() {
                                    p.text(&glyph(0xE72E), Rect::new(30.0, top.y + 30.0, 14.0, 14.0), &g(9.0), theme.foreground);
                                }
                                p.text(&n.name, Rect::new(56.0, top.y + 8.0, w - 72.0, 20.0), &text, theme.foreground);
                                let status = if view.wlan.connecting.as_deref() == Some(n.name.as_str()) {
                                    tr("Connecting…").to_owned()
                                } else {
                                    security_text(n.security, n.connected, n.profile.is_some())
                                };
                                p.text(&status, Rect::new(56.0, top.y + 28.0, w - 72.0, 18.0), &small, theme.foreground_dim);
                                if let (Some(pr), Some(tb)) = (row.password, password.as_mut()) {
                                    tb.paint(p, pr, &theme, true, caret_on);
                                }
                                if let Some(b) = row.button {
                                    let label = if n.connected {
                                        tr("Disconnect")
                                    } else if row.password.is_some() {
                                        tr("Next")
                                    } else {
                                        tr("Connect")
                                    };
                                    let enabled = n.security != Security::Unsupported;
                                    let kind = if n.connected { wex_win::calm::Kind::Secondary } else { wex_win::calm::Kind::Primary };
                                    let st = wex_win::calm::State::default().off(!enabled);
                                    wex_win::calm::button(p, b, label, &text.clone().align(Align::Center), kind, st, &theme.tokens);
                                }
                            }
                            if let Some(e) = &view.wlan.error {
                                let r = Rect::new(16.0, list_bottom - 26.0, w - 32.0, 22.0);
                                p.fill_rect(r, theme.menu_background);
                                p.text(e, r, &small, theme.error);
                            }
                        }
                        Page::Sound => {
                            let shape = vec![(false, false); outputs.len()];
                            for row in list_rows(&shape, w, scroll, list_bottom) {
                                let o = &outputs[row.index];
                                let rr = row.rect.inset(8.0, 2.0);
                                if hover_on(Part::Row(row.index)) {
                                    p.fill_round(rr, 6.0, hover_bg);
                                }
                                if o.default {
                                    p.fill_round(Rect::new(rr.x, rr.y + 16.0, 3.0, rr.h - 32.0), 1.5, theme.accent);
                                }
                                p.text(&glyph(0xE7F5), Rect::new(12.0, row.rect.y, 40.0, ROW_H), &g(16.0), theme.foreground);
                                let st = if o.default { text.clone().weight(Weight::SemiBold) } else { text.clone() };
                                p.text(&o.name, Rect::new(56.0, row.rect.y, w - 72.0, ROW_H), &st, theme.foreground);
                            }
                        }
                        Page::Bluetooth => {
                            let bt = &view.bt;
                            let shape: Vec<(bool, bool)> =
                                bt.devices.iter().map(|d| (expanded.as_deref() == Some(d.id.as_bytes()), false)).collect();
                            let empty = if !bt.ready {
                                Some(tr("Looking for Bluetooth…"))
                            } else if !bt.adapter {
                                Some(tr("No Bluetooth adapter"))
                            } else if view.bt_on == Some(false) {
                                Some(tr("Bluetooth is off"))
                            } else if bt.devices.is_empty() {
                                Some(tr("Looking for devices…"))
                            } else {
                                None
                            };
                            if let Some(e) = empty {
                                p.text(e, Rect::new(20.0, HEADER_H + 8.0, w - 40.0, 24.0), &text, theme.foreground_dim);
                            }
                            for row in list_rows(&shape, w, scroll, list_bottom) {
                                let d = &bt.devices[row.index];
                                let open = shape[row.index].0;
                                let rr = row.rect.inset(8.0, 2.0);
                                if open {
                                    p.fill_round(rr, 6.0, theme.foreground.with_alpha(0.06));
                                } else if hover_on(Part::Row(row.index)) {
                                    p.fill_round(rr, 6.0, hover_bg);
                                }
                                if d.connected {
                                    p.fill_round(Rect::new(rr.x, rr.y + 16.0, 3.0, ROW_H - 36.0), 1.5, theme.accent);
                                }
                                let top = Rect::new(0.0, row.rect.y, w, ROW_H);
                                let ic = if d.connected { theme.accent } else { theme.foreground };
                                p.text(&s(d.kind.symbol()), Rect::new(12.0, top.y, 40.0, ROW_H), &mat::sym(20.0), ic);
                                p.text(&d.name, Rect::new(56.0, top.y + 8.0, w - 72.0, 20.0), &text, theme.foreground);
                                let status = if bt.busy.as_deref() == Some(d.id.as_str()) { "Working…".to_owned() } else { d.status() };
                                p.text(&status, Rect::new(56.0, top.y + 28.0, w - 72.0, 18.0), &small, theme.foreground_dim);
                                let actions = d.actions();
                                for (b, (k, a)) in [row.button, row.button2].into_iter().zip(actions.iter().enumerate()) {
                                    let Some(b) = b else { continue };
                                    let main = k == 0 && *a != wex_core::bluetooth::DevAction::Remove;
                                    let bg = if main { theme.accent } else { theme.foreground.with_alpha(0.08) };
                                    let fg = if main { on_color(theme.accent) } else { theme.foreground };
                                    let alpha = if bt.busy.is_some() { 0.4 } else { 1.0 };
                                    p.fill_round(b, 4.0, bg.with_alpha(bg.a * alpha));
                                    p.text(a.label(), b, &text.clone().align(Align::Center), fg.with_alpha(alpha));
                                }
                            }
                            if let Some(msg) = &bt.message {
                                let r = Rect::new(16.0, list_bottom - 26.0, w - 32.0, 22.0);
                                p.fill_rect(r, theme.menu_background);
                                p.text(msg, r, &small, theme.foreground);
                            }
                        }
                        _ => {
                            let displays = &view.bt.displays;
                            let shape = vec![(false, false); 4 + displays.len()];
                            for row in list_rows(&shape, w, scroll, list_bottom) {
                                if let Some(d) = row.index.checked_sub(4).and_then(|i| displays.get(i)) {
                                    let rr = row.rect.inset(8.0, 2.0);
                                    if hover_on(Part::Row(row.index)) {
                                        p.fill_round(rr, 6.0, hover_bg);
                                    }
                                    let busy = view.bt.busy.as_deref() == Some(d.id.as_str());
                                    let icon = if d.connected { symbols::CAST_CONNECTED } else { symbols::CAST };
                                    p.text(&s(icon), Rect::new(12.0, row.rect.y, 40.0, ROW_H), &mat::sym(20.0), theme.foreground);
                                    p.text(&d.name, Rect::new(56.0, row.rect.y + 8.0, w - 72.0, 20.0), &text, theme.foreground);
                                    let status = if busy {
                                        tr("Connecting…")
                                    } else if d.connected {
                                        tr("Wireless display, select to disconnect")
                                    } else {
                                        tr("Wireless display")
                                    };
                                    p.text(status, Rect::new(56.0, row.rect.y + 28.0, w - 72.0, 18.0), &small, theme.foreground_dim);
                                    continue;
                                }
                                let t = Topology::ALL[row.index];
                                let rr = row.rect.inset(8.0, 2.0);
                                if topology == Some(t) {
                                    p.fill_round(rr, 6.0, theme.accent.with_alpha(0.18));
                                } else if hover_on(Part::Row(row.index)) {
                                    p.fill_round(rr, 6.0, hover_bg);
                                }
                                p.text(&glyph(t.glyph()), Rect::new(12.0, row.rect.y, 40.0, ROW_H), &g(18.0), theme.foreground);
                                p.text(t.label(), Rect::new(56.0, row.rect.y, w - 72.0, ROW_H), &text, theme.foreground);
                            }
                        }
                    }
                    p.pop_clip();
                    let footer = Rect::new(0.0, list_bottom, w, FOOTER_H);
                    p.fill_rect(footer, theme.foreground.with_alpha(0.03));
                    p.line(0.0, footer.y, w, footer.y, theme.menu_border, 1.0);
                    let more = match page {
                        Page::Wifi => tr("More Wi-Fi settings"),
                        Page::Sound => tr("More volume settings"),
                        Page::Bluetooth => tr("More Bluetooth settings"),
                        _ => tr("Display settings"),
                    };
                    let mr = Rect::new(20.0, footer.y, w - 40.0, footer.h);
                    let c = if hover_on(Part::More) { theme.accent.mix(theme.foreground, 0.3) } else { theme.accent };
                    p.text(more, mr, &text, c);
                }
            }
            p.stroke_round_gradient(bounds.inset(0.5, 0.5), big - 0.5, t.rim, t.stroke, 1.0);
        });
        let moving = f.tweens.running(now) || playing;
        let hwnd = f.hwnd;
        if let Err(e) = r {
            self.render_failed("quick settings", &e);
        } else if moving {
            // Frames paced by vsync while something moves (the wave while playing).
            shell::invalidate(hwnd);
        }
    }

    fn hit_quick(&self, pt: Point) -> Option<Part> {
        let f = self.flyout.as_ref()?;
        let (w, h) = f.surface.size_dip();
        if f.page == Page::Main {
            let view = self.quick_view();
            let l = main_layout(&view);
            for (i, r) in l.q.tiles.iter().enumerate() {
                if r.chevron.is_some_and(|c| c.contains(pt)) {
                    return Some(Part::TileChevron(i));
                }
                if r.main.contains(pt) {
                    return Some(Part::Tile(i));
                }
            }
            if let Some(row) = l.q.volume {
                // The symbol is inside the bar: a click there sets the level
                // (Space and screen readers mute).
                if row.chevron.is_some_and(|c| c.contains(pt)) {
                    return Some(Part::VolumeChevron);
                }
                if row.track.inset(-4.0, 0.0).contains(pt) {
                    return Some(Part::VolumeTrack);
                }
            }
            if let (Some(row), Some(_)) = (l.q.brightness, view.brightness) {
                if row.track.inset(-10.0, 0.0).contains(pt) {
                    return Some(Part::BrightnessTrack);
                }
            }
            if let (Some(card), Some(_)) = (l.q.media, &view.media) {
                let b = media_buttons(card, f.surface.mirrored());
                for (r, part) in b.iter().zip([Part::MediaPrev, Part::MediaToggle, Part::MediaNext]) {
                    if r.contains(pt) {
                        return Some(part);
                    }
                }
            }
            for (part, r) in [(Part::Settings, l.q.settings), (Part::Edit, l.q.edit), (Part::Cast, l.q.cast), (Part::Power, l.q.power)] {
                if r.contains(pt) {
                    return Some(part);
                }
            }
            if view.battery.is_some() && battery_rect(&l.q).contains(pt) {
                return Some(Part::Battery);
            }
            return None;
        }
        if Rect::new(12.0, 12.0, 32.0, 32.0).contains(pt) {
            return Some(Part::Back);
        }
        if matches!(f.page, Page::Wifi | Page::Bluetooth) && Rect::new(w - 20.0 - 44.0, 14.0, 44.0, 28.0).contains(pt) {
            return Some(Part::Switch);
        }
        let list_bottom = h - FOOTER_H;
        if pt.y >= list_bottom {
            return (pt.x >= 16.0 && pt.x < w - 16.0).then_some(Part::More);
        }
        if pt.y < HEADER_H {
            return None;
        }
        let shape = self.quick_list_shape();
        for row in list_rows(&shape, w, f.scroll, list_bottom) {
            if row.button.is_some_and(|b| b.contains(pt)) {
                return Some(Part::RowButton(row.index));
            }
            if row.button2.is_some_and(|b| b.contains(pt)) && self.row_has_second(row.index) {
                return Some(Part::RowButton2(row.index));
            }
            if row.password.is_some_and(|b| b.contains(pt)) {
                return Some(Part::Password);
            }
            if row.rect.contains(pt) {
                return Some(Part::Row(row.index));
            }
        }
        None
    }

    fn quick_list_shape(&self) -> Vec<(bool, bool)> {
        let Some(f) = &self.flyout else { return Vec::new() };
        match f.page {
            Page::Wifi => {
                let wlan = self.quick.backends.as_ref().map(|b| b.wlan.snapshot()).unwrap_or_default();
                wlan.networks
                    .iter()
                    .map(|n| {
                        let open = f.expanded.as_deref() == Some(&n.ssid[..]);
                        (open, open && !n.connected && n.profile.is_none() && n.security.needs_password())
                    })
                    .collect()
            }
            Page::Sound => vec![(false, false); f.outputs.len()],
            Page::Project => {
                let n = self.quick.backends.as_ref().map(|b| b.bluetooth.snapshot().displays.len()).unwrap_or(0);
                vec![(false, false); 4 + n]
            }
            Page::Bluetooth => {
                let bt = self.quick.backends.as_ref().map(|b| b.bluetooth.snapshot()).unwrap_or_default();
                bt.devices.iter().map(|d| (f.expanded.as_deref() == Some(d.id.as_bytes()), false)).collect()
            }
            Page::Main => Vec::new(),
        }
    }

    /// An open Bluetooth row with two buttons (Connect and Remove).
    fn row_has_second(&self, i: usize) -> bool {
        self.flyout.as_ref().is_some_and(|f| f.page == Page::Bluetooth) && self.bt_device(i).is_some_and(|d| d.actions().len() > 1)
    }

    fn bt_device(&self, i: usize) -> Option<wex_core::bluetooth::Device> {
        self.quick.backends.as_ref()?.bluetooth.snapshot().devices.get(i).cloned()
    }

    fn bt_row(&mut self, i: usize) {
        let Some(d) = self.bt_device(i) else { return };
        if let Some(f) = &mut self.flyout {
            f.expanded = if f.expanded.as_deref() == Some(d.id.as_bytes()) { None } else { Some(d.id.as_bytes().to_vec()) };
        }
        self.refresh_flyout();
    }

    fn bt_button(&mut self, i: usize, which: usize) {
        let Some(d) = self.bt_device(i) else { return };
        let Some(&action) = d.actions().get(which) else { return };
        if let Some(b) = &self.quick.backends {
            log::info(&format!("bluetooth {:?} {}", action, d.name));
            b.bluetooth.act(&d, action);
        }
        if action == wex_core::bluetooth::DevAction::Remove {
            if let Some(f) = &mut self.flyout {
                f.expanded = None;
            }
        }
        self.refresh_flyout();
    }

    fn quick_list_height(&self) -> f32 {
        self.quick_list_shape().iter().map(|&(open, pw)| ROW_H + if open { 40.0 } else { 0.0 } + if pw { 40.0 } else { 0.0 }).sum()
    }

    fn flyout_set_level(&mut self, level: f32) {
        if let Some(ind) = &mut self.indicators {
            ind.set_volume(level);
        }
        self.refresh_flyout();
        self.taskbar.invalidate();
    }

    fn set_brightness(&mut self, level: f32) {
        if let Some(b) = &self.quick.backends {
            b.brightness.set(level);
        }
        self.refresh_flyout();
    }

    pub fn volume_step(&mut self, delta: f32) {
        let cur = self.indicators.as_ref().and_then(|i| i.volume).map(|v| v.level);
        if let Some(cur) = cur {
            self.flyout_set_level(((cur + delta) / STEP).round() * STEP);
        }
    }

    pub fn toggle_mute(&mut self) {
        let muted = self.indicators.as_ref().and_then(|i| i.volume).map(|v| v.muted);
        if let (Some(m), Some(ind)) = (muted, &mut self.indicators) {
            ind.set_muted(!m);
        }
        self.refresh_flyout();
        self.taskbar.invalidate();
    }

    pub fn set_focus_mode(&mut self, on: bool) {
        self.quick.focus = on;
        let f = focus_file();
        if on {
            let _ = std::fs::create_dir_all(f.parent().unwrap_or(&f));
            let _ = std::fs::write(&f, b"");
        } else {
            let _ = std::fs::remove_file(&f);
        }
        log::info(&format!("focus (do not disturb) {}", if on { "on" } else { "off" }));
        if on {
            self.close_all_toasts();
        }
        self.taskbar.invalidate();
    }

    /// A tile's main part was clicked (or Space on it).
    pub fn quick_tile(&mut self, kind: TileKind) {
        let view = self.quick_view();
        let state = view.tiles.iter().find(|t| t.kind == kind).cloned();
        let on = state.as_ref().is_some_and(|t| t.on);
        if state.as_ref().is_some_and(|t| !t.available) {
            return;
        }
        let b = self.quick.backends.as_ref();
        match kind {
            TileKind::Wifi => {
                if let Some(b) = b {
                    b.radios.set_wifi(!on);
                }
            }
            TileKind::Bluetooth => {
                if let Some(b) = b {
                    b.radios.set_bluetooth(!on);
                }
            }
            TileKind::Airplane => {
                if let Some(b) = b {
                    b.radios.set_airplane(!on);
                }
            }
            TileKind::NightLight => {
                sysset::set_night_light(!on);
            }
            TileKind::DarkMode => {
                sysset::set_dark_mode(!on);
            }
            TileKind::Focus => self.set_focus_mode(!on),
            TileKind::EnergySaver => {
                self.close_flyout();
                self.launch_simple("ms-settings:batterysaver", "", Origin::Menu);
                return;
            }
            TileKind::Accessibility => {
                self.close_flyout();
                self.launch_simple("ms-settings:easeofaccess", "", Origin::Menu);
                return;
            }
            TileKind::Project => {
                self.quick_page(Page::Project);
                return;
            }
            TileKind::Surface => {
                self.toggle_surface_mode();
                return;
            }
            TileKind::Awake => {
                self.toggle_awake();
                return;
            }
        }
        self.refresh_sys_state();
        self.refresh_flyout();
    }

    fn quick_click(&mut self, part: Part, pt: Point) {
        let page = self.flyout.as_ref().map(|f| f.page).unwrap_or(Page::Main);
        let kinds = self.quick_tiles();
        match part {
            Part::Tile(i) => {
                if let Some(&k) = kinds.get(i) {
                    self.quick_tile(k);
                }
            }
            Part::TileChevron(i) => match kinds.get(i) {
                Some(TileKind::Wifi) => self.quick_page(Page::Wifi),
                Some(TileKind::Bluetooth) => self.quick_page(Page::Bluetooth),
                Some(TileKind::Awake) => {
                    let at = super::taskbar::cursor_pos();
                    self.close_flyout();
                    self.open_awake_menu(at);
                }
                _ => {}
            },
            Part::VolumeIcon => self.toggle_mute(),
            Part::VolumeChevron => self.quick_page(Page::Sound),
            Part::VolumeTrack | Part::BrightnessTrack => {
                let view = self.quick_view();
                let l = main_layout(&view);
                let (drag, row) = if part == Part::VolumeTrack { (Drag::Volume, l.q.volume) } else { (Drag::Brightness, l.q.brightness) };
                let Some(row) = row else { return };
                if let Some(f) = &mut self.flyout {
                    f.drag = Some(drag);
                    unsafe { SetCapture(f.hwnd) };
                }
                let level = quick::level_at(pt.x, row.span);
                match drag {
                    Drag::Volume => self.flyout_set_level(level),
                    Drag::Brightness => self.set_brightness(level),
                }
            }
            Part::Settings => {
                self.close_flyout();
                self.open_settings(None);
            }
            Part::Battery => {
                self.close_flyout();
                self.launch_simple("ms-settings:batterysaver", "", Origin::Menu);
            }
            Part::Edit => {
                // The tiles are the config's [quick] tiles list.
                self.close_flyout();
                self.edit_config();
            }
            Part::Cast => self.quick_page(Page::Project),
            Part::Power => {
                let at = self.flyout.as_ref().map(|f| {
                    let o = wex_win::window::window_rect(f.hwnd);
                    let l = main_layout(&self.quick_view());
                    let s = f.surface.scale();
                    (o.left + (l.q.power.x * s) as i32, o.top + (l.q.power.y * s) as i32)
                });
                if let Some(at) = at {
                    self.close_flyout();
                    self.open_power_menu(at);
                }
            }
            Part::MediaPrev | Part::MediaToggle | Part::MediaNext => {
                let cmd = match part {
                    Part::MediaPrev => MediaCmd::Prev,
                    Part::MediaNext => MediaCmd::Next,
                    _ => MediaCmd::TogglePlay,
                };
                if let Some(m) = self.quick.backends.as_ref().and_then(|b| b.media.as_ref()) {
                    m.send(cmd);
                }
            }
            Part::Back => self.quick_page(Page::Main),
            Part::Switch => self.quick_tile(if page == Page::Bluetooth { TileKind::Bluetooth } else { TileKind::Wifi }),
            Part::More => {
                let target = match page {
                    Page::Wifi => "ms-settings:network-wifi",
                    Page::Sound => "ms-settings:sound",
                    Page::Bluetooth => "ms-settings:bluetooth",
                    _ => "ms-settings:display",
                };
                self.close_flyout();
                self.launch_simple(target, "", Origin::Menu);
            }
            Part::Row(i) => match page {
                Page::Wifi => self.wifi_row(i),
                Page::Sound => {
                    let id = self.flyout.as_ref().and_then(|f| f.outputs.get(i)).map(|o| o.id.clone());
                    if let Some(id) = id {
                        let ok = wex_win::audio::set_default_output(&id);
                        log::info(&format!("default output set: {ok}"));
                        if let Some(f) = &mut self.flyout {
                            f.outputs = wex_win::audio::outputs();
                        }
                        if let Some(ind) = &mut self.indicators {
                            ind.on_audio(wex_win::audio::CHANGED_DEVICE);
                        }
                        self.taskbar.invalidate();
                        self.refresh_flyout();
                    }
                }
                Page::Project if i >= 4 => {
                    let d = self.quick.backends.as_ref().and_then(|b| b.bluetooth.snapshot().displays.get(i - 4).cloned());
                    if let (Some(d), Some(b)) = (d, &self.quick.backends) {
                        log::info(&format!("wireless display {}: {}", if d.connected { "disconnect" } else { "connect" }, d.name));
                        b.bluetooth.project(&d);
                    }
                }
                Page::Project => {
                    sysset::set_topology(Topology::ALL[i.min(3)]);
                    self.refresh_sys_state();
                    self.refresh_flyout();
                }
                Page::Bluetooth => self.bt_row(i),
                Page::Main => {}
            },
            Part::RowButton(i) if page == Page::Bluetooth => self.bt_button(i, 0),
            Part::RowButton(i) => self.wifi_button(i),
            Part::RowButton2(i) => self.bt_button(i, 1),
            Part::Password => {
                let gfx = self.gfx.clone();
                if let Some(tb) = self.flyout.as_mut().and_then(|f| f.password.as_mut()) {
                    let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
                    tb.mouse_down(&gfx, pt, shift, false);
                }
                self.refresh_flyout();
            }
        }
    }

    fn wifi_row(&mut self, i: usize) {
        let wlan = self.quick.backends.as_ref().map(|b| b.wlan.snapshot()).unwrap_or_default();
        let Some(n) = wlan.networks.get(i) else { return };
        let theme = &self.cfg.theme;
        let Some(f) = &mut self.flyout else { return };
        if f.expanded.as_deref() == Some(&n.ssid[..]) {
            f.expanded = None;
            f.password = None;
        } else {
            f.expanded = Some(n.ssid.clone());
            f.password = (!n.connected && n.profile.is_none() && n.security.needs_password()).then(|| {
                let mut tb = TextBox::new(TextStyle::new(&theme.font_family, theme.font_size));
                tb.placeholder = tr("Enter the network security key").into();
                tb.masked = true;
                tb
            });
            unsafe {
                if f.password.is_some() {
                    SetTimer(Some(f.hwnd), TIMER_CARET, GetCaretBlinkTime(), None);
                    f.caret_on = true;
                } else {
                    let _ = KillTimer(Some(f.hwnd), TIMER_CARET);
                }
            }
        }
        self.refresh_flyout();
    }

    fn wifi_button(&mut self, i: usize) {
        let wlan = self.quick.backends.as_ref().map(|b| b.wlan.snapshot()).unwrap_or_default();
        let Some(n) = wlan.networks.get(i).cloned() else { return };
        if n.security == Security::Unsupported {
            return;
        }
        let password = self.flyout.as_ref().and_then(|f| f.password.as_ref()).map(|t| t.edit.text().to_owned());
        if password.as_deref().is_some_and(|p| !n.security.password_ok(p)) {
            return;
        }
        let Some(b) = &self.quick.backends else { return };
        if n.connected {
            b.wlan.disconnect();
        } else {
            b.wlan.connect(n.ssid.clone(), password);
        }
        if let Some(f) = &mut self.flyout {
            f.password = None;
            f.expanded = None;
            unsafe {
                let _ = KillTimer(Some(f.hwnd), TIMER_CARET);
            }
        }
        self.refresh_flyout();
    }

    fn quick_scroll(&mut self, delta: f32) {
        let total = self.quick_list_height();
        let Some(f) = &mut self.flyout else { return };
        let (_, h) = f.surface.size_dip();
        let visible = h - HEADER_H - FOOTER_H;
        f.scroll = (f.scroll - delta * 48.0).clamp(0.0, (total - visible).max(0.0));
        shell::invalidate(f.hwnd);
    }

    pub fn flyout_message(&mut self, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        if self.flyout.as_ref().map(|f| f.hwnd) != Some(hwnd) {
            return None;
        }
        let scale = self.flyout.as_ref().map(|f| f.surface.scale()).unwrap_or(1.0);
        let pt = Point::new(x_of(lp) as f32 / scale, y_of(lp) as f32 / scale);
        let page = self.flyout.as_ref().map(|f| f.page).unwrap_or(Page::Main);
        match msg {
            WM_PAINT => self.paint_flyout(),
            WM_LBUTTONDOWN => {
                if let Some(part) = self.hit_quick(pt) {
                    self.quick_click(part, pt);
                }
            }
            WM_MOUSEMOVE => {
                let drag = self.flyout.as_ref().and_then(|f| f.drag);
                if let Some(d) = drag {
                    let view = self.quick_view();
                    let l = main_layout(&view);
                    let row = if d == Drag::Volume { l.q.volume } else { l.q.brightness };
                    if let Some(row) = row {
                        let level = quick::level_at(pt.x, row.span);
                        match d {
                            Drag::Volume => self.flyout_set_level(level),
                            Drag::Brightness => self.set_brightness(level),
                        }
                    }
                } else if self.flyout.as_ref().and_then(|f| f.password.as_ref()).is_some_and(|t| t.is_dragging()) {
                    let gfx = self.gfx.clone();
                    if let Some(tb) = self.flyout.as_mut().and_then(|f| f.password.as_mut()) {
                        tb.mouse_move(&gfx, pt);
                    }
                    self.refresh_flyout();
                }
                let part = self.hit_quick(pt);
                if let Some(f) = &mut self.flyout {
                    if !f.tracking {
                        let mut tme = TRACKMOUSEEVENT {
                            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: hwnd,
                            dwHoverTime: 0,
                        };
                        unsafe {
                            let _ = TrackMouseEvent(&mut tme);
                        }
                        f.tracking = true;
                    }
                    if f.hover != part {
                        f.hover = part;
                        shell::invalidate(hwnd);
                    }
                }
            }
            WM_MOUSELEAVE => {
                if let Some(f) = &mut self.flyout {
                    f.tracking = false;
                    if f.hover.take().is_some() {
                        shell::invalidate(hwnd);
                    }
                }
            }
            WM_LBUTTONUP => {
                if let Some(f) = &mut self.flyout {
                    f.drag = None;
                    if let Some(tb) = &mut f.password {
                        tb.mouse_up();
                    }
                }
                unsafe {
                    let _ = ReleaseCapture();
                }
            }
            WM_MOUSEWHEEL => {
                let delta = (wp.0 >> 16) as u16 as i16 as f32 / 120.0;
                if page == Page::Main {
                    let view = self.quick_view();
                    let l = main_layout(&view);
                    // Screen coordinates: compare in client DIPs.
                    let mut p = POINT { x: x_of(lp), y: y_of(lp) };
                    unsafe {
                        let _ = windows::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut p);
                    }
                    let cp = Point::new(p.x as f32 / scale, p.y as f32 / scale);
                    match (l.q.brightness, view.brightness) {
                        (Some(row), Some(level)) if Rect::new(0.0, row.track.y, l.q.width, row.track.h).contains(cp) => {
                            self.set_brightness(((level + delta * STEP * 2.0) / STEP).round() * STEP);
                        }
                        _ => self.volume_step(delta * STEP),
                    }
                } else {
                    self.quick_scroll(delta);
                }
            }
            WM_TIMER if wp.0 == TIMER_CARET => {
                if let Some(f) = &mut self.flyout {
                    f.caret_on = !f.caret_on;
                    shell::invalidate(hwnd);
                }
            }
            WM_KEYDOWN => {
                let vk = VIRTUAL_KEY(wp.0 as u16);
                let has_pw = self.flyout.as_ref().is_some_and(|f| f.password.is_some());
                if has_pw && vk != VK_ESCAPE {
                    let input = self.flyout.as_mut().and_then(|f| f.password.as_mut()).map(|t| t.key(hwnd, vk));
                    if input == Some(TextInput::Submit) {
                        let i = self.quick_expanded_index();
                        if let Some(i) = i {
                            self.wifi_button(i);
                        }
                    }
                    if let Some(f) = &mut self.flyout {
                        f.caret_on = true;
                    }
                    self.refresh_flyout();
                    return Some(LRESULT(0));
                }
                match vk {
                    VK_ESCAPE => {
                        if page == Page::Main {
                            self.close_flyout();
                        } else {
                            self.quick_page(Page::Main);
                        }
                    }
                    VK_LEFT | VK_DOWN if page == Page::Main => self.volume_step(-STEP),
                    VK_RIGHT | VK_UP if page == Page::Main => self.volume_step(STEP),
                    VK_UP => self.quick_scroll(1.0),
                    VK_DOWN => self.quick_scroll(-1.0),
                    VK_HOME if page == Page::Main => self.flyout_set_level(0.0),
                    VK_END if page == Page::Main => self.flyout_set_level(1.0),
                    VK_SPACE if page == Page::Main => self.toggle_mute(),
                    _ => {}
                }
            }
            WM_CHAR => {
                if let Some(tb) = self.flyout.as_mut().and_then(|f| f.password.as_mut()) {
                    tb.char(wp.0 as u16);
                    self.refresh_flyout();
                }
            }
            WM_ACTIVATE if loword(wp) == WA_INACTIVE => {
                self.close_flyout();
            }
            _ => return None,
        }
        Some(LRESULT(0))
    }

    fn quick_expanded_index(&self) -> Option<usize> {
        let f = self.flyout.as_ref()?;
        let ssid = f.expanded.as_ref()?;
        let wlan = self.quick.backends.as_ref()?.wlan.snapshot();
        wlan.networks.iter().position(|n| &n.ssid == ssid)
    }
}

/// UI Automation ids of the flyout's parts.
fn part_node(p: Part) -> u32 {
    use wex_core::a11y::id;
    match p {
        Part::Tile(i) => id(1, i),
        Part::TileChevron(i) => id(2, i),
        Part::VolumeIcon => id(3, 0),
        Part::VolumeTrack => id(3, 1),
        Part::VolumeChevron => id(3, 2),
        Part::BrightnessTrack => id(3, 3),
        Part::Settings => id(3, 4),
        Part::Battery => id(3, 5),
        Part::MediaPrev => id(3, 6),
        Part::MediaToggle => id(3, 7),
        Part::MediaNext => id(3, 8),
        Part::Back => id(3, 9),
        Part::Switch => id(3, 10),
        Part::More => id(3, 11),
        Part::Password => id(3, 12),
        Part::Edit => id(3, 13),
        Part::Cast => id(3, 14),
        Part::Power => id(3, 15),
        Part::Row(i) => id(4, i),
        Part::RowButton(i) => id(5, i),
        Part::RowButton2(i) => id(6, i),
    }
}

fn node_part(n: u32) -> Option<Part> {
    let (cat, i) = wex_core::a11y::split_id(n);
    Some(match (cat, i) {
        (1, i) => Part::Tile(i),
        (2, i) => Part::TileChevron(i),
        (4, i) => Part::Row(i),
        (5, i) => Part::RowButton(i),
        (6, i) => Part::RowButton2(i),
        (3, k) => [
            Part::VolumeIcon,
            Part::VolumeTrack,
            Part::VolumeChevron,
            Part::BrightnessTrack,
            Part::Settings,
            Part::Battery,
            Part::MediaPrev,
            Part::MediaToggle,
            Part::MediaNext,
            Part::Back,
            Part::Switch,
            Part::More,
            Part::Password,
            Part::Edit,
            Part::Cast,
            Part::Power,
        ]
        .get(k)
        .copied()?,
        _ => return None,
    })
}

impl Shell {
    /// Where a hand presses the tile for `kind` on quick settings' main
    /// page (screen px): on its icon, so the hand leaves the tile's label
    /// and state ("On") in view.
    pub fn quick_tile_point(&self, kind: TileKind) -> Option<(i32, i32)> {
        let i = self.quick_tiles().iter().position(|&k| k == kind)?;
        let f = self.flyout.as_ref()?;
        let r = self.quick_parts().into_iter().find(|(p, _)| *p == Part::Tile(i))?.1;
        let s = f.surface.scale();
        let mut pt = POINT { x: ((r.x + r.w * 0.14) * s) as i32, y: ((r.y + r.h * 0.5) * s) as i32 };
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::ClientToScreen(f.hwnd, &mut pt);
        }
        Some((pt.x, pt.y))
    }

    /// Every part the flyout shows now, with its rect in DIPs.
    fn quick_parts(&self) -> Vec<(Part, Rect)> {
        let Some(f) = self.flyout.as_ref() else { return Vec::new() };
        let (w, h) = f.surface.size_dip();
        let mut out = Vec::new();
        if f.page == Page::Main {
            let view = self.quick_view();
            let l = main_layout(&view);
            for (i, r) in l.q.tiles.iter().enumerate() {
                out.push((Part::Tile(i), r.main));
                if let Some(c) = r.chevron {
                    out.push((Part::TileChevron(i), c));
                }
            }
            if let Some(row) = l.q.volume {
                out.push((Part::VolumeIcon, row.icon));
                out.push((Part::VolumeTrack, row.track));
                if let Some(c) = row.chevron {
                    out.push((Part::VolumeChevron, c));
                }
            }
            if let (Some(row), Some(_)) = (l.q.brightness, view.brightness) {
                out.push((Part::BrightnessTrack, row.track));
            }
            if let (Some(card), Some(_)) = (l.q.media, &view.media) {
                for (r, p) in media_buttons(card, f.surface.mirrored()).iter().zip([Part::MediaPrev, Part::MediaToggle, Part::MediaNext]) {
                    out.push((p, *r));
                }
            }
            if view.battery.is_some() {
                out.push((Part::Battery, battery_rect(&l.q)));
            }
            out.push((Part::Edit, l.q.edit));
            out.push((Part::Settings, l.q.settings));
            out.push((Part::Cast, l.q.cast));
            out.push((Part::Power, l.q.power));
            return out;
        }
        out.push((Part::Back, Rect::new(12.0, 12.0, 32.0, 32.0)));
        if matches!(f.page, Page::Wifi | Page::Bluetooth) {
            out.push((Part::Switch, Rect::new(w - 20.0 - 44.0, 14.0, 44.0, 28.0)));
        }
        let list_bottom = h - FOOTER_H;
        for row in list_rows(&self.quick_list_shape(), w, f.scroll, list_bottom) {
            out.push((Part::Row(row.index), row.rect));
            if let Some(p) = row.password {
                out.push((Part::Password, p));
            }
            if let Some(b) = row.button {
                out.push((Part::RowButton(row.index), b));
            }
            if let Some(b) = row.button2.filter(|_| self.row_has_second(row.index)) {
                out.push((Part::RowButton2(row.index), b));
            }
        }
        out.push((Part::More, Rect::new(16.0, list_bottom, w - 32.0, FOOTER_H)));
        out
    }

    pub fn quick_a11y(&mut self) -> Option<wex_core::a11y::Tree> {
        use wex_core::a11y::{Node, Role, Tree};
        let f = self.flyout.as_ref()?;
        let origin = wex_win::window::window_rect(f.hwnd);
        let scale = f.surface.scale();
        let page = f.page;
        let title = match page {
            Page::Main => tr("Quick settings"),
            Page::Wifi => "Wi-Fi",
            Page::Sound => tr("Sound output"),
            Page::Project => tr("Project"),
            Page::Bluetooth => tr("Bluetooth"),
        };
        let view = self.quick_view();
        let wlan = &view.wlan;
        let topology = f.sys.topology;
        let outputs = f.outputs.clone();
        let expanded = self.quick_expanded_index();
        let f_expanded_bt = self.flyout.as_ref().and_then(|f| f.expanded.clone());
        let mut t = Tree::new(Role::Window, title, origin);
        for (part, r) in self.quick_parts() {
            let rect = super::a11y::to_px(origin, scale, r);
            let nid = part_node(part);
            let node = match part {
                Part::Tile(i) => {
                    let Some(tile) = view.tiles.get(i) else { continue };
                    let name = match &tile.detail {
                        Some(d) => format!("{}, {d}", tile.kind.label()),
                        None => tile.kind.label().to_string(),
                    };
                    let toggles = !matches!(tile.kind, TileKind::EnergySaver | TileKind::Accessibility | TileKind::Project);
                    let n = Node::new(nid, if toggles { Role::ToggleButton } else { Role::Button }, name, rect).disabled(!tile.available);
                    let n = Node { focusable: true, invoke: !toggles, ..n };
                    if toggles {
                        n.with_toggle(tile.on)
                    } else {
                        n
                    }
                }
                Part::TileChevron(i) => {
                    let label = view.tiles.get(i).map(|t| t.kind.label()).unwrap_or("");
                    Node::button(nid, format!("{label} settings"), rect)
                }
                Part::VolumeIcon => {
                    let muted = view.volume.is_some_and(|v| v.muted);
                    Node::new(nid, Role::ToggleButton, tr("Mute"), rect).with_toggle(muted).with_focus(false)
                }
                Part::VolumeTrack => {
                    let v = view.volume.map(|v| v.level).unwrap_or(0.0);
                    Node::new(nid, Role::Slider, tr("Volume"), rect)
                        .with_range((v * 100.0).round() as f64, 0.0, 100.0, 2.0)
                        .with_focus(false)
                }
                Part::VolumeChevron => Node::button(nid, tr("Select a sound output"), rect),
                Part::BrightnessTrack => {
                    let v = view.brightness.unwrap_or(0.0);
                    Node::new(nid, Role::Slider, tr("Brightness"), rect)
                        .with_range((v * 100.0).round() as f64, 0.0, 100.0, 2.0)
                        .with_focus(false)
                }
                Part::Settings => Node::button(nid, tr("All settings"), rect),
                Part::Edit => Node::button(nid, tr("Edit quick settings"), rect),
                Part::Cast => Node::button(nid, tr("Project"), rect),
                Part::Power => Node::button(nid, tr("Power"), rect).with_expanded(false),
                Part::Battery => {
                    let Some(b) = view.battery else { continue };
                    let pct = b.percent.map(|p| format!("{p}%")).unwrap_or_else(|| tr("unknown").into());
                    let name = if b.plugged_in {
                        tr_fmt("Battery {pct}, plugged in", &[("pct", &pct)])
                    } else {
                        tr_fmt("Battery {pct}", &[("pct", &pct)])
                    };
                    Node::button(nid, name, rect)
                }
                Part::MediaPrev => Node::button(nid, tr("Previous track"), rect),
                Part::MediaToggle => {
                    let playing = view.media.as_ref().is_some_and(|m| m.playing);
                    let name = match view.media.as_ref() {
                        Some(m) => {
                            let args: [(&str, &dyn std::fmt::Display); 3] =
                                [("title", &m.title), ("artist", &m.artist), ("app", &view.media_app)];
                            if playing {
                                tr_fmt("Pause {title} by {artist} in {app}", &args)
                            } else {
                                tr_fmt("Play {title} by {artist} in {app}", &args)
                            }
                        }
                        None => (if playing { tr("Pause") } else { tr("Play") }).to_owned(),
                    };
                    Node::button(nid, name, rect)
                }
                Part::MediaNext => Node::button(nid, tr("Next track"), rect),
                Part::Back => Node::button(nid, tr("Back"), rect),
                Part::Switch => {
                    let (name, on) = if page == Page::Bluetooth { (tr("Bluetooth"), view.bt_on) } else { ("Wi-Fi", view.wifi_on) };
                    Node::new(nid, Role::ToggleButton, name, rect).with_toggle(on == Some(true)).with_focus(false)
                }
                Part::More => {
                    let name = match page {
                        Page::Wifi => tr("More Wi-Fi settings"),
                        Page::Sound => tr("More sound settings"),
                        Page::Bluetooth => tr("More Bluetooth settings"),
                        _ => tr("More display settings"),
                    };
                    Node::button(nid, name, rect)
                }
                Part::Password => Node::new(nid, Role::Edit, tr("Network security key"), rect).with_value("", true).with_focus(true),
                Part::Row(i) => match page {
                    Page::Wifi => {
                        let Some(n) = wlan.networks.get(i) else { continue };
                        let name =
                            format!("{}, {}, signal {}%", n.name, security_text(n.security, n.connected, n.profile.is_some()), n.signal);
                        Node::item(nid, Role::ListItem, name, rect).with_expanded(expanded == Some(i))
                    }
                    Page::Sound => {
                        let Some(o) = outputs.get(i) else { continue };
                        Node::item(nid, Role::ListItem, o.name.clone(), rect).with_selected(o.default)
                    }
                    Page::Project if i >= 4 => {
                        let Some(d) = view.bt.displays.get(i - 4) else { continue };
                        let what = if d.connected { "wireless display, connected" } else { "wireless display" };
                        Node::item(nid, Role::ListItem, format!("{}, {what}", d.name), rect)
                    }
                    Page::Bluetooth => {
                        let Some(d) = view.bt.devices.get(i) else { continue };
                        Node::item(nid, Role::ListItem, format!("{}, {}", d.name, d.status()), rect)
                            .with_expanded(f_expanded_bt.as_deref() == Some(d.id.as_bytes()))
                    }
                    Page::Project => {
                        let tp = Topology::ALL[i.min(3)];
                        Node::item(nid, Role::ListItem, tp.label(), rect).with_selected(topology == Some(tp))
                    }
                    Page::Main => continue,
                },
                Part::RowButton(i) | Part::RowButton2(i) if page == Page::Bluetooth => {
                    let k = usize::from(matches!(part, Part::RowButton2(_)));
                    let Some(d) = view.bt.devices.get(i) else { continue };
                    let Some(a) = d.actions().get(k).copied() else { continue };
                    Node::button(nid, format!("{} {}", a.label(), d.name), rect)
                }
                Part::RowButton2(_) => continue,
                Part::RowButton(i) => {
                    let connected = wlan.networks.get(i).is_some_and(|n| n.connected);
                    Node::button(nid, if connected { tr("Disconnect") } else { tr("Connect") }, rect)
                }
            };
            t.add(0, node);
        }
        Some(t)
    }

    pub fn quick_a11y_act(&mut self, node: u32, action: wex_core::a11y::Action) {
        use wex_core::a11y::Action;
        let Some(part) = node_part(node) else { return };
        let Some((_, r)) = self.quick_parts().into_iter().find(|(p, _)| *p == part) else { return };
        match (action, part) {
            (Action::SetRange(v), Part::VolumeTrack) => self.flyout_set_level((v / 100.0) as f32),
            (Action::SetRange(v), Part::BrightnessTrack) => self.set_brightness((v / 100.0) as f32),
            (Action::SetValue(text), Part::Password) => {
                if let Some(tb) = self.flyout.as_mut().and_then(|f| f.password.as_mut()) {
                    tb.edit.set_text(&text);
                }
                self.refresh_flyout();
            }
            (_, Part::VolumeTrack | Part::BrightnessTrack | Part::Password) => {}
            (Action::Invoke | Action::Toggle | Action::Select | Action::Expand | Action::Collapse, _) => {
                self.quick_click(part, Point::new(r.x + r.w / 2.0, r.y + r.h / 2.0))
            }
            _ => {}
        }
    }
}

/// Touch: drag to scroll, sliders left to the mouse a touch becomes.
impl Shell {
    pub(super) fn flyout_touch_drags(&self, at: Point) -> bool {
        matches!(self.hit_quick(at), Some(Part::VolumeTrack | Part::BrightnessTrack))
    }

    /// Scroll the list by a finger's `dy` (DIPs). False if nothing moved.
    pub(super) fn flyout_touch_scroll(&mut self, dy: f32) -> bool {
        let before = self.flyout.as_ref().map(|f| f.scroll);
        self.quick_scroll(dy / 48.0);
        self.flyout.as_ref().map(|f| f.scroll) != before
    }
}
