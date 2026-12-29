//! The widget board host: draws a [`Board`] of widgets on a grid (the
//! desktop's, or the Win+W panel's), with each kind's painting, hover and
//! entrance springs, the edit mode (outlines, remove buttons, drag with a
//! snap preview, Done and Add pills), and the typing in notes and to-do
//! lists. What the widgets show is gathered by the shell into a
//! [`BoardView`] first; the host keeps only its own state.

use std::collections::HashMap;
use std::path::PathBuf;
use wex_core::i18n::{tr, tr_fmt, tx};

use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;

use wex_core::board::{meter, Board, Grid, Item, Kind, Size, Where};
use wex_core::config::Theme;
use wex_core::design::Tokens;
use wex_core::ics::Event;
use wex_core::meters::{self, Meters, Series};
use wex_core::motion::{dur, stagger, Easing, Tween, Tweens};
use wex_core::notes::TodoList;
use wex_core::{symbols, Color, Point, Rect};
use wex_win::gfx::{Align, Painter, TextStyle, Weight};
use wex_win::notebox::NoteBox;
use wex_win::textbox::TextBox;

use super::indicators::BatteryState;
use super::mat;
use super::media::MediaSnapshot;
use super::wdata::{AgendaState, ClockNow};

const DAY: i64 = 86_400;
const RADIUS: f32 = 22.0;

/// What a click on a widget lands on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Card,
    Remove,
    TodoCheck(usize),
    TodoDelete(usize),
    TodoAdd,
    NoteText,
    MediaPrev,
    MediaToggle,
    MediaNext,
    PhotoNext,
    /// Edit mode's Done pill (widget 0).
    EditDone,
    /// Edit mode's Add pill (widget 0).
    EditAdd,
}

/// Where typing goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Typing {
    Note(u32),
    Todo(u32),
}

#[derive(Debug, Clone, Copy)]
pub struct Drag {
    pub id: u32,
    /// The grab point from the card's top left.
    pub grab: Point,
    pub at: Point,
    /// The pointer moved far enough to be a drag.
    pub moved: bool,
    pub from: Point,
}

/// Everything a paint shows, gathered by the shell.
pub struct BoardView {
    pub time_h12: bool,
    pub day: String,
    pub weekday: String,
    pub month: String,
    pub weather: Option<(String, String, char, String)>,
    pub weather_on: bool,
    pub battery: Option<BatteryState>,
    pub focus_running: bool,
    pub focus_clock: String,
    pub focus_progress: f32,
    pub focus_done: bool,
    pub meters: Meters,
    pub clocks: Vec<ClockNow>,
    pub agenda: Vec<Event>,
    pub agenda_state: AgendaState,
    /// Calendars are set up (links, or Windows' own allowed).
    pub agenda_sources: bool,
    /// Today's local day number.
    pub today: i64,
    pub media: Option<MediaSnapshot>,
    pub media_app: String,
    pub photo_folder: String,
    pub animations: bool,
}

pub struct BoardHost {
    pub place: Where,
    pub board: Board,
    tweens: Tweens,
    entered: bool,
    pub hover: Option<(u32, Part)>,
    shown_hover: Option<u32>,
    pub edit: bool,
    pub drag: Option<Drag>,
    /// Click targets, as last drawn.
    hot: Vec<(Rect, u32, Part)>,
    pub typing: Option<Typing>,
    pub notes: HashMap<u32, NoteBox>,
    pub todos: HashMap<u32, TodoList>,
    pub todo_box: TextBox,
    /// Photo frames' pictures: widget id -> (path, bitmap).
    pub pics: HashMap<u32, (PathBuf, ID2D1Bitmap1)>,
    pub photo_skip: HashMap<u32, usize>,
    pub art: Option<(usize, ID2D1Bitmap1)>,
    /// The last grid drawn on.
    pub grid: Option<Grid>,
    /// Rows that show (the desktop's work area ends).
    pub rows: Option<u16>,
}

fn notes_dir() -> PathBuf {
    super::paths::config_dir().join("notes")
}

fn board_file(place: Where) -> PathBuf {
    super::paths::config_dir().join(match place {
        Where::Desktop => "widgets-desktop.json",
        Where::Panel => "widgets-panel.json",
    })
}

fn place_name(place: Where) -> &'static str {
    match place {
        Where::Desktop => "desktop",
        Where::Panel => "panel",
    }
}

fn s(c: char) -> String {
    c.to_string()
}

/// "09:30" or "9:30 AM" for civil seconds.
pub fn hm(civil: i64, h12: bool) -> String {
    let secs = civil.rem_euclid(DAY);
    let (h, m) = (secs / 3600, secs / 60 % 60);
    if h12 {
        let hh = if h % 12 == 0 { 12 } else { h % 12 };
        format!("{hh}:{m:02} {}", if h < 12 { tr("AM") } else { tr("PM") })
    } else {
        format!("{h:02}:{m:02}")
    }
}

fn day_label(day: i64, today: i64) -> String {
    match day - today {
        0 => tr("Today").into(),
        1 => tr("Tomorrow").into(),
        _ => {
            let (_, m, d) = wex_core::ics::civil_from_days(day);
            let wd = wex_core::i18n::weekday_short(wex_core::ics::weekday(day) as usize);
            format!("{wd} {d} {}", wex_core::i18n::month_short(m))
        }
    }
}

impl BoardHost {
    pub fn new(place: Where, battery: bool) -> BoardHost {
        let board = std::fs::read_to_string(board_file(place)).ok().and_then(|t| Board::from_json(&t)).unwrap_or_else(|| match place {
            Where::Desktop => Board::desktop_default(battery),
            Where::Panel => Board::panel_default(),
        });
        let mut todo_box = TextBox::new(mat::text("Segoe UI Variable Text", wex_core::design::ty::BODY, Weight::Normal));
        todo_box.placeholder = tr("Add a task").into();
        BoardHost {
            place,
            board,
            tweens: Tweens::default(),
            entered: false,
            hover: None,
            shown_hover: None,
            edit: false,
            drag: None,
            hot: Vec::new(),
            typing: None,
            notes: HashMap::new(),
            todos: HashMap::new(),
            todo_box,
            pics: HashMap::new(),
            photo_skip: HashMap::new(),
            art: None,
            grid: None,
            rows: None,
        }
    }

    /// Play the entrance again (the panel opening).
    pub fn reenter(&mut self) {
        self.entered = false;
        self.tweens = Tweens::default();
        self.shown_hover = None;
    }

    pub fn save(&self) {
        let path = board_file(self.place);
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Err(e) = std::fs::write(&path, self.board.to_json()) {
            super::log::warn(&format!("widgets: saving {}: {e}", path.display()));
        }
    }

    fn note_path(&self, id: u32) -> PathBuf {
        notes_dir().join(format!("{}-{id}.md", place_name(self.place)))
    }

    fn todo_path(&self, id: u32) -> PathBuf {
        notes_dir().join(format!("{}-{id}-todo.md", place_name(self.place)))
    }

    pub fn note(&mut self, id: u32, family: &str) -> &mut NoteBox {
        let path = self.note_path(id);
        self.notes.entry(id).or_insert_with(|| {
            let mut b = NoteBox::new(mat::text(family, wex_core::design::ty::BODY, Weight::Normal));
            b.placeholder = tr("Write something…").into();
            b.edit.set_text(&std::fs::read_to_string(path).unwrap_or_default().replace("\r\n", "\n"));
            b.edit.end(false);
            b
        })
    }

