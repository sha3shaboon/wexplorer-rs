//! The download manager's logic, independent of Windows (M23): what a
//! download is, how a file is split between connections, when a paused
//! file can resume, what a file is called, which downloads may run now,
//! the speed limit, and the messages the browser extension and the shell
//! exchange with the app.
//!
//! Only HTTP and HTTPS. A file whose server takes byte ranges is fetched
//! over several connections at once, each writing its own part of one
//! `.wexpart` file; the parts are kept, so a paused or interrupted file
//! picks up where each part stopped, after a restart too, as long as the
//! server's file hasn't changed.

use crate::i18n::{tr, tr_fmt};
use serde::{Deserialize, Serialize};

/// The suffix of a file still downloading.
pub const PART_EXT: &str = ".wexpart";
/// Parts smaller than this aren't split off: more connections wouldn't help.
pub const MIN_SEGMENT: u64 = 1 << 20;
/// A connection that finished its part takes half of the largest part
/// left, if at least this much is left in it.
pub const MIN_STEAL: u64 = 512 << 10;
/// The most connections for one file.
pub const MAX_CONNECTIONS: u32 = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum State {
    /// Waiting for its turn (or for the schedule).
    #[default]
    Queued,
    Running,
    Paused,
    Done,
    Failed,
}

impl State {
    pub fn label(self) -> &'static str {
        match self {
            State::Queued => tr("Waiting"),
            State::Running => tr("Downloading"),
            State::Paused => tr("Paused"),
            State::Done => tr("Done"),
            State::Failed => "Failed",
        }
    }

    /// Still to be downloaded (counts towards the queue).
    pub fn pending(self) -> bool {
        matches!(self, State::Queued | State::Running)
    }
}

/// Where a download came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Origin {
    #[default]
    Pasted,
    Dropped,
    Palette,
    Browser,
}

/// One connection's part of a file: bytes `start..end`, of which the first
/// `done` are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Segment {
    pub start: u64,
    pub end: u64,
    pub done: u64,
}

impl Segment {
    pub fn len(&self) -> u64 {
        self.end - self.start
    }

    pub fn is_empty(&self) -> bool {
        self.end <= self.start
    }

    pub fn left(&self) -> u64 {
        self.len().saturating_sub(self.done)
    }

    /// The next byte this part writes.
    pub fn at(&self) -> u64 {
        self.start + self.done
    }

    pub fn finished(&self) -> bool {
        self.done >= self.len()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Download {
    pub id: u64,
    /// The address as given.
    pub url: String,
    /// Where redirects ended: what the parts are fetched from.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub final_url: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub referrer: String,
    /// The browser's own, so servers that check it answer the same.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub user_agent: String,
    /// The browser's cookies for the address, so signed-in downloads work.
    /// Kept in memory only: never written to disk.
    #[serde(skip)]
    pub cookies: String,
    /// The folder it goes to.
    pub dir: String,
    /// The file's name in that folder (empty until the server answers).
    #[serde(default)]
    pub name: String,
    /// The size, when the server says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    /// The server takes byte ranges: several connections, and resuming.
    #[serde(default)]
    pub ranges: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub etag: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub last_modified: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mime: String,
    #[serde(default)]
    pub segments: Vec<Segment>,
    /// Bytes written when the size isn't known (one connection, no parts).
    #[serde(default)]
    pub written: u64,
    #[serde(default)]
    pub state: State,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub error: String,
    #[serde(default)]
    pub origin: Origin,
    /// Seconds since 1970.
    #[serde(default)]
    pub added: u64,
    #[serde(default)]
    pub finished: u64,
}

impl Download {
    pub fn new(id: u64, url: &str, dir: &str, origin: Origin, now: u64) -> Self {
        Download { id, url: url.trim().to_owned(), dir: dir.to_owned(), origin, added: now, ..Default::default() }
    }

    /// The address to fetch from.
    pub fn source(&self) -> &str {
        if self.final_url.is_empty() {
            &self.url
        } else {
            &self.final_url
        }
    }

    pub fn done_bytes(&self) -> u64 {
        if self.segments.is_empty() {
            self.written
        } else {
            self.segments.iter().map(|s| s.done.min(s.len())).sum()
        }
    }

    /// 0..1, when the size is known.
    pub fn progress(&self) -> Option<f32> {
        match (self.state, self.size) {
            (State::Done, _) => Some(1.0),
            (_, Some(0)) => Some(0.0),
            (_, Some(n)) => Some((self.done_bytes() as f64 / n as f64).clamp(0.0, 1.0) as f32),
            _ => None,
        }
    }

    pub fn left(&self) -> Option<u64> {
        self.size.map(|n| n.saturating_sub(self.done_bytes()))
    }

    /// Every part written (or, size unknown, the server said it was done).
    pub fn complete(&self) -> bool {
        match self.size {
            Some(n) if !self.segments.is_empty() => self.segments.iter().all(Segment::finished) && self.done_bytes() == n,
            Some(n) => self.written >= n,
            None => false,
        }
    }

    /// The name shown before the server has answered.
    pub fn shown_name(&self) -> String {
        if self.name.is_empty() {
            name_from_url(&self.url)
        } else {
            self.name.clone()
        }
    }

    /// Forget what was written: start again from nothing.
    pub fn reset(&mut self) {
        self.segments.clear();
        self.written = 0;
        self.error.clear();
        self.finished = 0;
    }
}

/// Split `size` bytes between at most `connections` parts of at least
/// [`MIN_SEGMENT`] each (one part when ranges aren't taken).
pub fn plan_segments(size: u64, connections: u32, ranges: bool) -> Vec<Segment> {
    if size == 0 {
        return vec![Segment { start: 0, end: 0, done: 0 }];
    }
    let n = if ranges { connections.clamp(1, MAX_CONNECTIONS) as u64 } else { 1 };
    let n = n.min(size.div_ceil(MIN_SEGMENT)).max(1);
    let each = size / n;
    (0..n)
        .map(|i| {
            let start = i * each;
            let end = if i == n - 1 { size } else { start + each };
            Segment { start, end, done: 0 }
        })
        .collect()
}

/// A connection is free: split the part with the most left, giving the
/// back half to a new part, whose index is returned. `None` when nothing
/// is worth splitting.
pub fn steal(segments: &mut Vec<Segment>, busy: &[bool]) -> Option<usize> {
    let (i, s) = segments
        .iter()
        .enumerate()
        .filter(|(i, s)| busy.get(*i).copied().unwrap_or(false) && !s.finished())
        .max_by_key(|(_, s)| s.left())?;
    if s.left() < MIN_STEAL * 2 {
        return None;
    }
    let mid = s.at() + s.left() / 2;
    let new = Segment { start: mid, end: s.end, done: 0 };
    segments[i].end = mid;
    segments.push(new);
    Some(segments.len() - 1)
}

/// What a server says about a file, to tell whether a paused one changed.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Validator {
    pub size: Option<u64>,
    pub etag: String,
    pub last_modified: String,
}

impl Validator {
    pub fn of(d: &Download) -> Self {
        Validator { size: d.size, etag: d.etag.clone(), last_modified: d.last_modified.clone() }
    }

