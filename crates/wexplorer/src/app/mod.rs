//! The Windows shell application.

mod a11y;
mod account;
mod activesetup;
mod appbarhost;
mod apphost;
mod apps;
mod archives;
mod args;
mod autohide;
mod awake;
mod bars;
mod bluetooth;
mod board;
mod boardshell;
mod brightness;
mod bubble;
mod catalog;
mod center;
mod cliphistory;
mod clippanel;
mod conflict;
mod deskicons;
mod deskitems;
mod desktop;
mod downloads;
mod dragdrop;
mod edge;
mod envrefresh;
mod exthost;
mod fileops;
mod filesearch;
mod filetool;
mod filework;
mod flyout;
mod fm;
mod fm_paint;
mod focus;
mod folder;
mod glass;
mod guards;
mod hardware;
mod http;
mod hub_paint;
mod hubdrop;
mod hubwin;
mod indicators;
mod island;
mod island_hub;
mod island_paint;
mod jumplist;
mod launch;
mod leftover;
mod livepaper;
mod log;
mod mat;
mod measure;
mod media;
mod motion;
mod notewin;
mod notify;
mod ocr;
mod openfolder;
mod osd;
mod packicons;
mod palette;
mod paths;
mod peek;
mod popup;
mod privacy;
mod props;
mod quickhost;
mod quicklook;
mod radios;
mod reg;
mod runbox;
mod selftest;
mod selftest_apps;
mod selftest_clips;
mod selftest_compat;
mod selftest_daily;
mod selftest_desk;
mod selftest_edges;
mod selftest_files;
mod selftest_m10;
mod selftest_m11;
mod selftest_m13d;
mod selftest_m15;
mod selftest_m16;
mod selftest_m17;
mod selftest_m18;
mod selftest_m19;
mod selftest_m20;
mod selftest_m21;
mod selftest_m22;
mod selftest_m23;
mod selftest_m24;
mod selftest_m31;
mod selftest_m32;
mod selftest_m33;
mod selftest_m34;
mod selftest_m35;
mod selftest_m8;
mod selftest_quick;
mod selftest_real;
mod selftest_search;
mod selftest_soak;
mod selftest_surface;
mod selftest_switch;
mod selftest_tiling;
mod selftest_tour;
mod settings;
mod settings_paint;
mod shelfwin;
mod shell;
mod shellitem;
mod shellreg;
mod slideshow;
mod snapassist;
mod snapping;
mod snip;
mod startmenu;
mod startup;
mod supervisor;
mod surface;
mod switcher;
mod sysactions;
mod sysset;
mod taskband;
mod taskbandclient;
mod taskbar;
mod taskview;
mod tbgroups;
mod tbmeters;
mod tbpop;
mod testclient;
mod themes;
mod tiler;
mod tileview;
mod toastpop;
mod touch;
mod touchpad;
mod tracker;
mod trayhost;
mod uiaclient;
mod update;
mod vdesk;
mod watch;
mod wdata;
mod weather;
mod widgets;
mod windrag;
mod winkey;
mod winkeys;
mod wintools;
mod wlan;
mod workspaces;
mod wpanel;

pub use args::Options;

pub fn main() -> u32 {
    // Before anything reads a folder from the environment (or a thread
    // starts): it must be this account's, not whoever started us.
    let foreign_env = wex_win::userenv::make_own();
    // Dates and times in Files, Properties and the conflict dialog the
    // region's way, as everywhere else.
    wex_core::files::entry::set_datetime_format(mat::short_datetime);
    let opts = match args::parse(std::env::args().skip(1)) {
        Ok(o) => o,
        Err(msg) => {
            show_usage_error(&msg);
            return 2;
        }
    };
    if opts.version {
        show_usage_error(&format!("wexplorer {}", env!("CARGO_PKG_VERSION")));
        return 0;
    }
    if opts.help {
        show_usage_error(args::USAGE);
        return 0;
    }
    if let Some((kind, dir)) = &opts.test_client {
        return testclient::run(kind, dir);
    }
    if let Some(on) = opts.register_folders {
        log::init(&paths::log_file(), "register");
        return openfolder::register_folders(on);
    }
    if let Some(path) = &opts.open {
        log::init(&paths::log_file(), "open");
        return openfolder::forward_open(path);
    }
    if let Some(page) = &opts.settings {
        log::init(&paths::log_file(), "settings");
        return openfolder::forward_settings(page);
    }
    if let Some(file) = &opts.theme {
        log::init(&paths::log_file(), "theme");
        return openfolder::forward_theme(file);
    }
    if opts.exthost {
        return exthost::host_main();
    }
    let log_path = opts.selftest.as_ref().map(|d| d.join("wexplorer.log")).unwrap_or_else(paths::log_file);
    log::init(&log_path, opts.role());
    wex_win::crash::install("wexplorer", opts.role(), crate::app::log::error);
    if let Some(how) = &opts.crash_test {
        wex_win::crash::crash_test(how);
        return 3;
    }
    crate::app::log::info(&format!("wexplorer {} starting: {:?}", env!("CARGO_PKG_VERSION"), opts));
    if let Some(was) = foreign_env {
        crate::app::log::warn(&format!("started with another account's environment ({was}); now this account's own"));
    }

    if opts.supervise() {
        supervisor::run(&opts)
    } else {
        shell::run(opts)
    }
}

fn show_usage_error(msg: &str) {
    use wex_win::util::wide;
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::{GetFileType, FILE_TYPE_DISK, FILE_TYPE_PIPE};
    use windows::Win32::System::Console::{GetStdHandle, STD_OUTPUT_HANDLE};
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONINFORMATION, MB_OK};
    // Output captured by a script (`wexplorer --version` in a pipe or to a
    // file) goes there; a message box would wait for a click nobody makes.
    let redirected = unsafe {
        GetStdHandle(STD_OUTPUT_HANDLE)
            .ok()
            .filter(|h| !h.is_invalid() && !h.0.is_null())
            .map(|h| matches!(GetFileType(h), FILE_TYPE_PIPE | FILE_TYPE_DISK))
            .unwrap_or(false)
    };
    if redirected {
        use std::io::Write;
        let mut out = std::io::stdout();
        let _ = writeln!(out, "{msg}");
        let _ = out.flush();
        return;
    }
    let text = wide(msg);
    let title = wide("wexplorer");
    unsafe {
        MessageBoxW(None, PCWSTR(text.as_ptr()), PCWSTR(title.as_ptr()), MB_OK | MB_ICONINFORMATION);
    }
}
