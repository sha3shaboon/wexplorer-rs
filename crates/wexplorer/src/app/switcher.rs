//! The Alt-Tab switcher: the windows in most-recently-used order, each
//! with a live preview (DWM thumbnails), its icon and title.
//!
//! The keyboard hook (`winkey`) swallows Alt+Tab and sends us commands.
//! A quick Alt+Tab switches straight back without drawing anything: the
//! switcher only appears once Alt has stayed down for `show_delay_ms`. Its
//! window never takes the focus, so the window in front keeps it until we
//! switch.

use std::time::Instant;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MonitorFromWindow, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY};
use windows::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::config::{Theme, WallpaperMode};
use wex_core::geom::PxRect;
use wex_core::i18n::tr;
use wex_core::keys::{Arrow, Command, SwitcherKey};
use wex_core::switcher::{card_at, initial_selection, navigate, switcher_layout, Card, SwitcherMetrics};
use wex_core::{Color, Point, Rect};
use wex_win::gfx::{Align, Painter, Surface, TextStyle};
use wex_win::thumb::Thumb;
use wex_win::util::{x_of, y_of, WM_MOUSELEAVE};
use wex_win::window::{self, CreateSpec};
use wex_win::{backdrop, icons};

use super::shell::{self, Shell, CLASS_SWITCHER};
use super::{log, sysactions, tracker};

pub const TIMER_SWITCHER: usize = 11;

/// A window offered by the switcher or Task View.
pub struct Entry {
    pub hwnd: HWND,
    pub title: String,
    pub minimized: bool,
    pub icon: Option<ID2D1Bitmap1>,
    /// A large icon, for windows without a preview (minimized).
    pub big_icon: Option<ID2D1Bitmap1>,
    /// A snap group shown as one entry (`hwnd` is its latest member).
    pub group: Option<wex_core::snap::Group>,
}

struct Ui {
    hwnd: HWND,
    surface: Surface,
    cards: Vec<Card>,
    /// Each card's previews: one, several for a snap group, none when minimized.
    thumbs: Vec<Vec<Thumb>>,
    size: (f32, f32),
    hover: Option<usize>,
    hover_close: bool,
    tracking: bool,
    /// Made while Alt is held, before `show_delay_ms` is up, and shown
    /// once it is: what is left then is only showing it.
    shown: bool,
    /// How long making and drawing it took.
    made_ms: f64,
}

pub struct SwitchState {
    pub entries: Vec<Entry>,
    pub sel: usize,
    ui: Option<Ui>,
    opened: Instant,
    /// When it was shown, in ms after the first Tab.
    pub shown_ms: Option<f64>,
    /// Tab presses and arrows so far (the first Tab counts); a click or
    /// a screen reader's choice makes it more than one: no quick tap.
    tabs: u32,
}

impl SwitchState {
    pub fn visible(&self) -> bool {
        self.ui.as_ref().is_some_and(|u| u.shown)
    }

    pub fn ui_hwnd(&self) -> Option<HWND> {
        self.ui.as_ref().filter(|u| u.shown).map(|u| u.hwnd)
    }

    pub fn thumb_count(&self) -> usize {
        self.ui.as_ref().map(|u| u.thumbs.iter().filter(|t| !t.is_empty()).count()).unwrap_or(0)
    }

    pub fn card_count(&self) -> usize {
        self.ui.as_ref().map(|u| u.cards.len()).unwrap_or(0)
    }
}

/// The aspect ratio (width / height) a window's preview should have.
pub fn window_aspect(hwnd: HWND, minimized: bool) -> f32 {
    let r = if minimized {
        let mut wp = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        unsafe { GetWindowPlacement(hwnd, &mut wp) }.ok().map(|_| window::px_rect(wp.rcNormalPosition))
    } else {
        backdrop::visible_bounds(hwnd)
    };
    match r {
        Some(r) if r.width() > 0 && r.height() > 0 => r.width() as f32 / r.height() as f32,
        _ => 16.0 / 10.0,
    }
}

