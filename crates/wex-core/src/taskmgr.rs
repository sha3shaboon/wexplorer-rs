//! Task Manager's model: processes sampled over time turned into rates,
//! grouped as Windows groups them (apps, background processes, Windows
//! processes), sorted and filtered; history for the performance graphs;
//! users; startup entries; and the window's layout.
//!
//! The Windows side (`wex-taskmgr`) reads the system and draws; everything
//! that can be worked out without the OS is here, and tested.

use crate::i18n::{tr, tx};
use std::collections::{HashMap, HashSet, VecDeque};

use crate::Rect;

/// Samples a graph keeps (one a tick: a minute at the normal speed).
pub const HISTORY: usize = 60;

// ---- Samples and rates ----

/// One process as read from the system at one moment.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProcSample {
    pub pid: u32,
    pub ppid: u32,
    /// The image name ("notepad.exe").
    pub name: String,
    pub session: u32,
    pub threads: u32,
    pub handles: u32,
    /// Kernel and user time so far, in 100 ns units.
    pub cpu_time: u64,
    /// The private working set (what Windows' Task Manager calls memory).
    pub private_ws: u64,
    pub working_set: u64,
    /// Committed private bytes.
    pub commit: u64,
    /// Bytes read, written and otherwise transferred so far.
    pub io_bytes: u64,
    /// When the process started (FILETIME): a pid can be used again.
    pub created: u64,
    /// Every thread is suspended (a suspended Store app).
    pub suspended: bool,
}

/// Every process at one moment.
#[derive(Debug, Clone, Default)]
pub struct Sample {
    /// Seconds on a monotonic clock.
    pub at: f64,
    pub procs: Vec<ProcSample>,
    /// Logical processors.
    pub cpus: usize,
}

/// A process with its rates over the last interval.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProcStat {
    pub p: ProcSample,
    /// Share of the whole machine's processor time, 0..1.
    pub cpu: f32,
    /// Bytes a second of I/O.
    pub disk: f64,
    /// Share of the busiest GPU engine, 0..1 (filled in by the caller).
    pub gpu: f32,
}

/// The rates between two samples: processes new since `prev` show no rate
/// yet (nothing to compare with).
pub fn rates(prev: Option<&Sample>, cur: &Sample) -> Vec<ProcStat> {
    let before: HashMap<(u32, u64), &ProcSample> =
        prev.map(|s| s.procs.iter().map(|p| ((p.pid, p.created), p)).collect()).unwrap_or_default();
    let dt = prev.map(|s| cur.at - s.at).unwrap_or(0.0);
    let cpus = cur.cpus.max(1) as f64;
    cur.procs
        .iter()
        .map(|p| {
            let (mut cpu, mut disk) = (0.0f32, 0.0f64);
            if dt > 0.0 {
                if let Some(b) = before.get(&(p.pid, p.created)) {
                    let busy = p.cpu_time.saturating_sub(b.cpu_time) as f64 / 1e7;
                    cpu = (busy / (dt * cpus)).clamp(0.0, 1.0) as f32;
                    disk = p.io_bytes.saturating_sub(b.io_bytes) as f64 / dt;
                }
            }
            ProcStat { p: p.clone(), cpu, disk, gpu: 0.0 }
        })
        .collect()
}

/// Processor use from two readings of (idle, kernel, user) times, 0..1.
/// Kernel time includes idle time, as `GetSystemTimes` reports it.
pub fn cpu_busy(prev: (u64, u64, u64), cur: (u64, u64, u64)) -> f32 {
    let idle = cur.0.saturating_sub(prev.0) as f64;
    let total = (cur.1.saturating_sub(prev.1) + cur.2.saturating_sub(prev.2)) as f64;
    if total <= 0.0 {
        0.0
    } else {
        (1.0 - idle / total).clamp(0.0, 1.0) as f32
    }
}

/// A rate from two counter readings `dt` seconds apart.
pub fn rate(prev: u64, cur: u64, dt: f64) -> f64 {
    if dt <= 0.0 {
        0.0
    } else {
        cur.saturating_sub(prev) as f64 / dt
    }
}

// ---- Grouping ----

/// The Processes page's sections.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Section {
    Apps,
    Background,
    Windows,
}

impl Section {
    pub const ALL: [Section; 3] = [Section::Apps, Section::Background, Section::Windows];

    pub fn title(self) -> &'static str {
        match self {
            Section::Apps => tr("Apps"),
            Section::Background => tr("Background processes"),
            Section::Windows => tr("Windows processes"),
        }
    }
}

/// What the system says about a process beyond its numbers.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Meta {
    /// What to call it: the file description, a window's title, or
    /// "Service Host: …" (empty: the image name).
    pub title: String,
    /// The full path of its image, if it could be read.
    pub path: String,
    pub publisher: String,
    /// It has a window on the taskbar.
    pub app: bool,
}

/// Image names that are part of Windows itself, wherever they run from.
const WINDOWS_NAMES: [&str; 22] = [
    "system",
    "registry",
    "memory compression",
    "secure system",
    "smss.exe",
    "csrss.exe",
    "wininit.exe",
    "winlogon.exe",
    "services.exe",
    "lsass.exe",
    "lsaiso.exe",
    "svchost.exe",
    "dwm.exe",
    "fontdrvhost.exe",
    "spoolsv.exe",
    "sihost.exe",
    "ctfmon.exe",
    "conhost.exe",
    "dllhost.exe",
    "runtimebroker.exe",
    "wudfhost.exe",
    "searchindexer.exe",
];

