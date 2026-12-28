//! The system's performance numbers (Task Manager's performance page, the
//! system monitor widget): processor, memory, disks, network and GPUs.
//! Disks and GPUs come from performance counters (PDH), the rest from
//! direct calls.

use std::collections::HashMap;

use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE};
use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, GetDiskFreeSpaceExW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::Ioctl::*;
use windows::Win32::System::Performance::*;
use windows::Win32::System::ProcessStatus::{GetPerformanceInfo, PERFORMANCE_INFORMATION};
use windows::Win32::System::SystemInformation::*;
use windows::Win32::System::IO::DeviceIoControl;

use windows::Win32::System::Registry::{RegGetValueW, HKEY, RRF_NOEXPAND, RRF_RT_REG_DWORD, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ};

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

fn reg_bytes(root: HKEY, path: &str, name: &str, flags: windows::Win32::System::Registry::REG_ROUTINE_FLAGS) -> Option<Vec<u8>> {
    let (p, n) = (wide(path), wide(name));
    unsafe {
        let mut len = 0u32;
        RegGetValueW(root, PCWSTR(p.as_ptr()), PCWSTR(n.as_ptr()), flags, None, None, Some(&mut len)).ok().ok()?;
        let mut buf = vec![0u8; len as usize + 2];
        len = buf.len() as u32;
        RegGetValueW(root, PCWSTR(p.as_ptr()), PCWSTR(n.as_ptr()), flags, None, Some(buf.as_mut_ptr() as *mut _), Some(&mut len))
            .ok()
            .ok()?;
        buf.truncate(len as usize);
        Some(buf)
    }
}

fn reg_string(root: HKEY, path: &str, name: &str) -> Option<String> {
    let b = reg_bytes(root, path, name, RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND)?;
    let w: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    Some(from_wide(&w))
}

