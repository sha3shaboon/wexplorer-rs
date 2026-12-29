//! Wallpapers that change or move: a picture for each mode, pictures by the
//! time of day, a looping video, or a shader drawn on the GPU that can follow
//! the pointer and move with what is playing. What shows when, and when it
//! rests.

use crate::config::{DesktopConfig, LiveWallpaper};

/// The built-in shaders: (setting value, label).
pub const SHADERS: &[(&str, &str)] =
    &[("aurora", "Aurora"), ("waves", "Waves"), ("nebula", "Nebula"), ("gradient", "Gradient"), ("particles", "Particles")];

/// How often a shader is drawn while it moves (30 frames a second).
pub const SHADER_FRAME_MS: u32 = 33;

/// The time a picture in a timed folder starts at, in minutes after
/// midnight, from its name: "07-00 dawn.jpg", "0700.jpg", "7.30.png",
/// "19_45 dusk.png".
pub fn time_of_name(name: &str) -> Option<u32> {
    let digits = |s: &str| s.chars().take_while(|c| c.is_ascii_digit()).collect::<String>();
    let h = digits(name);
    let (hours, minutes) = if h.len() == 4 {
        (h[..2].parse::<u32>().ok()?, h[2..].parse::<u32>().ok()?)
    } else if (1..=2).contains(&h.len()) {
        let rest = &name[h.len()..];
        let sep = rest.chars().next()?;
        if !matches!(sep, '-' | '.' | '_' | ':') {
            return None;
        }
        let m = digits(&rest[1..]);
        if m.len() != 2 {
            return None;
        }
        (h.parse().ok()?, m.parse().ok()?)
    } else {
        return None;
    };
    (hours < 24 && minutes < 60).then_some(hours * 60 + minutes)
}

/// Pictures by their start times (minutes), sorted.
pub fn timed_list<I: IntoIterator<Item = String>>(names: I) -> Vec<(u32, String)> {
    let mut list: Vec<(u32, String)> = names
        .into_iter()
        .filter(|n| {
            let l = n.to_ascii_lowercase();
            [".jpg", ".jpeg", ".png", ".bmp", ".webp", ".heic", ".jxl"].iter().any(|e| l.ends_with(e))
        })
        .filter_map(|n| Some((time_of_name(&n)?, n)))
        .collect();
    list.sort();
    list
}

/// Which of `list` shows at `now` (minutes after midnight): the last one
/// started; before the first of the day, the day's last one.
pub fn timed_pick(list: &[(u32, String)], now: u32) -> Option<usize> {
    if list.is_empty() {
        return None;
    }
    Some(list.iter().rposition(|(t, _)| *t <= now).unwrap_or(list.len() - 1))
}

/// Minutes until the next picture in `list` takes over after `now`.
pub fn timed_next(list: &[(u32, String)], now: u32) -> Option<u32> {
    if list.len() < 2 {
        return None;
    }
    let next = list.iter().find(|(t, _)| *t > now).map_or(list[0].0 + 24 * 60, |(t, _)| *t);
    Some(next - now)
}

/// The still picture for the mode: `wallpaper_dark` in dark mode when set.
pub fn picture_for_mode(d: &DesktopConfig, dark: bool) -> &str {
    if dark && !d.wallpaper_dark.trim().is_empty() {
        d.wallpaper_dark.trim()
    } else {
        d.wallpaper.trim()
    }
}

/// What is going on that may make a live wallpaper rest.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Conditions {
    pub battery_saver: bool,
    pub on_battery: bool,
    /// An app fills the monitor (a game, a video, a presentation).
    pub fullscreen: bool,
    /// Windows cover (nearly all of) the desktop.
    pub covered: bool,
    /// The session is locked or the display is off.
    pub away: bool,
    /// The setting to keep moving on battery.
    pub on_battery_allowed: bool,
}

impl Conditions {
    /// The wallpaper moves; otherwise it rests on its last frame.
    pub fn moving(&self) -> bool {
        !(self.battery_saver || self.fullscreen || self.covered || self.away || (self.on_battery && !self.on_battery_allowed))
    }

    /// Why it rests, for the log and Settings.
    pub fn why_resting(&self) -> Option<&'static str> {
        if self.away {
            Some("away")
        } else if self.fullscreen {
            Some("full screen")
        } else if self.covered {
            Some("covered")
        } else if self.battery_saver {
            Some("battery saver")
        } else if self.on_battery && !self.on_battery_allowed {
            Some("on battery")
        } else {
            None
        }
    }
}

/// The share of a monitor that windows must cover for the desktop to count
/// as covered.
pub const COVERED_SHARE: f32 = 0.95;

/// What kind of live wallpaper the settings ask for, once checked: a video
/// needs a file, a shader a known name.
pub fn kind(d: &DesktopConfig) -> LiveWallpaper {
    match d.live {
        LiveWallpaper::Video if !d.video.trim().is_empty() => LiveWallpaper::Video,
        LiveWallpaper::Shader if shader_index(&d.shader).is_some() => LiveWallpaper::Shader,
        _ => LiveWallpaper::Off,
    }
}

/// The index of the shader called `name` in [`SHADERS`].
pub fn shader_index(name: &str) -> Option<usize> {
    SHADERS.iter().position(|(k, _)| k.eq_ignore_ascii_case(name.trim()))
}

/// How loud what is playing is, smoothed so a shader breathes with it
/// instead of flickering: quick to rise, slow to fall.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Level {
    pub value: f32,
}

