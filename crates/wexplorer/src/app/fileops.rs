//! File operations from the desktop (rename, delete, paste, new folder),
//! done by the shell's own engine (`IFileOperation`) on a worker thread so
//! progress and conflict dialogs never block the shell. Copy and cut put a
//! shell data object on the clipboard, exactly as File Explorer does.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;
use wex_core::i18n::tr;

use windows::core::{implement, Ref, Result, HRESULT, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL};
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::{
    OleGetClipboard, OleInitialize, OleSetClipboard, OleUninitialize, ReleaseStgMedium, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_MOVE,
};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use wex_win::util::wide;

use super::shellitem::{data_object, display_name, item_array, item_from_parsing_name};

pub const WM_WEX_FILEOP: u32 = WM_APP + 15;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileOp {
    Rename {
        key: String,
        name: String,
    },
    /// To the Recycle Bin, or gone for good with `permanent`.
    Delete {
        keys: Vec<String>,
        permanent: bool,
    },
    /// What is on the clipboard, into the folder `dest`: names already
    /// there are handled as `resolve` says, and `skip` is left out.
    Paste {
        dest: String,
        resolve: wex_core::files::conflict::Resolve,
        skip: Vec<String>,
    },
    NewFolder {
        dest: String,
        name: String,
    },
    /// An empty file.
    NewFile {
        dest: String,
        name: String,
    },
    /// Items of an archive (by their paths in it; none: all of it) into
    /// the folder `dest`.
    Extract {
        archive: String,
        items: Vec<String>,
        dest: String,
        then: Then,
    },
    /// Files and folders moved into the folder `dest` (names already
    /// there are kept apart with a number).
    Move {
        keys: Vec<String>,
        dest: String,
    },
    /// Files and folders into a new archive `out`.
    Compress {
        keys: Vec<String>,
        out: String,
        format: wex_archive::NewFormat,
    },
}

/// What Files does with what an extract made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Then {
    /// Select it in the folder it went to (Extract all opens that folder).
    Show,
    /// Open it (a file opened from inside an archive).
    Open,
    /// Put it on the clipboard (copied from inside an archive).
    Clipboard,
}

impl FileOp {
    pub fn name(&self) -> &'static str {
        match self {
            FileOp::Rename { .. } => "rename",
            FileOp::Delete { .. } => "delete",
            FileOp::Paste { .. } => "paste",
            FileOp::NewFolder { .. } => "new folder",
            FileOp::NewFile { .. } => "new file",
            FileOp::Extract { .. } => "extract",
            FileOp::Compress { .. } => "compress",
            FileOp::Move { .. } => "move",
        }
    }

    /// What the status bar says while it runs.
    pub fn progress_label(&self) -> &'static str {
        match self {
            FileOp::Rename { .. } => tr("Renaming…"),
            FileOp::Delete { permanent: true, .. } => tr("Deleting…"),
            FileOp::Delete { .. } => tr("Moving to the Recycle Bin…"),
            FileOp::Paste { .. } => tr("Pasting…"),
            FileOp::NewFolder { .. } => tr("Creating a folder…"),
            FileOp::NewFile { .. } => tr("Creating a file…"),
            FileOp::Extract { .. } => tr("Extracting…"),
            FileOp::Compress { .. } => tr("Compressing…"),
            FileOp::Move { .. } => tr("Moving…"),
        }
    }
}

#[derive(Debug)]
pub struct FileOpDone {
    pub op: FileOp,
    pub ok: bool,
    pub error: Option<String>,
    /// Parsing names of items the operation created (renamed, pasted, new).
    pub created: Vec<String>,
    pub ms: f64,
}

/// Progress of a running operation: wParam is how far it is in thousandths.
pub const WM_WEX_FILEOP_PROGRESS: u32 = WM_APP + 20;

/// Which dialogs an operation shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ui {
    /// Windows' own progress, conflict and error dialogs.
    Normal,
    /// No progress dialog: `notify` gets `WM_WEX_FILEOP_PROGRESS` and shows
    /// it. Conflicts and errors still ask.
    OwnProgress,
    /// Nothing at all (self-test).
    Quiet,
}

