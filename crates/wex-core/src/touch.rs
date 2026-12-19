//! Touch gestures, from raw contacts (finger down, moved, up, in DIPs and
//! seconds) to what they mean: a tap, a double tap, a long press, a pan
//! along one axis that may end in a fling, or a two-finger pinch. The
//! Windows layer feeds it `WM_POINTER*` messages; nothing here knows about
//! windows, so it is tested on any platform.

use std::collections::VecDeque;

use crate::geom::Point;

/// How far (DIPs) a finger may wander and still tap or long-press.
pub const SLOP: f32 = 10.0;
/// How long (s) a finger held still takes to become a long press.
pub const LONG_PRESS: f64 = 0.5;
/// Two taps this close in time (s) and space (DIPs) are a double tap.
pub const DOUBLE_TAP: f64 = 0.3;
pub const DOUBLE_TAP_DIST: f32 = 24.0;
/// Velocity is measured over the last this many seconds of a pan.
const VELOCITY_WINDOW: f64 = 0.1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    Horizontal,
    Vertical,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Gesture {
    /// A finger came down (press feedback; nothing is decided yet).
    Press(Point),
    /// Lifted without moving: a tap (`double` for the second of two).
    Tap {
        at: Point,
        double: bool,
    },
    /// Held still: a long press (the right-click of touch). The lift that
    /// follows is no tap.
    LongPress(Point),
    /// The finger left the slop: a pan along `axis` begins at `at`.
    PanStart {
        at: Point,
        axis: Axis,
    },
    /// It moved by `delta` since the last event (`total` since it went down).
    Pan {
        delta: Point,
        total: Point,
    },
    /// Lifted after a pan, moving at `velocity` (DIPs/s).
    PanEnd {
        velocity: Point,
    },
    /// A second finger came down: a pinch about `center`.
    PinchStart {
        center: Point,
    },
    /// The fingers are `scale` times as far apart as at the start.
    Pinch {
        scale: f32,
        center: Point,
    },
    PinchEnd {
        scale: f32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum State {
    Idle,
    Pressed {
        id: u32,
        start: Point,
        t0: f64,
    },
    LongPressed,
    Panning {
        id: u32,
        start: Point,
        last: Point,
    },
    Pinching {
        start_dist: f32,
        scale: f32,
    },
    /// A gesture ended while fingers are still down: wait for them all.
    Spent,
}

/// One window's touch gestures.
#[derive(Debug, Clone)]
pub struct Recognizer {
    state: State,
    /// Fingers down: id and where.
    contacts: Vec<(u32, Point)>,
    /// The last tap, for double taps.
    last_tap: Option<(Point, f64)>,
    /// Recent pan positions, for the release velocity.
    samples: VecDeque<(f64, Point)>,
}

impl Default for Recognizer {
    fn default() -> Self {
        Self { state: State::Idle, contacts: Vec::new(), last_tap: None, samples: VecDeque::new() }
    }
}

fn dist(a: Point, b: Point) -> f32 {
    ((a.x - b.x).powi(2) + (a.y - b.y).powi(2)).sqrt()
}

fn mid(a: Point, b: Point) -> Point {
    Point::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0)
}

impl Recognizer {
    /// Any finger is down.
    pub fn active(&self) -> bool {
        !self.contacts.is_empty()
    }

    /// A press is waiting to become a long press: when (s) to call [`tick`](Self::tick).
    pub fn long_press_due(&self) -> Option<f64> {
        match self.state {
            State::Pressed { t0, .. } => Some(t0 + LONG_PRESS),
            _ => None,
        }
    }

    fn set_contact(&mut self, id: u32, p: Point) {
        match self.contacts.iter_mut().find(|c| c.0 == id) {
            Some(c) => c.1 = p,
            None => self.contacts.push((id, p)),
        }
    }

    fn pinch_points(&self) -> Option<(Point, Point)> {
        match self.contacts.as_slice() {
            [a, b, ..] => Some((a.1, b.1)),
            _ => None,
        }
    }

    pub fn down(&mut self, id: u32, p: Point, t: f64) -> Vec<Gesture> {
        self.set_contact(id, p);
        match self.state {
            State::Idle => {
                self.state = State::Pressed { id, start: p, t0: t };
                vec![Gesture::Press(p)]
            }
            // A second finger: a pinch (what the first one was doing ends).
            State::Pressed { .. } | State::Panning { .. } => {
                let mut out = Vec::new();
                if matches!(self.state, State::Panning { .. }) {
                    out.push(Gesture::PanEnd { velocity: Point::default() });
                }
                if let Some((a, b)) = self.pinch_points() {
                    self.state = State::Pinching { start_dist: dist(a, b).max(1.0), scale: 1.0 };
                    out.push(Gesture::PinchStart { center: mid(a, b) });
                }
                out
            }
            _ => Vec::new(),
        }
    }

    pub fn moved(&mut self, id: u32, p: Point, t: f64) -> Vec<Gesture> {
        if !self.contacts.iter().any(|c| c.0 == id) {
            return Vec::new();
        }
        self.set_contact(id, p);
        match self.state {
            State::Pressed { id: pid, start, .. } if pid == id && dist(p, start) > SLOP => {
                let (dx, dy) = (p.x - start.x, p.y - start.y);
                let axis = if dx.abs() > dy.abs() { Axis::Horizontal } else { Axis::Vertical };
                self.state = State::Panning { id, start, last: p };
                self.samples.clear();
                self.samples.push_back((t, p));
                let total = Point::new(dx, dy);
                vec![Gesture::PanStart { at: start, axis }, Gesture::Pan { delta: total, total }]
            }
            State::Panning { id: pid, start, last } if pid == id => {
                self.state = State::Panning { id, start, last: p };
                self.samples.push_back((t, p));
                while self.samples.front().is_some_and(|s| t - s.0 > VELOCITY_WINDOW) && self.samples.len() > 2 {
                    self.samples.pop_front();
                }
                vec![Gesture::Pan { delta: Point::new(p.x - last.x, p.y - last.y), total: Point::new(p.x - start.x, p.y - start.y) }]
            }
            State::Pinching { start_dist, .. } => match self.pinch_points() {
                Some((a, b)) => {
                    let scale = dist(a, b) / start_dist;
                    self.state = State::Pinching { start_dist, scale };
                    vec![Gesture::Pinch { scale, center: mid(a, b) }]
                }
                None => Vec::new(),
            },
            _ => Vec::new(),
        }
    }

    pub fn up(&mut self, id: u32, p: Point, t: f64) -> Vec<Gesture> {
        if !self.contacts.iter().any(|c| c.0 == id) {
            return Vec::new();
        }
        self.contacts.retain(|c| c.0 != id);
        let out = match self.state {
            // Held long enough, though no tick came while it was (the lift and
            // the press were read together): a long press after all.
            State::Pressed { id: pid, start, t0 } if pid == id && t - t0 >= LONG_PRESS => {
                self.last_tap = None;
                self.state = State::Spent;
                vec![Gesture::LongPress(start)]
            }
            State::Pressed { id: pid, start, .. } if pid == id => {
                let double = self.last_tap.is_some_and(|(q, t1)| t - t1 <= DOUBLE_TAP && dist(q, start) <= DOUBLE_TAP_DIST);
                // A double tap is the end of a pair: a third tap starts over.
                self.last_tap = if double { None } else { Some((start, t)) };
                self.state = State::Spent;
                vec![Gesture::Tap { at: start, double }]
            }
            State::Panning { id: pid, .. } if pid == id => {
                self.samples.push_back((t, p));
                let velocity = self.velocity(t);
                self.state = State::Spent;
                vec![Gesture::PanEnd { velocity }]
            }
            State::Pinching { scale, .. } => {
                self.state = State::Spent;
                vec![Gesture::PinchEnd { scale }]
            }
            _ => Vec::new(),
        };
        if self.contacts.is_empty() {
            self.state = State::Idle;
            self.samples.clear();
        }
        out
    }

    /// Time passing: a press held long enough becomes a long press.
    pub fn tick(&mut self, t: f64) -> Vec<Gesture> {
        match self.state {
            State::Pressed { start, t0, .. } if t - t0 >= LONG_PRESS => {
                self.state = State::LongPressed;
                self.last_tap = None;
                vec![Gesture::LongPress(start)]
            }
            _ => Vec::new(),
        }
    }

    /// Forget everything (the window lost the pointer, or went away).
    pub fn cancel(&mut self) {
        *self = Recognizer { last_tap: self.last_tap, ..Default::default() };
    }

    /// DIPs per second over the last moments of the pan; zero if the
    /// finger stopped before lifting.
    fn velocity(&self, now: f64) -> Point {
        let recent: Vec<&(f64, Point)> = self.samples.iter().filter(|s| now - s.0 <= VELOCITY_WINDOW).collect();
        match (recent.first(), recent.last()) {
            (Some(a), Some(b)) if b.0 - a.0 > 0.005 => {
                let dt = (b.0 - a.0) as f32;
                Point::new((b.1.x - a.1.x) / dt, (b.1.y - a.1.y) / dt)
            }
            _ => Point::default(),
        }
    }
}

/// The glide after a flick: it starts at the release velocity and slows
/// exponentially, covering `velocity * TAU` in all.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fling {
    velocity: Point,
    t0: f64,
}

