//! Motion: Material 3 easing curves and springs, turned into the cubic
//! segments DirectComposition plays (so whole surfaces move in the
//! compositor, costing the UI thread nothing), and tweens for the smaller
//! animations painted inside a surface.
//!
//! Times are in seconds. A tween takes "now" as a number so it can be tested
//! without a clock.

/// How a value moves from start to end.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Easing {
    /// Things entering the screen: fast out of the gate, a long soft landing.
    EmphasizedDecelerate,
    /// Things leaving the screen: a slow start, then gone.
    EmphasizedAccelerate,
    /// Small changes on screen (a tile turning on, a chip moving).
    Standard,
    /// A spring: `damping` ratio (1 = no bounce) and `stiffness`.
    Spring {
        damping: f32,
        stiffness: f32,
    },
    Linear,
}

impl Easing {
    /// Material's expressive spatial spring: a small, lively overshoot.
    pub const SPRING: Easing = Easing::Spring { damping: 0.8, stiffness: 380.0 };
    /// A quicker spring for small things (buttons, chips, the dock).
    pub const SPRING_FAST: Easing = Easing::Spring { damping: 0.7, stiffness: 900.0 };
    /// A spring for colour and opacity: no overshoot.
    pub const SPRING_EFFECTS: Easing = Easing::Spring { damping: 1.0, stiffness: 1600.0 };
    /// The island's spring, and the surfaces that grow out of it: they
    /// move as one piece.
    pub const SPRING_ISLAND: Easing = Easing::Spring { damping: 0.72, stiffness: 320.0 };

    /// Progress (0 at the start, 1 at the end, a spring may pass 1) at the
    /// fraction `u` of the animation's time.
    pub fn at(self, u: f32) -> f32 {
        let u = u.clamp(0.0, 1.0);
        match self {
            Easing::EmphasizedDecelerate => bezier(0.05, 0.7, 0.1, 1.0, u),
            Easing::EmphasizedAccelerate => bezier(0.3, 0.0, 0.8, 0.15, u),
            Easing::Standard => bezier(0.2, 0.0, 0.0, 1.0, u),
            Easing::Linear => u,
            Easing::Spring { damping, stiffness } => {
                // Cut off where it has settled; the last 0.2% is spread
                // over the run so it lands exactly on 1 with no jump.
                let secs = spring_secs(damping, stiffness);
                let rest = 1.0 - spring(damping, stiffness, secs);
                spring(damping, stiffness, u * secs) + rest * u
            }
        }
    }

    /// How long the animation runs: `secs` for curves; a spring settles in
    /// its own time.
    pub fn secs(self, secs: f32) -> f32 {
        match self {
            Easing::Spring { damping, stiffness } => spring_secs(damping, stiffness),
            _ => secs.max(0.001),
        }
    }
}

/// A CSS-style cubic Bézier easing (`x1, y1, x2, y2`) at time fraction `u`.
pub fn bezier(x1: f32, y1: f32, x2: f32, y2: f32, u: f32) -> f32 {
    let curve = |a: f32, b: f32, t: f32| {
        let m = 1.0 - t;
        3.0 * m * m * t * a + 3.0 * m * t * t * b + t * t * t
    };
    let slope = |a: f32, b: f32, t: f32| {
        let m = 1.0 - t;
        3.0 * m * m * a + 6.0 * m * t * (b - a) + 3.0 * t * t * (1.0 - b)
    };
    // Find t where x(t) = u: Newton steps, then bisection if they stall.
    let mut t = u;
    for _ in 0..8 {
        let x = curve(x1, x2, t) - u;
        let d = slope(x1, x2, t);
        if x.abs() < 1e-6 {
            return curve(y1, y2, t);
        }
        if d.abs() < 1e-6 {
            break;
        }
        t = (t - x / d).clamp(0.0, 1.0);
    }
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    t = u;
    for _ in 0..30 {
        let x = curve(x1, x2, t);
        if (x - u).abs() < 1e-6 {
            break;
        }
        if x < u {
            lo = t;
        } else {
            hi = t;
        }
        t = (lo + hi) / 2.0;
    }
    curve(y1, y2, t)
}

