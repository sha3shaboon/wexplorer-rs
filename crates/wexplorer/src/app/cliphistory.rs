//! Windows' own clipboard history (`Windows.ApplicationModel.DataTransfer.
//! Clipboard`), for the Win+V panel. The calls block, so they run on a
//! worker thread that posts `WM_WEX_CLIPS` back with what it read.
//!
//! Windows lets only the program in the foreground read the history, so the
//! panel asks once it is shown. Windows' pins are not readable by other
//! programs; the panel keeps its own ([`wex_core::clip::Pins`]).

use std::sync::mpsc::{channel, Sender};

use windows::core::HSTRING;
use windows::ApplicationModel::DataTransfer::{
    Clipboard, ClipboardHistoryItem, ClipboardHistoryItemsResultStatus, DataPackage, DataPackageView, StandardDataFormats,
};
use windows::Storage::Streams::{DataReader, RandomAccessStreamReference};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use wex_core::clip::{Clip, ClipKind};
use wex_core::i18n::tr;

use super::log;

pub const WM_WEX_CLIPS: u32 = WM_APP + 0x61;

/// Pictures' encoded bytes, by item id.
pub type Pictures = Vec<(String, Vec<u8>)>;

/// What the worker posts (boxed in `lParam`).
pub enum Reply {
    /// The history, newest first, with each picture's encoded bytes.
    History { clips: Vec<Clip>, pictures: Pictures, state: State },
    /// The item is on the clipboard now: paste it.
    Ready { ok: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Ok,
    /// Clipboard history is off in Windows' settings.
    Off,
    /// Windows refused (the panel was not in the foreground).
    Denied,
    Failed,
}

enum Cmd {
    Load,
    /// Put this history item (by id) on the clipboard.
    Use(String),
    /// Put this text or these files on the clipboard (a pin of ours).
    UseText(String),
    UsePicture(String),
    Delete(String),
    Clear,
    TurnOn,
}

pub struct ClipHistory {
    tx: Sender<Cmd>,
}

/// Pictures are read up to this size; bigger ones show only their size.
const MAX_PICTURE: u64 = 32 << 20;
/// At most this many history items (Windows keeps 25).
const MAX_ITEMS: usize = 25;

impl ClipHistory {
    pub fn start(notify: HWND) -> ClipHistory {
        let (tx, rx) = channel::<Cmd>();
        let to = notify.0 as isize;
        let post = move |r: Reply| unsafe {
            let p = Box::into_raw(Box::new(r));
            if PostMessageW(Some(HWND(to as *mut _)), WM_WEX_CLIPS, WPARAM(0), LPARAM(p as isize)).is_err() {
                drop(Box::from_raw(p));
            }
        };
        std::thread::Builder::new()
            .name("clipboard history".into())
            .spawn(move || {
                unsafe {
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                }
                while let Ok(cmd) = rx.recv() {
                    match cmd {
                        Cmd::Load => {
                            let (clips, pictures, state) = load();
                            post(Reply::History { clips, pictures, state });
                        }
                        Cmd::Use(id) => post(Reply::Ready { ok: use_item(&id).unwrap_or(false) }),
                        Cmd::UseText(t) => post(Reply::Ready { ok: set_text(&t).is_ok() }),
                        Cmd::UsePicture(path) => post(Reply::Ready { ok: set_picture(&path).is_ok() }),
                        Cmd::Delete(id) => {
                            if let Some(item) = find(&id) {
                                let _ = Clipboard::DeleteItemFromHistory(&item);
                            }
                            let (clips, pictures, state) = load();
                            post(Reply::History { clips, pictures, state });
                        }
                        Cmd::Clear => {
                            let _ = Clipboard::ClearHistory();
                            let (clips, pictures, state) = load();
                            post(Reply::History { clips, pictures, state });
                        }
                        Cmd::TurnOn => {
                            turn_on();
                            let (clips, pictures, state) = load();
                            post(Reply::History { clips, pictures, state });
                        }
                    }
                }
            })
            .expect("clipboard history thread");
        ClipHistory { tx }
    }

    pub fn load(&self) {
        let _ = self.tx.send(Cmd::Load);
    }

    pub fn use_item(&self, id: &str) {
        let _ = self.tx.send(Cmd::Use(id.to_owned()));
    }

    pub fn use_text(&self, t: &str) {
        let _ = self.tx.send(Cmd::UseText(t.to_owned()));
    }

    pub fn use_picture(&self, path: &str) {
        let _ = self.tx.send(Cmd::UsePicture(path.to_owned()));
    }

    pub fn delete(&self, id: &str) {
        let _ = self.tx.send(Cmd::Delete(id.to_owned()));
    }

    pub fn clear(&self) {
        let _ = self.tx.send(Cmd::Clear);
    }

