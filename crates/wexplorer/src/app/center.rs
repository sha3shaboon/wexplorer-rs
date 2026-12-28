//! The notification center and calendar, opened by a click on the clock,
//! Win+N or Win+Alt+D. Notifications come from Windows' own store (see
//! [`super::notify`]), grouped by app, newest first; a click opens what the
//! notification points to, a button runs its action, × dismisses it. Under
//! them, a month calendar.

use std::time::Instant;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, SYSTEMTIME, WPARAM};
use windows::Win32::Globalization::{GetDateFormatEx, GetLocaleInfoEx, ENUM_DATE_FORMATS_FLAGS, LOCALE_IFIRSTDAYOFWEEK};
use windows::Win32::Graphics::Gdi::{MonitorFromPoint, ScreenToClient, MONITOR_DEFAULTTONEAREST};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VIRTUAL_KEY, VK_ESCAPE, VK_NEXT, VK_PRIOR,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::calendar::{self, Date};
use wex_core::geom::PxRect;
use wex_core::i18n::{tr, tr_fmt};
use wex_core::taskbar::Along;
use wex_core::toast::{self, Notification};
use wex_core::{Point, Rect};
use wex_win::backdrop;
use wex_win::gfx::{Align, Gfx, Surface, TextStyle, Weight};
use wex_win::util::{from_wide, loword, wide, x_of, y_of, WM_MOUSELEAVE};
use wex_win::window::{self, CreateSpec};

use super::log;
use super::mat;
use super::motion::OpenMotion;
use super::notify;
use super::shell::{self, Shell, CLASS_CENTER};
use wex_core::motion::{stagger, Easing, Tween, Tweens};
use wex_core::symbols;
use wex_core::Color;

const W: f32 = 380.0;
const PAD: f32 = 16.0;
const NOTIF_HEADER_H: f32 = 48.0;
const CAL_H: f32 = 388.0;
const CELL: f32 = 44.0;
const EMPTY_H: f32 = 72.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CPart {
    ClearAll,
    Focus,
    GroupClear(usize),
    Card(i64),
    CardClose(i64),
    Action(i64, usize),
    PrevMonth,
    NextMonth,
    DateHeader,
    Day(Date),
}

struct CardGeom {
    id: i64,
    rect: Rect,
    title: String,
    body: String,
    body_h: f32,
    age: String,
    actions: Vec<(Rect, String, wex_core::toast::ButtonStyle)>,
    /// A progress bar under the text (content coordinates): the bar, its
    /// value (None: still unknown), and status and value text.
    progress: Option<(Rect, Option<f32>, String)>,
}

struct GroupGeom {
    name: String,
    header: Rect,
    cards: Vec<CardGeom>,
}

/// The notification list, in content coordinates (before scrolling).
struct ListLayout {
    groups: Vec<GroupGeom>,
    height: f32,
}

pub struct Center {
    pub hwnd: HWND,
    /// How it opened (and so how it closes).
    motion: OpenMotion,
    surface: Surface,
    hover: Option<CPart>,
    tracking: bool,
    scroll: f32,
    /// The month shown (year, month).
    month: (i32, u32),
    today: Date,
    selected: Option<Date>,
    first_weekday: u32,
    list: Vec<Notification>,
    names: Vec<String>,
    lay: ListLayout,
    /// How many arrived since the center was last open ("3 new").
    fresh: usize,
    /// Each notification's app mark and key, by id.
    marks: std::collections::HashMap<i64, (mat::Mark, String)>,
    tweens: Tweens,
    /// A card being swiped away by touch: its id and how far (DIPs).
    pub(super) swipe: Option<(i64, f32)>,
}

pub fn today() -> Date {
    let st = unsafe { GetLocalTime() };
    Date::new(st.wYear as i32, st.wMonth as u32, st.wDay as u32)
}

fn first_weekday() -> u32 {
    let mut buf = [0u16; 8];
    let n = unsafe { GetLocaleInfoEx(windows::core::PCWSTR::null(), LOCALE_IFIRSTDAYOFWEEK, Some(&mut buf)) };
    let v = from_wide(&buf[..(n.max(0) as usize).min(buf.len())]).trim().parse().unwrap_or(6);
    calendar::first_weekday_from_locale(v)
}

fn format_date(d: Date, pattern: &str) -> String {
    let st = SYSTEMTIME {
        wYear: d.year as u16,
        wMonth: d.month as u16,
        wDay: d.day as u16,
        wDayOfWeek: d.weekday() as u16,
        ..Default::default()
    };
    let pat = wide(pattern);
    let mut buf = [0u16; 128];
    let n = unsafe {
        GetDateFormatEx(
            windows::core::PCWSTR::null(),
            ENUM_DATE_FORMATS_FLAGS(0),
            Some(&st),
            windows::core::PCWSTR(pat.as_ptr()),
            Some(&mut buf),
            windows::core::PCWSTR::null(),
        )
    };
    from_wide(&buf[..(n.max(1) as usize - 1).min(buf.len())])
}

/// Short weekday names in the user's language, Sunday first.
fn weekday_names() -> [String; 7] {
    // 2023-01-01 was a Sunday.
    std::array::from_fn(|i| format_date(Date::new(2023, 1, 1 + i as u32), "ddd").chars().take(2).collect())
}

