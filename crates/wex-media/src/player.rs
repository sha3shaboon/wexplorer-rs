//! The player: a decoder thread reads the file and decodes pictures (to
//! BGRA, sized for the screen), sound (resampled to the device's format and
//! stretched for the playback speed) and subtitles; an audio thread feeds
//! the sound to WASAPI and keeps the clock everything else follows. The
//! window takes the pictures that are due.

use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use wex_core::i18n::tr;

use wex_core::media::stretch::Stretch;
use wex_core::media::subs;
use wex_core::media::sync::{self, Clock};

use crate::ff::{self, *};

/// Pictures decoded ahead.
const VIDEO_AHEAD: usize = 6;
/// Sound decoded ahead, in seconds.
const AUDIO_AHEAD: f64 = 0.6;

/// A decoded picture: BGRA rows of `w * 4` bytes.
pub struct VideoFrame {
    pub pts: f64,
    pub w: u32,
    pub h: u32,
    pub data: Vec<u8>,
}

/// A subtitle from the file: text, or a picture placed on the video
/// (`rect` in fractions of the video).
#[derive(Clone)]
pub struct SubItem {
    pub start: f64,
    pub end: f64,
    pub text: String,
    pub picture: Option<SubPicture>,
}

#[derive(Clone)]
pub struct SubPicture {
    pub rect: (f32, f32, f32, f32),
    pub w: u32,
    pub h: u32,
    /// Premultiplied BGRA.
    pub data: Vec<u8>,
}

struct AudioChunk {
    /// Media time of the first sample.
    pts: f64,
    /// How fast the chunk plays through the media (its stretch).
    speed: f64,
    data: Vec<f32>,
    read: usize,
}

struct State {
    quit: bool,
    paused: bool,
    speed: f64,
    seek: Option<(f64, bool)>,
    /// Picked audio and subtitle streams; `switch` asks the decoder to
    /// reopen them.
    audio: Option<i32>,
    sub: Option<i32>,
    switch: bool,
    max_size: (u32, u32),
    serial: u64,
    frames: VecDeque<VideoFrame>,
    chunks: VecDeque<AudioChunk>,
    audio_secs: f64,
    subs: Vec<SubItem>,
    eof: bool,
    error: Option<String>,
    /// The audio device's position: media time at an instant.
    audio_clock: Option<(f64, Instant)>,
    /// The audio device has played out everything it was given.
    audio_idle: bool,
    wall: Clock,
    /// Where playback is when nothing moves it (paused, just seeked).
    position: f64,
    /// Show the next picture even though paused (after a seek or a step).
    preview: bool,
    /// Frames were stepped through while paused: the sound must catch up.
    stepped: bool,
    device: Option<(u32, usize)>,
    /// The audio thread found no device to play on (it keeps trying).
    no_device: bool,
    has_audio: bool,
}

struct Shared {
    m: Mutex<State>,
    cv: Condvar,
    volume: AtomicU32,
    muted: AtomicBool,
    started: Instant,
    /// Set when the player closes: ends network reads at once.
    abort: AtomicBool,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.m.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn now(&self) -> f64 {
        self.started.elapsed().as_secs_f64()
    }
}

pub struct Player {
    pub info: Info,
    pub fps: f64,
    shared: Arc<Shared>,
    threads: Vec<std::thread::JoinHandle<()>>,
}

impl Player {
    /// Opens `path` and starts decoding at `start` seconds.
    pub fn open(path: &Path, start: f64, paused: bool, volume: f32, muted: bool, max_size: (u32, u32)) -> Result<Player, String> {
        let info = ff::probe(path, true)?;
        Player::start(Source::file(path), info, start, paused, volume, muted, max_size)
    }

    /// Starts playing what `info` describes (read beforehand, off the
    /// window's thread for online streams).
    pub fn start(
        src: Source,
        info: Info,
        start: f64,
        paused: bool,
        volume: f32,
        muted: bool,
        max_size: (u32, u32),
    ) -> Result<Player, String> {
        let fps = info.fps;
        let audio = info.of(StreamKind::Audio).iter().find(|s| s.default).or(info.of(StreamKind::Audio).first()).map(|s| s.index);
        let sub = info.of(StreamKind::Subtitle).iter().find(|s| s.default).map(|s| s.index);
        let started = Instant::now();
        let mut wall = Clock::new(0.0);
        wall.set(start, 0.0);
        wall.pause(paused, 0.0);
        let shared = Arc::new(Shared {
            m: Mutex::new(State {
                quit: false,
                paused,
                speed: 1.0,
                seek: (start > 0.0).then_some((start, true)),
                audio,
                sub,
                switch: false,
                max_size,
                serial: 0,
                frames: VecDeque::new(),
                chunks: VecDeque::new(),
                audio_secs: 0.0,
                subs: Vec::new(),
                eof: false,
                error: None,
                audio_clock: None,
                audio_idle: true,
                wall,
                position: start,
                preview: true,
                stepped: false,
                device: None,
                no_device: false,
                has_audio: audio.is_some(),
            }),
            cv: Condvar::new(),
            volume: AtomicU32::new(volume.to_bits()),
            muted: AtomicBool::new(muted),
            started,
            abort: AtomicBool::new(false),
        });
        let mut threads = Vec::new();
        if audio.is_some() {
            let s = shared.clone();
            threads.push(std::thread::Builder::new().name("audio".into()).spawn(move || audio_thread(s)).map_err(|e| e.to_string())?);
        }
        let s = shared.clone();
        threads.push(
            std::thread::Builder::new()
                .name("decode".into())
                .spawn(move || {
                    if let Err(e) = decode_thread(&s, &src) {
                        crate::log(&format!("decoding stopped: {e}"));
                        s.lock().error = Some(e);
                        s.cv.notify_all();
                    }
                })
                .map_err(|e| e.to_string())?,
        );
        Ok(Player { info, fps, shared, threads })
    }

