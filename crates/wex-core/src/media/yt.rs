//! YouTube: what yt-dlp reports about a video (`yt-dlp -J`), which of its
//! streams the player opens, the arguments for searching and downloading,
//! yt-dlp's progress lines, and the YouTube Data API's lists (the signed-in
//! account's subscriptions and playlists). yt-dlp is the user's own copy;
//! wexplorer only runs it.

use crate::i18n::{tr, tr_fmt};
use serde_json::Value;

/// A stream yt-dlp offers.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Format {
    pub id: String,
    pub ext: String,
    /// Empty when the stream has no video ("none" in yt-dlp's JSON).
    pub vcodec: String,
    /// Empty when the stream has no audio.
    pub acodec: String,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    /// Total bitrate, kbit/s.
    pub tbr: f64,
    pub url: String,
    pub protocol: String,
    /// Headers the stream's server wants (User-Agent, Referer...).
    pub headers: Vec<(String, String)>,
    pub note: String,
}

impl Format {
    pub fn has_video(&self) -> bool {
        !self.vcodec.is_empty()
    }
    pub fn has_audio(&self) -> bool {
        !self.acodec.is_empty()
    }
    /// A plain download the player can open (not DASH or HLS manifests).
    pub fn direct(&self) -> bool {
        matches!(self.protocol.as_str(), "https" | "http" | "")
    }
    /// How much the player likes the video codec (software decoding cost).
    fn codec_rank(&self) -> u32 {
        let c = self.vcodec.to_ascii_lowercase();
        if c.starts_with("avc1") || c.starts_with("h264") {
            3
        } else if c.starts_with("vp09") || c.starts_with("vp9") {
            2
        } else if c.starts_with("av01") {
            1
        } else {
            0
        }
    }
}

/// A subtitle track yt-dlp lists.
#[derive(Debug, Clone, PartialEq)]
pub struct SubTrack {
    pub lang: String,
    pub name: String,
    pub url: String,
    pub ext: String,
    /// YouTube's automatic captions.
    pub auto: bool,
}

/// One video, as `yt-dlp -J URL` describes it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Video {
    pub id: String,
    pub title: String,
    pub channel: String,
    pub duration: f64,
    pub thumbnail: String,
    pub views: u64,
    /// `20240102`
    pub date: String,
    pub url: String,
    pub description: String,
    pub live: bool,
    pub formats: Vec<Format>,
    pub subs: Vec<SubTrack>,
}

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string()
}

fn codec(v: &Value, k: &str) -> String {
    match v.get(k).and_then(|x| x.as_str()) {
        None | Some("none") => String::new(),
        Some(c) => c.to_string(),
    }
}

fn num(v: &Value, k: &str) -> f64 {
    v.get(k).and_then(|x| x.as_f64()).unwrap_or(0.0)
}

/// The largest thumbnail's URL.
fn best_thumb(v: &Value) -> String {
    let mut best = s(v, "thumbnail");
    let mut area = 0.0;
    for t in v.get("thumbnails").and_then(|t| t.as_array()).into_iter().flatten() {
        let a = num(t, "width") * num(t, "height");
        if a > area || (best.is_empty() && !s(t, "url").is_empty()) {
            area = a;
            best = s(t, "url");
        }
    }
    best
}

impl Video {
    pub fn parse(json: &str) -> Result<Video, String> {
        let v: Value = serde_json::from_str(json).map_err(|e| format!("yt-dlp's answer: {e}"))?;
        Ok(Self::from_value(&v))
    }

