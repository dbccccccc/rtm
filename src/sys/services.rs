//! Service enumeration and control through the Service Control Manager.

use super::util::{err_msg, from_wide_ptr, pcwstr, wide};
use crate::model::{Service, ServiceState};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::Win32::System::Services::{
    CloseServiceHandle, ControlService, ENUM_SERVICE_STATUS_PROCESSW, EnumServicesStatusExW,
    OpenSCManagerW, OpenServiceW, QUERY_SERVICE_CONFIGW, QueryServiceConfig2W, QueryServiceConfigW,
    QueryServiceStatus, SC_ENUM_PROCESS_INFO, SC_HANDLE, SERVICE_CONFIG_DESCRIPTION,
    SERVICE_DESCRIPTIONW, SERVICE_STATE_ALL, SERVICE_STATUS, SERVICE_WIN32, StartServiceW,
};
use windows::core::PCWSTR;

const SC_MANAGER_CONNECT: u32 = 0x0001;
const SC_MANAGER_ENUMERATE_SERVICE: u32 = 0x0004;
const SERVICE_QUERY_CONFIG: u32 = 0x0001;
const SERVICE_QUERY_STATUS: u32 = 0x0004;
const SERVICE_START: u32 = 0x0010;
const SERVICE_STOP: u32 = 0x0020;
const SERVICE_CONTROL_STOP: u32 = 1;
const SERVICE_ACCEPT_STOP: u32 = 1;

struct ScHandle(SC_HANDLE);
impl Drop for ScHandle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseServiceHandle(self.0);
        }
    }
}

fn state_from(raw: u32) -> ServiceState {
    match raw {
        1 => ServiceState::Stopped,
        2 => ServiceState::StartPending,
        3 => ServiceState::StopPending,
        4 => ServiceState::Running,
        5 => ServiceState::ContinuePending,
        6 => ServiceState::PausePending,
        7 => ServiceState::Paused,
        _ => ServiceState::Stopped,
    }
}

#[derive(Clone, Default)]
struct Config {
    description: Arc<str>,
    group: Arc<str>,
    start_type: Arc<str>,
}

/// Lists services; the slow per-service configuration is read once and cached.
#[derive(Default)]
pub struct ServiceSampler {
    configs: HashMap<String, Config>,
}

impl ServiceSampler {
    pub fn list(&mut self) -> Vec<Service> {
        let mut out = Vec::new();
        unsafe {
            let Ok(scm) = OpenSCManagerW(
                PCWSTR::null(),
                PCWSTR::null(),
                SC_MANAGER_CONNECT | SC_MANAGER_ENUMERATE_SERVICE,
            ) else {
                return out;
            };
            let scm = ScHandle(scm);

            let mut needed = 0u32;
            let mut returned = 0u32;
            let mut resume = 0u32;
            let _ = EnumServicesStatusExW(
                scm.0,
                SC_ENUM_PROCESS_INFO,
                SERVICE_WIN32,
                SERVICE_STATE_ALL,
                None,
                &mut needed,
                &mut returned,
                Some(&mut resume),
                PCWSTR::null(),
            );
            if needed == 0 {
                return out;
            }
            // u64 backing store for alignment; a little slack in case services were added meanwhile.
            let mut buf = vec![0u64; (needed as usize + 16 * 1024).div_ceil(8)];
            let bytes = std::slice::from_raw_parts_mut(buf.as_mut_ptr() as *mut u8, buf.len() * 8);
            resume = 0;
            if EnumServicesStatusExW(
                scm.0,
                SC_ENUM_PROCESS_INFO,
                SERVICE_WIN32,
                SERVICE_STATE_ALL,
                Some(bytes),
                &mut needed,
                &mut returned,
                Some(&mut resume),
                PCWSTR::null(),
            )
            .is_err()
            {
                return out;
            }
            let items = std::slice::from_raw_parts(
                buf.as_ptr() as *const ENUM_SERVICE_STATUS_PROCESSW,
                returned as usize,
            );
            out.reserve(items.len());
            for it in items {
                let name = from_wide_ptr(it.lpServiceName.0);
                let display = from_wide_ptr(it.lpDisplayName.0);
                let st = &it.ServiceStatusProcess;
                let cfg = match self.configs.get(&name) {
                    Some(c) => c.clone(),
                    None => {
                        let c = read_config(scm.0, &name);
                        self.configs.insert(name.clone(), c.clone());
                        c
                    }
                };
                out.push(Service {
                    name: Arc::from(name.as_str()),
                    display: Arc::from(display.as_str()),
                    description: cfg.description,
                    group: cfg.group,
                    start_type: cfg.start_type,
                    pid: st.dwProcessId,
                    state: state_from(st.dwCurrentState.0),
                    can_stop: st.dwControlsAccepted & SERVICE_ACCEPT_STOP != 0,
                });
            }
        }
        out.sort_by_key(|a| a.name.to_lowercase());
        out
    }
}