    pub fn has_video(&self) -> bool {
        self.info.video().is_some()
    }

    pub fn duration(&self) -> f64 {
        self.info.duration
    }

    /// Where playback is, in seconds.
    pub fn clock(&self) -> f64 {
        let mut st = self.shared.lock();
        let now = self.shared.now();
        clock_of(&mut st, now)
    }

    pub fn paused(&self) -> bool {
        self.shared.lock().paused
    }

    pub fn set_paused(&self, paused: bool) {
        let mut st = self.shared.lock();
        if st.paused == paused {
            return;
        }
        let now = self.shared.now();
        let t = clock_of(&mut st, now);
        st.paused = paused;
        st.wall.pause(paused, now);
        if paused {
            st.position = t;
        } else if st.stepped {
            // The sound queued is from before the steps: start again there.
            st.stepped = false;
            let pos = st.position;
            seek_locked(&mut st, pos, true, now);
        }
        self.shared.cv.notify_all();
    }

    /// Jumps to `t` seconds (`accurate` decodes up to the exact moment;
    /// otherwise the nearest earlier key frame is fine, for dragging).
    pub fn seek(&self, t: f64, accurate: bool) {
        let mut st = self.shared.lock();
        let d = self.info.duration;
        let t = if d > 0.0 { t.clamp(0.0, (d - 0.05).max(0.0)) } else { t.max(0.0) };
        let now = self.shared.now();
        seek_locked(&mut st, t, accurate, now);
        self.shared.cv.notify_all();
    }

    pub fn speed(&self) -> f64 {
        self.shared.lock().speed
    }

    pub fn set_speed(&self, s: f64) {
        let mut st = self.shared.lock();
        let now = self.shared.now();
        st.speed = s;
        st.wall.set_speed(s, now);
        self.shared.cv.notify_all();
    }

