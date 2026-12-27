//! The utilities' logic, independent of Windows (M21): the colour
//! picker's history, the screen ruler's edge finding, keep awake, and
//! workspaces (which apps were open, and where).

use crate::i18n::{tr, tr_fmt, tx};
use serde::{Deserialize, Serialize};

use crate::tools::{format_color, ColorFormat};
use crate::{Point, Rect};

// ---- Colour history ----

/// The most colours the history keeps.
pub const HISTORY_MAX: usize = 24;

/// Colours picked, newest first, kept as `#rrggbb`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColorHistory {
    #[serde(default)]
    pub colors: Vec<String>,
}

pub fn hex(rgb: (u8, u8, u8)) -> String {
    format!("#{:02x}{:02x}{:02x}", rgb.0, rgb.1, rgb.2)
}

/// `#rgb` or `#rrggbb` (with or without `#`, any case).
pub fn parse_hex(s: &str) -> Option<(u8, u8, u8)> {
    let h = s.trim().trim_start_matches('#');
    if !h.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let n = |s: &str| u8::from_str_radix(s, 16).ok();
    match h.len() {
        3 => {
            let d: Vec<u8> = h.chars().filter_map(|c| c.to_digit(16)).map(|d| d as u8 * 17).collect();
            Some((d[0], d[1], d[2]))
        }
        6 => Some((n(&h[0..2])?, n(&h[2..4])?, n(&h[4..6])?)),
        _ => None,
    }
}

impl ColorHistory {
    /// Put `rgb` first, once.
    pub fn push(&mut self, rgb: (u8, u8, u8)) {
        let h = hex(rgb);
        self.colors.retain(|c| !c.eq_ignore_ascii_case(&h));
        self.colors.insert(0, h);
        self.colors.truncate(HISTORY_MAX);
    }

    pub fn remove(&mut self, i: usize) {
        if i < self.colors.len() {
            self.colors.remove(i);
        }
    }

    pub fn rgb(&self, i: usize) -> Option<(u8, u8, u8)> {
        self.colors.get(i).and_then(|c| parse_hex(c))
    }

    pub fn from_json(s: &str) -> Self {
        let mut h: Self = serde_json::from_str(s).unwrap_or_default();
        h.colors.retain(|c| parse_hex(c).is_some());
        h.colors.truncate(HISTORY_MAX);
        h
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }
}

/// Every format of a colour, for the history panel's rows.
pub fn all_formats(rgb: (u8, u8, u8)) -> [(ColorFormat, String); 3] {
    let (r, g, b) = rgb;
    [
        (ColorFormat::Hex, format_color(r, g, b, ColorFormat::Hex)),
        (ColorFormat::Rgb, format_color(r, g, b, ColorFormat::Rgb)),
        (ColorFormat::Hsl, format_color(r, g, b, ColorFormat::Hsl)),
    ]
}

/// Black or white, whichever reads better on `rgb`.
pub fn ink_on(rgb: (u8, u8, u8)) -> bool {
    // Relative luminance, roughly: true for dark ink.
    let l = 0.2126 * rgb.0 as f32 + 0.7152 * rgb.1 as f32 + 0.0722 * rgb.2 as f32;
    l > 150.0
}

/// The history panel: a header with the format choice, swatches in rows,
/// and the chosen colour's formats underneath.
pub mod panel {
    use super::*;

    pub const W: f32 = 320.0;
    pub const PAD: f32 = 14.0;
    pub const HEAD: f32 = 40.0;
    pub const SWATCH: f32 = 30.0;
    pub const GAP: f32 = 6.0;
    pub const ROW: f32 = 34.0;
    pub const COLS: usize = 8;

    #[derive(Debug, Clone, PartialEq)]
    pub struct Layout {
        pub w: f32,
        pub h: f32,
        pub title: Rect,
        pub pick: Rect,
        pub swatches: Vec<Rect>,
        /// The chosen colour's big swatch, then its three formats.
        pub chosen: Rect,
        pub rows: [Rect; 3],
    }

