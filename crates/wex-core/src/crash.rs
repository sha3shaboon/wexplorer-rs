//! Crash reports. When a wexplorer program panics or takes an unhandled
//! exception, it writes a minidump and a small JSON report beside it in
//! `%LOCALAPPDATA%\wexplorer\crashes`; Settings > Shell lists them. This
//! module is the part without OS calls: the report, its file names, which
//! old ones go, and how a crash reads in the list.

use crate::i18n::{tr, tr_fmt};
use serde::{Deserialize, Serialize};

/// How many crashes are kept (the newest; older dumps and reports go).
pub const KEEP: usize = 10;

/// The environment variable that lets `--crash-test` crash on purpose
/// (so a stray argument can't take the shell down).
pub const TEST_ENV: &str = "WEX_CRASH_TEST";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Kind {
    /// A Rust panic (the program aborts after it).
    Panic,
    /// A Windows exception nobody handled (an access violation, say).
    Exception { code: u32, address: u64 },
    /// The UI thread stopped answering; the supervisor ended it.
    Hang { secs: u64 },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Report {
    /// The program: "wexplorer", "wex-taskmgr", "wex-media", ...
    pub app: String,
    pub version: String,
    /// What it was doing: the shell's role, "settings", "peek", ...
    #[serde(default)]
    pub role: String,
    /// Seconds since 1970 (UTC).
    pub when: u64,
    pub kind: Kind,
    /// The panic message, or the exception's name.
    pub message: String,
    /// Where: the panic's file:line, or the faulting module and offset.
    #[serde(default)]
    pub location: String,
    #[serde(default)]
    pub thread: String,
    #[serde(default)]
    pub backtrace: String,
    /// The minidump's file name in the same folder (empty if it couldn't be written).
    #[serde(default)]
    pub dump: String,
}

impl Report {
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    pub fn from_json(s: &str) -> Option<Report> {
        serde_json::from_str(s).ok()
    }

    /// One line for the list: "wex-media: Access violation in avcodec-61.dll+0x1234".
    pub fn title(&self) -> String {
        let what = match &self.kind {
            Kind::Panic => tr_fmt("Panic: {message}", &[("message", &first_line(&self.message, 90))]),
            Kind::Exception { code, .. } => exception_name(*code).to_string(),
            Kind::Hang { secs } => tr_fmt("Not responding for {n} s", &[("n", secs)]),
        };
        if self.location.is_empty() {
            format!("{}: {what}", self.app)
        } else {
            tr_fmt("{app}: {what} at {place}", &[("app", &self.app), ("what", &what), ("place", &self.location)])
        }
    }

    /// Everything, as text to copy into an issue.
    pub fn details(&self) -> String {
        let mut s = format!("{} {}", self.app, self.version);
        if !self.role.is_empty() {
            s.push_str(&format!(" ({})", self.role));
        }
        s.push_str(&format!("\n{}\n", civil(self.when)));
        match &self.kind {
            Kind::Panic => s.push_str(&format!("panic: {}\n", self.message)),
            Kind::Exception { code, address } => {
                s.push_str(&format!("exception {code:#010x} ({}) at {address:#x}\n", exception_name(*code)));
            }
            Kind::Hang { secs } => s.push_str(&format!("not responding for {secs} s; ended and restarted by the supervisor\n")),
        }
        if !self.location.is_empty() {
            s.push_str(&format!("at {}\n", self.location));
        }
        if !self.thread.is_empty() {
            s.push_str(&format!("thread {}\n", self.thread));
        }
        if !self.backtrace.is_empty() {
            s.push('\n');
            s.push_str(self.backtrace.trim_end());
            s.push('\n');
        }
        s
    }
}

/// The report's and the dump's file names: `app-YYYYMMDD-HHMMSS-pid.json`
/// and `.dmp`. The pid keeps two crashes in the same second apart.
pub fn file_stem(app: &str, when: u64, pid: u32) -> String {
    let (y, mo, d, h, mi, s) = civil_parts(when);
    let app: String = app.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    format!("{app}-{y:04}{mo:02}{d:02}-{h:02}{mi:02}{s:02}-{pid}")
}

/// The files of crashes beyond the newest `keep`, given the folder's file
/// names and their modified times (seconds). A report and its dump share a
/// stem and go together; anything else in the folder is left alone.
pub fn to_prune(files: &[(String, u64)], keep: usize) -> Vec<String> {
    let mut stems: Vec<(String, u64)> = Vec::new();
    for (name, t) in files {
        let Some(stem) = name.strip_suffix(".json").or_else(|| name.strip_suffix(".dmp")) else { continue };
        match stems.iter_mut().find(|(s, _)| s == stem) {
            Some(e) => e.1 = e.1.max(*t),
            None => stems.push((stem.to_string(), *t)),
        }
    }
    // Newest first; the name breaks ties so the order is stable.
    stems.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| b.0.cmp(&a.0)));
    let old: Vec<&String> = stems.iter().skip(keep).map(|(s, _)| s).collect();
    files
        .iter()
        .filter(|(name, _)| {
            name.strip_suffix(".json").or_else(|| name.strip_suffix(".dmp")).is_some_and(|stem| old.iter().any(|o| *o == stem))
        })
        .map(|(n, _)| n.clone())
        .collect()
}

