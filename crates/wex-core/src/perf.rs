//! Speed and memory measurements, and the budgets they must stay within.
//!
//! Every frame a surface draws is recorded under the surface's name (how
//! long building the frame took, how long the GPU flush and the present
//! took), and the moments a user waits for (Start opening, a folder
//! listing) are recorded as named latencies. The self-test checks them
//! against [`BUDGETS`] and writes them to its report.

use std::collections::BTreeMap;

/// One frame: milliseconds spent drawing (our code), ending the draw (the
/// device flush) and presenting it.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Frame {
    /// Waiting for a buffer to draw into (the screen paces frames here).
    pub wait: f32,
    pub draw: f32,
    pub end: f32,
    pub present: f32,
}

/// One refresh at 60 Hz.
pub const REFRESH_MS: f32 = 1000.0 / 60.0;

impl Frame {
    pub fn total(&self) -> f32 {
        self.wait + self.draw + self.end + self.present
    }

    /// The frame as the shell can answer for it: its work, its present, and
    /// at most one refresh of waiting for the screen. Waiting longer means
    /// the compositor missed refreshes (the CI machine has no display and
    /// draws in software); the GPU work our frames give it is `end`.
    pub fn paced(&self) -> f32 {
        self.wait.min(REFRESH_MS) + self.draw + self.end + self.present
    }
}

/// A distribution of times, kept as all its samples (a run records a few
/// thousand at most) with a cap: past it, every other sample is dropped,
/// which keeps the shape of the distribution.
#[derive(Debug, Clone, Default)]
pub struct Series {
    samples: Vec<f32>,
    /// Every `stride`th sample is kept.
    stride: u32,
    seen: u64,
    max: f32,
}

const CAP: usize = 4096;

impl Series {
    pub fn add(&mut self, v: f32) {
        self.max = self.max.max(v);
        self.seen += 1;
        let stride = self.stride.max(1) as u64;
        if self.seen % stride != 0 {
            return;
        }
        self.samples.push(v);
        if self.samples.len() >= CAP {
            let kept: Vec<f32> = self.samples.iter().copied().step_by(2).collect();
            self.samples = kept;
            self.stride = self.stride.max(1) * 2;
        }
    }

    pub fn count(&self) -> u64 {
        self.seen
    }

    pub fn max(&self) -> f32 {
        self.max
    }

    /// The `q` quantile (0..=1) of the kept samples, by nearest rank.
    pub fn quantile(&self, q: f32) -> f32 {
        if self.samples.is_empty() {
            return 0.0;
        }
        let mut s = self.samples.clone();
        s.sort_by(|a, b| a.total_cmp(b));
        let rank = ((q.clamp(0.0, 1.0) * s.len() as f32).ceil() as usize).clamp(1, s.len());
        s[rank - 1]
    }

    pub fn mean(&self) -> f32 {
        if self.samples.is_empty() {
            0.0
        } else {
            self.samples.iter().sum::<f32>() / self.samples.len() as f32
        }
    }
}

/// The frames of one surface.
#[derive(Debug, Clone, Default)]
pub struct FrameStats {
    pub total: Series,
    /// See [`Frame::paced`].
    pub paced: Series,
    pub draw: Series,
    pub end: Series,
    pub present: Series,
    pub wait: Series,
    /// Drawing plus EndDraw: the work a frame costs. The rest of a frame's
    /// time is waiting for the screen, which only paces it.
    pub work: Series,
    /// The first frame (resources made, fonts loaded) is kept apart.
    pub first: Option<Frame>,
}

/// Everything measured in a run.
#[derive(Debug, Clone, Default)]
pub struct Recorder {
    pub frames: BTreeMap<String, FrameStats>,
    pub latency: BTreeMap<String, Series>,
}

impl Recorder {
    pub fn frame(&mut self, surface: &str, f: Frame) {
        let s = self.frames.entry(surface.to_owned()).or_default();
        if s.first.is_none() {
            s.first = Some(f);
            return;
        }
        s.total.add(f.total());
        s.paced.add(f.paced());
        s.draw.add(f.draw);
        s.end.add(f.end);
        s.present.add(f.present);
        s.wait.add(f.wait);
        s.work.add(f.draw + f.end);
    }

