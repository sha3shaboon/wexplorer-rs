//! The media app's model: which files it opens, how times read, the play
//! queue, the music library, subtitles, the time stretcher behind playback
//! speed, photo edits, the image viewport, audio/video sync and where the
//! mini player docks.
//!
//! The Windows side (`wex-media`) decodes, plays and draws; everything that
//! can be worked out without the OS is here, and tested.

pub mod edit;
pub mod library;
pub mod oauth;
pub mod queue;
pub mod spotify;
pub mod stretch;
pub mod subs;
pub mod sync;
pub mod view;
pub mod yt;

use crate::i18n::tr;
use std::path::Path;

/// What kind of file a path is, by its extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Image,
    Video,
    Audio,
    Pdf,
    Text,
    Other,
}

/// Images Windows' own codecs (WIC) read, plus those FFmpeg reads for us.
pub const IMAGE_EXTS: &[&str] = &[
    "jpg", "jpeg", "jpe", "jfif", "png", "gif", "bmp", "dib", "tif", "tiff", "ico", "webp", "heic", "heif", "avif", "jxr", "wdp", "dds",
    "tga",
];
pub const VIDEO_EXTS: &[&str] = &[
    "mp4", "m4v", "mkv", "webm", "avi", "mov", "wmv", "flv", "mpg", "mpeg", "m2ts", "mts", "ts", "3gp", "3g2", "ogv", "vob", "asf", "divx",
];
pub const AUDIO_EXTS: &[&str] = &[
    "mp3", "m4a", "aac", "flac", "wav", "ogg", "oga", "opus", "wma", "aiff", "aif", "alac", "ape", "mka", "ac3", "dts", "wv", "mid", "midi",
];
pub const TEXT_EXTS: &[&str] = &[
    "txt", "log", "md", "ini", "cfg", "conf", "toml", "json", "xml", "yaml", "yml", "csv", "tsv", "rs", "c", "h", "cpp", "hpp", "cs", "py",
    "js", "ts", "html", "htm", "css", "ps1", "bat", "cmd", "sh", "reg", "inf", "srt", "vtt",
];

/// The kind of `path`, by its extension (case does not matter).
pub fn kind(path: &Path) -> Kind {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return Kind::Other;
    };
    let ext = ext.to_ascii_lowercase();
    let e = ext.as_str();
    if IMAGE_EXTS.contains(&e) {
        Kind::Image
    } else if VIDEO_EXTS.contains(&e) {
        Kind::Video
    } else if AUDIO_EXTS.contains(&e) {
        Kind::Audio
    } else if e == "pdf" {
        Kind::Pdf
    } else if TEXT_EXTS.contains(&e) {
        Kind::Text
    } else {
        Kind::Other
    }
}

/// Whether the media app plays or shows `path` itself (not PDF or text,
/// which only Quick Look previews).
pub fn is_media(path: &Path) -> bool {
    matches!(kind(path), Kind::Image | Kind::Video | Kind::Audio)
}

/// A time for a player: "0:07", "3:04", "1:02:03". Negative and non-finite
/// times read as zero.
pub fn fmt_time(secs: f64) -> String {
    let s = if secs.is_finite() && secs > 0.0 { secs.floor() as u64 } else { 0 };
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// A duration for a list of songs: "42 min", "1 hr 5 min".
pub fn fmt_total(secs: f64) -> String {
    let m = if secs.is_finite() && secs > 0.0 { (secs / 60.0).round() as u64 } else { 0 };
    if m >= 60 {
        crate::i18n::tr_fmt("{h} hr {m} min", &[("h", &(m / 60)), ("m", &(m % 60))])
    } else {
        crate::i18n::tr_fmt("{n} min", &[("n", &m)])
    }
}

/// The playback speeds offered, slowest first.
pub const SPEEDS: &[f64] = &[0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0];

/// The next speed up (`up`) or down from `now`, staying within `SPEEDS`.
pub fn step_speed(now: f64, up: bool) -> f64 {
    if up {
        SPEEDS.iter().copied().find(|&s| s > now + 1e-6).unwrap_or(SPEEDS[SPEEDS.len() - 1])
    } else {
        SPEEDS.iter().rev().copied().find(|&s| s < now - 1e-6).unwrap_or(SPEEDS[0])
    }
}

/// A speed as a menu shows it: "Normal", "0.25×", "1.5×".
pub fn speed_label(s: f64) -> String {
    if (s - 1.0).abs() < 1e-6 {
        tr("Normal").into()
    } else {
        let t = format!("{s:.2}");
        let t = t.trim_end_matches('0').trim_end_matches('.');
        format!("{t}×")
    }
}

/// The files next to `current` that the viewer steps through, in the
/// order a folder lists them (natural order, case-insensitive), and
/// where `current` is among them. `names` are the folder's file names.
pub fn siblings<'a>(names: &'a [String], current: &str, want: Kind) -> (Vec<&'a str>, usize) {
    let mut v: Vec<&str> =
        names.iter().map(|s| s.as_str()).filter(|n| kind(Path::new(n)) == want || n.eq_ignore_ascii_case(current)).collect();
    v.sort_by(|a, b| crate::desktop::natural_cmp(a, b));
    let at = v.iter().position(|n| n.eq_ignore_ascii_case(current)).unwrap_or(0);
    (v, at)
}

