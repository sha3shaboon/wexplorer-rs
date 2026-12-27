//! FFmpeg, loaded at run time: the DLLs live in the `ffmpeg` folder next to
//! the program (or beside it). Without them the app still shows the photos
//! Windows' own codecs read, and says what is missing for the rest.
//!
//! Small owners for FFmpeg's objects, and `probe`, which reads a file's
//! streams, tags and cover picture.

use std::ffi::{c_void, CStr, CString};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use wex_core::i18n::{tr, tr_fmt};

use windows::core::{PCSTR, PCWSTR};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_DEFAULT_DIRS, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR,
};

pub use crate::ffi::*;

/// Declares the function table and how it is filled from the DLLs.
macro_rules! ff_api {
    ($($dll:literal { $(fn $name:ident($($t:ty),*) $(-> $r:ty)?;)* })*) => {
        /// FFmpeg's functions, from its DLLs.
        pub struct Api {
            $($(pub $name: unsafe extern "C" fn($($t),*) $(-> $r)?,)*)*
        }

        impl Api {
            /// Loads every DLL from `dir` and finds every function.
            ///
            /// # Safety
            /// The DLLs must be the FFmpeg version the declarations are from.
            pub(crate) unsafe fn load(dir: &std::path::Path) -> Result<Api, String> {
                $(
                    let lib = crate::ff::open(dir, $dll)?;
                    $(let $name = crate::ff::sym(lib, stringify!($name), $dll)?;)*
                )*
                Ok(Api {
                    $($($name: unsafe {
                        std::mem::transmute::<*const core::ffi::c_void, unsafe extern "C" fn($($t),*) $(-> $r)?>($name)
                    },)*)*
                })
            }
        }
    };
}
pub(crate) use ff_api;

pub(crate) unsafe fn open(dir: &Path, name: &str) -> Result<HMODULE, String> {
    let path = wex_win::util::wide(&dir.join(name).to_string_lossy());
    // The DLLs' own folder first, so avformat finds the avcodec beside it.
    LoadLibraryExW(PCWSTR(path.as_ptr()), None, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS)
        .map_err(|e| format!("{name}: {e}"))
}

pub(crate) unsafe fn sym(lib: HMODULE, name: &str, dll: &str) -> Result<*const c_void, String> {
    let c = CString::new(name).unwrap_or_default();
    GetProcAddress(lib, PCSTR(c.as_ptr() as *const u8))
        .map(|f| f as *const c_void)
        .ok_or_else(|| format!("{dll} has no {name}: a different FFmpeg version?"))
}

static API: OnceLock<Result<Api, String>> = OnceLock::new();

/// Where the FFmpeg DLLs are looked for.
pub fn dirs() -> Vec<PathBuf> {
    let exe = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_default();
    vec![exe.join("ffmpeg"), exe]
}

/// FFmpeg, if it could be loaded.
pub fn api() -> Option<&'static Api> {
    API.get_or_init(load).as_ref().ok()
}

/// Why FFmpeg could not be loaded.
pub fn load_error() -> Option<String> {
    API.get_or_init(load).as_ref().err().cloned()
}

fn load() -> Result<Api, String> {
    for d in dirs() {
        if d.join("avutil-59.dll").exists() {
            let api = unsafe { Api::load(&d) }?;
            unsafe {
                (api.av_log_set_level)(AV_LOG_QUIET);
                (api.avformat_network_init)();
            }
            crate::log(&format!("FFmpeg {} from {}", version(&api), d.display()));
            return Ok(api);
        }
    }
    Err(tr("FFmpeg isn't installed next to wex-media (the ffmpeg folder).").into())
}

fn version(api: &Api) -> String {
    unsafe { cstr((api.av_version_info)()) }
}

/// FFmpeg's version string ("7.1.1"), for the About line.
pub fn version_string() -> Option<String> {
    api().map(version)
}

pub unsafe fn cstr(p: *const core::ffi::c_char) -> String {
    if p.is_null() {
        String::new()
    } else {
        CStr::from_ptr(p).to_string_lossy().into_owned()
    }
}

