//! Bluetooth devices and wireless displays for quick settings.
//!
//! Paired devices come from `Windows.Devices.Bluetooth` (classic and LE,
//! with their class of device or appearance and live connection state);
//! new ones from an association-endpoint watcher that runs while the
//! Bluetooth page is open. Pairing uses custom pairing (confirm, show a PIN,
//! compare a PIN: the PIN is shown on the page), removing unpairs. Audio
//! devices connect and disconnect through Windows' one-shot reconnect and
//! disconnect requests on their audio filters
//! ([`wex_win::audio::bluetooth_audio`]).
//!
//! Wireless displays are the devices `ProjectionManager`'s selector finds;
//! connecting pairs with one, which is how Windows starts projecting to a
//! Miracast receiver. Everything blocking runs on one worker thread, which
//! posts `WM_WEX_QUICK` when the snapshot changed.

use std::collections::BTreeMap;
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use wex_core::i18n::tr;

use windows::core::{IInspectable, Interface, HSTRING};
use windows::Devices::Bluetooth::{BluetoothAdapter, BluetoothConnectionStatus, BluetoothDevice, BluetoothLEDevice};
use windows::Devices::Enumeration::{
    DeviceInformation, DeviceInformationKind, DeviceInformationUpdate, DevicePairingKinds, DevicePairingRequestedEventArgs,
    DevicePairingResultStatus, DeviceUnpairingResultStatus, DeviceWatcher,
};
use windows::Foundation::{IReference, TypedEventHandler};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows_collections::IIterable;

use wex_core::bluetooth::{self as bt, Device, Display};

use super::log;
use super::quickhost::{CHANGED_BLUETOOTH, WM_WEX_QUICK};

/// Association endpoint protocols: classic Bluetooth and Bluetooth LE.
const PROTO_BT: &str = "{e0cbf06c-cd8b-4647-bb8a-263b43f0f974}";
const PROTO_LE: &str = "{bb7bb05e-5972-42b5-94fc-76eaa7084d49}";
const P_ADDRESS: &str = "System.Devices.Aep.DeviceAddress";
const P_COD: &str = "System.Devices.Aep.Bluetooth.Cod";
const P_APPEARANCE: &str = "System.Devices.Aep.Bluetooth.Le.Appearance";
/// A scan stops by itself after this long.
const SCAN_FOR: Duration = Duration::from_secs(60);
/// While the page is open, connection states are re-read this often.
const POLL: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, PartialEq, Default)]
pub struct BtSnapshot {
    /// The worker has looked at least once.
    pub ready: bool,
    /// There is a Bluetooth adapter.
    pub adapter: bool,
    /// Paired devices and those found nearby, as listed.
    pub devices: Vec<Device>,
    pub scanning: bool,
    /// The device a request is running for.
    pub busy: Option<String>,
    /// A PIN to compare or type, or why something failed.
    pub message: Option<String>,
    pub displays: Vec<Display>,
}

enum Cmd {
    Refresh,
    Scan(bool),
    Pair(String),
    Remove(String),
    Audio(String, bool),
    Displays,
    Project(String),
    StopProjecting(String),
    /// From the watcher.
    Found(Device),
    Lost(String),
}

pub struct Bluetooth {
    tx: Sender<Cmd>,
    state: Arc<Mutex<BtSnapshot>>,
}

/// What the worker keeps between commands.
struct Worker {
    post: Box<dyn Fn()>,
    shared: Arc<Mutex<BtSnapshot>>,
    tx: Sender<Cmd>,
    adapter: bool,
    classic: BTreeMap<String, BluetoothDevice>,
    le: BTreeMap<String, BluetoothLEDevice>,
    found: BTreeMap<String, Device>,
    watcher: Option<(DeviceWatcher, Instant)>,
    busy: Option<String>,
    message: Option<String>,
    displays: Vec<Display>,
}

fn prop<T: windows_core::RuntimeType + 'static>(info: &DeviceInformation, key: &str) -> Option<T>
where
    IReference<T>: Interface,
{
    let v: IInspectable = info.Properties().ok()?.Lookup(&HSTRING::from(key)).ok()?;
    v.cast::<IReference<T>>().ok()?.Value().ok()
}

fn parse_address(s: &str) -> u64 {
    let hex: String = s.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    u64::from_str_radix(&hex, 16).unwrap_or(0)
}

