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
        std::thread::sleep(std::time::Duration::from_millis(ms));
        self.up()
    }

    /// Drag from one point to another in `steps` moves, `step_ms` apart,
    /// and lift (fast enough, a flick).
    pub fn drag(&mut self, from: (i32, i32), to: (i32, i32), steps: u32, step_ms: u64) -> Result<()> {
        self.down(from.0, from.1)?;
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
    use windows::Win32::UI::Input::{GetCurrentInputMessageSource, IMDT_MOUSE, IMDT_PEN, IMDT_TOUCH, IMDT_TOUCHPAD, INPUT_MESSAGE_SOURCE};
    let mut src = INPUT_MESSAGE_SOURCE::default();
    if unsafe { GetCurrentInputMessageSource(&mut src) }.is_ok() {
        match src.deviceType {
            IMDT_TOUCH | IMDT_PEN => return false,
            IMDT_MOUSE | IMDT_TOUCHPAD => return true,
            _ => {}
        }
    }
    let mut c = POINT::default();
    unsafe { windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut c) }.is_ok_and(|_| (c.x, c.y) == screen)
}
