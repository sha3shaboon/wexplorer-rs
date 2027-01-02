//! The sun over a place on a day, and the prayer times that follow from
//! it (M35: the island's Day and Prayer pages). Worked out here from the
//! date, the coordinates and the time zone, with no network: the sun's
//! position comes from the low-precision formulas of the Astronomical
//! Almanac (good to about a minute of time this century), and each
//! prayer is the moment the sun reaches a given angle.
//!
//! Times are local hours as `f64` (13.5 is 13:30); a time that doesn't
//! happen that day (the sun never sinks far enough in a northern summer)
//! is `None` until a high-latitude rule fills it in.

use serde::{Deserialize, Serialize};

use crate::i18n::tr;

/// How Fajr and Isha are found: the sun's angle below the horizon, or a
/// fixed time after sunset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Method {
    /// Muslim World League: 18°, 17°.
    #[default]
    Mwl,
    /// Islamic Society of North America: 15°, 15°.
    Isna,
    /// Egyptian General Authority of Survey: 19.5°, 17.5°.
    Egypt,
    /// Umm al-Qura, Makkah: 18.5°, Isha 90 minutes after sunset.
    Makkah,
    /// University of Islamic Sciences, Karachi: 18°, 18°.
    Karachi,
    /// Institute of Geophysics, University of Tehran: 17.7°, 14°, Maghrib at 4.5°.
    Tehran,
    /// Shia Ithna Ashari (Leva Institute, Qum): 16°, 14°, Maghrib at 4°.
    Jafari,
    /// Gulf region: 19.5°, Isha 90 minutes after sunset.
    Gulf,
    /// Kuwait: 18°, 17.5°.
    Kuwait,
    /// Qatar: 18°, Isha 90 minutes after sunset.
    Qatar,
    /// Majlis Ugama Islam Singapura: 20°, 18°.
    Singapore,
    /// Diyanet, Turkey: 18°, 17°.
    Turkey,
    /// Union des Organisations Islamiques de France: 12°, 12°.
    France,
    /// Spiritual Administration of Muslims of Russia: 16°, 15°.
    Russia,
}

/// Isha's rule: an angle, or minutes after Maghrib.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Isha {
    Angle(f64),
    Minutes(f64),
}

impl Method {
    pub const ALL: [Method; 14] = [
        Method::Mwl,
        Method::Isna,
        Method::Egypt,
        Method::Makkah,
        Method::Karachi,
        Method::Tehran,
        Method::Jafari,
        Method::Gulf,
        Method::Kuwait,
        Method::Qatar,
        Method::Singapore,
        Method::Turkey,
        Method::France,
        Method::Russia,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Method::Mwl => "mwl",
            Method::Isna => "isna",
            Method::Egypt => "egypt",
            Method::Makkah => "makkah",
            Method::Karachi => "karachi",
            Method::Tehran => "tehran",
            Method::Jafari => "jafari",
            Method::Gulf => "gulf",
            Method::Kuwait => "kuwait",
            Method::Qatar => "qatar",
            Method::Singapore => "singapore",
            Method::Turkey => "turkey",
            Method::France => "france",
            Method::Russia => "russia",
        }
    }

    /// Short, for the page's corner.
    pub fn name(self) -> &'static str {
        match self {
            Method::Mwl => tr("Muslim World League"),
            Method::Isna => tr("ISNA"),
            Method::Egypt => tr("Egyptian method"),
            Method::Makkah => tr("Umm al-Qura"),
            Method::Karachi => tr("Karachi"),
            Method::Tehran => tr("Tehran"),
            Method::Jafari => tr("Jafari"),
            Method::Gulf => tr("Gulf region"),
            Method::Kuwait => tr("Kuwait"),
            Method::Qatar => tr("Qatar"),
            Method::Singapore => tr("Singapore"),
            Method::Turkey => tr("Diyanet"),
            Method::France => tr("UOIF France"),
            Method::Russia => tr("Russia"),
        }
    }

    /// Fajr's angle below the horizon.
    pub fn fajr(self) -> f64 {
        match self {
            Method::Mwl | Method::Karachi | Method::Kuwait | Method::Qatar | Method::Turkey => 18.0,
            Method::Isna => 15.0,
            Method::Egypt | Method::Gulf => 19.5,
            Method::Makkah => 18.5,
            Method::Tehran => 17.7,
            Method::Jafari | Method::Russia => 16.0,
            Method::Singapore => 20.0,
            Method::France => 12.0,
        }
    }

    pub fn isha(self) -> Isha {
        match self {
            Method::Mwl | Method::Turkey => Isha::Angle(17.0),
            Method::Isna => Isha::Angle(15.0),
            Method::Egypt | Method::Kuwait => Isha::Angle(17.5),
            Method::Makkah | Method::Gulf | Method::Qatar => Isha::Minutes(90.0),
            Method::Karachi | Method::Singapore => Isha::Angle(18.0),
            Method::Tehran | Method::Jafari => Isha::Angle(14.0),
            Method::France => Isha::Angle(12.0),
            Method::Russia => Isha::Angle(15.0),
        }
    }

    /// Maghrib's angle below the horizon, for the methods that wait past sunset.
    pub fn maghrib(self) -> Option<f64> {
        match self {
            Method::Tehran => Some(4.5),
            Method::Jafari => Some(4.0),
            _ => None,
        }
    }
}