fn list_layout(gfx: &Gfx, list: &[Notification], names: &[String], font: &str, size: f32) -> ListLayout {
    let body_st = TextStyle::new(font, size - 1.5).wrapped();
    let inner = W - 2.0 * PAD - 72.0;
    let mut y = NOTIF_HEADER_H;
    let mut groups = Vec::new();
    // Group by app, and within an app by the toast's <header> (a
    // conversation, a batch), keeping the order of each one's newest.
    let mut order: Vec<((String, String), Vec<usize>)> = Vec::new();
    for (i, n) in list.iter().enumerate() {
        let key = (n.app.clone(), n.toast.header.as_ref().map(|h| h.id.clone()).unwrap_or_default());
        match order.iter_mut().find(|(k, _)| *k == key) {
            Some((_, v)) => v.push(i),
            None => order.push((key, vec![i])),
        }
    }
    let now = notify::now_filetime();
    for (_, idxs) in order {
        let header = Rect::new(PAD, y, W - 2.0 * PAD, 32.0);
        y += 34.0;
        let mut cards = Vec::new();
        for i in idxs {
            let n = &list[i];
            let t = &n.toast;
            let title = if t.title.is_empty() { names[i].clone() } else { t.title.clone() };
            let mut body = t.body.join("\n");
            if let Some(a) = &t.attribution {
                body = if body.is_empty() { a.clone() } else { format!("{body}\n{a}") };
            }
            let body_h = if body.is_empty() { 0.0 } else { gfx.measure_wrapped(&body, &body_st, inner).1.min(size * 1.35 * 4.0) };
            let mut h = 12.0 + 18.0 + 22.0 + if body_h > 0.0 { body_h + 4.0 } else { 0.0 } + 14.0;
            let progress = t.progress.as_ref().map(|pr| {
                let bar = Rect::new(PAD + 60.0, y + h - 6.0, inner, 6.0);
                h += 30.0;
                let line = match (pr.status.is_empty(), pr.value_text.is_empty()) {
                    (false, false) => format!("{} \u{00B7} {}", pr.status, pr.value_text),
                    (true, _) => pr.value_text.clone(),
                    (_, true) => pr.status.clone(),
                };
                (bar, pr.value, line)
            });
            let h0 = h;
            let mut actions = Vec::new();
            let acts: Vec<_> = t.actions.iter().take(3).collect();
            if !acts.is_empty() {
                let bw = (inner - 8.0 * (acts.len() - 1) as f32) / acts.len() as f32;
                for (k, a) in acts.iter().enumerate() {
                    actions.push((Rect::new(PAD + 60.0 + k as f32 * (bw + 8.0), y + h0 - 4.0, bw, 32.0), a.content.clone(), a.style));
                }
                h += 40.0;
            }
            cards.push(CardGeom {
                id: n.id,
                rect: Rect::new(PAD, y, W - 2.0 * PAD, h),
                title,
                body,
                body_h,
                age: toast::age_text(now, n.arrival),
                actions,
                progress,
            });
            y += h + 8.0;
        }
        let first = list.iter().position(|n| n.id == cards[0].id).unwrap_or(0);
        let app_name = names.get(first).cloned().unwrap_or_default();
        let name = match list.get(first).and_then(|n| n.toast.header.as_ref()).filter(|h| !h.title.is_empty()) {
            Some(h) => format!("{} \u{00B7} {app_name}", h.title),
            None => app_name,
        };
        groups.push(GroupGeom { name, header, cards });
        y += 6.0;
    }
    let height = if groups.is_empty() { NOTIF_HEADER_H + EMPTY_H } else { y + 4.0 };
    ListLayout { groups, height }
}

fn close_rect(card: Rect) -> Rect {
    Rect::new(card.right() - 38.0, card.y + 8.0, 28.0, 28.0)
}

impl Center {
    fn calendar_top(&self) -> f32 {
        self.surface.size_dip().1 - CAL_H
    }

    fn day_cells(&self) -> Vec<(Rect, calendar::Cell)> {
        let top = self.calendar_top();
        let grid = calendar::month_grid(self.month.0, self.month.1, self.first_weekday);
        let x0 = (W - 7.0 * CELL) / 2.0;
        let y0 = top + 112.0;
        grid.into_iter()
            .enumerate()
            .map(|(i, c)| (Rect::new(x0 + (i % 7) as f32 * CELL, y0 + (i / 7) as f32 * CELL, CELL, CELL), c))
            .collect()
    }

    fn nav_rects(&self) -> (Rect, Rect, Rect) {
        let top = self.calendar_top();
        let date_header = Rect::new(PAD, top + 8.0, W - 2.0 * PAD, 36.0);
        let prev = Rect::new(W - PAD - 76.0, top + 48.0, 36.0, 32.0);
        let next = Rect::new(W - PAD - 36.0, top + 48.0, 36.0, 32.0);
        (date_header, prev, next)
    }
}

impl Shell {
    /// The notification center's group headings, top first (self-test).
    pub fn center_groups(&self) -> Vec<String> {
        self.quick.center.as_ref().map(|c| c.lay.groups.iter().map(|g| g.name.clone()).collect()).unwrap_or_default()
    }

    pub fn center_is_open(&self) -> bool {
        self.quick.center.is_some()
    }

    pub fn toggle_center(&mut self) {
        if self.close_center() {
            return;
        }
        self.open_center();
    }