    pub fn save_note(&self, id: u32) {
        if let Some(n) = self.notes.get(&id) {
            let _ = std::fs::create_dir_all(notes_dir());
            let _ = std::fs::write(self.note_path(id), n.edit.text().replace('\n', "\r\n"));
        }
    }

    pub fn todo(&mut self, id: u32) -> &mut TodoList {
        let path = self.todo_path(id);
        self.todos.entry(id).or_insert_with(|| TodoList::parse(&std::fs::read_to_string(path).unwrap_or_default()))
    }

    pub fn save_todo(&self, id: u32) {
        if let Some(t) = self.todos.get(&id) {
            let _ = std::fs::create_dir_all(notes_dir());
            let _ = std::fs::write(self.todo_path(id), t.to_markdown().replace('\n', "\r\n"));
        }
    }

    /// The widgets that show (the desktop drops those below its last row).
    pub fn shown(&self) -> impl Iterator<Item = &Item> {
        let rows = self.rows;
        self.board.items.iter().filter(move |i| rows.is_none_or(|r| i.row + i.cells().1 <= r))
    }

    pub fn has(&self, kind: Kind) -> bool {
        self.shown().any(|i| i.kind == kind)
    }

    pub fn moving(&self) -> bool {
        self.tweens.running(mat::now())
    }

    /// What is at `pt`.
    pub fn hit(&self, pt: Point) -> Option<(u32, Part)> {
        // Later entries are drawn on top (remove buttons, controls).
        self.hot.iter().rev().find(|(r, _, _)| r.contains(pt)).map(|(_, id, part)| (*id, *part))
    }

    /// The widget under `pt`.
    pub fn widget_at(&self, pt: Point) -> Option<u32> {
        let g = self.grid?;
        self.shown().find(|i| g.rect(i).contains(pt)).map(|i| i.id)
    }

    /// The card's rect on screen.
    pub fn rect_of(&self, id: u32) -> Option<Rect> {
        let g = self.grid?;
        self.board.get(id).map(|i| g.rect(i))
    }

    /// The cell a drag would drop into.
    pub fn drop_cell(&self) -> Option<(u32, u16, u16)> {
        let d = self.drag.filter(|d| d.moved)?;
        let g = self.grid?;
        let item = self.board.get(d.id)?;
        let (w, _) = item.cells();
        let (col, row) = g.snap(d.at.x - d.grab.x, d.at.y - d.grab.y, self.board.cols, w);
        let row = self.rows.map(|r| row.min(r.saturating_sub(item.cells().1))).unwrap_or(row);
        Some((d.id, col, row))
    }

    pub fn paint(&mut self, p: &mut Painter, grid: Grid, rows: Option<u16>, v: &BoardView, theme: &Theme) {
        self.grid = Some(grid);
        self.rows = rows;
        self.hot.clear();
        let now = mat::now();
        if !self.entered {
            self.entered = true;
            if v.animations {
                for (n, it) in self.board.items.iter().enumerate() {
                    self.tweens.set(
                        it.id * 4,
                        Tween::new(now, 0.0, 1.0, dur::DESKTOP, Easing::EmphasizedDecelerate)
                            .after(0.15 + stagger(n, dur::DESKTOP_STAGGER_STEP, dur::DESKTOP_STAGGER_MAX)),
                    );
                }
            }
        }
        let hover_id = self.hover.map(|h| h.0).filter(|_| !self.edit);
        if self.shown_hover != hover_id {
            let (secs, ease, out) = mat::hover_motion(v.animations);
            if let Some(h) = self.shown_hover {
                self.tweens.toward(h * 4 + 1, now, 1.0, 0.0, secs, out);
            }
            if let Some(h) = hover_id {
                self.tweens.toward(h * 4 + 1, now, 0.0, 1.0, secs, ease);
            }
            self.shown_hover = hover_id;
        }
        let t = &theme.tokens;
        let family = theme.font_family.clone();
        let drop = self.drop_cell();
        let items: Vec<Item> = self.shown().cloned().collect();
        // The drop target first, under the cards.
        if let Some((id, col, row)) = drop {
            if let Some(it) = self.board.get(id) {
                let (w, h) = it.cells();
                let r = grid.cell_rect(col, row, w, h);
                p.fill_round(r, RADIUS, t.accent.with_alpha(0.16));
                p.stroke_round(r.inset(0.5, 0.5), RADIUS, t.accent.with_alpha(0.7), 1.5);
            }
        }
        let dragging = self.drag.filter(|d| d.moved).map(|d| d.id);
        for it in &items {
            if Some(it.id) == dragging {
                continue;
            }
            let e = self.tweens.get(it.id * 4, now, 1.0).clamp(0.0, 1.0);
            let lift = self.tweens.get(it.id * 4 + 1, now, if hover_id == Some(it.id) { 1.0 } else { 0.0 }).clamp(0.0, 1.3);
            let base = grid.rect(it);
            let r = Rect::new(base.x, base.y + (1.0 - e) * 18.0, base.w, base.h);
            let r = mat::scaled(r, 1.0 + 0.015 * lift);
            self.paint_item(p, it, r, e, v, theme, &family);
            if self.edit {
                self.edit_chrome(p, it, r, t);
            }
        }
        if let (Some(id), Some(d)) = (dragging, self.drag) {
            if let Some(it) = self.board.get(id).cloned() {
                let base = grid.rect(&it);
                let r = Rect::new(d.at.x - d.grab.x, d.at.y - d.grab.y, base.w, base.h);
                let r = mat::scaled(r, 1.04);
                self.paint_item(p, &it, r, 0.92, v, theme, &family);
                p.stroke_round(r, RADIUS, t.accent, 2.0);
            }
        }
        if self.edit {
            self.edit_pills(p, grid, t, &family);
        }
    }

    fn edit_chrome(&mut self, p: &mut Painter, it: &Item, r: Rect, t: &Tokens) {
        p.stroke_round(r.inset(0.5, 0.5), RADIUS, t.accent.with_alpha(0.75), 1.5);
        // The remove button, on the corner.
        let c = Rect::new(r.right() - 26.0, r.y - 6.0, 30.0, 30.0);
        p.fill_circle(c.x + 15.0, c.y + 15.0, 12.0, t.m.surface_container_highest);
        p.stroke_round(Rect::new(c.x + 3.0, c.y + 3.0, 24.0, 24.0), 12.0, t.stroke, 1.0);
        p.text(&s(symbols::CLOSE), Rect::new(c.x + 6.0, c.y + 6.0, 18.0, 18.0), &mat::sym(14.0).align(Align::Center), t.m.on_surface);
        self.hot.push((c, it.id, Part::Remove));
    }