/// A device found nearby, from its association endpoint.
fn device_of(info: &DeviceInformation) -> Option<Device> {
    let id = info.Id().ok()?.to_string_lossy();
    let name = info.Name().ok()?.to_string_lossy();
    let le = id.starts_with("BluetoothLE");
    let address = prop::<HSTRING>(info, P_ADDRESS).map(|a| parse_address(&a.to_string_lossy())).unwrap_or(0);
    let kind = if le {
        prop::<u16>(info, P_APPEARANCE).map(bt::kind_from_appearance_full).unwrap_or_default()
    } else {
        prop::<u32>(info, P_COD).map(bt::kind_from_class).unwrap_or_default()
    };
    Some(Device { id, name, address, kind, paired: false, connected: false, le })
}

fn props(list: &[&str]) -> IIterable<HSTRING> {
    IIterable::from(list.iter().map(|s| HSTRING::from(*s)).collect::<Vec<_>>())
}

impl Worker {
    fn publish(&mut self) {
        let mut devices: Vec<Device> = Vec::new();
        for (id, d) in &self.classic {
            let cod = d.ClassOfDevice().and_then(|c| c.RawValue()).unwrap_or(0);
            devices.push(Device {
                id: id.clone(),
                name: d.Name().map(|n| n.to_string_lossy()).unwrap_or_default(),
                address: d.BluetoothAddress().unwrap_or(0),
                kind: bt::kind_from_class(cod),
                paired: true,
                connected: d.ConnectionStatus().ok() == Some(BluetoothConnectionStatus::Connected),
                le: false,
            });
        }
        for (id, d) in &self.le {
            let raw = d.Appearance().and_then(|a| a.RawValue()).unwrap_or(0);
            devices.push(Device {
                id: id.clone(),
                name: d.Name().map(|n| n.to_string_lossy()).unwrap_or_default(),
                address: d.BluetoothAddress().unwrap_or(0),
                kind: bt::kind_from_appearance_full(raw),
                paired: true,
                connected: d.ConnectionStatus().ok() == Some(BluetoothConnectionStatus::Connected),
                le: true,
            });
        }
        devices.extend(self.found.values().cloned());
        let snap = BtSnapshot {
            ready: true,
            adapter: self.adapter,
            devices: bt::arrange(devices),
            scanning: self.watcher.is_some(),
            busy: self.busy.clone(),
            message: self.message.clone(),
            displays: self.displays.clone(),
        };
        let changed = {
            let mut s = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            if *s != snap {
                *s = snap;
                true
            } else {
                false
            }
        };
        if changed {
            (self.post)();
        }
    }

    /// Re-read which devices are paired (the objects keep their live state).
    fn paired(&mut self) {
        self.adapter = BluetoothAdapter::GetDefaultAsync().and_then(|op| op.join()).is_ok();
        if !self.adapter {
            self.classic.clear();
            self.le.clear();
            return;
        }
        let ids = |selector: windows::core::Result<HSTRING>| -> Vec<String> {
            selector
                .and_then(|s| DeviceInformation::FindAllAsyncAqsFilter(&s))
                .and_then(|op| op.join())
                .map(|c| c.into_iter().filter_map(|i| i.Id().ok().map(|s| s.to_string_lossy())).collect())
                .unwrap_or_default()
        };
        let classic = ids(BluetoothDevice::GetDeviceSelectorFromPairingState(true));
        self.classic.retain(|k, _| classic.contains(k));
        for id in classic {
            if !self.classic.contains_key(&id) {
                if let Ok(d) = BluetoothDevice::FromIdAsync(&HSTRING::from(id.as_str())).and_then(|op| op.join()) {
                    let tx = self.tx.clone();
                    let _ = d.ConnectionStatusChanged(&TypedEventHandler::new(move |_, _| {
                        let _ = tx.send(Cmd::Refresh);
                        Ok(())
                    }));
                    self.classic.insert(id, d);
                }
            }
        }
        let le = ids(BluetoothLEDevice::GetDeviceSelectorFromPairingState(true));
        self.le.retain(|k, _| le.contains(k));
        for id in le {
            if !self.le.contains_key(&id) {
                if let Ok(d) = BluetoothLEDevice::FromIdAsync(&HSTRING::from(id.as_str())).and_then(|op| op.join()) {
                    let tx = self.tx.clone();
                    let _ = d.ConnectionStatusChanged(&TypedEventHandler::new(move |_, _| {
                        let _ = tx.send(Cmd::Refresh);
                        Ok(())
                    }));
                    self.le.insert(id, d);
                }
            }
        }
        // A device that was just paired leaves the "found" list.
        let paired: Vec<String> = self.classic.keys().chain(self.le.keys()).cloned().collect();
        self.found.retain(|k, _| !paired.contains(k));
    }

