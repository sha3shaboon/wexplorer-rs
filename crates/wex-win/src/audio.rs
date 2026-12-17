//! Master volume of the default playback device (Core Audio), with change
//! notifications posted to a window, so the shell never polls.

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