    fn from_value(v: &Value) -> Video {
        let mut formats = Vec::new();
        for f in v.get("formats").and_then(|f| f.as_array()).into_iter().flatten() {
            let headers = f
                .get("http_headers")
                .and_then(|h| h.as_object())
                .map(|o| o.iter().filter_map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_string()))).collect())
                .unwrap_or_default();
            formats.push(Format {
                id: s(f, "format_id"),
                ext: s(f, "ext"),
                vcodec: codec(f, "vcodec"),
                acodec: codec(f, "acodec"),
                width: num(f, "width") as u32,
                height: num(f, "height") as u32,
                fps: num(f, "fps"),
                tbr: num(f, "tbr"),
                url: s(f, "url"),
                protocol: s(f, "protocol"),
                headers,
                note: s(f, "format_note"),
            });
        }
        let mut subs = Vec::new();
        for (key, auto) in [("subtitles", false), ("automatic_captions", true)] {
            for (lang, list) in v.get(key).and_then(|x| x.as_object()).into_iter().flatten() {
                // A format the player parses: VTT first, then SRT.
                let list: Vec<&Value> = list.as_array().into_iter().flatten().collect();
                let pick = list.iter().find(|t| s(t, "ext") == "vtt").or_else(|| list.iter().find(|t| s(t, "ext") == "srt"));
                if let Some(t) = pick {
                    subs.push(SubTrack { lang: lang.clone(), name: s(t, "name"), url: s(t, "url"), ext: s(t, "ext"), auto });
                }
            }
        }
        Video {
            id: s(v, "id"),
            title: s(v, "title"),
            channel: if s(v, "channel").is_empty() { s(v, "uploader") } else { s(v, "channel") },
            duration: num(v, "duration"),
            thumbnail: best_thumb(v),
            views: v.get("view_count").and_then(|x| x.as_u64()).unwrap_or(0),
            date: s(v, "upload_date"),
            url: if s(v, "webpage_url").is_empty() { watch_url(&s(v, "id")) } else { s(v, "webpage_url") },
            description: s(v, "description"),
            live: v.get("is_live").and_then(|x| x.as_bool()).unwrap_or(false),
            formats,
            subs,
        }
    }
}

pub fn watch_url(id: &str) -> String {
    format!("https://www.youtube.com/watch?v={id}")
}

/// A YouTube video id from a URL (watch, youtu.be, shorts, embed) or a bare id.
pub fn video_id(text: &str) -> Option<String> {
    let t = text.trim();
    let ok = |id: &str| id.len() == 11 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if ok(t) {
        return Some(t.to_string());
    }
    let rest = t.split_once("://").map(|(_, r)| r).unwrap_or(t);
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = host.trim_start_matches("www.").trim_start_matches("m.").trim_start_matches("music.");
    let id = match host {
        "youtu.be" => path.split(['?', '&', '/']).next().unwrap_or(""),
        "youtube.com" | "youtube-nocookie.com" => {
            if let Some(q) = path.strip_prefix("watch?") {
                q.split('&').find_map(|kv| kv.strip_prefix("v=")).unwrap_or("")
            } else if let Some(p) =
                path.strip_prefix("shorts/").or_else(|| path.strip_prefix("embed/")).or_else(|| path.strip_prefix("live/"))
            {
                p.split(['?', '&', '/']).next().unwrap_or("")
            } else {
                ""
            }
        }
        _ => "",
    };
    ok(id).then(|| id.to_string())
}

/// What the player opens: one stream with both, or video and audio apart.
#[derive(Debug, Clone, PartialEq)]
pub struct Streams {
    pub video: Option<Format>,
    pub audio: Option<Format>,
}

/// The streams for a screen `max_height` tall (0: any), or sound only.
/// Video: the tallest that fits, then the cheapest codec to decode, then
/// the highest bitrate; audio: the best bitrate, AAC first on a tie.
pub fn pick(formats: &[Format], max_height: u32, audio_only: bool) -> Option<Streams> {
    let direct: Vec<&Format> = formats.iter().filter(|f| f.direct() && !f.url.is_empty()).collect();
    let audio = direct
        .iter()
        .filter(|f| f.has_audio() && !f.has_video())
        .max_by(|a, b| a.tbr.total_cmp(&b.tbr).then((a.ext == "m4a").cmp(&(b.ext == "m4a"))))
        .map(|f| (*f).clone());
    if audio_only {
        let a = audio.or_else(|| direct.iter().filter(|f| f.has_audio()).min_by(|a, b| a.height.cmp(&b.height)).map(|f| (*f).clone()))?;
        return Some(Streams { video: None, audio: Some(a) });
    }
    let fits = |f: &&&Format| max_height == 0 || f.height <= max_height;
    let key = |f: &Format| (f.height.min(if max_height == 0 { u32::MAX } else { max_height }), f.codec_rank(), (f.tbr * 10.0) as u64);
    let video_only = direct.iter().filter(|f| f.has_video() && !f.has_audio() && f.codec_rank() > 0).filter(fits).max_by_key(|f| key(f));
    let muxed = direct.iter().filter(|f| f.has_video() && f.has_audio()).filter(fits).max_by_key(|f| key(f));
    match (video_only, muxed, audio) {
        // A separate video stream only when it is better than the muxed one.
        (Some(v), Some(m), Some(a)) if v.height > m.height => Some(Streams { video: Some((*v).clone()), audio: Some(a) }),
        (_, Some(m), _) => Some(Streams { video: Some((*m).clone()), audio: None }),
        (Some(v), None, a) => Some(Streams { video: Some((*v).clone()), audio: a }),
        (None, None, Some(a)) => Some(Streams { video: None, audio: Some(a) }),
        _ => None,
    }
}

