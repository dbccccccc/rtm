//! Per-process network usage from the `Microsoft-Windows-Kernel-Network` ETW provider.
//!
//! Starting a real-time trace session requires administrator rights; without them
//! [`NetTrace::start`] returns `None` and the Network columns stay empty.

use super::util::wide;
use std::collections::HashMap;
use std::mem::size_of;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::System::Diagnostics::Etw::{
    CONTROLTRACE_HANDLE, CloseTrace, ControlTraceW, EVENT_CONTROL_CODE_ENABLE_PROVIDER,
    EVENT_RECORD, EVENT_TRACE_CONTROL_STOP, EVENT_TRACE_LOGFILEW, EVENT_TRACE_PROPERTIES,
    EVENT_TRACE_REAL_TIME_MODE, EnableTraceEx2, OpenTraceW, PROCESS_TRACE_MODE_EVENT_RECORD,
    PROCESS_TRACE_MODE_REAL_TIME, ProcessTrace, StartTraceW, TRACE_LEVEL_INFORMATION,
    WNODE_FLAG_TRACED_GUID,
};
use windows::core::{GUID, PCWSTR, PWSTR};

const SESSION_NAME: &str = "RustTaskManager-Network";
/// Microsoft-Windows-Kernel-Network {7DD42A49-5329-4832-8DFD-43D979153A88}
const KERNEL_NETWORK: GUID = GUID::from_u128(0x7dd42a49_5329_4832_8dfd_43d979153a88);
const KEYWORD_IPV4: u64 = 0x10;
const KEYWORD_IPV6: u64 = 0x20;

/// pid -> (bytes sent, bytes received) since the last [`NetTrace::take`].
static STATS: Mutex<Option<HashMap<u32, (u64, u64)>>> = Mutex::new(None);
static RUNNING: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn on_event(record: *mut EVENT_RECORD) {
    unsafe {
        if record.is_null() {
            return;
        }
        let r = &*record;
        // TCP: 10 send v4, 11 recv v4, 26 send v6, 27 recv v6. UDP: 42/43 (v4), 58/59 (v6).
        let sent = match r.EventHeader.EventDescriptor.Id {
            10 | 26 | 42 | 58 => true,
            11 | 27 | 43 | 59 => false,
            _ => return,
        };
        // Payload starts with: u32 PID, u32 size.
        if r.UserDataLength < 8 || r.UserData.is_null() {
            return;
        }
        let data = r.UserData as *const u32;
        let pid = std::ptr::read_unaligned(data);
        let size = std::ptr::read_unaligned(data.add(1)) as u64;
        if let Ok(mut guard) = STATS.lock() {
            let e = guard
                .get_or_insert_with(HashMap::new)
                .entry(pid)
                .or_insert((0, 0));
            if sent {
                e.0 += size;
            } else {
                e.1 += size;
            }
        }
    }
}

/// Buffer holding `EVENT_TRACE_PROPERTIES` followed by the session name.
fn properties() -> (Vec<u64>, Vec<u16>) {
    let name = wide(SESSION_NAME);
    let size = size_of::<EVENT_TRACE_PROPERTIES>() + name.len() * 2 + 16;
    let mut buf = vec![0u64; size.div_ceil(8)];
    let p = buf.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES;
    unsafe {
        (*p).Wnode.BufferSize = (buf.len() * 8) as u32;
        (*p).Wnode.Flags = WNODE_FLAG_TRACED_GUID;
        (*p).Wnode.ClientContext = 1; // QPC timestamps
        (*p).LogFileMode = EVENT_TRACE_REAL_TIME_MODE;
        (*p).LoggerNameOffset = size_of::<EVENT_TRACE_PROPERTIES>() as u32;
    }
    (buf, name)
}

fn stop_session() {
    let (mut buf, name) = properties();
    unsafe {
        let _ = ControlTraceW(
            CONTROLTRACE_HANDLE::default(),
            PCWSTR(name.as_ptr()),
            buf.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES,
            EVENT_TRACE_CONTROL_STOP,
        );
    }
}

pub struct NetTrace {
    _private: (),
}

impl NetTrace {
    /// Start tracing. Returns `None` when not permitted (not elevated) or unsupported.
    pub fn start() -> Option<NetTrace> {
        if RUNNING.swap(true, Ordering::SeqCst) {
            return Some(NetTrace { _private: () });
        }
        // A previous crash may have left the session behind.
        stop_session();

        let (mut buf, name) = properties();
        let mut session = CONTROLTRACE_HANDLE::default();
        let rc = unsafe {
            StartTraceW(
                &mut session,
                PCWSTR(name.as_ptr()),
                buf.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES,
            )
        };
        if rc.0 != 0 {
            RUNNING.store(false, Ordering::SeqCst);
            return None;
        }
        let rc = unsafe {
            EnableTraceEx2(
                session,
                &KERNEL_NETWORK,
                EVENT_CONTROL_CODE_ENABLE_PROVIDER.0,
                TRACE_LEVEL_INFORMATION as u8,
                KEYWORD_IPV4 | KEYWORD_IPV6,
                0,
                0,
                None,
            )
        };
        if rc.0 != 0 {
            stop_session();
            RUNNING.store(false, Ordering::SeqCst);
            return None;
        }

        // The consumer blocks in ProcessTrace until the session is stopped.
        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<bool>();
        std::thread::Builder::new()
            .name("etw-network".into())
            .spawn(move || unsafe {
                let mut name = wide(SESSION_NAME);
                let mut log = EVENT_TRACE_LOGFILEW {
                    LoggerName: PWSTR(name.as_mut_ptr()),
                    ..Default::default()
                };
                log.Anonymous1.ProcessTraceMode =
                    PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
                log.Anonymous2.EventRecordCallback = Some(on_event);
                let handle = OpenTraceW(&mut log);
                // INVALID_PROCESSTRACE_HANDLE is all bits set (64-bit) or 0xFFFFFFFF (32-bit view).
                if handle.Value == u64::MAX || handle.Value == 0xFFFF_FFFF || handle.Value == 0 {
                    let _ = ready_tx.send(false);
                    return;
                }
                let _ = ready_tx.send(true);
                let _ = ProcessTrace(&[handle], None, None);
                let _ = CloseTrace(handle);
            })
            .ok()?;

        match ready_rx.recv_timeout(std::time::Duration::from_secs(5)) {
            Ok(true) => Some(NetTrace { _private: () }),
            _ => {
                stop_session();
                RUNNING.store(false, Ordering::SeqCst);
                None
            }
        }
    }

    /// Bytes (sent, received) per pid since the previous call.
    pub fn take(&self) -> HashMap<u32, (u64, u64)> {
        STATS
            .lock()
            .ok()
            .and_then(|mut g| g.take())
            .unwrap_or_default()
    }
}

impl Drop for NetTrace {
    fn drop(&mut self) {
        stop_session();
        RUNNING.store(false, Ordering::SeqCst);
    }
}

/// Stop the trace session if it is running (called on exit).
pub fn shutdown() {
    if RUNNING.swap(false, Ordering::SeqCst) {
        stop_session();
    }
}