unsafe fn read_config(scm: SC_HANDLE, name: &str) -> Config {
    let mut cfg = Config {
        description: Arc::from(""),
        group: Arc::from(""),
        start_type: Arc::from(""),
    };
    unsafe {
        let wname = wide(name);
        let Ok(svc) = OpenServiceW(scm, pcwstr(&wname), SERVICE_QUERY_CONFIG) else {
            return cfg;
        };
        let svc = ScHandle(svc);

        let mut needed = 0u32;
        let _ = QueryServiceConfigW(svc.0, None, 0, &mut needed);
        if needed > 0 {
            let mut buf = vec![0u64; (needed as usize).div_ceil(8) + 1];
            if QueryServiceConfigW(
                svc.0,
                Some(buf.as_mut_ptr() as *mut QUERY_SERVICE_CONFIGW),
                (buf.len() * 8) as u32,
                &mut needed,
            )
            .is_ok()
            {
                let c = &*(buf.as_ptr() as *const QUERY_SERVICE_CONFIGW);
                cfg.start_type = Arc::from(match c.dwStartType.0 {
                    0 => "Boot",
                    1 => "System",
                    2 => "Automatic",
                    3 => "Manual",
                    4 => "Disabled",
                    _ => "",
                });
                // Task Manager's "Group" is the svchost group: `svchost.exe -k <group>`.
                let path = from_wide_ptr(c.lpBinaryPathName.0);
                let lower = path.to_ascii_lowercase();
                if let Some(pos) = lower.find(" -k ") {
                    let rest = path[pos + 4..].trim();
                    let group = rest.split_whitespace().next().unwrap_or("");
                    cfg.group = Arc::from(group.trim_matches('"'));
                }
            }
        }

        let mut needed = 0u32;
        let _ = QueryServiceConfig2W(svc.0, SERVICE_CONFIG_DESCRIPTION, None, &mut needed);
        if needed > 0 {
            let mut buf = vec![0u64; (needed as usize).div_ceil(8) + 1];
            let bytes = std::slice::from_raw_parts_mut(buf.as_mut_ptr() as *mut u8, buf.len() * 8);
            if QueryServiceConfig2W(svc.0, SERVICE_CONFIG_DESCRIPTION, Some(bytes), &mut needed)
                .is_ok()
            {
                let d = &*(buf.as_ptr() as *const SERVICE_DESCRIPTIONW);
                cfg.description = Arc::from(from_wide_ptr(d.lpDescription.0).as_str());
            }
        }
    }
    cfg
}

fn open_service(name: &str, access: u32) -> Result<(ScHandle, ScHandle), String> {
    unsafe {
        let scm = OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT)
            .map_err(|e| err_msg(&e))?;
        let scm = ScHandle(scm);
        let wname = wide(name);
        let svc = OpenServiceW(scm.0, pcwstr(&wname), access).map_err(|e| err_msg(&e))?;
        Ok((scm, ScHandle(svc)))
    }
}

fn wait_for(svc: &ScHandle, wanted: u32, timeout: Duration) -> Result<(), String> {
    let start = Instant::now();
    loop {
        let mut st = SERVICE_STATUS::default();
        unsafe { QueryServiceStatus(svc.0, &mut st) }.map_err(|e| err_msg(&e))?;
        if st.dwCurrentState.0 == wanted {
            return Ok(());
        }
        if start.elapsed() > timeout {
            return Err(crate::i18n::tr("The service did not respond in a timely fashion.").into());
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

pub fn start(name: &str) -> Result<(), String> {
    let (_scm, svc) = open_service(name, SERVICE_START | SERVICE_QUERY_STATUS)?;
    unsafe { StartServiceW(svc.0, None) }.map_err(|e| err_msg(&e))?;
    wait_for(&svc, 4, Duration::from_secs(30))
}

pub fn stop(name: &str) -> Result<(), String> {
    let (_scm, svc) = open_service(name, SERVICE_STOP | SERVICE_QUERY_STATUS)?;
    let mut st = SERVICE_STATUS::default();
    unsafe { ControlService(svc.0, SERVICE_CONTROL_STOP, &mut st) }.map_err(|e| err_msg(&e))?;
    wait_for(&svc, 1, Duration::from_secs(30))
}

pub fn restart(name: &str) -> Result<(), String> {
    // Stopping a service that is already stopped is fine for a restart.
    if let Err(e) = stop(name) {
        let (_scm, svc) = open_service(name, SERVICE_QUERY_STATUS)?;
        let mut st = SERVICE_STATUS::default();
        unsafe { QueryServiceStatus(svc.0, &mut st) }.map_err(|e| err_msg(&e))?;
        if st.dwCurrentState.0 != 1 {
            return Err(e);
        }
    }
    start(name)
}
