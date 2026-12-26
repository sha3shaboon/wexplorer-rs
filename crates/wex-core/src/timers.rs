//! Timers, the stopwatch and alarms: their state, kept in
//! `%APPDATA%\wexplorer\timers.json`, and the words that make them
//! ("timer 10m", "alarm 7:30 weekdays wake up").
//!
//! Times are Unix milliseconds, passed in. Alarms go by local wall-clock
//! time: the app says what local minute it is.

use serde::{Deserialize, Serialize};

/// A countdown.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Timer {
    pub id: u32,
    pub label: String,
    /// The length it was set to, in seconds.
    pub total: u32,
    /// When it ends, while running.
    pub ends: Option<i64>,
    /// Milliseconds left, while paused.
    pub left: i64,
}

impl Timer {
    pub fn running(&self) -> bool {
        self.ends.is_some()
    }

    pub fn left_ms(&self, now: i64) -> i64 {
        match self.ends {
            Some(e) => (e - now).max(0),
            None => self.left.max(0),
        }
    }

    /// 0 when set, 1 when done.
    pub fn progress(&self, now: i64) -> f32 {
        let total = self.total.max(1) as f32 * 1000.0;
        (1.0 - self.left_ms(now) as f32 / total).clamp(0.0, 1.0)
    }

    pub fn done(&self, now: i64) -> bool {
        self.ends.is_some_and(|e| e <= now)
    }

    pub fn pause(&mut self, now: i64) {
        if let Some(e) = self.ends.take() {
            self.left = (e - now).max(0);
        }
    }

    pub fn resume(&mut self, now: i64) {
        if self.ends.is_none() && self.left > 0 {
            self.ends = Some(now + self.left);
        }
    }

    /// A minute more (or `secs`), running or paused.
    pub fn add(&mut self, secs: u32, now: i64) {
        let ms = secs as i64 * 1000;
        match &mut self.ends {
            Some(e) => *e = (*e).max(now) + ms,
            None => self.left += ms,
        }
        self.total += secs;
    }
}

/// The stopwatch.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Stopwatch {
    /// When it was last started, while running.
    pub started: Option<i64>,
    /// Time counted before that.
    pub counted: i64,
    /// Elapsed time at each lap.
    pub laps: Vec<i64>,
}

impl Stopwatch {
    pub fn running(&self) -> bool {
        self.started.is_some()
    }

    /// Started at some point and not reset.
    pub fn active(&self) -> bool {
        self.running() || self.counted > 0
    }

    pub fn elapsed(&self, now: i64) -> i64 {
        self.counted + self.started.map(|s| (now - s).max(0)).unwrap_or(0)
    }

    pub fn toggle(&mut self, now: i64) {
        match self.started.take() {
            Some(s) => self.counted += (now - s).max(0),
            None => self.started = Some(now),
        }
    }

    pub fn lap(&mut self, now: i64) {
        if self.running() {
            self.laps.push(self.elapsed(now));
        }
    }

    pub fn reset(&mut self) {
        *self = Stopwatch::default();
    }
}

/// Days of the week as bits, Monday first.
pub const MON: u8 = 1;
pub const WEEKDAYS: u8 = 0b0001_1111;
pub const WEEKEND: u8 = 0b0110_0000;
pub const EVERY_DAY: u8 = 0b0111_1111;

/// An alarm at a local time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Alarm {
    pub id: u32,
    pub hour: u8,
    pub minute: u8,
    /// The days it rings (Monday is bit 0); 0 rings once.
    pub days: u8,
    pub label: String,
    pub enabled: bool,
    /// Snoozed: rings again at this time.
    #[serde(default)]
    pub snoozed: Option<i64>,
}

impl Alarm {
    /// Rings at this local minute? `weekday` 0 is Monday.
    pub fn due(&self, weekday: u8, hour: u8, minute: u8) -> bool {
        self.enabled && self.hour == hour && self.minute == minute && (self.days == 0 || self.days & (1 << (weekday % 7)) != 0)
    }

    /// "7:30" (24-hour) or "7:30 AM".
    pub fn time_text(&self, h12: bool) -> String {
        if h12 {
            let h = match self.hour % 12 {
                0 => 12,
                h => h,
            };
            format!("{h}:{:02} {}", self.minute, if self.hour < 12 { "AM" } else { "PM" })
        } else {
            format!("{}:{:02}", self.hour, self.minute)
        }
    }

    /// "Once", "Weekdays", "Every day", "Mon, Wed".
    pub fn days_text(&self) -> String {
        match self.days {
            0 => "Once".into(),
            EVERY_DAY => "Every day".into(),
            WEEKDAYS => "Weekdays".into(),
            WEEKEND => "Weekends".into(),
            d => {
                const NAMES: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
                (0..7).filter(|i| d & (1 << i) != 0).map(|i| NAMES[i]).collect::<Vec<_>>().join(", ")
            }
        }
    }
}

