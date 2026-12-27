//! Tiling (M30): windows arranged for you, driven by i3's keys.
//!
//! Pure layout logic: no Win32, so every rule is tested here. The shell
//! feeds it windows and areas in pixels and applies what [`Space::arrange`]
//! returns. Four layouts share one interface ([`Layout`]):
//!
//! - [`tree`]: i3's own tree of splits you make by hand, with tabbed and
//!   stacked containers;
//! - [`columns`]: scrolling columns on a strip wider than the screen;
//! - [`master`]: one main window and a stack;
//! - [`spiral`]: each window splits the last in half, in a spiral or
//!   dwindling.
//!
//! A [`Space`] is one monitor of one virtual desktop (i3's workspaces are
//! virtual desktops): a layout plus the windows that float above it.

pub mod columns;
pub mod keys;
pub mod master;
pub mod spiral;
pub mod tree;

use serde::{Deserialize, Serialize};

use crate::geom::Rect;

pub use keys::TileCmd;

/// A window, as the shell names it (its HWND).
pub type WinId = u64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Dir {
    Left,
    Down,
    Up,
    Right,
}

impl Dir {
    pub const ALL: [Dir; 4] = [Dir::Left, Dir::Down, Dir::Up, Dir::Right];

    pub fn horizontal(self) -> bool {
        matches!(self, Dir::Left | Dir::Right)
    }

    /// Right or down: towards the end of a row or column.
    pub fn forward(self) -> bool {
        matches!(self, Dir::Right | Dir::Down)
    }

    pub fn opposite(self) -> Dir {
        match self {
            Dir::Left => Dir::Right,
            Dir::Right => Dir::Left,
            Dir::Up => Dir::Down,
            Dir::Down => Dir::Up,
        }
    }
}

/// Sizes the layouts need, in the same pixels as the areas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Metrics {
    /// Between two windows.
    pub inner: f32,
    /// Between the windows and the area's edge.
    pub outer: f32,
    /// One tab's height in a tabbed or stacked title bar.
    pub tab_h: f32,
}

impl Metrics {
    pub const NONE: Metrics = Metrics { inner: 0.0, outer: 0.0, tab_h: 0.0 };
}

/// Where one window goes. A window that isn't `shown` sits behind the one
/// that is, at the same place (a background tab, a column scrolled out of
/// view): never moved off the monitor, where it would land on the next one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    pub win: WinId,
    pub rect: Rect,
    pub shown: bool,
}

/// One tab in a title bar.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tab {
    /// The window whose title and icon the tab shows (for a container,
    /// its focused window).
    pub win: WinId,
    pub rect: Rect,
    /// This tab's content is the one shown.
    pub focused: bool,
}

/// The title bar of a tabbed or stacked container, which the shell draws.
#[derive(Debug, Clone, PartialEq)]
pub struct Deco {
    pub rect: Rect,
    pub tabs: Vec<Tab>,
    pub stacked: bool,
    /// The focused window is in this container.
    pub active: bool,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Arranged {
    pub places: Vec<Placement>,
    pub decos: Vec<Deco>,
}

impl Arranged {
    pub fn rect_of(&self, w: WinId) -> Option<Rect> {
        self.places.iter().find(|p| p.win == w).map(|p| p.rect)
    }

