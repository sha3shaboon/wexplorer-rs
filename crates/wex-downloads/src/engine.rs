//! The downloader: threads that fetch parts of files and write them in
//! place, independent of how HTTP is spoken ([`Transport`]), so the same
//! code runs over WinHTTP in the app and over a fake server in the tests.
//!
//! A new download first asks for the whole file with `Range: bytes=0-`.
//! A server that answers 206 takes ranges: the file is split between
//! connections, the first carrying on with that answer, and a connection
//! that finishes takes half of the largest part still going. A server that
//! answers 200 gets one connection. Each part's progress is kept in the
//! saved list, so a paused, failed or interrupted download goes on from
//! there, if the server still has the same file.

use std::collections::HashMap;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use wex_core::downloads::{self as dl, Bucket, Download, List, Meter, Origin, Policy, Segment, State, Validator, PART_EXT};

/// One request.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Req {
    pub url: String,
    /// Bytes from, to (inclusive); `None` for the whole file.
    pub range: Option<(u64, Option<u64>)>,
    pub referrer: String,
    pub user_agent: String,
    pub cookies: String,
}

/// What the server answered, before the body.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Head {
    pub status: u16,
    /// Where redirects ended.
    pub final_url: String,
    pub content_length: Option<u64>,
    pub content_range: Option<String>,
    pub etag: String,
    pub last_modified: String,
    pub disposition: Option<String>,
    pub mime: String,
}

pub trait Body: Send {
    /// Bytes into `buf`; 0 at the end.
    fn read(&mut self, buf: &mut [u8]) -> Result<usize, String>;
}

pub trait Transport: Send + Sync {
    fn open(&self, req: &Req) -> Result<(Head, Box<dyn Body>), String>;
}

/// What the app hears.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// Something about this download changed (state, name, size).
    Changed(u64),
    Finished {
        id: u64,
        path: String,
        size: u64,
    },
    Failed {
        id: u64,
        error: String,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    /// Where new downloads go.
    pub dir: String,
    pub connections: u32,
    pub policy: Policy,
    /// Bytes a second for all downloads; 0: no limit.
    pub limit: u64,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { dir: String::new(), connections: 8, policy: Policy { max_active: 3, window: None }, limit: 0 }
    }
}

/// How to add a download.
#[derive(Debug, Clone, Default)]
pub struct Add {
    pub dir: Option<String>,
    /// A name to use instead of the server's.
    pub name: Option<String>,
    pub referrer: String,
    pub user_agent: String,
    pub cookies: String,
    pub origin: Origin,
    /// Added paused (waits for Resume).
    pub paused: bool,
}

/// Bytes read per call; under [`dl::MIN_STEAL`], so a part split while a
/// chunk is being written never overlaps it.
const CHUNK: usize = 64 * 1024;
/// Waits between tries when a connection fails; giving up after the last.
const RETRY: [u64; 8] = [1, 2, 4, 8, 15, 30, 30, 30];

/// A running download's controls.
struct Job {
    stop: Arc<AtomicBool>,
    /// Which parts have a connection.
    busy: Vec<bool>,
    /// Connections alive.
    workers: usize,
    file: Option<Arc<File>>,
    /// The address the parts are fetched from this time.
    url: String,
    /// Why it stopped, set by the first connection that gave up.
    error: Option<String>,
    /// Pause rather than queue when the connections are gone.
    then: State,
}

struct Shared {
    list: Mutex<List>,
    jobs: Mutex<HashMap<u64, Job>>,
    meters: Mutex<HashMap<u64, Meter>>,
    bucket: Mutex<Bucket>,
    settings: Mutex<Settings>,
    transport: Arc<dyn Transport>,
    store: Option<PathBuf>,
    notify: Box<dyn Fn(Event) + Send + Sync>,
    start: Instant,
    /// Retry waits are this many times shorter (the tests).
    fast: bool,
}

#[derive(Clone)]
pub struct Engine {
    s: Arc<Shared>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Write `buf` at `off` without moving a shared position.
fn write_at(f: &File, mut off: u64, mut buf: &[u8]) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::FileExt;
        while !buf.is_empty() {
            let n = f.seek_write(buf, off)?;
            if n == 0 {
                return Err(std::io::ErrorKind::WriteZero.into());
            }
            buf = &buf[n..];
            off += n as u64;
        }
        Ok(())
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileExt;
        let _ = &mut off;
        let _ = &mut buf;
        f.write_all_at(buf, off)
    }
}

pub fn part_path(d: &Download) -> PathBuf {
    Path::new(&d.dir).join(format!("{}{PART_EXT}", d.name))
}

pub fn final_path(d: &Download) -> PathBuf {
    Path::new(&d.dir).join(&d.name)
}

impl Engine {
    /// `store`: the saved list (read now, written by [`Engine::save`]).
    pub fn new(
        transport: Arc<dyn Transport>,
        settings: Settings,
        store: Option<PathBuf>,
        notify: Box<dyn Fn(Event) + Send + Sync>,
    ) -> Self {
        let list = store.as_ref().and_then(|p| std::fs::read_to_string(p).ok()).map(|t| List::parse(&t)).unwrap_or_default();
        let limit = settings.limit as f64;
        Engine {
            s: Arc::new(Shared {
                list: Mutex::new(list),
                jobs: Mutex::new(HashMap::new()),
                meters: Mutex::new(HashMap::new()),
                bucket: Mutex::new(Bucket::new(limit, 0.0)),
                settings: Mutex::new(settings),
                transport,
                store,
                notify,
                start: Instant::now(),
                fast: false,
            }),
        }
    }

    #[cfg(test)]
    fn new_fast(
        transport: Arc<dyn Transport>,
        settings: Settings,
        store: Option<PathBuf>,
        notify: Box<dyn Fn(Event) + Send + Sync>,
    ) -> Self {
        let mut e = Self::new(transport, settings, store, notify);
        Arc::get_mut(&mut e.s).unwrap().fast = true;
        e
    }

