//! Wi-Fi networks for quick settings' Wi-Fi page, through the WLAN API:
//! list, scan, connect (with a saved profile, or a new one made from a
//! pass phrase), disconnect. A worker thread does the calls; the WLAN
//! service's notifications make it re-read the list.

use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};

use windows::core::{GUID, PCWSTR};
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::NetworkManagement::WiFi::*;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use wex_core::wifi::{profile_xml, Security};
use wex_win::util::wide;

use super::log;
use super::quickhost::{CHANGED_WLAN, WM_WEX_QUICK};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Network {
    pub ssid: Vec<u8>,
    pub name: String,
    /// The saved profile's name, if there is one.
    pub profile: Option<String>,
    /// 0..=100.
    pub signal: u32,
    pub security: Security,
    pub connected: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WlanSnapshot {
    /// A Wi-Fi adapter exists.
    pub adapter: bool,
    pub networks: Vec<Network>,
    /// The network being connected to.
    pub connecting: Option<String>,
    /// The last connect attempt's failure, shown under the list.
    pub error: Option<String>,
}

enum Cmd {
    Refresh,
    Scan,
    Connect { ssid: Vec<u8>, password: Option<String> },
    Disconnect,
}

pub struct Wlan {
    tx: Sender<Cmd>,
    state: Arc<Mutex<WlanSnapshot>>,
}

struct Ctx {
    tx: Sender<Cmd>,
}

unsafe extern "system" fn on_notification(data: *mut L2_NOTIFICATION_DATA, ctx: *mut core::ffi::c_void) {
    if data.is_null() || ctx.is_null() {
        return;
    }
    let ctx = unsafe { &*(ctx as *const Ctx) };
    let _ = ctx.tx.send(Cmd::Refresh);
}

fn ssid_name(s: &DOT11_SSID) -> String {
    let n = (s.uSSIDLength as usize).min(32);
    String::from_utf8_lossy(&s.ucSSID[..n]).into_owned()
}

fn read_networks(h: HANDLE, iface: &GUID) -> Vec<Network> {
    let mut list: *mut WLAN_AVAILABLE_NETWORK_LIST = std::ptr::null_mut();
    if unsafe { WlanGetAvailableNetworkList(h, iface, 0, None, &mut list) } != 0 || list.is_null() {
        return Vec::new();
    }
    let mut out: Vec<Network> = Vec::new();
    unsafe {
        let n = (*list).dwNumberOfItems as usize;
        let items = std::slice::from_raw_parts((*list).Network.as_ptr(), n);
        for it in items {
            if it.dot11Ssid.uSSIDLength == 0 {
                continue; // hidden network
            }
            let ssid = it.dot11Ssid.ucSSID[..(it.dot11Ssid.uSSIDLength as usize).min(32)].to_vec();
            let profile = String::from_utf16_lossy(&it.strProfileName).trim_end_matches('\0').to_owned();
            let net = Network {
                name: ssid_name(&it.dot11Ssid),
                ssid,
                profile: (it.dwFlags & WLAN_AVAILABLE_NETWORK_HAS_PROFILE != 0 && !profile.is_empty()).then_some(profile),
                signal: it.wlanSignalQuality,
                security: if it.bSecurityEnabled.as_bool() {
                    Security::from_auth_algorithm(it.dot11DefaultAuthAlgorithm.0)
                } else {
                    Security::Open
                },
                connected: it.dwFlags & WLAN_AVAILABLE_NETWORK_CONNECTED != 0,
            };
            // One row per network: the list has an entry per profile too.
            match out.iter_mut().find(|o| o.ssid == net.ssid) {
                Some(o) => {
                    o.connected |= net.connected;
                    o.signal = o.signal.max(net.signal);
                    if o.profile.is_none() {
                        o.profile = net.profile;
                    }
                }
                None => out.push(net),
            }
        }
        WlanFreeMemory(list as *const _);
    }
    out.sort_by(|a, b| b.connected.cmp(&a.connected).then(b.signal.cmp(&a.signal)));
    out
}

impl Wlan {
    pub fn start(notify: HWND) -> Wlan {
        let (tx, rx) = channel::<Cmd>();
        let state = Arc::new(Mutex::new(WlanSnapshot::default()));
        let shared = state.clone();
        let target = notify.0 as isize;
        let ctx_tx = tx.clone();
        std::thread::spawn(move || {
            let post = || unsafe {
                let _ = PostMessageW(Some(HWND(target as *mut _)), WM_WEX_QUICK, WPARAM(CHANGED_WLAN), LPARAM(0));
            };
            let mut ver = 0u32;
            let mut h = HANDLE::default();
            if unsafe { WlanOpenHandle(2, None, &mut ver, &mut h) } != 0 {
                log::info("Wi-Fi: the WLAN service isn't running (no Wi-Fi here)");
                return;
            }
            let ctx = Box::into_raw(Box::new(Ctx { tx: ctx_tx }));
            unsafe {
                let _ = WlanRegisterNotification(
                    h,
                    WLAN_NOTIFICATION_SOURCE_ACM,
                    true,
                    Some(on_notification),
                    Some(ctx as *const _),
                    None,
                    None,
                );
            }
            let iface = || -> Option<GUID> {
                let mut list: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
                if unsafe { WlanEnumInterfaces(h, None, &mut list) } != 0 || list.is_null() {
                    return None;
                }
                let g = unsafe { ((*list).dwNumberOfItems > 0).then(|| (*list).InterfaceInfo[0].InterfaceGuid) };
                unsafe { WlanFreeMemory(list as *const _) };
                g
            };
            let mut connecting: Option<String> = None;
            let mut error: Option<String> = None;
            let mut first = true;
            loop {
                // Runs for the life of the process (the notification context keeps a sender).
                let cmd = if first {
                    Cmd::Refresh
                } else {
                    match rx.recv() {
                        Ok(c) => c,
                        Err(_) => break,
                    }
                };
                first = false;
                let Some(g) = iface() else {
                    let snap = WlanSnapshot::default();
                    *shared.lock().unwrap_or_else(|e| e.into_inner()) = snap;
                    post();
                    continue;
                };
                match cmd {
                    Cmd::Refresh => {}
                    Cmd::Scan => unsafe {
                        let _ = WlanScan(h, &g, None, None, None);
                    },
                    Cmd::Disconnect => unsafe {
                        let _ = WlanDisconnect(h, &g, None);
                    },
                    Cmd::Connect { ssid, password } => {
                        let nets = read_networks(h, &g);
                        let Some(net) = nets.iter().find(|n| n.ssid == ssid) else { continue };
                        error = None;
                        let profile = match (&net.profile, password) {
                            (Some(p), None) => Some(p.clone()),
                            (_, pw) => match profile_xml(&net.ssid, &net.name, net.security, pw.as_deref().unwrap_or("")) {
                                Some(xml) => {
                                    let x = wide(&xml);
                                    let mut reason = 0u32;
                                    let r =
                                        unsafe { WlanSetProfile(h, &g, 0, PCWSTR(x.as_ptr()), PCWSTR::null(), true, None, &mut reason) };
                                    if r == 0 {
                                        Some(net.name.clone())
                                    } else {
                                        error = Some(format!("Couldn't save the network (error {r}, reason {reason})"));
                                        None
                                    }
                                }
                                None => {
                                    error = Some(if net.security == Security::Unsupported {
                                        "This network needs Settings to connect".to_owned()
                                    } else {
                                        "The security key must be 8 to 63 characters".to_owned()
                                    });
                                    None
                                }
                            },
                        };
                        if let Some(p) = profile {
                            let name = wide(&p);
                            let params = WLAN_CONNECTION_PARAMETERS {
                                wlanConnectionMode: wlan_connection_mode_profile,
                                strProfile: PCWSTR(name.as_ptr()),
                                pDot11Ssid: std::ptr::null_mut(),
                                pDesiredBssidList: std::ptr::null_mut(),
                                dot11BssType: dot11_BSS_type_infrastructure,
                                dwFlags: 0,
                            };
                            let r = unsafe { WlanConnect(h, &g, &params, None) };
                            log::info(&format!("Wi-Fi: connect to {:?}: {r}", net.name));
                            if r == 0 {
                                connecting = Some(net.name.clone());
                            } else {
                                error = Some(format!("Couldn't connect (error {r})"));
                            }
                        }
                    }
                }
                let networks = read_networks(h, &g);
                if connecting.as_ref().is_some_and(|c| networks.iter().any(|n| &n.name == c && n.connected)) {
                    connecting = None;
                }
                let snap = WlanSnapshot { adapter: true, networks, connecting: connecting.clone(), error: error.clone() };
                let changed = {
                    let mut s = shared.lock().unwrap_or_else(|e| e.into_inner());
                    std::mem::replace(&mut *s, snap.clone()) != snap
                };
                if changed {
                    post();
                }
            }
            unsafe {
                let _ = WlanCloseHandle(h, None);
                drop(Box::from_raw(ctx));
            }
        });
        Wlan { tx, state }
    }

    pub fn snapshot(&self) -> WlanSnapshot {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn scan(&self) {
        let _ = self.tx.send(Cmd::Scan);
    }

    pub fn refresh(&self) {
        let _ = self.tx.send(Cmd::Refresh);
    }

    pub fn connect(&self, ssid: Vec<u8>, password: Option<String>) {
        let _ = self.tx.send(Cmd::Connect { ssid, password });
    }

    pub fn disconnect(&self) {
        let _ = self.tx.send(Cmd::Disconnect);
    }
}