/// Which section a process belongs in.
pub fn section_of(p: &ProcSample, m: &Meta, system_root: &str) -> Section {
    if m.app {
        return Section::Apps;
    }
    let name = p.name.to_ascii_lowercase();
    if p.pid <= 4 || WINDOWS_NAMES.contains(&name.as_str()) {
        return Section::Windows;
    }
    let root = system_root.trim_end_matches('\\').to_ascii_lowercase();
    let path = m.path.to_ascii_lowercase();
    let in_system =
        !root.is_empty() && (path.starts_with(&format!("{root}\\system32\\")) || path.starts_with(&format!("{root}\\syswow64\\")));
    if in_system && p.session == 0 {
        Section::Windows
    } else {
        Section::Background
    }
}

/// What a row adds up to.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Totals {
    pub cpu: f32,
    pub memory: u64,
    pub disk: f64,
    pub gpu: f32,
}

impl Totals {
    fn add(&mut self, s: &ProcStat) {
        self.cpu += s.cpu;
        self.memory += s.p.private_ws;
        self.disk += s.disk;
        self.gpu = self.gpu.max(s.gpu);
    }
}

/// A row of the Processes page: one app (with its helper processes), or one
/// process.
#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub section: Section,
    /// The first process (the app's, or the oldest of its kind).
    pub root: u32,
    pub title: String,
    /// Indexes into the stats, the root first.
    pub members: Vec<usize>,
    pub totals: Totals,
    /// Every member is suspended.
    pub suspended: bool,
}

impl Group {
    /// A stable key for remembering whether it is expanded.
    pub fn key(&self, stats: &[ProcStat]) -> (u32, u64) {
        let p = &stats[self.members[0]].p;
        (p.pid, p.created)
    }
}

/// Group processes as Windows' Task Manager does: an app with the processes
/// it started that run the same program (a browser's tabs) or have no window
/// of their own; background processes with the others of the same program
/// started by them; Windows processes one a row.
pub fn group(stats: &[ProcStat], meta: &dyn Fn(&ProcSample) -> Meta, system_root: &str) -> Vec<Group> {
    let metas: Vec<Meta> = stats.iter().map(|s| meta(&s.p)).collect();
    let sections: Vec<Section> = stats.iter().zip(&metas).map(|(s, m)| section_of(&s.p, m, system_root)).collect();
    let by_pid: HashMap<u32, usize> = stats.iter().enumerate().map(|(i, s)| (s.p.pid, i)).collect();
    // A process's parent, if it is still running and started before it
    // (pids are reused).
    let parent = |i: usize| -> Option<usize> {
        let p = &stats[i].p;
        let &j = by_pid.get(&p.ppid)?;
        (j != i && stats[j].p.created <= p.created).then_some(j)
    };
    let same_program = |a: usize, b: usize| {
        let (ma, mb) = (&metas[a], &metas[b]);
        if !ma.path.is_empty() && !mb.path.is_empty() {
            ma.path.eq_ignore_ascii_case(&mb.path)
        } else {
            stats[a].p.name.eq_ignore_ascii_case(&stats[b].p.name)
        }
    };
    // Each process joins the group of the nearest ancestor it belongs with.
    let mut owner: Vec<usize> = (0..stats.len()).collect();
    let mut order: Vec<usize> = (0..stats.len()).collect();
    // Parents before children, so an owner is settled before it is used.
    order.sort_by_key(|&i| (stats[i].p.created, stats[i].p.pid));
    for &i in &order {
        if sections[i] == Section::Windows || sections[i] == Section::Apps {
            continue;
        }
        let mut at = i;
        let mut hops = 0;
        while let Some(j) = parent(at) {
            hops += 1;
            if hops > 64 {
                break;
            }
            let o = owner[j];
            let joins = match sections[o] {
                // An app keeps its helpers, whatever they run.
                Section::Apps => true,
                Section::Background => same_program(o, i),
                Section::Windows => false,
            };
            if joins {
                owner[i] = o;
                break;
            }
            at = j;
        }
    }
    let mut groups: Vec<Group> = Vec::new();
    let mut index: HashMap<usize, usize> = HashMap::new();
    for &i in &order {
        let o = owner[i];
        let gi = match index.get(&o) {
            Some(&g) => g,
            None => {
                let m = &metas[o];
                let title = if m.title.trim().is_empty() { stats[o].p.name.clone() } else { m.title.clone() };
                groups.push(Group {
                    section: sections[o],
                    root: stats[o].p.pid,
                    title,
                    members: Vec::new(),
                    totals: Totals::default(),
                    suspended: true,
                });
                index.insert(o, groups.len() - 1);
                groups.len() - 1
            }
        };
        let g = &mut groups[gi];
        if o == i {
            g.members.insert(0, i);
        } else {
            g.members.push(i);
        }
        g.totals.add(&stats[i]);
        g.suspended &= stats[i].p.suspended;
    }
    groups
}

// ---- Sorting and filtering ----

/// A value to sort by.
#[derive(Debug, Clone, PartialEq)]
pub enum Key {
    Text(String),
    Num(f64),
}

fn cmp_key(a: &Key, b: &Key) -> std::cmp::Ordering {
    match (a, b) {
        (Key::Num(x), Key::Num(y)) => x.partial_cmp(y).unwrap_or(std::cmp::Ordering::Equal),
        (Key::Text(x), Key::Text(y)) => natural(x, y),
        (Key::Num(_), Key::Text(_)) => std::cmp::Ordering::Less,
        (Key::Text(_), Key::Num(_)) => std::cmp::Ordering::Greater,
    }
}

