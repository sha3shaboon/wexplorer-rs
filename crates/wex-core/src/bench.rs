//! Speed against Explorer, measured from outside: `wex-bench` presses a key
//! and watches the screen, the same way for either shell. This is the pure
//! part: when a surface counts as shown and as settled, and the summary.

/// Share of the watched pixels that must differ for the screen to count as
/// changed: a caret's blink or a clock's digit stays under it.
pub const CHANGED: f64 = 0.002;

/// Still this long (ms) after the last change: settled.
pub const QUIET_MS: f64 = 400.0;

/// Longest wait (ms) for a surface to appear.
pub const GIVE_UP_MS: f64 = 4000.0;

/// What one press showed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Seen {
    /// First look at the screen that differed from before the press (ms).
    pub first: f64,
    /// The last change before the screen kept still (ms): the opening
    /// animation over.
    pub settled: f64,
}

/// Follows looks at the screen after a press.
#[derive(Debug, Default)]
pub struct Watch {
    first: Option<f64>,
    last_change: f64,
}

/// Where a watch is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Step {
    Waiting,
    Done(Seen),
    /// Nothing changed in [`GIVE_UP_MS`].
    Nothing,
}

impl Watch {
    /// A look at `t` ms after the press: `vs_before` and `vs_last` are the
    /// shares of pixels that differ from before the press and from the
    /// previous look.
    pub fn look(&mut self, t: f64, vs_before: f64, vs_last: f64) -> Step {
        match self.first {
            None if vs_before >= CHANGED => {
                self.first = Some(t);
                self.last_change = t;
                Step::Waiting
            }
            None if t >= GIVE_UP_MS => Step::Nothing,
            None => Step::Waiting,
            Some(first) => {
                if vs_last >= CHANGED {
                    self.last_change = t;
                }
                if t - self.last_change >= QUIET_MS || t >= GIVE_UP_MS + QUIET_MS {
                    Step::Done(Seen { first, settled: self.last_change })
                } else {
                    Step::Waiting
                }
            }
        }
    }
}

/// The middle value; None for none.
pub fn median(v: &[f64]) -> Option<f64> {
    let mut v: Vec<f64> = v.iter().copied().filter(|x| x.is_finite()).collect();
    if v.is_empty() {
        return None;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    let n = v.len();
    Some(if n % 2 == 1 { v[n / 2] } else { (v[n / 2 - 1] + v[n / 2]) / 2.0 })
}

/// One surface's runs: the first (cold) and the rest (warm).
#[derive(Debug, Clone, Default)]
pub struct Runs {
    pub seen: Vec<Option<Seen>>,
}

impl Runs {
    pub fn first(&self) -> Option<Seen> {
        self.seen.first().copied().flatten()
    }

    /// Medians of the warm runs (all but the first), first and settled.
    pub fn warm(&self) -> (Option<f64>, Option<f64>) {
        let rest: Vec<Seen> = self.seen.iter().skip(1).flatten().copied().collect();
        (median(&rest.iter().map(|s| s.first).collect::<Vec<_>>()), median(&rest.iter().map(|s| s.settled).collect::<Vec<_>>()))
    }

    /// Presses that showed nothing.
    pub fn missed(&self) -> usize {
        self.seen.iter().filter(|s| s.is_none()).count()
    }

    /// As JSON: `{"first":{..},"warm_first":..,"warm_settled":..,"runs":N,"missed":N}`.
    pub fn to_json(&self) -> String {
        let num = |x: Option<f64>| x.map(|x| format!("{x:.1}")).unwrap_or_else(|| "null".into());
        let (wf, ws) = self.warm();
        format!(
            "{{\"cold_first\":{},\"cold_settled\":{},\"warm_first\":{},\"warm_settled\":{},\"runs\":{},\"missed\":{}}}",
            num(self.first().map(|s| s.first)),
            num(self.first().map(|s| s.settled)),
            num(wf),
            num(ws),
            self.seen.len(),
            self.missed()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_surface_shows_then_settles() {
        let mut w = Watch::default();
        assert_eq!(w.look(5.0, 0.0, 0.0), Step::Waiting);
        // A caret's blink is not the surface.
        assert_eq!(w.look(10.0, 0.0005, 0.0005), Step::Waiting);
        assert_eq!(w.look(20.0, 0.05, 0.05), Step::Waiting);
        assert_eq!(w.look(120.0, 0.2, 0.1), Step::Waiting);
        assert_eq!(w.look(300.0, 0.2, 0.0), Step::Waiting);
        assert_eq!(w.look(520.0, 0.2, 0.0), Step::Done(Seen { first: 20.0, settled: 120.0 }));
    }

    #[test]
    fn nothing_shown_gives_up() {
        let mut w = Watch::default();
        assert_eq!(w.look(100.0, 0.0, 0.0), Step::Waiting);
        assert_eq!(w.look(GIVE_UP_MS, 0.001, 0.0), Step::Nothing);
    }

    #[test]
    fn endless_motion_still_ends() {
        let mut w = Watch::default();
        w.look(10.0, 0.1, 0.1);
        let mut t = 10.0;
        let end = loop {
            t += 16.0;
            if let Step::Done(s) = w.look(t, 0.1, 0.1) {
                break s;
            }
            assert!(t < 10_000.0);
        };
        assert_eq!(end.first, 10.0);
        assert!(end.settled >= GIVE_UP_MS);
    }

    #[test]
    fn runs_report_cold_and_warm() {
        let s = |f, d| Some(Seen { first: f, settled: d });
        let r = Runs { seen: vec![s(300.0, 600.0), s(20.0, 200.0), None, s(30.0, 220.0), s(10.0, 180.0)] };
        assert_eq!(r.first(), s(300.0, 600.0));
        assert_eq!(r.warm(), (Some(20.0), Some(200.0)));
        assert_eq!(r.missed(), 1);
        assert_eq!(
            r.to_json(),
            "{\"cold_first\":300.0,\"cold_settled\":600.0,\"warm_first\":20.0,\"warm_settled\":200.0,\"runs\":5,\"missed\":1}"
        );
        assert_eq!(median(&[]), None);
        assert_eq!(median(&[3.0, 1.0]), Some(2.0));
    }
}
