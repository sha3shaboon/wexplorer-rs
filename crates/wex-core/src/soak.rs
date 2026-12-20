//! The soak test's judgement. The test runs the shell and its programs
//! through the same actions over and over for a long time, sampling each
//! process's memory, handles and GDI/USER objects; a leak shows as a steady
//! climb. This module fits a line through each series (after a warm-up,
//! when caches fill) and says whether the climb stays inside what the
//! counter is allowed to grow.

/// What a counter may grow by over the measured part of the run: the larger
/// of a fixed amount and a share of where it started.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limit {
    pub abs: f64,
    pub rel: f64,
}

/// The counters sampled, with their limits.
pub const COUNTERS: [(&str, &str, Limit); 4] = [
    ("private", "MB", Limit { abs: 24.0, rel: 0.25 }),
    ("handles", "", Limit { abs: 150.0, rel: 0.2 }),
    ("gdi", "", Limit { abs: 60.0, rel: 0.2 }),
    ("user", "", Limit { abs: 60.0, rel: 0.2 }),
];

pub fn limit_of(counter: &str) -> Limit {
    COUNTERS.iter().find(|c| c.0 == counter).map(|c| c.2).unwrap_or(Limit { abs: f64::INFINITY, rel: 0.0 })
}

/// One counter of one process over time: (seconds since the start, value).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Series {
    pub process: String,
    pub counter: String,
    pub samples: Vec<(f64, f64)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Verdict {
    pub process: String,
    pub counter: String,
    /// Where the measured part starts (the first samples after the warm-up).
    pub baseline: f64,
    pub last: f64,
    /// The fitted climb over the measured part.
    pub growth: f64,
    /// The same, per hour.
    pub per_hour: f64,
    pub allowed: f64,
    pub ok: bool,
    /// Samples after the warm-up.
    pub samples: usize,
}

impl Verdict {
    pub fn line(&self) -> String {
        format!(
            "{:<12} {:<8} {} {:>10.1} -> {:>10.1}  fitted {:+9.1} ({:+.1}/h), allowed {:.1}",
            self.process,
            self.counter,
            if self.ok { "ok  " } else { "LEAK" },
            self.baseline,
            self.last,
            self.growth,
            self.per_hour,
            self.allowed
        )
    }
}

/// The least-squares slope of the points (0 with fewer than two, or no spread in time).
pub fn slope(points: &[(f64, f64)]) -> f64 {
    let n = points.len() as f64;
    if points.len() < 2 {
        return 0.0;
    }
    let mx = points.iter().map(|p| p.0).sum::<f64>() / n;
    let my = points.iter().map(|p| p.1).sum::<f64>() / n;
    let sxx: f64 = points.iter().map(|p| (p.0 - mx).powi(2)).sum();
    if sxx <= f64::EPSILON {
        return 0.0;
    }
    points.iter().map(|p| (p.0 - mx) * (p.1 - my)).sum::<f64>() / sxx
}

fn median(mut v: Vec<f64>) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    let m = v.len() / 2;
    if v.len() % 2 == 0 {
        (v[m - 1] + v[m]) / 2.0
    } else {
        v[m]
    }
}

/// Judges a series: the samples from `warmup` seconds on, the line through
/// them, and its climb against the counter's limit. A process that came
/// and went (a few samples) is judged on what there is; with fewer than 4
/// samples after the warm-up it passes, as there is nothing to fit.
pub fn judge(s: &Series, warmup: f64, limit: Limit) -> Verdict {
    let pts: Vec<(f64, f64)> = s.samples.iter().copied().filter(|p| p.0 >= warmup).collect();
    let baseline = median(pts.iter().take(3).map(|p| p.1).collect());
    let last = pts.last().map(|p| p.1).unwrap_or(baseline);
    let span = match (pts.first(), pts.last()) {
        (Some(a), Some(b)) => b.0 - a.0,
        _ => 0.0,
    };
    let k = slope(&pts);
    let growth = k * span;
    let allowed = limit.abs.max(limit.rel * baseline.abs());
    let ok = pts.len() < 4 || growth <= allowed;
    Verdict {
        process: s.process.clone(),
        counter: s.counter.clone(),
        baseline,
        last,
        growth,
        per_hour: k * 3600.0,
        allowed,
        ok,
        samples: pts.len(),
    }
}