/// Start `op` on a worker thread; `notify` gets `WM_WEX_FILEOP` when done.
/// Dialogs (conflicts, confirmations, progress) are owned by `owner`.
/// The returned flag cancels it (between items, or at the next progress update).
pub fn spawn(op: FileOp, notify: HWND, owner: HWND, ui: Ui) -> Arc<AtomicBool> {
    let (notify, owner) = (notify.0 as isize, owner.0 as isize);
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = cancel.clone();
    super::log::spawn("fileops", move || {
        let t0 = Instant::now();
        unsafe {
            let _ = OleInitialize(None);
        }
        let created = RefCell::new(Vec::new());
        let result = if matches!(op, FileOp::Extract { .. } | FileOp::Compress { .. }) {
            archive_op(&op, if ui == Ui::OwnProgress { notify } else { 0 }, &created, &flag)
        } else {
            unsafe { perform(&op, HWND(owner as *mut _), ui, notify, &created, flag) }
        };
        unsafe { OleUninitialize() };
        let done = FileOpDone {
            op,
            ok: result.is_ok(),
            error: result.err().map(|e| e.message().to_string()),
            created: created.into_inner(),
            ms: t0.elapsed().as_secs_f64() * 1000.0,
        };
        let raw = Box::into_raw(Box::new(done));
        unsafe {
            if PostMessageW(Some(HWND(notify as *mut _)), WM_WEX_FILEOP, WPARAM(0), LPARAM(raw as isize)).is_err() {
                drop(Box::from_raw(raw));
            }
        }
    });
    cancel
}

/// Collects the items an operation created.
#[implement(IFileOperationProgressSink)]
struct Sink {
    created: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    /// Where progress goes (0: nowhere), and when it last went there.
    notify: isize,
    last: std::sync::Mutex<Option<Instant>>,
    cancel: Arc<AtomicBool>,
}

impl Sink {
    /// An error that stops the operation once it was cancelled.
    fn go_on(&self) -> Result<()> {
        if self.cancel.load(Ordering::Relaxed) {
            Err(windows::Win32::Foundation::E_ABORT.into())
        } else {
            Ok(())
        }
    }

    fn note(&self, item: Ref<IShellItem>) {
        if let Some(item) = item.as_ref() {
            let key = display_name(item, SIGDN_DESKTOPABSOLUTEPARSING);
            if !key.is_empty() {
                self.created.lock().unwrap().push(key);
            }
        }
    }
}

