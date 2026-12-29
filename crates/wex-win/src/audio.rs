//! Master volume of the default playback device (Core Audio), with change
//! notifications posted to a window, so the shell never polls. Also the
//! list of playback devices, and switching the default one.

use windows::core::{implement, Result, GUID, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, PROPERTYKEY, WPARAM};
use windows::Win32::Media::Audio::Endpoints::{IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl};
use windows::Win32::Media::Audio::{
    eConsole, eMultimedia, eRender, EDataFlow, ERole, IMMDeviceEnumerator, IMMNotificationClient, IMMNotificationClient_Impl,
    MMDeviceEnumerator, AUDIO_VOLUME_NOTIFICATION_DATA, DEVICE_STATE,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

/// Our own changes carry this context, so their echo can be told apart.
pub const OWN_CONTEXT: GUID = GUID::from_u128(0x7765_7870_6c6f_7265_7200_0000_0000_0001);

/// `wParam` of the posted message.
pub const CHANGED_VOLUME: usize = 1;
pub const CHANGED_DEVICE: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VolumeState {
    /// 0.0 ..= 1.0
    pub level: f32,
    pub muted: bool,
}

#[implement(IAudioEndpointVolumeCallback)]
struct VolumeCallback {
    hwnd: isize,
    msg: u32,
}

impl IAudioEndpointVolumeCallback_Impl for VolumeCallback_Impl {
    fn OnNotify(&self, _data: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        post(self.hwnd, self.msg, CHANGED_VOLUME);
        Ok(())
    }
}

#[implement(IMMNotificationClient)]
struct DeviceCallback {
    hwnd: isize,
    msg: u32,
}

impl IMMNotificationClient_Impl for DeviceCallback_Impl {
    fn OnDeviceStateChanged(&self, _id: &PCWSTR, _state: DEVICE_STATE) -> Result<()> {
        post(self.hwnd, self.msg, CHANGED_DEVICE);
        Ok(())
    }
    fn OnDeviceAdded(&self, _id: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn OnDeviceRemoved(&self, _id: &PCWSTR) -> Result<()> {
        post(self.hwnd, self.msg, CHANGED_DEVICE);
        Ok(())
    }
    fn OnDefaultDeviceChanged(&self, flow: EDataFlow, role: ERole, _id: &PCWSTR) -> Result<()> {
        if flow == eRender && (role == eConsole || role == eMultimedia) {
            post(self.hwnd, self.msg, CHANGED_DEVICE);
        }
        Ok(())
    }
    fn OnPropertyValueChanged(&self, _id: &PCWSTR, _key: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

fn post(hwnd: isize, msg: u32, what: usize) {
    unsafe {
        let _ = PostMessageW(Some(HWND(hwnd as *mut _)), msg, WPARAM(what), LPARAM(0));
    }
}

pub struct Audio {
    enumerator: IMMDeviceEnumerator,
    device_cb: IMMNotificationClient,
    endpoint: Option<(IAudioEndpointVolume, IAudioEndpointVolumeCallback)>,
    hwnd: isize,
    msg: u32,
}

impl Audio {
    /// Start watching. Changes are posted to `hwnd` as `msg` with
    /// `CHANGED_VOLUME` or `CHANGED_DEVICE` in wParam (call [`Audio::reattach`]
    /// on the latter).
    pub fn new(hwnd: HWND, msg: u32) -> Result<Audio> {
        unsafe {
            let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER)?;
            let device_cb: IMMNotificationClient = DeviceCallback { hwnd: hwnd.0 as isize, msg }.into();
            enumerator.RegisterEndpointNotificationCallback(&device_cb)?;
            let mut a = Audio { enumerator, device_cb, endpoint: None, hwnd: hwnd.0 as isize, msg };
            a.reattach();
            Ok(a)
        }
    }

    /// Follow the current default playback device.
    pub fn reattach(&mut self) {
        if let Some((ep, cb)) = self.endpoint.take() {
            unsafe {
                let _ = ep.UnregisterControlChangeNotify(&cb);
            }
        }
        self.endpoint = unsafe {
            (|| -> Result<_> {
                let dev = self.enumerator.GetDefaultAudioEndpoint(eRender, eConsole)?;
                let ep: IAudioEndpointVolume = dev.Activate(CLSCTX_ALL, None)?;
                let cb: IAudioEndpointVolumeCallback = VolumeCallback { hwnd: self.hwnd, msg: self.msg }.into();
                ep.RegisterControlChangeNotify(&cb)?;
                Ok((ep, cb))
            })()
            .ok()
        };
    }

    /// `None` when there is no playback device.
    pub fn state(&self) -> Option<VolumeState> {
        let (ep, _) = self.endpoint.as_ref()?;
        unsafe {
            let level = ep.GetMasterVolumeLevelScalar().ok()?;
            let muted = ep.GetMute().ok()?.as_bool();
            Some(VolumeState { level: level.clamp(0.0, 1.0), muted })
        }
    }

    pub fn set_level(&self, level: f32) {
        if let Some((ep, _)) = &self.endpoint {
            unsafe {
                let _ = ep.SetMasterVolumeLevelScalar(level.clamp(0.0, 1.0), &OWN_CONTEXT);
                // Raising the volume unmutes, like the Windows flyout.
                if level > 0.0 && ep.GetMute().map(|m| m.as_bool()).unwrap_or(false) {
                    let _ = ep.SetMute(false, &OWN_CONTEXT);
                }
            }
        }
    }

    pub fn set_muted(&self, muted: bool) {
        if let Some((ep, _)) = &self.endpoint {
            unsafe {
                let _ = ep.SetMute(muted, &OWN_CONTEXT);
            }
        }
    }
}

impl Drop for Audio {
    fn drop(&mut self) {
        unsafe {
            if let Some((ep, cb)) = self.endpoint.take() {
                let _ = ep.UnregisterControlChangeNotify(&cb);
            }
            let _ = self.enumerator.UnregisterEndpointNotificationCallback(&self.device_cb);
        }
    }
}

/// A playback device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Output {
    pub id: String,
    pub name: String,
    pub default: bool,
}

const PKEY_DEVICE_FRIENDLY_NAME: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 14 };

/// Active playback devices, the default one marked.
pub fn outputs() -> Vec<Output> {
    use windows::Win32::Media::Audio::DEVICE_STATE_ACTIVE;
    use windows::Win32::System::Com::STGM_READ;
    let run = || -> Result<Vec<Output>> {
        unsafe {
            let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER)?;
            let default_id = en
                .GetDefaultAudioEndpoint(eRender, eConsole)
                .and_then(|d| d.GetId())
                .map(|p| p.to_string().unwrap_or_default())
                .unwrap_or_default();
            let list = en.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
            let mut out = Vec::new();
            for i in 0..list.GetCount()? {
                let dev = list.Item(i)?;
                let id_p = dev.GetId()?;
                let id = id_p.to_string().unwrap_or_default();
                windows::Win32::System::Com::CoTaskMemFree(Some(id_p.0 as *const _));
                let name = dev
                    .OpenPropertyStore(STGM_READ)
                    .and_then(|ps| ps.GetValue(&PKEY_DEVICE_FRIENDLY_NAME))
                    .map(|v| v.to_string())
                    .unwrap_or_else(|_| "Speakers".to_owned());
                out.push(Output { default: id == default_id, id, name });
            }
            Ok(out)
        }
    };
    run().unwrap_or_default()
}

