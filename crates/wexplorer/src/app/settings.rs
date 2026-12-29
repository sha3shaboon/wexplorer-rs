//! The Settings app: wexplorer's own settings in a window, in the Material
//! look, with a home page about the PC and links into Windows' Settings.
//!
//! Every change is written to `config.toml` at once, one line at a time
//! (comments and other lines stay), and applied live. The pages and the
//! settings on them are in [`wex_core::settings`]; drawing is in
//! `settings_paint`.

use std::collections::HashMap;
use wex_core::i18n::{tr, tr_fmt, tx};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::config::Config;
use wex_core::geom::PxRect;
use wex_core::motion::{Easing, Tween, Tweens};
use wex_core::settings::{self as model, Control, Found, GroupRef, HomeLayout, PageId, PageLayout, Setting, Value, PAGES};
use wex_core::{Point, Rect};
use wex_win::gfx::{Surface, TextStyle};
use wex_win::textbox::{TextBox, TextInput};
use wex_win::util::{loword, x_of, y_of, WM_MOUSELEAVE};
use wex_win::window::{self, CreateSpec};

use super::launch::Origin;
use super::log;
use super::mat;
use super::paths;
use super::shell::{self, Shell, CLASS_SETTINGS, TIMER_CARET};

/// The rail's width.
pub const RAIL_W: f32 = 280.0;
/// The title bar's height.
pub const TOP_H: f32 = 60.0;
pub const PANEL_GAP: f32 = 10.0;
pub const PANEL_R: f32 = 20.0;
/// The panel's inner margin.
pub const PAD: f32 = 28.0;
/// The page title's block, above the scrolling content.
pub const HEAD_H: f32 = 100.0;
pub const NAV_Y: f32 = 146.0;
pub const NAV_ROW: f32 = 42.0;
/// How long a page takes to come in.
pub const ENTER_SECS: f64 = 0.42;

/// Where things are, for the window's size.
#[derive(Debug, Clone, Default)]
pub struct Frame {
    pub w: f32,
    pub h: f32,
    pub account: Rect,
    pub search: Rect,
    /// One per page.
    pub nav: Vec<Rect>,
    pub back: Rect,
    /// Minimize, maximize, close.
    pub caption: [Rect; 3],
    pub panel: Rect,
    /// The title and subtitle.
    pub head: Rect,
    /// Light, dark, auto (home page only).
    pub mode: [Rect; 3],
    /// The scrolling part.
    pub content: Rect,
}

pub fn frame(w: f32, h: f32) -> Frame {
    let rail = RAIL_W.min(w * 0.42).round();
    let mut f = Frame { w, h, ..Default::default() };
    f.account = Rect::new(12.0, 10.0, rail - 24.0, 64.0);
    f.search = Rect::new(12.0, 86.0, rail - 24.0, 44.0);
    // The pages close up a little when the window is short.
    let row = ((h - NAV_Y - 10.0) / PAGES.len() as f32).clamp(34.0, NAV_ROW).floor();
    f.nav = (0..PAGES.len()).map(|i| Rect::new(12.0, NAV_Y + i as f32 * row, rail - 24.0, row - 4.0)).collect();
    f.back = Rect::new(rail + 4.0, 12.0, 36.0, 36.0);
    for (k, r) in f.caption.iter_mut().enumerate() {
        *r = Rect::new(w - PANEL_GAP - (3 - k) as f32 * 42.0 + 4.0, 13.0, 34.0, 34.0);
    }
    f.panel = Rect::new(rail, TOP_H, (w - rail - PANEL_GAP).max(0.0), (h - TOP_H - PANEL_GAP).max(0.0));
    let p = f.panel;
    f.head = Rect::new(p.x + PAD, p.y + 22.0, (p.w - 2.0 * PAD).max(0.0), HEAD_H - 30.0);
    let seg_w = 88.0;
    for (k, r) in f.mode.iter_mut().enumerate() {
        *r = Rect::new(p.right() - PAD - (3 - k) as f32 * (seg_w + 4.0) + 4.0, p.y + 30.0, seg_w, 38.0);
    }
    f.content = Rect::new(p.x, p.y + HEAD_H, p.w, (p.h - HEAD_H - 12.0).max(0.0));
    f
}

/// What is under the mouse.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Hit {
    #[default]
    None,
    Account,
    Search,
    /// The "×" in the search box.
    SearchClear,
    Nav(usize),
    Back,
    Caption(usize),
    /// Light, dark, auto.
    Mode(usize),
    /// The device card's buttons: 0 rename, 1 system information.
    Device(usize),
    /// The welcome card's buttons: 0 Got it, 1 Switch to Windows Explorer.
    Welcome(usize),
    Update,
    /// Display, sound, battery, storage.
    Tile(usize),
    /// 0 the wallpaper's colours, then [`model::SEEDS`].
    Seed(usize),
    Wifi,
    /// A row's toggle, slider or text field (by index in the layout).
    Control(usize),
    /// A row's choice (row, option).
    Chip(usize, usize),
    /// A row's reset button: back to the default.
    Reset(usize),
    /// A theme's tile on the Themes card.
    Theme(usize),
    /// The Themes card's buttons: 0 open a theme file, 1 save the look as
    /// one, 2 the Themes folder.
    ThemeButton(usize),
    /// A Windows settings page (by index in [`model::LINKS`]).
    Link(usize),
    /// Open config.toml (the Shell page).
    EditConfig,
    /// The crash card's buttons: 0 open the folder, 1 copy the last
    /// report's details, 2 clear them all.
    Crash(usize),
    /// The Taskbar page's monitors card: (monitor row, chip as in
    /// [`MON_CHIPS`]: its edge, its style, then the show/clock/search toggles).
    EdgeChip(usize, usize),
    Content,
}

/// Where the keyboard is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Focus {
    /// The page: Tab moves between controls.
    #[default]
    Page,
    Search,
    /// A text setting being edited (its row).
    Field(usize),
}

/// What the home page shows about the PC (read when it opens).
#[derive(Debug, Clone, Default)]
pub struct DeviceInfo {
    pub computer: String,
    pub model: String,
    /// "Windows 11 Pro · 24H2 · build 26100.2605"
    pub windows: String,
    /// (value, detail) of each tile.
    pub tiles: [(String, String); 4],
    /// How full the system drive is, 0..1.
    pub storage: f32,
}

pub struct SettingsWindow {
    pub hwnd: HWND,
    pub surface: Surface,
    pub frame: Frame,
    pub page: PageId,
    /// Pages visited before (Back).
    pub history: Vec<PageId>,
    pub search: TextBox,
    pub field: TextBox,
    pub focus: Focus,
    pub focused: bool,
    pub caret_on: bool,
    /// The settings shown (a page's groups or the search results).
    pub groups: Vec<GroupRef>,
    /// Windows pages shown (the Windows page, or search results).
    pub links: Vec<usize>,
    pub layout: PageLayout,
    pub home: HomeLayout,
    /// The welcome card shows on Home (until Got it, once per account).
    pub welcome: bool,
    /// The links' tiles, below the settings.
    pub link_rects: Vec<Rect>,
    /// The Shell page's "Edit config.toml" button.
    pub edit_config: Rect,
    /// The Shell page's crash reports card, and the reports (newest first).
    pub crash_card: Rect,
    pub crashes: Vec<(std::path::PathBuf, wex_core::crash::Report)>,
    /// The Windows compatibility page's card, and every guard's status (M26).
    pub compat_card: Rect,
    pub compat: Vec<(wex_core::guard::Guard, wex_core::guard::Status)>,
    /// The Taskbar page's card of each monitor's edge, and the monitors.
    pub edges_card: Rect,
    pub monitors: Vec<MonitorRow>,
    pub scroll: f32,
    pub content_h: f32,
    pub hover: Hit,
    pub press: Option<Hit>,
    /// A slider being dragged: (row, value so far).
    pub drag: Option<(usize, f64)>,
    /// Keyboard focus among the page's controls.
    pub kfocus: Option<usize>,
    pub info: DeviceInfo,
    pub avatar: Option<ID2D1Bitmap1>,
    pub tweens: Tweens,
    pub shown_hover: Hit,
    /// When the current page started coming in.
    pub entered: Option<f64>,
    /// The values each control last drew (to animate a change).
    pub shown: HashMap<String, Value>,
    /// The settings the config file sets (these rows offer a reset).
    pub explicit: wex_core::config::Explicit,
    /// The Personalization page's Themes card, its tiles (the look now,
    /// then each theme), and a line on the last import or export.
    pub themes_card: Rect,
    pub themes: Vec<ThemeTile>,
    pub now_tile: Option<ThemeTile>,
    pub theme_note: String,
    pub stats: SettingsStats,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SettingsStats {
    pub paints: u32,
    pub last_paint_ms: f64,
    pub saves: u32,
}

impl SettingsWindow {
    pub fn scale(&self) -> f32 {
        self.surface.scale()
    }

    /// The query typed in the search box.
    pub fn query(&self) -> String {
        self.search.edit.text().trim().to_owned()
    }

    pub fn searching(&self) -> bool {
        !self.query().is_empty()
    }

    /// Work out what the page shows and where.
    pub fn relayout(&mut self) {
        let (w, h) = self.surface.size_dip();
        self.frame = frame(w, h);
        let q = self.query();
        if q.is_empty() {
            let p = model::page(self.page);
            self.groups = GroupRef::of(p);
            self.links = if self.page == PageId::Windows { (0..model::LINKS.len()).collect() } else { Vec::new() };
        } else {
            let mut groups: Vec<GroupRef> = Vec::new();
            let mut links = Vec::new();
            for f in model::search(&q) {
                match f {
                    Found::Setting(p, s) => match groups.iter_mut().find(|g| g.title == tr(p.title)) {
                        Some(g) => g.settings.push(s),
                        None => groups.push(GroupRef { title: tr(p.title).into(), settings: vec![s] }),
                    },
                    Found::Link(l) => links.extend(model::LINKS.iter().position(|x| x == l)),
                }
            }
            self.groups = groups;
            self.links = links;
        }
        let cw = self.content_w();
        self.layout = model::layout(&self.groups, cw);
        if !self.searching() && self.page == PageId::Personalization {
            // The Themes card goes first; the settings below it.
            self.themes_card = Rect::new(0.0, 0.0, cw, themes_card_h(self.themes.len(), cw, !self.theme_note.is_empty()));
            shift_layout(&mut self.layout, self.themes_card.h + model::CARD_GAP);
        } else {
            self.themes_card = Rect::default();
        }
        self.home = model::home_layout(cw, self.welcome);
        let mut y = if self.groups.is_empty() { 0.0 } else { self.layout.height + model::CARD_GAP };
        if !self.links.is_empty() && !self.groups.is_empty() {
            y += 30.0; // A heading over the links.
        }
        self.link_rects = model::grid(self.links.len(), cw, 220.0, 92.0).into_iter().map(|r| Rect::new(r.x, r.y + y, r.w, r.h)).collect();
        y = self.link_rects.last().map_or(y, |r| r.bottom() + model::CARD_GAP);
        self.edit_config = if !self.searching() && self.page == PageId::Shell { Rect::new(0.0, y, 220.0, 44.0) } else { Rect::default() };
        let mut height = if !self.searching() && self.page == PageId::Home { self.home.height } else { y - model::CARD_GAP };
        if self.edit_config.h > 0.0 {
            height = self.edit_config.bottom();
            // The crash reports, read each time the page is laid out.
            self.crashes = wex_win::crash::list(&wex_win::crash::crash_dir());
            let y = height + model::CARD_GAP + 30.0;
            self.crash_card = Rect::new(0.0, y, cw, crash_card_h(self.crashes.len()));
            height = self.crash_card.bottom();
        } else {
            self.crash_card = Rect::default();
            self.crashes.clear();
        }
        if !self.searching() && self.page == PageId::Compatibility {
            self.compat = super::guards::snapshot();
            let y = (height + model::CARD_GAP).max(0.0) + 30.0;
            self.compat_card = Rect::new(0.0, y, cw, compat_card_h(self.compat.len()));
            height = self.compat_card.bottom();
        } else {
            self.compat_card = Rect::default();
            self.compat.clear();
        }
        if !self.searching() && self.page == PageId::Taskbar {
            self.monitors = monitor_rows();
            let y = height + model::CARD_GAP + 30.0;
            self.edges_card = Rect::new(0.0, y, cw, edges_card_h(&self.monitors));
            height = self.edges_card.bottom();
        } else {
            self.edges_card = Rect::default();
            self.monitors.clear();
        }
        self.content_h = height.max(0.0) + 24.0;
        self.clamp_scroll();
    }