impl Level {
    const RISE_MS: f32 = 40.0;
    const FALL_MS: f32 = 350.0;

    /// Take a new peak (0 to 1) `dt_ms` after the last.
    pub fn feed(&mut self, peak: f32, dt_ms: f32) -> f32 {
        let peak = peak.clamp(0.0, 1.0);
        let tau = if peak > self.value { Self::RISE_MS } else { Self::FALL_MS };
        let k = 1.0 - (-dt_ms.max(0.0) / tau).exp();
        self.value += (peak - self.value) * k;
        self.value
    }
}

/// What a shader is given each frame (laid out as its constant buffer:
/// sixteen floats).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[repr(C)]
pub struct ShaderInput {
    /// Seconds since it started, times the speed.
    pub time: f32,
    /// The music's level (0 to 1).
    pub level: f32,
    /// The surface's size in pixels.
    pub width: f32,
    pub height: f32,
    /// The pointer, 0 to 1 across and down (0.5 when not followed).
    pub pointer_x: f32,
    pub pointer_y: f32,
    /// 1 in dark mode.
    pub dark: f32,
    pub _pad: f32,
    /// The accent and the surface colour (RGBA).
    pub accent: [f32; 4],
    pub surface: [f32; 4],
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_from_names() {
        assert_eq!(time_of_name("07-00 dawn.jpg"), Some(420));
        assert_eq!(time_of_name("0700.jpg"), Some(420));
        assert_eq!(time_of_name("7.30.png"), Some(450));
        assert_eq!(time_of_name("19_45 dusk.png"), Some(1185));
        assert_eq!(time_of_name("23:59.png"), Some(1439));
        assert_eq!(time_of_name("24-00.jpg"), None);
        assert_eq!(time_of_name("12-60.jpg"), None);
        assert_eq!(time_of_name("dawn.jpg"), None);
        assert_eq!(time_of_name("123.jpg"), None);
        assert_eq!(time_of_name("7-3.jpg"), None);
    }

    #[test]
    fn the_last_started_picture_shows() {
        let list =
            timed_list(["19-30 night.jpg", "07-00 day.png", "notes.txt", "12-00 noon.jpg", "sunset.jpg"].into_iter().map(String::from));
        assert_eq!(list.iter().map(|(t, _)| *t).collect::<Vec<_>>(), vec![420, 720, 1170]);
        assert_eq!(list[timed_pick(&list, 8 * 60).unwrap()].1, "07-00 day.png");
        assert_eq!(list[timed_pick(&list, 12 * 60).unwrap()].1, "12-00 noon.jpg");
        // After midnight, the night picture still shows.
        assert_eq!(list[timed_pick(&list, 60).unwrap()].1, "19-30 night.jpg");
        assert_eq!(timed_next(&list, 60), Some(360));
        assert_eq!(timed_next(&list, 20 * 60), Some(4 * 60 + 420));
        assert_eq!(timed_pick(&[], 10), None);
        assert_eq!(timed_next(&list[..1], 10), None);
    }

    #[test]
    fn a_picture_for_each_mode() {
        let mut d = DesktopConfig { wallpaper: "light.jpg".into(), ..Default::default() };
        assert_eq!(picture_for_mode(&d, true), "light.jpg");
        d.wallpaper_dark = "dark.jpg".into();
        assert_eq!(picture_for_mode(&d, true), "dark.jpg");
        assert_eq!(picture_for_mode(&d, false), "light.jpg");
    }

    #[test]
    fn it_rests_when_nobody_sees_it_or_power_is_short() {
        let c = Conditions::default();
        assert!(c.moving());
        for rest in [
            Conditions { battery_saver: true, ..c },
            Conditions { fullscreen: true, ..c },
            Conditions { covered: true, ..c },
            Conditions { away: true, ..c },
            Conditions { on_battery: true, ..c },
        ] {
            assert!(!rest.moving(), "{rest:?}");
            assert!(rest.why_resting().is_some());
        }
        assert!(Conditions { on_battery: true, on_battery_allowed: true, ..c }.moving());
        // Battery saver wins over the setting.
        assert!(!Conditions { on_battery: true, on_battery_allowed: true, battery_saver: true, ..c }.moving());
    }

    #[test]
    fn only_a_usable_live_wallpaper_counts() {
        let mut d = DesktopConfig { live: LiveWallpaper::Video, ..Default::default() };
        assert_eq!(kind(&d), LiveWallpaper::Off, "no video file");
        d.video = "a.mp4".into();
        assert_eq!(kind(&d), LiveWallpaper::Video);
        d.live = LiveWallpaper::Shader;
        d.shader = "Nebula".into();
        assert_eq!(kind(&d), LiveWallpaper::Shader);
        d.shader = "nope".into();
        assert_eq!(kind(&d), LiveWallpaper::Off);
        assert_eq!(kind(&DesktopConfig::default()), LiveWallpaper::Off);
    }

    #[test]
    fn the_level_rises_fast_and_falls_slowly() {
        let mut l = Level::default();
        l.feed(1.0, 40.0);
        assert!(l.value > 0.6, "{}", l.value);
        let up = l.value;
        l.feed(0.0, 40.0);
        assert!(l.value > up * 0.85, "falls slowly: {}", l.value);
        for _ in 0..100 {
            l.feed(0.0, 33.0);
        }
        assert!(l.value < 0.01);
        assert_eq!(std::mem::size_of::<ShaderInput>(), 64, "a 64-byte constant buffer");
    }
}