    pub fn set_volume(&self, v: f32, muted: bool) {
        self.shared.volume.store(v.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
        self.shared.muted.store(muted, Ordering::Relaxed);
    }

    pub fn audio_stream(&self) -> Option<i32> {
        self.shared.lock().audio
    }

    pub fn sub_stream(&self) -> Option<i32> {
        self.shared.lock().sub
    }

    /// Plays another audio stream.
    pub fn select_audio(&self, index: i32) {
        let mut st = self.shared.lock();
        if st.audio != Some(index) {
            st.audio = Some(index);
            st.switch = true;
            self.shared.cv.notify_all();
        }
    }

    /// Shows another embedded subtitle stream (None: none).
    pub fn select_sub(&self, index: Option<i32>) {
        let mut st = self.shared.lock();
        if st.sub != index {
            st.sub = index;
            st.subs.clear();
            st.switch = true;
            self.shared.cv.notify_all();
        }
    }

    /// The picture to show now, if a new one is due.
    pub fn take_frame(&self) -> Option<VideoFrame> {
        let mut st = self.shared.lock();
        let now = self.shared.now();
        if st.paused || st.preview {
            if st.preview {
                if let Some(f) = st.frames.pop_front() {
                    st.preview = false;
                    st.position = f.pts;
                    if !st.paused {
                        st.wall.set(f.pts, now);
                    }
                    self.shared.cv.notify_all();
                    return Some(f);
                }
            }
            return None;
        }
        let clock = clock_of(&mut st, now);
        let mut out = None;
        while let Some(f) = st.frames.front() {
            match sync::decide(f.pts, clock, st.frames.len() > 1) {
                sync::Frame::Show => out = st.frames.pop_front(),
                sync::Frame::Drop => {
                    st.frames.pop_front();
                }
                sync::Frame::Wait(_) => break,
            }
        }
        if out.is_some() {
            self.shared.cv.notify_all();
        }
        out
    }

    /// Seconds until the next picture is due (None: nothing queued).
    pub fn next_due(&self) -> Option<f64> {
        let mut st = self.shared.lock();
        if st.paused && !st.preview {
            return None;
        }
        let now = self.shared.now();
        let clock = clock_of(&mut st, now);
        st.frames.front().map(|f| if st.preview { 0.0 } else { ((f.pts - clock) / st.speed.max(0.1)).max(0.0) })
    }

    /// While paused: the next picture (a frame step forward).
    pub fn step(&self) -> Option<VideoFrame> {
        let mut st = self.shared.lock();
        if !st.paused {
            return None;
        }
        let f = st.frames.pop_front()?;
        st.position = f.pts;
        st.stepped = true;
        self.shared.cv.notify_all();
        Some(f)
    }

    /// While paused: back one picture.
    pub fn step_back(&self) {
        let fps = if self.fps > 1.0 { self.fps } else { 25.0 };
        let mut st = self.shared.lock();
        if !st.paused {
            return;
        }
        let t = (st.position - 1.0 / fps).max(0.0);
        let now = self.shared.now();
        seek_locked(&mut st, t, true, now);
        // Decoding stops at the first picture at or after t, which is the
        // one shown now when t is not exact: aim a little earlier.
        if let Some((target, _)) = st.seek.as_mut() {
            *target = (t - 0.25 / fps).max(0.0);
        }
        self.shared.cv.notify_all();
    }

    /// The file has played to its end.
    pub fn ended(&self) -> bool {
        let now = self.shared.now();
        let d = self.info.duration;
        let mut st = self.shared.lock();
        let drained = st.eof && st.frames.is_empty() && st.chunks.is_empty() && (!st.has_audio || st.audio_idle) && st.seek.is_none();
        if !drained || st.has_audio || d <= 0.0 {
            return drained;
        }
        // No sound playing (no device): it plays on the clock to its end.
        clock_of(&mut st, now) >= d - 0.1
    }

    pub fn error(&self) -> Option<String> {
        self.shared.lock().error.clone()
    }

    /// How many of the file's subtitles are kept (shown, due or just gone).
    pub fn subs_kept(&self) -> usize {
        self.shared.lock().subs.len()
    }

    /// The file's subtitles showing at `t`.
    pub fn subs_at(&self, t: f64) -> Vec<SubItem> {
        self.shared.lock().subs.iter().filter(|s| s.start <= t && t < s.end).cloned().collect()
    }

    pub fn set_max_size(&self, w: u32, h: u32) {
        self.shared.lock().max_size = (w.max(64), h.max(64));
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.shared.lock().quit = true;
        self.shared.abort.store(true, Ordering::Relaxed);
        self.shared.cv.notify_all();
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

fn seek_locked(st: &mut State, t: f64, accurate: bool, now: f64) {
    st.seek = Some((t, accurate));
    st.serial += 1;
    st.frames.clear();
    st.chunks.clear();
    st.audio_secs = 0.0;
    st.eof = false;
    st.audio_clock = None;
    st.position = t;
    st.preview = true;
    st.wall.set(t, now);
}

/// The clock: the audio device's position while it plays, else wall time
/// (kept in step with the audio whenever there is some).
fn clock_of(st: &mut State, now: f64) -> f64 {
    if st.paused {
        return st.position;
    }
    if let Some((pts, at)) = st.audio_clock {
        let age = at.elapsed().as_secs_f64();
        if age < 0.25 {
            let t = pts + age.min(0.05) * st.speed;
            st.wall.set(t, now);
            return t;
        }
    }
    st.wall.get(now)
}

// ---- Decoding ----

struct Streams {
    video: Option<(i32, Decoder)>,
    audio: Option<(i32, Decoder)>,
    sub: Option<(i32, Decoder)>,
}

/// The open inputs: the file (or video stream) and, online, a separate
/// sound stream whose streams are numbered from `EXTRA`.
struct Inputs {
    main: Input,
    extra: Option<Input>,
    start: [f64; 2],
}

impl Inputs {
    /// The input a stream is in, its number there, and which input (0 or 1).
    fn get(&self, i: i32) -> Option<(&Input, i32, usize)> {
        if i >= EXTRA {
            self.extra.as_ref().map(|x| (x, i - EXTRA, 1))
        } else {
            Some((&self.main, i, 0))
        }
    }
    fn stream(&self, i: i32) -> Option<&AVStream> {
        self.get(i).and_then(|(inp, raw, _)| inp.stream(raw))
    }
    fn input(&self, k: usize) -> &Input {
        match (k, &self.extra) {
            (1, Some(x)) => x,
            _ => &self.main,
        }
    }
    fn count(&self) -> usize {
        1 + self.extra.is_some() as usize
    }
}

fn decode_thread(shared: &Arc<Shared>, src: &Source) -> Result<(), String> {
    let api = ff::api().ok_or(tr("FFmpeg isn't loaded"))?;
    let main = Input::open_url(api, &src.url, &src.headers, Some(&shared.abort))?;
    main.find_info()?;
    let extra = match &src.audio {
        Some(u) => {
            let x = Input::open_url(api, u, &src.headers, Some(&shared.abort))?;
            x.find_info()?;
            Some(x)
        }
        None => None,
    };
    let start = [main.start_time(), extra.as_ref().map(|x| x.start_time()).unwrap_or(0.0)];
    let inputs = Inputs { main, extra, start };
    let input = &inputs.main;
    let start_time = start[0];
    let video = input
        .best(AVMEDIA_TYPE_VIDEO)
        .filter(|&i| input.stream(i).is_some_and(|s| s.disposition & AV_DISPOSITION_ATTACHED_PIC as i32 == 0))
        .and_then(|i| Decoder::open(api, input.stream(i)?).ok().map(|d| (i, d)));
    let mut streams = Streams { video, audio: None, sub: None };
    let pkt = Packet::new(api);
    let frame = Frame::new(api);
    let mut conv = Convert { sws: std::ptr::null_mut(), swr: std::ptr::null_mut(), swr_in: (0, 0, 0), api, stretch: None, origin: None };
    let mut serial;
    let mut skip = Skip::default();
    let mut reopen = true;
    // Per input: media time of the last packet read, and whether it ended.
    let mut last = [0.0f64; 2];
    let mut done = [false; 2];
    loop {
        // Commands.
        {
            let mut st = shared.lock();
            if st.quit {
                break;
            }
            if st.switch || reopen {
                st.switch = false;
                reopen_streams(api, &inputs, &mut streams, st.audio, st.sub);
                st.has_audio = streams.audio.is_some();
                if !reopen && st.seek.is_none() {
                    // Refill from where playback is with the new streams
                    // (a seek asked for meanwhile goes where it says).
                    let now = shared.now();
                    let t = clock_of(&mut st, now);
                    seek_locked(&mut st, t, true, now);
                }
                reopen = false;
            }
            if let Some((t, accurate)) = st.seek.take() {
                for k in 0..inputs.count() {
                    let ts = ((t + inputs.start[k]) * AV_TIME_BASE as f64) as i64;
                    let r = unsafe { (api.avformat_seek_file)(inputs.input(k).ctx, -1, i64::MIN, ts, ts, 0) };
                    if r < 0 {
                        crate::log(&format!("seek input {k} to {t:.3}: {}", ff::err(api, r)));
                    }
                }
                last = [t; 2];
                done = [false; 2];
                for d in [&streams.video, &streams.audio, &streams.sub].into_iter().flatten() {
                    d.1.flush();
                }
                conv.reset();
                st.subs.retain(|s| s.start <= t && s.end > t);
                skip = Skip { video: accurate.then_some(t), audio: accurate.then_some(t) };
            }
            serial = st.serial;
            // Wait while enough is decoded ahead.
            loop {
                let full = (streams.video.is_some() && st.frames.len() >= VIDEO_AHEAD)
                    || (streams.audio.is_some() && st.audio_secs >= AUDIO_AHEAD && st.device.is_some())
                    || st.eof;
                if st.quit || st.seek.is_some() || st.switch || !full {
                    break;
                }
                st = shared.cv.wait_timeout(st, Duration::from_millis(100)).map(|(g, _)| g).unwrap_or_else(|e| e.into_inner().0);
            }
            if st.quit || st.seek.is_some() || st.switch {
                continue;
            }
        }
        // Read from the input that is furthest behind, so the two streams
        // stay together.
        let k = (0..inputs.count()).filter(|&k| !done[k]).min_by(|&a, &b| last[a].total_cmp(&last[b])).unwrap_or(0);
        let from = inputs.input(k);
        let r = unsafe { (api.av_read_frame)(from.ctx, pkt.p) };
        if r < 0 {
            if shared.abort.load(Ordering::Relaxed) {
                break;
            }
            // The end (or an error that is as good as it): drain this input's decoders.
            done[k] = true;
            for (idx, dec) in [&streams.video, &streams.audio].into_iter().flatten() {
                if let Some((inp, raw, kk)) = inputs.get(*idx).filter(|g| g.2 == k) {
                    unsafe { (api.avcodec_send_packet)(dec.ctx, std::ptr::null()) };
                    let is_video = streams.video.as_ref().is_some_and(|v| v.0 == *idx);
                    receive(shared, inp, raw, is_video, dec, &frame, &mut conv, serial, &mut skip, inputs.start[kk]);
                }
            }
            if done.iter().take(inputs.count()).all(|d| *d) {
                let mut st = shared.lock();
                if st.serial == serial {
                    st.eof = true;
                }
                shared.cv.notify_all();
            }
            continue;
        }
        let raw = unsafe { (*pkt.p).stream_index };
        let idx = if k == 1 { raw + EXTRA } else { raw };
        if let Some(t) = from.stream(raw).and_then(|st| unsafe { secs((*pkt.p).dts, st.time_base).or(secs((*pkt.p).pts, st.time_base)) }) {
            last[k] = t - inputs.start[k];
        }
        if let Some((_, dec)) = streams.video.as_ref().filter(|(i, _)| *i == idx) {
            unsafe { (api.avcodec_send_packet)(dec.ctx, pkt.p) };
            receive(shared, from, raw, true, dec, &frame, &mut conv, serial, &mut skip, inputs.start[k]);
        } else if let Some((_, dec)) = streams.audio.as_ref().filter(|(i, _)| *i == idx) {
            unsafe { (api.avcodec_send_packet)(dec.ctx, pkt.p) };
            receive(shared, from, raw, false, dec, &frame, &mut conv, serial, &mut skip, inputs.start[k]);
        } else if let Some((si, dec)) = streams.sub.as_ref().filter(|(i, _)| *i == idx) {
            decode_sub(shared, input, *si, dec, &pkt, serial, start_time, &streams);
        }
        pkt.unref();
    }
    Ok(())
}

fn reopen_streams(api: &'static Api, inputs: &Inputs, s: &mut Streams, audio: Option<i32>, sub: Option<i32>) {
    if s.audio.as_ref().map(|a| a.0) != audio {
        s.audio = audio.and_then(|i| match Decoder::open(api, inputs.stream(i)?) {
            Ok(d) => Some((i, d)),
            Err(e) => {
                crate::log(&format!("audio stream {i}: {e}"));
                None
            }
        });
    }
    if s.sub.as_ref().map(|a| a.0) != sub {
        s.sub = sub.and_then(|i| match Decoder::open(api, inputs.stream(i)?) {
            Ok(d) => Some((i, d)),
            Err(e) => {
                crate::log(&format!("subtitle stream {i}: {e}"));
                None
            }
        });
    }
}

/// Conversions kept between frames.
struct Convert {
    api: &'static Api,
    sws: *mut SwsContext,
    swr: *mut SwrContext,
    /// What `swr` was made for: (format, rate, channels).
    swr_in: (i32, i32, i32),
    stretch: Option<Stretch>,
    /// Media time of the stretcher's first input sample.
    origin: Option<f64>,
}

impl Convert {
    fn reset(&mut self) {
        if let Some(s) = self.stretch.as_mut() {
            s.clear();
        }
        self.origin = None;
    }
}

impl Drop for Convert {
    fn drop(&mut self) {
        unsafe {
            if !self.sws.is_null() {
                (self.api.sws_freeContext)(self.sws);
            }
            if !self.swr.is_null() {
                (self.api.swr_free)(&mut self.swr);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn receive(
    shared: &Arc<Shared>,
    input: &Input,
    idx: i32,
    is_video: bool,
    dec: &Decoder,
    frame: &Frame,
    conv: &mut Convert,
    serial: u64,
    skip: &mut Skip,
    start_time: f64,
) {
    let api = dec.api;
    let Some(st_info) = input.stream(idx) else { return };
    let tb = st_info.time_base;
    loop {
        let r = unsafe { (api.avcodec_receive_frame)(dec.ctx, frame.f) };
        if r < 0 {
            break;
        }
        let f = unsafe { &*frame.f };
        let pts = secs(f.best_effort_timestamp, tb).map(|t| t - start_time);
        if is_video {
            let pts = pts.unwrap_or(0.0);
            let dur = secs(f.duration, tb).filter(|d| *d > 0.0).unwrap_or(0.04);
            if skip.video.is_some_and(|t| pts + dur <= t) {
                frame.unref();
                continue;
            }
            skip.video = None;
            let max = shared.lock().max_size;
            if let Some(vf) = to_bgra(conv, f, pts, max) {
                let mut st = shared.lock();
                if st.serial == serial {
                    st.frames.push_back(vf);
                }
            }
        } else if let Some(pts) = pts.or(conv.origin) {
            push_audio(shared, conv, f, pts, serial, &mut skip.audio);
        }
        frame.unref();
    }
}

/// After an accurate seek: decoded pictures and sound before the target
/// are dropped, until the first that reaches it.
#[derive(Default)]
struct Skip {
    video: Option<f64>,
    audio: Option<f64>,
}

/// Converts a decoded picture to BGRA, at most `max` in size (keeping the
/// display aspect ratio).
fn to_bgra(conv: &mut Convert, f: &AVFrame, pts: f64, max: (u32, u32)) -> Option<VideoFrame> {
    let api = conv.api;
    let (w, h) = (f.width, f.height);
    if w <= 0 || h <= 0 {
        return None;
    }
    let sar = q2d(f.sample_aspect_ratio);
    let dw = if sar > 0.0 { w as f64 * sar } else { w as f64 };
    let s = (max.0 as f64 / dw).min(max.1 as f64 / h as f64).min(1.0);
    let (ow, oh) = (((dw * s).round() as i32).max(2), ((h as f64 * s).round() as i32).max(2));
    unsafe {
        conv.sws = (api.sws_getCachedContext)(
            conv.sws,
            w,
            h,
            f.format,
            ow,
            oh,
            AV_PIX_FMT_BGRA,
            SWS_BILINEAR as i32,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null(),
        );
        if conv.sws.is_null() {
            return None;
        }
        let mut data = vec![0u8; (ow * oh * 4) as usize];
        let dst = [data.as_mut_ptr(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()];
        let stride = [ow * 4, 0, 0, 0];
        (api.sws_scale)(conv.sws, f.data.as_ptr() as *const *const u8, f.linesize.as_ptr(), 0, h, dst.as_ptr(), stride.as_ptr());
        Some(VideoFrame { pts, w: ow as u32, h: oh as u32, data })
    }
}

fn push_audio(shared: &Arc<Shared>, conv: &mut Convert, f: &AVFrame, pts: f64, serial: u64, skip: &mut Option<f64>) {
    let api = conv.api;
    // Wait for the device to say what it plays.
    let (rate, ch, speed) = {
        let mut st = shared.lock();
        let deadline = Instant::now() + Duration::from_secs(3);
        // Not while a seek or a track change waits: those come first, and
        // with no device at all there is nothing to wait for.
        let waiting = |st: &State| st.device.is_none() && !st.no_device && !st.quit && st.has_audio && st.seek.is_none() && !st.switch;
        while waiting(&st) && Instant::now() < deadline {
            st = shared.cv.wait_timeout(st, Duration::from_millis(50)).map(|(g, _)| g).unwrap_or_else(|e| e.into_inner().0);
        }
        match st.device {
            Some((r, c)) => (r, c, st.speed),
            None if st.seek.is_some() || st.switch => return,
            None => {
                st.has_audio = false;
                return;
            }
        }
    };
    unsafe {
        let key = (f.format, f.sample_rate, f.ch_layout.nb_channels);
        if conv.swr.is_null() || conv.swr_in != key {
            if !conv.swr.is_null() {
                (api.swr_free)(&mut conv.swr);
            }
            let mut out_layout: AVChannelLayout = std::mem::zeroed();
            (api.av_channel_layout_default)(&mut out_layout, ch as i32);
            let r = (api.swr_alloc_set_opts2)(
                &mut conv.swr,
                &out_layout,
                AV_SAMPLE_FMT_FLT,
                rate as i32,
                &f.ch_layout,
                f.format,
                f.sample_rate,
                0,
                std::ptr::null_mut(),
            );
            (api.av_channel_layout_uninit)(&mut out_layout);
            if r < 0 || (api.swr_init)(conv.swr) < 0 {
                if !conv.swr.is_null() {
                    (api.swr_free)(&mut conv.swr);
                }
                return;
            }
            conv.swr_in = key;
        }
        let delay = (api.swr_get_delay)(conv.swr, f.sample_rate as i64);
        let cap = ((delay + f.nb_samples as i64) * rate as i64 / f.sample_rate.max(1) as i64 + 256) as usize;
        let mut buf = vec![0f32; cap * ch];
        let out = [buf.as_mut_ptr() as *mut u8];
        let n = (api.swr_convert)(conv.swr, out.as_ptr(), cap as i32, f.extended_data as *const *const u8, f.nb_samples);
        if n <= 0 {
            return;
        }
        buf.truncate(n as usize * ch);
        let mut pts = pts;
        // An accurate seek: drop what comes before the target.
        if let Some(t) = *skip {
            let dur = n as f64 / rate as f64;
            if pts + dur <= t {
                return;
            }
            if pts < t {
                let cut = (((t - pts) * rate as f64) as usize).min(n as usize);
                buf.drain(..cut * ch);
                pts = t;
            }
            *skip = None;
        }
        let stretch = conv.stretch.get_or_insert_with(|| Stretch::new(ch, rate));
        if (stretch.speed() - speed).abs() > 1e-9 {
            stretch.set_speed(speed);
        }
        let origin = *conv.origin.get_or_insert(pts);
        let from = stretch.consumed();
        stretch.push(&buf);
        let mut data = Vec::new();
        stretch.pull(&mut data);
        if data.is_empty() {
            return;
        }
        let chunk = AudioChunk { pts: origin + from as f64 / rate as f64, speed, data, read: 0 };
        let mut st = shared.lock();
        if st.serial == serial {
            st.audio_secs += chunk.data.len() as f64 / ch as f64 / rate as f64;
            st.chunks.push_back(chunk);
            shared.cv.notify_all();
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn decode_sub(shared: &Arc<Shared>, input: &Input, idx: i32, dec: &Decoder, pkt: &Packet, serial: u64, start_time: f64, streams: &Streams) {
    let api = dec.api;
    let Some(st_info) = input.stream(idx) else { return };
    unsafe {
        let mut sub: AVSubtitle = std::mem::zeroed();
        let mut got = 0;
        let r = (api.avcodec_decode_subtitle2)(dec.ctx, &mut sub, &mut got, pkt.p);
        if r < 0 || got == 0 {
            if r < 0 {
                crate::log(&format!("subtitle packet in stream {idx}: {}", ff::err(api, r)));
            }
            return;
        }
        let base = secs((*pkt.p).pts, st_info.time_base).unwrap_or(0.0) - start_time;
        let start = base + sub.start_display_time as f64 / 1000.0;
        let pkt_dur = secs((*pkt.p).duration, st_info.time_base).filter(|d| *d > 0.0);
        let end = if sub.end_display_time > 0 && sub.end_display_time < u32::MAX / 2 {
            base + sub.end_display_time as f64 / 1000.0
        } else {
            pkt_dur.map(|d| base + d).unwrap_or(f64::INFINITY)
        };
        // The picture subtitles are placed against.
        let (vw, vh) = {
            let c = &*dec.ctx;
            if c.width > 0 && c.height > 0 {
                (c.width as f32, c.height as f32)
            } else {
                streams
                    .video
                    .as_ref()
                    .and_then(|(i, _)| input.stream(*i))
                    .map(|s| ((*s.codecpar).width as f32, (*s.codecpar).height as f32))
                    .unwrap_or((1920.0, 1080.0))
            }
        };
        let mut items = Vec::new();
        let rects: &[*mut AVSubtitleRect] =
            if sub.rects.is_null() { &[] } else { std::slice::from_raw_parts(sub.rects, sub.num_rects as usize) };
        for &rp in rects {
            let r = &*rp;
            match r.type_ {
                SUBTITLE_ASS if !r.ass.is_null() => {
                    let t = subs::ass_text(&cstr(r.ass));
                    if !t.is_empty() {
                        items.push(SubItem { start, end, text: t, picture: None });
                    }
                }
                SUBTITLE_TEXT if !r.text.is_null() => {
                    let t = subs::clean(&cstr(r.text));
                    if !t.is_empty() {
                        items.push(SubItem { start, end, text: t, picture: None });
                    }
                }
                SUBTITLE_BITMAP if r.w > 0 && r.h > 0 && !r.data[0].is_null() && !r.data[1].is_null() => {
                    let (w, h) = (r.w as usize, r.h as usize);
                    let pal = std::slice::from_raw_parts(r.data[1] as *const u32, r.nb_colors.clamp(1, 256) as usize);
                    let mut data = vec![0u8; w * h * 4];
                    for y in 0..h {
                        let row = std::slice::from_raw_parts(r.data[0].add(y * r.linesize[0] as usize), w);
                        for (x, &i) in row.iter().enumerate() {
                            let c = pal.get(i as usize).copied().unwrap_or(0);
                            let a = (c >> 24) & 0xFF;
                            let pm = |v: u32| ((v * a + 127) / 255) as u8;
                            let o = (y * w + x) * 4;
                            data[o] = pm(c & 0xFF);
                            data[o + 1] = pm((c >> 8) & 0xFF);
                            data[o + 2] = pm((c >> 16) & 0xFF);
                            data[o + 3] = a as u8;
                        }
                    }
                    let rect = (r.x as f32 / vw, r.y as f32 / vh, r.w as f32 / vw, r.h as f32 / vh);
                    items.push(SubItem {
                        start,
                        end,
                        text: String::new(),
                        picture: Some(SubPicture { rect, w: w as u32, h: h as u32, data }),
                    });
                }
                _ => {}
            }
        }
        (api.avsubtitle_free)(&mut sub);
        let mut st = shared.lock();
        if st.serial != serial {
            return;
        }
        // Picture subtitles without an end last until the next one.
        for s in st.subs.iter_mut() {
            if s.end.is_infinite() && s.start < start {
                s.end = start;
            }
        }
        st.subs.retain(|s| s.end > start - 30.0);
        st.subs.extend(items);
    }
}

// ---- Sound out ----

fn audio_thread(shared: Arc<Shared>) {
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    // The device can go away (headphones out): open the new default and go on.
    loop {
        match play_device(&shared) {
            Ok(()) => return,
            Err(e) => {
                let mut st = shared.lock();
                // Said once, not on every retry.
                if !st.no_device {
                    crate::log(&format!("audio device: {e}"));
                }
                st.no_device = true;
                shared.cv.notify_all();
                st.device = None;
                st.audio_clock = None;
                if st.quit {
                    return;
                }
                drop(st);
                std::thread::sleep(Duration::from_millis(500));
                let st = shared.lock();
                if st.quit {
                    return;
                }
            }
        }
    }
}

fn play_device(shared: &Arc<Shared>) -> windows::core::Result<()> {
    use windows::Win32::Media::Audio::*;
    use windows::Win32::Media::KernelStreaming::WAVE_FORMAT_EXTENSIBLE;
    use windows::Win32::Media::Multimedia::KSDATAFORMAT_SUBTYPE_IEEE_FLOAT;
    use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL};
    use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

    unsafe {
        let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let dev = en.GetDefaultAudioEndpoint(eRender, eConsole)?;
        let client: IAudioClient = dev.Activate(CLSCTX_ALL, None)?;
        let mix = client.GetMixFormat()?;
        let (rate, ch, mask) = {
            let m = &*mix;
            let mask = if m.wFormatTag as u32 == WAVE_FORMAT_EXTENSIBLE && m.cbSize >= 22 {
                (*(mix as *const WAVEFORMATEXTENSIBLE)).dwChannelMask
            } else {
                0
            };
            (m.nSamplesPerSec, m.nChannels.max(1), mask)
        };
        CoTaskMemFree(Some(mix as *const _));
        let mut fmt = WAVEFORMATEXTENSIBLE::default();
        fmt.Format.wFormatTag = WAVE_FORMAT_EXTENSIBLE as u16;
        fmt.Format.nChannels = ch;
        fmt.Format.nSamplesPerSec = rate;
        fmt.Format.wBitsPerSample = 32;
        fmt.Format.nBlockAlign = ch * 4;
        fmt.Format.nAvgBytesPerSec = rate * ch as u32 * 4;
        fmt.Format.cbSize = 22;
        fmt.Samples.wValidBitsPerSample = 32;
        fmt.dwChannelMask = if mask != 0 {
            mask
        } else if ch == 1 {
            4
        } else {
            3
        };
        fmt.SubFormat = KSDATAFORMAT_SUBTYPE_IEEE_FLOAT;
        client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_EVENTCALLBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
            1_000_000,
            0,
            &fmt.Format,
            None,
        )?;
        let event = CreateEventW(None, false, false, None)?;
        client.SetEventHandle(event)?;
        let size = client.GetBufferSize()?;
        let render: IAudioRenderClient = client.GetService()?;
        let ch = ch as usize;
        {
            let mut st = shared.lock();
            st.device = Some((rate, ch));
            st.no_device = false;
            shared.cv.notify_all();
        }
        let mut running = false;
        let mut serial = u64::MAX;
        loop {
            WaitForSingleObject(event, 50);
            let mut st = shared.lock();
            if st.quit {
                if running {
                    let _ = client.Stop();
                }
                let _ = windows::Win32::Foundation::CloseHandle(event);
                return Ok(());
            }
            if st.serial != serial {
                // A seek: what the device still holds is from before.
                serial = st.serial;
                if running {
                    client.Stop()?;
                    running = false;
                }
                client.Reset()?;
            }
            if st.paused {
                if running {
                    client.Stop()?;
                    running = false;
                }
                st.audio_clock = None;
                drop(st);
                std::thread::sleep(Duration::from_millis(15));
                continue;
            }
            let padding = client.GetCurrentPadding()?;
            let want = (size - padding) as usize;
            let speed = st.speed;
            if st.chunks.is_empty() {
                st.audio_idle = padding < rate / 100;
                if padding == 0 && running {
                    client.Stop()?;
                    running = false;
                }
                if running {
                    // The device plays out what it has: the clock goes on.
                    if let Some((pts, at)) = st.audio_clock {
                        let t = pts + at.elapsed().as_secs_f64() * speed;
                        st.audio_clock = Some((t, Instant::now()));
                    }
                }
                continue;
            }
            st.audio_idle = false;
            if want == 0 {
                continue;
            }
            let buf = render.GetBuffer(want as u32)?;
            let out = std::slice::from_raw_parts_mut(buf as *mut f32, want * ch);
            let vol = if shared.muted.load(Ordering::Relaxed) { 0.0 } else { f32::from_bits(shared.volume.load(Ordering::Relaxed)) };
            let gain = vol * vol; // A perceptual curve.
            let mut filled = 0;
            let mut end_pts = None;
            while filled < out.len() {
                let Some(c) = st.chunks.front_mut() else { break };
                let n = (c.data.len() - c.read).min(out.len() - filled);
                for (o, s) in out[filled..filled + n].iter_mut().zip(&c.data[c.read..c.read + n]) {
                    *o = s * gain;
                }
                c.read += n;
                filled += n;
                end_pts = Some(c.pts + (c.read / ch) as f64 / rate as f64 * c.speed);
                if c.read >= c.data.len() {
                    st.chunks.pop_front();
                }
            }
            for o in &mut out[filled..] {
                *o = 0.0;
            }
            let frames = filled / ch;
            st.audio_secs = (st.audio_secs - frames as f64 / rate as f64).max(0.0);
            render.ReleaseBuffer(want as u32, 0)?;
            if let Some(end) = end_pts {
                // What is still queued in the device plays before `end`.
                let queued = (padding as usize + frames) as f64 / rate as f64;
                st.audio_clock = Some((end - queued * speed, Instant::now()));
            }
            if !running {
                client.Start()?;
                running = true;
            }
            shared.cv.notify_all();
        }
    }
}