fn reg_u32(root: HKEY, path: &str, name: &str) -> Option<u32> {
    let b = reg_bytes(root, path, name, RRF_RT_REG_DWORD)?;
    (b.len() >= 4).then(|| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

pub fn logical_processors() -> usize {
    (unsafe { windows::Win32::System::Threading::GetActiveProcessorCount(0xFFFF) } as usize).max(1)
}

/// What does not change while it runs.
#[derive(Debug, Clone, Default)]
pub struct CpuInfo {
    pub name: String,
    pub base_mhz: u32,
    pub sockets: usize,
    pub cores: usize,
    pub logical: usize,
}

pub fn cpu_info() -> CpuInfo {
    use windows::Win32::System::Registry::HKEY_LOCAL_MACHINE;
    let key = r"HARDWARE\DESCRIPTION\System\CentralProcessor\0";
    let mut c = CpuInfo {
        name: reg_string(HKEY_LOCAL_MACHINE, key, "ProcessorNameString")
            .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
            .unwrap_or_default(),
        base_mhz: reg_u32(HKEY_LOCAL_MACHINE, key, "~MHz").unwrap_or(0),
        logical: logical_processors(),
        ..Default::default()
    };
    unsafe {
        let mut len = 0u32;
        let _ = GetLogicalProcessorInformation(None, &mut len);
        let n = len as usize / std::mem::size_of::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION>();
        let mut buf = vec![SYSTEM_LOGICAL_PROCESSOR_INFORMATION::default(); n.max(1)];
        if GetLogicalProcessorInformation(Some(buf.as_mut_ptr()), &mut len).is_ok() {
            for i in &buf[..n] {
                if i.Relationship == RelationProcessorCore {
                    c.cores += 1;
                } else if i.Relationship == RelationProcessorPackage {
                    c.sockets += 1;
                }
            }
        }
    }
    c.cores = c.cores.max(1);
    c.sockets = c.sockets.max(1);
    c
}

#[derive(Debug, Clone, Copy, Default)]
pub struct MemInfo {
    pub total: u64,
    pub available: u64,
    pub commit: u64,
    pub commit_limit: u64,
    pub cached: u64,
    pub paged: u64,
    pub nonpaged: u64,
    pub handles: u32,
    pub processes: u32,
    pub threads: u32,
}

impl MemInfo {
    pub fn used(&self) -> u64 {
        self.total.saturating_sub(self.available)
    }
}

pub fn memory() -> MemInfo {
    let mut m = MemInfo::default();
    unsafe {
        let mut s = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        if GlobalMemoryStatusEx(&mut s).is_ok() {
            m.total = s.ullTotalPhys;
            m.available = s.ullAvailPhys;
        }
        let mut p = PERFORMANCE_INFORMATION { cb: std::mem::size_of::<PERFORMANCE_INFORMATION>() as u32, ..Default::default() };
        if GetPerformanceInfo(&mut p, p.cb).is_ok() {
            let page = p.PageSize as u64;
            m.commit = p.CommitTotal as u64 * page;
            m.commit_limit = p.CommitLimit as u64 * page;
            m.cached = p.SystemCache as u64 * page;
            m.paged = p.KernelPaged as u64 * page;
            m.nonpaged = p.KernelNonpaged as u64 * page;
            m.handles = p.HandleCount;
            m.processes = p.ProcessCount;
            m.threads = p.ThreadCount;
        }
    }
    m
}

pub fn uptime_secs() -> u64 {
    unsafe { GetTickCount64() / 1000 }
}

#[derive(Debug, Clone, Default)]
pub struct DiskInfo {
    /// The counter's instance ("0 C:").
    pub instance: String,
    /// "Disk 0 (C:)".
    pub title: String,
    pub model: String,
    pub ssd: Option<bool>,
    pub capacity: u64,
    /// Share of the time the disk was busy, 0..1.
    pub active: f32,
    pub read: f64,
    pub write: f64,
    /// Average response time, milliseconds.
    pub response_ms: f64,
}

#[derive(Debug, Clone, Default)]
pub struct NetInfo {
    pub index: u32,
    /// "Ethernet", "Wi-Fi".
    pub alias: String,
    pub description: String,
    pub wifi: bool,
    pub link_bps: u64,
    pub sent: f64,
    pub received: f64,
    in_octets: u64,
    out_octets: u64,
}

#[derive(Debug, Clone, Default)]
pub struct GpuInfo {
    pub name: String,
    /// The adapter's LUID as counters name it ("luid_0x00000000_0x0000D1F5").
    pub luid: String,
    pub dedicated_total: u64,
    pub shared_total: u64,
    pub dedicated_used: u64,
    pub shared_used: u64,
    /// The busiest engine's use, 0..1.
    pub util: f32,
    /// Use by engine type ("3D", "Copy", "Video Decode"...).
    pub engines: Vec<(String, f32)>,
}

const FMT: PDH_FMT = PDH_FMT(PDH_FMT_DOUBLE.0 | 0x8000); // PDH_FMT_NOCAP100

/// The counters, read together each tick.
pub struct Counters {
    query: PDH_HQUERY,
    disk_idle: Option<PDH_HCOUNTER>,
    disk_read: Option<PDH_HCOUNTER>,
    disk_write: Option<PDH_HCOUNTER>,
    disk_resp: Option<PDH_HCOUNTER>,
    gpu_engine: Option<PDH_HCOUNTER>,
    gpu_dedicated: Option<PDH_HCOUNTER>,
    gpu_shared: Option<PDH_HCOUNTER>,
    cpu_perf: Option<PDH_HCOUNTER>,
    models: HashMap<String, (String, Option<bool>)>,
    adapters: Vec<GpuInfo>,
    nets: HashMap<u32, NetInfo>,
    last_net: Option<std::time::Instant>,
}

// PDH handles are used from the sampling thread only.
unsafe impl Send for Counters {}

impl Default for Counters {
    fn default() -> Self {
        Self::new()
    }
}

impl Counters {
    pub fn new() -> Counters {
        let mut query = PDH_HQUERY::default();
        unsafe {
            PdhOpenQueryW(PCWSTR::null(), 0, &mut query);
        }
        let add = |path: &str| -> Option<PDH_HCOUNTER> {
            let mut c = PDH_HCOUNTER::default();
            let w = wide(path);
            (unsafe { PdhAddEnglishCounterW(query, PCWSTR(w.as_ptr()), 0, &mut c) } == 0).then_some(c)
        };
        let c = Counters {
            query,
            disk_idle: add(r"\PhysicalDisk(*)\% Idle Time"),
            disk_read: add(r"\PhysicalDisk(*)\Disk Read Bytes/sec"),
            disk_write: add(r"\PhysicalDisk(*)\Disk Write Bytes/sec"),
            disk_resp: add(r"\PhysicalDisk(*)\Avg. Disk sec/Transfer"),
            gpu_engine: add(r"\GPU Engine(*)\Utilization Percentage"),
            gpu_dedicated: add(r"\GPU Adapter Memory(*)\Dedicated Usage"),
            gpu_shared: add(r"\GPU Adapter Memory(*)\Shared Usage"),
            cpu_perf: add(r"\Processor Information(_Total)\% Processor Performance"),
            models: HashMap::new(),
            adapters: adapters(),
            nets: HashMap::new(),
            last_net: None,
        };
        unsafe {
            PdhCollectQueryData(query);
        }
        c
    }

    pub fn collect(&mut self) {
        unsafe {
            PdhCollectQueryData(self.query);
        }
    }

    /// The processor's speed now, as a share of its base speed (1.0 = base).
    pub fn cpu_speed(&self) -> Option<f64> {
        let c = self.cpu_perf?;
        let mut v = PDH_FMT_COUNTERVALUE::default();
        (unsafe { PdhGetFormattedCounterValue(c, FMT, None, &mut v) } == 0 && v.CStatus == 0)
            .then_some(unsafe { v.Anonymous.doubleValue } / 100.0)
    }

    pub fn disks(&mut self) -> Vec<DiskInfo> {
        let idle = array(self.disk_idle);
        let read: HashMap<String, f64> = array(self.disk_read).into_iter().collect();
        let write: HashMap<String, f64> = array(self.disk_write).into_iter().collect();
        let resp: HashMap<String, f64> = array(self.disk_resp).into_iter().collect();
        let mut out: Vec<DiskInfo> = idle
            .into_iter()
            .filter(|(name, _)| name != "_Total")
            .map(|(name, idle)| {
                let mut parts = name.split_whitespace();
                let number = parts.next().unwrap_or("").to_string();
                let letters: Vec<&str> = parts.collect();
                let title = if letters.is_empty() { format!("Disk {number}") } else { format!("Disk {number} ({})", letters.join(" ")) };
                let capacity = letters.iter().map(|l| volume_size(l)).sum();
                let (model, ssd) = self.models.entry(number.clone()).or_insert_with(|| drive_model(&number)).clone();
                DiskInfo {
                    title,
                    model,
                    ssd,
                    capacity,
                    active: (1.0 - idle / 100.0).clamp(0.0, 1.0) as f32,
                    read: read.get(&name).copied().unwrap_or(0.0),
                    write: write.get(&name).copied().unwrap_or(0.0),
                    response_ms: resp.get(&name).copied().unwrap_or(0.0) * 1000.0,
                    instance: name,
                }
            })
            .collect();
        out.sort_by(|a, b| wex_core::taskmgr::natural(&a.instance, &b.instance));
        out
    }

    /// GPUs with their use, and each process's use of its busiest engine.
    pub fn gpus(&mut self) -> (Vec<GpuInfo>, HashMap<u32, f32>) {
        let engines = array(self.gpu_engine);
        let dedicated: HashMap<String, f64> = array(self.gpu_dedicated).into_iter().collect();
        let shared: HashMap<String, f64> = array(self.gpu_shared).into_iter().collect();
        // pid_1234_luid_0x..._0x..._phys_0_eng_0_engtype_3D
        let mut per_pid: HashMap<(u32, String), f64> = HashMap::new();
        let mut per_adapter: HashMap<(String, String), f64> = HashMap::new();
        for (name, v) in engines {
            let pid = name.strip_prefix("pid_").and_then(|r| r.split('_').next()).and_then(|p| p.parse::<u32>().ok()).unwrap_or(0);
            let luid = name.find("luid_").map(|i| name[i..].split("_phys").next().unwrap_or("").to_string()).unwrap_or_default();
            let kind = name.rsplit("engtype_").next().unwrap_or("").to_string();
            *per_pid.entry((pid, kind.clone())).or_default() += v;
            *per_adapter.entry((luid, kind)).or_default() += v;
        }
        let mut procs: HashMap<u32, f32> = HashMap::new();
        for ((pid, _), v) in per_pid {
            let e = procs.entry(pid).or_default();
            *e = e.max((v / 100.0).clamp(0.0, 1.0) as f32);
        }
        let mut out = self.adapters.clone();
        for g in &mut out {
            let mut kinds: Vec<(String, f32)> = per_adapter
                .iter()
                .filter(|((l, _), _)| l.eq_ignore_ascii_case(&g.luid))
                .map(|((_, k), v)| (k.clone(), (v / 100.0).clamp(0.0, 1.0) as f32))
                .collect();
            kinds.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal).then_with(|| a.0.cmp(&b.0)));
            g.util = kinds.first().map(|k| k.1).unwrap_or(0.0);
            g.engines = kinds;
            let sum = |m: &HashMap<String, f64>| -> u64 {
                m.iter().filter(|(k, _)| k.to_ascii_lowercase().starts_with(&g.luid.to_ascii_lowercase())).map(|(_, v)| *v as u64).sum()
            };
            g.dedicated_used = sum(&dedicated);
            g.shared_used = sum(&shared);
        }
        (out, procs)
    }

    /// Network adapters that are up, with their rates since the last call.
    pub fn nets(&mut self) -> Vec<NetInfo> {
        let now = std::time::Instant::now();
        let dt = self.last_net.map(|t| now.duration_since(t).as_secs_f64()).unwrap_or(0.0);
        self.last_net = Some(now);
        let mut seen = Vec::new();
        unsafe {
            let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
            if GetIfTable2(&mut table).is_err() || table.is_null() {
                return Vec::new();
            }
            let t = &*table;
            let rows = std::slice::from_raw_parts(t.Table.as_ptr(), t.NumEntries as usize);
            for r in rows {
                // Bit 0: a hardware interface; bit 1: a filter on one.
                let flags = r.InterfaceAndOperStatusFlags._bitfield;
                if flags & 1 == 0 || flags & 2 != 0 || r.OperStatus.0 != 1 {
                    continue;
                }
                let alias = from_wide(&r.Alias);
                let description = from_wide(&r.Description);
                // Filter drivers show the same adapter again ("...-WFP Native MAC Layer...").
                if description.contains("-WFP") || description.contains("-QoS") || description.contains("Filter-") {
                    continue;
                }
                let e = self.nets.entry(r.InterfaceIndex).or_insert_with(|| NetInfo {
                    index: r.InterfaceIndex,
                    in_octets: r.InOctets,
                    out_octets: r.OutOctets,
                    ..Default::default()
                });
                e.alias = alias;
                e.description = description;
                e.wifi = r.Type == 71;
                e.link_bps = r.ReceiveLinkSpeed.max(r.TransmitLinkSpeed);
                e.received = wex_core::taskmgr::rate(e.in_octets, r.InOctets, dt);
                e.sent = wex_core::taskmgr::rate(e.out_octets, r.OutOctets, dt);
                e.in_octets = r.InOctets;
                e.out_octets = r.OutOctets;
                seen.push(r.InterfaceIndex);
            }
            FreeMibTable(table as *const _);
        }
        self.nets.retain(|k, _| seen.contains(k));
        let mut out: Vec<NetInfo> = self.nets.values().cloned().collect();
        out.sort_by_key(|n| (n.wifi, n.index));
        out
    }
}

