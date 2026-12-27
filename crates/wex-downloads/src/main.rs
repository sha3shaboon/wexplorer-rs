//! wex-downloads: wexplorer's download manager. Its own program, like the
//! Task Manager: a window with its own taskbar button, which the shell's
//! island and the browser extension talk to.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod engine;

fn main() {
    #[cfg(not(windows))]
    {
        let _ = engine::unix_now;
        eprintln!("wex-downloads runs on Windows.");
    }
}
