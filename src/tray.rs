//! Notification-area ("tray") brand icon and background window lifecycle.
//!
//! Shows a single crisp brand icon (from `assets/icon64.rgba`) by the clock for quick reopen,
//! background operation and context-menu control of the taskbar status bar. Live resource meters
//! and animations live in [`crate::taskbar`].

use crate::collector::Shared;
use crate::i18n::tr;
use crate::settings::{Settings, Tab, TaskbarClickAction, TaskbarStyle};
use crate::sys::shell;
use crate::sys::util::{pcwstr, wide};
use crate::taskbar;
use std::cell::RefCell;
use std::ffi::c_void;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject, HGDIOBJ};
use windows::Win32::System::ProcessStatus::K32EmptyWorkingSet;
use windows::Win32::System::Threading::GetCurrentProcess;
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_NONE, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon,
    DestroyMenu, DispatchMessageW, GetCursorPos, GetMessageW, GetSystemMetrics, GetWindowRect,
    HICON, ICONINFO, IsIconic, IsWindowVisible, MF_CHECKED, MF_POPUP, MF_SEPARATOR, MF_STRING, MSG,
    PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SM_CXSCREEN,
    SM_CXSMICON, SM_CYSCREEN, SW_HIDE, SW_RESTORE, SW_SHOW, SWP_NOACTIVATE, SWP_NOSIZE,
    SWP_NOZORDER, SetForegroundWindow, SetMenuDefaultItem, SetWindowPos, ShowWindow,
    TPM_BOTTOMALIGN, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, TranslateMessage,
    WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_NULL, WNDCLASSW,
};
use windows::core::PCWSTR;

const WM_TRAY: u32 = WM_APP + 1;
const WM_BALLOON: u32 = WM_APP + 3;
const WM_SHUTDOWN: u32 = WM_APP + 4;

const WM_LBUTTONUP: u32 = 0x0202;
const WM_LBUTTONDBLCLK: u32 = 0x0203;
const WM_RBUTTONUP: u32 = 0x0205;
const WM_CONTEXTMENU: u32 = 0x007B;

const ICON_ID: u32 = 1;

const CMD_OPEN: usize = 1;
const CMD_PERFORMANCE: usize = 2;
const CMD_RUN: usize = 3;
const CMD_AUTOSTART: usize = 4;
const CMD_EXIT: usize = 5;
const CMD_TOGGLE_TASKBAR: usize = 6;
const CMD_METRIC_NET: usize = 20;
const CMD_METRIC_CPU: usize = 21;
const CMD_METRIC_GPU: usize = 22;
const CMD_METRIC_MEM: usize = 23;
const CMD_METRIC_DISK: usize = 24;

const BRAND_SRC_SIZE: usize = 64;
const BRAND_RGBA: &[u8] = include_bytes!("../assets/icon64.rgba");

/// What the tray or taskbar widget asks the main window to do.
pub enum TrayCommand {
    Open(Option<Tab>),
    RunTask,
    /// Settings were modified from a tray/taskbar context menu and saved to disk.
    SettingsUpdated,
}

static TRAY_HWND: AtomicIsize = AtomicIsize::new(0);
static BALLOON: Mutex<Option<(String, String)>> = Mutex::new(None);

// ---------------------------------------------------------------------------------------------
// Brand icon scaling (64x64 RGBA -> size x size BGRA, unit-testable)
// ---------------------------------------------------------------------------------------------

/// Downscale the embedded 64x64 RGBA brand icon to `size x size` BGRA using area averaging.
pub fn brand_icon_bgra(size: usize) -> Vec<u8> {
    let size = size.max(1);
    let mut out = vec![0u8; size * size * 4];
    let src = BRAND_RGBA;
    let src_s = BRAND_SRC_SIZE;
    for dy in 0..size {
        let sy0 = dy * src_s / size;
        let sy1 = ((dy + 1) * src_s).div_ceil(size).min(src_s).max(sy0 + 1);
        for dx in 0..size {
            let sx0 = dx * src_s / size;
            let sx1 = ((dx + 1) * src_s).div_ceil(size).min(src_s).max(sx0 + 1);
            let mut r_sum = 0u32;
            let mut g_sum = 0u32;
            let mut b_sum = 0u32;
            let mut a_sum = 0u32;
            let mut count = 0u32;
            for sy in sy0..sy1 {
                for sx in sx0..sx1 {
                    let i = (sy * src_s + sx) * 4;
                    let a = src[i + 3] as u32;
                    r_sum += src[i] as u32 * a;
                    g_sum += src[i + 1] as u32 * a;
                    b_sum += src[i + 2] as u32 * a;
                    a_sum += a;
                    count += 1;
                }
            }
            let out_i = (dy * size + dx) * 4;
            let avg_a = (a_sum + count / 2) / count;
            if a_sum > 0 {
                out[out_i] = ((b_sum + a_sum / 2) / a_sum).min(255) as u8;
                out[out_i + 1] = ((g_sum + a_sum / 2) / a_sum).min(255) as u8;
                out[out_i + 2] = ((r_sum + a_sum / 2) / a_sum).min(255) as u8;
                out[out_i + 3] = avg_a.min(255) as u8;
            }
        }
    }
    out
}