impl Fling {
    /// The time constant (s) of the slowing down.
    pub const TAU: f64 = 0.325;
    /// Slower than this (DIPs/s) is no fling, and a fling stops here.
    pub const MIN_SPEED: f32 = 120.0;
    pub const MAX_SPEED: f32 = 9000.0;

    /// A glide at `velocity` from time `t0`, if it is fast enough.
    pub fn new(velocity: Point, t0: f64) -> Option<Fling> {
        let speed = (velocity.x.powi(2) + velocity.y.powi(2)).sqrt();
        if !speed.is_finite() || speed < Self::MIN_SPEED {
            return None;
        }
        let k = if speed > Self::MAX_SPEED { Self::MAX_SPEED / speed } else { 1.0 };
        Some(Fling { velocity: Point::new(velocity.x * k, velocity.y * k), t0 })
    }

    /// How far it has gone by time `t`.
    pub fn offset(&self, t: f64) -> Point {
        let dt = (t - self.t0).max(0.0);
        let f = (Self::TAU * (1.0 - (-dt / Self::TAU).exp())) as f32;
        Point::new(self.velocity.x * f, self.velocity.y * f)
    }

    /// It has slowed to a stop by time `t`.
    pub fn done(&self, t: f64) -> bool {
        let dt = (t - self.t0).max(0.0);
        let speed = (self.velocity.x.powi(2) + self.velocity.y.powi(2)).sqrt() * (-dt / Self::TAU).exp() as f32;
        speed < Self::MIN_SPEED / 4.0
    }
}