/// The heights a video comes in (for the quality menu), tallest first.
pub fn heights(formats: &[Format]) -> Vec<u32> {
    let mut h: Vec<u32> = formats.iter().filter(|f| f.has_video() && f.direct() && f.height > 0).map(|f| f.height).collect();
    h.sort_unstable_by(|a, b| b.cmp(a));
    h.dedup();
    h
}

/// A search result or playlist entry (`--flat-playlist`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Entry {
    pub id: String,
    pub title: String,
    pub channel: String,
    pub duration: f64,
    pub thumbnail: String,
    pub views: u64,
}

/// The entries of `yt-dlp -J --flat-playlist "ytsearch20:..."` (or a playlist URL).
pub fn entries(json: &str) -> Result<Vec<Entry>, String> {
    let v: Value = serde_json::from_str(json).map_err(|e| format!("yt-dlp's answer: {e}"))?;
    Ok(v.get("entries")
        .and_then(|e| e.as_array())
        .into_iter()
        .flatten()
        .filter(|e| !s(e, "id").is_empty())
        .map(|e| Entry {
            id: s(e, "id"),
            title: s(e, "title"),
            channel: if s(e, "channel").is_empty() { s(e, "uploader") } else { s(e, "channel") },
            duration: num(e, "duration"),
            thumbnail: {
                let t = best_thumb(e);
                if t.is_empty() {
                    thumb_url(&s(e, "id"))
                } else {
                    t
                }
            },
            views: e.get("view_count").and_then(|x| x.as_u64()).unwrap_or(0),
        })
        .collect())
}

/// YouTube's standard thumbnail for a video.
pub fn thumb_url(id: &str) -> String {
    format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg")
}

/// yt-dlp's arguments to search (flat: titles only, fast).
pub fn search_args(query: &str, count: u32) -> Vec<String> {
    vec!["-J".into(), "--flat-playlist".into(), "--no-warnings".into(), format!("ytsearch{count}:{query}")]
}

/// yt-dlp's arguments to describe one video (its streams).
pub fn info_args(url: &str) -> Vec<String> {
    vec!["-J".into(), "--no-playlist".into(), "--no-warnings".into(), url.into()]
}

/// What a download keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keep {
    /// Video up to this height (0: the best), merged into MP4 or MKV.
    Video(u32),
    /// Sound only, as M4A with the cover and tags.
    Audio,
}

/// The marker yt-dlp's progress template starts with, and the final path's.
pub const PROGRESS_TAG: &str = "WEXP";
pub const DONE_TAG: &str = "WEXF";

/// yt-dlp's arguments to download `url` into `dir`, using FFmpeg in
/// `ffmpeg_dir` to merge streams and write tags and covers.
pub fn download_args(url: &str, keep: Keep, dir: &str, ffmpeg_dir: &str) -> Vec<String> {
    let mut a: Vec<String> = vec![
        "--no-playlist".into(),
        "--newline".into(),
        "--progress".into(),
        "--no-simulate".into(),
        "--no-warnings".into(),
        "--progress-template".into(),
        format!(
            "download:{PROGRESS_TAG} %(progress.downloaded_bytes)s %(progress.total_bytes,progress.total_bytes_estimate)s %(progress.speed)s %(progress.eta)s"
        ),
        "--print".into(),
        format!("after_move:{DONE_TAG} %(filepath)s"),
        "--ffmpeg-location".into(),
        ffmpeg_dir.into(),
        "--embed-metadata".into(),
        "--embed-thumbnail".into(),
        "-P".into(),
        dir.into(),
        "-o".into(),
        "%(title).150B [%(id)s].%(ext)s".into(),
        "--windows-filenames".into(),
    ];
    match keep {
        Keep::Video(h) => {
            let cap = if h == 0 { String::new() } else { format!("[height<={h}]") };
            a.push("-f".into());
            a.push(format!("bv*{cap}[vcodec^=avc1]+ba[ext=m4a]/bv*{cap}+ba/b{cap}/b"));
            a.push("--merge-output-format".into());
            a.push("mp4/mkv".into());
            a.push("--embed-subs".into());
            a.push("--sub-langs".into());
            a.push("en.*,-live_chat".into());
        }
        Keep::Audio => {
            a.push("-f".into());
            a.push("ba[ext=m4a]/ba/b".into());
            a.push("-x".into());
            a.push("--audio-format".into());
            a.push("m4a".into());
        }
    }
    a.push(url.into());
    a
}

