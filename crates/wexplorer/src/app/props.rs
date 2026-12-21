//! The Properties sheet: one Material card for a file, a folder, a drive
//! or a selection. What is quick to know shows at once; a folder's size is
//! counted on a worker and comes in as it goes, and hashes are worked out
//! when asked. Read-only and Hidden are chips that apply at once. "More"
//! opens Windows' own dialog, with its other tabs (security, versions,
//! sharing, details).

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, SetFocus, VK_ESCAPE, VK_RETURN};
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::files::entry::attr;
use wex_core::geom::PxRect;
use wex_core::props::{self, Access, Drive, Hashes, Info, Tally};
use wex_core::{symbols, Color, Point, Rect};
use wex_win::gfx::{Align, Surface, TextStyle, Weight};
use wex_win::util::{wide, x_of, y_of};
use wex_win::window::{self, CreateSpec};

use super::log;
use super::mat;
use super::shell::{self, Shell, CLASS_PROPS};

/// A worker's news for a sheet (lParam: a boxed [`News`]).
pub const WM_WEX_PROPS: u32 = WM_APP + 0x63;

const W: f32 = 440.0;
const H: f32 = 620.0;
const PAD: f32 = 20.0;
const HEAD_H: f32 = 92.0;
const ROW_H: f32 = 30.0;
const MONO_ROW_H: f32 = 46.0;
const LABEL_W: f32 = 112.0;
const BTN_H: f32 = 40.0;
const ICON: f32 = 48.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Close,
    More,
    Hashes,
    /// An attribute chip (index in [`props::ATTRS`]).
    Attr(usize),
    /// A row whose value can be copied.
    Copy(usize),
    X,
}

pub struct Sheet {
    pub hwnd: HWND,
    pub id: u64,
    surface: Surface,
    pub keys: Vec<String>,
    pub info: Info,
    icon: Option<windows::Win32::Graphics::Direct2D::ID2D1Bitmap1>,
    hover: Option<Button>,
    pressed: Option<Button>,
    cancel: Arc<AtomicBool>,
    /// Shown briefly after a value was copied.
    copied: Option<(usize, Instant)>,
}

impl Drop for Sheet {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// What a worker learned.
pub enum News {
    Facts(Box<Info>),
    Icon(Vec<u8>, u32),
    Tally(Tally),
    Hashes(Hashes),
}

pub struct Msg {
    pub id: u64,
    pub news: News,
}

fn post(to: isize, id: u64, news: News) {
    let raw = Box::into_raw(Box::new(Msg { id, news }));
    unsafe {
        if PostMessageW(Some(HWND(to as *mut _)), WM_WEX_PROPS, WPARAM(0), LPARAM(raw as isize)).is_err() {
            drop(Box::from_raw(raw));
        }
    }
}

/// Whether our sheet can describe these (files, folders and drives on disk).
pub fn ours(keys: &[String]) -> bool {
    !keys.is_empty()
        && keys.iter().all(|k| {
            !k.starts_with("::")
                && !k.starts_with(r"\\?")
                && super::archives::split(k).is_none_or(|(a, _)| a == *k)
                && Path::new(k).exists()
        })
}

// ---------------------------------------------------------------- layout

struct Layout {
    rows: Vec<(props::Row, Rect)>,
    chips: Vec<Rect>,
    bar: Option<Rect>,
    buttons: Vec<(Button, Rect)>,
}

fn layout(info: &Info, offset: i64, show_attrs: bool) -> Layout {
    let mut y = HEAD_H + 8.0;
    let bar = info.drive.as_ref().map(|_| {
        let r = Rect::new(PAD, y, W - 2.0 * PAD, 10.0);
        y += 26.0;
        r
    });
    let mut rows = Vec::new();
    for r in props::rows(info, offset) {
        let h = if r.mono { MONO_ROW_H } else { ROW_H };
        rows.push((r, Rect::new(PAD, y, W - 2.0 * PAD, h)));
        y += h;
    }
    let mut chips = Vec::new();
    if show_attrs {
        y += 10.0;
        let mut x = PAD + LABEL_W;
        for (_, name) in props::ATTRS {
            let w = 40.0 + name.len() as f32 * 7.2;
            chips.push(Rect::new(x, y, w, 32.0));
            x += w + 8.0;
        }
    }
    let by = H - PAD - BTN_H;
    let mut buttons = vec![
        (Button::Close, Rect::new(W - PAD - 96.0, by, 96.0, BTN_H)),
        (Button::More, Rect::new(W - PAD - 96.0 - 8.0 - 96.0, by, 96.0, BTN_H)),
        (Button::X, Rect::new(W - 12.0 - 36.0, 12.0, 36.0, 36.0)),
    ];
    if info.file && info.count == 1 && info.hashes == Hashes::NotAsked {
        buttons.push((Button::Hashes, Rect::new(PAD, by, 112.0, BTN_H)));
    }
    Layout { rows, chips, bar, buttons }
}

fn hit(l: &Layout, p: Point) -> Option<Button> {
    if let Some((b, _)) = l.buttons.iter().find(|(_, r)| r.contains(p)) {
        return Some(*b);
    }
    if let Some(i) = l.chips.iter().position(|r| r.contains(p)) {
        return Some(Button::Attr(i));
    }
    l.rows.iter().position(|(row, r)| row.mono && r.contains(p)).map(Button::Copy)
}

impl Shell {
    fn sheet(&mut self, hwnd: HWND) -> Option<&mut Sheet> {
        self.sheets.iter_mut().find(|s| s.hwnd == hwnd)
    }

