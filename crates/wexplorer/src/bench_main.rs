//! wex-bench: how fast a shell answers, measured from outside, the same way
//! for wexplorer and for Explorer. It presses a key and looks at the screen
//! until its pixels change (the surface's first frame on screen) and then
//! keep still (its opening over): Start (Win), Files (Win+E) and the window
//! switcher (Alt+Tab), several times each; then it adds up the memory of
//! the shell's processes. Results go to a JSON file.
//!
//!   wex-bench --shell explorer|wexplorer --out FILE.json [--runs N]

#[cfg(windows)]
mod imp {
    use std::time::{Duration, Instant};

    use wex_core::bench::{self, Runs, Seen, Step, Watch};
    use windows::core::PWSTR;
    use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::System::ProcessStatus::{EnumProcesses, GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX};
    use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
    use windows::Win32::System::Threading::{
        GetCurrentProcessId, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    use windows::Win32::UI::WindowsAndMessaging::*;

    /// The processes that draw each shell's taskbar, Start, search and
    /// flyouts. Windows' own search indexer is left out, as wexplorer's is.
    const EXPLORER: &[&str] = &["explorer.exe", "StartMenuExperienceHost.exe", "ShellExperienceHost.exe", "SearchHost.exe"];
    const WEXPLORER: &[&str] = &["wexplorer.exe"];

    /// The work area (the screen less the taskbar), copied into a picture.
    struct Screen {
        rect: RECT,
        w: i32,
        h: i32,
        screen: HDC,
        mem: HDC,
        bits: *const u32,
        _bmp: HBITMAP,
    }

    impl Screen {
        fn new() -> Screen {
            unsafe {
                let mut rect = RECT::default();
                let _ =
                    SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut rect as *mut _ as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
                let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
                let screen = GetDC(None);
                let mem = CreateCompatibleDC(Some(screen));
                let bi = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: w,
                        biHeight: -h,
                        biPlanes: 1,
                        biBitCount: 32,
                        biCompression: BI_RGB.0,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                let mut bits = std::ptr::null_mut();
                let bmp = CreateDIBSection(Some(mem), &bi, DIB_RGB_COLORS, &mut bits, None, 0).expect("a picture of the screen");
                SelectObject(mem, bmp.into());
                Screen { rect, w, h, screen, mem, bits: bits as *const u32, _bmp: bmp }
            }
        }

        /// Look at the screen now.
        fn grab(&self) -> &[u32] {
            unsafe {
                let _ = BitBlt(self.mem, 0, 0, self.w, self.h, Some(self.screen), self.rect.left, self.rect.top, SRCCOPY | CAPTUREBLT);
                let _ = GdiFlush();
                std::slice::from_raw_parts(self.bits, (self.w * self.h) as usize)
            }
        }

        /// Share of pixels (every other one, every other row) that differ.
        fn diff(&self, a: &[u32], b: &[u32]) -> f64 {
            let (w, h) = (self.w as usize, self.h as usize);
            let (mut n, mut differ) = (0usize, 0usize);
            for y in (0..h).step_by(2) {
                let row = y * w;
                for x in (0..w).step_by(2) {
                    n += 1;
                    if (a[row + x] ^ b[row + x]) & 0x00FF_FFFF != 0 {
                        differ += 1;
                    }
                }
            }
            if n == 0 {
                0.0
            } else {
                differ as f64 / n as f64
            }
        }

        /// Wait until the screen keeps still (at most 3 s); returns it.
        fn still(&self) -> Vec<u32> {
            let start = Instant::now();
            let mut last = self.grab().to_vec();
            let mut quiet = Instant::now();
            while start.elapsed() < Duration::from_secs(3) {
                std::thread::sleep(Duration::from_millis(15));
                let now = self.grab();
                if self.diff(&last, now) >= bench::CHANGED {
                    quiet = Instant::now();
                }
                last.copy_from_slice(now);
                if quiet.elapsed().as_secs_f64() * 1000.0 >= bench::QUIET_MS {
                    break;
                }
            }
            last
        }

        /// Watch the screen from `t0` (the press) until the surface settles.
        fn watch(&self, before: &[u32], t0: Instant, looks: &mut Vec<f64>) -> Option<Seen> {
            let mut last = before.to_vec();
            let mut w = Watch::default();
            loop {
                let l0 = Instant::now();
                let now = self.grab();
                looks.push(l0.elapsed().as_secs_f64() * 1000.0);
                let t = t0.elapsed().as_secs_f64() * 1000.0;
                let (vb, vl) = (self.diff(before, now), self.diff(&last, now));
                last.copy_from_slice(now);
                match w.look(t, vb, vl) {
                    Step::Waiting => std::thread::yield_now(),
                    Step::Done(s) => return Some(s),
                    Step::Nothing => return None,
                }
            }
        }
    }

    fn key(vk: VIRTUAL_KEY, up: bool) -> INPUT {
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT { wVk: vk, dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) }, ..Default::default() },
            },
        }
    }

    fn send(keys: &[INPUT]) {
        unsafe { SendInput(keys, std::mem::size_of::<INPUT>() as i32) };
    }

    fn tap(vk: VIRTUAL_KEY) {
        send(&[key(vk, false), key(vk, true)]);
    }

    fn process_name(pid: u32) -> Option<String> {
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
            let mut buf = [0u16; 520];
            let mut n = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut n).is_ok();
            let _ = CloseHandle(h);
            ok.then(|| {
                let path = String::from_utf16_lossy(&buf[..n as usize]);
                path.rsplit('\\').next().unwrap_or(&path).to_owned()
            })
        }
    }

    /// Close the window Win+E opened (the foreground one, if it is the
    /// shell's), else press Esc.
    fn close_files(shell: &[&str]) {
        unsafe {
            let fg = GetForegroundWindow();
            let mut pid = 0;
            GetWindowThreadProcessId(fg, Some(&mut pid));
            let mut class = [0u16; 128];
            let n = GetClassNameW(fg, &mut class) as usize;
            let class = String::from_utf16_lossy(&class[..n]);
            let shellish = ["Shell_TrayWnd", "Progman", "WorkerW", "WexTaskbar", "Shell_SecondaryTrayWnd"].contains(&class.as_str());
            let ours = process_name(pid).is_some_and(|p| shell.iter().any(|s| s.eq_ignore_ascii_case(&p)));
            if fg != HWND::default() && ours && !shellish {
                let _ = PostMessageW(Some(fg), WM_CLOSE, WPARAM(0), LPARAM(0));
            } else {
                tap(VK_ESCAPE);
            }
        }
    }

    /// Private memory and working set (MB) of the shell's processes in this
    /// session, by name.
    fn memory(shell: &[&str]) -> Vec<(String, usize, f64, f64)> {
        let mut pids = vec![0u32; 4096];
        let mut got = 0u32;
        unsafe {
            let _ = EnumProcesses(pids.as_mut_ptr(), (pids.len() * 4) as u32, &mut got);
        }
        pids.truncate(got as usize / 4);
        let mut session = 0;
        unsafe {
            let _ = ProcessIdToSessionId(GetCurrentProcessId(), &mut session);
        }
        let mut out: Vec<(String, usize, f64, f64)> = shell.iter().map(|n| (n.to_string(), 0, 0.0, 0.0)).collect();
        for pid in pids {
            let mut s = 0;
            if unsafe { ProcessIdToSessionId(pid, &mut s) }.is_err() || s != session {
                continue;
            }
            let Some(name) = process_name(pid) else { continue };
            let Some(row) = out.iter_mut().find(|r| r.0.eq_ignore_ascii_case(&name)) else { continue };
            unsafe {
                let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { continue };
                let mut pmc =
                    PROCESS_MEMORY_COUNTERS_EX { cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32, ..Default::default() };
                if GetProcessMemoryInfo(h, &mut pmc as *mut _ as *mut PROCESS_MEMORY_COUNTERS, pmc.cb).is_ok() {
                    row.1 += 1;
                    row.2 += pmc.PrivateUsage as f64 / (1024.0 * 1024.0);
                    row.3 += pmc.WorkingSetSize as f64 / (1024.0 * 1024.0);
                }
                let _ = CloseHandle(h);
            }
        }
        out
    }

    pub fn main() -> i32 {
        let mut args = std::env::args().skip(1);
        let (mut shell, mut out, mut runs) = (String::new(), String::new(), 11usize);
        while let Some(a) = args.next() {
            match a.as_str() {
                "--shell" => shell = args.next().unwrap_or_default(),
                "--out" => out = args.next().unwrap_or_default(),
                "--runs" => runs = args.next().and_then(|n| n.parse().ok()).unwrap_or(runs).max(2),
                _ => {
                    eprintln!("usage: wex-bench --shell explorer|wexplorer --out FILE.json [--runs N]");
                    return 2;
                }
            }
        }
        let procs = match shell.as_str() {
            "explorer" => EXPLORER,
            "wexplorer" => WEXPLORER,
            _ => {
                eprintln!("--shell is explorer or wexplorer");
                return 2;
            }
        };
        if out.is_empty() {
            eprintln!("--out FILE.json is needed");
            return 2;
        }
        let scr = Screen::new();
        // The pointer out of the way: no hover changes the screen.
        unsafe {
            let _ = SetCursorPos(scr.rect.right - 2, scr.rect.top + 2);
        }
        let mut looks = Vec::new();
        let mut json = vec![format!("\"shell\":\"{shell}\""), format!("\"screen\":\"{}x{}\"", scr.w, scr.h)];

        // Start: Win, then Esc.
        let mut start = Runs::default();
        for i in 0..runs {
            let before = scr.still();
            let t0 = Instant::now();
            tap(VK_LWIN);
            let seen = scr.watch(&before, t0, &mut looks);
            println!("start {i}: {seen:?}");
            start.seen.push(seen);
            tap(VK_ESCAPE);
        }
        json.push(format!("\"start\":{}", start.to_json()));

        // Files: Win+E, then close the window.
        let mut files = Runs::default();
        for i in 0..runs {
            let before = scr.still();
            let t0 = Instant::now();
            send(&[key(VK_LWIN, false), key(VK_E, false), key(VK_E, true), key(VK_LWIN, true)]);
            let seen = scr.watch(&before, t0, &mut looks);
            println!("files {i}: {seen:?}");
            files.seen.push(seen);
            if seen.is_some() {
                close_files(procs);
            }
        }
        json.push(format!("\"files\":{}", files.to_json()));

        // The switcher: two windows to switch between, Alt held, Tab.
        let notepads: Vec<_> = (0..2).filter_map(|_| std::process::Command::new("notepad.exe").spawn().ok()).collect();
        std::thread::sleep(Duration::from_secs(3));
        let mut switcher = Runs::default();
        for i in 0..runs {
            let before = scr.still();
            send(&[key(VK_MENU, false)]);
            let t0 = Instant::now();
            send(&[key(VK_TAB, false), key(VK_TAB, true)]);
            let seen = scr.watch(&before, t0, &mut looks);
            send(&[key(VK_MENU, true)]);
            println!("alt-tab {i}: {seen:?}");
            switcher.seen.push(seen);
        }
        json.push(format!("\"alt_tab\":{}", switcher.to_json()));
        for mut n in notepads {
            let _ = n.kill();
        }

        let mem = memory(procs);
        let (private, ws): (f64, f64) = mem.iter().fold((0.0, 0.0), |a, r| (a.0 + r.2, a.1 + r.3));
        let rows: Vec<String> = mem
            .iter()
            .map(|(n, c, p, w)| format!("{{\"name\":\"{n}\",\"count\":{c},\"private_mb\":{p:.1},\"working_set_mb\":{w:.1}}}"))
            .collect();
        json.push(format!("\"memory\":{{\"private_mb\":{private:.1},\"working_set_mb\":{ws:.1},\"processes\":[{}]}}", rows.join(",")));
        json.push(format!("\"look_ms\":{:.1}", bench::median(&looks).unwrap_or(0.0)));
        let text = format!("{{{}}}\n", json.join(","));
        print!("{text}");
        if let Err(e) = std::fs::write(&out, text) {
            eprintln!("cannot write {out}: {e}");
            return 1;
        }
        0
    }
}

#[cfg(windows)]
fn main() {
    std::process::exit(imp::main());
}

#[cfg(not(windows))]
fn main() {
    eprintln!("wex-bench measures a Windows shell; build it for a Windows target.");
    std::process::exit(1);
}
