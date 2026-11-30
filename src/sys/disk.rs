//! Physical disk activity via `IOCTL_DISK_PERFORMANCE` (no administrator rights needed).

use super::reg::Key;
use super::util::{Handle, pcwstr, wide};
use crate::model::{DiskInfo, push_hist};
use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::size_of;
use std::time::Instant;
use windows::Win32::Storage::FileSystem::{
    BusTypeNvme, BusTypeUsb, CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ,
    FILE_SHARE_WRITE, GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, OPEN_EXISTING,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::{
    DEVICE_SEEK_PENALTY_DESCRIPTOR, DISK_GEOMETRY_EX, DISK_PERFORMANCE,
    IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, IOCTL_DISK_PERFORMANCE, IOCTL_STORAGE_GET_DEVICE_NUMBER,
    IOCTL_STORAGE_QUERY_PROPERTY, PropertyStandardQuery, STORAGE_DEVICE_DESCRIPTOR,
    STORAGE_DEVICE_NUMBER, STORAGE_PROPERTY_QUERY, StorageDeviceProperty,
    StorageDeviceSeekPenaltyProperty,
};
use windows::Win32::System::Registry::HKEY_LOCAL_MACHINE;

const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;
const MAX_DISKS: u32 = 24;

struct DiskState {
    info: DiskInfo,
    handle: Option<Handle>,
    prev: Option<DISK_PERFORMANCE>,
}

pub struct DiskSampler {
    disks: Vec<DiskState>,
    last_scan: Option<Instant>,
    /// Volume sizes are looked up once per (letter, disk) so rescans never touch the file systems.
    sizes: HashMap<(char, Option<u32>), (u64, u64)>,
}

fn open_device(path: &str) -> Option<Handle> {
    let w = wide(path);
    unsafe {
        CreateFileW(
            pcwstr(&w),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        )
    }
    .ok()
    .map(Handle)
}

unsafe fn ioctl_out<T>(h: &Handle, code: u32, out: &mut T) -> bool {
    let mut ret = 0u32;
    unsafe {
        DeviceIoControl(
            h.raw(),
            code,
            None,
            0,
            Some(out as *mut T as *mut c_void),
            size_of::<T>() as u32,
            Some(&mut ret),
            None,
        )
        .is_ok()
    }
}

struct Volume {
    letter: char,
    disk: Option<u32>,
    total: u64,
    free: u64,
}

fn volumes(sizes: &mut HashMap<(char, Option<u32>), (u64, u64)>) -> Vec<Volume> {
    let mut out = Vec::new();
    let mask = unsafe { GetLogicalDrives() };
    for i in 0..26u32 {
        if mask & (1 << i) == 0 {
            continue;
        }
        let letter = (b'A' + i as u8) as char;
        let root = wide(&format!("{letter}:\\"));
        let ty = unsafe { GetDriveTypeW(pcwstr(&root)) };
        if ty != DRIVE_FIXED && ty != DRIVE_REMOVABLE {
            continue;
        }
        let mut disk = None;
        if let Some(h) = open_device(&format!("\\\\.\\{letter}:")) {
            let mut num = STORAGE_DEVICE_NUMBER::default();
            if unsafe { ioctl_out(&h, IOCTL_STORAGE_GET_DEVICE_NUMBER, &mut num) } {
                disk = Some(num.DeviceNumber);
            }
        }
        let (total, free) = *sizes.entry((letter, disk)).or_insert_with(|| {
            let (mut total, mut free) = (0u64, 0u64);
            let _ = unsafe {
                GetDiskFreeSpaceExW(pcwstr(&root), None, Some(&mut total), Some(&mut free))
            };
            (total, free)
        });
        out.push(Volume {
            letter,
            disk,
            total,
            free,
        });
    }
    sizes.retain(|k, _| out.iter().any(|v| (v.letter, v.disk) == *k));
    out
}

fn page_file_letters() -> Vec<char> {
    let mut out = Vec::new();
    if let Some(k) = Key::open_read(
        HKEY_LOCAL_MACHINE,
        "SYSTEM\\CurrentControlSet\\Control\\Session Manager\\Memory Management",
    ) && let Some(data) = k.get_binary("ExistingPageFiles")
    {
        let words: Vec<u16> = data
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let text = String::from_utf16_lossy(&words);
        for part in text.split('\0') {
            // e.g. \??\C:\pagefile.sys
            if let Some(pos) = part.find(":\\")
                && pos > 0
                && let Some(c) = part[..pos].chars().last()
            {
                out.push(c.to_ascii_uppercase());
            }
        }
    }
    out
}

fn describe(h: &Handle, info: &mut DiskInfo) {
    unsafe {
        let mut geo = [0u64; 16];
        let mut ret = 0u32;
        if DeviceIoControl(
            h.raw(),
            IOCTL_DISK_GET_DRIVE_GEOMETRY_EX,
            None,
            0,
            Some(geo.as_mut_ptr() as *mut c_void),
            (geo.len() * 8) as u32,
            Some(&mut ret),
            None,
        )
        .is_ok()
        {
            let g = &*(geo.as_ptr() as *const DISK_GEOMETRY_EX);
            info.capacity = g.DiskSize.max(0) as u64;
        }

        let mut removable = false;
        let mut bus = 0i32;
        let query = STORAGE_PROPERTY_QUERY {
            PropertyId: StorageDeviceProperty,
            QueryType: PropertyStandardQuery,
            AdditionalParameters: [0],
        };
        let mut buf = [0u64; 160];
        if DeviceIoControl(
            h.raw(),
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some(&query as *const _ as *const c_void),
            size_of::<STORAGE_PROPERTY_QUERY>() as u32,
            Some(buf.as_mut_ptr() as *mut c_void),
            (buf.len() * 8) as u32,
            Some(&mut ret),
            None,
        )
        .is_ok()
        {
            let bytes = std::slice::from_raw_parts(buf.as_ptr() as *const u8, buf.len() * 8);
            let d = &*(buf.as_ptr() as *const STORAGE_DEVICE_DESCRIPTOR);
            let cstr = |off: u32| -> String {
                let off = off as usize;
                if off == 0 || off >= bytes.len() {
                    return String::new();
                }
                let end = bytes[off..]
                    .iter()
                    .position(|&b| b == 0)
                    .map(|p| off + p)
                    .unwrap_or(bytes.len());
                String::from_utf8_lossy(&bytes[off..end]).trim().to_string()
            };
            let vendor = cstr(d.VendorIdOffset);
            let product = cstr(d.ProductIdOffset);
            info.model = [vendor, product]
                .iter()
                .filter(|s| !s.is_empty())
                .cloned()
                .collect::<Vec<_>>()
                .join(" ");
            removable = d.RemovableMedia;
            bus = d.BusType.0;
        }

        let mut seek: Option<bool> = None;
        let query = STORAGE_PROPERTY_QUERY {
            PropertyId: StorageDeviceSeekPenaltyProperty,
            QueryType: PropertyStandardQuery,
            AdditionalParameters: [0],
        };
        let mut sp = DEVICE_SEEK_PENALTY_DESCRIPTOR::default();
        if DeviceIoControl(
            h.raw(),
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some(&query as *const _ as *const c_void),
            size_of::<STORAGE_PROPERTY_QUERY>() as u32,
            Some(&mut sp as *mut _ as *mut c_void),
            size_of::<DEVICE_SEEK_PENALTY_DESCRIPTOR>() as u32,
            Some(&mut ret),
            None,
        )
        .is_ok()
        {
            seek = Some(sp.IncursSeekPenalty);
        }

        info.kind = if removable || bus == BusTypeUsb.0 {
            "Removable".to_string()
        } else if bus == BusTypeNvme.0 {
            "SSD (NVMe)".to_string()
        } else {
            match seek {
                Some(true) => "HDD".to_string(),
                Some(false) => "SSD".to_string(),
                None => "Unknown".to_string(),
            }
        };
    }
}

impl DiskSampler {
    pub fn new() -> Self {
        Self {
            disks: Vec::new(),
            last_scan: None,
            sizes: HashMap::new(),
        }
    }

    fn rescan(&mut self) {
        let vols = volumes(&mut self.sizes);
        let system_letter = std::env::var("SystemDrive")
            .ok()
            .and_then(|s| s.chars().next())
            .map(|c| c.to_ascii_uppercase())
            .unwrap_or('C');
        let page_letters = page_file_letters();

        let mut next: Vec<DiskState> = Vec::new();
        for index in 0..MAX_DISKS {
            let existing = self
                .disks
                .iter()
                .position(|d| d.info.index == index && d.handle.is_some());
            let mut state = match existing {
                Some(pos) => self.disks.swap_remove(pos),
                None => {
                    let Some(h) = open_device(&format!("\\\\.\\PhysicalDrive{index}")) else {
                        continue;
                    };
                    let mut info = DiskInfo {
                        index,
                        has_perf: true,
                        ..Default::default()
                    };
                    describe(&h, &mut info);
                    DiskState {
                        info,
                        handle: Some(h),
                        prev: None,
                    }
                }
            };
            fill_volumes(
                &mut state.info,
                vols.iter().filter(|v| v.disk == Some(index)),
                system_letter,
                &page_letters,
            );
            next.push(state);
        }

        if next.is_empty() {
            // No access to physical drives: fall back to one entry per volume (capacity only).
            for (i, v) in vols.iter().enumerate() {
                let mut info = DiskInfo {
                    index: i as u32,
                    capacity: v.total,
                    kind: "Volume".to_string(),
                    ..Default::default()
                };
                if let Some(old) = self
                    .disks
                    .iter()
                    .find(|d| d.handle.is_none() && d.info.letters.starts_with(v.letter))
                {
                    info.hist_active = old.info.hist_active.clone();
                    info.hist_read = old.info.hist_read.clone();
                    info.hist_write = old.info.hist_write.clone();
                }
                fill_volumes(&mut info, std::iter::once(v), system_letter, &page_letters);
                next.push(DiskState {
                    info,
                    handle: None,
                    prev: None,
                });
            }
        }
        self.disks = next;
    }

    pub fn sample(&mut self) -> Vec<DiskInfo> {
        let due = self
            .last_scan
            .map(|t| t.elapsed().as_secs() >= 10)
            .unwrap_or(true);
        if due {
            self.rescan();
            self.last_scan = Some(Instant::now());
        }

        let mut lost = false;
        for d in &mut self.disks {
            if let (Some(h), true) = (&d.handle, d.info.has_perf) {
                let mut perf = DISK_PERFORMANCE::default();
                if unsafe { ioctl_out(h, IOCTL_DISK_PERFORMANCE, &mut perf) } {
                    if let Some(p) = &d.prev {
                        let dt = (perf.QueryTime - p.QueryTime) as f64; // 100 ns units
                        if dt > 0.0 {
                            let idle = (perf.IdleTime - p.IdleTime) as f64;
                            d.info.active_pct =
                                (100.0 * (1.0 - idle / dt)).clamp(0.0, 100.0) as f32;
                            let secs = dt / 1e7;
                            d.info.read_bps = (perf.BytesRead - p.BytesRead).max(0) as f64 / secs;
                            d.info.write_bps =
                                (perf.BytesWritten - p.BytesWritten).max(0) as f64 / secs;
                            let ops = (perf.ReadCount.wrapping_sub(p.ReadCount) as u64
                                + perf.WriteCount.wrapping_sub(p.WriteCount) as u64)
                                as f64;
                            let busy = ((perf.ReadTime - p.ReadTime)
                                + (perf.WriteTime - p.WriteTime))
                                .max(0) as f64;
                            d.info.response_ms = if ops > 0.0 {
                                busy / ops / 10_000.0
                            } else {
                                0.0
                            };
                        }
                    }
                    d.prev = Some(perf);
                } else if d.prev.is_some() {
                    // It worked before: the disk was removed. Drop it and rescan.
                    lost = true;
                    d.handle = None;
                } else {
                    // Performance counters are not available for this device; keep the static info.
                    d.info.has_perf = false;
                }
            }
            push_hist(&mut d.info.hist_active, d.info.active_pct);
            push_hist(&mut d.info.hist_read, d.info.read_bps as f32);
            push_hist(&mut d.info.hist_write, d.info.write_bps as f32);
        }
        if lost {
            self.disks.retain(|d| d.handle.is_some());
            self.last_scan = None;
        }
        self.disks.iter().map(|d| d.info.clone()).collect()
    }
}

fn fill_volumes<'a>(
    info: &mut DiskInfo,
    vols: impl Iterator<Item = &'a Volume>,
    system_letter: char,
    page_letters: &[char],
) {
    let mut letters = Vec::new();
    info.formatted = 0;
    info.free = 0;
    info.system_disk = false;
    info.page_file = false;
    for v in vols {
        letters.push(format!("{}:", v.letter));
        info.formatted += v.total;
        info.free += v.free;
        if v.letter == system_letter {
            info.system_disk = true;
        }
        if page_letters.contains(&v.letter) {
            info.page_file = true;
        }
    }
    info.letters = letters.join(" ");
}
