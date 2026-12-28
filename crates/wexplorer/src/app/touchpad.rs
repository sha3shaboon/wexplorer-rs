//! Three- and four-finger touchpad gestures, which Explorer answered.
//!
//! The controller reads every precision touchpad's own reports as raw
//! input (HID usage page 0x0D, usage 0x05, even while another app is in
//! front); each finger's position comes out of the report with the HID
//! parser, and [`wex_core::gestures`] turns the fingers into swipes and
//! taps. Two-finger scrolling and pointing stay Windows' and the apps'.

use std::collections::HashMap;
use std::time::Instant;

use windows::Win32::Devices::HumanInterfaceDevice::{
    HidP_GetCaps, HidP_GetUsageValue, HidP_GetUsages, HidP_GetValueCaps, HidP_Input, HIDP_CAPS, HIDP_STATUS_SUCCESS, HIDP_VALUE_CAPS,
    PHIDP_PREPARSED_DATA,
};
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM};
use windows::Win32::UI::Input::{
    GetRawInputData, GetRawInputDeviceInfoW, RegisterRawInputDevices, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER, RIDEV_INPUTSINK,
    RIDI_PREPARSEDDATA, RID_INPUT, RIM_TYPEHID,
};

use wex_core::gestures::{Action, Contact, Frames, Gesture, Recognizer, Reported};
use wex_core::keys::DesktopKey;

use super::shell::Shell;
use super::{log, tracker, winkey};

const PAGE_DIGITIZER: u16 = 0x0D;
const USAGE_TOUCHPAD: u16 = 0x05;
const USAGE_TIP: u16 = 0x42;
const USAGE_CONTACT_ID: u16 = 0x51;
const USAGE_CONTACT_COUNT: u16 = 0x54;
const PAGE_DESKTOP: u16 = 0x01;
const USAGE_X: u16 = 0x30;
const USAGE_Y: u16 = 0x31;
/// No frame for this long: the fingers' lift was missed, start afresh.
const QUIET_MS: u64 = 250;

/// Ask for every precision touchpad's reports, in front or not.
pub fn register(controller: HWND) {
    let dev = RAWINPUTDEVICE { usUsagePage: PAGE_DIGITIZER, usUsage: USAGE_TOUCHPAD, dwFlags: RIDEV_INPUTSINK, hwndTarget: controller };
    match unsafe { RegisterRawInputDevices(&[dev], std::mem::size_of::<RAWINPUTDEVICE>() as u32) } {
        Ok(()) => log::info("touchpad: gestures listening"),
        Err(e) => log::warn(&format!("touchpad: no raw input: {e}")),
    }
}

/// One finger's place in a report: its link collection and the range of
/// its X and Y.
#[derive(Debug, Clone, Copy)]
struct Slot {
    link: u16,
    x: (i32, i32),
    y: (i32, i32),
}

struct Device {
    preparsed: Vec<u8>,
    slots: Vec<Slot>,
    /// The link collection holding the contact count.
    count_link: u16,
    /// Y units to pad widths, from X's range (both axes share a unit).
    y_scale: f32,
    frames: Frames,
}