/// A swipe of something across: released past this fraction of its width,
/// or flung faster than this (DIPs/s) the same way, it goes.
pub const DISMISS_FRACTION: f32 = 0.35;
pub const DISMISS_SPEED: f32 = 800.0;

/// Whether a horizontal swipe by `dx` (released at `vx`) of something
/// `width` wide dismisses it.
pub fn dismisses(dx: f32, vx: f32, width: f32) -> bool {
    let far = dx.abs() >= width * DISMISS_FRACTION;
    let flung = vx.abs() >= DISMISS_SPEED && vx.signum() == dx.signum() && dx.abs() > SLOP;
    far || flung
}

/// How many steps a pinch of `scale` is worth (positive: apart, zoom in).
pub fn pinch_steps(scale: f32) -> i32 {
    if !scale.is_finite() || scale <= 0.0 {
        return 0;
    }
    // Each 30% further apart (or closer) is a step.
    (scale.ln() / 1.3f32.ln()).trunc() as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: f32, y: f32) -> Point {
        Point::new(x, y)
    }

    #[test]
    fn a_still_finger_taps() {
        let mut r = Recognizer::default();
        assert_eq!(r.down(1, p(10.0, 10.0), 0.0), vec![Gesture::Press(p(10.0, 10.0))]);
        assert!(r.moved(1, p(14.0, 12.0), 0.05).is_empty());
        assert_eq!(r.up(1, p(14.0, 12.0), 0.1), vec![Gesture::Tap { at: p(10.0, 10.0), double: false }]);
        assert!(!r.active());
    }

    #[test]
    fn two_quick_taps_are_a_double_tap() {
        let mut r = Recognizer::default();
        r.down(1, p(10.0, 10.0), 0.0);
        r.up(1, p(10.0, 10.0), 0.05);
        r.down(2, p(14.0, 10.0), 0.2);
        assert_eq!(r.up(2, p(14.0, 10.0), 0.25), vec![Gesture::Tap { at: p(14.0, 10.0), double: true }]);
        // A third is a single again.
        r.down(3, p(14.0, 10.0), 0.4);
        assert_eq!(r.up(3, p(14.0, 10.0), 0.45), vec![Gesture::Tap { at: p(14.0, 10.0), double: false }]);
        // Too late, or too far, for a double.
        r.down(4, p(14.0, 10.0), 1.5);
        assert_eq!(r.up(4, p(14.0, 10.0), 1.55), vec![Gesture::Tap { at: p(14.0, 10.0), double: false }]);
        r.down(5, p(200.0, 10.0), 1.6);
        assert_eq!(r.up(5, p(200.0, 10.0), 1.65), vec![Gesture::Tap { at: p(200.0, 10.0), double: false }]);
    }

    #[test]
    fn holding_still_is_a_long_press_and_no_tap() {
        let mut r = Recognizer::default();
        r.down(1, p(10.0, 10.0), 0.0);
        assert_eq!(r.long_press_due(), Some(LONG_PRESS));
        assert!(r.tick(0.3).is_empty());
        assert_eq!(r.tick(0.6), vec![Gesture::LongPress(p(10.0, 10.0))]);
        assert!(r.tick(0.9).is_empty());
        assert!(r.up(1, p(10.0, 10.0), 1.0).is_empty());
    }

    #[test]
    fn moving_pans_on_one_axis_and_flings() {
        let mut r = Recognizer::default();
        r.down(1, p(100.0, 300.0), 0.0);
        let g = r.moved(1, p(102.0, 280.0), 0.02);
        assert_eq!(g[0], Gesture::PanStart { at: p(100.0, 300.0), axis: Axis::Vertical });
        assert_eq!(g[1], Gesture::Pan { delta: p(2.0, -20.0), total: p(2.0, -20.0) });
        assert_eq!(r.long_press_due(), None);
        let mut y = 280.0;
        let mut t = 0.02;
        for _ in 0..10 {
            y -= 20.0;
            t += 0.01;
            let g = r.moved(1, p(102.0, y), t);
            assert_eq!(g, vec![Gesture::Pan { delta: p(0.0, -20.0), total: p(2.0, y - 300.0) }]);
        }
        let g = r.up(1, p(102.0, y - 20.0), t + 0.01);
        let Gesture::PanEnd { velocity } = g[0] else { panic!("{g:?}") };
        assert!((velocity.y + 2000.0).abs() < 50.0, "{velocity:?}");
        // No long press after a pan, whatever the time.
        assert!(r.tick(5.0).is_empty());
    }

    #[test]
    fn a_pan_that_stops_before_lifting_does_not_fling() {
        let mut r = Recognizer::default();
        r.down(1, p(0.0, 0.0), 0.0);
        r.moved(1, p(50.0, 0.0), 0.05);
        r.moved(1, p(80.0, 0.0), 0.1);
        let g = r.up(1, p(80.0, 0.0), 0.5);
        assert_eq!(g, vec![Gesture::PanEnd { velocity: p(0.0, 0.0) }]);
    }

    #[test]
    fn a_late_lift_is_still_a_long_press() {
        let mut r = Recognizer::default();
        r.down(1, p(5.0, 5.0), 1.0);
        assert_eq!(r.up(1, p(5.0, 5.0), 1.7), vec![Gesture::LongPress(p(5.0, 5.0))]);
        assert!(!r.active());
    }

    #[test]
    fn sideways_pans_are_horizontal() {
        let mut r = Recognizer::default();
        r.down(1, p(0.0, 0.0), 0.0);
        let g = r.moved(1, p(-30.0, 8.0), 0.05);
        assert_eq!(g[0], Gesture::PanStart { at: p(0.0, 0.0), axis: Axis::Horizontal });
    }

    #[test]
    fn two_fingers_pinch() {
        let mut r = Recognizer::default();
        r.down(1, p(100.0, 100.0), 0.0);
        let g = r.down(2, p(200.0, 100.0), 0.05);
        assert_eq!(g, vec![Gesture::PinchStart { center: p(150.0, 100.0) }]);
        let g = r.moved(2, p(300.0, 100.0), 0.1);
        assert_eq!(g, vec![Gesture::Pinch { scale: 2.0, center: p(200.0, 100.0) }]);
        assert_eq!(r.up(2, p(300.0, 100.0), 0.2), vec![Gesture::PinchEnd { scale: 2.0 }]);
        // The other finger lifting is nothing more.
        assert!(r.up(1, p(100.0, 100.0), 0.3).is_empty());
        assert!(!r.active());
        // And the next touch starts afresh.
        assert_eq!(r.down(3, p(5.0, 5.0), 1.0), vec![Gesture::Press(p(5.0, 5.0))]);
    }

    #[test]
    fn a_second_finger_ends_a_pan() {
        let mut r = Recognizer::default();
        r.down(1, p(0.0, 0.0), 0.0);
        r.moved(1, p(0.0, 40.0), 0.05);
        let g = r.down(2, p(100.0, 40.0), 0.1);
        assert_eq!(g, vec![Gesture::PanEnd { velocity: p(0.0, 0.0) }, Gesture::PinchStart { center: p(50.0, 40.0) }]);
    }

    #[test]
    fn unknown_fingers_are_ignored() {
        let mut r = Recognizer::default();
        assert!(r.moved(9, p(0.0, 0.0), 0.0).is_empty());
        assert!(r.up(9, p(0.0, 0.0), 0.0).is_empty());
        r.down(1, p(0.0, 0.0), 0.0);
        r.cancel();
        assert!(!r.active());
        assert!(r.up(1, p(0.0, 0.0), 0.1).is_empty());
    }

    #[test]
    fn flings_slow_down_and_stop() {
        assert!(Fling::new(p(0.0, 50.0), 0.0).is_none());
        let f = Fling::new(p(0.0, -2000.0), 1.0).unwrap();
        assert_eq!(f.offset(1.0), p(0.0, 0.0));
        let a = f.offset(1.1).y;
        let b = f.offset(1.2).y;
        assert!(a < 0.0 && b < a && (b - a).abs() < a.abs(), "{a} {b}");
        // It covers velocity × τ in all, and stops.
        let end = f.offset(10.0).y;
        assert!((end + 2000.0 * Fling::TAU as f32).abs() < 1.0, "{end}");
        assert!(!f.done(1.1));
        assert!(f.done(4.0));
        // Very fast flicks are capped.
        let g = Fling::new(p(1e6, 0.0), 0.0).unwrap();
        assert!((g.offset(100.0).x - Fling::MAX_SPEED * Fling::TAU as f32).abs() < 1.0);
    }

    #[test]
    fn swipes_dismiss_when_far_or_fast() {
        assert!(dismisses(150.0, 0.0, 360.0));
        assert!(!dismisses(100.0, 0.0, 360.0));
        assert!(dismisses(40.0, 1200.0, 360.0));
        assert!(!dismisses(40.0, -1200.0, 360.0));
        assert!(!dismisses(5.0, 2000.0, 360.0));
        assert!(dismisses(-200.0, 0.0, 360.0));
    }

    #[test]
    fn pinch_steps_are_logarithmic() {
        assert_eq!(pinch_steps(1.0), 0);
        assert_eq!(pinch_steps(1.2), 0);
        assert_eq!(pinch_steps(1.35), 1);
        assert_eq!(pinch_steps(1.75), 2);
        assert_eq!(pinch_steps(0.7), -1);
        assert_eq!(pinch_steps(0.0), 0);
    }
}
