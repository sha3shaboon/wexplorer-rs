//! Live system meters for the system monitor widget (and the taskbar's
//! meters): a sample every second, the last minute kept per meter, and how
//! each reads as text.

use std::collections::VecDeque;

/// Samples kept: a minute at one a second.
pub const HISTORY: usize = 60;

/// One reading of everything.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Reading {
    /// 0..100.
    pub cpu: f32,
    pub mem_used: u64,
    pub mem_total: u64,
    /// The busiest GPU engine, 0..100; None with no GPU counters.
    pub gpu: Option<f32>,
    /// The busiest disk's active time, 0..100.
    pub disk: f32,
    pub disk_read: u64,
    pub disk_write: u64,
    /// Bytes a second, all adapters.
    pub net_down: u64,
    pub net_up: u64,
}

impl Reading {
    pub fn mem_percent(&self) -> f32 {
        if self.mem_total == 0 {
            0.0
        } else {
            self.mem_used as f32 * 100.0 / self.mem_total as f32
        }
    }
}

/// A meter's last minute.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Series {
    values: VecDeque<f32>,
}

impl Series {
    pub fn push(&mut self, v: f32) {
        if self.values.len() == HISTORY {
            self.values.pop_front();
        }
        self.values.push_back(v);
    }

    pub fn last(&self) -> Option<f32> {
        self.values.back().copied()
    }

    pub fn values(&self) -> impl ExactSizeIterator<Item = f32> + '_ {
        self.values.iter().copied()
    }

    pub fn len(&self) -> usize {
        self.values.len()
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    pub fn max(&self) -> f32 {
        self.values.iter().copied().fold(0.0, f32::max)
    }

    /// Points for a graph `w` wide and `h` tall, newest at the right edge,
    /// scaled so `full` is the top (values above it are clipped).
    pub fn points(&self, w: f32, h: f32, full: f32) -> Vec<(f32, f32)> {
        let n = self.values.len();
        if n == 0 || full <= 0.0 {
            return Vec::new();
        }
        let step = w / (HISTORY - 1) as f32;
        self.values
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let x = w - (n - 1 - i) as f32 * step;
                (x, h - (v / full).clamp(0.0, 1.0) * h)
            })
            .collect()
    }
}

/// Every meter's last minute.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Meters {
    pub cpu: Series,
    pub mem: Series,
    pub gpu: Series,
    pub disk: Series,
    /// Bytes a second.
    pub down: Series,
    pub up: Series,
    pub last: Option<Reading>,
}

impl Meters {
    pub fn push(&mut self, r: Reading) {
        self.cpu.push(r.cpu);
        self.mem.push(r.mem_percent());
        if let Some(g) = r.gpu {
            self.gpu.push(g);
        }
        self.disk.push(r.disk);
        self.down.push(r.net_down as f32);
        self.up.push(r.net_up as f32);
        self.last = Some(r);
    }

    /// The top of the network graph: the minute's peak, rounded up to a
    /// tidy step, at least 64 KB/s so an idle line stays low.
    pub fn net_scale(&self) -> f32 {
        nice_ceiling(self.down.max().max(self.up.max()).max(64.0 * 1024.0))
    }
}

/// 1, 2 or 5 times a power of ten at or above `v`.
pub fn nice_ceiling(v: f32) -> f32 {
    if v <= 0.0 {
        return 1.0;
    }
    let p = 10f32.powf(v.log10().floor());
    for m in [1.0, 2.0, 5.0, 10.0] {
        if m * p >= v * 0.9999 {
            return m * p;
        }
    }
    10.0 * p
}

/// "42%".
pub fn percent(v: f32) -> String {
    format!("{:.0}%", v.clamp(0.0, 100.0))
}

/// Bytes, short: "812 B", "4.2 KB", "36 MB", "1.6 GB".
pub fn bytes(b: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = b as f64;
    let mut u = 0;
    while v >= 1000.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 {
        format!("{b} B")
    } else if v < 10.0 {
        format!("{v:.1} {}", UNITS[u])
    } else {
        format!("{v:.0} {}", UNITS[u])
    }
}

/// A rate: "4.2 MB/s".
pub fn rate(b: u64) -> String {
    format!("{}/s", bytes(b))
}

/// Memory as "6.1 / 16 GB".
pub fn memory(used: u64, total: u64) -> String {
    let gb = |b: u64| b as f64 / (1024.0 * 1024.0 * 1024.0);
    let t = gb(total);
    let total_s = if t >= 10.0 { format!("{t:.0}") } else { format!("{t:.1}") };
    format!("{:.1} / {total_s} GB", gb(used))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn series_keeps_a_minute() {
        let mut s = Series::default();
        for i in 0..100 {
            s.push(i as f32);
        }
        assert_eq!(s.len(), HISTORY);
        assert_eq!(s.last(), Some(99.0));
        assert_eq!(s.max(), 99.0);
        assert_eq!(s.values().next(), Some(40.0));
    }

    #[test]
    fn graph_points() {
        let mut s = Series::default();
        s.push(50.0);
        s.push(100.0);
        s.push(200.0);
        let p = s.points(118.0, 40.0, 100.0);
        assert_eq!(p.len(), 3);
        // Newest at the right edge, one step apart.
        assert_eq!(p[2], (118.0, 0.0));
        assert_eq!(p[1], (116.0, 0.0));
        assert_eq!(p[0], (114.0, 20.0));
        assert!(Series::default().points(10.0, 10.0, 1.0).is_empty());
    }

    #[test]
    fn meters_and_scales() {
        let mut m = Meters::default();
        m.push(Reading { cpu: 12.0, mem_used: 4 << 30, mem_total: 16 << 30, gpu: None, net_down: 3_000_000, ..Default::default() });
        assert_eq!(m.mem.last(), Some(25.0));
        assert!(m.gpu.is_empty());
        assert_eq!(m.net_scale(), 5_000_000.0);
        assert_eq!(nice_ceiling(1.0), 1.0);
        assert_eq!(nice_ceiling(130.0), 200.0);
        assert_eq!(nice_ceiling(0.0), 1.0);
        assert_eq!(Meters::default().net_scale(), 100_000.0);
    }

    #[test]
    fn text() {
        assert_eq!(percent(41.6), "42%");
        assert_eq!(percent(140.0), "100%");
        assert_eq!(bytes(812), "812 B");
        assert_eq!(bytes(4300), "4.2 KB");
        assert_eq!(bytes(36 * 1024 * 1024), "36 MB");
        assert_eq!(rate(1_700_000_000), "1.6 GB/s");
        assert_eq!(memory(6_550_000_000, 16 << 30), "6.1 / 16 GB");
        assert_eq!(memory(1 << 30, 8 << 30), "1.0 / 8.0 GB");
    }
}