/// Where the mini player docks: the corner of `work` nearest the window's
/// centre, `margin` in from the edges.
pub fn dock_corner(win: crate::Rect, work: crate::Rect, margin: f32) -> crate::Rect {
    let cx = win.x + win.w / 2.0;
    let cy = win.y + win.h / 2.0;
    let left = cx < work.x + work.w / 2.0;
    let top = cy < work.y + work.h / 2.0;
    let w = win.w.min(work.w - 2.0 * margin);
    let h = win.h.min(work.h - 2.0 * margin);
    let x = if left { work.x + margin } else { work.right() - margin - w };
    let y = if top { work.y + margin } else { work.bottom() - margin - h };
    crate::Rect::new(x, y, w, h)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Rect;

    #[test]
    fn kinds_by_extension() {
        assert_eq!(kind(Path::new(r"C:\a\b.JPG")), Kind::Image);
        assert_eq!(kind(Path::new("x.mkv")), Kind::Video);
        assert_eq!(kind(Path::new("x.flac")), Kind::Audio);
        assert_eq!(kind(Path::new("x.pdf")), Kind::Pdf);
        assert_eq!(kind(Path::new("x.rs")), Kind::Text);
        assert_eq!(kind(Path::new("x.exe")), Kind::Other);
        assert_eq!(kind(Path::new("noext")), Kind::Other);
        assert!(is_media(Path::new("a.webm")));
        assert!(!is_media(Path::new("a.txt")));
    }

    #[test]
    fn times() {
        assert_eq!(fmt_time(0.0), "0:00");
        assert_eq!(fmt_time(7.9), "0:07");
        assert_eq!(fmt_time(184.0), "3:04");
        assert_eq!(fmt_time(3723.0), "1:02:03");
        assert_eq!(fmt_time(-5.0), "0:00");
        assert_eq!(fmt_time(f64::NAN), "0:00");
        assert_eq!(fmt_total(42.0 * 60.0), "42 min");
        assert_eq!(fmt_total(65.0 * 60.0), "1 hr 5 min");
    }

    #[test]
    fn speeds() {
        assert_eq!(step_speed(1.0, true), 1.25);
        assert_eq!(step_speed(1.0, false), 0.75);
        assert_eq!(step_speed(2.0, true), 2.0);
        assert_eq!(step_speed(0.25, false), 0.25);
        assert_eq!(step_speed(1.1, false), 1.0);
        assert_eq!(speed_label(1.0), "Normal");
        assert_eq!(speed_label(0.25), "0.25×");
        assert_eq!(speed_label(1.5), "1.5×");
        assert_eq!(speed_label(2.0), "2×");
    }

    #[test]
    fn sibling_images_in_natural_order() {
        let names: Vec<String> = ["img10.jpg", "img2.png", "notes.txt", "img1.JPG", "clip.mp4"].map(String::from).into();
        let (v, at) = siblings(&names, "img2.png", Kind::Image);
        assert_eq!(v, vec!["img1.JPG", "img2.png", "img10.jpg"]);
        assert_eq!(at, 1);
    }

    #[test]
    fn mini_player_docks_to_nearest_corner() {
        let work = Rect::new(0.0, 0.0, 1920.0, 1040.0);
        let r = dock_corner(Rect::new(1500.0, 700.0, 400.0, 225.0), work, 16.0);
        assert_eq!(r, Rect::new(1504.0, 799.0, 400.0, 225.0));
        let r = dock_corner(Rect::new(100.0, 50.0, 400.0, 225.0), work, 16.0);
        assert_eq!(r, Rect::new(16.0, 16.0, 400.0, 225.0));
    }
}
