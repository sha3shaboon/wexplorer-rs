//! Live wallpapers behind the desktop: a video looped without sound, or a
//! small GPU shader that follows the pointer and moves with the music.
//! Either rests on its last frame on battery saver (and on battery unless
//! allowed), while an app is full screen, while windows cover the
//! desktop, and while the session is locked.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, GetForegroundWindow, IsZoomed, KillTimer, SetTimer};

use wex_core::config::{Config, LiveWallpaper};
use wex_core::livewall::{self, Conditions, Level, ShaderInput};
use wex_win::shader::ShaderWall;
use wex_win::video::VideoWall;
use wex_win::window;

use super::shell::{self, Shell};
use super::{log, tracker};

/// On the desktop window: a frame (moving) or a look at the conditions (resting).
pub const TIMER_LIVE: usize = 61;
/// How often a resting wallpaper looks whether it may move again.
const REST_CHECK_MS: u32 = 1000;

/// The session is locked (set from the session notices).
static LOCKED: AtomicBool = AtomicBool::new(false);

pub fn set_locked(on: bool) {
    LOCKED.store(on, Ordering::Relaxed);
}

enum Source {
    Shader(Box<ShaderWall>),
    Video(Box<VideoWall>),
}

pub struct Live {
    source: Source,
    /// What it was made from: settings that need it made again.
    key: String,
    /// The shader's clock: seconds it has moved (it stops while resting).
    clock: f32,
    last: Instant,
    level: Level,
    meter: wex_win::audio::PeakMeter,
    pointer: (f32, f32),
    pub moving: bool,
    pub why_resting: Option<&'static str>,
    /// The frame drawn last (kept while resting).
    pub frame: Option<ID2D1Bitmap1>,
    pub frames: u64,
    /// Average time to make a frame (ms).
    pub frame_ms: f64,
}

fn key_of(cfg: &Config) -> String {
    let d = &cfg.desktop;
    match livewall::kind(d) {
        LiveWallpaper::Off => String::new(),
        LiveWallpaper::Shader => format!("shader|{}", d.shader.to_ascii_lowercase()),
        LiveWallpaper::Video => format!("video|{}", d.video.trim()),
    }
}

impl Live {
    fn make(sh: &Shell, cfg: &Config) -> Option<Live> {
        let d = &cfg.desktop;
        let key = key_of(cfg);
        let source = match livewall::kind(d) {
            LiveWallpaper::Off => return None,
            LiveWallpaper::Shader => {
                let i = livewall::shader_index(&d.shader)?;
                match ShaderWall::new(&sh.gfx, i) {
                    Ok(s) => Source::Shader(Box::new(s)),
                    Err(e) => {
                        log::warn(&format!("live wallpaper: shader {} would not build: {e}", d.shader));
                        return None;
                    }
                }
            }
            LiveWallpaper::Video => {
                let path = wex_win::util::expand_env(d.video.trim());
                if !std::path::Path::new(&path).is_file() {
                    log::warn(&format!("live wallpaper: no video at {path}"));
                    return None;
                }
                match VideoWall::open(&path) {
                    Ok(v) => Source::Video(Box::new(v)),
                    Err(e) => {
                        log::warn(&format!("live wallpaper: video {path} would not open: {e}"));
                        return None;
                    }
                }
            }
        };
        log::info(&format!("live wallpaper: {key}"));
        Some(Live {
            source,
            key,
            clock: 0.0,
            last: Instant::now(),
            level: Level::default(),
            meter: Default::default(),
            pointer: (0.5, 0.5),
            moving: false,
            why_resting: None,
            frame: None,
            frames: 0,
            frame_ms: 0.0,
        })
    }

    pub fn is_video(&self) -> bool {
        matches!(self.source, Source::Video(_))
    }

    pub fn video_error(&self) -> Option<u32> {
        match &self.source {
            Source::Video(v) => v.error(),
            Source::Shader(_) => None,
        }
    }
}

impl Shell {
    /// What may make the wallpaper rest, now.
    pub fn live_conditions(&self) -> Conditions {
        let (saver, battery) = super::sysset::energy_saver();
        let mut ps = windows::Win32::System::Power::SYSTEM_POWER_STATUS::default();
        let on_battery = battery && unsafe { windows::Win32::System::Power::GetSystemPowerStatus(&mut ps) }.is_ok() && ps.ACLineStatus == 0;
        let fg = unsafe { GetForegroundWindow() };
        let others = !fg.is_invalid() && !tracker::traits(fg, self.own_pid).own;
        let fullscreen = others && self.is_fullscreen_app(fg);
        let covered = others && {
            let zoomed = unsafe { IsZoomed(fg).as_bool() };
            let share = window::monitor_of_window(fg).filter(|m| m.primary).map_or(0.0, |m| {
                let r = window::window_rect(fg);
                let w = (r.right.min(m.work.right) - r.left.max(m.work.left)).max(0) as f32;
                let h = (r.bottom.min(m.work.bottom) - r.top.max(m.work.top)).max(0) as f32;
                w * h / (m.work.width().max(1) as f32 * m.work.height().max(1) as f32)
            });
            share >= livewall::COVERED_SHARE || (zoomed && share > 0.5)
        };
        Conditions {
            battery_saver: saver,
            on_battery,
            fullscreen,
            covered,
            away: LOCKED.load(Ordering::Relaxed),
            on_battery_allowed: self.cfg.desktop.live_on_battery,
        }
    }

