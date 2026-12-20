//! Windows' media controls (SMTC): what plays shows on the lock screen, in
//! the shell's quick settings media card and the volume flyout, and the
//! keyboard's media keys reach the player.

use windows::core::{Ref, HSTRING};
use windows::Foundation::{TimeSpan, TypedEventHandler};
use windows::Media::{
    MediaPlaybackStatus, MediaPlaybackType, SystemMediaTransportControls, SystemMediaTransportControlsButton,
    SystemMediaTransportControlsButtonPressedEventArgs, SystemMediaTransportControlsTimelineProperties,
};
use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream, RandomAccessStreamReference};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::WinRT::ISystemMediaTransportControlsInterop;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

/// Posted with the button pressed (wParam): play, pause, next, previous.
pub const WM_SMTC: u32 = WM_APP + 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Play,
    Pause,
    Next,
    Previous,
    Stop,
}

pub fn button(wp: usize) -> Option<Button> {
    let b = SystemMediaTransportControlsButton(wp as i32);
    Some(match b {
        SystemMediaTransportControlsButton::Play => Button::Play,
        SystemMediaTransportControlsButton::Pause => Button::Pause,
        SystemMediaTransportControlsButton::Next => Button::Next,
        SystemMediaTransportControlsButton::Previous => Button::Previous,
        SystemMediaTransportControlsButton::Stop => Button::Stop,
        _ => return None,
    })
}

pub struct Smtc {
    c: SystemMediaTransportControls,
    token: i64,
}

impl Smtc {
    pub fn new(hwnd: HWND) -> Option<Smtc> {
        let interop = windows::core::factory::<SystemMediaTransportControls, ISystemMediaTransportControlsInterop>().ok()?;
        let c: SystemMediaTransportControls = unsafe { interop.GetForWindow(hwnd) }.ok()?;
        c.SetIsEnabled(true).ok()?;
        let _ = c.SetIsPlayEnabled(true);
        let _ = c.SetIsPauseEnabled(true);
        let _ = c.SetIsNextEnabled(true);
        let _ = c.SetIsPreviousEnabled(true);
        let _ = c.SetIsStopEnabled(true);
        let h = hwnd.0 as isize;
        let token = c
            .ButtonPressed(&TypedEventHandler::new(
                move |_: Ref<SystemMediaTransportControls>, args: Ref<SystemMediaTransportControlsButtonPressedEventArgs>| {
                    if let Some(a) = args.as_ref() {
                        let b = a.Button()?;
                        unsafe {
                            let _ = PostMessageW(Some(HWND(h as *mut _)), WM_SMTC, WPARAM(b.0 as usize), LPARAM(0));
                        }
                    }
                    Ok(())
                },
            ))
            .ok()?;
        Some(Smtc { c, token })
    }

    /// What plays: a song (with its cover's bytes) or a video.
    pub fn set(&self, music: bool, title: &str, artist: &str, album: &str, cover: Option<&[u8]>) {
        let r = (|| -> windows::core::Result<()> {
            let u = self.c.DisplayUpdater()?;
            u.ClearAll()?;
            if music {
                u.SetType(MediaPlaybackType::Music)?;
                let m = u.MusicProperties()?;
                m.SetTitle(&HSTRING::from(title))?;
                m.SetArtist(&HSTRING::from(artist))?;
                m.SetAlbumTitle(&HSTRING::from(album))?;
            } else {
                u.SetType(MediaPlaybackType::Video)?;
                let v = u.VideoProperties()?;
                v.SetTitle(&HSTRING::from(title))?;
            }
            if let Some(bytes) = cover {
                let stream = InMemoryRandomAccessStream::new()?;
                let w = DataWriter::CreateDataWriter(&stream.GetOutputStreamAt(0)?)?;
                w.WriteBytes(bytes)?;
                w.StoreAsync()?.join()?;
                w.FlushAsync()?.join()?;
                let _ = w.DetachStream();
                u.SetThumbnail(&RandomAccessStreamReference::CreateFromStream(&stream)?)?;
            }
            u.Update()
        })();
        if let Err(e) = r {
            crate::log(&format!("media controls: {e}"));
        }
    }

    pub fn status(&self, playing: Option<bool>) {
        let s = match playing {
            Some(true) => MediaPlaybackStatus::Playing,
            Some(false) => MediaPlaybackStatus::Paused,
            None => MediaPlaybackStatus::Stopped,
        };
        let _ = self.c.SetPlaybackStatus(s);
    }

    pub fn timeline(&self, pos: f64, dur: f64) {
        let ts = |s: f64| TimeSpan { duration: (s.max(0.0) * 10_000_000.0) as i64 };
        let r = (|| -> windows::core::Result<()> {
            let t = SystemMediaTransportControlsTimelineProperties::new()?;
            t.SetStartTime(ts(0.0))?;
            t.SetEndTime(ts(dur))?;
            t.SetMinSeekTime(ts(0.0))?;
            t.SetMaxSeekTime(ts(dur))?;
            t.SetPosition(ts(pos))?;
            self.c.UpdateTimelineProperties(&t)
        })();
        let _ = r;
    }

    /// The title Windows shows (for the self-test).
    pub fn title(&self) -> String {
        self.c
            .DisplayUpdater()
            .and_then(|u| match u.Type()? {
                MediaPlaybackType::Music => u.MusicProperties()?.Title(),
                _ => u.VideoProperties()?.Title(),
            })
            .map(|h| h.to_string_lossy())
            .unwrap_or_default()
    }
}

impl Drop for Smtc {
    fn drop(&mut self) {
        let _ = self.c.RemoveButtonPressed(self.token);
        let _ = self.c.SetIsEnabled(false);
    }
}