/// A preview fitted into `area` (DIPs) with the source's aspect, in pixels.
pub fn thumb_rect(thumb: &Thumb, area: Rect, scale: f32) -> PxRect {
    let r = match thumb.source_size() {
        Some((w, h)) => area.place_image(w as f32, h as f32, WallpaperMode::Fit),
        None => area,
    };
    let px = |v: f32| (v * scale).round() as i32;
    PxRect::new(px(r.x), px(r.y), px(r.x + r.w), px(r.y + r.h))
}

/// The close button of a card (shown while the mouse is over it).
pub fn close_rect(card: &Card, title_h: f32) -> Rect {
    let s = (title_h - 6.0).max(16.0);
    Rect::new(card.frame.right() - s - 3.0, card.frame.y + 3.0, s, s)
}

pub struct CardLook<'a> {
    pub title: &'a str,
    pub icon: Option<&'a ID2D1Bitmap1>,
    pub big_icon: Option<&'a ID2D1Bitmap1>,
    pub selected: bool,
    pub hovered: bool,
    pub close_hot: bool,
    /// No live preview: draw the big icon in its place.
    pub no_preview: bool,
}

/// Draw one card: highlight, icon and title above the preview, the close
/// button, and the icon where there is no preview.
/// A title that is a long path keeps its drive and its last folders:
/// "C:\…\GitHub\hosted-compute-agent". Anything else is left to the
/// renderer's ellipsis.
fn fit_path(title: &str, room: f32, width: impl Fn(&str) -> f32) -> String {
    let parts: Vec<&str> = title.split('\\').collect();
    if parts.len() < 3 || width(title) <= room {
        return title.to_owned();
    }
    let last = parts.len() - 1;
    // As many trailing parts as fit after the first.
    let mut best = format!("{}\\\u{2026}\\{}", parts[0], parts[last]);
    for keep in 2..last {
        let candidate = format!("{}\\\u{2026}\\{}", parts[0], parts[last + 1 - keep..].join("\\"));
        if width(&candidate) > room {
            break;
        }
        best = candidate;
    }
    best
}

pub fn paint_card(p: &mut Painter, card: &Card, look: &CardLook, title_h: f32, theme: &Theme, glyphs: &str) {
    let radius = theme.corner_radius + 2.0;
    if look.selected {
        p.fill_round(card.frame, radius, theme.menu_hover);
        p.stroke_round(card.frame.inset(1.0, 1.0), radius, theme.accent, 2.0);
    } else if look.hovered {
        p.fill_round(card.frame, radius, theme.menu_hover);
    }
    let icon_s = 16.0;
    let ix = card.frame.x + 10.0;
    if let Some(icon) = look.icon {
        p.icon(icon, Rect::new(ix, card.frame.y + (title_h - icon_s) / 2.0, icon_s, icon_s), 1.0);
    }
    let close = close_rect(card, title_h);
    let text_right = if look.hovered { close.x - 4.0 } else { card.frame.right() - 8.0 };
    let style = TextStyle::new(&theme.font_family, theme.font_size);
    let tx = ix + icon_s + 8.0;
    let room = (text_right - tx).max(0.0);
    let title = fit_path(look.title, room, |t| p.gfx.measure(t, &style).0);
    p.text(&title, Rect::new(tx, card.frame.y, room, title_h), &style, theme.foreground);
    if look.hovered {
        if look.close_hot {
            p.fill_round(close, 4.0, Color::parse("#C42B1C").unwrap_or(theme.error));
        }
        let g = TextStyle::new(glyphs, 10.0).align(Align::Center);
        p.text("\u{E8BB}", close, &g, theme.foreground);
    }
    if look.no_preview {
        let t = Rect::new(card.thumb.x, card.thumb.y, card.thumb.w, card.thumb.h);
        p.fill_round(t, 4.0, theme.input_background);
        if let Some(big) = look.big_icon.or(look.icon) {
            // At the size it was made (64) when there is room, so it is not resampled.
            let s = if t.h * 0.6 >= 64.0 { 64.0 } else { (t.h * 0.4).clamp(16.0, 64.0) };
            p.icon(big, Rect::new(t.x + (t.w - s) / 2.0, t.y + (t.h - s) / 2.0, s, s), 1.0);
        }
    }
}

