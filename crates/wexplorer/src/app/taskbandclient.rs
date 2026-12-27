//! A stand-in app for the taskbar-list self-test (`--test-client taskband DIR`):
//! a window that waits for `TaskbarButtonCreated` and then calls Windows'
//! own `ITaskbarList3`, step by step, as the self-test asks (`WM_APP + 10 + n`
//! posted to it). It logs each call's result, and each thumbnail button
//! click, to `DIR\taskband-client.txt`. It also writes a jump list with
//! `ICustomDestinationList` (a "Pinned notes" category and a task that
//! runs `--test-client taskband-task DIR`, which leaves
//! `DIR\taskband-task.txt`), under its own AppUserModelID.

use std::cell::RefCell;
use std::io::Write;
use std::path::{Path, PathBuf};

use windows::core::{w, Interface, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Storage::EnhancedStorage::PKEY_Title;
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PROPVARIANT};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Variant::VT_LPWSTR;
use windows::Win32::UI::Shell::Common::{IObjectArray, IObjectCollection};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{
    DestinationList, EnumerableObjectCollection, ICustomDestinationList, IShellLinkW, SHStrDupW, SetCurrentProcessExplicitAppUserModelID,
    ShellLink,
};
use windows::Win32::UI::Shell::{
    ITaskbarList3, TaskbarList, TBPFLAG, TBPF_ERROR, TBPF_INDETERMINATE, TBPF_NOPROGRESS, TBPF_NORMAL, TBPF_PAUSED, THBF_ENABLED,
    THBN_CLICKED, THB_FLAGS, THB_ICON, THB_TOOLTIP, THUMBBUTTON,
};
use windows::Win32::UI::WindowsAndMessaging::*;

/// The stand-in's window class, for the self-test to find it.
pub const CLASS: &str = "WexTestTaskband";
pub const TITLE: &str = "Taskbar list test";
/// Steps the self-test asks for.
pub const STEP: u32 = WM_APP + 10;
/// Its AppUserModelID, which its jump list is filed under.
pub const APP_ID: &str = "Wexplorer.Test.Taskband";
pub const TASK_TITLE: &str = "Write a mark";
pub const NOTE_TITLE: &str = "Note one";
pub const CATEGORY: &str = "Pinned notes";

/// A shell link to this program with `args`, titled `title`.
fn link_to_self(args: &str, title: &str) -> windows::core::Result<IShellLinkW> {
    use windows::core::HSTRING;
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        let exe = std::env::current_exe().unwrap_or_default();
        link.SetPath(&HSTRING::from(exe.as_os_str()))?;
        link.SetArguments(&HSTRING::from(args))?;
        let store: IPropertyStore = link.cast()?;
        let mut pv = PROPVARIANT::default();
        (*pv.Anonymous.Anonymous).vt = VT_LPWSTR;
        (*pv.Anonymous.Anonymous).Anonymous.pwszVal = SHStrDupW(&HSTRING::from(title))?;
        let r = store.SetValue(&PKEY_Title, &pv).and_then(|_| store.Commit());
        let _ = PropVariantClear(&mut pv);
        r?;
        Ok(link)
    }
}

/// Give the window the app's id too, as apps with several windows or a
/// shared executable do: the shell groups by it.
fn set_window_app_id(hwnd: HWND) -> windows::core::Result<()> {
    use windows::core::HSTRING;
    use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
    use windows::Win32::UI::Shell::PropertiesSystem::SHGetPropertyStoreForWindow;
    unsafe {
        let store: IPropertyStore = SHGetPropertyStoreForWindow(hwnd)?;
        let mut pv = PROPVARIANT::default();
        (*pv.Anonymous.Anonymous).vt = VT_LPWSTR;
        (*pv.Anonymous.Anonymous).Anonymous.pwszVal = SHStrDupW(&HSTRING::from(APP_ID))?;
        let r = store.SetValue(&PKEY_AppUserModel_ID, &pv).and_then(|_| store.Commit());
        let _ = PropVariantClear(&mut pv);
        r
    }
}

/// Write the jump list: a category with one note, and one task.
fn write_jump_list(dir: &Path) -> windows::core::Result<()> {
    use windows::core::HSTRING;
    unsafe {
        let list: ICustomDestinationList = CoCreateInstance(&DestinationList, None, CLSCTX_INPROC_SERVER)?;
        list.SetAppID(&HSTRING::from(APP_ID))?;
        let mut slots = 0u32;
        let _removed: IObjectArray = list.BeginList(&mut slots)?;
        let task_args = format!("--test-client taskband-task \"{}\"", dir.display());
        let notes: IObjectCollection = CoCreateInstance(&EnumerableObjectCollection, None, CLSCTX_INPROC_SERVER)?;
        notes.AddObject(&link_to_self("--test-client taskband-note", NOTE_TITLE)?)?;
        list.AppendCategory(&HSTRING::from(CATEGORY), &notes.cast::<IObjectArray>()?)?;
        let tasks: IObjectCollection = CoCreateInstance(&EnumerableObjectCollection, None, CLSCTX_INPROC_SERVER)?;
        tasks.AddObject(&link_to_self(&task_args, TASK_TITLE)?)?;
        list.AddUserTasks(&tasks.cast::<IObjectArray>()?)?;
        list.CommitList()
    }
}

/// `--test-client taskband-task DIR`: what the jump list's task runs.
pub fn run_task(dir: &Path) -> u32 {
    match std::fs::write(dir.join("taskband-task.txt"), "ran") {
        Ok(()) => 0,
        Err(_) => 1,
    }
}

struct Client {
    log: PathBuf,
    created: u32,
    list: Option<ITaskbarList3>,
}

