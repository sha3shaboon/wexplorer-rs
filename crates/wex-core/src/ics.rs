//! Calendar links (`.ics`, iCalendar) for the agenda widget: events, their
//! time zones (`VTIMEZONE`), repeats (`RRULE` daily, weekly, monthly and
//! yearly, with `INTERVAL`, `COUNT`, `UNTIL`, `BYDAY`, `BYMONTHDAY`,
//! `BYMONTH`), skipped dates (`EXDATE`) and moved occurrences
//! (`RECURRENCE-ID`), expanded into the occurrences inside a window.
//!
//! Times are seconds since 1970: "UTC" ones are instants, "civil" ones a
//! wall-clock reading in some zone. Floating times, all-day events and
//! zones a file does not describe are read in the computer's own zone,
//! through the `local_to_utc` the caller passes.

use std::collections::{HashMap, HashSet};

const DAY: i64 = 86_400;

/// Days since 1970-01-01 of a civil date.
pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = m as i64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The civil date of a day number.
pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// 0 = Monday … 6 = Sunday.
pub fn weekday(days: i64) -> u32 {
    (days + 3).rem_euclid(7) as u32
}

fn days_in_month(y: i64, m: u32) -> u32 {
    let next = if m == 12 { days_from_civil(y + 1, 1, 1) } else { days_from_civil(y, m + 1, 1) };
    (next - days_from_civil(y, m, 1)) as u32
}

/// A time as the file gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Stamp {
    Utc(i64),
    /// Civil seconds in a zone (None: floating, the computer's own).
    Zoned(i64, Option<String>),
    /// A whole day (civil midnight).
    Date(i64),
}

impl Stamp {
    fn civil(&self) -> i64 {
        match *self {
            Stamp::Utc(t) | Stamp::Zoned(t, _) | Stamp::Date(t) => t,
        }
    }

    fn with_civil(&self, t: i64) -> Stamp {
        match self {
            Stamp::Utc(_) => Stamp::Utc(t),
            Stamp::Zoned(_, z) => Stamp::Zoned(t, z.clone()),
            Stamp::Date(_) => Stamp::Date(t),
        }
    }
}

/// One line: its name, parameters and value.
struct Prop<'a> {
    name: String,
    params: Vec<(String, String)>,
    value: &'a str,
}

impl Prop<'_> {
    fn param(&self, k: &str) -> Option<&str> {
        self.params.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str())
    }
}

fn parse_prop(line: &str) -> Option<Prop<'_>> {
    // The value starts at the first colon outside quotes.
    let mut quoted = false;
    let mut colon = None;
    for (i, c) in line.char_indices() {
        match c {
            '"' => quoted = !quoted,
            ':' if !quoted => {
                colon = Some(i);
                break;
            }
            _ => {}
        }
    }
    let colon = colon?;
    let (head, value) = (&line[..colon], &line[colon + 1..]);
    let mut parts = head.split(';');
    let name = parts.next()?.trim().to_ascii_uppercase();
    let params = parts
        .filter_map(|p| p.split_once('='))
        .map(|(k, v)| (k.trim().to_ascii_uppercase(), v.trim().trim_matches('"').to_string()))
        .collect();
    Some(Prop { name, params, value })
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n' | 'N') => out.push('\n'),
                Some(o) => out.push(o),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// "20261226T090000Z", "20261226T090000", "20261226".
fn parse_stamp(value: &str, tzid: Option<&str>, date_only: bool) -> Option<Stamp> {
    let v = value.trim();
    let num = |s: &str| s.parse::<i64>().ok();
    let y = num(v.get(0..4)?)?;
    let m = num(v.get(4..6)?)? as u32;
    let d = num(v.get(6..8)?)? as u32;
    if !(1..=12).contains(&m) || d == 0 || d > 31 {
        return None;
    }
    let day = days_from_civil(y, m, d) * DAY;
    if date_only || v.len() == 8 {
        return Some(Stamp::Date(day));
    }
    let t = v.get(8..9).filter(|c| *c == "T")?;
    let _ = t;
    let hh = num(v.get(9..11)?)?;
    let mm = num(v.get(11..13)?)?;
    let ss = num(v.get(13..15)?).unwrap_or(0);
    let civil = day + hh * 3600 + mm * 60 + ss;
    if v.ends_with('Z') {
        Some(Stamp::Utc(civil))
    } else {
        Some(Stamp::Zoned(civil, tzid.map(str::to_string)))
    }
}