    /// The parts written before can be kept: same size, and the same ETag
    /// or date where the server gives them. A weak ETag (`W/`) still has
    /// to match exactly.
    pub fn same_file(&self, now: &Validator) -> bool {
        if self.size.is_none() || self.size != now.size {
            return false;
        }
        if !self.etag.is_empty() && !now.etag.is_empty() {
            return self.etag == now.etag;
        }
        if !self.last_modified.is_empty() && !now.last_modified.is_empty() {
            return self.last_modified == now.last_modified;
        }
        // Neither said anything to compare: trust the size only if neither
        // ever gave a validator.
        self.etag.is_empty() && now.etag.is_empty() && self.last_modified.is_empty() && now.last_modified.is_empty()
    }
}

/// `Content-Range: bytes 200-1023/146515` as (200, 1024, Some(146515)),
/// the end made exclusive.
pub fn parse_content_range(v: &str) -> Option<(u64, u64, Option<u64>)> {
    let v = v.trim();
    let rest = v.strip_prefix("bytes").unwrap_or(v).trim();
    let (range, total) = rest.split_once('/')?;
    let (a, b) = range.trim().split_once('-')?;
    let (a, b): (u64, u64) = (a.trim().parse().ok()?, b.trim().parse().ok()?);
    if b < a {
        return None;
    }
    let total = total.trim().parse().ok();
    Some((a, b + 1, total))
}

fn hex_val(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

/// `%XX` decoded as UTF-8 (lossy); `+` stays.
pub fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (hex_val(b[i + 1]), hex_val(b[i + 2])) {
                out.push(h * 16 + l);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The file name a `Content-Disposition` header gives: `filename*=` (RFC
/// 5987, UTF-8 or Latin-1) wins over `filename=`.
pub fn content_disposition_name(v: &str) -> Option<String> {
    let mut plain: Option<String> = None;
    let mut star: Option<String> = None;
    for part in split_params(v) {
        let Some((k, val)) = part.split_once('=') else { continue };
        let k = k.trim().to_ascii_lowercase();
        let val = val.trim();
        if k == "filename*" {
            let val = unquote(val);
            // charset'lang'value
            let mut it = val.splitn(3, '\'');
            let (cs, _lang, enc) = (it.next().unwrap_or(""), it.next().unwrap_or(""), it.next());
            if let Some(enc) = enc {
                let bytes = percent_bytes(enc);
                let s = if cs.eq_ignore_ascii_case("iso-8859-1") {
                    bytes.iter().map(|&b| b as char).collect()
                } else {
                    String::from_utf8_lossy(&bytes).into_owned()
                };
                star = Some(s);
            }
        } else if k == "filename" {
            plain = Some(unquote(val));
        }
    }
    star.or(plain).map(|s| s.replace('\\', "/").rsplit('/').next().unwrap_or("").to_owned()).filter(|s| !s.trim().is_empty())
}

fn percent_bytes(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (hex_val(b[i + 1]), hex_val(b[i + 2])) {
                out.push(h * 16 + l);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

/// `a; b="x;y"; c` split on semicolons outside quotes.
fn split_params(v: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut esc = false;
    for ch in v.chars() {
        if esc {
            cur.push(ch);
            esc = false;
            continue;
        }
        match ch {
            '\\' if quoted => {
                cur.push(ch);
                esc = true;
            }
            '"' => {
                quoted = !quoted;
                cur.push(ch);
            }
            ';' if !quoted => out.push(std::mem::take(&mut cur)),
            _ => cur.push(ch),
        }
    }
    out.push(cur);
    out
}

fn unquote(v: &str) -> String {
    let v = v.trim();
    if v.len() >= 2 && v.starts_with('"') && v.ends_with('"') {
        let inner = &v[1..v.len() - 1];
        let mut out = String::new();
        let mut esc = false;
        for ch in inner.chars() {
            if esc {
                out.push(ch);
                esc = false;
            } else if ch == '\\' {
                esc = true;
            } else {
                out.push(ch);
            }
        }
        out
    } else {
        v.to_owned()
    }
}

/// The last part of an address's path, decoded; "download" when there's
/// none.
pub fn name_from_url(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let path = rest.split(['?', '#']).next().unwrap_or("");
    let last = match path.split_once('/') {
        Some((_, p)) => p.rsplit('/').next().unwrap_or(""),
        None => "",
    };
    let name = percent_decode(last);
    if name.trim().is_empty() {
        "download".into()
    } else {
        name
    }
}

/// A name Windows accepts: no `<>:"/\|?*` or control characters, no
/// trailing dots or spaces, not a device name, at most 180 characters
/// (keeping the extension).
pub fn sanitize_name(name: &str) -> String {
    let mut s: String = name.chars().map(|c| if c < ' ' || "<>:\"/\\|?*".contains(c) { '_' } else { c }).collect();
    s = s.trim().trim_end_matches(['.', ' ']).to_owned();
    if s.is_empty() {
        s = "download".into();
    }
    let stem = s.split('.').next().unwrap_or("").to_ascii_uppercase();
    const DEVICES: [&str; 22] = [
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4",
        "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    if DEVICES.contains(&stem.as_str()) {
        s.insert(0, '_');
    }
    if s.chars().count() > 180 {
        let (base, ext) = split_ext(&s);
        let keep = 180 - ext.chars().count().min(20);
        s = base.chars().take(keep).collect::<String>() + ext;
    }
    s
}

/// ("report", ".pdf"); ("archive.tar", ".gz"); (".bashrc", "").
pub fn split_ext(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(i) if i > 0 && i < name.len() - 1 && name.len() - i <= 12 => (&name[..i], &name[i..]),
        _ => (name, ""),
    }
}

/// An extension for a file whose name has none, from its type.
pub fn ext_for_mime(mime: &str) -> Option<&'static str> {
    let m = mime.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    Some(match m.as_str() {
        "application/zip" | "application/x-zip-compressed" => ".zip",
        "application/pdf" => ".pdf",
        "application/x-msdownload" | "application/vnd.microsoft.portable-executable" => ".exe",
        "application/x-msi" | "application/x-ms-installer" => ".msi",
        "application/x-7z-compressed" => ".7z",
        "application/vnd.rar" | "application/x-rar-compressed" => ".rar",
        "application/gzip" | "application/x-gzip" => ".gz",
        "application/x-iso9660-image" => ".iso",
        "application/json" => ".json",
        "text/plain" => ".txt",
        "text/csv" => ".csv",
        "text/html" => ".html",
        "image/png" => ".png",
        "image/jpeg" => ".jpg",
        "image/gif" => ".gif",
        "image/webp" => ".webp",
        "image/svg+xml" => ".svg",
        "video/mp4" => ".mp4",
        "video/webm" => ".webm",
        "audio/mpeg" => ".mp3",
        "audio/ogg" => ".ogg",
        "audio/wav" | "audio/x-wav" => ".wav",
        _ => return None,
    })
}

/// The file's name: the header's, else the address's, made safe, with an
/// extension from the type when it has none.
pub fn choose_name(disposition: Option<&str>, url: &str, mime: &str) -> String {
    let raw = disposition.and_then(content_disposition_name).unwrap_or_else(|| name_from_url(url));
    let mut name = sanitize_name(&raw);
    if split_ext(&name).1.is_empty() {
        if let Some(ext) = ext_for_mime(mime) {
            name.push_str(ext);
        }
    }
    name
}

/// `name`, or `name (2)`, `name (3)`… before the extension: the first that
/// `taken` says is free (both the file and its `.wexpart`).
pub fn unique_name(name: &str, taken: impl Fn(&str) -> bool) -> String {
    let free = |n: &str| !taken(n) && !taken(&format!("{n}{PART_EXT}"));
    if free(name) {
        return name.to_owned();
    }
    let (base, ext) = split_ext(name);
    (2..10_000).map(|i| format!("{base} ({i}){ext}")).find(|n| free(n)).unwrap_or_else(|| format!("{base} ({}){ext}", 10_000))
}

/// The http(s) addresses in pasted text, in order, without repeats.
pub fn links_in(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for word in text.split(|c: char| c.is_whitespace() || c == '<' || c == '>' || c == '"' || c == '\'') {
        let lower = word.to_ascii_lowercase();
        let Some(i) = lower.find("http://").or_else(|| lower.find("https://")) else { continue };
        let link = word[i..].trim_end_matches(['.', ',', ';', ')', ']', '}', '!', '?']);
        if link.split_once("://").is_some_and(|(_, r)| !r.is_empty() && !r.starts_with('/')) && !out.iter().any(|l| l == link) {
            out.push(link.to_owned());
        }
    }
    out
}

/// Downloads only HTTP and HTTPS (not `blob:`, `data:`, `file:`…).
pub fn can_fetch(url: &str) -> bool {
    let l = url.trim().to_ascii_lowercase();
    (l.starts_with("http://") || l.starts_with("https://")) && l.split_once("://").is_some_and(|(_, r)| !r.is_empty())
}

/// The host of an address, lower case, without credentials or port.
pub fn host_of(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let auth = rest.split(['/', '?', '#']).next().unwrap_or("");
    let auth = auth.rsplit('@').next().unwrap_or(auth);
    let host =
        if auth.starts_with('[') { auth.split(']').next().map(|h| &h[1..]).unwrap_or("") } else { auth.split(':').next().unwrap_or("") };
    host.to_ascii_lowercase()
}

/// The sites the browser keeps (`example.com` also covers its subdomains),
/// from a list separated by semicolons, commas or spaces.
pub fn excluded(url: &str, list: &str) -> bool {
    let host = host_of(url);
    list.split([';', ',', ' ', '\n'])
        .map(|s| s.trim().trim_start_matches("*.").trim_start_matches('.').to_ascii_lowercase())
        .map(|s| if s.contains("://") { host_of(&s) } else { s.split('/').next().unwrap_or("").to_owned() })
        .filter(|s| !s.is_empty())
        .any(|s| host == s || host.ends_with(&format!(".{s}")))
}

/// An address without credentials, for the Mark of the Web and the list.
pub fn without_credentials(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else { return url.to_owned() };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (auth, tail) = rest.split_at(end);
    match auth.rfind('@') {
        Some(i) => format!("{scheme}://{}{tail}", &auth[i + 1..]),
        None => url.to_owned(),
    }
}

/// The `Zone.Identifier` stream that marks a file as from the internet, so
/// Windows warns before running it (what browsers write).
pub fn zone_identifier(url: &str, referrer: &str) -> String {
    let mut s = String::from("[ZoneTransfer]\r\nZoneId=3\r\n");
    let r = without_credentials(referrer);
    if can_fetch(&r) {
        s.push_str(&format!("ReferrerUrl={r}\r\n"));
    }
    let u = without_credentials(url);
    if can_fetch(&u) {
        s.push_str(&format!("HostUrl={u}\r\n"));
    }
    s
}

/// "1:30" or "01:30" as minutes after midnight.
pub fn parse_hhmm(s: &str) -> Option<u32> {
    let (h, m) = s.trim().split_once(':')?;
    let (h, m): (u32, u32) = (h.trim().parse().ok()?, m.trim().parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

/// "1:00-7:00" (or "1:00 to 7:00") as minutes after midnight.
pub fn parse_window(s: &str) -> Option<(u32, u32)> {
    let s = s.trim();
    let (a, b) = s.split_once('-').or_else(|| s.split_once(" to "))?;
    Some((parse_hhmm(a)?, parse_hhmm(b)?))
}

/// The speed limit choices, as in the config and their labels.
pub const LIMITS: [(&str, &str); 7] = [
    ("off", "No limit"),
    ("512k", "512 KB/s"),
    ("1m", "1 MB/s"),
    ("2m", "2 MB/s"),
    ("5m", "5 MB/s"),
    ("10m", "10 MB/s"),
    ("25m", "25 MB/s"),
];

/// "512k", "2m", "1.5m", "300000" as bytes a second; 0 for "off" or
/// anything unreadable.
pub fn parse_limit(s: &str) -> u64 {
    let s = s.trim().to_ascii_lowercase();
    let (num, mult) = if let Some(n) = s.strip_suffix('k') {
        (n, 1024.0)
    } else if let Some(n) = s.strip_suffix('m') {
        (n, 1024.0 * 1024.0)
    } else {
        (s.as_str(), 1.0)
    };
    num.trim().parse::<f64>().map(|n| (n.max(0.0) * mult) as u64).unwrap_or(0)
}

/// Which downloads may run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Policy {
    pub max_active: u32,
    /// Only between these minutes after midnight (wrapping past midnight
    /// when the start is later than the stop).
    pub window: Option<(u32, u32)>,
}

impl Policy {
    pub fn open_at(&self, minute: u32) -> bool {
        match self.window {
            None => true,
            Some((a, b)) if a == b => true,
            Some((a, b)) if a < b => minute >= a && minute < b,
            Some((a, b)) => minute >= a || minute < b,
        }
    }

    /// The queued downloads to start now, oldest first.
    pub fn to_start(&self, items: &[Download], minute: u32) -> Vec<u64> {
        if !self.open_at(minute) {
            return Vec::new();
        }
        let running = items.iter().filter(|d| d.state == State::Running).count() as u32;
        let room = self.max_active.max(1).saturating_sub(running) as usize;
        items.iter().filter(|d| d.state == State::Queued).take(room).map(|d| d.id).collect()
    }

    /// Running downloads the schedule now stops (they go back to waiting).
    pub fn to_stop(&self, items: &[Download], minute: u32) -> Vec<u64> {
        if self.open_at(minute) {
            return Vec::new();
        }
        items.iter().filter(|d| d.state == State::Running).map(|d| d.id).collect()
    }
}

/// A shared speed limit: `rate` bytes a second, with a second's burst.
#[derive(Debug, Clone, PartialEq)]
pub struct Bucket {
    pub rate: f64,
    tokens: f64,
    last: f64,
}

impl Bucket {
    pub fn new(rate: f64, now: f64) -> Self {
        Bucket { rate, tokens: rate, last: now }
    }

    pub fn set_rate(&mut self, rate: f64) {
        self.rate = rate;
        self.tokens = self.tokens.min(rate);
    }

    /// Take `n` bytes at `now` (seconds); how long to wait first, 0 when
    /// there's no limit or enough is saved up.
    pub fn take(&mut self, n: u64, now: f64) -> f64 {
        if self.rate <= 0.0 {
            return 0.0;
        }
        self.tokens = (self.tokens + (now - self.last).max(0.0) * self.rate).min(self.rate);
        self.last = now;
        self.tokens -= n as f64;
        if self.tokens >= 0.0 {
            0.0
        } else {
            -self.tokens / self.rate
        }
    }
}

/// A smoothed speed from (time, total bytes) samples.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Meter {
    last: Option<(f64, u64)>,
    speed: f64,
}

impl Meter {
    pub fn sample(&mut self, now: f64, total: u64) {
        if let Some((t, b)) = self.last {
            let dt = now - t;
            if dt < 0.2 {
                return;
            }
            let inst = total.saturating_sub(b) as f64 / dt;
            // Quick to rise, slower to fall: a short stall doesn't zero it.
            let k = if inst > self.speed { 0.5 } else { 0.25 };
            self.speed = if self.speed == 0.0 { inst } else { self.speed + (inst - self.speed) * k };
        }
        self.last = Some((now, total));
    }

    pub fn reset(&mut self) {
        *self = Meter::default();
    }

    /// Bytes a second.
    pub fn speed(&self) -> f64 {
        self.speed
    }

    /// Seconds left.
    pub fn eta(&self, left: u64) -> Option<f64> {
        (self.speed > 1.0).then_some(left as f64 / self.speed)
    }
}

/// "740 KB", "12.4 MB", "1.82 GB".
pub fn fmt_bytes(n: u64) -> String {
    let n = n as f64;
    if n < 1000.0 {
        format!("{n} B")
    } else if n < 1e6 {
        format!("{:.0} KB", n / 1e3)
    } else if n < 1e9 {
        let v = n / 1e6;
        if v < 100.0 {
            format!("{v:.1} MB")
        } else {
            format!("{v:.0} MB")
        }
    } else {
        format!("{:.2} GB", n / 1e9)
    }
}

pub fn fmt_speed(bytes_per_sec: f64) -> String {
    format!("{}/s", fmt_bytes(bytes_per_sec.max(0.0) as u64))
}

/// "8 s", "3 min", "1 h 05 min".
pub fn fmt_eta(secs: f64) -> String {
    let s = secs.max(0.0).round() as u64;
    if s < 60 {
        tr_fmt("{n} s", &[("n", &s)])
    } else if s < 3600 {
        tr_fmt("{n} min", &[("n", &s.div_ceil(60))])
    } else {
        tr_fmt("{h} h {m} min", &[("h", &(s / 3600)), ("m", &format!("{:02}", (s % 3600) / 60))])
    }
}

/// Every download the app knows, as saved in `downloads.toml`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct List {
    #[serde(default)]
    pub items: Vec<Download>,
    #[serde(default)]
    pub next_id: u64,
}

impl List {
    pub fn parse(text: &str) -> Self {
        let mut l: List = toml::from_str(text).unwrap_or_default();
        for d in &mut l.items {
            // Nothing runs before the app starts it again.
            if d.state == State::Running {
                d.state = State::Queued;
            }
        }
        l.next_id = l.next_id.max(l.items.iter().map(|d| d.id + 1).max().unwrap_or(1));
        l
    }

    pub fn to_toml(&self) -> String {
        toml::to_string(self).unwrap_or_default()
    }

    pub fn add(&mut self, mut d: Download) -> u64 {
        self.next_id = self.next_id.max(1);
        d.id = self.next_id;
        self.next_id += 1;
        let id = d.id;
        self.items.push(d);
        id
    }

    pub fn get(&self, id: u64) -> Option<&Download> {
        self.items.iter().find(|d| d.id == id)
    }

    pub fn get_mut(&mut self, id: u64) -> Option<&mut Download> {
        self.items.iter_mut().find(|d| d.id == id)
    }

    pub fn remove(&mut self, id: u64) -> Option<Download> {
        let i = self.items.iter().position(|d| d.id == id)?;
        Some(self.items.remove(i))
    }

    /// Drop the finished ones from the list (the files stay).
    pub fn clear_done(&mut self) -> usize {
        let before = self.items.len();
        self.items.retain(|d| d.state != State::Done);
        before - self.items.len()
    }

    /// The same address already waiting or running.
    pub fn pending_with(&self, url: &str) -> Option<u64> {
        self.items.iter().find(|d| d.state.pending() && d.url == url.trim()).map(|d| d.id)
    }

    /// Totals over what is still downloading: (done, total when every size
    /// is known, count).
    pub fn totals(&self) -> (u64, Option<u64>, usize) {
        let active: Vec<&Download> = self.items.iter().filter(|d| d.state == State::Running).collect();
        let done = active.iter().map(|d| d.done_bytes()).sum();
        let total = active.iter().map(|d| d.size).sum::<Option<u64>>();
        (done, total, active.len())
    }
}

// ---------------------------------------------------------------------
// Native messaging: the browser extension talks to `wex-downloads.exe
// --native-messaging`, which the browser starts, over stdin and stdout.
// Each message is JSON after its length as a 32-bit number in the
// machine's byte order (little-endian on Windows).

/// Host name in the browsers' registry keys and the extension.
pub const NATIVE_HOST: &str = "com.wexplorer.downloads";
/// The most a message may be (browsers cap host-to-browser at 1 MB).
pub const MAX_MESSAGE: usize = 1 << 20;

pub fn frame(json: &str) -> Vec<u8> {
    let b = json.as_bytes();
    let mut out = (b.len() as u32).to_le_bytes().to_vec();
    out.extend_from_slice(b);
    out
}

/// The first whole message in `buf` and how many bytes it took; `Err` for
/// one larger than [`MAX_MESSAGE`].
pub fn unframe(buf: &[u8]) -> Result<Option<(String, usize)>, String> {
    if buf.len() < 4 {
        return Ok(None);
    }
    let n = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize;
    if n > MAX_MESSAGE {
        return Err(format!("a message of {n} bytes is too large"));
    }
    if buf.len() < 4 + n {
        return Ok(None);
    }
    Ok(Some((String::from_utf8_lossy(&buf[4..4 + n]).into_owned(), 4 + n)))
}

/// What the extension asks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Request {
    /// Is the app there, and is the hand-off on?
    Ping,
    /// Take this download.
    Download {
        url: String,
        #[serde(default)]
        referrer: String,
        /// The name the browser chose, if any.
        #[serde(default)]
        filename: String,
        #[serde(default)]
        mime: String,
        #[serde(default)]
        size: Option<u64>,
        #[serde(default)]
        cookies: String,
        #[serde(default, rename = "userAgent")]
        user_agent: String,
    },
}

/// The app's answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Reply {
    pub ok: bool,
    /// Taking over is on (for Ping).
    #[serde(default)]
    pub enabled: bool,
    /// Sites the browser keeps, for the extension to skip without asking.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub exclude: String,
    /// Why it was refused (the browser then downloads it itself).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reason: String,
}

/// Decide a request: taking a download only when the hand-off is on, the
/// address is HTTP(S) and its site isn't excluded.
pub fn answer(req: &Request, enabled: bool, exclude: &str) -> Reply {
    match req {
        Request::Ping => Reply { ok: true, enabled, exclude: exclude.to_owned(), reason: String::new() },
        Request::Download { url, .. } => {
            let refuse = |r: &str| Reply { ok: false, enabled, exclude: String::new(), reason: r.into() };
            if !enabled {
                refuse("taking browser downloads is off")
            } else if !can_fetch(url) {
                refuse("only http and https addresses")
            } else if excluded(url, exclude) {
                refuse("this site is excluded")
            } else {
                Reply { ok: true, enabled, ..Default::default() }
            }
        }
    }
}

// ---------------------------------------------------------------------
// The shell: the app tells it how downloads are going (`WM_COPYDATA` to
// the shell's window), for the island, the taskbar button and the toast
// when one finishes.

/// `COPYDATASTRUCT::dwData` for download progress.
pub const COPYDATA_PROGRESS: usize = 0x5744_0001;
/// `COPYDATASTRUCT::dwData` for a finished download.
pub const COPYDATA_FINISHED: usize = 0x5744_0002;
/// The download manager's window class, for the shell and a second start.
pub const WINDOW_CLASS: &str = "WexDownloads";
/// `WM_COPYDATA` to the download manager: a link to add (JSON, UTF-8).
pub const COPYDATA_ADD: usize = 0x5744_0010;
/// `WM_COPYDATA` to the download manager: show the window.
pub const COPYDATA_SHOW: usize = 0x5744_0011;
/// `WM_COPYDATA` to the download manager: pause everything.
pub const COPYDATA_PAUSE_ALL: usize = 0x5744_0012;
/// `WM_COPYDATA` to the download manager: resume everything.
pub const COPYDATA_RESUME_ALL: usize = 0x5744_0013;
const NAME_CHARS: usize = 260;
const PATH_CHARS: usize = 520;

/// How downloads are going, for the island and the taskbar button.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Progress {
    /// The app's window (its taskbar button).
    pub hwnd: u64,
    pub active: u32,
    pub done: u64,
    /// 0 when a size isn't known.
    pub total: u64,
    /// Bytes a second.
    pub speed: u64,
    /// The first running download's name.
    pub name: String,
    /// Everything is paused (the bar shows paused).
    pub paused: bool,
}

