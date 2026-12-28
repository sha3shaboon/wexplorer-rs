//! What's playing, for the media card above quick settings and for the
//! media keys: the system media transport controls' current session
//! (`GlobalSystemMediaTransportControlsSessionManager`), which works for
//! desktop apps. A worker thread follows the session and posts
//! `WM_WEX_QUICK` when it changes.

use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};

use windows::Foundation::TypedEventHandler;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use super::log;
use super::quickhost::{CHANGED_MEDIA, WM_WEX_QUICK};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MediaSnapshot {
    /// The playing app's AppUserModelID.
    pub app: String,
    pub title: String,
    pub artist: String,
    pub playing: bool,
    pub can_prev: bool,
    pub can_next: bool,
    pub can_toggle: bool,
    /// The album art (encoded, as the app gave it), for the now playing widget.
    pub art: Option<Arc<Vec<u8>>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaCmd {
    TogglePlay,
    Next,
    Prev,
    Stop,
}

enum Cmd {
    Refresh,
    SessionChanged,
    Do(MediaCmd),
}

pub struct Media {
    tx: Sender<Cmd>,
    state: Arc<Mutex<Option<MediaSnapshot>>>,
}

fn read(s: &Session) -> Option<MediaSnapshot> {
    let props = s.TryGetMediaPropertiesAsync().and_then(|op| op.join()).ok();
    let info = s.GetPlaybackInfo().ok()?;
    let controls = info.Controls().ok();
    let flag =
        |f: fn(&windows::Media::Control::GlobalSystemMediaTransportControlsSessionPlaybackControls) -> windows::core::Result<bool>| {
            controls.as_ref().and_then(|c| f(c).ok()).unwrap_or(false)
        };
    Some(MediaSnapshot {
        app: s.SourceAppUserModelId().map(|h| h.to_string_lossy()).unwrap_or_default(),
        title: props.as_ref().and_then(|p| p.Title().ok()).map(|h| h.to_string_lossy()).unwrap_or_default(),
        artist: props.as_ref().and_then(|p| p.Artist().ok()).map(|h| h.to_string_lossy()).unwrap_or_default(),
        playing: info.PlaybackStatus().ok() == Some(Status::Playing),
        can_prev: flag(|c| c.IsPreviousEnabled()),
        can_next: flag(|c| c.IsNextEnabled()),
        can_toggle: flag(|c| c.IsPlayPauseToggleEnabled()),
        art: None,
    })
}

/// The session's album art, read whole (at most 4 MB).
fn read_art(s: &Session) -> Option<Arc<Vec<u8>>> {
    use windows::Storage::Streams::DataReader;
    let props = s.TryGetMediaPropertiesAsync().and_then(|op| op.join()).ok()?;
    let stream = props.Thumbnail().ok()?.OpenReadAsync().and_then(|op| op.join()).ok()?;
    let size = stream.Size().ok()?;
    if size == 0 || size > 4 << 20 {
        return None;
    }
    let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0).ok()?).ok()?;
    let got = reader.LoadAsync(size as u32).and_then(|op| op.join()).ok()?;
    let mut buf = vec![0u8; got as usize];
    reader.ReadBytes(&mut buf).ok()?;
    Some(Arc::new(buf))
}

impl Media {
    pub fn start(notify: HWND) -> Media {
        let (tx, rx) = channel::<Cmd>();
        let state = Arc::new(Mutex::new(None));
        let shared = state.clone();
        let target = notify.0 as isize;
        let events = tx.clone();
        log::spawn("media", move || {
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            let post = || unsafe {
                let _ = PostMessageW(Some(HWND(target as *mut _)), WM_WEX_QUICK, WPARAM(CHANGED_MEDIA), LPARAM(0));
            };
            let mgr = match Manager::RequestAsync().and_then(|op| op.join()) {
                Ok(m) => m,
                Err(e) => {
                    log::info(&format!("media sessions unavailable: {e}"));
                    return;
                }
            };
            let tx2 = events.clone();
            let _ = mgr.CurrentSessionChanged(&TypedEventHandler::new(move |_, _| {
                let _ = tx2.send(Cmd::SessionChanged);
                Ok(())
            }));
            let mut session: Option<Session> = None;
            let mut tokens: Option<(i64, i64)> = None;
            let mut cmd = Cmd::SessionChanged;
            let mut art_key: Option<(String, String, String)> = None;
            let mut art: Option<Arc<Vec<u8>>> = None;
            loop {
                match cmd {
                    Cmd::SessionChanged => {
                        if let (Some(s), Some((a, b))) = (&session, tokens.take()) {
                            let _ = s.RemoveMediaPropertiesChanged(a);
                            let _ = s.RemovePlaybackInfoChanged(b);
                        }
                        session = mgr.GetCurrentSession().ok();
                        if let Some(s) = &session {
                            let (t1, t2) = (events.clone(), events.clone());
                            let a = s.MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| {
                                let _ = t1.send(Cmd::Refresh);
                                Ok(())
                            }));
                            let b = s.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| {
                                let _ = t2.send(Cmd::Refresh);
                                Ok(())
                            }));
                            if let (Ok(a), Ok(b)) = (a, b) {
                                tokens = Some((a, b));
                            }
                        }
                    }
                    Cmd::Refresh => {}
                    Cmd::Do(c) => {
                        if let Some(s) = &session {
                            let r = match c {
                                MediaCmd::TogglePlay => s.TryTogglePlayPauseAsync(),
                                MediaCmd::Next => s.TrySkipNextAsync(),
                                MediaCmd::Prev => s.TrySkipPreviousAsync(),
                                MediaCmd::Stop => s.TryStopAsync(),
                            }
                            .and_then(|op| op.join());
                            log::info(&format!("media {c:?}: {r:?}"));
                        }
                    }
                }
                let mut snap = session.as_ref().and_then(read);
                // The art, read again only when the track changes.
                if let (Some(sn), Some(sess)) = (&mut snap, &session) {
                    let key = (sn.app.clone(), sn.title.clone(), sn.artist.clone());
                    if art_key.as_ref() != Some(&key) {
                        art = read_art(sess);
                        art_key = Some(key);
                    }
                    sn.art = art.clone();
                }
                let changed = {
                    let mut s = shared.lock().unwrap_or_else(|e| e.into_inner());
                    std::mem::replace(&mut *s, snap.clone()) != snap
                };
                if changed {
                    post();
                }
                cmd = match rx.recv() {
                    Ok(c) => c,
                    Err(_) => break,
                };
            }
        });
        Media { tx, state }
    }

    pub fn snapshot(&self) -> Option<MediaSnapshot> {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn send(&self, c: MediaCmd) {
        let _ = self.tx.send(Cmd::Do(c));
    }

    pub fn refresh(&self) {
        let _ = self.tx.send(Cmd::Refresh);
    }
}