unsafe fn make_icon(size: usize, bgra: &[u8]) -> Option<HICON> {
    unsafe {
        let s = size as i32;
        let color = CreateBitmap(s, s, 1, 32, Some(bgra.as_ptr() as *const c_void));
        let mask_bits = vec![0u8; size.div_ceil(16) * 2 * size];
        let mask = CreateBitmap(s, s, 1, 1, Some(mask_bits.as_ptr() as *const c_void));
        let info = ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask,
            hbmColor: color,
        };
        let icon = CreateIconIndirect(&info).ok();
        let _ = DeleteObject(HGDIOBJ(color.0));
        let _ = DeleteObject(HGDIOBJ(mask.0));
        icon
    }
}

// ---------------------------------------------------------------------------------------------
// Tray thread
// ---------------------------------------------------------------------------------------------

struct State {
    shared: Arc<Shared>,
    commands: Sender<TrayCommand>,
    repaint: Box<dyn Fn()>,
    icon: Option<HICON>,
    taskbar_created: u32,
    icon_px: usize,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn notify_data(hwnd: HWND, id: u32) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: id,
        ..Default::default()
    }
}

fn copy_to(dst: &mut [u16], text: &str) {
    let w: Vec<u16> = text.encode_utf16().collect();
    let n = w.len().min(dst.len() - 1);
    dst[..n].copy_from_slice(&w[..n]);
    dst[n] = 0;
}