/// "PT1H30M", "P1D", "-PT15M".
fn parse_duration(s: &str) -> Option<i64> {
    let s = s.trim();
    let (neg, s) = match s.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    let s = s.strip_prefix('P')?;
    let mut total = 0i64;
    let mut n = String::new();
    for c in s.chars() {
        match c {
            '0'..='9' => n.push(c),
            'T' => {}
            'W' | 'D' | 'H' | 'M' | 'S' => {
                let v: i64 = n.parse().ok()?;
                n.clear();
                total += v * match c {
                    'W' => 7 * DAY,
                    'D' => DAY,
                    'H' => 3600,
                    'M' => 60,
                    _ => 1,
                };
            }
            _ => return None,
        }
    }
    Some(if neg { -total } else { total })
}

/// "+0100", "-0530".
fn parse_offset(s: &str) -> Option<i64> {
    let s = s.trim();
    let sign = if s.starts_with('-') { -1 } else { 1 };
    let d = s.trim_start_matches(['+', '-']);
    let h: i64 = d.get(0..2)?.parse().ok()?;
    let m: i64 = d.get(2..4)?.parse().ok()?;
    let sec: i64 = d.get(4..6).and_then(|x| x.parse().ok()).unwrap_or(0);
    Some(sign * (h * 3600 + m * 60 + sec))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Freq {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Rule {
    freq: Freq,
    interval: i64,
    count: Option<u32>,
    until: Option<Stamp>,
    /// (ordinal, weekday 0 = Monday); ordinal 0 = every.
    by_day: Vec<(i32, u32)>,
    by_month_day: Vec<i32>,
    by_month: Vec<u32>,
}

fn parse_rule(s: &str) -> Option<Rule> {
    let mut r = Rule { freq: Freq::Daily, interval: 1, count: None, until: None, by_day: vec![], by_month_day: vec![], by_month: vec![] };
    let mut freq = None;
    for part in s.split(';') {
        let Some((k, v)) = part.split_once('=') else { continue };
        match k.trim().to_ascii_uppercase().as_str() {
            "FREQ" => {
                freq = Some(match v.trim().to_ascii_uppercase().as_str() {
                    "DAILY" => Freq::Daily,
                    "WEEKLY" => Freq::Weekly,
                    "MONTHLY" => Freq::Monthly,
                    "YEARLY" => Freq::Yearly,
                    _ => return None,
                })
            }
            "INTERVAL" => r.interval = v.trim().parse::<i64>().ok()?.max(1),
            "COUNT" => r.count = v.trim().parse().ok(),
            "UNTIL" => r.until = parse_stamp(v, None, false),
            "BYDAY" => {
                for d in v.split(',') {
                    let d = d.trim().to_ascii_uppercase();
                    if d.len() < 2 {
                        continue;
                    }
                    let (ord, name) = d.split_at(d.len() - 2);
                    let wd = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"].iter().position(|n| *n == name)? as u32;
                    let ord = if ord.is_empty() { 0 } else { ord.parse().ok()? };
                    r.by_day.push((ord, wd));
                }
            }
            "BYMONTHDAY" => r.by_month_day = v.split(',').filter_map(|x| x.trim().parse().ok()).collect(),
            "BYMONTH" => r.by_month = v.split(',').filter_map(|x| x.trim().parse().ok()).collect(),
            _ => {}
        }
    }
    r.freq = freq?;
    Some(r)
}

/// The days of month `m` of year `y` a rule picks (`dtstart_day`: the
/// event's own day of the month, used when the rule names none).
fn month_days(r: &Rule, y: i64, m: u32, dtstart_day: u32, dtstart_wd: u32, weekly_in_month: bool) -> Vec<u32> {
    let n = days_in_month(y, m);
    let first = days_from_civil(y, m, 1);
    let mut out: Vec<u32> = Vec::new();
    if !r.by_month_day.is_empty() {
        for &d in &r.by_month_day {
            let d = if d < 0 { n as i32 + d + 1 } else { d };
            if d >= 1 && d <= n as i32 {
                out.push(d as u32);
            }
        }
    } else if !r.by_day.is_empty() {
        for &(ord, wd) in &r.by_day {
            let all: Vec<u32> = (1..=n).filter(|&d| weekday(first + d as i64 - 1) == wd).collect();
            match ord {
                0 => out.extend(all),
                o if o > 0 => out.extend(all.get(o as usize - 1)),
                o => out.extend(all.len().checked_sub(o.unsigned_abs() as usize).and_then(|i| all.get(i))),
            }
        }
    } else if weekly_in_month {
        out.extend((1..=n).filter(|&d| weekday(first + d as i64 - 1) == dtstart_wd));
    } else if dtstart_day <= n {
        out.push(dtstart_day);
    }
    out.sort();
    out.dedup();
    out
}

/// The civil starts of a rule's occurrences, in order, from `start`, up
/// to `limit` (civil), honouring COUNT and UNTIL (`until`: civil).
fn expand(r: &Rule, start: i64, until: Option<i64>, limit: i64) -> Vec<i64> {
    let tod = start.rem_euclid(DAY);
    let sday = start.div_euclid(DAY);
    let (sy, sm, sd) = civil_from_days(sday);
    let swd = weekday(sday);
    let mut out = Vec::new();
    let mut produced = 0u32;
    let end = until.map_or(limit, |u| u.min(limit));
    let mut push = |t: i64, out: &mut Vec<i64>| -> bool {
        if t < start {
            return true;
        }
        if r.count.is_some_and(|c| produced >= c) || t > end {
            return false;
        }
        produced += 1;
        out.push(t);
        true
    };
    // Plenty for the windows the agenda asks for; guards bad rules.
    const MAX_PERIODS: i64 = 20_000;
    match r.freq {
        Freq::Daily => {
            for k in 0..MAX_PERIODS {
                let day = sday + k * r.interval;
                let (_, m, d) = civil_from_days(day);
                let wd = weekday(day);
                let ok = (r.by_month.is_empty() || r.by_month.contains(&m))
                    && (r.by_day.is_empty() || r.by_day.iter().any(|(_, w)| *w == wd))
                    && (r.by_month_day.is_empty() || r.by_month_day.contains(&(d as i32)));
                if ok && !push(day * DAY + tod, &mut out) {
                    break;
                }
            }
        }
        Freq::Weekly => {
            let days: Vec<u32> = if r.by_day.is_empty() {
                vec![swd]
            } else {
                let mut v: Vec<u32> = r.by_day.iter().map(|(_, w)| *w).collect();
                v.sort();
                v.dedup();
                v
            };
            let week0 = sday - swd as i64;
            'w: for k in 0..MAX_PERIODS {
                let monday = week0 + k * 7 * r.interval;
                for &wd in &days {
                    let day = monday + wd as i64;
                    let (_, m, _) = civil_from_days(day);
                    if (r.by_month.is_empty() || r.by_month.contains(&m)) && !push(day * DAY + tod, &mut out) {
                        break 'w;
                    }
                }
                if monday * DAY > end {
                    break;
                }
            }
        }
        Freq::Monthly => {
            'm: for k in 0..MAX_PERIODS {
                let idx = (sy * 12 + sm as i64 - 1) + k * r.interval;
                let (y, m) = (idx.div_euclid(12), (idx.rem_euclid(12) + 1) as u32);
                if days_from_civil(y, m, 1) * DAY > end {
                    break;
                }
                if !r.by_month.is_empty() && !r.by_month.contains(&m) {
                    continue;
                }
                for d in month_days(r, y, m, sd, swd, false) {
                    if !push(days_from_civil(y, m, d) * DAY + tod, &mut out) {
                        break 'm;
                    }
                }
            }
        }
        Freq::Yearly => {
            'y: for k in 0..MAX_PERIODS.min(500) {
                let y = sy + k * r.interval;
                if days_from_civil(y, 1, 1) * DAY > end {
                    break;
                }
                let months: Vec<u32> = if r.by_month.is_empty() { vec![sm] } else { r.by_month.clone() };
                for m in months {
                    // BYDAY with no BYMONTH means days of the year; rare, read per month.
                    for d in month_days(r, y, m, sd, swd, false) {
                        if !push(days_from_civil(y, m, d) * DAY + tod, &mut out) {
                            break 'y;
                        }
                    }
                }
            }
        }
    }
    out
}