/// A spring released from 0 towards 1, at `t` seconds.
fn spring(damping: f32, stiffness: f32, t: f32) -> f32 {
    let w0 = stiffness.max(1.0).sqrt();
    let z = damping.max(0.01);
    if z < 1.0 {
        let wd = w0 * (1.0 - z * z).sqrt();
        1.0 - (-z * w0 * t).exp() * ((wd * t).cos() + z * w0 / wd * (wd * t).sin())
    } else {
        // Critically damped (or more, treated alike).
        1.0 - (-w0 * t).exp() * (1.0 + w0 * t)
    }
}

/// When a spring has settled (within 0.2% of its end).
fn spring_secs(damping: f32, stiffness: f32) -> f32 {
    let w0 = stiffness.max(1.0).sqrt();
    let rate = damping.clamp(0.01, 1.0) * w0;
    // The critically damped spring's extra (1 + w0 t) factor needs a little longer.
    let extra = if damping >= 1.0 { 1.5 } else { 1.0 };
    ((1.0 / 0.002f32).ln() / rate * extra).min(1.5)
}

/// One piece of a compositor animation: from `begin` seconds, the value is
/// `c[0] + c[1]·s + c[2]·s² + c[3]·s³` with `s` the seconds since `begin`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Segment {
    pub begin: f32,
    pub c: [f32; 4],
}

/// How many pieces a curve is cut into: enough that the compositor's
/// version cannot be told from the real curve.
pub const SEGMENTS: usize = 12;

/// The cubic pieces (Hermite, matching values and slopes at the joints)
/// that take a value from `from` to `to` along `easing`. The animation
/// ends at the returned seconds, on `to`.
pub fn segments(from: f32, to: f32, secs: f32, easing: Easing) -> (Vec<Segment>, f32) {
    let total = easing.secs(secs);
    let d = to - from;
    let value = |u: f32| from + d * easing.at(u);
    // Slopes in value per second, from small central differences.
    let slope = |u: f32| {
        let h = 1e-3f32;
        let (a, b) = ((u - h).max(0.0), (u + h).min(1.0));
        (value(b) - value(a)) / ((b - a) * total)
    };
    let n = SEGMENTS;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let (u0, u1) = (i as f32 / n as f32, (i + 1) as f32 / n as f32);
        let len = (u1 - u0) * total;
        let (p0, p1) = (value(u0), value(u1));
        let (m0, m1) = (slope(u0) * len, slope(u1) * len);
        // Hermite basis in s/len, expanded into powers of s.
        let a = p0;
        let b = m0;
        let c = -3.0 * p0 - 2.0 * m0 + 3.0 * p1 - m1;
        let e = 2.0 * p0 + m0 - 2.0 * p1 + m1;
        out.push(Segment { begin: u0 * total, c: [a, b / len, c / (len * len), e / (len * len * len)] });
    }
    (out, total)
}

/// The value of `segs` at `t` seconds (tests, and to check the cut).
pub fn eval(segs: &[Segment], t: f32) -> f32 {
    let Some(s) = segs.iter().rev().find(|s| s.begin <= t).or(segs.first()) else { return 0.0 };
    let x = t - s.begin;
    s.c[0] + s.c[1] * x + s.c[2] * x * x + s.c[3] * x * x * x
}

/// How a whole surface looks at one end of an animation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    /// Offset from its place, in pixels.
    pub dx: f32,
    pub dy: f32,
    /// Scale around the animation's origin.
    pub scale: f32,
    pub opacity: f32,
}

impl Pose {
    pub const REST: Pose = Pose { dx: 0.0, dy: 0.0, scale: 1.0, opacity: 1.0 };

    pub fn hidden() -> Pose {
        Pose { opacity: 0.0, ..Pose::REST }
    }
}

/// A value painted inside a surface that moves over time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tween {
    pub start: f64,
    pub delay: f32,
    pub secs: f32,
    pub easing: Easing,
    pub from: f32,
    pub to: f32,
}

