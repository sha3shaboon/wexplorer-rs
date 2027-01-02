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

/// The resting sliver, when there is nothing to show and it stays: barely
/// there until the pointer comes to it.
pub const PILL_W: f32 = 96.0;
pub const PILL_H: f32 = 10.0;
/// The glance pill: the time, the weather and what is next.
pub const GLANCE_W: f32 = 300.0;
/// The glance opened into a card (a click on the glance).
pub const CARD_W: f32 = 360.0;
pub const CARD_H: f32 = 152.0;
/// Live status: several activities side by side, at most this many.
pub const STRIP_MAX: usize = 3;
/// Between the parts of the strip (and between capsules).
pub const STRIP_GAP: f32 = 8.0;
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
    /// A prayer's time has come (or is near).
    Prayer,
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

pub const ALL: [Kind; 15] = [
    Kind::Alarm,
    Kind::Osd,
    Kind::Notification,
    Kind::Prayer,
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
            Kind::Prayer => tr("Prayer time"),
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
            Kind::Prayer => Some(30.0),
            Kind::Power | Kind::Device => Some(3.5),
            _ => None,
        }
    }

    /// Opens the island wide on its own when it starts (a banner), then
    /// shrinks back.
    pub fn banner(self) -> bool {
        matches!(self, Kind::Alarm | Kind::Osd | Kind::Notification | Kind::Prayer | Kind::Power | Kind::Device)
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
            Kind::Prayer => 250.0,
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
            Kind::Power | Kind::Device | Kind::Prayer => 72.0,
            Kind::Osd => 60.0,
        }
    }

    /// Its part of the live strip.
    pub fn strip_w(self) -> f32 {
        match self {
            Kind::Media => 208.0,
            Kind::Transfer | Kind::Download => 156.0,
            Kind::Timer | Kind::Focus | Kind::Stopwatch | Kind::Alarm => 132.0,
            Kind::Recording | Kind::Awake => 128.0,
            _ => 112.0,
        }
    }

    /// The expanded island's width (a slim one for quick notes).
    pub fn expanded_w(self) -> f32 {
        match self {
            Kind::Osd => 320.0,
            Kind::Power | Kind::Device | Kind::Privacy => 340.0,
            Kind::Prayer => 360.0,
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
    /// The resting sliver.
    Pill,
    /// The time, the weather and what is next, with nothing live.
    Glance,
    /// The glance opened into a card.
    Card,
    /// The glance opened into the hub's pages (M35).
    Hub,
    /// Files dragged over: the drop targets.
    Drop,
    Compact,
    /// The compact island and a bubble for the second activity.
    Split,
    /// Live status: up to [`STRIP_MAX`] activities side by side.
    Strip,
    Expanded,
}

/// The shape the island takes, from what is live.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shape {
    pub form: Form,
    pub primary: Option<Kind>,
    pub secondary: Option<Kind>,
    /// The strip's third activity.
    pub third: Option<Kind>,
    /// The main body's size (the bubble is apart).
    pub w: f32,
    pub h: f32,
}

impl Shape {
    pub const HIDDEN: Shape = Shape { form: Form::Hidden, primary: None, secondary: None, third: None, w: PILL_W * 0.6, h: PILL_H * 0.6 };

    /// The activities it shows, leading first.
    pub fn kinds(&self) -> impl Iterator<Item = Kind> {
        [self.primary, self.secondary, self.third].into_iter().flatten()
    }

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

/// What the island is with nothing to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Idle {
    /// A sliver when docked in the taskbar; hidden at the screen's edges.
    #[default]
    Auto,
    Hide,
    /// Barely there: a thin sliver that grows into the glance when the
    /// pointer comes to it.
    #[serde(alias = "pill")]
    Sliver,
    /// The time, the weather and what is next; a click opens a card.
    Glance,
    /// The glance, and every activity side by side while several run.
    Live,
}

/// How the island looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Look {
    /// Black liquid glass whose rim glows in the colour of what plays.
    #[default]
    Liquid,
    /// A light frosted pill, tinted by the wallpaper.
    Frost,
    /// A capsule for each thing, splitting apart and merging back.
    Capsules,
}

impl Look {
    pub const ALL: [Look; 3] = [Look::Liquid, Look::Frost, Look::Capsules];

    pub fn name(self) -> &'static str {
        match self {
            Look::Liquid => "liquid",
            Look::Frost => "frost",
            Look::Capsules => "capsules",
        }
    }
}