    pub fn open_center(&mut self) {
        let t0 = Instant::now();
        self.close_menu();
        self.close_flyout();
        self.hide_start();
        self.close_center();
        let tb = self.taskbar.rect;
        let Some(mon) = window::monitor_info(unsafe {
            MonitorFromPoint(POINT { x: tb.right - 4, y: (tb.top + tb.bottom) / 2 }, MONITOR_DEFAULTTONEAREST)
        }) else {
            return;
        };
        let s = wex_win::gfx::ui_scale(mon.dpi);
        let gap = (12.0 * s) as i32;
        let w = (W * s).ceil() as i32;
        let max_h = mon.work.bottom - mon.work.top - 2 * gap;
        let (list, names) = self.center_data();
        let lay = list_layout(&self.gfx, &list, &names, &self.cfg.theme.font_family, self.cfg.theme.font_size);
        let want = ((lay.height.max(NOTIF_HEADER_H + EMPTY_H) + CAL_H) * s).ceil() as i32;
        let h = want.min(max_h).max((CAL_H * s) as i32);
        let edge = self.taskbar.edge;
        // At the far end of the taskbar: its right, or its bottom down a side.
        let along = if edge.vertical() {
            Along::End(mon.bounds.bottom.min(tb.bottom) - gap)
        } else {
            Along::End(mon.bounds.right.min(tb.right) - gap)
        };
        let island = self.from_island.take();
        let (x, y) = match island {
            // Out of the island: centred under it (or over it, at the bottom).
            Some(r) => {
                let below = (r.top + r.bottom) / 2 < (mon.work.top + mon.work.bottom) / 2;
                let y = if below { r.bottom + gap } else { r.top - gap - h };
                wex_core::taskbar::clamp_into(((r.left + r.right) / 2 - w / 2, y), w, h, mon.work)
            }
            None => wex_core::taskbar::clamp_into(wex_core::taskbar::beside(edge, tb, w, h, gap, along), w, h, mon.work),
        };
        let rect = PxRect::new(x, y, x + w, y + h);
        let hwnd = match window::create_window(&CreateSpec {
            class: CLASS_CENTER,
            title: tr("Notification center"),
            style: WS_POPUP,
            ex_style: WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP,
            rect,
            owner: None,
        }) {
            Ok(h) => h,
            Err(e) => {
                log::error(&format!("notification center window: {e}"));
                return;
            }
        };
        let surface = match Surface::new(&self.gfx, hwnd, w as u32, h as u32, mon.dpi) {
            Ok(mut s) => {
                s.set_label("notification_center");
                s
            }
            Err(e) => {
                log::error(&format!("notification center surface: {e}"));
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                return;
            }
        };
        backdrop::round_corners(hwnd, false);
        backdrop::apply(hwnd, self.cfg.taskbar.backdrop, self.cfg.theme.menu_background, self.cfg.theme.tokens.dark);
        let today = today();
        self.quick.center = Some(Center {
            hwnd,
            surface,
            hover: None,
            tracking: false,
            scroll: 0.0,
            month: (today.year, today.month),
            today,
            selected: None,
            first_weekday: first_weekday(),
            marks: self.center_marks(&list, &names),
            list,
            names,
            lay,
            fresh: self.quick.unread,
            tweens: Tweens::default(),
            swipe: None,
            motion: OpenMotion::Rise { x: 1.0 },
        });
        if self.animations {
            let now = mat::now();
            if let Some(c) = &mut self.quick.center {
                let n: usize = c.lay.groups.iter().map(|g| g.cards.len()).sum();
                for i in 0..n {
                    c.tweens.set(i as u32, Tween::new(now, 0.0, 1.0, 0.5, Easing::SPRING).after(0.05 + stagger(i, 0.05, 0.3)));
                }
            }
        }
        self.quick.unread = 0;
        self.close_all_toasts();
        self.taskbar.invalidate();
        self.paint_center();
        if let (Some(c), Some(r)) = (&mut self.quick.center, island) {
            let (x, y) = ((r.left - rect.left) as f32, (r.top - rect.top) as f32);
            c.motion = OpenMotion::Morph { x, y, w: r.width() as f32, h: r.height() as f32 };
        }
        self.retire_overlapping(rect);
        if let Some(c) = &self.quick.center {
            self.motion().open(&c.surface, c.motion);
        }
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
            let _ = SetFocus(Some(hwnd));
        }
        log::info(&format!("notification center open in {:.1} ms", t0.elapsed().as_secs_f64() * 1000.0));
        wex_win::gfx::record_latency(wex_core::perf::lat::CENTER_OPEN, t0.elapsed().as_secs_f64() * 1000.0);
    }

    /// What stands for each notification's app: its symbol, else its icon.
    fn center_marks(&mut self, list: &[Notification], names: &[String]) -> std::collections::HashMap<i64, (mat::Mark, String)> {
        let symbols_on = self.cfg.theme.app_icons == wex_core::config::AppIcons::Symbols;
        let gfx = self.gfx.clone();
        list.iter()
            .zip(names)
            .map(|(n, name)| {
                let picture = if symbols_on && symbols::for_app(name, &n.app).is_some() {
                    None
                } else {
                    self.catalog
                        .index_of(&n.app)
                        .and_then(|i| self.catalog.apps.get(i).map(|a| a.id.clone()))
                        .and_then(|id| self.catalog.bitmap(&gfx, &id))
                };
                (n.id, (mat::mark(symbols_on, name, &n.app, picture), name.to_lowercase()))
            })
            .collect()
    }

    /// The notifications to show and their apps' names.
    fn center_data(&self) -> (Vec<Notification>, Vec<String>) {
        let list = if self.guards.hidden(wex_core::guard::Guard::NotificationStore) {
            Vec::new()
        } else {
            self.quick.notifications.as_ref().map(|n| n.visible()).unwrap_or_default()
        };
        let names = list.iter().map(|n| notify::app_display_name(&n.app, &self.catalog.apps)).collect();
        (list, names)
    }

    /// How many notifications the center shows, when it is open.
    pub fn center_count(&self) -> Option<usize> {
        self.quick.center.as_ref().map(|c| c.list.len())
    }

    pub fn close_center(&mut self) -> bool {
        match self.quick.center.take() {
            Some(c) => {
                self.retire(c.hwnd, c.surface, c.motion);
                true
            }
            None => false,
        }
    }

    /// The store changed while the center is open.
    pub fn refresh_center(&mut self) {
        if self.quick.center.is_none() {
            return;
        }
        let (list, names) = self.center_data();
        let lay = list_layout(&self.gfx, &list, &names, &self.cfg.theme.font_family, self.cfg.theme.font_size);
        let marks = self.center_marks(&list, &names);
        if let Some(c) = &mut self.quick.center {
            c.marks = marks;
            c.list = list;
            c.names = names;
            c.lay = lay;
            shell::invalidate(c.hwnd);
        }
    }

    fn paint_center(&mut self) {
        let theme = self.cfg.theme.clone();
        let week_numbers = self.cfg.quick.week_numbers;
        let focus = self.quick.focus;
        let store_off = self.guards.hidden(wex_core::guard::Guard::NotificationStore);
        let Some(c) = &mut self.quick.center else { return };
        shell::validate_paint(c.hwnd);
        let lay = &c.lay;
        let cal_top = c.calendar_top();
        let cells = c.day_cells();
        let (date_header, prev, next) = c.nav_rects();
        let (w, h) = c.surface.size_dip();
        let hover = c.hover;
        let scroll = c.scroll;
        let (month, today, selected) = (c.month, c.today, c.selected);
        let wd_names = weekday_names();
        let order = calendar::weekday_order(c.first_weekday);
        let empty = c.list.is_empty();
        let fresh = c.fresh;
        let tweens = &c.tweens;
        let now = mat::now();
        let get = |k: u32, d: f32| tweens.get(k, now, d);
        let t = &theme.tokens;
        let m = &t.m;
        let family = theme.font_family.as_str();
        let fs = theme.font_size;
        let s = |ch: char| ch.to_string();
        let marks = &c.marks;
        let swipe = c.swipe;
        let r = c.surface.draw(|p| {
            let bounds = Rect::new(0.0, 0.0, w, h);
            let big = wex_core::design::shape::SURFACE;
            let tint = if p.backdrop(bounds, big) { t.flyout } else { t.solid(t.flyout) };
            p.fill_round(bounds, big, tint);
            let text = mat::text(family, fs, Weight::Normal);
            let small = mat::text(family, fs - 1.5, Weight::Normal);
            let medium = mat::text(family, fs, Weight::SemiBold);
            let is_hover = |part: CPart| hover == Some(part);
            let hover_c = t.subtle_hover.with_alpha(t.subtle_hover.a * 1.4);
            let layer = |_on: Color, part: CPart| if is_hover(part) { hover_c } else { Color::TRANSPARENT };
            // Header: the title, an "n new" chip, clear all, do not disturb.
            p.text(
                tr("Notifications"),
                Rect::new(PAD + 4.0, 8.0, 200.0, 32.0),
                &mat::text(family, wex_core::design::ty::BODY_LARGE, Weight::SemiBold),
                m.on_surface,
            );
            let focus_r = Rect::new(w - PAD - 32.0, 8.0, 32.0, 32.0);
            let (fb, ff) = if focus { (t.accent, t.text_on_accent) } else { (Color::TRANSPARENT, m.on_surface_variant) };
            p.fill_circle(focus_r.x + 16.0, focus_r.y + 16.0, 16.0, fb);
            p.fill_circle(focus_r.x + 16.0, focus_r.y + 16.0, 16.0, layer(ff, CPart::Focus));
            let icon = if focus { symbols::DO_NOT_DISTURB_ON } else { symbols::NOTIFICATIONS };
            p.text(&s(icon), focus_r, &if focus { mat::sym_filled(18.0) } else { mat::sym(18.0) }, ff);
            if !empty {
                let clear = Rect::new(w - PAD - 32.0 - 8.0 - 76.0, 10.0, 76.0, 28.0);
                p.fill_round(clear, 14.0, t.group);
                p.fill_round(clear, 14.0, layer(m.on_surface, CPart::ClearAll));
                p.text(tr("Clear all"), clear, &mat::text(family, fs - 1.5, Weight::Normal).align(Align::Center), m.on_surface);
                if fresh > 0 {
                    let label = format!("{fresh} new");
                    let st = mat::text(family, fs - 2.0, Weight::Medium);
                    let cw = p.gfx.measure(&label, &st).0 + 34.0;
                    let chip = Rect::new(clear.x - 8.0 - cw, 12.0, cw, 24.0);
                    p.fill_round(chip, 12.0, wex_win::calm::accent_veil(t));
                    p.text(
                        &s(symbols::NOTIFICATIONS),
                        Rect::new(chip.x + 6.0, chip.y, 16.0, chip.h),
                        &mat::sym(14.0),
                        wex_win::calm::on_accent_veil(t),
                    );
                    p.text(&label, Rect::new(chip.x + 24.0, chip.y, cw - 28.0, chip.h), &st, wex_win::calm::on_accent_veil(t));
                }
            }
            p.push_clip(Rect::new(0.0, NOTIF_HEADER_H, w, cal_top - NOTIF_HEADER_H));
            if empty {
                let msg = if store_off {
                    tr("Notifications can't be read on this Windows")
                } else if focus {
                    tr("Do not disturb is on")
                } else {
                    tr("No new notifications")
                };
                p.text(msg, Rect::new(0.0, NOTIF_HEADER_H, w, EMPTY_H - 16.0), &text.clone().align(Align::Center), m.on_surface_variant);
            }
            let mut n = 0usize;
            for (gi, grp) in lay.groups.iter().enumerate() {
                let hr = Rect::new(grp.header.x, grp.header.y - scroll, grp.header.w, grp.header.h);
                p.text(
                    &grp.name,
                    Rect::new(hr.x + 6.0, hr.y, hr.w - 40.0, hr.h),
                    &mat::text(family, fs - 1.5, Weight::SemiBold),
                    m.on_surface_variant,
                );
                let gx = Rect::new(hr.right() - 28.0, hr.y + 2.0, 28.0, 28.0);
                p.fill_circle(gx.x + 14.0, gx.y + 14.0, 14.0, layer(m.on_surface, CPart::GroupClear(gi)));
                p.text(&s(symbols::CLOSE), gx, &mat::sym(16.0), m.on_surface_variant);
                for card in &grp.cards {
                    // Cards slide in from the right, one after another.
                    let e = get(n as u32, 1.0);
                    n += 1;
                    if e <= 0.001 {
                        continue;
                    }
                    // A card under a finger follows it, fading as it goes.
                    let sdx = swipe.filter(|s| s.0 == card.id).map(|s| s.1).unwrap_or(0.0);
                    let a = e.clamp(0.0, 1.0) * (1.0 - (sdx.abs() / card.rect.w.max(1.0)).min(1.0) * 0.8);
                    let dx = (1.0 - e) * 40.0 + sdx;
                    let r = Rect::new(card.rect.x + dx, card.rect.y - scroll, card.rect.w, card.rect.h);
                    let hot = is_hover(CPart::Card(card.id))
                        || is_hover(CPart::CardClose(card.id))
                        || card.actions.iter().enumerate().any(|(k, _)| is_hover(CPart::Action(card.id, k)));
                    let card_r = wex_core::design::shape::CARD;
                    p.fill_round(r, card_r, t.group.with_alpha(t.group.a * a));
                    p.stroke_round(r.inset(0.5, 0.5), card_r - 0.5, t.stroke.with_alpha(t.stroke.a * a), 1.0);
                    if hot {
                        p.fill_round(r, card_r, t.subtle_hover.with_alpha(t.subtle_hover.a * 0.6));
                    }
                    // The app: its own picture, or a line symbol on a quiet square.
                    let ir = Rect::new(r.x + 12.0, r.y + 14.0, 36.0, 36.0);
                    let (mark, key) = marks.get(&card.id).cloned().unwrap_or((mat::Mark::Symbol(symbols::NOTIFICATIONS), String::new()));
                    let tint = mat::tint_of(t, &key);
                    match &mark {
                        mat::Mark::Picture(b) => {
                            p.icon(b, ir.inset(4.0, 4.0), a);
                        }
                        mat::Mark::Symbol(c) => {
                            p.fill_round(ir, wex_core::design::shape::CONTROL, tint.container.with_alpha(a));
                            p.text(&s(*c), ir, &mat::sym(20.0), tint.on_container.with_alpha(a));
                        }
                        mat::Mark::Letter(l) => {
                            p.fill_round(ir, wex_core::design::shape::CONTROL, tint.container.with_alpha(a));
                            p.text(
                                l,
                                ir,
                                &mat::text(family, wex_core::design::ty::BODY_LARGE, Weight::Medium).align(Align::Center),
                                tint.on_container.with_alpha(a),
                            );
                        }
                    }
                    let tx = r.x + 60.0;
                    let tw = r.right() - 12.0 - tx;
                    p.text(
                        &format!("{} \u{00B7} {}", grp.name, card.age),
                        Rect::new(tx, r.y + 12.0, tw - 30.0, 18.0),
                        &small,
                        m.on_surface_variant.with_alpha(a),
                    );
                    p.text(&card.title, Rect::new(tx, r.y + 30.0, tw, 22.0), &medium, m.on_surface.with_alpha(a));
                    if hot {
                        let cr = close_rect(r);
                        p.fill_circle(cr.x + 14.0, cr.y + 14.0, 14.0, layer(m.on_surface, CPart::CardClose(card.id)));
                        p.text(&s(symbols::CLOSE), cr, &mat::sym(16.0), m.on_surface_variant);
                    }
                    if card.body_h > 0.0 {
                        let br = Rect::new(tx, r.y + 54.0, tw, card.body_h + 2.0);
                        p.text(&card.body, br, &small.clone().wrapped(), m.on_surface_variant.with_alpha(a));
                    }
                    if let Some((bar, value, line)) = &card.progress {
                        let bar = Rect::new(bar.x + dx, bar.y - scroll, bar.w, bar.h);
                        p.fill_round(bar, bar.h / 2.0, t.control.with_alpha(t.control.a * a));
                        let done = match value {
                            Some(v) => Rect::new(bar.x, bar.y, (bar.w * v).max(bar.h), bar.h),
                            None => {
                                let phase = (mat::now() % 1.6) as f32 / 1.6;
                                let x = (bar.x + bar.w * 1.33 * phase - bar.w * 0.33).max(bar.x);
                                Rect::new(x, bar.y, (x + bar.w / 3.0).min(bar.right()) - x, bar.h)
                            }
                        };
                        if done.w > 0.0 {
                            p.fill_round(done, bar.h / 2.0, t.accent.with_alpha(a));
                        }
                        p.text(line, Rect::new(bar.x, bar.bottom() + 4.0, bar.w, 18.0), &small, m.on_surface_variant.with_alpha(a));
                    }
                    for (k, (ar, label, style)) in card.actions.iter().enumerate() {
                        let ar = Rect::new(ar.x + dx, ar.y - scroll, ar.w, ar.h);
                        let (bg, fg) = mat::button_colors(t, *style, k == 0);
                        let rr = wex_core::design::shape::CONTROL.min(ar.h / 2.0);
                        p.fill_round(ar, rr, bg.with_alpha(bg.a * a));
                        if bg == t.control {
                            p.stroke_round(ar.inset(0.5, 0.5), rr - 0.5, t.control_stroke.with_alpha(t.control_stroke.a * a), 1.0);
                        }
                        p.fill_round(ar, rr, layer(fg, CPart::Action(card.id, k)));
                        p.text(label, ar, &mat::text(family, fs - 1.5, Weight::SemiBold).align(Align::Center), fg.with_alpha(a));
                    }
                }
            }
            p.pop_clip();
            // The calendar, on its own group.
            let cal = Rect::new(PAD - 4.0, cal_top + 4.0, w - 2.0 * PAD + 8.0, CAL_H - PAD);
            mat::group(p, cal, wex_core::design::shape::CARD + 2.0, t, 0.0);
            p.fill_round(date_header, 12.0, layer(m.on_surface, CPart::DateHeader));
            p.text(
                &format_date(today, &mat::weekday_date_picture(false)),
                Rect::new(date_header.x + 6.0, date_header.y, date_header.w, date_header.h),
                &medium,
                m.on_surface,
            );
            let first = Date::new(month.0, month.1, 1);
            p.text(&format_date(first, "MMMM yyyy"), Rect::new(PAD + 6.0, prev.y, 200.0, prev.h), &text, m.on_surface_variant);
            for (r, icon, part) in [(prev, symbols::CHEVRON_LEFT, CPart::PrevMonth), (next, symbols::CHEVRON_RIGHT, CPart::NextMonth)] {
                p.fill_circle(r.x + r.w / 2.0, r.y + r.h / 2.0, 16.0, layer(m.on_surface, part));
                p.text(&s(icon), r, &mat::sym(20.0), m.on_surface);
            }
            let x0 = cells.first().map(|c| c.0.x).unwrap_or(0.0);
            let wy = cal_top + 108.0;
            for (k, wd) in order.iter().enumerate() {
                p.text(
                    &wd_names[*wd as usize],
                    Rect::new(x0 + k as f32 * CELL, wy - 24.0, CELL, 20.0),
                    &small.clone().align(Align::Center),
                    m.on_surface_variant,
                );
            }
            for (i, (r, cell)) in cells.iter().enumerate() {
                if week_numbers && i % 7 == 0 {
                    p.text(
                        &cell.date.add_days(3).iso_week().to_string(),
                        Rect::new(r.x - 30.0, r.y, 26.0, r.h),
                        &small.clone().align(Align::Center),
                        m.on_surface_variant.with_alpha(0.6),
                    );
                }
                let center = (r.x + r.w / 2.0, r.y + r.h / 2.0);
                let mut fg = if cell.in_month { m.on_surface } else { m.on_surface_variant.with_alpha(0.55) };
                if cell.date == today {
                    // Today: the accent.
                    p.fill_circle(center.0, center.1, 15.0, t.accent);
                    fg = t.text_on_accent;
                } else if Some(cell.date) == selected {
                    p.stroke_round(Rect::new(center.0 - 15.0, center.1 - 15.0, 30.0, 30.0), 15.0, t.accent, 1.5);
                } else if is_hover(CPart::Day(cell.date)) {
                    p.fill_circle(center.0, center.1, 15.0, hover_c);
                }
                p.text(&cell.date.day.to_string(), *r, &text.clone().align(Align::Center), fg);
            }
            p.stroke_round_gradient(bounds.inset(0.5, 0.5), big - 0.5, t.rim, t.stroke, 1.0);
        });
        let moving = c.tweens.running(now);
        let hwnd = c.hwnd;
        if let Err(e) = r {
            self.render_failed("notification center", &e);
        } else if moving {
            shell::invalidate(hwnd);
        }
    }

    fn hit_center(&self, pt: Point) -> Option<CPart> {
        let c = self.quick.center.as_ref()?;
        let (w, _) = c.surface.size_dip();
        let cal_top = c.calendar_top();
        if pt.y >= cal_top {
            let (dh, prev, next) = c.nav_rects();
            if prev.contains(pt) {
                return Some(CPart::PrevMonth);
            }
            if next.contains(pt) {
                return Some(CPart::NextMonth);
            }
            if dh.contains(pt) {
                return Some(CPart::DateHeader);
            }
            return c.day_cells().into_iter().find(|(r, _)| r.contains(pt)).map(|(_, cell)| CPart::Day(cell.date));
        }
        if Rect::new(w - PAD - 32.0, 8.0, 32.0, 32.0).contains(pt) {
            return Some(CPart::Focus);
        }
        if !c.list.is_empty() && Rect::new(w - PAD - 32.0 - 8.0 - 76.0, 12.0, 76.0, 24.0).contains(pt) {
            return Some(CPart::ClearAll);
        }
        if pt.y < NOTIF_HEADER_H {
            return None;
        }
        let lay = &c.lay;
        let p = Point::new(pt.x, pt.y + c.scroll);
        for (gi, grp) in lay.groups.iter().enumerate() {
            if Rect::new(grp.header.right() - 28.0, grp.header.y + 2.0, 28.0, 28.0).contains(p) {
                return Some(CPart::GroupClear(gi));
            }
            for card in &grp.cards {
                if !card.rect.contains(p) {
                    continue;
                }
                if close_rect(card.rect).contains(p) {
                    return Some(CPart::CardClose(card.id));
                }
                for (k, (ar, ..)) in card.actions.iter().enumerate() {
                    if ar.contains(p) {
                        return Some(CPart::Action(card.id, k));
                    }
                }
                return Some(CPart::Card(card.id));
            }
        }
        None
    }

    pub fn dismiss_ids(&mut self, ids: &[i64]) {
        let list: Vec<Notification> =
            self.quick.center.as_ref().map(|c| c.list.iter().filter(|n| ids.contains(&n.id)).cloned().collect()).unwrap_or_default();
        if let Some(n) = &mut self.quick.notifications {
            n.dismiss(&list);
        }
        self.close_toasts_of(ids);
        self.refresh_center();
        self.clamp_center_scroll();
    }

    fn clamp_center_scroll(&mut self) {
        let Some(c) = &mut self.quick.center else { return };
        let visible = c.calendar_top() - NOTIF_HEADER_H;
        {
            c.scroll = c.scroll.clamp(0.0, (c.lay.height - NOTIF_HEADER_H - visible).max(0.0));
            shell::invalidate(c.hwnd);
        }
    }

    fn center_click(&mut self, part: CPart) {
        match part {
            CPart::ClearAll => {
                let ids: Vec<i64> = self.quick.center.as_ref().map(|c| c.list.iter().map(|n| n.id).collect()).unwrap_or_default();
                self.dismiss_ids(&ids);
            }
            CPart::Focus => {
                let on = !self.quick.focus;
                self.set_focus_mode(on);
                if let Some(c) = &self.quick.center {
                    shell::invalidate(c.hwnd);
                }
            }
            CPart::GroupClear(gi) => {
                let ids: Vec<i64> = self
                    .quick
                    .center
                    .as_ref()
                    .map(|c| c.lay.groups.get(gi).map(|g| g.cards.iter().map(|k| k.id).collect()).unwrap_or_default())
                    .unwrap_or_default();
                self.dismiss_ids(&ids);
            }
            CPart::CardClose(id) => self.dismiss_ids(&[id]),
            CPart::Card(id) | CPart::Action(id, _) => {
                let n = self.quick.center.as_ref().and_then(|c| c.list.iter().find(|n| n.id == id).cloned());
                let Some(n) = n else { return };
                let button = match part {
                    CPart::Action(_, k) => n.toast.actions.get(k).map(|a| (a.arguments.clone(), a.activation)),
                    _ => None,
                };
                self.close_center();
                notify::activate_async(n.clone(), button, Vec::new());
                // Opening a notification takes it out of the center, as in Windows.
                if let Some(store) = &mut self.quick.notifications {
                    store.dismiss(std::slice::from_ref(&n));
                }
            }
            CPart::PrevMonth | CPart::NextMonth => {
                if let Some(c) = &mut self.quick.center {
                    let d = Date::new(c.month.0, c.month.1, 1).add_months(if part == CPart::PrevMonth { -1 } else { 1 });
                    c.month = (d.year, d.month);
                    shell::invalidate(c.hwnd);
                }
            }
            CPart::DateHeader => {
                if let Some(c) = &mut self.quick.center {
                    c.month = (c.today.year, c.today.month);
                    c.selected = None;
                    shell::invalidate(c.hwnd);
                }
            }
            CPart::Day(d) => {
                if let Some(c) = &mut self.quick.center {
                    c.selected = Some(d);
                    if d.month != c.month.1 || d.year != c.month.0 {
                        c.month = (d.year, d.month);
                    }
                    shell::invalidate(c.hwnd);
                }
            }
        }
    }

    pub fn center_message(&mut self, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        if self.quick.center.as_ref().map(|c| c.hwnd) != Some(hwnd) {
            return None;
        }
        let scale = self.quick.center.as_ref().map(|c| c.surface.scale()).unwrap_or(1.0);
        let pt = Point::new(x_of(lp) as f32 / scale, y_of(lp) as f32 / scale);
        match msg {
            WM_PAINT => self.paint_center(),
            WM_LBUTTONDOWN => {
                if let Some(part) = self.hit_center(pt) {
                    self.center_click(part);
                }
            }
            WM_MOUSEMOVE => {
                let part = self.hit_center(pt);
                if let Some(c) = &mut self.quick.center {
                    if !c.tracking {
                        let mut tme = TRACKMOUSEEVENT {
                            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: hwnd,
                            dwHoverTime: 0,
                        };
                        unsafe {
                            let _ = TrackMouseEvent(&mut tme);
                        }
                        c.tracking = true;
                    }
                    if c.hover != part {
                        c.hover = part;
                        shell::invalidate(hwnd);
                    }
                }
            }
            WM_MOUSELEAVE => {
                if let Some(c) = &mut self.quick.center {
                    c.tracking = false;
                    if c.hover.take().is_some() {
                        shell::invalidate(hwnd);
                    }
                }
            }
            WM_MOUSEWHEEL => {
                let delta = (wp.0 >> 16) as u16 as i16 as f32 / 120.0;
                let mut p = POINT { x: x_of(lp), y: y_of(lp) };
                unsafe {
                    let _ = ScreenToClient(hwnd, &mut p);
                }
                let y = p.y as f32 / scale;
                let over_calendar = self.quick.center.as_ref().is_some_and(|c| y >= c.calendar_top());
                if over_calendar {
                    self.center_month(if delta > 0.0 { -1 } else { 1 });
                } else {
                    if let Some(c) = &mut self.quick.center {
                        c.scroll -= delta * 60.0;
                    }
                    self.clamp_center_scroll();
                }
            }
            WM_KEYDOWN => match VIRTUAL_KEY(wp.0 as u16) {
                VK_ESCAPE => {
                    self.close_center();
                }
                VK_PRIOR => self.center_month(-1),
                VK_NEXT => self.center_month(1),
                _ => {}
            },
            WM_ACTIVATE if loword(wp) == WA_INACTIVE => {
                self.close_center();
            }
            _ => return None,
        }
        Some(LRESULT(0))
    }

    fn center_month(&mut self, delta: i32) {
        if let Some(c) = &mut self.quick.center {
            let d = Date::new(c.month.0, c.month.1, 1).add_months(delta);
            c.month = (d.year, d.month);
            shell::invalidate(c.hwnd);
        }
    }

    /// The month the calendar shows (for the self-test).
    pub fn center_month_shown(&self) -> Option<(i32, u32)> {
        self.quick.center.as_ref().map(|c| c.month)
    }

    /// The notification ids the center lists (for the self-test).
    pub fn center_ids(&self) -> Vec<i64> {
        self.quick.center.as_ref().map(|c| c.list.iter().map(|n| n.id).collect()).unwrap_or_default()
    }
}