impl Shell {
    /// The windows to switch between, most recently used first.
    pub fn switchable_windows(&mut self) -> Vec<Entry> {
        let z: Vec<_> = tracker::enumerate(self.own_pid).into_iter().map(tracker::id_of).collect();
        let ids = self.mru.sort(&z);
        ids.into_iter()
            .map(|id| {
                let hwnd = tracker::hwnd_of(id);
                let icon_px = (16.0 * self.taskbar.scale()).round() as u32;
                Entry {
                    hwnd,
                    title: tracker::title(hwnd),
                    minimized: tracker::is_minimized(hwnd),
                    icon: self.window_icon(id, icon_px.max(16)),
                    big_icon: None,
                    group: None,
                }
            })
            .collect()
    }

    /// The switcher's entries with each snap group as one entry, where its
    /// most recently used member was; the other members are not repeated.
    fn with_snap_groups(&mut self, entries: Vec<Entry>) -> Vec<Entry> {
        let groups = self.snap_groups();
        if groups.is_empty() {
            return entries;
        }
        let mut out: Vec<Entry> = Vec::with_capacity(entries.len());
        for mut e in entries {
            let id = e.hwnd.0 as isize;
            match groups.iter().find(|g| g.has(id)) {
                // A member of a group already listed.
                Some(_) if out.iter().any(|o| o.group.as_ref().is_some_and(|og| og.has(id))) => {}
                Some(g) => {
                    let names: Vec<String> = g.members.iter().map(|m| tracker::title(HWND(m.id as *mut _))).collect();
                    e.title = names.join(" + ");
                    e.minimized = false;
                    e.group = Some(g.clone());
                    out.push(e);
                }
                None => out.push(e),
            }
        }
        out
    }

    /// A key command from the hook.
    pub fn key_command(&mut self, cmd: Command) {
        match cmd {
            Command::SwitcherOpen { back } => self.open_switcher(back),
            Command::Switcher(k) => self.switcher_key(k),
            Command::SwitcherCommit => self.commit_switcher(),
            Command::SwitcherCancel => self.cancel_switcher(),
            Command::TaskView => self.toggle_task_view(),
            Command::Desktop(d) => self.desktop_key(d),
            Command::Snap(a) => self.snap_foreground(a),
            Command::MoveMonitor(a) => self.move_foreground_to_monitor(a),
            Command::SnapLayouts => self.toggle_snap_layouts(),
            Command::WinAlone => {}
            Command::QuickSettings => self.toggle_quick_settings(),
            Command::Calendar => self.toggle_center(),
            Command::Clipboard => self.toggle_clip(wex_core::clip::Tab::Clipboard),
            Command::Emoji => self.toggle_clip(wex_core::clip::Tab::Emoji),
            Command::Screenshot => self.start_screenshot(),
            Command::Record => self.toggle_recording(),
            Command::Palette => self.toggle_palette(),
            Command::OnTop => {
                let fg = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
                self.toggle_on_top(fg);
            }
            Command::ColorPicker => self.start_color_picker(),
            Command::Ruler => self.start_ruler(),
            Command::Shelf => self.toggle_shelf(),
            Command::Note => self.add_note_here(None),
            Command::TextFromScreen => self.start_text_capture(),
            Command::Widgets => self.toggle_widget_panel(),
            Command::Tile(t) => self.tile_command(t),
            Command::TaskbarApp { slot, how } => self.taskbar_app_key(slot, how),
            Command::FocusTaskbar => self.focus_taskbar(false),
            Command::FocusTray => self.focus_taskbar(true),
            Command::TaskbarNav(k) => self.taskbar_nav(k),
            Command::MinimizeAll => self.toggle_show_desktop(),
            Command::MinimizeOthers => self.minimize_others(),
            Command::PeekStart => self.peek_desktop(true),
            Command::PeekEnd => self.peek_desktop(false),
            Command::Project | Command::Cast => self.project_page(),
            Command::Settings => self.open_settings_key(false),
            Command::Accessibility => self.open_settings_key(true),
            Command::ScreenshotSave => self.save_full_screenshot(),
            Command::Copilot => self.copilot_key(),
        }
    }