    pub fn content_w(&self) -> f32 {
        (self.frame.content.w - 2.0 * PAD).max(200.0)
    }

    /// The content's top-left on the window, scrolled.
    pub fn origin(&self) -> Point {
        Point::new(self.frame.content.x + PAD, self.frame.content.y + 4.0 - self.scroll)
    }

    /// `r` (content coordinates) on the window.
    pub fn place(&self, r: Rect) -> Rect {
        let o = self.origin();
        Rect::new(o.x + r.x, o.y + r.y, r.w, r.h)
    }

    pub fn max_scroll(&self) -> f32 {
        (self.content_h - self.frame.content.h).max(0.0)
    }

    pub fn clamp_scroll(&mut self) {
        self.scroll = self.scroll.clamp(0.0, self.max_scroll());
    }

    /// The current page's title.
    pub fn title(&self) -> String {
        if self.searching() {
            return tr("Search results").into();
        }
        tr(model::page(self.page).title).into()
    }

    /// The controls Tab moves between, in order, with where they are.
    pub fn focusables(&self) -> Vec<(Hit, Rect)> {
        let explicit = &self.explicit;
        let mut out = Vec::new();
        let home = !self.searching() && self.page == PageId::Home;
        if home {
            for (k, r) in self.frame.mode.iter().enumerate() {
                out.push((Hit::Mode(k), *r));
            }
            let h = &self.home;
            if h.welcome.h > 0.0 {
                for (k, r) in model::welcome_buttons(h.welcome).into_iter().enumerate() {
                    out.push((Hit::Welcome(k), self.place(r)));
                }
            }
            out.push((Hit::Device(0), self.place(device_buttons(h.device)[0])));
            out.push((Hit::Device(1), self.place(device_buttons(h.device)[1])));
            out.push((Hit::Update, self.place(h.update)));
            for (i, r) in h.tiles.iter().enumerate() {
                out.push((Hit::Tile(i), self.place(*r)));
            }
            for (i, r) in seed_rects(h.color).iter().enumerate() {
                out.push((Hit::Seed(i), self.place(*r)));
            }
            out.push((Hit::Wifi, self.place(wifi_switch(h.wifi))));
        }
        if self.themes_card.h > 0.0 {
            for (k, r) in theme_buttons(self.themes_card).into_iter().enumerate() {
                out.push((Hit::ThemeButton(k), self.place(r)));
            }
            for (k, r) in theme_tiles(self.themes_card, self.themes.len()).into_iter().skip(1).enumerate() {
                out.push((Hit::Theme(k), self.place(r)));
            }
        }
        for (i, row) in self.layout.rows.iter().enumerate() {
            if explicit.has(&row.setting.path()) {
                out.push((Hit::Reset(i), self.place(row.reset)));
            }
            match row.setting.control {
                Control::Choice(_) | Control::Color(_) => {
                    for (k, c) in row.chips.iter().enumerate() {
                        out.push((Hit::Chip(i, k), self.place(*c)));
                    }
                }
                _ => out.push((Hit::Control(i), self.place(row.control))),
            }
        }
        for (k, r) in self.link_rects.iter().enumerate() {
            out.push((Hit::Link(k), self.place(*r)));
        }
        if self.edit_config.h > 0.0 {
            out.push((Hit::EditConfig, self.place(self.edit_config)));
        }
        for (k, r) in crash_buttons(self.crash_card, self.crashes.len()).into_iter().enumerate() {
            out.push((Hit::Crash(k), self.place(r)));
        }
        for (i, _) in self.monitors.iter().enumerate().filter(|(_, m)| !m.primary) {
            for (k, r) in edge_chips(self.edges_card, &self.monitors, i).into_iter().enumerate() {
                out.push((Hit::EdgeChip(i, k), self.place(r)));
            }
        }
        out
    }
}

/// A theme as the Themes card shows it: its colours worked out for now.
#[derive(Debug, Clone)]
pub struct ThemeTile {
    pub entry: super::themes::ThemeEntry,
    pub tokens: wex_core::design::Tokens,
    pub roundness: f32,
    pub family: String,
    /// What moves behind it ("Aurora" for a shader), if anything.
    pub moving: Option<&'static str>,
    pub in_use: bool,
}

pub const THEME_TILE_W: f32 = 168.0;
pub const THEME_TILE_H: f32 = 136.0;
const THEMES_HEAD: f32 = 64.0;

/// The Themes card's height for `n` themes (and the look now).
pub fn themes_card_h(n: usize, cw: f32, note: bool) -> f32 {
    let tiles = model::grid(n + 1, cw - 40.0, THEME_TILE_W, THEME_TILE_H);
    THEMES_HEAD + tiles.last().map_or(0.0, |r| r.bottom()) + if note { 34.0 } else { 0.0 } + 20.0
}

/// The tiles: the look now first, then each theme.
pub fn theme_tiles(card: Rect, n: usize) -> Vec<Rect> {
    model::grid(n + 1, card.w - 40.0, THEME_TILE_W, THEME_TILE_H)
        .into_iter()
        .map(|r| Rect::new(card.x + 20.0 + r.x, card.y + THEMES_HEAD + r.y, r.w, r.h))
        .collect()
}

pub const THEME_BUTTONS: [&str; 3] = [tx("Open theme file"), tx("Save as theme"), tx("Themes folder")];

/// The card's buttons, at the right of its heading.
pub fn theme_buttons(card: Rect) -> [Rect; 3] {
    let mut x = card.right() - 20.0;
    let mut out = [Rect::default(); 3];
    for k in (0..3).rev() {
        let w = model::chip_w(tr(THEME_BUTTONS[k]));
        x -= w;
        out[k] = Rect::new(x, card.y + 16.0, w, model::CHIP_H);
        x -= model::CHIP_GAP;
    }
    out
}

/// The line under the tiles (the last import or export).
pub fn theme_note_rect(card: Rect) -> Rect {
    Rect::new(card.x + 20.0, card.bottom() - 20.0 - 30.0, card.w - 40.0, 26.0)
}

/// Move every card and row of `l` down by `dy`.
fn shift_layout(l: &mut PageLayout, dy: f32) {
    let down = |r: &mut Rect| r.y += dy;
    for g in &mut l.groups {
        down(&mut g.rect);
        down(&mut g.title);
    }
    for r in &mut l.rows {
        down(&mut r.rect);
        down(&mut r.text);
        down(&mut r.control);
        down(&mut r.reset);
        r.chips.iter_mut().for_each(down);
    }
    l.height += dy;
}

/// The compatibility card's height, for `n` features.
pub fn compat_card_h(n: usize) -> f32 {
    84.0 + n as f32 * COMPAT_ROW_H + 12.0
}

pub const COMPAT_ROW_H: f32 = 66.0;

/// The compatibility card's row for the `k`th feature.
pub fn compat_row(card: Rect, k: usize) -> Rect {
    Rect::new(card.x + 22.0, card.y + 84.0 + k as f32 * COMPAT_ROW_H, card.w - 44.0, COMPAT_ROW_H)
}

/// One line for the card's head: how many work, how many are hidden.
pub fn compat_summary(list: &[(wex_core::guard::Guard, wex_core::guard::Status)]) -> (bool, String) {
    let hidden = list.iter().filter(|(_, s)| s.is_hidden()).count();
    let working = list.iter().filter(|(_, s)| matches!(s, wex_core::guard::Status::Working(_))).count();
    let unchecked = list.len() - hidden - working;
    let mut text = tr_fmt("{n} working", &[("n", &working)]);
    if hidden > 0 {
        text += &tr_fmt(", {n} turned off", &[("n", &hidden)]);
    }
    if unchecked > 0 {
        text += &tr_fmt(", {n} not checked on this PC", &[("n", &unchecked)]);
    }
    (hidden == 0, text)
}

/// How many crash reports the card lists.
pub const CRASH_ROWS: usize = 3;

/// The crash card's height, for `n` reports.
pub fn crash_card_h(n: usize) -> f32 {
    76.0 + n.min(CRASH_ROWS) as f32 * 44.0 + 60.0
}

/// The crash card's buttons (content coordinates): open the folder, and
/// with reports, copy the last one's details and clear them.
pub fn crash_buttons(card: Rect, n: usize) -> Vec<Rect> {
    if card.h <= 0.0 {
        return Vec::new();
    }
    let y = card.bottom() - 56.0;
    let widths: &[f32] = if n == 0 { &[150.0] } else { &[150.0, 150.0, 100.0] };
    let mut x = card.x + 22.0;
    widths
        .iter()
        .map(|w| {
            let r = Rect::new(x, y, *w, 38.0);
            x += w + 8.0;
            r
        })
        .collect()
}

/// The device card's two buttons (content coordinates).
pub fn device_buttons(card: Rect) -> [Rect; 2] {
    let y = card.bottom() - 52.0;
    [Rect::new(card.x + 22.0, y, 92.0, 36.0), Rect::new(card.x + 122.0, y, 132.0, 36.0)]
}

/// The colour card's swatches (content coordinates).
pub fn seed_rects(card: Rect) -> Vec<Rect> {
    let d = 40.0;
    let n = model::SEEDS.len() + 1;
    let x0 = card.right() - 20.0 - n as f32 * (d + 10.0) + 10.0;
    let x0 = x0.max(card.x + card.w * 0.42);
    (0..n).map(|i| Rect::new(x0 + i as f32 * (d + 10.0), card.y + (card.h - d) / 2.0, d, d)).collect()
}

/// The Wi-Fi card's switch (content coordinates).
pub fn wifi_switch(card: Rect) -> Rect {
    Rect::new(card.right() - 20.0 - model::TOGGLE_W, card.y + (card.h - model::TOGGLE_H) / 2.0, model::TOGGLE_W, model::TOGGLE_H)
}

/// A stable number for a setting (its place in the model), for tweens.
pub fn setting_index(s: &Setting) -> usize {
    model::all().position(|(_, x)| std::ptr::eq(x, s) || x.path() == s.path()).unwrap_or(0)
}

/// A hit's hover tween.
pub fn hit_key(h: Hit) -> Option<u32> {
    Some(match h {
        Hit::Account => 1,
        Hit::Search => 2,
        Hit::SearchClear => 3,
        Hit::Back => 4,
        Hit::Update => 5,
        Hit::Wifi => 6,
        Hit::EditConfig => 7,
        Hit::Crash(k) => 60 + k as u32,
        Hit::EdgeChip(i, k) => 3_000 + (i * 16 + k) as u32,
        Hit::Caption(k) => 10 + k as u32,
        Hit::Mode(k) => 20 + k as u32,
        Hit::Device(k) => 30 + k as u32,
        Hit::Welcome(k) => 70 + k as u32,
        Hit::Tile(k) => 40 + k as u32,
        Hit::Seed(k) => 50 + k as u32,
        Hit::Nav(i) => 100 + i as u32,
        Hit::Link(i) => 200 + i as u32,
        Hit::Control(i) => 1_000 + i as u32,
        Hit::Chip(i, k) => 2_000 + (i * 16 + k) as u32,
        Hit::Reset(i) => 4_000 + i as u32,
        Hit::Theme(i) => 5_000 + i as u32,
        Hit::ThemeButton(i) => 80 + i as u32,
        _ => return None,
    })
}

/// Tween keys for animated values (a toggle's thumb, the rail's pill).
pub const RAIL: u32 = 90_000;
pub fn value_key(s: &Setting) -> u32 {
    100_000 + setting_index(s) as u32
}
pub const WIFI_KEY: u32 = 99_000;

fn computer_name() -> String {
    std::env::var("COMPUTERNAME").unwrap_or_default()
}

fn reg_string(root: windows::Win32::System::Registry::HKEY, path: &str, name: &str) -> String {
    use windows::Win32::System::Registry::KEY_READ;
    super::reg::open(root, path, KEY_READ).and_then(|k| k.string(name)).unwrap_or_default().trim().to_owned()
}

/// Windows' edition, version and build.
fn windows_line() -> String {
    use windows::Win32::System::Registry::HKEY_LOCAL_MACHINE;
    let key = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
    let build = super::vdesk::windows_build();
    let mut product = reg_string(HKEY_LOCAL_MACHINE, key, "ProductName");
    // Windows 11 still says "Windows 10" here.
    if build >= 22000 {
        product = product.replace("Windows 10", "Windows 11");
    }
    if product.is_empty() {
        product = "Windows".into();
    }
    let version = reg_string(HKEY_LOCAL_MACHINE, key, "DisplayVersion");
    let ubr = super::reg::open(HKEY_LOCAL_MACHINE, key, windows::Win32::System::Registry::KEY_READ).and_then(|k| k.dword("UBR"));
    let mut parts = vec![product];
    if !version.is_empty() {
        parts.push(version);
    }
    if build > 0 {
        parts.push(match ubr {
            Some(u) => tr_fmt("build {build}", &[("build", &format!("{build}.{u}"))]),
            None => tr_fmt("build {build}", &[("build", &build)]),
        });
    }
    parts.join(" · ")
}

fn model_name() -> String {
    use windows::Win32::System::Registry::HKEY_LOCAL_MACHINE;
    let bios = r"HARDWARE\DESCRIPTION\System\BIOS";
    let product = reg_string(HKEY_LOCAL_MACHINE, bios, "SystemProductName");
    let maker = reg_string(HKEY_LOCAL_MACHINE, bios, "SystemManufacturer");
    let junk = |s: &str| s.is_empty() || s.to_lowercase().contains("to be filled") || s.to_lowercase() == "system product name";
    match (junk(&product), junk(&maker)) {
        (false, false) if !product.to_lowercase().starts_with(&maker.to_lowercase()) && maker.len() < 20 => format!("{maker} {product}"),
        (false, _) => product,
        _ => String::new(),
    }
}

/// The primary display's resolution and refresh rate.
fn display_line() -> (String, String) {
    use windows::Win32::Graphics::Gdi::{EnumDisplaySettingsW, DEVMODEW, ENUM_CURRENT_SETTINGS};
    let mut dm = DEVMODEW { dmSize: std::mem::size_of::<DEVMODEW>() as u16, ..Default::default() };
    if unsafe { EnumDisplaySettingsW(windows::core::PCWSTR::null(), ENUM_CURRENT_SETTINGS, &mut dm) }.as_bool() {
        let hz = dm.dmDisplayFrequency;
        let value = if hz > 1 { format!("{hz} Hz") } else { tr("Display").into() };
        (value, format!("{} × {}", dm.dmPelsWidth, dm.dmPelsHeight))
    } else {
        ("—".into(), String::new())
    }
}

impl Shell {
    fn device_info(&self) -> DeviceInfo {
        let mut info = DeviceInfo { computer: computer_name(), model: model_name(), windows: windows_line(), ..Default::default() };
        info.tiles[0] = display_line();
        // Sound: the default output and the volume.
        let out = wex_win::audio::outputs().into_iter().find(|o| o.default);
        let name = out.map(|o| o.name.split(" (").next().unwrap_or("").trim().to_owned()).filter(|n| !n.is_empty());
        let vol = self.indicators.as_ref().and_then(|i| i.volume);
        let level =
            vol.map(
                |v| if v.muted { tr("Muted").to_owned() } else { tr_fmt("Volume {n}%", &[("n", &((v.level * 100.0).round() as i32))]) },
            );
        info.tiles[1] = match name {
            Some(n) => (n, level.unwrap_or_default()),
            None => (tr("No output").into(), String::new()),
        };
        info.tiles[2] = match self.indicators.as_ref().and_then(|i| i.battery) {
            Some(b) => match b.percent {
                Some(p) => (format!("{p}%"), if b.plugged_in { tr("Plugged in").into() } else { tr("On battery").into() }),
                None => (tr("Battery").into(), String::new()),
            },
            None => (tr("Plugged in").into(), tr("No battery").into()),
        };
        let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
        info.tiles[3] = match super::fm::drive_space(&format!("{drive}\\")) {
            Some((free, total)) => {
                let gb = |b: u64| (b as f64 / 1_000_000_000.0).round() as u64;
                info.storage = 1.0 - free as f32 / total.max(1) as f32;
                (
                    tr_fmt("{used} / {total} GB", &[("used", &gb(total - free)), ("total", &gb(total))]),
                    tr_fmt("{n} GB free on {drive}", &[("n", &gb(free)), ("drive", &drive)]),
                )
            }
            None => ("—".into(), String::new()),
        };
        info
    }