impl Device {
    fn open(handle: HANDLE) -> Option<Device> {
        let mut size = 0u32;
        unsafe { GetRawInputDeviceInfoW(Some(handle), RIDI_PREPARSEDDATA, None, &mut size) };
        if size == 0 {
            return None;
        }
        let mut preparsed = vec![0u8; size as usize];
        let got = unsafe { GetRawInputDeviceInfoW(Some(handle), RIDI_PREPARSEDDATA, Some(preparsed.as_mut_ptr().cast()), &mut size) };
        if got == u32::MAX || got == 0 {
            return None;
        }
        let pp = PHIDP_PREPARSED_DATA(preparsed.as_ptr() as isize);
        let mut caps = HIDP_CAPS::default();
        if unsafe { HidP_GetCaps(pp, &mut caps) } != HIDP_STATUS_SUCCESS {
            return None;
        }
        let mut n = caps.NumberInputValueCaps;
        let mut vcs = vec![HIDP_VALUE_CAPS::default(); n as usize];
        if n == 0 || unsafe { HidP_GetValueCaps(HidP_Input, vcs.as_mut_ptr(), &mut n, pp) } != HIDP_STATUS_SUCCESS {
            return None;
        }
        vcs.truncate(n as usize);
        let usage = |v: &HIDP_VALUE_CAPS| unsafe {
            if v.IsRange != 0 {
                v.Anonymous.Range.UsageMin
            } else {
                v.Anonymous.NotRange.Usage
            }
        };
        // Physical size when the device says it, else its logical units.
        let range = |v: &HIDP_VALUE_CAPS| {
            let (lo, hi) = (v.LogicalMin, v.LogicalMax);
            let phys = (v.PhysicalMax - v.PhysicalMin) as f32;
            (lo, hi, if phys > 0.0 { phys } else { (hi - lo) as f32 })
        };
        let mut xs: HashMap<u16, (i32, i32, f32)> = HashMap::new();
        let mut ys: HashMap<u16, (i32, i32, f32)> = HashMap::new();
        let mut count_link = None;
        for v in &vcs {
            match (v.UsagePage, usage(v)) {
                (PAGE_DESKTOP, USAGE_X) => {
                    xs.insert(v.LinkCollection, range(v));
                }
                (PAGE_DESKTOP, USAGE_Y) => {
                    ys.insert(v.LinkCollection, range(v));
                }
                (PAGE_DIGITIZER, USAGE_CONTACT_COUNT) => count_link = Some(v.LinkCollection),
                _ => {}
            }
        }
        let mut slots: Vec<Slot> = xs
            .iter()
            .filter_map(|(&link, &(x0, x1, _))| ys.get(&link).map(|&(y0, y1, _)| Slot { link, x: (x0, x1), y: (y0, y1) }))
            .collect();
        slots.sort_by_key(|s| s.link);
        let first = slots.first()?;
        let (_, _, wx) = xs[&first.link];
        let (_, _, hy) = ys[&first.link];
        let (xr, yr) = ((first.x.1 - first.x.0).max(1) as f32, (first.y.1 - first.y.0).max(1) as f32);
        // Pad height over width, then Y's units into widths.
        let aspect = hy / wx.max(1.0);
        log::info(&format!("touchpad: {} finger slots, aspect {aspect:.2}", slots.len()));
        Some(Device { preparsed, slots, count_link: count_link.unwrap_or(0), y_scale: aspect * xr / yr, frames: Frames::default() })
    }

    /// One report: the fingers in it, and the frame's contact count.
    fn read(&self, report: &mut [u8]) -> (usize, Vec<Reported>) {
        let pp = PHIDP_PREPARSED_DATA(self.preparsed.as_ptr() as isize);
        let value = |page: u16, link: u16, usage: u16, report: &[u8]| {
            let mut v = 0u32;
            (unsafe { HidP_GetUsageValue(HidP_Input, page, Some(link), usage, &mut v, pp, report) } == HIDP_STATUS_SUCCESS).then_some(v)
        };
        let count = value(PAGE_DIGITIZER, self.count_link, USAGE_CONTACT_COUNT, report).unwrap_or(0) as usize;
        let mut out = Vec::new();
        for s in &self.slots {
            let (Some(x), Some(y)) = (value(PAGE_DESKTOP, s.link, USAGE_X, report), value(PAGE_DESKTOP, s.link, USAGE_Y, report)) else {
                continue;
            };
            let id = value(PAGE_DIGITIZER, s.link, USAGE_CONTACT_ID, report).unwrap_or(s.link as u32);
            let mut buttons = [0u16; 8];
            let mut len = buttons.len() as u32;
            let ok = unsafe { HidP_GetUsages(HidP_Input, PAGE_DIGITIZER, Some(s.link), buttons.as_mut_ptr(), &mut len, pp, report) }
                == HIDP_STATUS_SUCCESS;
            let tip = ok && buttons[..len as usize].contains(&USAGE_TIP);
            let xr = (s.x.1 - s.x.0).max(1) as f32;
            let contact = Contact {
                id,
                x: (x as i32 - s.x.0) as f32 / xr,
                y: (y as i32 - s.y.0) as f32 / (s.y.1 - s.y.0).max(1) as f32 * self.y_scale,
            };
            out.push(Reported { contact, tip });
        }
        (count, out)
    }
}

/// The touchpads seen so far and the gesture in progress.
pub struct Touchpad {
    devices: HashMap<isize, Option<Device>>,
    rec: Recognizer,
    epoch: Instant,
    last_ms: u64,
}

impl Default for Touchpad {
    fn default() -> Self {
        Touchpad { devices: HashMap::new(), rec: Recognizer::default(), epoch: Instant::now(), last_ms: 0 }
    }
}

