//! Screenshots and screen recording: what to capture, what the files are
//! called and how FFmpeg is asked to encode a recording. The capture
//! itself and the overlay live in the shell.

use crate::geom::{PxRect, Rect};

/// What the overlay takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Drag out a rectangle.
    Region,
    /// Click a window.
    Window,
    /// Click a screen.
    Screen,
}

impl Mode {
    pub const ALL: [Mode; 3] = [Mode::Region, Mode::Window, Mode::Screen];

    pub fn title(self) -> &'static str {
        match self {
            Mode::Region => "Rectangle",
            Mode::Window => "Window",
            Mode::Screen => "Full screen",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Mode::Region => "Drag to choose an area",
            Mode::Window => "Click a window",
            Mode::Screen => "Click a screen",
        }
    }
}

/// A picture or a video; or, with no toolbar, the text in an area
/// (Win+Shift+T) or a colour under the pointer (Win+Shift+C).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    Screenshot,
    Record,
    Text,
    Color,
    /// The screen ruler.
    Ruler,
}

impl Purpose {
    /// The overlay shows the screenshot toolbar.
    pub fn toolbar(self) -> bool {
        matches!(self, Purpose::Screenshot | Purpose::Record)
    }
}

/// The rectangle between where a drag started and where it is now, with
/// both corners' pixels in it, kept inside `bounds`.
pub fn drag_rect(a: (i32, i32), b: (i32, i32), bounds: PxRect) -> PxRect {
    let r = PxRect::new(a.0.min(b.0), a.1.min(b.1), a.0.max(b.0) + 1, a.1.max(b.1) + 1);
    clamp(r, bounds)
}

/// `r` cut to what lies inside `bounds` (empty when they do not meet).
pub fn clamp(r: PxRect, bounds: PxRect) -> PxRect {
    let l = r.left.max(bounds.left);
    let t = r.top.max(bounds.top);
    let rt = r.right.min(bounds.right).max(l);
    let b = r.bottom.min(bounds.bottom).max(t);
    PxRect::new(l, t, rt, b)
}

/// Smallest drag that counts as a choice (a click is not one).
pub const MIN_DRAG: i32 = 4;

pub fn big_enough(r: PxRect) -> bool {
    r.width() >= MIN_DRAG && r.height() >= MIN_DRAG
}

/// `r` with an even width and height (video encoders halve the colour
/// planes), shrunk by at most one pixel each way; at least 2 x 2.
pub fn even(r: PxRect) -> PxRect {
    let w = (r.width() & !1).max(2);
    let h = (r.height() & !1).max(2);
    PxRect::new(r.left, r.top, r.left + w, r.top + h)
}

/// The first window (top of the z-order first) under the point.
pub fn window_at(windows: &[PxRect], x: i32, y: i32) -> Option<usize> {
    windows.iter().position(|w| w.contains(x, y))
}

/// "1280 × 720".
pub fn size_label(r: PxRect) -> String {
    format!("{} \u{d7} {}", r.width(), r.height())
}

/// A local date and time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Stamp {
    pub year: u16,
    pub month: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
}

/// "Screenshot 2026-12-21 101530.png", as Windows names them (sortable).
pub fn file_name(kind: &str, t: Stamp, ext: &str) -> String {
    format!("{kind} {:04}-{:02}-{:02} {:02}{:02}{:02}.{ext}", t.year, t.month, t.day, t.hour, t.minute, t.second)
}

/// `name` or, if `exists` says it is taken, "name (2)", "name (3)"…
pub fn unique_name(name: &str, exists: impl Fn(&str) -> bool) -> String {
    if !exists(name) {
        return name.to_owned();
    }
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    (2..).map(|n| format!("{stem} ({n}){ext}")).find(|c| !exists(c)).expect("some name is free")
}

/// "0:07", "12:30", "1:02:03".
pub fn elapsed(secs: u64) -> String {
    let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// H.264 through Windows' own Media Foundation encoder (hardware where
/// there is some), then Cisco's OpenH264, then FFmpeg's MPEG-4 Part 2,
/// which every build has.
pub const ENCODERS: [&str; 3] = ["h264_mf", "libopenh264", "mpeg4"];

/// The encoders from [`ENCODERS`] that `ffmpeg -encoders` lists, best first.
pub fn encoders_listed(listing: &str) -> Vec<&'static str> {
    let names: Vec<&str> = listing
        .lines()
        .filter_map(|l| {
            let mut w = l.split_whitespace();
            let flags = w.next()?;
            // " V....D h264_mf   H264 via MediaFoundation"
            (flags.len() == 6 && flags.starts_with('V')).then(|| w.next()).flatten()
        })
        .collect();
    ENCODERS.iter().copied().filter(|e| names.contains(e)).collect()
}

