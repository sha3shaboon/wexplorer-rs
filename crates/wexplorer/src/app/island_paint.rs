//! What the island draws: a dark capsule (in light and dark mode alike)
//! with an activity's compact, split or expanded content. Each function
//! lays its content out in the rect it is given, which during a morph is
//! the shape's final size placed over the moving capsule, clipped to it:
//! the capsule's edge reveals the content as it grows.

use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;

use wex_core::i18n::{tr, tr_fmt};
use wex_core::island::{Kind, Look, Shape};
use wex_core::timers::{self, Stopwatch, Timer};
use wex_core::{symbols, Color, Rect};
use wex_win::gfx::{Align, Painter, TextStyle, Weight};

use super::mat;
use super::osd::OsdKind;

/// The capsule's fill in the dark looks.
const INK: Color = Color::rgba(0.035, 0.035, 0.045, 0.97);
/// Frost's ink on light glass.
const SLATE: Color = Color::rgba(0.07, 0.08, 0.10, 1.0);

thread_local! {
    /// Painting on light frost (dark ink) rather than dark glass.
    static LIGHT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Paint what follows on light glass (Frost in light mode).
pub fn set_light(on: bool) {
    LIGHT.with(|l| l.set(on));
}

pub(super) fn light() -> bool {
    LIGHT.with(|l| l.get())
}

/// The main ink: white on dark glass, slate on light.
pub(super) fn white() -> Color {
    if light() {
        SLATE
    } else {
        Color::WHITE
    }
}

pub(super) fn dim() -> Color {
    white().with_alpha(if light() { 0.6 } else { 0.62 })
}

/// Quiet fills (buttons, tracks).
pub(super) fn faint() -> Color {
    white().with_alpha(if light() { 0.09 } else { 0.14 })
}

/// Ink on a `white()` fill.
pub(super) fn ink() -> Color {
    if light() {
        Color::WHITE
    } else {
        INK
    }
}

pub const ORANGE: Color = Color::rgba(1.0, 0.62, 0.2, 1.0);
pub const RED: Color = Color::rgba(1.0, 0.27, 0.23, 1.0);
pub const GREEN: Color = Color::rgba(0.2, 0.82, 0.4, 1.0);
pub const PURPLE: Color = Color::rgba(0.69, 0.52, 1.0, 1.0);
pub const CYAN: Color = Color::rgba(0.35, 0.78, 1.0, 1.0);
pub const COFFEE: Color = Color::rgba(0.88, 0.68, 0.47, 1.0);
pub const BLUE: Color = Color::rgba(0.32, 0.6, 1.0, 1.0);
/// Prayer times (the hub's Prayer page and its banner).
pub const VIOLET: Color = Color::rgba(0.62, 0.55, 1.0, 1.0);

/// What can be pressed on the island.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// The capsule itself (opens or closes it).
    Body,
    /// The bubble of a second activity.
    Bubble,
    Prev,
    Toggle,
    Next,
    TimerToggle,
    TimerAdd,
    TimerStop,
    SwToggle,
    SwLap,
    SwReset,
    FocusStop,
    Snooze,
    Dismiss,
    NoteAction(usize),
    NoteClose,
    Cancel,
    StopRecording,
    AwakeMore,
    AwakeStop,
    DownloadsToggle,
    DownloadsOpen,
    /// The glance's and card's weather (the forecast menu).
    Weather,
    /// What is next (the calendar).
    Agenda,
    /// An activity in the live strip (opens it).
    Open(Kind),
    /// The prayer banner: stop the sound, or put it away.
    PrayerSilence,
    PrayerDone,
    /// The hub: a page's tab, rail button or dot; the page before or after.
    HubPage(usize),
    HubPrev,
    HubNext,
    /// The hub's glass (nothing there: it keeps the click).
    HubBody,
    /// A shelf item (by id): opens it.
    ShelfItem(u64),
    ShelfAll,
    ShelfClear,
    /// Something copied lately: copies it again.
    Clip(usize),
    ClipsOpen,
    NoteEdit,
    FocusToggle,
    /// A countdown of this many minutes.
    TimerFor(u32),
    BtSettings,
    /// A drop target (an index into the targets shown).
    Drop(usize),
}

impl Part {
    pub fn name(self) -> String {
        match self {
            Part::Body => tr("Island").into(),
            Part::Bubble => tr("Other activity").into(),
            Part::Prev => tr("Previous track").into(),
            Part::Toggle => tr("Play or pause").into(),
            Part::Next => tr("Next track").into(),
            Part::TimerToggle => tr("Pause or resume the timer").into(),
            Part::TimerAdd => tr("One minute more").into(),
            Part::TimerStop => tr("Stop the timer").into(),
            Part::SwToggle => tr("Start or stop the stopwatch").into(),
            Part::SwLap => tr("Lap").into(),
            Part::SwReset => tr("Reset the stopwatch").into(),
            Part::FocusStop => tr("End focus").into(),
            Part::Snooze => tr("Snooze").into(),
            Part::Dismiss => tr("Dismiss").into(),
            Part::NoteAction(i) => tr_fmt("Notification button {n}", &[("n", &(i + 1))]),
            Part::NoteClose => tr("Dismiss notification").into(),
            Part::Cancel => tr("Cancel").into(),
            Part::StopRecording => tr("Stop recording").into(),
            Part::AwakeMore => tr("Half an hour more").into(),
            Part::AwakeStop => tr("Turn off keep awake").into(),
            Part::DownloadsToggle => tr("Pause or resume downloads").into(),
            Part::DownloadsOpen => tr("Open downloads").into(),
            Part::Weather => tr("Weather").into(),
            Part::Agenda => tr("Calendar").into(),
            Part::Open(k) => k.name().into(),
            Part::PrayerSilence => tr("Silence").into(),
            Part::PrayerDone => tr("Dismiss").into(),
            Part::HubPage(_) | Part::HubBody => tr("Island pages").into(),
            Part::HubPrev => tr("Previous page").into(),
            Part::HubNext => tr("Next page").into(),
            Part::ShelfItem(_) => tr("Open").into(),
            Part::ShelfAll => tr("Show all").into(),
            Part::ShelfClear => tr("Clear all").into(),
            Part::Clip(_) => tr("Copy again").into(),
            Part::ClipsOpen => tr("Full history").into(),
            Part::NoteEdit => tr("Note").into(),
            Part::FocusToggle => tr("Start or end focus").into(),
            Part::TimerFor(m) => tr_fmt("Timer {n} min", &[("n", &m)]),
            Part::BtSettings => tr("Bluetooth").into(),
            Part::Drop(_) => tr("Drop here").into(),
        }
    }

    /// A stable number for UI Automation ids.
    pub fn code(self) -> usize {
        match self {
            Part::Body => 0,
            Part::Bubble => 1,
            Part::Prev => 2,
            Part::Toggle => 3,
            Part::Next => 4,
            Part::TimerToggle => 5,
            Part::TimerAdd => 6,
            Part::TimerStop => 7,
            Part::SwToggle => 8,
            Part::SwLap => 9,
            Part::SwReset => 10,
            Part::FocusStop => 11,
            Part::Snooze => 12,
            Part::Dismiss => 13,
            Part::NoteClose => 14,
            Part::Cancel => 15,
            Part::StopRecording => 16,
            Part::AwakeMore => 17,
            Part::AwakeStop => 18,
            Part::DownloadsToggle => 40,
            Part::DownloadsOpen => 41,
            Part::NoteAction(i) => 20 + i,
            Part::Weather => 42,
            Part::Agenda => 43,
            Part::PrayerSilence => 44,
            Part::PrayerDone => 45,
            Part::HubPrev => 46,
            Part::HubNext => 47,
            Part::HubBody => 48,
            Part::ShelfAll => 49,
            Part::ShelfClear => 100,
            Part::ClipsOpen => 101,
            Part::NoteEdit => 102,
            Part::FocusToggle => 103,
            Part::BtSettings => 104,
            Part::TimerFor(m) => 110 + m as usize,
            Part::HubPage(i) => 200 + i,
            Part::Clip(i) => 220 + i,
            Part::Drop(i) => 240 + i,
            Part::ShelfItem(id) => 1000 + id as usize,
            Part::Open(k) => 50 + wex_core::island::ALL.iter().position(|x| *x == k).unwrap_or(0),
        }
    }
}

