//! The shell's side of the widget boards: what they show (gathered into a
//! [`BoardView`]), their input (clicks, drags, typing, right-click menus),
//! their menu commands, and keeping their data fresh (the meters while a
//! system monitor shows, the agenda, the photo frames).

use std::time::Instant;
use wex_core::i18n::{tr, tr_fmt};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, ReleaseCapture, SetCapture, SetFocus, VIRTUAL_KEY, VK_ESCAPE, VK_SHIFT};
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::board::{meter, Kind, Size, Where};
use wex_core::menu::MenuItem;
use wex_core::Point;
use wex_win::textbox::TextInput;

use super::board::{BoardView, Part, Typing};
use super::launch::Origin;
use super::media::MediaCmd;
use super::popup::{ids, AnchorKind, Purpose};
use super::shell::{self, Shell};
use super::{log, mat, wdata};

const DAYS: [u8; 4] = [1, 3, 7, 14];
const MINUTES: [u16; 4] = [1, 5, 15, 60];

/// Widget menu command ids (from [`ids::WIDGET_BASE`]).
mod wm {
    use super::ids::WIDGET_BASE as B;
    pub const REMOVE: u32 = B + 1;
    pub const EDIT: u32 = B + 2;
    pub const DONE: u32 = B + 3;
    pub const SETTINGS: u32 = B + 4;
    pub const REFRESH: u32 = B + 5;
    pub const CLEAR_DONE: u32 = B + 6;
    pub const KEEP_DONE: u32 = B + 7;
    pub const ANALOG: u32 = B + 8;
    pub const NOTES_FOLDER: u32 = B + 9;
    pub const PANEL: u32 = B + 10;
    pub const NEXT_PHOTO: u32 = B + 11;
    pub const SIZE: u32 = B + 20;
    pub const METER: u32 = B + 30;
    pub const DAYS: u32 = B + 40;
    pub const MINUTES: u32 = B + 50;
    pub const ADD: u32 = B + 100;
}

pub fn has_battery() -> bool {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut s = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut s) }.is_ok() && s.BatteryFlag & 128 == 0 && s.BatteryFlag != 255
}

impl Shell {
    pub fn host(&self, place: Where) -> &super::board::BoardHost {
        match place {
            Where::Desktop => &self.wdesk,
            Where::Panel => &self.wpanel.host,
        }
    }

    pub fn host_mut(&mut self, place: Where) -> &mut super::board::BoardHost {
        match place {
            Where::Desktop => &mut self.wdesk,
            Where::Panel => &mut self.wpanel.host,
        }
    }

    /// The board's window, when it shows.
    fn board_hwnd(&self, place: Where) -> Option<HWND> {
        match place {
            Where::Desktop => self.desktop.as_ref().map(|d| d.hwnd).filter(|_| self.widget_layout().is_some_and(|l| l.board.is_some())),
            Where::Panel => self.wpanel.win.as_ref().map(|w| w.hwnd),
        }
    }

    pub fn board_invalidate(&self, place: Where) {
        match place {
            Where::Desktop => {
                if let Some(h) = self.board_hwnd(place) {
                    self.widgets_invalidate(h);
                }
            }
            Where::Panel => {
                if let Some(w) = &self.wpanel.win {
                    shell::invalidate(w.hwnd);
                }
            }
        }
    }