/// UI Automation ids of the center's parts.
mod ax {
    pub const CLEAR_ALL: u32 = 1;
    pub const FOCUS: u32 = 2;
    pub const GROUP: u32 = 3;
    pub const GROUP_CLEAR: u32 = 4;
    pub const CARD: u32 = 5;
    pub const CARD_CLOSE: u32 = 6;
    /// Card index * 8 + action index.
    pub const ACTION: u32 = 7;
    pub const PREV: u32 = 8;
    pub const NEXT: u32 = 9;
    pub const DATE_HEADER: u32 = 10;
    pub const DAY: u32 = 11;
    pub const SECTION: u32 = 12;
}

impl Shell {
    pub fn center_a11y(&mut self) -> Option<wex_core::a11y::Tree> {
        use wex_core::a11y::{id, Node, Role, Tree};
        let c = self.quick.center.as_ref()?;
        let origin = wex_win::window::window_rect(c.hwnd);
        let scale = c.surface.scale();
        let (w, _) = c.surface.size_dip();
        let px = |r: Rect| super::a11y::to_px(origin, scale, r);
        let cal_top = c.calendar_top();
        // Cards scrolled out of the list are there but off screen.
        let list_view = Rect::new(0.0, NOTIF_HEADER_H, w, cal_top - NOTIF_HEADER_H);
        let shown = |r: Rect| {
            let r = Rect::new(r.x, r.y - c.scroll, r.w, r.h);
            if r.y >= list_view.y && r.bottom() <= list_view.bottom() {
                px(r)
            } else {
                PxRect::default()
            }
        };
        let mut t = Tree::new(Role::Window, tr("Notification center"), origin);
        let notes = t.add(0, Node::new(id(ax::SECTION, 0), Role::List, tr("Notifications"), px(list_view)));
        t.add(
            0,
            Node::new(id(ax::FOCUS, 0), Role::ToggleButton, tr("Do not disturb"), px(Rect::new(w - PAD - 32.0, 8.0, 32.0, 32.0)))
                .with_toggle(self.quick.focus)
                .with_focus(false),
        );
        if !c.list.is_empty() {
            t.add(
                0,
                Node::button(
                    id(ax::CLEAR_ALL, 0),
                    tr("Clear all notifications"),
                    px(Rect::new(w - PAD - 32.0 - 8.0 - 76.0, 12.0, 76.0, 24.0)),
                ),
            );
        }
        let mut k = 0;
        for (gi, grp) in c.lay.groups.iter().enumerate() {
            let span = grp.cards.iter().map(|c| c.rect).fold(grp.header, |a, b| a.union(b));
            let g = t.add(notes, Node::new(id(ax::GROUP, gi), Role::Group, grp.name.clone(), shown(span)));
            t.add(
                g,
                Node::button(
                    id(ax::GROUP_CLEAR, gi),
                    tr_fmt("Clear notifications from {app}", &[("app", &grp.name)]),
                    shown(Rect::new(grp.header.right() - 28.0, grp.header.y + 2.0, 28.0, 28.0)),
                ),
            );
            for card in &grp.cards {
                let name = [card.title.as_str(), card.body.as_str(), card.age.as_str()]
                    .iter()
                    .filter(|s| !s.is_empty())
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(". ");
                let cn = t.add(g, Node::item(id(ax::CARD, k), Role::ListItem, name, shown(card.rect)));
                t.add(cn, Node::button(id(ax::CARD_CLOSE, k), tr("Dismiss"), shown(close_rect(card.rect))));
                for (a, (ar, label, _)) in card.actions.iter().enumerate().take(8) {
                    t.add(cn, Node::button(id(ax::ACTION, k * 8 + a), label.clone(), shown(*ar)));
                }
                k += 1;
            }
        }
        let (dh, prev, next) = c.nav_rects();
        let cal = t.add(
            0,
            Node::new(
                id(ax::SECTION, 1),
                Role::Calendar,
                format_date(Date::new(c.month.0, c.month.1, 1), "MMMM yyyy"),
                px(Rect::new(0.0, cal_top, w, CAL_H)),
            ),
        );
        t.add(
            cal,
            Node::button(
                id(ax::DATE_HEADER, 0),
                tr_fmt("Today, {date}", &[("date", &format_date(c.today, &mat::weekday_date_picture(false)))]),
                px(dh),
            ),
        );
        t.add(cal, Node::button(id(ax::PREV, 0), tr("Previous month"), px(prev)));
        t.add(cal, Node::button(id(ax::NEXT, 0), tr("Next month"), px(next)));
        for (i, (r, cell)) in c.day_cells().into_iter().enumerate() {
            let mut name = format_date(cell.date, &mat::long_date_picture());
            if cell.date == c.today {
                name.push_str(", today");
            }
            let n = Node::item(id(ax::DAY, i), Role::DataItem, name, px(r)).with_selected(c.selected == Some(cell.date)).disabled(false);
            t.add(cal, n);
        }
        Some(t)
    }