    pub fn settings_index(&self, hwnd: HWND) -> Option<usize> {
        self.settings.iter().position(|s| s.hwnd == hwnd)
    }

    pub fn sw(&mut self, hwnd: HWND) -> Option<&mut SettingsWindow> {
        self.settings.iter_mut().find(|s| s.hwnd == hwnd)
    }

    pub fn is_settings_window(&self, hwnd: HWND) -> bool {
        self.settings.iter().any(|s| s.hwnd == hwnd)
    }

    /// Open the Settings app (or bring it to the front), on `page`.
    pub fn open_settings(&mut self, page: Option<PageId>) -> Option<HWND> {
        if let Some(h) = self.settings.first().map(|s| s.hwnd) {
            if let Some(p) = page {
                self.settings_go(h, p);
            }
            unsafe {
                if IsIconic(h).as_bool() {
                    let _ = ShowWindow(h, SW_RESTORE);
                }
                let _ = SetForegroundWindow(h);
            }
            return Some(h);
        }
        let mon = window::monitor_of_window(unsafe { GetForegroundWindow() }).or_else(window::primary_monitor)?;
        let scale = wex_win::gfx::ui_scale(mon.dpi);
        let (w, h) = (((1080.0 * scale) as i32).min(mon.work.width() - 40), ((720.0 * scale) as i32).min(mon.work.height() - 40));
        let left = mon.work.left + (mon.work.width() - w) / 2;
        let top = mon.work.top + (mon.work.height() - h) / 2;
        let hwnd = match window::create_window(&CreateSpec {
            class: CLASS_SETTINGS,
            title: tr("Settings"),
            style: WS_OVERLAPPEDWINDOW,
            ex_style: WS_EX_APPWINDOW | WS_EX_NOREDIRECTIONBITMAP,
            rect: PxRect::new(left, top, left + w, top + h),
            owner: None,
        }) {
            Ok(h) => h,
            Err(e) => {
                log::error(&format!("settings window: {e}"));
                return None;
            }
        };
        unsafe {
            let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
        let (cw, ch) = window::client_size(hwnd);
        let surface = match Surface::new(&self.gfx, hwnd, cw, ch, window::dpi_of_window(hwnd)) {
            Ok(mut s) => {
                s.set_label("settings");
                s
            }
            Err(e) => {
                log::error(&format!("settings surface: {e}"));
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                return None;
            }
        };
        wex_win::backdrop::apply_window(hwnd, super::fm::folder_backdrop(&self.cfg), self.cfg.theme.files.dark);
        let theme = &self.cfg.theme;
        let mut search = TextBox::new(TextStyle::new(&theme.font_family, wex_core::design::ty::snap(theme.font_size + 0.5)));
        search.placeholder = tr("Find a setting").into();
        search.a11y = Some((hwnd, wex_core::a11y::id(sax::SEARCH, 0)));
        let field = TextBox::new(TextStyle::new(&theme.font_family, wex_core::design::ty::snap(theme.font_size + 0.5)));
        // Wi-Fi state comes from the quick settings' workers.
        let notify = self.controller;
        let media = self.cfg.quick.media;
        let b = self.quick.ensure_backends(notify, media);
        b.radios.refresh();
        b.wlan.refresh();
        let info = self.device_info();
        let avatar = super::account::get().and_then(|a| a.picture.as_ref()).and_then(|img| self.gfx.bitmap_from_pixels(img).ok());
        let sw = SettingsWindow {
            hwnd,
            surface,
            frame: Frame::default(),
            page: page.unwrap_or_default(),
            history: Vec::new(),
            search,
            field,
            focus: Focus::Page,
            focused: true,
            caret_on: true,
            groups: Vec::new(),
            links: Vec::new(),
            layout: PageLayout::default(),
            home: HomeLayout::default(),
            // Not in self-tests (whose state is taken out of the shell
            // while a stage runs, so ask the options); in the design tour,
            // so it gets reviewed.
            welcome: welcome_due() && (self.opts.selftest.is_none() || self.opts.tour),
            link_rects: Vec::new(),
            edit_config: Rect::default(),
            crash_card: Rect::default(),
            crashes: Vec::new(),
            compat_card: Rect::default(),
            compat: Vec::new(),
            edges_card: Rect::default(),
            monitors: Vec::new(),
            scroll: 0.0,
            content_h: 0.0,
            hover: Hit::None,
            press: None,
            drag: None,
            kfocus: None,
            info,
            avatar,
            tweens: Tweens::default(),
            shown_hover: Hit::None,
            entered: self.animations.then(mat::now),
            shown: HashMap::new(),
            explicit: self.cfg_raw.explicit.clone(),
            themes_card: Rect::default(),
            themes: Vec::new(),
            now_tile: None,
            theme_note: String::new(),
            stats: SettingsStats::default(),
        };
        self.settings.push(sw);
        self.settings_themes();
        if let Some(sw) = self.sw(hwnd) {
            sw.relayout();
        }
        // Drawn before it shows: DWM opens it with its content.
        self.settings_paint(hwnd);
        window::show_drawn(hwnd, SW_SHOWNORMAL);
        unsafe {
            let _ = SetForegroundWindow(hwnd);
        }
        self.refresh_window(hwnd);
        self.settings_paint(hwnd);
        log::info("settings opened");
        Some(hwnd)
    }

    fn settings_closed(&mut self, hwnd: HWND) {
        if let Some(i) = self.settings_index(hwnd) {
            self.settings.remove(i);
            log::info("settings closed");
        }
        self.refresh_window(hwnd);
    }

    /// Show `page` (leaving search).
    pub fn settings_go(&mut self, hwnd: HWND, page: PageId) {
        let anim = self.animations;
        if page == PageId::Home {
            let info = self.device_info();
            if let Some(sw) = self.sw(hwnd) {
                sw.info = info;
            }
        }
        let Some(sw) = self.sw(hwnd) else { return };
        let was_searching = sw.searching();
        if sw.page == page && !was_searching {
            return;
        }
        let now = mat::now();
        let from = PAGES.iter().position(|p| p.id == sw.page).unwrap_or(0) as f32;
        let to = PAGES.iter().position(|p| p.id == page).unwrap_or(0) as f32;
        sw.tweens.toward(RAIL, now, from, to, if anim { 0.36 } else { 0.0 }, Easing::SPRING);
        if sw.page != page {
            sw.history.push(sw.page);
        }
        sw.page = page;
        sw.search.edit.set_text("");
        if sw.focus != Focus::Search {
            sw.focus = Focus::Page;
        }
        sw.scroll = 0.0;
        sw.kfocus = None;
        sw.drag = None;
        sw.entered = anim.then_some(now);
        sw.theme_note.clear();
        self.settings_themes();
        let Some(sw) = self.sw(hwnd) else { return };
        sw.relayout();
        shell::invalidate(hwnd);
        wex_win::uia::invalidate(hwnd);
    }

    fn settings_back(&mut self, hwnd: HWND) {
        let Some(sw) = self.sw(hwnd) else { return };
        if sw.searching() {
            sw.search.edit.set_text("");
            sw.relayout();
            shell::invalidate(hwnd);
            return;
        }
        if let Some(p) = sw.history.pop() {
            self.settings_go(hwnd, p);
            if let Some(sw) = self.sw(hwnd) {
                // Going back is not a new visit.
                sw.history.pop();
            }
        }
    }

    /// The value `s` has now.
    pub fn setting_value(&self, s: &Setting) -> Option<Value> {
        model::value(&model::table(&self.cfg_raw), s)
    }

    /// Change a setting: write it to the config file and apply it.
    pub fn set_setting(&mut self, s: &Setting, v: Value) -> bool {
        if self.setting_value(s).as_ref() == Some(&v) {
            return true;
        }
        self.edit_config_text(|text| model::edit(text, s, &v), &format!("{} = {}", s.path(), model::literal(s, &v)))
    }

    /// Rewrite the config file with `f` and apply the result.
    pub(super) fn edit_config_text(&mut self, f: impl FnOnce(&str) -> String, what: &str) -> bool {
        shell::ensure_config_file(&self.cfg_path);
        let text = std::fs::read_to_string(&self.cfg_path).unwrap_or_default();
        let edited = f(&text);
        let cfg = match Config::from_toml(&edited) {
            Ok(c) => c,
            Err(e) => {
                log::warn(&format!("settings: {what} would not parse: {e}"));
                return false;
            }
        };
        if let Err(e) = std::fs::write(&self.cfg_path, &edited) {
            log::warn(&format!("settings: saving {what}: {e}"));
            return false;
        }
        log::info(&format!("settings: {what}"));
        for sw in &mut self.settings {
            sw.stats.saves += 1;
        }
        // The file now holds this: the watcher's reload of our own write
        // has nothing to do (it used to apply the whole change again).
        self.cfg_file = cfg.clone();
        // Show the choice first, then restyle the rest of the shell:
        // Settings would otherwise paint only after every surface had
        // rebuilt, a few hundred milliseconds after the click.
        self.cfg_raw = cfg.clone();
        self.settings_invalidate();
        let open: Vec<HWND> = self.settings.iter().map(|sw| sw.hwnd).collect();
        for hwnd in open {
            self.settings_paint(hwnd);
        }
        self.apply_config(cfg, true);
        self.settings_invalidate();
        true
    }

    /// The home page's colours: 0 from the wallpaper, else a fixed seed.
    pub fn set_seed(&mut self, k: usize) -> bool {
        match k.checked_sub(1).and_then(|i| model::SEEDS.get(i)) {
            None => self.edit_config_text(
                |t| {
                    let t = wex_core::config::unset_value(t, "theme", "accent");
                    wex_core::config::set_value(&t, "theme", "color_source", "\"wallpaper\"")
                },
                "colours from the wallpaper",
            ),
            Some((name, hex)) => self
                .edit_config_text(|t| wex_core::config::set_value(t, "theme", "accent", &format!("\"{hex}\"")), &format!("colour {name}")),
        }
    }

    /// Which swatch is chosen now.
    pub fn current_seed(&self) -> Option<usize> {
        let t = &self.cfg_raw.theme;
        if self.cfg_raw.explicit.has("theme.accent") {
            let hex = t.accent.to_hex().to_uppercase();
            model::SEEDS.iter().position(|s| hex.starts_with(s.1)).map(|i| i + 1)
        } else if t.color_source == wex_core::config::ColorSource::Wallpaper {
            Some(0)
        } else {
            None
        }
    }

    /// Repaint every settings window (a value changed elsewhere).
    /// Sound, power or storage changed: the home page's tiles.
    pub fn settings_device_changed(&mut self) {
        if self.settings.is_empty() {
            return;
        }
        let info = self.device_info();
        for sw in &mut self.settings {
            sw.info = info.clone();
        }
        self.settings_invalidate();
    }

    /// A guard's status changed (M26): the compatibility page shows it.
    pub fn settings_compat_changed(&mut self) {
        for sw in &mut self.settings {
            if sw.page == PageId::Compatibility {
                sw.relayout();
            }
        }
        self.settings_invalidate();
    }

    /// Work out the Themes card's tiles (on the Personalization page).
    pub fn settings_themes(&mut self) {
        let wanted = self.settings.iter().any(|sw| sw.page == PageId::Personalization);
        let (tiles, now) = if wanted {
            let tile = |entry: super::themes::ThemeEntry, raw: &Config, in_use: bool| {
                let eff = wex_core::access::effective(raw, &self.access);
                let moving = match wex_core::livewall::kind(&raw.desktop) {
                    wex_core::config::LiveWallpaper::Shader => {
                        wex_core::livewall::shader_index(&raw.desktop.shader).map(|i| wex_core::livewall::SHADERS[i].1)
                    }
                    wex_core::config::LiveWallpaper::Video => Some("Video"),
                    wex_core::config::LiveWallpaper::Off => None,
                };
                ThemeTile {
                    entry,
                    tokens: eff.theme.tokens,
                    roundness: raw.theme.roundness,
                    family: raw.theme.font_family.clone(),
                    moving,
                    in_use,
                }
            };
            let current = self.cfg_raw.theme.name.clone();
            let tiles: Vec<ThemeTile> = super::themes::list()
                .into_iter()
                .map(|e| {
                    let raw = e.file.preview();
                    let in_use = !current.is_empty() && e.file.name.eq_ignore_ascii_case(&current);
                    tile(e, &raw, in_use)
                })
                .collect();
            let now_entry = super::themes::ThemeEntry {
                file: wex_core::look::ThemeFile { name: tr("Your look now").into(), ..Default::default() },
                dir: None,
            };
            let now = tile(now_entry, &self.cfg_raw.clone(), false);
            (tiles, Some(now))
        } else {
            (Vec::new(), None)
        };
        for sw in &mut self.settings {
            if sw.page == PageId::Personalization {
                let relayout = sw.themes.len() != tiles.len();
                sw.themes = tiles.clone();
                sw.now_tile = now.clone();
                if relayout {
                    sw.relayout();
                }
            } else {
                sw.themes.clear();
                sw.now_tile = None;
            }
        }
    }

    /// A line on the Themes card (the last import or export).
    pub fn settings_theme_note(&mut self, note: String) {
        for sw in &mut self.settings {
            sw.theme_note = note.clone();
            sw.relayout();
        }
        self.settings_invalidate();
    }

    pub fn settings_invalidate(&mut self) {
        self.settings_themes();
        for sw in &mut self.settings {
            sw.explicit = self.cfg_raw.explicit.clone();
            shell::invalidate(sw.hwnd);
            wex_win::uia::invalidate(sw.hwnd);
        }
    }

    /// Wi-Fi on or off, and the network it is on.
    pub fn wifi_state(&self) -> (Option<bool>, String) {
        let Some(b) = &self.quick.backends else { return (None, String::new()) };
        let on = b.radios.snapshot().wifi;
        let net = b.wlan.snapshot().networks.into_iter().find(|n| n.connected).map(|n| n.name).unwrap_or_default();
        (on, net)
    }

    fn set_wifi(&mut self, hwnd: HWND) {
        let (on, _) = self.wifi_state();
        let Some(on) = on else { return };
        // The switch slides when the radio says it changed (see the painter).
        if let Some(b) = &self.quick.backends {
            b.radios.set_wifi(!on);
        }
        shell::invalidate(hwnd);
    }

    /// Carry out a click (or Space, or a UIA Invoke) on `hit`.
    pub fn settings_activate(&mut self, hwnd: HWND, hit: Hit) {
        let anim = self.animations;
        match hit {
            Hit::Account => self.launch_simple("ms-settings:yourinfo", "", Origin::Menu),
            Hit::Search => {
                if let Some(sw) = self.sw(hwnd) {
                    sw.focus = Focus::Search;
                    sw.caret_on = true;
                    unsafe {
                        SetTimer(Some(hwnd), TIMER_CARET, GetCaretBlinkTime().max(200), None);
                    }
                }
            }
            Hit::SearchClear => {
                if let Some(sw) = self.sw(hwnd) {
                    sw.search.edit.set_text("");
                    sw.scroll = 0.0;
                    sw.relayout();
                }
            }
            Hit::Nav(i) => {
                if let Some(p) = PAGES.get(i) {
                    self.settings_go(hwnd, p.id);
                }
            }
            Hit::Back => self.settings_back(hwnd),
            Hit::Caption(k) => unsafe {
                match k {
                    0 => {
                        let _ = ShowWindow(hwnd, SW_MINIMIZE);
                    }
                    1 => {
                        let _ = ShowWindow(hwnd, if IsZoomed(hwnd).as_bool() { SW_RESTORE } else { SW_MAXIMIZE });
                    }
                    _ => {
                        let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                }
            },
            Hit::Mode(k) => {
                let v = ["light", "dark", "auto"][k.min(2)];
                self.set_setting(&model::MODE, Value::Str(v.into()));
            }
            Hit::Welcome(0) => {
                welcome_done();
                if let Some(sw) = self.sw(hwnd) {
                    sw.welcome = false;
                    sw.relayout();
                }
                shell::invalidate(hwnd);
            }
            Hit::Welcome(_) => {
                welcome_done();
                self.request_exit(true);
            }
            Hit::Device(0) => self.launch_simple("ms-settings:about", "", Origin::Menu),
            Hit::Device(_) => self.launch_simple("msinfo32.exe", "", Origin::Menu),
            Hit::Update => self.launch_simple("ms-settings:windowsupdate", "", Origin::Menu),
            Hit::Tile(i) => {
                let uri = ["ms-settings:display", "ms-settings:sound", "ms-settings:powersleep", "ms-settings:storagesense"][i.min(3)];
                self.launch_simple(uri, "", Origin::Menu);
            }
            Hit::Seed(k) => {
                self.set_seed(k);
            }
            Hit::Wifi => self.set_wifi(hwnd),
            Hit::Control(i) => {
                let Some(sw) = self.sw(hwnd) else { return };
                let Some(row) = sw.layout.rows.get(i) else { return };
                let s = row.setting;
                match s.control {
                    Control::Toggle => {
                        // The thumb slides as the painter sees the new value.
                        let on = self.setting_value(s).is_some_and(|v| v.as_bool());
                        self.set_setting(s, Value::Bool(!on));
                    }
                    Control::Text { .. } => {
                        let text = self.setting_value(s).map(|v| v.as_str().to_owned()).unwrap_or_default();
                        if let Some(sw) = self.sw(hwnd) {
                            sw.field.edit.set_text(&text);
                            sw.field.edit.select_all();
                            sw.focus = Focus::Field(i);
                            sw.caret_on = true;
                            unsafe {
                                SetTimer(Some(hwnd), TIMER_CARET, GetCaretBlinkTime().max(200), None);
                            }
                        }
                    }
                    _ => {}
                }
            }
            Hit::Theme(k) => {
                let Some(t) = self.sw(hwnd).and_then(|sw| sw.themes.get(k)).map(|t| t.entry.clone()) else { return };
                self.apply_theme(&t);
            }
            Hit::ThemeButton(0) => self.import_theme(hwnd),
            Hit::ThemeButton(1) => self.export_theme(hwnd),
            Hit::ThemeButton(_) => self.open_themes_folder(),
            Hit::Reset(i) => {
                let Some(sw) = self.sw(hwnd) else { return };
                let Some(row) = sw.layout.rows.get(i) else { return };
                let s = row.setting;
                self.edit_config_text(|t| model::reset(t, s), &format!("{} back to its default", s.path()));
            }
            Hit::Chip(i, k) => {
                let Some(sw) = self.sw(hwnd) else { return };
                let Some(row) = sw.layout.rows.get(i) else { return };
                let s = row.setting;
                if let Control::Choice(opts) | Control::Color(opts) = s.control {
                    if let Some(o) = opts.get(k) {
                        if let Some(sw) = self.sw(hwnd) {
                            // The chosen chip pops.
                            sw.tweens.set(value_key(s), Tween::new(mat::now(), 0.0, 1.0, if anim { 0.4 } else { 0.0 }, Easing::SPRING));
                        }
                        self.set_setting(s, Value::Str(o.0.into()));
                    }
                }
            }
            Hit::Link(k) => {
                let Some(sw) = self.sw(hwnd) else { return };
                if let Some(l) = sw.links.get(k).and_then(|&i| model::LINKS.get(i)) {
                    self.launch_simple(l.uri, "", Origin::Menu);
                }
            }
            Hit::EditConfig => self.edit_config(),
            Hit::Crash(k) => self.settings_crash(hwnd, k),
            Hit::EdgeChip(i, k) => {
                let Some(key) = self.sw(hwnd).and_then(|sw| sw.monitors.get(i).map(|m| m.key.clone())) else { return };
                self.set_monitor_chip(&key, k);
            }
            Hit::None | Hit::Content => {}
        }
        shell::invalidate(hwnd);
    }

    /// Commit the text field being edited.
    fn settings_commit_field(&mut self, hwnd: HWND, keep: bool) {
        let Some(sw) = self.sw(hwnd) else { return };
        let Focus::Field(i) = sw.focus else { return };
        let row = sw.layout.rows.get(i).map(|r| r.setting);
        let text = sw.field.edit.text().trim().to_owned();
        sw.focus = Focus::Page;
        if let (true, Some(s)) = (keep, row) {
            self.set_setting(s, Value::Str(text));
        }
        shell::invalidate(hwnd);
    }

    pub fn settings_hit(&self, sw: &SettingsWindow, p: Point) -> Hit {
        let f = &sw.frame;
        for (k, r) in f.caption.iter().enumerate() {
            if r.contains(p) {
                return Hit::Caption(k);
            }
        }
        if f.back.contains(p) && (!sw.history.is_empty() || sw.searching()) {
            return Hit::Back;
        }
        if f.account.contains(p) {
            return Hit::Account;
        }
        if f.search.contains(p) {
            let clear = Rect::new(f.search.right() - 40.0, f.search.y, 40.0, f.search.h);
            return if sw.searching() && clear.contains(p) { Hit::SearchClear } else { Hit::Search };
        }
        for (i, r) in f.nav.iter().enumerate() {
            if r.contains(p) {
                return Hit::Nav(i);
            }
        }
        let home = !sw.searching() && sw.page == PageId::Home;
        if home {
            for (k, r) in f.mode.iter().enumerate() {
                if r.contains(p) {
                    return Hit::Mode(k);
                }
            }
        }
        if !f.content.contains(p) {
            return Hit::None;
        }
        let o = sw.origin();
        let q = Point::new(p.x - o.x, p.y - o.y);
        if home {
            let h = &sw.home;
            if h.welcome.h > 0.0 {
                for (k, r) in model::welcome_buttons(h.welcome).iter().enumerate() {
                    if r.contains(q) {
                        return Hit::Welcome(k);
                    }
                }
            }
            for (k, r) in device_buttons(h.device).iter().enumerate() {
                if r.contains(q) {
                    return Hit::Device(k);
                }
            }
            if h.update.contains(q) {
                return Hit::Update;
            }
            for (k, r) in h.tiles.iter().enumerate() {
                if r.contains(q) {
                    return Hit::Tile(k);
                }
            }
            for (k, r) in seed_rects(h.color).iter().enumerate() {
                if r.contains(q) {
                    return Hit::Seed(k);
                }
            }
            if h.wifi.contains(q) {
                return Hit::Wifi;
            }
            return Hit::Content;
        }
        if sw.themes_card.contains(q) {
            for (k, r) in theme_buttons(sw.themes_card).into_iter().enumerate() {
                if r.contains(q) {
                    return Hit::ThemeButton(k);
                }
            }
            for (k, r) in theme_tiles(sw.themes_card, sw.themes.len()).into_iter().enumerate().skip(1) {
                if r.contains(q) {
                    return Hit::Theme(k - 1);
                }
            }
            return Hit::Content;
        }
        for (i, row) in sw.layout.rows.iter().enumerate() {
            if !row.rect.contains(q) {
                continue;
            }
            if row.reset.contains(q) && self.cfg_raw.explicit.has(&row.setting.path()) {
                return Hit::Reset(i);
            }
            match row.setting.control {
                Control::Choice(_) | Control::Color(_) => {
                    for (k, c) in row.chips.iter().enumerate() {
                        if c.contains(q) {
                            return Hit::Chip(i, k);
                        }
                    }
                }
                Control::Toggle => return Hit::Control(i),
                _ => {
                    let grow = Rect::new(row.control.x - 8.0, row.control.y - 6.0, row.control.w + 16.0, row.control.h + 12.0);
                    if grow.contains(q) {
                        return Hit::Control(i);
                    }
                }
            }
            return Hit::Content;
        }
        for (k, r) in sw.link_rects.iter().enumerate() {
            if r.contains(q) {
                return Hit::Link(k);
            }
        }
        if sw.edit_config.contains(q) {
            return Hit::EditConfig;
        }
        for (k, r) in crash_buttons(sw.crash_card, sw.crashes.len()).into_iter().enumerate() {
            if r.contains(q) {
                return Hit::Crash(k);
            }
        }
        for (i, m) in sw.monitors.iter().enumerate() {
            if m.primary {
                continue;
            }
            for (k, r) in edge_chips(sw.edges_card, &sw.monitors, i).into_iter().enumerate() {
                if r.contains(q) {
                    return Hit::EdgeChip(i, k);
                }
            }
        }
        Hit::Content
    }

    fn settings_nc_hit(&self, hwnd: HWND, lp: LPARAM) -> LRESULT {
        let def = unsafe { DefWindowProcW(hwnd, WM_NCHITTEST, WPARAM(0), lp) };
        if def.0 != HTCLIENT as isize {
            return def;
        }
        let mut pt = POINT { x: x_of(lp), y: y_of(lp) };
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut pt);
        }
        let Some(sw) = self.settings.iter().find(|s| s.hwnd == hwnd) else { return def };
        let border = super::fm::resize_border(hwnd);
        if !unsafe { IsZoomed(hwnd).as_bool() } && pt.y < border {
            let (w, _) = window::client_size(hwnd);
            let corner = 2 * border;
            let ht = if pt.x < corner {
                HTTOPLEFT
            } else if pt.x >= w as i32 - corner {
                HTTOPRIGHT
            } else {
                HTTOP
            };
            return LRESULT(ht as isize);
        }
        let s = sw.scale();
        let p = Point::new(pt.x as f32 / s, pt.y as f32 / s);
        let in_title = p.y < TOP_H && p.x >= sw.frame.panel.x;
        if in_title && self.settings_hit(sw, p) == Hit::None {
            LRESULT(HTCAPTION as isize)
        } else {
            def
        }
    }

