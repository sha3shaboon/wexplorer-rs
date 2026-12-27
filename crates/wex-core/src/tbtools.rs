//! The taskbar's tools: live meters beside the tray, folder stacks (a
//! pinned folder that pops up its newest files) and taskbar groups (one
//! button for several pinned apps). What they show and where it goes;
//! the shell draws it.

use crate::config::{PinKind, PinnedApp, TaskbarMeters};
use crate::geom::{Point, Rect};
use crate::meters::{self, Meters, Series};

// ---- Live meters ----

/// One meter in the capsule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeterKind {
    Cpu,
    Memory,
    Network,
    Gpu,
    Disk,
}

impl MeterKind {
    pub const ALL: [MeterKind; 5] = [MeterKind::Cpu, MeterKind::Memory, MeterKind::Network, MeterKind::Gpu, MeterKind::Disk];

    /// The short name over its graph.
    pub fn label(self) -> &'static str {
        match self {
            MeterKind::Cpu => "CPU",
            MeterKind::Memory => "RAM",
            MeterKind::Network => "NET",
            MeterKind::Gpu => "GPU",
            MeterKind::Disk => "DISK",
        }
    }

    /// The name read out and shown in Settings.
    pub fn name(self) -> &'static str {
        match self {
            MeterKind::Cpu => "Processor",
            MeterKind::Memory => "Memory",
            MeterKind::Network => "Network",
            MeterKind::Gpu => "GPU",
            MeterKind::Disk => "Disk",
        }
    }
}

/// The meters the capsule shows, in order (none when it is off).
pub fn chosen(cfg: &TaskbarMeters) -> Vec<MeterKind> {
    if !cfg.show {
        return Vec::new();
    }
    let on = [cfg.cpu, cfg.memory, cfg.network, cfg.gpu, cfg.disk];
    MeterKind::ALL.iter().zip(on).filter(|(_, on)| *on).map(|(k, _)| *k).collect()
}

/// A meter's cell along a horizontal bar, and down a vertical one.
pub const CELL_W: f32 = 62.0;
pub const CELL_H: f32 = 34.0;
const CELL_GAP: f32 = 4.0;
/// Inner padding of the capsule.
pub const CAPSULE_PAD: f32 = 6.0;

/// The length the capsule needs along the bar for `n` meters (0 for none).
pub fn capsule_len(n: usize, vertical: bool) -> f32 {
    if n == 0 {
        return 0.0;
    }
    let cell = if vertical { CELL_H } else { CELL_W };
    2.0 * CAPSULE_PAD + n as f32 * cell + (n - 1) as f32 * CELL_GAP
}

/// Each meter's cell inside the capsule `r`.
pub fn cells(r: Rect, n: usize, vertical: bool) -> Vec<Rect> {
    (0..n)
        .map(|i| {
            if vertical {
                let y = r.y + CAPSULE_PAD + i as f32 * (CELL_H + CELL_GAP);
                Rect::new(r.x, y, r.w, CELL_H)
            } else {
                let x = r.x + CAPSULE_PAD + i as f32 * (CELL_W + CELL_GAP);
                Rect::new(x, r.y, CELL_W, r.h)
            }
        })
        .collect()
}

/// A cell's text line and its graph under it.
pub fn cell_parts(cell: Rect) -> (Rect, Rect) {
    let text_h = (cell.h * 0.46).clamp(12.0, 16.0);
    let graph_h = (cell.h * 0.30).clamp(6.0, 12.0);
    let top = cell.y + (cell.h - text_h - 2.0 - graph_h) / 2.0;
    let text = Rect::new(cell.x + 2.0, top, cell.w - 4.0, text_h);
    let graph = Rect::new(cell.x + 4.0, text.bottom() + 2.0, cell.w - 8.0, graph_h);
    (text, graph)
}

