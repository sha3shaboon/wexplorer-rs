//! The island: one glass pill that shows what is happening (music, a
//! timer, a copy, a notification) and morphs between shapes as things
//! start and end. This is its model: which activities are live, which one
//! leads, the shape that follows, and where on screen it sits. Painting
//! and the window are the app's.
//!
//! Times are seconds as `f64` from any fixed start, passed in, so the
//! model is tested without a clock. Sizes are DIPs.

use crate::i18n::tr;
use serde::{Deserialize, Serialize};

use crate::Rect;

/// The resting pill, when there is nothing to show and it stays.
pub const PILL_W: f32 = 120.0;
pub const PILL_H: f32 = 30.0;
/// The compact island: one activity, its icon left and its state right.
pub const COMPACT_H: f32 = 36.0;
/// A second activity's round bubble beside the compact island.
pub const BUBBLE: f32 = 36.0;
pub const BUBBLE_GAP: f32 = 8.0;
/// The expanded island's width.
pub const EXPANDED_W: f32 = 380.0;
/// Distance from the screen edge (or the taskbar) it hangs from.
pub const EDGE_GAP: f32 = 8.0;

/// What the island shows. The order is priority: earlier leads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Kind {
    /// An alarm or a timer that has gone off.
    Alarm,
    /// Volume or brightness changing, or a short note ("Copied #1A73E8").
    Osd,
    /// A new notification.
    Notification,
    /// The screen is being recorded.
    Recording,
    /// An app is using the microphone or the camera.
    Privacy,
    /// A timer counting down.
    Timer,
    /// A focus session.
    Focus,
    /// The stopwatch.
    Stopwatch,
    /// Files being copied or moved.
    Transfer,
    /// The download manager at work.
    Download,
    /// Music or video playing.
    Media,
    /// Plugged in or unplugged.
    Power,
    /// A Bluetooth device connected or gone.
    Device,
    /// Keep awake is on.
    Awake,
}

pub const ALL: [Kind; 14] = [
    Kind::Alarm,
    Kind::Osd,
    Kind::Notification,
    Kind::Recording,
    Kind::Privacy,
    Kind::Timer,
    Kind::Focus,
    Kind::Stopwatch,
    Kind::Transfer,
    Kind::Download,
    Kind::Media,
    Kind::Power,
    Kind::Device,
    Kind::Awake,
];

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Alarm => tr("Alarm"),
            Kind::Osd => tr("Volume"),
            Kind::Notification => tr("Notification"),
            Kind::Recording => tr("Recording"),
            Kind::Privacy => tr("Microphone or camera"),
            Kind::Timer => tr("Timer"),
            Kind::Focus => tr("Focus"),
            Kind::Stopwatch => tr("Stopwatch"),
            Kind::Transfer => tr("Copying"),
            Kind::Download => tr("Downloading"),
            Kind::Media => tr("Now playing"),
            Kind::Power => tr("Power"),
            Kind::Device => tr("Bluetooth"),
            Kind::Awake => tr("Keep awake"),
        }
    }

    /// How long a passing activity stays (`None`: until it is ended).
    pub fn lasts(self) -> Option<f64> {
        match self {
            Kind::Osd => Some(1.8),
            Kind::Notification => Some(6.0),
            Kind::Power | Kind::Device => Some(3.5),
            _ => None,
        }
    }

    /// Opens the island wide on its own when it starts (a banner), then
    /// shrinks back.
    pub fn banner(self) -> bool {
        matches!(self, Kind::Alarm | Kind::Osd | Kind::Notification | Kind::Power | Kind::Device)
    }

    /// The compact island's width for this activity.
    pub fn compact_w(self) -> f32 {
        match self {
            Kind::Media => 300.0,
            Kind::Transfer | Kind::Download => 260.0,
            Kind::Timer | Kind::Focus | Kind::Stopwatch | Kind::Alarm => 220.0,
            Kind::Recording | Kind::Awake => 200.0,
            Kind::Privacy => 168.0,
            Kind::Osd | Kind::Notification | Kind::Power | Kind::Device => 240.0,
        }
    }

    /// The expanded island's height for this activity.
    pub fn expanded_h(self) -> f32 {
        match self {
            Kind::Media => 176.0,
            Kind::Notification => 124.0,
            Kind::Alarm => 132.0,
            Kind::Timer => 100.0,
            Kind::Stopwatch => 140.0,
            Kind::Focus => 120.0,
            Kind::Transfer | Kind::Download => 116.0,
            Kind::Recording | Kind::Awake => 100.0,
            Kind::Privacy => 88.0,
            Kind::Power | Kind::Device => 72.0,
            Kind::Osd => 60.0,
        }
    }

    /// The expanded island's width (a slim one for quick notes).
    pub fn expanded_w(self) -> f32 {
        match self {
            Kind::Osd => 320.0,
            Kind::Power | Kind::Device | Kind::Privacy => 340.0,
            _ => EXPANDED_W,
        }
    }
}