    /// Set a slider from the mouse's x.
    fn settings_drag_to(&mut self, hwnd: HWND, x: f32) {
        let Some(sw) = self.sw(hwnd) else { return };
        let Some((i, _)) = sw.drag else { return };
        let Some(row) = sw.layout.rows.get(i) else { return };
        let r = sw.place(row.control);
        if let Control::Slider { min, max, .. } = row.setting.control {
            let (lo, hi) = (r.x + 10.0, r.right() - 10.0);
            let u = ((x - lo) / (hi - lo).max(1.0)).clamp(0.0, 1.0);
            let v = model::snap(row.setting.control, (min + u * (max - min)) as f64);
            sw.drag = Some((i, v));
            shell::invalidate(hwnd);
        }
    }

    /// Move a slider by `steps` (keyboard).
    fn settings_nudge(&mut self, hwnd: HWND, i: usize, steps: f64) {
        let Some(sw) = self.sw(hwnd) else { return };
        let Some(row) = sw.layout.rows.get(i) else { return };
        let s = row.setting;
        if let Control::Slider { step, .. } = s.control {
            let now = self.setting_value(s).map(|v| v.as_f64()).unwrap_or(0.0);
            self.set_setting(s, Value::Num(model::snap(s.control, now + steps * step as f64)));
        }
    }