/// When Asr begins: an object's shadow its own length past noon's shadow
/// (most schools), or twice it (Hanafi).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Asr {
    #[default]
    Standard,
    Hanafi,
}

impl Asr {
    fn factor(self) -> f64 {
        match self {
            Asr::Standard => 1.0,
            Asr::Hanafi => 2.0,
        }
    }
}

/// Where the sun never sinks far enough (high latitudes in summer), Fajr
/// and Isha are set from the night's length instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HighLat {
    /// A part of the night in proportion to the angle (angle / 60).
    #[default]
    Angle,
    /// Half the night.
    Middle,
    /// A seventh of the night.
    Seventh,
    /// Leave them out.
    None,
}

/// The five prayers and sunrise, in the day's order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Prayer {
    Fajr,
    Sunrise,
    Dhuhr,
    Asr,
    Maghrib,
    Isha,
}

impl Prayer {
    pub const ALL: [Prayer; 6] = [Prayer::Fajr, Prayer::Sunrise, Prayer::Dhuhr, Prayer::Asr, Prayer::Maghrib, Prayer::Isha];

    pub fn name(self) -> &'static str {
        match self {
            Prayer::Fajr => tr("Fajr"),
            Prayer::Sunrise => tr("Sunrise"),
            Prayer::Dhuhr => tr("Dhuhr"),
            Prayer::Asr => tr("Asr"),
            Prayer::Maghrib => tr("Maghrib"),
            Prayer::Isha => tr("Isha"),
        }
    }

    /// Sunrise is shown but is not a prayer (no banner, no call).
    pub fn is_prayer(self) -> bool {
        self != Prayer::Sunrise
    }

    fn index(self) -> usize {
        Prayer::ALL.iter().position(|p| *p == self).unwrap_or(0)
    }
}

/// How to work the times out.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rules {
    pub method: Method,
    pub asr: Asr,
    pub high_lat: HighLat,
    /// Minutes added to each (Fajr, Sunrise, Dhuhr, Asr, Maghrib, Isha).
    pub adjust: [f64; 6],
}

impl Default for Rules {
    fn default() -> Self {
        Rules { method: Method::Mwl, asr: Asr::Standard, high_lat: HighLat::Angle, adjust: [0.0; 6] }
    }
}

/// Minute adjustments from text such as "2 0 0 0 1 -1" or "fajr +2, isha -1".
pub fn parse_adjust(text: &str) -> [f64; 6] {
    let mut out = [0.0; 6];
    let mut next = 0;
    let mut named: Option<usize> = None;
    for word in text.split(|c: char| c.is_whitespace() || c == ',' || c == ';' || c == ':' || c == '=').filter(|w| !w.is_empty()) {
        let lower = word.to_ascii_lowercase();
        if let Some(i) = ["fajr", "sunrise", "dhuhr", "asr", "maghrib", "isha"].iter().position(|n| *n == lower) {
            named = Some(i);
            continue;
        }
        let Ok(v) = word.trim_start_matches('+').parse::<f64>() else { continue };
        let v = v.clamp(-60.0, 60.0);
        match named.take() {
            Some(i) => out[i] = v,
            None if next < 6 => {
                out[next] = v;
                next += 1;
            }
            None => {}
        }
    }
    out
}