/// Windows' name for an exception code.
pub fn exception_name(code: u32) -> &'static str {
    match code {
        0xC000_0005 => "Access violation",
        0xC000_0006 => "In-page error",
        0xC000_001D => "Illegal instruction",
        0xC000_0025 => "Noncontinuable exception",
        0xC000_008C => "Array bounds exceeded",
        0xC000_008E => "Float divide by zero",
        0xC000_0094 => "Integer divide by zero",
        0xC000_0095 => "Integer overflow",
        0xC000_0096 => "Privileged instruction",
        0xC000_00FD => "Stack overflow",
        0xC000_0374 => "Heap corruption",
        0xC000_0409 => "Stack buffer overrun",
        0xC000_0417 => "Invalid parameter",
        0xC000_0602 => "Fail fast",
        0x8000_0003 => "Breakpoint",
        0xE06D_7363 => "C++ exception",
        0xE043_4352 => "CLR exception",
        _ => "Unhandled exception",
    }
}

/// The panic payload's text and where it happened, from `PanicHookInfo`'s
/// Display ("panicked at src/x.rs:12:5:\nmessage").
pub fn split_panic(display: &str) -> (String, String) {
    let rest = display.strip_prefix("panicked at ").unwrap_or(display);
    match rest.split_once(":\n") {
        Some((loc, msg)) => (msg.trim().to_string(), loc.trim().to_string()),
        None => (rest.trim().to_string(), String::new()),
    }
}

/// The interesting frames of a captured backtrace: drops the frames of the
/// panic and backtrace machinery itself and the runtime's start-up, and
/// keeps at most `max`.
pub fn trim_backtrace(bt: &str, max: usize) -> String {
    const NOISE: [&str; 9] = [
        "std::backtrace",
        "std::panicking",
        "core::panicking",
        "std::panic::",
        "std::sys::backtrace",
        "std::rt::lang_start",
        "__scrt_common_main",
        "BaseThreadInitThunk",
        "RtlUserThreadStart",
    ];
    let mut out = Vec::new();
    let mut frame: Vec<&str> = Vec::new();
    let flush = |frame: &mut Vec<&str>, out: &mut Vec<String>| {
        if let Some(head) = frame.first() {
            if !NOISE.iter().any(|n| head.contains(n)) && !head.contains("crash::") {
                out.push(frame.join("\n"));
            }
        }
        frame.clear();
    };
    for line in bt.lines() {
        let t = line.trim_start();
        // A new frame starts with its number: "12: name".
        let numbered = t.split_once(':').is_some_and(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
        if numbered {
            flush(&mut frame, &mut out);
        }
        if !t.is_empty() {
            frame.push(line);
        }
    }
    flush(&mut frame, &mut out);
    out.truncate(max);
    out.join("\n")
}

fn first_line(s: &str, max: usize) -> String {
    let l = s.lines().next().unwrap_or("").trim();
    if l.chars().count() > max {
        format!("{}…", l.chars().take(max - 1).collect::<String>())
    } else {
        l.to_string()
    }
}

/// Seconds since 1970 as (year, month, day, hour, minute, second), UTC.
fn civil_parts(t: u64) -> (i64, u32, u32, u32, u32, u32) {
    let days = (t / 86_400) as i64;
    let secs = t % 86_400;
    // Howard Hinnant's days-to-civil.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = if m <= 2 { y + 1 } else { y };
    (y, m, d, (secs / 3600) as u32, (secs / 60 % 60) as u32, (secs % 60) as u32)
}

/// "2026-12-20 13:45:01 UTC".
pub fn civil(t: u64) -> String {
    let (y, mo, d, h, mi, s) = civil_parts(t);
    format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02} UTC")
}

