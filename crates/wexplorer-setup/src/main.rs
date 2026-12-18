//! wexplorer-setup: installs wexplorer on a Windows that is already running.
//!
//! Double-clicked, it shows a task dialog (install for everyone, install for
//! me, uninstall). From a script:
//!
//! ```text
//! wexplorer-setup --install [--all-users | --user] [--quiet] [--no-folders] [--sign-out]
//! wexplorer-setup --uninstall [--quiet] [--sign-out]
//! wexplorer-setup --status
//! ```
#![cfg_attr(windows, windows_subsystem = "windows")]

mod plan;

#[cfg(windows)]
mod app;

#[cfg(windows)]
fn main() {
    std::process::exit(app::main() as i32);
}

#[cfg(not(windows))]
fn main() {
    eprintln!("wexplorer-setup installs wexplorer on Windows; build it for a Windows target.");
    std::process::exit(1);
}