/// The sun on one day at one place.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sun {
    pub latitude: f64,
    /// The sun's declination at noon (degrees).
    pub declination: f64,
    /// Solar noon, local hours.
    pub noon: f64,
}

/// A day's times, local hours.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Times {
    pub sun: Sun,
    times: [Option<f64>; 6],
    /// Sunset (Maghrib may be later).
    pub sunset: Option<f64>,
}

impl Times {
    pub fn get(&self, p: Prayer) -> Option<f64> {
        self.times[p.index()]
    }

    pub fn sunrise(&self) -> Option<f64> {
        self.get(Prayer::Sunrise)
    }

    /// Every time that happens today, in order.
    pub fn list(&self) -> Vec<(Prayer, f64)> {
        Prayer::ALL.iter().filter_map(|p| self.get(*p).map(|t| (*p, t))).collect()
    }

    /// The next prayer after `now` (sunrise too with `sunrise`), today.
    pub fn next_after(&self, now: f64, sunrise: bool) -> Option<(Prayer, f64)> {
        self.list().into_iter().filter(|(p, _)| sunrise || p.is_prayer()).find(|(_, t)| *t > now)
    }

    /// The prayer whose time it is at `now` (the last one begun).
    pub fn current(&self, now: f64) -> Option<(Prayer, f64)> {
        self.list().into_iter().filter(|(p, _)| p.is_prayer()).rev().find(|(_, t)| *t <= now)
    }
}

fn rad(d: f64) -> f64 {
    d.to_radians()
}

fn deg(r: f64) -> f64 {
    r.to_degrees()
}

fn fix(a: f64, b: f64) -> f64 {
    let x = a % b;
    if x < 0.0 {
        x + b
    } else {
        x
    }
}

/// The Julian day at 0h UT of a Gregorian date.
pub fn julian(year: i32, month: u32, day: u32) -> f64 {
    let (mut y, mut m) = (year as f64, month as f64);
    if m <= 2.0 {
        y -= 1.0;
        m += 12.0;
    }
    let a = (y / 100.0).floor();
    let b = 2.0 - a + (a / 4.0).floor();
    (365.25 * (y + 4716.0)).floor() + (30.6001 * (m + 1.0)).floor() + day as f64 + b - 1524.5
}

/// The sun's declination (degrees) and the equation of time (hours) at
/// Julian day `jd`.
pub fn position(jd: f64) -> (f64, f64) {
    let d = jd - 2451545.0;
    let g = fix(357.529 + 0.98560028 * d, 360.0);
    let q = fix(280.459 + 0.98564736 * d, 360.0);
    let l = fix(q + 1.915 * rad(g).sin() + 0.020 * rad(2.0 * g).sin(), 360.0);
    let e = 23.439 - 0.00000036 * d;
    let ra = fix(deg((rad(e).cos() * rad(l).sin()).atan2(rad(l).cos())) / 15.0, 24.0);
    let decl = deg((rad(e).sin() * rad(l).sin()).asin());
    let eqt = q / 15.0 - ra;
    // Keep it near zero (it is never more than about 17 minutes).
    let eqt = if eqt > 12.0 {
        eqt - 24.0
    } else if eqt < -12.0 {
        eqt + 24.0
    } else {
        eqt
    };
    (decl, eqt)
}

/// Hours from noon until the sun is `angle` degrees below the horizon
/// (negative: above it), or None if it never gets there.
fn hours_to(latitude: f64, decl: f64, angle: f64) -> Option<f64> {
    let (p, d) = (rad(latitude), rad(decl));
    let c = (-rad(angle).sin() - p.sin() * d.sin()) / (p.cos() * d.cos());
    (-1.0..=1.0).contains(&c).then(|| deg(c.acos()) / 15.0)
}