/// What the island rests as when nothing lasting is live.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rest {
    Hidden,
    Sliver,
    Glance,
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
    pub const ALL: [Idle; 5] = [Idle::Auto, Idle::Hide, Idle::Sliver, Idle::Glance, Idle::Live];

    /// Whether it stays on screen at `placement` with nothing to show.
    pub fn stays(self, placement: Placement) -> bool {
        self.rest(placement, false) != Rest::Hidden
    }

    /// What it rests as at `placement`; a sliver pointed at shows the glance.
    pub fn rest(self, placement: Placement, pointed: bool) -> Rest {
        let sliver = if pointed { Rest::Glance } else { Rest::Sliver };
        match self {
            Idle::Auto if placement == Placement::Taskbar => sliver,
            Idle::Auto | Idle::Hide => Rest::Hidden,
            Idle::Sliver => sliver,
            Idle::Glance | Idle::Live => Rest::Glance,
        }
    }

    /// Several activities side by side (else the leader and a bubble).
    pub fn strip(self) -> bool {
        self == Idle::Live
    }

    /// Its name in the config file.
    pub fn name(self) -> &'static str {
        match self {
            Idle::Auto => "auto",
            Idle::Hide => "hide",
            Idle::Sliver => "sliver",
            Idle::Glance => "glance",
            Idle::Live => "live",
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
/// `big` is the largest hub or drop size it may take, when those are on.
pub fn envelope(dock: Dock, big: Option<(f32, f32)>) -> Rect {
    let strip = strip_width([Kind::Media, Kind::Download, Kind::Transfer].into_iter());
    let (bw, bh) = big.unwrap_or((0.0, 0.0));
    let w = EXPANDED_W.max(Kind::Media.compact_w() + BUBBLE_GAP + BUBBLE).max(strip).max(CARD_W).max(bw) + 24.0;
    let h = ALL.iter().map(|k| k.expanded_h()).fold(0.0, f32::max).max(bh) + 16.0;
    let y = match dock.anchor {
        Anchor::Top => dock.edge - 8.0,
        Anchor::Bottom => dock.edge - h + 8.0,
    };
    Rect::new(dock.cx - w / 2.0, y, w, h)
}

/// The strip's width for these activities (at most [`STRIP_MAX`]).
pub fn strip_width(kinds: impl Iterator<Item = Kind>) -> f32 {
    let (mut w, mut n) = (0.0, 0);
    for k in kinds.take(STRIP_MAX) {
        w += k.strip_w();
        n += 1;
    }
    w + STRIP_GAP * (n.max(1) - 1) as f32
}

/// Each activity's part of a strip whose body is `main`, left to right.
pub fn segments(shape: &Shape, main: Rect) -> Vec<(Kind, Rect)> {
    if shape.form != Form::Strip {
        return shape.primary.map(|k| vec![(k, main)]).unwrap_or_default();
    }
    let mut x = main.x;
    shape
        .kinds()
        .map(|k| {
            let r = Rect::new(x, main.y, k.strip_w(), main.h);
            x += k.strip_w() + STRIP_GAP;
            (k, r)
        })
        .collect()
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
    /// The glance is open as a card.
    card: bool,
    /// Banners that came while a higher one showed, to show after it.
    waiting: Vec<Kind>,
    /// The hub is open, at this size (the page it shows sets it).
    hub: Option<(f32, f32)>,
    /// Files are dragged over: the drop targets, at this size.
    drop: Option<(f32, f32)>,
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
        if kind.banner() && self.open.is_none() && (self.hub.is_none() || kind == Kind::Alarm) {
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

    /// Open the glance into a card, or close it.
    pub fn open_card(&mut self, on: bool) {
        self.card = on;
    }

    pub fn card_open(&self) -> bool {
        self.card
    }

    /// Open the hub at `size` (or resize it to a page's), or close it.
    pub fn open_hub(&mut self, size: Option<(f32, f32)>) {
        self.hub = size;
        if size.is_some() {
            self.card = false;
            self.open = None;
            self.banner = None;
        }
    }

    pub fn hub_open(&self) -> bool {
        self.hub.is_some()
    }

    /// Show the drop targets at `size` while files are dragged over, or
    /// put them away.
    pub fn set_drop(&mut self, size: Option<(f32, f32)>) {
        self.drop = size;
    }

    pub fn dropping(&self) -> bool {
        self.drop.is_some()
    }

    /// Open `kind` wide (a click), or close it (`None`).
    pub fn open(&mut self, kind: Option<Kind>) {
        self.card = false;
        if kind.is_some() {
            self.hub = None;
        }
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
    /// (with a bubble for the next), else the resting sliver or nothing.
    pub fn shape(&self, now: f64, stays: bool) -> Shape {
        self.shape_as(now, if stays { Rest::Sliver } else { Rest::Hidden }, false)
    }

    /// The shape for now, resting as `rest` with nothing lasting live;
    /// `strip` puts several activities side by side.
    pub fn shape_as(&self, now: f64, rest: Rest, strip: bool) -> Shape {
        let none = Shape { form: Form::Hidden, primary: None, secondary: None, third: None, w: 0.0, h: 0.0 };
        // Files on their way to it come first, then a ringing alarm, then
        // the pages the person opened.
        if let Some((w, h)) = self.drop {
            return Shape { form: Form::Drop, w, h, ..none };
        }
        if let Some((w, h)) = self.hub.filter(|_| self.opened(now) != Some(Kind::Alarm)) {
            return Shape { form: Form::Hub, w, h, ..none };
        }
        if let Some(k) = self.opened(now) {
            return Shape { form: Form::Expanded, primary: Some(k), w: k.expanded_w(), h: k.expanded_h(), ..none };
        }
        let lasting: Vec<Kind> = self.lasting().take(STRIP_MAX).collect();
        match lasting.as_slice() {
            [a, b, ..] if strip => Shape {
                form: Form::Strip,
                primary: Some(*a),
                secondary: Some(*b),
                third: lasting.get(2).copied(),
                w: strip_width(lasting.iter().copied()),
                h: COMPACT_H,
            },
            [a, rest @ ..] => Shape {
                form: if rest.is_empty() { Form::Compact } else { Form::Split },
                primary: Some(*a),
                secondary: rest.first().copied(),
                w: a.compact_w(),
                h: COMPACT_H,
                ..none
            },
            [] if rest != Rest::Hidden && self.card => Shape { form: Form::Card, w: CARD_W, h: CARD_H, ..none },
            [] => match rest {
                Rest::Glance => Shape { form: Form::Glance, w: GLANCE_W, h: COMPACT_H, ..none },
                Rest::Sliver => Shape { form: Form::Pill, w: PILL_W, h: PILL_H, ..none },
                Rest::Hidden => Shape::HIDDEN,
            },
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
    fn hub_and_drop_take_over() {
        let mut i = Island::default();
        i.start(Kind::Media, 0.0);
        i.open_hub(Some((540.0, 200.0)));
        let s = i.shape_as(1.0, Rest::Glance, false);
        assert_eq!((s.form, s.w, s.h), (Form::Hub, 540.0, 200.0));
        // A notification waits (no banner over the pages); an alarm shows.
        i.start(Kind::Notification, 1.0);
        assert_eq!(i.shape_as(1.0, Rest::Glance, false).form, Form::Hub);
        i.start(Kind::Alarm, 2.0);
        assert_eq!(i.shape_as(2.0, Rest::Glance, false).primary, Some(Kind::Alarm));
        i.end(Kind::Alarm);
        assert_eq!(i.shape_as(3.0, Rest::Glance, false).form, Form::Hub);
        // Files dragged over come before everything, then it goes back.
        i.set_drop(Some((590.0, 104.0)));
        assert_eq!(i.shape_as(3.0, Rest::Glance, false).form, Form::Drop);
        i.set_drop(None);
        assert_eq!(i.shape_as(3.0, Rest::Glance, false).form, Form::Hub);
        // Opening an activity closes the pages.
        i.open(Some(Kind::Media));
        assert!(!i.hub_open());
        assert_eq!(i.shape_as(3.0, Rest::Glance, false).form, Form::Expanded);
        // The window is big enough for the largest hub.
        let d = dock(Placement::Top, &screen(), None);
        let env = envelope(d, Some((640.0, 260.0)));
        assert!(env.w >= 640.0 && env.h >= 260.0);
        // A prayer's banner passes.
        assert!(Kind::Prayer.banner() && Kind::Prayer.lasts().is_some());
    }

    #[test]
    fn idle_modes_and_live_status() {
        let mut i = Island::default();
        let top = Placement::Top;
        // Nothing live: each idle mode rests as itself.
        assert_eq!(i.shape_as(0.0, Idle::Hide.rest(top, false), false).form, Form::Hidden);
        assert_eq!(i.shape_as(0.0, Idle::Auto.rest(top, false), false).form, Form::Hidden);
        assert_eq!(i.shape_as(0.0, Idle::Auto.rest(Placement::Taskbar, false), false).form, Form::Pill);
        let sliver = i.shape_as(0.0, Idle::Sliver.rest(top, false), false);
        assert_eq!((sliver.form, sliver.h), (Form::Pill, PILL_H));
        assert!(sliver.h < 12.0, "barely there");
        // Pointed at, the sliver grows into the glance.
        assert_eq!(i.shape_as(0.0, Idle::Sliver.rest(top, true), false).form, Form::Glance);
        let glance = i.shape_as(0.0, Idle::Glance.rest(top, false), false);
        assert_eq!((glance.form, glance.w), (Form::Glance, GLANCE_W));
        assert!(Idle::Glance.stays(top) && Idle::Live.stays(top) && !Idle::Hide.stays(Placement::Taskbar));
        // A click opens the glance into a card; anything opened wide closes it.
        i.open_card(true);
        assert_eq!(i.shape_as(0.0, Rest::Glance, false).form, Form::Card);
        assert_eq!(i.shape_as(0.0, Rest::Hidden, false).form, Form::Hidden, "no card when it hides");
        i.start(Kind::Media, 0.0);
        assert_eq!(i.shape_as(0.0, Rest::Glance, false).form, Form::Compact, "an activity comes first");
        i.open(None);
        assert!(!i.card_open());
        // Live status: several activities side by side, at most three.
        i.start(Kind::Timer, 1.0);
        i.start(Kind::Download, 2.0);
        i.start(Kind::Awake, 3.0);
        let s = i.shape_as(3.0, Rest::Glance, Idle::Live.strip());
        assert_eq!(s.form, Form::Strip);
        assert_eq!(s.kinds().collect::<Vec<_>>(), [Kind::Timer, Kind::Download, Kind::Media]);
        assert_eq!(s.w, Kind::Timer.strip_w() + Kind::Download.strip_w() + Kind::Media.strip_w() + 2.0 * STRIP_GAP);
        let main = Rect::new(100.0, 8.0, s.w, s.h);
        let seg = segments(&s, main);
        assert_eq!(seg.len(), 3);
        assert_eq!(seg[0].1.x, 100.0);
        assert!((seg[2].1.right() - main.right()).abs() < 0.01);
        // The window is big enough for the widest strip and the card.
        let env = envelope(dock(Placement::Top, &screen(), None), None);
        assert!(env.w >= s.w && env.w >= CARD_W && env.h >= CARD_H);
        // Without live status, the leader and a bubble as before.
        assert_eq!(i.shape_as(3.0, Rest::Glance, false).form, Form::Split);
        // The old "pill" setting reads as the sliver.
        #[derive(serde::Deserialize)]
        struct C {
            idle: Idle,
        }
        let c: C = toml::from_str("idle = \"pill\"").unwrap();
        assert_eq!(c.idle, Idle::Sliver);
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
        let compact = Shape { form: Form::Compact, primary: Some(Kind::Timer), secondary: None, third: None, w: 220.0, h: COMPACT_H };
        let (r, _) = frame(&compact, tb);
        assert!(r.y >= 1032.0 && r.bottom() <= 1080.0, "a compact island fits in the taskbar: {r:?}");
        let split = Shape { form: Form::Split, secondary: Some(Kind::Media), ..compact };
        let (m, b) = frame(&split, top);
        let b = b.unwrap();
        assert!((m.x + split.full_w() / 2.0 - 960.0).abs() < 0.01 && b.x > m.right());
        // Every shape fits its envelope.
        for d in [top, bottom, tb] {
            let env = envelope(d, None);
            for k in ALL {
                let e =
                    Shape { form: Form::Expanded, primary: Some(k), secondary: None, third: None, w: k.expanded_w(), h: k.expanded_h() };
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
        let c = Shape { form: Form::Compact, primary: None, secondary: None, third: None, w: 200.0, h: COMPACT_H };
        assert_eq!(c.radius(), COMPACT_H / 2.0);
        let e = Shape { h: 176.0, form: Form::Expanded, ..c };
        assert_eq!(e.radius(), 28.0);
    }
}