    fn start_scan(&mut self) {
        if self.watcher.is_some() || !self.adapter {
            return;
        }
        let aqs = format!(
            "(System.Devices.Aep.ProtocolId:=\"{PROTO_BT}\" OR System.Devices.Aep.ProtocolId:=\"{PROTO_LE}\") AND \
             System.Devices.Aep.IsPaired:=System.StructuredQueryType.Boolean#False"
        );
        let make = |list: &[&str]| {
            DeviceInformation::CreateWatcherWithKindAqsFilterAndAdditionalProperties(
                &HSTRING::from(aqs.as_str()),
                &props(list),
                DeviceInformationKind::AssociationEndpoint,
            )
        };
        // Older builds may not know every property: fall back to the address alone.
        let w = match make(&[P_ADDRESS, P_COD, P_APPEARANCE]).or_else(|_| make(&[P_ADDRESS])) {
            Ok(w) => w,
            Err(e) => {
                log::warn(&format!("bluetooth scan: {e}"));
                return;
            }
        };
        let tx = self.tx.clone();
        let _ = w.Added(&TypedEventHandler::<DeviceWatcher, DeviceInformation>::new(move |_, info| {
            if let Some(d) = info.as_ref().and_then(device_of) {
                let _ = tx.send(Cmd::Found(d));
            }
            Ok(())
        }));
        let tx = self.tx.clone();
        let _ = w.Removed(&TypedEventHandler::<DeviceWatcher, DeviceInformationUpdate>::new(move |_, u| {
            if let Some(id) = u.as_ref().and_then(|u| u.Id().ok()) {
                let _ = tx.send(Cmd::Lost(id.to_string_lossy()));
            }
            Ok(())
        }));
        match w.Start() {
            Ok(()) => {
                log::info("bluetooth scan started");
                self.watcher = Some((w, Instant::now()));
            }
            Err(e) => log::warn(&format!("bluetooth scan start: {e}")),
        }
    }

    fn stop_scan(&mut self) {
        if let Some((w, _)) = self.watcher.take() {
            let _ = w.Stop();
            log::info("bluetooth scan stopped");
        }
        self.found.clear();
    }

    fn pair(&mut self, id: &str) {
        let info = match DeviceInformation::CreateFromIdAsync(&HSTRING::from(id)).and_then(|op| op.join()) {
            Ok(i) => i,
            Err(e) => {
                self.message = Some(format!("Couldn't find the device ({e})"));
                return;
            }
        };
        let Ok(custom) = info.Pairing().and_then(|p| p.Custom()) else {
            self.message = Some("This device can't be paired from here".into());
            return;
        };
        // Confirming and PINs: the PIN goes on the page for the person to
        // compare with (or type on) the device.
        let shared = self.shared.clone();
        let post_target = POST_TARGET.load(std::sync::atomic::Ordering::Relaxed);
        let _ = custom.PairingRequested(&TypedEventHandler::<_, DevicePairingRequestedEventArgs>::new(move |_, args| {
            let Some(args) = args.as_ref() else { return Ok(()) };
            let kind = args.PairingKind()?;
            if kind == DevicePairingKinds::DisplayPin || kind == DevicePairingKinds::ConfirmPinMatch {
                let pin = args.Pin().map(|p| p.to_string_lossy()).unwrap_or_default();
                let text = if kind == DevicePairingKinds::DisplayPin {
                    format!("Type {pin} on the device, then press Enter")
                } else {
                    format!("Check that the device shows {pin}")
                };
                shared.lock().unwrap_or_else(|e| e.into_inner()).message = Some(text);
                post(post_target);
            }
            args.Accept()
        }));
        let kinds = DevicePairingKinds(
            DevicePairingKinds::ConfirmOnly.0 | DevicePairingKinds::DisplayPin.0 | DevicePairingKinds::ConfirmPinMatch.0,
        );
        let res = custom.PairAsync(kinds).and_then(|op| op.join()).and_then(|r| r.Status());
        log::info(&format!("bluetooth pair: {res:?}"));
        self.message = match res {
            Ok(DevicePairingResultStatus::Paired | DevicePairingResultStatus::AlreadyPaired) => None,
            Ok(s) => Some(format!("Couldn't pair ({})", pair_failure(s))),
            Err(e) => Some(format!("Couldn't pair ({e})")),
        };
        self.found.remove(id);
    }