impl Tween {
    pub fn new(now: f64, from: f32, to: f32, secs: f32, easing: Easing) -> Tween {
        Tween { start: now, delay: 0.0, secs: easing.secs(secs), easing, from, to }
    }

    /// Start `delay` seconds later (staggered entrances).
    pub fn after(mut self, delay: f32) -> Tween {
        self.delay = delay.max(0.0);
        self
    }

    /// A tween that stays at `v`.
    pub fn still(v: f32) -> Tween {
        Tween { start: 0.0, delay: 0.0, secs: 0.001, easing: Easing::Linear, from: v, to: v }
    }

    pub fn value(&self, now: f64) -> f32 {
        let u = ((now - self.start) as f32 - self.delay) / self.secs;
        if u <= 0.0 {
            self.from
        } else if u >= 1.0 {
            self.to
        } else {
            self.from + (self.to - self.from) * self.easing.at(u)
        }
    }

    pub fn done(&self, now: f64) -> bool {
        (now - self.start) as f32 >= self.delay + self.secs
    }

    /// Head for `to` from wherever the tween is now (a toggle flipped mid-way).
    pub fn retarget(&mut self, now: f64, to: f32, secs: f32, easing: Easing) {
        if (to - self.to).abs() < 1e-6 {
            return;
        }
        *self = Tween::new(now, self.value(now), to, secs, easing);
    }
}

/// Named tweens for one surface. Keys are whatever the surface likes
/// (an item index, a part id).
#[derive(Debug, Clone, Default)]
pub struct Tweens {
    list: Vec<(u32, Tween)>,
}

impl Tweens {
    pub fn set(&mut self, key: u32, t: Tween) {
        match self.list.iter_mut().find(|(k, _)| *k == key) {
            Some(e) => e.1 = t,
            None => self.list.push((key, t)),
        }
    }

    /// The tween's value, or `default` when there is none.
    pub fn get(&self, key: u32, now: f64, default: f32) -> f32 {
        self.list.iter().find(|(k, _)| *k == key).map(|(_, t)| t.value(now)).unwrap_or(default)
    }

    /// Head `key` for `to` (starting from `from` if it has no tween yet).
    pub fn toward(&mut self, key: u32, now: f64, from: f32, to: f32, secs: f32, easing: Easing) {
        match self.list.iter_mut().find(|(k, _)| *k == key) {
            Some(e) => e.1.retarget(now, to, secs, easing),
            None => self.list.push((key, Tween::new(now, from, to, secs, easing))),
        }
    }

    /// Whether anything is still moving (keep painting frames until not).
    pub fn running(&self, now: f64) -> bool {
        self.list.iter().any(|(_, t)| !t.done(now))
    }

    pub fn clear(&mut self) {
        self.list.clear();
    }
}

/// The delay of item `i` in a staggered entrance, `step` seconds apart,
/// never more than `max` in all.
pub fn stagger(i: usize, step: f32, max: f32) -> f32 {
    (i as f32 * step).min(max)
}

/// Durations, in seconds (Material's medium and short tokens). One set for
/// every surface: a surface opens in `ENTER`; what is inside it settles
/// within that too (`CONTENT`, the last piece starting by `STAGGER_MAX`),
/// so a panel never finishes in visible pieces.
pub mod dur {
    pub const ENTER: f32 = 0.40;
    pub const EXIT: f32 = 0.20;
    pub const SHORT: f32 = 0.15;
    pub const MEDIUM: f32 = 0.30;
    /// Menus, tooltips and other small things that pop or fade in.
    pub const QUICK: f32 = 0.20;
    /// A piece of a surface's content coming in.
    pub const CONTENT: f32 = 0.32;
    /// Between one item and the next in a staggered entrance.
    pub const STAGGER_STEP: f32 = 0.025;
    /// The latest any item starts.
    pub const STAGGER_MAX: f32 = 0.12;
    /// The desktop's first entrance at sign-in, which may take its time.
    pub const DESKTOP: f32 = 0.50;
    pub const DESKTOP_STAGGER_STEP: f32 = 0.05;
    pub const DESKTOP_STAGGER_MAX: f32 = 0.35;
}

