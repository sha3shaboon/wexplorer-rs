//! The island's prayer times (M35): today's times for the place, worked
//! out on this PC ([`wex_core::prayer`]), a banner in the island as each
//! prayer's time comes (or a heads-up before), and the sound the person
//! chose with it.

use windows::core::{Interface, HSTRING};
use windows::Foundation::Uri;
use windows::Media::Core::MediaSource;
use windows::Media::Playback::{IMediaPlaybackSource, MediaPlayer};
use windows::Win32::System::Diagnostics::Debug::MessageBeep;
use windows::Win32::UI::WindowsAndMessaging::MB_ICONASTERISK;

use wex_core::config::PrayerSound;
use wex_core::i18n::{tr, tr_fmt};
use wex_core::island::Kind;
use wex_core::prayer::{self, Prayer, Times};

use super::island_paint::PrayerBanner;
use super::shell::{self, Shell};
use super::{log, mat};

/// Today's times, worked out once a day (or when the settings change).
#[derive(Default)]
pub struct PrayerState {
    /// (year, month, day, place) the times are for.
    day: Option<(u16, u16, u16, i64, i64)>,
    pub times: Option<Times>,
    /// The place's name, if it came from the weather.
    pub place: String,
    /// What was told today: (prayer, heads-up), so each shows once.
    told: Vec<(Prayer, bool)>,
    pub banner: Option<PrayerBanner>,
    player: Option<MediaPlayer>,
}

/// The local date and time now: (year, month, day, hours as a fraction).
pub fn local_now() -> (u16, u16, u16, f64) {
    let st = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    (st.wYear, st.wMonth, st.wDay, st.wHour as f64 + st.wMinute as f64 / 60.0 + st.wSecond as f64 / 3600.0)
}

/// Whether the clock is 12-hour (the taskbar's own time says so).
pub fn h12() -> bool {
    super::taskbar::time_text(windows::Win32::Globalization::TIME_NOSECONDS).chars().any(|c| c.is_alphabetic())
}

/// `C:\a b\c.mp3` as `file:///C:/a%20b/c.mp3`.
fn file_uri(path: &str) -> String {
    let mut out = String::from("file:///");
    for c in path.replace('\\', "/").chars() {
        match c {
            'A'..='Z' | 'a'..='z' | '0'..='9' | '/' | ':' | '.' | '-' | '_' | '~' => out.push(c),
            c => {
                let mut b = [0u8; 4];
                for byte in c.encode_utf8(&mut b).bytes() {
                    out.push_str(&format!("%{byte:02X}"));
                }
            }
        }
    }
    out
}

impl Shell {
    /// The place prayer times are for: the setting, else the weather's.
    fn prayer_place(&self) -> Option<(f64, f64, String)> {
        if let Some((lat, lon)) = wex_core::hub::parse_place(&self.cfg.island.prayer_place) {
            return Some((lat, lon, String::new()));
        }
        self.weather.place.clone()
    }

    /// Today's times (worked out again on a new day, place or setting).
    pub fn prayer_times(&mut self) -> Option<Times> {
        let (lat, lon, name) = self.prayer_place()?;
        let (y, m, d, _) = local_now();
        let key = (y, m, d, (lat * 1e4).round() as i64, (lon * 1e4).round() as i64);
        let st = &mut self.island.prayer;
        if st.day != Some(key) || st.times.is_none() {
            let tz = super::fm::utc_offset_min() as f64 / 60.0;
            let times = prayer::times(y as i32, m as u32, d as u32, lat, lon, tz, &self.cfg.island.prayer_rules());
            if st.day.is_some_and(|k| (k.0, k.1, k.2) != (y, m, d)) {
                st.told.clear();
            }
            st.day = Some(key);
            st.times = Some(times);
            st.place = name;
            log::info(&format!(
                "prayer: {}",
                times.list().iter().map(|(p, t)| format!("{:?} {}", p, prayer::clock(*t, false))).collect::<Vec<_>>().join(", ")
            ));
        }
        st.times
    }

    /// The settings changed: work the times out again.
    pub fn prayer_config_changed(&mut self) {
        self.island.prayer.day = None;
        self.island.prayer.times = None;
    }