    fn remove(&mut self, id: &str) {
        let res = DeviceInformation::CreateFromIdAsync(&HSTRING::from(id))
            .and_then(|op| op.join())
            .and_then(|i| i.Pairing())
            .and_then(|p| p.UnpairAsync())
            .and_then(|op| op.join())
            .and_then(|r| r.Status());
        log::info(&format!("bluetooth remove: {res:?}"));
        self.message = match res {
            Ok(DeviceUnpairingResultStatus::Unpaired | DeviceUnpairingResultStatus::AlreadyUnpaired) => None,
            Ok(s) => Some(format!("Couldn't remove the device (status {})", s.0)),
            Err(e) => Some(format!("Couldn't remove the device ({e})")),
        };
        self.classic.remove(id);
        self.le.remove(id);
    }

    fn audio(&mut self, id: &str, connect: bool) {
        let address = self.classic.get(id).and_then(|d| d.BluetoothAddress().ok()).unwrap_or(0);
        let hex = Device { address, ..Default::default() }.address_hex();
        let n = wex_win::audio::bluetooth_audio(&hex, connect);
        log::info(&format!("bluetooth {} {hex}: {n} audio filter(s)", if connect { "connect" } else { "disconnect" }));
        self.message = (n == 0).then(|| tr("Windows has no audio connection for this device").to_owned());
        if n > 0 {
            // The connection comes up a moment later; the status event refreshes.
            std::thread::sleep(Duration::from_millis(400));
        }
    }

    fn displays(&mut self) {
        let selector = windows::UI::ViewManagement::ProjectionManager::GetDeviceSelector();
        let found = selector.and_then(|s| DeviceInformation::FindAllAsyncAqsFilter(&s)).and_then(|op| op.join()).map(|c| {
            c.into_iter()
                .filter_map(|i| {
                    let connected = i.Pairing().and_then(|p| p.IsPaired()).unwrap_or(false);
                    Some(Display { id: i.Id().ok()?.to_string_lossy(), name: i.Name().ok()?.to_string_lossy(), connected })
                })
                .filter(|d| !d.name.trim().is_empty())
                .collect::<Vec<_>>()
        });
        match found {
            Ok(list) => self.displays = list,
            Err(e) => log::info(&format!("wireless displays unavailable: {e}")),
        }
    }

    fn project(&mut self, id: &str, on: bool) {
        let info = DeviceInformation::CreateFromIdAsync(&HSTRING::from(id)).and_then(|op| op.join());
        let pairing = info.and_then(|i| i.Pairing());
        let res = match pairing {
            Ok(p) if on => p.PairAsync().and_then(|op| op.join()).and_then(|r| r.Status()).map(|s| {
                matches!(s, DevicePairingResultStatus::Paired | DevicePairingResultStatus::AlreadyPaired).then_some(()).ok_or(s.0)
            }),
            Ok(p) => p.UnpairAsync().and_then(|op| op.join()).and_then(|r| r.Status()).map(|s| {
                matches!(s, DeviceUnpairingResultStatus::Unpaired | DeviceUnpairingResultStatus::AlreadyUnpaired).then_some(()).ok_or(s.0)
            }),
            Err(e) => Err(e),
        };
        log::info(&format!("wireless display {}: {res:?}", if on { "connect" } else { "disconnect" }));
        self.message = match res {
            Ok(Ok(())) => None,
            _ if on => Some("Couldn't connect here; try Display settings".into()),
            _ => Some("Couldn't disconnect".into()),
        };
        self.displays();
    }
}

static POST_TARGET: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

fn post(target: isize) {
    unsafe {
        let _ = PostMessageW(Some(HWND(target as *mut _)), WM_WEX_QUICK, WPARAM(CHANGED_BLUETOOTH), LPARAM(0));
    }
}

fn pair_failure(s: DevicePairingResultStatus) -> &'static str {
    match s {
        DevicePairingResultStatus::AuthenticationTimeout => "it timed out",
        DevicePairingResultStatus::AuthenticationFailure => "the PIN didn't match",
        DevicePairingResultStatus::RejectedByHandler | DevicePairingResultStatus::PairingCanceled => "cancelled",
        DevicePairingResultStatus::NoSupportedProfiles => "no supported profiles",
        DevicePairingResultStatus::ConnectionRejected => "the device refused",
        DevicePairingResultStatus::NotReadyToPair => "the device isn't ready",
        _ => "the device didn't answer",
    }
}

