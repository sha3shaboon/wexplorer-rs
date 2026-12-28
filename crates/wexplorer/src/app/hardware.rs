//! The notification area's devices, which Explorer showed: an icon while
//! an app uses the microphone, camera or location; "Safely Remove
//! Hardware" for USB drives and cards; and AutoPlay when one is plugged in.

use std::path::Path;

use windows::core::PCWSTR;
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Get_DevNode_Status, CM_Get_Parent, CM_Request_Device_EjectW, SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces,
    SetupDiGetClassDevsW, SetupDiGetDeviceInterfaceDetailW, CM_DEVNODE_STATUS_FLAGS, CM_PROB, CR_SUCCESS, DIGCF_DEVICEINTERFACE,
    DIGCF_PRESENT, DN_REMOVABLE, PNP_VETO_TYPE, SP_DEVICE_INTERFACE_DATA, SP_DEVICE_INTERFACE_DETAIL_DATA_W, SP_DEVINFO_DATA,
};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::Storage::FileSystem::{
    BusType1394, BusTypeMmc, BusTypeSd, BusTypeUsb, CreateFileW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
    FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::Ioctl::{
    PropertyStandardQuery, StorageDeviceProperty, GUID_DEVINTERFACE_DISK, IOCTL_STORAGE_GET_DEVICE_NUMBER, IOCTL_STORAGE_QUERY_PROPERTY,
    STORAGE_DEVICE_DESCRIPTOR, STORAGE_DEVICE_NUMBER, STORAGE_PROPERTY_QUERY,
};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, KEY_READ};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, DBT_DEVICEARRIVAL, DBT_DEVICEREMOVECOMPLETE, DBT_DEVNODES_CHANGED, WM_APP};

use wex_core::config::Indicator;
use wex_core::hardware::{self, Arrival, Volume};
use wex_core::i18n::{tr, tr_fmt};
use wex_core::symbols;

use super::indicators::{Content, IndicatorView, GLYPH_W};
use super::launch::Origin;
use super::shell::Shell;
use super::{log, reg};

/// An eject finished: `wParam` 0 when the device can be taken out, else
/// the veto type + 1; `lParam` a boxed name.
pub const WM_WEX_EJECTED: u32 = WM_APP + 0x77;

const DBT_DEVTYP_VOLUME: u32 = 2;
const DBTF_NET: u16 = 2;

#[repr(C)]
pub(super) struct DevBroadcastVolume {
    size: u32,
    devicetype: u32,
    reserved: u32,
    unitmask: u32,
    flags: u16,
}