/// Connect (`true`) or disconnect a paired Bluetooth audio device, found by
/// its address (twelve lowercase hex digits): Windows' own one-shot
/// reconnect and disconnect properties on the device's audio filters (what
/// the Sound settings' Connect button does). Returns how many filters took
/// the request; 0 means no endpoint belongs to that address.
pub fn bluetooth_audio(address_hex: &str, connect: bool) -> usize {
    use windows::Win32::Media::Audio::{eAll, IDeviceTopology, DEVICE_STATEMASK_ALL};
    use windows::Win32::Media::KernelStreaming::{
        IKsControl, KSPROPSETID_BtAudio, KSIDENTIFIER, KSPROPERTY_ONESHOT_DISCONNECT, KSPROPERTY_ONESHOT_RECONNECT, KSPROPERTY_TYPE_GET,
    };
    let want = address_hex.to_lowercase();
    let run = || -> Result<usize> {
        unsafe {
            let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER)?;
            let list = en.EnumAudioEndpoints(eAll, windows::Win32::Media::Audio::DEVICE_STATE(DEVICE_STATEMASK_ALL))?;
            let mut filters: Vec<String> = Vec::new();
            for i in 0..list.GetCount()? {
                let Ok(dev) = list.Item(i) else { continue };
                let Ok(topo) = dev.Activate::<IDeviceTopology>(CLSCTX_ALL, None) else { continue };
                let Ok(conn) = topo.GetConnector(0) else { continue };
                let Ok(p) = conn.GetDeviceIdConnectedTo() else { continue };
                let id = p.to_string().unwrap_or_default();
                windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as *const _));
                let lower = id.to_lowercase();
                let bluetooth = ["bthenum", "bthhfenum", "bthleenum"].iter().any(|b| lower.contains(b));
                if bluetooth && lower.contains(&want) && !filters.contains(&id) {
                    filters.push(id);
                }
            }
            let mut done = 0;
            for id in filters {
                let wide: Vec<u16> = id.encode_utf16().chain(Some(0)).collect();
                let Ok(dev) = en.GetDevice(PCWSTR(wide.as_ptr())) else { continue };
                let Ok(ks) = dev.Activate::<IKsControl>(CLSCTX_ALL, None) else { continue };
                let mut prop = KSIDENTIFIER::default();
                prop.Anonymous.Anonymous.Set = KSPROPSETID_BtAudio;
                prop.Anonymous.Anonymous.Id =
                    if connect { KSPROPERTY_ONESHOT_RECONNECT.0 as u32 } else { KSPROPERTY_ONESHOT_DISCONNECT.0 as u32 };
                prop.Anonymous.Anonymous.Flags = KSPROPERTY_TYPE_GET;
                let mut returned = 0u32;
                if ks.KsProperty(&prop, std::mem::size_of::<KSIDENTIFIER>() as u32, std::ptr::null_mut(), 0, &mut returned).is_ok() {
                    done += 1;
                }
            }
            Ok(done)
        }
    };
    run().unwrap_or(0)
}

