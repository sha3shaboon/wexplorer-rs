//! A stand-in for yt-dlp, for the self-test only: a copy of wex-media named
//! yt-dlp.exe, run with `WEX_FAKE_SAMPLES` set, answers like yt-dlp does
//! (search results, a video's streams, a download with progress lines) from
//! the self-test's sample files. The test machine has no YouTube.

use std::io::Write;
use std::path::{Path, PathBuf};

/// Whether this process is the stand-in, and what it answered with.
pub fn run_if_asked() -> Option<i32> {
    let exe = std::env::current_exe().ok()?;
    let stem = exe.file_stem()?.to_string_lossy().to_ascii_lowercase();
    let samples = std::env::var_os("WEX_FAKE_SAMPLES").map(PathBuf::from)?;
    if stem != "yt-dlp" {
        return None;
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    Some(answer(&args, &samples))
}

fn json_str(s: &str) -> String {
    serde_json::Value::String(s.to_string()).to_string()
}

fn video_json(samples: &Path, id: &str) -> String {
    let v = samples.join("ytvideo.mp4");
    let a = samples.join("ytaudio.m4a");
    let srt = samples.join("video.srt");
    format!(
        r#"{{"id": "{id}", "title": "Test pattern {id}", "channel": "wexplorer tests", "duration": 12, "view_count": 4321,
  "webpage_url": "https://www.youtube.com/watch?v={id}", "is_live": false, "thumbnail": "",
  "formats": [
    {{"format_id": "140", "ext": "m4a", "vcodec": "none", "acodec": "mp4a.40.2", "tbr": 128, "url": {a}, "protocol": "https"}},
    {{"format_id": "135", "ext": "mp4", "vcodec": "avc1.4d401e", "acodec": "none", "width": 960, "height": 540, "tbr": 900, "url": {v}, "protocol": "https"}}
  ],
  "subtitles": {{"en": [{{"ext": "srt", "url": {srt}, "name": "English"}}]}}}}"#,
        a = json_str(&a.to_string_lossy()),
        v = json_str(&v.to_string_lossy()),
        srt = json_str(&srt.to_string_lossy()),
    )
}

fn answer(args: &[String], samples: &Path) -> i32 {
    let out = std::io::stdout();
    let mut out = out.lock();
    if args.iter().any(|a| a == "--version") {
        let _ = writeln!(out, "2099.01.01 (wexplorer test stand-in)");
        return 0;
    }
    if args.iter().any(|a| a == "-U") {
        let _ = writeln!(out, "yt-dlp is up to date (2099.01.01)");
        return 0;
    }
    let last = args.last().cloned().unwrap_or_default();
    let id = wex_core::media::yt::video_id(&last).unwrap_or_else(|| "aaaaaaaaaaa".into());
    if let Some(q) = last.strip_prefix("ytsearch").and_then(|r| r.split_once(':')).map(|(_, q)| q.to_string()) {
        let entries: Vec<String> = ["aaaaaaaaaaa", "bbbbbbbbbbb", "ccccccccccc"]
            .iter()
            .enumerate()
            .map(|(i, id)| {
                format!(
                    r#"{{"id": "{id}", "title": {}, "channel": "wexplorer tests", "duration": {}, "view_count": {}}}"#,
                    json_str(&format!("{q} result {}", i + 1)),
                    12 + i * 60,
                    1500 * (i + 1)
                )
            })
            .collect();
        let _ = writeln!(out, r#"{{"_type": "playlist", "entries": [{}]}}"#, entries.join(", "));
        return 0;
    }
    if args.iter().any(|a| a == "--progress-template") {
        // A download: the folder is the -P that isn't "temp:".
        let mut dir = None;
        for w in args.windows(2) {
            if w[0] == "-P" && !w[1].starts_with("temp:") {
                dir = Some(PathBuf::from(&w[1]));
            }
        }
        let Some(dir) = dir else {
            eprintln!("ERROR: no folder");
            return 2;
        };
        let audio = args.iter().any(|a| a == "-x");
        let (src, name) = if audio {
            (samples.join("ytaudio.m4a"), format!("Test pattern [{id}].m4a"))
        } else {
            (samples.join("video.mp4"), format!("Test pattern [{id}].mp4"))
        };
        let total = std::fs::metadata(&src).map(|m| m.len()).unwrap_or(1_000_000);
        for i in 0..=10u64 {
            let _ = writeln!(out, "WEXP {} {total} 250000.0 {}", total * i / 10, 10 - i);
            let _ = out.flush();
            std::thread::sleep(std::time::Duration::from_millis(150));
        }
        let _ = std::fs::create_dir_all(&dir);
        let to = dir.join(name);
        if let Err(e) = std::fs::copy(&src, &to) {
            eprintln!("ERROR: {e}");
            return 1;
        }
        let _ = writeln!(out, "WEXF {}", to.display());
        return 0;
    }
    if args.iter().any(|a| a == "-J") {
        let _ = writeln!(out, "{}", video_json(samples, &id));
        return 0;
    }
    eprintln!("ERROR: the test stand-in doesn't know {args:?}");
    1
}