    fn settings_track_leave(hwnd: HWND) {
        let mut tme =
            TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
        unsafe {
            let _ = TrackMouseEvent(&mut tme);
        }
    }

    fn settings_key(&mut self, hwnd: HWND, vk: VIRTUAL_KEY) -> bool {
        let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) < 0 };
        let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) < 0 };
        let alt = unsafe { GetKeyState(VK_MENU.0 as i32) < 0 };
        let anim = self.animations;
        let Some(sw) = self.sw(hwnd) else { return false };
        if alt && vk == VK_LEFT {
            self.settings_back(hwnd);
            return true;
        }
        if ctrl && vk == VK_F {
            sw.focus = Focus::Search;
            sw.search.edit.select_all();
            shell::invalidate(hwnd);
            return true;
        }
        match sw.focus {
            Focus::Search => {
                if vk == VK_TAB || vk == VK_DOWN {
                    sw.focus = Focus::Page;
                    sw.kfocus = Some(0);
                    shell::invalidate(hwnd);
                    return true;
                }
                let r = sw.search.key(hwnd, vk);
                match r {
                    TextInput::Changed => {
                        sw.scroll = 0.0;
                        sw.kfocus = None;
                        sw.entered = anim.then(mat::now);
                        let sw = self.sw(hwnd).unwrap();
                        sw.relayout();
                        wex_win::uia::invalidate(hwnd);
                    }
                    TextInput::Cancel => {
                        if sw.searching() {
                            sw.search.edit.set_text("");
                            sw.relayout();
                        } else {
                            sw.focus = Focus::Page;
                        }
                    }
                    TextInput::Submit => {
                        sw.focus = Focus::Page;
                        sw.kfocus = Some(0);
                    }
                    _ => {}
                }
                shell::invalidate(hwnd);
                return r != TextInput::None || vk == VK_ESCAPE;
            }
            Focus::Field(_) => {
                match sw.field.key(hwnd, vk) {
                    TextInput::Submit => self.settings_commit_field(hwnd, true),
                    TextInput::Cancel => self.settings_commit_field(hwnd, false),
                    _ => {}
                }
                if vk == VK_TAB {
                    self.settings_commit_field(hwnd, true);
                }
                shell::invalidate(hwnd);
                return true;
            }
            Focus::Page => {}
        }
        let items = sw.focusables();
        let n = items.len();
        match vk {
            VK_TAB if n > 0 => {
                let next = match (sw.kfocus, shift) {
                    (None, false) => 0,
                    (None, true) => n - 1,
                    (Some(k), false) => (k + 1) % n,
                    (Some(k), true) => (k + n - 1) % n,
                };
                sw.kfocus = Some(next);
                // Keep it in view.
                let r = items[next].1;
                let c = sw.frame.content;
                if r.bottom() > c.bottom() {
                    sw.scroll += r.bottom() - c.bottom() + 16.0;
                } else if r.y < c.y && r.y > c.y - sw.content_h {
                    sw.scroll -= c.y - r.y + 16.0;
                }
                sw.clamp_scroll();
            }
            VK_SPACE | VK_RETURN => {
                if let Some(h) = sw.kfocus.and_then(|k| items.get(k)).map(|i| i.0) {
                    self.settings_activate(hwnd, h);
                }
            }
            VK_LEFT | VK_RIGHT => {
                let step = if vk == VK_LEFT { -1.0 } else { 1.0 };
                match sw.kfocus.and_then(|k| items.get(k)).map(|i| i.0) {
                    Some(Hit::Control(i)) => self.settings_nudge(hwnd, i, step),
                    Some(Hit::Chip(..)) | Some(Hit::Seed(_)) | Some(Hit::Mode(_)) => {
                        let k = sw.kfocus.unwrap_or(0) as i64 + step as i64;
                        sw.kfocus = Some(k.clamp(0, n as i64 - 1) as usize);
                    }
                    _ => {}
                }
            }
            VK_UP | VK_DOWN if sw.kfocus.is_none() => {
                let i = PAGES.iter().position(|p| p.id == sw.page).unwrap_or(0) as i64 + if vk == VK_UP { -1 } else { 1 };
                let p = PAGES[i.clamp(0, PAGES.len() as i64 - 1) as usize].id;
                self.settings_go(hwnd, p);
            }
            VK_PRIOR | VK_NEXT | VK_HOME | VK_END | VK_UP | VK_DOWN => {
                let page = sw.frame.content.h * 0.85;
                sw.scroll = match vk {
                    VK_PRIOR => sw.scroll - page,
                    VK_NEXT => sw.scroll + page,
                    VK_HOME => 0.0,
                    VK_END => sw.max_scroll(),
                    VK_UP => sw.scroll - 48.0,
                    _ => sw.scroll + 48.0,
                };
                sw.clamp_scroll();
            }
            VK_ESCAPE => {
                sw.kfocus = None;
            }
            VK_BACK => self.settings_back(hwnd),
            _ => return false,
        }
        shell::invalidate(hwnd);
        true
    }

    fn settings_char(&mut self, hwnd: HWND, unit: u16) {
        let anim = self.animations;
        let Some(sw) = self.sw(hwnd) else { return };
        match sw.focus {
            Focus::Field(_) => {
                sw.field.char(unit);
            }
            Focus::Search => {
                if sw.search.char(unit) == TextInput::Changed {
                    sw.scroll = 0.0;
                    sw.entered = anim.then(mat::now);
                    sw.relayout();
                    wex_win::uia::invalidate(hwnd);
                }
            }
            Focus::Page => {
                // Typing goes to search, as in Windows' Settings.
                if unit >= 0x20 && unit != 0x7F && !(unit == 0x20 && sw.kfocus.is_some()) {
                    sw.focus = Focus::Search;
                    if sw.search.char(unit) == TextInput::Changed {
                        sw.scroll = 0.0;
                        sw.kfocus = None;
                        sw.entered = anim.then(mat::now);
                        sw.relayout();
                        wex_win::uia::invalidate(hwnd);
                    }
                    unsafe {
                        SetTimer(Some(hwnd), TIMER_CARET, GetCaretBlinkTime().max(200), None);
                    }
                }
            }
        }
        shell::invalidate(hwnd);
    }

    fn settings_left_down(&mut self, hwnd: HWND, pt: Point) {
        let gfx = self.gfx.clone();
        let Some(i) = self.settings_index(hwnd) else { return };
        let hit = self.settings_hit(&self.settings[i], pt);
        // Leaving a text field commits it.
        if let Focus::Field(r) = self.settings[i].focus {
            if hit != Hit::Control(r) {
                self.settings_commit_field(hwnd, true);
            }
        }
        let sw = &mut self.settings[i];
        sw.kfocus = None;
        unsafe {
            let _ = SetCapture(hwnd);
        }
        match hit {
            Hit::Search => {
                sw.focus = Focus::Search;
                sw.caret_on = true;
                sw.search.mouse_down(&gfx, pt, false, false);
                unsafe {
                    SetTimer(Some(hwnd), TIMER_CARET, GetCaretBlinkTime().max(200), None);
                }
            }
            Hit::Control(r) => {
                let s = sw.layout.rows.get(r).map(|x| x.setting);
                match s.map(|s| s.control) {
                    Some(Control::Slider { .. }) => {
                        sw.drag = Some((r, 0.0));
                        self.settings_drag_to(hwnd, pt.x);
                    }
                    Some(Control::Text { .. }) if sw.focus == Focus::Field(r) => {
                        sw.field.mouse_down(&gfx, pt, false, false);
                    }
                    _ => sw.press = Some(hit),
                }
            }
            _ => {
                if sw.focus == Focus::Search && !matches!(hit, Hit::SearchClear) {
                    sw.focus = Focus::Page;
                }
                sw.press = Some(hit);
            }
        }
        shell::invalidate(hwnd);
    }

    fn settings_left_up(&mut self, hwnd: HWND, pt: Point) {
        unsafe {
            let _ = ReleaseCapture();
        }
        let Some(i) = self.settings_index(hwnd) else { return };
        let hit = self.settings_hit(&self.settings[i], pt);
        let sw = &mut self.settings[i];
        sw.search.mouse_up();
        sw.field.mouse_up();
        if let Some((r, v)) = sw.drag.take() {
            if let Some(s) = sw.layout.rows.get(r).map(|x| x.setting) {
                self.set_setting(s, Value::Num(v));
            }
            shell::invalidate(hwnd);
            return;
        }
        let pressed = sw.press.take();
        shell::invalidate(hwnd);
        if pressed == Some(hit) && hit != Hit::Search {
            self.settings_activate(hwnd, hit);
        }
    }

    fn settings_mouse_move(&mut self, hwnd: HWND, pt: Point) {
        let gfx = self.gfx.clone();
        let Some(i) = self.settings_index(hwnd) else { return };
        if self.settings[i].drag.is_some() {
            self.settings_drag_to(hwnd, pt.x);
            return;
        }
        let hit = self.settings_hit(&self.settings[i], pt);
        let sw = &mut self.settings[i];
        if sw.hover != hit {
            sw.hover = hit;
            Self::settings_track_leave(hwnd);
            shell::invalidate(hwnd);
        }
        let moved = match sw.focus {
            Focus::Search => sw.search.mouse_move(&gfx, pt),
            Focus::Field(_) => sw.field.mouse_move(&gfx, pt),
            Focus::Page => TextInput::None,
        };
        if moved != TextInput::None {
            shell::invalidate(hwnd);
        }
    }

    pub fn settings_message(&mut self, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        if !self.is_settings_window(hwnd) {
            return None;
        }
        if msg == WM_NCHITTEST {
            return Some(self.settings_nc_hit(hwnd, lp));
        }
        let scale = self.sw(hwnd).map(|s| s.scale()).unwrap_or(1.0);
        let pt = Point::new(x_of(lp) as f32 / scale, y_of(lp) as f32 / scale);
        match msg {
            WM_PAINT => self.settings_paint(hwnd),
            WM_SIZE => {
                let (w, h) = (loword(WPARAM(lp.0 as usize)), (lp.0 as u32 >> 16) & 0xFFFF);
                if w > 0 && h > 0 {
                    let sw = self.sw(hwnd)?;
                    let dpi = window::dpi_of_window(hwnd);
                    let _ = sw.surface.resize(w, h, dpi);
                    sw.relayout();
                    self.settings_paint(hwnd);
                }
                self.refresh_window(hwnd);
            }
            WM_DPICHANGED => {
                let r = unsafe { &*(lp.0 as *const windows::Win32::Foundation::RECT) };
                unsafe {
                    let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                }
                let (w, h) = window::client_size(hwnd);
                let sw = self.sw(hwnd)?;
                let _ = sw.surface.resize(w, h, window::dpi_of_window(hwnd));
                sw.relayout();
                shell::invalidate(hwnd);
            }
            WM_GETMINMAXINFO => {
                let mmi = unsafe { &mut *(lp.0 as *mut MINMAXINFO) };
                // Tiled, the tile decides; still not so small it can't be read.
                let (mw, mh) = if self.tile_sizes(hwnd) { (200.0, 160.0) } else { (640.0, 460.0) };
                mmi.ptMinTrackSize = POINT { x: (mw * scale) as i32, y: (mh * scale) as i32 };
            }
            WM_ACTIVATE => {
                let active = loword(wp) != WA_INACTIVE;
                if let Some(sw) = self.sw(hwnd) {
                    sw.focused = active;
                }
                if active {
                    self.on_foreground(hwnd);
                }
                shell::invalidate(hwnd);
                return None;
            }
            WM_SETFOCUS | WM_KILLFOCUS => {
                let on = msg == WM_SETFOCUS;
                let sw = self.sw(hwnd)?;
                sw.focused = on;
                sw.caret_on = true;
                unsafe {
                    if on && sw.focus != Focus::Page {
                        SetTimer(Some(hwnd), TIMER_CARET, GetCaretBlinkTime().max(200), None);
                    } else if !on {
                        let _ = KillTimer(Some(hwnd), TIMER_CARET);
                    }
                }
                shell::invalidate(hwnd);
            }
            WM_TIMER if wp.0 == TIMER_CARET => {
                let sw = self.sw(hwnd)?;
                sw.caret_on = !sw.caret_on;
                shell::invalidate(hwnd);
            }
            WM_MOUSEMOVE => self.settings_mouse_move(hwnd, pt),
            WM_MOUSELEAVE => {
                let sw = self.sw(hwnd)?;
                sw.hover = Hit::None;
                shell::invalidate(hwnd);
            }
            WM_SETCURSOR => {
                if loword(WPARAM(lp.0 as usize)) != HTCLIENT {
                    return None;
                }
                let sw = self.settings.iter().find(|s| s.hwnd == hwnd)?;
                let ibeam = sw.hover == Hit::Search
                    || matches!(sw.hover, Hit::Control(i) if matches!(sw.layout.rows.get(i).map(|r| r.setting.control), Some(Control::Text { .. })));
                let hand = matches!(sw.hover, Hit::Link(_) | Hit::Tile(_) | Hit::Update | Hit::Seed(_));
                let cursor = if ibeam {
                    IDC_IBEAM
                } else if hand {
                    IDC_HAND
                } else {
                    IDC_ARROW
                };
                unsafe {
                    if let Ok(c) = LoadCursorW(None, cursor) {
                        SetCursor(Some(c));
                    }
                }
                return Some(LRESULT(1));
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => self.settings_left_down(hwnd, pt),
            WM_LBUTTONUP => self.settings_left_up(hwnd, pt),
            WM_MOUSEWHEEL => {
                let delta = (wp.0 >> 16) as u16 as i16 as f32 / 120.0;
                let sw = self.sw(hwnd)?;
                sw.scroll -= delta * 64.0;
                sw.clamp_scroll();
                shell::invalidate(hwnd);
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                if !self.settings_key(hwnd, VIRTUAL_KEY(wp.0 as u16)) {
                    return None;
                }
            }
            WM_CHAR => self.settings_char(hwnd, wp.0 as u16),
            WM_XBUTTONUP => {
                self.settings_back(hwnd);
                return Some(LRESULT(1));
            }
            WM_CLOSE => {
                window::hide_at_once(hwnd);
                self.settings_closed(hwnd);
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                self.refresh_window(hwnd);
            }
            WM_DESTROY => self.settings_closed(hwnd),
            _ => return None,
        }
        Some(LRESULT(0))
    }

    // ---- UI Automation ----

    pub fn settings_a11y(&mut self, hwnd: HWND) -> Option<wex_core::a11y::Tree> {
        use wex_core::a11y::{id, Node, Role, Tree};
        let sw = self.settings.iter().find(|s| s.hwnd == hwnd)?;
        let s = sw.scale();
        let (ox, oy) = super::fm::client_to_screen(hwnd, s, Point::new(0.0, 0.0));
        let origin = PxRect::new(ox, oy, ox, oy);
        let px = |r: Rect| super::a11y::to_px(origin, s, r);
        let f = &sw.frame;
        let table = model::table(&self.cfg_raw);
        let mut tree = Tree::new(Role::Window, tr_fmt("{page} - Settings", &[("page", &sw.title())]), wex_win::window::window_rect(hwnd));
        tree.add(
            0,
            Node::button(id(sax::ACCOUNT, 0), tr_fmt("Account: {name}", &[("name", &super::startmenu::user_name())]), px(f.account)),
        );
        tree.add(
            0,
            Node::new(id(sax::SEARCH, 0), Role::Edit, tr("Find a setting"), px(f.search))
                .with_text(sw.search.edit.text(), true, sw.search.sel_chars())
                .with_focus(sw.focus == Focus::Search)
                .with_shortcut("Ctrl+F"),
        );
        let nav = tree.add(
            0,
            Node::new(
                id(sax::SECTION, 0),
                Role::List,
                tr("Pages"),
                px(f.nav.iter().copied().reduce(|a, b| a.union(b)).unwrap_or_default()),
            ),
        );
        for (i, (p, r)) in PAGES.iter().zip(&f.nav).enumerate() {
            tree.add(
                nav,
                Node::item(id(sax::NAV, i), Role::ListItem, tr(p.title), px(*r)).with_selected(p.id == sw.page && !sw.searching()),
            );
        }
        if !sw.history.is_empty() || sw.searching() {
            tree.add(0, Node::button(id(sax::BACK, 0), tr("Back"), px(f.back)).with_shortcut("Alt+Left"));
        }
        for (k, name) in [tr("Minimize"), tr("Maximize"), tr("Close")].into_iter().enumerate() {
            tree.add(0, Node::button(id(sax::CAPTION, k), name, px(f.caption[k])));
        }
        let content = tree.add(0, Node::new(id(sax::SECTION, 1), Role::Pane, sw.title(), px(f.content)));
        let clip = f.content;
        let visible = |r: Rect| r.bottom() > clip.y && r.y < clip.bottom();
        let home = !sw.searching() && sw.page == PageId::Home;
        if home {
            let mode = model::value(&table, &model::MODE).map(|v| v.as_str().to_owned()).unwrap_or_default();
            for (k, (v, name)) in [("light", tr("Light")), ("dark", tr("Dark")), ("auto", tr("Auto"))].into_iter().enumerate() {
                tree.add(
                    content,
                    Node::item(id(sax::MODE, k), Role::ToggleButton, tr_fmt("{name} mode", &[("name", &name)]), px(f.mode[k]))
                        .with_toggle(mode == v),
                );
            }
            let h = &sw.home;
            let i = &sw.info;
            if h.welcome.h > 0.0 {
                let keys = model::WELCOME_KEYS.iter().map(|(k, what)| format!("{k}: {}", tr(what))).collect::<Vec<_>>().join(", ");
                let card = tree.add(
                    content,
                    Node::new(id(sax::GROUP, 2), Role::Group, tr("Welcome to wexplorer"), px(sw.place(h.welcome))).with_help(keys),
                );
                for (k, (name, r)) in
                    [tr("Got it"), tr("Switch to Windows Explorer")].iter().zip(model::welcome_buttons(h.welcome)).enumerate()
                {
                    tree.add(card, Node::button(id(sax::WELCOME, k), *name, px(sw.place(r))));
                }
            }
            let dev = tree.add(
                content,
                Node::new(
                    id(sax::GROUP, 0),
                    Role::Group,
                    tr_fmt("This device: {name}", &[("name", if i.model.is_empty() { &i.computer } else { &i.model })]),
                    px(sw.place(h.device)),
                )
                .with_help(i.windows.clone()),
            );
            for (k, (name, r)) in [tr("Rename"), tr("System information")].iter().zip(device_buttons(h.device)).enumerate() {
                tree.add(dev, Node::button(id(sax::DEVICE, k), *name, px(sw.place(r))));
            }
            tree.add(content, Node::button(id(sax::UPDATE, 0), tr("Windows Update: check for updates"), px(sw.place(h.update))));
            for (k, name) in [tr("Display"), tr("Sound"), tr("Battery"), tr("Storage")].into_iter().enumerate() {
                let (v, d) = &i.tiles[k];
                tree.add(content, Node::button(id(sax::TILE, k), format!("{name}: {v}"), px(sw.place(h.tiles[k]))).with_help(d.clone()));
            }
            let seeds = tree.add(content, Node::new(id(sax::GROUP, 1), Role::Group, tr("Dynamic colour"), px(sw.place(h.color))));
            let chosen = self.current_seed();
            for (k, r) in seed_rects(h.color).iter().enumerate() {
                let name = if k == 0 { tr("From your wallpaper") } else { tr(model::SEEDS[k - 1].0) };
                tree.add(seeds, Node::item(id(sax::SEED, k), Role::ToggleButton, name, px(sw.place(*r))).with_toggle(chosen == Some(k)));
            }
            let (on, net) = self.wifi_state();
            let wifi = Node::item(id(sax::WIFI, 0), Role::ToggleButton, "Wi-Fi", px(sw.place(wifi_switch(h.wifi))))
                .with_toggle(on == Some(true))
                .disabled(on.is_none());
            tree.add(content, if net.is_empty() { wifi } else { wifi.with_help(net) });
        }
        if sw.themes_card.h > 0.0 {
            let card = tree.add(content, Node::new(id(sax::THEMES, 0), Role::Group, tr("Themes"), px(sw.place(sw.themes_card))));
            for (k, r) in theme_buttons(sw.themes_card).into_iter().enumerate() {
                tree.add(card, Node::button(id(sax::THEME_BUTTON, k), tr(THEME_BUTTONS[k]), px(sw.place(r))));
            }
            for (k, (t, r)) in sw.themes.iter().zip(theme_tiles(sw.themes_card, sw.themes.len()).into_iter().skip(1)).enumerate() {
                let node =
                    Node::item(id(sax::THEME, k), Role::ToggleButton, t.entry.file.name.clone(), px(sw.place(r))).with_toggle(t.in_use);
                tree.add(card, if t.entry.file.description.is_empty() { node } else { node.with_help(t.entry.file.description.clone()) });
            }
            if !sw.theme_note.is_empty() {
                tree.add(
                    card,
                    Node::new(id(sax::THEMES, 1), Role::Text, sw.theme_note.clone(), px(sw.place(theme_note_rect(sw.themes_card)))),
                );
            }
        }
        let mut cards: Vec<u32> = Vec::new();
        for (gi, (g, gl)) in sw.groups.iter().zip(&sw.layout.groups).enumerate() {
            cards.push(tree.add(content, Node::new(id(sax::GROUP, 10 + gi), Role::Group, g.title.clone(), px(sw.place(gl.rect)))));
        }
        for (i, row) in sw.layout.rows.iter().enumerate() {
            let st = row.setting;
            let parent = cards.get(row.group).copied().unwrap_or(content);
            let v = model::value(&table, st);
            let r = sw.place(row.control);
            if !visible(sw.place(row.rect)) {
                // Still listed, so search by name works for screen readers.
            }
            match st.control {
                Control::Toggle => {
                    tree.add(
                        parent,
                        Node::item(id(sax::ROW, i), Role::ToggleButton, tr(st.title), px(r))
                            .with_toggle(v.is_some_and(|v| v.as_bool()))
                            .with_help(tr(st.help)),
                    );
                }
                Control::Slider { min, max, step, .. } => {
                    let now = match sw.drag {
                        Some((d, x)) if d == i => x,
                        _ => v.map(|v| v.as_f64()).unwrap_or(0.0),
                    };
                    tree.add(
                        parent,
                        Node::item(id(sax::ROW, i), Role::Slider, tr(st.title), px(r))
                            .with_range(now, min as f64, max as f64, step as f64)
                            .with_help(tr(st.help)),
                    );
                }
                Control::Text { .. } => {
                    let text = if sw.focus == Focus::Field(i) {
                        sw.field.edit.text().to_owned()
                    } else {
                        v.map(|v| v.as_str().to_owned()).unwrap_or_default()
                    };
                    tree.add(
                        parent,
                        Node::new(id(sax::ROW, i), Role::Edit, tr(st.title), px(r))
                            .with_value(text, true)
                            .with_focus(sw.focus == Focus::Field(i))
                            .with_help(tr(st.help)),
                    );
                }
                Control::Choice(opts) | Control::Color(opts) => {
                    let cur = v.map(|v| v.as_str().to_owned()).unwrap_or_default();
                    let chosen = |k: usize, o: &(&str, &str)| match st.control {
                        Control::Color(_) => model::swatch_index(opts, &cur) == k,
                        _ => cur == o.0,
                    };
                    let g = tree.add(parent, Node::new(id(sax::ROW, i), Role::Group, tr(st.title), px(r)).with_help(tr(st.help)));
                    for (k, (o, c)) in opts.iter().zip(&row.chips).enumerate() {
                        tree.add(
                            g,
                            Node::item(id(sax::CHIP, i * 16 + k), Role::ToggleButton, model::option_label(st, o), px(sw.place(*c)))
                                .with_toggle(chosen(k, o)),
                        );
                    }
                }
            }
            if sw.explicit.has(&st.path()) {
                tree.add(
                    parent,
                    Node::button(id(sax::RESET, i), tr_fmt("Reset {name}", &[("name", &tr(st.title))]), px(sw.place(row.reset)))
                        .with_help(tr("Back to the default")),
                );
            }
        }
        for (k, (&li, r)) in sw.links.iter().zip(&sw.link_rects).enumerate() {
            if let Some(l) = model::LINKS.get(li) {
                tree.add(
                    content,
                    Node::button(id(sax::LINK, k), tr_fmt("{name} (Windows settings)", &[("name", &tr(l.title))]), px(sw.place(*r)))
                        .with_help(tr(l.help)),
                );
            }
        }
        if sw.edit_config.h > 0.0 {
            tree.add(content, Node::button(id(sax::EDIT_CONFIG, 0), tr("Edit config.toml"), px(sw.place(sw.edit_config))));
        }
        if sw.crash_card.h > 0.0 {
            let card = tree.add(content, Node::new(id(sax::CRASHES, 0), Role::Group, tr("Crash reports"), px(sw.place(sw.crash_card))));
            let summary = crash_summary(&sw.crashes);
            tree.add(card, Node::new(id(sax::CRASH_ROW, 0), Role::Text, summary, px(sw.place(sw.crash_card))));
            for (k, (_, r)) in sw.crashes.iter().take(CRASH_ROWS).enumerate() {
                let at = crash_row(sw.crash_card, k);
                let text = format!("{}, {}", r.title(), wex_core::crash::ago(r.when, now_secs()));
                tree.add(card, Node::new(id(sax::CRASH_ROW, k + 1), Role::Text, text, px(sw.place(at))));
            }
            for (k, r) in crash_buttons(sw.crash_card, sw.crashes.len()).into_iter().enumerate() {
                tree.add(card, Node::button(id(sax::CRASH, k), tr(CRASH_BUTTONS[k]), px(sw.place(r))));
            }
        }
        if sw.compat_card.h > 0.0 {
            let card =
                tree.add(content, Node::new(id(sax::COMPAT, 0), Role::Group, tr("Windows compatibility"), px(sw.place(sw.compat_card))));
            let (_, summary) = compat_summary(&sw.compat);
            tree.add(card, Node::new(id(sax::COMPAT_ROW, 0), Role::Text, summary, px(sw.place(sw.compat_card))));
            for (k, (g, s)) in sw.compat.iter().enumerate() {
                let mut text = format!("{}: {}", g.title(), s.label());
                if !s.detail().is_empty() {
                    text += &format!(". {}", s.detail());
                }
                if s.is_hidden() {
                    text += &format!(". {}", g.fallback());
                }
                tree.add(card, Node::new(id(sax::COMPAT_ROW, k + 1), Role::Text, text, px(sw.place(compat_row(sw.compat_card, k)))));
            }
        }
        if sw.edges_card.h > 0.0 {
            let card = tree.add(content, Node::new(id(sax::EDGES, 0), Role::Group, tr("Monitors"), px(sw.place(sw.edges_card))));
            for (i, m) in sw.monitors.iter().enumerate() {
                let row = edge_row(sw.edges_card, &sw.monitors, i);
                if m.primary {
                    tree.add(
                        card,
                        Node::new(
                            id(sax::EDGE_ROW, i),
                            Role::Text,
                            tr_fmt("{name}: follows Position", &[("name", &m.label)]),
                            px(sw.place(row)),
                        ),
                    );
                    continue;
                }
                let g = tree.add(card, Node::new(id(sax::EDGE_ROW, i), Role::Group, m.label.clone(), px(sw.place(row))));
                let on = chip_states(&self.cfg.taskbar, &m.key);
                for (k, r) in edge_chips(sw.edges_card, &sw.monitors, i).into_iter().enumerate() {
                    tree.add(
                        g,
                        Node::item(id(sax::EDGE_CHIP, i * 16 + k), Role::ToggleButton, chip_name(k), px(sw.place(r))).with_toggle(on[k]),
                    );
                }
            }
        }
        Some(tree)
    }

    pub fn settings_a11y_act(&mut self, hwnd: HWND, id: u32, action: wex_core::a11y::Action) {
        use wex_core::a11y::{split_id, Action};
        let (cat, i) = split_id(id);
        let hit = match cat {
            sax::ACCOUNT => Hit::Account,
            sax::SEARCH => {
                if let Action::SelectText(a, b) = action {
                    if let Some(sw) = self.sw(hwnd) {
                        sw.search.select_chars(a, b);
                    }
                    shell::invalidate(hwnd);
                    return;
                }
                if let Action::SetValue(text) = &action {
                    let anim = self.animations;
                    if let Some(sw) = self.sw(hwnd) {
                        sw.search.edit.set_text(text);
                        sw.scroll = 0.0;
                        sw.entered = anim.then(mat::now);
                        sw.relayout();
                    }
                    shell::invalidate(hwnd);
                    return;
                }
                Hit::Search
            }
            sax::NAV => Hit::Nav(i),
            sax::BACK => Hit::Back,
            sax::CAPTION => Hit::Caption(i),
            sax::MODE => Hit::Mode(i),
            sax::DEVICE => Hit::Device(i),
            sax::WELCOME => Hit::Welcome(i),
            sax::UPDATE => Hit::Update,
            sax::TILE => Hit::Tile(i),
            sax::SEED => Hit::Seed(i),
            sax::WIFI => Hit::Wifi,
            sax::ROW => {
                let Some(row) = self.sw(hwnd).and_then(|sw| sw.layout.rows.get(i)).map(|r| r.setting) else { return };
                match (&action, row.control) {
                    (Action::SetRange(v), Control::Slider { .. }) => {
                        self.set_setting(row, Value::Num(model::snap(row.control, *v)));
                        return;
                    }
                    (Action::SetValue(t), Control::Text { .. }) => {
                        self.set_setting(row, Value::Str(t.trim().to_owned()));
                        return;
                    }
                    _ => Hit::Control(i),
                }
            }
            sax::CHIP => Hit::Chip(i / 16, i % 16),
            sax::RESET => Hit::Reset(i),
            sax::THEME => Hit::Theme(i),
            sax::THEME_BUTTON => Hit::ThemeButton(i),
            sax::LINK => Hit::Link(i),
            sax::EDIT_CONFIG => Hit::EditConfig,
            sax::CRASH => Hit::Crash(i),
            sax::EDGE_CHIP => Hit::EdgeChip(i / 16, i % 16),
            _ => return,
        };
        if matches!(action, Action::Invoke | Action::Toggle | Action::Select) || hit == Hit::Search {
            self.settings_activate(hwnd, hit);
        }
    }
}