    /// The settings changed (or the desktop was made): start, change or
    /// stop the live wallpaper.
    pub fn live_config_changed(&mut self) {
        let want = key_of(&self.cfg);
        let have = self.desktop.as_ref().and_then(|d| d.live.as_ref().map(|l| l.key.clone())).unwrap_or_default();
        if want == have {
            return;
        }
        let made = if want.is_empty() { None } else { Live::make(self, &self.cfg.clone()) };
        let Some(d) = &mut self.desktop else { return };
        let hwnd = d.hwnd;
        d.live = made;
        unsafe {
            let _ = KillTimer(Some(hwnd), TIMER_LIVE);
        }
        if d.live.is_some() {
            self.live_tick();
        } else {
            log::info("live wallpaper: off");
        }
        shell::invalidate(hwnd);
    }

    /// A frame, or a look at whether it may move again.
    pub fn live_tick(&mut self) {
        let cond = self.live_conditions();
        let follow = self.cfg.desktop.live_pointer;
        let music = self.cfg.desktop.live_music;
        let speed = self.cfg.desktop.shader_speed;
        let Some(d) = &mut self.desktop else { return };
        let hwnd = d.hwnd;
        let origin = d.origin();
        let Some(live) = &mut d.live else {
            unsafe {
                let _ = KillTimer(Some(hwnd), TIMER_LIVE);
            }
            return;
        };
        let moving = cond.moving();
        if moving != live.moving || (!moving && live.why_resting != cond.why_resting()) {
            log::info(&format!(
                "live wallpaper: {}",
                if moving { "moving".to_owned() } else { format!("resting ({})", cond.why_resting().unwrap_or("")) }
            ));
        }
        let was_moving = live.moving;
        live.moving = moving;
        live.why_resting = cond.why_resting();
        let now = Instant::now();
        let dt = now.duration_since(live.last).as_secs_f32().min(0.25);
        live.last = now;
        if let Source::Video(v) = &mut live.source {
            v.set_playing(moving);
        }
        if moving {
            live.clock += dt * speed;
            let peak = if music { live.meter.peak() } else { 0.0 };
            live.level.feed(peak, dt * 1000.0);
            if follow {
                let mut p = POINT::default();
                if unsafe { GetCursorPos(&mut p) }.is_ok() {
                    let tx = ((p.x - origin.left) as f32 / origin.width().max(1) as f32).clamp(0.0, 1.0);
                    let ty = ((p.y - origin.top) as f32 / origin.height().max(1) as f32).clamp(0.0, 1.0);
                    // Eased, so it drifts after the pointer.
                    let k = 1.0 - (-dt / 0.6).exp();
                    live.pointer.0 += (tx - live.pointer.0) * k;
                    live.pointer.1 += (ty - live.pointer.1) * k;
                }
            } else {
                live.pointer = (0.5, 0.5);
            }
            shell::invalidate(hwnd);
        }
        if moving != was_moving || live.frames == 0 || moving {
            let ms = if moving { livewall::SHADER_FRAME_MS } else { REST_CHECK_MS };
            unsafe { SetTimer(Some(hwnd), TIMER_LIVE, ms, None) };
        }
    }

    /// The frame to draw in place of the picture this paint (made now for
    /// a shader, the newest decoded for a video). `size` is the desktop's
    /// size in pixels.
    pub fn live_frame(&mut self, size: (u32, u32)) -> Option<ID2D1Bitmap1> {
        let t = &self.cfg.theme.tokens;
        let (accent, surface, dark) = (t.accent, t.content, t.dark);
        let gfx = self.gfx.clone();
        let live = self.desktop.as_mut()?.live.as_mut()?;
        if !live.moving && live.frame.is_some() {
            return live.frame.clone();
        }
        let t0 = Instant::now();
        let frame = match &mut live.source {
            Source::Shader(s) => {
                // Half the pixels: shaders are soft, and the GPU stays cool.
                let half = ((size.0 / 2).max(1), (size.1 / 2).max(1));
                let input = ShaderInput {
                    time: live.clock,
                    level: live.level.value,
                    width: half.0 as f32,
                    height: half.1 as f32,
                    pointer_x: live.pointer.0,
                    pointer_y: live.pointer.1,
                    dark: if dark { 1.0 } else { 0.0 },
                    _pad: 0.0,
                    accent: [accent.r, accent.g, accent.b, 1.0],
                    surface: [surface.r, surface.g, surface.b, 1.0],
                };
                match s.render(&gfx, half, &input) {
                    Ok(b) => Some(b),
                    Err(e) => {
                        log::warn(&format!("live wallpaper: frame failed: {e}"));
                        None
                    }
                }
            }
            Source::Video(v) => v.frame(&gfx),
        };
        if frame.is_some() {
            live.frames += 1;
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            live.frame_ms = if live.frames == 1 { ms } else { live.frame_ms * 0.9 + ms * 0.1 };
            live.frame = frame;
        }
        live.frame.clone()
    }
}
