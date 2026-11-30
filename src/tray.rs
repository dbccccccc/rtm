//! Live meter in the notification area (the "tray" at the end of the taskbar).
//!
//! One icon with a bar each for CPU, memory, GPU and disk - or one small history graph per
//! resource. The icon is redrawn from the sampler's latest snapshot, so it costs nothing extra to
//! measure; it lives on its own thread with a hidden window, independent of the main window, which
//! is why the meter keeps working while the main window is closed.

use crate::collector::Shared;
use crate::i18n::tr;
use crate::settings::{MeterMetrics, Settings, Tab, TaskbarStyle, TrayStyle};
use crate::sys::shell;
use crate::sys::util::{pcwstr, wide};
use crate::taskbar::{self, NET_RGB_DARK, fmt_net_bytes, nice_scale, sum_hist_scaled};
use std::cell::RefCell;
use std::ffi::c_void;
use std::sync::atomic::{AtomicIsize, AtomicU8, Ordering};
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
const WM_REFRESH: u32 = WM_APP + 2;
const WM_BALLOON: u32 = WM_APP + 3;
const WM_SHUTDOWN: u32 = WM_APP + 4;

const WM_LBUTTONUP: u32 = 0x0202;
const WM_RBUTTONUP: u32 = 0x0205;
const WM_CONTEXTMENU: u32 = 0x007B;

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

/// What the tray or taskbar widget asks the main window to do.
pub enum TrayCommand {
    Open(Option<Tab>),
    RunTask,
    /// Settings were modified from a tray/taskbar context menu and saved to disk.
    SettingsUpdated,
}

static TRAY_HWND: AtomicIsize = AtomicIsize::new(0);
static STYLE: AtomicU8 = AtomicU8::new(0);
static METRICS: AtomicU8 = AtomicU8::new(0x1f);
static BALLOON: Mutex<Option<(String, String)>> = Mutex::new(None);

fn style_to_u8(s: TrayStyle) -> u8 {
    match s {
        TrayStyle::Off => 0,
        TrayStyle::Meter => 1,
        TrayStyle::Graphs => 2,
    }
}

// ---------------------------------------------------------------------------------------------
// Icon drawing (plain pixel buffers, so it can be unit tested)
// ---------------------------------------------------------------------------------------------

const TILE: [u8; 3] = [0x1b, 0x1f, 0x24];
const TRACK: [u8; 3] = [0x3a, 0x40, 0x49];
pub const CPU_RGB: [u8; 3] = [0x33, 0x8c, 0xed];
pub const MEM_RGB: [u8; 3] = [0xe7, 0x66, 0x24];
pub const GPU_RGB: [u8; 3] = [0xe2, 0x4d, 0x8b];
pub const DISK_RGB: [u8; 3] = [0x00, 0xa8, 0x88];
pub const NET_RGB: [u8; 3] = NET_RGB_DARK;

/// A dark rounded tile; pixels are BGRA with alpha 0 or 255 only.
fn tile(size: usize) -> Vec<u8> {
    let mut px = vec![0u8; size * size * 4];
    let r = (size as f32 / 5.0).max(2.0);
    for y in 0..size {
        for x in 0..size {
            // distance to the nearest corner circle centre, if inside a corner square
            let cx = if (x as f32) < r {
                r
            } else if (x as f32) > size as f32 - 1.0 - r {
                size as f32 - 1.0 - r
            } else {
                x as f32
            };
            let cy = if (y as f32) < r {
                r
            } else if (y as f32) > size as f32 - 1.0 - r {
                size as f32 - 1.0 - r
            } else {
                y as f32
            };
            let (dx, dy) = (x as f32 - cx, y as f32 - cy);
            if dx * dx + dy * dy <= r * r + 0.5 {
                put(&mut px, size, x, y, TILE);
            }
        }
    }
    px
}

fn put(px: &mut [u8], size: usize, x: usize, y: usize, rgb: [u8; 3]) {
    let i = (y * size + x) * 4;
    px[i] = rgb[2];
    px[i + 1] = rgb[1];
    px[i + 2] = rgb[0];
    px[i + 3] = 255;
}