    fn now(&self) -> f64 {
        self.s.start.elapsed().as_secs_f64()
    }

    pub fn settings(&self) -> Settings {
        lock(&self.s.settings).clone()
    }

    pub fn set_settings(&self, st: Settings) {
        lock(&self.s.bucket).set_rate(st.limit as f64);
        *lock(&self.s.settings) = st;
    }

    /// Every download, as now.
    pub fn snapshot(&self) -> Vec<Download> {
        lock(&self.s.list).items.clone()
    }

    pub fn get(&self, id: u64) -> Option<Download> {
        lock(&self.s.list).get(id).cloned()
    }

    /// Bytes a second, smoothed.
    pub fn speed(&self, id: u64) -> f64 {
        lock(&self.s.meters).get(&id).map_or(0.0, Meter::speed)
    }

    /// Write the list to its file (through a temporary file, so a crash
    /// mid-write keeps the old one).
    pub fn save(&self) {
        let Some(p) = &self.s.store else { return };
        let text = lock(&self.s.list).to_toml();
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let tmp = p.with_extension("tmp");
        if std::fs::write(&tmp, text).is_ok() {
            let _ = std::fs::rename(&tmp, p);
        }
    }

    fn emit(&self, e: Event) {
        (self.s.notify)(e);
    }

    /// Queue `url`; the same address already waiting or running gives that
    /// one. `None` for an address that isn't HTTP(S).
    pub fn add(&self, url: &str, a: Add) -> Option<u64> {
        if !dl::can_fetch(url) {
            return None;
        }
        let id = {
            let mut l = lock(&self.s.list);
            if let Some(id) = l.pending_with(url) {
                return Some(id);
            }
            let dir = a.dir.clone().unwrap_or_else(|| lock(&self.s.settings).dir.clone());
            let mut d = Download::new(0, url, &dir, a.origin, unix_now());
            d.referrer = a.referrer.clone();
            d.user_agent = a.user_agent.clone();
            d.cookies = a.cookies.clone();
            if let Some(n) = &a.name {
                d.name = dl::sanitize_name(n);
            }
            if a.paused {
                d.state = State::Paused;
            }
            l.add(d)
        };
        self.emit(Event::Changed(id));
        self.save();
        Some(id)
    }

    /// Start what the queue and the schedule allow; stop what the schedule
    /// doesn't. Call it every second or so, with the local time of day.
    pub fn tick(&self, minute: u32) {
        let policy = lock(&self.s.settings).policy;
        let items = self.snapshot();
        for id in policy.to_stop(&items, minute) {
            self.halt(id, State::Queued);
        }
        for id in policy.to_start(&items, minute) {
            self.start(id);
        }
        let now = self.now();
        let mut m = lock(&self.s.meters);
        for d in items.iter().filter(|d| d.state == State::Running) {
            m.entry(d.id).or_default().sample(now, d.done_bytes());
        }
        m.retain(|id, _| items.iter().any(|d| d.id == *id && d.state == State::Running));
    }

    pub fn pause(&self, id: u64) {
        let st = self.get(id).map(|d| d.state);
        match st {
            Some(State::Running) => self.halt(id, State::Paused),
            Some(State::Queued) => self.set_state(id, State::Paused),
            _ => {}
        }
    }

    /// Paused or failed: back in the queue.
    pub fn resume(&self, id: u64) {
        let ok = {
            let mut l = lock(&self.s.list);
            match l.get_mut(id) {
                Some(d) if matches!(d.state, State::Paused | State::Failed) => {
                    d.state = State::Queued;
                    d.error.clear();
                    true
                }
                _ => false,
            }
        };
        if ok {
            self.emit(Event::Changed(id));
        }
    }

    pub fn pause_all(&self) {
        for d in self.snapshot() {
            self.pause(d.id);
        }
    }

    pub fn resume_all(&self) {
        for d in self.snapshot() {
            self.resume(d.id);
        }
    }

    /// Stop everything running for now (the app is closing): each goes back
    /// to waiting, so it carries on next time.
    pub fn stop_all(&self) {
        for d in self.snapshot() {
            if d.state == State::Running {
                self.halt(d.id, State::Queued);
            }
        }
        for d in self.snapshot() {
            self.wait_idle(d.id);
        }
    }

    /// Start again from nothing (a changed or broken file).
    pub fn restart(&self, id: u64) {
        self.halt(id, State::Paused);
        self.wait_idle(id);
        let part = self.get(id).map(|d| part_path(&d));
        if let Some(p) = part {
            let _ = std::fs::remove_file(p);
        }
        if let Some(d) = lock(&self.s.list).get_mut(id) {
            d.reset();
            d.size = None;
            d.state = State::Queued;
        }
        self.emit(Event::Changed(id));
    }

    /// Stop and forget it, deleting what was downloaded so far (a finished
    /// file stays).
    pub fn cancel(&self, id: u64) {
        self.halt(id, State::Paused);
        self.wait_idle(id);
        let d = lock(&self.s.list).remove(id);
        if let Some(d) = d {
            if d.state != State::Done && !d.name.is_empty() {
                let _ = std::fs::remove_file(part_path(&d));
            }
        }
        self.emit(Event::Changed(id));
        self.save();
    }

    /// Take finished downloads off the list (their files stay).
    pub fn clear_done(&self) -> usize {
        let n = lock(&self.s.list).clear_done();
        self.save();
        n
    }

    fn set_state(&self, id: u64, st: State) {
        if let Some(d) = lock(&self.s.list).get_mut(id) {
            d.state = st;
        }
        self.emit(Event::Changed(id));
    }