/// A zone a file describes: its standard and daylight parts.
#[derive(Debug, Clone, Default)]
struct Zone {
    /// (civil onset, offset before, offset after, yearly rule).
    parts: Vec<(i64, i64, i64, Option<Rule>)>,
}

impl Zone {
    /// The offset (seconds east of UTC) in force at civil time `t`.
    fn offset_at(&self, t: i64) -> Option<i64> {
        let mut best: Option<(i64, i64)> = None;
        let mut earliest: Option<(i64, i64)> = None;
        for (onset, from, to, rule) in &self.parts {
            if earliest.is_none_or(|(e, _)| *onset < e) {
                earliest = Some((*onset, *from));
            }
            let last = match rule {
                Some(r) => {
                    let r = Rule { count: None, ..r.clone() };
                    expand(&r, *onset, r.until.as_ref().map(Stamp::civil), t).last().copied()
                }
                None => (*onset <= t).then_some(*onset),
            };
            if let Some(l) = last.filter(|l| *l <= t) {
                if best.is_none_or(|(b, _)| l > b) {
                    best = Some((l, *to));
                }
            }
        }
        best.map(|b| b.1).or(earliest.map(|e| e.1))
    }
}

/// One occurrence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub summary: String,
    pub location: String,
    /// UTC.
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
    /// Which calendar it came from (the caller's index).
    pub calendar: usize,
}