    fn edit_pills(&mut self, p: &mut Painter, grid: Grid, t: &Tokens, family: &str) {
        let st = mat::text(family, wex_core::design::ty::BODY, Weight::SemiBold).align(Align::Center);
        let y = grid.y - 40.0;
        let done = Rect::new(grid.x + Grid::width(self.board.cols) - 84.0, y, 84.0, 30.0);
        wex_win::calm::button(p, done, tr("Done"), &st, wex_win::calm::Kind::Primary, wex_win::calm::State::default(), t);
        self.hot.push((done, 0, Part::EditDone));
        let add = Rect::new(done.x - 8.0 - 128.0, y, 128.0, 30.0);
        mat::island(p, add, wex_core::design::shape::CONTROL, t.flyout, t);
        p.text(&s(symbols::ADD), Rect::new(add.x + 10.0, add.y, 20.0, add.h), &mat::sym(16.0), t.text_accent);
        p.text(
            tr("Add widget"),
            Rect::new(add.x + 30.0, add.y, add.w - 38.0, add.h),
            &mat::text(family, wex_core::design::ty::BODY, Weight::SemiBold),
            t.m.on_surface,
        );
        self.hot.push((add, 0, Part::EditAdd));
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_item(&mut self, p: &mut Painter, it: &Item, r: Rect, e: f32, v: &BoardView, theme: &Theme, family: &str) {
        let t = &theme.tokens;
        // Glass, faded in with its widget.
        if e >= 0.999 {
            mat::island(p, r, RADIUS, t.flyout, t);
        } else if p.push_round_clip(r.inset(-24.0, -24.0), 0.0, e) {
            mat::island(p, r, RADIUS, t.flyout, t);
            p.pop_layer();
        }
        self.hot.push((r, it.id, Part::Card));
        let ctx = Ctx { t, family, e };
        match it.kind {
            Kind::Today => paint_today(p, it, r, &ctx, v),
            Kind::Battery => paint_battery(p, r, &ctx, v),
            Kind::Focus => paint_focus(p, r, &ctx, v),
            Kind::System => paint_system(p, it, r, &ctx, v),
            Kind::Notes => self.paint_note(p, it, r, &ctx, theme),
            Kind::Todo => self.paint_todo(p, it, r, &ctx, theme),
            Kind::Agenda => paint_agenda(p, it, r, &ctx, v),
            Kind::Clocks => paint_clocks(p, it, r, &ctx, v),
            Kind::NowPlaying => self.paint_media(p, it, r, &ctx, v),
            Kind::Photos => self.paint_photo(p, it, r, &ctx, v),
        }
    }

    fn paint_note(&mut self, p: &mut Painter, it: &Item, r: Rect, c: &Ctx, theme: &Theme) {
        let typing = self.typing == Some(Typing::Note(it.id));
        let fam = c.family.to_string();
        header(p, r, symbols::STICKY_NOTE_2, c.t.tints[0].fill, tr("Note"), c);
        let body = Rect::new(r.x + 16.0, r.y + 40.0, r.w - 32.0, r.h - 52.0);
        let n = self.note(it.id, &fam);
        n.paint(p, body, theme, typing, typing);
        self.hot.push((body, it.id, Part::NoteText));
    }

    fn paint_todo(&mut self, p: &mut Painter, it: &Item, r: Rect, c: &Ctx, theme: &Theme) {
        let t = c.t;
        let list = self.todo(it.id).clone();
        header(p, r, symbols::CHECKLIST, t.tints[1].fill, "To do", c);
        let sum = list.summary();
        p.text(
            &sum,
            Rect::new(r.x + 16.0, r.y + 10.0, r.w - 32.0, 22.0),
            &mat::text(c.family, wex_core::design::ty::CAPTION, Weight::Normal).align(Align::Trailing),
            t.m.on_surface_variant.with_alpha(c.e),
        );
        let row_h = 24.0;
        let add = Rect::new(r.x + 10.0, r.bottom() - 34.0, r.w - 20.0, 26.0);
        let top = r.y + 38.0;
        let fits = (((add.y - 2.0) - top) / row_h).floor().max(0.0) as usize;
        let shown = list.shown(it.opts.keep_done);
        let st = mat::text(c.family, wex_core::design::ty::BODY, Weight::Normal);
        let hover = self.hover.filter(|h| h.0 == it.id).map(|h| h.1);
        for (n, &i) in shown.iter().take(fits).enumerate() {
            let todo = &list.items[i];
            let y = top + n as f32 * row_h;
            let check = Rect::new(r.x + 12.0, y, 24.0, row_h);
            let icon = if todo.done { symbols::CHECK_BOX } else { symbols::CHECK_BOX_OUTLINE_BLANK };
            let ic = if todo.done { t.text_accent } else { t.m.on_surface_variant };
            p.text(&s(icon), check, &mat::sym(18.0), ic.with_alpha(c.e));
            self.hot.push((check, it.id, Part::TodoCheck(i)));
            let row = Rect::new(r.x + 40.0, y, r.w - 72.0, row_h);
            let col = if todo.done { t.m.on_surface_variant.with_alpha(0.7 * c.e) } else { t.m.on_surface.with_alpha(c.e) };
            p.text(&todo.text, row, &st, col);
            if todo.done {
                let w = p.gfx.measure(&todo.text, &st).0.min(row.w);
                p.line(row.x, y + row_h / 2.0 + 0.5, row.x + w, y + row_h / 2.0 + 0.5, col, 1.0);
            }
            let rowall = Rect::new(r.x + 8.0, y, r.w - 16.0, row_h);
            let hovered = matches!(hover, Some(Part::TodoCheck(k)) | Some(Part::TodoDelete(k)) if k == i);
            let del = Rect::new(rowall.right() - 24.0, y, 24.0, row_h);
            if hovered {
                p.text(&s(symbols::CLOSE), del, &mat::sym(16.0), t.m.on_surface_variant.with_alpha(c.e));
            }
            self.hot.push((del, it.id, Part::TodoDelete(i)));
        }
        if shown.len() > fits {
            let more = tr_fmt("+{n} more", &[("n", &(shown.len() - fits))]);
            p.text(
                &more,
                Rect::new(r.x + 16.0, add.y - 18.0, r.w - 32.0, 16.0),
                &mat::text(c.family, wex_core::design::ty::CAPTION, Weight::Normal).align(Align::Trailing),
                t.m.on_surface_variant.with_alpha(c.e),
            );
        }
        // The add row: a field while typing.
        if self.typing == Some(Typing::Todo(it.id)) {
            p.fill_round(add, 13.0, t.control);
            p.stroke_round(add, 13.0, t.accent, 1.0);
            self.todo_box.style = mat::text(c.family, wex_core::design::ty::BODY, Weight::Normal);
            self.todo_box.paint_text(p, Rect::new(add.x + 18.0, add.y, add.w - 22.0, add.h), theme, true, true);
        } else {
            mat::group(p, add, 13.0, t, if hover == Some(Part::TodoAdd) { 1.0 } else { 0.0 });
            p.text(&s(symbols::ADD), Rect::new(add.x + 8.0, add.y, 20.0, add.h), &mat::sym(16.0), t.text_accent.with_alpha(c.e));
            p.text(tr("Add a task"), Rect::new(add.x + 30.0, add.y, add.w - 36.0, add.h), &st, t.m.on_surface_variant.with_alpha(c.e));
        }
        self.hot.push((add, it.id, Part::TodoAdd));
    }

    fn paint_media(&mut self, p: &mut Painter, it: &Item, r: Rect, c: &Ctx, v: &BoardView) {
        let t = c.t;
        let Some(m) = &v.media else {
            let mid = Rect::new(r.x, r.y + r.h / 2.0 - 34.0, r.w, 30.0);
            p.text(&s(symbols::MUSIC_NOTE), mid, &mat::sym(26.0).align(Align::Center), t.tints[5].fill.with_alpha(c.e));
            p.text(
                tr("Nothing playing"),
                Rect::new(r.x, mid.bottom() + 4.0, r.w, 20.0),
                &mat::text(c.family, wex_core::design::ty::BODY, Weight::SemiBold).align(Align::Center),
                t.m.on_surface.with_alpha(c.e),
            );
            p.text(
                tr("Music and videos show here"),
                Rect::new(r.x, mid.bottom() + 24.0, r.w, 18.0),
                &mat::text(c.family, wex_core::design::ty::CAPTION, Weight::Normal).align(Align::Center),
                t.m.on_surface_variant.with_alpha(c.e),
            );
            return;
        };
        let large = it.size == Size::Large;
        let art = if large {
            Rect::new(r.x + 12.0, r.y + 12.0, r.w - 24.0, r.h - 112.0)
        } else {
            Rect::new(r.x + 12.0, r.y + 12.0, r.h - 24.0, r.h - 24.0)
        };
        let bmp = m.art.as_ref().and_then(|a| {
            let key = std::sync::Arc::as_ptr(a) as usize;
            if self.art.as_ref().map(|x| x.0) != Some(key) {
                self.art = wex_win::gfx::decode_image_bytes(a, wex_win::gfx::DecodeFit::Cover(320, 320))
                    .ok()
                    .and_then(|img| p.gfx.bitmap_from_pixels(&img).ok())
                    .map(|b| (key, b));
            }
            self.art.as_ref().map(|x| x.1.clone())
        });
        match &bmp {
            Some(b) if p.push_round_clip(art, 14.0, c.e) => {
                p.bitmap_cover(b, art, 1.0);
                p.pop_layer();
            }
            _ => {
                p.fill_round(art, 14.0, t.tints[5].container.with_alpha(c.e));
                p.text(&s(symbols::MUSIC_NOTE), art, &mat::sym(28.0).align(Align::Center), t.tints[5].on_container.with_alpha(c.e));
            }
        }
        let (tx, ty, tw) = if large {
            (r.x + 16.0, art.bottom() + 10.0, r.w - 32.0)
        } else {
            (art.right() + 12.0, r.y + 14.0, r.right() - art.right() - 24.0)
        };
        let title = if m.title.is_empty() { "Untitled" } else { m.title.as_str() };
        p.text(
            title,
            Rect::new(tx, ty, tw, 20.0),
            &mat::text(c.family, wex_core::design::ty::BODY, Weight::SemiBold),
            t.m.on_surface.with_alpha(c.e),
        );
        let sub = if m.artist.is_empty() { v.media_app.as_str() } else { m.artist.as_str() };
        p.text(
            sub,
            Rect::new(tx, ty + 20.0, tw, 18.0),
            &mat::text(c.family, wex_core::design::ty::CAPTION, Weight::Normal),
            t.m.on_surface_variant.with_alpha(c.e),
        );
        // Controls.
        let by = if large { r.bottom() - 48.0 } else { r.bottom() - 44.0 };
        let bx = if large { r.x + r.w / 2.0 - 60.0 } else { tx - 4.0 };
        let hover = self.hover.filter(|h| h.0 == it.id).map(|h| h.1);
        // Left to right even in a right-to-left language.
        let buttons = wex_core::i18n::transport_order(
            [
                (symbols::SKIP_PREVIOUS, Part::MediaPrev, m.can_prev),
                (if m.playing { symbols::PAUSE } else { symbols::PLAY_ARROW }, Part::MediaToggle, m.can_toggle),
                (symbols::SKIP_NEXT, Part::MediaNext, m.can_next),
            ],
            p.mirrored(),
        );
        for (n, (icon, part, on)) in buttons.into_iter().enumerate() {
            let b = Rect::new(bx + n as f32 * 40.0, by, 36.0, 36.0);
            let main = part == Part::MediaToggle;
            if main {
                p.fill_circle(b.x + 18.0, b.y + 18.0, 18.0, t.accent.with_alpha(c.e));
            } else if hover == Some(part) {
                p.fill_circle(b.x + 18.0, b.y + 18.0, 18.0, t.subtle_hover);
            }
            let col = if main { t.text_on_accent } else { t.m.on_surface };
            p.text(&s(icon), b, &mat::sym_filled(20.0).align(Align::Center), col.with_alpha(if on { c.e } else { 0.4 * c.e }));
            if on {
                self.hot.push((b, it.id, part));
            }
        }
    }

    fn paint_photo(&mut self, p: &mut Painter, it: &Item, r: Rect, c: &Ctx, v: &BoardView) {
        let t = c.t;
        match self.pics.get(&it.id) {
            Some((path, b)) => {
                if p.push_round_clip(r, RADIUS, c.e) {
                    p.bitmap_cover(b, r, 1.0);
                    p.pop_layer();
                }
                let hovered = self.hover.is_some_and(|h| h.0 == it.id) && !self.edit;
                if hovered {
                    // The picture's name and a next button, on a shade.
                    let band = Rect::new(r.x, r.bottom() - 40.0, r.w, 40.0);
                    p.push_round_clip(r, RADIUS, 1.0);
                    p.fill_rect(band, Color::BLACK.with_alpha(0.4));
                    p.pop_layer();
                    let name = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    p.text(
                        &name,
                        Rect::new(band.x + 14.0, band.y, band.w - 56.0, band.h),
                        &mat::text(c.family, wex_core::design::ty::CAPTION, Weight::Normal),
                        Color::WHITE,
                    );
                    let nb = Rect::new(band.right() - 40.0, band.y + 4.0, 32.0, 32.0);
                    p.text(&s(symbols::SKIP_NEXT), nb, &mat::sym_filled(20.0).align(Align::Center), Color::WHITE);
                    self.hot.push((nb, it.id, Part::PhotoNext));
                }
            }
            None => {
                let mid = Rect::new(r.x, r.y + r.h / 2.0 - 34.0, r.w, 30.0);
                p.text(&s(symbols::PHOTO), mid, &mat::sym(26.0).align(Align::Center), t.tints[4].fill.with_alpha(c.e));
                if it.size != Size::Small {
                    let folder =
                        std::path::Path::new(&v.photo_folder).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    let line = if folder.is_empty() {
                        tr("No pictures folder").to_string()
                    } else {
                        tr_fmt("Pictures from {folder}", &[("folder", &folder)])
                    };
                    p.text(
                        &line,
                        Rect::new(r.x + 12.0, mid.bottom() + 4.0, r.w - 24.0, 20.0),
                        &mat::text(c.family, wex_core::design::ty::CAPTION, Weight::Normal).align(Align::Center),
                        t.m.on_surface_variant.with_alpha(c.e),
                    );
                }
            }
        }
    }
}

struct Ctx<'a> {
    t: &'a Tokens,
    family: &'a str,
    e: f32,
}