/// A reasonable bit rate for a screen video: about 0.1 bit a pixel a
/// frame, between 2 and 40 Mbit/s.
pub fn bit_rate(w: u32, h: u32, fps: u32) -> u64 {
    ((w as u64 * h as u64 * fps as u64) / 10).clamp(2_000_000, 40_000_000)
}

/// Frames a second: what the config asks, kept between 5 and 60.
pub fn fps(asked: u32) -> u32 {
    asked.clamp(5, 60)
}

/// FFmpeg's arguments to read `w` x `h` BGRX frames from standard input,
/// stamped with the time they arrive (frames the capture could not make
/// in time are filled in), and encode them with `encoder` into `out`.
pub fn record_args(encoder: &str, w: u32, h: u32, fps: u32, out: &str) -> Vec<String> {
    let mut a: Vec<String> = [
        "-hide_banner",
        "-loglevel",
        "error",
        "-y",
        "-use_wallclock_as_timestamps",
        "1",
        "-f",
        "rawvideo",
        "-pix_fmt",
        "bgr0",
        "-video_size",
        &format!("{w}x{h}"),
        "-framerate",
        &fps.to_string(),
        "-i",
        "-",
        "-fps_mode",
        "cfr",
        "-r",
        &fps.to_string(),
        "-c:v",
        encoder,
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let rate = bit_rate(w, h, fps).to_string();
    match encoder {
        "h264_mf" => a.extend(["-pix_fmt", "nv12", "-b:v", &rate].map(String::from)),
        "libopenh264" => a.extend(["-pix_fmt", "yuv420p", "-b:v", &rate].map(String::from)),
        _ => a.extend(["-pix_fmt", "yuv420p", "-q:v", "3"].map(String::from)),
    }
    a.extend(["-movflags", "+faststart", out].map(String::from));
    a
}

/// FFmpeg's arguments to check that `encoder` works on this machine (a
/// tenth of a second of a blank picture, thrown away).
pub fn probe_args(encoder: &str) -> Vec<String> {
    let pix = if encoder == "h264_mf" { "nv12" } else { "yuv420p" };
    [
        "-hide_banner",
        "-loglevel",
        "error",
        "-f",
        "lavfi",
        "-i",
        "color=c=black:s=128x72:r=10:d=0.3",
        "-c:v",
        encoder,
        "-pix_fmt",
        pix,
        "-f",
        "null",
        "-",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

/// Where the toolbar's buttons go: the purpose toggle (picture, video),
/// the three modes, then close; `x`, `y` is its top-left corner and `b`
/// a button's size. Returns the toolbar's rectangle and each button's.
pub fn toolbar(x: f32, y: f32, b: f32, gap: f32, sep: f32) -> (Rect, [Rect; 6]) {
    let mut out = [Rect::new(0.0, 0.0, 0.0, 0.0); 6];
    let mut cx = x + gap;
    for (i, slot) in out.iter_mut().enumerate() {
        if i == 2 || i == 5 {
            cx += sep;
        }
        *slot = Rect::new(cx, y + gap, b, b);
        cx += b + gap;
    }
    (Rect::new(x, y, cx - x, b + 2.0 * gap), out)
}

/// How many captures to keep for the toasts' Save buttons.
pub const KEEP_CAPTURES: usize = 20;

/// Of `names` (a folder's captures), the ones to delete so `keep` stay:
/// the oldest, which the names sort first.
pub fn old_captures(mut names: Vec<String>, keep: usize) -> Vec<String> {
    names.sort();
    let n = names.len().saturating_sub(keep);
    names.truncate(n);
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drags_in_any_direction() {
        let b = PxRect::new(-1920, 0, 1920, 1080);
        assert_eq!(drag_rect((10, 10), (19, 29), b), PxRect::new(10, 10, 20, 30));
        assert_eq!(drag_rect((19, 29), (10, 10), b), PxRect::new(10, 10, 20, 30));
        // Off the screens: cut.
        assert_eq!(drag_rect((-2000, -5), (5, 5), b), PxRect::new(-1920, 0, 6, 6));
        assert!(!big_enough(drag_rect((5, 5), (6, 6), b)));
        assert!(big_enough(drag_rect((5, 5), (8, 8), b)));
        assert!(clamp(PxRect::new(3000, 0, 3100, 10), b).is_empty());
    }

    #[test]
    fn even_sizes_for_video() {
        assert_eq!(even(PxRect::new(5, 5, 106, 56)), PxRect::new(5, 5, 105, 55));
        assert_eq!(even(PxRect::new(0, 0, 1, 1)), PxRect::new(0, 0, 2, 2));
        assert_eq!(even(PxRect::new(0, 0, 1920, 1080)), PxRect::new(0, 0, 1920, 1080));
    }

    #[test]
    fn topmost_window_wins() {
        let ws = [PxRect::new(100, 100, 200, 200), PxRect::new(0, 0, 500, 500)];
        assert_eq!(window_at(&ws, 150, 150), Some(0));
        assert_eq!(window_at(&ws, 50, 50), Some(1));
        assert_eq!(window_at(&ws, 600, 50), None);
    }

    #[test]
    fn names_and_times() {
        let t = Stamp { year: 2026, month: 12, day: 1, hour: 9, minute: 5, second: 7 };
        assert_eq!(file_name("Screenshot", t, "png"), "Screenshot 2026-12-01 090507.png");
        let taken = ["a.png", "a (2).png"];
        assert_eq!(unique_name("a.png", |n| taken.contains(&n)), "a (3).png");
        assert_eq!(unique_name("b.png", |n| taken.contains(&n)), "b.png");
        assert_eq!(unique_name("noext", |n| n == "noext"), "noext (2)");
        assert_eq!(elapsed(7), "0:07");
        assert_eq!(elapsed(750), "12:30");
        assert_eq!(elapsed(3723), "1:02:03");
        assert_eq!(size_label(PxRect::new(0, 0, 1280, 720)), "1280 \u{d7} 720");
    }

    #[test]
    fn picks_encoders_from_the_listing() {
        let listing = "Encoders:\n V..... = Video\n ------\n V....D libopenh264          OpenH264 H.264\n V....D h264_mf              H264 via MediaFoundation\n V....D mpeg4                MPEG-4 part 2\n A....D aac                  AAC\n";
        assert_eq!(encoders_listed(listing), vec!["h264_mf", "libopenh264", "mpeg4"]);
        assert_eq!(encoders_listed(" V....D mpeg4   MPEG-4\n"), vec!["mpeg4"]);
        assert!(encoders_listed("").is_empty());
    }

    #[test]
    fn ffmpeg_arguments() {
        let a = record_args("h264_mf", 1920, 1080, 30, "C:\\v.mp4");
        let s = a.join(" ");
        assert!(s.contains("-f rawvideo -pix_fmt bgr0 -video_size 1920x1080 -framerate 30 -i -"), "{s}");
        assert!(s.contains("-c:v h264_mf -pix_fmt nv12 -b:v 6220800"), "{s}");
        assert_eq!(a.last().unwrap(), "C:\\v.mp4");
        let m = record_args("mpeg4", 320, 240, 30, "o.mp4").join(" ");
        assert!(m.contains("-c:v mpeg4 -pix_fmt yuv420p -q:v 3"), "{m}");
        assert_eq!(bit_rate(320, 240, 30), 2_000_000);
        assert_eq!(fps(0), 5);
        assert_eq!(fps(240), 60);
        assert!(probe_args("libopenh264").join(" ").contains("-c:v libopenh264 -pix_fmt yuv420p -f null -"));
    }

    #[test]
    fn toolbar_lays_out_left_to_right() {
        let (bar, b) = toolbar(100.0, 10.0, 40.0, 4.0, 12.0);
        assert_eq!(b[0], Rect::new(104.0, 14.0, 40.0, 40.0));
        assert_eq!(b[1].x, 148.0);
        // A gap between the toggle and the modes, and before close.
        assert_eq!(b[2].x, 148.0 + 44.0 + 12.0);
        assert_eq!(b[5].x, b[4].x + 44.0 + 12.0);
        assert_eq!(bar.w, b[5].x + 44.0 - 100.0);
        assert_eq!(bar.h, 48.0);
    }

    #[test]
    fn keeps_the_newest_captures() {
        let names: Vec<String> = ["c 3.png", "c 1.png", "c 2.png"].iter().map(|s| s.to_string()).collect();
        assert_eq!(old_captures(names.clone(), 2), vec!["c 1.png"]);
        assert!(old_captures(names, 5).is_empty());
    }
}
