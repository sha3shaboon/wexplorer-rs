//! What the widgets show, gathered off the UI thread where it takes time:
//!
//! - the system meters, sampled every second on a thread while a system
//!   monitor widget is on screen;
//! - the agenda, from calendar links (fetched through WinHTTP and read
//!   with [`wex_core::ics`]) and from Windows' own calendars when Windows
//!   lets wexplorer read them;
//! - world clocks, through Windows' time zones;
//! - the photo frame's pictures, found in a folder and decoded on a thread.
//!
//! Workers post `WM_WEX_WIDGETS` to the controller window when they have
//! something new.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{FILETIME, HWND, LPARAM, SYSTEMTIME, WPARAM};
use windows::Win32::System::Threading::GetSystemTimes;
use windows::Win32::System::Time::{
    EnumDynamicTimeZoneInformation, GetDynamicTimeZoneInformation, SystemTimeToTzSpecificLocalTimeEx, TzSpecificLocalTimeToSystemTimeEx,
    DYNAMIC_TIME_ZONE_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use wex_core::ics::{self, Calendar, Event};
use wex_core::meters::{Meters, Reading};
use wex_win::gfx::{DecodeFit, DecodedImage};

use super::log;

pub const WM_WEX_WIDGETS: u32 = WM_APP + 0x67;

/// What changed (`wParam` of `WM_WEX_WIDGETS`).
pub const CHANGED_METERS: usize = 1;
pub const CHANGED_AGENDA: usize = 2;
pub const CHANGED_PHOTO: usize = 3;

fn post(to: isize, what: usize) {
    unsafe {
        let _ = PostMessageW(Some(HWND(to as *mut _)), WM_WEX_WIDGETS, WPARAM(what), LPARAM(0));
    }
}

// ---- Time ----

const DAY: i64 = 86_400;

fn civil_of(st: &SYSTEMTIME) -> i64 {
    ics::days_from_civil(st.wYear as i64, st.wMonth as u32, st.wDay as u32) * DAY
        + st.wHour as i64 * 3600
        + st.wMinute as i64 * 60
        + st.wSecond as i64
}

fn system_time(civil: i64) -> SYSTEMTIME {
    let (y, m, d) = ics::civil_from_days(civil.div_euclid(DAY));
    let s = civil.rem_euclid(DAY);
    SYSTEMTIME {
        wYear: y.clamp(1601, 30_827) as u16,
        wMonth: m as u16,
        wDay: d as u16,
        wDayOfWeek: 0,
        wHour: (s / 3600) as u16,
        wMinute: (s / 60 % 60) as u16,
        wSecond: (s % 60) as u16,
        wMilliseconds: 0,
    }
}

fn own_zone() -> DYNAMIC_TIME_ZONE_INFORMATION {
    let mut z = DYNAMIC_TIME_ZONE_INFORMATION::default();
    unsafe {
        GetDynamicTimeZoneInformation(&mut z);
    }
    z
}

/// UTC seconds now.
pub fn utc_now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// A UTC instant as a wall-clock reading in `zone` (the computer's own if None).
pub fn utc_to_zone(utc: i64, zone: Option<&DYNAMIC_TIME_ZONE_INFORMATION>) -> i64 {
    let own;
    let z = match zone {
        Some(z) => z,
        None => {
            own = own_zone();
            &own
        }
    };
    let mut local = SYSTEMTIME::default();
    if unsafe { SystemTimeToTzSpecificLocalTimeEx(Some(z), &system_time(utc), &mut local) }.is_ok() {
        civil_of(&local)
    } else {
        utc
    }
}

/// The computer's wall clock for a UTC instant.
pub fn utc_to_local(utc: i64) -> i64 {
    utc_to_zone(utc, None)
}

/// The UTC instant of a wall-clock reading in the computer's own zone.
pub fn local_to_utc(civil: i64) -> i64 {
    let z = own_zone();
    let mut utc = SYSTEMTIME::default();
    if unsafe { TzSpecificLocalTimeToSystemTimeEx(Some(&z), &system_time(civil), &mut utc) }.is_ok() {
        civil_of(&utc)
    } else {
        civil
    }
}

/// Windows' time zones by key ("Tokyo Standard Time").
fn all_zones() -> HashMap<String, DYNAMIC_TIME_ZONE_INFORMATION> {
    let mut out = HashMap::new();
    for i in 0.. {
        let mut z = DYNAMIC_TIME_ZONE_INFORMATION::default();
        if unsafe { EnumDynamicTimeZoneInformation(i, &mut z) } != 0 {
            break;
        }
        let end = z.TimeZoneKeyName.iter().position(|&c| c == 0).unwrap_or(z.TimeZoneKeyName.len());
        out.insert(String::from_utf16_lossy(&z.TimeZoneKeyName[..end]), z);
    }
    out
}

/// A world clock now.
#[derive(Debug, Clone, PartialEq)]
pub struct ClockNow {
    pub label: String,
    /// Wall-clock seconds there.
    pub civil: i64,
    /// Minutes ahead of your own clock.
    pub ahead_min: i32,
    /// Days ahead of your own date (-1, 0, 1).
    pub ahead_days: i32,
}

impl ClockNow {
    pub fn hms(&self) -> (u32, u32, u32) {
        let s = self.civil.rem_euclid(DAY);
        ((s / 3600) as u32, (s / 60 % 60) as u32, (s % 60) as u32)
    }
}

// ---- Meters ----

struct Sampler {
    want: Arc<AtomicBool>,
    latest: Arc<Mutex<Option<Reading>>>,
}

fn filetime(f: &FILETIME) -> u64 {
    ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64
}

impl Sampler {
    fn start(to: isize) -> Sampler {
        let want = Arc::new(AtomicBool::new(true));
        let latest = Arc::new(Mutex::new(None));
        let (w, l) = (want.clone(), latest.clone());
        let spawned = std::thread::Builder::new().name("meters".into()).spawn(move || {
            let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
            let mut counters: Option<wex_win::perf::Counters> = None;
            let mut last_cpu: Option<(u64, u64)> = None;
            // What a sample costs, in ms: collecting, the disks, the GPUs,
            // the network, the rest; over `n` samples (logged now and then).
            let (mut cost, mut n) = ([0.0f64; 5], 0u32);
            loop {
                if !w.load(Ordering::Relaxed) {
                    // Nothing on screen wants it: drop the counters, idle.
                    counters = None;
                    last_cpu = None;
                    std::thread::sleep(Duration::from_millis(500));
                    continue;
                }
                let t0 = Instant::now();
                let c = counters.get_or_insert_with(wex_win::perf::Counters::new);
                c.collect();
                let t1 = Instant::now();
                let (mut idle, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
                let cpu = if unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.is_ok() {
                    // Kernel time includes idle time.
                    let (busy_total, all) = (filetime(&kernel) + filetime(&user) - filetime(&idle), filetime(&kernel) + filetime(&user));
                    let v = match last_cpu {
                        Some((b, a)) if all > a => (busy_total.saturating_sub(b)) as f32 * 100.0 / (all - a) as f32,
                        _ => 0.0,
                    };
                    last_cpu = Some((busy_total, all));
                    v
                } else {
                    0.0
                };
                let mem = wex_win::perf::memory();
                let t2 = Instant::now();
                let disks = c.disks();
                let t3 = Instant::now();
                let (gpus, _) = c.gpus();
                let t4 = Instant::now();
                let nets = c.nets();
                let t5 = Instant::now();
                let r = Reading {
                    cpu,
                    mem_used: mem.used(),
                    mem_total: mem.total,
                    gpu: (!gpus.is_empty()).then(|| gpus.iter().map(|g| g.util).fold(0.0, f32::max) * 100.0),
                    disk: disks.iter().map(|d| d.active).fold(0.0, f32::max) * 100.0,
                    disk_read: disks.iter().map(|d| d.read as u64).sum(),
                    disk_write: disks.iter().map(|d| d.write as u64).sum(),
                    net_down: nets.iter().map(|n| n.received as u64).sum(),
                    net_up: nets.iter().map(|n| n.sent as u64).sum(),
                };
                *l.lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
                post(to, CHANGED_METERS);
                let ms = |a: Instant, b: Instant| (b - a).as_secs_f64() * 1000.0;
                for (k, v) in [ms(t0, t1), ms(t2, t3), ms(t3, t4), ms(t4, t5), ms(t1, t2)].into_iter().enumerate() {
                    cost[k] += v;
                }
                n += 1;
                if n == 3 || n % 60 == 0 {
                    let a = cost.map(|c| c / n as f64);
                    log::info(&format!(
                        "meters: a sample takes {:.1} ms (collect {:.1}, disks {:.1}, GPUs {:.1}, network {:.1}, CPU and memory {:.1}), over {n}",
                        a.iter().sum::<f64>(),
                        a[0],
                        a[1],
                        a[2],
                        a[3],
                        a[4]
                    ));
                }
                std::thread::sleep(Duration::from_millis(1000));
            }
        });
        if let Err(e) = spawned {
            log::warn(&format!("meters thread: {e}"));
        }
        Sampler { want, latest }
    }
}

// ---- Agenda ----

#[derive(Debug, Clone, Default, PartialEq)]
pub struct AgendaState {
    pub fetching: bool,
    pub fetched: Option<Instant>,
    /// Problems, one line each ("calendar.google.com answered 404").
    pub errors: Vec<String>,
    /// Calendars read (links and Windows' own).
    pub sources: usize,
}

struct AgendaResult {
    generation: u64,
    events: Vec<Event>,
    errors: Vec<String>,
    sources: usize,
}

/// "https://host/path?query" as host and path.
fn split_url(url: &str) -> Option<(String, String)> {
    let rest = url.strip_prefix("https://")?;
    let (host, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    (!host.is_empty()).then(|| (host.to_string(), path.to_string()))
}

fn fetch_link(url: &str) -> Result<String, String> {
    let (host, path) = split_url(url).ok_or_else(|| format!("{url}: only https links are read"))?;
    let mut body = Vec::new();
    let status = super::http::get_with(&host, &path, "Accept: text/calendar\r\n", 32 << 20, 15_000, &mut |b| {
        body.extend_from_slice(b);
        Ok(())
    })?;
    if status != 200 {
        return Err(format!("{host} answered {status}"));
    }
    Ok(String::from_utf8_lossy(&body).into_owned())
}

/// Windows' own calendars (the accounts in Windows' Calendar and Outlook
/// apps): needs Windows to let this program read appointments.
fn windows_events(from: i64, days: i64, calendar: usize) -> Result<Vec<Event>, String> {
    use windows::ApplicationModel::Appointments::{AppointmentManager, AppointmentStoreAccessType};
    use windows::Foundation::{DateTime, TimeSpan};
    // WinRT times: 100 ns ticks since 1601.
    const EPOCH_1601: i64 = 11_644_473_600;
    let store = AppointmentManager::RequestStoreAsync(AppointmentStoreAccessType::AllCalendarsReadOnly)
        .and_then(|op| op.join())
        .map_err(|e| format!("Windows calendars: {}", e.message()))?;
    let start = DateTime { universal_time: (from + EPOCH_1601) * 10_000_000 };
    let span = TimeSpan { duration: days * DAY * 10_000_000 };
    let list =
        store.FindAppointmentsAsync(start, span).and_then(|op| op.join()).map_err(|e| format!("Windows calendars: {}", e.message()))?;
    let mut out = Vec::new();
    for a in list {
        let s = a.StartTime().map(|t| t.universal_time / 10_000_000 - EPOCH_1601).unwrap_or(0);
        let d = a.Duration().map(|t| t.duration / 10_000_000).unwrap_or(0);
        out.push(Event {
            summary: a.Subject().map(|h| h.to_string_lossy()).unwrap_or_default(),
            location: a.Location().map(|h| h.to_string_lossy()).unwrap_or_default(),
            start: s,
            end: s + d,
            all_day: a.AllDay().unwrap_or(false),
            calendar,
        });
    }
    Ok(out)
}

// ---- Photos ----

const PICTURE_EXT: [&str; 8] = ["jpg", "jpeg", "png", "bmp", "gif", "webp", "heic", "tif"];

fn find_pictures(dir: &std::path::Path, depth: u32, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        if out.len() >= 4000 {
            return;
        }
        let p = e.path();
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() {
            let hidden = p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with('.'));
            if depth > 0 && !hidden {
                find_pictures(&p, depth - 1, out);
            }
        } else if p.extension().and_then(|x| x.to_str()).is_some_and(|x| PICTURE_EXT.contains(&x.to_ascii_lowercase().as_str())) {
            out.push(p);
        }
    }
}

/// A stable shuffle (so the frame does not go in name order, but the order
/// holds between restarts).
fn shuffle(v: &mut [PathBuf]) {
    let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
    for i in (1..v.len()).rev() {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        v.swap(i, (seed % (i as u64 + 1)) as usize);
    }
}

/// Pictures decoded on worker threads, waiting to be picked up.
type Decoded = Arc<Mutex<Vec<(PathBuf, Option<DecodedImage>)>>>;

#[derive(Default)]
pub struct Photos {
    pub folder: String,
    pub files: Vec<PathBuf>,
    scanned: Option<Instant>,
    /// Decoded pictures (and the ones being decoded: None).
    decoded: HashMap<PathBuf, Option<DecodedImage>>,
    done: Decoded,
}

impl Photos {
    /// The pictures folder (the config's, else Pictures), scanned again
    /// every ten minutes.
    fn refresh(&mut self, folder: &str) {
        let folder = if folder.trim().is_empty() {
            super::deskitems::known_folder(&windows::Win32::UI::Shell::FOLDERID_Pictures).unwrap_or_default()
        } else {
            wex_win::util::expand_env(folder.trim())
        };
        let stale = self.scanned.is_none_or(|t| t.elapsed() > Duration::from_secs(600));
        if folder == self.folder && !stale {
            return;
        }
        self.folder = folder;
        self.scanned = Some(Instant::now());
        let mut files = Vec::new();
        if !self.folder.is_empty() {
            find_pictures(std::path::Path::new(&self.folder), 2, &mut files);
        }
        files.sort();
        shuffle(&mut files);
        self.files = files;
    }

    /// The picture widget `id` shows now (changing every `minutes`, and
    /// `skip` pictures on when asked for the next).
    pub fn current(&self, id: u32, minutes: u16, skip: usize) -> Option<&PathBuf> {
        if self.files.is_empty() {
            return None;
        }
        let slot = utc_now() / (minutes.max(1) as i64 * 60);
        let i = (slot as usize).wrapping_add(id as usize * 7).wrapping_add(skip) % self.files.len();
        self.files.get(i)
    }

    /// The decoded picture, or None while it decodes (asking for it).
    pub fn picture(&mut self, path: &PathBuf, px: u32, to: isize) -> Option<&DecodedImage> {
        // Pick up decodes that finished.
        let done: Vec<_> = std::mem::take(&mut *self.done.lock().unwrap_or_else(|e| e.into_inner()));
        for (p, img) in done {
            self.decoded.insert(p, img);
        }
        if !self.decoded.contains_key(path) {
            // Keep a few; pictures are big.
            if self.decoded.len() > 6 {
                self.decoded.retain(|_, v| v.is_none());
            }
            self.decoded.insert(path.clone(), None);
            let (p, out) = (path.clone(), self.done.clone());
            log::spawn("wdata", move || {
                let img = wex_win::gfx::decode_image(&p.to_string_lossy(), DecodeFit::Cover(px, px)).ok();
                out.lock().unwrap_or_else(|e| e.into_inner()).push((p, img));
                post(to, CHANGED_PHOTO);
            });
        }
        self.decoded.get(path).and_then(|d| d.as_ref())
    }
}

// ---- All of it ----

#[derive(Default)]
pub struct WidgetData {
    pub meters: Meters,
    sampler: Option<Sampler>,
    pub agenda: Vec<Event>,
    pub agenda_state: AgendaState,
    agenda_generation: u64,
    agenda_asked: Option<(Vec<String>, bool)>,
    agenda_done: Arc<Mutex<Option<AgendaResult>>>,
    zones: Option<HashMap<String, DYNAMIC_TIME_ZONE_INFORMATION>>,
    pub photos: Photos,
    /// The self-test's idle measurement: no sampling, whatever asks for it
    /// (the minute tick asks again).
    held: bool,
}

impl WidgetData {
    /// Stop sampling, or let it start again, until `hold_meters(false)`.
    pub fn hold_meters(&mut self, held: bool) {
        self.held = held;
    }

    /// Sample the meters (while `on`), or let the sampler idle.
    pub fn want_meters(&mut self, on: bool, to: HWND) {
        let on = on && !self.held;
        match &self.sampler {
            Some(s) => s.want.store(on, Ordering::Relaxed),
            None if on => self.sampler = Some(Sampler::start(to.0 as isize)),
            None => {}
        }
    }

    /// Whether the meters are being sampled.
    pub fn meters_on(&self) -> bool {
        self.sampler.as_ref().is_some_and(|s| s.want.load(Ordering::Relaxed))
    }

    pub fn meters_arrived(&mut self) -> bool {
        let r = self.sampler.as_ref().and_then(|s| s.latest.lock().unwrap_or_else(|e| e.into_inner()).take());
        match r {
            Some(r) => {
                self.meters.push(r);
                true
            }
            None => false,
        }
    }

    /// Fetch the agenda again (if `force`, or if the sources changed, or it
    /// is older than `refresh`).
    pub fn refresh_agenda(&mut self, cfg: &wex_core::config::WidgetsConfig, force: bool, to: HWND) {
        let links = cfg.calendar_links();
        let asked = (links.clone(), cfg.windows_calendar);
        let refresh = Duration::from_secs(cfg.calendar_refresh_minutes.clamp(5, 24 * 60) as u64 * 60);
        let stale = self.agenda_state.fetched.is_none_or(|t| t.elapsed() > refresh);
        if self.agenda_state.fetching || !(force || stale || self.agenda_asked.as_ref() != Some(&asked)) {
            return;
        }
        self.agenda_asked = Some(asked);
        self.agenda_generation += 1;
        self.agenda_state.fetching = true;
        let generation = self.agenda_generation;
        let windows_cal = cfg.windows_calendar;
        let out = self.agenda_done.clone();
        let to = to.0 as isize;
        log::spawn("wdata", move || {
            let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
            let t0 = Instant::now();
            let now = utc_now();
            let (from, to_t) = (now - DAY, now + 15 * DAY);
            let mut events = Vec::new();
            let mut errors = Vec::new();
            let mut sources = 0;
            for (i, url) in links.iter().enumerate() {
                match fetch_link(url) {
                    Ok(text) => {
                        let cal = Calendar::parse(&text);
                        sources += 1;
                        events.extend(cal.occurrences(from, to_t, i, &local_to_utc));
                    }
                    Err(e) => errors.push(e),
                }
            }
            if windows_cal {
                match windows_events(from, 16, links.len()) {
                    Ok(v) => {
                        sources += 1;
                        events.extend(v);
                    }
                    Err(e) => {
                        log::info(&e);
                        // Only worth saying when there is nothing else, and
                        // then as what to do about it.
                        if links.is_empty() {
                            errors.push(
                                wex_core::i18n::tr(
                                    "Windows' calendars can't be read here. Add a calendar link (.ics) in Settings › Widgets.",
                                )
                                .to_owned(),
                            );
                        }
                    }
                }
            }
            ics::sort_events(&mut events);
            log::info(&format!(
                "agenda: {} events from {sources} calendars in {:.0} ms{}",
                events.len(),
                t0.elapsed().as_secs_f64() * 1000.0,
                if errors.is_empty() { String::new() } else { format!(" ({})", errors.join("; ")) }
            ));
            *out.lock().unwrap_or_else(|e| e.into_inner()) = Some(AgendaResult { generation, events, errors, sources });
            post(to, CHANGED_AGENDA);
        });
    }

    /// The launch film's agenda: a few sample events today and tomorrow,
    /// held as freshly read so no fetch replaces them while it records.
    pub fn film_agenda(&mut self, cfg: &wex_core::config::WidgetsConfig) {
        let now = utc_now();
        let hour = 3600;
        let at = |h: i64, len: i64, summary: &str, location: &str| Event {
            summary: summary.to_owned(),
            location: location.to_owned(),
            start: now + h * hour,
            end: now + (h + len) * hour,
            all_day: false,
            calendar: 0,
        };
        self.agenda = vec![
            at(1, 1, "Design review", "Studio"),
            at(3, 1, "Lunch with Sam", "Corner café"),
            at(26, 2, "Farmers' market", "Town square"),
        ];
        self.agenda_asked = Some((cfg.calendar_links(), cfg.windows_calendar));
        self.agenda_generation += 1;
        self.agenda_state = AgendaState { fetching: false, fetched: Some(Instant::now()), errors: Vec::new(), sources: 1 };
    }

    pub fn agenda_arrived(&mut self) -> bool {
        let Some(r) = self.agenda_done.lock().unwrap_or_else(|e| e.into_inner()).take() else { return false };
        if r.generation != self.agenda_generation {
            return false;
        }
        self.agenda = r.events;
        self.agenda_state = AgendaState { fetching: false, fetched: Some(Instant::now()), errors: r.errors, sources: r.sources };
        true
    }

    /// The world clocks now.
    pub fn clocks(&mut self, list: &str) -> Vec<ClockNow> {
        let (clocks, _) = wex_core::worldclock::parse_list(list);
        let zones = self.zones.get_or_insert_with(all_zones);
        let now = utc_now();
        let mine = utc_to_local(now);
        clocks
            .into_iter()
            .filter_map(|c| {
                let z = zones.get(&c.zone)?;
                let civil = utc_to_zone(now, Some(z));
                let ahead = civil - mine;
                Some(ClockNow {
                    label: c.label,
                    civil,
                    ahead_min: (ahead as f64 / 60.0).round() as i32,
                    ahead_days: (civil.div_euclid(DAY) - mine.div_euclid(DAY)) as i32,
                })
            })
            .collect()
    }

    /// Look at the pictures folder again on the next refresh.
    pub fn photos_folder_changed(&mut self) {
        self.photos.scanned = None;
    }

    pub fn refresh_photos(&mut self, folder: &str) {
        self.photos.refresh(folder);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls() {
        assert_eq!(split_url("https://example.com/a/b.ics?x=1"), Some(("example.com".into(), "/a/b.ics?x=1".into())));
        assert_eq!(split_url("https://example.com"), Some(("example.com".into(), "/".into())));
        assert_eq!(split_url("http://example.com/x"), None);
    }

    #[test]
    fn civil_round_trip() {
        let t = ics::days_from_civil(2026, 12, 26) * DAY + 13 * 3600 + 5 * 60 + 9;
        assert_eq!(civil_of(&system_time(t)), t);
    }
}