    /// Each minute: a banner when a prayer's time comes, or a heads-up before.
    pub fn prayer_minute(&mut self) {
        let c = &self.cfg.island;
        if !c.enabled || !c.page_prayer || !c.prayer_banner {
            return;
        }
        let remind = c.prayer_remind.min(60) as f64 / 60.0;
        let Some(times) = self.prayer_times() else { return };
        let (_, _, _, now) = local_now();
        let h12 = h12();
        let list: Vec<(Prayer, f64)> = times.list().into_iter().filter(|(p, _)| p.is_prayer()).collect();
        for (i, (p, t)) in list.iter().enumerate() {
            let due = now >= *t && now < t + 2.0 / 60.0;
            let soon = remind > 0.0 && now >= t - remind && now < *t;
            let heads_up = soon && !due;
            if !(due || soon) || self.island.prayer.told.contains(&(*p, heads_up)) {
                continue;
            }
            self.island.prayer.told.push((*p, heads_up));
            let sub = if heads_up {
                tr_fmt("in {time}", &[("time", &prayer::until(now, *t))])
            } else {
                match list.get(i + 1) {
                    Some((n, nt)) => tr_fmt("{prayer} at {time}", &[("prayer", &n.name()), ("time", &prayer::clock(*nt, h12))]),
                    None => tr("The last prayer today").to_string(),
                }
            };
            let sounding = !heads_up && self.prayer_sound();
            log::info(&format!("prayer: {p:?} {}", if heads_up { "soon" } else { "now" }));
            self.island.prayer.banner = Some(PrayerBanner { name: p.name().into(), time: prayer::clock(*t, h12), sub, sounding });
            self.island_banner(Kind::Prayer);
            break;
        }
    }

    /// Play the chosen sound; whether a file plays (the Silence button).
    fn prayer_sound(&mut self) -> bool {
        match self.cfg.island.prayer_sound {
            PrayerSound::Off => false,
            PrayerSound::Chime => {
                unsafe {
                    let _ = MessageBeep(MB_ICONASTERISK);
                }
                false
            }
            PrayerSound::File => {
                let path = self.cfg.island.prayer_sound_file.trim().trim_matches('"').to_string();
                if path.is_empty() || !std::path::Path::new(&path).is_file() {
                    log::warn(&format!("prayer: no sound file at {path:?}"));
                    return false;
                }
                let played = (|| -> windows::core::Result<MediaPlayer> {
                    let player = MediaPlayer::new()?;
                    let src = MediaSource::CreateFromUri(&Uri::CreateUri(&HSTRING::from(file_uri(&path)))?)?;
                    player.SetSource(&src.cast::<IMediaPlaybackSource>()?)?;
                    player.Play()?;
                    Ok(player)
                })();
                match played {
                    Ok(p) => {
                        self.island.prayer.player = Some(p);
                        true
                    }
                    Err(e) => {
                        log::warn(&format!("prayer: playing {path}: {e}"));
                        false
                    }
                }
            }
        }
    }

    /// Stop the sound (Silence, or the banner put away).
    pub fn prayer_silence(&mut self) {
        if let Some(p) = self.island.prayer.player.take() {
            let _ = p.Pause();
            let _ = p.Close();
        }
        if let Some(b) = &mut self.island.prayer.banner {
            b.sounding = false;
        }
        if let Some(w) = &self.island.win {
            shell::invalidate(w.hwnd);
        }
    }

    /// The banner's time ran out: while the sound still plays, it stays.
    pub fn prayer_keep(&mut self) -> bool {
        use windows::Media::Playback::MediaPlaybackState;
        let playing =
            self.island.prayer.player.as_ref().and_then(|p| p.PlaybackSession().ok()).and_then(|s| s.PlaybackState().ok()).is_some_and(
                |s| s == MediaPlaybackState::Playing || s == MediaPlaybackState::Opening || s == MediaPlaybackState::Buffering,
            );
        if playing {
            self.island.model.start(Kind::Prayer, mat::now());
        } else if self.island.prayer.player.take().is_some() {
            if let Some(b) = &mut self.island.prayer.banner {
                b.sounding = false;
            }
        }
        playing
    }

    /// Put the prayer banner away.
    pub fn prayer_done(&mut self) {
        self.prayer_silence();
        self.island.prayer.banner = None;
        self.island.model.end(Kind::Prayer);
        self.island_morph(mat::now());
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn file_uris() {
        assert_eq!(super::file_uri("C:\\a b\\adhān.mp3"), "file:///C:/a%20b/adh%C4%81n.mp3");
    }
}