fn header(p: &mut Painter, r: Rect, icon: char, tint: Color, title: &str, c: &Ctx) {
    p.text(&s(icon), Rect::new(r.x + 14.0, r.y + 10.0, 22.0, 22.0), &mat::sym(17.0), tint.with_alpha(c.e));
    p.text(
        title,
        Rect::new(r.x + 40.0, r.y + 10.0, r.w - 110.0, 22.0),
        &mat::text(c.family, wex_core::design::ty::CAPTION, Weight::SemiBold),
        c.t.m.on_surface.with_alpha(c.e),
    );
}

fn paint_today(p: &mut Painter, it: &Item, r: Rect, c: &Ctx, v: &BoardView) {
    let t = c.t;
    let (on, dim) = (t.m.on_surface.with_alpha(c.e), t.m.on_surface_variant.with_alpha(c.e));
    let big = mat::text(c.family, wex_core::design::ty::DISPLAY, Weight::Light);
    p.text(&v.day, Rect::new(r.x + 18.0, r.y + 8.0, 70.0, 52.0), &big, on);
    let dw = p.gfx.measure(&v.day, &big).0;
    let tx = r.x + 18.0 + dw + 10.0;
    p.text(
        &v.weekday,
        Rect::new(tx, r.y + 16.0, r.right() - tx - 46.0, 20.0),
        &mat::text(c.family, wex_core::design::ty::BODY_LARGE, Weight::SemiBold),
        on,
    );
    p.text(
        &v.month,
        Rect::new(tx, r.y + 35.0, r.right() - tx - 46.0, 18.0),
        &mat::text(c.family, wex_core::design::ty::CAPTION, Weight::Normal),
        dim,
    );
    p.text(
        &s(symbols::CALENDAR_TODAY),
        Rect::new(r.right() - 46.0, r.y + 16.0, 32.0, 32.0),
        &mat::sym(20.0),
        t.text_accent.with_alpha(c.e),
    );
    p.line(r.x + 18.0, r.y + 62.5, r.right() - 18.0, r.y + 62.5, t.divider.with_alpha(t.divider.a * c.e), 1.0);
    let y = r.y + 68.0;
    match &v.weather {
        Some((now_line, outlook, icon, range)) => {
            p.text(&s(*icon), Rect::new(r.x + 16.0, y, 26.0, 22.0), &mat::sym_filled(18.0), t.warm.with_alpha(c.e));
            p.text(
                now_line,
                Rect::new(r.x + 44.0, y, r.w - 60.0, 22.0),
                &mat::text(c.family, wex_core::design::ty::BODY, Weight::SemiBold),
                on,
            );
            let line = if outlook == range { range.clone() } else { format!("{range} \u{00B7} {outlook}") };
            p.text(
                &line,
                Rect::new(r.x + 18.0, y + 20.0, r.w - 34.0, 18.0),
                &mat::text(c.family, wex_core::design::ty::CAPTION, Weight::Normal),
                dim,
            );
        }
        None => {
            p.text(
                tr("A fresh day"),
                Rect::new(r.x + 18.0, y, r.w - 34.0, 22.0),
                &mat::text(c.family, wex_core::design::ty::BODY, Weight::SemiBold),
                on,
            );
            let line = if v.weather_on { tr("Getting the weather…") } else { tr("Weather is off") };
            p.text(
                line,
                Rect::new(r.x + 18.0, y + 20.0, r.w - 34.0, 18.0),
                &mat::text(c.family, wex_core::design::ty::CAPTION, Weight::Normal),
                dim,
            );
        }
    }
    if it.size == Size::Large {
        // Today's events under the weather.
        let mut y = r.y + 122.0;
        p.line(r.x + 18.0, y - 4.5, r.right() - 18.0, y - 4.5, t.divider.with_alpha(t.divider.a * c.e), 1.0);
        let days = wex_core::ics::by_day(&v.agenda, v.today, 1, &super::wdata::utc_to_local);
        let list: Vec<&Event> = days.iter().flat_map(|(_, l)| l.iter()).collect();
        if list.is_empty() {
            p.text(
                tr("Nothing on today"),
                Rect::new(r.x + 18.0, y + 2.0, r.w - 34.0, 18.0),
                &mat::text(c.family, wex_core::design::ty::CAPTION, Weight::Normal),
                dim,
            );
        }
        for e in list.into_iter().take(5) {
            let when = if e.all_day { tr("All day").to_string() } else { hm(super::wdata::utc_to_local(e.start), v.time_h12) };
            event_row(p, Rect::new(r.x + 16.0, y, r.w - 32.0, 20.0), &when, &e.summary, e.calendar, c);
            y += 21.0;
        }
    }
}