/// A live activity.
#[derive(Debug, Clone, PartialEq)]
pub struct Activity {
    pub kind: Kind,
    pub since: f64,
    /// When a passing one goes.
    pub until: Option<f64>,
}

/// The island's form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Form {
    Hidden,
    Pill,
    Compact,
    /// The compact island and a bubble for the second activity.
    Split,
    Expanded,
}

/// The shape the island takes, from what is live.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shape {
    pub form: Form,
    pub primary: Option<Kind>,
    pub secondary: Option<Kind>,
    /// The main body's size (the bubble is apart).
    pub w: f32,
    pub h: f32,
}

impl Shape {
    pub const HIDDEN: Shape = Shape { form: Form::Hidden, primary: None, secondary: None, w: PILL_W * 0.6, h: PILL_H * 0.6 };

    /// Corner radius: a pill when short, a rounded card when tall.
    pub fn radius(&self) -> f32 {
        if self.h <= COMPACT_H + 0.5 {
            self.h / 2.0
        } else {
            28.0_f32.min(self.h / 2.0)
        }
    }

    /// The whole width, the bubble and its gap included.
    pub fn full_w(&self) -> f32 {
        if self.form == Form::Split {
            self.w + BUBBLE_GAP + BUBBLE
        } else {
            self.w
        }
    }
}

/// Whether the island stays as a pill when there is nothing to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Idle {
    /// A pill when docked in the taskbar; hidden at the screen's edges.
    #[default]
    Auto,
    Hide,
    Pill,
}

/// Where the island sits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Placement {
    /// Hanging from the top of the screen, in the middle.
    #[default]
    Top,
    /// Standing on the bottom of the work area, above the taskbar.
    Bottom,
    /// In the taskbar, growing out of it.
    Taskbar,
}

impl Placement {
    pub fn name(self) -> &'static str {
        match self {
            Placement::Top => "top",
            Placement::Bottom => "bottom",
            Placement::Taskbar => "taskbar",
        }
    }
}

impl Idle {
    /// Whether it stays as a pill at `placement`.
    pub fn stays(self, placement: Placement) -> bool {
        match self {
            Idle::Auto => placement == Placement::Taskbar,
            Idle::Hide => false,
            Idle::Pill => true,
        }
    }

    /// Its name in the config file.
    pub fn name(self) -> &'static str {
        match self {
            Idle::Auto => "auto",
            Idle::Hide => "hide",
            Idle::Pill => "pill",
        }
    }
}

/// The edge the island hangs from: it grows away from it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Anchor {
    Top,
    Bottom,
}

/// Where the island is fixed: its centre line and the edge it hangs from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Dock {
    pub cx: f32,
    /// The anchored side's y: the top of the island for `Anchor::Top`,
    /// its bottom for `Anchor::Bottom`.
    pub edge: f32,
    pub anchor: Anchor,
}