pub const AV_NOPTS_VALUE: i64 = i64::MIN;
pub const AV_DISPOSITION_DEFAULT: i32 = 1;

pub fn err(api: &Api, code: i32) -> String {
    let mut buf = [0 as core::ffi::c_char; 128];
    unsafe {
        (api.av_strerror)(code, buf.as_mut_ptr(), buf.len());
        cstr(buf.as_ptr())
    }
}

pub fn q2d(r: AVRational) -> f64 {
    if r.den == 0 {
        0.0
    } else {
        r.num as f64 / r.den as f64
    }
}

/// A timestamp in `tb` units as seconds (None when there is none).
pub fn secs(ts: i64, tb: AVRational) -> Option<f64> {
    (ts != AV_NOPTS_VALUE).then(|| ts as f64 * q2d(tb))
}

/// A dictionary's entries.
pub unsafe fn dict(api: &Api, d: *const AVDictionary) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if d.is_null() {
        return out;
    }
    let empty = c"";
    let mut e: *const AVDictionaryEntry = std::ptr::null();
    loop {
        e = (api.av_dict_get)(d, empty.as_ptr(), e, AV_DICT_IGNORE_SUFFIX as i32);
        if e.is_null() {
            break;
        }
        out.push((cstr((*e).key), cstr((*e).value)));
    }
    out
}

/// An open file.
pub struct Input {
    pub api: &'static Api,
    pub ctx: *mut AVFormatContext,
}

/// What the player opens: a file, or an online stream (yt-dlp's answer),
/// whose sound may come from a second stream.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Source {
    /// A file's path, or an http(s) URL.
    pub url: String,
    /// A separate sound stream.
    pub audio: Option<String>,
    /// HTTP headers the server wants (User-Agent, Referer...).
    pub headers: Vec<(String, String)>,
}

impl Source {
    pub fn file(path: &Path) -> Source {
        Source { url: path.to_string_lossy().into_owned(), ..Default::default() }
    }
}

/// Stops a blocked network read when the flag is set.
unsafe extern "C" fn interrupted(flag: *mut c_void) -> i32 {
    (!flag.is_null() && (*(flag as *const AtomicBool)).load(Ordering::Relaxed)) as i32
}

impl Input {
    pub fn open(api: &'static Api, path: &Path) -> Result<Input, String> {
        Input::open_url(api, &path.to_string_lossy(), &[], None)
    }

    /// Opens a file or URL. For URLs, `headers` go with every request and
    /// FFmpeg reconnects when the server drops the connection; `abort`, when
    /// set, ends a read that is waiting on the network. Online, FFmpeg's
    /// async protocol reads ahead on its own thread (a few seconds of
    /// video), so a slow moment on the network doesn't stall the picture.
    pub fn open_url(api: &'static Api, url: &str, headers: &[(String, String)], abort: Option<&AtomicBool>) -> Result<Input, String> {
        let online = url.starts_with("http://") || url.starts_with("https://");
        if online {
            if let Ok(i) = Input::open_raw(api, &format!("async:{url}"), headers, abort) {
                return Ok(i);
            }
        }
        Input::open_raw(api, url, headers, abort)
    }