/// UI Automation id categories.
mod sax {
    pub const ACCOUNT: u32 = 1;
    pub const SEARCH: u32 = 2;
    pub const NAV: u32 = 3;
    pub const BACK: u32 = 4;
    pub const CAPTION: u32 = 5;
    pub const MODE: u32 = 6;
    pub const DEVICE: u32 = 7;
    pub const UPDATE: u32 = 8;
    pub const TILE: u32 = 9;
    pub const SEED: u32 = 10;
    pub const WIFI: u32 = 11;
    pub const ROW: u32 = 12;
    pub const CHIP: u32 = 13;
    pub const LINK: u32 = 14;
    pub const GROUP: u32 = 15;
    pub const SECTION: u32 = 16;
    pub const EDIT_CONFIG: u32 = 17;
    pub const CRASHES: u32 = 18;
    pub const CRASH_ROW: u32 = 19;
    pub const CRASH: u32 = 20;
    pub const EDGES: u32 = 21;
    pub const EDGE_ROW: u32 = 22;
    pub const EDGE_CHIP: u32 = 23;
    pub const COMPAT: u32 = 24;
    pub const COMPAT_ROW: u32 = 25;
    pub const WELCOME: u32 = 26;
    pub const RESET: u32 = 27;
    pub const THEMES: u32 = 28;
    pub const THEME: u32 = 29;
    pub const THEME_BUTTON: u32 = 30;
}