pub struct MediaView {
    pub title: String,
    pub artist: String,
    pub app: String,
    pub playing: bool,
    pub can_prev: bool,
    pub can_next: bool,
    pub art: Option<ID2D1Bitmap1>,
}

pub struct NoteView {
    pub app: String,
    pub title: String,
    pub body: String,
    pub actions: Vec<String>,
}

/// A timer that ran out or an alarm, ringing until dismissed.
#[derive(Debug, Clone, PartialEq)]
pub struct Ring {
    pub title: String,
    pub sub: String,
    /// The alarm's id (alarms snooze; timers do not).
    pub alarm: Option<u32>,
}

/// Everything the island may show, gathered before drawing.
pub struct View {
    pub family: String,
    pub accent: Color,
    pub now_ms: i64,
    /// Seconds on the paint clock (for the moving bars).
    pub t: f64,
    pub media: Option<MediaView>,
    pub osd: Option<OsdKind>,
    pub note: Option<NoteView>,
    pub timer: Option<Timer>,
    pub more_timers: usize,
    pub stopwatch: Stopwatch,
    /// Focus: (left, whole) in ms.
    pub focus: Option<(i64, i64)>,
    pub transfer: Option<(String, f32)>,
    /// The download manager's progress.
    pub download: Option<wex_core::downloads::Progress>,
    /// Recording for this long (ms).
    pub recording: Option<i64>,
    /// Microphone and camera in use, and by what.
    pub privacy: (bool, bool, String),
    /// Battery percent and plugged in.
    pub power: Option<(Option<u8>, bool)>,
    pub device: Option<String>,
    pub ring: Option<Ring>,
    /// Keep awake: seconds left (`None`: until turned off), and whether
    /// the screen stays on too.
    pub awake: Option<(Option<u64>, bool)>,
    /// A prayer's banner.
    pub prayer: Option<PrayerBanner>,
    /// The hub's pages, while it is open.
    pub hub: Option<super::hub_paint::HubView>,
    /// The drop targets, while files are dragged over.
    pub drop: Option<super::hub_paint::DropView>,
    pub look: Look,
    /// The glance: with nothing live.
    pub glance: Glance,
}

/// A prayer's time has come (or comes soon).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PrayerBanner {
    /// "Dhuhr".
    pub name: String,
    /// "12:00".
    pub time: String,
    /// "Asr at 14:50", or "in 10 min" for a heads-up.
    pub sub: String,
    /// A sound plays (the Silence button shows).
    pub sounding: bool,
}

/// The time, the weather and what is next.
#[derive(Default)]
pub struct Glance {
    pub time: String,
    /// "Saturday 2 January".
    pub date: String,
    /// Symbol, degrees, word, today's range.
    pub weather: Option<(char, String, String, String)>,
    /// What and when.
    pub next: Option<(String, String)>,
}

impl View {
    pub(super) fn text(&self, size: f32, weight: Weight) -> TextStyle {
        mat::text(&self.family, size, weight)
    }

    pub fn color(&self, k: Kind) -> Color {
        let c = self.hue(k);
        if light() {
            c.mix(Color::BLACK, 0.22)
        } else {
            c
        }
    }

    fn hue(&self, k: Kind) -> Color {
        match k {
            Kind::Alarm | Kind::Timer => ORANGE,
            Kind::Osd => white(),
            Kind::Notification => self.accent.mix(white(), 0.25),
            Kind::Recording => RED,
            Kind::Privacy if !self.privacy.1 => ORANGE,
            Kind::Privacy | Kind::Power => GREEN,
            Kind::Focus => PURPLE,
            Kind::Stopwatch => CYAN,
            Kind::Transfer | Kind::Device => BLUE,
            Kind::Prayer => VIOLET,
            Kind::Download => GREEN,
            Kind::Awake => COFFEE,
            Kind::Media => self.accent.mix(white(), 0.35),
        }
    }

    pub fn glyph(&self, k: Kind) -> char {
        match k {
            Kind::Alarm if self.ring.as_ref().is_some_and(|r| r.alarm.is_none()) => symbols::TIMER,
            Kind::Alarm => symbols::ALARM,
            Kind::Osd => match &self.osd {
                Some(OsdKind::Brightness(_)) => symbols::BRIGHTNESS_6,
                Some(OsdKind::Note(c, _)) => *c,
                _ => symbols::VOLUME_UP,
            },
            Kind::Notification => symbols::NOTIFICATIONS_ACTIVE,
            Kind::Recording => symbols::FIBER_MANUAL_RECORD,
            Kind::Privacy if self.privacy.1 => symbols::VIDEOCAM,
            Kind::Privacy => symbols::MIC,
            Kind::Timer => symbols::TIMER,
            Kind::Focus => symbols::HOURGLASS_TOP,
            Kind::Stopwatch => symbols::AVG_PACE,
            Kind::Transfer => symbols::CONTENT_COPY,
            Kind::Download => symbols::DOWNLOAD,
            Kind::Media => symbols::MUSIC_NOTE,
            Kind::Power if self.power.is_some_and(|p| p.1) => symbols::BATTERY_CHARGING_FULL,
            Kind::Power => symbols::BATTERY_FULL,
            Kind::Device => symbols::BLUETOOTH_CONNECTED,
            Kind::Prayer => symbols::MOSQUE,
            Kind::Awake => symbols::COFFEE,
        }
    }

    /// 0..1 for activities that fill up (a ring around the bubble).
    fn progress(&self, k: Kind) -> Option<f32> {
        match k {
            Kind::Timer => self.timer.as_ref().map(|t| t.progress(self.now_ms)),
            Kind::Focus => self.focus.map(|(left, all)| 1.0 - left as f32 / all.max(1) as f32),
            Kind::Transfer => self.transfer.as_ref().map(|t| t.1),
            Kind::Download => self.download.as_ref().and_then(|d| d.fraction()),
            _ => None,
        }
    }

    /// One line for the compact form: (what, value at the right).
    pub fn compact_text(&self, k: Kind) -> (String, String) {
        match k {
            Kind::Media => match &self.media {
                Some(m) => (if m.title.is_empty() { m.app.clone() } else { m.title.clone() }, String::new()),
                None => (tr("Nothing playing").into(), String::new()),
            },
            Kind::Timer => match &self.timer {
                Some(t) => {
                    let what = if t.label.is_empty() { tr("Timer").to_string() } else { t.label.clone() };
                    let what = if self.more_timers > 0 { format!("{what} +{}", self.more_timers) } else { what };
                    (what, timers::clock(t.left_ms(self.now_ms), false))
                }
                None => (tr("Timer").into(), String::new()),
            },
            Kind::Focus => (tr("Focus").into(), self.focus.map(|f| timers::clock(f.0, false)).unwrap_or_default()),
            Kind::Stopwatch => (
                if self.stopwatch.running() { tr("Stopwatch") } else { tr("Stopped") }.into(),
                timers::clock(self.stopwatch.elapsed(self.now_ms), false),
            ),
            Kind::Transfer => match &self.transfer {
                Some((t, f)) => (t.clone(), format!("{}%", (f * 100.0).round() as u32)),
                None => (tr("Copying").into(), String::new()),
            },
            Kind::Download => match &self.download {
                Some(d) => {
                    let what = if d.active == 0 && d.paused {
                        tr("Downloads paused").to_string()
                    } else if d.name.is_empty() {
                        tr("Downloading").to_string()
                    } else if d.active > 1 {
                        format!("{} +{}", d.name, d.active - 1)
                    } else {
                        d.name.clone()
                    };
                    let value = match d.fraction() {
                        Some(f) => format!("{}%", (f * 100.0).round() as u32),
                        None => wex_core::downloads::fmt_speed(d.speed as f64),
                    };
                    (what, value)
                }
                None => (tr("Downloading").into(), String::new()),
            },
            Kind::Recording => (tr("Recording").into(), timers::clock(self.recording.unwrap_or(0), false)),
            Kind::Privacy => {
                let what = match (self.privacy.0, self.privacy.1) {
                    (true, true) => tr("Mic and camera"),
                    (false, true) => tr("Camera"),
                    _ => tr("Microphone"),
                };
                (what.into(), String::new())
            }
            Kind::Alarm => match &self.ring {
                Some(r) => (r.title.clone(), String::new()),
                None => (tr("Alarm").into(), String::new()),
            },
            Kind::Awake => (tr("Awake").into(), self.awake_left(true)),
            Kind::Prayer => match &self.prayer {
                Some(b) => (b.name.clone(), b.time.clone()),
                None => (k.name().into(), String::new()),
            },
            Kind::Osd | Kind::Notification | Kind::Power | Kind::Device => (k.name().into(), String::new()),
        }
    }