    fn open_raw(api: &'static Api, url: &str, headers: &[(String, String)], abort: Option<&AtomicBool>) -> Result<Input, String> {
        // FFmpeg's file protocol takes UTF-8 paths on Windows.
        let c = CString::new(url.as_bytes()).map_err(|_| "bad path")?;
        let online = url.contains("http://") || url.contains("https://");
        unsafe {
            let mut ctx = (api.avformat_alloc_context)();
            if ctx.is_null() {
                return Err("out of memory".into());
            }
            if let Some(flag) = abort {
                (*ctx).interrupt_callback =
                    AVIOInterruptCB { callback: Some(interrupted), opaque: flag as *const AtomicBool as *mut c_void };
            }
            let mut opts: *mut AVDictionary = std::ptr::null_mut();
            if online {
                let mut extra = String::new();
                let mut agent = String::new();
                for (k, v) in headers {
                    if k.eq_ignore_ascii_case("user-agent") {
                        agent = v.clone();
                    } else {
                        extra.push_str(&format!("{k}: {v}\r\n"));
                    }
                }
                let mut set = |k: &str, v: &str| {
                    if let (Ok(k), Ok(v)) = (CString::new(k), CString::new(v)) {
                        (api.av_dict_set)(&mut opts, k.as_ptr(), v.as_ptr(), 0);
                    }
                };
                if !agent.is_empty() {
                    set("user_agent", &agent);
                }
                if !extra.is_empty() {
                    set("headers", &extra);
                }
                set("reconnect", "1");
                set("reconnect_streamed", "1");
                set("reconnect_on_network_error", "1");
                set("reconnect_delay_max", "4");
                set("rw_timeout", "15000000");
            }
            let r = (api.avformat_open_input)(&mut ctx, c.as_ptr(), std::ptr::null(), &mut opts);
            (api.av_dict_free)(&mut opts);
            if r < 0 {
                // avformat_open_input frees the context when it fails.
                return Err(err(api, r));
            }
            Ok(Input { api, ctx })
        }
    }

    /// Reads enough of the file to know its streams.
    pub fn find_info(&self) -> Result<(), String> {
        let r = unsafe { (self.api.avformat_find_stream_info)(self.ctx, std::ptr::null_mut()) };
        if r < 0 {
            Err(err(self.api, r))
        } else {
            Ok(())
        }
    }

    pub fn streams(&self) -> &[*mut AVStream] {
        unsafe {
            let c = &*self.ctx;
            if c.streams.is_null() {
                &[]
            } else {
                std::slice::from_raw_parts(c.streams, c.nb_streams as usize)
            }
        }
    }

    pub fn stream(&self, i: i32) -> Option<&AVStream> {
        self.streams().get(i as usize).map(|&s| unsafe { &*s })
    }

    /// Seconds (0 when unknown).
    pub fn duration(&self) -> f64 {
        let d = unsafe { (*self.ctx).duration };
        if d == AV_NOPTS_VALUE || d <= 0 {
            0.0
        } else {
            d as f64 / AV_TIME_BASE as f64
        }
    }

    pub fn start_time(&self) -> f64 {
        let s = unsafe { (*self.ctx).start_time };
        if s == AV_NOPTS_VALUE {
            0.0
        } else {
            s as f64 / AV_TIME_BASE as f64
        }
    }

    pub fn best(&self, kind: AVMediaType) -> Option<i32> {
        let i = unsafe { (self.api.av_find_best_stream)(self.ctx, kind, -1, -1, std::ptr::null_mut(), 0) };
        (i >= 0).then_some(i)
    }
}

impl Drop for Input {
    fn drop(&mut self) {
        unsafe { (self.api.avformat_close_input)(&mut self.ctx) }
    }
}

/// An open decoder for one stream.
pub struct Decoder {
    pub api: &'static Api,
    pub ctx: *mut AVCodecContext,
}

impl Decoder {
    pub fn open(api: &'static Api, st: &AVStream) -> Result<Decoder, String> {
        unsafe {
            let par = st.codecpar;
            let codec = (api.avcodec_find_decoder)((*par).codec_id);
            if codec.is_null() {
                return Err(format!("no decoder for {}", cstr((api.avcodec_get_name)((*par).codec_id))));
            }
            let ctx = (api.avcodec_alloc_context3)(codec);
            if ctx.is_null() {
                return Err("out of memory".into());
            }
            let d = Decoder { api, ctx };
            let r = (api.avcodec_parameters_to_context)(ctx, par);
            if r < 0 {
                return Err(err(api, r));
            }
            (*ctx).pkt_timebase = st.time_base;
            // Every core for pictures.
            (*ctx).thread_count = 0;
            let r = (api.avcodec_open2)(ctx, codec, std::ptr::null_mut());
            if r < 0 {
                return Err(err(api, r));
            }
            Ok(d)
        }
    }