/// Everything, as kept on disk.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Clocks {
    pub timers: Vec<Timer>,
    pub stopwatch: Stopwatch,
    pub alarms: Vec<Alarm>,
    next_id: u32,
}

impl Clocks {
    pub fn from_json(s: &str) -> Clocks {
        serde_json::from_str(s).unwrap_or_default()
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    fn id(&mut self) -> u32 {
        let used = self.timers.iter().map(|t| t.id).chain(self.alarms.iter().map(|a| a.id)).max().unwrap_or(0);
        self.next_id = self.next_id.max(used) + 1;
        self.next_id
    }

    /// Start a timer of `secs`.
    pub fn add_timer(&mut self, secs: u32, label: &str, now: i64) -> u32 {
        let id = self.id();
        let secs = secs.max(1);
        self.timers.push(Timer { id, label: label.into(), total: secs, ends: Some(now + secs as i64 * 1000), left: secs as i64 * 1000 });
        id
    }

    pub fn timer_mut(&mut self, id: u32) -> Option<&mut Timer> {
        self.timers.iter_mut().find(|t| t.id == id)
    }

    pub fn remove_timer(&mut self, id: u32) -> Option<Timer> {
        let i = self.timers.iter().position(|t| t.id == id)?;
        Some(self.timers.remove(i))
    }

    /// Timers that have run out: they are taken away and returned.
    pub fn take_done(&mut self, now: i64) -> Vec<Timer> {
        let (done, left): (Vec<Timer>, Vec<Timer>) = std::mem::take(&mut self.timers).into_iter().partition(|t| t.done(now));
        self.timers = left;
        done
    }

    /// The timer to show: the running one ending soonest, else a paused one.
    pub fn leading_timer(&self, now: i64) -> Option<&Timer> {
        self.timers.iter().min_by_key(|t| (!t.running(), t.left_ms(now)))
    }

    /// The soonest a running timer ends.
    pub fn next_end(&self) -> Option<i64> {
        self.timers.iter().filter_map(|t| t.ends).chain(self.alarms.iter().filter_map(|a| a.snoozed)).min()
    }

    pub fn add_alarm(&mut self, hour: u8, minute: u8, days: u8, label: &str) -> u32 {
        let id = self.id();
        self.alarms.push(Alarm { id, hour: hour % 24, minute: minute % 60, days, label: label.into(), enabled: true, snoozed: None });
        self.alarms.sort_by_key(|a| (a.hour, a.minute));
        id
    }

    pub fn alarm_mut(&mut self, id: u32) -> Option<&mut Alarm> {
        self.alarms.iter_mut().find(|a| a.id == id)
    }

    pub fn remove_alarm(&mut self, id: u32) -> Option<Alarm> {
        let i = self.alarms.iter().position(|a| a.id == id)?;
        Some(self.alarms.remove(i))
    }

    /// Alarms ringing at this local minute or out of snooze; an alarm that
    /// rings once turns itself off.
    pub fn ring(&mut self, weekday: u8, hour: u8, minute: u8, now: i64) -> Vec<Alarm> {
        let mut out = Vec::new();
        for a in &mut self.alarms {
            let snoozed = a.snoozed.is_some_and(|s| s <= now);
            if snoozed || (a.snoozed.is_none() && a.due(weekday, hour, minute)) {
                a.snoozed = None;
                if a.days == 0 && !snoozed {
                    a.enabled = false;
                }
                out.push(a.clone());
            }
        }
        out
    }

    /// Ring again in `minutes`.
    pub fn snooze(&mut self, id: u32, minutes: u32, now: i64) {
        if let Some(a) = self.alarm_mut(id) {
            a.snoozed = Some(now + minutes as i64 * 60_000);
        }
    }
}

/// "4:59", "1:02:03", or with tenths "0:04.2".
pub fn clock(ms: i64, tenths: bool) -> String {
    let ms = ms.max(0);
    let s = ms / 1000;
    let (h, m, s) = (s / 3600, (s / 60) % 60, s % 60);
    let base = if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") };
    if tenths {
        format!("{base}.{}", (ms % 1000) / 100)
    } else {
        base
    }
}

/// A length of time: "10m", "1h30m", "90s", "1:30" (minutes:seconds),
/// "2 hours", "5" (minutes). In seconds.
pub fn parse_duration(s: &str) -> Option<u32> {
    let s = s.trim().to_lowercase();
    if s.is_empty() {
        return None;
    }
    if let Some((m, sec)) = s.split_once(':') {
        let m: u32 = m.trim().parse().ok()?;
        let sec: u32 = sec.trim().parse().ok()?;
        return (sec < 60 && m * 60 + sec > 0).then_some(m * 60 + sec);
    }
    if let Ok(m) = s.parse::<f32>() {
        return (m > 0.0 && m <= 24.0 * 60.0).then(|| (m * 60.0).round() as u32);
    }
    let mut total = 0f32;
    let mut num = String::new();
    let mut any = false;
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c.is_ascii_digit() || c == '.' {
            num.push(c);
            continue;
        }
        if c.is_whitespace() {
            continue;
        }
        let mut unit = String::from(c);
        while let Some(&n) = chars.peek() {
            if n.is_alphabetic() {
                unit.push(n);
                chars.next();
            } else {
                break;
            }
        }
        let n: f32 = num.parse().ok()?;
        num.clear();
        let mult = match unit.as_str() {
            "h" | "hr" | "hrs" | "hour" | "hours" => 3600.0,
            "m" | "min" | "mins" | "minute" | "minutes" => 60.0,
            "s" | "sec" | "secs" | "second" | "seconds" => 1.0,
            _ => return None,
        };
        total += n * mult;
        any = true;
    }
    if !num.is_empty() {
        return None;
    }
    (any && (1.0..=24.0 * 3600.0).contains(&total)).then(|| total.round() as u32)
}