impl DevBroadcastVolume {
    /// What Windows sends when the volumes in `mask` arrive (for the self-test).
    pub(super) fn arrived(mask: u32) -> DevBroadcastVolume {
        DevBroadcastVolume {
            size: std::mem::size_of::<DevBroadcastVolume>() as u32,
            devicetype: DBT_DEVTYP_VOLUME,
            reserved: 0,
            unitmask: mask,
            flags: 0,
        }
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn open_device(path: &str) -> Option<HANDLE> {
    let p = wide(path);
    unsafe {
        CreateFileW(PCWSTR(p.as_ptr()), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None)
    }
    .ok()
    .filter(|h| !h.is_invalid())
}

fn device_number(h: HANDLE) -> Option<u32> {
    let mut n = STORAGE_DEVICE_NUMBER::default();
    let mut got = 0u32;
    unsafe {
        DeviceIoControl(
            h,
            IOCTL_STORAGE_GET_DEVICE_NUMBER,
            None,
            0,
            Some(std::ptr::addr_of_mut!(n).cast()),
            std::mem::size_of::<STORAGE_DEVICE_NUMBER>() as u32,
            Some(&mut got),
            None,
        )
    }
    .ok()?;
    Some(n.DeviceNumber)
}

/// The bus a volume's disk is on and its product name, if it can be taken out.
fn removable_product(h: HANDLE) -> Option<String> {
    let q = STORAGE_PROPERTY_QUERY { PropertyId: StorageDeviceProperty, QueryType: PropertyStandardQuery, ..Default::default() };
    let mut buf = vec![0u64; 128];
    let mut got = 0u32;
    unsafe {
        DeviceIoControl(
            h,
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some(std::ptr::addr_of!(q).cast()),
            std::mem::size_of::<STORAGE_PROPERTY_QUERY>() as u32,
            Some(buf.as_mut_ptr().cast()),
            (buf.len() * 8) as u32,
            Some(&mut got),
            None,
        )
    }
    .ok()?;
    let d = unsafe { &*(buf.as_ptr() as *const STORAGE_DEVICE_DESCRIPTOR) };
    if ![BusTypeUsb, BusTypeSd, BusTypeMmc, BusType1394].contains(&d.BusType) {
        return None;
    }
    let bytes = unsafe { std::slice::from_raw_parts(buf.as_ptr() as *const u8, (got as usize).min(buf.len() * 8)) };
    let at = |off: u32| -> String {
        let off = off as usize;
        if off == 0 || off >= bytes.len() {
            return String::new();
        }
        let end = bytes[off..].iter().position(|&b| b == 0).map(|e| off + e).unwrap_or(bytes.len());
        String::from_utf8_lossy(&bytes[off..end]).trim().to_string()
    };
    let (vendor, product) = (at(d.VendorIdOffset), at(d.ProductIdOffset));
    Some([vendor, product].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" "))
}

fn volume_label(root: &str) -> String {
    let r = wide(root);
    let mut name = [0u16; 261];
    if unsafe { GetVolumeInformationW(PCWSTR(r.as_ptr()), Some(&mut name), None, None, None, None) }.is_err() {
        return String::new();
    }
    let n = name.iter().position(|&c| c == 0).unwrap_or(name.len());
    String::from_utf16_lossy(&name[..n])
}

/// Every volume on a USB, SD or FireWire disk.
pub fn removable_volumes() -> Vec<Volume> {
    let mask = unsafe { GetLogicalDrives() };
    let mut out = Vec::new();
    for letter in hardware::letters(mask) {
        let root = format!("{letter}:\\");
        let r = wide(&root);
        // Removable (2), fixed (3; USB hard disks say so) or a CD drive (5).
        if !matches!(unsafe { GetDriveTypeW(PCWSTR(r.as_ptr())) }, 2 | 3 | 5) {
            continue;
        }
        let Some(h) = open_device(&format!(r"\\.\{letter}:")) else { continue };
        let found = removable_product(h).and_then(|product| device_number(h).map(|disk| (disk, product)));
        unsafe {
            let _ = CloseHandle(h);
        }
        if let Some((disk, product)) = found {
            out.push(Volume { letter, disk, product, label: volume_label(&root) });
        }
    }
    out
}

/// The device node to eject for disk `disk`: the disk's, or the first
/// removable one above it (the USB device the disk is on).
fn eject_node(disk: u32) -> Option<u32> {
    let set =
        unsafe { SetupDiGetClassDevsW(Some(&GUID_DEVINTERFACE_DISK), PCWSTR::null(), None, DIGCF_PRESENT | DIGCF_DEVICEINTERFACE) }.ok()?;
    let mut found = None;
    for i in 0.. {
        let mut iface = SP_DEVICE_INTERFACE_DATA { cbSize: std::mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32, ..Default::default() };
        if unsafe { SetupDiEnumDeviceInterfaces(set, None, &GUID_DEVINTERFACE_DISK, i, &mut iface) }.is_err() {
            break;
        }
        let mut need = 0u32;
        let _ = unsafe { SetupDiGetDeviceInterfaceDetailW(set, &iface, None, 0, Some(&mut need), None) };
        if need == 0 {
            continue;
        }
        let mut buf = vec![0u64; (need as usize).div_ceil(8)];
        let detail = buf.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
        unsafe { (*detail).cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32 };
        let mut info = SP_DEVINFO_DATA { cbSize: std::mem::size_of::<SP_DEVINFO_DATA>() as u32, ..Default::default() };
        if unsafe { SetupDiGetDeviceInterfaceDetailW(set, &iface, Some(detail), need, None, Some(&mut info)) }.is_err() {
            continue;
        }
        let path_ptr = unsafe { std::ptr::addr_of!((*detail).DevicePath) as *const u16 };
        let max = (need as usize - 4) / 2;
        let len = (0..max).position(|k| unsafe { *path_ptr.add(k) } == 0).unwrap_or(max);
        let path = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(path_ptr, len) });
        let Some(h) = open_device(&path) else { continue };
        let n = device_number(h);
        unsafe {
            let _ = CloseHandle(h);
        }
        if n == Some(disk) {
            found = Some(info.DevInst);
            break;
        }
    }
    unsafe {
        let _ = SetupDiDestroyDeviceInfoList(set);
    }
    let mut node = found?;
    for _ in 0..8 {
        let (mut status, mut problem) = (CM_DEVNODE_STATUS_FLAGS(0), CM_PROB(0));
        if unsafe { CM_Get_DevNode_Status(&mut status, &mut problem, node, 0) } == CR_SUCCESS && status.0 & DN_REMOVABLE.0 != 0 {
            return Some(node);
        }
        let mut parent = 0u32;
        if unsafe { CM_Get_Parent(&mut parent, node, 0) } != CR_SUCCESS {
            break;
        }
        node = parent;
    }
    found
}