/// The screen around the island: the monitor, its work area, and the
/// taskbar's rect when it is at the top or bottom (with `top` true at the
/// top), all in one coordinate space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Screen {
    pub monitor: Rect,
    pub work: Rect,
    pub taskbar: Option<(Rect, bool)>,
}

/// Where the island docks for `placement`; `slot` is the taskbar's free
/// centre line for it (else the taskbar's middle). A taskbar at a side
/// can't hold it: it goes to the top.
pub fn dock(placement: Placement, s: &Screen, slot: Option<f32>) -> Dock {
    let cx = s.work.x + s.work.w / 2.0;
    match (placement, s.taskbar) {
        (Placement::Taskbar, Some((tb, top))) => {
            let inset = ((tb.h - COMPACT_H) / 2.0).max(0.0);
            let cx = slot.unwrap_or(tb.x + tb.w / 2.0);
            if top {
                Dock { cx, edge: tb.y + inset, anchor: Anchor::Top }
            } else {
                Dock { cx, edge: tb.bottom() - inset, anchor: Anchor::Bottom }
            }
        }
        (Placement::Bottom, _) => Dock { cx, edge: s.work.bottom() - EDGE_GAP, anchor: Anchor::Bottom },
        _ => Dock { cx, edge: s.work.y + EDGE_GAP, anchor: Anchor::Top },
    }
}

/// The main body's rect and the bubble's, for `shape` at `dock`.
pub fn frame(shape: &Shape, dock: Dock) -> (Rect, Option<Rect>) {
    let full = shape.full_w();
    let x = dock.cx - full / 2.0;
    let y = match dock.anchor {
        Anchor::Top => dock.edge,
        Anchor::Bottom => dock.edge - shape.h,
    };
    let main = Rect::new(x, y, shape.w, shape.h);
    let bubble = (shape.form == Form::Split).then(|| {
        let by = match dock.anchor {
            Anchor::Top => dock.edge,
            Anchor::Bottom => dock.edge - BUBBLE,
        };
        Rect::new(x + shape.w + BUBBLE_GAP, by, BUBBLE, BUBBLE)
    });
    (main, bubble)
}

/// The largest rect the island can take at `dock`: its window's size, so
/// morphing never moves the window.
pub fn envelope(dock: Dock) -> Rect {
    let w = EXPANDED_W.max(Kind::Media.compact_w() + BUBBLE_GAP + BUBBLE) + 24.0;
    let h = ALL.iter().map(|k| k.expanded_h()).fold(0.0, f32::max) + 16.0;
    let y = match dock.anchor {
        Anchor::Top => dock.edge - 8.0,
        Anchor::Bottom => dock.edge - h + 8.0,
    };
    Rect::new(dock.cx - w / 2.0, y, w, h)
}

/// Where a dragged island lands: over the taskbar docks it there, the top
/// half of the screen hangs it from the top, the bottom half stands it on
/// the bottom.
pub fn drop_placement(y: f32, s: &Screen) -> Placement {
    if let Some((tb, _)) = s.taskbar {
        if y >= tb.y && y <= tb.bottom() {
            return Placement::Taskbar;
        }
    }
    if y < s.monitor.y + s.monitor.h / 2.0 {
        Placement::Top
    } else {
        Placement::Bottom
    }
}

/// What is live, and which one is open.
#[derive(Debug, Clone, Default)]
pub struct Island {
    acts: Vec<Activity>,
    /// Opened by the person (a click): stays until closed or it ends.
    open: Option<Kind>,
    /// Opened by itself as it started: until this time.
    banner: Option<(Kind, f64)>,
    /// Banners that came while a higher one showed, to show after it.
    waiting: Vec<Kind>,
}

impl Island {
    pub fn acts(&self) -> &[Activity] {
        &self.acts
    }

    pub fn has(&self, kind: Kind) -> bool {
        self.acts.iter().any(|a| a.kind == kind)
    }