    /// What the island says to UI Automation for `k`.
    pub fn describe(&self, k: Kind) -> String {
        let (what, value) = self.compact_text(k);
        let mut s = match k {
            Kind::Media => match &self.media {
                Some(m) => {
                    let args: [(&str, &dyn std::fmt::Display); 2] = [("title", &m.title), ("artist", &m.artist)];
                    match (m.playing, m.artist.is_empty()) {
                        (true, true) => tr_fmt("Playing {title}", &args),
                        (true, false) => tr_fmt("Playing {title} by {artist}", &args),
                        (false, true) => tr_fmt("Paused {title}", &args),
                        (false, false) => tr_fmt("Paused {title} by {artist}", &args),
                    }
                }
                None => what,
            },
            Kind::Notification => match &self.note {
                Some(n) => format!("{}: {} {}", n.app, n.title, n.body),
                None => what,
            },
            Kind::Osd => match &self.osd {
                Some(OsdKind::Volume { level, muted }) => {
                    if *muted {
                        tr("Volume muted").into()
                    } else {
                        tr_fmt("Volume {n}", &[("n", &(level * 100.0).round())])
                    }
                }
                Some(OsdKind::Brightness(l)) => tr_fmt("Brightness {n}", &[("n", &(l * 100.0).round())]),
                Some(OsdKind::Note(_, t)) => t.clone(),
                None => what,
            },
            Kind::Power => self.power_text(),
            Kind::Device => tr_fmt("{device} connected", &[("device", &self.device.clone().unwrap_or_else(|| tr("A device").into()))]),
            Kind::Awake => tr_fmt("Keep awake, {left}", &[("left", &self.awake_left(false))]),
            Kind::Privacy if !self.privacy.2.is_empty() => tr_fmt("{what} in use by {app}", &[("what", &what), ("app", &self.privacy.2)]),
            Kind::Privacy => tr_fmt("{what} in use", &[("what", &what)]),
            _ => what,
        };
        if !value.is_empty() {
            s = format!("{s}, {value}");
        }
        s
    }

    /// Keep awake's time left: "1:30" (short) or "1 h 30 min left".
    fn awake_left(&self, short: bool) -> String {
        match self.awake {
            Some((Some(s), _)) if short => format!("{}:{:02}", s / 3600, (s % 3600).div_ceil(60).min(59)),
            Some((Some(s), _)) => {
                let m = s.div_ceil(60);
                if m >= 60 {
                    tr_fmt("{h} h {m} min left", &[("h", &(m / 60)), ("m", &(m % 60))])
                } else {
                    tr_fmt("{m} min left", &[("m", &m)])
                }
            }
            _ if short => "On".into(),
            _ => tr("until turned off").into(),
        }
    }

    fn power_text(&self) -> String {
        match self.power {
            Some((pct, true)) => pct.map_or_else(|| tr("Charging").to_owned(), |p| tr_fmt("Charging \u{00B7} {pct}%", &[("pct", &p)])),
            Some((pct, false)) => pct.map_or_else(|| tr("On battery").to_owned(), |p| tr_fmt("On battery \u{00B7} {pct}%", &[("pct", &p)])),
            None => tr("Power").into(),
        }
    }
}

/// The capsule: its shadow and fill (and a hairline so it reads on black).
/// `rim` is the colour of what is live: Liquid's rim glows in it.
pub fn capsule(p: &mut Painter, look: Look, r: Rect, alpha: f32, rim: Option<Color>) {
    if alpha <= 0.0 || r.w < 1.0 || r.h < 1.0 {
        return;
    }
    let radius = (r.h / 2.0).min(28.0);
    let shadow = Rect::new(r.x - 3.0, r.y + 2.0, r.w + 6.0, r.h + 5.0);
    p.fill_round(shadow, radius + 3.0, Color::BLACK.with_alpha(0.18 * alpha));
    let shadow = Rect::new(r.x - 8.0, r.y + 4.0, r.w + 16.0, r.h + 12.0);
    p.fill_round(shadow, radius + 8.0, Color::BLACK.with_alpha(0.10 * alpha));
    match look {
        Look::Liquid => {
            p.fill_round(r, radius, INK.with_alpha(INK.a * alpha));
            // A wet top edge, and the rim lit by what plays.
            p.stroke_round_gradient(
                r.inset(0.5, 0.5),
                radius - 0.5,
                Color::WHITE.with_alpha(0.16 * alpha),
                Color::WHITE.with_alpha(0.03 * alpha),
                1.0,
            );
            if let Some(c) = rim.filter(|_| r.h > 14.0) {
                p.stroke_round_gradient(r.inset(1.0, 1.0), radius - 1.0, c.with_alpha(0.22 * alpha), c.with_alpha(0.7 * alpha), 1.4);
            }
        }
        Look::Frost => {
            let light = light();
            let veil = if light { Color::rgba(1.0, 1.0, 1.0, 0.62) } else { Color::rgba(0.06, 0.06, 0.08, 0.58) };
            if !p.backdrop(r, radius) {
                let solid = if light { Color::rgba(0.95, 0.95, 0.97, 0.97) } else { Color::rgba(0.11, 0.11, 0.13, 0.97) };
                p.fill_round(r, radius, solid.with_alpha(solid.a * alpha));
            }
            p.fill_round_gradient(r, radius, r.y, r.bottom(), veil.with_alpha(veil.a * alpha), veil.with_alpha(veil.a * 0.82 * alpha));
            p.stroke_round_gradient(
                r.inset(0.5, 0.5),
                radius - 0.5,
                Color::WHITE.with_alpha(if light { 0.9 } else { 0.22 } * alpha),
                Color::WHITE.with_alpha(if light { 0.35 } else { 0.05 } * alpha),
                1.0,
            );
            if light {
                p.stroke_round(r.inset(-0.5, -0.5), radius + 0.5, Color::BLACK.with_alpha(0.08 * alpha), 1.0);
            }
        }
        Look::Capsules => {
            // Softer than Liquid, the body tinted by what it holds.
            let fill = match rim {
                Some(c) if r.h > 14.0 => INK.mix(c, 0.16),
                _ => INK,
            };
            p.fill_round(r, radius, fill.with_alpha(0.95 * alpha));
            p.stroke_round(r.inset(0.5, 0.5), radius - 0.5, Color::WHITE.with_alpha(0.1 * alpha), 1.0);
        }
    }
}

/// The resting pill: a short line of light, like a handle.
pub fn pill(p: &mut Painter, r: Rect, alpha: f32) {
    let w = (r.w * 0.28).min(28.0);
    let bar = Rect::new(r.x + (r.w - w) / 2.0, r.y + r.h / 2.0 - 1.5, w, 3.0);
    p.fill_round(bar, 1.5, white().with_alpha(0.22 * alpha));
}

