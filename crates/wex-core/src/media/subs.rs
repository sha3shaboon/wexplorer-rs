//! Subtitles: SubRip (.srt) and WebVTT (.vtt) files parsed into cues, the
//! text of embedded ASS/SSA events cleaned for display, and the cues shown
//! at a moment.

/// One subtitle: shown from `start` to `end` seconds.
#[derive(Debug, Clone, PartialEq)]
pub struct Cue {
    pub start: f64,
    pub end: f64,
    /// Lines separated by '\n', markup removed.
    pub text: String,
}

/// Parses an .srt or .vtt file (the format is told apart by its header).
/// Broken cues are skipped; cues come back ordered by start.
pub fn parse(src: &str) -> Vec<Cue> {
    let src = src.trim_start_matches('\u{feff}').replace("\r\n", "\n").replace('\r', "\n");
    let mut cues = Vec::new();
    for block in src.split("\n\n") {
        let mut lines = block.lines().map(str::trim_end).skip_while(|l| l.trim().is_empty());
        let mut first = match lines.next() {
            Some(l) => l,
            None => continue,
        };
        if first.starts_with("WEBVTT") || first.starts_with("NOTE") || first.starts_with("STYLE") || first.starts_with("REGION") {
            continue;
        }
        if !first.contains("-->") {
            // A cue number (SRT) or identifier (VTT).
            first = match lines.next() {
                Some(l) => l,
                None => continue,
            };
        }
        let Some((a, b)) = first.split_once("-->") else { continue };
        let b = b.split_whitespace().next().unwrap_or("");
        let (Some(start), Some(end)) = (timestamp(a.trim()), timestamp(b)) else { continue };
        let text: Vec<String> = lines.map(clean).filter(|l| !l.is_empty()).collect();
        if text.is_empty() || end < start {
            continue;
        }
        cues.push(Cue { start, end, text: text.join("\n") });
    }
    cues.sort_by(|a, b| a.start.total_cmp(&b.start));
    cues
}

/// "01:02:03,456", "01:02:03.456", "02:03.456" (VTT may omit hours).
pub fn timestamp(s: &str) -> Option<f64> {
    let s = s.replace(',', ".");
    let parts: Vec<&str> = s.split(':').collect();
    let (h, m, sec) = match parts.as_slice() {
        [h, m, s] => (h.parse::<f64>().ok()?, m.parse::<f64>().ok()?, s.parse::<f64>().ok()?),
        [m, s] => (0.0, m.parse::<f64>().ok()?, s.parse::<f64>().ok()?),
        _ => return None,
    };
    if m >= 60.0 || sec >= 60.0 || h < 0.0 || m < 0.0 || sec < 0.0 {
        return None;
    }
    Some(h * 3600.0 + m * 60.0 + sec)
}

/// A line without markup: <i>, <b>, <font ...>, VTT voice/class tags and
/// timestamps, and ASS override blocks like {\an8}.
pub fn clean(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut depth_tag = false;
    let mut depth_brace = false;
    for c in line.chars() {
        match c {
            '<' if !depth_brace => depth_tag = true,
            '>' if depth_tag => depth_tag = false,
            '{' if !depth_tag => depth_brace = true,
            '}' if depth_brace => depth_brace = false,
            _ if depth_tag || depth_brace => {}
            _ => out.push(c),
        }
    }
    out.replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&nbsp;", " ").trim().to_string()
}

/// The text of an embedded ASS/SSA event as FFmpeg gives it
/// ("ReadOrder,Layer,Style,Name,MarginL,MarginR,MarginV,Effect,Text"):
/// the text field with override blocks removed and \N as line breaks.
pub fn ass_text(event: &str) -> String {
    // A full "Dialogue:" line has Start and End where FFmpeg's packet
    // text has ReadOrder: one field more before the text.
    let (event, fields) = match event.strip_prefix("Dialogue:") {
        Some(rest) => (rest.trim_start(), 10),
        None => (event, 9),
    };
    let text = event.splitn(fields, ',').nth(fields - 1).unwrap_or(event);
    let text = text.replace("\\N", "\n").replace("\\n", "\n").replace("\\h", " ");
    text.split('\n').map(clean).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n")
}