    /// Tell a running download's connections to stop; it ends as `then`.
    fn halt(&self, id: u64, then: State) {
        let running = {
            let mut jobs = lock(&self.s.jobs);
            match jobs.get_mut(&id) {
                Some(j) => {
                    j.then = then;
                    j.stop.store(true, Ordering::SeqCst);
                    true
                }
                None => false,
            }
        };
        // Shown at once; the connections finish their chunk and go.
        self.set_state(id, then);
        if !running {
            self.save();
        }
    }

    /// Until its connections are gone (a few seconds at most).
    pub fn wait_idle(&self, id: u64) {
        let t = Instant::now();
        while lock(&self.s.jobs).contains_key(&id) && t.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Nothing is running.
    pub fn idle(&self) -> bool {
        lock(&self.s.jobs).is_empty()
    }

    fn start(&self, id: u64) {
        let mut jobs = lock(&self.s.jobs);
        if jobs.contains_key(&id) {
            return;
        }
        {
            let mut l = lock(&self.s.list);
            let Some(d) = l.get_mut(id) else { return };
            if d.state != State::Queued {
                return;
            }
            d.state = State::Running;
            d.error.clear();
        }
        let stop = Arc::new(AtomicBool::new(false));
        jobs.insert(id, Job { stop, busy: Vec::new(), workers: 1, file: None, url: String::new(), error: None, then: State::Paused });
        drop(jobs);
        self.emit(Event::Changed(id));
        let e = self.clone();
        std::thread::Builder::new()
            .name(format!("download {id}"))
            .spawn(move || {
                let r = e.begin(id);
                if let Err(err) = r {
                    e.give_up(id, err);
                }
                e.worker_gone(id);
            })
            .ok();
    }

    fn stopped(&self, id: u64) -> bool {
        lock(&self.s.jobs).get(&id).is_none_or(|j| j.stop.load(Ordering::SeqCst))
    }

    fn give_up(&self, id: u64, err: String) {
        if let Some(j) = lock(&self.s.jobs).get_mut(&id) {
            if j.error.is_none() {
                j.error = Some(err);
            }
            j.stop.store(true, Ordering::SeqCst);
        }
    }

    /// Wait before another try, or `false` when stopped meanwhile.
    fn backoff(&self, id: u64, tries: usize) -> bool {
        let secs = RETRY[tries.min(RETRY.len() - 1)];
        let ms = if self.s.fast { secs * 10 } else { secs * 1000 };
        let t = Instant::now();
        while t.elapsed() < Duration::from_millis(ms) {
            if self.stopped(id) {
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        !self.stopped(id)
    }

    fn req(&self, d: &Download, url: &str, range: Option<(u64, Option<u64>)>) -> Req {
        Req { url: url.to_owned(), range, referrer: d.referrer.clone(), user_agent: d.user_agent.clone(), cookies: d.cookies.clone() }
    }

    /// The first connection: learn the file, open the part file, split the
    /// work, then carry on as the first part's connection.
    fn begin(&self, id: u64) -> Result<(), String> {
        let mut tries = 0;
        loop {
            match self.probe(id) {
                Ok(()) => return Ok(()),
                Err(Probe::Fatal(e)) => return Err(e),
                Err(Probe::Again(e)) => {
                    if tries >= RETRY.len() {
                        return Err(e);
                    }
                    if !self.backoff(id, tries) {
                        return Ok(());
                    }
                    tries += 1;
                }
            }
        }
    }

    fn probe(&self, id: u64) -> Result<(), Probe> {
        let Some(d) = self.get(id) else { return Ok(()) };
        let resuming = !d.segments.is_empty() && d.ranges && d.size.is_some() && Path::new(&part_path(&d)).exists();
        let from = if resuming { d.segments.iter().find(|s| !s.finished()).map_or(0, Segment::at) } else { 0 };
        let (head, body) = self.s.transport.open(&self.req(&d, &d.url, Some((from, None)))).map_err(Probe::Again)?;
        if self.stopped(id) {
            return Ok(());
        }
        match head.status {
            200 | 206 => {}
            416 if resuming => {
                // The file shrank: start over.
                self.forget_parts(id);
                return Err(Probe::Again("the file changed on the server".into()));
            }
            408 | 429 | 500..=599 => return Err(Probe::Again(format!("the server answered {}", head.status))),
            s => return Err(Probe::Fatal(format!("the server answered {s}"))),
        }
        let cr = head.content_range.as_deref().and_then(dl::parse_content_range);
        let ranges = head.status == 206 && cr.is_some();
        let size = match (ranges, cr) {
            (true, Some((_, _, total))) => total,
            _ => head.content_length,
        };
        let now_v = Validator { size, etag: head.etag.clone(), last_modified: head.last_modified.clone() };
        if resuming {
            let same = ranges && cr.is_some_and(|c| c.0 == from) && Validator::of(&d).same_file(&now_v);
            if !same {
                self.forget_parts(id);
                if !(head.status == 200 || cr.is_some_and(|c| c.0 == 0)) {
                    return Err(Probe::Again("the file changed on the server".into()));
                }
                // This answer starts at byte 0: use it for a fresh start.
                return self.fresh(id, head, body, ranges, size);
            }
            let file = std::fs::OpenOptions::new().write(true).open(part_path(&d)).map_err(|e| Probe::Fatal(e.to_string()))?;
            let first = d.segments.iter().position(|s| !s.finished());
            {
                let mut jobs = lock(&self.s.jobs);
                if let Some(j) = jobs.get_mut(&id) {
                    j.file = Some(Arc::new(file));
                    j.url = if head.final_url.is_empty() { d.url.clone() } else { head.final_url.clone() };
                    j.busy = vec![false; d.segments.len()];
                    if let Some(i) = first {
                        j.busy[i] = true;
                    }
                }
            }
            self.spawn_rest(id, first);
            if let Some(i) = first {
                self.pump(id, i, from, body);
                self.part(id, i);
            }
            return Ok(());
        }
        if head.status == 206 && cr.is_some_and(|c| c.0 != 0) {
            return Err(Probe::Fatal("the server sent the wrong part".into()));
        }
        self.fresh(id, head, body, ranges, size)
    }

    fn forget_parts(&self, id: u64) {
        let part = self.get(id).filter(|d| !d.name.is_empty()).map(|d| part_path(&d));
        if let Some(p) = part {
            let _ = std::fs::remove_file(p);
        }
        if let Some(d) = lock(&self.s.list).get_mut(id) {
            d.reset();
        }
    }

    fn fresh(&self, id: u64, head: Head, body: Box<dyn Body>, ranges: bool, size: Option<u64>) -> Result<(), Probe> {
        let connections = lock(&self.s.settings).connections;
        let d = {
            let mut l = lock(&self.s.list);
            let Some(d) = l.get_mut(id) else { return Ok(()) };
            d.final_url = if head.final_url == d.url { String::new() } else { head.final_url.clone() };
            d.ranges = ranges;
            d.size = size;
            d.etag = head.etag.clone();
            d.last_modified = head.last_modified.clone();
            d.mime = head.mime.split(';').next().unwrap_or("").trim().to_owned();
            if d.name.is_empty() {
                let url = if head.final_url.is_empty() { d.url.clone() } else { head.final_url.clone() };
                d.name = dl::choose_name(head.disposition.as_deref(), &url, &head.mime);
            }
            let dir = d.dir.clone();
            let _ = std::fs::create_dir_all(&dir);
            // Its own part file from an earlier try isn't a clash.
            let _ = std::fs::remove_file(Path::new(&dir).join(format!("{}{PART_EXT}", d.name)));
            d.name = dl::unique_name(&d.name, |n| Path::new(&dir).join(n).exists());
            d.segments = match size {
                Some(n) => dl::plan_segments(n, connections, ranges),
                None => Vec::new(),
            };
            d.written = 0;
            d.clone()
        };
        self.emit(Event::Changed(id));
        let file = File::create(part_path(&d)).map_err(|e| Probe::Fatal(format!("{}: {e}", part_path(&d).display())))?;
        if let Some(n) = size {
            // Room for the whole file now: no surprise when the disk fills.
            file.set_len(n).map_err(|e| Probe::Fatal(format!("not enough room for {}: {e}", dl::fmt_bytes(n))))?;
        }
        {
            let mut jobs = lock(&self.s.jobs);
            if let Some(j) = jobs.get_mut(&id) {
                j.file = Some(Arc::new(file));
                j.url = if head.final_url.is_empty() { d.url.clone() } else { head.final_url.clone() };
                j.busy = vec![false; d.segments.len()];
                if !j.busy.is_empty() {
                    j.busy[0] = true;
                }
            }
        }
        self.save();
        if d.segments.is_empty() {
            // Size unknown: one stream to the end.
            self.stream(id, body);
            return Ok(());
        }
        self.spawn_rest(id, Some(0));
        self.pump(id, 0, 0, body);
        // Carries on as a part's connection: a new one if this broke, else
        // the next part or a split.
        self.part(id, 0);
        Ok(())
    }

    /// Connections for every unfinished part but `except`, up to the
    /// connection count.
    fn spawn_rest(&self, id: u64, except: Option<usize>) {
        let connections = lock(&self.s.settings).connections.max(1) as usize;
        let Some(d) = self.get(id) else { return };
        let mut have = usize::from(except.is_some());
        for (i, s) in d.segments.iter().enumerate() {
            if Some(i) == except || s.finished() {
                continue;
            }
            if have >= connections {
                break;
            }
            if self.spawn_part(id, i) {
                have += 1;
            }
        }
        // Fewer unfinished parts than connections: split the largest.
        if d.ranges {
            while have < connections && self.split_for_new(id) {
                have += 1;
            }
        }
    }

    /// Split the busiest part and start a connection on the new half. The
    /// half is claimed under the same lock that makes it, so a connection
    /// that frees up meanwhile can't take it too (two connections on one
    /// part write each other's bytes at the wrong place).
    fn split_for_new(&self, id: u64) -> bool {
        let new = {
            let mut jobs = lock(&self.s.jobs);
            let Some(j) = jobs.get_mut(&id) else { return false };
            let mut l = lock(&self.s.list);
            let Some(d) = l.get_mut(id) else { return false };
            let Some(i) = dl::steal(&mut d.segments, &j.busy) else { return false };
            j.busy.resize(d.segments.len(), false);
            j.busy[i] = true;
            j.workers += 1;
            i
        };
        self.launch(id, new);
        true
    }

    /// A connection for part `i`, unless one already has it.
    fn spawn_part(&self, id: u64, i: usize) -> bool {
        {
            let mut jobs = lock(&self.s.jobs);
            let Some(j) = jobs.get_mut(&id) else { return false };
            if j.busy.len() <= i {
                j.busy.resize(i + 1, false);
            }
            if j.busy[i] {
                return false;
            }
            j.busy[i] = true;
            j.workers += 1;
        }
        self.launch(id, i);
        true
    }

    /// The thread for a part already claimed (busy, counted in workers).
    fn launch(&self, id: u64, i: usize) {
        let e = self.clone();
        let spawned = std::thread::Builder::new().name(format!("download {id} part {i}")).spawn(move || {
            e.part(id, i);
            e.worker_gone(id);
        });
        if spawned.is_err() {
            if let Some(b) = lock(&self.s.jobs).get_mut(&id).and_then(|j| j.busy.get_mut(i)) {
                *b = false;
            }
            self.worker_gone(id);
        }
    }

    /// A part's own connection, retried when it fails.
    fn part(&self, id: u64, mut i: usize) {
        let mut tries = 0;
        loop {
            if self.stopped(id) {
                break;
            }
            let Some(d) = self.get(id) else { break };
            let Some(s) = d.segments.get(i).copied() else { break };
            if s.finished() {
                match self.part_done(id, i) {
                    Some(n) => {
                        i = n;
                        tries = 0;
                        continue;
                    }
                    None => break,
                }
            }
            let url = lock(&self.s.jobs).get(&id).map(|j| j.url.clone()).unwrap_or_default();
            let r = self.s.transport.open(&self.req(&d, &url, Some((s.at(), Some(s.end - 1)))));
            let failure = match r {
                Ok((h, body)) if h.status == 206 => match h.content_range.as_deref().and_then(dl::parse_content_range) {
                    Some((a, _, total)) if a == s.at() && (total.is_none() || total == d.size) => {
                        let before = self.get(id).and_then(|d| d.segments.get(i).map(|s| s.done)).unwrap_or(0);
                        let err = self.pump(id, i, a, body);
                        let after = self.get(id).and_then(|d| d.segments.get(i).map(|s| s.done)).unwrap_or(0);
                        if after > before {
                            tries = 0;
                        }
                        err
                    }
                    _ => {
                        self.give_up(id, "the server sent the wrong part".into());
                        break;
                    }
                },
                Ok((h, _)) if h.status == 200 => {
                    // Stopped taking ranges mid-way: can't fetch this part.
                    self.give_up(id, "the server stopped taking ranges".into());
                    break;
                }
                Ok((h, _)) if matches!(h.status, 408 | 429 | 500..=599) => Some(format!("the server answered {}", h.status)),
                Ok((h, _)) => {
                    self.give_up(id, format!("the server answered {}", h.status));
                    break;
                }
                Err(e) => Some(e),
            };
            if let Some(err) = failure {
                if tries >= RETRY.len() {
                    self.give_up(id, err);
                    break;
                }
                if !self.backoff(id, tries) {
                    break;
                }
                tries += 1;
            }
        }
        if let Some(j) = lock(&self.s.jobs).get_mut(&id) {
            if let Some(b) = j.busy.get_mut(i) {
                *b = false;
            }
        }
    }

    /// A part is done: take half of the largest part left, if worth it.
    /// The new part's index, for the same connection to carry on.
    fn part_done(&self, id: u64, i: usize) -> Option<usize> {
        let mut jobs = lock(&self.s.jobs);
        let j = jobs.get_mut(&id)?;
        if let Some(b) = j.busy.get_mut(i) {
            *b = false;
        }
        if j.stop.load(Ordering::SeqCst) {
            return None;
        }
        let mut l = lock(&self.s.list);
        let d = l.get_mut(id)?;
        // An unfinished part nobody fetches (after a resume with fewer
        // connections), then a split of the largest busy one.
        if let Some(k) = d.segments.iter().enumerate().position(|(k, s)| !s.finished() && !j.busy.get(k).copied().unwrap_or(false)) {
            j.busy.resize(d.segments.len(), false);
            j.busy[k] = true;
            return Some(k);
        }
        let k = dl::steal(&mut d.segments, &j.busy)?;
        j.busy.resize(d.segments.len(), false);
        j.busy[k] = true;
        Some(k)
    }

    /// Wait for the speed limit to allow `n` more bytes.
    fn throttle(&self, id: u64, n: usize) {
        let wait = lock(&self.s.bucket).take(n as u64, self.now());
        let t = Instant::now();
        while t.elapsed().as_secs_f64() < wait && !self.stopped(id) {
            std::thread::sleep(Duration::from_secs_f64((wait - t.elapsed().as_secs_f64()).clamp(0.001, 0.05)));
        }
    }

    /// Read a part's answer into its place until the part ends (it may be
    /// shortened meanwhile by a split). `Some(error)` when the connection
    /// broke.
    /// Copy part `i`'s answer, which starts at byte `pos` of the file, into
    /// place until the part is done.
    fn pump(&self, id: u64, i: usize, mut pos: u64, mut body: Box<dyn Body>) -> Option<String> {
        let file = lock(&self.s.jobs).get(&id).and_then(|j| j.file.clone())?;
        let mut buf = vec![0u8; CHUNK];
        loop {
            if self.stopped(id) {
                return None;
            }
            let n = match body.read(&mut buf) {
                Ok(0) => {
                    let left = self.get(id).and_then(|d| d.segments.get(i).map(Segment::left)).unwrap_or(0);
                    return (left > 0).then(|| "the connection ended early".to_owned());
                }
                Ok(n) => n,
                Err(e) => return Some(e),
            };
            self.throttle(id, n);
            let (at, take) = {
                let l = lock(&self.s.list);
                let s = l.get(id).and_then(|d| d.segments.get(i))?;
                (s.at(), (s.left() as usize).min(n))
            };
            if at != pos {
                // These bytes belong elsewhere: never write them out of
                // place; a new connection carries on from the part's end.
                return Some(format!("out of step at byte {at} (the answer is at {pos})"));
            }
            pos += n as u64;
            if take > 0 {
                if let Err(e) = write_at(&file, at, &buf[..take]) {
                    self.give_up(id, format!("couldn't write the file: {e}"));
                    return None;
                }
                if let Some(s) = lock(&self.s.list).get_mut(id).and_then(|d| d.segments.get_mut(i)) {
                    s.done += take as u64;
                }
            }
            let left = self.get(id).and_then(|d| d.segments.get(i).map(Segment::left)).unwrap_or(0);
            if left == 0 {
                return None;
            }
        }
    }

    /// A file of unknown size: one stream, to the end.
    fn stream(&self, id: u64, mut body: Box<dyn Body>) {
        let Some(file) = lock(&self.s.jobs).get(&id).and_then(|j| j.file.clone()) else { return };
        let mut buf = vec![0u8; CHUNK];
        loop {
            if self.stopped(id) {
                return;
            }
            match body.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    self.throttle(id, n);
                    let at = self.get(id).map_or(0, |d| d.written);
                    if let Err(e) = write_at(&file, at, &buf[..n]) {
                        self.give_up(id, format!("couldn't write the file: {e}"));
                        return;
                    }
                    if let Some(d) = lock(&self.s.list).get_mut(id) {
                        d.written += n as u64;
                    }
                }
                Err(e) => {
                    // No ranges: can't go on from here; the next try starts over.
                    if let Some(d) = lock(&self.s.list).get_mut(id) {
                        d.written = 0;
                    }
                    self.give_up(id, e);
                    return;
                }
            }
        }
        if let Some(d) = lock(&self.s.list).get_mut(id) {
            d.size = Some(d.written);
        }
    }

    /// A connection ended; the last one decides how the download ends.
    fn worker_gone(&self, id: u64) {
        let job = {
            let mut jobs = lock(&self.s.jobs);
            let Some(j) = jobs.get_mut(&id) else { return };
            j.workers = j.workers.saturating_sub(1);
            if j.workers > 0 {
                return;
            }
            Ended { file: j.file.take(), error: j.error.take(), stopped: j.stop.load(Ordering::SeqCst), then: j.then }
        };
        // The job stays listed until its end is written down, so a resume
        // (or anyone waiting for it) can't slip in between and have its
        // state overwritten.
        self.settle(id, job);
        lock(&self.s.jobs).remove(&id);
    }

    fn settle(&self, id: u64, job: Ended) {
        let file = job.file;
        let d = self.get(id);
        let Some(d) = d else { return };
        if d.complete() && job.error.is_none() {
            if let Some(f) = &file {
                let _ = f.sync_all();
            }
            drop(file);
            self.finish(id);
            return;
        }
        drop(file);
        let (state, err) = match job.error {
            Some(e) => (State::Failed, e),
            None if job.stopped => (job.then, String::new()),
            None => (State::Failed, "the download stopped".into()),
        };
        if let Some(d) = lock(&self.s.list).get_mut(id) {
            if d.state == State::Running || state == State::Failed {
                d.state = state;
            }
            d.error = err.clone();
        }
        self.save();
        if state == State::Failed {
            self.emit(Event::Failed { id, error: err });
        } else {
            self.emit(Event::Changed(id));
        }
    }

    /// Rename the part file to its name and mark it as from the internet.
    fn finish(&self, id: u64) {
        let Some(d) = self.get(id) else { return };
        let part = part_path(&d);
        let dir = d.dir.clone();
        let name = dl::unique_name(&d.name, |n| n != format!("{}{PART_EXT}", d.name) && Path::new(&dir).join(n).exists());
        let to = Path::new(&dir).join(&name);
        if let Err(e) = std::fs::rename(&part, &to) {
            if let Some(x) = lock(&self.s.list).get_mut(id) {
                x.state = State::Failed;
                x.error = format!("couldn't name the file: {e}");
            }
            self.emit(Event::Failed { id, error: format!("couldn't name the file: {e}") });
            return;
        }
        mark_of_the_web(&to, d.source(), &d.referrer);
        let size = d.size.unwrap_or(d.written);
        if let Some(x) = lock(&self.s.list).get_mut(id) {
            x.name = name;
            x.state = State::Done;
            x.finished = unix_now();
            x.error.clear();
            x.cookies.clear();
        }
        self.save();
        self.emit(Event::Finished { id, path: to.to_string_lossy().into_owned(), size });
    }
}

/// What the last connection leaves behind.
struct Ended {
    file: Option<Arc<File>>,
    error: Option<String>,
    stopped: bool,
    then: State,
}

enum Probe {
    /// Worth another try (the network, a busy server).
    Again(String),
    Fatal(String),
}

/// Windows warns before running a file from the internet: the same
/// `Zone.Identifier` stream browsers write.
fn mark_of_the_web(path: &Path, url: &str, referrer: &str) {
    #[cfg(windows)]
    {
        let ads = format!("{}:Zone.Identifier", path.display());
        let _ = std::fs::write(ads, dl::zone_identifier(url, referrer));
    }
    #[cfg(not(windows))]
    {
        let _ = (path, url, referrer);
    }
}

#[cfg(test)]
pub mod fake {
    //! A server in memory: a file, ranges or not, and faults on demand.
    use super::*;
    use std::sync::atomic::AtomicUsize;

