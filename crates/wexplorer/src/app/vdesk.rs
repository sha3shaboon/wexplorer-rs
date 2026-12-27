//! Virtual desktops. Windows' public API (`IVirtualDesktopManager`) only
//! tells which desktop a window is on; listing, creating, switching and
//! removing desktops, and moving other apps' windows, go through the
//! immersive shell's internal interfaces (served by explorer.exe or, here,
//! by the Store-app host). Their method order changes between Windows
//! builds while the interface ID may stay the same, so the layout is picked
//! by build number and checked with calls both layouts share before
//! anything else is used. Unknown builds get no virtual desktops rather
//! than a wrong call.

use std::ffi::c_void;

use windows::core::{Interface, GUID, HSTRING};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CoCreateInstance, IServiceProvider, CLSCTX_ALL, CLSCTX_LOCAL_SERVER};
use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, KEY_READ};
use windows::Win32::UI::Shell::Common::IObjectArray;
use windows::Win32::UI::Shell::{IVirtualDesktopManager, VirtualDesktopManager};

use super::{log, reg};

#[allow(non_snake_case, dead_code)]
mod com {
    use std::ffi::c_void;
    use windows::core::{interface, IUnknown, GUID, HRESULT, HSTRING};
    use windows::Win32::Foundation::HWND;

    pub const CLSID_IMMERSIVE_SHELL: GUID = GUID::from_u128(0xC2F03A33_21F5_47FA_B4BB_156362A2F239);
    pub const CLSID_VDM_INTERNAL: GUID = GUID::from_u128(0xC5E0CDCA_7B6E_41B2_9FC4_D93975CC467B);
    pub const CLSID_PINNED_APPS: GUID = GUID::from_u128(0xB5A399E7_1C87_46B8_88E9_FC5747B171BD);

    #[interface("3F07F4BE-B107-441A-AF0F-39D82529072C")]
    pub unsafe trait IVirtualDesktop: IUnknown {
        pub fn IsViewVisible(&self, view: *mut c_void, visible: *mut i32) -> HRESULT;
        pub fn GetId(&self, id: *mut GUID) -> HRESULT;
        pub fn GetName(&self, name: *mut HSTRING) -> HRESULT;
        pub fn GetWallpaperPath(&self, path: *mut HSTRING) -> HRESULT;
        pub fn IsRemote(&self, remote: *mut i32) -> HRESULT;
    }

    /// Windows 11 23H2 (22631.3085 and later).
    #[interface("53F5CA0B-158F-4124-900C-057158060B27")]
    pub unsafe trait IVdmInternal23: IUnknown {
        pub fn GetCount(&self, count: *mut i32) -> HRESULT;
        pub fn MoveViewToDesktop(&self, view: *mut c_void, desktop: *mut c_void) -> HRESULT;
        pub fn CanViewMoveDesktops(&self, view: *mut c_void, can: *mut i32) -> HRESULT;
        pub fn GetCurrentDesktop(&self, desktop: *mut *mut c_void) -> HRESULT;
        pub fn GetDesktops(&self, desktops: *mut *mut c_void) -> HRESULT;
        pub fn GetAdjacentDesktop(&self, from: *mut c_void, direction: i32, desktop: *mut *mut c_void) -> HRESULT;
        pub fn SwitchDesktop(&self, desktop: *mut c_void) -> HRESULT;
        pub fn CreateDesktop(&self, desktop: *mut *mut c_void) -> HRESULT;
        pub fn MoveDesktop(&self, desktop: *mut c_void, index: i32) -> HRESULT;
        pub fn RemoveDesktop(&self, desktop: *mut c_void, fallback: *mut c_void) -> HRESULT;
        pub fn FindDesktop(&self, id: *const GUID, desktop: *mut *mut c_void) -> HRESULT;
    }

    /// Windows 11 24H2 and later (26100+): `SwitchDesktopAndMoveForegroundView` added.
    #[interface("53F5CA0B-158F-4124-900C-057158060B27")]
    pub unsafe trait IVdmInternal24: IUnknown {
        pub fn GetCount(&self, count: *mut i32) -> HRESULT;
        pub fn MoveViewToDesktop(&self, view: *mut c_void, desktop: *mut c_void) -> HRESULT;
        pub fn CanViewMoveDesktops(&self, view: *mut c_void, can: *mut i32) -> HRESULT;
        pub fn GetCurrentDesktop(&self, desktop: *mut *mut c_void) -> HRESULT;
        pub fn GetDesktops(&self, desktops: *mut *mut c_void) -> HRESULT;
        pub fn GetAdjacentDesktop(&self, from: *mut c_void, direction: i32, desktop: *mut *mut c_void) -> HRESULT;
        pub fn SwitchDesktop(&self, desktop: *mut c_void) -> HRESULT;
        pub fn SwitchDesktopAndMoveForegroundView(&self, desktop: *mut c_void) -> HRESULT;
        pub fn CreateDesktop(&self, desktop: *mut *mut c_void) -> HRESULT;
        pub fn MoveDesktop(&self, desktop: *mut c_void, index: i32) -> HRESULT;
        pub fn RemoveDesktop(&self, desktop: *mut c_void, fallback: *mut c_void) -> HRESULT;
        pub fn FindDesktop(&self, id: *const GUID, desktop: *mut *mut c_void) -> HRESULT;
    }