impl Drop for Counters {
    fn drop(&mut self) {
        unsafe {
            PdhCloseQuery(self.query);
        }
    }
}

/// A wildcard counter's values by instance.
fn array(counter: Option<PDH_HCOUNTER>) -> Vec<(String, f64)> {
    let Some(c) = counter else { return Vec::new() };
    unsafe {
        let (mut size, mut count) = (0u32, 0u32);
        let r = PdhGetFormattedCounterArrayW(c, FMT, &mut size, &mut count, None);
        if r != PDH_MORE_DATA || size == 0 {
            return Vec::new();
        }
        let n = size as usize / std::mem::size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>() + 1;
        let mut buf = vec![PDH_FMT_COUNTERVALUE_ITEM_W::default(); n];
        if PdhGetFormattedCounterArrayW(c, FMT, &mut size, &mut count, Some(buf.as_mut_ptr())) != 0 {
            return Vec::new();
        }
        buf[..count as usize]
            .iter()
            .filter(|i| i.FmtValue.CStatus == 0 || i.FmtValue.CStatus == 1)
            .map(|i| (i.szName.to_string().unwrap_or_default(), i.FmtValue.Anonymous.doubleValue))
            .collect()
    }
}

fn volume_size(letter: &str) -> u64 {
    let root = wide(&format!("{}\\", letter.trim_end_matches('\\')));
    let mut total = 0u64;
    unsafe {
        let _ = GetDiskFreeSpaceExW(PCWSTR(root.as_ptr()), None, Some(&mut total), None);
    }
    total
}