impl Progress {
    pub fn fraction(&self) -> Option<f32> {
        (self.total > 0).then(|| (self.done as f64 / self.total as f64).clamp(0.0, 1.0) as f32)
    }

    pub fn encode(&self) -> Vec<u8> {
        use crate::wire::*;
        let mut b = vec![0u8; 40 + NAME_CHARS * 2];
        put_u64(&mut b, 0, self.hwnd);
        put_u32(&mut b, 8, self.active);
        put_u32(&mut b, 12, self.paused as u32);
        put_u64(&mut b, 16, self.done);
        put_u64(&mut b, 24, self.total);
        put_u64(&mut b, 32, self.speed);
        put_wstr(&mut b, 40, NAME_CHARS, &self.name);
        b
    }

    pub fn decode(b: &[u8]) -> Option<Self> {
        use crate::wire::*;
        (b.len() >= 40).then(|| Progress {
            hwnd: u64_at(b, 0),
            active: u32_at(b, 8),
            paused: u32_at(b, 12) != 0,
            done: u64_at(b, 16),
            total: u64_at(b, 24),
            speed: u64_at(b, 32),
            name: wstr_at(b, 40, NAME_CHARS),
        })
    }
}

/// A download that finished, for the toast.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Finished {
    pub path: String,
    pub size: u64,
}