    pub fn turn_on(&self) {
        let _ = self.tx.send(Cmd::TurnOn);
    }
}

fn items() -> windows::core::Result<(ClipboardHistoryItemsResultStatus, Vec<ClipboardHistoryItem>)> {
    let res = Clipboard::GetHistoryItemsAsync()?.join()?;
    let status = res.Status()?;
    if status != ClipboardHistoryItemsResultStatus::Success {
        return Ok((status, Vec::new()));
    }
    Ok((status, res.Items()?.into_iter().take(MAX_ITEMS).collect()))
}

fn find(id: &str) -> Option<ClipboardHistoryItem> {
    let (_, items) = items().ok()?;
    items.into_iter().find(|i| i.Id().map(|x| x.to_string_lossy() == id).unwrap_or(false))
}

fn load() -> (Vec<Clip>, Pictures, State) {
    let (status, items) = match items() {
        Ok(x) => x,
        Err(e) => {
            log::warn(&format!("clipboard history: {e}"));
            return (Vec::new(), Vec::new(), State::Failed);
        }
    };
    let state = match status {
        ClipboardHistoryItemsResultStatus::Success => State::Ok,
        ClipboardHistoryItemsResultStatus::ClipboardHistoryDisabled => State::Off,
        _ => State::Denied,
    };
    let mut clips = Vec::new();
    let mut pictures = Vec::new();
    for item in items {
        let Ok(id) = item.Id().map(|x| x.to_string_lossy()) else { continue };
        let Ok(view) = item.Content() else { continue };
        let (kind, picture) = describe(&view);
        if let Some(bytes) = picture {
            pictures.push((id.clone(), bytes));
        }
        clips.push(Clip { id, kind, pinned: false });
    }
    (clips, pictures, state)
}

fn has(view: &DataPackageView, format: windows::core::Result<HSTRING>) -> bool {
    format.and_then(|f| view.Contains(&f)).unwrap_or(false)
}

/// What an item holds, and a picture's bytes (PNG/BMP, as Windows has it).
fn describe(view: &DataPackageView) -> (ClipKind, Option<Vec<u8>>) {
    if has(view, StandardDataFormats::StorageItems()) {
        if let Ok(list) = view.GetStorageItemsAsync().and_then(|op| op.join()) {
            let paths: Vec<String> = list.into_iter().filter_map(|i| i.Path().ok().map(|p| p.to_string_lossy())).collect();
            if !paths.is_empty() {
                return (ClipKind::Files(paths), None);
            }
        }
    }
    if has(view, StandardDataFormats::Bitmap()) {
        if let Ok(r) = view.GetBitmapAsync().and_then(|op| op.join()) {
            if let Some(bytes) = read_all(&r) {
                return (ClipKind::Image { w: 0, h: 0 }, Some(bytes));
            }
        }
        return (ClipKind::Image { w: 0, h: 0 }, None);
    }
    if has(view, StandardDataFormats::Text()) {
        if let Ok(t) = view.GetTextAsync().and_then(|op| op.join()) {
            return (ClipKind::Text(t.to_string_lossy()), None);
        }
    }
    let formats: Vec<String> = view.AvailableFormats().map(|v| v.into_iter().map(|f| f.to_string_lossy()).collect()).unwrap_or_default();
    (ClipKind::Other(formats.first().cloned().unwrap_or_else(|| tr("Unknown item").into())), None)
}

fn read_all(r: &RandomAccessStreamReference) -> Option<Vec<u8>> {
    let stream = r.OpenReadAsync().ok()?.join().ok()?;
    let size = stream.Size().ok()?;
    if size == 0 || size > MAX_PICTURE {
        return None;
    }
    let reader = DataReader::CreateDataReader(&stream).ok()?;
    let got = reader.LoadAsync(size as u32).ok()?.join().ok()?;
    let mut buf = vec![0u8; got as usize];
    reader.ReadBytes(&mut buf).ok()?;
    Some(buf)
}

fn use_item(id: &str) -> windows::core::Result<bool> {
    let Some(item) = find(id) else { return Ok(false) };
    let status = Clipboard::SetHistoryItemAsContent(&item)?;
    Ok(status == windows::ApplicationModel::DataTransfer::SetHistoryItemAsContentStatus::Success)
}

fn set_text(t: &str) -> windows::core::Result<()> {
    let p = DataPackage::new()?;
    p.SetText(&HSTRING::from(t))?;
    Clipboard::SetContent(&p)?;
    Clipboard::Flush()
}

fn set_picture(path: &str) -> windows::core::Result<()> {
    let file = windows::Storage::StorageFile::GetFileFromPathAsync(&HSTRING::from(path))?.join()?;
    let p = DataPackage::new()?;
    p.SetBitmap(&RandomAccessStreamReference::CreateFromFile(&file)?)?;
    Clipboard::SetContent(&p)?;
    Clipboard::Flush()
}

/// Settings > System > Clipboard > Clipboard history.
fn turn_on() {
    use windows::Win32::System::Registry::{RegSetKeyValueW, HKEY_CURRENT_USER, REG_DWORD};
    let one = 1u32.to_le_bytes();
    unsafe {
        let _ = RegSetKeyValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(r"Software\Microsoft\Clipboard"),
            &HSTRING::from("EnableClipboardHistory"),
            REG_DWORD.0,
            Some(one.as_ptr() as *const _),
            4,
        );
    }
}