/// A physical drive's model, and whether it is a solid-state drive.
fn drive_model(number: &str) -> (String, Option<bool>) {
    let path = wide(&format!(r"\\.\PhysicalDrive{number}"));
    unsafe {
        let Ok(h) = CreateFileW(
            PCWSTR(path.as_ptr()),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        ) else {
            return (String::new(), None);
        };
        let model = storage_query(h, StorageDeviceProperty)
            .map(|buf| {
                let d = &*(buf.as_ptr() as *const STORAGE_DEVICE_DESCRIPTOR);
                let s = |off: u32| -> String {
                    if off == 0 || off as usize >= buf.len() {
                        return String::new();
                    }
                    let bytes = &buf[off as usize..];
                    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
                    String::from_utf8_lossy(&bytes[..end]).trim().to_string()
                };
                let (v, p) = (s(d.VendorIdOffset), s(d.ProductIdOffset));
                if v.is_empty() || p.starts_with(&v) {
                    p
                } else {
                    format!("{v} {p}")
                }
            })
            .unwrap_or_default();
        let ssd = storage_query(h, StorageDeviceSeekPenaltyProperty).map(|buf| {
            let d = &*(buf.as_ptr() as *const DEVICE_SEEK_PENALTY_DESCRIPTOR);
            d.IncursSeekPenalty == 0
        });
        let _ = CloseHandle(h);
        (model, ssd)
    }
}

