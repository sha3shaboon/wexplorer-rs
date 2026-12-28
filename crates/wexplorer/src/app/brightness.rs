//! Screen brightness for quick settings' slider: the built-in panel through
//! WMI (`WmiMonitorBrightness`), else an external monitor on the primary
//! display through DDC/CI. Both are slow (tens of milliseconds a call), so
//! a worker thread does them and only the last requested level is applied.

use std::mem::ManuallyDrop;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};

use windows::core::{BSTR, PCWSTR};
use windows::Win32::Devices::Display::{
    DestroyPhysicalMonitors, GetMonitorBrightness, GetNumberOfPhysicalMonitorsFromHMONITOR, GetPhysicalMonitorsFromHMONITOR,
    SetMonitorBrightness, PHYSICAL_MONITOR,
};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTOPRIMARY};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoSetProxyBlanket, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL,
    RPC_C_IMP_LEVEL_IMPERSONATE,
};
use windows::Win32::System::Variant::{VARIANT, VARIANT_0, VARIANT_0_0, VARIANT_0_0_0, VT_I4, VT_UI1};
use windows::Win32::System::Wmi::{
    IEnumWbemClassObject, IWbemClassObject, IWbemLocator, IWbemServices, WbemLocator, WBEM_FLAG_FORWARD_ONLY, WBEM_FLAG_RETURN_IMMEDIATELY,
    WBEM_GENERIC_FLAG_TYPE, WBEM_INFINITE,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use wex_win::util::wide;

use super::log;
use super::quickhost::{CHANGED_BRIGHTNESS, WM_WEX_QUICK};

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct BrightnessSnapshot {
    /// None: no controllable display (most VMs, many desktops).
    pub level: Option<f32>,
    pub ready: bool,
}

enum Cmd {
    Refresh,
    Set(f32),
}

pub struct Brightness {
    tx: Sender<Cmd>,
    state: Arc<Mutex<BrightnessSnapshot>>,
}

fn int_variant(vt: windows::Win32::System::Variant::VARENUM, v: i32) -> VARIANT {
    let inner = if vt == VT_UI1 { VARIANT_0_0_0 { bVal: v as u8 } } else { VARIANT_0_0_0 { lVal: v } };
    VARIANT {
        Anonymous: VARIANT_0 {
            Anonymous: ManuallyDrop::new(VARIANT_0_0 { vt, wReserved1: 0, wReserved2: 0, wReserved3: 0, Anonymous: inner }),
        },
    }
}

fn first(services: &IWbemServices, query: &str) -> Option<IWbemClassObject> {
    let flags = WBEM_GENERIC_FLAG_TYPE(WBEM_FLAG_FORWARD_ONLY.0 | WBEM_FLAG_RETURN_IMMEDIATELY.0);
    let en: IEnumWbemClassObject = unsafe { services.ExecQuery(&BSTR::from("WQL"), &BSTR::from(query), flags, None) }.ok()?;
    let mut objs = [None];
    let mut n = 0u32;
    let _ = unsafe { en.Next(WBEM_INFINITE, &mut objs, &mut n) };
    if n == 0 {
        return None;
    }
    objs[0].take()
}

fn get(obj: &IWbemClassObject, name: &str) -> Option<VARIANT> {
    let n = wide(name);
    let mut v = VARIANT::default();
    unsafe { obj.Get(PCWSTR(n.as_ptr()), 0, &mut v, None, None) }.ok()?;
    Some(v)
}

/// The built-in panel through WMI.
struct Wmi {
    services: IWbemServices,
}

impl Wmi {
    fn connect() -> Option<Wmi> {
        let loc: IWbemLocator = unsafe { CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER) }.ok()?;
        let services =
            unsafe { loc.ConnectServer(&BSTR::from(r"ROOT\WMI"), &BSTR::new(), &BSTR::new(), &BSTR::new(), 0, &BSTR::new(), None) }.ok()?;
        unsafe {
            let _ =
                CoSetProxyBlanket(&services, 10, 0, PCWSTR::null(), RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE, None, EOAC_NONE);
        }
        let w = Wmi { services };
        w.get().map(|_| w)
    }

    fn get(&self) -> Option<u32> {
        let o = first(&self.services, "SELECT CurrentBrightness FROM WmiMonitorBrightness WHERE Active=TRUE")?;
        u32::try_from(&get(&o, "CurrentBrightness")?).ok()
    }

    fn set(&self, pct: u32) -> bool {
        let Some(inst) = first(&self.services, "SELECT * FROM WmiMonitorBrightnessMethods WHERE Active=TRUE") else { return false };
        let Some(path) = get(&inst, "__PATH").and_then(|v| BSTR::try_from(&v).ok()) else { return false };
        let mut class = None;
        if unsafe {
            self.services.GetObject(&BSTR::from("WmiMonitorBrightnessMethods"), WBEM_GENERIC_FLAG_TYPE(0), None, Some(&mut class), None)
        }
        .is_err()
        {
            return false;
        }
        let Some(class) = class else { return false };
        let (mut input, mut output) = (None, None);
        let m = wide("WmiSetBrightness");
        if unsafe { class.GetMethod(PCWSTR(m.as_ptr()), 0, &mut input, &mut output) }.is_err() {
            return false;
        }
        let Some(params) = input.and_then(|i| unsafe { i.SpawnInstance(0) }.ok()) else { return false };
        let (t, b) = (wide("Timeout"), wide("Brightness"));
        unsafe {
            let _ = params.Put(PCWSTR(t.as_ptr()), 0, &int_variant(VT_I4, 0), 0);
            let _ = params.Put(PCWSTR(b.as_ptr()), 0, &int_variant(VT_UI1, pct.min(100) as i32), 0);
        }
        unsafe { self.services.ExecMethod(&path, &BSTR::from("WmiSetBrightness"), WBEM_GENERIC_FLAG_TYPE(0), None, &params, None, None) }
            .is_ok()
    }
}

