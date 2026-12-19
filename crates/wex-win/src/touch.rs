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
    InjectSyntheticPointerInput, POINTER_FLAGS, POINTER_FLAG_DOWN, POINTER_FLAG_INCONTACT, POINTER_FLAG_INRANGE, POINTER_FLAG_PRIMARY,
    POINTER_FLAG_UP, POINTER_FLAG_UPDATE, POINTER_INFO, POINTER_TOUCH_INFO,
};
use windows::Win32::UI::WindowsAndMessaging::{PT_TOUCH, TOUCH_MASK_CONTACTAREA};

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
}

impl Drop for Finger {
    fn drop(&mut self) {
        if self.down {
            let _ = self.up();
        }
        unsafe { DestroySyntheticPointerDevice(self.device) };
    }
}