/// A rate in four characters or so: "0", "812", "42K", "2.1M", "1.2G" (per second).
pub fn short_rate(b: u64) -> String {
    let v = b as f64;
    let (n, unit) = if v >= 1024.0 * 1024.0 * 1024.0 {
        (v / (1024.0 * 1024.0 * 1024.0), "G")
    } else if v >= 1024.0 * 1024.0 {
        (v / (1024.0 * 1024.0), "M")
    } else if v >= 1024.0 {
        (v / 1024.0, "K")
    } else {
        return format!("{b}");
    };
    if n < 10.0 {
        format!("{n:.1}{unit}")
    } else {
        format!("{n:.0}{unit}")
    }
}

/// What a meter's cell reads ("12%", or "↓2.1M" for the network); "–"
/// before the first sample.
pub fn short_value(kind: MeterKind, m: &Meters) -> String {
    let Some(r) = m.last else { return "\u{2013}".into() };
    match kind {
        MeterKind::Cpu => meters::percent(r.cpu),
        MeterKind::Memory => meters::percent(r.mem_percent()),
        MeterKind::Gpu => r.gpu.map(meters::percent).unwrap_or_else(|| "\u{2013}".into()),
        MeterKind::Disk => meters::percent(r.disk),
        MeterKind::Network => format!("\u{2193}{}", short_rate(r.net_down)),
    }
}

/// A meter's graph and the value at its top.
pub fn series(kind: MeterKind, m: &Meters) -> (&Series, f32) {
    match kind {
        MeterKind::Cpu => (&m.cpu, 100.0),
        MeterKind::Memory => (&m.mem, 100.0),
        MeterKind::Gpu => (&m.gpu, 100.0),
        MeterKind::Disk => (&m.disk, 100.0),
        MeterKind::Network => (&m.down, m.net_scale()),
    }
}