/// An external monitor on the primary display through DDC/CI.
struct Ddc {
    monitors: Vec<PHYSICAL_MONITOR>,
    range: (u32, u32),
}

impl Ddc {
    fn open() -> Option<Ddc> {
        let mon = unsafe { MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY) };
        let mut n = 0u32;
        unsafe { GetNumberOfPhysicalMonitorsFromHMONITOR(mon, &mut n) }.ok()?;
        if n == 0 {
            return None;
        }
        let mut monitors = vec![PHYSICAL_MONITOR::default(); n as usize];
        unsafe { GetPhysicalMonitorsFromHMONITOR(mon, &mut monitors) }.ok()?;
        let (mut lo, mut cur, mut hi) = (0u32, 0u32, 0u32);
        if unsafe { GetMonitorBrightness(monitors[0].hPhysicalMonitor, &mut lo, &mut cur, &mut hi) } == 0 || hi <= lo {
            let _ = unsafe { DestroyPhysicalMonitors(&monitors) };
            return None;
        }
        Some(Ddc { monitors, range: (lo, hi) })
    }

    fn get(&self) -> Option<f32> {
        let (mut lo, mut cur, mut hi) = (0u32, 0u32, 0u32);
        (unsafe { GetMonitorBrightness(self.monitors[0].hPhysicalMonitor, &mut lo, &mut cur, &mut hi) } != 0 && hi > lo)
            .then(|| (cur.saturating_sub(lo)) as f32 / (hi - lo) as f32)
    }

    fn set(&self, level: f32) -> bool {
        let (lo, hi) = self.range;
        let v = lo + ((hi - lo) as f32 * level.clamp(0.0, 1.0)).round() as u32;
        self.monitors.iter().all(|m| unsafe { SetMonitorBrightness(m.hPhysicalMonitor, v) } != 0)
    }
}

impl Drop for Ddc {
    fn drop(&mut self) {
        let _ = unsafe { DestroyPhysicalMonitors(&self.monitors) };
    }
}

impl Brightness {
    pub fn start(notify: HWND) -> Brightness {
        let (tx, rx) = channel::<Cmd>();
        let state = Arc::new(Mutex::new(BrightnessSnapshot::default()));
        let shared = state.clone();
        let target = notify.0 as isize;
        log::spawn("brightness", move || {
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            let post = || unsafe {
                let _ = PostMessageW(Some(HWND(target as *mut _)), WM_WEX_QUICK, WPARAM(CHANGED_BRIGHTNESS), LPARAM(0));
            };
            let wmi = Wmi::connect();
            let ddc = if wmi.is_none() { Ddc::open() } else { None };
            log::info(&format!(
                "brightness: {}",
                if wmi.is_some() {
                    "built-in panel (WMI)"
                } else if ddc.is_some() {
                    "external monitor (DDC/CI)"
                } else {
                    "not controllable here"
                }
            ));
            let read = || -> Option<f32> {
                if let Some(w) = &wmi {
                    return w.get().map(|p| p as f32 / 100.0);
                }
                ddc.as_ref()?.get()
            };
            let publish = |level: Option<f32>| {
                let snap = BrightnessSnapshot { level, ready: true };
                let changed = {
                    let mut s = shared.lock().unwrap_or_else(|e| e.into_inner());
                    std::mem::replace(&mut *s, snap) != snap
                };
                if changed {
                    post();
                }
            };
            publish(read());
            while let Ok(mut cmd) = rx.recv() {
                // Only the latest level matters while the slider is dragged.
                while let Ok(next) = rx.try_recv() {
                    if matches!(next, Cmd::Set(_)) || matches!(cmd, Cmd::Refresh) {
                        cmd = next;
                    }
                }
                match cmd {
                    Cmd::Refresh => publish(read()),
                    Cmd::Set(level) => {
                        let ok = match (&wmi, &ddc) {
                            (Some(w), _) => w.set((level * 100.0).round() as u32),
                            (None, Some(d)) => d.set(level),
                            _ => false,
                        };
                        if ok {
                            publish(Some(level));
                        }
                    }
                }
            }
        });
        Brightness { tx, state }
    }

    pub fn snapshot(&self) -> BrightnessSnapshot {
        *self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn refresh(&self) {
        let _ = self.tx.send(Cmd::Refresh);
    }

    pub fn set(&self, level: f32) {
        if let Ok(mut s) = self.state.lock() {
            if s.level.is_some() {
                s.level = Some(level.clamp(0.0, 1.0));
            }
        }
        let _ = self.tx.send(Cmd::Set(level.clamp(0.0, 1.0)));
    }
}