    /// Start `kind`, or refresh it (a passing one stays its time again).
    /// A banner kind opens the island for a moment, unless something the
    /// person opened is showing. Returns true when it is new.
    pub fn start(&mut self, kind: Kind, now: f64) -> bool {
        let until = kind.lasts().map(|d| now + d);
        let new = match self.acts.iter_mut().find(|a| a.kind == kind) {
            Some(a) => {
                a.until = until;
                false
            }
            None => {
                self.acts.push(Activity { kind, since: now, until });
                self.acts.sort_by_key(|a| a.kind);
                true
            }
        };
        if kind.banner() && self.open.is_none() {
            let secs = kind.lasts().unwrap_or(6.0);
            // A lower banner doesn't push away a higher one still showing:
            // it waits for it.
            if self.banner.is_none_or(|(b, t)| t <= now || kind <= b) {
                if let Some((b, _)) = self.banner.filter(|&(b, t)| t > now && b != kind) {
                    self.wait(b);
                }
                self.waiting.retain(|&k| k != kind);
                self.banner = Some((kind, now + secs));
            } else {
                self.wait(kind);
            }
        }
        new
    }

    /// End `kind`. Returns true when it was live.
    pub fn end(&mut self, kind: Kind) -> bool {
        let before = self.acts.len();
        self.acts.retain(|a| a.kind != kind);
        if self.open == Some(kind) {
            self.open = None;
        }
        if self.banner.is_some_and(|(b, _)| b == kind) {
            self.banner = None;
        }
        self.waiting.retain(|&k| k != kind);
        self.acts.len() != before
    }

    fn wait(&mut self, kind: Kind) {
        if !self.waiting.contains(&kind) {
            self.waiting.push(kind);
        }
    }

    /// The highest banner that waited and is still live gets its turn,
    /// for its whole time.
    fn next_banner(&mut self, now: f64) {
        if self.banner.is_some() || self.open.is_some() {
            return;
        }
        let acts = &self.acts;
        self.waiting.retain(|k| acts.iter().any(|a| a.kind == *k));
        let Some(&kind) = self.waiting.iter().min() else { return };
        self.waiting.retain(|&k| k != kind);
        let secs = kind.lasts().unwrap_or(6.0);
        if let Some(a) = self.acts.iter_mut().find(|a| a.kind == kind) {
            a.until = a.until.map(|u| u.max(now + secs));
        }
        self.banner = Some((kind, now + secs));
    }

    /// Drop what has had its time. Returns true when anything changed.
    pub fn tick(&mut self, now: f64) -> bool {
        let before = (self.acts.len(), self.banner);
        let gone: Vec<Kind> = self.acts.iter().filter(|a| a.until.is_some_and(|u| u <= now)).map(|a| a.kind).collect();
        for k in gone {
            self.end(k);
        }
        if self.banner.is_some_and(|(_, t)| t <= now) {
            self.banner = None;
        }
        self.next_banner(now);
        before != (self.acts.len(), self.banner)
    }

    /// The next time something has its time (to wake up then).
    pub fn next_deadline(&self) -> Option<f64> {
        self.acts.iter().filter_map(|a| a.until).chain(self.banner.map(|b| b.1)).reduce(f64::min)
    }

    /// Open `kind` wide (a click), or close it (`None`).
    pub fn open(&mut self, kind: Option<Kind>) {
        self.open = kind.filter(|k| self.has(*k));
        if self.open.is_some() {
            self.banner = None;
            self.waiting.clear();
        }
    }

    /// The kind open wide, by the person or as a banner.
    pub fn opened(&self, now: f64) -> Option<Kind> {
        self.open.or(self.banner.filter(|b| b.1 > now).map(|b| b.0)).filter(|k| self.has(*k))
    }

    /// Whether the person opened it (rather than a banner).
    pub fn opened_by_person(&self) -> bool {
        self.open.is_some()
    }