    /// Open a sheet for `keys`. One sheet per selection: asking again
    /// brings it forward.
    pub fn open_props(&mut self, keys: Vec<String>) -> Option<HWND> {
        if let Some(s) = self.sheets.iter().find(|s| s.keys == keys) {
            let h = s.hwnd;
            unsafe {
                let _ = SetForegroundWindow(h);
            }
            return Some(h);
        }
        let t0 = Instant::now();
        let mut pt = windows::Win32::Foundation::POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut pt);
        }
        let mons = window::all_monitors();
        let mon = mons.iter().find(|m| m.bounds.contains(pt.x, pt.y)).cloned().or_else(window::primary_monitor)?;
        let scale = wex_win::gfx::ui_scale(mon.dpi);
        let (w, h) = ((W * scale).round() as i32, ((H * scale).round() as i32).min(mon.work.height() - 16));
        // Near the pointer, cascaded a little from the last sheet, inside the work area.
        let off = (24.0 * scale) as i32 * (self.sheets.len() as i32 % 6);
        let x = (pt.x - w / 2 + off).clamp(mon.work.left + 8, mon.work.right - w - 8);
        let y = (pt.y - h / 3 + off).clamp(mon.work.top + 8, mon.work.bottom - h - 8);
        let title =
            if keys.len() == 1 { format!("{} Properties", props::name_of(&keys[0])) } else { format!("{} items Properties", keys.len()) };
        let hwnd = match window::create_window(&CreateSpec {
            class: CLASS_PROPS,
            title: &title,
            style: WS_POPUP | WS_SYSMENU | WS_MINIMIZEBOX,
            ex_style: WS_EX_APPWINDOW | WS_EX_NOREDIRECTIONBITMAP,
            rect: PxRect::new(x, y, x + w, y + h),
            owner: None,
        }) {
            Ok(h) => h,
            Err(e) => {
                log::error(&format!("properties window: {e}"));
                return None;
            }
        };
        let surface = match Surface::new(&self.gfx, hwnd, w as u32, h as u32, mon.dpi) {
            Ok(mut s) => {
                s.set_label("properties");
                s
            }
            Err(e) => {
                log::error(&format!("properties surface: {e}"));
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                return None;
            }
        };
        wex_win::backdrop::round_corners(hwnd, false);
        let id = self.next_sheet;
        self.next_sheet += 1;
        let cancel = Arc::new(AtomicBool::new(false));
        let info = Info {
            title: if keys.len() == 1 { props::name_of(&keys[0]) } else { format!("{} items", keys.len()) },
            count: keys.len(),
            counting: true,
            ..Default::default()
        };
        work::spawn(self.controller.0 as isize, id, keys.clone(), (ICON * scale).round() as u32, cancel.clone());
        self.sheets.push(Sheet { hwnd, id, surface, keys, info, icon: None, hover: None, pressed: None, cancel, copied: None });
        self.paint_props(hwnd);
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
            let _ = SetFocus(Some(hwnd));
        }
        log::info(&format!("properties opened in {:.1} ms", t0.elapsed().as_secs_f64() * 1000.0));
        Some(hwnd)
    }

    pub fn close_props(&mut self, hwnd: HWND) {
        if let Some(i) = self.sheets.iter().position(|s| s.hwnd == hwnd) {
            let s = self.sheets.remove(i);
            unsafe {
                let _ = DestroyWindow(s.hwnd);
            }
        }
    }

    pub fn props_news(&mut self, msg: Msg) {
        let gfx = self.gfx.clone();
        let Some(s) = self.sheets.iter_mut().find(|s| s.id == msg.id) else { return };
        match msg.news {
            News::Facts(info) => {
                let keep = (s.info.size, s.info.counting, s.info.hashes.clone());
                s.info = *info;
                (s.info.size, s.info.counting, s.info.hashes) = keep;
            }
            News::Icon(pixels, px) => {
                let img = wex_win::gfx::DecodedImage { width: px, height: px, stride: px * 4, pixels, source_size: (px, px) };
                s.icon = gfx.bitmap_from_pixels(&img).ok();
            }
            News::Tally(t) => {
                s.info.size = t;
                s.info.counting = !t.done;
            }
            News::Hashes(h) => s.info.hashes = h,
        }
        let h = s.hwnd;
        shell::invalidate(h);
    }

    pub fn paint_props(&mut self, hwnd: HWND) {
        let offset = super::archives::utc_offset_min();
        let theme = &self.cfg.theme;
        let t = &theme.tokens;
        let Some(s) = self.sheets.iter_mut().find(|s| s.hwnd == hwnd) else { return };
        shell::validate_paint(hwnd);
        let show_attrs = s.keys.iter().all(|k| !props::is_drive_root(k));
        let l = layout(&s.info, offset, show_attrs);
        let title = mat::text(&theme.font_family, theme.font_size + 7.0, Weight::SemiBold);
        let sub = TextStyle::new(&theme.font_family, theme.font_size);
        let label = TextStyle::new(&theme.font_family, theme.font_size);
        let value = TextStyle::new(&theme.font_family, theme.font_size);
        let mono = TextStyle::new("Consolas", theme.font_size).wrapped();
        let btn = mat::text(&theme.font_family, theme.font_size, Weight::SemiBold).align(Align::Center);
        let chip_t = TextStyle::new(&theme.font_family, theme.font_size);
        let (hover, pressed, info, icon, copied) = (s.hover, s.pressed, &s.info, s.icon.clone(), s.copied);
        let result = s.surface.draw(|p| {
            let b = Rect::new(0.0, 0.0, W, H);
            p.fill_rect(b, t.m.surface_container_low);
            // Header: the icon, the name and the type.
            let icon_r = Rect::new(PAD, 24.0, ICON, ICON);
            match &icon {
                Some(bmp) => p.icon(bmp, icon_r, 1.0),
                None => {
                    p.fill_round(icon_r, 14.0, t.m.secondary_container);
                    let glyph = if info.drive.is_some() {
                        symbols::HARD_DRIVE
                    } else if info.file {
                        symbols::DESCRIPTION
                    } else {
                        symbols::FOLDER
                    };
                    p.text(&glyph.to_string(), icon_r, &mat::sym(28.0), t.m.on_secondary_container);
                }
            }
            let tx = PAD + ICON + 16.0;
            p.text(&info.title, Rect::new(tx, 22.0, W - tx - 56.0, 30.0), &title, t.m.on_surface);
            let kind = if info.kind.is_empty() { "\u{2026}" } else { &info.kind };
            p.text(kind, Rect::new(tx, 52.0, W - tx - 56.0, 22.0), &sub, t.m.on_surface_variant);
            p.line(PAD, HEAD_H, W - PAD, HEAD_H, t.m.outline_variant, 1.0);
            // A drive's fill, as a bar.
            if let (Some(bar), Some(d)) = (l.bar, &info.drive) {
                p.fill_round(bar, bar.h / 2.0, t.m.surface_container_highest);
                let f = d.fraction();
                if f > 0.0 {
                    let full = Rect::new(bar.x, bar.y, (bar.w * f).max(bar.h), bar.h);
                    p.fill_round(full, bar.h / 2.0, if f > 0.9 { t.m.error } else { t.m.primary });
                }
            }
            for (i, (row, r)) in l.rows.iter().enumerate() {
                p.text(row.label, Rect::new(r.x, r.y, LABEL_W - 8.0, ROW_H), &label, t.m.on_surface_variant);
                let vr = Rect::new(r.x + LABEL_W, r.y, r.w - LABEL_W, r.h);
                if row.mono {
                    let lit = hover == Some(Button::Copy(i));
                    if lit {
                        p.fill_round(Rect::new(vr.x - 6.0, vr.y + 2.0, vr.w + 6.0, vr.h - 4.0), 8.0, t.m.surface_container_high);
                    }
                    let shown = if copied.is_some_and(|(k, at)| k == i && at.elapsed().as_millis() < 1500) { "Copied" } else { &row.value };
                    p.text(shown, Rect::new(vr.x, vr.y + 5.0, vr.w, vr.h - 6.0), &mono, t.m.on_surface);
                } else {
                    p.text(&row.value, vr, &value, t.m.on_surface);
                }
            }
            // Attribute chips: filter chips, on when the attribute is set.
            for (i, r) in l.chips.iter().enumerate() {
                let (bit, name) = props::ATTRS[i];
                let on = info.attrs & bit != 0;
                let lit = hover == Some(Button::Attr(i));
                let fill = if on {
                    t.m.secondary_container
                } else if lit {
                    t.m.surface_container_high
                } else {
                    Color::TRANSPARENT
                };
                p.fill_round(*r, 8.0, fill);
                if !on {
                    p.stroke_round(*r, 8.0, t.m.outline, 1.0);
                }
                let fg = if on { t.m.on_secondary_container } else { t.m.on_surface_variant };
                let mark = if on { symbols::CHECK } else { symbols::ADD };
                p.text(&mark.to_string(), Rect::new(r.x + 8.0, r.y, 20.0, r.h), &mat::sym(18.0), fg);
                p.text(name, Rect::new(r.x + 30.0, r.y, r.w - 34.0, r.h), &chip_t, fg);
            }
            for (b, r) in &l.buttons {
                let lit = hover == Some(*b);
                let down = pressed == Some(*b);
                match b {
                    Button::X => {
                        if lit {
                            p.fill_round(*r, r.h / 2.0, t.m.surface_container_high);
                        }
                        p.text(&symbols::CLOSE.to_string(), *r, &mat::sym(20.0), t.m.on_surface_variant);
                    }
                    Button::Close => {
                        let fill = if down {
                            t.m.primary.mix(Color::BLACK, 0.12)
                        } else if lit {
                            t.m.primary.mix(Color::WHITE, 0.08)
                        } else {
                            t.m.primary
                        };
                        p.fill_round(*r, r.h / 2.0, fill);
                        p.text("Close", *r, &btn, t.m.on_primary);
                    }
                    Button::More | Button::Hashes => {
                        let fill =
                            if lit { t.m.secondary_container.mix(t.m.on_secondary_container, 0.08) } else { t.m.secondary_container };
                        p.fill_round(*r, r.h / 2.0, fill);
                        let text = if *b == Button::More { "More\u{2026}" } else { "Hashes" };
                        p.text(text, *r, &btn, t.m.on_secondary_container);
                    }
                    _ => {}
                }
            }
        });
        if let Err(e) = result {
            self.render_failed("properties", &e);
        }
    }

    fn props_click(&mut self, hwnd: HWND, b: Button) {
        match b {
            Button::Close | Button::X => self.close_props(hwnd),
            Button::More => {
                let keys = self.sheet(hwnd).map(|s| s.keys.clone()).unwrap_or_default();
                self.classic_properties(keys);
            }
            Button::Hashes => {
                let controller = self.controller.0 as isize;
                let Some(s) = self.sheet(hwnd) else { return };
                s.info.hashes = Hashes::Working(0);
                work::hash(controller, s.id, s.keys[0].clone(), s.cancel.clone());
                shell::invalidate(hwnd);
            }
            Button::Attr(i) => {
                let Some(s) = self.sheet(hwnd) else { return };
                let (bit, _) = props::ATTRS[i];
                let set = s.info.attrs & bit == 0;
                let mut all = 0xFFFF_FFFF;
                for k in &s.keys {
                    match work::set_attr(k, bit, set) {
                        Ok(a) => all &= a,
                        Err(e) => log::warn(&format!("properties: {k}: {e}")),
                    }
                }
                if all != 0xFFFF_FFFF {
                    s.info.attrs = all;
                }
                shell::invalidate(hwnd);
            }
            Button::Copy(i) => {
                let offset = super::archives::utc_offset_min();
                let Some(s) = self.sheet(hwnd) else { return };
                let l = layout(&s.info, offset, true);
                if let Some((row, _)) = l.rows.get(i) {
                    wex_win::clipboard::set_text(hwnd, &row.value);
                    s.copied = Some((i, Instant::now()));
                    let h = s.hwnd;
                    unsafe { SetTimer(Some(h), 1, 1600, None) };
                }
                shell::invalidate(hwnd);
            }
        }
    }

    pub fn props_message(&mut self, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        let offset = super::archives::utc_offset_min();
        let s = self.sheet(hwnd)?;
        let scale = s.surface.scale();
        let pt = Point::new(x_of(lp) as f32 / scale, y_of(lp) as f32 / scale);
        let show_attrs = s.keys.iter().all(|k| !props::is_drive_root(k));
        match msg {
            WM_PAINT => self.paint_props(hwnd),
            WM_TIMER => {
                unsafe {
                    let _ = KillTimer(Some(hwnd), wp.0);
                }
                shell::invalidate(hwnd);
            }
            WM_KEYDOWN if wp.0 == VK_ESCAPE.0 as usize || wp.0 == VK_RETURN.0 as usize => self.close_props(hwnd),
            WM_MOUSEMOVE => {
                let h = hit(&layout(&s.info, offset, show_attrs), pt);
                if h != s.hover {
                    s.hover = h;
                    shell::invalidate(hwnd);
                }
                let mut tme = windows::Win32::UI::Input::KeyboardAndMouse::TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<windows::Win32::UI::Input::KeyboardAndMouse::TRACKMOUSEEVENT>() as u32,
                    dwFlags: windows::Win32::UI::Input::KeyboardAndMouse::TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                unsafe {
                    let _ = windows::Win32::UI::Input::KeyboardAndMouse::TrackMouseEvent(&mut tme);
                }
            }
            wex_win::util::WM_MOUSELEAVE => {
                s.hover = None;
                shell::invalidate(hwnd);
            }
            WM_LBUTTONDOWN => match hit(&layout(&s.info, offset, show_attrs), pt) {
                Some(b) => {
                    s.pressed = Some(b);
                    unsafe { SetCapture(hwnd) };
                    shell::invalidate(hwnd);
                }
                None => {
                    // Drag the sheet by any free spot.
                    let raw = hwnd.0 as isize;
                    window::defer(move || unsafe {
                        let _ = ReleaseCapture();
                        SendMessageW(HWND(raw as *mut _), WM_NCLBUTTONDOWN, Some(WPARAM(HTCAPTION as usize)), Some(LPARAM(0)));
                    });
                }
            },
            WM_LBUTTONUP => {
                unsafe {
                    let _ = ReleaseCapture();
                }
                let pressed = s.pressed.take();
                let now = hit(&layout(&s.info, offset, show_attrs), pt);
                shell::invalidate(hwnd);
                if let Some(b) = pressed.filter(|b| Some(*b) == now) {
                    self.props_click(hwnd, b);
                }
            }
            WM_SETCURSOR => {
                unsafe {
                    if let Ok(c) = LoadCursorW(None, IDC_ARROW) {
                        SetCursor(Some(c));
                    }
                }
                return Some(LRESULT(1));
            }
            WM_CLOSE => self.close_props(hwnd),
            _ => return None,
        }
        Some(LRESULT(0))
    }

    pub fn props_a11y(&mut self, hwnd: HWND) -> Option<wex_core::a11y::Tree> {
        use wex_core::a11y::{id, Node, Role, Tree};
        let offset = super::archives::utc_offset_min();
        let s = self.sheets.iter().find(|s| s.hwnd == hwnd)?;
        let origin = window::window_rect(hwnd);
        let scale = s.surface.scale();
        let px = |x: Rect| super::a11y::to_px(origin, scale, x);
        let show_attrs = s.keys.iter().all(|k| !props::is_drive_root(k));
        let l = layout(&s.info, offset, show_attrs);
        let mut t = Tree::new(Role::Window, format!("{} Properties", s.info.title), origin);
        t.add(
            0,
            Node::new(id(1, 0), Role::Text, format!("{}, {}", s.info.title, s.info.kind), px(Rect::new(PAD, 20.0, W - 2.0 * PAD, 56.0))),
        );
        for (i, (row, r)) in l.rows.iter().enumerate() {
            t.add(0, Node::new(id(2, i), Role::Text, format!("{}: {}", row.label, row.value), px(*r)));
        }
        for (i, r) in l.chips.iter().enumerate() {
            let (bit, name) = props::ATTRS[i];
            t.add(0, Node::new(id(3, i), Role::ToggleButton, name, px(*r)).with_toggle(s.info.attrs & bit != 0));
        }
        for (b, r) in &l.buttons {
            let (n, name) = match b {
                Button::Close => (0, "Close"),
                Button::More => (1, "More properties"),
                Button::Hashes => (2, "Work out hashes"),
                _ => continue,
            };
            t.add(0, Node::button(id(4, n), name, px(*r)));
        }
        Some(t)
    }

    pub fn props_a11y_act(&mut self, hwnd: HWND, node: u32, action: wex_core::a11y::Action) {
        use wex_core::a11y::Action;
        let b = match (wex_core::a11y::split_id(node), action) {
            ((3, i), Action::Invoke | Action::Toggle) => Button::Attr(i),
            ((4, 0), Action::Invoke) => Button::Close,
            ((4, 1), Action::Invoke) => Button::More,
            ((4, 2), Action::Invoke) => Button::Hashes,
            _ => return,
        };
        self.props_click(hwnd, b);
    }
}