fn event_row(p: &mut Painter, r: Rect, when: &str, what: &str, calendar: usize, c: &Ctx) {
    let t = c.t;
    let tint = t.tints[(calendar + 1) % t.tints.len()].fill;
    p.fill_round(Rect::new(r.x, r.y + 4.0, 3.0, r.h - 8.0), 1.5, tint.with_alpha(c.e));
    p.text(
        when,
        Rect::new(r.x + 10.0, r.y, 64.0, r.h),
        &mat::text(c.family, wex_core::design::ty::CAPTION, Weight::Normal),
        t.m.on_surface_variant.with_alpha(c.e),
    );
    p.text(
        what,
        Rect::new(r.x + 76.0, r.y, r.w - 76.0, r.h),
        &mat::text(c.family, wex_core::design::ty::CAPTION, Weight::Normal),
        t.m.on_surface.with_alpha(c.e),
    );
}

fn paint_battery(p: &mut Painter, r: Rect, c: &Ctx, v: &BoardView) {
    let t = c.t;
    let g = t.tints[3];
    let Some(b) = v.battery else {
        p.text(&s(symbols::BATTERY_FULL), Rect::new(r.x + 14.0, r.y + 12.0, 24.0, 24.0), &mat::sym(20.0), g.fill.with_alpha(c.e));
        p.text(
            tr("No battery"),
            Rect::new(r.x + 14.0, r.y + 48.0, r.w - 20.0, 20.0),
            &mat::text(c.family, wex_core::design::ty::BODY, Weight::Normal),
            t.m.on_surface.with_alpha(c.e),
        );
        return;
    };
    let icon = if b.plugged_in { symbols::BATTERY_CHARGING_FULL } else { symbols::BATTERY_FULL };
    p.text(&s(icon), Rect::new(r.x + 14.0, r.y + 12.0, 24.0, 24.0), &mat::sym(20.0), g.fill.with_alpha(c.e));
    let pct = b.percent.map(|v| format!("{v}%")).unwrap_or_else(|| "—".into());
    p.text(
        &pct,
        Rect::new(r.x + 14.0, r.y + 44.0, r.w - 20.0, 34.0),
        &mat::text(c.family, wex_core::design::ty::TITLE, Weight::Light),
        t.m.on_surface.with_alpha(c.e),
    );
    let sub = if b.plugged_in { tr("Plugged in") } else { tr("On battery") };
    p.text(
        sub,
        Rect::new(r.x + 14.0, r.y + 78.0, r.w - 20.0, 18.0),
        &mat::text(c.family, wex_core::design::ty::CAPTION, Weight::Normal),
        t.m.on_surface_variant.with_alpha(c.e),
    );
}