/// What makes an alarm: "7:30", "6:45pm", "7 am", "07:30 weekdays wake
/// up", "8:00 sat sun". The time, the days (none: once) and a label.
pub fn parse_alarm(s: &str) -> Option<(u8, u8, u8, String)> {
    let mut words = s.split_whitespace().peekable();
    let first = words.next()?.to_lowercase();
    let (mut text, mut ampm) = (first.clone(), None);
    for suffix in ["am", "pm"] {
        if let Some(t) = first.strip_suffix(suffix) {
            text = t.to_owned();
            ampm = Some(suffix);
        }
    }
    if ampm.is_none() {
        if let Some(w) = words.peek().map(|w| w.to_lowercase()) {
            if w == "am" || w == "pm" {
                ampm = Some(if w == "am" { "am" } else { "pm" });
                words.next();
            }
        }
    }
    let (h, m) = match text.split_once(':') {
        Some((h, m)) => (h.parse::<u8>().ok()?, m.parse::<u8>().ok()?),
        None => (text.parse::<u8>().ok()?, 0),
    };
    let h = match ampm {
        Some(p) if (1..=12).contains(&h) => (h % 12) + if p == "pm" { 12 } else { 0 },
        Some(_) => return None,
        None => h,
    };
    if h > 23 || m > 59 {
        return None;
    }
    let mut days = 0u8;
    let mut label = Vec::new();
    for w in words {
        let l = w.to_lowercase();
        let bits = match l.trim_end_matches(',') {
            "weekdays" => WEEKDAYS,
            "weekends" | "weekend" => WEEKEND,
            "daily" | "everyday" => EVERY_DAY,
            "mon" | "monday" => MON,
            "tue" | "tuesday" => MON << 1,
            "wed" | "wednesday" => MON << 2,
            "thu" | "thursday" => MON << 3,
            "fri" | "friday" => MON << 4,
            "sat" | "saturday" => MON << 5,
            "sun" | "sunday" => MON << 6,
            _ => 0,
        };
        if bits != 0 && label.is_empty() {
            days |= bits;
        } else {
            label.push(w);
        }
    }
    Some((h, m, days, label.join(" ")))
}

/// Alarms written as text, separated by semicolons (the config's form):
/// "6:45 weekdays Work; 9:00 weekends". Entries that don't read are skipped.
pub fn parse_alarms(s: &str) -> Vec<(u8, u8, u8, String)> {
    s.split(';').filter_map(parse_alarm).collect()
}

