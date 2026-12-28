//! Store apps and Windows' own modern apps (Settings, Calculator, Photos,
//! the Store…) are started and windowed by the "immersive shell", which
//! explorer.exe normally hosts. Without it their activation fails
//! (0x80040900) or the app hangs on its splash screen.
//!
//! Windows 11 (24H2 and later) ships that component as a program of its
//! own, `ShellAppRuntime.exe`, so it can run without explorer.exe. In shell
//! mode we start it before claiming the shell and leave it the system's
//! shell window, which it insists on owning; our desktop, taskbar and
//! everything else stay ours. If it dies it is started again.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, WAIT_OBJECT_0, WPARAM};
use windows::Win32::System::Threading::{
    GetProcessId, OpenProcess, TerminateProcess, WaitForSingleObject, INFINITE, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
};
use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetShellWindow, GetSystemMetrics, GetWindowThreadProcessId, PostMessageW, SM_SHUTTINGDOWN, SW_HIDE, WM_APP,
};

use wex_win::util::wide;

use super::log;

/// Posted to the controller when the host process ends (`wParam` = its pid).
pub const WM_WEX_APPHOST_EXIT: u32 = WM_APP + 22;
/// Polls until the host owns the shell window.
pub const TIMER_APPHOST: usize = 10;

const EXE: &str = "ShellAppRuntime.exe";
/// How long the host may take to own the shell window before we take it.
const READY_LIMIT: Duration = Duration::from_secs(10);
/// Restarts allowed per minute before giving up on the host.
const MAX_RESTARTS: usize = 3;

/// The host's path, when this Windows has one.
pub fn exe_path() -> Option<PathBuf> {
    let root = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    let p = root.join("System32").join(EXE);
    p.is_file().then_some(p)
}

fn window_pid(hwnd: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid
}

/// True when `hwnd` belongs to the host.
pub fn is_host_window(hwnd: HWND) -> bool {
    !hwnd.is_invalid()
        && wex_win::icons::window_exe(hwnd).map(|p| p.rsplit(['\\', '/']).next().unwrap_or(&p).eq_ignore_ascii_case(EXE)).unwrap_or(false)
}

/// The host's pid when it owns the shell window.
pub fn shell_owner() -> Option<u32> {
    let shell = unsafe { GetShellWindow() };
    is_host_window(shell).then(|| window_pid(shell))
}

/// Stop the host, so that explorer.exe can become the shell again.
pub fn stop() {
    let mut pids: Vec<u32> = Vec::new();
    let progman = unsafe { FindWindowW(w!("Progman"), PCWSTR::null()) }.unwrap_or_default();
    for hwnd in [unsafe { GetShellWindow() }, progman] {
        if is_host_window(hwnd) {
            let pid = window_pid(hwnd);
            if !pids.contains(&pid) {
                pids.push(pid);
            }
        }
    }
    for pid in pids {
        log::info(&format!("stopping {EXE} (pid {pid})"));
        unsafe {
            if let Ok(h) = OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, false, pid) {
                let _ = TerminateProcess(h, 0);
                let _ = WaitForSingleObject(h, 3000);
                let _ = CloseHandle(h);
            }
        }
    }
}

/// Start the host hidden; its pid.
fn spawn(path: &Path) -> Option<u32> {
    let file = wide(&path.display().to_string());
    let dir = wide(&path.parent().map(|p| p.display().to_string()).unwrap_or_default());
    let mut sei = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_FLAG_NO_UI,
        lpFile: PCWSTR(file.as_ptr()),
        lpDirectory: PCWSTR(dir.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    unsafe {
        if let Err(e) = ShellExecuteExW(&mut sei) {
            log::warn(&format!("{EXE} failed to start: {e}"));
            return None;
        }
        if sei.hProcess.is_invalid() {
            return None;
        }
        let pid = GetProcessId(sei.hProcess);
        let _ = CloseHandle(sei.hProcess);
        Some(pid)
    }
}

/// Tell `notify` when process `pid` ends.
fn watch(pid: u32, notify: HWND) {
    let notify = notify.0 as isize;
    log::spawn("apphost", move || unsafe {
        let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) else { return };
        let r = WaitForSingleObject(h, INFINITE);
        let _ = CloseHandle(h);
        if r == WAIT_OBJECT_0 {
            let _ = PostMessageW(Some(HWND(notify as *mut _)), WM_WEX_APPHOST_EXIT, WPARAM(pid as usize), LPARAM(0));
        }
    });
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// Started; waiting for it to own the shell window.
    Starting(Instant),
    /// It owns the shell window: Store apps work.
    Ready,
    /// Not available or gave up: we own the shell window ourselves.
    Off,
}