    fn open_switcher(&mut self, back: bool) {
        if self.switch.is_some() {
            return self.switcher_key(if back { SwitcherKey::Prev } else { SwitcherKey::Next });
        }
        self.close_menu();
        if self.start_visible() {
            self.hide_start();
        }
        self.close_task_view();
        let entries = self.switchable_windows();
        if entries.is_empty() {
            return;
        }
        let entries = self.with_snap_groups(entries);
        let sel = initial_selection(entries.len(), back);
        self.switch = Some(SwitchState { entries, sel, ui: None, opened: Instant::now(), shown_ms: None, tabs: 1 });
        // As long as this person's quick Alt+Tabs need, no longer than set.
        let delay = self.quick_taps.wait_ms(self.cfg.switcher.show_delay_ms);
        if delay == 0 {
            self.show_switcher_ui();
        } else {
            // Made and drawn now, hidden: a quick switch never shows it,
            // and a held Alt shows it the moment the delay is up. The
            // delay counts from the key, not from when making it ended.
            unsafe {
                let _ = SetTimer(Some(self.controller), TIMER_SWITCHER, delay as u32, None);
            }
            self.make_switcher_ui(false);
        }
    }

    pub fn switcher_timer(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.controller), TIMER_SWITCHER);
        }
        let Some(st) = &mut self.switch else { return };
        if st.ui.is_none() {
            return self.show_switcher_ui();
        }
        match &mut st.ui {
            None => {}
            Some(ui) if !ui.shown => {
                ui.shown = true;
                st.shown_ms = Some(st.opened.elapsed().as_secs_f64() * 1000.0);
                let (hwnd, made) = (ui.hwnd, ui.made_ms);
                // Shown cloaked when it was made: uncloaking is all that is left.
                backdrop::cloak(hwnd, false);
                wex_win::uia::focus_changed(hwnd, wex_core::a11y::id(1, st.sel));
                log::info(&format!(
                    "switcher shown with {} windows {:.0} ms after the key (made ahead in {made:.1} ms)",
                    st.entries.len(),
                    st.opened.elapsed().as_secs_f64() * 1000.0
                ));
                wex_win::gfx::record_latency(wex_core::perf::lat::SWITCHER_OPEN, made);
            }
            Some(_) => {}
        }
    }

    fn switcher_key(&mut self, k: SwitcherKey) {
        let Some(st) = &mut self.switch else {
            // Alt still held after a click switched: Tab opens it again.
            if let SwitcherKey::Next | SwitcherKey::Prev = k {
                self.open_switcher(k == SwitcherKey::Prev);
            }
            return;
        };
        let n = st.entries.len();
        if n == 0 {
            return;
        }
        if matches!(k, SwitcherKey::Next | SwitcherKey::Prev | SwitcherKey::Move(_)) {
            st.tabs += 1;
        }
        // A second Tab (or an arrow) before the wait is up: this person is
        // choosing, so show the switcher now.
        let reveal = !matches!(k, SwitcherKey::Close) && st.ui.as_ref().is_some_and(|u| !u.shown);
        match k {
            SwitcherKey::Next => st.sel = (st.sel + 1) % n,
            SwitcherKey::Prev => st.sel = (st.sel + n - 1) % n,
            SwitcherKey::Move(a) => match &st.ui {
                Some(ui) => st.sel = navigate(&ui.cards, st.sel, a),
                None if a == Arrow::Right => st.sel = (st.sel + 1) % n,
                None if a == Arrow::Left => st.sel = (st.sel + n - 1) % n,
                None => {}
            },
            SwitcherKey::Close => {
                let i = st.sel;
                return self.switcher_close_window(i);
            }
        }
        if let Some(ui) = st.ui.as_ref().filter(|u| u.shown) {
            wex_win::uia::focus_changed(ui.hwnd, wex_core::a11y::id(1, st.sel));
        }
        self.paint_switcher();
        if reveal {
            self.switcher_timer();
        }
    }

    /// Close entry `i`'s window and take it out of the switcher.
    fn switcher_close_window(&mut self, i: usize) {
        let Some(st) = &mut self.switch else { return };
        if i >= st.entries.len() {
            return;
        }
        let e = st.entries.remove(i);
        let all: Vec<HWND> = match &e.group {
            Some(g) => g.members.iter().map(|m| HWND(m.id as *mut _)).collect(),
            None => vec![e.hwnd],
        };
        for h in all {
            unsafe {
                let _ = PostMessageW(Some(h), WM_SYSCOMMAND, WPARAM(SC_CLOSE as usize), LPARAM(0));
            }
        }
        if st.entries.is_empty() {
            return self.cancel_switcher();
        }
        st.sel = st.sel.min(st.entries.len() - 1);
        if let Some(ui) = st.ui.take() {
            let shown = ui.shown;
            destroy_ui(ui);
            self.make_switcher_ui(shown);
        }
    }

    fn commit_switcher(&mut self) {
        let Some(mut st) = self.switch.take() else { return };
        let target = st.entries.get(st.sel).map(|e| e.hwnd);
        let group = st.entries.get(st.sel).and_then(|e| e.group.clone());
        let shown = st.ui.as_ref().is_some_and(|u| u.shown);
        if let Some(ui) = st.ui.take() {
            destroy_ui(ui);
        }
        unsafe {
            let _ = KillTimer(Some(self.controller), TIMER_SWITCHER);
        }
        self.quick_taps.ended(st.opened.elapsed().as_secs_f32() * 1000.0, st.tabs);
        if let Some(g) = &group {
            self.restore_snap_group(g, target);
        } else if let Some(h) = target.filter(|h| unsafe { IsWindow(Some(*h)).as_bool() }) {
            sysactions::bring_to_front(h);
            log::info(&format!(
                "switched to {:?} after {:.0} ms{}",
                tracker::title(h),
                st.opened.elapsed().as_secs_f64() * 1000.0,
                if shown { "" } else { " (quick switch)" }
            ));
        }
    }

    pub fn cancel_switcher(&mut self) {
        if let Some(mut st) = self.switch.take() {
            if let Some(ui) = st.ui.take() {
                destroy_ui(ui);
            }
        }
        unsafe {
            let _ = KillTimer(Some(self.controller), TIMER_SWITCHER);
        }
    }

    fn show_switcher_ui(&mut self) {
        self.make_switcher_ui(true);
    }

    /// Make the switcher's window and draw it; `show` it too, or keep it
    /// hidden until the delay is up.
    fn make_switcher_ui(&mut self, show: bool) {
        let t0 = Instant::now();
        let fg = unsafe { GetForegroundWindow() };
        let mon = if fg.is_invalid() {
            unsafe { MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY) }
        } else {
            unsafe { MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST) }
        };
        let Some(mon) = window::monitor_info(mon) else { return };
        let scale = wex_win::gfx::ui_scale(mon.dpi);
        let gfx = self.gfx.clone();
        let Some(st) = &mut self.switch else { return };
        let big_px = (64.0 * scale).round() as u32;
        let aspects: Vec<f32> = st
            .entries
            .iter_mut()
            .map(|e| {
                if e.minimized && e.big_icon.is_none() {
                    e.big_icon = icons::window_icon(&gfx, e.hwnd, big_px);
                }
                match e.group.as_ref().and_then(|g| g.members.first()) {
                    Some(m) if m.work.height() > 0 => m.work.width() as f32 / m.work.height() as f32,
                    _ => window_aspect(e.hwnd, e.minimized),
                }
            })
            .collect();
        let m = SwitcherMetrics::default();
        let (max_w, max_h) = (mon.bounds.width() as f32 / scale * 0.9, mon.bounds.height() as f32 / scale * 0.8);
        let (cards, w, h) = switcher_layout(&aspects, max_w, max_h, &m);
        let h = h.min(max_h);
        let (wp, hp) = ((w * scale).ceil() as i32, (h * scale).ceil() as i32);
        let left = mon.bounds.left + (mon.bounds.width() - wp) / 2;
        let top = mon.bounds.top + (mon.bounds.height() - hp) / 2;
        let hwnd = match window::create_window(&CreateSpec {
            class: CLASS_SWITCHER,
            title: tr("Task Switching"),
            style: WS_POPUP,
            ex_style: WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP,
            rect: PxRect::new(left, top, left + wp, top + hp),
            owner: None,
        }) {
            Ok(h) => h,
            Err(e) => {
                log::error(&format!("switcher window: {e}"));
                return;
            }
        };
        let surface = match Surface::with_layer(&gfx, hwnd, wp as u32, hp as u32, mon.dpi, false) {
            Ok(mut s) => {
                s.set_label("switcher");
                s
            }
            Err(e) => {
                log::error(&format!("switcher surface: {e}"));
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                return;
            }
        };
        backdrop::round_corners(hwnd, false);
        backdrop::apply(hwnd, self.cfg.taskbar.backdrop, self.cfg.theme.menu_background, self.cfg.theme.tokens.dark);
        let thumbs: Vec<Vec<Thumb>> = st
            .entries
            .iter()
            .zip(&cards)
            .map(|(e, c)| match &e.group {
                // A snap group: each member's preview in its zone.
                Some(g) => g
                    .members
                    .iter()
                    .filter_map(|m| {
                        let t = Thumb::register(hwnd, HWND(m.id as *mut _))?;
                        let a = c.thumb;
                        let r =
                            Rect::new(a.x + m.frac.0 * a.w, a.y + m.frac.1 * a.h, (m.frac.2 - m.frac.0) * a.w, (m.frac.3 - m.frac.1) * a.h);
                        t.place(thumb_rect(&t, r.inset(2.0, 2.0), scale), 255);
                        Some(t)
                    })
                    .collect(),
                None if e.minimized => Vec::new(),
                None => Thumb::register(hwnd, e.hwnd)
                    .map(|t| {
                        t.place(thumb_rect(&t, c.thumb, scale), 255);
                        vec![t]
                    })
                    .unwrap_or_default(),
            })
            .collect();
        st.ui = Some(Ui {
            hwnd,
            surface,
            cards,
            thumbs,
            size: (w, h),
            hover: None,
            hover_close: false,
            tracking: false,
            shown: show,
            made_ms: 0.0,
        });
        self.paint_switcher();
        if !show {
            if let Some(ui) = self.switch.as_mut().and_then(|s| s.ui.as_mut()) {
                // Shown now, cloaked: DWM composes it while the delay runs.
                backdrop::cloak(ui.hwnd, true);
                unsafe {
                    let _ = ShowWindow(ui.hwnd, SW_SHOWNOACTIVATE);
                }
                ui.made_ms = t0.elapsed().as_secs_f64() * 1000.0;
            }
            return;
        }
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
        let n = self.switch.as_ref().map(|s| s.entries.len()).unwrap_or(0);
        log::info(&format!("switcher shown with {n} windows in {:.1} ms", t0.elapsed().as_secs_f64() * 1000.0));
        wex_win::gfx::record_latency(wex_core::perf::lat::SWITCHER_OPEN, t0.elapsed().as_secs_f64() * 1000.0);
    }

    fn paint_switcher(&mut self) {
        let glyphs = self.glyph_font();
        let theme = self.cfg.theme.clone();
        let Some(st) = &mut self.switch else { return };
        let Some(ui) = &mut st.ui else { return };
        shell::validate_paint(ui.hwnd);
        let m = SwitcherMetrics::default();
        let (entries, sel) = (&st.entries, st.sel);
        let (hover, hover_close, size) = (ui.hover, ui.hover_close, ui.size);
        let cards = ui.cards.clone();
        let has_thumb: Vec<bool> = ui.thumbs.iter().map(|t| !t.is_empty()).collect();
        let r = ui.surface.draw(|p| {
            p.clear(Color::TRANSPARENT);
            p.glass_surface(Rect::new(0.0, 0.0, size.0, size.1), &theme);
            for (i, (c, e)) in cards.iter().zip(entries).enumerate() {
                let look = CardLook {
                    title: &e.title,
                    icon: e.icon.as_ref(),
                    big_icon: e.big_icon.as_ref(),
                    selected: i == sel,
                    hovered: hover == Some(i),
                    close_hot: hover == Some(i) && hover_close,
                    no_preview: !has_thumb.get(i).copied().unwrap_or(false),
                };
                paint_card(p, c, &look, m.title_h, &theme, &glyphs);
            }
        });
        if let Err(e) = r {
            self.render_failed("switcher", &e);
        }
    }

    pub fn switch_message(&mut self, hwnd: HWND, msg: u32, _wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        // While it is still cloaked (before the delay is up), the pointer
        // must not pick a card nobody can see.
        let unseen = self.switch.as_ref().and_then(|s| s.ui.as_ref()).is_some_and(|u| !u.shown);
        if unseen && matches!(msg, WM_MOUSEMOVE | WM_LBUTTONUP) {
            return Some(LRESULT(0));
        }
        match msg {
            WM_PAINT => {
                self.paint_switcher();
                Some(LRESULT(0))
            }
            WM_MOUSEACTIVATE => Some(LRESULT(MA_NOACTIVATE as isize)),
            WM_MOUSEMOVE => {
                let Some(ui) = self.switch.as_mut().and_then(|s| s.ui.as_mut()) else { return Some(LRESULT(0)) };
                let s = ui.surface.scale();
                let (x, y) = (x_of(lp) as f32 / s, y_of(lp) as f32 / s);
                let hover = card_at(&ui.cards, x, y);
                let hot = hover.is_some_and(|i| close_rect(&ui.cards[i], SwitcherMetrics::default().title_h).contains(Point::new(x, y)));
                if !ui.tracking {
                    let mut t = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    unsafe {
                        let _ = TrackMouseEvent(&mut t);
                    }
                    ui.tracking = true;
                }
                if hover != ui.hover || hot != ui.hover_close {
                    ui.hover = hover;
                    ui.hover_close = hot;
                    self.paint_switcher();
                }
                Some(LRESULT(0))
            }
            WM_MOUSELEAVE => {
                if let Some(ui) = self.switch.as_mut().and_then(|s| s.ui.as_mut()) {
                    ui.tracking = false;
                    ui.hover = None;
                    ui.hover_close = false;
                }
                self.paint_switcher();
                Some(LRESULT(0))
            }
            WM_LBUTTONUP => {
                let Some(st) = self.switch.as_mut() else { return Some(LRESULT(0)) };
                let Some(ui) = st.ui.as_ref() else { return Some(LRESULT(0)) };
                let s = ui.surface.scale();
                let (x, y) = (x_of(lp) as f32 / s, y_of(lp) as f32 / s);
                if let Some(i) = card_at(&ui.cards, x, y) {
                    if close_rect(&ui.cards[i], SwitcherMetrics::default().title_h).contains(Point::new(x, y)) {
                        self.switcher_close_window(i);
                    } else {
                        st.sel = i;
                        st.tabs += 1;
                        self.commit_switcher();
                    }
                }
                Some(LRESULT(0))
            }
            _ => None,
        }
    }
}