    fn shown_rects(&self) -> Vec<(WinId, Rect)> {
        self.places.iter().filter(|p| p.shown).map(|p| (p.win, p.rect)).collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum LayoutKind {
    /// i3's tree: splits made by hand, tabbed and stacked containers.
    #[default]
    Tree,
    Columns,
    Master,
    Spiral,
}

impl LayoutKind {
    pub const ALL: [LayoutKind; 4] = [LayoutKind::Tree, LayoutKind::Columns, LayoutKind::Master, LayoutKind::Spiral];

    pub fn next(self) -> LayoutKind {
        let i = Self::ALL.iter().position(|k| *k == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }

    pub fn label(self) -> &'static str {
        match self {
            LayoutKind::Tree => crate::i18n::tr("Manual splits"),
            LayoutKind::Columns => crate::i18n::tr("Scrolling columns"),
            LayoutKind::Master => crate::i18n::tr("Main and stack"),
            LayoutKind::Spiral => crate::i18n::tr("Spiral"),
        }
    }
}

/// A window's place in the strip, as a share of `total` with `gap` between
/// shares: the start and length of each.
pub(crate) fn split_line(start: f32, total: f32, gap: f32, weights: &[f32]) -> Vec<(f32, f32)> {
    let n = weights.len();
    if n == 0 {
        return Vec::new();
    }
    let avail = (total - gap * (n as f32 - 1.0)).max(0.0);
    let sum: f32 = weights.iter().map(|w| w.max(0.0)).sum::<f32>().max(f32::EPSILON);
    let mut out = Vec::with_capacity(n);
    let mut at = start;
    for (i, w) in weights.iter().enumerate() {
        let len = if i + 1 == n { (start + total - at).max(0.0) } else { avail * w.max(0.0) / sum };
        out.push((at, len));
        at += len + gap;
    }
    out
}

/// Split `r` into parts along one axis by `weights`.
pub(crate) fn split_rect(r: Rect, horizontal: bool, gap: f32, weights: &[f32]) -> Vec<Rect> {
    if horizontal {
        split_line(r.x, r.w, gap, weights).into_iter().map(|(x, w)| Rect::new(x, r.y, w, r.h)).collect()
    } else {
        split_line(r.y, r.h, gap, weights).into_iter().map(|(y, h)| Rect::new(r.x, y, r.w, h)).collect()
    }
}

/// Grow (or shrink, with a negative `by`) share `i` of `weights`, taking
/// the difference from the others in proportion; no share goes under 5%.
/// Swap `a` and `b` wherever they are in `v`; whether both were there.
pub(crate) fn swap_ids(v: &mut [WinId], a: WinId, b: WinId) -> bool {
    let (Some(i), Some(j)) = (v.iter().position(|w| *w == a), v.iter().position(|w| *w == b)) else { return false };
    v.swap(i, j);
    i != j
}

pub(crate) fn reweigh(weights: &mut [f32], i: usize, by: f32) -> bool {
    let n = weights.len();
    if n < 2 || i >= n {
        return false;
    }
    const MIN: f32 = 0.05;
    let sum: f32 = weights.iter().sum::<f32>().max(f32::EPSILON);
    for w in weights.iter_mut() {
        *w /= sum;
    }
    let max = 1.0 - MIN * (n as f32 - 1.0);
    let new = (weights[i] + by).clamp(MIN, max);
    if (new - weights[i]).abs() < 1e-4 {
        return false;
    }
    let rest_old = 1.0 - weights[i];
    let rest_new = 1.0 - new;
    weights[i] = new;
    for (j, w) in weights.iter_mut().enumerate() {
        if j != i {
            *w = if rest_old > f32::EPSILON { *w * rest_new / rest_old } else { rest_new / (n as f32 - 1.0) };
        }
    }
    // Keep each other share at the floor too.
    for _ in 0..n {
        let low: f32 = weights.iter().enumerate().filter(|(j, w)| *j != i && **w < MIN).map(|(_, w)| MIN - w).sum();
        if low <= 1e-6 {
            break;
        }
        for (j, w) in weights.iter_mut().enumerate() {
            if j != i && *w < MIN {
                *w = MIN;
            }
        }
        weights[i] -= low;
    }
    true
}

/// The window nearest `from` in direction `d` among `rects`: one past
/// `from`'s edge, preferring those that overlap it across the direction,
/// then the closest.
pub fn neighbour(rects: &[(WinId, Rect)], from: Rect, d: Dir) -> Option<WinId> {
    let (fcx, fcy) = (from.x + from.w / 2.0, from.y + from.h / 2.0);
    rects
        .iter()
        .filter(|(_, r)| {
            let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
            match d {
                Dir::Left => cx < from.x,
                Dir::Right => cx > from.right(),
                Dir::Up => cy < from.y,
                Dir::Down => cy > from.bottom(),
            }
        })
        .map(|(w, r)| {
            let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
            let overlap = if d.horizontal() {
                r.bottom().min(from.bottom()) - r.y.max(from.y)
            } else {
                r.right().min(from.right()) - r.x.max(from.x)
            };
            let along = match d {
                Dir::Left => from.x - r.right(),
                Dir::Right => r.x - from.right(),
                Dir::Up => from.y - r.bottom(),
                Dir::Down => r.y - from.bottom(),
            }
            .max(0.0);
            let across = if d.horizontal() { (cy - fcy).abs() } else { (cx - fcx).abs() };
            (*w, overlap <= 0.0, along, across)
        })
        .min_by(|a, b| a.1.cmp(&b.1).then(a.2.total_cmp(&b.2)).then(a.3.total_cmp(&b.3)))
        .map(|c| c.0)
}

/// The window to focus on entering a space from direction `d` (moving
/// right into a monitor lands on its leftmost window).
pub fn entry(rects: &[(WinId, Rect)], d: Dir) -> Option<WinId> {
    rects
        .iter()
        .min_by(|a, b| {
            let key = |r: &Rect| match d {
                Dir::Right => r.x,
                Dir::Left => -r.right(),
                Dir::Down => r.y,
                Dir::Up => -r.bottom(),
            };
            key(&a.1).total_cmp(&key(&b.1))
        })
        .map(|c| c.0)
}

/// The tiled windows of one space, in one of the four layouts.
#[derive(Debug, Clone, PartialEq)]
pub enum Layout {
    Tree(tree::Tree),
    Columns(columns::Columns),
    Master(master::Master),
    Spiral(spiral::Spiral),
}

macro_rules! each {
    ($s:expr, $l:ident => $e:expr) => {
        match $s {
            Layout::Tree($l) => $e,
            Layout::Columns($l) => $e,
            Layout::Master($l) => $e,
            Layout::Spiral($l) => $e,
        }
    };
}

impl Layout {
    /// A layout of `kind` holding `wins` in this order, `focus` focused.
    pub fn build(kind: LayoutKind, cfg: &TilingConfig, wins: &[WinId], focus: Option<WinId>, landscape: bool) -> Layout {
        let mut l = match kind {
            LayoutKind::Tree => Layout::Tree(tree::Tree::new(landscape)),
            LayoutKind::Columns => Layout::Columns(columns::Columns::new(cfg.column_width)),
            LayoutKind::Master => Layout::Master(master::Master::new(cfg.master_ratio, landscape)),
            LayoutKind::Spiral => Layout::Spiral(spiral::Spiral::new(!landscape)),
        };
        for w in wins {
            l.add(*w);
        }
        if let Some(f) = focus {
            l.focus(f);
        }
        l
    }

    pub fn kind(&self) -> LayoutKind {
        match self {
            Layout::Tree(_) => LayoutKind::Tree,
            Layout::Columns(_) => LayoutKind::Columns,
            Layout::Master(_) => LayoutKind::Master,
            Layout::Spiral(_) => LayoutKind::Spiral,
        }
    }

    /// Every window, in reading order.
    pub fn windows(&self) -> Vec<WinId> {
        each!(self, l => l.windows())
    }

    pub fn contains(&self, w: WinId) -> bool {
        self.windows().contains(&w)
    }

    pub fn is_empty(&self) -> bool {
        self.windows().is_empty()
    }

    pub fn focused(&self) -> Option<WinId> {
        each!(self, l => l.focused())
    }

    /// Add `w` next to the focused window, and focus it.
    pub fn add(&mut self, w: WinId) {
        if !self.contains(w) {
            each!(self, l => l.add(w))
        }
    }

    /// Take `w` out; focus goes to a neighbour.
    pub fn remove(&mut self, w: WinId) -> bool {
        each!(self, l => l.remove(w))
    }

    pub fn focus(&mut self, w: WinId) -> bool {
        each!(self, l => l.focus(w))
    }

    /// Focus the next window in `d`; `None` at the edge (the shell then
    /// tries the next monitor).
    pub fn focus_dir(&mut self, d: Dir, area: Rect, m: &Metrics) -> Option<WinId> {
        each!(self, l => l.focus_dir(d, area, m))
    }

    /// Move the focused window (or container) in `d`; false at the edge.
    pub fn move_dir(&mut self, d: Dir, area: Rect, m: &Metrics) -> bool {
        each!(self, l => l.move_dir(d, area, m))
    }

    /// i3's resize: `Right` grows the width, `Left` shrinks it, `Down`
    /// grows the height, `Up` shrinks it, by `step` (a share of the area).
    pub fn resize(&mut self, d: Dir, step: f32, area: Rect, m: &Metrics) -> bool {
        each!(self, l => l.resize(d, step, area, m))
    }

    /// Swap two windows' places, keeping `a` focused (a drag onto `b`).
    pub fn swap(&mut self, a: WinId, b: WinId) -> bool {
        let done = each!(self, l => l.swap(a, b));
        if done {
            self.focus(a);
        }
        done
    }

    /// i3's `split v` ($mod+v) and `split h` ($mod+h).
    pub fn split(&mut self, vertical: bool) {
        each!(self, l => l.split(vertical))
    }

    /// i3's `layout tabbed` ($mod+w) and `layout stacking` ($mod+s).
    pub fn tabbed(&mut self, stacked: bool) {
        each!(self, l => l.tabbed(stacked))
    }

    /// i3's `layout toggle split` ($mod+e).
    pub fn toggle_split(&mut self) {
        each!(self, l => l.toggle_split())
    }

    /// i3's `focus parent` ($mod+a).
    pub fn focus_parent(&mut self) -> bool {
        each!(self, l => l.focus_parent())
    }

    /// What $mod+Shift+q closes and a move to a workspace takes: the
    /// focused window, or every window of a focused container.
    pub fn focused_group(&self) -> Vec<WinId> {
        each!(self, l => l.focused_group())
    }

    /// Scroll the column strip (scrolling columns only).
    pub fn scroll_by(&mut self, dx: f32, area: Rect, m: &Metrics) {
        if let Layout::Columns(c) = self {
            c.scroll_by(dx, area, m)
        }
    }

    /// Bring the layout's view in line after a change (the column strip
    /// scrolls to the focused column).
    pub fn settle(&mut self, area: Rect, m: &Metrics) {
        if let Layout::Columns(c) = self {
            c.settle(area, m)
        }
    }

    pub fn arrange(&self, area: Rect, m: &Metrics) -> Arranged {
        each!(self, l => l.arrange(area, m))
    }
}

/// One monitor of one virtual desktop.
#[derive(Debug, Clone, PartialEq)]
pub struct Space {
    pub layout: Layout,
    /// Floating windows and where they float, the last focused last.
    pub floating: Vec<(WinId, Rect)>,
    pub fullscreen: Option<WinId>,
    /// Focus is on a floating window (i3's `focus mode_toggle`).
    pub focus_floating: bool,
    landscape: bool,
}

impl Space {
    pub fn new(kind: LayoutKind, cfg: &TilingConfig, area: Rect) -> Space {
        let landscape = area.w >= area.h;
        Space {
            layout: Layout::build(kind, cfg, &[], None, landscape),
            floating: Vec::new(),
            fullscreen: None,
            focus_floating: false,
            landscape,
        }
    }

    pub fn kind(&self) -> LayoutKind {
        self.layout.kind()
    }

    /// Switch layout, keeping the windows, their order and the focus.
    pub fn set_kind(&mut self, kind: LayoutKind, cfg: &TilingConfig) {
        if kind != self.kind() {
            self.layout = Layout::build(kind, cfg, &self.layout.windows(), self.layout.focused(), self.landscape);
        }
    }

    pub fn contains(&self, w: WinId) -> bool {
        self.layout.contains(w) || self.is_floating(w)
    }

    pub fn is_floating(&self, w: WinId) -> bool {
        self.floating.iter().any(|f| f.0 == w)
    }

    pub fn windows(&self) -> Vec<WinId> {
        let mut all = self.layout.windows();
        all.extend(self.floating.iter().map(|f| f.0));
        all
    }

    pub fn is_empty(&self) -> bool {
        self.layout.is_empty() && self.floating.is_empty()
    }

    /// The window that has the focus here.
    pub fn focused(&self) -> Option<WinId> {
        if self.focus_floating {
            if let Some(f) = self.floating.last() {
                return Some(f.0);
            }
        }
        self.layout.focused().or_else(|| self.floating.last().map(|f| f.0))
    }

    pub fn add_tiled(&mut self, w: WinId) {
        self.floating.retain(|f| f.0 != w);
        self.layout.add(w);
        self.focus_floating = false;
    }

    pub fn add_floating(&mut self, w: WinId, rect: Rect) {
        self.layout.remove(w);
        self.floating.retain(|f| f.0 != w);
        self.floating.push((w, rect));
        self.focus_floating = true;
    }

    pub fn remove(&mut self, w: WinId) -> bool {
        let tiled = self.layout.remove(w);
        let before = self.floating.len();
        self.floating.retain(|f| f.0 != w);
        let floated = self.floating.len() != before;
        if self.fullscreen == Some(w) {
            self.fullscreen = None;
        }
        if self.floating.is_empty() {
            self.focus_floating = false;
        } else if self.layout.is_empty() {
            self.focus_floating = true;
        }
        tiled || floated
    }

    /// `w` was focused (by a click, Alt+Tab or a key).
    pub fn focus(&mut self, w: WinId) -> bool {
        if let Some(i) = self.floating.iter().position(|f| f.0 == w) {
            let f = self.floating.remove(i);
            self.floating.push(f);
            self.focus_floating = true;
            return true;
        }
        if self.layout.focus(w) {
            self.focus_floating = false;
            return true;
        }
        false
    }

    /// A floating window was moved or sized by hand.
    pub fn float_moved(&mut self, w: WinId, rect: Rect) {
        if let Some(f) = self.floating.iter_mut().find(|f| f.0 == w) {
            f.1 = rect;
        }
    }

    /// $mod+Shift+space: a tiled window floats where `now` says it is
    /// (centred at two thirds of the area if that's nothing useful); a
    /// floating one goes back into the tiles.
    pub fn toggle_floating(&mut self, w: WinId, now: Option<Rect>, area: Rect) {
        if self.is_floating(w) {
            self.add_tiled(w);
        } else if self.layout.contains(w) {
            let rect = now.filter(|r| r.w >= 80.0 && r.h >= 60.0 && area.intersects(r)).unwrap_or_else(|| {
                let (fw, fh) = (area.w * 2.0 / 3.0, area.h * 2.0 / 3.0);
                Rect::new(area.x + (area.w - fw) / 2.0, area.y + (area.h - fh) / 2.0, fw, fh)
            });
            self.add_floating(w, rect);
        }
    }

    /// $mod+space: focus the other layer; the window to activate.
    pub fn focus_mode_toggle(&mut self) -> Option<WinId> {
        if self.focus_floating {
            if self.layout.focused().is_some() {
                self.focus_floating = false;
            }
        } else if !self.floating.is_empty() {
            self.focus_floating = true;
        }
        self.focused()
    }

    /// $mod+f: the focused window fills the monitor, or stops.
    pub fn toggle_fullscreen(&mut self) {
        self.fullscreen = match (self.fullscreen, self.focused()) {
            (Some(_), _) => None,
            (None, f) => f,
        };
    }

    /// Where everything goes: tiles in `area` (the work area), a
    /// fullscreen window over `monitor`, floating windows where they float.
    pub fn arrange(&self, area: Rect, monitor: Rect, m: &Metrics) -> Arranged {
        let mut a = self.layout.arrange(area, m);
        for (w, r) in &self.floating {
            a.places.push(Placement { win: *w, rect: *r, shown: true });
        }
        if let Some(f) = self.fullscreen {
            if let Some(p) = a.places.iter_mut().find(|p| p.win == f) {
                p.rect = monitor;
                p.shown = true;
            }
        }
        a
    }

    /// The tiled windows' rects, as `neighbour` and `entry` want them.
    pub fn tiled_rects(&self, area: Rect, m: &Metrics) -> Vec<(WinId, Rect)> {
        self.layout.arrange(area, m).shown_rects()
    }

    /// Arriving from another monitor going `d`: focus the window at the
    /// near edge.
    pub fn focus_entry(&mut self, d: Dir, area: Rect, m: &Metrics) -> Option<WinId> {
        let w = entry(&self.tiled_rects(area, m), d)?;
        self.focus(w);
        Some(w)
    }
}

/// `[[tiling.rule]]`: a window that floats, or tiles, whatever it looks
/// like. Each set field must match; the first rule that matches wins.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Rule {
    /// The program's file name (`calc.exe`), any case.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exe: Option<String>,
    /// The window class, any case.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub class: Option<String>,
    /// Part of the title, any case.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub float: bool,
}

impl Rule {
    pub fn matches(&self, t: &WinTraits) -> bool {
        let eq = |want: &Option<String>, have: &str| want.as_ref().is_none_or(|w| w.eq_ignore_ascii_case(have));
        let has = self.title.as_ref().is_none_or(|w| t.title.to_lowercase().contains(&w.to_lowercase()));
        (self.exe.is_some() || self.class.is_some() || self.title.is_some()) && eq(&self.exe, &t.exe) && eq(&self.class, &t.class) && has
    }
}

/// What the shell knows of a window when it appears.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct WinTraits {
    pub exe: String,
    pub class: String,
    pub title: String,
    /// It has an owner window (a dialog of another).
    pub owned: bool,
    /// It can be resized by its border.
    pub resizable: bool,
    /// A tool window (WS_EX_TOOLWINDOW).
    pub tool: bool,
    /// A pop-up without a caption.
    pub popup: bool,
    /// Its smallest size can't fit a tile (the shell's estimate).
    pub min_w: f32,
    pub min_h: f32,
}

/// Programs that are better floating, whatever they look like.
const FLOAT_EXES: &[&str] = &["calc.exe", "calculatorapp.exe", "charmap.exe", "osk.exe", "magnify.exe", "snippingtool.exe", "colorcpl.exe"];

/// Whether a new window floats: the user's rules first, then dialogs,
/// fixed-size, tool and caption-less pop-up windows, then a few programs.
pub fn floats(t: &WinTraits, rules: &[Rule]) -> bool {
    if let Some(r) = rules.iter().find(|r| r.matches(t)) {
        return r.float;
    }
    t.class == "#32770" || t.owned || !t.resizable || t.tool || t.popup || FLOAT_EXES.iter().any(|e| e.eq_ignore_ascii_case(&t.exe))
}

/// `[tiling]` in the config.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TilingConfig {
    /// One switch for every desktop and monitor.
    pub enabled: bool,
    /// The layout a new desktop or monitor starts with.
    pub layout: LayoutKind,
    /// Gaps between windows and at the edges, in DIPs.
    pub gaps_inner: f32,
    pub gaps_outer: f32,
    /// An accent outline around the focused window.
    pub outline: bool,
    /// Windows glide to their new places.
    pub animate: bool,
    /// What $mod+Enter starts.
    pub terminal: String,
    /// A new column's width, as a share of the screen.
    pub column_width: f32,
    /// The main window's share in main and stack.
    pub master_ratio: f32,
    /// One resize step, as a share.
    pub resize_step: f32,
    #[serde(rename = "rule", skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<Rule>,
}