/// Case-insensitive, with runs of digits compared as numbers ("svchost 2"
/// before "svchost 10").
pub fn natural(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(c), Some(d)) if c.is_ascii_digit() && d.is_ascii_digit() => {
                let mut na = String::new();
                while let Some(&c) = x.peek().filter(|c| c.is_ascii_digit()) {
                    na.push(c);
                    x.next();
                }
                let mut nb = String::new();
                while let Some(&d) = y.peek().filter(|c| c.is_ascii_digit()) {
                    nb.push(d);
                    y.next();
                }
                let (ta, tb) = (na.trim_start_matches('0'), nb.trim_start_matches('0'));
                let o = ta.len().cmp(&tb.len()).then_with(|| ta.cmp(tb));
                if o != Ordering::Equal {
                    return o;
                }
            }
            (Some(c), Some(d)) => {
                let o = c.to_lowercase().cmp(d.to_lowercase());
                if o != Ordering::Equal {
                    return o;
                }
                x.next();
                y.next();
            }
        }
    }
}

/// The order of `keys` (stable; ties keep their place).
pub fn order(keys: &[Key], descending: bool) -> Vec<usize> {
    let mut idx: Vec<usize> = (0..keys.len()).collect();
    idx.sort_by(|&a, &b| {
        let o = cmp_key(&keys[a], &keys[b]);
        if descending {
            o.reverse()
        } else {
            o
        }
    });
    idx
}

/// Whether a row matches what was typed in the search box: any word of the
/// query in any field (case ignored), or the pid.
pub fn matches(query: &str, fields: &[&str], pid: Option<u32>) -> bool {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    if let (Some(pid), Ok(n)) = (pid, q.parse::<u32>()) {
        if pid == n {
            return true;
        }
    }
    fields.iter().any(|f| f.to_lowercase().contains(&q))
}

/// The Processes page's columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProcCol {
    Name,
    Status,
    Cpu,
    Memory,
    Disk,
    Gpu,
}

/// One line of the Processes page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Line {
    /// "Apps (5)".
    Header(Section, usize),
    /// A group (index), and whether it has members to show.
    Group(usize, bool),
    /// A member process of a group: (group, index into its members).
    Member(usize, usize),
}

/// The lines to show: sections in order (when grouping by type), groups in
/// the sort order, expanded groups' processes under them; filtered.
pub fn lines(
    groups: &[Group],
    stats: &[ProcStat],
    expanded: &HashSet<(u32, u64)>,
    sort: (ProcCol, bool),
    query: &str,
    by_type: bool,
) -> Vec<Line> {
    let key = |g: &Group| -> Key {
        match sort.0 {
            ProcCol::Name => Key::Text(g.title.clone()),
            ProcCol::Status => Key::Num(g.suspended as u8 as f64),
            ProcCol::Cpu => Key::Num(g.totals.cpu as f64),
            ProcCol::Memory => Key::Num(g.totals.memory as f64),
            ProcCol::Disk => Key::Num(g.totals.disk),
            ProcCol::Gpu => Key::Num(g.totals.gpu as f64),
        }
    };
    let shown = |g: &Group| g.members.iter().any(|&i| matches(query, &[&g.title, &stats[i].p.name], Some(stats[i].p.pid)));
    let sections: Vec<Option<Section>> = if by_type { Section::ALL.iter().map(|s| Some(*s)).collect() } else { vec![None] };
    let mut out = Vec::new();
    for sec in sections {
        let picked: Vec<usize> = (0..groups.len()).filter(|&i| sec.is_none_or(|s| groups[i].section == s) && shown(&groups[i])).collect();
        if picked.is_empty() {
            continue;
        }
        if let Some(s) = sec {
            out.push(Line::Header(s, picked.len()));
        }
        let keys: Vec<Key> = picked.iter().map(|&i| key(&groups[i])).collect();
        for k in order(&keys, sort.1) {
            let gi = picked[k];
            let g = &groups[gi];
            let many = g.members.len() > 1;
            out.push(Line::Group(gi, many));
            if many && expanded.contains(&g.key(stats)) {
                out.extend((0..g.members.len()).map(|m| Line::Member(gi, m)));
            }
        }
    }
    out
}

// ---- Formatting ----

/// "0%", "0.4%", "12%".
pub fn fmt_pct(v: f32) -> String {
    let p = v * 100.0;
    if p < 0.05 {
        "0%".into()
    } else if p < 10.0 {
        format!("{p:.1}%")
    } else {
        format!("{:.0}%", p.min(100.0))
    }
}

/// Memory as Task Manager shows it: "12.3 MB", "1.4 GB".
pub fn fmt_mem(bytes: u64) -> String {
    let mb = bytes as f64 / 1_048_576.0;
    if mb < 0.05 {
        "0 MB".into()
    } else if mb < 1000.0 {
        format!("{mb:.1} MB")
    } else {
        format!("{:.1} GB", mb / 1024.0)
    }
}

/// A size: "512 KB", "3.2 GB", "1.8 TB".
pub fn fmt_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = bytes as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 || v >= 100.0 {
        format!("{v:.0} {}", UNITS[u])
    } else {
        format!("{v:.1} {}", UNITS[u])
    }
}

/// Disk throughput: "0 MB/s", "0.1 MB/s", "45.2 MB/s".
pub fn fmt_disk(bytes_per_sec: f64) -> String {
    let mb = bytes_per_sec / 1_048_576.0;
    if mb < 0.05 {
        "0 MB/s".into()
    } else {
        format!("{mb:.1} MB/s")
    }
}

/// A transfer rate in bits: "0 Kbps", "840 Kbps", "12.4 Mbps", "1.1 Gbps".
pub fn fmt_bits(bytes_per_sec: f64) -> String {
    let b = bytes_per_sec * 8.0;
    if b < 1e6 {
        format!("{:.0} Kbps", b / 1e3)
    } else if b < 1e9 {
        format!("{:.1} Mbps", b / 1e6)
    } else {
        format!("{:.2} Gbps", b / 1e9)
    }
}