/// A line of yt-dlp's output during a download.
#[derive(Debug, Clone, PartialEq)]
pub enum Line {
    /// Bytes so far, total (0 if unknown), speed in bytes/s, seconds left.
    Progress {
        done: u64,
        total: u64,
        speed: f64,
        eta: f64,
    },
    /// The finished file.
    Done(String),
    Error(String),
    Other,
}

pub fn parse_line(line: &str) -> Line {
    let l = line.trim();
    if let Some(rest) = l.strip_prefix(PROGRESS_TAG) {
        let f: Vec<f64> = rest.split_whitespace().map(|x| x.parse::<f64>().unwrap_or(0.0)).collect();
        let g = |i: usize| f.get(i).copied().unwrap_or(0.0);
        return Line::Progress { done: g(0) as u64, total: g(1) as u64, speed: g(2), eta: g(3) };
    }
    if let Some(p) = l.strip_prefix(DONE_TAG) {
        return Line::Done(p.trim().to_string());
    }
    if let Some(e) = l.strip_prefix("ERROR:") {
        return Line::Error(e.trim().to_string());
    }
    Line::Other
}

/// "12.3 MB", "980 KB".
pub fn fmt_bytes(b: f64) -> String {
    if b >= 1e9 {
        format!("{:.2} GB", b / 1e9)
    } else if b >= 1e6 {
        format!("{:.1} MB", b / 1e6)
    } else {
        format!("{:.0} KB", (b / 1e3).max(0.0))
    }
}

/// "1.2M views", "8.4K views", "312 views".
pub fn fmt_views(n: u64) -> String {
    let (v, unit) = match n {
        0..=999 => return format!("{n} views"),
        1_000..=999_999 => (n as f64 / 1e3, "K"),
        1_000_000..=999_999_999 => (n as f64 / 1e6, "M"),
        _ => (n as f64 / 1e9, "B"),
    };
    let t = if v < 10.0 { format!("{v:.1}") } else { format!("{v:.0}") };
    format!("{}{unit} views", t.trim_end_matches(".0"))
}

// ---- The downloads queue ----

/// Where a download is.
#[derive(Debug, Clone, PartialEq)]
pub enum JobState {
    Queued,
    Running,
    Paused,
    /// The saved file.
    Done(String),
    Failed(String),
}

/// One download.
#[derive(Debug, Clone, PartialEq)]
pub struct Job {
    pub id: u64,
    pub url: String,
    pub title: String,
    pub keep: Keep,
    pub state: JobState,
    pub done: u64,
    pub total: u64,
    pub speed: f64,
    pub eta: f64,
}

impl Job {
    pub fn new(id: u64, url: &str, title: &str, keep: Keep) -> Job {
        Job { id, url: url.into(), title: title.into(), keep, state: JobState::Queued, done: 0, total: 0, speed: 0.0, eta: 0.0 }
    }

    /// 0..=1 (0 while the size is unknown).
    pub fn fraction(&self) -> f32 {
        match self.state {
            JobState::Done(_) => 1.0,
            _ if self.total > 0 => (self.done as f64 / self.total as f64).clamp(0.0, 1.0) as f32,
            _ => 0.0,
        }
    }