    pub fn center_a11y_act(&mut self, node: u32, action: wex_core::a11y::Action) {
        use wex_core::a11y::Action;
        if matches!(action, Action::Focus | Action::SetValue(_) | Action::SetRange(_) | Action::Collapse) {
            return;
        }
        let Some(c) = self.quick.center.as_ref() else { return };
        let (cat, i) = wex_core::a11y::split_id(node);
        let card_id = |k: usize| c.lay.groups.iter().flat_map(|g| g.cards.iter()).nth(k).map(|c| c.id);
        let part = match cat {
            ax::CLEAR_ALL => Some(CPart::ClearAll),
            ax::FOCUS => Some(CPart::Focus),
            ax::GROUP_CLEAR => Some(CPart::GroupClear(i)),
            ax::CARD => card_id(i).map(CPart::Card),
            ax::CARD_CLOSE => card_id(i).map(CPart::CardClose),
            ax::ACTION => card_id(i / 8).map(|id| CPart::Action(id, i % 8)),
            ax::PREV => Some(CPart::PrevMonth),
            ax::NEXT => Some(CPart::NextMonth),
            ax::DATE_HEADER => Some(CPart::DateHeader),
            ax::DAY => c.day_cells().get(i).map(|(_, cell)| CPart::Day(cell.date)),
            _ => None,
        };
        if let Some(p) = part {
            self.center_click(p);
        }
    }
}