    pub fn latency(&mut self, what: &str, ms: f32) {
        self.latency.entry(what.to_owned()).or_default().add(ms);
    }

    /// Every budget with what was measured; budgets with nothing measured
    /// are left out.
    pub fn against(&self, budgets: &[Budget], memory_mb: Option<f32>) -> Vec<Verdict> {
        budgets
            .iter()
            .filter_map(|b| {
                let got = match b.what {
                    What::Frames { surface, quantile } | What::Work { surface, quantile } => {
                        let work = matches!(b.what, What::Work { .. });
                        // For the worst surface, only surfaces with enough
                        // frames for a percentile to mean something.
                        let all: Vec<&Series> = self
                            .frames
                            .iter()
                            .filter(|(k, v)| k.as_str() == surface || (surface == "*" && v.total.count() >= MIN_FRAMES))
                            .map(|(_, v)| if work { &v.work } else { &v.paced })
                            .collect();
                        let n: u64 = all.iter().map(|s| s.count()).sum();
                        if n < 5 {
                            return None;
                        }
                        all.iter().map(|s| if quantile >= 1.0 { s.max() } else { s.quantile(quantile) }).fold(0.0, f32::max)
                    }
                    What::Latency { name, quantile } => {
                        let s = self.latency.get(name)?;
                        if quantile >= 1.0 {
                            s.max()
                        } else {
                            s.quantile(quantile)
                        }
                    }
                    What::Slowest { names } => {
                        let worst: Vec<f32> = names.iter().filter_map(|n| self.latency.get(*n)).map(|s| s.max()).collect();
                        if worst.is_empty() {
                            return None;
                        }
                        worst.into_iter().fold(0.0, f32::max)
                    }
                    What::Memory => memory_mb?,
                };
                Some(Verdict { name: b.name, limit: b.limit, got, ok: got <= b.limit })
            })
            .collect()
    }

    /// The measurements as JSON (for the self-test's report).
    pub fn to_json(&self) -> String {
        let r = |v: f32| (v * 100.0).round() / 100.0;
        let frames: Vec<String> = self
            .frames
            .iter()
            .map(|(k, s)| {
                format!(
                    "{:?}: {{\"frames\": {}, \"first_ms\": {}, \"p50_ms\": {}, \"p95_ms\": {}, \"paced_p95_ms\": {}, \"max_ms\": {}, \"draw_p95_ms\": {}, \"end_p95_ms\": {}, \"present_p95_ms\": {}, \"wait_p95_ms\": {}, \"work_p50_ms\": {}, \"work_p95_ms\": {}}}",
                    k,
                    s.total.count() + u64::from(s.first.is_some()),
                    r(s.first.map(|f| f.total()).unwrap_or(0.0)),
                    r(s.total.quantile(0.5)),
                    r(s.total.quantile(0.95)),
                    r(s.paced.quantile(0.95)),
                    r(s.total.max()),
                    r(s.draw.quantile(0.95)),
                    r(s.end.quantile(0.95)),
                    r(s.present.quantile(0.95)),
                    r(s.wait.quantile(0.95)),
                    r(s.work.quantile(0.5)),
                    r(s.work.quantile(0.95)),
                )
            })
            .collect();
        let lat: Vec<String> = self
            .latency
            .iter()
            .map(|(k, s)| format!("{:?}: {{\"n\": {}, \"p50_ms\": {}, \"max_ms\": {}}}", k, s.count(), r(s.quantile(0.5)), r(s.max())))
            .collect();
        format!("{{\"frames\": {{{}}}, \"latency\": {{{}}}}}", frames.join(", "), lat.join(", "))
    }
}