pub struct AppHost {
    path: Option<PathBuf>,
    pub pid: u32,
    pub state: State,
    restarts: Vec<Instant>,
    /// How long it took to own the shell window, for the log and the self-test.
    pub ready_ms: Option<f64>,
    pub note: String,
}

impl AppHost {
    /// In shell mode, before any of our windows claim the shell: reuse a
    /// host that already owns the shell window, or start one.
    pub fn begin(enabled: bool) -> AppHost {
        let mut h = AppHost { path: exe_path(), pid: 0, state: State::Off, restarts: Vec::new(), ready_ms: None, note: String::new() };
        if !enabled {
            h.note = "turned off in the config".into();
        } else if let Some(pid) = shell_owner() {
            log::info(&format!("{EXE} (pid {pid}) already hosts Store apps"));
            h.pid = pid;
            h.state = State::Ready;
            h.ready_ms = Some(0.0);
        } else if h.path.is_none() {
            h.note = format!(
                "no {EXE} on this Windows (it needs Windows 11 24H2 or later): Store apps and Settings cannot start without explorer.exe"
            );
            log::warn(&h.note);
        } else if !unsafe { GetShellWindow() }.is_invalid() {
            h.note = "another program owns the shell window".into();
            log::warn(&format!("not starting {EXE}: {}", h.note));
        } else {
            h.start();
        }
        h
    }

    /// No host (dev mode: explorer.exe hosts Store apps).
    pub fn off(note: &str) -> AppHost {
        AppHost { path: None, pid: 0, state: State::Off, restarts: Vec::new(), ready_ms: None, note: note.into() }
    }

    fn start(&mut self) {
        let Some(path) = self.path.clone() else { return };
        // Starting a process takes 50-150 ms: not in front of our first frame.
        // If it fails, the poll gives up after READY_LIMIT and we take the shell window.
        self.pid = 0;
        self.state = State::Starting(Instant::now());
        log::spawn("apphost", move || {
            use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
            // ShellExecuteEx wants COM on its thread.
            let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
            if let Some(pid) = spawn(&path) {
                log::info(&format!("started {EXE} (pid {pid}) to host Store apps"));
            }
        });
    }

    /// Whether we must own the shell window ourselves.
    pub fn we_own_shell(&self) -> bool {
        self.state == State::Off
    }

    /// Once the controller exists: watch the process and poll until ready.
    pub fn attach(&self, controller: HWND) {
        if self.pid != 0 && self.state == State::Ready {
            watch(self.pid, controller);
        }
        if matches!(self.state, State::Starting(_)) {
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::SetTimer(Some(controller), TIMER_APPHOST, 100, None);
            }
        }
    }

    /// The poll timer. Returns true when we have to claim the shell window
    /// ourselves after all (the host never took it).
    pub fn tick(&mut self, controller: HWND) -> bool {
        let State::Starting(t0) = self.state else {
            self.kill_timer(controller);
            return false;
        };
        if let Some(pid) = shell_owner() {
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            log::info(&format!("{EXE} (pid {pid}) hosts Store apps; ready in {ms:.0} ms"));
            self.pid = pid;
            self.state = State::Ready;
            self.ready_ms = Some(ms);
            self.kill_timer(controller);
            watch(pid, controller);
            return false;
        }
        if t0.elapsed() > READY_LIMIT {
            self.note = format!("{EXE} did not take the shell window within {} s", READY_LIMIT.as_secs());
            log::warn(&self.note);
            self.state = State::Off;
            self.kill_timer(controller);
            return true;
        }
        false
    }

    fn kill_timer(&self, controller: HWND) {
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::KillTimer(Some(controller), TIMER_APPHOST);
        }
    }

    /// The host process ended. Start it again unless it keeps dying; returns
    /// true when we have to claim the shell window ourselves instead.
    pub fn exited(&mut self, pid: u32, controller: HWND) -> bool {
        if pid != self.pid || self.state == State::Off {
            return false;
        }
        if unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) } != 0 {
            return false;
        }
        let now = Instant::now();
        self.restarts.retain(|t| now.duration_since(*t) < Duration::from_secs(60));
        if self.restarts.len() >= MAX_RESTARTS {
            self.note = format!("{EXE} stopped {MAX_RESTARTS} times in a minute; not starting it again");
            log::warn(&self.note);
            self.state = State::Off;
            return true;
        }
        self.restarts.push(now);
        log::warn(&format!("{EXE} (pid {pid}) stopped; starting it again"));
        self.start();
        if self.state == State::Off {
            return true;
        }
        self.attach(controller);
        false
    }
}
