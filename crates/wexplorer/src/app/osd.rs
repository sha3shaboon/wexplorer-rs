//! Volume and media keys, and the on-screen display they show.
//!
//! Windows turns those keys into `WM_APPCOMMAND`, which reaches the shell
//! through the shell hook (`HSHELL_APPCOMMAND`) when the window in front
//! does not handle it; explorer.exe is the one that changes the volume. In
//! shell mode that is us. In dev mode explorer still does it, so the keys
//! are left alone.

use std::time::Instant;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTONEAREST};
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::config::Edge;
use wex_core::geom::PxRect;
use wex_core::i18n::tr;
use wex_core::Rect;
use wex_win::backdrop;
use wex_win::gfx::{Align, Surface, TextStyle};
use wex_win::window::{self, CreateSpec};

use super::indicators::volume_glyph;
use super::log;
use super::media::MediaCmd;
use super::motion::OpenMotion;
use super::shell::{self, Mode, Shell, CLASS_OSD};

const W: f32 = 220.0;
const H: f32 = 48.0;
const TIMER_HIDE: usize = 1;
const SHOW_MS: u32 = 1600;

const APPCOMMAND_VOLUME_MUTE: u32 = 8;
const APPCOMMAND_VOLUME_DOWN: u32 = 9;
const APPCOMMAND_VOLUME_UP: u32 = 10;
const APPCOMMAND_MEDIA_NEXTTRACK: u32 = 11;
const APPCOMMAND_MEDIA_PREVIOUSTRACK: u32 = 12;
const APPCOMMAND_MEDIA_STOP: u32 = 13;
const APPCOMMAND_MEDIA_PLAY_PAUSE: u32 = 14;
const APPCOMMAND_MEDIA_PLAY: u32 = 46;
const APPCOMMAND_MEDIA_PAUSE: u32 = 47;

#[derive(Debug, Clone, PartialEq)]
pub enum OsdKind {
    Volume {
        level: f32,
        muted: bool,
    },
    Brightness(f32),
    /// A short note with a Material symbol ("Kept on top", "Copied #1A73E8").
    Note(char, String),
}

pub struct Osd {
    pub hwnd: HWND,
    surface: Surface,
    pub kind: OsdKind,
    pub shown: Option<Instant>,
}

impl Shell {
    /// `HSHELL_APPCOMMAND`: true when handled.
    pub fn on_app_command(&mut self, lp: LPARAM) -> bool {
        if self.mode != Mode::Shell || !self.cfg.quick.media_keys {
            return false;
        }
        let cmd = ((lp.0 as u32 >> 16) & 0xFFFF) & !0xF000;
        match cmd {
            APPCOMMAND_VOLUME_UP | APPCOMMAND_VOLUME_DOWN | APPCOMMAND_VOLUME_MUTE => {
                if self.indicators.as_ref().and_then(|i| i.volume).is_none() {
                    return false;
                }
                match cmd {
                    APPCOMMAND_VOLUME_UP => {
                        // A key press unmutes, as in Windows.
                        if self.indicators.as_ref().and_then(|i| i.volume).is_some_and(|v| v.muted) {
                            self.toggle_mute();
                        }
                        self.volume_step(0.02);
                    }
                    APPCOMMAND_VOLUME_DOWN => self.volume_step(-0.02),
                    _ => self.toggle_mute(),
                }
                if let Some(v) = self.indicators.as_ref().and_then(|i| i.volume) {
                    self.show_osd(OsdKind::Volume { level: v.level, muted: v.muted });
                }
                true
            }
            APPCOMMAND_MEDIA_NEXTTRACK
            | APPCOMMAND_MEDIA_PREVIOUSTRACK
            | APPCOMMAND_MEDIA_STOP
            | APPCOMMAND_MEDIA_PLAY_PAUSE
            | APPCOMMAND_MEDIA_PLAY
            | APPCOMMAND_MEDIA_PAUSE => {
                let notify = self.controller;
                let media = self.cfg.quick.media;
                let b = self.quick.ensure_backends(notify, media);
                let Some(m) = &b.media else { return false };
                m.send(match cmd {
                    APPCOMMAND_MEDIA_NEXTTRACK => MediaCmd::Next,
                    APPCOMMAND_MEDIA_PREVIOUSTRACK => MediaCmd::Prev,
                    APPCOMMAND_MEDIA_STOP => MediaCmd::Stop,
                    _ => MediaCmd::TogglePlay,
                });
                true
            }
            _ => false,
        }
    }