    /// The line under the title.
    pub fn status(&self) -> String {
        let what = match self.keep {
            Keep::Audio => tr("Audio").to_string(),
            Keep::Video(0) => tr("Video").to_string(),
            Keep::Video(h) => format!("{h}p"),
        };
        match &self.state {
            JobState::Queued => format!("{what} · {}", tr("Waiting")),
            JobState::Paused => format!("{what} · {}", tr_fmt("Paused at {pct}", &[("pct", &format!("{:.0}%", self.fraction() * 100.0))])),
            JobState::Running if self.total == 0 => format!("{what} · {}", tr("Starting…")),
            JobState::Running => {
                let mut s = format!(
                    "{what} · {}",
                    tr_fmt(
                        "{pct} of {size}",
                        &[("pct", &format!("{:.0}%", self.fraction() * 100.0)), ("size", &fmt_bytes(self.total as f64))]
                    )
                );
                if self.speed > 0.0 {
                    s.push_str(&format!(" · {}/s", fmt_bytes(self.speed)));
                }
                if self.eta > 0.0 {
                    let e = self.eta as u64;
                    s.push_str(&format!(" · {}", tr_fmt("{time} left", &[("time", &format!("{}:{:02}", e / 60, e % 60))])));
                }
                s
            }
            JobState::Done(path) => {
                let name = path.rsplit(['\\', '/']).next().unwrap_or(path);
                format!("{what} · {}", tr_fmt("Saved as {name}", &[("name", &name)]))
            }
            JobState::Failed(e) => format!("{what} · {e}"),
        }
    }

    /// A progress line from yt-dlp. Each stream of a merged video counts
    /// from zero again; the bar follows whichever is coming.
    pub fn progress(&mut self, done: u64, total: u64, speed: f64, eta: f64) {
        self.state = JobState::Running;
        self.done = done;
        self.total = total.max(done);
        self.speed = speed;
        self.eta = eta;
    }

    pub fn active(&self) -> bool {
        matches!(self.state, JobState::Queued | JobState::Running)
    }
}

/// The next queued download to start, when fewer than `max` are running.
pub fn next_job(jobs: &[Job], max: usize) -> Option<usize> {
    let running = jobs.iter().filter(|j| j.state == JobState::Running).count();
    if running >= max {
        return None;
    }
    jobs.iter().position(|j| j.state == JobState::Queued)
}

// ---- The Data API (the signed-in account) ----

pub const API: &str = "https://www.googleapis.com/youtube/v3";

/// A subscription (a channel) or one of the account's playlists.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Item {
    pub id: String,
    pub title: String,
    pub thumbnail: String,
    /// Videos in a playlist (0 for a channel).
    pub count: u64,
}

/// A page of the Data API's answer, and the token for the next one.
pub struct Page<T> {
    pub items: Vec<T>,
    pub next: Option<String>,
}

fn api_thumb(snippet: &Value) -> String {
    let t = snippet.get("thumbnails");
    for k in ["high", "medium", "default"] {
        if let Some(u) = t.and_then(|t| t.get(k)).and_then(|x| x.get("url")).and_then(|u| u.as_str()) {
            return u.to_string();
        }
    }
    String::new()
}

fn api_page(json: &str) -> Result<(Vec<Value>, Option<String>), String> {
    let v: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    if let Some(e) = v.get("error") {
        let msg = e.get("message").and_then(|m| m.as_str()).unwrap_or("YouTube refused the request");
        return Err(msg.to_string());
    }
    let next = v.get("nextPageToken").and_then(|n| n.as_str()).map(str::to_string);
    Ok((v.get("items").and_then(|i| i.as_array()).cloned().unwrap_or_default(), next))
}

/// `subscriptions?mine=true&part=snippet`: the channels.
pub fn subscriptions(json: &str) -> Result<Page<Item>, String> {
    let (items, next) = api_page(json)?;
    let items = items
        .iter()
        .filter_map(|i| {
            let sn = i.get("snippet")?;
            let id = sn.get("resourceId")?.get("channelId")?.as_str()?.to_string();
            Some(Item { id, title: s(sn, "title"), thumbnail: api_thumb(sn), count: 0 })
        })
        .collect();
    Ok(Page { items, next })
}