    pub fn layout(n: usize) -> Layout {
        let inner = W - PAD * 2.0;
        let pick = Rect::new(W - PAD - 96.0, PAD + 4.0, 96.0, 30.0);
        let title = Rect::new(PAD, PAD, inner - pick.w - 8.0, HEAD - 2.0);
        let mut swatches = Vec::with_capacity(n);
        let step = (inner - SWATCH) / (COLS as f32 - 1.0);
        let top = PAD + HEAD + 4.0;
        for i in 0..n {
            let (c, r) = (i % COLS, i / COLS);
            swatches.push(Rect::new((PAD + c as f32 * step).round(), top + r as f32 * (SWATCH + GAP), SWATCH, SWATCH));
        }
        let rows_n = n.div_ceil(COLS).max(1);
        let below = top + rows_n as f32 * (SWATCH + GAP) + 8.0;
        let chosen = Rect::new(PAD, below, 64.0, ROW * 3.0 - 6.0);
        let rx = PAD + chosen.w + 10.0;
        let rows = [0, 1, 2].map(|i| Rect::new(rx, below + i as f32 * ROW, W - PAD - rx, ROW - 6.0));
        Layout { w: W, h: below + ROW * 3.0 + PAD - 6.0, title, pick, swatches, chosen, rows }
    }
}

// ---- Screen ruler ----

/// What the ruler measures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RulerMode {
    /// From the pointer to the nearest edges left, right, up and down.
    #[default]
    Spacing,
    /// Only across.
    Horizontal,
    /// Only up and down.
    Vertical,
    /// A box dragged out with the mouse.
    Bounds,
}

impl RulerMode {
    pub const ALL: [RulerMode; 4] = [RulerMode::Spacing, RulerMode::Horizontal, RulerMode::Vertical, RulerMode::Bounds];

    pub fn label(self) -> &'static str {
        match self {
            RulerMode::Spacing => tx("Spacing"),
            RulerMode::Horizontal => tx("Across"),
            RulerMode::Vertical => tx("Up and down"),
            RulerMode::Bounds => tx("Box"),
        }
    }
}

/// How far a pixel may differ from the one under the pointer before it
/// counts as an edge (sum of channel differences).
pub const EDGE_TOLERANCE: u32 = 30;

fn px(pixels: &[u8], w: u32, x: i32, y: i32) -> (u8, u8, u8) {
    // BGRA rows, as screen captures come.
    let i = (y as usize * w as usize + x as usize) * 4;
    (pixels[i + 2], pixels[i + 1], pixels[i])
}

fn differs(a: (u8, u8, u8), b: (u8, u8, u8), tol: u32) -> bool {
    let d = |p: u8, q: u8| (p as i32 - q as i32).unsigned_abs();
    d(a.0, b.0) + d(a.1, b.1) + d(a.2, b.2) > tol
}

/// The spans from `(x, y)` to the first edge in each direction, in
/// pixels: (left, top, right, bottom) as screen-relative coordinates of
/// the last pixel like the one under the pointer. `pixels` is BGRA.
pub fn edges(pixels: &[u8], w: u32, h: u32, x: i32, y: i32, tol: u32) -> Option<(i32, i32, i32, i32)> {
    if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 || pixels.len() < (w * h * 4) as usize {
        return None;
    }
    let base = px(pixels, w, x, y);
    let walk = |dx: i32, dy: i32| {
        let (mut cx, mut cy) = (x, y);
        loop {
            let (nx, ny) = (cx + dx, cy + dy);
            if nx < 0 || ny < 0 || nx >= w as i32 || ny >= h as i32 || differs(px(pixels, w, nx, ny), base, tol) {
                return (cx, cy);
            }
            (cx, cy) = (nx, ny);
        }
    };
    let (l, _) = walk(-1, 0);
    let (r, _) = walk(1, 0);
    let (_, t) = walk(0, -1);
    let (_, b) = walk(0, 1);
    Some((l, t, r, b))
}

/// The ruler's reading: the lines to draw (screen pixels) and the label.
#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    /// Lines as (from, to).
    pub lines: Vec<(Point, Point)>,
    /// A box, for Bounds.
    pub frame: Option<Rect>,
    /// Width and height measured, in pixels (0 when not measured).
    pub w: i32,
    pub h: i32,
    pub label: String,
}