impl Shell {
    pub fn switch_a11y(&mut self) -> Option<wex_core::a11y::Tree> {
        use wex_core::a11y::{id, Node, Role, Tree};
        let st = self.switch.as_ref()?;
        let ui = st.ui.as_ref()?;
        let origin = wex_win::window::window_rect(ui.hwnd);
        let scale = ui.surface.scale();
        let title_h = SwitcherMetrics::default().title_h;
        let mut t = Tree::new(Role::List, tr("Task switching"), origin);
        for (i, (e, card)) in st.entries.iter().zip(&ui.cards).enumerate() {
            let name = if e.minimized { format!("{}, minimized", e.title) } else { e.title.clone() };
            let rect = super::a11y::to_px(origin, scale, card.frame);
            let item = t.add(0, Node::item(id(1, i), Role::ListItem, name, rect).with_selected(st.sel == i).with_focus(st.sel == i));
            t.add(item, Node::button(id(2, i), tr("Close window"), super::a11y::to_px(origin, scale, close_rect(card, title_h))));
        }
        Some(t)
    }

    pub fn switch_a11y_act(&mut self, node: u32, action: wex_core::a11y::Action) {
        use wex_core::a11y::Action;
        let (cat, i) = wex_core::a11y::split_id(node);
        match (cat, action) {
            (1, Action::Invoke) => {
                if let Some(st) = self.switch.as_mut() {
                    st.sel = i.min(st.entries.len().saturating_sub(1));
                    st.tabs += 1;
                }
                self.commit_switcher();
            }
            (1, Action::Select | Action::Focus) => {
                if let Some(st) = self.switch.as_mut() {
                    st.sel = i.min(st.entries.len().saturating_sub(1));
                }
                self.paint_switcher();
            }
            (2, Action::Invoke) => self.switcher_close_window(i),
            _ => {}
        }
    }
}

fn destroy_ui(ui: Ui) {
    let hwnd = ui.hwnd;
    drop(ui.thumbs);
    drop(ui.surface);
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
}
