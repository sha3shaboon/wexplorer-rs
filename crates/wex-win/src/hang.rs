//! Where a stuck UI thread is. The window procedures mark themselves busy
//! ([`Busy`]); a watcher thread ([`watch`]) notices when one has been
//! busy with no message handled for a while, and logs that thread's
//! stack (module!function+offset, with the source line when the .pdb is
//! next to the program), so a hang on a test machine or a user's PC says
//! where it is instead of only that it happened.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

static DEPTH: AtomicU32 = AtomicU32::new(0);
/// Milliseconds since [`start`] at the last message in or out.
static LAST: AtomicU64 = AtomicU64::new(0);
static UI_THREAD: AtomicU32 = AtomicU32::new(0);

fn start() -> Instant {
    static T: OnceLock<Instant> = OnceLock::new();
    *T.get_or_init(Instant::now)
}

fn now_ms() -> u64 {
    start().elapsed().as_millis() as u64
}

/// Held while a message is handled.
pub struct Busy(());

impl Busy {
    pub fn enter() -> Busy {
        DEPTH.fetch_add(1, Ordering::Relaxed);
        LAST.store(now_ms(), Ordering::Relaxed);
        Busy(())
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        DEPTH.fetch_sub(1, Ordering::Relaxed);
        LAST.store(now_ms(), Ordering::Relaxed);
    }
}

/// Watch the calling (UI) thread: when it has been inside a message for
/// `after` with no other message handled, `log` gets its stack (and again
/// if it stays stuck four times as long).
pub fn watch(after: Duration, log: fn(&str)) {
    UI_THREAD.store(unsafe { windows::Win32::System::Threading::GetCurrentThreadId() }, Ordering::Relaxed);
    let _ = start();
    let limit = after.as_millis() as u64;
    let _ = std::thread::Builder::new().name("hang-watch".into()).spawn(move || {
        let mut reported: Option<(u64, u32)> = None;
        loop {
            std::thread::sleep(Duration::from_secs(2));
            let last = LAST.load(Ordering::Relaxed);
            let stuck = now_ms().saturating_sub(last);
            if DEPTH.load(Ordering::Relaxed) == 0 || stuck < limit {
                continue;
            }
            let times = match reported {
                Some((at, n)) if at == last => {
                    if n >= 2 || stuck < limit * 4 {
                        continue;
                    }
                    n + 1
                }
                _ => 1,
            };
            reported = Some((last, times));
            let frames = stack_of(UI_THREAD.load(Ordering::Relaxed));
            log(&format!(
                "the UI thread has been busy for {:.1} s without handling another message; its stack:\n  {}",
                stuck as f64 / 1000.0,
                if frames.is_empty() { "(not available)".to_owned() } else { frames.join("\n  ") }
            ));
        }
    });
}

/// The stack of thread `tid` in this process, innermost first.
#[cfg(target_arch = "x86_64")]
pub fn stack_of(tid: u32) -> Vec<String> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::Debug::{
        GetThreadContext, RtlLookupFunctionEntry, RtlVirtualUnwind, CONTEXT, CONTEXT_FULL_AMD64, UNW_FLAG_NHANDLER,
    };
    use windows::Win32::System::Threading::{
        OpenThread, ResumeThread, SuspendThread, THREAD_GET_CONTEXT, THREAD_QUERY_INFORMATION, THREAD_SUSPEND_RESUME,
    };

    #[repr(C, align(16))]
    struct Aligned(CONTEXT);

    const MAX: usize = 48;
    let mut pcs = [0u64; MAX];
    let mut n = 0;
    unsafe {
        let Ok(h) = OpenThread(THREAD_SUSPEND_RESUME | THREAD_GET_CONTEXT | THREAD_QUERY_INFORMATION, false, tid) else {
            return Vec::new();
        };
        if SuspendThread(h) == u32::MAX {
            let _ = CloseHandle(h);
            return Vec::new();
        }
        // Nothing that allocates or takes a lock until it runs again.
        let mut c: Aligned = std::mem::zeroed();
        c.0.ContextFlags = CONTEXT_FULL_AMD64;
        if GetThreadContext(h, &mut c.0).is_ok() {
            while n < MAX && c.0.Rip != 0 {
                let pc = c.0.Rip;
                pcs[n] = pc;
                n += 1;
                let mut base = 0u64;
                let f = RtlLookupFunctionEntry(pc, &mut base, None);
                if f.is_null() {
                    // A leaf function: the return address is on top.
                    if c.0.Rsp == 0 {
                        break;
                    }
                    c.0.Rip = *(c.0.Rsp as *const u64);
                    c.0.Rsp += 8;
                } else {
                    let mut data = std::ptr::null_mut();
                    let mut frame = 0u64;
                    RtlVirtualUnwind(UNW_FLAG_NHANDLER, base, pc, f, &mut c.0, &mut data, &mut frame, None);
                }
            }
        }
        ResumeThread(h);
        let _ = CloseHandle(h);
    }
    pcs[..n].iter().map(|pc| describe(*pc)).collect()
}