/// Frames a surface needs to count towards the worst surface's budgets.
pub const MIN_FRAMES: u64 = 20;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum What {
    /// The frames of one surface ("*": the worst surface), at a quantile
    /// (1.0: the slowest frame).
    Frames {
        surface: &'static str,
        quantile: f32,
    },
    /// Like `Frames`, but only the work (drawing and EndDraw), without
    /// the wait for the screen.
    Work {
        surface: &'static str,
        quantile: f32,
    },
    Latency {
        name: &'static str,
        quantile: f32,
    },
    /// The slowest of these latencies, each at its worst: the first
    /// time a surface opens, which the medians above leave out.
    Slowest {
        names: &'static [&'static str],
    },
    /// The shell's private memory at the end of the run, in MB.
    Memory,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Budget {
    pub name: &'static str,
    pub what: What,
    /// Milliseconds, or MB for memory.
    pub limit: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Verdict {
    pub name: &'static str,
    pub limit: f32,
    pub got: f32,
    pub ok: bool,
}

/// Latency names the shell records.
pub mod lat {
    pub const START_OPEN: &str = "start_open";
    pub const QUICK_OPEN: &str = "quick_settings_open";
    pub const CENTER_OPEN: &str = "notification_center_open";
    pub const SWITCHER_OPEN: &str = "switcher_open";
    pub const TASK_VIEW_OPEN: &str = "task_view_open";
    pub const FOLDER_OPEN: &str = "folder_window_open";
    pub const MENU_OPEN: &str = "menu_open";
    /// The Win+V / Win+. panel: created, drawn and shown.
    pub const CLIP_OPEN: &str = "clip_panel_open";
    /// Win+Shift+S: the screen copied and shown frozen under the toolbar.
    pub const SNIP_OPEN: &str = "screenshot_overlay_open";
    /// Alt+Space: the command palette created, listed and drawn.
    pub const PALETTE_OPEN: &str = "palette_open";
    pub const FIRST_FRAME: &str = "first_frame";
    /// The drawing work of a window's first frame each time it is shown:
    /// part of opening it, not of its animation, so kept apart from the
    /// frame budgets.
    pub const SHOWN_FRAME: &str = "frame_after_show";
    /// A key or click until the frame that answers it is on screen.
    pub const INPUT_TO_FRAME: &str = "input_to_frame";
}

/// The budgets the self-test holds the shell to. The CI machine draws in
/// software (no GPU) and is shared, so these are what a slow machine must
/// still manage; a real one does much better. Each is about three times
/// the slowest of recent CI runs (December 2026), so a real slowdown fails
/// and a busy runner does not.
pub const BUDGETS: &[Budget] = &[
    // Two refreshes at 60 Hz, counting at most one refresh of waiting for
    // the screen (see `Frame::paced`); the report keeps the full times.
    Budget { name: "frames_p95", what: What::Frames { surface: "*", quantile: 0.95 }, limit: 34.0 },
    Budget { name: "frame_work_p95", what: What::Work { surface: "*", quantile: 0.95 }, limit: 16.0 },
    Budget { name: "frame_work_p50", what: What::Work { surface: "*", quantile: 0.5 }, limit: 6.0 },
    Budget { name: "clip_panel_opens", what: What::Latency { name: lat::CLIP_OPEN, quantile: 0.5 }, limit: 25.0 },
    // Copies every screen, then draws that copy full screen.
    Budget { name: "screenshot_overlay_opens", what: What::Latency { name: lat::SNIP_OPEN, quantile: 0.5 }, limit: 100.0 },
    Budget { name: "palette_opens", what: What::Latency { name: lat::PALETTE_OPEN, quantile: 0.5 }, limit: 40.0 },
    Budget { name: "start_opens", what: What::Latency { name: lat::START_OPEN, quantile: 0.5 }, limit: 25.0 },
    Budget { name: "quick_settings_opens", what: What::Latency { name: lat::QUICK_OPEN, quantile: 0.5 }, limit: 25.0 },
    Budget { name: "notification_center_opens", what: What::Latency { name: lat::CENTER_OPEN, quantile: 0.5 }, limit: 25.0 },
    Budget { name: "switcher_opens", what: What::Latency { name: lat::SWITCHER_OPEN, quantile: 0.5 }, limit: 20.0 },
    Budget { name: "task_view_opens", what: What::Latency { name: lat::TASK_VIEW_OPEN, quantile: 0.5 }, limit: 40.0 },
    Budget { name: "folder_window_opens", what: What::Latency { name: lat::FOLDER_OPEN, quantile: 0.5 }, limit: 60.0 },
    Budget { name: "menus_open", what: What::Latency { name: lat::MENU_OPEN, quantile: 0.5 }, limit: 25.0 },
    // Four frames at 60 Hz: the work, and up to three waits for the screen
    // (the CI VM draws in software and measured 31 to 56 ms).
    Budget { name: "input_answered", what: What::Latency { name: lat::INPUT_TO_FRAME, quantile: 0.95 }, limit: 66.0 },
    Budget { name: "first_frame", what: What::Latency { name: lat::FIRST_FRAME, quantile: 1.0 }, limit: 400.0 },
    Budget { name: "frame_after_show_p95", what: What::Latency { name: lat::SHOWN_FRAME, quantile: 0.95 }, limit: 20.0 },
    // The first time counts too: a surface's first open pays for the
    // fonts, glyphs, pictures and windows made then.
    Budget { name: "slowest_first_open", what: What::Slowest { names: FIRST_OPENS }, limit: 150.0 },
    // Measured 102 to 105 MB once the Files stage let go of what it used.
    Budget { name: "private_memory", what: What::Memory, limit: 130.0 },
];

/// The openings whose worst time [`BUDGETS`] holds to `slowest_first_open`.
pub const FIRST_OPENS: &[&str] = &[
    lat::START_OPEN,
    lat::QUICK_OPEN,
    lat::CENTER_OPEN,
    lat::SWITCHER_OPEN,
    lat::TASK_VIEW_OPEN,
    lat::FOLDER_OPEN,
    lat::MENU_OPEN,
    lat::CLIP_OPEN,
    lat::PALETTE_OPEN,
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_open_has_a_budget() {
        let mut r = Recorder::default();
        r.latency(lat::START_OPEN, 5.0);
        r.latency(lat::START_OPEN, 4.0);
        r.latency(lat::CLIP_OPEN, 6.0);
        r.latency(lat::CLIP_OPEN, 300.0);
        let b = [Budget { name: "o", what: What::Slowest { names: FIRST_OPENS }, limit: 150.0 }];
        let v = r.against(&b, None);
        assert_eq!((v[0].got, v[0].ok), (300.0, false));
        assert!(Recorder::default().against(&b, None).is_empty());
    }

    #[test]
    fn frames_budget_counts_one_refresh_of_waiting() {
        let mut r = Recorder::default();
        for _ in 0..40 {
            // The compositor late: 30 ms waiting, 3 ms of our own.
            r.frame("taskbar", Frame { wait: 30.0, draw: 2.0, end: 1.0, present: 0.0 });
        }
        let b = [Budget { name: "f", what: What::Frames { surface: "*", quantile: 0.95 }, limit: 34.0 }];
        let v = r.against(&b, None);
        assert!(v[0].ok && (v[0].got - (REFRESH_MS + 3.0)).abs() < 0.01, "{v:?}");
        // Slow work still fails it.
        for _ in 0..400 {
            r.frame("taskbar", Frame { wait: 16.0, draw: 15.0, end: 6.0, present: 0.0 });
        }
        assert!(!r.against(&b, None)[0].ok);
        // The report keeps the full time.
        assert!(r.to_json().contains("\"paced_p95_ms\""));
        assert_eq!(r.frames["taskbar"].total.max(), 37.0);
    }

    #[test]
    fn quantiles() {
        let mut s = Series::default();
        for v in 1..=100 {
            s.add(v as f32);
        }
        assert_eq!(s.quantile(0.5), 50.0);
        assert_eq!(s.quantile(0.95), 95.0);
        assert_eq!(s.quantile(1.0), 100.0);
        assert_eq!(s.max(), 100.0);
        assert_eq!(s.count(), 100);
        assert!((s.mean() - 50.5).abs() < 1e-3);
        assert_eq!(Series::default().quantile(0.5), 0.0);
    }

    #[test]
    fn series_stays_bounded() {
        let mut s = Series::default();
        for v in 0..100_000 {
            s.add((v % 100) as f32);
        }
        assert!(s.samples.len() < CAP);
        assert_eq!(s.count(), 100_000);
        assert!((s.quantile(0.5) - 49.0).abs() <= 2.0);
        assert_eq!(s.max(), 99.0);
    }

    #[test]
    fn first_frame_kept_apart_and_budgets() {
        let mut r = Recorder::default();
        r.frame("start", Frame { wait: 0.0, draw: 200.0, end: 0.0, present: 0.0 });
        for _ in 0..20 {
            r.frame("start", Frame { wait: 0.0, draw: 4.0, end: 1.0, present: 1.0 });
            r.frame("taskbar", Frame { wait: 0.0, draw: 2.0, end: 0.5, present: 0.5 });
        }
        r.frame("taskbar", Frame { wait: 0.0, draw: 60.0, end: 0.0, present: 0.0 });
        assert_eq!(r.frames["start"].first.map(|f| f.total()), Some(200.0));
        assert_eq!(r.frames["start"].total.max(), 6.0);
        r.latency(lat::START_OPEN, 12.0);
        r.latency(lat::START_OPEN, 70.0);
        r.latency(lat::START_OPEN, 14.0);
        let v = r.against(BUDGETS, Some(100.0));
        let get = |n: &str| v.iter().find(|x| x.name == n).cloned();
        assert!(get("frames_p95").unwrap().ok);
        assert_eq!(get("frame_work_p50").unwrap().got, 5.0, "the worst surface");
        assert_eq!(get("start_opens").unwrap().got, 14.0);
        assert!(get("private_memory").unwrap().ok);
        // Nothing measured: no verdict.
        assert!(get("switcher_opens").is_none());
        let slow = r.against(&[Budget { name: "max", what: What::Frames { surface: "taskbar", quantile: 1.0 }, limit: 33.0 }], None);
        assert!(!slow[0].ok && slow[0].got == 60.0);
        assert!(r.to_json().contains("\"start\": {\"frames\": 21"));
    }
}

/// The global allocator, counting what Rust code holds: what the shell's
/// own data takes, told apart from what Windows' DLLs allocate on the
/// same heaps (the self-test's memory notes give both).
pub struct CountingAlloc;

static RUST_LIVE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

unsafe impl std::alloc::GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: std::alloc::Layout) -> *mut u8 {
        let p = unsafe { std::alloc::System.alloc(layout) };
        if !p.is_null() {
            RUST_LIVE.fetch_add(layout.size(), std::sync::atomic::Ordering::Relaxed);
        }
        p
    }

    unsafe fn alloc_zeroed(&self, layout: std::alloc::Layout) -> *mut u8 {
        let p = unsafe { std::alloc::System.alloc_zeroed(layout) };
        if !p.is_null() {
            RUST_LIVE.fetch_add(layout.size(), std::sync::atomic::Ordering::Relaxed);
        }
        p
    }

    unsafe fn dealloc(&self, p: *mut u8, layout: std::alloc::Layout) {
        unsafe { std::alloc::System.dealloc(p, layout) };
        RUST_LIVE.fetch_sub(layout.size(), std::sync::atomic::Ordering::Relaxed);
    }

    unsafe fn realloc(&self, p: *mut u8, layout: std::alloc::Layout, new_size: usize) -> *mut u8 {
        let q = unsafe { std::alloc::System.realloc(p, layout, new_size) };
        if !q.is_null() {
            RUST_LIVE.fetch_add(new_size, std::sync::atomic::Ordering::Relaxed);
            RUST_LIVE.fetch_sub(layout.size(), std::sync::atomic::Ordering::Relaxed);
        }
        q
    }
}

/// Bytes Rust code holds now, when [`CountingAlloc`] is the global
/// allocator (0 otherwise).
pub fn rust_live_bytes() -> usize {
    RUST_LIVE.load(std::sync::atomic::Ordering::Relaxed)
}

#[cfg(test)]
mod counting_tests {
    #[test]
    fn counts_what_is_held() {
        let a = super::CountingAlloc;
        let layout = std::alloc::Layout::from_size_align(4096, 8).unwrap();
        let before = super::rust_live_bytes();
        unsafe {
            let p = std::alloc::GlobalAlloc::alloc(&a, layout);
            assert_eq!(super::rust_live_bytes(), before + 4096);
            let q = std::alloc::GlobalAlloc::realloc(&a, p, layout, 8192);
            assert_eq!(super::rust_live_bytes(), before + 8192);
            std::alloc::GlobalAlloc::dealloc(&a, q, std::alloc::Layout::from_size_align(8192, 8).unwrap());
        }
        assert_eq!(super::rust_live_bytes(), before);
    }
}