/// Ask Windows to stop disk `disk` so it can be taken out: the veto type when it refused.
fn eject(disk: u32) -> Result<(), i32> {
    let node = eject_node(disk).ok_or(0)?;
    for _ in 0..3 {
        let mut veto = PNP_VETO_TYPE(0);
        let mut name = [0u16; 260];
        if unsafe { CM_Request_Device_EjectW(node, Some(&mut veto), Some(&mut name), 0) } == CR_SUCCESS && veto.0 == 0 {
            return Ok(());
        }
        // Often refused once while the system lets go of the volume.
        std::thread::sleep(std::time::Duration::from_millis(400));
        if veto.0 != 0 && veto.0 != 5 && veto.0 != 2 {
            return Err(veto.0);
        }
    }
    Err(5)
}

impl Shell {
    /// Start or stop reading what is in use, for the island and the tray.
    pub fn privacy_config(&mut self) {
        let wanted = self.cfg.hardware.privacy || (self.cfg.island.enabled && self.cfg.island.activities);
        match (wanted, self.island.watcher.is_some()) {
            (true, false) => self.island.watcher = Some(super::privacy::Privacy::start(self.controller)),
            // Dropping the watcher ends its thread.
            (false, true) => self.island.watcher = None,
            _ => {}
        }
        self.taskbar.invalidate();
    }

    /// The drives that can be ejected (again, after a device came or went).
    pub fn refresh_removable(&mut self) {
        let fallback = tr("USB drive");
        let now = hardware::devices(removable_volumes(), fallback);
        if now != self.removable {
            log::info(&format!("devices: {} to eject", now.len()));
            self.removable = now;
            self.taskbar.invalidate();
        }
    }

    /// The notification area's device icons, in Windows' order.
    pub(super) fn hardware_views(&self) -> Vec<IndicatorView> {
        let mut v = Vec::new();
        let view =
            |kind, sym: char, tooltip: String| IndicatorView { kind, content: Content::Symbol(sym), tooltip, dim: false, width: GLYPH_W };
        if self.cfg.hardware.eject && !self.removable.is_empty() {
            v.push(view(Indicator::Eject, symbols::EJECT, tr("Safely Remove Hardware and Eject Media").to_owned()));
        }
        if self.cfg.hardware.privacy {
            if let Some(p) = self.island.watcher.as_ref().map(|w| w.snapshot()) {
                let by = |what: &str, app: &str| {
                    if app.is_empty() {
                        tr_fmt("{what} in use", &[("what", &what)])
                    } else {
                        tr_fmt("{what} in use by {app}", &[("what", &what), ("app", &app)])
                    }
                };
                if p.location {
                    v.push(view(Indicator::Location, symbols::LOCATION_ON, by(tr("Your location"), &p.location_app)));
                }
                if p.camera {
                    v.push(view(Indicator::Camera, symbols::VIDEOCAM, by(tr("Camera"), &p.camera_app)));
                }
                if p.mic {
                    v.push(view(Indicator::Microphone, symbols::MIC, by(tr("Microphone"), &p.mic_app)));
                }
            }
        }
        v
    }

    /// A device icon was clicked.
    pub fn click_hardware(&mut self, kind: Indicator, at: Option<wex_core::geom::PxRect>) {
        let page = match kind {
            Indicator::Eject => return self.open_eject_menu(at),
            Indicator::Microphone => "ms-settings:privacy-microphone",
            Indicator::Camera => "ms-settings:privacy-webcam",
            Indicator::Location => "ms-settings:privacy-location",
            _ => return,
        };
        self.launch_simple(page, "", Origin::Menu);
    }

    fn open_eject_menu(&mut self, at: Option<wex_core::geom::PxRect>) {
        use super::popup::{ids::EJECT_BASE, Purpose};
        use wex_core::menu::MenuItem;
        self.refresh_removable();
        if self.removable.is_empty() {
            return;
        }
        let items =
            self.removable.iter().enumerate().map(|(k, d)| MenuItem::action(EJECT_BASE + k as u32, d.menu_label(tr("Eject")))).collect();
        let r = self.taskbar.rect;
        let (ax, ay, kind) = self.taskbar_anchor(at.unwrap_or(wex_core::geom::PxRect::new(r.right, r.bottom, r.right, r.bottom)));
        let disks = self.removable.iter().map(|d| d.disk).collect();
        self.show_menu(Purpose::Eject(disks), items, (ax, ay), kind);
    }

