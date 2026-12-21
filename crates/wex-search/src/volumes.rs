//! The service's indexer: every fixed NTFS volume, listed from its file table
//! in one pass (a few seconds for a million names) and then kept current
//! from its change journal twice a second.
//!
//! The index is saved in LocalSystem's own profile (which other users cannot
//! open: it holds every name on the machine). After a restart, a volume
//! whose journal is the same and still holds the next change is caught up
//! from the journal instead of listed again.

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use windows::core::PCWSTR;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Ioctl::*;
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN};
use windows::Win32::System::IO::DeviceIoControl;

use wex_core::findex::index::VolMeta;
use wex_core::findex::records::{self, Change};
use wex_core::findex::store;
use wex_win::search::Owned;
use wex_win::util::wide;

use crate::shared::{data_dir, log, Shared, Stop};

const DRIVE_FIXED: u32 = 3;
/// How often the index is saved while things change.
const SAVE_EVERY: Duration = Duration::from_secs(600);
/// How often new volumes are looked for.
const RESCAN_EVERY: Duration = Duration::from_secs(60);

struct Volume {
    letter: String,
    serial: u64,
    handle: Owned,
    vol: u16,
    listed: bool,
}

/// Fixed drives formatted NTFS: ("C:", serial).
fn fixed_ntfs() -> Vec<(String, u64)> {
    let mask = unsafe { GetLogicalDrives() };
    let mut out = Vec::new();
    for i in 0..26u8 {
        if mask & (1 << i) == 0 {
            continue;
        }
        let letter = format!("{}:", (b'A' + i) as char);
        let root = wide(&format!("{letter}\\"));
        if unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) } != DRIVE_FIXED {
            continue;
        }
        let mut serial = 0u32;
        let mut fs = [0u16; 32];
        if unsafe { GetVolumeInformationW(PCWSTR(root.as_ptr()), None, Some(&mut serial), None, None, Some(&mut fs)) }.is_ok()
            && wex_win::util::from_wide(&fs) == "NTFS"
        {
            out.push((letter, serial as u64));
        }
    }
    out
}

fn open_volume(letter: &str) -> windows::core::Result<Owned> {
    let p = wide(&format!(r"\\.\{letter}"));
    unsafe {
        CreateFileW(
            PCWSTR(p.as_ptr()),
            GENERIC_READ.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        )
    }
    .map(Owned)
}

/// The volume's change journal, made if it has none.
fn journal(h: &Owned) -> windows::core::Result<USN_JOURNAL_DATA_V0> {
    let query = || {
        let mut data = USN_JOURNAL_DATA_V0::default();
        let mut n = 0u32;
        unsafe {
            DeviceIoControl(
                h.0,
                FSCTL_QUERY_USN_JOURNAL,
                None,
                0,
                Some(&mut data as *mut _ as *mut _),
                std::mem::size_of::<USN_JOURNAL_DATA_V0>() as u32,
                Some(&mut n),
                None,
            )
        }
        .map(|_| data)
    };
    match query() {
        Err(e) if e.code() == ERROR_JOURNAL_NOT_ACTIVE.to_hresult() => {
            let create = CREATE_USN_JOURNAL_DATA { MaximumSize: 64 << 20, AllocationDelta: 16 << 20 };
            let mut n = 0u32;
            unsafe {
                DeviceIoControl(
                    h.0,
                    FSCTL_CREATE_USN_JOURNAL,
                    Some(&create as *const _ as *const _),
                    std::mem::size_of::<CREATE_USN_JOURNAL_DATA>() as u32,
                    None,
                    0,
                    Some(&mut n),
                    None,
                )
            }?;
            log(&format!("made a change journal ({e})"));
            query()
        }
        r => r,
    }
}

/// The root folder's file reference number.
fn root_key(letter: &str) -> windows::core::Result<u64> {
    let p = wide(&format!("{letter}\\"));
    let h = unsafe {
        CreateFileW(
            PCWSTR(p.as_ptr()),
            FILE_READ_ATTRIBUTES.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            None,
        )
    }
    .map(Owned)?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    unsafe { GetFileInformationByHandle(h.0, &mut info) }?;
    Ok((info.nFileIndexHigh as u64) << 32 | info.nFileIndexLow as u64)
}