#[allow(non_snake_case, dead_code)]
mod policy {
    use std::ffi::c_void;
    use windows::core::{interface, IUnknown, HRESULT, PCWSTR};

    pub const CLSID_POLICY_CONFIG: windows::core::GUID = windows::core::GUID::from_u128(0x870AF99C_171D_4F9E_AF0D_E63DF40C2BC9);

    /// Windows 7 and later (undocumented; what Windows' sound settings use).
    #[interface("F8679F50-850A-41CF-9C72-430F290290C8")]
    pub unsafe trait IPolicyConfig: IUnknown {
        pub fn GetMixFormat(&self, id: PCWSTR, fmt: *mut *mut c_void) -> HRESULT;
        pub fn GetDeviceFormat(&self, id: PCWSTR, default: i32, fmt: *mut *mut c_void) -> HRESULT;
        pub fn ResetDeviceFormat(&self, id: PCWSTR) -> HRESULT;
        pub fn SetDeviceFormat(&self, id: PCWSTR, endpoint: *mut c_void, mix: *mut c_void) -> HRESULT;
        pub fn GetProcessingPeriod(&self, id: PCWSTR, default: i32, a: *mut i64, b: *mut i64) -> HRESULT;
        pub fn SetProcessingPeriod(&self, id: PCWSTR, a: *mut i64) -> HRESULT;
        pub fn GetShareMode(&self, id: PCWSTR, mode: *mut c_void) -> HRESULT;
        pub fn SetShareMode(&self, id: PCWSTR, mode: *mut c_void) -> HRESULT;
        pub fn GetPropertyValue(&self, id: PCWSTR, fx: i32, key: *const c_void, v: *mut c_void) -> HRESULT;
        pub fn SetPropertyValue(&self, id: PCWSTR, fx: i32, key: *const c_void, v: *mut c_void) -> HRESULT;
        pub fn SetDefaultEndpoint(&self, id: PCWSTR, role: i32) -> HRESULT;
        pub fn SetEndpointVisibility(&self, id: PCWSTR, visible: i32) -> HRESULT;
    }
}