/// The cues showing at `t` (several may overlap).
pub fn active(cues: &[Cue], t: f64) -> Vec<&Cue> {
    // Cues are ordered by start: everything after the first that starts
    // later than t is out.
    let end = cues.partition_point(|c| c.start <= t);
    cues[..end].iter().filter(|c| c.end > t).collect()
}

/// The subtitle files that go with a video: same stem, .srt or .vtt,
/// possibly with a language between ("movie.en.srt"). `names` are the
/// folder's file names; returns (file name, label) pairs.
pub fn sidecars(names: &[String], video: &str) -> Vec<(String, String)> {
    let stem = match video.rsplit_once('.') {
        Some((s, _)) => s,
        None => video,
    };
    let stem_l = stem.to_lowercase();
    let mut out = Vec::new();
    for n in names {
        let l = n.to_lowercase();
        let Some(base) = l.strip_suffix(".srt").or_else(|| l.strip_suffix(".vtt")) else { continue };
        if base == stem_l {
            out.push((n.clone(), "External".to_string()));
        } else if let Some(lang) = base.strip_prefix(&stem_l).and_then(|r| r.strip_prefix('.')) {
            if !lang.is_empty() && !lang.contains('.') {
                out.push((n.clone(), lang.to_uppercase()));
            }
        }
    }
    out.sort();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRT: &str = "\u{feff}1\r\n00:00:01,000 --> 00:00:03,500\r\n<i>Hello</i> there\r\n\r\n2\r\n00:00:03,000 --> 00:00:05,000\r\n{\\an8}Second\r\nline two\r\n\r\n3\r\nbroken --> nope\r\nx\r\n";

    #[test]
    fn parses_srt() {
        let c = parse(SRT);
        assert_eq!(c.len(), 2);
        assert_eq!(c[0], Cue { start: 1.0, end: 3.5, text: "Hello there".into() });
        assert_eq!(c[1].text, "Second\nline two");
        assert_eq!(c[1].start, 3.0);
    }

    #[test]
    fn parses_vtt() {
        let v = "WEBVTT\n\nNOTE a comment\n\nintro\n00:01.000 --> 00:02.000 align:start\n<v Roger>Hi &amp; bye\n\n01:00:00.000 --> 01:00:01.500\nLate\n";
        let c = parse(v);
        assert_eq!(c.len(), 2);
        assert_eq!(c[0], Cue { start: 1.0, end: 2.0, text: "Hi & bye".into() });
        assert_eq!(c[1].start, 3600.0);
    }

    #[test]
    fn timestamps() {
        assert_eq!(timestamp("00:00:01,250"), Some(1.25));
        assert_eq!(timestamp("01:30.5"), Some(90.5));
        assert_eq!(timestamp("00:61:00,000"), None);
        assert_eq!(timestamp("x"), None);
    }

    #[test]
    fn active_cues_overlap() {
        let c = parse(SRT);
        assert!(active(&c, 0.5).is_empty());
        assert_eq!(active(&c, 2.0).len(), 1);
        assert_eq!(active(&c, 3.2).len(), 2);
        assert_eq!(active(&c, 4.0)[0].text, "Second\nline two");
        assert!(active(&c, 5.0).is_empty());
    }

    #[test]
    fn ass_events() {
        assert_eq!(ass_text("0,0,Default,,0,0,0,,{\\i1}Hello{\\i0}\\Nworld, again"), "Hello\nworld, again");
        assert_eq!(ass_text("Dialogue: 0,0:00:01.00,0:00:02.00,Default,,0,0,0,,Hi"), "Hi");
    }

    #[test]
    fn sidecar_files() {
        let names: Vec<String> =
            ["Movie.mkv", "movie.srt", "Movie.en.srt", "Movie.fr.vtt", "Other.srt", "Movie.en.forced.srt"].map(String::from).into();
        let s = sidecars(&names, "Movie.mkv");
        assert_eq!(
            s,
            vec![("Movie.en.srt".into(), "EN".into()), ("Movie.fr.vtt".into(), "FR".into()), ("movie.srt".into(), "External".into())]
        );
    }
}
