//! Windows' Open and Save dialogs. Each runs its own modal loop, so call
//! these on a thread of their own (not a window procedure's: our windows'
//! messages would be handled inside it) and post the answer back.

use std::path::PathBuf;

use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FileOpenDialog, FileSaveDialog, IFileDialog, IFileOpenDialog, IFileSaveDialog, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM,
    FOS_OVERWRITEPROMPT, FOS_PATHMUSTEXIST, FOS_PICKFOLDERS, SIGDN_FILESYSPATH,
};

/// A filter: its name and patterns ("Themes", "*.wextheme").
pub type Filter<'a> = (&'a str, &'a str);

fn prepare(d: &IFileDialog, title: &str, filters: &[Filter]) -> windows::core::Result<()> {
    let names: Vec<HSTRING> = filters.iter().map(|f| HSTRING::from(f.0)).collect();
    let specs: Vec<HSTRING> = filters.iter().map(|f| HSTRING::from(f.1)).collect();
    let spec: Vec<COMDLG_FILTERSPEC> =
        names.iter().zip(&specs).map(|(n, s)| COMDLG_FILTERSPEC { pszName: PCWSTR(n.as_ptr()), pszSpec: PCWSTR(s.as_ptr()) }).collect();
    unsafe {
        d.SetTitle(&HSTRING::from(title))?;
        if !spec.is_empty() {
            d.SetFileTypes(&spec)?;
        }
    }
    Ok(())
}

fn result(d: &IFileDialog) -> Option<PathBuf> {
    unsafe {
        let item = d.GetResult().ok()?;
        let p = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s.map(PathBuf::from)
    }
}

/// Ask for a file to open; None when cancelled.
pub fn open_file(owner: HWND, title: &str, filters: &[Filter]) -> Option<PathBuf> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let fd: IFileDialog = windows::core::Interface::cast(&d).ok()?;
        prepare(&fd, title, filters).ok()?;
        let opts = fd.GetOptions().ok()?;
        fd.SetOptions(opts | FOS_FILEMUSTEXIST | FOS_PATHMUSTEXIST | FOS_FORCEFILESYSTEM).ok()?;
        fd.Show(Some(owner)).ok()?;
        result(&fd)
    }
}

/// Ask for a folder; None when cancelled.
pub fn pick_folder(owner: HWND, title: &str) -> Option<PathBuf> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let fd: IFileDialog = windows::core::Interface::cast(&d).ok()?;
        prepare(&fd, title, &[]).ok()?;
        let opts = fd.GetOptions().ok()?;
        fd.SetOptions(opts | FOS_PICKFOLDERS | FOS_PATHMUSTEXIST | FOS_FORCEFILESYSTEM).ok()?;
        fd.Show(Some(owner)).ok()?;
        result(&fd)
    }
}

/// Ask where to save `name` (with `ext`, no dot); None when cancelled.
pub fn save_file(owner: HWND, title: &str, name: &str, ext: &str, filters: &[Filter]) -> Option<PathBuf> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let d: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let fd: IFileDialog = windows::core::Interface::cast(&d).ok()?;
        prepare(&fd, title, filters).ok()?;
        fd.SetFileName(&HSTRING::from(name)).ok()?;
        fd.SetDefaultExtension(&HSTRING::from(ext)).ok()?;
        let opts = fd.GetOptions().ok()?;
        fd.SetOptions(opts | FOS_OVERWRITEPROMPT | FOS_PATHMUSTEXIST | FOS_FORCEFILESYSTEM).ok()?;
        fd.Show(Some(owner)).ok()?;
        result(&fd)
    }
}