/// `playlists?mine=true&part=snippet,contentDetails`.
pub fn playlists(json: &str) -> Result<Page<Item>, String> {
    let (items, next) = api_page(json)?;
    let items = items
        .iter()
        .filter_map(|i| {
            let sn = i.get("snippet")?;
            let count = i.get("contentDetails").and_then(|c| c.get("itemCount")).and_then(|c| c.as_u64()).unwrap_or(0);
            Some(Item { id: s(i, "id"), title: s(sn, "title"), thumbnail: api_thumb(sn), count })
        })
        .collect();
    Ok(Page { items, next })
}

/// `playlistItems?playlistId=...&part=snippet`: the videos (deleted and
/// private ones left out).
pub fn playlist_items(json: &str) -> Result<Page<Entry>, String> {
    let (items, next) = api_page(json)?;
    let items = items
        .iter()
        .filter_map(|i| {
            let sn = i.get("snippet")?;
            let id = sn.get("resourceId")?.get("videoId")?.as_str()?.to_string();
            let title = s(sn, "title");
            if title == "Deleted video" || title == "Private video" {
                return None;
            }
            let channel = s(sn, "videoOwnerChannelTitle");
            let thumbnail = api_thumb(sn);
            Some(Entry {
                thumbnail: if thumbnail.is_empty() { thumb_url(&id) } else { thumbnail },
                id,
                title,
                channel,
                duration: 0.0,
                views: 0,
            })
        })
        .collect();
    Ok(Page { items, next })
}

/// `channels?mine=true&part=contentDetails` (or `id=`): the likes and
/// uploads playlists' ids.
pub fn related_playlists(json: &str) -> Result<(Option<String>, Option<String>), String> {
    let (items, _) = api_page(json)?;
    let rel = items.first().and_then(|c| c.get("contentDetails")).and_then(|c| c.get("relatedPlaylists"));
    let get = |k: &str| rel.and_then(|r| r.get(k)).and_then(|x| x.as_str()).filter(|x| !x.is_empty()).map(str::to_string);
    Ok((get("likes"), get("uploads")))
}

/// A Data API URL: `path?query&maxResults=50[&pageToken=...]`.
pub fn api_url(path: &str, query: &str, page: Option<&str>) -> String {
    let mut u = format!("{API}/{path}?{query}&maxResults=50");
    if let Some(p) = page {
        u.push_str("&pageToken=");
        u.push_str(&super::oauth::encode(p));
    }
    u
}

#[cfg(test)]
mod tests {
    use super::*;