/// Touch: drag to scroll, swipe a card away.
impl Shell {
    /// Scroll the list by a finger's `dy` (DIPs; down is positive). False
    /// if nothing moved (the finger is over the calendar, or at an end).
    pub(super) fn center_touch_scroll(&mut self, at: Point, dy: f32) -> bool {
        let Some(c) = &mut self.quick.center else { return false };
        if at.y >= c.calendar_top() {
            return false;
        }
        let before = c.scroll;
        c.scroll -= dy;
        self.clamp_center_scroll();
        self.quick.center.as_ref().is_some_and(|c| c.scroll != before)
    }

    /// The card under `at`, and its width: what a sideways swipe moves.
    pub(super) fn center_card_at(&self, at: Point) -> Option<(i64, f32)> {
        let id = match self.hit_center(at)? {
            CPart::Card(id) | CPart::CardClose(id) | CPart::Action(id, _) => id,
            _ => return None,
        };
        let c = self.quick.center.as_ref()?;
        let card = c.lay.groups.iter().flat_map(|g| g.cards.iter()).find(|k| k.id == id)?;
        Some((id, card.rect.w))
    }

    /// The swiped card follows the finger (`dx` from where it went down).
    pub(super) fn center_swipe(&mut self, id: i64, dx: f32) {
        if let Some(c) = &mut self.quick.center {
            c.swipe = Some((id, dx));
            c.hover = None;
            shell::invalidate(c.hwnd);
        }
    }

    /// The finger lifted: the card goes, or slides back.
    pub(super) fn center_swipe_end(&mut self, dismiss: bool) {
        let Some(c) = &mut self.quick.center else { return };
        let swiped = c.swipe.take();
        shell::invalidate(c.hwnd);
        if let (true, Some((id, _))) = (dismiss, swiped) {
            self.dismiss_ids(&[id]);
        }
    }
}