impl Finished {
    pub fn encode(&self) -> Vec<u8> {
        use crate::wire::*;
        let mut b = vec![0u8; 8 + PATH_CHARS * 2];
        put_u64(&mut b, 0, self.size);
        put_wstr(&mut b, 8, PATH_CHARS, &self.path);
        b
    }

    pub fn decode(b: &[u8]) -> Option<Self> {
        use crate::wire::*;
        (b.len() >= 10).then(|| Finished { size: u64_at(b, 0), path: wstr_at(b, 8, PATH_CHARS) }).filter(|f| !f.path.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segments_cover_the_file() {
        let s = plan_segments(10 * MIN_SEGMENT + 7, 4, true);
        assert_eq!(s.len(), 4);
        assert_eq!(s[0].start, 0);
        assert_eq!(s.last().unwrap().end, 10 * MIN_SEGMENT + 7);
        for w in s.windows(2) {
            assert_eq!(w[0].end, w[1].start);
        }
        // Small files and servers without ranges get one connection.
        assert_eq!(plan_segments(MIN_SEGMENT / 2, 8, true).len(), 1);
        assert_eq!(plan_segments(100 * MIN_SEGMENT, 8, false).len(), 1);
        assert_eq!(plan_segments(3 * MIN_SEGMENT, 8, true).len(), 3);
        assert_eq!(plan_segments(100 * MIN_SEGMENT, 99, true).len(), MAX_CONNECTIONS as usize);
        assert_eq!(plan_segments(0, 8, true), vec![Segment { start: 0, end: 0, done: 0 }]);
    }

    #[test]
    fn a_free_connection_takes_half_of_the_largest_part() {
        let mut s = plan_segments(8 * MIN_SEGMENT, 2, true);
        s[0].done = s[0].len(); // finished
        s[1].done = MIN_SEGMENT; // 3 MiB left
        let new = steal(&mut s, &[false, true]).unwrap();
        assert_eq!(new, 2);
        assert_eq!(s[1].end, s[2].start);
        assert_eq!(s[2].end, 8 * MIN_SEGMENT);
        assert_eq!(s[1].left() + s[2].left(), 3 * MIN_SEGMENT);
        // Too little left to be worth it.
        let mut t = vec![Segment { start: 0, end: MIN_STEAL, done: 0 }];
        assert_eq!(steal(&mut t, &[true]), None);
        // Only busy parts are split (a paused one isn't stolen from).
        let mut u = plan_segments(8 * MIN_SEGMENT, 1, true);
        assert_eq!(steal(&mut u, &[false]), None);
    }

    #[test]
    fn progress_and_completion() {
        let mut d = Download::new(1, "https://example.com/a.zip", "C:\\D", Origin::Pasted, 0);
        assert_eq!(d.progress(), None);
        d.size = Some(4 * MIN_SEGMENT);
        d.segments = plan_segments(4 * MIN_SEGMENT, 2, true);
        d.segments[0].done = d.segments[0].len();
        assert_eq!(d.progress(), Some(0.5));
        assert!(!d.complete());
        d.segments[1].done = d.segments[1].len();
        assert!(d.complete());
        assert_eq!(d.left(), Some(0));
        d.reset();
        assert_eq!(d.done_bytes(), 0);
    }

    #[test]
    fn resuming_needs_the_same_file() {
        let a = Validator { size: Some(10), etag: "\"x\"".into(), last_modified: String::new() };
        assert!(a.same_file(&a.clone()));
        assert!(!a.same_file(&Validator { etag: "\"y\"".into(), ..a.clone() }));
        assert!(!a.same_file(&Validator { size: Some(11), ..a.clone() }));
        let d = Validator { size: Some(10), etag: String::new(), last_modified: "Tue, 01 Dec 2026 10:00:00 GMT".into() };
        assert!(d.same_file(&d.clone()));
        assert!(!d.same_file(&Validator { last_modified: "Wed, 02 Dec 2026 10:00:00 GMT".into(), ..d.clone() }));
        // A server that stopped sending its ETag can't be trusted.
        assert!(!a.same_file(&Validator { size: Some(10), ..Default::default() }));
        // Neither ever said anything: the size is all there is.
        let n = Validator { size: Some(10), ..Default::default() };
        assert!(n.same_file(&n.clone()));
        assert!(!Validator::default().same_file(&Validator::default()), "no size, no resume");
    }

    #[test]
    fn content_ranges() {
        assert_eq!(parse_content_range("bytes 200-1023/146515"), Some((200, 1024, Some(146515))));
        assert_eq!(parse_content_range("bytes 0-0/*"), Some((0, 1, None)));
        assert_eq!(parse_content_range("bytes 5-2/9"), None);
        assert_eq!(parse_content_range("garbage"), None);
    }

    #[test]
    fn names_from_headers() {
        assert_eq!(content_disposition_name("attachment; filename=\"report.pdf\"").as_deref(), Some("report.pdf"));
        assert_eq!(content_disposition_name("attachment; filename=plain.txt").as_deref(), Some("plain.txt"));
        assert_eq!(
            content_disposition_name("attachment; filename=\"fallback.txt\"; filename*=UTF-8''%E2%82%AC%20rates.txt").as_deref(),
            Some("€ rates.txt")
        );
        assert_eq!(content_disposition_name("attachment; filename*=iso-8859-1'en'%A3%20rates").as_deref(), Some("£ rates"));
        assert_eq!(content_disposition_name("attachment; filename=\"semi;colon.zip\"").as_deref(), Some("semi;colon.zip"));
        assert_eq!(content_disposition_name("attachment; filename=\"..\\\\..\\\\evil.exe\"").as_deref(), Some("evil.exe"), "no paths");
        assert_eq!(content_disposition_name("inline"), None);
        assert_eq!(content_disposition_name("attachment; filename=\"\""), None);
    }

    #[test]
    fn names_from_addresses() {
        assert_eq!(name_from_url("https://example.com/files/My%20Setup.exe?x=1#y"), "My Setup.exe");
        assert_eq!(name_from_url("https://example.com/"), "download");
        assert_eq!(name_from_url("https://example.com"), "download");
        assert_eq!(choose_name(None, "https://example.com/get?id=7", "application/pdf"), "get.pdf");
        assert_eq!(choose_name(Some("attachment; filename=\"a:b?.zip\""), "https://x/y", ""), "a_b_.zip");
        assert_eq!(choose_name(None, "https://example.com/data", ""), "data");
    }

    #[test]
    fn safe_names() {
        assert_eq!(sanitize_name("con.txt"), "_con.txt");
        assert_eq!(sanitize_name("  trailing dots... "), "trailing dots");
        assert_eq!(sanitize_name("tab\there"), "tab_here");
        assert_eq!(sanitize_name(""), "download");
        let long = format!("{}.iso", "x".repeat(400));
        let s = sanitize_name(&long);
        assert!(s.ends_with(".iso") && s.chars().count() <= 180);
        assert_eq!(split_ext("archive.tar.gz"), ("archive.tar", ".gz"));
        assert_eq!(split_ext(".bashrc"), (".bashrc", ""));
        assert_eq!(split_ext("noext"), ("noext", ""));
    }

    #[test]
    fn unique_names_skip_files_and_parts() {
        let taken = ["a.zip", "a (2).zip.wexpart"];
        let t = |n: &str| taken.contains(&n);
        assert_eq!(unique_name("a.zip", t), "a (3).zip");
        assert_eq!(unique_name("b.zip", t), "b.zip");
        assert_eq!(unique_name("a", |n| n == "a"), "a (2)");
    }

    #[test]
    fn links_in_pasted_text() {
        let t = "Get it at https://example.com/a.zip, or (http://mirror.example.org/a.zip). Again: https://example.com/a.zip";
        assert_eq!(links_in(t), vec!["https://example.com/a.zip", "http://mirror.example.org/a.zip"]);
        assert!(links_in("no links, ftp://x/y, https:///bad").is_empty());
        assert_eq!(links_in("<a href=\"https://x.org/f\">"), vec!["https://x.org/f"]);
    }

    #[test]
    fn hosts_and_exclusions() {
        assert!(can_fetch("HTTPS://example.com/x"));
        assert!(!can_fetch("blob:https://example.com/123"));
        assert!(!can_fetch("data:text/plain,hi"));
        assert!(!can_fetch("https://"));
        assert_eq!(host_of("https://user:pw@Files.Example.com:8443/a"), "files.example.com");
        assert_eq!(host_of("http://[::1]:8080/x"), "::1");
        assert!(excluded("https://drive.google.com/x", "google.com; example.org"));
        assert!(excluded("https://example.org/x", "*.example.org"));
        assert!(excluded("https://example.org/x", "https://example.org/"));
        assert!(!excluded("https://notgoogle.com/x", "google.com"));
        assert!(!excluded("https://example.com/x", ""));
    }

    #[test]
    fn mark_of_the_web() {
        let z = zone_identifier("https://u:p@example.com/a.exe", "https://example.com/page");
        assert_eq!(z, "[ZoneTransfer]\r\nZoneId=3\r\nReferrerUrl=https://example.com/page\r\nHostUrl=https://example.com/a.exe\r\n");
        assert_eq!(zone_identifier("https://example.com/a", ""), "[ZoneTransfer]\r\nZoneId=3\r\nHostUrl=https://example.com/a\r\n");
    }

    fn dl(id: u64, state: State) -> Download {
        Download { id, state, ..Default::default() }
    }

    #[test]
    fn the_queue_and_the_schedule() {
        let p = Policy { max_active: 2, window: None };
        let items = vec![dl(1, State::Running), dl(2, State::Queued), dl(3, State::Queued), dl(4, State::Paused)];
        assert_eq!(p.to_start(&items, 0), vec![2]);
        let night = Policy { max_active: 3, window: Some((parse_hhmm("1:00").unwrap(), parse_hhmm("07:00").unwrap())) };
        assert!(night.open_at(90));
        assert!(!night.open_at(12 * 60));
        assert!(night.to_start(&items, 12 * 60).is_empty());
        assert_eq!(night.to_stop(&items, 12 * 60), vec![1]);
        assert_eq!(night.to_start(&items, 120), vec![2, 3]);
        let wrap = Policy { max_active: 1, window: Some((23 * 60, 6 * 60)) };
        assert!(wrap.open_at(23 * 60 + 30) && wrap.open_at(60) && !wrap.open_at(12 * 60));
        assert_eq!(parse_hhmm("24:00"), None);
        assert_eq!(parse_hhmm("7:5"), Some(425));
        assert_eq!(parse_window("1:00-7:00"), Some((60, 420)));
        assert_eq!(parse_window("23:30 to 6:00"), Some((1410, 360)));
        assert_eq!(parse_window(""), None);
        assert_eq!(parse_limit("off"), 0);
        assert_eq!(parse_limit("512k"), 512 * 1024);
        assert_eq!(parse_limit("2M"), 2 << 20);
        assert_eq!(parse_limit("1000"), 1000);
        assert!(LIMITS.iter().all(|(k, _)| *k == "off" || parse_limit(k) > 0));
    }

    #[test]
    fn the_speed_limit() {
        let mut b = Bucket::new(1000.0, 0.0);
        assert_eq!(b.take(1000, 0.0), 0.0, "a second's burst");
        assert!((b.take(500, 0.0) - 0.5).abs() < 1e-9, "then waits");
        assert_eq!(b.take(100, 2.0), 0.0, "refilled");
        let mut off = Bucket::new(0.0, 0.0);
        assert_eq!(off.take(1 << 30, 0.0), 0.0);
    }

    #[test]
    fn speed_and_time_left() {
        let mut m = Meter::default();
        m.sample(0.0, 0);
        m.sample(1.0, 1_000_000);
        assert_eq!(m.speed(), 1_000_000.0);
        m.sample(1.1, 2_000_000); // too soon: ignored
        assert_eq!(m.speed(), 1_000_000.0);
        assert_eq!(m.eta(5_000_000), Some(5.0));
        assert_eq!(fmt_eta(5.0), "5 s");
        assert_eq!(fmt_eta(130.0), "3 min");
        assert_eq!(fmt_eta(3900.0), "1 h 05 min");
        assert_eq!(fmt_bytes(999), "999 B");
        assert_eq!(fmt_bytes(12_400_000), "12.4 MB");
        assert_eq!(fmt_bytes(1_820_000_000), "1.82 GB");
        assert_eq!(fmt_speed(2_500_000.0), "2.5 MB/s");
    }

    #[test]
    fn the_list_survives_a_restart() {
        let mut l = List::default();
        let mut d = Download::new(0, "https://example.com/a.iso", "C:\\D", Origin::Browser, 5);
        d.cookies = "session=secret".into();
        d.size = Some(3 * MIN_SEGMENT);
        d.segments = plan_segments(3 * MIN_SEGMENT, 3, true);
        d.segments[1].done = 1234;
        d.state = State::Running;
        let id = l.add(d);
        let text = l.to_toml();
        assert!(!text.contains("secret"), "cookies never reach the disk");
        let back = List::parse(&text);
        let b = back.get(id).unwrap();
        assert_eq!(b.state, State::Queued, "nothing runs until started");
        assert_eq!(b.segments[1].done, 1234);
        assert_eq!(b.origin, Origin::Browser);
        assert!(b.cookies.is_empty());
        assert_eq!(back.pending_with("https://example.com/a.iso"), Some(id));
        let mut l2 = back.clone();
        assert_eq!(l2.add(Download::default()), id + 1);
        l2.get_mut(id).unwrap().state = State::Done;
        assert_eq!(l2.clear_done(), 1);
        assert!(List::parse("not toml").items.is_empty());
    }

    #[test]
    fn native_messages() {
        let f = frame("{\"type\":\"ping\"}");
        assert_eq!(&f[..4], &15u32.to_le_bytes());
        assert_eq!(unframe(&f).unwrap(), Some(("{\"type\":\"ping\"}".into(), 19)));
        assert_eq!(unframe(&f[..10]).unwrap(), None);
        assert!(unframe(&u32::MAX.to_le_bytes()).is_err());
        let r: Request = serde_json::from_str(
            r#"{"type":"download","url":"https://example.com/a.zip","referrer":"https://example.com/","size":123,"userAgent":"UA"}"#,
        )
        .unwrap();
        assert!(matches!(&r, Request::Download { size: Some(123), user_agent, .. } if user_agent == "UA"));
        assert!(answer(&r, true, "").ok);
        assert!(!answer(&r, false, "").ok);
        assert!(!answer(&r, true, "example.com").ok);
        let blob = Request::Download {
            url: "blob:https://x/1".into(),
            referrer: String::new(),
            filename: String::new(),
            mime: String::new(),
            size: None,
            cookies: String::new(),
            user_agent: String::new(),
        };
        assert_eq!(answer(&blob, true, "").reason, "only http and https addresses");
        let p = answer(&Request::Ping, true, "a.com");
        assert!(p.ok && p.enabled && p.exclude == "a.com");
        let json = serde_json::to_string(&p).unwrap();
        assert!(json.contains("\"enabled\":true") && !json.contains("reason"));
    }

    #[test]
    fn shell_messages_round_trip() {
        let p = Progress { hwnd: 0x1234, active: 2, done: 5, total: 10, speed: 99, name: "a.zip".into(), paused: false };
        assert_eq!(Progress::decode(&p.encode()), Some(p.clone()));
        assert_eq!(p.fraction(), Some(0.5));
        assert_eq!(Progress { total: 0, ..p }.fraction(), None);
        let f = Finished { path: "C:\\Users\\a\\Downloads\\a.zip".into(), size: 42 };
        assert_eq!(Finished::decode(&f.encode()), Some(f));
        assert_eq!(Finished::decode(&[0u8; 4]), None);
    }

    #[test]
    fn percent_decoding_is_lossless_for_odd_input() {
        assert_eq!(percent_decode("a%20b%"), "a b%");
        assert_eq!(percent_decode("%zz%4"), "%zz%4");
        assert_eq!(percent_decode("%E2%82%AC"), "€");
    }
}