    const INFO: &str = r#"{
      "id": "abcdefghijk", "title": "A video", "channel": "Chan", "duration": 212.5, "view_count": 1234567,
      "upload_date": "20240102", "webpage_url": "https://www.youtube.com/watch?v=abcdefghijk", "is_live": false,
      "thumbnails": [{"url": "s.jpg", "width": 120, "height": 90}, {"url": "l.jpg", "width": 1280, "height": 720}],
      "formats": [
        {"format_id": "139", "ext": "m4a", "vcodec": "none", "acodec": "mp4a.40.5", "tbr": 48, "url": "u139", "protocol": "https"},
        {"format_id": "140", "ext": "m4a", "vcodec": "none", "acodec": "mp4a.40.2", "tbr": 129, "url": "u140", "protocol": "https"},
        {"format_id": "251", "ext": "webm", "vcodec": "none", "acodec": "opus", "tbr": 129, "url": "u251", "protocol": "https"},
        {"format_id": "18", "ext": "mp4", "vcodec": "avc1.42001E", "acodec": "mp4a.40.2", "width": 640, "height": 360, "tbr": 500, "url": "u18", "protocol": "https"},
        {"format_id": "136", "ext": "mp4", "vcodec": "avc1.4d401f", "acodec": "none", "width": 1280, "height": 720, "tbr": 1500, "url": "u136", "protocol": "https"},
        {"format_id": "247", "ext": "webm", "vcodec": "vp9", "acodec": "none", "width": 1280, "height": 720, "tbr": 1400, "url": "u247", "protocol": "https"},
        {"format_id": "137", "ext": "mp4", "vcodec": "avc1.640028", "acodec": "none", "width": 1920, "height": 1080, "tbr": 4000, "url": "u137", "protocol": "https",
         "http_headers": {"User-Agent": "UA"}},
        {"format_id": "616", "ext": "mp4", "vcodec": "vp09.00.40.08", "acodec": "none", "width": 1920, "height": 1080, "tbr": 5000, "url": "m.m3u8", "protocol": "m3u8_native"},
        {"format_id": "sb0", "ext": "mhtml", "vcodec": "none", "acodec": "none", "url": "sb", "protocol": "mhtml"}
      ],
      "subtitles": {"en": [{"ext": "json3", "url": "j"}, {"ext": "vtt", "url": "v-en", "name": "English"}]},
      "automatic_captions": {"de": [{"ext": "srt", "url": "s-de", "name": "German"}]}
    }"#;

    #[test]
    fn parses_info() {
        let v = Video::parse(INFO).unwrap();
        assert_eq!((v.id.as_str(), v.title.as_str(), v.channel.as_str()), ("abcdefghijk", "A video", "Chan"));
        assert_eq!(v.thumbnail, "l.jpg");
        assert_eq!(v.formats.len(), 9);
        assert!(!v.formats[0].has_video() && v.formats[0].has_audio());
        assert_eq!(v.formats[6].headers, vec![("User-Agent".to_string(), "UA".to_string())]);
        assert_eq!(v.subs.len(), 2);
        assert!(v.subs.iter().any(|t| t.lang == "en" && t.url == "v-en" && !t.auto));
        assert!(v.subs.iter().any(|t| t.lang == "de" && t.ext == "srt" && t.auto));
        assert_eq!(heights(&v.formats), vec![1080, 720, 360]);
    }

    #[test]
    fn picks_streams() {
        let v = Video::parse(INFO).unwrap();
        let p = pick(&v.formats, 1080, false).unwrap();
        assert_eq!(p.video.unwrap().id, "137");
        assert_eq!(p.audio.unwrap().id, "140"); // AAC over Opus at the same bitrate
        let p = pick(&v.formats, 720, false).unwrap();
        assert_eq!(p.video.unwrap().id, "136"); // H.264 over VP9 at the same height
        let p = pick(&v.formats, 360, false).unwrap();
        assert_eq!(p.video.unwrap().id, "18"); // the muxed one, no separate audio
        assert!(p.audio.is_none());
        let p = pick(&v.formats, 0, true).unwrap();
        assert!(p.video.is_none() && p.audio.unwrap().id == "140");
        assert!(pick(&[], 720, false).is_none());
    }

    #[test]
    fn ids_from_urls() {
        for u in [
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
            "https://youtube.com/watch?feature=x&v=dQw4w9WgXcQ&t=3",
            "https://youtu.be/dQw4w9WgXcQ?t=10",
            "https://www.youtube.com/shorts/dQw4w9WgXcQ",
            "https://music.youtube.com/watch?v=dQw4w9WgXcQ",
            "https://m.youtube.com/embed/dQw4w9WgXcQ",
            "dQw4w9WgXcQ",
        ] {
            assert_eq!(video_id(u).as_deref(), Some("dQw4w9WgXcQ"), "{u}");
        }
        assert_eq!(video_id("https://example.com/watch?v=dQw4w9WgXcQ"), None);
        assert_eq!(video_id("cats"), None);
    }

    #[test]
    fn search_entries() {
        let j = r#"{"entries": [{"id": "aaaaaaaaaaa", "title": "One", "channel": "C1", "duration": 61, "view_count": 999},
                                {"id": "bbbbbbbbbbb", "title": "Two", "uploader": "C2", "thumbnails": [{"url": "t2", "width": 1, "height": 1}]},
                                {"title": "no id"}]}"#;
        let e = entries(j).unwrap();
        assert_eq!(e.len(), 2);
        assert_eq!(e[0].thumbnail, thumb_url("aaaaaaaaaaa"));
        assert_eq!((e[1].channel.as_str(), e[1].thumbnail.as_str()), ("C2", "t2"));
        assert_eq!(search_args("lo fi", 20).last().unwrap(), "ytsearch20:lo fi");
    }

    #[test]
    fn downloads() {
        let a = download_args("URL", Keep::Video(720), r"C:\V", r"C:\ff");
        assert!(a
            .windows(2)
            .any(|w| w[0] == "-f" && w[1] == "bv*[height<=720][vcodec^=avc1]+ba[ext=m4a]/bv*[height<=720]+ba/b[height<=720]/b"));
        assert!(a.windows(2).any(|w| w[0] == "--ffmpeg-location" && w[1] == r"C:\ff"));
        assert_eq!(a.last().unwrap(), "URL");
        let a = download_args("URL", Keep::Audio, "d", "f");
        assert!(a.contains(&"-x".to_string()) && a.contains(&"m4a".to_string()));
        assert_eq!(
            parse_line("WEXP 1048576 4194304 524288.5 6"),
            Line::Progress { done: 1048576, total: 4194304, speed: 524288.5, eta: 6.0 }
        );
        assert_eq!(parse_line("WEXP 100 NA NA NA"), Line::Progress { done: 100, total: 0, speed: 0.0, eta: 0.0 });
        assert_eq!(parse_line(r"WEXF C:\V\A video [abcdefghijk].mp4"), Line::Done(r"C:\V\A video [abcdefghijk].mp4".into()));
        assert_eq!(parse_line("ERROR: [youtube] x: Video unavailable"), Line::Error("[youtube] x: Video unavailable".into()));
        assert_eq!(parse_line("[Merger] Merging formats"), Line::Other);
        assert_eq!(fmt_bytes(12_345_678.0), "12.3 MB");
        assert_eq!(fmt_views(1_234_567), "1.2M views");
        assert_eq!(fmt_views(10_000), "10K views");
        assert_eq!(fmt_views(312), "312 views");
    }

    #[test]
    fn data_api() {
        let subs = r#"{"nextPageToken": "N2", "items": [{"snippet": {"title": "Chan", "resourceId": {"channelId": "UC1"},
                       "thumbnails": {"default": {"url": "d"}, "high": {"url": "h"}}}}]}"#;
        let p = subscriptions(subs).unwrap();
        assert_eq!(p.items, vec![Item { id: "UC1".into(), title: "Chan".into(), thumbnail: "h".into(), count: 0 }]);
        assert_eq!(p.next.as_deref(), Some("N2"));
        let pl = r#"{"items": [{"id": "PL1", "snippet": {"title": "Mix"}, "contentDetails": {"itemCount": 12}}]}"#;
        assert_eq!(playlists(pl).unwrap().items[0].count, 12);
        let items = r#"{"items": [{"snippet": {"title": "V", "videoOwnerChannelTitle": "O", "resourceId": {"videoId": "vvvvvvvvvvv"}}},
                                  {"snippet": {"title": "Deleted video", "resourceId": {"videoId": "ddddddddddd"}}}]}"#;
        let e = playlist_items(items).unwrap().items;
        assert_eq!(e.len(), 1);
        assert_eq!((e[0].channel.as_str(), e[0].thumbnail.clone()), ("O", thumb_url("vvvvvvvvvvv")));
        let ch = r#"{"items": [{"contentDetails": {"relatedPlaylists": {"likes": "LL", "uploads": "UU1"}}}]}"#;
        assert_eq!(related_playlists(ch).unwrap(), (Some("LL".into()), Some("UU1".into())));
        assert_eq!(subscriptions(r#"{"error": {"message": "quota"}}"#).err().unwrap(), "quota");
        assert_eq!(api_url("playlists", "mine=true", Some("a b")), format!("{API}/playlists?mine=true&maxResults=50&pageToken=a%20b"));
    }

    #[test]
    fn jobs() {
        let mut j = vec![
            Job::new(1, "u1", "One", Keep::Video(720)),
            Job::new(2, "u2", "Two", Keep::Audio),
            Job::new(3, "u3", "Three", Keep::Video(0)),
        ];
        assert_eq!(next_job(&j, 2), Some(0));
        j[0].progress(50, 200, 1_000_000.0, 75.0);
        assert_eq!(j[0].status(), "720p · 25% of 0 KB · 1.0 MB/s · 1:15 left");
        assert_eq!(next_job(&j, 2), Some(1));
        j[1].state = JobState::Running;
        assert_eq!(next_job(&j, 2), None);
        j[1].state = JobState::Done(r"C:\Music\Two [x].m4a".into());
        assert_eq!(j[1].status(), "Audio · Saved as Two [x].m4a");
        assert_eq!(j[1].fraction(), 1.0);
        assert_eq!(next_job(&j, 2), Some(2));
        assert_eq!(j[2].status(), "Video · Waiting");
        j[2].state = JobState::Paused;
        assert!(!j[2].active());
    }
}