/// The capsule read out (and its tooltip): "Processor 12%, Memory 41%, Network ↓ 2.1 MB/s ↑ 40 KB/s".
pub fn describe(kinds: &[MeterKind], m: &Meters) -> String {
    let Some(r) = m.last else { return "Live meters, waiting for the first reading".into() };
    kinds
        .iter()
        .map(|k| match k {
            MeterKind::Cpu => format!("Processor {}", meters::percent(r.cpu)),
            MeterKind::Memory => format!("Memory {} ({})", meters::percent(r.mem_percent()), meters::memory(r.mem_used, r.mem_total)),
            MeterKind::Gpu => format!("GPU {}", r.gpu.map(meters::percent).unwrap_or_else(|| "not available".into())),
            MeterKind::Disk => format!("Disk {}", meters::percent(r.disk)),
            MeterKind::Network => format!("Network \u{2193} {} \u{2191} {}", meters::rate(r.net_down), meters::rate(r.net_up)),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// How busy a meter is, 0..1 (the graph's colour warms past 0.85).
pub fn load(kind: MeterKind, m: &Meters) -> f32 {
    let (s, full) = series(kind, m);
    if kind == MeterKind::Network {
        return 0.0;
    }
    (s.last().unwrap_or(0.0) / full).clamp(0.0, 1.0)
}

// ---- Folder stacks ----

/// A file or folder in a stack.
#[derive(Debug, Clone, PartialEq)]
pub struct StackEntry {
    pub name: String,
    pub path: String,
    /// Last written, seconds since 1970.
    pub modified: u64,
    pub dir: bool,
}

/// At most this many entries are read into a stack.
pub const STACK_MAX: usize = 60;
/// Past this many the stack is a list instead of a grid.
pub const GRID_MAX: usize = 20;

/// The newest entries first (ties by name), at most `limit`.
pub fn newest(mut entries: Vec<StackEntry>, limit: usize) -> Vec<StackEntry> {
    entries.sort_by(|a, b| b.modified.cmp(&a.modified).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    entries.truncate(limit);
    entries
}

/// "Just now", "5 min ago", "3 h ago", "Yesterday", "4 days ago", or the
/// day and month (with the year when it is not this one).
pub fn ago(now: u64, then: u64) -> String {
    let d = now.saturating_sub(then);
    match d {
        0..=59 => "Just now".into(),
        60..=3599 => format!("{} min ago", d / 60),
        3600..=86_399 => format!("{} h ago", d / 3600),
        86_400..=172_799 => "Yesterday".into(),
        172_800..=604_799 => format!("{} days ago", d / 86_400),
        _ => {
            let (y, mo, day) = civil(then);
            let (ny, _, _) = civil(now);
            const M: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
            if y == ny {
                format!("{day} {}", M[(mo - 1) as usize])
            } else {
                format!("{day} {} {y}", M[(mo - 1) as usize])
            }
        }
    }
}

/// Year, month and day of a time in seconds since 1970 (UTC).
fn civil(secs: u64) -> (i64, u32, u32) {
    let z = (secs / 86_400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// How a stack's pop-up is arranged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StackView {
    Grid { cols: usize, rows: usize },
    List,
}

/// The stack pop-up: its size, the header (name and "Open in Files"), and
/// where each entry sits (before scrolling, for a list).
#[derive(Debug, Clone, PartialEq)]
pub struct StackLayout {
    pub w: f32,
    pub h: f32,
    pub view: StackView,
    pub title: Rect,
    pub open: Rect,
    /// The area entries scroll in.
    pub body: Rect,
    pub items: Vec<Rect>,
    /// How far a list can scroll (0 for a grid).
    pub max_scroll: f32,
}

pub const STACK_PAD: f32 = 12.0;
pub const STACK_HEAD: f32 = 44.0;
pub const TILE_W: f32 = 92.0;
pub const TILE_H: f32 = 104.0;
pub const ROW_H: f32 = 44.0;
pub const LIST_W: f32 = 360.0;
pub const OPEN_W: f32 = 116.0;

/// Lay out a stack of `n` entries in at most `max_h` of height.
pub fn stack_layout(n: usize, max_h: f32) -> StackLayout {
    let head = STACK_HEAD;
    if n <= GRID_MAX {
        let cols = ((n as f32).sqrt().ceil() as usize).clamp(3, 5).min(n.max(3));
        let rows = n.div_ceil(cols).max(1);
        let w = 2.0 * STACK_PAD + cols as f32 * TILE_W;
        let body_h = rows as f32 * TILE_H;
        let h = STACK_PAD + head + body_h + STACK_PAD;
        let body = Rect::new(STACK_PAD, STACK_PAD + head, cols as f32 * TILE_W, body_h);
        let items =
            (0..n).map(|i| Rect::new(body.x + (i % cols) as f32 * TILE_W, body.y + (i / cols) as f32 * TILE_H, TILE_W, TILE_H)).collect();
        return StackLayout {
            w,
            h,
            view: StackView::Grid { cols, rows },
            title: Rect::new(STACK_PAD + 6.0, STACK_PAD, w - 2.0 * STACK_PAD - OPEN_W - 12.0, head - 8.0),
            open: Rect::new(w - STACK_PAD - OPEN_W, STACK_PAD + 2.0, OPEN_W, 32.0),
            body,
            items,
            max_scroll: 0.0,
        };
    }
    let w = LIST_W;
    let content = n as f32 * ROW_H;
    let room = (max_h - 2.0 * STACK_PAD - head).max(ROW_H * 4.0);
    let body_h = content.min(room);
    let body = Rect::new(STACK_PAD, STACK_PAD + head, w - 2.0 * STACK_PAD, body_h);
    let items = (0..n).map(|i| Rect::new(body.x, body.y + i as f32 * ROW_H, body.w, ROW_H)).collect();
    StackLayout {
        w,
        h: STACK_PAD + head + body_h + STACK_PAD,
        view: StackView::List,
        title: Rect::new(STACK_PAD + 6.0, STACK_PAD, w - 2.0 * STACK_PAD - OPEN_W - 12.0, head - 8.0),
        open: Rect::new(w - STACK_PAD - OPEN_W, STACK_PAD + 2.0, OPEN_W, 32.0),
        body,
        items,
        max_scroll: (content - body_h).max(0.0),
    }
}

impl StackLayout {
    /// Entry `i` where it shows after scrolling by `scroll`.
    pub fn item(&self, i: usize, scroll: f32) -> Option<Rect> {
        self.items.get(i).map(|r| Rect::new(r.x, r.y - scroll, r.w, r.h))
    }

    /// The entry under `p` (only where the body shows it).
    pub fn hit(&self, p: Point, scroll: f32) -> Option<usize> {
        if !self.body.contains(p) {
            return None;
        }
        (0..self.items.len()).find(|&i| self.item(i, scroll).is_some_and(|r| r.contains(p)))
    }
}

/// A grid tile's picture and its name under it.
pub fn tile_parts(tile: Rect) -> (Rect, Rect) {
    let side = 56.0;
    let pic = Rect::new(tile.x + (tile.w - side) / 2.0, tile.y + 10.0, side, side);
    let name = Rect::new(tile.x + 4.0, pic.bottom() + 6.0, tile.w - 8.0, tile.bottom() - pic.bottom() - 10.0);
    (pic, name)
}

// ---- Taskbar groups ----

/// Where the four small icons of a group's button go (left to right, top
/// to bottom) inside the button `r`.
pub fn quad(r: Rect) -> [Rect; 4] {
    let side = (r.w.min(r.h) * 0.62).floor();
    let cell = (side / 2.0 - 1.0).floor();
    let x0 = r.x + (r.w - side) / 2.0;
    let y0 = r.y + (r.h - side) / 2.0;
    let at = |i: usize| Rect::new(x0 + (i % 2) as f32 * (cell + 2.0), y0 + (i / 2) as f32 * (cell + 2.0), cell, cell);
    [at(0), at(1), at(2), at(3)]
}

/// The square the small icons sit on.
pub fn quad_back(r: Rect) -> Rect {
    let side = (r.w.min(r.h) * 0.62).floor() + 8.0;
    Rect::new(r.x + (r.w - side) / 2.0, r.y + (r.h - side) / 2.0, side, side)
}

/// A group's pop-up: its apps as tiles, then the open windows by app.
#[derive(Debug, Clone, PartialEq)]
pub struct GroupLayout {
    pub w: f32,
    pub h: f32,
    pub title: Rect,
    pub tiles: Vec<Rect>,
    /// Each window row, in the order given.
    pub windows: Vec<Rect>,
    /// The heading over the windows, when there are any.
    pub windows_head: Option<Rect>,
}

pub const GROUP_TILE: f32 = 84.0;
pub const GROUP_ROW: f32 = 36.0;

/// Lay out a group of `apps` with `windows` open among them.
pub fn group_layout(apps: usize, windows: usize) -> GroupLayout {
    let cols = apps.clamp(2, 4);
    let rows = apps.div_ceil(cols).max(1);
    let w = (2.0 * STACK_PAD + cols as f32 * GROUP_TILE).max(280.0);
    let x0 = (w - cols as f32 * GROUP_TILE) / 2.0;
    let title = Rect::new(STACK_PAD + 6.0, STACK_PAD, w - 2.0 * STACK_PAD - 12.0, 32.0);
    let top = title.bottom() + 6.0;
    let tiles = (0..apps)
        .map(|i| Rect::new(x0 + (i % cols) as f32 * GROUP_TILE, top + (i / cols) as f32 * GROUP_TILE, GROUP_TILE, GROUP_TILE))
        .collect();
    let mut y = top + rows as f32 * GROUP_TILE;
    let mut windows_head = None;
    let mut rows_out = Vec::new();
    if windows > 0 {
        y += 8.0;
        windows_head = Some(Rect::new(STACK_PAD + 6.0, y, w - 2.0 * STACK_PAD - 12.0, 24.0));
        y += 26.0;
        for _ in 0..windows.min(10) {
            rows_out.push(Rect::new(STACK_PAD, y, w - 2.0 * STACK_PAD, GROUP_ROW));
            y += GROUP_ROW;
        }
    }
    GroupLayout { w, h: y + STACK_PAD, title, tiles, windows: rows_out, windows_head }
}

/// Where a pinned button dragged along the taskbar would land.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropAt {
    /// Onto button `i`: make (or join) a group.
    Onto(usize),
    /// Between buttons: in front of button `i` (`i == len`: after the last).
    Before(usize),
}

/// The drop place for the pointer at `p` over `buttons` (the middle half
/// of a button means onto it; its ends mean beside it). None off the
/// buttons' row.
pub fn drop_at(buttons: &[Rect], p: Point, vertical: bool) -> Option<DropAt> {
    let first = buttons.first()?;
    let last = buttons.last()?;
    let (along, lo, hi) = if vertical { (p.y, first.y, last.bottom()) } else { (p.x, first.x, last.right()) };
    let across_ok =
        if vertical { p.x >= first.x - 8.0 && p.x <= first.right() + 8.0 } else { p.y >= first.y - 8.0 && p.y <= first.bottom() + 8.0 };
    if !across_ok || along < lo - 24.0 || along > hi + 24.0 {
        return None;
    }
    for (i, r) in buttons.iter().enumerate() {
        let (start, len) = if vertical { (r.y, r.h) } else { (r.x, r.w) };
        if along < start + len * 0.25 {
            return Some(DropAt::Before(i));
        }
        if along <= start + len * 0.75 {
            return Some(DropAt::Onto(i));
        }
    }
    Some(DropAt::Before(buttons.len()))
}

/// A name for a new group that no other pinned entry has: "Group", then "Group 2", ...
pub fn new_group_name(pinned: &[PinnedApp]) -> String {
    let taken = |n: &str| pinned.iter().any(|p| p.kind() == PinKind::Group && p.name == n);
    if !taken("Group") {
        return "Group".into();
    }
    (2..).map(|i| format!("Group {i}")).find(|n| !taken(n)).unwrap_or_default()
}

/// Drop `app` (an app, or a group's apps) onto pinned entry `onto`: an
/// app becomes a group of both in its place; a group takes the apps in.
/// Apps already in the group are not added twice. False (and nothing
/// changes) onto a stack, or for a stack.
pub fn drop_into(pinned: &mut [PinnedApp], app: PinnedApp, onto: usize) -> bool {
    let Some(target) = pinned.get(onto) else { return false };
    if target.kind() == PinKind::Stack || app.kind() == PinKind::Stack {
        return false;
    }
    let incoming = if app.kind() == PinKind::Group { app.group } else { vec![app] };
    let name = new_group_name(pinned);
    let target = &mut pinned[onto];
    if target.kind() == PinKind::App {
        let first = std::mem::take(target);
        *target = PinnedApp { name, group: vec![first], ..Default::default() };
    }
    for a in incoming {
        if !target.group.iter().any(|g| same_app(g, &a)) {
            target.group.push(a);
        }
    }
    true
}

/// Two pinned apps start the same thing.
pub fn same_app(a: &PinnedApp, b: &PinnedApp) -> bool {
    a.command.eq_ignore_ascii_case(&b.command) && a.args == b.args && a.app_id == b.app_id
}

/// Drag pinned entry `from` onto entry `onto` (see [`drop_into`]). True
/// when it was grouped; it then leaves its own place.
pub fn merge(pinned: &mut Vec<PinnedApp>, from: usize, onto: usize) -> bool {
    if from == onto || from >= pinned.len() || onto >= pinned.len() {
        return false;
    }
    if pinned[from].kind() == PinKind::Stack || pinned[onto].kind() == PinKind::Stack {
        return false;
    }
    let app = pinned.remove(from);
    let onto = if from < onto { onto - 1 } else { onto };
    if drop_into(pinned, app.clone(), onto) {
        true
    } else {
        pinned.insert(from, app);
        false
    }
}

/// Move pinned entry `from` in front of entry `before` (`len` for the end).
pub fn move_pin(pinned: &mut Vec<PinnedApp>, from: usize, before: usize) {
    if from >= pinned.len() {
        return;
    }
    let item = pinned.remove(from);
    let to = if from < before { before - 1 } else { before }.min(pinned.len());
    pinned.insert(to, item);
}

/// Break group `i` up: its apps take its place, in order.
pub fn ungroup(pinned: &mut Vec<PinnedApp>, i: usize) {
    if pinned.get(i).is_some_and(|p| p.kind() == PinKind::Group) {
        let g = pinned.remove(i);
        for (k, a) in g.group.into_iter().enumerate() {
            pinned.insert(i + k, a);
        }
    }
}

/// Take app `member` out of group `i`: it is pinned right after the group.
/// A group left with one app becomes that app.
pub fn take_out(pinned: &mut Vec<PinnedApp>, i: usize, member: usize) {
    let Some(g) = pinned.get_mut(i).filter(|p| p.kind() == PinKind::Group) else { return };
    if member >= g.group.len() {
        return;
    }
    let app = g.group.remove(member);
    if g.group.len() == 1 {
        let only = g.group.remove(0);
        pinned[i] = only;
    }
    pinned.insert(i + 1, app);
}

/// Where a pop-up of `w` x `h` from taskbar part `part` goes: off the
/// bar's side that faces the desktop, centred on the part, kept inside
/// `work` (all in the same units, screen pixels).
pub fn pop_origin(part: Rect, bar: Rect, edge: crate::config::Edge, w: f32, h: f32, work: Rect, gap: f32) -> Point {
    use crate::config::Edge;
    let cx = part.x + part.w / 2.0 - w / 2.0;
    let cy = part.y + part.h / 2.0 - h / 2.0;
    let (x, y) = match edge {
        Edge::Bottom => (cx, bar.y - gap - h),
        Edge::Top => (cx, bar.bottom() + gap),
        Edge::Left => (bar.right() + gap, cy),
        Edge::Right => (bar.x - gap - w, cy),
    };
    let x = x.min(work.right() - w - gap).max(work.x + gap);
    let y = y.min(work.bottom() - h - gap).max(work.y + gap);
    Point::new(x.round(), y.round())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meters::Reading;

    fn app(n: &str) -> PinnedApp {
        PinnedApp::app(n, &format!("{n}.exe"))
    }

    fn names(p: &[PinnedApp]) -> Vec<String> {
        p.iter()
            .map(|x| match x.kind() {
                PinKind::Group => format!("{}[{}]", x.name, x.group.iter().map(|a| a.name.clone()).collect::<Vec<_>>().join(",")),
                _ => x.name.clone(),
            })
            .collect()
    }

    #[test]
    fn meters_choose_place_and_read() {
        let mut cfg = TaskbarMeters::default();
        assert!(chosen(&cfg).is_empty(), "off by default");
        cfg.show = true;
        assert_eq!(chosen(&cfg), vec![MeterKind::Cpu, MeterKind::Memory, MeterKind::Network]);
        let len = capsule_len(3, false);
        let r = Rect::new(100.0, 4.0, len, 40.0);
        let c = cells(r, 3, false);
        assert!(c[2].right() <= r.right() - CAPSULE_PAD + 0.01 && c[0].x >= r.x + CAPSULE_PAD - 0.01);
        let (text, graph) = cell_parts(c[0]);
        assert!(text.bottom() <= graph.y && graph.bottom() <= c[0].bottom());
        let v = cells(Rect::new(0.0, 0.0, 44.0, capsule_len(2, true)), 2, true);
        assert!(v[1].y >= v[0].bottom());
        assert_eq!(capsule_len(0, false), 0.0);

        let mut m = Meters::default();
        assert_eq!(short_value(MeterKind::Cpu, &m), "\u{2013}");
        m.push(Reading { cpu: 12.4, mem_used: 4 << 30, mem_total: 16 << 30, net_down: 2_200_000, net_up: 40_000, ..Default::default() });
        assert_eq!(short_value(MeterKind::Cpu, &m), "12%");
        assert_eq!(short_value(MeterKind::Memory, &m), "25%");
        assert_eq!(short_value(MeterKind::Network, &m), "\u{2193}2.1M");
        assert_eq!(short_value(MeterKind::Gpu, &m), "\u{2013}");
        let d = describe(&chosen(&cfg), &m);
        assert!(d.starts_with("Processor 12%, Memory 25%") && d.contains("Network \u{2193} 2.1 MB/s"), "{d}");
        assert!((load(MeterKind::Cpu, &m) - 0.124).abs() < 0.01);
        assert_eq!(short_rate(0), "0");
        assert_eq!(short_rate(43_000), "42K");
        assert_eq!(short_rate(3 << 30), "3.0G");
    }

    #[test]
    fn stacks_sort_newest_and_lay_out() {
        let e = |n: &str, t: u64| StackEntry { name: n.into(), path: format!("C:\\d\\{n}"), modified: t, dir: false };
        let list = newest(vec![e("b", 5), e("a", 9), e("c", 5), e("z", 1)], 3);
        assert_eq!(list.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), vec!["a", "b", "c"]);

        let g = stack_layout(7, 800.0);
        assert_eq!(g.view, StackView::Grid { cols: 3, rows: 3 });
        assert_eq!(g.items.len(), 7);
        assert!(g.items.iter().all(|r| r.right() <= g.w - STACK_PAD + 0.01 && r.bottom() <= g.h - STACK_PAD + 0.01));
        assert!(g.open.right() <= g.w && g.title.right() < g.open.x);
        let small = stack_layout(1, 800.0);
        assert!(small.w >= 3.0 * TILE_W, "a lone file still gets a tidy pop-up");
        assert_eq!(stack_layout(20, 800.0).view, StackView::Grid { cols: 5, rows: 4 });

        let l = stack_layout(50, 600.0);
        assert_eq!(l.view, StackView::List);
        assert!(l.h <= 600.0 + 0.01 && l.max_scroll > 0.0);
        let mid = |r: Rect| Point::new(r.x + r.w / 2.0, r.y + r.h / 2.0);
        assert_eq!(l.hit(mid(l.items[0]), 0.0), Some(0));
        assert_eq!(l.hit(mid(l.items[3]), ROW_H * 2.0), Some(5), "scrolling by two rows");
        assert_eq!(l.hit(Point::new(5.0, 5.0), 0.0), None);
        let (pic, name) = tile_parts(g.items[0]);
        assert!(pic.bottom() < name.y && name.bottom() <= g.items[0].bottom());
    }

    #[test]
    fn ago_reads_like_a_person() {
        let now = 1_767_225_600; // 1 January 2026
        assert_eq!(ago(now, now - 5), "Just now");
        assert_eq!(ago(now, now - 300), "5 min ago");
        assert_eq!(ago(now, now - 3 * 3600), "3 h ago");
        assert_eq!(ago(now, now - 30 * 3600), "Yesterday");
        assert_eq!(ago(now, now - 4 * 86_400), "4 days ago");
        assert_eq!(ago(now, now - 20 * 86_400), "12 Dec 2025");
        assert_eq!(ago(now + 60 * 86_400, now + 86_400), "2 Jan");
    }

    #[test]
    fn group_button_and_pop_up() {
        let r = Rect::new(0.0, 0.0, 40.0, 40.0);
        let q = quad(r);
        assert!(q[0].right() < q[1].x && q[0].bottom() < q[2].y);
        let back = quad_back(r);
        assert!(q.iter().all(|c| c.x >= back.x && c.right() <= back.right()));
        let g = group_layout(5, 3);
        assert_eq!(g.tiles.len(), 5);
        assert_eq!(g.windows.len(), 3);
        assert!(g.windows_head.unwrap().bottom() <= g.windows[0].y);
        assert!(g.windows.last().unwrap().bottom() <= g.h);
        assert!(g.tiles.iter().all(|t| t.right() <= g.w));
        assert!(group_layout(2, 0).windows_head.is_none());
    }

    #[test]
    fn dropping_finds_onto_or_between() {
        let b: Vec<Rect> = (0..3).map(|i| Rect::new(100.0 + i as f32 * 44.0, 4.0, 40.0, 40.0)).collect();
        let at = |x: f32| drop_at(&b, Point::new(x, 24.0), false);
        assert_eq!(at(120.0), Some(DropAt::Onto(0)));
        assert_eq!(at(103.0), Some(DropAt::Before(0)));
        assert_eq!(at(140.0), Some(DropAt::Before(1)), "the far end of a button is in front of the next");
        assert_eq!(at(300.0), None);
        assert_eq!(at(240.0), Some(DropAt::Before(3)));
        assert_eq!(drop_at(&b, Point::new(120.0, 200.0), false), None);
        let v: Vec<Rect> = (0..2).map(|i| Rect::new(4.0, 100.0 + i as f32 * 44.0, 40.0, 40.0)).collect();
        assert_eq!(drop_at(&v, Point::new(24.0, 164.0), true), Some(DropAt::Onto(1)));
    }

    #[test]
    fn grouping_pinned_apps() {
        let mut p = vec![app("a"), app("b"), app("c"), PinnedApp::stack_of("C:\\Downloads")];
        assert!(merge(&mut p, 0, 1));
        assert_eq!(names(&p), vec!["Group[b,a]", "c", "Downloads"]);
        assert!(merge(&mut p, 1, 0), "an app joins a group");
        assert_eq!(names(&p), vec!["Group[b,a,c]", "Downloads"]);
        assert!(!merge(&mut p, 0, 1), "stacks do not group");
        assert!(!merge(&mut p, 1, 0));
        assert_eq!(names(&p), vec!["Group[b,a,c]", "Downloads"]);
        // No app twice.
        assert!(drop_into(&mut p, app("a"), 0));
        assert_eq!(p[0].group.len(), 3);
        // A second group gets its own name; groups merge.
        p.push(app("d"));
        p.push(app("e"));
        assert!(merge(&mut p, 2, 3));
        assert_eq!(names(&p), vec!["Group[b,a,c]", "Downloads", "Group 2[e,d]"]);
        assert!(merge(&mut p, 2, 0));
        assert_eq!(names(&p), vec!["Group[b,a,c,e,d]", "Downloads"]);
        // Out of a group, and ungrouping.
        take_out(&mut p, 0, 1);
        assert_eq!(names(&p), vec!["Group[b,c,e,d]", "a", "Downloads"]);
        ungroup(&mut p, 0);
        assert_eq!(names(&p), vec!["b", "c", "e", "d", "a", "Downloads"]);
        // A group of two left with one becomes that app.
        assert!(merge(&mut p, 0, 1));
        take_out(&mut p, 0, 0);
        assert_eq!(names(&p), vec!["b", "c", "e", "d", "a", "Downloads"]);
        move_pin(&mut p, 0, 3);
        assert_eq!(names(&p)[..3], ["c", "e", "b"]);
        move_pin(&mut p, 5, 0);
        assert_eq!(names(&p)[0], "Downloads");
    }

    #[test]
    fn pop_ups_rise_from_their_button() {
        use crate::config::Edge;
        let work = Rect::new(0.0, 0.0, 1920.0, 1032.0);
        let bar = Rect::new(0.0, 1032.0, 1920.0, 48.0);
        let o = pop_origin(Rect::new(900.0, 1036.0, 40.0, 40.0), bar, Edge::Bottom, 300.0, 400.0, work, 12.0);
        assert_eq!((o.x, o.y), (770.0, 620.0));
        // Kept on screen at the corner.
        let o = pop_origin(Rect::new(1900.0, 1036.0, 20.0, 40.0), bar, Edge::Bottom, 300.0, 400.0, work, 12.0);
        assert_eq!(o.x, 1920.0 - 300.0 - 12.0);
        let side = Rect::new(0.0, 0.0, 56.0, 1080.0);
        let o = pop_origin(Rect::new(8.0, 500.0, 40.0, 40.0), side, Edge::Left, 300.0, 200.0, Rect::new(56.0, 0.0, 1864.0, 1080.0), 12.0);
        assert_eq!((o.x, o.y), (68.0, 420.0));
        let top = Rect::new(0.0, 0.0, 1920.0, 48.0);
        let o = pop_origin(Rect::new(900.0, 4.0, 40.0, 40.0), top, Edge::Top, 300.0, 200.0, Rect::new(0.0, 48.0, 1920.0, 1032.0), 12.0);
        assert_eq!(o.y, 60.0);
    }
}