fn paint_focus(p: &mut Painter, r: Rect, c: &Ctx, v: &BoardView) {
    let t = c.t;
    let (cx, cy, rad) = (r.x + r.w / 2.0, r.y + r.h / 2.0, r.w.min(r.h) / 2.0);
    if v.focus_running {
        p.arc(cx, cy, rad - 8.0, 0.0, 360.0, t.divider.with_alpha(t.divider.a * 1.6 * c.e), 3.0);
        let sweep = 360.0 * (1.0 - v.focus_progress).max(0.002);
        p.arc(cx, cy, rad - 8.0, 0.0, sweep, t.accent.with_alpha(c.e), 3.0);
    }
    let icon = if v.focus_done { symbols::CHECK_CIRCLE } else { symbols::TIMER };
    let ic = if v.focus_done { t.success } else { t.m.on_surface_variant };
    p.text(&s(icon), Rect::new(cx - 12.0, r.y + 16.0, 24.0, 22.0), &mat::sym(20.0), ic.with_alpha(c.e));
    let clock = if v.focus_done { "Done" } else { v.focus_clock.as_str() };
    p.text(
        clock,
        Rect::new(r.x, cy - 16.0, r.w, 34.0),
        &mat::text(c.family, wex_core::design::ty::TITLE, Weight::Light).align(Align::Center),
        t.m.on_surface.with_alpha(c.e),
    );
    let sub = if v.focus_running { tr("Tap to stop") } else { tr("Focus") };
    p.text(
        sub,
        Rect::new(r.x, cy + 18.0, r.w, 18.0),
        &mat::text(c.family, wex_core::design::ty::CAPTION, Weight::Normal).align(Align::Center),
        t.m.on_surface_variant.with_alpha(c.e),
    );
}

/// One meter's numbers: name, value, a second line, its series and top.
struct Meter<'a> {
    name: &'static str,
    value: String,
    sub: String,
    series: &'a Series,
    full: f32,
    tint: Color,
}

fn meter_list<'a>(m: &'a Meters, flags: u8, t: &Tokens) -> Vec<Meter<'a>> {
    let r = m.last.unwrap_or_default();
    let mut out = Vec::new();
    if flags & meter::CPU != 0 {
        out.push(Meter {
            name: tx("Processor"),
            value: meters::percent(r.cpu),
            sub: String::new(),
            series: &m.cpu,
            full: 100.0,
            tint: t.tints[1].fill,
        });
    }
    if flags & meter::MEMORY != 0 {
        out.push(Meter {
            name: tx("Memory"),
            value: meters::percent(r.mem_percent()),
            sub: meters::memory(r.mem_used, r.mem_total),
            series: &m.mem,
            full: 100.0,
            tint: t.tints[4].fill,
        });
    }
    if flags & meter::GPU != 0 && r.gpu.is_some() {
        out.push(Meter {
            name: tx("GPU"),
            value: meters::percent(r.gpu.unwrap_or(0.0)),
            sub: String::new(),
            series: &m.gpu,
            full: 100.0,
            tint: t.tints[3].fill,
        });
    }
    if flags & meter::DISK != 0 {
        out.push(Meter {
            name: tx("Disk"),
            value: meters::percent(r.disk),
            sub: format!("R {} \u{00B7} W {}", meters::rate(r.disk_read), meters::rate(r.disk_write)),
            series: &m.disk,
            full: 100.0,
            tint: t.tints[5].fill,
        });
    }
    if flags & meter::NETWORK != 0 {
        out.push(Meter {
            name: tx("Network"),
            value: format!("\u{2193} {}", meters::rate(r.net_down)),
            sub: format!("\u{2191} {}", meters::rate(r.net_up)),
            series: &m.down,
            full: m.net_scale(),
            tint: t.tints[0].fill,
        });
    }
    out
}

pub(super) fn spark(p: &mut Painter, r: Rect, series: &Series, full: f32, tint: Color, e: f32) {
    let pts: Vec<(f32, f32)> = series.points(r.w, r.h, full).into_iter().map(|(x, y)| (r.x + x, r.y + y)).collect();
    if pts.len() < 2 {
        p.line(r.x, r.bottom() - 0.5, r.right(), r.bottom() - 0.5, tint.with_alpha(0.4 * e), 1.0);
        return;
    }
    let mut poly = pts.clone();
    poly.push((pts[pts.len() - 1].0, r.bottom()));
    poly.push((pts[0].0, r.bottom()));
    p.fill_polygon_gradient(&poly, r.y, r.bottom(), tint.with_alpha(0.35 * e), tint.with_alpha(0.0));
    p.polyline(&pts, tint.with_alpha(e), 1.5);
}

fn paint_system(p: &mut Painter, it: &Item, r: Rect, c: &Ctx, v: &BoardView) {
    let t = c.t;
    let list = meter_list(&v.meters, it.opts.meters, t);
    let (on, dim) = (t.m.on_surface.with_alpha(c.e), t.m.on_surface_variant.with_alpha(c.e));
    if list.is_empty() {
        p.text(
            tr("No meters chosen"),
            r.inset(14.0, 0.0),
            &mat::text(c.family, wex_core::design::ty::CAPTION, Weight::Normal).align(Align::Center),
            dim,
        );
        return;
    }
    match it.size {
        Size::Small => {
            let m = &list[0];
            let (cx, cy, rad) = (r.x + r.w / 2.0, r.y + r.h / 2.0 - 6.0, 34.0);
            let frac = m.series.last().unwrap_or(0.0) / m.full.max(1.0);
            p.arc(cx, cy, rad, 0.0, 360.0, t.divider.with_alpha(t.divider.a * 1.6 * c.e), 5.0);
            p.arc(cx, cy, rad, 0.0, 360.0 * frac.clamp(0.002, 1.0), m.tint.with_alpha(c.e), 5.0);
            let value = if m.full == 100.0 { m.value.clone() } else { meters::rate(m.series.last().unwrap_or(0.0) as u64) };
            p.text(
                &value,
                Rect::new(r.x, cy - 12.0, r.w, 24.0),
                &mat::text(c.family, wex_core::design::ty::BODY_LARGE, Weight::SemiBold).align(Align::Center),
                on,
            );
            let short = match m.name {
                "Processor" => tr("CPU"),
                n => tr(n),
            };
            p.text(
                short,
                Rect::new(r.x, r.bottom() - 26.0, r.w, 18.0),
                &mat::text(c.family, wex_core::design::ty::CAPTION, Weight::Normal).align(Align::Center),
                dim,
            );
        }
        Size::Medium => {
            // Up to three meters side by side, each with its graph.
            let n = list.len().min(3);
            let w = (r.w - 24.0) / n as f32;
            for (k, m) in list.iter().take(n).enumerate() {
                let x = r.x + 12.0 + k as f32 * w;
                let short = match m.name {
                    "Processor" => tr("CPU"),
                    "Network" => tr("Net"),
                    n => tr(n),
                };
                p.text(
                    short,
                    Rect::new(x + 4.0, r.y + 12.0, w - 8.0, 16.0),
                    &mat::text(c.family, wex_core::design::ty::CAPTION, Weight::Normal),
                    dim,
                );
                let value = if m.name == "Network" { meters::rate(m.series.last().unwrap_or(0.0) as u64) } else { m.value.clone() };
                p.text(
                    &value,
                    Rect::new(x + 4.0, r.y + 28.0, w - 8.0, 24.0),
                    &mat::text(c.family, if n == 3 { 15.0 } else { 18.0 }, Weight::SemiBold),
                    on,
                );
                spark(p, Rect::new(x + 4.0, r.y + 60.0, w - 12.0, r.h - 74.0), m.series, m.full, m.tint, c.e);
            }
        }
        Size::Large => {
            header(p, r, symbols::MONITORING, t.tints[1].fill, tr("System"), c);
            let top = r.y + 40.0;
            let rows = list.len().min(5);
            let row_h = ((r.bottom() - 10.0 - top) / rows as f32).min(44.0);
            for (k, m) in list.iter().take(rows).enumerate() {
                let y = top + k as f32 * row_h;
                p.text(
                    tr(m.name),
                    Rect::new(r.x + 16.0, y, 96.0, 16.0),
                    &mat::text(c.family, wex_core::design::ty::CAPTION, Weight::Normal),
                    dim,
                );
                p.text(
                    &m.value,
                    Rect::new(r.x + 16.0, y + 15.0, 100.0, 20.0),
                    &mat::text(c.family, wex_core::design::ty::BODY, Weight::SemiBold),
                    on,
                );
                if !m.sub.is_empty() && row_h >= 44.0 {
                    p.text(
                        &m.sub,
                        Rect::new(r.x + 16.0, y + 33.0, 104.0, 13.0),
                        &mat::text(c.family, wex_core::design::ty::CAPTION, Weight::Normal),
                        dim,
                    );
                }
                spark(p, Rect::new(r.x + 118.0, y + 4.0, r.w - 134.0, row_h - 12.0), m.series, m.full, m.tint, c.e);
            }
        }
    }
}