    /// The activities that stay (not passing ones), leading first.
    fn lasting(&self) -> impl Iterator<Item = Kind> + '_ {
        self.acts.iter().filter(|a| a.until.is_none()).map(|a| a.kind)
    }

    /// The shape for now: open wide, else the leading lasting activity
    /// (with a bubble for the next), else the resting pill or nothing.
    pub fn shape(&self, now: f64, stays: bool) -> Shape {
        if let Some(k) = self.opened(now) {
            return Shape { form: Form::Expanded, primary: Some(k), secondary: None, w: k.expanded_w(), h: k.expanded_h() };
        }
        let mut lasting = self.lasting();
        match (lasting.next(), lasting.next()) {
            (Some(a), b) => Shape {
                form: if b.is_some() { Form::Split } else { Form::Compact },
                primary: Some(a),
                secondary: b,
                w: a.compact_w(),
                h: COMPACT_H,
            },
            (None, _) if stays => Shape { form: Form::Pill, primary: None, secondary: None, w: PILL_W, h: PILL_H },
            (None, _) => Shape::HIDDEN,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen() -> Screen {
        Screen {
            monitor: Rect::new(0.0, 0.0, 1920.0, 1080.0),
            work: Rect::new(0.0, 0.0, 1920.0, 1032.0),
            taskbar: Some((Rect::new(0.0, 1032.0, 1920.0, 48.0), false)),
        }
    }

    #[test]
    fn priority_and_shapes() {
        let mut i = Island::default();
        assert_eq!(i.shape(0.0, false).form, Form::Hidden);
        assert_eq!(i.shape(0.0, true).form, Form::Pill);
        i.start(Kind::Media, 0.0);
        let s = i.shape(0.0, false);
        assert_eq!((s.form, s.primary), (Form::Compact, Some(Kind::Media)));
        i.start(Kind::Timer, 1.0);
        let s = i.shape(1.0, false);
        assert_eq!((s.form, s.primary, s.secondary), (Form::Split, Some(Kind::Timer), Some(Kind::Media)));
        assert!(s.full_w() > s.w);
        i.end(Kind::Timer);
        assert_eq!(i.shape(2.0, false).primary, Some(Kind::Media));
    }

    #[test]
    fn banners_pass() {
        let mut i = Island::default();
        i.start(Kind::Media, 0.0);
        assert!(i.start(Kind::Osd, 10.0));
        let s = i.shape(10.0, false);
        assert_eq!((s.form, s.primary), (Form::Expanded, Some(Kind::Osd)));
        // Pressing again keeps it: no second activity, a later end.
        assert!(!i.start(Kind::Osd, 11.0));
        assert_eq!(i.acts().len(), 2);
        assert!(!i.tick(12.0));
        assert_eq!(i.next_deadline(), Some(11.0 + 1.8));
        assert!(i.tick(13.0));
        assert!(!i.has(Kind::Osd));
        assert_eq!(i.shape(13.0, false).form, Form::Compact);
    }

    #[test]
    fn lower_banner_waits_for_higher() {
        let mut i = Island::default();
        i.start(Kind::Notification, 0.0);
        i.start(Kind::Device, 1.0);
        assert_eq!(i.opened(1.0), Some(Kind::Notification));
        i.start(Kind::Osd, 2.0);
        assert_eq!(i.opened(2.0), Some(Kind::Osd));
    }

    #[test]
    fn waiting_banner_shows_after() {
        // A notification while the volume shows: it opens once the volume
        // is done, for its whole time.
        let mut i = Island::default();
        i.start(Kind::Osd, 0.0);
        i.start(Kind::Notification, 1.0);
        assert_eq!(i.opened(1.0), Some(Kind::Osd));
        assert!(i.tick(1.9));
        assert_eq!(i.opened(1.9), Some(Kind::Notification));
        assert!(!i.tick(7.5), "it keeps its six seconds");
        assert_eq!(i.opened(7.5), Some(Kind::Notification));
        assert!(i.tick(8.0));
        assert_eq!(i.opened(8.0), None);
        // The notification pushed away by the volume shows again after it.
        let mut i = Island::default();
        i.start(Kind::Notification, 0.0);
        i.start(Kind::Osd, 1.0);
        assert_eq!(i.opened(1.0), Some(Kind::Osd));
        i.tick(2.8);
        assert_eq!(i.opened(2.8), Some(Kind::Notification));
        // One gone before its turn doesn't show.
        let mut i = Island::default();
        i.start(Kind::Osd, 0.0);
        i.start(Kind::Device, 0.5);
        i.end(Kind::Device);
        i.tick(1.8);
        assert_eq!(i.opened(1.8), None);
    }

    #[test]
    fn person_opens_and_closes() {
        let mut i = Island::default();
        i.open(Some(Kind::Media));
        assert_eq!(i.opened(0.0), None, "only what is live opens");
        i.start(Kind::Media, 0.0);
        i.open(Some(Kind::Media));
        assert!(i.opened_by_person());
        // A banner doesn't take over what the person opened.
        i.start(Kind::Device, 1.0);
        assert_eq!(i.opened(1.0), Some(Kind::Media));
        // Closed again: the device note, passing, never banners over it.
        i.open(None);
        assert_eq!(i.shape(1.5, false).form, Form::Compact);
    }

    #[test]
    fn docks_and_frames() {
        let s = screen();
        let top = dock(Placement::Top, &s, None);
        assert_eq!((top.cx, top.edge, top.anchor), (960.0, EDGE_GAP, Anchor::Top));
        let bottom = dock(Placement::Bottom, &s, None);
        assert_eq!(bottom.anchor, Anchor::Bottom);
        assert!(bottom.edge <= s.work.bottom());
        let tb = dock(Placement::Taskbar, &s, Some(1300.0));
        assert_eq!(tb.cx, 1300.0);
        assert!((tb.edge - (1080.0 - 6.0)).abs() < 0.01);
        let compact = Shape { form: Form::Compact, primary: Some(Kind::Timer), secondary: None, w: 220.0, h: COMPACT_H };
        let (r, _) = frame(&compact, tb);
        assert!(r.y >= 1032.0 && r.bottom() <= 1080.0, "a compact island fits in the taskbar: {r:?}");
        let split = Shape { form: Form::Split, secondary: Some(Kind::Media), ..compact };
        let (m, b) = frame(&split, top);
        let b = b.unwrap();
        assert!((m.x + split.full_w() / 2.0 - 960.0).abs() < 0.01 && b.x > m.right());
        // Every shape fits its envelope.
        for d in [top, bottom, tb] {
            let env = envelope(d);
            for k in ALL {
                let e = Shape { form: Form::Expanded, primary: Some(k), secondary: None, w: k.expanded_w(), h: k.expanded_h() };
                let (r, _) = frame(&e, d);
                assert!(env.x <= r.x && env.right() >= r.right() && env.y <= r.y && env.bottom() >= r.bottom(), "{k:?} at {d:?}");
            }
            let (m, b) = frame(&split, d);
            assert!(env.x <= m.x && env.right() >= b.unwrap().right());
        }
        // A side taskbar sends a taskbar island to the top.
        let side = Screen { taskbar: None, ..s };
        assert_eq!(dock(Placement::Taskbar, &side, None).anchor, Anchor::Top);
    }

    #[test]
    fn drops() {
        let s = screen();
        assert_eq!(drop_placement(1050.0, &s), Placement::Taskbar);
        assert_eq!(drop_placement(100.0, &s), Placement::Top);
        assert_eq!(drop_placement(800.0, &s), Placement::Bottom);
    }

    #[test]
    fn radius() {
        let c = Shape { form: Form::Compact, primary: None, secondary: None, w: 200.0, h: COMPACT_H };
        assert_eq!(c.radius(), COMPACT_H / 2.0);
        let e = Shape { h: 176.0, form: Form::Expanded, ..c };
        assert_eq!(e.radius(), 28.0);
    }
}