impl State {
    fn remove_icon(&mut self, hwnd: HWND) {
        if let Some(icon) = self.icon.take() {
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &notify_data(hwnd, ICON_ID));
                let _ = DestroyIcon(icon);
            }
        }
    }

    fn install_icon(&mut self, hwnd: HWND) {
        self.remove_icon(hwnd);
        let bgra = brand_icon_bgra(self.icon_px);
        let Some(icon) = (unsafe { make_icon(self.icon_px, &bgra) }) else {
            return;
        };
        let mut data = notify_data(hwnd, ICON_ID);
        data.uFlags = NIF_ICON | NIF_TIP | NIF_MESSAGE;
        data.uCallbackMessage = WM_TRAY;
        data.hIcon = icon;
        copy_to(&mut data.szTip, shell::WINDOW_TITLE);
        let ok = unsafe { Shell_NotifyIconW(NIM_ADD, &data) }.as_bool();
        if ok {
            self.icon = Some(icon);
        } else {
            // The taskbar is not ready yet; "TaskbarCreated" will install us.
            unsafe {
                let _ = DestroyIcon(icon);
            }
        }
    }

    fn balloon(&mut self, hwnd: HWND) {
        let Some((title, text)) = BALLOON.lock().ok().and_then(|mut b| b.take()) else {
            return;
        };
        if self.icon.is_none() {
            return;
        }
        let mut data = notify_data(hwnd, ICON_ID);
        data.uFlags = NIF_INFO;
        data.dwInfoFlags = NIIF_NONE;
        copy_to(&mut data.szInfoTitle, &title);
        copy_to(&mut data.szInfo, &text);
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &data);
        }
    }

    fn menu(&mut self, hwnd: HWND) {
        let cur_metrics = Settings::load().meter_metrics;
        unsafe {
            let Ok(menu) = CreatePopupMenu() else { return };
            let item = |m, id: usize, text: &str, checked: bool| {
                let w = wide(text);
                let flags = if checked {
                    MF_STRING | MF_CHECKED
                } else {
                    MF_STRING
                };
                let _ = AppendMenuW(m, flags, id, pcwstr(&w));
            };
            item(menu, CMD_OPEN, tr("Open Rust Task Manager"), false);
            item(menu, CMD_PERFORMANCE, tr("Performance"), false);
            item(menu, CMD_RUN, tr("Run new task\u{2026}"), false);
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            item(
                menu,
                CMD_TOGGLE_TASKBAR,
                tr("Show live status on the taskbar"),
                taskbar::is_active(),
            );
            if let Ok(metrics_menu) = CreatePopupMenu() {
                item(
                    metrics_menu,
                    CMD_METRIC_NET,
                    tr("Network"),
                    cur_metrics.network,
                );
                item(metrics_menu, CMD_METRIC_CPU, "CPU", cur_metrics.cpu);
                item(metrics_menu, CMD_METRIC_GPU, "GPU", cur_metrics.gpu);
                item(
                    metrics_menu,
                    CMD_METRIC_MEM,
                    tr("Memory"),
                    cur_metrics.memory,
                );
                item(metrics_menu, CMD_METRIC_DISK, tr("Disk"), cur_metrics.disk);
                let title = wide(tr("Displayed metrics"));
                let _ = AppendMenuW(menu, MF_POPUP, metrics_menu.0 as usize, pcwstr(&title));
            }
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            item(
                menu,
                CMD_AUTOSTART,
                tr("Start with Windows"),
                shell::autostart_enabled(),
            );
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            item(menu, CMD_EXIT, tr("Exit"), false);
            let _ = SetMenuDefaultItem(menu, CMD_OPEN as u32, 0);

            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            // Required so the menu closes when the user clicks elsewhere.
            let _ = SetForegroundWindow(hwnd);
            let cmd = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN,
                pt.x,
                pt.y,
                None,
                hwnd,
                None,
            );
            let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
            let _ = DestroyMenu(menu);

            match cmd.0 as usize {
                CMD_OPEN => self.open(None),
                CMD_PERFORMANCE => self.open(Some(Tab::Performance)),
                CMD_RUN => {
                    let _ = self.commands.send(TrayCommand::RunTask);
                    show_main_window();
                    (self.repaint)();
                }
                CMD_TOGGLE_TASKBAR => {
                    let show = !taskbar::is_active();
                    self.mutate_settings(|s| {
                        s.taskbar = if show {
                            TaskbarStyle::Graph
                        } else {
                            TaskbarStyle::Off
                        };
                    });
                }
                CMD_METRIC_NET => {
                    self.mutate_settings(|s| s.meter_metrics.network = !s.meter_metrics.network)
                }
                CMD_METRIC_CPU => {
                    self.mutate_settings(|s| s.meter_metrics.cpu = !s.meter_metrics.cpu)
                }
                CMD_METRIC_GPU => {
                    self.mutate_settings(|s| s.meter_metrics.gpu = !s.meter_metrics.gpu)
                }
                CMD_METRIC_MEM => {
                    self.mutate_settings(|s| s.meter_metrics.memory = !s.meter_metrics.memory)
                }
                CMD_METRIC_DISK => {
                    self.mutate_settings(|s| s.meter_metrics.disk = !s.meter_metrics.disk)
                }
                CMD_AUTOSTART => {
                    let _ = shell::set_autostart(!shell::autostart_enabled());
                }
                CMD_EXIT => {
                    self.remove_icon(hwnd);
                    taskbar::shutdown();
                    exit_app(&self.shared);
                }
                _ => {}
            }
        }
    }

    fn mutate_settings(&mut self, f: impl FnOnce(&mut Settings)) {
        let updated = Settings::update_on_disk(f);
        taskbar::set_config(&updated);
        self.shared
            .set_tray_active(updated.taskbar != TaskbarStyle::Off && updated.meter_metrics.any());
        let _ = self.commands.send(TrayCommand::SettingsUpdated);
        (self.repaint)();
    }

    fn open(&mut self, tab: Option<Tab>) {
        let _ = self.commands.send(TrayCommand::Open(tab));
        show_main_window();
        (self.repaint)();
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let handled = STATE.with(|s| {
        let Ok(mut guard) = s.try_borrow_mut() else {
            return false;
        };
        let Some(state) = guard.as_mut() else {
            return false;
        };
        match msg {
            WM_TRAY => {
                match lparam.0 as u32 {
                    WM_LBUTTONUP if taskbar::click_action() == TaskbarClickAction::SingleClick => {
                        if main_window_shown() {
                            hide_main_window();
                        } else {
                            state.open(None);
                        }
                    }
                    WM_LBUTTONDBLCLK
                        if taskbar::click_action() == TaskbarClickAction::DoubleClick =>
                    {
                        if main_window_shown() {
                            hide_main_window();
                        } else {
                            state.open(None);
                        }
                    }
                    WM_RBUTTONUP | WM_CONTEXTMENU => state.menu(hwnd),
                    _ => {}
                }
                true
            }
            WM_BALLOON => {
                state.balloon(hwnd);
                true
            }
            WM_SHUTDOWN => {
                state.remove_icon(hwnd);
                unsafe { PostQuitMessage(0) };
                true
            }
            m if m == state.taskbar_created && m != 0 => {
                // Explorer restarted: our icon is gone, put it back.
                if let Some(old) = state.icon.take() {
                    unsafe {
                        let _ = DestroyIcon(old);
                    }
                }
                state.install_icon(hwnd);
                true
            }
            _ => false,
        }
    });
    if handled {
        LRESULT(0)
    } else {
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }
}