impl Touchpad {
    /// WM_INPUT: a gesture, once the fingers make one.
    fn input(&mut self, lp: LPARAM) -> Option<Gesture> {
        let raw = HRAWINPUT(lp.0 as *mut _);
        let header = std::mem::size_of::<RAWINPUTHEADER>() as u32;
        let mut size = 0u32;
        unsafe { GetRawInputData(raw, RID_INPUT, None, &mut size, header) };
        if size == 0 {
            return None;
        }
        // u64s keep the buffer aligned for RAWINPUT.
        let mut buf = vec![0u64; (size as usize).div_ceil(8)];
        if unsafe { GetRawInputData(raw, RID_INPUT, Some(buf.as_mut_ptr().cast()), &mut size, header) } == u32::MAX {
            return None;
        }
        let ri = unsafe { &*(buf.as_ptr() as *const RAWINPUT) };
        if ri.header.dwType != RIM_TYPEHID.0 {
            return None;
        }
        let key = ri.header.hDevice.0 as isize;
        let dev = self.devices.entry(key).or_insert_with(|| Device::open(ri.header.hDevice)).as_mut()?;
        let hid = unsafe { ri.data.hid };
        let (each, n) = (hid.dwSizeHid as usize, hid.dwCount as usize);
        let start = unsafe { std::ptr::addr_of!(ri.data.hid.bRawData) as *const u8 };
        let end = buf.as_ptr() as usize + buf.len() * 8;
        if each == 0 || start as usize + each * n > end {
            return None;
        }
        let now = self.epoch.elapsed().as_millis() as u64;
        if now.saturating_sub(self.last_ms) > QUIET_MS {
            self.rec.reset();
        }
        self.last_ms = now;
        let mut found = None;
        for i in 0..n {
            let mut report = unsafe { std::slice::from_raw_parts(start.add(i * each), each) }.to_vec();
            let (count, fingers) = dev.read(&mut report);
            if let Some(frame) = dev.frames.report(count, &fingers) {
                found = found.or(self.rec.frame(now, &frame));
            }
        }
        found
    }
}

impl Shell {
    /// WM_INPUT on the controller.
    pub fn touchpad_input(&mut self, lp: LPARAM) {
        if !self.cfg.gestures.enabled {
            return;
        }
        if let Some(g) = self.touchpad.input(lp) {
            let action = self.cfg.gestures.action(g);
            log::info(&format!("touchpad: {} fingers {:?}: {action:?}", g.fingers, g.kind));
            self.gesture_action(action);
        }
    }

    /// Fingers as a touchpad would report them (the self-test's touchpad):
    /// the gesture found, after doing what it is set to.
    pub fn touchpad_frames(&mut self, frames: &[(u64, Vec<wex_core::gestures::Contact>)]) -> Option<wex_core::gestures::Gesture> {
        self.touchpad.rec.reset();
        let g = frames.iter().find_map(|(t, f)| self.touchpad.rec.frame(*t, f))?;
        if self.cfg.gestures.enabled {
            self.gesture_action(self.cfg.gestures.action(g));
        }
        Some(g)
    }

    pub fn gesture_action(&mut self, action: Action) {
        use windows::Win32::UI::Input::KeyboardAndMouse::*;
        match action {
            Action::Nothing => {}
            Action::TaskView => self.toggle_task_view(),
            Action::ShowDesktop => self.toggle_show_desktop(),
            Action::NextApp | Action::PreviousApp => self.switch_app(action == Action::NextApp),
            Action::NextDesktop => self.desktop_key(DesktopKey::Right),
            Action::PreviousDesktop => self.desktop_key(DesktopKey::Left),
            Action::Search => self.show_start(true),
            Action::Start => {
                if !self.hide_start() {
                    self.show_start(false);
                }
            }
            Action::Notifications => self.toggle_center(),
            // As the keyboard's own keys: what the hook does with them, the OSD.
            Action::PlayPause => winkey::press_key(VK_MEDIA_PLAY_PAUSE.0 as u32),
            Action::NextTrack => winkey::press_key(VK_MEDIA_NEXT_TRACK.0 as u32),
            Action::PreviousTrack => winkey::press_key(VK_MEDIA_PREV_TRACK.0 as u32),
            Action::VolumeUp => winkey::press_key(VK_VOLUME_UP.0 as u32),
            Action::VolumeDown => winkey::press_key(VK_VOLUME_DOWN.0 as u32),
        }
    }

    /// The window used before this one (`next`), or the least recently
    /// used one, so that swiping back and forth goes through them all.
    fn switch_app(&mut self, next: bool) {
        let z: Vec<_> = tracker::enumerate(self.own_pid).into_iter().map(tracker::id_of).collect();
        let ids = self.mru.sort(&z);
        let pick = if next { ids.get(1) } else { ids.last().filter(|_| ids.len() > 1) };
        if let Some(&id) = pick {
            self.activate_window(id);
        }
    }
}