    pub fn show_osd(&mut self, kind: OsdKind) {
        if !self.cfg.quick.osd {
            return;
        }
        if self.island_takes_osd() {
            if let Some(o) = &self.quick.osd {
                unsafe {
                    let _ = ShowWindow(o.hwnd, SW_HIDE);
                }
            }
            return self.island_osd(kind);
        }
        if self.quick.osd.is_none() {
            self.create_osd();
        }
        let Some(o) = &mut self.quick.osd else { return };
        o.kind = kind;
        o.shown = Some(Instant::now());
        let hwnd = o.hwnd;
        self.position_osd();
        self.paint_osd();
        // Only when it appears: repeated key presses just update it.
        if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
            if let Some(o) = &self.quick.osd {
                self.motion().open(&o.surface, OpenMotion::Fade);
            }
        }
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            SetTimer(Some(hwnd), TIMER_HIDE, SHOW_MS, None);
        }
    }

    pub fn osd_visible(&self) -> bool {
        self.quick.osd.as_ref().is_some_and(|o| o.shown.is_some())
    }

    fn create_osd(&mut self) {
        let hwnd = match window::create_window(&CreateSpec {
            class: CLASS_OSD,
            title: tr("Volume"),
            style: WS_POPUP,
            ex_style: WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED | WS_EX_NOREDIRECTIONBITMAP,
            rect: PxRect::new(0, 0, W as i32, H as i32),
            owner: None,
        }) {
            Ok(h) => h,
            Err(e) => {
                log::error(&format!("OSD window: {e}"));
                return;
            }
        };
        unsafe {
            let _ = SetLayeredWindowAttributes(hwnd, Default::default(), 255, LWA_ALPHA);
        }
        let dpi = window::primary_monitor().map(|m| m.dpi).unwrap_or(96);
        let s = wex_win::gfx::ui_scale(dpi);
        let surface = match Surface::new(&self.gfx, hwnd, (W * s).ceil() as u32, (H * s).ceil() as u32, dpi) {
            Ok(mut s) => {
                s.set_label("osd");
                s
            }
            Err(e) => {
                log::error(&format!("OSD surface: {e}"));
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                return;
            }
        };
        backdrop::round_corners(hwnd, false);
        backdrop::apply(hwnd, self.cfg.taskbar.backdrop, self.cfg.theme.menu_background, self.cfg.theme.tokens.dark);
        self.quick.osd = Some(Osd { hwnd, surface, kind: OsdKind::Brightness(0.0), shown: None });
    }

    fn position_osd(&mut self) {
        let tb = self.taskbar.rect;
        let Some(mon) = window::monitor_info(unsafe {
            MonitorFromPoint(POINT { x: (tb.left + tb.right) / 2, y: (tb.top + tb.bottom) / 2 }, MONITOR_DEFAULTTONEAREST)
        }) else {
            return;
        };
        let Some(o) = &mut self.quick.osd else { return };
        let s = wex_win::gfx::ui_scale(mon.dpi);
        let (w, h) = ((W * s).ceil() as i32, (H * s).ceil() as i32);
        if o.surface.size_px() != (w as u32, h as u32) {
            let _ = o.surface.resize(w as u32, h as u32, mon.dpi);
        }
        let gap = (24.0 * s) as i32;
        let (x, y) = match self.taskbar.edge {
            Edge::Bottom => ((mon.bounds.left + mon.bounds.right - w) / 2, tb.top - gap - h),
            Edge::Top => ((mon.bounds.left + mon.bounds.right - w) / 2, tb.bottom + gap),
            // A side taskbar: low in the middle of the screen, as with none.
            Edge::Left | Edge::Right => ((mon.work.left + mon.work.right - w) / 2, mon.work.bottom - gap - h),
        };
        unsafe {
            let _ = SetWindowPos(o.hwnd, Some(HWND_TOPMOST), x, y, w, h, SWP_NOACTIVATE);
        }
    }

    fn paint_osd(&mut self) {
        let theme = self.cfg.theme.clone();
        let glyph_font = self.indicators.as_ref().map(|i| i.glyph_font.clone()).unwrap_or_else(|| "Segoe MDL2 Assets".into());
        let Some(o) = &mut self.quick.osd else { return };
        shell::validate_paint(o.hwnd);
        let kind = o.kind.clone();
        let r = o.surface.draw(|p| {
            p.glass_surface(Rect::new(0.0, 0.0, W, H), &theme);
            if let OsdKind::Note(symbol, text) = &kind {
                p.text(&symbol.to_string(), Rect::new(10.0, 0.0, 36.0, H), &super::mat::sym(20.0), theme.accent);
                let st = TextStyle::new(&theme.font_family, wex_core::design::ty::snap(theme.font_size + 1.0));
                p.text(text, Rect::new(52.0, 0.0, W - 60.0, H), &st, theme.foreground);
                p.stroke_round(Rect::new(0.0, 0.0, W, H), 8.0, theme.menu_border, 1.0);
                return;
            }
            let (code, level, active) = match kind {
                OsdKind::Volume { level, muted } => (if muted { 0xE74F } else { volume_glyph(level) }, level, !muted),
                OsdKind::Brightness(l) => (0xE706, l, true),
                OsdKind::Note(..) => return,
            };
            let g = TextStyle::new(&glyph_font, 16.0).align(Align::Center);
            p.text(&char::from_u32(code).unwrap_or('?').to_string(), Rect::new(8.0, 0.0, 36.0, H), &g, theme.foreground);
            let t = Rect::new(52.0, H / 2.0 - 2.0, W - 52.0 - 52.0, 4.0);
            p.fill_round(t, 2.0, theme.foreground_dim.with_alpha(0.35));
            let fill = if active { theme.accent } else { theme.foreground_dim };
            p.fill_round(Rect::new(t.x, t.y, t.w * level.clamp(0.0, 1.0), t.h), 2.0, fill);
            let st = TextStyle::new(&theme.font_family, wex_core::design::ty::snap(theme.font_size + 1.0)).align(Align::Center);
            p.text(&format!("{}", (level * 100.0).round() as u32), Rect::new(W - 48.0, 0.0, 40.0, H), &st, theme.foreground);
            p.stroke_round(Rect::new(0.0, 0.0, W, H), 8.0, theme.menu_border, 1.0);
        });
        if let Err(e) = r {
            self.render_failed("OSD", &e);
        }
    }

    pub fn osd_message(&mut self, hwnd: HWND, msg: u32, wp: WPARAM, _lp: LPARAM) -> Option<LRESULT> {
        if self.quick.osd.as_ref().map(|o| o.hwnd) != Some(hwnd) {
            return None;
        }
        match msg {
            WM_PAINT => self.paint_osd(),
            WM_NCHITTEST => return Some(LRESULT(HTTRANSPARENT as isize)),
            WM_TIMER if wp.0 == TIMER_HIDE => {
                unsafe {
                    let _ = KillTimer(Some(hwnd), TIMER_HIDE);
                    let _ = ShowWindow(hwnd, SW_HIDE);
                }
                if let Some(o) = &mut self.quick.osd {
                    o.shown = None;
                    super::startmenu::blank(&mut o.surface);
                }
            }
            _ => return None,
        }
        Some(LRESULT(0))
    }
}

impl Shell {
    pub fn osd_a11y(&mut self) -> Option<wex_core::a11y::Tree> {
        use wex_core::a11y::{id, Node, Role, Tree};
        let o = self.quick.osd.as_ref()?;
        let origin = wex_win::window::window_rect(o.hwnd);
        let (name, level) = match &o.kind {
            OsdKind::Volume { level, muted } => (if *muted { tr("Volume, muted") } else { tr("Volume") }, *level),
            OsdKind::Brightness(l) => (tr("Brightness"), *l),
            OsdKind::Note(_, text) => return Some(Tree::new(Role::Pane, text.as_str(), origin)),
        };
        let mut t = Tree::new(Role::Pane, name, origin);
        let pct = (level * 100.0).round() as f64;
        t.add(0, Node::new(id(1, 0), Role::Slider, name, origin).with_range(pct, 0.0, 100.0, 2.0).disabled(true));
        Some(t)
    }
}