/// One vertical bar per value (each 0..=1), left to right.
pub fn render_meter(size: usize, values: &[(f32, [u8; 3])]) -> Vec<u8> {
    let mut px = tile(size);
    let n = values.len().max(1);
    let pad = (size / 8).max(1);
    let avail = size - 2 * pad;
    let gap = (size / 16).max(1);
    let bar_w = ((avail.saturating_sub((n - 1) * gap)) / n).max(1);
    let used = n * bar_w + (n - 1) * gap;
    let x0 = pad + avail.saturating_sub(used) / 2;
    let (top, bottom) = (pad, size - pad);
    let height = bottom - top;
    for (i, (v, rgb)) in values.iter().enumerate() {
        // Always at least one pixel, so a resource at 0 % is still visibly "there".
        let filled = ((v.clamp(0.0, 1.0) * height as f32).round() as usize).clamp(1, height);
        for x in x0 + i * (bar_w + gap)..(x0 + i * (bar_w + gap) + bar_w).min(size) {
            for y in top..bottom {
                put(
                    &mut px,
                    size,
                    x,
                    y,
                    if y >= bottom - filled { *rgb } else { TRACK },
                );
            }
        }
    }
    px
}

/// A small filled history graph (values 0..=100, newest last).
pub fn render_graph(size: usize, hist: &[f32], rgb: [u8; 3]) -> Vec<u8> {
    let mut px = tile(size);
    let pad = (size / 8).max(1);
    let (cols, rows) = (size - 2 * pad, size - 2 * pad);
    let dim = [rgb[0] / 2 + 10, rgb[1] / 2 + 10, rgb[2] / 2 + 10];
    for c in 0..cols {
        // right-aligned: the last column is the newest sample
        let Some(idx) = hist.len().checked_sub(cols - c) else {
            continue;
        };
        let h =
            ((hist[idx].clamp(0.0, 100.0) / 100.0 * rows as f32).round() as usize).clamp(1, rows);
        for r in 0..h {
            let y = size - pad - 1 - r;
            put(
                &mut px,
                size,
                pad + c,
                y,
                if r + 1 == h { rgb } else { dim },
            );
        }
    }
    px
}