unsafe fn storage_query(h: HANDLE, id: STORAGE_PROPERTY_ID) -> Option<Vec<u8>> {
    let q = STORAGE_PROPERTY_QUERY { PropertyId: id, QueryType: PropertyStandardQuery, ..Default::default() };
    let mut buf = vec![0u8; 1024];
    let mut ret = 0u32;
    unsafe {
        DeviceIoControl(
            h,
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some(&q as *const _ as *const _),
            std::mem::size_of::<STORAGE_PROPERTY_QUERY>() as u32,
            Some(buf.as_mut_ptr() as *mut _),
            buf.len() as u32,
            Some(&mut ret),
            None,
        )
        .ok()?;
    }
    buf.truncate(ret as usize);
    (ret as usize >= 8).then_some(buf)
}

/// The GPUs (hardware adapters only).
fn adapters() -> Vec<GpuInfo> {
    let mut out = Vec::new();
    unsafe {
        let Ok(f) = CreateDXGIFactory1::<IDXGIFactory1>() else { return out };
        let mut i = 0;
        while let Ok(a) = f.EnumAdapters1(i) {
            i += 1;
            let Ok(d) = a.GetDesc1() else { continue };
            if d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                continue;
            }
            let luid = format!("luid_0x{:08X}_0x{:08X}", d.AdapterLuid.HighPart as u32, d.AdapterLuid.LowPart);
            if out.iter().any(|g: &GpuInfo| g.luid == luid) {
                continue;
            }
            out.push(GpuInfo {
                name: from_wide(&d.Description),
                luid,
                dedicated_total: d.DedicatedVideoMemory as u64,
                shared_total: d.SharedSystemMemory as u64,
                ..Default::default()
            });
            let _ = a.cast::<windows::core::IUnknown>();
        }
    }
    out
}

