//! Startup apps: Run keys and Startup folders, with the enabled state Windows keeps in
//! `Explorer\StartupApproved` (the same place Task Manager writes to).

use super::fileinfo::FileMetaCache;
use super::reg::Key;
use super::util::{expand_env, filetime_now, from_wide_buf, pcwstr, wide};
use crate::model::{StartupInfo, StartupItem, StartupSource};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, IPersistFile,
    STGM_READ,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_SET_VALUE, KEY_WOW64_64KEY,
};
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
use windows::core::Interface;

const RUN: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN32: &str = "Software\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Run";
const APPROVED: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved";

fn approved_location(source: StartupSource) -> (HKEY, &'static str) {
    match source {
        StartupSource::RegistryUser => (HKEY_CURRENT_USER, "Run"),
        StartupSource::RegistryMachine => (HKEY_LOCAL_MACHINE, "Run"),
        StartupSource::RegistryMachine32 => (HKEY_LOCAL_MACHINE, "Run32"),
        StartupSource::FolderUser => (HKEY_CURRENT_USER, "StartupFolder"),
        StartupSource::FolderCommon => (HKEY_LOCAL_MACHINE, "StartupFolder"),
    }
}

/// Enabled unless StartupApproved holds a value whose first byte is odd (0x03, 0x07, ...).
fn is_enabled(source: StartupSource, key_name: &str) -> bool {
    let (root, sub) = approved_location(source);
    let Some(k) = Key::open(
        root,
        &format!("{APPROVED}\\{sub}"),
        KEY_READ | KEY_WOW64_64KEY,
    ) else {
        return true;
    };
    match k.get_binary(key_name) {
        Some(data) if !data.is_empty() => data[0] & 1 == 0,
        _ => true,
    }
}

pub fn set_enabled(item: &StartupItem, enabled: bool) -> Result<(), String> {
    let (root, sub) = approved_location(item.source);
    let key = Key::create(
        root,
        &format!("{APPROVED}\\{sub}"),
        KEY_SET_VALUE | KEY_WOW64_64KEY,
    )?;
    let mut data = [0u8; 12];
    if enabled {
        data[0] = 0x02;
    } else {
        data[0] = 0x03;
        data[4..12].copy_from_slice(&filetime_now().to_le_bytes());
    }
    key.set_binary(&item.key, &data)
}

/// Best effort extraction of the executable from a Run command line.
pub fn command_target(command: &str) -> String {
    let cmd = expand_env(command.trim());
    if let Some(rest) = cmd.strip_prefix('"') {
        if let Some(end) = rest.find('"') {
            return rest[..end].to_string();
        }
        return rest.to_string();
    }
    if std::path::Path::new(&cmd).is_file() {
        return cmd;
    }
    // Unquoted path with spaces: try successively longer prefixes.
    let mut acc = String::new();
    for part in cmd.split(' ') {
        if !acc.is_empty() {
            acc.push(' ');
        }
        acc.push_str(part);
        if std::path::Path::new(&acc).is_file() {
            return acc;
        }
        let with_exe = format!("{acc}.exe");
        if std::path::Path::new(&with_exe).is_file() {
            return with_exe;
        }
    }
    cmd.split(' ').next().unwrap_or("").to_string()
}

fn resolve_shortcut(path: &str) -> Option<(String, String)> {
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let file: IPersistFile = link.cast().ok()?;
        let wpath = wide(path);
        file.Load(pcwstr(&wpath), STGM_READ).ok()?;
        let mut target = [0u16; 1024];
        link.GetPath(&mut target, std::ptr::null_mut(), 0).ok()?;
        let mut args = [0u16; 1024];
        let _ = link.GetArguments(&mut args);
        let target = from_wide_buf(&target);
        (!target.is_empty()).then(|| (target, from_wide_buf(&args)))
    }
}

fn stem(file_name: &str) -> String {
    std::path::Path::new(file_name)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| file_name.to_string())
}

pub fn load(meta: &mut FileMetaCache) -> StartupInfo {
    // Needed for IShellLink on this thread; harmless if already initialised.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let mut items: Vec<StartupItem> = Vec::new();

    let reg_sources = [
        (HKEY_CURRENT_USER, RUN, StartupSource::RegistryUser),
        (HKEY_LOCAL_MACHINE, RUN, StartupSource::RegistryMachine),
        (HKEY_LOCAL_MACHINE, RUN32, StartupSource::RegistryMachine32),
    ];
    for (root, path, source) in reg_sources {
        let Some(key) = Key::open(root, path, KEY_READ | KEY_WOW64_64KEY) else {
            continue;
        };
        for (name, command) in key.string_values() {
            if name.is_empty() || command.trim().is_empty() {
                continue;
            }
            let target = command_target(&command);
            let m = meta.get(&target);
            items.push(StartupItem {
                name: if m.description.is_empty() {
                    name.clone()
                } else {
                    m.description.to_string()
                },
                publisher: m.company.to_string(),
                enabled: is_enabled(source, &name),
                key: name,
                command,
                target,
                source,
            });
        }
    }

    let folders = [
        (std::env::var("APPDATA").ok(), StartupSource::FolderUser),
        (
            std::env::var("ProgramData").ok(),
            StartupSource::FolderCommon,
        ),
    ];
    for (base, source) in folders {
        let Some(base) = base else { continue };
        let dir =
            std::path::Path::new(&base).join("Microsoft\\Windows\\Start Menu\\Programs\\Startup");
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let file_name = entry.file_name().to_string_lossy().to_string();
            if file_name.eq_ignore_ascii_case("desktop.ini") {
                continue;
            }
            let full = path.to_string_lossy().to_string();
            let (target, command) = if file_name.to_ascii_lowercase().ends_with(".lnk") {
                match resolve_shortcut(&full) {
                    Some((t, a)) => {
                        let cmd = if a.is_empty() {
                            t.clone()
                        } else {
                            format!("{t} {a}")
                        };
                        (t, cmd)
                    }
                    None => (full.clone(), full.clone()),
                }
            } else {
                (full.clone(), full.clone())
            };
            let m = meta.get(&target);
            items.push(StartupItem {
                name: if m.description.is_empty() {
                    stem(&file_name)
                } else {
                    m.description.to_string()
                },
                publisher: m.company.to_string(),
                enabled: is_enabled(source, &file_name),
                key: file_name,
                command,
                target,
                source,
            });
        }
    }

    items.sort_by_key(|a| a.name.to_lowercase());

    let bios_time_ms = Key::open_read(
        HKEY_LOCAL_MACHINE,
        "SYSTEM\\CurrentControlSet\\Control\\Session Manager\\Power",
    )
    .and_then(|k| k.get_u32("FwPOSTTime"))
    .filter(|ms| *ms > 0);

    StartupInfo {
        items,
        bios_time_ms,
        loaded: true,
    }
}