/// The glance: the time, the weather, and what is next (or the date).
pub fn glance(p: &mut Painter, v: &View, r: Rect, alpha: f32, hover: Option<Part>, hot: &mut Vec<(Rect, Part)>) {
    hot.push((r, Part::Body));
    if alpha <= 0.01 {
        return;
    }
    let g = &v.glance;
    let pad = 14.0;
    let time = v.text(14.0, Weight::SemiBold);
    let (tw, _) = p.gfx.measure(&g.time, &time);
    let tr_ = Rect::new(r.x + pad, r.y, tw + 2.0, r.h);
    p.text(&g.time, tr_, &time, white().with_alpha(alpha));
    let mut x = tr_.right() + 10.0;
    if let Some((sym, deg, _, _)) = &g.weather {
        let style = v.text(13.0, Weight::Medium);
        let (dw, _) = p.gfx.measure(deg, &style);
        let wr = Rect::new(x - 4.0, r.y + 4.0, 22.0 + dw + 10.0, r.h - 8.0);
        if hover == Some(Part::Weather) {
            p.fill_round(wr, wr.h / 2.0, faint().with_alpha(alpha));
        }
        p.text(&sym.to_string(), Rect::new(x, r.y, 18.0, r.h), &mat::sym(16.0), sun().with_alpha(alpha));
        p.text(deg, Rect::new(x + 21.0, r.y, dw + 2.0, r.h), &style, white().with_alpha(alpha));
        hot.push((wr, Part::Weather));
        x = wr.right() + 6.0;
    }
    // A dot apart, then what is next (the date with nothing next).
    let room = r.right() - pad - x;
    if room > 40.0 {
        p.fill_circle(x + 2.0, r.y + r.h / 2.0, 1.5, dim().with_alpha(alpha * 0.8));
        let nr = Rect::new(x + 10.0, r.y, room - 10.0, r.h);
        let style = v.text(12.5, Weight::Medium);
        match &g.next {
            Some((what, when)) => {
                let wst = v.text(12.5, Weight::SemiBold);
                let (ww, _) = p.gfx.measure(when, &wst);
                p.text(when, Rect::new(nr.x, nr.y, ww + 1.0, nr.h), &wst, white().with_alpha(alpha));
                p.text(what, Rect::new(nr.x + ww + 6.0, nr.y, (nr.w - ww - 6.0).max(0.0), nr.h), &style, dim().with_alpha(alpha));
                hot.push((nr, Part::Agenda));
            }
            None => p.text(&g.date, nr, &style, dim().with_alpha(alpha)),
        }
    }
}

/// The weather symbol's colour.
pub(super) fn sun() -> Color {
    let c = ORANGE.mix(Color::WHITE, 0.15);
    if light() {
        c.mix(Color::BLACK, 0.2)
    } else {
        c
    }
}

/// The glance opened: the time and date large, the weather, what is next
/// and what plays.
pub fn card(p: &mut Painter, v: &View, r: Rect, alpha: f32, hover: Option<Part>, hot: &mut Vec<(Rect, Part)>) {
    hot.push((r, Part::Body));
    if alpha <= 0.01 {
        return;
    }
    let a = alpha;
    let g = &v.glance;
    let hv = |x: Part| hover == Some(x);
    let inner = r.inset(18.0, 14.0);
    // The time and date.
    p.text(&g.time, Rect::new(inner.x, inner.y, inner.w * 0.6, 34.0), &v.text(28.0, Weight::SemiBold), white().with_alpha(a));
    p.text(&g.date, Rect::new(inner.x, inner.y + 34.0, inner.w * 0.6, 18.0), &v.text(12.5, Weight::Medium), dim().with_alpha(a));
    // The weather, top right.
    if let Some((sym, deg, word, range)) = &g.weather {
        let wr = Rect::new(inner.right() - 132.0, inner.y - 4.0, 136.0, 58.0);
        if hv(Part::Weather) {
            p.fill_round(wr, 14.0, faint().with_alpha(a));
        }
        p.text(&sym.to_string(), Rect::new(wr.x + 8.0, wr.y + 6.0, 30.0, 30.0), &mat::sym(26.0), sun().with_alpha(a));
        p.text(
            deg,
            Rect::new(wr.x + 42.0, wr.y + 4.0, wr.w - 50.0, 30.0),
            &v.text(20.0, Weight::SemiBold).align(Align::Trailing),
            white().with_alpha(a),
        );
        let line = if range.is_empty() { word.clone() } else { format!("{word} \u{00B7} {range}") };
        p.text(
            &line,
            Rect::new(wr.x + 6.0, wr.y + 36.0, wr.w - 14.0, 16.0),
            &v.text(11.5, Weight::Normal).align(Align::Trailing),
            dim().with_alpha(a),
        );
        hot.push((wr, Part::Weather));
    }
    // What is next.
    let row = Rect::new(inner.x - 6.0, inner.y + 62.0, inner.w + 12.0, 30.0);
    if hv(Part::Agenda) {
        p.fill_round(row, 10.0, faint().with_alpha(a));
    }
    p.text(
        &symbols::EVENT.to_string(),
        Rect::new(row.x + 6.0, row.y, 20.0, row.h),
        &mat::sym(16.0),
        v.accent.mix(white(), 0.3).with_alpha(a),
    );
    let (what, when) = match &g.next {
        Some((what, when)) => (what.clone(), when.clone()),
        None => (tr("Nothing next").to_string(), String::new()),
    };
    let wst = v.text(13.0, Weight::SemiBold);
    let ww = if when.is_empty() { 0.0 } else { p.gfx.measure(&when, &wst).0 };
    p.text(&when, Rect::new(row.x + 32.0, row.y, ww + 1.0, row.h), &wst, white().with_alpha(a));
    let wx = row.x + 32.0 + if ww > 0.0 { ww + 8.0 } else { 0.0 };
    p.text(&what, Rect::new(wx, row.y, (row.right() - wx - 8.0).max(0.0), row.h), &v.text(13.0, Weight::Normal), dim().with_alpha(a));
    hot.push((row, Part::Agenda));
    // What plays (with its buttons), or nothing.
    let row = Rect::new(inner.x - 6.0, row.bottom() + 4.0, inner.w + 12.0, 30.0);
    p.text(
        &symbols::MUSIC_NOTE.to_string(),
        Rect::new(row.x + 6.0, row.y, 20.0, row.h),
        &mat::sym(16.0),
        v.color(Kind::Media).with_alpha(a),
    );
    match &v.media {
        Some(m) => {
            let title = if m.artist.is_empty() { m.title.clone() } else { format!("{} \u{00B7} {}", m.title, m.artist) };
            p.text(
                &title,
                Rect::new(row.x + 32.0, row.y, (row.w - 32.0 - 104.0).max(0.0), row.h),
                &v.text(13.0, Weight::Medium),
                white().with_alpha(a),
            );
            let play = if m.playing { symbols::PAUSE } else { symbols::PLAY_ARROW };
            let buttons = [
                (0.0, Part::Prev, symbols::SKIP_PREVIOUS, m.can_prev),
                (1.0, Part::Toggle, play, true),
                (2.0, Part::Next, symbols::SKIP_NEXT, m.can_next),
            ];
            for (i, part, glyph, on) in buttons {
                let br = Rect::new(row.right() - 96.0 + i * 32.0, row.y + 1.0, 28.0, 28.0);
                let main = part == Part::Toggle;
                let fill = if main { white() } else { faint() };
                let glyph_c = if main { ink() } else { white() };
                let fa = if on { a } else { a * 0.4 };
                circle_button(p, br, glyph, fill.with_alpha(fill.a * fa), glyph_c.with_alpha(fa), hv(part) && on, 16.0);
                if on {
                    hot.push((br, part));
                }
            }
        }
        None => {
            p.text(
                tr("Nothing playing"),
                Rect::new(row.x + 32.0, row.y, row.w - 40.0, row.h),
                &v.text(13.0, Weight::Normal),
                dim().with_alpha(a),
            );
        }
    }
}

/// The live strip: each activity in its own part, side by side (each its
/// own capsule in the Capsules look).
pub fn strip(p: &mut Painter, v: &View, shape: &Shape, r: Rect, alpha: f32, hover: Option<Part>, hot: &mut Vec<(Rect, Part)>) {
    let parts = wex_core::island::segments(shape, r);
    for (i, (k, seg)) in parts.iter().enumerate() {
        hot.push((*seg, Part::Open(*k)));
        if alpha <= 0.01 {
            continue;
        }
        if hover == Some(Part::Open(*k)) {
            p.fill_round(seg.inset(3.0, 3.0), (seg.h - 6.0) / 2.0, faint().with_alpha(alpha));
        }
        // A hairline between parts when they share one body.
        if i > 0 && v.look != Look::Capsules {
            let x = seg.x - wex_core::island::STRIP_GAP / 2.0;
            p.line(x, seg.y + 10.0, x, seg.bottom() - 10.0, white().with_alpha(0.14 * alpha), 1.0);
        }
        let pad = (seg.h - 20.0) / 2.0;
        icon(p, v, *k, Rect::new(seg.x + pad + 2.0, seg.y + pad, 20.0, 20.0), alpha);
        let media = *k == Kind::Media;
        let (what, value) = v.compact_text(*k);
        let x = seg.x + pad + 28.0;
        let room = (seg.right() - x - 12.0).max(0.0);
        if media || value.is_empty() {
            // What it is (the title for music), with the bars at the end.
            let right = if media { 24.0 } else { 0.0 };
            p.text(&what, Rect::new(x, seg.y, (room - right).max(0.0), seg.h), &v.text(12.5, Weight::Medium), white().with_alpha(alpha));
        } else {
            // The value in its colour at the end, what it is before it.
            let vst = v.text(12.5, Weight::SemiBold);
            let vw = p.gfx.measure(&value, &vst).0.min(room);
            p.text(&value, Rect::new(x + room - vw, seg.y, vw, seg.h), &vst.align(Align::Trailing), v.color(*k).with_alpha(alpha));
            let ww = (room - vw - 6.0).max(0.0);
            if ww > 16.0 {
                p.text(&what, Rect::new(x, seg.y, ww, seg.h), &v.text(12.0, Weight::Medium), dim().with_alpha(alpha));
            }
        }
        if media {
            let playing = v.media.as_ref().is_some_and(|m| m.playing);
            bars(p, Rect::new(seg.right() - 30.0, seg.y + 11.0, 16.0, 14.0), v.color(*k).with_alpha(alpha), v.t, playing);
        }
    }
}