/// Hours from noon until Asr.
fn hours_to_asr(latitude: f64, decl: f64, factor: f64) -> Option<f64> {
    let alt = deg((1.0 / (factor + rad((latitude - decl).abs()).tan())).atan());
    hours_to(latitude, decl, -alt)
}

/// The day's times at `latitude`, `longitude` (east positive), in a zone
/// `tz` hours ahead of UTC.
pub fn times(year: i32, month: u32, day: u32, latitude: f64, longitude: f64, tz: f64, rules: &Rules) -> Times {
    let jd = julian(year, month, day) - longitude / (15.0 * 24.0);
    let at = |t: f64| position(jd + t / 24.0);
    let noon_at = |t: f64| {
        let (_, eqt) = at(t);
        12.0 - eqt
    };
    // Local solar times first (hours, as if on the meridian), refined once
    // with the sun where it is at each guess.
    let m = rules.method;
    let mut guess: [f64; 7] = [5.0, 6.0, 12.0, 13.0, 18.0, 18.0, 18.0];
    let mut out: [Option<f64>; 7] = [None; 7];
    for _ in 0..2 {
        let one = |t: f64, f: &dyn Fn(f64) -> Option<f64>, before: bool| {
            let (decl, _) = at(t);
            let noon = noon_at(t);
            f(decl).map(|h| if before { noon - h } else { noon + h })
        };
        out[0] = one(guess[0], &|d| hours_to(latitude, d, m.fajr()), true);
        out[1] = one(guess[1], &|d| hours_to(latitude, d, 0.833), true);
        out[2] = Some(noon_at(guess[2]));
        out[3] = one(guess[3], &|d| hours_to_asr(latitude, d, rules.asr.factor()), false);
        out[4] = one(guess[4], &|d| hours_to(latitude, d, 0.833), false);
        out[5] = match m.maghrib() {
            Some(a) => one(guess[5], &|d| hours_to(latitude, d, a), false),
            None => out[4],
        };
        out[6] = match m.isha() {
            Isha::Angle(a) => one(guess[6], &|d| hours_to(latitude, d, a), false),
            Isha::Minutes(_) => None,
        };
        for (g, o) in guess.iter_mut().zip(out.iter()) {
            if let Some(v) = o {
                *g = *v;
            }
        }
    }
    if let Isha::Minutes(min) = m.isha() {
        out[6] = out[5].map(|t| t + min / 60.0);
    }
    // High latitudes: no later than a part of the night after sunset
    // (Isha) or before sunrise (Fajr).
    if let (Some(rise), Some(set)) = (out[1], out[4]) {
        let night = 24.0 - (set - rise);
        let part = |angle: f64| match rules.high_lat {
            HighLat::Angle => Some(angle / 60.0),
            HighLat::Middle => Some(0.5),
            HighLat::Seventh => Some(1.0 / 7.0),
            HighLat::None => None,
        };
        if let Some(p) = part(m.fajr()) {
            let limit = rise - p * night;
            if out[0].is_none_or(|f| f < limit) {
                out[0] = Some(limit);
            }
        }
        if let Isha::Angle(a) = m.isha() {
            if let Some(p) = part(a) {
                let limit = set + p * night;
                if out[6].is_none_or(|i| i > limit) {
                    out[6] = Some(limit);
                }
            }
        }
        if let Some(a) = m.maghrib() {
            if let Some(p) = part(a) {
                let limit = set + p * night;
                if out[5].is_none_or(|i| i > limit) {
                    out[5] = Some(limit);
                }
            }
        }
    }
    // From the meridian to the zone's clock.
    let shift = tz - longitude / 15.0;
    let local = |t: Option<f64>| t.map(|t| t + shift);
    let sunset = local(out[4]);
    let mut times = [local(out[0]), local(out[1]), local(out[2]), local(out[3]), local(out[5]), local(out[6])];
    for (t, a) in times.iter_mut().zip(rules.adjust.iter()) {
        if let Some(v) = t {
            *v += a / 60.0;
        }
    }
    let (decl, _) = at(12.0);
    Times { sun: Sun { latitude, declination: decl, noon: noon_at(12.0) + shift }, times, sunset }
}