/// The work done off the UI thread.
mod work {
    use super::*;
    use std::os::windows::fs::MetadataExt;
    use windows::Win32::Storage::FileSystem::*;
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
    use windows::Win32::UI::Shell::*;

    pub fn spawn(to: isize, id: u64, keys: Vec<String>, icon_px: u32, cancel: Arc<AtomicBool>) {
        std::thread::spawn(move || {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
            }
            post(to, id, News::Facts(Box::new(facts(&keys))));
            if let Some(px) = icon(&keys, icon_px) {
                post(to, id, News::Icon(px, icon_px));
            }
            tally(to, id, &keys, &cancel);
            unsafe { CoUninitialize() };
        });
    }

    fn icon(keys: &[String], px: u32) -> Option<Vec<u8>> {
        let k = keys.first()?;
        let wic: windows::Win32::Graphics::Imaging::IWICImagingFactory = unsafe {
            windows::Win32::System::Com::CoCreateInstance(
                &windows::Win32::Graphics::Imaging::CLSID_WICImagingFactory,
                None,
                windows::Win32::System::Com::CLSCTX_INPROC_SERVER,
            )
            .ok()?
        };
        let item = super::super::shellitem::item_from_parsing_name(k).ok()?;
        unsafe { super::super::shellitem::icon_pixels(&item, px, false, &wic) }
    }

    fn type_name(path: &str, dir: bool) -> String {
        let w = wide(path);
        let mut info = SHFILEINFOW::default();
        let attrs = if dir { FILE_ATTRIBUTE_DIRECTORY } else { FILE_ATTRIBUTE_NORMAL };
        let ok = unsafe {
            SHGetFileInfoW(PCWSTR(w.as_ptr()), attrs, Some(&mut info), std::mem::size_of::<SHFILEINFOW>() as u32, SHGFI_TYPENAME)
        } != 0;
        if ok {
            wex_win::util::from_wide(&info.szTypeName)
        } else {
            String::new()
        }
    }

    fn opens_with(path: &str) -> Option<String> {
        let ext = Path::new(path).extension()?.to_string_lossy().into_owned();
        let ext = wide(&format!(".{ext}"));
        let verb = wide("open");
        let mut len = 0u32;
        unsafe {
            let _ = AssocQueryStringW(ASSOCF_NONE, ASSOCSTR_FRIENDLYAPPNAME, PCWSTR(ext.as_ptr()), PCWSTR(verb.as_ptr()), None, &mut len);
            if len == 0 {
                return None;
            }
            let mut buf = vec![0u16; len as usize];
            AssocQueryStringW(
                ASSOCF_NONE,
                ASSOCSTR_FRIENDLYAPPNAME,
                PCWSTR(ext.as_ptr()),
                PCWSTR(verb.as_ptr()),
                Some(windows::core::PWSTR(buf.as_mut_ptr())),
                &mut len,
            )
            .ok()
            .ok()?;
            let s = wex_win::util::from_wide(&buf);
            (!s.is_empty()).then_some(s)
        }
    }

    fn owner(path: &str) -> Option<String> {
        use windows::Win32::Security::Authorization::{GetNamedSecurityInfoW, SE_FILE_OBJECT};
        use windows::Win32::Security::{LookupAccountSidW, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SID_NAME_USE};
        let w = wide(path);
        let mut sid = PSID::default();
        let mut sd = PSECURITY_DESCRIPTOR::default();
        unsafe {
            if GetNamedSecurityInfoW(
                PCWSTR(w.as_ptr()),
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION,
                Some(&mut sid),
                None,
                None,
                None,
                &mut sd,
            )
            .is_err()
            {
                return None;
            }
            let mut name = [0u16; 256];
            let mut domain = [0u16; 256];
            let (mut nl, mut dl) = (name.len() as u32, domain.len() as u32);
            let mut use_ = SID_NAME_USE::default();
            let ok = LookupAccountSidW(
                PCWSTR::null(),
                sid,
                Some(windows::core::PWSTR(name.as_mut_ptr())),
                &mut nl,
                Some(windows::core::PWSTR(domain.as_mut_ptr())),
                &mut dl,
                &mut use_,
            )
            .is_ok();
            let _ = windows::Win32::Foundation::LocalFree(Some(windows::Win32::Foundation::HLOCAL(sd.0)));
            if !ok {
                return None;
            }
            let (n, d) = (wex_win::util::from_wide(&name), wex_win::util::from_wide(&domain));
            Some(if d.is_empty() { n } else { format!("{d}\\{n}") })
        }
    }

    /// Whether this user can change, or only read, the item: asked by
    /// opening it for writing (in use still counts as changeable).
    fn access(path: &str, dir: bool) -> Access {
        use windows::Win32::Foundation::{CloseHandle, ERROR_ACCESS_DENIED};
        let w = wide(path);
        let open = |rights: u32| unsafe {
            CreateFileW(
                PCWSTR(w.as_ptr()),
                rights,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS,
                None,
            )
        };
        let try_ = |rights: u32| match open(rights) {
            Ok(h) => {
                unsafe {
                    let _ = CloseHandle(h);
                }
                true
            }
            Err(e) => e.code() != ERROR_ACCESS_DENIED.to_hresult(),
        };
        // FILE_ADD_FILE and FILE_WRITE_DATA are the same right; so are
        // FILE_LIST_DIRECTORY and FILE_READ_DATA.
        let _ = dir;
        if try_(FILE_WRITE_DATA.0) {
            Access::Change
        } else if try_(FILE_READ_DATA.0) {
            Access::ReadOnly
        } else {
            Access::None
        }
    }

    fn drive(root: &str) -> Drive {
        let r = format!("{}\\", root.trim_end_matches('\\'));
        let w = wide(&r);
        let (mut free, mut total) = (0u64, 0u64);
        let mut label = [0u16; 64];
        let mut fs = [0u16; 32];
        unsafe {
            let _ = GetDiskFreeSpaceExW(PCWSTR(w.as_ptr()), Some(&mut free), Some(&mut total), None);
            let _ = GetVolumeInformationW(PCWSTR(w.as_ptr()), Some(&mut label), None, None, None, Some(&mut fs));
        }
        Drive { label: wex_win::util::from_wide(&label), file_system: wex_win::util::from_wide(&fs), total, free }
    }

    /// What is quick to learn: types, times, owner, access, the drive.
    pub fn facts(keys: &[String]) -> Info {
        let metas: Vec<Option<std::fs::Metadata>> = keys.iter().map(|k| std::fs::symlink_metadata(k).ok()).collect();
        let dirs: Vec<bool> = metas.iter().map(|m| m.as_ref().is_some_and(|m| m.is_dir())).collect();
        let kinds: Vec<String> = keys.iter().zip(&dirs).map(|(k, d)| type_name(k, *d)).collect();
        let kind_refs: Vec<&str> = kinds.iter().map(String::as_str).collect();
        let mut info = Info {
            title: if keys.len() == 1 { props::name_of(&keys[0]) } else { format!("{} items", keys.len()) },
            kind: props::kinds_line(&kind_refs),
            count: keys.len(),
            ..Default::default()
        };
        let locs: Vec<String> = keys.iter().map(|k| props::location_of(k)).collect();
        info.location = if locs.iter().all(|l| l.eq_ignore_ascii_case(&locs[0])) { locs[0].clone() } else { "Several folders".into() };
        info.attrs = metas.iter().flatten().fold(0xFFFF_FFFF, |a, m| a & m.file_attributes());
        if info.attrs == 0xFFFF_FFFF {
            info.attrs = 0;
        }
        if keys.len() == 1 {
            let k = &keys[0];
            if props::is_drive_root(k) {
                let d = drive(k);
                if !d.label.is_empty() {
                    info.title = format!("{} ({})", d.label, props::name_of(k));
                }
                info.drive = Some(d);
            }
            if let Some(m) = &metas[0] {
                info.created = m.creation_time();
                info.modified = m.last_write_time();
                info.accessed = m.last_access_time();
                info.file = !m.is_dir();
            }
            if info.file {
                info.opens_with = opens_with(k);
            }
            info.owner = owner(k);
            info.access = Some(access(k, dirs[0]));
        }
        info
    }

    /// Add up sizes, below folders too, posting as it goes.
    fn tally(to: isize, id: u64, keys: &[String], cancel: &AtomicBool) {
        let mut t = Tally::default();
        let mut last = Instant::now();
        let mut stack: Vec<std::path::PathBuf> = Vec::new();
        for k in keys {
            if props::is_drive_root(k) {
                continue;
            }
            match std::fs::symlink_metadata(k) {
                Ok(m) if m.is_dir() => stack.push(k.into()),
                Ok(m) => {
                    t.files += 1;
                    t.bytes += m.len();
                }
                Err(_) => {}
            }
        }
        // The selected folders themselves are not counted, as in Explorer.
        let tops = stack.len();
        let mut seen = 0usize;
        while let Some(dir) = stack.pop() {
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            if seen >= tops {
                t.folders += 1;
            }
            seen += 1;
            let Ok(rd) = std::fs::read_dir(&dir) else {
                t.denied += 1;
                continue;
            };
            for e in rd.flatten() {
                let Ok(m) = e.metadata() else { continue };
                // Links and junctions are not followed (they point at what is counted elsewhere).
                if m.file_attributes() & attr::REPARSE_POINT != 0 && m.is_dir() {
                    t.folders += 1;
                    continue;
                }
                if m.is_dir() {
                    stack.push(e.path());
                } else {
                    t.files += 1;
                    t.bytes += m.len();
                }
            }
            if last.elapsed().as_millis() >= 150 {
                last = Instant::now();
                post(to, id, News::Tally(t));
            }
        }
        t.done = true;
        post(to, id, News::Tally(t));
    }

    /// SHA-256 and CRC-32 of a file.
    pub fn hash(to: isize, id: u64, path: String, cancel: Arc<AtomicBool>) {
        std::thread::spawn(move || {
            use sha2::Digest;
            use std::io::Read;
            let result = (|| -> std::io::Result<Option<Hashes>> {
                let mut f = std::fs::File::open(&path)?;
                let total = f.metadata()?.len().max(1);
                let mut sha = sha2::Sha256::new();
                let mut crc = crc32fast::Hasher::new();
                let mut buf = vec![0u8; 1 << 20];
                let (mut done, mut last) = (0u64, Instant::now());
                loop {
                    if cancel.load(Ordering::Relaxed) {
                        return Ok(None);
                    }
                    let n = f.read(&mut buf)?;
                    if n == 0 {
                        break;
                    }
                    sha.update(&buf[..n]);
                    crc.update(&buf[..n]);
                    done += n as u64;
                    if last.elapsed().as_millis() >= 150 {
                        last = Instant::now();
                        post(to, id, News::Hashes(Hashes::Working((done * 1000 / total).min(1000) as u32)));
                    }
                }
                Ok(Some(Hashes::Done { sha256: props::hex(&sha.finalize()), crc32: format!("{:08x}", crc.finalize()) }))
            })();
            match result {
                Ok(Some(h)) => post(to, id, News::Hashes(h)),
                Ok(None) => {}
                Err(e) => post(to, id, News::Hashes(Hashes::Failed(e.to_string()))),
            }
        });
    }

    /// Set or clear one attribute; the attributes it has after.
    pub fn set_attr(path: &str, bit: u32, on: bool) -> windows::core::Result<u32> {
        let w = wide(path);
        unsafe {
            let now = GetFileAttributesW(PCWSTR(w.as_ptr()));
            if now == INVALID_FILE_ATTRIBUTES {
                return Err(windows::core::Error::from_thread());
            }
            let new = if on { now | bit } else { now & !bit };
            // FILE_ATTRIBUTE_NORMAL stands for "none" and must be alone.
            let new = if new & !attr::DIRECTORY == 0 && new & attr::DIRECTORY == 0 { FILE_ATTRIBUTE_NORMAL.0 } else { new };
            SetFileAttributesW(PCWSTR(w.as_ptr()), FILE_FLAGS_AND_ATTRIBUTES(new))?;
            Ok(GetFileAttributesW(PCWSTR(w.as_ptr())))
        }
    }
}
