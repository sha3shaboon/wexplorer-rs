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
use wex_core::quick::{self, QuickLayout, QuickMetrics, TileKind, TileState};
use wex_core::wifi::Security;
use wex_core::{Color, Point, Rect};
use wex_win::audio::{Output, VolumeState};
use wex_win::backdrop;
use wex_win::gfx::{Align, Painter, Surface, TextStyle, Weight};
use wex_win::textbox::{TextBox, TextInput};
use wex_win::util::{loword, x_of, y_of, WM_MOUSELEAVE};
use wex_win::window::{self, CreateSpec};

use super::indicators::{battery_glyph, volume_glyph, BatteryState};
use super::launch::Origin;
use super::log;
use super::media::{MediaCmd, MediaSnapshot};
use super::motion::OpenMotion;
use super::shell::{self, Shell, CLASS_FLYOUT, TIMER_CARET};
use super::sysset::{self, Topology};
use super::wlan::WlanSnapshot;

const STEP: f32 = 0.02;
const HEADER_H: f32 = 56.0;
const FOOTER_H: f32 = 48.0;
const ROW_H: f32 = 56.0;
const MEDIA_H: f32 = 92.0;
const PAGE_MIN_H: f32 = 420.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Main,
    Wifi,
    Sound,
    Project,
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
    Password,
    More,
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
}

/// Everything a paint shows, gathered before the flyout is borrowed.
struct View {
    tiles: Vec<TileState>,
    volume: Option<VolumeState>,
    brightness: Option<f32>,
    media: Option<MediaSnapshot>,
    media_app: String,
    battery: Option<BatteryState>,
    wlan: WlanSnapshot,
    wifi_on: Option<bool>,
    glyph_font: String,
}

struct MainLayout {
    q: QuickLayout,
    media: Option<Rect>,
}

fn main_layout(v: &View) -> MainLayout {
    let kinds: Vec<TileKind> = v.tiles.iter().map(|t| t.kind).collect();
    let mut q = quick::quick_layout(&kinds, true, true, v.brightness.is_some(), &QuickMetrics::default());
    let media = v.media.as_ref().map(|_| {
        let m = QuickMetrics::default();
        let r = Rect::new(m.pad, q.footer.y - 4.0, q.width - 2.0 * m.pad, MEDIA_H);
        let shift = MEDIA_H + 12.0;
        q.footer.y += shift;
        q.settings.y += shift;
        q.height += shift;
        r
    });
    MainLayout { q, media }
}

fn media_buttons(card: Rect) -> [Rect; 3] {
    let y = card.bottom() - 40.0;
    let cx = card.x + card.w / 2.0;
    [Rect::new(cx - 66.0, y, 36.0, 32.0), Rect::new(cx - 18.0, y, 36.0, 32.0), Rect::new(cx + 30.0, y, 36.0, 32.0)]
}

fn battery_rect(q: &QuickLayout) -> Rect {
    Rect::new(14.0, q.footer.y + 8.0, 120.0, q.footer.h - 16.0)
}