/// The delay of item `i` in a surface's staggered entrance.
pub fn stagger_in(i: usize) -> f32 {
    stagger(i, dur::STAGGER_STEP, dur::STAGGER_MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_surface_s_content_settles_with_it() {
        // The last staggered piece starts by STAGGER_MAX and lasts CONTENT:
        // never much past the surface's own opening.
        const { assert!(dur::STAGGER_MAX + dur::CONTENT <= dur::ENTER + 0.05) };
        assert_eq!(stagger_in(0), 0.0);
        assert_eq!(stagger_in(100), dur::STAGGER_MAX);
    }

    #[test]
    fn curves_run_from_zero_to_one() {
        for e in [
            Easing::EmphasizedDecelerate,
            Easing::EmphasizedAccelerate,
            Easing::Standard,
            Easing::Linear,
            Easing::SPRING,
            Easing::SPRING_FAST,
            Easing::SPRING_EFFECTS,
        ] {
            assert!(e.at(0.0).abs() < 1e-3, "{e:?} starts at 0");
            assert!((e.at(1.0) - 1.0).abs() < 1e-3, "{e:?} ends at 1");
        }
        // Entering is quick at first, leaving slow at first.
        assert!(Easing::EmphasizedDecelerate.at(0.2) > 0.6);
        assert!(Easing::EmphasizedAccelerate.at(0.2) < 0.1);
        // The CSS curve matches known points.
        assert!((bezier(0.0, 0.0, 1.0, 1.0, 0.3) - 0.3).abs() < 1e-3);
    }

    #[test]
    fn springs_bounce_unless_critically_damped() {
        let peak = |e: Easing| (0..=200).map(|i| e.at(i as f32 / 200.0)).fold(0.0f32, f32::max);
        assert!(peak(Easing::SPRING) > 1.005, "a lively spring overshoots");
        assert!(peak(Easing::SPRING_EFFECTS) <= 1.0005, "an effects spring does not");
        let secs = Easing::SPRING.secs(0.0);
        assert!((0.2..=1.0).contains(&secs), "{secs}");
    }

    #[test]
    fn segments_follow_the_curve() {
        for e in [Easing::EmphasizedDecelerate, Easing::EmphasizedAccelerate, Easing::Standard, Easing::SPRING] {
            let (segs, total) = segments(40.0, 0.0, 0.4, e);
            assert_eq!(segs.len(), SEGMENTS);
            assert!((eval(&segs, 0.0) - 40.0).abs() < 1e-3);
            for i in 0..=100 {
                let t = total * i as f32 / 100.0;
                let want = 40.0 - 40.0 * e.at(t / total);
                let got = eval(&segs, t);
                assert!((want - got).abs() < 0.6, "{e:?} at {t}: {want} vs {got}");
            }
            assert!(eval(&segs, total).abs() < 0.05);
        }
    }

    #[test]
    fn tweens_delay_retarget_and_finish() {
        let t = Tween::new(10.0, 0.0, 1.0, 0.2, Easing::Linear).after(0.1);
        assert_eq!(t.value(10.05), 0.0, "waits out its delay");
        assert!((t.value(10.2) - 0.5).abs() < 1e-3);
        assert_eq!(t.value(11.0), 1.0);
        assert!(!t.done(10.25) && t.done(10.31));

        let mut ts = Tweens::default();
        assert_eq!(ts.get(7, 0.0, 0.3), 0.3, "no tween: the default");
        ts.toward(7, 0.0, 0.0, 1.0, 0.2, Easing::Linear);
        assert!(ts.running(0.1));
        // Flipped half-way: it turns back from where it is.
        ts.toward(7, 0.1, 0.0, 0.0, 0.2, Easing::Linear);
        assert!((ts.get(7, 0.1, 0.0) - 0.5).abs() < 1e-3);
        assert!(!ts.running(0.5));
        assert_eq!(ts.get(7, 0.5, 9.0), 0.0);
        assert_eq!(stagger(3, 0.04, 0.1), 0.1);
    }
}