pub(super) fn circle_button(p: &mut Painter, r: Rect, glyph: char, fill: Color, ink: Color, hover: bool, size: f32) {
    let c = if hover { fill.mix(white(), 0.18) } else { fill };
    p.fill_circle(r.x + r.w / 2.0, r.y + r.h / 2.0, r.w / 2.0, c);
    p.text(&glyph.to_string(), r, &mat::sym_filled(size), ink);
}

pub(super) fn pill_button(p: &mut Painter, v: &View, r: Rect, label: &str, fill: Color, ink: Color, hover: bool) {
    let c = if hover { fill.mix(white(), 0.18) } else { fill };
    p.fill_round(r, r.h / 2.0, c);
    p.text(label, r, &v.text(13.0, Weight::SemiBold).align(Align::Center), ink);
}

/// A ring that fills clockwise from the top.
pub(super) fn ring(p: &mut Painter, cx: f32, cy: f32, radius: f32, frac: f32, c: Color, width: f32) {
    p.arc(cx, cy, radius, 0.0, 360.0, c.with_alpha(0.22), width);
    if frac > 0.001 {
        p.arc(cx, cy, radius, 0.0, 360.0 * frac.clamp(0.0, 1.0), c, width);
    }
}

/// Little level bars (the music moving); still when paused.
pub(super) fn bars(p: &mut Painter, r: Rect, c: Color, t: f64, moving: bool) {
    let n = 4;
    let gap = 2.5;
    let w = (r.w - gap * (n as f32 - 1.0)) / n as f32;
    for i in 0..n {
        let base = [0.55, 0.9, 0.7, 0.4][i];
        let k = if moving { 0.35 + 0.65 * (0.5 + 0.5 * ((t * (5.0 + i as f64 * 1.7)) + i as f64 * 1.3).sin() as f32) } else { base * 0.6 };
        let h = (r.h * k).max(3.0);
        let b = Rect::new(r.x + i as f32 * (w + gap), r.y + (r.h - h) / 2.0, w, h);
        p.fill_round(b, w / 2.0, c);
    }
}

fn icon(p: &mut Painter, v: &View, k: Kind, r: Rect, alpha: f32) {
    let c = v.color(k).with_alpha(alpha);
    if k == Kind::Media {
        if let Some(art) = v.media.as_ref().and_then(|m| m.art.as_ref()) {
            if p.push_round_clip(r, r.w * 0.28, alpha) {
                p.bitmap_cover(art, r, 1.0);
                p.pop_layer();
            }
            return;
        }
    }
    if let Some(f) = v.progress(k) {
        let s = r.w.min(r.h);
        ring(p, r.x + r.w / 2.0, r.y + r.h / 2.0, s / 2.0 - 2.0, f, c, 2.5);
        p.text(&v.glyph(k).to_string(), r, &mat::sym_filled(s * 0.5), c);
        return;
    }
    if k == Kind::Recording {
        // A red dot that breathes.
        let pulse = 0.75 + 0.25 * ((v.t * 3.0).sin() as f32);
        p.fill_circle(r.x + r.w / 2.0, r.y + r.h / 2.0, r.w * 0.28 * pulse, c);
        return;
    }
    p.text(&v.glyph(k).to_string(), r, &mat::sym_filled(r.h * 0.7), c);
}

/// The compact form: an icon, what is going on, and a value at the end.
pub fn compact(p: &mut Painter, v: &View, k: Kind, r: Rect, alpha: f32, hot: &mut Vec<(Rect, Part)>) {
    hot.push((r, Part::Body));
    if alpha <= 0.01 {
        return;
    }
    let pad = (r.h - 24.0) / 2.0;
    icon(p, v, k, Rect::new(r.x + pad + 2.0, r.y + pad, 24.0, 24.0), alpha);
    let (what, value) = v.compact_text(k);
    let right_w = match k {
        Kind::Media => 26.0,
        Kind::Privacy => 30.0,
        _ if value.is_empty() => 0.0,
        _ => 64.0,
    };
    let x = r.x + pad + 34.0;
    let tw = (r.right() - x - right_w - 14.0).max(0.0);
    p.text(&what, Rect::new(x, r.y, tw, r.h), &v.text(13.0, Weight::Medium), white().with_alpha(alpha));
    let rr = Rect::new(r.right() - right_w - 12.0, r.y, right_w, r.h);
    match k {
        Kind::Media => {
            let playing = v.media.as_ref().is_some_and(|m| m.playing);
            bars(p, Rect::new(rr.x + 4.0, r.y + 11.0, 18.0, 14.0), v.color(k).with_alpha(alpha), v.t, playing);
        }
        Kind::Privacy => {
            let (mic, cam, _) = v.privacy;
            let mut x = rr.right() - 8.0;
            for (on, c) in [(cam, GREEN), (mic, ORANGE)] {
                if on {
                    p.fill_circle(x, r.y + r.h / 2.0, 4.0, c.with_alpha(alpha));
                    x -= 12.0;
                }
            }
        }
        _ if !value.is_empty() => {
            p.text(&value, rr, &v.text(14.0, Weight::SemiBold).align(Align::Trailing), v.color(k).with_alpha(alpha));
        }
        _ => {}
    }
}

/// The bubble of a second activity: a circle beside the capsule.
pub fn bubble(p: &mut Painter, v: &View, k: Kind, r: Rect, alpha: f32, hot: &mut Vec<(Rect, Part)>) {
    hot.push((r, Part::Bubble));
    capsule(p, v.look, r, alpha, Some(v.color(k)));
    icon(p, v, k, r.inset(7.0, 7.0), alpha);
}