/// The marker that this account has seen the welcome card.
fn welcome_marker() -> std::path::PathBuf {
    paths::state_dir().join("welcomed")
}

/// Whether this account still gets the welcome card.
pub fn welcome_due() -> bool {
    !welcome_marker().exists()
}

/// The welcome card is dismissed for good (for this account).
fn welcome_done() {
    let m = welcome_marker();
    if let Some(dir) = m.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Err(e) = std::fs::write(&m, b"") {
        log::warn(&format!("welcome marker: {e}"));
    }
}

/// A monitor on the Taskbar page's edges card.
#[derive(Debug, Clone, PartialEq)]
pub struct MonitorRow {
    /// Its key in `[taskbar.edges]` ("DISPLAY2").
    pub key: String,
    /// "Display 2 · 2560 × 1440".
    pub label: String,
    pub primary: bool,
}

/// The monitors, the main one first.
pub fn monitor_rows() -> Vec<MonitorRow> {
    let mut rows: Vec<MonitorRow> = wex_win::window::all_monitors()
        .into_iter()
        .map(|m| {
            let key = wex_core::config::display_key(&wex_win::window::monitor_device(m.handle));
            let n = key.trim_start_matches("DISPLAY");
            let name = if n.is_empty() || n == key { key.clone() } else { tr_fmt("Display {n}", &[("n", &n)]) };
            let name = if m.primary { tr_fmt("{name} (main)", &[("name", &name)]) } else { name };
            MonitorRow { label: format!("{name} \u{00B7} {} \u{00D7} {}", m.bounds.width(), m.bounds.height()), key, primary: m.primary }
        })
        .collect();
    rows.sort_by_key(|r| (!r.primary, r.key.clone()));
    rows
}