fn prepare(letter: &str, serial: u64, shared: &Shared) -> windows::core::Result<Volume> {
    let handle = open_volume(letter)?;
    let jd = journal(&handle)?;
    let root = root_key(letter)?;
    let mut ix = shared.index.write().unwrap_or_else(|e| e.into_inner());
    let vol = ix.add_volume(letter, root);
    let meta = ix.meta(vol);
    // What was saved still lines up with the journal: catch up from it.
    let listed =
        meta.usn != 0 && meta.serial == serial && meta.journal == jd.UsnJournalID && meta.usn >= jd.FirstUsn && meta.usn <= jd.NextUsn;
    if !listed {
        ix.clear_volume(vol);
    }
    log(&format!("{letter}: serial {serial:08x}, journal {:x}, {}", jd.UsnJournalID, if listed { "catching up" } else { "to be listed" }));
    Ok(Volume { letter: letter.to_owned(), serial, handle, vol, listed })
}

/// A buffer for the volume calls (8-byte aligned).
fn buffer() -> Vec<u64> {
    vec![0u64; 128 * 1024]
}

fn bytes(buf: &[u64], n: u32) -> &[u8] {
    let all = unsafe { std::slice::from_raw_parts(buf.as_ptr() as *const u8, buf.len() * 8) };
    &all[..(n as usize).min(all.len())]
}

/// List every name in the volume's file table.
fn list(v: &mut Volume, shared: &Shared, stop: &Stop) -> windows::core::Result<()> {
    let t0 = Instant::now();
    let jd = journal(&v.handle)?;
    shared.index.write().unwrap_or_else(|e| e.into_inner()).clear_volume(v.vol);
    let mut med = MFT_ENUM_DATA_V0 { StartFileReferenceNumber: 0, LowUsn: 0, HighUsn: jd.NextUsn };
    let mut buf = buffer();
    let mut count = 0usize;
    let result = loop {
        if stop.is_set() {
            break Ok(());
        }
        let mut n = 0u32;
        let r = unsafe {
            DeviceIoControl(
                v.handle.0,
                FSCTL_ENUM_USN_DATA,
                Some(&med as *const _ as *const _),
                std::mem::size_of::<MFT_ENUM_DATA_V0>() as u32,
                Some(buf.as_mut_ptr() as *mut _),
                (buf.len() * 8) as u32,
                Some(&mut n),
                None,
            )
        };
        match r {
            Ok(()) => {}
            Err(e) if e.code() == ERROR_HANDLE_EOF.to_hresult() => break Ok(()),
            Err(e) => break Err(e),
        }
        let b = bytes(&buf, n);
        if b.len() <= 8 {
            break Ok(());
        }
        let next = u64::from_le_bytes(b[..8].try_into().unwrap_or_default());
        let recs = records::parse_usn(&b[8..]);
        count += recs.len();
        {
            let mut ix = shared.index.write().unwrap_or_else(|e| e.into_inner());
            for r in &recs {
                ix.upsert(v.vol, r.frn, r.parent, &r.name, r.dir());
            }
        }
        med.StartFileReferenceNumber = next;
    };
    result?;
    if stop.is_set() {
        return Ok(());
    }
    shared
        .index
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .set_meta(v.vol, VolMeta { serial: v.serial, journal: jd.UsnJournalID, usn: jd.NextUsn });
    v.listed = true;
    log(&format!("{}: listed {count} names in {:.1} s", v.letter, t0.elapsed().as_secs_f64()));
    Ok(())
}

