//! Logged-on user sessions (Remote Desktop Services API).

use super::util::{err_msg, from_wide_ptr, pcwstr, wide};
use crate::model::UserSession;
use std::ffi::c_void;
use windows::Win32::System::RemoteDesktop::{
    ProcessIdToSessionId, WTS_INFO_CLASS, WTS_SESSION_INFOW, WTSDisconnectSession, WTSDomainName,
    WTSEnumerateSessionsW, WTSFreeMemory, WTSLogoffSession, WTSQuerySessionInformationW,
    WTSSendMessageW, WTSUserName,
};
use windows::Win32::UI::WindowsAndMessaging::{MB_ICONINFORMATION, MB_OK, MESSAGEBOX_RESULT};
use windows::core::PWSTR;

pub fn current_session() -> u32 {
    let mut id = 0u32;
    unsafe {
        let _ = ProcessIdToSessionId(std::process::id(), &mut id);
    }
    id
}

unsafe fn query_string(session: u32, class: WTS_INFO_CLASS) -> String {
    unsafe {
        let mut buf = PWSTR::null();
        let mut bytes = 0u32;
        if WTSQuerySessionInformationW(None, session, class, &mut buf, &mut bytes).is_err()
            || buf.is_null()
        {
            return String::new();
        }
        let s = from_wide_ptr(buf.0);
        WTSFreeMemory(buf.0 as *mut c_void);
        s
    }
}

pub fn list() -> Vec<UserSession> {
    let mut out = Vec::new();
    let current = current_session();
    unsafe {
        let mut info: *mut WTS_SESSION_INFOW = std::ptr::null_mut();
        let mut count = 0u32;
        if WTSEnumerateSessionsW(None, 0, 1, &mut info, &mut count).is_err() || info.is_null() {
            return out;
        }
        let sessions = std::slice::from_raw_parts(info, count as usize);
        for s in sessions {
            let user = query_string(s.SessionId, WTSUserName);
            if user.is_empty() {
                continue; // services session, listeners, ...
            }
            let state = match s.State.0 {
                0 => "",
                1 => "Connected",
                2 => "Connecting",
                3 => "Shadowing",
                4 => "Disconnected",
                5 => "Idle",
                _ => "",
            };
            out.push(UserSession {
                session_id: s.SessionId,
                user,
                domain: query_string(s.SessionId, WTSDomainName),
                active: s.State.0 == 0,
                state: state.to_string(),
                is_current: s.SessionId == current,
            });
        }
        WTSFreeMemory(info as *mut c_void);
    }
    out
}

pub fn disconnect(session: u32) -> Result<(), String> {
    unsafe { WTSDisconnectSession(None, session, false) }.map_err(|e| err_msg(&e))
}

pub fn sign_off(session: u32) -> Result<(), String> {
    unsafe { WTSLogoffSession(None, session, false) }.map_err(|e| err_msg(&e))
}

pub fn send_message(session: u32, title: &str, text: &str) -> Result<(), String> {
    let wtitle = wide(title);
    let wtext = wide(text);
    let mut response = MESSAGEBOX_RESULT::default();
    unsafe {
        WTSSendMessageW(
            None,
            session,
            pcwstr(&wtitle),
            ((wtitle.len() - 1) * 2) as u32,
            pcwstr(&wtext),
            ((wtext.len() - 1) * 2) as u32,
            MB_OK | MB_ICONINFORMATION,
            0,
            &mut response,
            false,
        )
    }
    .map_err(|e| err_msg(&e))
}
