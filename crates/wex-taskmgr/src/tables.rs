//! The table pages (processes, details, services, startup apps, users) as
//! plain rows of text: built from the latest tick, sorted and filtered, then
//! drawn and hit-tested the same way whatever the page.

use std::collections::{HashMap, HashSet};
use wex_core::i18n::{tr, tr_fmt};

use wex_core::taskmgr::{self as tm, ColSpec, Key, Line, Page, ProcCol, Section};

use crate::sys::{self, ProcInfo, Tick};

/// What a row stands for (what a selection or an action is about).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Item {
    /// A section's title on the Processes page.
    Section(Section),
    /// A row of the Processes page (its first process).
    Group {
        pid: u32,
        created: u64,
    },
    /// One process (a group's member, or a Details row).
    Proc {
        pid: u32,
        created: u64,
    },
    Service(String),
    /// (source label, name).
    Startup(String, String),
    User(u32),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Cell {
    pub text: String,
    /// How strongly it is shaded (busy), 0..1.
    pub heat: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub item: Item,
    pub cells: Vec<Cell>,
    /// Indent level (a group's members are 1).
    pub depth: u8,
    /// Some(expanded) when it has members to show.
    pub expander: Option<bool>,
    /// The program whose icon it shows.
    pub icon: String,
    /// Greyed (suspended, stopped, off).
    pub dim: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Col {
    pub title: &'static str,
    pub spec: ColSpec,
    /// What sums the column up in its title ("12%" CPU in all).
    pub total: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Table {
    pub cols: Vec<Col>,
    pub rows: Vec<Row>,
}

fn col(title: &'static str, width: f32, flex: bool, right: bool) -> Col {
    Col { title, spec: ColSpec { width, flex, right }, total: String::new() }
}

fn cell(text: impl Into<String>) -> Cell {
    Cell { text: text.into(), heat: 0.0 }
}

fn hot(text: impl Into<String>, heat: f32) -> Cell {
    Cell { text: text.into(), heat }
}

/// What a table needs besides the tick.
pub struct Inputs<'a> {
    pub query: &'a str,
    /// (column, descending) for the page.
    pub sort: (usize, bool),
    pub expanded: &'a HashSet<(u32, u64)>,
    pub by_type: bool,
    pub startup: &'a [sys::startup::StartupApp],
}

pub const PROC_COLS: [ProcCol; 6] = [ProcCol::Name, ProcCol::Status, ProcCol::Cpu, ProcCol::Memory, ProcCol::Disk, ProcCol::Gpu];

/// The title shown for a process: its description, else its image name.
pub fn title_of(p: &tm::ProcSample, info: Option<&ProcInfo>, services: &HashMap<u32, Vec<String>>) -> String {
    if p.name.eq_ignore_ascii_case("svchost.exe") {
        if let Some(names) = services.get(&p.pid) {
            return match names.len() {
                1 => tr_fmt("Service Host: {name}", &[("name", &names[0])]),
                n => tr_fmt("Service Host: {name} (+{more})", &[("name", &names[0]), ("more", &(n - 1))]),
            };
        }
    }
    match info {
        Some(i) if !i.description.is_empty() => i.description.clone(),
        _ => p.name.clone(),
    }
}

pub fn services_by_pid(t: &Tick) -> HashMap<u32, Vec<String>> {
    let mut m: HashMap<u32, Vec<String>> = HashMap::new();
    for s in t.services.iter().filter(|s| s.pid != 0) {
        m.entry(s.pid).or_default().push(s.display.clone());
    }
    m
}

/// The Processes page's groups for a tick.
pub fn groups(t: &Tick) -> Vec<tm::Group> {
    let services = services_by_pid(t);
    let root = sys::system_root();
    let meta = |p: &tm::ProcSample| {
        let info = t.info.get(&(p.pid, p.created));
        let win = t.windows.get(&p.pid);
        tm::Meta {
            title: match win {
                // An app is named by its description (its window's title says what it shows).
                Some(_) => info.map(|i| i.description.clone()).filter(|d| !d.is_empty()).unwrap_or_else(|| title_of(p, info, &services)),
                None => title_of(p, info, &services),
            },
            path: info.map(|i| i.path.clone()).unwrap_or_default(),
            publisher: info.map(|i| i.company.clone()).unwrap_or_default(),
            app: win.is_some(),
        }
    };
    tm::group(&t.stats, &meta, &root)
}

fn mem_heat(bytes: u64, total: u64) -> f32 {
    if total == 0 {
        0.0
    } else {
        tm::heat(bytes as f64 / total as f64 * 6.0)
    }
}

fn disk_heat(bps: f64) -> f32 {
    tm::heat(bps / (20.0 * 1_048_576.0))
}

pub fn processes(t: &Tick, groups: &[tm::Group], i: &Inputs) -> Table {
    let total_mem = t.mem.total;
    let used = t.mem.used();
    let disk: f64 = t.stats.iter().map(|s| s.disk).sum();
    let gpu = t.gpus.iter().map(|g| g.util).fold(0.0, f32::max);
    let mut cols = vec![
        col(tr("Name"), 260.0, true, false),
        col(tr("Status"), 120.0, false, false),
        col("CPU", 84.0, false, true),
        col(tr("Memory"), 104.0, false, true),
        col(tr("Disk"), 96.0, false, true),
        col("GPU", 76.0, false, true),
    ];
    cols[2].total = tm::fmt_pct(t.cpu);
    cols[3].total = if total_mem > 0 { format!("{:.0}%", used as f64 / total_mem as f64 * 100.0) } else { String::new() };
    cols[4].total = tm::fmt_disk(disk);
    cols[5].total = tm::fmt_pct(gpu);
    let sort = (PROC_COLS.get(i.sort.0).copied().unwrap_or(ProcCol::Name), i.sort.1);
    let lines = tm::lines(groups, &t.stats, i.expanded, sort, i.query, i.by_type);
    let mut rows = Vec::with_capacity(lines.len());
    for l in lines {
        match l {
            Line::Header(s, n) => rows.push(Row {
                item: Item::Section(s),
                cells: vec![cell(format!("{} ({n})", s.title()))],
                depth: 0,
                expander: None,
                icon: String::new(),
                dim: false,
            }),
            Line::Group(gi, many) => {
                let g = &groups[gi];
                let root = &t.stats[g.members[0]].p;
                let info = t.info.get(&(root.pid, root.created));
                let hung = t.windows.get(&root.pid).is_some_and(|w| w.hung);
                let status = if hung {
                    tr("Not responding")
                } else if g.suspended {
                    tr("Suspended")
                } else {
                    ""
                };
                let name = if many { format!("{} ({})", g.title, g.members.len()) } else { g.title.clone() };
                rows.push(Row {
                    item: Item::Group { pid: root.pid, created: root.created },
                    cells: vec![
                        cell(name),
                        cell(status),
                        hot(tm::fmt_pct(g.totals.cpu), tm::heat(g.totals.cpu as f64)),
                        hot(tm::fmt_mem(g.totals.memory), mem_heat(g.totals.memory, total_mem)),
                        hot(tm::fmt_disk(g.totals.disk), disk_heat(g.totals.disk)),
                        hot(tm::fmt_pct(g.totals.gpu), tm::heat(g.totals.gpu as f64)),
                    ],
                    depth: 0,
                    expander: many.then(|| i.expanded.contains(&(root.pid, root.created))),
                    icon: info.map(|i| i.path.clone()).unwrap_or_default(),
                    dim: g.suspended,
                });
            }
            Line::Member(gi, m) => {
                let s = &t.stats[groups[gi].members[m]];
                let info = t.info.get(&(s.p.pid, s.p.created));
                let services = HashMap::new();
                rows.push(Row {
                    item: Item::Proc { pid: s.p.pid, created: s.p.created },
                    cells: vec![
                        cell(title_of(&s.p, info, &services)),
                        cell(if s.p.suspended { tr("Suspended") } else { "" }),
                        hot(tm::fmt_pct(s.cpu), tm::heat(s.cpu as f64)),
                        hot(tm::fmt_mem(s.p.private_ws), mem_heat(s.p.private_ws, total_mem)),
                        hot(tm::fmt_disk(s.disk), disk_heat(s.disk)),
                        hot(tm::fmt_pct(s.gpu), tm::heat(s.gpu as f64)),
                    ],
                    depth: 1,
                    expander: None,
                    icon: info.map(|i| i.path.clone()).unwrap_or_default(),
                    dim: s.p.suspended,
                });
            }
        }
    }
    Table { cols, rows }
}

/// Sort and filter rows that carry their sort keys.
/// A row with its sort keys and the words a search looks in.
type Built = (Row, Vec<Key>, Vec<String>);

fn finish(cols: Vec<Col>, mut rows: Vec<Built>, i: &Inputs, pid_col: Option<usize>) -> Table {
    rows.retain(|(r, _, words)| {
        let pid = pid_col.and_then(|c| r.cells.get(c)).and_then(|c| c.text.parse::<u32>().ok());
        let fields: Vec<&str> = words.iter().map(|s| s.as_str()).collect();
        tm::matches(i.query, &fields, pid)
    });
    let keys: Vec<Key> = rows.iter().map(|(_, k, _)| k.get(i.sort.0).cloned().unwrap_or(Key::Num(0.0))).collect();
    let order = tm::order(&keys, i.sort.1);
    let mut taken: Vec<Option<Built>> = rows.into_iter().map(Some).collect();
    Table { cols, rows: order.into_iter().filter_map(|k| taken[k].take().map(|r| r.0)).collect() }
}

pub fn details(t: &Tick, i: &Inputs) -> Table {
    let cols = vec![
        col(tr("Name"), 200.0, true, false),
        col("PID", 76.0, false, true),
        col(tr("Status"), 112.0, false, false),
        col(tr("User name"), 140.0, false, false),
        col("CPU", 70.0, false, true),
        col(tr("Memory"), 112.0, false, true),
        col(tr("Architecture"), 108.0, false, false),
        col(tr("Description"), 200.0, true, false),
    ];
    let rows = t
        .stats
        .iter()
        .map(|s| {
            let info = t.info.get(&(s.p.pid, s.p.created)).cloned().unwrap_or_default();
            let status = if t.windows.get(&s.p.pid).is_some_and(|w| w.hung) {
                tr("Not responding")
            } else if s.p.suspended {
                tr("Suspended")
            } else {
                tr("Running")
            };
            let row = Row {
                item: Item::Proc { pid: s.p.pid, created: s.p.created },
                cells: vec![
                    cell(&s.p.name),
                    cell(s.p.pid.to_string()),
                    cell(status),
                    cell(&info.user),
                    hot(format!("{:02}", (s.cpu * 100.0).round() as u32), tm::heat(s.cpu as f64)),
                    hot(format!("{} K", tm::fmt_count(s.p.private_ws / 1024)), 0.0),
                    cell(&info.arch),
                    cell(&info.description),
                ],
                depth: 0,
                expander: None,
                icon: info.path.clone(),
                dim: s.p.suspended,
            };
            let keys = vec![
                Key::Text(s.p.name.clone()),
                Key::Num(s.p.pid as f64),
                Key::Text(status.into()),
                Key::Text(info.user.clone()),
                Key::Num(s.cpu as f64),
                Key::Num(s.p.private_ws as f64),
                Key::Text(info.arch.clone()),
                Key::Text(info.description.clone()),
            ];
            let words = vec![s.p.name.clone(), info.description, info.company, info.user];
            (row, keys, words)
        })
        .collect();
    finish(cols, rows, i, Some(1))
}

pub fn services(t: &Tick, i: &Inputs) -> Table {
    let cols = vec![
        col(tr("Name"), 180.0, true, false),
        col("PID", 76.0, false, true),
        col(tr("Description"), 260.0, true, false),
        col(tr("Status"), 104.0, false, false),
        col(tr("Startup"), 104.0, false, false),
        col(tr("Group"), 150.0, false, false),
    ];
    let rows = t
        .services
        .iter()
        .map(|s| {
            let pid = if s.pid != 0 { s.pid.to_string() } else { String::new() };
            let row = Row {
                item: Item::Service(s.name.clone()),
                cells: vec![cell(&s.name), cell(pid), cell(&s.display), cell(tr(s.state)), cell(tr(s.start)), cell(&s.group)],
                depth: 0,
                expander: None,
                icon: String::new(),
                dim: !s.running,
            };
            let keys = vec![
                Key::Text(s.name.clone()),
                Key::Num(s.pid as f64),
                Key::Text(s.display.clone()),
                Key::Text(s.state.into()),
                Key::Text(s.start.into()),
                Key::Text(s.group.clone()),
            ];
            (row, keys, vec![s.name.clone(), s.display.clone(), s.group.clone()])
        })
        .collect();
    finish(cols, rows, i, Some(1))
}

pub fn startup(i: &Inputs) -> Table {
    let cols = vec![
        col(tr("Name"), 240.0, true, false),
        col(tr("Publisher"), 200.0, true, false),
        col(tr("Status"), 104.0, false, false),
        col(tr("Started from"), 210.0, false, false),
    ];
    let rows = i
        .startup
        .iter()
        .map(|a| {
            let source = a.source.map(tm::source_label).unwrap_or("");
            let status = if a.enabled { tr("Enabled") } else { tr("Disabled") };
            let row = Row {
                item: Item::Startup(source.to_string(), a.name.clone()),
                cells: vec![cell(&a.title), cell(&a.publisher), cell(status), cell(tr(source))],
                depth: 0,
                expander: None,
                icon: a.program.clone(),
                dim: !a.enabled,
            };
            let keys = vec![Key::Text(a.title.clone()), Key::Text(a.publisher.clone()), Key::Text(status.into()), Key::Text(source.into())];
            (row, keys, vec![a.title.clone(), a.name.clone(), a.publisher.clone(), a.command.clone()])
        })
        .collect();
    finish(cols, rows, i, None)
}

pub fn users(t: &Tick, i: &Inputs) -> Table {
    let cols = vec![
        col(tr("User"), 240.0, true, false),
        col(tr("Status"), 130.0, false, false),
        col("CPU", 84.0, false, true),
        col(tr("Memory"), 110.0, false, true),
        col(tr("Disk"), 96.0, false, true),
        col(tr("Processes"), 100.0, false, true),
    ];
    let total = t.mem.total;
    let rows = tm::users(&t.stats, &t.sessions)
        .into_iter()
        .map(|u| {
            let row = Row {
                item: Item::User(u.session),
                cells: vec![
                    cell(tr_fmt("{name} (session {n})", &[("name", &u.name), ("n", &u.session)])),
                    cell(user_state(&u.state)),
                    hot(tm::fmt_pct(u.totals.cpu), tm::heat(u.totals.cpu as f64)),
                    hot(tm::fmt_mem(u.totals.memory), mem_heat(u.totals.memory, total)),
                    hot(tm::fmt_disk(u.totals.disk), disk_heat(u.totals.disk)),
                    cell(u.processes.to_string()),
                ],
                depth: 0,
                expander: None,
                icon: String::new(),
                dim: u.state != "Active",
            };
            let keys = vec![
                Key::Text(u.name.clone()),
                Key::Text(u.state.clone()),
                Key::Num(u.totals.cpu as f64),
                Key::Num(u.totals.memory as f64),
                Key::Num(u.totals.disk),
                Key::Num(u.processes as f64),
            ];
            (row, keys, vec![u.name.clone()])
        })
        .collect();
    finish(cols, rows, i, None)
}

/// The table for a page (None for Performance).
pub fn build(page: Page, t: &Tick, groups: &[tm::Group], i: &Inputs) -> Option<Table> {
    Some(match page {
        Page::Processes => processes(t, groups, i),
        Page::Details => details(t, i),
        Page::Services => services(t, i),
        Page::Startup => startup(i),
        Page::Users => users(t, i),
        Page::Performance => return None,
    })
}

/// Which way a column sorts first: numbers biggest first, text A to Z.
pub fn first_descending(t: &Table, c: usize) -> bool {
    t.cols.get(c).is_some_and(|c| c.spec.right)
}

/// A session's state as the person reads it (kept in English for sorting
/// and dimming).
fn user_state(s: &str) -> &str {
    match s {
        "Active" => tr("Active"),
        "Connected" => tr("Connected"),
        "Disconnected" => tr("Disconnected"),
        other => other,
    }
}
