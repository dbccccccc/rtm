//! Small Win32 helpers shared by the `sys` modules.

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::core::PCWSTR;

/// UTF-16, NUL terminated copy of `s`.
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Convert a UTF-16 buffer up to the first NUL.
pub fn from_wide_buf(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len])
}

/// Convert a NUL terminated UTF-16 pointer.
///
/// # Safety
/// `ptr` must be null or point to a NUL terminated UTF-16 string.
pub unsafe fn from_wide_ptr(ptr: *const u16) -> String {
    if ptr.is_null() {
        return String::new();
    }
    unsafe {
        let mut len = 0usize;
        while *ptr.add(len) != 0 {
            len += 1;
            if len > 32_768 {
                break;
            }
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len))
    }
}

pub fn pcwstr(buf: &[u16]) -> PCWSTR {
    PCWSTR(buf.as_ptr())
}

/// A kernel handle that is closed on drop.
pub struct Handle(pub HANDLE);

impl Handle {
    pub fn raw(&self) -> HANDLE {
        self.0
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_invalid() && !self.0.0.is_null() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

/// FILETIME ticks (100 ns since 1601) to seconds since the Unix epoch.
pub fn filetime_to_unix(ft: i64) -> i64 {
    if ft <= 0 {
        return 0;
    }
    ft / 10_000_000 - 11_644_473_600
}

pub fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Current time as FILETIME ticks.
pub fn filetime_now() -> u64 {
    ((unix_now() + 11_644_473_600) as u64) * 10_000_000
}

/// Human readable message for a `windows` crate error.
pub fn err_msg(e: &windows::core::Error) -> String {
    let msg = e.message();
    let msg = msg.trim();
    if msg.is_empty() {
        format!("error 0x{:08X}", e.code().0 as u32)
    } else {
        msg.to_string()
    }
}

/// Message for a raw Win32 error code.
pub fn win32_msg(code: u32) -> String {
    err_msg(&windows::core::Error::from_hresult(
        windows::core::HRESULT::from_win32(code),
    ))
}

/// Expand `%VAR%` references.
pub fn expand_env(s: &str) -> String {
    use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
    let src = wide(s);
    let mut buf = vec![0u16; 1024];
    loop {
        let n = unsafe { ExpandEnvironmentStringsW(pcwstr(&src), Some(&mut buf)) } as usize;
        if n == 0 {
            return s.to_string();
        }
        if n <= buf.len() {
            return from_wide_buf(&buf);
        }
        buf.resize(n + 1, 0);
    }
}

/// Local date and time (`YYYY-MM-DD hh:mm:ss`) for a Unix timestamp.
pub fn local_time_string(unix: i64) -> String {
    use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    if unix <= 0 {
        return String::new();
    }
    let ticks = ((unix + 11_644_473_600) as u64) * 10_000_000;
    let ft = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let mut utc = SYSTEMTIME::default();
    let mut local = SYSTEMTIME::default();
    unsafe {
        if FileTimeToSystemTime(&ft, &mut utc).is_err() {
            return String::new();
        }
        if SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).is_err() {
            local = utc;
        }
    }
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        local.wYear, local.wMonth, local.wDay, local.wHour, local.wMinute, local.wSecond
    )
}

/// Map a file read-only into memory for the rest of the process's life.
///
/// Nothing is read up front: pages are loaded when they are first touched and stay shared with
/// the system file cache instead of becoming private memory of ours.
pub fn map_file(path: &std::path::Path) -> Option<&'static [u8]> {
    use windows::Win32::Foundation::GENERIC_READ;
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_DELETE, FILE_SHARE_READ, GetFileSizeEx,
        OPEN_EXISTING,
    };
    use windows::Win32::System::Memory::{
        CreateFileMappingW, FILE_MAP_READ, MapViewOfFile, PAGE_READONLY,
    };
    use windows::core::PCWSTR;
    let name = wide(&path.to_string_lossy());
    unsafe {
        let file = Handle(
            CreateFileW(
                PCWSTR(name.as_ptr()),
                GENERIC_READ.0,
                FILE_SHARE_READ | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                None,
            )
            .ok()?,
        );
        let mut size = 0i64;
        GetFileSizeEx(file.0, &mut size).ok()?;
        if size <= 0 {
            return None;
        }
        let mapping =
            Handle(CreateFileMappingW(file.0, None, PAGE_READONLY, 0, 0, PCWSTR::null()).ok()?);
        // The view keeps the file mapped after both handles are closed.
        let view = MapViewOfFile(mapping.0, FILE_MAP_READ, 0, 0, 0);
        if view.Value.is_null() {
            return None;
        }
        Some(std::slice::from_raw_parts(
            view.Value as *const u8,
            size as usize,
        ))
    }
}