    pub fn flush(&self) {
        unsafe { (self.api.avcodec_flush_buffers)(self.ctx) }
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        unsafe { (self.api.avcodec_free_context)(&mut self.ctx) }
    }
}

pub struct Packet {
    pub api: &'static Api,
    pub p: *mut AVPacket,
}

impl Packet {
    pub fn new(api: &'static Api) -> Packet {
        Packet { api, p: unsafe { (api.av_packet_alloc)() } }
    }

    pub fn unref(&self) {
        unsafe { (self.api.av_packet_unref)(self.p) }
    }
}

impl Drop for Packet {
    fn drop(&mut self) {
        unsafe { (self.api.av_packet_free)(&mut self.p) }
    }
}

pub struct Frame {
    pub api: &'static Api,
    pub f: *mut AVFrame,
}

impl Frame {
    pub fn new(api: &'static Api) -> Frame {
        Frame { api, f: unsafe { (api.av_frame_alloc)() } }
    }

    pub fn unref(&self) {
        unsafe { (self.api.av_frame_unref)(self.f) }
    }
}

impl Drop for Frame {
    fn drop(&mut self) {
        unsafe { (self.api.av_frame_free)(&mut self.f) }
    }
}

/// What a stream carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamKind {
    Video,
    Audio,
    Subtitle,
}

/// One stream of a file, as the track menus list it.
#[derive(Debug, Clone, PartialEq)]
pub struct StreamInfo {
    pub index: i32,
    pub kind: StreamKind,
    pub codec: String,
    pub language: String,
    pub title: String,
    pub default: bool,
    pub channels: i32,
    pub width: i32,
    pub height: i32,
}

impl StreamInfo {
    /// "English · 5.1 · ac3", "Track 2".
    pub fn label(&self, n: usize) -> String {
        let mut parts = Vec::new();
        if !self.title.is_empty() {
            parts.push(self.title.clone());
        }
        if !self.language.is_empty() && self.language != "und" {
            parts.push(language_name(&self.language));
        }
        if self.kind == StreamKind::Audio && self.channels > 0 {
            parts.push(match self.channels {
                1 => tr("Mono").to_string(),
                2 => tr("Stereo").to_string(),
                6 => "5.1".to_string(),
                8 => "7.1".to_string(),
                c => format!("{c} ch"),
            });
        }
        if parts.is_empty() {
            parts.push(tr_fmt("Track {n}", &[("n", &(n + 1))]));
        }
        parts.push(self.codec.clone());
        parts.join(" · ")
    }
}

/// A few common ISO 639-2 codes by name; others as written.
pub fn language_name(code: &str) -> String {
    let n = match code.to_ascii_lowercase().as_str() {
        "eng" | "en" => "English",
        "fre" | "fra" | "fr" => "French",
        "ger" | "deu" | "de" => "German",
        "spa" | "es" => "Spanish",
        "ita" | "it" => "Italian",
        "por" | "pt" => "Portuguese",
        "rus" | "ru" => "Russian",
        "jpn" | "ja" => "Japanese",
        "chi" | "zho" | "zh" => "Chinese",
        "kor" | "ko" => "Korean",
        "ara" | "ar" => "Arabic",
        "hin" | "hi" => "Hindi",
        "tur" | "tr" => "Turkish",
        "pol" | "pl" => "Polish",
        "dut" | "nld" | "nl" => "Dutch",
        "swe" | "sv" => "Swedish",
        _ => return code.to_string(),
    };
    n.to_string()
}

/// What a file holds.
#[derive(Debug, Clone, Default)]
pub struct Info {
    pub duration: f64,
    pub tags: Vec<(String, String)>,
    pub streams: Vec<StreamInfo>,
    /// The embedded cover picture (JPEG or PNG bytes).
    pub cover: Option<Vec<u8>>,
    pub format: String,
    /// Pictures a second (0 without video).
    pub fps: f64,
}

impl Info {
    pub fn video(&self) -> Option<&StreamInfo> {
        self.streams.iter().find(|s| s.kind == StreamKind::Video)
    }

