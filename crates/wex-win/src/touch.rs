//! Touch input: synthetic touches for the self-test (a real finger's
//! messages come to the windows as `WM_POINTER*`, and, unhandled, as mouse
//! messages too).

use windows::core::Result;
use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::UI::Controls::{
    CreateSyntheticPointerDevice, DestroySyntheticPointerDevice, HSYNTHETICPOINTERDEVICE, POINTER_FEEDBACK_DEFAULT, POINTER_TYPE_INFO,
    POINTER_TYPE_INFO_0,
};
use windows::Win32::UI::Input::Pointer::{
    GetPointerType, InjectSyntheticPointerInput, POINTER_FLAGS, POINTER_FLAG_DOWN, POINTER_FLAG_INCONTACT, POINTER_FLAG_INRANGE,
    POINTER_FLAG_PRIMARY, POINTER_FLAG_UP, POINTER_FLAG_UPDATE, POINTER_INFO, POINTER_TOUCH_INFO,
};
use windows::Win32::UI::WindowsAndMessaging::{POINTER_INPUT_TYPE, PT_TOUCH, TOUCH_MASK_CONTACTAREA};

/// A pretend touch screen with one finger.
pub struct Finger {
    device: HSYNTHETICPOINTERDEVICE,
    at: POINT,
    down: bool,
}

impl Finger {
    pub fn new() -> Result<Finger> {
        let device = unsafe { CreateSyntheticPointerDevice(PT_TOUCH, 1, POINTER_FEEDBACK_DEFAULT)? };
        Ok(Finger { device, at: POINT::default(), down: false })
    }