/// All series as CSV: `seconds,process,counter,value`, in sample order.
pub fn csv(series: &[Series]) -> String {
    let mut rows: Vec<(f64, &str, &str, f64)> = Vec::new();
    for s in series {
        for &(t, v) in &s.samples {
            rows.push((t, &s.process, &s.counter, v));
        }
    }
    rows.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(b.1)).then_with(|| a.2.cmp(b.2)));
    let mut out = String::from("seconds,process,counter,value\n");
    for (t, p, c, v) in rows {
        out.push_str(&format!("{t:.1},{p},{c},{v:.1}\n"));
    }
    out
}

/// The warm-up for a run of `minutes`: a fifth of it, between 1 and 10 minutes.
pub fn warmup_secs(minutes: f64) -> f64 {
    (minutes * 60.0 / 5.0).clamp(60.0, 600.0).min(minutes * 60.0 / 2.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn series(f: impl Fn(f64) -> f64, secs: u32, every: u32) -> Series {
        Series {
            process: "wexplorer".into(),
            counter: "handles".into(),
            samples: (0..=secs / every).map(|i| (f64::from(i * every), f(f64::from(i * every)))).collect(),
        }
    }

    #[test]
    fn fitting() {
        assert_eq!(slope(&[]), 0.0);
        assert_eq!(slope(&[(1.0, 5.0), (1.0, 9.0)]), 0.0);
        let k = slope(&[(0.0, 1.0), (1.0, 3.0), (2.0, 5.0)]);
        assert!((k - 2.0).abs() < 1e-9);
        assert_eq!(median(vec![3.0, 1.0, 2.0]), 2.0);
        assert_eq!(median(vec![4.0, 1.0]), 2.5);
    }

    #[test]
    fn a_flat_series_passes_and_a_climb_fails() {
        // Noisy but flat: up and down around 800 handles.
        let flat = series(|t| 800.0 + if (t as i64 / 10) % 2 == 0 { 15.0 } else { -15.0 }, 3600, 10);
        let v = judge(&flat, 300.0, limit_of("handles"));
        assert!(v.ok, "{}", v.line());
        assert!(v.growth.abs() < 20.0);
        // Ten handles a minute lost: 550 over the measured 55 minutes.
        let leak = series(|t| 800.0 + t / 6.0, 3600, 10);
        let v = judge(&leak, 300.0, limit_of("handles"));
        assert!(!v.ok);
        assert!((v.per_hour - 600.0).abs() < 1.0);
        assert!(v.line().contains("LEAK"));
        // The warm-up's climb (caches filling) doesn't count.
        let warm = series(|t| if t < 300.0 { 400.0 + t } else { 700.0 }, 3600, 10);
        assert!(judge(&warm, 300.0, limit_of("handles")).ok);
    }

    #[test]
    fn limits_and_short_series() {
        // 20% of a big baseline beats the fixed amount.
        let big = series(|t| 2000.0 + t / 10.0, 3600, 60);
        let v = judge(&big, 0.0, limit_of("handles"));
        assert!((v.allowed - 0.2 * v.baseline).abs() < 1e-9 && v.allowed > 150.0);
        assert!(v.ok);
        let short = Series { samples: vec![(400.0, 1.0), (410.0, 900.0)], ..Default::default() };
        assert!(judge(&short, 300.0, limit_of("handles")).ok);
        assert_eq!(limit_of("nope").abs, f64::INFINITY);
        assert_eq!(warmup_secs(3.0), 60.0);
        assert_eq!(warmup_secs(60.0), 600.0);
        assert_eq!(warmup_secs(1.0), 30.0);
    }

    #[test]
    fn csv_rows() {
        let a = Series { process: "b".into(), counter: "gdi".into(), samples: vec![(0.0, 1.0), (5.0, 2.0)] };
        let b = Series { process: "a".into(), counter: "gdi".into(), samples: vec![(0.0, 7.0)] };
        assert_eq!(csv(&[a, b]), "seconds,process,counter,value\n0.0,a,gdi,7.0\n0.0,b,gdi,1.0\n5.0,b,gdi,2.0\n");
    }
}