/// One alarm as text that [`parse_alarm`] reads back.
pub fn alarm_text(hour: u8, minute: u8, days: u8, label: &str) -> String {
    const NAMES: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];
    let days = match days {
        0 => String::new(),
        EVERY_DAY => " daily".into(),
        WEEKDAYS => " weekdays".into(),
        WEEKEND => " weekends".into(),
        d => (0..7).filter(|i| d & (1 << i) != 0).map(|i| format!(" {}", NAMES[i])).collect(),
    };
    let label = if label.is_empty() { String::new() } else { format!(" {label}") };
    format!("{hour}:{minute:02}{days}{label}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timers_run_pause_and_end() {
        let mut c = Clocks::default();
        let id = c.add_timer(60, "Tea", 1_000);
        assert_eq!(c.leading_timer(1_000).map(|t| t.left_ms(1_000)), Some(60_000));
        let t = c.timer_mut(id).unwrap();
        t.pause(31_000);
        assert_eq!(t.left_ms(500_000), 30_000);
        t.resume(100_000);
        assert_eq!(t.left_ms(100_000), 30_000);
        t.add(60, 100_000);
        assert_eq!(t.left_ms(100_000), 90_000);
        assert!((t.progress(100_000) - 0.25).abs() < 0.01);
        assert!(c.take_done(150_000).is_empty());
        let done = c.take_done(190_000);
        assert_eq!(done.len(), 1);
        assert!(c.timers.is_empty());
    }

    #[test]
    fn stopwatch() {
        let mut s = Stopwatch::default();
        s.toggle(1_000);
        s.lap(3_000);
        s.toggle(5_000);
        assert_eq!(s.elapsed(9_000), 4_000);
        s.toggle(10_000);
        assert_eq!(s.elapsed(11_000), 5_000);
        assert_eq!(s.laps, vec![2_000]);
        s.reset();
        assert!(!s.active());
    }

    #[test]
    fn alarms_ring() {
        let mut c = Clocks::default();
        let once = c.add_alarm(7, 30, 0, "");
        let work = c.add_alarm(6, 45, WEEKDAYS, "Work");
        // Saturday 6:45: only a weekday alarm, so nothing.
        assert!(c.ring(5, 6, 45, 0).is_empty());
        assert_eq!(c.ring(0, 6, 45, 0).iter().map(|a| a.id).collect::<Vec<_>>(), vec![work]);
        assert_eq!(c.ring(2, 7, 30, 0).len(), 1);
        assert!(!c.alarm_mut(once).unwrap().enabled, "once turns off");
        c.snooze(work, 5, 1_000);
        assert!(c.ring(1, 6, 46, 200_000).is_empty());
        assert_eq!(c.ring(1, 6, 50, 301_000).len(), 1);
        assert_eq!(c.next_end(), None);
        let a = c.alarm_mut(work).unwrap();
        assert_eq!((a.time_text(true), a.days_text()), ("6:45 AM".to_string(), "Weekdays".to_string()));
    }

    #[test]
    fn keeps() {
        let mut c = Clocks::default();
        c.add_timer(10, "x", 0);
        c.add_alarm(9, 0, MON | (MON << 2), "Gym");
        let back = Clocks::from_json(&c.to_json());
        assert_eq!(back, c);
        assert_eq!(back.alarms[0].days_text(), "Mon, Wed");
        let mut b = back;
        let id = b.add_timer(5, "", 0);
        assert!(c.timers.iter().all(|t| t.id != id) && c.alarms.iter().all(|a| a.id != id));
    }

    #[test]
    fn durations() {
        assert_eq!(parse_duration("10m"), Some(600));
        assert_eq!(parse_duration("1h30m"), Some(5400));
        assert_eq!(parse_duration("1h 30 min"), Some(5400));
        assert_eq!(parse_duration("90s"), Some(90));
        assert_eq!(parse_duration("1:30"), Some(90));
        assert_eq!(parse_duration("5"), Some(300));
        assert_eq!(parse_duration("2 hours"), Some(7200));
        assert_eq!(parse_duration("1.5m"), Some(90));
        assert_eq!(parse_duration("abc"), None);
        assert_eq!(parse_duration("10x"), None);
        assert_eq!(parse_duration("0"), None);
        assert_eq!(parse_duration("10m5"), None);
    }

    #[test]
    fn alarm_words() {
        assert_eq!(parse_alarm("7:30"), Some((7, 30, 0, String::new())));
        assert_eq!(parse_alarm("6:45pm"), Some((18, 45, 0, String::new())));
        assert_eq!(parse_alarm("12 am"), Some((0, 0, 0, String::new())));
        assert_eq!(parse_alarm("07:30 weekdays wake up"), Some((7, 30, WEEKDAYS, "wake up".into())));
        assert_eq!(parse_alarm("8:00 sat sun"), Some((8, 0, WEEKEND, String::new())));
        assert_eq!(parse_alarm("25:00"), None);
        assert_eq!(parse_alarm("13pm"), None);
        assert_eq!(parse_alarm("soon"), None);
    }

    #[test]
    fn alarm_lists() {
        let l = parse_alarms("6:45 weekdays Work; nonsense; 9:00 sat sun");
        assert_eq!(l.len(), 2);
        for (h, m, d, label) in
            [(6, 45, WEEKDAYS, "Work"), (9, 0, WEEKEND, ""), (7, 5, MON | (MON << 3), "Gym"), (23, 0, 0, ""), (8, 0, EVERY_DAY, "x")]
        {
            assert_eq!(parse_alarm(&alarm_text(h, m, d, label)), Some((h, m, d, label.to_string())));
        }
    }

    #[test]
    fn clocks() {
        assert_eq!(clock(299_000, false), "4:59");
        assert_eq!(clock(3_723_000, false), "1:02:03");
        assert_eq!(clock(4_250, true), "0:04.2");
    }
}