    pub struct Server {
        pub data: Mutex<Vec<u8>>,
        pub ranges: bool,
        pub etag: Mutex<String>,
        pub length: bool,
        pub status: Mutex<u16>,
        /// Break this many connections after `break_after` bytes.
        pub breaks: AtomicUsize,
        pub break_after: usize,
        /// Slow each read down (ms).
        pub delay: u64,
        pub opened: AtomicUsize,
        pub log: Mutex<Vec<Req>>,
        pub disposition: Option<String>,
    }

    impl Server {
        pub fn new(data: Vec<u8>) -> Self {
            Server {
                data: Mutex::new(data),
                ranges: true,
                etag: Mutex::new("\"v1\"".into()),
                length: true,
                status: Mutex::new(0),
                breaks: AtomicUsize::new(0),
                break_after: 0,
                delay: 0,
                opened: AtomicUsize::new(0),
                log: Mutex::new(Vec::new()),
                disposition: None,
            }
        }
    }

    struct FakeBody {
        data: Vec<u8>,
        at: usize,
        break_at: Option<usize>,
        delay: u64,
    }

    impl Body for FakeBody {
        fn read(&mut self, buf: &mut [u8]) -> Result<usize, String> {
            if self.delay > 0 {
                std::thread::sleep(Duration::from_millis(self.delay));
            }
            if self.break_at.is_some_and(|b| self.at >= b) {
                return Err("connection reset".into());
            }
            let end = self.data.len().min(self.at + buf.len().min(16 * 1024));
            let end = self.break_at.map_or(end, |b| end.min(b.max(self.at + 1)));
            let n = end - self.at;
            buf[..n].copy_from_slice(&self.data[self.at..end]);
            self.at = end;
            Ok(n)
        }
    }