    pub fn of(&self, kind: StreamKind) -> Vec<&StreamInfo> {
        self.streams.iter().filter(|s| s.kind == kind).collect()
    }

    pub fn tag(&self, key: &str) -> Option<&str> {
        self.tags.iter().find(|(k, v)| k.eq_ignore_ascii_case(key) && !v.is_empty()).map(|(_, v)| v.as_str())
    }
}

/// Reads a file's streams, tags and cover. `deep` reads into the file to
/// find durations formats don't state (slower: the library scan skips it
/// when the container already says).
pub fn probe(path: &Path, deep: bool) -> Result<Info, String> {
    probe_url(&path.to_string_lossy(), &[], deep)
}

/// The first audio stream of a separate sound stream is numbered from here.
pub const EXTRA: i32 = 1 << 16;

/// Reads an online stream (and its separate sound stream, whose streams
/// are numbered from `EXTRA`). Waits on the network: not for the window's thread.
pub fn probe_source(src: &Source) -> Result<Info, String> {
    let mut info = probe_url(&src.url, &src.headers, true)?;
    if let Some(a) = &src.audio {
        let extra = probe_url(a, &src.headers, true)?;
        info.streams.retain(|s| s.kind != StreamKind::Audio);
        for mut s in extra.streams.into_iter().filter(|s| s.kind == StreamKind::Audio) {
            s.index += EXTRA;
            info.streams.push(s);
        }
        if info.duration <= 0.0 {
            info.duration = extra.duration;
        }
    }
    Ok(info)
}

fn probe_url(url: &str, headers: &[(String, String)], deep: bool) -> Result<Info, String> {
    let api = api().ok_or_else(|| load_error().unwrap_or_default())?;
    let input = Input::open_url(api, url, headers, None)?;
    if deep || input.duration() <= 0.0 {
        input.find_info()?;
    }
    let mut info = Info { duration: input.duration(), ..Default::default() };
    unsafe {
        let fmt = (*input.ctx).iformat;
        if !fmt.is_null() {
            info.format = cstr((*fmt).name);
        }
        info.tags = dict(api, (*input.ctx).metadata);
    }
    for &sp in input.streams() {
        let st = unsafe { &*sp };
        let par = unsafe { &*st.codecpar };
        let meta = unsafe { dict(api, st.metadata) };
        let get = |k: &str| meta.iter().find(|(a, _)| a.eq_ignore_ascii_case(k)).map(|(_, v)| v.clone()).unwrap_or_default();
        if st.disposition & AV_DISPOSITION_ATTACHED_PIC as i32 != 0 {
            if info.cover.is_none() && st.attached_pic.size > 0 && !st.attached_pic.data.is_null() {
                let bytes = unsafe { std::slice::from_raw_parts(st.attached_pic.data, st.attached_pic.size as usize) };
                info.cover = Some(bytes.to_vec());
            }
            continue;
        }
        let kind = match par.codec_type {
            AVMEDIA_TYPE_VIDEO => {
                if info.fps == 0.0 {
                    info.fps = q2d(st.avg_frame_rate);
                }
                StreamKind::Video
            }
            AVMEDIA_TYPE_AUDIO => {
                // Ogg, FLAC and Opus keep the tags on the audio stream.
                for (k, v) in &meta {
                    if !info.tags.iter().any(|(a, _)| a.eq_ignore_ascii_case(k)) {
                        info.tags.push((k.clone(), v.clone()));
                    }
                }
                StreamKind::Audio
            }
            AVMEDIA_TYPE_SUBTITLE => StreamKind::Subtitle,
            _ => continue,
        };
        info.streams.push(StreamInfo {
            index: st.index,
            kind,
            codec: unsafe { cstr((api.avcodec_get_name)(par.codec_id)) },
            language: get("language"),
            title: get("title"),
            default: st.disposition & AV_DISPOSITION_DEFAULT != 0,
            channels: par.ch_layout.nb_channels,
            width: par.width,
            height: par.height,
        });
    }
    Ok(info)
}