/// A monitor row's chips: its edge (same as the main position, then each
/// edge), its style (same, then each style), then three toggles.
pub const MON_CHIPS: [&str; 15] = [
    tx("Same"),
    tx("Bottom"),
    tx("Top"),
    tx("Left"),
    tx("Right"),
    tx("Same"),
    tx("Islands"),
    tx("Bar"),
    tx("Dock"),
    tx("Lens"),
    tx("Shelf"),
    tx("Rail"),
    tx("Taskbar"),
    tx("Clock"),
    tx("Search"),
];
/// Where the style chips start in [`MON_CHIPS`].
pub const STYLE_CHIP: usize = 5;
/// Where the toggles start in [`MON_CHIPS`]: show, clock, search button.
pub const TOGGLE_CHIP: usize = 12;

/// A chip's spoken name ("Edge: Left", "Style: Dock", "Clock").
pub fn chip_name(k: usize) -> String {
    match k {
        k if k < STYLE_CHIP => tr_fmt("Edge: {name}", &[("name", &tr(MON_CHIPS[k]))]),
        k if k < TOGGLE_CHIP => tr_fmt("Style: {name}", &[("name", &tr(MON_CHIPS[k]))]),
        k => MON_CHIPS.get(k).map(|c| tr(c)).unwrap_or("").to_owned(),
    }
}

/// The main monitor's row's height, and another monitor's (three lines).
const MAIN_ROW_H: f32 = 56.0;
const MON_ROW_H: f32 = 140.0;

fn row_h(m: &MonitorRow) -> f32 {
    if m.primary {
        MAIN_ROW_H
    } else {
        MON_ROW_H
    }
}

/// The monitors card's height.
pub fn edges_card_h(rows: &[MonitorRow]) -> f32 {
    64.0 + rows.iter().map(row_h).sum::<f32>().max(MAIN_ROW_H) + 12.0
}

/// A monitor's row on the card (content coordinates).
pub fn edge_row(card: Rect, rows: &[MonitorRow], i: usize) -> Rect {
    let y: f32 = rows.iter().take(i).map(row_h).sum();
    let h = rows.get(i).map_or(MAIN_ROW_H, row_h);
    Rect::new(card.x + 22.0, card.y + 64.0 + y, card.w - 44.0, h)
}

/// A row's chips in [`MON_CHIPS`] order (content coordinates): the toggles
/// on the name's line, the edges and the styles on a line each, right-aligned.
pub fn edge_chips(card: Rect, rows: &[MonitorRow], i: usize) -> Vec<Rect> {
    let row = edge_row(card, rows, i);
    let (gap, h, line) = (6.0, 34.0, 44.0);
    let line_of = |n: usize, w: f32, y: f32| -> Vec<Rect> {
        let total = n as f32 * (w + gap) - gap;
        let x0 = (row.right() - total).max(row.x + 64.0);
        (0..n).map(|k| Rect::new(x0 + k as f32 * (w + gap), y + (line - h) / 2.0, w, h)).collect()
    };
    let mut out = line_of(STYLE_CHIP, 72.0, row.y + line);
    out.extend(line_of(TOGGLE_CHIP - STYLE_CHIP, 72.0, row.y + 2.0 * line));
    out.extend(line_of(MON_CHIPS.len() - TOGGLE_CHIP, 80.0, row.y + 4.0));
    out
}

/// Which of a monitor's chips are on: the chosen edge and style ("Same"
/// when it has none of its own), and the toggles as its taskbar is.
pub fn chip_states(tc: &wex_core::config::TaskbarConfig, key: &str) -> [bool; 15] {
    use wex_core::config::{Edge, TaskbarStyle};
    let own = tc.monitors.get(key).cloned().unwrap_or_default();
    let edge = own
        .position
        .as_deref()
        .and_then(Edge::parse)
        .or_else(|| tc.edges.get(key).and_then(|e| Edge::parse(e)))
        .and_then(|e| Edge::ALL.iter().position(|x| *x == e))
        .map_or(0, |k| k + 1);
    let style = own
        .style
        .as_deref()
        .and_then(TaskbarStyle::parse)
        .and_then(|e| TaskbarStyle::ALL.iter().position(|x| *x == e))
        .map_or(0, |k| k + 1);
    let look = tc.look_for(Some(key));
    let mut on = [false; 15];
    on[edge] = true;
    on[STYLE_CHIP + style] = true;
    on[TOGGLE_CHIP] = look.show;
    on[TOGGLE_CHIP + 1] = look.clock;
    on[TOGGLE_CHIP + 2] = look.search_button;
    on
}

impl Shell {
    /// Put the taskbar of the monitor `key` on chip `k`'s edge (0: the main position).
    pub fn set_monitor_edge(&mut self, key: &str, k: usize) -> bool {
        self.set_monitor_chip(key, k.min(STYLE_CHIP - 1))
    }

    /// Do what chip `k` of the monitor `key`'s row says: put its taskbar on
    /// an edge, give it a style, or flip one of its toggles.
    pub fn set_monitor_chip(&mut self, key: &str, k: usize) -> bool {
        use wex_core::config::{Edge, TaskbarStyle};
        let section = format!("taskbar.monitors.{key}");
        let (field, value) = match k {
            k if k < STYLE_CHIP => {
                let v = k.checked_sub(1).and_then(|i| Edge::ALL.get(i)).map_or("same", |e| e.slug());
                ("position", format!("\"{v}\""))
            }
            k if k < TOGGLE_CHIP => {
                let v = (k - STYLE_CHIP).checked_sub(1).and_then(|i| TaskbarStyle::ALL.get(i)).map_or("same", |e| e.slug());
                ("style", format!("\"{v}\""))
            }
            k if k < MON_CHIPS.len() => {
                let on = chip_states(&self.cfg.taskbar, key)[k];
                (["show", "clock", "search_button"][k - TOGGLE_CHIP], (!on).to_string())
            }
            _ => return false,
        };
        let what = format!("[{section}] {field} = {value}");
        let edges_too = k < STYLE_CHIP && self.cfg.taskbar.edges.contains_key(key);
        self.edit_config_text(
            |t| {
                // An older [taskbar.edges] entry would hide "same": drop it.
                let t = if edges_too { wex_core::config::unset_value(t, "taskbar.edges", key) } else { t.to_owned() };
                wex_core::config::set_value(&t, &section, field, &value)
            },
            &what,
        )
    }
}

/// The crash card's buttons' labels.
pub const CRASH_BUTTONS: [&str; 3] = [tx("Open folder"), tx("Copy details"), tx("Clear")];

/// A report's row on the crash card (content coordinates).
pub fn crash_row(card: Rect, k: usize) -> Rect {
    Rect::new(card.x + 22.0, card.y + 72.0 + k as f32 * 44.0, card.w - 44.0, 44.0)
}

/// "No crashes so far", or how many and when the last was.
pub fn crash_summary(crashes: &[(std::path::PathBuf, wex_core::crash::Report)]) -> String {
    match crashes.first() {
        None => tr("No crashes so far").into(),
        Some((_, r)) => {
            let text = if crashes.len() == 1 {
                tr("1 report, the last {ago}. Each holds a dump for debugging.")
            } else {
                tr("{n} reports, the last {ago}. Each holds a dump for debugging.")
            };
            wex_core::i18n::fill(text, &[("n", &crashes.len()), ("ago", &wex_core::crash::ago(r.when, now_secs()))])
        }
    }
}

/// Now, in seconds since 1970 (as reports keep the time).
pub fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

impl Shell {
    /// A crash card button.
    fn settings_crash(&mut self, hwnd: HWND, k: usize) {
        let dir = wex_win::crash::crash_dir();
        match k {
            0 => {
                let _ = std::fs::create_dir_all(&dir);
                self.launch_simple(&dir.display().to_string(), "", Origin::Menu);
            }
            1 => {
                let Some(text) = self.sw(hwnd).and_then(|sw| sw.crashes.first().map(|(_, r)| r.details())) else { return };
                if wex_win::clipboard::set_text(hwnd, &text) {
                    log::info("settings: copied the last crash report");
                }
            }
            _ => {
                wex_win::crash::clear(&dir);
                log::info("settings: cleared the crash reports");
                if let Some(sw) = self.sw(hwnd) {
                    sw.relayout();
                }
            }
        }
    }
}

/// Touch: drag the page to scroll it.
impl Shell {
    /// A finger at `at` is on a slider: leave it to the mouse a touch becomes.
    pub(super) fn settings_touch_drags(&self, hwnd: HWND, at: Point) -> bool {
        let Some(sw) = self.settings.iter().find(|s| s.hwnd == hwnd) else { return false };
        match self.settings_hit(sw, at) {
            Hit::Control(i) => matches!(sw.layout.rows.get(i).map(|r| r.setting.control), Some(Control::Slider { .. })),
            _ => false,
        }
    }

    /// A finger at `at` is on a text box (search, or a text setting).
    pub(super) fn settings_touch_text(&self, hwnd: HWND, at: Point) -> bool {
        let Some(sw) = self.settings.iter().find(|s| s.hwnd == hwnd) else { return false };
        match self.settings_hit(sw, at) {
            Hit::Search => true,
            Hit::Control(i) => matches!(sw.layout.rows.get(i).map(|r| r.setting.control), Some(Control::Text { .. })),
            _ => false,
        }
    }

    /// Scroll the page by a finger's `dy` (DIPs). False if nothing moved.
    pub(super) fn settings_touch_scroll(&mut self, hwnd: HWND, at: Point, dy: f32) -> bool {
        let Some(sw) = self.sw(hwnd) else { return false };
        if !sw.frame.content.contains(at) {
            return false;
        }
        let before = sw.scroll;
        sw.scroll -= dy;
        sw.clamp_scroll();
        let moved = sw.scroll != before;
        if moved {
            sw.hover = Hit::None;
            shell::invalidate(hwnd);
        }
        moved
    }
}