/// A reading from the pointer with `mode`; `drag` is the box's other
/// corner for Bounds.
pub fn reading(mode: RulerMode, at: (i32, i32), drag: Option<(i32, i32)>, edges: Option<(i32, i32, i32, i32)>) -> Option<Reading> {
    let p = |x: i32, y: i32| Point::new(x as f32, y as f32);
    match mode {
        RulerMode::Bounds => {
            let (a, b) = (drag?, at);
            let (x0, x1) = (a.0.min(b.0), a.0.max(b.0));
            let (y0, y1) = (a.1.min(b.1), a.1.max(b.1));
            let (w, h) = (x1 - x0 + 1, y1 - y0 + 1);
            Some(Reading {
                lines: vec![],
                frame: Some(Rect::new(x0 as f32, y0 as f32, w as f32, h as f32)),
                w,
                h,
                label: format!("{w} \u{d7} {h}"),
            })
        }
        _ => {
            let (l, t, r, b) = edges?;
            let across = mode != RulerMode::Vertical;
            let down = mode != RulerMode::Horizontal;
            let mut lines = vec![];
            let (w, h) = (if across { r - l + 1 } else { 0 }, if down { b - t + 1 } else { 0 });
            if across {
                lines.push((p(l, at.1), p(r + 1, at.1)));
            }
            if down {
                lines.push((p(at.0, t), p(at.0, b + 1)));
            }
            let label = match (across, down) {
                (true, true) => format!("{w} \u{d7} {h}"),
                (true, false) => format!("{w} px"),
                _ => format!("{h} px"),
            };
            Some(Reading { lines, frame: None, w, h, label })
        }
    }
}

/// The text a click copies: "W × H" or one number.
pub fn copy_text(r: &Reading) -> String {
    match (r.w, r.h) {
        (0, h) => h.to_string(),
        (w, 0) => w.to_string(),
        (w, h) => format!("{w} \u{d7} {h}"),
    }
}

// ---- Keep awake ----

/// Keep awake's state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Awake {
    #[default]
    Off,
    /// Until turned off.
    On,
    /// Until this time (seconds since 1970).
    Until(u64),
}

/// The choices the tile and island offer, in minutes (0: no end).
pub const AWAKE_CHOICES: [u32; 4] = [30, 60, 120, 0];

pub fn awake_choice_label(min: u32) -> String {
    match min {
        0 => tr("Until turned off").into(),
        m if m < 60 => tr_fmt("{n} minutes", &[("n", &m)]),
        60 => tr("1 hour").into(),
        m => tr_fmt("{n} hours", &[("n", &(m / 60))]),
    }
}

/// Minutes from `now` to the next `target` (both minutes since local
/// midnight): 1 to 1440, so a time that has passed today means tomorrow.
pub fn minutes_until(now: u32, target: u32) -> u32 {
    let d = (target as i64 - now as i64).rem_euclid(1440) as u32;
    if d == 0 {
        1440
    } else {
        d
    }
}

/// "5:30 PM" for minutes since midnight.
pub fn clock_label(min: u32) -> String {
    let (h, m) = ((min / 60) % 24, min % 60);
    let h12 = if h % 12 == 0 { 12 } else { h % 12 };
    format!("{h12}:{m:02} {}", if h < 12 { "AM" } else { "PM" })
}

impl Awake {
    /// After `min` minutes from `now` (0: no end).
    pub fn for_minutes(min: u32, now: u64) -> Awake {
        if min == 0 {
            Awake::On
        } else {
            Awake::Until(now + min as u64 * 60)
        }
    }

    /// What it is at `now`: an ended timer is off.
    pub fn at(self, now: u64) -> Awake {
        match self {
            Awake::Until(t) if t <= now => Awake::Off,
            a => a,
        }
    }

    pub fn is_on(self, now: u64) -> bool {
        self.at(now) != Awake::Off
    }

    /// Seconds left, for a timed one.
    pub fn left(self, now: u64) -> Option<u64> {
        match self {
            Awake::Until(t) if t > now => Some(t - now),
            _ => None,
        }
    }

    /// The tile's and island's short text: "Off", "On", "1:24 left".
    pub fn label(self, now: u64) -> String {
        match self.at(now) {
            Awake::Off => tr("Off").into(),
            Awake::On => tr("On").into(),
            Awake::Until(t) => {
                let s = t - now;
                let (h, m) = (s / 3600, (s % 3600).div_ceil(60));
                let (h, m) = if m == 60 { (h + 1, 0) } else { (h, m) };
                if h > 0 {
                    tr_fmt("{time} left", &[("time", &format!("{h}:{m:02}"))])
                } else {
                    tr_fmt("{n} min left", &[("n", &m)])
                }
            }
        }
    }

    /// Saved form: "off", "on" or the end time.
    pub fn to_saved(self) -> String {
        match self {
            Awake::Off => "off".into(),
            Awake::On => "on".into(),
            Awake::Until(t) => t.to_string(),
        }
    }

    pub fn from_saved(s: &str) -> Awake {
        match s.trim() {
            "on" => Awake::On,
            t => t.parse().map(Awake::Until).unwrap_or(Awake::Off),
        }
    }
}