#[allow(non_snake_case)]
impl IFileOperationProgressSink_Impl for Sink_Impl {
    fn StartOperations(&self) -> Result<()> {
        Ok(())
    }
    fn FinishOperations(&self, _hr: HRESULT) -> Result<()> {
        Ok(())
    }
    fn PreRenameItem(&self, _f: u32, _i: Ref<IShellItem>, _n: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostRenameItem(&self, _f: u32, _i: Ref<IShellItem>, _n: &PCWSTR, hr: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        if hr.is_ok() {
            self.note(new);
        }
        Ok(())
    }
    fn PreMoveItem(&self, _f: u32, _i: Ref<IShellItem>, _d: Ref<IShellItem>, _n: &PCWSTR) -> Result<()> {
        self.go_on()
    }
    fn PostMoveItem(
        &self,
        _f: u32,
        _i: Ref<IShellItem>,
        _d: Ref<IShellItem>,
        _n: &PCWSTR,
        hr: HRESULT,
        new: Ref<IShellItem>,
    ) -> Result<()> {
        if hr.is_ok() {
            self.note(new);
        }
        Ok(())
    }
    fn PreCopyItem(&self, _f: u32, _i: Ref<IShellItem>, _d: Ref<IShellItem>, _n: &PCWSTR) -> Result<()> {
        self.go_on()
    }
    fn PostCopyItem(
        &self,
        _f: u32,
        _i: Ref<IShellItem>,
        _d: Ref<IShellItem>,
        _n: &PCWSTR,
        hr: HRESULT,
        new: Ref<IShellItem>,
    ) -> Result<()> {
        if hr.is_ok() {
            self.note(new);
        }
        Ok(())
    }
    fn PreDeleteItem(&self, _f: u32, _i: Ref<IShellItem>) -> Result<()> {
        self.go_on()
    }
    fn PostDeleteItem(&self, _f: u32, _i: Ref<IShellItem>, _hr: HRESULT, _new: Ref<IShellItem>) -> Result<()> {
        Ok(())
    }
    fn PreNewItem(&self, _f: u32, _d: Ref<IShellItem>, _n: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostNewItem(
        &self,
        _f: u32,
        _d: Ref<IShellItem>,
        _n: &PCWSTR,
        _t: &PCWSTR,
        _a: u32,
        hr: HRESULT,
        new: Ref<IShellItem>,
    ) -> Result<()> {
        if hr.is_ok() {
            self.note(new);
        }
        Ok(())
    }
    fn UpdateProgress(&self, total: u32, done: u32) -> Result<()> {
        self.go_on()?;
        if self.notify == 0 || total == 0 {
            return Ok(());
        }
        let mut last = self.last.lock().unwrap();
        if last.is_some_and(|t| t.elapsed().as_millis() < 100) && done < total {
            return Ok(());
        }
        *last = Some(Instant::now());
        let permille = (done as u64 * 1000 / total as u64).min(1000) as usize;
        unsafe {
            let _ = PostMessageW(Some(HWND(self.notify as *mut _)), WM_WEX_FILEOP_PROGRESS, WPARAM(permille), LPARAM(0));
        }
        Ok(())
    }
    fn ResetTimer(&self) -> Result<()> {
        Ok(())
    }
    fn PauseTimer(&self) -> Result<()> {
        Ok(())
    }
    fn ResumeTimer(&self) -> Result<()> {
        Ok(())
    }
}

/// Extract and Compress, by wex-archive (the shell's engine knows zip
/// only, and not well); progress and cancel work as for the others.
fn archive_op(op: &FileOp, notify: isize, created: &RefCell<Vec<String>>, cancel: &AtomicBool) -> Result<()> {
    let mut last: Option<Instant> = None;
    let mut progress = |done: u64, total: u64| -> bool {
        if cancel.load(Ordering::Relaxed) {
            return false;
        }
        if notify != 0 && total != 0 && last.is_none_or(|t| t.elapsed().as_millis() >= 100) {
            last = Some(Instant::now());
            let permille = (done.saturating_mul(1000) / total).min(1000) as usize;
            unsafe {
                let _ = PostMessageW(Some(HWND(notify as *mut _)), WM_WEX_FILEOP_PROGRESS, WPARAM(permille), LPARAM(0));
            }
        }
        true
    };
    let offset = super::archives::utc_offset_min();
    let result = match op {
        FileOp::Extract { archive, items, dest, .. } => {
            wex_archive::extract(std::path::Path::new(archive), items, std::path::Path::new(dest), offset, &mut progress).map(|tops| {
                created.borrow_mut().extend(tops.iter().map(|p| p.to_string_lossy().into_owned()));
            })
        }
        FileOp::Compress { keys, out, format } => {
            let sources: Vec<std::path::PathBuf> = keys.iter().map(std::path::PathBuf::from).collect();
            wex_archive::create(std::path::Path::new(out), *format, &sources, offset, &mut progress)
                .map(|()| created.borrow_mut().push(out.clone()))
        }
        _ => Ok(()),
    };
    result.map_err(|e| {
        if e.kind() == std::io::ErrorKind::Interrupted {
            windows::core::Error::new(windows::Win32::Foundation::E_ABORT, "cancelled")
        } else {
            windows::core::Error::new(windows::Win32::Foundation::E_FAIL, e.to_string())
        }
    })
}

unsafe fn perform(op: &FileOp, owner: HWND, ui: Ui, notify: isize, created: &RefCell<Vec<String>>, cancel: Arc<AtomicBool>) -> Result<()> {
    unsafe {
        let fo: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
        let _ = fo.SetOwnerWindow(owner);
        let quiet_flags = match ui {
            Ui::Quiet => FOF_SILENT.0 | FOF_NOCONFIRMATION.0 | FOF_NOERRORUI.0,
            Ui::OwnProgress => FOF_SILENT.0,
            Ui::Normal => 0,
        };
        let mut flags = FOF_ALLOWUNDO.0 | FOF_NOCONFIRMMKDIR.0 | FOFX_ADDUNDORECORD.0 | quiet_flags;
        let mut move_paste = false;
        match op {
            FileOp::Rename { key, name } => {
                let item = item_from_parsing_name(key)?;
                let w = wide(name);
                fo.RenameItem(&item, PCWSTR(w.as_ptr()), None)?;
            }
            FileOp::Delete { keys, permanent } => {
                if *permanent {
                    flags &= !(FOF_ALLOWUNDO.0 | FOFX_ADDUNDORECORD.0);
                } else {
                    // Windows 11 does not ask before recycling.
                    flags |= FOFX_RECYCLEONDELETE.0 | FOF_NOCONFIRMATION.0;
                }
                fo.DeleteItems(&item_array(keys)?)?;
            }
            FileOp::Paste { dest, resolve, skip } => {
                use wex_core::files::conflict::Resolve;
                let data = OleGetClipboard()?;
                let items: IShellItemArray = if skip.is_empty() {
                    SHCreateShellItemArrayFromDataObject(&data)?
                } else {
                    let keys: Vec<String> =
                        clipboard_keys().0.into_iter().filter(|k| !skip.iter().any(|s| s.eq_ignore_ascii_case(k))).collect();
                    if keys.is_empty() {
                        return Ok(());
                    }
                    item_array(&keys)?
                };
                let dest = item_from_parsing_name(dest)?;
                if *resolve == Resolve::Replace {
                    // Over what is there, without asking again.
                    flags |= FOF_NOCONFIRMATION.0;
                } else {
                    // Keep both; also, pasting into the folder the items came
                    // from makes "name - Copy".
                    flags |= FOF_RENAMEONCOLLISION.0;
                }
                move_paste = preferred_effect(&data).is_some_and(|e| e.0 & DROPEFFECT_MOVE.0 != 0);
                if move_paste {
                    fo.MoveItems(&items, &dest)?;
                } else {
                    fo.CopyItems(&items, &dest)?;
                }
            }
            FileOp::NewFolder { dest, name } => {
                let dest = item_from_parsing_name(dest)?;
                let w = wide(name);
                fo.NewItem(&dest, FILE_ATTRIBUTE_DIRECTORY.0, PCWSTR(w.as_ptr()), PCWSTR::null(), None)?;
            }
            FileOp::NewFile { dest, name } => {
                let dest = item_from_parsing_name(dest)?;
                let w = wide(name);
                fo.NewItem(&dest, FILE_ATTRIBUTE_NORMAL.0, PCWSTR(w.as_ptr()), PCWSTR::null(), None)?;
            }
            FileOp::Move { keys, dest } => {
                flags |= FOF_RENAMEONCOLLISION.0;
                fo.MoveItems(&item_array(keys)?, &item_from_parsing_name(dest)?)?;
            }
            FileOp::Extract { .. } | FileOp::Compress { .. } => return Ok(()),
        }
        fo.SetOperationFlags(FILEOPERATION_FLAGS(flags))?;
        let list = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink: IFileOperationProgressSink = Sink {
            created: list.clone(),
            notify: if ui == Ui::OwnProgress { notify } else { 0 },
            last: std::sync::Mutex::new(None),
            cancel,
        }
        .into();
        let cookie = fo.Advise(&sink).ok();
        let result = fo.PerformOperations();
        if let Some(c) = cookie {
            let _ = fo.Unadvise(c);
        }
        created.borrow_mut().extend(list.lock().unwrap().drain(..));
        result?;
        if fo.GetAnyOperationsAborted().map(|b| b.as_bool()).unwrap_or(false) {
            return Err(windows::core::Error::new(windows::Win32::Foundation::E_ABORT, "cancelled"));
        }
        // Cut and pasted: the clipboard no longer points at anything.
        if move_paste && OpenClipboard(None).is_ok() {
            let _ = EmptyClipboard();
            let _ = CloseClipboard();
        }
        Ok(())
    }
}

fn drop_effect_format() -> u16 {
    let name = wide("Preferred DropEffect");
    unsafe { RegisterClipboardFormatW(PCWSTR(name.as_ptr())) as u16 }
}

fn formatetc(cf: u16) -> FORMATETC {
    FORMATETC { cfFormat: cf, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 }
}

/// Copy or move, as the program that filled the clipboard asked.
fn preferred_effect(data: &IDataObject) -> Option<DROPEFFECT> {
    unsafe {
        let mut medium = data.GetData(&formatetc(drop_effect_format())).ok()?;
        let h = medium.u.hGlobal;
        let p = GlobalLock(h) as *const u32;
        let v = if p.is_null() { None } else { Some(DROPEFFECT(*p)) };
        let _ = GlobalUnlock(h);
        ReleaseStgMedium(&mut medium);
        v
    }
}

/// Put the items on the clipboard to be copied, or moved with `cut`.
pub fn set_clipboard(keys: &[String], cut: bool) -> Result<()> {
    let data = data_object(keys)?;
    unsafe {
        let effect = if cut { DROPEFFECT_MOVE } else { DROPEFFECT_COPY };
        let h = GlobalAlloc(GMEM_MOVEABLE, 4)?;
        let p = GlobalLock(h) as *mut u32;
        if !p.is_null() {
            *p = effect.0;
        }
        let _ = GlobalUnlock(h);
        let medium =
            STGMEDIUM { tymed: TYMED_HGLOBAL.0 as u32, u: STGMEDIUM_0 { hGlobal: h }, pUnkForRelease: std::mem::ManuallyDrop::new(None) };
        data.SetData(&formatetc(drop_effect_format()), &medium, true)?;
        OleSetClipboard(&data)?;
    }
    Ok(())
}

/// Whether there is something to paste (files from anywhere).
pub fn can_paste() -> bool {
    unsafe {
        let Ok(data) = OleGetClipboard() else { return false };
        let hdrop = formatetc(windows::Win32::System::Ole::CF_HDROP.0);
        data.QueryGetData(&hdrop).is_ok() || {
            let name = wide("Shell IDList Array");
            let cf = RegisterClipboardFormatW(PCWSTR(name.as_ptr())) as u16;
            data.QueryGetData(&formatetc(cf)).is_ok()
        }
    }
}

/// Keys on the clipboard to be moved (drawn faded on the desktop).
pub fn cut_keys() -> Vec<String> {
    match clipboard_keys() {
        (keys, true) => keys,
        _ => Vec::new(),
    }
}

/// The items on the clipboard, and whether they were cut.
pub fn clipboard_keys() -> (Vec<String>, bool) {
    unsafe {
        let Ok(data) = OleGetClipboard() else { return (Vec::new(), false) };
        let cut = preferred_effect(&data).is_some_and(|e| e.0 & DROPEFFECT_MOVE.0 != 0);
        let Ok(items) = SHCreateShellItemArrayFromDataObject::<_, IShellItemArray>(&data) else { return (Vec::new(), cut) };
        let n = items.GetCount().unwrap_or(0);
        let keys = (0..n).filter_map(|i| items.GetItemAt(i).ok()).map(|it| display_name(&it, SIGDN_DESKTOPABSOLUTEPARSING)).collect();
        (keys, cut)
    }
}