/// Up time as "d:hh:mm:ss".
pub fn fmt_uptime(secs: u64) -> String {
    let (d, h, m, s) = (secs / 86400, secs / 3600 % 24, secs / 60 % 60, secs % 60);
    format!("{d}:{h:02}:{m:02}:{s:02}")
}

/// A clock speed: "2.90 GHz", "800 MHz".
pub fn fmt_mhz(mhz: u32) -> String {
    if mhz >= 1000 {
        format!("{:.2} GHz", mhz as f64 / 1000.0)
    } else {
        format!("{mhz} MHz")
    }
}

/// Thousands separated: "123,456".
pub fn fmt_count(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// How strongly a cell is shaded for a value (0..1 of what counts as a lot):
/// nothing for idle, then rising quickly so busy processes stand out.
pub fn heat(v: f64) -> f32 {
    if v <= 0.001 {
        0.0
    } else {
        (v.sqrt() as f32).clamp(0.08, 1.0)
    }
}

// ---- History ----

/// A graph's recent values, oldest first.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Series {
    vals: VecDeque<f64>,
}

impl Series {
    pub fn push(&mut self, v: f64) {
        if self.vals.len() == HISTORY {
            self.vals.pop_front();
        }
        self.vals.push_back(v);
    }

    pub fn last(&self) -> f64 {
        self.vals.back().copied().unwrap_or(0.0)
    }

    pub fn len(&self) -> usize {
        self.vals.len()
    }

    pub fn is_empty(&self) -> bool {
        self.vals.is_empty()
    }

    pub fn max(&self) -> f64 {
        self.vals.iter().copied().fold(0.0, f64::max)
    }

    pub fn values(&self) -> impl Iterator<Item = f64> + '_ {
        self.vals.iter().copied()
    }

    /// The points of a graph of it in `r` with `top` at the top: the newest
    /// on the right edge, one step per sample of the full history.
    pub fn points(&self, r: Rect, top: f64) -> Vec<(f32, f32)> {
        let step = r.w / (HISTORY - 1) as f32;
        let n = self.vals.len();
        let top = if top > 0.0 { top } else { 1.0 };
        self.vals
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let x = r.right() - (n - 1 - i) as f32 * step;
                let y = r.bottom() - ((v / top).clamp(0.0, 1.0) as f32) * r.h;
                (x, y)
            })
            .collect()
    }
}

/// A round top for a graph of rates: the next of 1, 2, 5 × 10ⁿ above the
/// largest value (and at least `floor`).
pub fn nice_top(max: f64, floor: f64) -> f64 {
    let v = max.max(floor);
    if v <= 0.0 {
        return 1.0;
    }
    let mag = 10f64.powf(v.log10().floor());
    for k in [1.0, 2.0, 5.0, 10.0] {
        if k * mag >= v {
            return k * mag;
        }
    }
    10.0 * mag
}

// ---- Users ----

/// One signed-in user's line on the Users page.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UserLine {
    pub session: u32,
    pub name: String,
    /// "Active", "Disconnected".
    pub state: String,
    pub totals: Totals,
    pub processes: usize,
}

/// Add the processes up by session, for the sessions given as
/// (id, user, state).
pub fn users(stats: &[ProcStat], sessions: &[(u32, String, String)]) -> Vec<UserLine> {
    sessions
        .iter()
        .filter(|(_, name, _)| !name.is_empty())
        .map(|(id, name, state)| {
            let mut u = UserLine { session: *id, name: name.clone(), state: state.clone(), ..Default::default() };
            for s in stats.iter().filter(|s| s.p.session == *id) {
                u.totals.add(s);
                u.processes += 1;
            }
            u
        })
        .collect()
}

// ---- Startup apps ----

/// The `StartupApproved` value that turns an entry on or off (`when`: the
/// FILETIME it was turned off, recorded as Windows does).
pub fn approved_value(enabled: bool, when: u64) -> [u8; 12] {
    let mut v = [0u8; 12];
    v[0] = if enabled { 0x02 } else { 0x03 };
    if !enabled {
        v[4..12].copy_from_slice(&when.to_le_bytes());
    }
    v
}

/// "Registry (current user)" and the like, for where an entry comes from.
pub fn source_label(s: crate::startup::Source) -> &'static str {
    use crate::startup::Source::*;
    match s {
        MachineRunOnce | UserRunOnce => tx("Runs once"),
        MachineRun | MachineRun32 => tx("Registry (all users)"),
        UserRun => tx("Registry (you)"),
        CommonStartupFolder => tx("Startup folder (all users)"),
        UserStartupFolder => tx("Startup folder (you)"),
    }
}

/// A command line's program ("C:\\x\\y.exe" from "\"C:\\x\\y.exe\" -min").
pub fn program_of(command: &str) -> String {
    let c = command.trim();
    if let Some(rest) = c.strip_prefix('"') {
        return rest.split('"').next().unwrap_or("").to_string();
    }
    // Unquoted: up to the first ".exe" (paths with spaces), else the first word.
    let lower = c.to_ascii_lowercase();
    if let Some(i) = lower.find(".exe") {
        return c[..i + 4].to_string();
    }
    c.split_whitespace().next().unwrap_or("").to_string()
}

// ---- Settings ----

/// How often the numbers are read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Speed {
    High,
    #[default]
    Normal,
    Low,
    Paused,
}

impl Speed {
    pub const ALL: [Speed; 4] = [Speed::High, Speed::Normal, Speed::Low, Speed::Paused];

    pub fn parse(s: &str) -> Speed {
        match s.trim().to_ascii_lowercase().as_str() {
            "high" => Speed::High,
            "low" => Speed::Low,
            "paused" => Speed::Paused,
            _ => Speed::Normal,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Speed::High => "high",
            Speed::Normal => "normal",
            Speed::Low => "low",
            Speed::Paused => "paused",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Speed::High => tr("High (twice a second)"),
            Speed::Normal => tr("Normal (every second)"),
            Speed::Low => tr("Low (every 4 seconds)"),
            Speed::Paused => tr("Paused"),
        }
    }