fn paint_agenda(p: &mut Painter, it: &Item, r: Rect, c: &Ctx, v: &BoardView) {
    let t = c.t;
    let dim = t.m.on_surface_variant.with_alpha(c.e);
    header(p, r, symbols::EVENT, t.tints[2].fill, tr("Agenda"), c);
    let st = &v.agenda_state;
    let say = |p: &mut Painter, line: &str| {
        p.text(
            line,
            Rect::new(r.x + 16.0, r.y + 44.0, r.w - 32.0, r.h - 56.0),
            &mat::text(c.family, wex_core::design::ty::CAPTION, Weight::Normal).wrapped(),
            dim,
        );
    };
    if !v.agenda_sources {
        say(p, "Add a calendar link (.ics) in Settings › Widgets, or let wexplorer read Windows' calendars.");
        return;
    }
    let days = wex_core::ics::by_day(&v.agenda, v.today, it.opts.days.max(1) as i64, &super::wdata::utc_to_local);
    let any = days.iter().any(|(_, l)| !l.is_empty());
    if !any {
        let line = if st.fetching && st.fetched.is_none() {
            tr("Getting your calendar…").to_string()
        } else if let Some(e) = st.errors.first() {
            e.clone()
        } else {
            tr_fmt("Nothing in the next {n} days", &[("n", &it.opts.days)])
        };
        say(p, &line);
        return;
    }
    let mut y = r.y + 40.0;
    let bottom = r.bottom() - 10.0;
    let now = super::wdata::utc_now();
    for (day, list) in days.iter().filter(|(_, l)| !l.is_empty()) {
        if y + 36.0 > bottom {
            break;
        }
        p.text(
            &day_label(*day, v.today),
            Rect::new(r.x + 16.0, y, r.w - 32.0, 16.0),
            &mat::text(c.family, wex_core::design::ty::CAPTION, Weight::SemiBold),
            t.text_accent.with_alpha(c.e),
        );
        y += 18.0;
        for e in list.iter().filter(|e| e.all_day || e.end > now || *day != v.today) {
            if y + 20.0 > bottom {
                break;
            }
            let when = if e.all_day { tr("All day").to_string() } else { hm(super::wdata::utc_to_local(e.start), v.time_h12) };
            event_row(p, Rect::new(r.x + 16.0, y, r.w - 32.0, 20.0), &when, &e.summary, e.calendar, c);
            y += 21.0;
        }
        y += 4.0;
    }
}

fn clock_face(p: &mut Painter, cx: f32, cy: f32, rad: f32, k: &ClockNow, c: &Ctx) {
    let t = c.t;
    let (h, m, sec) = k.hms();
    let night = wex_core::worldclock::is_night(h);
    let face = if night { t.m.on_surface.with_alpha(0.06) } else { t.m.on_surface.with_alpha(0.12) };
    p.fill_circle(cx, cy, rad, face.with_alpha(face.a * c.e));
    for i in 0..12 {
        let a = (i as f32 * 30.0).to_radians();
        let (s0, s1) = if i % 3 == 0 { (rad - 7.0, rad - 2.0) } else { (rad - 4.0, rad - 2.0) };
        p.line(cx + a.sin() * s0, cy - a.cos() * s0, cx + a.sin() * s1, cy - a.cos() * s1, t.m.on_surface_variant.with_alpha(c.e), 1.0);
    }
    let (ha, ma, _) = wex_core::worldclock::hands(h, m, sec);
    let hand = |p: &mut Painter, deg: f32, len: f32, w: f32, col: Color| {
        let a = deg.to_radians();
        p.line(cx, cy, cx + a.sin() * len, cy - a.cos() * len, col, w);
    };
    hand(p, ha, rad * 0.5, 2.5, t.m.on_surface.with_alpha(c.e));
    hand(p, ma, rad * 0.78, 1.8, t.m.on_surface.with_alpha(c.e));
    p.fill_circle(cx, cy, 2.5, t.accent.with_alpha(c.e));
}

