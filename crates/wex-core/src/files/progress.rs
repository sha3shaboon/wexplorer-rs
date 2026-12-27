//! A file operation's progress over time: how far it is, how fast it went
//! (the speed graph of the progress card) and how long it has to go.
use crate::i18n::{tr, tr_fmt};

/// Progress reports: (seconds since the start, fraction done 0..=1).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Progress {
    samples: Vec<(f32, f32)>,
}

impl Progress {
    pub fn new() -> Progress {
        Progress { samples: vec![(0.0, 0.0)] }
    }

    /// A report at `t` seconds. Fractions never go back; at most 4096 are kept.
    pub fn add(&mut self, t: f32, fraction: f32) {
        let last = self.samples.last().copied().unwrap_or((0.0, 0.0));
        let f = fraction.clamp(last.1, 1.0);
        if t <= last.0 {
            if let Some(s) = self.samples.last_mut() {
                s.1 = f;
            }
            return;
        }
        if self.samples.len() >= 4096 {
            // Keep every other one: the graph only needs the shape.
            let mut i = 0;
            self.samples.retain(|_| {
                i += 1;
                i % 2 == 1
            });
        }
        self.samples.push((t, f));
    }

    pub fn fraction(&self) -> f32 {
        self.samples.last().map(|s| s.1).unwrap_or(0.0)
    }

    /// Speed (fraction per second) by how far the operation was, in
    /// `buckets` equal steps of 0..=1, scaled so the fastest is 1. Buckets
    /// not reached yet are 0; reached ones with no report of their own take
    /// the speed of the stretch that crossed them.
    pub fn speed_profile(&self, buckets: usize) -> Vec<f32> {
        let mut out = vec![0.0f32; buckets];
        if buckets == 0 {
            return out;
        }
        for w in self.samples.windows(2) {
            let ((t0, f0), (t1, f1)) = (w[0], w[1]);
            let dt = t1 - t0;
            if dt <= 0.0 || f1 <= f0 {
                continue;
            }
            let rate = (f1 - f0) / dt;
            let a = ((f0 * buckets as f32).floor() as usize).min(buckets - 1);
            let b = ((f1 * buckets as f32).ceil() as usize).clamp(a + 1, buckets);
            for v in &mut out[a..b] {
                *v = v.max(rate);
            }
        }
        let max = out.iter().copied().fold(0.0, f32::max);
        if max > 0.0 {
            out.iter_mut().for_each(|v| *v /= max);
        }
        out
    }

    /// Seconds left at the speed of the last `window` seconds (None until
    /// that speed is known).
    pub fn eta(&self, window: f32) -> Option<f32> {
        let &(t1, f1) = self.samples.last()?;
        if f1 >= 1.0 {
            return Some(0.0);
        }
        let &(t0, f0) = self.samples.iter().rev().find(|s| t1 - s.0 >= window).or(self.samples.first())?;
        let (dt, df) = (t1 - t0, f1 - f0);
        (dt > 0.2 && df > 0.0).then_some((1.0 - f1) * dt / df)
    }
}

/// "About 5 minutes and 23 seconds", "About 40 seconds".
pub fn remaining_text(secs: f32) -> String {
    let s = secs.max(0.0).round() as u64;
    let unit = |n: u64, one: &'static str, many: &'static str| if n == 1 { tr(one).to_owned() } else { tr_fmt(many, &[("n", &n)]) };
    let secs = |n| unit(n, "1 second", "{n} seconds");
    let mins = |n| unit(n, "1 minute", "{n} minutes");
    let hours = |n| unit(n, "1 hour", "{n} hours");
    let about = |a: String| tr_fmt("About {time}", &[("time", &a)]);
    let about2 = |a: String, b: String| tr_fmt("About {a} and {b}", &[("a", &a), ("b", &b)]);
    if s < 60 {
        about(secs(s.max(1)))
    } else if s < 3600 {
        let (m, r) = (s / 60, s % 60);
        if r == 0 {
            about(mins(m))
        } else {
            about2(mins(m), secs(r))
        }
    } else {
        let (h, m) = (s / 3600, s % 3600 / 60);
        about2(hours(h), mins(m))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steady_progress() {
        let mut p = Progress::new();
        for i in 1..=10 {
            p.add(i as f32, i as f32 * 0.05);
        }
        assert!((p.fraction() - 0.5).abs() < 1e-6);
        let eta = p.eta(3.0).unwrap();
        assert!((eta - 10.0).abs() < 0.01, "{eta}");
        let prof = p.speed_profile(10);
        assert!(prof[..5].iter().all(|v| (*v - 1.0).abs() < 1e-4), "{prof:?}");
        assert!(prof[5..].iter().all(|v| *v == 0.0), "not reached yet");
    }

    #[test]
    fn speed_changes_show_in_the_profile() {
        let mut p = Progress::new();
        p.add(1.0, 0.4); // fast
        p.add(5.0, 0.6); // slow
        let prof = p.speed_profile(10);
        assert_eq!(prof[0], 1.0);
        assert!(prof[5] < 0.2, "{prof:?}");
        // Over the last 2 s: 0.05/s, 0.4 to go.
        let eta = p.eta(2.0).unwrap();
        assert!((eta - 8.0).abs() < 0.01, "{eta}");
    }

    #[test]
    fn odd_reports() {
        let mut p = Progress::new();
        assert_eq!(p.eta(1.0), None, "no speed yet");
        p.add(1.0, 0.5);
        p.add(1.0, 0.4); // same time, going back: ignored
        p.add(2.0, 0.3); // going back: held
        assert_eq!(p.fraction(), 0.5);
        p.add(3.0, 2.0);
        assert_eq!(p.fraction(), 1.0);
        assert_eq!(p.eta(1.0), Some(0.0));
        assert!(p.speed_profile(0).is_empty());
        for i in 0..10_000 {
            p.add(4.0 + i as f32, 1.0);
        }
        assert!(p.samples.len() <= 4096);
    }

    #[test]
    fn remaining_in_words() {
        assert_eq!(remaining_text(0.2), "About 1 second");
        assert_eq!(remaining_text(40.0), "About 40 seconds");
        assert_eq!(remaining_text(323.0), "About 5 minutes and 23 seconds");
        assert_eq!(remaining_text(120.0), "About 2 minutes");
        assert_eq!(remaining_text(3700.0), "About 1 hour and 1 minute");
    }
}