impl Sun {
    /// The sun's height above the horizon (degrees) at local time `t`.
    pub fn elevation(&self, t: f64) -> f64 {
        let (p, d) = (rad(self.latitude), rad(self.declination));
        let h = rad(15.0 * (t - self.noon));
        deg((p.sin() * d.sin() + p.cos() * d.cos() * h.cos()).clamp(-1.0, 1.0).asin())
    }

    /// Noon's height: the top of the arc.
    pub fn highest(&self) -> f64 {
        self.elevation(self.noon)
    }

    /// The arc across `from..to` as `n + 1` points, each (0..1 along the
    /// span, height in -1..1 where 1 is noon's height and 0 the horizon).
    /// A sun that stays low still draws a visible arc.
    pub fn arc(&self, from: f64, to: f64, n: usize) -> Vec<(f32, f32)> {
        let top = self.highest().max(8.0);
        (0..=n)
            .map(|i| {
                let f = i as f64 / n.max(1) as f64;
                let e = self.elevation(from + (to - from) * f);
                (f as f32, (e / top).clamp(-1.0, 1.0) as f32)
            })
            .collect()
    }
}

/// "5:18" or "17:13" (or "5:18 PM" with `h12`).
pub fn clock(t: f64, h12: bool) -> String {
    let m = (fix(t, 24.0) * 60.0).round() as i64 % (24 * 60);
    let (h, mi) = (m / 60, m % 60);
    if h12 {
        let hh = if h % 12 == 0 { 12 } else { h % 12 };
        format!("{hh}:{mi:02} {}", if h < 12 { "AM" } else { "PM" })
    } else {
        format!("{h:02}:{mi:02}")
    }
}