/// Apply what the journal holds since last time. `Ok(true)` if anything changed.
fn follow(v: &mut Volume, shared: &Shared, buf: &mut [u64]) -> windows::core::Result<bool> {
    let mut changed = false;
    loop {
        let meta = shared.index.read().unwrap_or_else(|e| e.into_inner()).meta(v.vol);
        let rd = READ_USN_JOURNAL_DATA_V0 {
            StartUsn: meta.usn,
            ReasonMask: u32::MAX,
            ReturnOnlyOnClose: 0,
            Timeout: 0,
            BytesToWaitFor: 0,
            UsnJournalID: meta.journal,
        };
        let mut n = 0u32;
        unsafe {
            DeviceIoControl(
                v.handle.0,
                FSCTL_READ_USN_JOURNAL,
                Some(&rd as *const _ as *const _),
                std::mem::size_of::<READ_USN_JOURNAL_DATA_V0>() as u32,
                Some(buf.as_mut_ptr() as *mut _),
                (buf.len() * 8) as u32,
                Some(&mut n),
                None,
            )
        }?;
        let b = bytes(buf, n);
        if b.len() < 8 {
            return Ok(changed);
        }
        let next = i64::from_le_bytes(b[..8].try_into().unwrap_or_default());
        let recs = records::parse_usn(&b[8..]);
        let mut ix = shared.index.write().unwrap_or_else(|e| e.into_inner());
        for r in &recs {
            match records::change_of(r) {
                Change::Upsert { frn, parent, name, dir } => ix.upsert(v.vol, frn, parent, &name, dir),
                Change::Remove { frn } => ix.remove(v.vol, frn),
                Change::Nothing => {}
            }
        }
        ix.set_meta(v.vol, VolMeta { usn: next, ..meta });
        changed |= !recs.is_empty();
        if recs.is_empty() || next == meta.usn {
            return Ok(changed);
        }
    }
}

fn save(shared: &Shared) {
    let t0 = Instant::now();
    let path = data_dir().join("index.bin");
    let tmp = path.with_extension("tmp");
    let bytes = {
        let mut ix = shared.index.write().unwrap_or_else(|e| e.into_inner());
        ix.maybe_compact();
        store::save(&ix)
    };
    let ok = std::fs::write(&tmp, &bytes).and_then(|_| std::fs::rename(&tmp, &path));
    match ok {
        Ok(()) => log(&format!("saved {} KB in {:.0} ms", bytes.len() / 1024, t0.elapsed().as_secs_f64() * 1000.0)),
        Err(e) => log(&format!("cannot save {}: {e}", path.display())),
    }
}

/// Index until `stop`.
pub fn run(shared: Arc<Shared>, stop: Arc<Stop>) {
    // Gently, all the time: background priority for this thread's processor
    // and disk use, so catching up on a burst of changes (a big extraction)
    // never takes time from what is on screen. Searches are answered on
    // other threads, at normal priority.
    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
    }
    let path = data_dir().join("index.bin");
    if let Ok(b) = std::fs::read(&path) {
        match store::load(&b) {
            Some(ix) => {
                log(&format!("loaded {} names from {}", ix.len(), path.display()));
                *shared.index.write().unwrap_or_else(|e| e.into_inner()) = ix;
            }
            None => log("the saved index is unreadable; listing again"),
        }
    }
    let mut vols: Vec<Volume> = Vec::new();
    let mut buf = buffer();
    let mut dirty = false;
    let mut last_save = Instant::now();
    let mut last_scan: Option<Instant> = None;
    loop {
        if last_scan.is_none_or(|t| t.elapsed() > RESCAN_EVERY) {
            last_scan = Some(Instant::now());
            for (letter, serial) in fixed_ntfs() {
                if vols.iter().any(|v| v.letter == letter) {
                    continue;
                }
                match prepare(&letter, serial, &shared) {
                    Ok(v) => vols.push(v),
                    Err(e) => log(&format!("{letter}: cannot index: {}", e.message())),
                }
            }
        }
        for v in vols.iter_mut().filter(|v| !v.listed) {
            if let Err(e) = list(v, &shared, &stop) {
                log(&format!("{}: cannot list: {}", v.letter, e.message()));
            }
            dirty = true;
        }
        let ready = vols.iter().all(|v| v.listed);
        if ready && !shared.ready.swap(true, Ordering::AcqRel) {
            log(&format!("ready: {} names", shared.index.read().unwrap_or_else(|e| e.into_inner()).len()));
            save(&shared);
            last_save = Instant::now();
            dirty = false;
        }
        for v in vols.iter_mut().filter(|v| v.listed) {
            match follow(v, &shared, &mut buf) {
                Ok(c) => dirty |= c,
                Err(e) => {
                    // A new or wrapped-around journal: list the volume again.
                    log(&format!("{}: journal: {}; listing again", v.letter, e.message()));
                    v.listed = false;
                    shared.ready.store(false, Ordering::Release);
                }
            }
        }
        if dirty && last_save.elapsed() > SAVE_EVERY {
            save(&shared);
            last_save = Instant::now();
            dirty = false;
        }
        if stop.wait(Duration::from_millis(500)) {
            break;
        }
    }
    if dirty {
        save(&shared);
    }
}