/// Start the tray thread with the static brand icon.
pub fn spawn(
    shared: Arc<Shared>,
    commands: Sender<TrayCommand>,
    repaint: impl Fn() + Send + 'static,
) {
    let _ = std::thread::Builder::new()
        .name("tray".into())
        .spawn(move || unsafe {
            let class = wide("RustTaskManagerTray");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(wnd_proc),
                lpszClassName: pcwstr(&class),
                ..Default::default()
            };
            RegisterClassW(&wc);
            // A normal (never shown) top-level window: message-only windows do not receive the
            // "TaskbarCreated" broadcast.
            let Ok(hwnd) = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                pcwstr(&class),
                PCWSTR::null(),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                None,
                None,
                None,
                None,
            ) else {
                return;
            };
            let created = wide("TaskbarCreated");
            STATE.with(|s| {
                let mut st = State {
                    shared,
                    commands,
                    repaint: Box::new(repaint),
                    icon: None,
                    taskbar_created: RegisterWindowMessageW(pcwstr(&created)),
                    icon_px: (GetSystemMetrics(SM_CXSMICON).clamp(16, 64)) as usize,
                };
                st.install_icon(hwnd);
                *s.borrow_mut() = Some(st);
            });
            TRAY_HWND.store(hwnd.0 as isize, Ordering::Relaxed);

            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            STATE.with(|s| *s.borrow_mut() = None);
            TRAY_HWND.store(0, Ordering::Relaxed);
        });
}

fn post(msg: u32) {
    let h = TRAY_HWND.load(Ordering::Relaxed);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(Some(HWND(h as *mut c_void)), msg, WPARAM(0), LPARAM(0));
        }
    }
}

pub fn is_active() -> bool {
    TRAY_HWND.load(Ordering::Relaxed) != 0
}

/// Show a notification from the tray icon.
pub fn balloon(title: &str, text: &str) {
    if let Ok(mut b) = BALLOON.lock() {
        *b = Some((title.to_string(), text.to_string()));
    }
    post(WM_BALLOON);
}

/// Remove the icon (on exit).
pub fn shutdown() {
    post(WM_SHUTDOWN);
    for _ in 0..40 {
        if TRAY_HWND.load(Ordering::Relaxed) == 0 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

/// Is there any point in drawing a frame right now? (Not while hidden in the tray or minimized.)
pub fn window_wants_frames() -> bool {
    let h = shell::main_hwnd();
    h.0.is_null() || unsafe { IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool() }
}

pub(crate) fn main_window_shown() -> bool {
    let h = shell::main_hwnd();
    !h.0.is_null() && unsafe { IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool() }
}

/// A window that was started hidden is created far off-screen (so that it never flashes);
/// put it back in the middle of the primary screen.
unsafe fn ensure_on_screen(h: HWND) {
    unsafe {
        let mut r = RECT::default();
        if GetWindowRect(h, &mut r).is_ok() && (r.left < -20_000 || r.top < -20_000) {
            let (w, height) = (r.right - r.left, r.bottom - r.top);
            let (sw, sh) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
            let _ = SetWindowPos(
                h,
                None,
                ((sw - w) / 2).max(0),
                ((sh - height) / 2).max(0),
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }
}

pub fn show_main_window() {
    let h = shell::main_hwnd();
    if h.0.is_null() {
        return;
    }
    unsafe {
        ensure_on_screen(h);
        let _ = ShowWindow(
            h,
            if IsIconic(h).as_bool() {
                SW_RESTORE
            } else {
                SW_SHOW
            },
        );
        let _ = SetForegroundWindow(h);
    }
}

/// Used right after a hidden start (`--tray`): hide the off-screen window and move it to
/// where it belongs, ready for the first time it is opened.
pub fn park_hidden() {
    hide_main_window();
    let h = shell::main_hwnd();
    if !h.0.is_null() {
        unsafe { ensure_on_screen(h) };
    }
}

/// Hide the main window; the program keeps running behind its tray icon.
pub fn hide_main_window() {
    let h = shell::main_hwnd();
    if h.0.is_null() {
        return;
    }
    unsafe {
        let _ = ShowWindow(h, SW_HIDE);
        // Nothing is drawn while hidden: hand the window's memory back to Windows. It is paged
        // in again on demand when the window is reopened.
        let _ = K32EmptyWorkingSet(GetCurrentProcess());
    }
}

/// Quit the whole program from the tray thread (the main window may be hidden and asleep).
fn exit_app(shared: &Arc<Shared>) -> ! {
    shared.quit();
    shared.wait_done(std::time::Duration::from_millis(1500));
    std::process::exit(0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brand_icon_scales_cleanly() {
        for size in [16usize, 20, 24, 32, 64] {
            let px = brand_icon_bgra(size);
            assert_eq!(px.len(), size * size * 4);
            // Transparent outer corner, opaque brand centre.
            assert_eq!(px[3], 0);
            let mid = ((size / 2) * size + (size / 2)) * 4;
            assert!(px[mid + 3] > 200);
        }
    }
}