#[derive(Debug, Clone)]
struct Raw {
    uid: String,
    summary: String,
    location: String,
    start: Stamp,
    /// Civil length.
    length: i64,
    rule: Option<Rule>,
    exdates: Vec<Stamp>,
    recurrence_id: Option<Stamp>,
    cancelled: bool,
}

/// A parsed calendar.
#[derive(Debug, Clone, Default)]
pub struct Calendar {
    pub name: String,
    events: Vec<Raw>,
    zones: HashMap<String, Zone>,
}

/// Lines with folding undone (a line starting with a space or tab goes on
/// the one before).
fn unfold(s: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in s.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if let Some(rest) = line.strip_prefix([' ', '\t']) {
            if let Some(last) = out.last_mut() {
                last.push_str(rest);
                continue;
            }
        }
        out.push(line.to_string());
    }
    out
}

impl Calendar {
    pub fn parse(text: &str) -> Calendar {
        let mut cal = Calendar::default();
        let mut stack: Vec<String> = Vec::new();
        let mut ev: Option<Raw> = None;
        let mut ev_end: Option<Stamp> = None;
        let mut ev_dur: Option<i64> = None;
        let mut zone_id = String::new();
        let mut zone = Zone::default();
        let mut part: (Option<i64>, i64, i64, Option<Rule>) = (None, 0, 0, None);
        for line in unfold(text) {
            let Some(p) = parse_prop(&line) else { continue };
            let top = stack.last().map(String::as_str).unwrap_or("");
            match p.name.as_str() {
                "BEGIN" => {
                    let what = p.value.trim().to_ascii_uppercase();
                    match what.as_str() {
                        "VEVENT" => {
                            ev = Some(Raw {
                                uid: String::new(),
                                summary: String::new(),
                                location: String::new(),
                                start: Stamp::Date(0),
                                length: 0,
                                rule: None,
                                exdates: vec![],
                                recurrence_id: None,
                                cancelled: false,
                            });
                            ev_end = None;
                            ev_dur = None;
                        }
                        "VTIMEZONE" => {
                            zone = Zone::default();
                            zone_id.clear();
                        }
                        "STANDARD" | "DAYLIGHT" => part = (None, 0, 0, None),
                        _ => {}
                    }
                    stack.push(what);
                }
                "END" => {
                    let what = p.value.trim().to_ascii_uppercase();
                    match what.as_str() {
                        "VEVENT" => {
                            if let Some(mut e) = ev.take() {
                                let s = e.start.civil();
                                e.length = match (&ev_end, ev_dur, &e.start) {
                                    (Some(end), _, _) => (end.civil() - s).max(0),
                                    (None, Some(d), _) => d.max(0),
                                    (None, None, Stamp::Date(_)) => DAY,
                                    _ => 0,
                                };
                                cal.events.push(e);
                            }
                        }
                        "STANDARD" | "DAYLIGHT" => {
                            if let Some(onset) = part.0 {
                                zone.parts.push((onset, part.1, part.2, part.3.take()));
                            }
                        }
                        "VTIMEZONE" if !zone_id.is_empty() => {
                            cal.zones.insert(zone_id.clone(), std::mem::take(&mut zone));
                        }
                        _ => {}
                    }
                    stack.pop();
                }
                "X-WR-CALNAME" if top == "VCALENDAR" => cal.name = unescape(p.value.trim()),
                "TZID" if top == "VTIMEZONE" => zone_id = p.value.trim().to_string(),
                "DTSTART" if top == "STANDARD" || top == "DAYLIGHT" => part.0 = parse_stamp(p.value, None, false).map(|s| s.civil()),
                "TZOFFSETFROM" if top == "STANDARD" || top == "DAYLIGHT" => part.1 = parse_offset(p.value).unwrap_or(0),
                "TZOFFSETTO" if top == "STANDARD" || top == "DAYLIGHT" => part.2 = parse_offset(p.value).unwrap_or(0),
                "RRULE" if top == "STANDARD" || top == "DAYLIGHT" => part.3 = parse_rule(p.value),
                _ if top == "VEVENT" => {
                    let Some(e) = ev.as_mut() else { continue };
                    let date_only = p.param("VALUE").is_some_and(|v| v.eq_ignore_ascii_case("DATE"));
                    let tz = p.param("TZID");
                    match p.name.as_str() {
                        "UID" => e.uid = p.value.trim().to_string(),
                        "SUMMARY" => e.summary = unescape(p.value.trim()),
                        "LOCATION" => e.location = unescape(p.value.trim()),
                        "STATUS" => e.cancelled = p.value.trim().eq_ignore_ascii_case("CANCELLED"),
                        "DTSTART" => {
                            if let Some(s) = parse_stamp(p.value, tz, date_only) {
                                e.start = s;
                            }
                        }
                        "DTEND" => ev_end = parse_stamp(p.value, tz, date_only),
                        "DURATION" => ev_dur = parse_duration(p.value),
                        "RRULE" => e.rule = parse_rule(p.value),
                        "EXDATE" => e.exdates.extend(p.value.split(',').filter_map(|v| parse_stamp(v, tz, date_only))),
                        "RECURRENCE-ID" => e.recurrence_id = parse_stamp(p.value, tz, date_only),
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        cal
    }

    /// How many events (not occurrences) it has.
    pub fn len(&self) -> usize {
        self.events.len()
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    fn to_utc(&self, s: &Stamp, local_to_utc: &dyn Fn(i64) -> i64) -> i64 {
        match s {
            Stamp::Utc(t) => *t,
            Stamp::Date(t) => local_to_utc(*t),
            Stamp::Zoned(t, Some(z)) => match self.zones.get(z).and_then(|zone| zone.offset_at(*t)) {
                Some(off) => t - off,
                None => local_to_utc(*t),
            },
            Stamp::Zoned(t, None) => local_to_utc(*t),
        }
    }

    /// Every occurrence overlapping `from..to` (UTC), soonest first.
    pub fn occurrences(&self, from: i64, to: i64, calendar: usize, local_to_utc: &dyn Fn(i64) -> i64) -> Vec<Event> {
        let mut out = Vec::new();
        // Moved or cancelled occurrences: (uid, original start in UTC).
        let mut moved: HashSet<(&str, i64)> = HashSet::new();
        for e in self.events.iter().filter(|e| e.recurrence_id.is_some()) {
            if let Some(r) = &e.recurrence_id {
                moved.insert((e.uid.as_str(), self.to_utc(r, local_to_utc)));
            }
        }
        // A day either side, for zone differences.
        let slack = 2 * DAY;
        for e in &self.events {
            let starts: Vec<i64> = match (&e.rule, &e.recurrence_id) {
                (Some(r), None) => {
                    let until = r.until.as_ref().map(|u| match (u, &e.start) {
                        // An UNTIL in UTC bounds a zoned series: in civil terms, near enough.
                        (Stamp::Utc(t), Stamp::Zoned(..) | Stamp::Date(_)) => *t + slack,
                        (u, _) => u.civil(),
                    });
                    let limit = to + slack;
                    expand(r, e.start.civil(), until, limit)
                }
                _ => vec![e.start.civil()],
            };
            let skipped: HashSet<i64> = e.exdates.iter().map(|x| self.to_utc(x, local_to_utc)).collect();
            for civil in starts {
                let stamp = e.start.with_civil(civil);
                let start = self.to_utc(&stamp, local_to_utc);
                let end = self.to_utc(&e.start.with_civil(civil + e.length), local_to_utc);
                if e.cancelled || skipped.contains(&start) {
                    continue;
                }
                if e.recurrence_id.is_none() && e.rule.is_some() && moved.contains(&(e.uid.as_str(), start)) {
                    continue;
                }
                if end.max(start + 1) > from && start < to {
                    out.push(Event {
                        summary: if e.summary.is_empty() { "(No title)".into() } else { e.summary.clone() },
                        location: e.location.clone(),
                        start,
                        end,
                        all_day: matches!(e.start, Stamp::Date(_)),
                        calendar,
                    });
                }
            }
        }
        sort_events(&mut out);
        out
    }
}

/// All-day events first on their day, then by start, then by title.
pub fn sort_events(v: &mut [Event]) {
    v.sort_by(|a, b| a.start.cmp(&b.start).then(b.all_day.cmp(&a.all_day)).then_with(|| a.summary.cmp(&b.summary)));
}

/// Events by local day (`utc_to_local` gives civil seconds): each day
/// number with its events, days in order. A day an event spans shows it on
/// each day, from `from_day` on.
pub fn by_day(events: &[Event], from_day: i64, days: i64, utc_to_local: &dyn Fn(i64) -> i64) -> Vec<(i64, Vec<Event>)> {
    let mut out: Vec<(i64, Vec<Event>)> = Vec::new();
    for d in from_day..from_day + days {
        let mut list: Vec<Event> = events
            .iter()
            .filter(|e| {
                let s = utc_to_local(e.start).div_euclid(DAY);
                // An end at midnight belongs to the day before.
                let end = (utc_to_local(e.end.max(e.start + 1)) - 1).div_euclid(DAY);
                s <= d && d <= end
            })
            .cloned()
            .collect();
        if !list.is_empty() {
            sort_events(&mut list);
            out.push((d, list));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const UTC: &dyn Fn(i64) -> i64 = &|t| t;

    fn at(y: i64, m: u32, d: u32, h: i64, min: i64) -> i64 {
        days_from_civil(y, m, d) * DAY + h * 3600 + min * 60
    }

    #[test]
    fn civil_dates() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(civil_from_days(days_from_civil(2026, 12, 26)), (2026, 12, 26));
        assert_eq!(civil_from_days(days_from_civil(2024, 2, 29)), (2024, 2, 29));
        assert_eq!(weekday(days_from_civil(2026, 12, 26)), 5); // A Saturday.
        assert_eq!(days_in_month(2024, 2), 29);
        assert_eq!(days_in_month(2025, 2), 28);
        assert_eq!(parse_duration("PT1H30M"), Some(5400));
        assert_eq!(parse_duration("-P1D"), Some(-DAY));
        assert_eq!(parse_offset("-0530"), Some(-19_800));
    }

    #[test]
    fn simple_events() {
        let s = "BEGIN:VCALENDAR\r\nX-WR-CALNAME:Work\r\nBEGIN:VEVENT\r\nUID:1\r\nSUMMARY:Stand-up\\, daily\r\nDTSTART:20261228T090000Z\r\nDTEND:20261228T091500Z\r\nLOCATION:Room \r\n 4\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:2\r\nSUMMARY:Holiday\r\nDTSTART;VALUE=DATE:20261231\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        let c = Calendar::parse(s);
        assert_eq!(c.name, "Work");
        assert_eq!(c.len(), 2);
        let ev = c.occurrences(at(2026, 12, 26, 0, 0), at(2027, 1, 2, 0, 0), 3, UTC);
        assert_eq!(ev.len(), 2);
        assert_eq!(ev[0].summary, "Stand-up, daily");
        assert_eq!(ev[0].location, "Room 4");
        assert_eq!(ev[0].end - ev[0].start, 900);
        assert_eq!(ev[0].calendar, 3);
        assert!(ev[1].all_day && ev[1].end - ev[1].start == DAY);
        // Outside the window: nothing.
        assert!(c.occurrences(at(2027, 2, 1, 0, 0), at(2027, 3, 1, 0, 0), 0, UTC).is_empty());
    }

    #[test]
    fn weekly_with_exceptions() {
        let s = "BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:w\nSUMMARY:Gym\nDTSTART:20261201T180000Z\nDURATION:PT1H\nRRULE:FREQ=WEEKLY;BYDAY=TU,TH;COUNT=6\nEXDATE:20261203T180000Z\nEND:VEVENT\nBEGIN:VEVENT\nUID:w\nRECURRENCE-ID:20261208T180000Z\nSUMMARY:Gym (late)\nDTSTART:20261208T200000Z\nDURATION:PT1H\nEND:VEVENT\nEND:VCALENDAR\n";
        let c = Calendar::parse(s);
        let ev = c.occurrences(at(2026, 11, 1, 0, 0), at(2027, 1, 31, 0, 0), 0, UTC);
        let starts: Vec<_> = ev.iter().map(|e| (civil_from_days(e.start / DAY).2, (e.start % DAY) / 3600, e.summary.as_str())).collect();
        // Tue 1, (Thu 3 skipped), Tue 8 moved to 20:00, Thu 10, Tue 15, Thu 17; COUNT counts the skipped one.
        assert_eq!(starts, vec![(1, 18, "Gym"), (8, 20, "Gym (late)"), (10, 18, "Gym"), (15, 18, "Gym"), (17, 18, "Gym")]);
    }

    #[test]
    fn monthly_and_yearly() {
        let s = "BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:m\nSUMMARY:Review\nDTSTART:20260130T100000Z\nRRULE:FREQ=MONTHLY;BYDAY=-1FR\nEND:VEVENT\nBEGIN:VEVENT\nUID:b\nSUMMARY:Birthday\nDTSTART;VALUE=DATE:19900105\nRRULE:FREQ=YEARLY\nEND:VEVENT\nBEGIN:VEVENT\nUID:p\nSUMMARY:Pay\nDTSTART:20260131T080000Z\nRRULE:FREQ=MONTHLY;BYMONTHDAY=-1;UNTIL=20260430T235959Z\nEND:VEVENT\nEND:VCALENDAR\n";
        let c = Calendar::parse(s);
        let ev = c.occurrences(at(2026, 12, 1, 0, 0), at(2027, 1, 31, 0, 0), 0, UTC);
        let names: Vec<_> = ev.iter().map(|e| (e.summary.as_str(), civil_from_days(e.start.div_euclid(DAY)))).collect();
        assert_eq!(names, vec![("Review", (2026, 12, 25)), ("Birthday", (2027, 1, 5)), ("Review", (2027, 1, 29))]);
        let pay = c.occurrences(at(2026, 1, 1, 0, 0), at(2026, 12, 31, 0, 0), 0, UTC);
        let pays: Vec<_> = pay.iter().filter(|e| e.summary == "Pay").map(|e| civil_from_days(e.start / DAY)).collect();
        assert_eq!(pays, vec![(2026, 1, 31), (2026, 2, 28), (2026, 3, 31), (2026, 4, 30)]);
    }

    #[test]
    fn zones_from_the_file() {
        // New York: EST -5, EDT -4 from the second Sunday of March.
        let s = "BEGIN:VCALENDAR\nBEGIN:VTIMEZONE\nTZID:America/New_York\nBEGIN:DAYLIGHT\nTZOFFSETFROM:-0500\nTZOFFSETTO:-0400\nDTSTART:19700308T020000\nRRULE:FREQ=YEARLY;BYMONTH=3;BYDAY=2SU\nEND:DAYLIGHT\nBEGIN:STANDARD\nTZOFFSETFROM:-0400\nTZOFFSETTO:-0500\nDTSTART:19701101T020000\nRRULE:FREQ=YEARLY;BYMONTH=11;BYDAY=1SU\nEND:STANDARD\nEND:VTIMEZONE\nBEGIN:VEVENT\nUID:z\nSUMMARY:Call\nDTSTART;TZID=America/New_York:20260302T090000\nDTEND;TZID=America/New_York:20260302T100000\nRRULE:FREQ=WEEKLY;COUNT=2\nEND:VEVENT\nBEGIN:VEVENT\nUID:f\nSUMMARY:Floating\nDTSTART:20260302T090000\nEND:VEVENT\nEND:VCALENDAR\n";
        let c = Calendar::parse(s);
        // The computer's zone is UTC+1 for floating times.
        let local = |t: i64| t - 3600;
        let ev = c.occurrences(at(2026, 3, 1, 0, 0), at(2026, 3, 31, 0, 0), 0, &local);
        let call: Vec<_> = ev.iter().filter(|e| e.summary == "Call").map(|e| (e.start % DAY) / 3600).collect();
        // 9:00 EST is 14:00 UTC; a week later, after the change, 13:00 UTC.
        assert_eq!(call, vec![14, 13]);
        let f = ev.iter().find(|e| e.summary == "Floating").unwrap();
        assert_eq!((f.start % DAY) / 3600, 8);
    }

    #[test]
    fn grouped_by_day() {
        let e =
            |s: &str, start: i64, end: i64, all_day| Event { summary: s.into(), location: String::new(), start, end, all_day, calendar: 0 };
        let d0 = days_from_civil(2026, 12, 26);
        let events = vec![
            e("Late", at(2026, 12, 26, 22, 0), at(2026, 12, 26, 23, 0), false),
            e("Trip", d0 * DAY, (d0 + 2) * DAY, true),
            e("Early", at(2026, 12, 27, 7, 0), at(2026, 12, 27, 8, 0), false),
            e("Gone", at(2026, 12, 20, 7, 0), at(2026, 12, 20, 8, 0), false),
        ];
        let days = by_day(&events, d0, 7, UTC);
        assert_eq!(days.len(), 2);
        assert_eq!(days[0].1.iter().map(|e| e.summary.as_str()).collect::<Vec<_>>(), vec!["Trip", "Late"]);
        assert_eq!(days[1].1.iter().map(|e| e.summary.as_str()).collect::<Vec<_>>(), vec!["Trip", "Early"]);
        // Shifted two hours east, "Late" falls on the next day.
        let east = by_day(&events, d0, 7, &|t| t + 7200);
        assert!(east[1].1.iter().any(|e| e.summary == "Late"));
    }

    #[test]
    fn tolerates_junk() {
        let c = Calendar::parse("garbage\nBEGIN:VEVENT\nDTSTART:nope\nRRULE:FREQ=SOMETIMES\nEND:VEVENT\n");
        assert_eq!(c.len(), 1);
        let _ = c.occurrences(0, DAY * 30_000, 0, UTC);
        assert!(Calendar::parse("").is_empty());
    }
}