    /// Milliseconds between readings (None: paused).
    pub fn interval_ms(self) -> Option<u32> {
        match self {
            Speed::High => Some(500),
            Speed::Normal => Some(1000),
            Speed::Low => Some(4000),
            Speed::Paused => None,
        }
    }
}

// ---- Pages and layout ----

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Page {
    #[default]
    Processes,
    Performance,
    Startup,
    Users,
    Details,
    Services,
}

impl Page {
    pub const ALL: [Page; 6] = [Page::Processes, Page::Performance, Page::Startup, Page::Users, Page::Details, Page::Services];

    pub fn title(self) -> &'static str {
        match self {
            Page::Processes => tr("Processes"),
            Page::Performance => tr("Performance"),
            Page::Startup => tr("Startup apps"),
            Page::Users => tr("Users"),
            Page::Details => tr("Details"),
            Page::Services => tr("Services"),
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Page::Processes => "processes",
            Page::Performance => "performance",
            Page::Startup => "startup",
            Page::Users => "users",
            Page::Details => "details",
            Page::Services => "services",
        }
    }

    pub fn parse(s: &str) -> Page {
        Page::ALL.into_iter().find(|p| p.key().eq_ignore_ascii_case(s.trim())).unwrap_or_default()
    }

    pub fn icon(self) -> char {
        use crate::symbols as s;
        match self {
            Page::Processes => s::GRID_VIEW,
            Page::Performance => s::MONITORING,
            Page::Startup => s::ROCKET_LAUNCH,
            Page::Users => s::GROUP,
            Page::Details => s::LIST,
            Page::Services => s::SETTINGS_APPLICATIONS,
        }
    }
}

/// The rail's width.
pub const RAIL_W: f32 = 232.0;
/// The title bar's height.
pub const TOP_H: f32 = 60.0;
pub const GAP: f32 = 10.0;
pub const PANEL_R: f32 = 28.0;
/// The panel's inner margin.
pub const PAD: f32 = 24.0;
/// The page title's block above a table.
pub const HEAD_H: f32 = 72.0;
pub const HEADER_ROW: f32 = 40.0;
pub const ROW: f32 = 36.0;

/// Where things are, for the window's size.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Frame {
    pub w: f32,
    pub h: f32,
    /// The app's name and icon at the top of the rail.
    pub brand: Rect,
    /// One per page.
    pub nav: Vec<Rect>,
    /// Settings, at the rail's foot.
    pub settings: Rect,
    pub search: Rect,
    /// Run new task, and the page's main action (End task...).
    pub actions: [Rect; 2],
    /// "Run as administrator", when not elevated.
    pub elevate: Rect,
    /// Minimize, maximize, close.
    pub caption: [Rect; 3],
    pub panel: Rect,
    /// The page's title line.
    pub head: Rect,
    /// The table's column titles.
    pub header: Rect,
    /// The scrolling rows.
    pub body: Rect,
}

pub fn frame(w: f32, h: f32, elevated: bool) -> Frame {
    let rail = RAIL_W.min(w * 0.3).round().max(64.0);
    let mut f = Frame { w, h, ..Default::default() };
    f.brand = Rect::new(12.0, 10.0, rail - 24.0, 44.0);
    let row = ((h - 80.0 - 70.0) / Page::ALL.len() as f32).clamp(34.0, 44.0).floor();
    f.nav = (0..Page::ALL.len()).map(|i| Rect::new(12.0, 76.0 + i as f32 * row, rail - 24.0, row - 4.0)).collect();
    f.settings = Rect::new(12.0, (h - 56.0).max(76.0 + Page::ALL.len() as f32 * row), rail - 24.0, 42.0);
    for (k, r) in f.caption.iter_mut().enumerate() {
        *r = Rect::new(w - GAP - (3 - k) as f32 * 42.0 + 4.0, 13.0, 34.0, 34.0);
    }
    let right = f.caption[0].x - 12.0;
    let mut x = right;
    if !elevated {
        f.elevate = Rect::new(x - 168.0, 12.0, 168.0, 36.0);
        x = f.elevate.x - 8.0;
    }
    f.actions[1] = Rect::new(x - 112.0, 12.0, 112.0, 36.0);
    f.actions[0] = Rect::new(f.actions[1].x - 8.0 - 136.0, 12.0, 136.0, 36.0);
    f.search = Rect::new(rail, 10.0, (f.actions[0].x - 16.0 - rail).clamp(0.0, 420.0), 40.0);
    f.panel = Rect::new(rail, TOP_H, (w - rail - GAP).max(0.0), (h - TOP_H - GAP).max(0.0));
    let p = f.panel;
    f.head = Rect::new(p.x + PAD, p.y + 14.0, (p.w - 2.0 * PAD).max(0.0), HEAD_H - 24.0);
    f.header = Rect::new(p.x + 12.0, p.y + HEAD_H, (p.w - 24.0).max(0.0), HEADER_ROW);
    f.body = Rect::new(p.x + 12.0, f.header.bottom(), (p.w - 24.0).max(0.0), (p.bottom() - f.header.bottom() - 12.0).max(0.0));
    f
}

/// A table column: how wide it wants to be, and whether it takes the
/// space left over.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColSpec {
    pub width: f32,
    pub flex: bool,
    /// Numbers sit at the right.
    pub right: bool,
}

