//! wexplorer: a native replacement for the Windows shell.
//!
//! Usage:
//!   wexplorer                 supervisor: runs the shell and restarts it on crashes
//!   wexplorer --shell         run the shell in this process
//!   wexplorer --dev           run next to explorer.exe (does not claim the shell)
//!   wexplorer --selftest DIR  run the automated end-to-end test, write DIR\report.json
//!   wexplorer --config FILE   use FILE instead of %APPDATA%\wexplorer\config.toml
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod app;

/// Counts what Rust code holds, for the self-test's memory notes.
#[global_allocator]
static ALLOC: wex_core::perf::CountingAlloc = wex_core::perf::CountingAlloc;

#[cfg(windows)]
fn main() {
    std::process::exit(app::main() as i32);
}

#[cfg(not(windows))]
fn main() {
    eprintln!("wexplorer is a Windows shell; build it for a Windows target (e.g. x86_64-pc-windows-msvc).");
    std::process::exit(1);
}
