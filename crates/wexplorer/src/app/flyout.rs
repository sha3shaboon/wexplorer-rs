//! The volume flyout: mute button, slider and level, opened from the
//! volume indicator.

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTONEAREST};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, SetFocus, VIRTUAL_KEY, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_LEFT, VK_RIGHT, VK_SPACE, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::config::Edge;
use wex_core::geom::PxRect;
use wex_core::{Point, Rect};
use wex_win::backdrop;
use wex_win::gfx::{Align, Surface, TextStyle};
use wex_win::util::{loword, x_of, y_of};
use wex_win::window::{self, CreateSpec};

use super::indicators::volume_glyph;
use super::log;
use super::shell::{self, Shell, CLASS_FLYOUT};

const W: f32 = 320.0;
const H: f32 = 72.0;
const STEP: f32 = 0.02;

pub struct Flyout {
    pub hwnd: HWND,
    surface: Surface,
    dragging: bool,
}

/// Parts of the flyout, in DIPs.
struct Parts {
    mute: Rect,
    track: Rect,
    value: Rect,
}

fn parts() -> Parts {
    Parts {
        mute: Rect::new(14.0, 18.0, 36.0, 36.0),
        track: Rect::new(64.0, 26.0, W - 64.0 - 62.0, 20.0),
        value: Rect::new(W - 56.0, 18.0, 44.0, 36.0),
    }
}

/// Slider position → level (0..=1).
pub fn level_at(x: f32, track: Rect) -> f32 {
    if track.w <= 0.0 {
        return 0.0;
    }
    ((x - track.x) / track.w).clamp(0.0, 1.0)
}

impl Shell {
    pub fn flyout_is_open(&self) -> bool {
        self.flyout.is_some()
    }