    impl Transport for Server {
        fn open(&self, req: &Req) -> Result<(Head, Box<dyn Body>), String> {
            self.opened.fetch_add(1, Ordering::SeqCst);
            lock(&self.log).push(req.clone());
            let st = *lock(&self.status);
            let data = lock(&self.data).clone();
            let mut h = Head {
                status: 200,
                final_url: req.url.clone(),
                etag: lock(&self.etag).clone(),
                mime: "application/octet-stream".into(),
                disposition: self.disposition.clone(),
                ..Default::default()
            };
            if st != 0 {
                h.status = st;
                return Ok((h, Box::new(FakeBody { data: Vec::new(), at: 0, break_at: None, delay: 0 })));
            }
            let total = data.len() as u64;
            let (body, from) = match req.range {
                Some((a, b)) if self.ranges => {
                    if a >= total && total > 0 {
                        h.status = 416;
                        return Ok((h, Box::new(FakeBody { data: Vec::new(), at: 0, break_at: None, delay: 0 })));
                    }
                    let e = b.map_or(total, |b| (b + 1).min(total));
                    h.status = 206;
                    h.content_range = Some(format!("bytes {a}-{}/{total}", e.saturating_sub(1)));
                    (data[a as usize..e as usize].to_vec(), a)
                }
                _ => (data, 0),
            };
            let _ = from;
            if self.length {
                h.content_length = Some(body.len() as u64);
            }
            let brk = if self.breaks.load(Ordering::SeqCst) > 0 && body.len() > self.break_after {
                self.breaks.fetch_sub(1, Ordering::SeqCst);
                Some(self.break_after)
            } else {
                None
            };
            Ok((h, Box::new(FakeBody { data: body, at: 0, break_at: brk, delay: self.delay })))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::Server;
    use super::*;
    use std::sync::mpsc;

    fn data(n: usize) -> Vec<u8> {
        (0..n).map(|i| (i * 7 + i / 251) as u8).collect()
    }

    fn tmpdir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("wexdl-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    struct Rig {
        e: Engine,
        rx: mpsc::Receiver<Event>,
        srv: Arc<Server>,
        dir: PathBuf,
    }

    fn rig(name: &str, srv: Server, connections: u32) -> Rig {
        let dir = tmpdir(name);
        let srv = Arc::new(srv);
        let (tx, rx) = mpsc::channel();
        let tx = Mutex::new(tx);
        let st = Settings { dir: dir.to_string_lossy().into(), connections, ..Default::default() };
        let e = Engine::new_fast(srv.clone(), st, Some(dir.join("downloads.toml")), Box::new(move |ev| drop(lock(&tx).send(ev))));
        Rig { e, rx, srv, dir }
    }

    /// Tick until `id` is no longer running or waiting (10 s at most).
    fn run(r: &Rig, id: u64) -> Download {
        let t = Instant::now();
        loop {
            r.e.tick(600);
            let d = r.e.get(id).unwrap();
            if !d.state.pending() && r.e.idle() {
                return d;
            }
            assert!(t.elapsed() < Duration::from_secs(10), "stuck: {d:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn several_connections_write_one_file() {
        let body = data(9 * dl::MIN_SEGMENT as usize + 123);
        let mut s = Server::new(body.clone());
        s.disposition = Some("attachment; filename=\"big file.bin\"".into());
        let r = rig("multi", s, 4);
        let id = r.e.add("https://example.com/get?id=1", Add::default()).unwrap();
        let d = run(&r, id);
        assert_eq!(d.state, State::Done, "{}", d.error);
        assert_eq!(d.name, "big file.bin");
        assert_eq!(std::fs::read(r.dir.join("big file.bin")).unwrap(), body);
        assert!(!r.dir.join("big file.bin.wexpart").exists());
        assert!(r.srv.opened.load(Ordering::SeqCst) >= 4, "used several connections");
        assert!(r.rx.try_iter().any(|e| matches!(e, Event::Finished { size, .. } if size == body.len() as u64)));
    }

    #[test]
    fn a_server_without_ranges_gets_one_connection() {
        let body = data(3 * dl::MIN_SEGMENT as usize);
        let mut s = Server::new(body.clone());
        s.ranges = false;
        let r = rig("noranges", s, 8);
        let id = r.e.add("https://example.com/a.zip", Add::default()).unwrap();
        let d = run(&r, id);
        assert_eq!(d.state, State::Done, "{}", d.error);
        assert_eq!(r.srv.opened.load(Ordering::SeqCst), 1);
        assert_eq!(std::fs::read(r.dir.join("a.zip")).unwrap(), body);
    }

    #[test]
    fn unknown_size_streams_to_the_end() {
        let body = data(200_000);
        let mut s = Server::new(body.clone());
        s.ranges = false;
        s.length = false;
        let r = rig("nolength", s, 8);
        let id = r.e.add("https://example.com/stream", Add::default()).unwrap();
        let d = run(&r, id);
        assert_eq!(d.state, State::Done, "{}", d.error);
        assert_eq!(d.size, Some(200_000));
        assert_eq!(std::fs::read(r.dir.join("stream")).unwrap(), body);
    }

    #[test]
    fn dropped_connections_are_retried() {
        let body = data(4 * dl::MIN_SEGMENT as usize);
        let mut s = Server::new(body.clone());
        s.breaks = 3.into();
        s.break_after = 300_000;
        let r = rig("retry", s, 2);
        let id = r.e.add("https://example.com/r.bin", Add::default()).unwrap();
        let d = run(&r, id);
        assert_eq!(d.state, State::Done, "{}", d.error);
        assert_eq!(std::fs::read(r.dir.join("r.bin")).unwrap(), body);
    }

    #[test]
    fn pause_and_resume_after_a_restart() {
        let body = data(6 * dl::MIN_SEGMENT as usize);
        let mut s = Server::new(body.clone());
        s.delay = 2;
        let r = rig("resume", s, 3);
        let id = r.e.add("https://example.com/p.bin", Add::default()).unwrap();
        let t = Instant::now();
        while r.e.get(id).unwrap().done_bytes() < 500_000 {
            r.e.tick(600);
            assert!(t.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(2));
        }
        r.e.pause(id);
        r.e.wait_idle(id);
        let d = r.e.get(id).unwrap();
        assert_eq!(d.state, State::Paused);
        let done = d.done_bytes();
        assert!(done > 0 && done < body.len() as u64);
        assert!(r.dir.join("p.bin.wexpart").exists());
        // A new engine on the same list: the app restarted.
        r.e.save();
        let srv2 = Arc::new(Server::new(body.clone()));
        let st = Settings { dir: r.dir.to_string_lossy().into(), connections: 3, ..Default::default() };
        let e2 = Engine::new_fast(srv2.clone(), st, Some(r.dir.join("downloads.toml")), Box::new(|_| {}));
        assert_eq!(e2.get(id).unwrap().done_bytes(), done, "progress kept");
        e2.resume(id);
        let r2 = Rig { e: e2, rx: mpsc::channel().1, srv: srv2.clone(), dir: r.dir.clone() };
        let d = run(&r2, id);
        assert_eq!(d.state, State::Done, "{}", d.error);
        assert_eq!(std::fs::read(r.dir.join("p.bin")).unwrap(), body);
        let first = lock(&srv2.log)[0].clone();
        assert!(first.range.unwrap().0 > 0, "went on from where it stopped: {first:?}");
    }

    #[test]
    fn a_changed_file_starts_over() {
        let body = data(4 * dl::MIN_SEGMENT as usize);
        let mut s = Server::new(body.clone());
        s.delay = 2;
        let r = rig("changed", s, 2);
        let id = r.e.add("https://example.com/c.bin", Add::default()).unwrap();
        while r.e.get(id).unwrap().done_bytes() < 300_000 {
            r.e.tick(600);
            std::thread::sleep(Duration::from_millis(2));
        }
        r.e.pause(id);
        r.e.wait_idle(id);
        let new_body: Vec<u8> = body.iter().map(|b| b.wrapping_add(1)).collect();
        *lock(&r.srv.data) = new_body.clone();
        *lock(&r.srv.etag) = "\"v2\"".into();
        r.e.resume(id);
        let d = run(&r, id);
        assert_eq!(d.state, State::Done, "{}", d.error);
        assert_eq!(std::fs::read(r.dir.join("c.bin")).unwrap(), new_body, "not a mix of the two");
    }

    #[test]
    fn errors_fail_the_download() {
        let s = Server::new(data(10));
        *lock(&s.status) = 404;
        let r = rig("404", s, 2);
        let id = r.e.add("https://example.com/missing", Add::default()).unwrap();
        let d = run(&r, id);
        assert_eq!(d.state, State::Failed);
        assert_eq!(d.error, "the server answered 404");
        assert!(r.rx.try_iter().any(|e| matches!(e, Event::Failed { .. })));
        // Fixed on the server: Retry works.
        *lock(&r.srv.status) = 0;
        r.e.resume(id);
        assert_eq!(run(&r, id).state, State::Done);
    }

    #[test]
    fn names_never_clash() {
        let r = rig("clash", Server::new(data(1000)), 2);
        std::fs::write(r.dir.join("a.txt"), b"mine").unwrap();
        let id = r.e.add("https://example.com/a.txt", Add::default()).unwrap();
        let d = run(&r, id);
        assert_eq!(d.name, "a (2).txt");
        assert_eq!(std::fs::read(r.dir.join("a.txt")).unwrap(), b"mine");
        // The same address twice while waiting is one download.
        let a = r.e.add("https://example.com/b.txt", Add::default()).unwrap();
        assert_eq!(r.e.add("https://example.com/b.txt", Add::default()), Some(a));
        assert_eq!(r.e.add("ftp://example.com/x", Add::default()), None);
    }

    #[test]
    fn the_queue_and_the_schedule_hold_downloads() {
        let r = rig("queue", Server::new(data(1000)), 1);
        let mut st = r.e.settings();
        st.policy = Policy { max_active: 1, window: Some((60, 120)) };
        r.e.set_settings(st);
        let id = r.e.add("https://example.com/q.bin", Add::default()).unwrap();
        r.e.tick(600); // outside 1:00-2:00
        assert_eq!(r.e.get(id).unwrap().state, State::Queued);
        assert_eq!(r.srv.opened.load(Ordering::SeqCst), 0);
        r.e.tick(90);
        r.e.wait_idle(id);
        let t = Instant::now();
        while r.e.get(id).unwrap().state != State::Done && t.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(r.e.get(id).unwrap().state, State::Done);
    }

    #[test]
    fn the_speed_limit_holds() {
        let body = data(300_000);
        let r = rig("limit", Server::new(body), 2);
        let mut st = r.e.settings();
        st.limit = 200_000;
        r.e.set_settings(st);
        let t = Instant::now();
        let id = r.e.add("https://example.com/slow.bin", Add::default()).unwrap();
        let d = run(&r, id);
        assert_eq!(d.state, State::Done);
        // A second's burst, then 100 KB more at 200 KB/s: at least ~0.4 s.
        assert!(t.elapsed() >= Duration::from_millis(400), "{:?}", t.elapsed());
    }

    #[test]
    fn cancel_deletes_the_part_file() {
        let mut s = Server::new(data(4 * dl::MIN_SEGMENT as usize));
        s.delay = 3;
        let r = rig("cancel", s, 2);
        let id = r.e.add("https://example.com/x.bin", Add::default()).unwrap();
        while r.e.get(id).is_some_and(|d| d.done_bytes() == 0) {
            r.e.tick(600);
            std::thread::sleep(Duration::from_millis(2));
        }
        r.e.cancel(id);
        assert!(r.e.get(id).is_none());
        assert!(!r.dir.join("x.bin.wexpart").exists());
        assert!(!r.dir.join("x.bin").exists());
    }
}
