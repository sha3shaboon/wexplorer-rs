//! Screenshots (Win+Shift+S, Print Screen) and screen recording
//! (Win+Shift+R).

use super::log;
use super::shell::Shell;

impl Shell {
    pub fn start_screenshot(&mut self) {
        log::info("screenshot: not yet");
    }

    pub fn toggle_recording(&mut self) {
        log::info("screen recording: not yet");
    }
}