    /// Open the volume flyout above (or below) `anchor`, in screen pixels.
    pub fn open_volume_flyout(&mut self, anchor: PxRect) {
        self.close_menu();
        self.close_flyout();
        let center = ((anchor.left + anchor.right) / 2, anchor.top);
        let Some(mon) = window::monitor_info(unsafe { MonitorFromPoint(POINT { x: center.0, y: center.1 }, MONITOR_DEFAULTTONEAREST) })
        else {
            return;
        };
        let s = mon.dpi as f32 / 96.0;
        let (w, h) = ((W * s).ceil() as i32, (H * s).ceil() as i32);
        let gap = (8.0 * s) as i32;
        let y = match self.cfg.taskbar.position {
            Edge::Bottom => self.taskbar.rect.top - gap - h,
            Edge::Top => self.taskbar.rect.bottom + gap,
        };
        let x = (anchor.right - w).clamp(mon.bounds.left + gap, (mon.bounds.right - gap - w).max(mon.bounds.left));
        let rect = PxRect::new(x, y, x + w, y + h);
        let hwnd = match window::create_window(&CreateSpec {
            class: CLASS_FLYOUT,
            title: "Volume",
            style: WS_POPUP,
            ex_style: WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP,
            rect,
            owner: None,
        }) {
            Ok(h) => h,
            Err(e) => {
                log::error(&format!("flyout window: {e}"));
                return;
            }
        };
        let surface = match Surface::new(&self.gfx, hwnd, w as u32, h as u32, mon.dpi) {
            Ok(s) => s,
            Err(e) => {
                log::error(&format!("flyout surface: {e}"));
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                return;
            }
        };
        backdrop::round_corners(hwnd, false);
        backdrop::apply(hwnd, self.cfg.taskbar.backdrop, self.cfg.theme.menu_background);
        self.flyout = Some(Flyout { hwnd, surface, dragging: false });
        self.paint_flyout();
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
            let _ = SetFocus(Some(hwnd));
        }
    }

    pub fn close_flyout(&mut self) -> bool {
        match self.flyout.take() {
            Some(f) => {
                unsafe {
                    let _ = DestroyWindow(f.hwnd);
                }
                true
            }
            None => false,
        }
    }

    pub fn refresh_flyout(&self) {
        if let Some(f) = &self.flyout {
            shell::invalidate(f.hwnd);
        }
    }

    fn paint_flyout(&mut self) {
        let vol = self.indicators.as_ref().and_then(|i| i.volume);
        let font = self.indicators.as_ref().map(|i| i.glyph_font.clone()).unwrap_or_else(|| "Segoe MDL2 Assets".into());
        let Some(f) = &mut self.flyout else { return };
        shell::validate_paint(f.hwnd);
        let theme = &self.cfg.theme;
        let p_ = parts();
        let r = f.surface.draw(|p| {
            p.fill_rect(Rect::new(0.0, 0.0, W, H), theme.menu_background);
            p.stroke_round(Rect::new(0.0, 0.0, W, H), 8.0, theme.menu_border, 1.0);
            let glyph_st = TextStyle::new(&font, 18.0).align(Align::Center);
            let text_st = TextStyle::new(&theme.font_family, theme.font_size + 2.0).align(Align::Center);
            let Some(v) = vol else {
                p.fill_round(p_.mute, 6.0, theme.menu_hover);
                p.text("\u{E74F}", p_.mute, &glyph_st, theme.foreground_dim);
                p.text(
                    "No audio output device",
                    Rect::new(p_.track.x, 18.0, W - p_.track.x - 12.0, 36.0),
                    &TextStyle::new(&theme.font_family, theme.font_size),
                    theme.foreground_dim,
                );
                return;
            };
            p.fill_round(p_.mute, 6.0, theme.menu_hover);
            let g = if v.muted { 0xE74F } else { volume_glyph(v.level) };
            p.text(&char::from_u32(g).unwrap_or('?').to_string(), p_.mute, &glyph_st, theme.foreground);
            // Track, filled part, thumb.
            let t = p_.track;
            let cy = t.y + t.h / 2.0;
            p.fill_round(Rect::new(t.x, cy - 2.0, t.w, 4.0), 2.0, theme.foreground_dim.with_alpha(0.35));
            let fill = if v.muted { theme.foreground_dim } else { theme.accent };
            let tx = t.x + t.w * v.level;
            p.fill_round(Rect::new(t.x, cy - 2.0, (tx - t.x).max(0.0), 4.0), 2.0, fill);
            p.fill_circle(tx, cy, 9.0, theme.menu_background.with_alpha(1.0));
            p.fill_circle(tx, cy, 9.0, theme.foreground.with_alpha(0.15));
            p.fill_circle(tx, cy, 5.0, fill);
            p.text(&format!("{}", (v.level * 100.0).round() as u32), p_.value, &text_st, theme.foreground);
        });
        if let Err(e) = r {
            self.render_failed("flyout", &e);
        }
    }

    fn flyout_set_level(&mut self, level: f32) {
        if let Some(ind) = &mut self.indicators {
            ind.set_volume(level);
        }
        self.refresh_flyout();
        self.taskbar.invalidate();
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

    pub fn flyout_message(&mut self, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        if self.flyout.as_ref().map(|f| f.hwnd) != Some(hwnd) {
            return None;
        }
        let scale = self.flyout.as_ref().map(|f| f.surface.scale()).unwrap_or(1.0);
        let pt = Point::new(x_of(lp) as f32 / scale, y_of(lp) as f32 / scale);
        let p_ = parts();
        match msg {
            WM_PAINT => self.paint_flyout(),
            WM_LBUTTONDOWN => {
                if p_.mute.contains(pt) {
                    self.toggle_mute();
                } else if p_.track.inset(-8.0, -10.0).contains(pt) {
                    if let Some(f) = &mut self.flyout {
                        f.dragging = true;
                    }
                    unsafe { SetCapture(hwnd) };
                    self.flyout_set_level(level_at(pt.x, p_.track));
                }
            }
            WM_MOUSEMOVE => {
                if self.flyout.as_ref().is_some_and(|f| f.dragging) {
                    self.flyout_set_level(level_at(pt.x, p_.track));
                }
            }
            WM_LBUTTONUP => {
                if let Some(f) = &mut self.flyout {
                    f.dragging = false;
                }
                unsafe {
                    let _ = ReleaseCapture();
                }
            }
            WM_MOUSEWHEEL => {
                let delta = (wp.0 >> 16) as u16 as i16 as f32 / 120.0;
                self.volume_step(delta * STEP);
            }
            WM_KEYDOWN => match VIRTUAL_KEY(wp.0 as u16) {
                VK_ESCAPE => {
                    self.close_flyout();
                }
                VK_LEFT | VK_DOWN => self.volume_step(-STEP),
                VK_RIGHT | VK_UP => self.volume_step(STEP),
                VK_HOME => self.flyout_set_level(0.0),
                VK_END => self.flyout_set_level(1.0),
                VK_SPACE => self.toggle_mute(),
                _ => {}
            },
            WM_ACTIVATE if loword(wp) == WA_INACTIVE => {
                self.close_flyout();
            }
            _ => return None,
        }
        Some(LRESULT(0))
    }
}