// ---- Workspaces ----

/// How a window was shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Show {
    #[default]
    Normal,
    Maximized,
    Minimized,
}

/// One window of a workspace.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct WsWindow {
    /// The app: an exe path, or a Store app's id (`Package!App`).
    pub app: String,
    /// What to start it with (a folder, for Files windows).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub args: String,
    /// The window's title when saved, to tell an app's windows apart.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    /// The monitor's device name (`\\.\DISPLAY1`).
    #[serde(default)]
    pub monitor: String,
    /// The monitor's work area when saved, to scale to another size.
    pub work: [i32; 4],
    /// The window's normal place, in screen pixels.
    pub rect: [i32; 4],
    #[serde(default)]
    pub show: Show,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Workspace {
    pub name: String,
    #[serde(default)]
    pub windows: Vec<WsWindow>,
    /// When it was saved (seconds since 1970).
    #[serde(default)]
    pub saved: u64,
}

/// Every workspace, as `workspaces.toml` keeps them.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Workspaces {
    #[serde(default, rename = "workspace")]
    pub list: Vec<Workspace>,
}

impl Workspaces {
    pub fn from_toml(s: &str) -> Self {
        toml::from_str(s).unwrap_or_default()
    }

    pub fn to_toml(&self) -> String {
        toml::to_string(self).unwrap_or_default()
    }

    pub fn find(&self, name: &str) -> Option<usize> {
        self.list.iter().position(|w| w.name.eq_ignore_ascii_case(name))
    }

    /// Save `ws`, over one of the same name.
    pub fn put(&mut self, ws: Workspace) {
        match self.find(&ws.name) {
            Some(i) => self.list[i] = ws,
            None => self.list.push(ws),
        }
    }

    pub fn remove(&mut self, name: &str) -> bool {
        let n = self.list.len();
        self.list.retain(|w| !w.name.eq_ignore_ascii_case(name));
        self.list.len() != n
    }

    /// A name not yet used: "Workspace 1", "Workspace 2"...
    pub fn new_name(&self) -> String {
        (1..).map(|i| format!("Workspace {i}")).find(|n| self.find(n).is_none()).unwrap_or_default()
    }
}

/// A window open now, as restoring sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct Running {
    pub app: String,
    pub title: String,
}

/// What restoring does for each saved window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Move the running window `running` to saved window `saved`'s place.
    Move { saved: usize, running: usize },
    /// Start saved window `saved`'s app, then place its window.
    Launch { saved: usize },
}

/// Whether two app names are the same app (exe paths by file name).
pub fn same_app(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b) || (a.contains('\\') && b.contains('\\') && file_name(a).eq_ignore_ascii_case(file_name(b)))
}

fn file_name(p: &str) -> &str {
    p.rsplit(['\\', '/']).next().unwrap_or(p)
}

/// Match saved windows to running ones: the same app with the same title
/// first, then the same app; what is left is launched. Each running
/// window is used once.
pub fn plan(ws: &Workspace, running: &[Running]) -> Vec<Step> {
    let mut used = vec![false; running.len()];
    let mut out: Vec<Option<Step>> = vec![None; ws.windows.len()];
    for pass in 0..2 {
        for (si, s) in ws.windows.iter().enumerate() {
            if out[si].is_some() {
                continue;
            }
            let hit = running
                .iter()
                .enumerate()
                .position(|(ri, r)| !used[ri] && same_app(&r.app, &s.app) && (pass == 1 || (!s.title.is_empty() && r.title == s.title)));
            if let Some(ri) = hit {
                used[ri] = true;
                out[si] = Some(Step::Move { saved: si, running: ri });
            }
        }
    }
    out.into_iter().enumerate().map(|(si, s)| s.unwrap_or(Step::Launch { saved: si })).collect()
}

/// A monitor as restoring sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct Screen {
    pub name: String,
    pub work: [i32; 4],
    pub primary: bool,
}