unsafe fn make_icon(size: usize, bgra: &[u8]) -> Option<HICON> {
    unsafe {
        let s = size as i32;
        let color = CreateBitmap(s, s, 1, 32, Some(bgra.as_ptr() as *const c_void));
        // 1 bpp mask, rows padded to 16 bits; all zero = "use the colour bitmap's alpha".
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
    /// Icons currently in the tray: (id, handle).
    icons: Vec<(u32, HICON)>,
    applied_style: u8,
    taskbar_created: u32,
    icon_px: usize,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

struct Reading {
    id: u32,
    value: Option<f32>,
    hist: Vec<f32>,
    rgb: [u8; 3],
    tip_line: String,
}

fn readings(shared: &Shared, metrics: MeterMetrics) -> Vec<Reading> {
    let snap = shared.snapshot();
    let p = &snap.perf;
    let disk = p
        .disks
        .iter()
        .filter(|d| d.has_perf)
        .max_by(|a, b| a.active_pct.total_cmp(&b.active_pct));
    let gpu = p
        .gpus
        .iter()
        .filter(|g| g.has_counters)
        .max_by(|a, b| a.usage.total_cmp(&b.usage));

    let mut out = Vec::with_capacity(5);
    if metrics.network && !p.nets.is_empty() {
        let up_bytes: f64 = p.nets.iter().map(|n| n.send_bps).sum::<f64>() / 8.0;
        let down_bytes: f64 = p.nets.iter().map(|n| n.recv_bps).sum::<f64>() / 8.0;
        let total_hist = sum_hist_scaled(
            p.nets
                .iter()
                .flat_map(|n| [n.hist_send.as_slice(), n.hist_recv.as_slice()]),
            0.125,
        );
        let peak = total_hist
            .iter()
            .copied()
            .fold(0.0f32, f32::max)
            .max((up_bytes + down_bytes) as f32);
        let scale = nice_scale(peak, 10_240.0);
        let pct = ((up_bytes + down_bytes) as f32 / scale * 100.0).clamp(0.0, 100.0);
        let hist: Vec<f32> = total_hist
            .into_iter()
            .map(|v| (v / scale * 100.0).clamp(0.0, 100.0))
            .collect();
        out.push(Reading {
            id: 5,
            value: Some(pct),
            hist,
            rgb: NET_RGB,
            tip_line: format!(
                "{}  \u{2191}{}  \u{2193}{}",
                tr("Network"),
                fmt_net_bytes(up_bytes),
                fmt_net_bytes(down_bytes)
            ),
        });
    }
    if metrics.cpu {
        out.push(Reading {
            id: 1,
            value: Some(p.cpu.usage),
            hist: p.cpu.hist_usage.clone(),
            rgb: CPU_RGB,
            tip_line: format!("CPU  {:.0}%", p.cpu.usage),
        });
    }
    if metrics.memory {
        let pct = p.mem.used_pct();
        out.push(Reading {
            id: 2,
            value: Some(pct),
            hist: p.mem.hist_used_pct.clone(),
            rgb: MEM_RGB,
            tip_line: format!(
                "{}  {:.0}% ({:.1} / {:.1} GB)",
                tr("Memory"),
                pct,
                p.mem.in_use() as f64 / 1073741824.0,
                p.mem.total as f64 / 1073741824.0
            ),
        });
    }
    if metrics.gpu {
        out.push(Reading {
            id: 3,
            value: gpu.map(|g| g.usage),
            hist: gpu.map(|g| g.hist_usage.clone()).unwrap_or_default(),
            rgb: GPU_RGB,
            tip_line: format!("GPU  {:.0}%", gpu.map(|g| g.usage).unwrap_or(0.0)),
        });
    }
    if metrics.disk {
        out.push(Reading {
            id: 4,
            value: disk.map(|d| d.active_pct),
            hist: disk.map(|d| d.hist_active.clone()).unwrap_or_default(),
            rgb: DISK_RGB,
            tip_line: format!("{}  {:.0}%", tr("Disk"), disk.map(|d| d.active_pct).unwrap_or(0.0)),
        });
    }
    out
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
    fn remove_all(&mut self, hwnd: HWND) {
        for (id, icon) in self.icons.drain(..) {
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &notify_data(hwnd, id));
                let _ = DestroyIcon(icon);
            }
        }
    }

    /// Bring the tray in line with the wanted style and the latest sample.
    fn refresh(&mut self, hwnd: HWND, force_add: bool) {
        let style = STYLE.load(Ordering::Relaxed);
        if style != self.applied_style || force_add {
            self.remove_all(hwnd);
            self.applied_style = style;
        }
        if style == 0 {
            return;
        }
        let metrics = MeterMetrics::from_bits(METRICS.load(Ordering::Relaxed));
        let all = readings(&self.shared, metrics);
        let present: Vec<&Reading> = all.iter().filter(|r| r.value.is_some()).collect();

        // (id, pixels, tooltip)
        let mut wanted: Vec<(u32, Vec<u8>, String)> = Vec::new();
        if style == 1 {
            if !present.is_empty() {
                let bars: Vec<(f32, [u8; 3])> = present
                    .iter()
                    .map(|r| (r.value.unwrap_or(0.0) / 100.0, r.rgb))
                    .collect();
                let mut tip = String::from("Rust Task Manager");
                for r in &present {
                    tip.push('\n');
                    tip.push_str(&r.tip_line);
                }
                wanted.push((1, render_meter(self.icon_px, &bars), tip));
            }
        } else {
            for r in &present {
                wanted.push((r.id, render_graph(self.icon_px, &r.hist, r.rgb), r.tip_line.clone()));
            }
        }

        // Drop icons that are no longer wanted (e.g. GPU counters went away).
        let keep: Vec<u32> = wanted.iter().map(|w| w.0).collect();
        let (stay, gone): (Vec<_>, Vec<_>) =
            self.icons.drain(..).partition(|(id, _)| keep.contains(id));
        self.icons = stay;
        for (id, icon) in gone {
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &notify_data(hwnd, id));
                let _ = DestroyIcon(icon);
            }
        }

        for (id, pixels, tip) in wanted {
            let Some(icon) = (unsafe { make_icon(self.icon_px, &pixels) }) else {
                continue;
            };
            let mut data = notify_data(hwnd, id);
            data.uFlags = NIF_ICON | NIF_TIP | NIF_MESSAGE;
            data.uCallbackMessage = WM_TRAY;
            data.hIcon = icon;
            copy_to(&mut data.szTip, &tip);
            let existing = self.icons.iter().position(|(i, _)| *i == id);
            let ok = unsafe {
                Shell_NotifyIconW(
                    if existing.is_some() {
                        NIM_MODIFY
                    } else {
                        NIM_ADD
                    },
                    &data,
                )
            }
            .as_bool();
            match (existing, ok) {
                (Some(pos), _) => {
                    let old = std::mem::replace(&mut self.icons[pos].1, icon);
                    unsafe {
                        let _ = DestroyIcon(old);
                    }
                }
                (None, true) => self.icons.push((id, icon)),
                (None, false) => unsafe {
                    // The taskbar is not there (yet); "TaskbarCreated" will bring us back.
                    let _ = DestroyIcon(icon);
                },
            }
        }
    }

    fn balloon(&mut self, hwnd: HWND) {
        let Some((title, text)) = BALLOON.lock().ok().and_then(|mut b| b.take()) else {
            return;
        };
        let Some((id, _)) = self.icons.first() else {
            return;
        };
        let mut data = notify_data(hwnd, *id);
        data.uFlags = NIF_INFO;
        data.dwInfoFlags = NIIF_NONE;
        copy_to(&mut data.szInfoTitle, &title);
        copy_to(&mut data.szInfo, &text);
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &data);
        }
    }

    fn menu(&mut self, hwnd: HWND) {
        let cur_metrics = MeterMetrics::from_bits(METRICS.load(Ordering::Relaxed));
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
                item(metrics_menu, CMD_METRIC_NET, tr("Network"), cur_metrics.network);
                item(metrics_menu, CMD_METRIC_CPU, "CPU", cur_metrics.cpu);
                item(metrics_menu, CMD_METRIC_GPU, "GPU", cur_metrics.gpu);
                item(metrics_menu, CMD_METRIC_MEM, tr("Memory"), cur_metrics.memory);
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
                    self.mutate_settings(hwnd, |s| {
                        s.taskbar = if show {
                            TaskbarStyle::Graph
                        } else {
                            TaskbarStyle::Off
                        };
                    });
                }
                CMD_METRIC_NET => {
                    self.mutate_settings(hwnd, |s| s.meter_metrics.network = !s.meter_metrics.network)
                }
                CMD_METRIC_CPU => {
                    self.mutate_settings(hwnd, |s| s.meter_metrics.cpu = !s.meter_metrics.cpu)
                }
                CMD_METRIC_GPU => {
                    self.mutate_settings(hwnd, |s| s.meter_metrics.gpu = !s.meter_metrics.gpu)
                }
                CMD_METRIC_MEM => {
                    self.mutate_settings(hwnd, |s| s.meter_metrics.memory = !s.meter_metrics.memory)
                }
                CMD_METRIC_DISK => {
                    self.mutate_settings(hwnd, |s| s.meter_metrics.disk = !s.meter_metrics.disk)
                }
                CMD_AUTOSTART => {
                    let _ = shell::set_autostart(!shell::autostart_enabled());
                }
                CMD_EXIT => {
                    self.remove_all(hwnd);
                    taskbar::shutdown();
                    exit_app(&self.shared);
                }
                _ => {}
            }
        }
    }

    fn mutate_settings(&mut self, hwnd: HWND, f: impl FnOnce(&mut Settings)) {
        let updated = Settings::update_on_disk(f);
        METRICS.store(updated.meter_metrics.to_bits(), Ordering::Relaxed);
        taskbar::set_config(updated.taskbar, updated.meter_metrics, updated.taskbar_offset_x);
        self.shared.set_tray_active(
            (updated.tray != TrayStyle::Off || updated.taskbar != TaskbarStyle::Off)
                && updated.meter_metrics.any(),
        );
        let _ = self.commands.send(TrayCommand::SettingsUpdated);
        (self.repaint)();
        self.refresh(hwnd, false);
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
                    WM_LBUTTONUP => {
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
            WM_REFRESH => {
                state.refresh(hwnd, false);
                true
            }
            WM_BALLOON => {
                state.balloon(hwnd);
                true
            }
            WM_SHUTDOWN => {
                state.remove_all(hwnd);
                unsafe { PostQuitMessage(0) };
                true
            }
            m if m == state.taskbar_created && m != 0 => {
                // Explorer restarted: our icons are gone, put them back.
                state.icons.clear();
                state.refresh(hwnd, true);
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

/// Start the tray thread. `repaint` wakes the main window after the tray asked it for something.
pub fn spawn(
    shared: Arc<Shared>,
    style: TrayStyle,
    metrics: MeterMetrics,
    commands: Sender<TrayCommand>,
    repaint: impl Fn() + Send + 'static,
) {
    STYLE.store(style_to_u8(style), Ordering::Relaxed);
    METRICS.store(metrics.to_bits(), Ordering::Relaxed);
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
                *s.borrow_mut() = Some(State {
                    shared,
                    commands,
                    repaint: Box::new(repaint),
                    icons: Vec::new(),
                    applied_style: 0,
                    taskbar_created: RegisterWindowMessageW(pcwstr(&created)),
                    icon_px: (GetSystemMetrics(SM_CXSMICON).clamp(16, 64)) as usize,
                });
            });
            TRAY_HWND.store(hwnd.0 as isize, Ordering::Relaxed);
            let _ = PostMessageW(Some(hwnd), WM_REFRESH, WPARAM(0), LPARAM(0));

            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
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

/// A new sample is available (called from the sampler thread).
pub fn notify_update() {
    if STYLE.load(Ordering::Relaxed) != 0 {
        post(WM_REFRESH);
    }
}

pub fn set_style(style: TrayStyle) {
    STYLE.store(style_to_u8(style), Ordering::Relaxed);
    post(WM_REFRESH);
}

pub fn set_metrics(metrics: MeterMetrics) {
    METRICS.store(metrics.to_bits(), Ordering::Relaxed);
    post(WM_REFRESH);
}

pub fn is_active() -> bool {
    STYLE.load(Ordering::Relaxed) != 0
        && METRICS.load(Ordering::Relaxed) != 0
        && TRAY_HWND.load(Ordering::Relaxed) != 0
}

/// Show a notification from the tray icon.
pub fn balloon(title: &str, text: &str) {
    if let Ok(mut b) = BALLOON.lock() {
        *b = Some((title.to_string(), text.to_string()));
    }
    post(WM_BALLOON);
}

/// Remove the icons (on exit).
pub fn shutdown() {
    post(WM_SHUTDOWN);
    // Give the tray thread a moment to delete its icons before the process ends.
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

    fn pixel(px: &[u8], size: usize, x: usize, y: usize) -> [u8; 4] {
        let i = (y * size + x) * 4;
        [px[i + 2], px[i + 1], px[i], px[i + 3]]
    }

    #[test]
    fn meter_bars_reflect_values() {
        for size in [16usize, 20, 24, 32] {
            let px = render_meter(
                size,
                &[
                    (1.0, CPU_RGB),
                    (0.5, MEM_RGB),
                    (0.0, GPU_RGB),
                    (0.25, DISK_RGB),
                ],
            );
            assert_eq!(px.len(), size * size * 4);
            // corners are transparent, the centre is opaque
            assert_eq!(pixel(&px, size, 0, 0)[3], 0);
            assert_eq!(pixel(&px, size, size / 2, size / 2)[3], 255);
            // alpha is only ever 0 or 255
            assert!(px.chunks_exact(4).all(|p| p[3] == 0 || p[3] == 255));
            let count = |rgb: [u8; 3]| {
                px.chunks_exact(4)
                    .filter(|p| p[2] == rgb[0] && p[1] == rgb[1] && p[0] == rgb[2])
                    .count()
            };
            // full bar > half bar > quarter bar > empty bar (which still shows one row)
            assert!(count(CPU_RGB) > count(MEM_RGB));
            assert!(count(MEM_RGB) > count(DISK_RGB));
            assert!(count(DISK_RGB) > count(GPU_RGB));
            assert!(count(GPU_RGB) > 0);
        }
    }

    /// Not a check: when `RTM_TRAY_PREVIEW` names a file, writes the icons as raw BGRA
    /// (five 32x32 images: the meter, then one graph each) for the README picture.
    #[test]
    fn write_preview_when_asked() {
        let Ok(path) = std::env::var("RTM_TRAY_PREVIEW") else {
            return;
        };
        let wave = |base: f32, amp: f32| -> Vec<f32> {
            (0..60)
                .map(|i| {
                    (base + amp * ((i as f32) * 0.45).sin() + amp * 0.5 * ((i as f32) * 1.3).cos())
                        .clamp(2.0, 100.0)
                })
                .collect()
        };
        let (cpu, mem, gpu, disk) = (
            wave(38.0, 22.0),
            wave(61.0, 3.0),
            wave(24.0, 16.0),
            wave(9.0, 8.0),
        );
        let last = |h: &Vec<f32>| h[h.len() - 1] / 100.0;
        let mut out = render_meter(
            32,
            &[
                (last(&cpu), CPU_RGB),
                (last(&mem), MEM_RGB),
                (last(&gpu), GPU_RGB),
                (last(&disk), DISK_RGB),
            ],
        );
        for (h, rgb) in [
            (&cpu, CPU_RGB),
            (&mem, MEM_RGB),
            (&gpu, GPU_RGB),
            (&disk, DISK_RGB),
        ] {
            out.extend(render_graph(32, h, rgb));
        }
        std::fs::write(path, out).unwrap();
    }

    #[test]
    fn graph_is_right_aligned() {
        let size = 16;
        let px = render_graph(size, &[100.0], CPU_RGB);
        let pad = 2;
        // newest sample fills the right-most column up to the top
        assert_eq!(&pixel(&px, size, size - pad - 1, pad)[..3], &CPU_RGB);
        // nothing was recorded for the left-most column
        assert_eq!(&pixel(&px, size, pad, size - pad - 1)[..3], &TILE);
        // more samples than columns, or none at all, must not panic
        let _ = render_graph(size, &vec![50.0; 500], MEM_RGB);
        let _ = render_graph(size, &[], MEM_RGB);
        let _ = render_meter(size, &[]);
    }
}