/// The columns' (x, width) across `r`: fixed columns at their widths,
/// the flexible ones sharing what is left (down to three quarters of the
/// width they ask for). Columns that still do not fit, from the right,
/// are left out (width 0 at the right edge).
pub fn columns(r: Rect, specs: &[ColSpec]) -> Vec<(f32, f32)> {
    let need = |n: usize| -> f32 { specs[..n].iter().map(|c| if c.flex { c.width * 0.75 } else { c.width }).sum() };
    let mut n = specs.len();
    while n > 1 && need(n) > r.w {
        n -= 1;
    }
    let shown = &specs[..n];
    let fixed: f32 = shown.iter().filter(|c| !c.flex).map(|c| c.width).sum();
    let flex_n = shown.iter().filter(|c| c.flex).count().max(1) as f32;
    let spare = (r.w - fixed).max(0.0);
    let mut x = r.x;
    specs
        .iter()
        .enumerate()
        .map(|(i, c)| {
            if i >= n {
                return (r.right(), 0.0);
            }
            let w = if c.flex { (spare / flex_n).max(c.width * 0.75) } else { c.width };
            let at = (x, w);
            x += w;
            at
        })
        .collect()
}

/// The first row and how many show, for a list of `n` rows of `row` height
/// scrolled by `scroll` in a view `h` high.
pub fn visible(n: usize, row: f32, scroll: f32, h: f32) -> (usize, usize) {
    if n == 0 || row <= 0.0 {
        return (0, 0);
    }
    let first = ((scroll / row).floor().max(0.0) as usize).min(n);
    let count = (((h + scroll - first as f32 * row) / row).ceil().max(0.0) as usize).min(n - first);
    (first, count)
}

/// The performance page's devices on the left, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Device {
    #[default]
    Cpu,
    Memory,
    Disk(usize),
    Net(usize),
    Gpu(usize),
}

/// Rects for the stats under a graph: `n` blocks in rows of `per_row`.
pub fn stat_grid(r: Rect, n: usize, per_row: usize, row_h: f32) -> Vec<Rect> {
    let per = per_row.max(1);
    let w = r.w / per as f32;
    (0..n).map(|i| Rect::new(r.x + (i % per) as f32 * w, r.y + (i / per) as f32 * row_h, w, row_h)).collect()
}