    #[interface("1841C6D7-4F9D-42C0-AF41-8747538F10E5")]
    pub unsafe trait IApplicationViewCollection: IUnknown {
        pub fn GetViews(&self, views: *mut *mut c_void) -> HRESULT;
        pub fn GetViewsByZOrder(&self, views: *mut *mut c_void) -> HRESULT;
        pub fn GetViewsByAppUserModelId(&self, id: *const u16, views: *mut *mut c_void) -> HRESULT;
        pub fn GetViewForHwnd(&self, hwnd: HWND, view: *mut *mut c_void) -> HRESULT;
    }

    #[interface("4CE81583-1E4C-4632-A621-07A53543148F")]
    pub unsafe trait IVirtualDesktopPinnedApps: IUnknown {
        pub fn IsAppIdPinned(&self, id: *const u16, pinned: *mut i32) -> HRESULT;
        pub fn PinAppID(&self, id: *const u16) -> HRESULT;
        pub fn UnpinAppID(&self, id: *const u16) -> HRESULT;
        pub fn IsViewPinned(&self, view: *mut c_void, pinned: *mut i32) -> HRESULT;
        pub fn PinView(&self, view: *mut c_void) -> HRESULT;
        pub fn UnpinView(&self, view: *mut c_void) -> HRESULT;
    }
}

use com::*;

enum Manager {
    V23(IVdmInternal23),
    V24(IVdmInternal24),
}

/// Calls both layouts have at the same place, and the ones that differ.
macro_rules! call {
    ($m:expr, $method:ident ( $($arg:expr),* )) => {
        match $m {
            Manager::V23(m) => unsafe { m.$method($($arg),*) },
            Manager::V24(m) => unsafe { m.$method($($arg),*) },
        }
    };
}

#[derive(Clone)]
pub struct Desktop {
    pub id: GUID,
    /// The name the user gave it; empty for "Desktop N".
    pub name: String,
    raw: IVirtualDesktop,
}

impl Desktop {
    fn from(raw: IVirtualDesktop) -> Option<Desktop> {
        let mut id = GUID::zeroed();
        unsafe { raw.GetId(&mut id) }.ok().ok()?;
        let mut name = HSTRING::new();
        let _ = unsafe { raw.GetName(&mut name) };
        Some(Desktop { id, name: name.to_string_lossy(), raw })
    }

    /// The name to show for the desktop at `index`.
    pub fn label(&self, index: usize) -> String {
        if self.name.trim().is_empty() {
            wex_core::i18n::tr_fmt("Desktop {n}", &[("n", &(index + 1))])
        } else {
            self.name.clone()
        }
    }
}

pub struct VDesks {
    mgr: Manager,
    views: IApplicationViewCollection,
    pinned: Option<IVirtualDesktopPinnedApps>,
    public: Option<IVirtualDesktopManager>,
    pub build: u32,
}

/// Windows' build number (22631, 26100…).
pub fn windows_build() -> u32 {
    let Some(k) = reg::open(HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", KEY_READ) else { return 0 };
    let Some(bytes) = k.get("CurrentBuildNumber") else { return 0 };
    let units: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&u| u != 0).collect();
    String::from_utf16_lossy(&units).trim().parse().unwrap_or(0)
}

fn take<T: Interface>(raw: *mut c_void) -> Option<T> {
    (!raw.is_null()).then(|| unsafe { T::from_raw(raw) })
}