/// Where saved window `w` goes now: on its monitor if it is still there
/// (else the primary one), scaled from the work area it was saved on to
/// the one it lands on, and kept inside it.
pub fn place(w: &WsWindow, screens: &[Screen]) -> [i32; 4] {
    let Some(s) =
        screens.iter().find(|s| s.name.eq_ignore_ascii_case(&w.monitor)).or_else(|| screens.iter().find(|s| s.primary)).or(screens.first())
    else {
        return w.rect;
    };
    let [sx, sy, sw, sh] = w.work;
    let [tx, ty, tw, th] = s.work;
    let fx = |v: i32| if sw > 0 { (v - sx) as f64 / sw as f64 } else { 0.0 };
    let fy = |v: i32| if sh > 0 { (v - sy) as f64 / sh as f64 } else { 0.0 };
    let [x, y, ww, wh] = w.rect;
    let same = sw == tw && sh == th;
    let (mut nw, mut nh) = if same {
        (ww, wh)
    } else {
        ((ww as f64 * tw as f64 / sw.max(1) as f64) as i32, (wh as f64 * th as f64 / sh.max(1) as f64) as i32)
    };
    nw = nw.clamp(120.min(tw), tw);
    nh = nh.clamp(80.min(th), th);
    let mut nx = tx + (fx(x) * tw as f64).round() as i32;
    let mut ny = ty + (fy(y) * th as f64).round() as i32;
    nx = nx.clamp(tx, tx + tw - nw);
    ny = ny.clamp(ty, ty + th - nh);
    [nx, ny, nw, nh]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colour_history_keeps_each_colour_once_newest_first() {
        let mut h = ColorHistory::default();
        h.push((255, 0, 0));
        h.push((0, 128, 255));
        h.push((255, 0, 0));
        assert_eq!(h.colors, ["#ff0000", "#0080ff"]);
        for i in 0..40 {
            h.push((i, i, i));
        }
        assert_eq!(h.colors.len(), HISTORY_MAX);
        assert_eq!(h.rgb(0), Some((39, 39, 39)));
        let back = ColorHistory::from_json(&h.to_json());
        assert_eq!(back, h);
        assert_eq!(ColorHistory::from_json("{\"colors\":[\"#abc\",\"nope\",\"123456\"]}").colors, ["#abc", "123456"]);
        assert_eq!(parse_hex("#ABC"), Some((0xaa, 0xbb, 0xcc)));
        assert_eq!(parse_hex("12345"), None);
        assert!(ink_on((250, 250, 200)) && !ink_on((20, 40, 90)));
        assert_eq!(all_formats((255, 0, 0))[1].1, format_color(255, 0, 0, ColorFormat::Rgb));
    }

    #[test]
    fn the_panel_fits_its_swatches() {
        let l = panel::layout(10);
        assert_eq!(l.swatches.len(), 10);
        assert!(l.swatches.iter().all(|r| r.right() <= l.w - panel::PAD + 0.5));
        assert!(l.swatches[8].y > l.swatches[0].y, "the ninth starts a new row");
        assert!(l.rows[2].bottom() <= l.h && l.chosen.y > l.swatches[9].bottom());
        assert!(panel::layout(0).h < l.h);
    }

    /// A 40×20 BGRA picture: white, with a black box from (10,5) to (29,14).
    fn picture() -> Vec<u8> {
        let (w, h) = (40, 20);
        let mut px = vec![255u8; w * h * 4];
        for y in 5..15 {
            for x in 10..30 {
                let i = (y * w + x) * 4;
                px[i..i + 3].copy_from_slice(&[0, 0, 0]);
            }
        }
        px
    }

    #[test]
    fn the_ruler_finds_edges_around_the_pointer() {
        let px = picture();
        assert_eq!(edges(&px, 40, 20, 15, 8, EDGE_TOLERANCE), Some((10, 5, 29, 14)));
        // Outside the box the white runs to the box or the picture's edge.
        assert_eq!(edges(&px, 40, 20, 2, 8, EDGE_TOLERANCE), Some((0, 0, 9, 19)));
        assert_eq!(edges(&px, 40, 20, 40, 8, EDGE_TOLERANCE), None);
        let r = reading(RulerMode::Spacing, (15, 8), None, edges(&px, 40, 20, 15, 8, EDGE_TOLERANCE)).unwrap();
        assert_eq!((r.w, r.h, r.label.as_str()), (20, 10, "20 \u{d7} 10"));
        assert_eq!(r.lines.len(), 2);
        let across = reading(RulerMode::Horizontal, (15, 8), None, edges(&px, 40, 20, 15, 8, EDGE_TOLERANCE)).unwrap();
        assert_eq!((across.w, across.h, copy_text(&across)), (20, 0, "20".to_string()));
        let down = reading(RulerMode::Vertical, (15, 8), None, edges(&px, 40, 20, 15, 8, EDGE_TOLERANCE)).unwrap();
        assert_eq!(down.label, "10 px");
        let b = reading(RulerMode::Bounds, (5, 3), Some((14, 12)), None).unwrap();
        assert_eq!((b.w, b.h), (10, 10));
        assert_eq!(b.frame, Some(Rect::new(5.0, 3.0, 10.0, 10.0)));
        assert!(reading(RulerMode::Bounds, (5, 3), None, None).is_none());
    }

    #[test]
    fn keep_awake_counts_down_and_ends() {
        let now = 1_000_000;
        let a = Awake::for_minutes(90, now);
        assert_eq!(a, Awake::Until(now + 5400));
        assert_eq!(a.label(now), "1:30 left");
        assert_eq!(a.label(now + 5400 - 59), "1 min left");
        assert_eq!(a.label(now + 30), "1:30 left", "a part minute counts up");
        assert!(a.is_on(now + 100) && !a.is_on(now + 5400));
        assert_eq!(a.left(now + 400), Some(5000));
        assert_eq!(Awake::for_minutes(0, now), Awake::On);
        assert_eq!(Awake::On.label(now), "On");
        for s in [Awake::Off, Awake::On, a] {
            assert_eq!(Awake::from_saved(&s.to_saved()), s);
        }
        assert_eq!(Awake::from_saved("junk"), Awake::Off);
        assert_eq!(minutes_until(9 * 60, 17 * 60 + 30), 8 * 60 + 30);
        assert_eq!(minutes_until(18 * 60, 7 * 60), 13 * 60);
        assert_eq!(minutes_until(600, 600), 1440);
        assert_eq!(clock_label(17 * 60 + 5), "5:05 PM");
        assert_eq!(clock_label(0), "12:00 AM");
        assert_eq!(awake_choice_label(30), "30 minutes");
        assert_eq!(awake_choice_label(120), "2 hours");
    }

    fn win(app: &str, title: &str) -> WsWindow {
        WsWindow {
            app: app.into(),
            title: title.into(),
            monitor: "D1".into(),
            work: [0, 0, 1920, 1040],
            rect: [100, 100, 800, 600],
            ..Default::default()
        }
    }

    #[test]
    fn restoring_moves_what_runs_and_launches_the_rest() {
        let ws = Workspace {
            name: "Writing".into(),
            windows: vec![
                win(r"C:\Windows\notepad.exe", "Draft.txt - Notepad"),
                win(r"C:\Windows\notepad.exe", "Notes.txt - Notepad"),
                win(r"C:\Apps\term.exe", ""),
            ],
            saved: 1,
        };
        let running = vec![
            Running { app: r"C:\WINDOWS\System32\notepad.exe".into(), title: "Notes.txt - Notepad".into() },
            Running { app: r"C:\Windows\notepad.exe".into(), title: "Other - Notepad".into() },
        ];
        assert_eq!(
            plan(&ws, &running),
            [Step::Move { saved: 0, running: 1 }, Step::Move { saved: 1, running: 0 }, Step::Launch { saved: 2 }],
            "the title match comes first; the other Notepad takes what is left"
        );
        assert_eq!(plan(&ws, &[]).len(), 3);

        let mut all = Workspaces::default();
        all.put(ws.clone());
        all.put(Workspace { name: "writing".into(), ..ws.clone() });
        assert_eq!(all.list.len(), 1);
        assert_eq!(all.new_name(), "Workspace 1");
        let back = Workspaces::from_toml(&all.to_toml());
        assert_eq!(back, all);
        assert!(all.remove("WRITING") && all.list.is_empty());
    }

    #[test]
    fn windows_land_on_their_monitor_or_the_primary_one_scaled() {
        let w = WsWindow { monitor: "D2".into(), work: [1920, 0, 1920, 1040], rect: [2020, 100, 960, 520], ..Default::default() };
        let screens = vec![
            Screen { name: "D1".into(), work: [0, 0, 1280, 680], primary: true },
            Screen { name: "D2".into(), work: [1920, 0, 1920, 1040], primary: false },
        ];
        assert_eq!(place(&w, &screens), [2020, 100, 960, 520], "same monitor, same place");
        // Its monitor is gone: half the width of the smaller one, same spot in proportion.
        let p = place(&w, &screens[..1]);
        assert_eq!(p[2], 640);
        assert_eq!(p[3], 340);
        assert_eq!(p[0], (100.0 / 1920.0 * 1280.0f64).round() as i32);
        // Never outside the work area.
        let big = WsWindow { rect: [3700, 900, 960, 520], ..w.clone() };
        let q = place(&big, &screens);
        assert!(q[0] + q[2] <= 3840 && q[1] + q[3] <= 1040);
    }
}