/// The expanded form of `k` in `r`.
pub fn expanded(p: &mut Painter, v: &View, k: Kind, r: Rect, alpha: f32, hover: Option<Part>, hot: &mut Vec<(Rect, Part)>) {
    hot.push((r, Part::Body));
    if alpha <= 0.01 {
        return;
    }
    let a = alpha;
    let hv = |part: Part| hover == Some(part);
    let button = |p: &mut Painter, hot: &mut Vec<(Rect, Part)>, rect: Rect, part: Part, glyph: char, fill: Color, ink: Color, size: f32| {
        circle_button(p, rect, glyph, fill.with_alpha(fill.a * a), ink.with_alpha(ink.a * a), hv(part), size);
        hot.push((rect, part));
    };
    let pad = 18.0;
    let inner = Rect::new(r.x + pad, r.y + pad, r.w - 2.0 * pad, r.h - 2.0 * pad);
    match k {
        Kind::Media => {
            let art = Rect::new(inner.x, inner.y, 64.0, 64.0);
            match v.media.as_ref().and_then(|m| m.art.as_ref()) {
                Some(bmp) => {
                    if p.push_round_clip(art, 14.0, a) {
                        p.bitmap_cover(bmp, art, 1.0);
                        p.pop_layer();
                    }
                }
                None => {
                    p.fill_round(art, 14.0, v.color(k).with_alpha(0.18 * a));
                    p.text(&symbols::MUSIC_NOTE.to_string(), art, &mat::sym_filled(30.0), v.color(k).with_alpha(a));
                }
            }
            let x = art.right() + 14.0;
            let tw = inner.right() - x - 30.0;
            let m = v.media.as_ref();
            let title = m.map(|m| m.title.clone()).filter(|t| !t.is_empty()).unwrap_or_else(|| tr("Nothing playing").into());
            p.text(&title, Rect::new(x, inner.y + 4.0, tw, 22.0), &v.text(16.0, Weight::SemiBold), white().with_alpha(a));
            let artist = m.map(|m| m.artist.clone()).unwrap_or_default();
            p.text(&artist, Rect::new(x, inner.y + 26.0, tw, 20.0), &v.text(13.0, Weight::Normal), dim().with_alpha(dim().a * a));
            let app = m.map(|m| m.app.clone()).unwrap_or_default();
            p.text(&app, Rect::new(x, inner.y + 45.0, tw, 18.0), &v.text(11.5, Weight::Normal), dim().with_alpha(0.45 * a));
            let playing = m.is_some_and(|m| m.playing);
            bars(p, Rect::new(inner.right() - 20.0, inner.y + 6.0, 20.0, 16.0), v.color(k).with_alpha(a), v.t, playing);
            let cy = r.bottom() - pad - 22.0;
            let cx = r.x + r.w / 2.0;
            let (can_prev, can_next) = m.map(|m| (m.can_prev, m.can_next)).unwrap_or((false, false));
            let side = |dx: f32| Rect::new(cx + dx - 20.0, cy - 20.0, 40.0, 40.0);
            let off = |on: bool| if on { 1.0 } else { 0.35 };
            // Left to right even in a right-to-left language.
            let [prev_x, _, next_x] = wex_core::i18n::transport_order([-72.0, 0.0, 72.0], p.mirrored());
            button(p, hot, side(prev_x), Part::Prev, symbols::SKIP_PREVIOUS, Color::TRANSPARENT, white().with_alpha(off(can_prev)), 26.0);
            let big = Rect::new(cx - 24.0, cy - 24.0, 48.0, 48.0);
            button(p, hot, big, Part::Toggle, if playing { symbols::PAUSE } else { symbols::PLAY_ARROW }, white(), ink(), 28.0);
            button(p, hot, side(next_x), Part::Next, symbols::SKIP_NEXT, Color::TRANSPARENT, white().with_alpha(off(can_next)), 26.0);
        }
        Kind::Notification => {
            let Some(n) = &v.note else { return };
            let ic = Rect::new(inner.x, inner.y, 30.0, 30.0);
            p.fill_circle(ic.x + 15.0, ic.y + 15.0, 15.0, v.color(k).with_alpha(0.2 * a));
            p.text(&symbols::NOTIFICATIONS_ACTIVE.to_string(), ic, &mat::sym_filled(17.0), v.color(k).with_alpha(a));
            let x = ic.right() + 12.0;
            let tw = inner.right() - x - 30.0;
            p.text(&n.app, Rect::new(x, inner.y - 2.0, tw, 16.0), &v.text(11.5, Weight::Normal), dim().with_alpha(dim().a * a));
            p.text(&n.title, Rect::new(x, inner.y + 14.0, tw, 20.0), &v.text(14.0, Weight::SemiBold), white().with_alpha(a));
            let body_h = if n.actions.is_empty() { 40.0 } else { 20.0 };
            p.text(
                &n.body,
                Rect::new(x, inner.y + 34.0, tw + 24.0, body_h),
                &v.text(13.0, Weight::Normal).wrapped(),
                dim().with_alpha(dim().a * a),
            );
            let close = Rect::new(inner.right() - 24.0, inner.y - 4.0, 28.0, 28.0);
            button(p, hot, close, Part::NoteClose, symbols::CLOSE, faint(), white(), 16.0);
            if !n.actions.is_empty() {
                let count = n.actions.len().min(2);
                let gap = 8.0;
                let bw = (inner.w - x + inner.x - gap * (count as f32 - 1.0)) / count as f32;
                for (i, label) in n.actions.iter().take(2).enumerate() {
                    let b = Rect::new(x + i as f32 * (bw + gap), r.bottom() - pad - 30.0, bw, 30.0);
                    pill_button(p, v, b, label, faint().with_alpha(faint().a * a), white().with_alpha(a), hv(Part::NoteAction(i)));
                    hot.push((b, Part::NoteAction(i)));
                }
            }
        }
        Kind::Alarm => {
            let ring_v = v.ring.clone().unwrap_or(Ring { title: tr("Alarm").into(), sub: String::new(), alarm: None });
            let ic = Rect::new(inner.x, inner.y + 2.0, 44.0, 44.0);
            p.fill_circle(ic.x + 22.0, ic.y + 22.0, 22.0, ORANGE.with_alpha(0.2 * a));
            // It shakes a little while ringing.
            let wobble = (v.t * 18.0).sin() as f32 * 1.5;
            p.text(&v.glyph(k).to_string(), Rect::new(ic.x + wobble, ic.y, ic.w, ic.h), &mat::sym_filled(24.0), ORANGE.with_alpha(a));
            let x = ic.right() + 14.0;
            p.text(&ring_v.title, Rect::new(x, inner.y, inner.right() - x, 28.0), &v.text(22.0, Weight::SemiBold), white().with_alpha(a));
            p.text(
                &ring_v.sub,
                Rect::new(x, inner.y + 28.0, inner.right() - x, 20.0),
                &v.text(13.0, Weight::Normal),
                dim().with_alpha(dim().a * a),
            );
            let by = r.bottom() - pad - 34.0;
            let stop = Rect::new(inner.right() - 120.0, by, 120.0, 34.0);
            pill_button(p, v, stop, tr("Dismiss"), ORANGE.with_alpha(a), ink(), hv(Part::Dismiss));
            hot.push((stop, Part::Dismiss));
            if ring_v.alarm.is_some() {
                let sn = Rect::new(stop.x - 128.0, by, 120.0, 34.0);
                pill_button(p, v, sn, tr("Snooze 9 min"), faint().with_alpha(faint().a * a), white().with_alpha(a), hv(Part::Snooze));
                hot.push((sn, Part::Snooze));
            }
        }
        Kind::Timer => {
            let Some(t) = &v.timer else { return };
            let s = 64.0;
            let cx = inner.x + s / 2.0;
            let cy = r.y + r.h / 2.0 - 2.0;
            ring(p, cx, cy, s / 2.0 - 3.0, t.progress(v.now_ms), ORANGE.with_alpha(a), 5.0);
            p.text(&symbols::TIMER.to_string(), Rect::new(cx - s / 2.0, cy - s / 2.0, s, s), &mat::sym_filled(24.0), ORANGE.with_alpha(a));
            let x = inner.x + s + 16.0;
            let label = if t.label.is_empty() { format!("{} timer", timers::clock(t.total as i64 * 1000, false)) } else { t.label.clone() };
            let label = if v.more_timers > 0 { format!("{label} \u{00B7} {} more", v.more_timers) } else { label };
            p.text(&label, Rect::new(x, cy - 34.0, 160.0, 18.0), &v.text(12.5, Weight::Normal), dim().with_alpha(dim().a * a));
            p.text(
                &timers::clock(t.left_ms(v.now_ms), false),
                Rect::new(x, cy - 18.0, 170.0, 40.0),
                &v.text(34.0, Weight::Light),
                ORANGE.with_alpha(a),
            );
            let b = |i: f32| Rect::new(inner.right() - 44.0 - i * 52.0, cy - 22.0, 44.0, 44.0);
            button(p, hot, b(0.0), Part::TimerStop, symbols::CLOSE, faint(), white(), 22.0);
            button(p, hot, b(1.0), Part::TimerAdd, symbols::MORE_TIME, faint(), white(), 22.0);
            let glyph = if t.running() { symbols::PAUSE } else { symbols::PLAY_ARROW };
            button(p, hot, b(2.0), Part::TimerToggle, glyph, ORANGE.with_alpha(0.25), ORANGE, 24.0);
        }
        Kind::Stopwatch => {
            let sw = &v.stopwatch;
            let ms = sw.elapsed(v.now_ms);
            p.text(
                tr("Stopwatch"),
                Rect::new(inner.x, inner.y - 2.0, 200.0, 18.0),
                &v.text(12.5, Weight::Normal),
                dim().with_alpha(dim().a * a),
            );
            p.text(
                &timers::clock(ms, true),
                Rect::new(inner.x, inner.y + 14.0, inner.w, 44.0),
                &v.text(36.0, Weight::Light),
                CYAN.with_alpha(a),
            );
            let laps = sw.laps.len();
            let lap_text = match sw.laps.last() {
                Some(last) => {
                    let before = if laps >= 2 { sw.laps[laps - 2] } else { 0 };
                    tr_fmt("Lap {n} \u{00B7} {time}", &[("n", &laps), ("time", &timers::clock(last - before, true))])
                }
                None => String::new(),
            };
            p.text(
                &lap_text,
                Rect::new(inner.x, inner.y + 58.0, 220.0, 18.0),
                &v.text(12.5, Weight::Normal),
                dim().with_alpha(dim().a * a),
            );
            let by = r.bottom() - pad - 44.0;
            let b = |i: f32| Rect::new(inner.right() - 44.0 - i * 52.0, by, 44.0, 44.0);
            let glyph = if sw.running() { symbols::PAUSE } else { symbols::PLAY_ARROW };
            button(p, hot, b(0.0), Part::SwToggle, glyph, CYAN.with_alpha(0.25), CYAN, 24.0);
            if sw.running() {
                button(p, hot, b(1.0), Part::SwLap, symbols::FLAG, faint(), white(), 22.0);
            } else {
                button(p, hot, b(1.0), Part::SwReset, symbols::RESTART_ALT, faint(), white(), 22.0);
            }
        }
        Kind::Focus => {
            let (left, all) = v.focus.unwrap_or((0, 1));
            let s = 56.0;
            let cx = inner.x + s / 2.0;
            let cy = r.y + r.h / 2.0;
            ring(p, cx, cy, s / 2.0 - 3.0, 1.0 - left as f32 / all.max(1) as f32, PURPLE.with_alpha(a), 5.0);
            p.text(
                &symbols::HOURGLASS_TOP.to_string(),
                Rect::new(cx - s / 2.0, cy - s / 2.0, s, s),
                &mat::sym_filled(22.0),
                PURPLE.with_alpha(a),
            );
            let x = inner.x + s + 16.0;
            p.text(tr("Focus"), Rect::new(x, cy - 30.0, 160.0, 18.0), &v.text(12.5, Weight::Normal), dim().with_alpha(dim().a * a));
            p.text(
                &format!("{} left", timers::clock(left, false)),
                Rect::new(x, cy - 14.0, 190.0, 34.0),
                &v.text(26.0, Weight::Light),
                PURPLE.with_alpha(a),
            );
            let b = Rect::new(inner.right() - 96.0, cy - 17.0, 96.0, 34.0);
            pill_button(p, v, b, tr("End"), PURPLE.with_alpha(0.25 * a), PURPLE.with_alpha(a), hv(Part::FocusStop));
            hot.push((b, Part::FocusStop));
        }
        Kind::Transfer => {
            let (title, f) = v.transfer.clone().unwrap_or((tr("Copying").into(), 0.0));
            p.text(
                &symbols::CONTENT_COPY.to_string(),
                Rect::new(inner.x, inner.y - 4.0, 28.0, 28.0),
                &mat::sym_filled(20.0),
                BLUE.with_alpha(a),
            );
            p.text(
                &title,
                Rect::new(inner.x + 34.0, inner.y - 4.0, inner.w - 110.0, 28.0),
                &v.text(14.0, Weight::SemiBold),
                white().with_alpha(a),
            );
            p.text(
                &format!("{}%", (f * 100.0).round() as u32),
                Rect::new(inner.right() - 70.0, inner.y - 4.0, 70.0, 28.0),
                &v.text(14.0, Weight::SemiBold).align(Align::Trailing),
                BLUE.with_alpha(a),
            );
            let bar = Rect::new(inner.x, inner.y + 34.0, inner.w, 6.0);
            p.fill_round(bar, 3.0, faint().with_alpha(faint().a * a));
            p.fill_round(Rect::new(bar.x, bar.y, bar.w * f.clamp(0.0, 1.0), bar.h), 3.0, BLUE.with_alpha(a));
            let b = Rect::new(inner.right() - 100.0, r.bottom() - pad - 30.0, 100.0, 30.0);
            pill_button(p, v, b, tr("Cancel"), faint().with_alpha(faint().a * a), white().with_alpha(a), hv(Part::Cancel));
            hot.push((b, Part::Cancel));
        }
        Kind::Download => {
            let d = v.download.clone().unwrap_or_default();
            let paused = d.paused && d.active == 0;
            let f = d.fraction();
            p.text(
                &symbols::DOWNLOAD.to_string(),
                Rect::new(inner.x, inner.y - 4.0, 28.0, 28.0),
                &mat::sym_filled(20.0),
                GREEN.with_alpha(a),
            );
            let (title, _) = v.compact_text(k);
            p.text(
                &title,
                Rect::new(inner.x + 34.0, inner.y - 4.0, inner.w - 110.0, 28.0),
                &v.text(14.0, Weight::SemiBold),
                white().with_alpha(a),
            );
            if let Some(f) = f {
                p.text(
                    &format!("{}%", (f * 100.0).round() as u32),
                    Rect::new(inner.right() - 70.0, inner.y - 4.0, 70.0, 28.0),
                    &v.text(14.0, Weight::SemiBold).align(Align::Trailing),
                    GREEN.with_alpha(a),
                );
            }
            let bar = Rect::new(inner.x, inner.y + 30.0, inner.w, 6.0);
            p.fill_round(bar, 3.0, faint().with_alpha(faint().a * a));
            match f {
                Some(f) => p.fill_round(Rect::new(bar.x, bar.y, bar.w * f.clamp(0.0, 1.0), bar.h), 3.0, GREEN.with_alpha(a)),
                None if !paused => {
                    // A stretch moving along: the size isn't known.
                    let x = ((v.t * 0.6).fract() as f32) * (bar.w + 80.0) - 80.0;
                    let left = bar.x + x.max(0.0);
                    let right = (bar.x + x + 80.0).min(bar.right());
                    if right > left {
                        p.fill_round(Rect::new(left, bar.y, right - left, bar.h), 3.0, GREEN.with_alpha(a));
                    }
                }
                None => {}
            }
            let mut line = vec![if d.active == 1 { tr("1 download").to_string() } else { tr_fmt("{n} downloads", &[("n", &d.active)]) }];
            if paused {
                line = vec![tr("Paused").into()];
            } else if d.speed > 0 {
                line.push(wex_core::downloads::fmt_speed(d.speed as f64));
                if d.total > d.done {
                    line.push(wex_core::downloads::fmt_eta((d.total - d.done) as f64 / d.speed as f64));
                }
            }
            p.text(
                &line.join(" \u{b7} "),
                Rect::new(inner.x, r.bottom() - pad - 30.0, inner.w - 200.0, 30.0),
                &v.text(12.5, Weight::Normal),
                dim().with_alpha(dim().a * a),
            );
            let open = Rect::new(inner.right() - 84.0, r.bottom() - pad - 30.0, 84.0, 30.0);
            let toggle = Rect::new(open.x - 8.0 - 96.0, open.y, 96.0, 30.0);
            let label = if paused { tr("Resume") } else { tr("Pause") };
            pill_button(p, v, toggle, label, faint().with_alpha(faint().a * a), white().with_alpha(a), hv(Part::DownloadsToggle));
            pill_button(p, v, open, tr("Open"), GREEN.with_alpha(0.25 * a), GREEN.with_alpha(a), hv(Part::DownloadsOpen));
            hot.push((toggle, Part::DownloadsToggle));
            hot.push((open, Part::DownloadsOpen));
        }
        Kind::Recording => {
            let cy = r.y + r.h / 2.0;
            icon(p, v, k, Rect::new(inner.x, cy - 18.0, 36.0, 36.0), a);
            p.text(
                tr("Recording the screen"),
                Rect::new(inner.x + 48.0, cy - 22.0, 200.0, 18.0),
                &v.text(12.5, Weight::Normal),
                dim().with_alpha(dim().a * a),
            );
            p.text(
                &timers::clock(v.recording.unwrap_or(0), false),
                Rect::new(inner.x + 48.0, cy - 6.0, 160.0, 30.0),
                &v.text(24.0, Weight::Light),
                RED.with_alpha(a),
            );
            let b = Rect::new(inner.right() - 96.0, cy - 17.0, 96.0, 34.0);
            pill_button(p, v, b, tr("Stop"), RED.with_alpha(a), white().with_alpha(a), hv(Part::StopRecording));
            hot.push((b, Part::StopRecording));
        }
        Kind::Privacy => {
            let (mic, cam, app) = &v.privacy;
            let cy = r.y + r.h / 2.0;
            let mut x = inner.x;
            for (on, glyph, c) in [(*cam, symbols::VIDEOCAM, GREEN), (*mic, symbols::MIC, ORANGE)] {
                if on {
                    p.fill_circle(x + 18.0, cy, 18.0, c.with_alpha(0.2 * a));
                    p.text(&glyph.to_string(), Rect::new(x, cy - 18.0, 36.0, 36.0), &mat::sym_filled(20.0), c.with_alpha(a));
                    x += 44.0;
                }
            }
            let (what, _) = v.compact_text(k);
            p.text(
                &tr_fmt("{what} in use", &[("what", &what)]),
                Rect::new(x + 6.0, cy - 20.0, inner.right() - x - 6.0, 20.0),
                &v.text(14.0, Weight::SemiBold),
                white().with_alpha(a),
            );
            let by = if app.is_empty() { "By an app" } else { app.as_str() };
            p.text(by, Rect::new(x + 6.0, cy, inner.right() - x - 6.0, 18.0), &v.text(12.5, Weight::Normal), dim().with_alpha(dim().a * a));
        }
        Kind::Awake => {
            let cy = r.y + r.h / 2.0;
            let s = 52.0;
            p.fill_circle(inner.x + s / 2.0, cy, s / 2.0, COFFEE.with_alpha(0.18 * a));
            p.text(&symbols::COFFEE.to_string(), Rect::new(inner.x, cy - s / 2.0, s, s), &mat::sym_filled(24.0), COFFEE.with_alpha(a));
            let x = inner.x + s + 14.0;
            let screen = v.awake.is_some_and(|w| w.1);
            let what = if screen { tr("Keep awake \u{00B7} screen on") } else { tr("Keep awake") };
            p.text(what, Rect::new(x, cy - 28.0, 200.0, 18.0), &v.text(12.5, Weight::Normal), dim().with_alpha(dim().a * a));
            let big = match v.awake {
                Some((Some(_), _)) => v.awake_left(false),
                _ => tr("Until turned off").into(),
            };
            p.text(&big, Rect::new(x, cy - 10.0, 220.0, 32.0), &v.text(22.0, Weight::Light), COFFEE.with_alpha(a));
            let b = |i: f32| Rect::new(inner.right() - 44.0 - i * 52.0, cy - 22.0, 44.0, 44.0);
            button(p, hot, b(0.0), Part::AwakeStop, symbols::CLOSE, faint(), white(), 22.0);
            button(p, hot, b(1.0), Part::AwakeMore, symbols::MORE_TIME, COFFEE.with_alpha(0.25), COFFEE, 22.0);
        }
        Kind::Power | Kind::Device => {
            let cy = r.y + r.h / 2.0;
            let c = v.color(k);
            p.text(&v.glyph(k).to_string(), Rect::new(inner.x, cy - 16.0, 32.0, 32.0), &mat::sym_filled(24.0), c.with_alpha(a));
            let (top, bottom) = if k == Kind::Power {
                (v.power_text(), String::new())
            } else {
                (v.device.clone().unwrap_or_else(|| tr("Bluetooth device").into()), tr("Connected").to_string())
            };
            if bottom.is_empty() {
                p.text(
                    &top,
                    Rect::new(inner.x + 44.0, cy - 12.0, inner.w - 44.0, 24.0),
                    &v.text(15.0, Weight::SemiBold),
                    white().with_alpha(a),
                );
            } else {
                p.text(
                    &top,
                    Rect::new(inner.x + 44.0, cy - 20.0, inner.w - 44.0, 20.0),
                    &v.text(14.0, Weight::SemiBold),
                    white().with_alpha(a),
                );
                p.text(
                    &bottom,
                    Rect::new(inner.x + 44.0, cy, inner.w - 44.0, 18.0),
                    &v.text(12.5, Weight::Normal),
                    dim().with_alpha(dim().a * a),
                );
            }
            if let (Kind::Power, Some((Some(pct), _))) = (k, v.power) {
                let bar = Rect::new(inner.right() - 60.0, cy - 5.0, 60.0, 10.0);
                p.fill_round(bar, 5.0, faint().with_alpha(faint().a * a));
                p.fill_round(Rect::new(bar.x, bar.y, bar.w * pct as f32 / 100.0, bar.h), 5.0, c.with_alpha(a));
            }
        }
        Kind::Prayer => {
            let b = v.prayer.clone().unwrap_or_default();
            let cy = r.y + r.h / 2.0;
            let c = v.color(k);
            let ic = Rect::new(inner.x, cy - 20.0, 40.0, 40.0);
            p.fill_circle(ic.x + 20.0, ic.y + 20.0, 20.0, c.with_alpha(0.2 * a));
            p.text(&symbols::MOSQUE.to_string(), ic, &mat::sym_filled(22.0), c.with_alpha(a));
            let x = ic.right() + 12.0;
            let right = if b.sounding { 140.0 } else { 44.0 };
            let tw = (inner.right() - x - right).max(40.0);
            let head = if b.time.is_empty() { b.name.clone() } else { format!("{} \u{00B7} {}", b.name, b.time) };
            p.text(&head, Rect::new(x, cy - 20.0, tw, 22.0), &v.text(15.0, Weight::SemiBold), white().with_alpha(a));
            p.text(&b.sub, Rect::new(x, cy + 1.0, tw, 18.0), &v.text(12.5, Weight::Normal), dim().with_alpha(dim().a * a));
            let close = Rect::new(inner.right() - 36.0, cy - 18.0, 36.0, 36.0);
            button(p, hot, close, Part::PrayerDone, symbols::CLOSE, faint(), white(), 18.0);
            if b.sounding {
                let s = Rect::new(close.x - 96.0, cy - 17.0, 88.0, 34.0);
                pill_button(p, v, s, tr("Silence"), c.with_alpha(0.25 * a), c.mix(white(), 0.4).with_alpha(a), hv(Part::PrayerSilence));
                hot.push((s, Part::PrayerSilence));
            }
        }
        Kind::Osd => {
            let cy = r.y + r.h / 2.0;
            let osd = v.osd.clone().unwrap_or(OsdKind::Brightness(0.0));
            let ic = Rect::new(r.x + 14.0, cy - 16.0, 32.0, 32.0);
            if let OsdKind::Note(glyph, text) = &osd {
                p.text(&glyph.to_string(), ic, &mat::sym_filled(20.0), v.accent.mix(white(), 0.3).with_alpha(a));
                p.text(
                    text,
                    Rect::new(ic.right() + 8.0, cy - 12.0, r.right() - ic.right() - 22.0, 24.0),
                    &v.text(14.0, Weight::Medium),
                    white().with_alpha(a),
                );
                return;
            }
            let (level, on, glyph) = match osd {
                OsdKind::Volume { level, muted } => (level, !muted, if muted { symbols::VOLUME_OFF } else { symbols::VOLUME_UP }),
                OsdKind::Brightness(l) => (l, true, symbols::BRIGHTNESS_6),
                OsdKind::Note(..) => (0.0, false, symbols::VOLUME_UP),
            };
            p.text(&glyph.to_string(), ic, &mat::sym_filled(20.0), white().with_alpha(a));
            let bar = Rect::new(ic.right() + 10.0, cy - 3.0, r.right() - ic.right() - 70.0, 6.0);
            p.fill_round(bar, 3.0, faint().with_alpha(faint().a * a));
            let fill = if on { white() } else { dim() };
            p.fill_round(Rect::new(bar.x, bar.y, bar.w * level.clamp(0.0, 1.0), bar.h), 3.0, fill.with_alpha(a));
            p.text(
                &format!("{}", (level * 100.0).round() as u32),
                Rect::new(r.right() - 52.0, cy - 12.0, 38.0, 24.0),
                &v.text(14.0, Weight::SemiBold).align(Align::Trailing),
                white().with_alpha(a),
            );
        }
    }
}