    fn send(&mut self, x: i32, y: i32, flags: POINTER_FLAGS) -> Result<()> {
        self.at = POINT { x, y };
        let touch = POINTER_TOUCH_INFO {
            pointerInfo: POINTER_INFO {
                pointerType: PT_TOUCH,
                pointerId: 0,
                pointerFlags: flags | POINTER_FLAG_PRIMARY,
                ptPixelLocation: self.at,
                ..Default::default()
            },
            touchMask: TOUCH_MASK_CONTACTAREA,
            rcContact: RECT { left: x - 2, top: y - 2, right: x + 2, bottom: y + 2 },
            ..Default::default()
        };
        let info = POINTER_TYPE_INFO { r#type: PT_TOUCH, Anonymous: POINTER_TYPE_INFO_0 { touchInfo: touch } };
        unsafe { InjectSyntheticPointerInput(self.device, &[info]) }
    }

    /// Put the finger down at (x, y) screen pixels.
    pub fn down(&mut self, x: i32, y: i32) -> Result<()> {
        self.down = true;
        self.send(x, y, POINTER_FLAG_DOWN | POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT)
    }

    /// Move it (still touching) to (x, y).
    pub fn move_to(&mut self, x: i32, y: i32) -> Result<()> {
        self.send(x, y, POINTER_FLAG_UPDATE | POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT)
    }

    /// Lift it where it is.
    pub fn up(&mut self) -> Result<()> {
        self.down = false;
        let (x, y) = (self.at.x, self.at.y);
        self.send(x, y, POINTER_FLAG_UP)
    }

    /// A quick tap at (x, y).
    pub fn tap(&mut self, x: i32, y: i32) -> Result<()> {
        self.down(x, y)?;
        std::thread::sleep(std::time::Duration::from_millis(40));
        self.up()
    }

    /// Hold still at (x, y) for `ms`, then lift: a long press.
    pub fn hold(&mut self, x: i32, y: i32, ms: u64) -> Result<()> {
        self.down(x, y)?;
        // A contact left without updates is cancelled: keep it alive, still.
        let start = std::time::Instant::now();
        while start.elapsed().as_millis() < ms as u128 {
            std::thread::sleep(std::time::Duration::from_millis(30));
            self.move_to(x, y)?;
        }
        self.up()
    }

    /// Drag from one point to another in `steps` moves, `step_ms` apart,
    /// and lift (fast enough, a flick).
    pub fn drag(&mut self, from: (i32, i32), to: (i32, i32), steps: u32, step_ms: u64) -> Result<()> {
        self.down(from.0, from.1)?;
        // Rest a moment first, as a finger does: Windows targets a contact
        // as it lands, and one that is already moving can be dropped.
        for _ in 0..2 {
            std::thread::sleep(std::time::Duration::from_millis(30));
            self.move_to(from.0, from.1)?;
        }
        let steps = steps.max(1);
        for k in 1..=steps {
            std::thread::sleep(std::time::Duration::from_millis(step_ms));
            let f = k as f32 / steps as f32;
            let x = from.0 + ((to.0 - from.0) as f32 * f).round() as i32;
            let y = from.1 + ((to.1 - from.1) as f32 * f).round() as i32;
            self.move_to(x, y)?;
        }
        self.up()
    }
}

/// A gesture played by its own finger on another thread, so the windows
/// read it as it happens (as a real finger), not all at once afterwards.
#[derive(Debug, Clone, Copy)]
pub enum Play {
    Drag { from: (i32, i32), to: (i32, i32), steps: u32, step_ms: u64 },
    Hold { at: (i32, i32), ms: u64 },
}

/// Played on its own thread; the result says how long the gesture took
/// (or why it failed).
pub fn play(gesture: Play) -> std::thread::JoinHandle<std::result::Result<String, String>> {
    std::thread::spawn(move || {
        let mut f = Finger::new().map_err(|e| e.to_string())?;
        let start = std::time::Instant::now();
        let r = match gesture {
            Play::Drag { from, to, steps, step_ms } => f.drag(from, to, steps, step_ms),
            Play::Hold { at, ms } => f.hold(at.0, at.1, ms),
        };
        r.map_err(|e| e.to_string())?;
        Ok(format!("played in {} ms", start.elapsed().as_millis()))
    })
}

/// The pointer a `WM_POINTER*` message is about (its id, from the low word
/// of `wParam`) is a finger on a touch screen (not a pen, nor the mouse).
pub fn is_touch(pointer_id: u32) -> bool {
    let mut t = POINTER_INPUT_TYPE::default();
    unsafe { GetPointerType(pointer_id, &mut t).is_ok() && t == PT_TOUCH }
}

impl Drop for Finger {
    fn drop(&mut self) {
        if self.down {
            let _ = self.up();
        }
        unsafe { DestroySyntheticPointerDevice(self.device) };
    }
}

/// The input being handled now (a hit test at `screen`, in pixels) comes
/// from the mouse, not a finger or a pen. When Windows does not say, the
/// mouse is assumed if the cursor is right there.
pub fn input_from_mouse(screen: (i32, i32)) -> bool {
    input_source(screen).0
}

/// [`input_from_mouse`], and how it was decided (for the log).
pub fn input_source(screen: (i32, i32)) -> (bool, &'static str) {
    use windows::Win32::UI::Input::{GetCurrentInputMessageSource, IMDT_MOUSE, IMDT_PEN, IMDT_TOUCH, IMDT_TOUCHPAD, INPUT_MESSAGE_SOURCE};
    let mut src = INPUT_MESSAGE_SOURCE::default();
    if unsafe { GetCurrentInputMessageSource(&mut src) }.is_ok() {
        match src.deviceType {
            IMDT_TOUCH => return (false, "touch"),
            IMDT_PEN => return (false, "pen"),
            IMDT_MOUSE => return (true, "mouse"),
            IMDT_TOUCHPAD => return (true, "touchpad"),
            _ => {}
        }
    }
    let mut c = POINT::default();
    let at_cursor = unsafe { windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut c) }.is_ok_and(|_| (c.x, c.y) == screen);
    (at_cursor, if at_cursor { "unknown, at the cursor" } else { "unknown, away from the cursor" })
}