#[cfg(not(target_arch = "x86_64"))]
pub fn stack_of(_tid: u32) -> Vec<String> {
    Vec::new()
}

/// `module!function+0x12 (file:line)`, as much of it as is known.
#[cfg(target_arch = "x86_64")]
fn describe(pc: u64) -> String {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::HMODULE;
    use windows::Win32::System::Diagnostics::Debug::{
        SymFromAddrW, SymGetLineFromAddrW64, SymInitializeW, SymSetOptions, IMAGEHLP_LINEW64, SYMBOL_INFOW, SYMOPT_DEFERRED_LOADS,
        SYMOPT_LOAD_LINES, SYMOPT_UNDNAME,
    };
    use windows::Win32::System::LibraryLoader::{
        GetModuleFileNameW, GetModuleHandleExW, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
    };
    use windows::Win32::System::Threading::GetCurrentProcess;

    static SYMBOLS: OnceLock<bool> = OnceLock::new();
    let process = unsafe { GetCurrentProcess() };
    let ready = *SYMBOLS.get_or_init(|| unsafe {
        SymSetOptions(SYMOPT_UNDNAME | SYMOPT_DEFERRED_LOADS | SYMOPT_LOAD_LINES);
        SymInitializeW(process, PCWSTR::null(), true).is_ok()
    });
    let mut module = String::from("?");
    let mut base = 0u64;
    unsafe {
        let mut m = HMODULE::default();
        if GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            PCWSTR(pc as *const u16),
            &mut m,
        )
        .is_ok()
        {
            base = m.0 as u64;
            let mut buf = [0u16; 260];
            let len = GetModuleFileNameW(Some(m), &mut buf) as usize;
            let path = String::from_utf16_lossy(&buf[..len]);
            module = path.rsplit('\\').next().unwrap_or(&path).to_owned();
        }
    }
    if ready {
        // SYMBOL_INFOW with room for a long name after it.
        #[repr(C)]
        struct Named {
            info: SYMBOL_INFOW,
            name: [u16; 512],
        }
        unsafe {
            let mut s: Named = std::mem::zeroed();
            s.info.SizeOfStruct = std::mem::size_of::<SYMBOL_INFOW>() as u32;
            s.info.MaxNameLen = 512;
            let mut off = 0u64;
            if SymFromAddrW(process, pc, Some(&mut off), &mut s.info).is_ok() {
                let len = (s.info.NameLen as usize).min(512);
                let name = String::from_utf16_lossy(std::slice::from_raw_parts(s.info.Name.as_ptr(), len));
                let mut line: IMAGEHLP_LINEW64 = std::mem::zeroed();
                line.SizeOfStruct = std::mem::size_of::<IMAGEHLP_LINEW64>() as u32;
                let mut disp = 0u32;
                let at = if SymGetLineFromAddrW64(process, pc, &mut disp, &mut line).is_ok() && !line.FileName.is_null() {
                    let file = line.FileName.to_string().unwrap_or_default();
                    let short = file.rsplit(['\\', '/']).next().unwrap_or(&file).to_owned();
                    format!(" ({short}:{})", line.LineNumber)
                } else {
                    String::new()
                };
                return format!("{module}!{name}+0x{off:x}{at}");
            }
        }
    }
    if base != 0 {
        format!("{module}+0x{:x}", pc - base)
    } else {
        format!("0x{pc:x}")
    }
}