    /// Redraw the widgets of `kind` alone (the meters' second tick).
    fn board_invalidate_kind(&self, kind: Kind) {
        if let Some(h) = self.board_hwnd(Where::Desktop) {
            if let Some(d) = &self.desktop {
                let scale = d.scale();
                for it in self.wdesk.shown().filter(|i| i.kind == kind) {
                    if let Some(r) = self.wdesk.rect_of(it.id) {
                        let r = r.inset(-6.0, -6.0);
                        let px = windows::Win32::Foundation::RECT {
                            left: (r.x * scale).floor() as i32,
                            top: (r.y * scale).floor() as i32,
                            right: ((r.x + r.w) * scale).ceil() as i32,
                            bottom: ((r.y + r.h) * scale).ceil() as i32,
                        };
                        unsafe {
                            let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(h), Some(&px), false);
                        }
                    }
                }
            }
        }
        if self.wpanel.win.is_some() && self.wpanel.host.has(kind) {
            self.board_invalidate(Where::Panel);
        }
    }

    pub fn board_view(&mut self) -> BoardView {
        let clocks = self.wdata.clocks(&self.cfg.widgets.clocks);
        let f = &self.focus_timer;
        let total = super::focus::MINUTES as f32 * 60.0;
        let media = self.quick.backends.as_ref().and_then(|b| b.media.as_ref()).and_then(|m| m.snapshot());
        let media_app = media.as_ref().map(|m| super::notify::app_display_name(&m.app, &self.catalog.apps)).unwrap_or_default();
        let time = super::taskbar::time_text(windows::Win32::Globalization::TIME_NOSECONDS);
        BoardView {
            time_h12: time.contains("AM") || time.contains("PM") || time.contains("am") || time.contains("pm"),
            day: mat::date_as("d"),
            weekday: mat::date_as("dddd"),
            month: mat::date_as("MMMM"),
            weather: self
                .weather
                .forecast
                .as_ref()
                .filter(|_| self.cfg.weather.enabled)
                .map(|w| (format!("{} {}", w.degrees(), w.word()), w.outlook(), w.symbol(), w.range())),
            weather_on: self.cfg.weather.enabled,
            battery: self.indicators.as_ref().and_then(|i| i.battery),
            focus_running: f.running(),
            focus_clock: f.clock(),
            focus_progress: if f.running() { 1.0 - f.left().as_secs_f32() / total } else { 0.0 },
            focus_done: self.widgets.focus_done(),
            meters: self.wdata.meters.clone(),
            clocks,
            agenda: self.wdata.agenda.clone(),
            agenda_state: self.wdata.agenda_state.clone(),
            agenda_sources: !self.cfg.widgets.calendar_links().is_empty() || self.cfg.widgets.windows_calendar,
            today: wdata::utc_to_local(wdata::utc_now()).div_euclid(86_400),
            media,
            media_app,
            photo_folder: self.wdata.photos.folder.clone(),
            animations: self.animations,
        }
    }

    /// Decode and upload the photo frames' pictures before a paint.
    pub fn board_prepare(&mut self, place: Where) {
        let to = self.controller.0 as isize;
        let gfx = self.gfx.clone();
        let host = match place {
            Where::Desktop => &mut self.wdesk,
            Where::Panel => &mut self.wpanel.host,
        };
        let frames: Vec<(u32, u16, Size)> =
            host.shown().filter(|i| i.kind == Kind::Photos).map(|i| (i.id, i.opts.minutes, i.size)).collect();
        for (id, minutes, size) in frames {
            let skip = host.photo_skip.get(&id).copied().unwrap_or(0);
            let Some(path) = self.wdata.photos.current(id, minutes, skip).cloned() else {
                host.pics.remove(&id);
                continue;
            };
            if host.pics.get(&id).is_some_and(|p| p.0 == path) {
                continue;
            }
            let px = if size == Size::Small { 360 } else { 720 };
            if let Some(img) = self.wdata.photos.picture(&path, px, to) {
                if let Ok(bmp) = gfx.bitmap_from_pixels(img) {
                    host.pics.insert(id, (path, bmp));
                }
            }
        }
    }

    /// Keep the widgets' data coming while they show: the meters every
    /// second, the agenda on its schedule, the photo folder.
    pub fn widgets_sync(&mut self) {
        let desk = self.widget_layout().is_some_and(|l| l.board.is_some());
        let panel = self.wpanel.win.is_some();
        let shows = |sh: &Shell, k: Kind| (desk && sh.wdesk.has(k)) || (panel && sh.wpanel.host.has(k));
        let meters = shows(self, Kind::System)
            || self.taskbar_wants_meters()
            || self.start_shows_live(wex_core::startstyle::Widget::System)
            || self.hub_wants_meters();
        self.wdata.want_meters(meters, self.controller);
        let agenda = shows(self, Kind::Agenda)
            || [&self.wdesk, &self.wpanel.host].iter().any(|h| h.shown().any(|i| i.kind == Kind::Today && i.size == Size::Large))
            || self.start_shows_live(wex_core::startstyle::Widget::Calendar)
            || self.island_wants_agenda();
        if agenda && (!self.cfg.widgets.calendar_links().is_empty() || self.cfg.widgets.windows_calendar) {
            let cfg = self.cfg.widgets.clone();
            self.wdata.refresh_agenda(&cfg, false, self.controller);
        }
        if shows(self, Kind::Photos) {
            let folder = self.cfg.widgets.photos.clone();
            self.wdata.refresh_photos(&folder);
            self.board_prepare(Where::Desktop);
            self.board_prepare(Where::Panel);
        }
    }

    /// `WM_WEX_WIDGETS`: a worker has something new.
    pub fn widgets_data(&mut self, what: usize) {
        match what {
            wdata::CHANGED_METERS => {
                if self.wdata.meters_arrived() {
                    self.board_invalidate_kind(Kind::System);
                    self.taskbar_meters_arrived();
                    if self.hub_wants_meters() {
                        if let Some(w) = &self.island.win {
                            super::shell::invalidate(w.hwnd);
                        }
                    }
                    if self.start_shows_live(wex_core::startstyle::Widget::System) {
                        self.start_invalidate();
                    }
                }
            }
            wdata::CHANGED_AGENDA => {
                if self.wdata.agenda_arrived() {
                    self.board_invalidate(Where::Desktop);
                    self.board_invalidate(Where::Panel);
                    self.start_invalidate();
                    if let Some(w) = &self.island.win {
                        super::shell::invalidate(w.hwnd);
                    }
                }
            }
            wdata::CHANGED_PHOTO => {
                self.board_prepare(Where::Desktop);
                self.board_prepare(Where::Panel);
                self.board_invalidate_kind(Kind::Photos);
            }
            _ => {}
        }
    }

    /// The board changed shape: save it, redraw, lay the icons out again.
    fn board_changed(&mut self, place: Where) {
        self.host(place).save();
        if place == Where::Desktop {
            self.desk_layout();
            self.desk_invalidate_all();
        }
        self.board_invalidate(place);
        self.widgets_sync();
    }

    fn stop_typing(&mut self, place: Where) {
        let host = self.host_mut(place);
        match host.typing.take() {
            Some(Typing::Note(id)) => host.save_note(id),
            Some(Typing::Todo(_)) => host.todo_box.edit.set_text(""),
            None => return,
        }
        self.board_invalidate(place);
    }

    /// A board's mouse and key messages, `pt` in its window's DIPs. Some
    /// when the board took the message.
    pub fn board_input(&mut self, place: Where, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM, pt: Point) -> Option<LRESULT> {
        let _ = lp;
        let gfx = self.gfx.clone();
        match msg {
            WM_MOUSEMOVE => {
                let host = self.host_mut(place);
                if let Some(d) = &mut host.drag {
                    d.at = pt;
                    if !d.moved && ((pt.x - d.from.x).abs() > 5.0 || (pt.y - d.from.y).abs() > 5.0) {
                        d.moved = true;
                    }
                    self.board_invalidate(place);
                    return Some(LRESULT(0));
                }
                if let Some(Typing::Note(id)) = host.typing {
                    if host.notes.get(&id).is_some_and(|n| n.is_dragging()) {
                        if let Some(n) = host.notes.get_mut(&id) {
                            if n.mouse_move(&gfx, pt) != TextInput::None {
                                self.board_invalidate(place);
                            }
                        }
                        return Some(LRESULT(0));
                    }
                }
                let hover = host.hit(pt);
                if hover != host.hover {
                    host.hover = hover;
                    self.board_invalidate(place);
                }
                let text = matches!(hover, Some((_, Part::NoteText)));
                if text {
                    unsafe {
                        if let Ok(c) = LoadCursorW(None, IDC_IBEAM) {
                            SetCursor(Some(c));
                        }
                    }
                }
                None
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                let hit = self.host(place).hit(pt);
                let Some((id, part)) = hit else {
                    self.stop_typing(place);
                    return None;
                };
                self.close_menu();
                if self.host(place).edit {
                    match part {
                        Part::Remove => self.widget_remove(place, id),
                        Part::EditDone => self.board_edit(place, false),
                        Part::EditAdd => {
                            let at = self.board_screen_point(place, hwnd, pt);
                            self.show_menu(Purpose::WidgetBoard(place), add_menu(), at, AnchorKind::AtPoint);
                        }
                        _ => {
                            let r = self.host(place).rect_of(id)?;
                            self.host_mut(place).drag =
                                Some(super::board::Drag { id, grab: Point::new(pt.x - r.x, pt.y - r.y), at: pt, moved: false, from: pt });
                            unsafe { SetCapture(hwnd) };
                        }
                    }
                    return Some(LRESULT(0));
                }
                if !matches!(part, Part::NoteText | Part::TodoAdd) {
                    self.stop_typing(place);
                }
                let kind = self.host(place).board.get(id).map(|i| i.kind);
                match part {
                    Part::NoteText => {
                        let family = self.cfg.theme.font_family.clone();
                        let host = self.host_mut(place);
                        if host.typing != Some(Typing::Note(id)) {
                            if let Some(Typing::Note(old)) = host.typing {
                                host.save_note(old);
                            }
                            host.typing = Some(Typing::Note(id));
                        }
                        let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
                        host.note(id, &family).mouse_down(&gfx, pt, shift, msg == WM_LBUTTONDBLCLK);
                        unsafe {
                            SetCapture(hwnd);
                            let _ = SetFocus(Some(hwnd));
                        }
                    }
                    Part::TodoAdd => {
                        let host = self.host_mut(place);
                        if host.typing != Some(Typing::Todo(id)) {
                            host.typing = Some(Typing::Todo(id));
                            host.todo_box.edit.set_text("");
                        }
                        unsafe {
                            let _ = SetFocus(Some(hwnd));
                        }
                    }
                    Part::TodoCheck(i) => {
                        let host = self.host_mut(place);
                        host.todo(id).toggle(i);
                        host.save_todo(id);
                    }
                    Part::TodoDelete(i) => {
                        let host = self.host_mut(place);
                        host.todo(id).remove(i);
                        host.save_todo(id);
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
                    Part::PhotoNext => self.widget_next_photo(place, id),
                    Part::Card | Part::Remove | Part::EditDone | Part::EditAdd => {
                        if let Some(k) = kind {
                            self.widget_open(place, id, k);
                        }
                    }
                }
                self.board_invalidate(place);
                Some(LRESULT(0))
            }
            WM_LBUTTONUP => {
                let host = self.host_mut(place);
                if let Some(d) = host.drag {
                    let cell = host.drop_cell();
                    host.drag = None;
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                    if let (true, Some((id, col, row))) = (d.moved, cell) {
                        host.board.move_to(id, col, row);
                        log::info(&format!("widgets: moved {id} to {col},{row} on the {place:?} board"));
                        self.board_changed(place);
                    } else {
                        self.board_invalidate(place);
                    }
                    return Some(LRESULT(0));
                }
                if let Some(Typing::Note(id)) = host.typing {
                    if let Some(n) = host.notes.get_mut(&id).filter(|n| n.is_dragging()) {
                        n.mouse_up();
                        unsafe {
                            let _ = ReleaseCapture();
                        }
                        return Some(LRESULT(0));
                    }
                }
                None
            }
            WM_RBUTTONUP => {
                let id = self.host(place).widget_at(pt)?;
                let at = self.board_screen_point(place, hwnd, pt);
                let items = self.widget_menu(place, id);
                self.show_menu(Purpose::Widget(place, id), items, at, AnchorKind::AtPoint);
                Some(LRESULT(0))
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                let vk = VIRTUAL_KEY(wp.0 as u16);
                let host = self.host_mut(place);
                match host.typing {
                    Some(Typing::Note(id)) => {
                        let r = host.notes.get_mut(&id).map(|n| n.key(&gfx, hwnd, vk)).unwrap_or(TextInput::None);
                        match r {
                            TextInput::Changed => host.save_note(id),
                            TextInput::Cancel => self.stop_typing(place),
                            _ => {}
                        }
                        self.board_invalidate(place);
                        Some(LRESULT(0))
                    }
                    Some(Typing::Todo(id)) => {
                        match host.todo_box.key(hwnd, vk) {
                            TextInput::Submit => {
                                let text = host.todo_box.edit.text().to_string();
                                if host.todo(id).add(&text) {
                                    host.save_todo(id);
                                }
                                host.todo_box.edit.set_text("");
                            }
                            TextInput::Cancel => self.stop_typing(place),
                            _ => {}
                        }
                        self.board_invalidate(place);
                        Some(LRESULT(0))
                    }
                    None if host.edit && vk == VK_ESCAPE => {
                        self.board_edit(place, false);
                        Some(LRESULT(0))
                    }
                    None => None,
                }
            }
            WM_CHAR => {
                let unit = wp.0 as u16;
                let host = self.host_mut(place);
                let changed = match host.typing {
                    Some(Typing::Note(id)) => {
                        let r = host.notes.get_mut(&id).map(|n| n.char(unit)).unwrap_or(TextInput::None);
                        if r == TextInput::Changed {
                            host.save_note(id);
                        }
                        true
                    }
                    Some(Typing::Todo(_)) => {
                        host.todo_box.char(unit);
                        true
                    }
                    None => false,
                };
                if changed {
                    self.board_invalidate(place);
                    return Some(LRESULT(0));
                }
                None
            }
            WM_MOUSEWHEEL => {
                // Over a note: scroll it (points are on screen).
                let host = self.host_mut(place);
                if let Some((id, Part::NoteText)) = host.hover {
                    let delta = ((wp.0 >> 16) & 0xFFFF) as u16 as i16 as i32;
                    if host.notes.get_mut(&id).is_some_and(|n| n.wheel(delta)) {
                        self.board_invalidate(place);
                    }
                    return Some(LRESULT(0));
                }
                None
            }
            _ => None,
        }
    }

    fn board_screen_point(&self, place: Where, hwnd: HWND, pt: Point) -> (i32, i32) {
        let scale = match place {
            Where::Desktop => self.desktop.as_ref().map(|d| d.scale()).unwrap_or(1.0),
            Where::Panel => self.wpanel.win.as_ref().map(|w| w.surface.scale()).unwrap_or(1.0),
        };
        // The desktop's widgets are drawn mirrored right to left.
        let pt = if place == Where::Desktop { self.desk_flip_point(pt) } else { pt };
        let mut p = windows::Win32::Foundation::POINT { x: (pt.x * scale) as i32, y: (pt.y * scale) as i32 };
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut p);
        }
        (p.x, p.y)
    }

    /// A click on a widget's card.
    fn widget_open(&mut self, place: Where, id: u32, kind: Kind) {
        match kind {
            Kind::Today | Kind::Agenda => self.open_center(),
            Kind::Battery => self.launch_simple("ms-settings:batterysaver", "", Origin::Menu),
            Kind::Focus => {
                self.focus_timer.toggle();
                self.widgets.clear_done();
                log::info(&format!("focus timer: {}", if self.focus_timer.running() { "started" } else { "stopped" }));
                self.focus_changed();
            }
            Kind::System => self.menu_command(Purpose::Desktop, ids::TASK_MANAGER),
            Kind::Clocks => self.launch_simple("ms-clock:", "", Origin::Menu),
            Kind::Photos => {
                if let Some((path, _)) = self.host(place).pics.get(&id) {
                    let p = path.to_string_lossy().into_owned();
                    self.launch_simple(&p, "", Origin::Menu);
                }
            }
            Kind::Notes | Kind::Todo | Kind::NowPlaying => {}
        }
        if place == Where::Panel && !matches!(kind, Kind::Focus | Kind::Notes | Kind::Todo | Kind::NowPlaying) {
            self.close_widget_panel();
        }
    }

    fn widget_next_photo(&mut self, place: Where, id: u32) {
        *self.host_mut(place).photo_skip.entry(id).or_insert(0) += 1;
        self.board_prepare(place);
        self.board_invalidate(place);
    }

    pub fn board_edit(&mut self, place: Where, on: bool) {
        self.stop_typing(place);
        let host = self.host_mut(place);
        host.edit = on;
        host.drag = None;
        log::info(&format!("widgets: {} editing the {place:?} board", if on { "started" } else { "done" }));
        self.board_invalidate(place);
    }

    fn widget_remove(&mut self, place: Where, id: u32) {
        let host = self.host_mut(place);
        if let Some(it) = host.board.remove(id) {
            host.pics.remove(&id);
            log::info(&format!("widgets: removed {} from the {place:?} board", it.kind.name()));
        }
        self.board_changed(place);
    }

    pub fn widget_add(&mut self, place: Where, kind: Kind) -> u32 {
        let id = self.host_mut(place).board.add(kind);
        log::info(&format!("widgets: added {} ({id}) to the {place:?} board", kind.name()));
        // A new desktop widget below the rows that fit would not show.
        if place == Where::Desktop {
            if let Some(rows) = self.widget_layout().and_then(|l| l.board).map(|b| b.rows) {
                let host = self.host_mut(place);
                if host.board.get(id).is_some_and(|i| i.row + i.cells().1 > rows) {
                    log::info("widgets: the desktop board is full; the new widget is below its last row");
                }
            }
        }
        self.board_changed(place);
        id
    }

    /// A widget's right-click menu.
    fn widget_menu(&mut self, place: Where, id: u32) -> Vec<MenuItem> {
        let Some(it) = self.host(place).board.get(id).cloned() else { return Vec::new() };
        let mut items = Vec::new();
        if it.kind.sizes().len() > 1 {
            let sizes =
                it.kind.sizes().iter().map(|s| MenuItem::action(wm::SIZE + size_index(*s), s.name()).checked(*s == it.size)).collect();
            items.push(MenuItem::submenu(tr("Si&ze"), sizes));
        }
        match it.kind {
            Kind::System => {
                let list = meter::LIST
                    .iter()
                    .enumerate()
                    .map(|(n, (flag, name))| MenuItem::action(wm::METER + n as u32, *name).checked(it.opts.meters & flag != 0))
                    .collect();
                items.push(MenuItem::submenu(tr("&Show"), list));
            }
            Kind::Clocks => {
                items.push(MenuItem::action(wm::ANALOG, tr("Clock &faces")).checked(it.opts.analog));
                items.push(MenuItem::action(wm::SETTINGS, tr("Choose &cities…")));
            }
            Kind::Agenda => {
                let days = DAYS
                    .iter()
                    .enumerate()
                    .map(|(n, d)| {
                        MenuItem::action(
                            wm::DAYS + n as u32,
                            if *d == 1 { tr("Today").to_string() } else { tr_fmt("{n} days", &[("n", d)]) },
                        )
                        .checked(it.opts.days == *d)
                    })
                    .collect();
                items.push(MenuItem::submenu(tr("&Days ahead"), days));
                items.push(MenuItem::action(wm::REFRESH, tr("&Refresh")));
                items.push(MenuItem::action(wm::SETTINGS, tr("&Calendars…")));
            }
            Kind::Photos => {
                let mins = MINUTES
                    .iter()
                    .enumerate()
                    .map(|(n, m)| {
                        let label = if *m == 60 {
                            tr("Every hour").to_string()
                        } else if *m == 1 {
                            tr("Every minute").to_string()
                        } else {
                            tr_fmt("Every {n} minutes", &[("n", m)])
                        };
                        MenuItem::action(wm::MINUTES + n as u32, label).checked(it.opts.minutes == *m)
                    })
                    .collect();
                items.push(MenuItem::action(wm::NEXT_PHOTO, tr("&Next picture")));
                items.push(MenuItem::submenu(tr("&Change picture"), mins));
                items.push(MenuItem::action(wm::SETTINGS, tr("Choose &folder…")));
            }
            Kind::Todo => {
                items.push(MenuItem::action(wm::KEEP_DONE, tr("Show &done items")).checked(it.opts.keep_done));
                items.push(MenuItem::action(wm::CLEAR_DONE, tr("C&lear done items")));
                items.push(MenuItem::action(wm::NOTES_FOLDER, tr("Open the &notes folder")));
            }
            Kind::Notes => items.push(MenuItem::action(wm::NOTES_FOLDER, tr("Open the &notes folder"))),
            _ => {}
        }
        if !items.is_empty() {
            items.push(MenuItem::Separator);
        }
        items.push(MenuItem::submenu(tr("&Add widget"), add_menu()));
        let editing = self.host(place).edit;
        items.push(if editing { MenuItem::action(wm::DONE, tr("Done &editing")) } else { MenuItem::action(wm::EDIT, tr("&Edit widgets")) });
        items.push(MenuItem::action(wm::SETTINGS, tr("Widget se&ttings")));
        items.push(MenuItem::Separator);
        items.push(MenuItem::action(wm::REMOVE, tr("&Remove widget")));
        items
    }

    /// The desktop menu's "Widgets" part.
    pub fn desk_widget_menu(&self) -> MenuItem {
        let editing = self.wdesk.edit;
        let mut items = vec![MenuItem::submenu(tr("&Add widget"), add_menu())];
        items.push(if editing { MenuItem::action(wm::DONE, tr("Done &editing")) } else { MenuItem::action(wm::EDIT, tr("&Edit widgets")) });
        if self.cfg.widgets.panel {
            items.push(MenuItem::action(wm::PANEL, tr("Open the widgets &panel")).hint("Win+W"));
        }
        items.push(MenuItem::action(wm::SETTINGS, tr("Widget se&ttings")));
        MenuItem::submenu(tr("&Widgets"), items)
    }

    /// A widget menu command, for `widget` on the `place` board (None:
    /// the board itself).
    pub fn widget_menu_command(&mut self, place: Where, widget: Option<u32>, id: u32) {
        let with = |sh: &mut Shell, f: &mut dyn FnMut(&mut wex_core::board::Item)| {
            if let Some(w) = widget {
                if let Some(it) = sh.host_mut(place).board.get_mut(w) {
                    f(it);
                }
            }
        };
        match id {
            wm::REMOVE => {
                if let Some(w) = widget {
                    self.widget_remove(place, w);
                }
            }
            wm::EDIT => self.board_edit(place, true),
            wm::DONE => self.board_edit(place, false),
            wm::PANEL => self.open_widget_panel(),
            wm::SETTINGS => {
                self.close_widget_panel();
                self.open_settings(Some(wex_core::settings::PageId::Widgets));
            }
            wm::REFRESH => {
                let cfg = self.cfg.widgets.clone();
                self.wdata.refresh_agenda(&cfg, true, self.controller);
            }
            wm::NEXT_PHOTO => {
                if let Some(w) = widget {
                    self.widget_next_photo(place, w);
                }
            }
            wm::NOTES_FOLDER => {
                let dir = super::paths::config_dir().join("notes");
                let _ = std::fs::create_dir_all(&dir);
                self.open_folder_window(&dir.to_string_lossy());
            }
            wm::CLEAR_DONE => {
                if let Some(w) = widget {
                    let host = self.host_mut(place);
                    host.todo(w).clear_done();
                    host.save_todo(w);
                    self.board_invalidate(place);
                }
            }
            wm::KEEP_DONE | wm::ANALOG => {
                with(self, &mut |it| {
                    if id == wm::KEEP_DONE {
                        it.opts.keep_done = !it.opts.keep_done;
                    } else {
                        it.opts.analog = !it.opts.analog;
                    }
                });
                self.board_changed(place);
            }
            n if (wm::SIZE..wm::SIZE + 3).contains(&n) => {
                let size = [Size::Small, Size::Medium, Size::Large][(n - wm::SIZE) as usize];
                if let Some(w) = widget {
                    self.host_mut(place).board.resize(w, size);
                    self.board_changed(place);
                }
            }
            n if (wm::METER..wm::METER + meter::LIST.len() as u32).contains(&n) => {
                let flag = meter::LIST[(n - wm::METER) as usize].0;
                with(self, &mut |it| it.opts.meters ^= flag);
                self.board_changed(place);
            }
            n if (wm::DAYS..wm::DAYS + DAYS.len() as u32).contains(&n) => {
                let d = DAYS[(n - wm::DAYS) as usize];
                with(self, &mut |it| it.opts.days = d);
                self.board_changed(place);
            }
            n if (wm::MINUTES..wm::MINUTES + MINUTES.len() as u32).contains(&n) => {
                let m = MINUTES[(n - wm::MINUTES) as usize];
                with(self, &mut |it| it.opts.minutes = m);
                self.board_changed(place);
            }
            n if (wm::ADD..wm::ADD + Kind::ALL.len() as u32).contains(&n) => {
                self.widget_add(place, Kind::ALL[(n - wm::ADD) as usize]);
            }
            _ => {}
        }
        if place == Where::Panel {
            if let Some(w) = &self.wpanel.win {
                super::startmenu::force_foreground(w.hwnd);
            }
        }
    }

    /// The minute tick: clocks, the agenda's schedule, the photo frames.
    pub fn widgets_minute(&mut self) {
        self.widgets_sync();
        self.board_invalidate(Where::Panel);
    }

    /// Settings changed: the desktop board's columns, what widgets show.
    pub fn widgets_config_changed(&mut self) {
        let cols = self.cfg.widgets.desktop_cols();
        self.wdesk.board.set_cols(cols);
        if !self.cfg.widgets.panel {
            self.close_widget_panel();
        }
        self.wdata.photos_folder_changed();
        self.widgets_sync();
    }

    /// Time spent on the widgets in the last paint (for the log).
    #[allow(dead_code)]
    pub fn widgets_paint_ms(t0: Instant) -> f64 {
        t0.elapsed().as_secs_f64() * 1000.0
    }
}