/// The touch keyboard is on screen (its frame has a size).
pub fn keyboard_shown() -> bool {
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
    use windows::Win32::UI::Shell::{FrameworkInputPane, IFrameworkInputPane};
    unsafe {
        let Ok(pane) = CoCreateInstance::<_, IFrameworkInputPane>(&FrameworkInputPane, None, CLSCTX_ALL) else { return false };
        pane.Location().is_ok_and(|r| r.right > r.left && r.bottom > r.top)
    }
}

fn tabtip_exe() -> std::path::PathBuf {
    let common = std::env::var("CommonProgramW6432")
        .or_else(|_| std::env::var("CommonProgramFiles"))
        .unwrap_or_else(|_| r"C:\Program Files\Common Files".into());
    std::path::Path::new(&common).join(r"microsoft shared\ink\TabTip.exe")
}

/// The start-up check of the touch keyboard (M26), without opening it:
/// `TabTip.exe` is there and the invocation class is registered.
pub fn probe_keyboard() -> std::result::Result<String, String> {
    let exe = tabtip_exe();
    if !exe.exists() {
        return Err(format!("{} is not on this Windows", exe.display()));
    }
    let key = r"CLSID\{4CE576FA-83DC-4F88-951C-9D0782B4E376}";
    let wide: Vec<u16> = key.encode_utf16().chain(Some(0)).collect();
    let mut h = windows::Win32::System::Registry::HKEY::default();
    let found = unsafe {
        windows::Win32::System::Registry::RegOpenKeyExW(
            windows::Win32::System::Registry::HKEY_CLASSES_ROOT,
            windows::core::PCWSTR(wide.as_ptr()),
            Some(0),
            windows::Win32::System::Registry::KEY_READ,
            &mut h,
        )
    };
    if found.is_err() {
        return Err("its invocation class is not registered".into());
    }
    unsafe {
        let _ = windows::Win32::System::Registry::RegCloseKey(h);
    }
    Ok("TabTip and its invocation class are there".into())
}

/// Bring up the touch keyboard (Windows' own, `TabTip`), if it is not up.
pub fn show_keyboard() -> Result<()> {
    use windows::core::{GUID, HRESULT, PCWSTR};
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_HANDLER, CLSCTX_LOCAL_SERVER};
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, GetDesktopWindow};
    if keyboard_shown() {
        return Ok(());
    }
    // Its host must be running for the invocation interface to answer.
    let running = unsafe { FindWindowW(windows::core::w!("IPTip_Main_Window"), PCWSTR::null()) }.is_ok_and(|h| !h.is_invalid());
    if !running {
        let _ = std::process::Command::new(tabtip_exe()).spawn();
        std::thread::sleep(std::time::Duration::from_millis(150));
    }
    // ITipInvocation (undocumented, stable since Windows 8): Toggle(HWND).
    const CLSID_UIHOSTNOLAUNCH: GUID = GUID::from_u128(0x4ce576fa_83dc_4f88_951c_9d0782b4e376);
    const IID_ITIPINVOCATION: GUID = GUID::from_u128(0x37c994e7_432b_4834_a2f7_dce1f13b834b);
    unsafe {
        let unk: windows::core::IUnknown = CoCreateInstance(&CLSID_UIHOSTNOLAUNCH, None, CLSCTX_INPROC_HANDLER | CLSCTX_LOCAL_SERVER)?;
        let mut tip: *mut core::ffi::c_void = std::ptr::null_mut();
        windows::core::Interface::query(&unk, &IID_ITIPINVOCATION, &mut tip).ok()?;
        type Toggle = unsafe extern "system" fn(*mut core::ffi::c_void, windows::Win32::Foundation::HWND) -> HRESULT;
        type Release = unsafe extern "system" fn(*mut core::ffi::c_void) -> u32;
        let vtbl = *(tip as *const *const usize);
        let toggle: Toggle = std::mem::transmute(*vtbl.add(3));
        let release: Release = std::mem::transmute(*vtbl.add(2));
        let r = toggle(tip, GetDesktopWindow());
        release(tip);
        r.ok()
    }
}