impl VDesks {
    /// Connect to the immersive shell's desktop manager. On a build newer
    /// than any known, the newest known layout is tried, and used only if
    /// harmless read calls answer sensibly (M26). Returns the manager and
    /// how it was checked.
    pub fn connect() -> Result<(VDesks, String), String> {
        use wex_core::guard::{vdesk_layout, VdeskLayout};
        let build = windows_build();
        let Some((layout, known)) = vdesk_layout(build) else {
            return Err(format!("Windows build {build} is older than any with a known desktop manager"));
        };
        let shell: IServiceProvider =
            unsafe { CoCreateInstance(&CLSID_IMMERSIVE_SHELL, None, CLSCTX_LOCAL_SERVER) }.map_err(|e| format!("immersive shell: {e}"))?;
        let mgr = match layout {
            VdeskLayout::V23 => {
                Manager::V23(unsafe { shell.QueryService(&CLSID_VDM_INTERNAL) }.map_err(|e| format!("desktop manager: {e}"))?)
            }
            VdeskLayout::V24 => {
                Manager::V24(unsafe { shell.QueryService(&CLSID_VDM_INTERNAL) }.map_err(|e| format!("desktop manager: {e}"))?)
            }
        };
        let views: IApplicationViewCollection =
            unsafe { shell.QueryService(&IApplicationViewCollection::IID) }.map_err(|e| format!("view collection: {e}"))?;
        let pinned = unsafe { shell.QueryService::<IVirtualDesktopPinnedApps>(&CLSID_PINNED_APPS) }.ok();
        let public = unsafe { CoCreateInstance::<_, IVirtualDesktopManager>(&VirtualDesktopManager, None, CLSCTX_ALL) }.ok();
        let v = VDesks { mgr, views, pinned, public, build };
        // Check the layout with read calls only, at places both layouts
        // share: a sensible list of desktops, the current one among them.
        let all = v.desktops();
        let cur = v.current().ok_or("the desktop manager names no current desktop")?;
        let ids: Vec<u128> = all.iter().map(|d| d.id.to_u128()).collect();
        wex_core::guard::vdesk_answers_sensible(&ids, cur.id.to_u128())
            .map_err(|e| format!("the desktop manager's answers do not make sense: {e}"))?;
        let how = format!(
            "{} layout on build {build}{}; {} desktops",
            if layout == VdeskLayout::V23 { "23H2" } else { "24H2" },
            if known { "" } else { " (a newer build: read calls checked first)" },
            all.len()
        );
        log::info(&format!("virtual desktops: {how}"));
        Ok((v, how))
    }

    pub fn count(&self) -> usize {
        let mut n = 0;
        let _ = call!(&self.mgr, GetCount(&mut n));
        n.max(0) as usize
    }

    pub fn desktops(&self) -> Vec<Desktop> {
        let mut raw = std::ptr::null_mut();
        if call!(&self.mgr, GetDesktops(&mut raw)).is_err() {
            return Vec::new();
        }
        let Some(arr) = take::<IObjectArray>(raw) else { return Vec::new() };
        let n = unsafe { arr.GetCount() }.unwrap_or(0);
        (0..n).filter_map(|i| unsafe { arr.GetAt::<IVirtualDesktop>(i) }.ok()).filter_map(Desktop::from).collect()
    }

    pub fn current(&self) -> Option<Desktop> {
        let mut raw = std::ptr::null_mut();
        call!(&self.mgr, GetCurrentDesktop(&mut raw)).ok().ok()?;
        take::<IVirtualDesktop>(raw).and_then(Desktop::from)
    }

    pub fn current_index(&self) -> Option<usize> {
        let cur = self.current()?;
        self.desktops().iter().position(|d| d.id == cur.id)
    }

    pub fn switch(&self, d: &Desktop) -> bool {
        call!(&self.mgr, SwitchDesktop(d.raw.as_raw())).is_ok()
    }

    pub fn create(&self) -> Option<Desktop> {
        let mut raw = std::ptr::null_mut();
        call!(&self.mgr, CreateDesktop(&mut raw)).ok().ok()?;
        take::<IVirtualDesktop>(raw).and_then(Desktop::from)
    }

    /// Remove `d`; its windows go to `fallback`.
    pub fn remove(&self, d: &Desktop, fallback: &Desktop) -> bool {
        d.id != fallback.id && call!(&self.mgr, RemoveDesktop(d.raw.as_raw(), fallback.raw.as_raw())).is_ok()
    }

    fn view(&self, hwnd: HWND) -> Option<windows::core::IUnknown> {
        let mut raw = std::ptr::null_mut();
        unsafe { self.views.GetViewForHwnd(hwnd, &mut raw) }.ok().ok()?;
        take(raw)
    }

    /// Move another app's window to desktop `d`.
    pub fn move_window(&self, hwnd: HWND, d: &Desktop) -> bool {
        if let Some(view) = self.view(hwnd) {
            if call!(&self.mgr, MoveViewToDesktop(view.as_raw(), d.raw.as_raw())).is_ok() {
                return true;
            }
        }
        // Our own windows can use the public API.
        self.public.as_ref().is_some_and(|p| unsafe { p.MoveWindowToDesktop(hwnd, &d.id) }.is_ok())
    }

    /// The desktop a window is on.
    pub fn window_desktop(&self, hwnd: HWND) -> Option<GUID> {
        let id = unsafe { self.public.as_ref()?.GetWindowDesktopId(hwnd) }.ok()?;
        (id != GUID::zeroed()).then_some(id)
    }

    /// Whether a window shows on every desktop.
    pub fn is_pinned(&self, hwnd: HWND) -> bool {
        let (Some(p), Some(view)) = (&self.pinned, self.view(hwnd)) else { return false };
        let mut on = 0;
        unsafe { p.IsViewPinned(view.as_raw(), &mut on) }.is_ok() && on != 0
    }

    pub fn set_pinned(&self, hwnd: HWND, on: bool) -> bool {
        let (Some(p), Some(view)) = (&self.pinned, self.view(hwnd)) else { return false };
        let r = if on { unsafe { p.PinView(view.as_raw()) } } else { unsafe { p.UnpinView(view.as_raw()) } };
        r.is_ok()
    }
}