fn paint_clocks(p: &mut Painter, it: &Item, r: Rect, c: &Ctx, v: &BoardView) {
    let t = c.t;
    let (on, dim) = (t.m.on_surface.with_alpha(c.e), t.m.on_surface_variant.with_alpha(c.e));
    if v.clocks.is_empty() {
        p.text(
            &s(symbols::PUBLIC),
            Rect::new(r.x, r.y + r.h / 2.0 - 30.0, r.w, 28.0),
            &mat::sym(24.0).align(Align::Center),
            t.tints[4].fill.with_alpha(c.e),
        );
        p.text(
            "Add cities in Settings",
            Rect::new(r.x + 8.0, r.y + r.h / 2.0, r.w - 16.0, 20.0),
            &mat::text(c.family, wex_core::design::ty::CAPTION, Weight::Normal).align(Align::Center),
            dim,
        );
        return;
    }
    let sub = |k: &ClockNow| {
        let off = wex_core::worldclock::offset_text(k.ahead_min);
        if k.ahead_days == 0 {
            off
        } else {
            // The offset first: if the line is cut, the hours still show.
            format!("{off}, {}", wex_core::worldclock::day_word(k.ahead_days))
        }
    };
    match it.size {
        Size::Small => {
            let k = &v.clocks[0];
            if it.opts.analog {
                clock_face(p, r.x + r.w / 2.0, r.y + 46.0, 32.0, k, c);
                p.text(
                    &k.label,
                    Rect::new(r.x + 6.0, r.bottom() - 28.0, r.w - 12.0, 18.0),
                    &mat::text(c.family, wex_core::design::ty::CAPTION, Weight::SemiBold).align(Align::Center),
                    on,
                );
            } else {
                p.text(
                    &k.label,
                    Rect::new(r.x + 14.0, r.y + 14.0, r.w - 20.0, 18.0),
                    &mat::text(c.family, wex_core::design::ty::CAPTION, Weight::SemiBold),
                    dim,
                );
                p.text(
                    &hm(k.civil, v.time_h12),
                    Rect::new(r.x + 14.0, r.y + 38.0, r.w - 16.0, 34.0),
                    &mat::text(c.family, if v.time_h12 { 20.0 } else { 28.0 }, Weight::Light),
                    on,
                );
                p.text(
                    &sub(k),
                    Rect::new(r.x + 14.0, r.y + 76.0, r.w - 20.0, 18.0),
                    &mat::text(c.family, wex_core::design::ty::CAPTION, Weight::Normal),
                    dim,
                );
            }
        }
        Size::Medium | Size::Large if it.opts.analog && v.clocks.len() > 1 => {
            // Faces side by side (two rows on the large size).
            let per_row = 3usize.min(v.clocks.len());
            let rows = if it.size == Size::Large { 2 } else { 1 };
            let cw = (r.w - 16.0) / per_row as f32;
            let ch = (r.h - 8.0) / rows as f32;
            for (n, k) in v.clocks.iter().take(per_row * rows).enumerate() {
                let (col, row) = ((n % per_row) as f32, (n / per_row) as f32);
                let x = r.x + 8.0 + col * cw;
                let y = r.y + 4.0 + row * ch;
                let rad = ((ch - 40.0) / 2.0).min(cw / 2.0 - 8.0).min(32.0);
                clock_face(p, x + cw / 2.0, y + 10.0 + rad, rad, k, c);
                p.text(
                    &k.label,
                    Rect::new(x, y + 14.0 + 2.0 * rad, cw, 16.0),
                    &mat::text(c.family, wex_core::design::ty::CAPTION, Weight::SemiBold).align(Align::Center),
                    on,
                );
                p.text(
                    &sub(k),
                    Rect::new(x, y + 29.0 + 2.0 * rad, cw, 15.0),
                    &mat::text(c.family, wex_core::design::ty::CAPTION, Weight::Normal).align(Align::Center),
                    dim,
                );
            }
        }
        _ => {
            let row_h = 30.0;
            let rows = (((r.h - 16.0) / row_h).floor() as usize).max(1);
            for (n, k) in v.clocks.iter().take(rows).enumerate() {
                let y = r.y + 10.0 + n as f32 * row_h;
                let night = wex_core::worldclock::is_night(k.hms().0);
                let icon = if night { symbols::NIGHTLIGHT } else { symbols::SUNNY };
                let ic = if night { t.tints[1].fill } else { t.warm };
                p.text(&s(icon), Rect::new(r.x + 14.0, y + 4.0, 20.0, 20.0), &mat::sym(16.0), ic.with_alpha(c.e));
                p.text(
                    &k.label,
                    Rect::new(r.x + 40.0, y, r.w - 130.0, 16.0),
                    &mat::text(c.family, wex_core::design::ty::CAPTION, Weight::SemiBold),
                    on,
                );
                p.text(
                    &sub(k),
                    Rect::new(r.x + 40.0, y + 15.0, r.w - 130.0, 14.0),
                    &mat::text(c.family, wex_core::design::ty::CAPTION, Weight::Normal),
                    dim,
                );
                p.text(
                    &hm(k.civil, v.time_h12),
                    Rect::new(r.right() - 110.0, y, 96.0, row_h),
                    &mat::text(c.family, wex_core::design::ty::BODY_LARGE, Weight::Normal).align(Align::Trailing),
                    on,
                );
            }
        }
    }
}

/// A short, plain description of a widget for screen readers.
pub fn describe(it: &Item, v: &BoardView, host: &BoardHost) -> String {
    match it.kind {
        Kind::Today => tr_fmt("Today, {weekday} {day} {month}", &[("weekday", &v.weekday), ("day", &v.day), ("month", &v.month)]),
        Kind::Battery => match v.battery {
            Some(b) => {
                let level = b.percent.map(|p| format!("{p}%")).unwrap_or_else(|| tr("unknown").into());
                if b.plugged_in {
                    tr_fmt("Battery {level}, plugged in", &[("level", &level)])
                } else {
                    tr_fmt("Battery {level}", &[("level", &level)])
                }
            }
            None => tr("No battery").into(),
        },
        Kind::Focus => {
            if v.focus_running {
                tr_fmt("Focus: {time} left", &[("time", &v.focus_clock)])
            } else {
                tr("Start a focus session").into()
            }
        }
        Kind::System => {
            let list = meter_list(&v.meters, it.opts.meters, &Tokens::default());
            let parts: Vec<String> = list.iter().map(|m| format!("{} {}", tr(m.name), m.value)).collect();
            tr_fmt("System: {list}", &[("list", &parts.join(", "))])
        }
        Kind::Notes => {
            let text = host.notes.get(&it.id).map(|n| n.edit.text().to_string()).unwrap_or_default();
            if text.is_empty() {
                tr("Note, empty").into()
            } else {
                tr_fmt("Note: {title}", &[("title", &wex_core::notes::note_title(&text))])
            }
        }
        Kind::Todo => tr_fmt("To do: {summary}", &[("summary", &host.todos.get(&it.id).map(|t| t.summary()).unwrap_or_default())]),
        Kind::Agenda => {
            let days = wex_core::ics::by_day(&v.agenda, v.today, it.opts.days.max(1) as i64, &super::wdata::utc_to_local);
            let n: usize = days.iter().map(|(_, l)| l.len()).sum();
            tr_fmt("Agenda: {n} events in the next {days} days", &[("n", &n), ("days", &it.opts.days)])
        }
        Kind::Clocks => {
            let parts: Vec<String> = v.clocks.iter().map(|k| format!("{} {}", k.label, hm(k.civil, v.time_h12))).collect();
            tr_fmt("World clocks: {list}", &[("list", &parts.join(", "))])
        }
        Kind::NowPlaying => match &v.media {
            Some(m) => tr_fmt("Now playing: {title} by {artist}", &[("title", &m.title), ("artist", &m.artist)]),
            None => tr("Nothing playing").into(),
        },
        Kind::Photos => tr("Photo frame").into(),
    }
}

/// Text styles' default family on a board without a theme (tests).
#[allow(dead_code)]
pub fn style(size: f32) -> TextStyle {
    mat::text("Segoe UI Variable Text", size, Weight::Normal)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times() {
        assert_eq!(hm(9 * 3600 + 5 * 60, false), "09:05");
        assert_eq!(hm(0, true), "12:00 AM");
        assert_eq!(hm(13 * 3600 + 30 * 60, true), "1:30 PM");
        assert_eq!(hm(DAY + 3600, false), "01:00");
    }

    #[test]
    fn day_labels() {
        let today = wex_core::ics::days_from_civil(2026, 12, 26);
        assert_eq!(day_label(today, today), "Today");
        assert_eq!(day_label(today + 1, today), "Tomorrow");
        assert_eq!(day_label(today + 2, today), "Mon 28 Dec");
    }
}