/// How long until `t` from `now` (hours): "1 h 18 min", "42 min".
pub fn until(now: f64, t: f64) -> String {
    let m = ((t - now) * 60.0 - 1e-6).ceil().max(0.0) as i64;
    let (h, mi) = (m / 60, m % 60);
    if h > 0 && mi > 0 {
        crate::i18n::tr_fmt("{h} h {m} min", &[("h", &h), ("m", &mi)])
    } else if h > 0 {
        crate::i18n::tr_fmt("{h} h", &[("h", &h)])
    } else {
        crate::i18n::tr_fmt("{m} min", &[("m", &mi)])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: Option<f64>, hh: u32, mm: u32, slack_min: f64) {
        let want = hh as f64 + mm as f64 / 60.0;
        let got = a.expect("a time");
        assert!((got - want).abs() * 60.0 <= slack_min, "got {} want {hh}:{mm:02}", clock(got, false));
    }

    #[test]
    fn julian_days() {
        assert_eq!(julian(2000, 1, 1), 2451544.5);
        assert_eq!(julian(1987, 6, 19), 2446965.5);
    }

    #[test]
    fn cairo_in_january() {
        // Cairo, 7 January 2027, Egyptian method, UTC+2. The Egyptian
        // survey's tables give about Fajr 5:19, sunrise 6:51, Dhuhr 12:00,
        // Asr 14:51, Maghrib 17:10, Isha 18:32.
        let r = Rules { method: Method::Egypt, ..Rules::default() };
        let t = times(2027, 1, 7, 30.0444, 31.2357, 2.0, &r);
        near(t.get(Prayer::Fajr), 5, 19, 3.0);
        near(t.get(Prayer::Sunrise), 6, 51, 3.0);
        near(t.get(Prayer::Dhuhr), 12, 0, 2.0);
        near(t.get(Prayer::Asr), 14, 51, 3.0);
        near(t.get(Prayer::Maghrib), 17, 10, 3.0);
        near(t.get(Prayer::Isha), 18, 32, 3.0);
        // In order, and the sun highest at noon.
        let l = t.list();
        assert_eq!(l.len(), 6);
        assert!(l.windows(2).all(|w| w[0].1 < w[1].1));
        assert!(t.sun.highest() > 35.0 && t.sun.highest() < 40.0, "{}", t.sun.highest());
        assert!(t.sun.elevation(t.sunrise().unwrap()).abs() < 1.5);
    }

    #[test]
    fn makkah_minutes_and_hanafi() {
        let r = Rules { method: Method::Makkah, ..Rules::default() };
        let t = times(2027, 3, 20, 21.4225, 39.8262, 3.0, &r);
        let (m, i) = (t.get(Prayer::Maghrib).unwrap(), t.get(Prayer::Isha).unwrap());
        assert!((i - m - 1.5).abs() < 1e-9, "Isha 90 minutes after Maghrib");
        let h = times(2027, 3, 20, 21.4225, 39.8262, 3.0, &Rules { asr: Asr::Hanafi, ..r });
        assert!(h.get(Prayer::Asr).unwrap() > t.get(Prayer::Asr).unwrap() + 0.5, "Hanafi Asr is later");
        let j = times(2027, 3, 20, 21.4225, 39.8262, 3.0, &Rules { method: Method::Jafari, ..r });
        assert!(j.get(Prayer::Maghrib).unwrap() > j.sunset.unwrap() + 0.1, "Jafari waits past sunset");
    }

    #[test]
    fn high_latitude_summer_fills_in() {
        // Oslo in midsummer: the sun never gets 18° down.
        let raw = times(2027, 6, 21, 59.91, 10.75, 2.0, &Rules { high_lat: HighLat::None, ..Rules::default() });
        assert!(raw.get(Prayer::Fajr).is_none() && raw.get(Prayer::Isha).is_none());
        let t = times(2027, 6, 21, 59.91, 10.75, 2.0, &Rules::default());
        let (f, rise, set, i) =
            (t.get(Prayer::Fajr).unwrap(), t.get(Prayer::Sunrise).unwrap(), t.get(Prayer::Maghrib).unwrap(), t.get(Prayer::Isha).unwrap());
        assert!(f < rise && i > set && i < 26.0, "{f} {rise} {set} {i}");
        let s = times(2027, 6, 21, 59.91, 10.75, 2.0, &Rules { high_lat: HighLat::Seventh, ..Rules::default() });
        assert!(s.get(Prayer::Isha).unwrap() < i);
    }

    #[test]
    fn adjustments_next_and_current() {
        assert_eq!(parse_adjust("2 0 0 0 1 -1"), [2.0, 0.0, 0.0, 0.0, 1.0, -1.0]);
        assert_eq!(parse_adjust("fajr +2, isha -1"), [2.0, 0.0, 0.0, 0.0, 0.0, -1.0]);
        assert_eq!(parse_adjust("junk 500"), [60.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        let base = times(2027, 1, 7, 30.0444, 31.2357, 2.0, &Rules::default());
        let moved = times(2027, 1, 7, 30.0444, 31.2357, 2.0, &Rules { adjust: parse_adjust("fajr 3"), ..Rules::default() });
        assert!((moved.get(Prayer::Fajr).unwrap() - base.get(Prayer::Fajr).unwrap() - 0.05).abs() < 1e-9);
        let now = 10.7;
        assert_eq!(base.next_after(now, false).map(|p| p.0), Some(Prayer::Dhuhr));
        assert_eq!(base.current(now).map(|p| p.0), Some(Prayer::Fajr));
        assert_eq!(base.next_after(23.5, false), None);
        assert_eq!(clock(17.2167, false), "17:13");
        assert_eq!(clock(17.2167, true), "5:13 PM");
        assert_eq!(until(10.7, 12.0), "1 h 18 min");
        assert_eq!(until(10.0, 10.5), "30 min");
    }

    #[test]
    fn arc_shape() {
        let t = times(2027, 1, 7, 30.0444, 31.2357, 2.0, &Rules::default());
        let arc = t.sun.arc(5.0, 19.0, 56);
        assert_eq!(arc.len(), 57);
        let top = arc.iter().map(|p| p.1).fold(f32::MIN, f32::max);
        assert!((top - 1.0).abs() < 0.02);
        assert!(arc[0].1 < 0.0 && arc[56].1 < 0.0, "below the horizon at the ends");
        for m in Method::ALL {
            let t = times(2027, 1, 7, 51.5, -0.12, 0.0, &Rules { method: m, ..Rules::default() });
            assert!(t.list().len() == 6, "{m:?}");
        }
    }
}