/// Bytes the process's heaps have handed out and not had back (MB).
pub fn heap_in_use_mb() -> f64 {
    use windows::Win32::System::Memory::*;
    let mut heaps = [HANDLE::default(); 64];
    let n = unsafe { GetProcessHeaps(&mut heaps) } as usize;
    let mut used = 0usize;
    for h in heaps.iter().take(n.min(heaps.len())) {
        let mut sum = HEAP_SUMMARY { cb: std::mem::size_of::<HEAP_SUMMARY>() as u32, ..Default::default() };
        if unsafe { HeapSummary(*h, 0, &mut sum) }.as_bool() {
            used += sum.cbAllocated;
        }
    }
    used as f64 / (1024.0 * 1024.0)
}

/// Where this process's private memory is, for the self-test's report:
/// its heaps (committed, and in use), other private regions (the largest
/// named by size), and written pages of loaded modules.
pub fn private_memory_breakdown() -> String {
    use windows::Win32::System::Memory::*;
    const MB: f64 = 1024.0 * 1024.0;
    let mut heaps = [HANDLE::default(); 64];
    let n = unsafe { GetProcessHeaps(&mut heaps) } as usize;
    let (mut committed, mut used, mut summed) = (0usize, 0usize, 0usize);
    for h in heaps.iter().take(n.min(heaps.len())) {
        let mut sum = HEAP_SUMMARY { cb: std::mem::size_of::<HEAP_SUMMARY>() as u32, ..Default::default() };
        if unsafe { HeapSummary(*h, 0, &mut sum) }.as_bool() {
            committed += sum.cbCommitted;
            used += sum.cbAllocated;
            summed += 1;
        }
    }
    // What kind the process heap is: 0 plain, 2 low-fragmentation; the
    // segment heap (from the manifest) answers otherwise or not at all.
    let kind = unsafe {
        let mut v = 0u32;
        match HeapQueryInformation(
            Some(GetProcessHeap().unwrap_or_default()),
            HeapCompatibilityInformation,
            Some(&mut v as *mut u32 as *mut _),
            4,
            None,
        ) {
            Ok(()) => v.to_string(),
            Err(e) => format!("unknown ({})", e.code().0),
        }
    };
    // Every committed region: private ones, and modules' written pages.
    let (mut private, mut image_rw) = (0usize, 0usize);
    let mut big: Vec<usize> = Vec::new();
    let mut at: usize = 0;
    loop {
        let mut mbi = MEMORY_BASIC_INFORMATION::default();
        let got = unsafe { VirtualQuery(Some(at as *const _), &mut mbi, std::mem::size_of::<MEMORY_BASIC_INFORMATION>()) };
        if got == 0 {
            break;
        }
        if mbi.State == MEM_COMMIT {
            let writable = (mbi.Protect.0 & (PAGE_READWRITE.0 | PAGE_EXECUTE_READWRITE.0)) != 0;
            if mbi.Type == MEM_PRIVATE {
                private += mbi.RegionSize;
                big.push(mbi.RegionSize);
            } else if mbi.Type == MEM_IMAGE && writable {
                image_rw += mbi.RegionSize;
            }
        }
        let next = (mbi.BaseAddress as usize).saturating_add(mbi.RegionSize);
        if next <= at {
            break;
        }
        at = next;
    }
    big.sort_unstable_by(|a, b| b.cmp(a));
    let largest: Vec<String> = big.iter().take(5).map(|b| format!("{:.1}", *b as f64 / MB)).collect();
    format!(
        "{n} heaps ({summed} summed, process heap kind {kind}) {:.1} MB committed ({:.1} in use); private regions {:.1} MB in all, largest {} MB; modules' written pages {:.1} MB",
        committed as f64 / MB,
        used as f64 / MB,
        private as f64 / MB,
        largest.join(", "),
        image_rw as f64 / MB
    )
}