/// The start-up check of output switching (M26): `IPolicyConfig` is made
/// and answers a harmless read (the default output's mix format) with a
/// sensible format. Nothing is changed.
pub fn probe_output_switching() -> std::result::Result<String, String> {
    use windows::Win32::Media::Audio::WAVEFORMATEX;
    unsafe {
        let pc = CoCreateInstance::<_, policy::IPolicyConfig>(&policy::CLSID_POLICY_CONFIG, None, CLSCTX_ALL)
            .map_err(|e| format!("the policy interface is gone: {e}"))?;
        let Some(default) = outputs().into_iter().find(|o| o.default) else {
            return Ok("answers; no sound output to read".into());
        };
        let w: Vec<u16> = default.id.encode_utf16().chain(std::iter::once(0)).collect();
        let mut fmt: *mut core::ffi::c_void = std::ptr::null_mut();
        pc.GetMixFormat(PCWSTR(w.as_ptr()), &mut fmt).ok().map_err(|e| format!("it did not answer a read: {e}"))?;
        if fmt.is_null() {
            return Err("it answered a read with nothing".into());
        }
        let f = &*(fmt as *const WAVEFORMATEX);
        let (ch, rate) = (f.nChannels, f.nSamplesPerSec);
        windows::Win32::System::Com::CoTaskMemFree(Some(fmt as *const _));
        if !(1..=32).contains(&ch) || !(8_000..=768_000).contains(&rate) {
            return Err(format!("it answered a read with nonsense ({ch} channels at {rate} Hz)"));
        }
        Ok(format!("answers ({ch} channels at {rate} Hz)"))
    }
}

/// Make `id` the default playback device for every role.
pub fn set_default_output(id: &str) -> bool {
    let w: Vec<u16> = id.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let Ok(pc) = CoCreateInstance::<_, policy::IPolicyConfig>(&policy::CLSID_POLICY_CONFIG, None, CLSCTX_ALL) else { return false };
        // eConsole, eMultimedia, eCommunications.
        (0..3).all(|role| pc.SetDefaultEndpoint(PCWSTR(w.as_ptr()), role).is_ok())
    }
}

/// How loud the default output is right now (its peak, 0 to 1), for
/// visuals that move with the music. Opened lazily, and again after the
/// output device changes or fails.
#[derive(Default)]
pub struct PeakMeter {
    meter: Option<windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation>,
    failed_at: Option<std::time::Instant>,
}

impl PeakMeter {
    pub fn peak(&mut self) -> f32 {
        if self.meter.is_none() {
            // Not more often than every few seconds when there is no device.
            if self.failed_at.is_some_and(|t| t.elapsed().as_secs() < 5) {
                return 0.0;
            }
            self.meter = unsafe {
                CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER)
                    .and_then(|e| e.GetDefaultAudioEndpoint(eRender, eMultimedia))
                    .and_then(|d| d.Activate(CLSCTX_ALL, None))
                    .ok()
            };
            if self.meter.is_none() {
                self.failed_at = Some(std::time::Instant::now());
                return 0.0;
            }
        }
        match self.meter.as_ref().map(|m| unsafe { m.GetPeakValue() }) {
            Some(Ok(v)) => v.clamp(0.0, 1.0),
            _ => {
                self.meter = None;
                self.failed_at = Some(std::time::Instant::now());
                0.0
            }
        }
    }

    /// Open the device again (the default output changed).
    pub fn reset(&mut self) {
        self.meter = None;
        self.failed_at = None;
    }
}