/// "just now", "5 minutes ago", "3 hours ago", "2 days ago".
pub fn ago(when: u64, now: u64) -> String {
    let d = now.saturating_sub(when);
    match d {
        0..=59 => tr("just now").into(),
        60..=3599 => plural(d / 60, tr("1 minute ago"), tr("{n} minutes ago")),
        3600..=86_399 => plural(d / 3600, tr("1 hour ago"), tr("{n} hours ago")),
        _ => plural(d / 86_400, tr("1 day ago"), tr("{n} days ago")),
    }
}

fn plural(n: u64, one: &str, many: &str) -> String {
    if n == 1 {
        one.to_owned()
    } else {
        crate::i18n::fill(many, &[("n", &n)])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(kind: Kind) -> Report {
        Report {
            app: "wex-media".into(),
            version: "0.18.0".into(),
            role: "peek".into(),
            when: 1_797_774_301,
            kind,
            message: "index out of bounds: the len is 3 but the index is 7".into(),
            location: "crates/wex-media/src/player.rs:120:9".into(),
            thread: "main".into(),
            backtrace: String::new(),
            dump: "wex-media-20261220-134501-42.dmp".into(),
        }
    }

    #[test]
    fn round_trip_and_text() {
        let r = report(Kind::Panic);
        let back = Report::from_json(&r.to_json()).unwrap();
        assert_eq!(back, r);
        assert_eq!(
            r.title(),
            "wex-media: Panic: index out of bounds: the len is 3 but the index is 7 at crates/wex-media/src/player.rs:120:9"
        );
        let e = report(Kind::Exception { code: 0xC000_0005, address: 0x7ff6_1234 });
        assert!(e.title().starts_with("wex-media: Access violation"));
        assert!(e.details().contains("exception 0xc0000005 (Access violation) at 0x7ff61234"));
        assert!(e.details().contains("2026-12-20 13:45:01 UTC"));
        // Old reports without the optional fields still read.
        let min = r#"{"app":"wexplorer","version":"0.17.0","when":5,"kind":{"type":"panic"},"message":"x"}"#;
        assert_eq!(Report::from_json(min).unwrap().dump, "");
    }

    #[test]
    fn names_and_dates() {
        assert_eq!(file_stem("wex-media", 1_797_774_301, 42), "wex-media-20261220-134501-42");
        assert_eq!(file_stem("a b/c", 0, 1), "a_b_c-19700101-000000-1");
        assert_eq!(civil(951_782_400), "2000-02-29 00:00:00 UTC");
        assert_eq!(ago(100, 130), "just now");
        assert_eq!(ago(0, 60), "1 minute ago");
        assert_eq!(ago(0, 7300), "2 hours ago");
        assert_eq!(ago(0, 3 * 86_400), "3 days ago");
    }

    #[test]
    fn pruning_keeps_the_newest_pairs() {
        let files: Vec<(String, u64)> = vec![
            ("a.json".into(), 10),
            ("a.dmp".into(), 10),
            ("b.json".into(), 30),
            ("b.dmp".into(), 30),
            ("c.json".into(), 20),
            ("notes.txt".into(), 1),
            ("d.dmp".into(), 5),
        ];
        let mut gone = to_prune(&files, 2);
        gone.sort();
        assert_eq!(gone, vec!["a.dmp", "a.json", "d.dmp"]);
        assert!(to_prune(&files, 10).is_empty());
    }

    #[test]
    fn panic_text_and_backtrace() {
        let (msg, loc) = split_panic("panicked at src/main.rs:5:9:\nboom\nmore");
        assert_eq!((msg.as_str(), loc.as_str()), ("boom\nmore", "src/main.rs:5:9"));
        assert_eq!(split_panic("odd").0, "odd");
        let bt = "   0: std::backtrace::Backtrace::force_capture\n             at /rustc/x/backtrace.rs:1\n   1: wex_win::crash::hook\n   2: std::panicking::rust_panic_with_hook\n   3: wex_media::player::decode\n             at crates/wex-media/src/player.rs:120\n   4: wex_media::main\n   5: std::rt::lang_start\n";
        let t = trim_backtrace(bt, 10);
        assert_eq!(t, "   3: wex_media::player::decode\n             at crates/wex-media/src/player.rs:120\n   4: wex_media::main");
        assert_eq!(trim_backtrace(bt, 1).lines().count(), 2);
    }

    #[test]
    fn exception_names() {
        assert_eq!(exception_name(0xC000_00FD), "Stack overflow");
        assert_eq!(exception_name(0x1234), "Unhandled exception");
    }
}