/// Each of this process's threads: its id, its name (when it was given
/// one) and the processor time it has used so far (100 ns units). For
/// telling which thread keeps busy when nothing should.
pub fn thread_times() -> Vec<(u32, String, u64)> {
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Thread32First, Thread32Next, TH32CS_SNAPTHREAD, THREADENTRY32,
    };
    use windows::Win32::System::Threading::{
        GetCurrentProcessId, GetThreadDescription, GetThreadTimes, OpenThread, THREAD_QUERY_LIMITED_INFORMATION,
    };
    let mut out = Vec::new();
    unsafe {
        let pid = GetCurrentProcessId();
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) else { return out };
        let mut e = THREADENTRY32 { dwSize: std::mem::size_of::<THREADENTRY32>() as u32, ..Default::default() };
        let mut ok = Thread32First(snap, &mut e).is_ok();
        while ok {
            if e.th32OwnerProcessID == pid {
                if let Ok(h) = OpenThread(THREAD_QUERY_LIMITED_INFORMATION, false, e.th32ThreadID) {
                    let (mut c, mut x, mut k, mut u) = Default::default();
                    let used = if GetThreadTimes(h, &mut c, &mut x, &mut k, &mut u).is_ok() {
                        let t = |f: windows::Win32::Foundation::FILETIME| ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64;
                        t(k) + t(u)
                    } else {
                        0
                    };
                    let name = match GetThreadDescription(h) {
                        Ok(p) if !p.is_null() => {
                            let s = p.to_string().unwrap_or_default();
                            let _ = windows::Win32::Foundation::LocalFree(Some(windows::Win32::Foundation::HLOCAL(p.0 as *mut _)));
                            s
                        }
                        _ => String::new(),
                    };
                    let _ = CloseHandle(h);
                    out.push((e.th32ThreadID, name, used));
                }
            }
            ok = Thread32Next(snap, &mut e).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    out
}

/// The threads that used the most processor time between two
/// [`thread_times`] snapshots, busiest first: "name (id) N ms".
pub fn busiest_threads(before: &[(u32, String, u64)], after: &[(u32, String, u64)], n: usize) -> Vec<String> {
    let mut d: Vec<(u64, String)> = after
        .iter()
        .map(|(id, name, t)| {
            let was = before.iter().find(|b| b.0 == *id).map(|b| b.2).unwrap_or(0);
            let label = if name.is_empty() { format!("thread {id}") } else { format!("{name} ({id})") };
            (t.saturating_sub(was), label)
        })
        .filter(|(t, _)| *t > 0)
        .collect();
    d.sort_by_key(|e| std::cmp::Reverse(e.0));
    d.into_iter().take(n).map(|(t, l)| format!("{l} {:.1} ms", t as f64 / 10_000.0)).collect()
}

/// This process's CPU use, read so that two readings give it exactly:
/// the processor cycles its threads ran and the time-stamp counter's,
/// both in the same counter's ticks. `GetProcessTimes` only moves in
/// whole timer ticks (15.6 ms) per thread, which over a few seconds is
/// most of a budget of a few percent.
#[derive(Debug, Clone, Copy)]
pub struct CpuReading {
    cycles: u64,
    tsc: u64,
}

impl CpuReading {
    pub fn now() -> Option<CpuReading> {
        #[cfg(target_arch = "x86_64")]
        {
            let mut cycles = 0u64;
            unsafe {
                windows::Win32::System::WindowsProgramming::QueryProcessCycleTime(
                    windows::Win32::System::Threading::GetCurrentProcess(),
                    &mut cycles,
                )
                .ok()?;
            }
            let tsc = unsafe { core::arch::x86_64::_rdtsc() };
            Some(CpuReading { cycles, tsc })
        }
        #[cfg(not(target_arch = "x86_64"))]
        None
    }

    /// The share of one processor used since `earlier`, in percent.
    pub fn percent_since(&self, earlier: &CpuReading) -> f64 {
        let wall = self.tsc.saturating_sub(earlier.tsc).max(1);
        self.cycles.saturating_sub(earlier.cycles) as f64 / wall as f64 * 100.0
    }
}