impl Shell {
    /// Boards full of widgets with something in them, for screenshots and
    /// the self-test (not saved: the user's own boards stay as they were).
    pub fn showcase_widgets(&mut self) {
        use wex_core::board::Board;
        let family = self.cfg.theme.font_family.clone();
        let mut desk = Board::new(self.cfg.widgets.desktop_cols());
        desk.add_sized(Kind::Today, Size::Medium);
        desk.add_sized(Kind::System, Size::Medium);
        let note = desk.add_sized(Kind::Notes, Size::Medium);
        desk.add_sized(Kind::Clocks, Size::Medium);
        desk.add_sized(Kind::Focus, Size::Small);
        desk.add_sized(Kind::Battery, Size::Small);
        self.wdesk.board = desk;
        self.wdesk.note(note, &family).edit.set_text("Launch notes\nPolish the widgets panel\nScreenshots for the release");
        let mut panel = Board::new(4);
        panel.add_sized(Kind::Today, Size::Large);
        panel.add_sized(Kind::Agenda, Size::Large);
        panel.add_sized(Kind::System, Size::Large);
        let todo = panel.add_sized(Kind::Todo, Size::Large);
        panel.add_sized(Kind::Clocks, Size::Medium);
        panel.add_sized(Kind::NowPlaying, Size::Medium);
        self.wpanel.host.board = panel;
        let list = self.wpanel.host.todo(todo);
        *list = wex_core::notes::TodoList::parse("- [ ] Book the venue\n- [ ] Send the invites\n- [x] Pick a date\n");
        self.wpanel.host.reenter();
        self.wdesk.reenter();
        self.desk_layout();
        self.desk_invalidate_all();
        self.widgets_sync();
    }

    /// The launch film's desktop widgets: what a person keeps there, and
    /// nothing that reads the recording machine (its CPU and memory count
    /// the recorder's own work; it has no battery).
    pub fn film_widgets(&mut self) {
        use wex_core::board::Board;
        let family = self.cfg.theme.font_family.clone();
        let mut desk = Board::new(self.cfg.widgets.desktop_cols());
        desk.add_sized(Kind::Today, Size::Medium);
        let note = desk.add_sized(Kind::Notes, Size::Medium);
        desk.add_sized(Kind::Clocks, Size::Medium);
        self.wdesk.board = desk;
        self.wdesk.note(note, &family).edit.set_text("Saturday\nFarmers' market at 9\nCall Sam about the trip");
        self.wdesk.reenter();
        self.desk_layout();
        self.desk_invalidate_all();
        self.widgets_sync();
    }
}

fn size_index(s: Size) -> u32 {
    match s {
        Size::Small => 0,
        Size::Medium => 1,
        Size::Large => 2,
    }
}

/// "Add widget": every kind, with what it is.
pub fn add_menu() -> Vec<MenuItem> {
    Kind::ALL.iter().enumerate().map(|(n, k)| MenuItem::action(wm::ADD + n as u32, k.name())).collect()
}