impl Bluetooth {
    pub fn start(notify: HWND) -> Bluetooth {
        let (tx, rx) = channel::<Cmd>();
        let state = Arc::new(Mutex::new(BtSnapshot::default()));
        let shared = state.clone();
        POST_TARGET.store(notify.0 as isize, std::sync::atomic::Ordering::Relaxed);
        let events = tx.clone();
        let target = notify.0 as isize;
        log::spawn("bluetooth", move || {
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            let mut w = Worker {
                post: Box::new(move || post(target)),
                shared,
                tx: events,
                adapter: false,
                classic: BTreeMap::new(),
                le: BTreeMap::new(),
                found: BTreeMap::new(),
                watcher: None,
                busy: None,
                message: None,
                displays: Vec::new(),
            };
            // Paired devices up front: the tile names a connected one.
            w.paired();
            w.publish();
            let mut active = false;
            loop {
                let cmd = match rx.recv_timeout(if active { POLL } else { Duration::from_secs(3600) }) {
                    Ok(c) => c,
                    Err(RecvTimeoutError::Timeout) => Cmd::Refresh,
                    Err(RecvTimeoutError::Disconnected) => break,
                };
                match cmd {
                    Cmd::Refresh => {
                        if w.watcher.as_ref().is_some_and(|(_, t)| t.elapsed() > SCAN_FOR) {
                            w.stop_scan();
                        }
                    }
                    Cmd::Scan(on) => {
                        active = on;
                        if on {
                            w.message = None;
                            w.paired();
                            w.start_scan();
                        } else {
                            w.stop_scan();
                            w.message = None;
                        }
                    }
                    Cmd::Found(d) => {
                        if !w.classic.contains_key(&d.id) && !w.le.contains_key(&d.id) {
                            w.found.insert(d.id.clone(), d);
                        }
                    }
                    Cmd::Lost(id) => {
                        w.found.remove(&id);
                    }
                    Cmd::Pair(id) | Cmd::Remove(id) | Cmd::Audio(id, _) | Cmd::Project(id) | Cmd::StopProjecting(id)
                        if w.busy.is_some() =>
                    {
                        log::info(&format!("bluetooth: busy, {id} ignored"));
                    }
                    cmd @ (Cmd::Pair(_) | Cmd::Remove(_) | Cmd::Audio(..) | Cmd::Project(_) | Cmd::StopProjecting(_)) => {
                        let id = match &cmd {
                            Cmd::Pair(id) | Cmd::Remove(id) | Cmd::Audio(id, _) | Cmd::Project(id) | Cmd::StopProjecting(id) => id.clone(),
                            _ => String::new(),
                        };
                        w.busy = Some(id.clone());
                        w.message = None;
                        w.publish();
                        match cmd {
                            Cmd::Pair(_) => w.pair(&id),
                            Cmd::Remove(_) => w.remove(&id),
                            Cmd::Audio(_, on) => w.audio(&id, on),
                            Cmd::Project(_) => w.project(&id, true),
                            Cmd::StopProjecting(_) => w.project(&id, false),
                            _ => {}
                        }
                        w.busy = None;
                        w.paired();
                    }
                    Cmd::Displays => w.displays(),
                }
                w.publish();
            }
        });
        Bluetooth { tx, state }
    }

    pub fn snapshot(&self) -> BtSnapshot {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// The Bluetooth page opened (scan nearby, keep states fresh) or closed.
    pub fn page(&self, open: bool) {
        let _ = self.tx.send(Cmd::Scan(open));
    }

    pub fn act(&self, d: &Device, action: bt::DevAction) {
        let id = d.id.clone();
        let _ = self.tx.send(match action {
            bt::DevAction::Pair => Cmd::Pair(id),
            bt::DevAction::Remove => Cmd::Remove(id),
            bt::DevAction::Connect => Cmd::Audio(id, true),
            bt::DevAction::Disconnect => Cmd::Audio(id, false),
        });
    }

    pub fn find_displays(&self) {
        let _ = self.tx.send(Cmd::Displays);
    }

    pub fn project(&self, d: &Display) {
        let _ = self.tx.send(if d.connected { Cmd::StopProjecting(d.id.clone()) } else { Cmd::Project(d.id.clone()) });
    }
}