thread_local! {
    static CLIENT: RefCell<Option<Client>> = const { RefCell::new(None) };
}

fn log_line(line: &str) {
    CLIENT.with(|c| {
        if let Some(c) = c.borrow().as_ref() {
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&c.log) {
                let _ = writeln!(f, "{line}");
            }
        }
    });
}

fn tip(s: &str) -> [u16; 260] {
    let mut t = [0u16; 260];
    for (i, u) in s.encode_utf16().take(259).enumerate() {
        t[i] = u;
    }
    t
}

fn button(id: u32, icon: PCWSTR, text: &str) -> THUMBBUTTON {
    THUMBBUTTON {
        dwMask: THB_ICON | THB_TOOLTIP | THB_FLAGS,
        iId: id,
        hIcon: unsafe { LoadIconW(None, icon) }.unwrap_or_default(),
        szTip: tip(text),
        dwFlags: THBF_ENABLED,
        ..Default::default()
    }
}

fn result(what: &str, r: windows::core::Result<()>) {
    match r {
        Ok(()) => log_line(&format!("{what} ok")),
        Err(e) => log_line(&format!("{what} failed {:#x}", e.code().0)),
    }
}

/// One step of the test, on the app's own window.
fn step(hwnd: HWND, n: u32) {
    let list = CLIENT.with(|c| c.borrow().as_ref().and_then(|c| c.list.clone()));
    let Some(list) = list else {
        log_line("no ITaskbarList3");
        return;
    };
    let state = |f: TBPFLAG, what: &str| result(what, unsafe { list.SetProgressState(hwnd, f) });
    unsafe {
        match n {
            0 => {
                state(TBPF_NORMAL, "state normal");
                result("value 25/100", list.SetProgressValue(hwnd, 25, 100));
                let info = LoadIconW(None, IDI_INFORMATION).unwrap_or_default();
                result("overlay", list.SetOverlayIcon(hwnd, info, w!("3 unread")));
                let buttons = [button(1, IDI_APPLICATION, "Previous"), button(2, IDI_WARNING, "Play")];
                result("buttons", list.ThumbBarAddButtons(hwnd, &buttons));
                result("tooltip", list.SetThumbnailTooltip(hwnd, w!("Taskbar list test: playing")));
            }
            1 => {
                state(TBPF_PAUSED, "state paused");
                result("value 1/2", list.SetProgressValue(hwnd, 1, 2));
            }
            2 => state(TBPF_ERROR, "state error"),
            3 => state(TBPF_INDETERMINATE, "state indeterminate"),
            4 => {
                state(TBPF_NOPROGRESS, "state none");
                result("overlay off", list.SetOverlayIcon(hwnd, HICON::default(), PCWSTR::null()));
                let mut b = button(2, IDI_ERROR, "Pause");
                b.dwMask = THB_TOOLTIP | THB_ICON;
                result("update button", list.ThumbBarUpdateButtons(hwnd, &[b]));
            }
            5 => result("fullscreen on", list.MarkFullscreenWindow(hwnd, true)),
            6 => result("fullscreen off", list.MarkFullscreenWindow(hwnd, false)),
            _ => {}
        }
    }
}

unsafe extern "system" fn proc_(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let created = CLIENT.with(|c| c.borrow().as_ref().map_or(0, |c| c.created));
    if msg != 0 && msg == created {
        log_line("button created");
        let list: windows::core::Result<ITaskbarList3> = unsafe { CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER) };
        match list.and_then(|l| unsafe { l.HrInit() }.map(|_| l)) {
            Ok(l) => CLIENT.with(|c| {
                if let Some(c) = c.borrow_mut().as_mut() {
                    c.list = Some(l);
                }
            }),
            Err(e) => log_line(&format!("ITaskbarList3 failed {:#x}", e.code().0)),
        }
        return LRESULT(0);
    }
    match msg {
        m if (STEP..STEP + 16).contains(&m) => {
            step(hwnd, m - STEP);
            LRESULT(0)
        }
        WM_COMMAND if (wp.0 >> 16) as u32 == THBN_CLICKED => {
            log_line(&format!("clicked {}", wp.0 & 0xFFFF));
            LRESULT(0)
        }
        WM_CLOSE => {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

pub fn run(dir: &Path) -> u32 {
    let log = dir.join("taskband-client.txt");
    let _ = std::fs::remove_file(&log);
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let created = unsafe { RegisterWindowMessageW(w!("TaskbarButtonCreated")) };
    CLIENT.with(|c| *c.borrow_mut() = Some(Client { log, created, list: None }));
    let _ = std::fs::remove_file(dir.join("taskband-task.txt"));
    // Its own id, as apps with jump lists have, then the list.
    result("app id", unsafe { SetCurrentProcessExplicitAppUserModelID(&windows::core::HSTRING::from(APP_ID)) });
    result("jump list", write_jump_list(dir));
    let class = wex_win::util::wide(CLASS);
    let title = wex_win::util::wide(TITLE);
    unsafe {
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let wc = WNDCLASSW {
            lpfnWndProc: Some(proc_),
            hInstance: hinst.into(),
            lpszClassName: PCWSTR(class.as_ptr()),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hIcon: LoadIconW(None, IDI_APPLICATION).unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassW(&wc);
        let Ok(hwnd) = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(class.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_OVERLAPPEDWINDOW,
            160,
            160,
            480,
            320,
            None,
            None,
            Some(hinst.into()),
            None,
        ) else {
            return 1;
        };
        log_line(&format!("hwnd {:#x}", hwnd.0 as usize));
        result("window app id", set_window_app_id(hwnd));
        // Seen without stealing the focus from the self-test.
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
    0
}