    /// Eject disk `disk` on a thread of its own (Windows can take seconds).
    pub fn eject_disk(&mut self, disk: u32) {
        let Some(name) = self.removable.iter().find(|d| d.disk == disk).map(|d| d.name.clone()) else { return };
        log::info(&format!("devices: ejecting {name}"));
        let target = self.controller.0 as usize;
        let spawned = std::thread::Builder::new().name("wex-eject".into()).spawn(move || {
            let code = match eject(disk) {
                Ok(()) => 0,
                Err(veto) => veto as usize + 1,
            };
            let boxed = Box::into_raw(Box::new(name)) as isize;
            unsafe {
                if PostMessageW(Some(HWND(target as *mut _)), WM_WEX_EJECTED, WPARAM(code), LPARAM(boxed)).is_err() {
                    drop(Box::from_raw(boxed as *mut String));
                }
            }
        });
        if let Err(e) = spawned {
            log::warn(&format!("devices: eject thread: {e}"));
        }
    }

    /// The eject thread's answer.
    pub fn ejected(&mut self, wp: WPARAM, lp: LPARAM) {
        let name = *unsafe { Box::from_raw(lp.0 as *mut String) };
        if wp.0 == 0 {
            log::info(&format!("devices: {name} can be removed"));
            self.show_local_toast(
                tr("Safe to remove hardware"),
                &tr_fmt("{name} can now be safely removed from the computer.", &[("name", &name)]),
                None,
                "",
                &[],
            );
        } else {
            let veto = wp.0 as i32 - 1;
            log::warn(&format!("devices: {name} not ejected (veto {veto})"));
            self.show_local_toast(tr("Problem ejecting the device"), tr(hardware::veto_reason(veto)), None, "", &[]);
        }
        self.refresh_removable();
    }

    /// WM_DEVICECHANGE (the controller is a top-level window, so it hears
    /// volumes arrive).
    pub fn device_change(&mut self, wp: WPARAM, lp: LPARAM) {
        let event = wp.0 as u32;
        if !matches!(event, DBT_DEVICEARRIVAL | DBT_DEVICEREMOVECOMPLETE | DBT_DEVNODES_CHANGED) {
            return;
        }
        self.refresh_removable();
        if event != DBT_DEVICEARRIVAL || lp.0 == 0 {
            return;
        }
        let b = unsafe { &*(lp.0 as *const DevBroadcastVolume) };
        if b.devicetype != DBT_DEVTYP_VOLUME || b.flags & DBTF_NET != 0 {
            return;
        }
        for letter in hardware::letters(b.unitmask) {
            self.autoplay(letter);
        }
    }

    /// What a drive plugged in now gets, by our setting and Windows'.
    pub(super) fn autoplay_choice(&self) -> Arrival {
        let key = reg::open(HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Explorer\AutoplayHandlers", KEY_READ);
        let disabled = key.as_ref().and_then(|k| k.dword("DisableAutoplay")).unwrap_or(0) == 1;
        let chosen = reg::open(
            HKEY_CURRENT_USER,
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\AutoplayHandlers\UserChosenExecuteHandlers",
            KEY_READ,
        )
        .and_then(|k| k.string("StorageOnArrival"));
        hardware::arrival(self.cfg.hardware.autoplay, disabled, chosen.as_deref())
    }

    /// A drive came in: do what Windows' AutoPlay settings say.
    fn autoplay(&mut self, letter: char) {
        let root = format!("{letter}:\\");
        match self.autoplay_choice() {
            Arrival::Nothing => {}
            Arrival::OpenFolder => {
                self.open_folder_window(&root);
            }
            Arrival::Ask => {
                let label = volume_label(&root);
                let title = if label.is_empty() { format!("{} ({letter}:)", tr("USB drive")) } else { format!("{label} ({letter}:)") };
                let mut actions = vec![(tr("Open folder to view files"), format!("drive:{root}"))];
                let dcim = Path::new(&root).join("DCIM");
                if dcim.is_dir() {
                    actions.push((tr("View photos"), format!("drive:{}", dcim.to_string_lossy())));
                }
                actions.push((tr("Take no action"), "none:".to_string()));
                self.show_local_toast(
                    &title,
                    tr("Select to choose what happens with this drive."),
                    None,
                    &format!("drive:{root}"),
                    &actions,
                );
            }
        }
    }
}