impl Default for TilingConfig {
    fn default() -> Self {
        TilingConfig {
            enabled: false,
            layout: LayoutKind::Tree,
            gaps_inner: 8.0,
            gaps_outer: 8.0,
            outline: true,
            animate: true,
            terminal: "wt.exe".into(),
            column_width: 0.5,
            master_ratio: 0.55,
            resize_step: 0.05,
            rules: Vec::new(),
        }
    }
}

impl TilingConfig {
    pub fn sanitized(mut self) -> Self {
        let d = TilingConfig::default();
        let fix = |v: f32, lo: f32, hi: f32, def: f32| if v.is_finite() { v.clamp(lo, hi) } else { def };
        self.gaps_inner = fix(self.gaps_inner, 0.0, 64.0, d.gaps_inner);
        self.gaps_outer = fix(self.gaps_outer, 0.0, 64.0, d.gaps_outer);
        self.column_width = fix(self.column_width, 0.1, 1.0, d.column_width);
        self.master_ratio = fix(self.master_ratio, 0.1, 0.9, d.master_ratio);
        self.resize_step = fix(self.resize_step, 0.01, 0.25, d.resize_step);
        if self.terminal.trim().is_empty() {
            self.terminal = d.terminal;
        }
        self
    }

    /// The gaps and tab height at a DPI scale.
    pub fn metrics(&self, scale: f32) -> Metrics {
        Metrics { inner: (self.gaps_inner * scale).round(), outer: (self.gaps_outer * scale).round(), tab_h: (28.0 * scale).round() }
    }
}

#[cfg(test)]
mod tests;