/// A row of a list page, with the parts an open row adds.
struct RowGeom {
    index: usize,
    rect: Rect,
    password: Option<Rect>,
    button: Option<Rect>,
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
        let rect = Rect::new(0.0, y, width, h);
        if rect.bottom() > HEADER_H && rect.y < bottom {
            out.push(RowGeom { index: i, rect, password, button });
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
    let alpha = if enabled { 1.0 } else { 0.4 };
    let cy = r.y + r.h / 2.0;
    if on {
        p.fill_round(r, r.h / 2.0, theme.accent.with_alpha(alpha));
        p.fill_circle(r.right() - r.h / 2.0, cy, r.h / 2.0 - 4.0, on_color(theme.accent).with_alpha(alpha));
    } else {
        p.stroke_round(r, r.h / 2.0, theme.foreground_dim.with_alpha(alpha), 1.0);
        p.fill_circle(r.x + r.h / 2.0, cy, r.h / 2.0 - 5.0, theme.foreground_dim.with_alpha(alpha));
    }
}

fn draw_slider(p: &mut Painter, t: Rect, level: f32, active: bool, theme: &Theme) {
    let cy = t.y + t.h / 2.0;
    p.fill_round(Rect::new(t.x, cy - 2.0, t.w, 4.0), 2.0, theme.foreground_dim.with_alpha(0.35));
    let fill = if active { theme.accent } else { theme.foreground_dim };
    let tx = t.x + t.w * level.clamp(0.0, 1.0);
    p.fill_round(Rect::new(t.x, cy - 2.0, (tx - t.x).max(0.0), 4.0), 2.0, fill);
    p.fill_circle(tx, cy, 10.0, theme.menu_background.with_alpha(1.0));
    p.fill_circle(tx, cy, 10.0, theme.foreground.with_alpha(0.12));
    p.fill_circle(tx, cy, 6.0, fill);
}

fn security_text(sec: Security, connected: bool, saved: bool) -> String {
    let s = match sec {
        Security::Open => "Open",
        Security::Unsupported => "Not supported here",
        _ => "Secured",
    };
    if connected {
        format!("Connected, {}", s.to_lowercase())
    } else if saved {
        format!("{s}, saved")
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
        let anchor = anchor.unwrap_or(PxRect::new(tb.right - 1, tb.top, tb.right, tb.bottom));
        let center = ((anchor.left + anchor.right) / 2, (tb.top + tb.bottom) / 2);
        let Some(mon) = window::monitor_info(unsafe { MonitorFromPoint(POINT { x: center.0, y: center.1 }, MONITOR_DEFAULTTONEAREST) })
        else {
            return;
        };
        let s = mon.dpi as f32 / 96.0;
        let gap = (12.0 * s) as i32;
        let right = (anchor.right + (4.0 * s) as i32).min(mon.bounds.right - gap);
        let edge_y = match self.cfg.taskbar.position {
            Edge::Bottom => tb.top - gap,
            Edge::Top => tb.bottom + gap,
        };
        let w = (QuickMetrics::default().width * s).ceil() as i32;
        let rect = PxRect::new(right - w, edge_y - 10, right, edge_y);
        let hwnd = match window::create_window(&CreateSpec {
            class: CLASS_FLYOUT,
            title: "Quick settings",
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
            Ok(s) => s,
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
        });
        self.refresh_sys_state();
        self.quick_page(page);
        if let Some(f) = &self.flyout {
            self.motion().open(&f.surface, OpenMotion::Rise);
        }
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
            let _ = SetFocus(Some(hwnd));
        }
        log::info(&format!("quick settings open in {:.1} ms", t0.elapsed().as_secs_f64() * 1000.0));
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
        match self.flyout.take() {
            Some(f) => {
                unsafe {
                    let _ = KillTimer(Some(f.hwnd), TIMER_CARET);
                    let _ = DestroyWindow(f.hwnd);
                }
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
            let s = f.dpi as f32 / 96.0;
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
        let outputs = if page == Page::Sound { wex_win::audio::outputs() } else { Vec::new() };
        if page == Page::Wifi {
            if let Some(b) = &self.quick.backends {
                b.wlan.scan();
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

    fn quick_view(&self) -> View {
        let b = self.quick.backends.as_ref();
        let radios = b.map(|b| b.radios.snapshot()).unwrap_or_default();
        let wlan = b.map(|b| b.wlan.snapshot()).unwrap_or_default();
        let brightness = b.and_then(|b| b.brightness.snapshot().level);
        let media = b.and_then(|b| b.media.as_ref()).and_then(|m| m.snapshot());
        let sys = self.flyout.as_ref().map(|f| f.sys).unwrap_or_default();
        let connected = wlan.networks.iter().find(|n| n.connected).map(|n| n.name.clone());
        let tiles = quick::tiles_from_config(&self.cfg.quick.tiles)
            .into_iter()
            .map(|kind| {
                let (on, available, detail) = match kind {
                    TileKind::Wifi => (
                        radios.wifi == Some(true),
                        radios.wifi.is_some() || wlan.adapter,
                        if radios.wifi == Some(true) { connected.clone() } else { None },
                    ),
                    TileKind::Bluetooth => (radios.bluetooth == Some(true), radios.bluetooth.is_some(), None),
                    TileKind::Airplane => (radios.airplane == Some(true), radios.airplane.is_some(), None),
                    TileKind::NightLight => (sys.night == Some(true), true, None),
                    TileKind::DarkMode => (sys.dark == Some(true), sys.dark.is_some(), None),
                    TileKind::Focus => (self.quick.focus, true, None),
                    TileKind::EnergySaver => (sys.saver, true, None),
                    TileKind::Project | TileKind::Accessibility => (false, true, None),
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
            glyph_font: ind.map(|i| i.glyph_font.clone()).unwrap_or_else(|| "Segoe MDL2 Assets".into()),
        }
    }

    fn paint_flyout(&mut self) {
        let view = self.quick_view();
        let theme = self.cfg.theme.clone();
        let Some(f) = &mut self.flyout else { return };
        shell::validate_paint(f.hwnd);
        let (w, h) = f.surface.size_dip();
        let page = f.page;
        let hover = f.hover;
        let scroll = f.scroll;
        let expanded = f.expanded.clone();
        let caret_on = f.caret_on;
        let outputs = f.outputs.clone();
        let topology = f.sys.topology;
        let password = &mut f.password;
        let r = f.surface.draw(|p| {
            p.fill_rect(Rect::new(0.0, 0.0, w, h), theme.menu_background);
            let g = |size: f32| TextStyle::new(&view.glyph_font, size).align(Align::Center);
            let text = TextStyle::new(&theme.font_family, theme.font_size);
            let small = TextStyle::new(&theme.font_family, theme.font_size - 1.0);
            let hover_bg = theme.foreground.with_alpha(0.06);
            let hover_on = |part: Part| hover == Some(part);
            match page {
                Page::Main => {
                    let l = main_layout(&view);
                    for (i, (t, r)) in view.tiles.iter().zip(&l.q.tiles).enumerate() {
                        let alpha = if t.available { 1.0 } else { 0.4 };
                        let (bg, fg) = if t.on && t.available {
                            let a = if hover_on(Part::Tile(i)) || hover_on(Part::TileChevron(i)) {
                                theme.accent.mix(Color::WHITE, 0.12)
                            } else {
                                theme.accent
                            };
                            (a, on_color(theme.accent))
                        } else {
                            let base = theme.foreground.with_alpha(if hover_on(Part::Tile(i)) || hover_on(Part::TileChevron(i)) {
                                0.1
                            } else {
                                0.05
                            });
                            (base, theme.foreground.with_alpha(alpha))
                        };
                        p.fill_round(r.button, 6.0, bg);
                        if !(t.on && t.available) {
                            p.stroke_round(r.button, 6.0, theme.menu_border, 1.0);
                        }
                        p.text(&glyph(t.kind.glyph()), r.main, &g(16.0), fg);
                        if let Some(c) = r.chevron {
                            p.line(c.x, c.y + 12.0, c.x, c.bottom() - 12.0, fg.with_alpha(0.3), 1.0);
                            p.text(&glyph(0xE76C), c, &g(11.0), fg);
                        }
                        let label = t.detail.clone().unwrap_or_else(|| t.kind.label().to_owned());
                        p.text(&label, r.label, &small.clone().align(Align::Center), theme.foreground.with_alpha(alpha));
                    }
                    if let (Some(row), Some(level)) = (l.q.brightness, view.brightness) {
                        p.text(&glyph(0xE706), row.icon, &g(16.0), theme.foreground);
                        draw_slider(p, row.track, level, true, &theme);
                    }
                    if let Some(row) = l.q.volume {
                        if hover_on(Part::VolumeIcon) {
                            p.fill_round(row.icon, 6.0, hover_bg);
                        }
                        match view.volume {
                            Some(v) => {
                                let code = if v.muted { 0xE74F } else { volume_glyph(v.level) };
                                p.text(&glyph(code), row.icon, &g(16.0), theme.foreground);
                                draw_slider(p, row.track, v.level, !v.muted, &theme);
                            }
                            None => {
                                p.text(&glyph(0xE74F), row.icon, &g(16.0), theme.foreground_dim);
                                p.text("No audio output device", row.track, &text, theme.foreground_dim);
                            }
                        }
                        if let Some(c) = row.chevron {
                            if hover_on(Part::VolumeChevron) {
                                p.fill_round(c, 6.0, hover_bg);
                            }
                            p.text(&glyph(0xE76C), c, &g(11.0), theme.foreground);
                        }
                    }
                    if let (Some(card), Some(m)) = (l.media, &view.media) {
                        p.fill_round(card, 8.0, theme.foreground.with_alpha(0.05));
                        p.stroke_round(card, 8.0, theme.menu_border, 1.0);
                        p.text(&view.media_app, Rect::new(card.x + 12.0, card.y + 6.0, card.w - 24.0, 18.0), &small, theme.foreground_dim);
                        let title = if m.title.is_empty() { "Unknown title" } else { &m.title };
                        let st = TextStyle::new(&theme.font_family, theme.font_size + 1.0).weight(Weight::SemiBold);
                        p.text(title, Rect::new(card.x + 12.0, card.y + 24.0, card.w - 24.0, 20.0), &st, theme.foreground);
                        if !m.artist.is_empty() {
                            p.text(&m.artist, Rect::new(card.x + 12.0, card.y + 42.0, card.w - 24.0, 16.0), &small, theme.foreground_dim);
                        }
                        let b = media_buttons(card);
                        let items = [
                            (b[0], 0xE892, m.can_prev, Part::MediaPrev),
                            (b[1], if m.playing { 0xE769 } else { 0xE768 }, m.can_toggle, Part::MediaToggle),
                            (b[2], 0xE893, m.can_next, Part::MediaNext),
                        ];
                        for (r, code, enabled, part) in items {
                            if enabled && hover_on(part) {
                                p.fill_round(r, 6.0, hover_bg);
                            }
                            p.text(
                                &glyph(code),
                                r,
                                &g(14.0),
                                if enabled { theme.foreground } else { theme.foreground_dim.with_alpha(0.5) },
                            );
                        }
                    }
                    // Footer: battery on the left, Settings on the right.
                    p.fill_rect(l.q.footer, theme.foreground.with_alpha(0.03));
                    p.line(0.0, l.q.footer.y, w, l.q.footer.y, theme.menu_border, 1.0);
                    if let Some(b) = view.battery {
                        let br = battery_rect(&l.q);
                        if hover_on(Part::Battery) {
                            p.fill_round(br, 6.0, hover_bg);
                        }
                        p.text(&glyph(battery_glyph(b)), Rect::new(br.x + 4.0, br.y, 24.0, br.h), &g(16.0), theme.foreground);
                        let pct = b.percent.map(|v| format!("{v}%")).unwrap_or_else(|| "Battery".into());
                        p.text(&pct, Rect::new(br.x + 32.0, br.y, br.w - 32.0, br.h), &text, theme.foreground);
                    }
                    if hover_on(Part::Settings) {
                        p.fill_round(l.q.settings, 6.0, hover_bg);
                    }
                    p.text(&glyph(0xE713), l.q.settings, &g(16.0), theme.foreground);
                }
                _ => {
                    let title = match page {
                        Page::Wifi => "Wi-Fi",
                        Page::Sound => "Sound output",
                        _ => "Project",
                    };
                    let back = Rect::new(12.0, 12.0, 32.0, 32.0);
                    if hover_on(Part::Back) {
                        p.fill_round(back, 6.0, hover_bg);
                    }
                    p.text(&glyph(0xE72B), back, &g(14.0), theme.foreground);
                    let st = TextStyle::new(&theme.font_family, theme.font_size + 3.0).weight(Weight::SemiBold);
                    p.text(title, Rect::new(52.0, 12.0, w - 140.0, 32.0), &st, theme.foreground);
                    if page == Page::Wifi {
                        if let Some(on) = view.wifi_on {
                            draw_switch(p, Rect::new(w - 20.0 - 44.0, 18.0, 44.0, 20.0), on, true, &theme);
                        }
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
                                p.text("Wi-Fi is off", Rect::new(20.0, HEADER_H + 8.0, w - 40.0, 24.0), &text, theme.foreground_dim);
                            } else if !view.wlan.adapter {
                                p.text("No Wi-Fi adapter", Rect::new(20.0, HEADER_H + 8.0, w - 40.0, 24.0), &text, theme.foreground_dim);
                            } else if nets.is_empty() {
                                p.text(
                                    "Looking for networks…",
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
                                    "Connecting…".to_owned()
                                } else {
                                    security_text(n.security, n.connected, n.profile.is_some())
                                };
                                p.text(&status, Rect::new(56.0, top.y + 28.0, w - 72.0, 18.0), &small, theme.foreground_dim);
                                if let (Some(pr), Some(tb)) = (row.password, password.as_mut()) {
                                    tb.paint(p, pr, &theme, true, caret_on);
                                }
                                if let Some(b) = row.button {
                                    let label = if n.connected {
                                        "Disconnect"
                                    } else if row.password.is_some() {
                                        "Next"
                                    } else {
                                        "Connect"
                                    };
                                    let enabled = n.security != Security::Unsupported;
                                    let bg = if n.connected { theme.foreground.with_alpha(0.08) } else { theme.accent };
                                    let fg = if n.connected { theme.foreground } else { on_color(theme.accent) };
                                    let a = if enabled { 1.0 } else { 0.4 };
                                    p.fill_round(b, 4.0, bg.with_alpha(bg.a * a));
                                    p.text(label, b, &text.clone().align(Align::Center), fg.with_alpha(a));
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
                        _ => {
                            let shape = vec![(false, false); 4];
                            for row in list_rows(&shape, w, scroll, list_bottom) {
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
                        Page::Wifi => "More Wi-Fi settings",
                        Page::Sound => "More volume settings",
                        _ => "Display settings",
                    };
                    let mr = Rect::new(20.0, footer.y, w - 40.0, footer.h);
                    let c = if hover_on(Part::More) { theme.accent.mix(theme.foreground, 0.3) } else { theme.accent };
                    p.text(more, mr, &text, c);
                }
            }
            p.stroke_round(Rect::new(0.0, 0.0, w, h), 8.0, theme.menu_border, 1.0);
        });
        if let Err(e) = r {
            self.render_failed("quick settings", &e);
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
                if row.icon.contains(pt) {
                    return Some(Part::VolumeIcon);
                }
                if row.chevron.is_some_and(|c| c.contains(pt)) {
                    return Some(Part::VolumeChevron);
                }
                if row.track.inset(-10.0, 0.0).contains(pt) {
                    return Some(Part::VolumeTrack);
                }
            }
            if let (Some(row), Some(_)) = (l.q.brightness, view.brightness) {
                if row.track.inset(-10.0, 0.0).contains(pt) {
                    return Some(Part::BrightnessTrack);
                }
            }
            if let (Some(card), Some(_)) = (l.media, &view.media) {
                let b = media_buttons(card);
                for (r, part) in b.iter().zip([Part::MediaPrev, Part::MediaToggle, Part::MediaNext]) {
                    if r.contains(pt) {
                        return Some(part);
                    }
                }
            }
            if l.q.settings.contains(pt) {
                return Some(Part::Settings);
            }
            if view.battery.is_some() && battery_rect(&l.q).contains(pt) {
                return Some(Part::Battery);
            }
            return None;
        }
        if Rect::new(12.0, 12.0, 32.0, 32.0).contains(pt) {
            return Some(Part::Back);
        }
        if f.page == Page::Wifi && Rect::new(w - 20.0 - 44.0, 14.0, 44.0, 28.0).contains(pt) {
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
            Page::Project => vec![(false, false); 4],
            Page::Main => Vec::new(),
        }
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
        }
        self.refresh_sys_state();
        self.refresh_flyout();
    }

    fn quick_click(&mut self, part: Part, pt: Point) {
        let page = self.flyout.as_ref().map(|f| f.page).unwrap_or(Page::Main);
        let kinds = quick::tiles_from_config(&self.cfg.quick.tiles);
        match part {
            Part::Tile(i) => {
                if let Some(&k) = kinds.get(i) {
                    self.quick_tile(k);
                }
            }
            Part::TileChevron(i) => {
                if kinds.get(i) == Some(&TileKind::Wifi) {
                    self.quick_page(Page::Wifi);
                }
            }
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
                let level = quick::level_at(pt.x, row.track);
                match drag {
                    Drag::Volume => self.flyout_set_level(level),
                    Drag::Brightness => self.set_brightness(level),
                }
            }
            Part::Settings => {
                self.close_flyout();
                self.launch_simple("ms-settings:", "", Origin::Menu);
            }
            Part::Battery => {
                self.close_flyout();
                self.launch_simple("ms-settings:batterysaver", "", Origin::Menu);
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
            Part::Switch => self.quick_tile(TileKind::Wifi),
            Part::More => {
                let target = match page {
                    Page::Wifi => "ms-settings:network-wifi",
                    Page::Sound => "ms-settings:sound",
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
                Page::Project => {
                    sysset::set_topology(Topology::ALL[i.min(3)]);
                    self.refresh_sys_state();
                    self.refresh_flyout();
                }
                Page::Main => {}
            },
            Part::RowButton(i) => self.wifi_button(i),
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
                tb.placeholder = "Enter the network security key".into();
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
                        let level = quick::level_at(pt.x, row.track);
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
        Part::Row(i) => id(4, i),
        Part::RowButton(i) => id(5, i),
    }
}

fn node_part(n: u32) -> Option<Part> {
    let (cat, i) = wex_core::a11y::split_id(n);
    Some(match (cat, i) {
        (1, i) => Part::Tile(i),
        (2, i) => Part::TileChevron(i),
        (4, i) => Part::Row(i),
        (5, i) => Part::RowButton(i),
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
        ]
        .get(k)
        .copied()?,
        _ => return None,
    })
}

impl Shell {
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
            if let (Some(card), Some(_)) = (l.media, &view.media) {
                for (r, p) in media_buttons(card).iter().zip([Part::MediaPrev, Part::MediaToggle, Part::MediaNext]) {
                    out.push((p, *r));
                }
            }
            if view.battery.is_some() {
                out.push((Part::Battery, battery_rect(&l.q)));
            }
            out.push((Part::Settings, l.q.settings));
            return out;
        }
        out.push((Part::Back, Rect::new(12.0, 12.0, 32.0, 32.0)));
        if f.page == Page::Wifi {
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
            Page::Main => "Quick settings",
            Page::Wifi => "Wi-Fi",
            Page::Sound => "Sound output",
            Page::Project => "Project",
        };
        let view = self.quick_view();
        let wlan = &view.wlan;
        let topology = f.sys.topology;
        let outputs = f.outputs.clone();
        let expanded = self.quick_expanded_index();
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
                    Node::new(nid, Role::ToggleButton, "Mute", rect).with_toggle(muted).with_focus(false)
                }
                Part::VolumeTrack => {
                    let v = view.volume.map(|v| v.level).unwrap_or(0.0);
                    Node::new(nid, Role::Slider, "Volume", rect).with_range((v * 100.0).round() as f64, 0.0, 100.0, 2.0).with_focus(false)
                }
                Part::VolumeChevron => Node::button(nid, "Select a sound output", rect),
                Part::BrightnessTrack => {
                    let v = view.brightness.unwrap_or(0.0);
                    Node::new(nid, Role::Slider, "Brightness", rect)
                        .with_range((v * 100.0).round() as f64, 0.0, 100.0, 2.0)
                        .with_focus(false)
                }
                Part::Settings => Node::button(nid, "All settings", rect),
                Part::Battery => {
                    let Some(b) = view.battery else { continue };
                    let pct = b.percent.map(|p| format!("{p}%")).unwrap_or_else(|| "unknown".into());
                    Node::button(nid, format!("Battery {pct}{}", if b.plugged_in { ", plugged in" } else { "" }), rect)
                }
                Part::MediaPrev => Node::button(nid, "Previous track", rect),
                Part::MediaToggle => {
                    let playing = view.media.as_ref().is_some_and(|m| m.playing);
                    let what =
                        view.media.as_ref().map(|m| format!(" {} by {} in {}", m.title, m.artist, view.media_app)).unwrap_or_default();
                    Node::button(nid, format!("{}{what}", if playing { "Pause" } else { "Play" }), rect)
                }
                Part::MediaNext => Node::button(nid, "Next track", rect),
                Part::Back => Node::button(nid, "Back", rect),
                Part::Switch => Node::new(nid, Role::ToggleButton, "Wi-Fi", rect).with_toggle(view.wifi_on == Some(true)).with_focus(false),
                Part::More => {
                    let name = match page {
                        Page::Wifi => "More Wi-Fi settings",
                        Page::Sound => "More sound settings",
                        _ => "More display settings",
                    };
                    Node::button(nid, name, rect)
                }
                Part::Password => Node::new(nid, Role::Edit, "Network security key", rect).with_value("", true).with_focus(true),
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
                    Page::Project => {
                        let tp = Topology::ALL[i.min(3)];
                        Node::item(nid, Role::ListItem, tp.label(), rect).with_selected(topology == Some(tp))
                    }
                    Page::Main => continue,
                },
                Part::RowButton(i) => {
                    let connected = wlan.networks.get(i).is_some_and(|n| n.connected);
                    Node::button(nid, if connected { "Disconnect" } else { "Connect" }, rect)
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