/// A grid for one small graph a logical processor: as square as fits.
pub fn core_grid(r: Rect, n: usize, gap: f32) -> Vec<Rect> {
    if n == 0 {
        return Vec::new();
    }
    let mut cols = (n as f32).sqrt().ceil() as usize;
    // Wide areas take more columns than rows.
    while cols < n && (r.w / cols as f32) > 1.8 * (r.h / n.div_ceil(cols) as f32) {
        cols += 1;
    }
    let rows = n.div_ceil(cols);
    let cw = (r.w - gap * (cols - 1) as f32) / cols as f32;
    let ch = (r.h - gap * (rows - 1) as f32) / rows as f32;
    (0..n).map(|i| Rect::new(r.x + (i % cols) as f32 * (cw + gap), r.y + (i / cols) as f32 * (ch + gap), cw, ch)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proc(pid: u32, ppid: u32, name: &str, created: u64) -> ProcSample {
        ProcSample { pid, ppid, name: name.into(), created, session: 1, ..Default::default() }
    }

    fn stat(p: ProcSample) -> ProcStat {
        ProcStat { p, ..Default::default() }
    }

    #[test]
    fn rates_compare_the_same_process_only() {
        let mut a = proc(10, 1, "a.exe", 5);
        a.cpu_time = 0;
        a.io_bytes = 1000;
        let prev = Sample { at: 1.0, procs: vec![a.clone(), proc(11, 1, "b.exe", 6)], cpus: 2 };
        let mut a2 = a.clone();
        a2.cpu_time = 10_000_000; // one second of one processor
        a2.io_bytes = 3000;
        // Pid 11 is a new process now (created later): no rate yet.
        let mut b2 = proc(11, 1, "c.exe", 9);
        b2.cpu_time = 50_000_000;
        let cur = Sample { at: 2.0, procs: vec![a2, b2], cpus: 2 };
        let r = rates(Some(&prev), &cur);
        assert!((r[0].cpu - 0.5).abs() < 1e-6, "{}", r[0].cpu);
        assert!((r[0].disk - 2000.0).abs() < 1e-6);
        assert_eq!(r[1].cpu, 0.0);
        assert!(rates(None, &cur).iter().all(|s| s.cpu == 0.0));
    }

    #[test]
    fn processor_use_counts_idle_inside_kernel_time() {
        // 100 of kernel (60 of it idle) and 50 of user: 90 of 150 busy.
        assert!((cpu_busy((0, 0, 0), (60, 100, 50)) - 0.6).abs() < 1e-6);
        assert_eq!(cpu_busy((5, 5, 5), (5, 5, 5)), 0.0);
        assert_eq!(rate(10, 30, 2.0), 10.0);
        assert_eq!(rate(30, 10, 2.0), 0.0);
    }

    #[test]
    fn sections_follow_windows_and_the_system_folder() {
        let m = |path: &str, app: bool| Meta { path: path.into(), app, ..Default::default() };
        let mut p = proc(500, 4, "svchost.exe", 1);
        p.session = 0;
        assert_eq!(section_of(&p, &m(r"C:\Windows\System32\svchost.exe", false), r"C:\Windows"), Section::Windows);
        let tool = proc(600, 1, "updater.exe", 1);
        assert_eq!(section_of(&tool, &m(r"C:\Program Files\X\updater.exe", false), r"C:\Windows"), Section::Background);
        assert_eq!(section_of(&tool, &m(r"C:\Program Files\X\updater.exe", true), r"C:\Windows"), Section::Apps);
        let mut sys_tool = proc(700, 1, "audiodg.exe", 1);
        sys_tool.session = 0;
        assert_eq!(section_of(&sys_tool, &m(r"C:\WINDOWS\system32\audiodg.exe", false), r"C:\Windows\"), Section::Windows);
        sys_tool.session = 1;
        assert_eq!(section_of(&sys_tool, &m(r"C:\WINDOWS\system32\audiodg.exe", false), r"C:\Windows"), Section::Background);
        assert_eq!(section_of(&proc(4, 0, "System", 0), &Meta::default(), ""), Section::Windows);
    }

    #[test]
    fn apps_keep_their_helpers_and_programs_their_copies() {
        let stats = vec![
            stat(proc(100, 1, "browser.exe", 10)),
            stat(proc(101, 100, "browser.exe", 11)),
            stat(proc(102, 100, "crashpad.exe", 12)),
            stat(proc(200, 1, "agent.exe", 20)),
            stat(proc(201, 200, "agent.exe", 21)),
            stat(proc(202, 200, "other.exe", 22)),
            // A reused pid: "parent" 100 started after it, so not its parent.
            stat(proc(300, 100, "old.exe", 5)),
        ];
        let meta = |p: &ProcSample| Meta {
            title: if p.pid == 100 { "Browser".into() } else { String::new() },
            path: format!(r"C:\Apps\{}", p.name),
            app: p.pid == 100,
            ..Default::default()
        };
        let g = group(&stats, &meta, r"C:\Windows");
        let find = |root: u32| g.iter().find(|x| x.root == root).unwrap();
        let browser = find(100);
        assert_eq!(browser.section, Section::Apps);
        assert_eq!(browser.title, "Browser");
        assert_eq!(browser.members, vec![0, 1, 2]);
        assert_eq!(find(200).members, vec![3, 4]);
        assert_eq!(find(202).members, vec![5]);
        assert_eq!(find(300).members, vec![6]);
        assert_eq!(find(300).title, "old.exe");
        assert_eq!(g.len(), 4);
    }

    #[test]
    fn lines_sort_within_sections_and_expand() {
        let mut stats = vec![
            stat(proc(100, 1, "a.exe", 1)),
            stat(proc(101, 100, "a.exe", 2)),
            stat(proc(200, 1, "b.exe", 3)),
            stat(proc(300, 1, "c.exe", 4)),
        ];
        stats[2].cpu = 0.5;
        stats[3].cpu = 0.2;
        let meta = |p: &ProcSample| Meta { path: format!(r"C:\{}", p.name), app: p.pid == 300, ..Default::default() };
        let g = group(&stats, &meta, r"C:\Windows");
        let mut exp = HashSet::new();
        let l = lines(&g, &stats, &exp, (ProcCol::Cpu, true), "", true);
        assert_eq!(l[0], Line::Header(Section::Apps, 1));
        assert!(matches!(l[1], Line::Group(_, false)));
        assert_eq!(l[2], Line::Header(Section::Background, 2));
        // b (50%) before a (0%), and a has a member to show.
        let Line::Group(first, _) = l[3] else { panic!() };
        assert_eq!(g[first].root, 200);
        let Line::Group(second, many) = l[4] else { panic!() };
        assert!(many);
        exp.insert(g[second].key(&stats));
        let l2 = lines(&g, &stats, &exp, (ProcCol::Cpu, true), "", true);
        assert_eq!(l2.len(), l.len() + 2);
        // Filtering by pid finds a member's group.
        let f = lines(&g, &stats, &exp, (ProcCol::Name, false), "101", true);
        assert_eq!(f[0], Line::Header(Section::Background, 1));
        // Without grouping by type there are no headers.
        assert!(lines(&g, &stats, &exp, (ProcCol::Name, false), "", false).iter().all(|l| !matches!(l, Line::Header(..))));
    }

    #[test]
    fn natural_order_counts_numbers() {
        let keys: Vec<Key> = ["svchost 10", "Svchost 2", "alpha", "svchost 02x"].iter().map(|s| Key::Text(s.to_string())).collect();
        let o = order(&keys, false);
        let sorted: Vec<&str> = o.iter().map(|&i| if let Key::Text(t) = &keys[i] { t.as_str() } else { "" }).collect();
        assert_eq!(sorted, vec!["alpha", "Svchost 2", "svchost 02x", "svchost 10"]);
        assert_eq!(order(&[Key::Num(1.0), Key::Num(3.0), Key::Num(2.0)], true), vec![1, 2, 0]);
    }

    #[test]
    fn search_matches_words_and_pids() {
        assert!(matches("", &["x"], None));
        assert!(matches("NOTE", &["notepad.exe"], Some(5)));
        assert!(matches("42", &["foo"], Some(42)));
        assert!(!matches("43", &["foo"], Some(42)));
    }

    #[test]
    fn numbers_read_as_task_manager_writes_them() {
        assert_eq!(fmt_pct(0.0003), "0%");
        assert_eq!(fmt_pct(0.004), "0.4%");
        assert_eq!(fmt_pct(0.123), "12%");
        assert_eq!(fmt_mem(12 * 1_048_576 + 300_000), "12.3 MB");
        assert_eq!(fmt_mem(1536 * 1_048_576), "1.5 GB");
        assert_eq!(fmt_size(512 * 1024), "512 KB");
        assert_eq!(fmt_size(3 * 1024 * 1024 * 1024 + 200 * 1024 * 1024), "3.2 GB");
        assert_eq!(fmt_disk(0.0), "0 MB/s");
        assert_eq!(fmt_disk(1_572_864.0), "1.5 MB/s");
        assert_eq!(fmt_bits(105_000.0), "840 Kbps");
        assert_eq!(fmt_bits(1_550_000.0), "12.4 Mbps");
        assert_eq!(fmt_uptime(93_784), "1:02:03:04");
        assert_eq!(fmt_mhz(2904), "2.90 GHz");
        assert_eq!(fmt_mhz(800), "800 MHz");
        assert_eq!(fmt_count(1234567), "1,234,567");
        assert_eq!(fmt_count(999), "999");
        assert_eq!(heat(0.0), 0.0);
        assert!(heat(0.01) >= 0.08 && heat(0.25) == 0.5);
    }

    #[test]
    fn series_keep_a_minute_and_draw_right_aligned() {
        let mut s = Series::default();
        for i in 0..(HISTORY + 5) {
            s.push(i as f64);
        }
        assert_eq!(s.len(), HISTORY);
        assert_eq!(s.last(), (HISTORY + 4) as f64);
        let mut t = Series::default();
        t.push(0.0);
        t.push(1.0);
        let pts = t.points(Rect::new(0.0, 0.0, 590.0, 100.0), 1.0);
        assert_eq!(pts, vec![(580.0, 100.0), (590.0, 0.0)]);
        assert_eq!(nice_top(0.0, 0.0), 1.0);
        assert_eq!(nice_top(130.0, 0.0), 200.0);
        assert_eq!(nice_top(3.0, 10.0), 10.0);
        assert_eq!(nice_top(4_100_000.0, 0.0), 5_000_000.0);
    }

    #[test]
    fn users_add_up_their_sessions() {
        let mut a = stat(proc(1, 0, "a", 0));
        a.p.private_ws = 100;
        a.cpu = 0.25;
        let mut b = stat(proc(2, 0, "b", 0));
        b.p.private_ws = 50;
        let mut c = stat(proc(3, 0, "c", 0));
        c.p.session = 0;
        let u = users(&[a, b, c], &[(1, "Ana".into(), "Active".into()), (0, String::new(), "Disconnected".into())]);
        assert_eq!(u.len(), 1);
        assert_eq!(u[0].processes, 2);
        assert_eq!(u[0].totals.memory, 150);
        assert_eq!(u[0].totals.cpu, 0.25);
    }

    #[test]
    fn startup_values_and_programs() {
        let off = approved_value(false, 0x0102030405060708);
        assert!(crate::startup::is_disabled(Some(&off)));
        assert_eq!(&off[4..], &[8, 7, 6, 5, 4, 3, 2, 1]);
        assert!(!crate::startup::is_disabled(Some(&approved_value(true, 7))));
        assert_eq!(program_of(r#""C:\Program Files\A\a.exe" -min"#), r"C:\Program Files\A\a.exe");
        assert_eq!(program_of(r"C:\Program Files\B\b.exe /background"), r"C:\Program Files\B\b.exe");
        assert_eq!(program_of("rundll32 x.dll,Run"), "rundll32");
    }

    #[test]
    fn settings_and_pages_parse() {
        assert_eq!(Speed::parse("LOW"), Speed::Low);
        assert_eq!(Speed::parse("bogus"), Speed::Normal);
        assert_eq!(Speed::Paused.interval_ms(), None);
        assert_eq!(Page::parse("services"), Page::Services);
        assert_eq!(Page::parse("nope"), Page::Processes);
        for p in Page::ALL {
            assert_eq!(Page::parse(p.key()), p);
        }
    }

    #[test]
    fn frame_fits_and_leaves_room_to_elevate() {
        let f = frame(1100.0, 720.0, false);
        assert_eq!(f.nav.len(), Page::ALL.len());
        assert!(f.elevate.w > 0.0 && f.elevate.right() <= f.caption[0].x);
        assert!(f.actions[1].right() <= f.elevate.x);
        assert!(f.search.right() <= f.actions[0].x, "{:?} {:?}", f.search, f.actions[0]);
        assert!(f.body.bottom() <= f.panel.bottom());
        let e = frame(1100.0, 720.0, true);
        assert_eq!(e.elevate.w, 0.0);
        assert!(e.actions[1].right() <= e.caption[0].x);
    }

    #[test]
    fn columns_share_the_spare_width() {
        let specs = [
            ColSpec { width: 200.0, flex: true, right: false },
            ColSpec { width: 80.0, flex: false, right: true },
            ColSpec { width: 100.0, flex: false, right: true },
        ];
        let c = columns(Rect::new(10.0, 0.0, 500.0, 10.0), &specs);
        assert_eq!(c, vec![(10.0, 320.0), (330.0, 80.0), (410.0, 100.0)]);
        // Narrower: the flexible column gives up a quarter, then the last
        // columns are left out.
        let n = columns(Rect::new(0.0, 0.0, 340.0, 10.0), &specs);
        assert_eq!(n, vec![(0.0, 160.0), (160.0, 80.0), (240.0, 100.0)]);
        let m = columns(Rect::new(0.0, 0.0, 300.0, 10.0), &specs);
        assert_eq!(m, vec![(0.0, 220.0), (220.0, 80.0), (300.0, 0.0)]);
    }

    #[test]
    fn visible_rows_cover_the_view() {
        assert_eq!(visible(0, 36.0, 0.0, 300.0), (0, 0));
        assert_eq!(visible(100, 36.0, 0.0, 360.0), (0, 10));
        assert_eq!(visible(100, 36.0, 40.0, 360.0), (1, 11));
        assert_eq!(visible(5, 36.0, 0.0, 360.0), (0, 5));
    }

    #[test]
    fn grids_hold_every_item() {
        let g = core_grid(Rect::new(0.0, 0.0, 800.0, 400.0), 8, 4.0);
        assert_eq!(g.len(), 8);
        assert!(g.iter().all(|r| r.right() <= 800.01 && r.bottom() <= 400.01));
        // Wide: more columns than rows.
        assert!(g[3].y == 0.0);
        let s = stat_grid(Rect::new(0.0, 0.0, 300.0, 100.0), 5, 3, 40.0);
        assert_eq!(s[4], Rect::new(100.0, 40.0, 100.0, 40.0));
    }
}
