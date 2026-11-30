//! Top-level application windows (what Task Manager lists under "Apps").

use crate::model::AppWindow;
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::Arc;
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GW_OWNER, GWL_EXSTYLE, GetClassNameW, GetWindow, GetWindowLongPtrW,
    GetWindowTextW, GetWindowThreadProcessId, IsHungAppWindow, IsIconic, IsWindowVisible,
    SW_RESTORE, SetForegroundWindow, ShowWindow,
};
use windows::core::BOOL;

const WS_EX_TOOLWINDOW: isize = 0x0000_0080;

unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    unsafe {
        let out = &mut *(lparam.0 as *mut HashMap<u32, Vec<AppWindow>>);
        if !IsWindowVisible(hwnd).as_bool() {
            return BOOL(1);
        }
        if let Ok(owner) = GetWindow(hwnd, GW_OWNER)
            && !owner.0.is_null()
        {
            return BOOL(1);
        }
        if GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & WS_EX_TOOLWINDOW != 0 {
            return BOOL(1);
        }
        let mut title = [0u16; 512];
        let len = GetWindowTextW(hwnd, &mut title);
        if len <= 0 {
            return BOOL(1);
        }
        // UWP apps keep invisible ("cloaked") windows around.
        let mut cloaked = 0u32;
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut _ as *mut c_void,
            4,
        )
        .is_ok()
            && cloaked != 0
        {
            return BOOL(1);
        }
        let mut class = [0u16; 64];
        let clen = GetClassNameW(hwnd, &mut class).max(0) as usize;
        let class = String::from_utf16_lossy(&class[..clen]);
        if matches!(
            class.as_str(),
            "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
        ) {
            return BOOL(1);
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return BOOL(1);
        }
        out.entry(pid).or_default().push(AppWindow {
            hwnd: hwnd.0 as isize,
            title: Arc::from(String::from_utf16_lossy(&title[..len as usize]).as_str()),
            hung: IsHungAppWindow(hwnd).as_bool(),
        });
        BOOL(1)
    }
}

/// Visible, unowned top-level windows grouped by owning process id.
pub fn app_windows() -> HashMap<u32, Vec<AppWindow>> {
    let mut map: HashMap<u32, Vec<AppWindow>> = HashMap::new();
    unsafe {
        let _ = EnumWindows(Some(enum_proc), LPARAM(&mut map as *mut _ as isize));
    }
    map
}

/// Bring a window to the foreground ("Switch to").
pub fn switch_to(hwnd: isize) {
    unsafe {
        let h = HWND(hwnd as *mut c_void);
        if IsIconic(h).as_bool() {
            let _ = ShowWindow(h, SW_RESTORE);
        }
        let _ = SetForegroundWindow(h);
    }
}
