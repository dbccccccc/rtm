//! Built-in setup: `rtm --install` and `rtm --uninstall`.
//!
//! Installing copies the program to `Program Files`, adds a Start menu shortcut and an entry in
//! Windows' "Installed apps" list, and (unless `--keep-taskmgr` is given) registers it as the
//! program Windows starts instead of Task Manager. Uninstalling undoes every one of those steps.
//! Nothing here runs unless the user asks for it, and Windows asks for consent (UAC) first.

use crate::i18n::{tr, trf};
use crate::sys::process::{self, ProcessSampler};
use crate::sys::reg::{self, Key};
use crate::sys::shell;
use crate::sys::util::{pcwstr, wide};
use std::path::{Path, PathBuf};
use std::time::Duration;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, IPersistFile,
};
use windows::Win32::System::Registry::{
    HKEY_LOCAL_MACHINE, KEY_READ, KEY_SET_VALUE, KEY_WOW64_64KEY,
};
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
use windows::Win32::UI::WindowsAndMessaging::{
    MB_ICONERROR, MB_ICONINFORMATION, MB_OK, MessageBoxW,
};
use windows::core::Interface;

const APP_NAME: &str = "Rust Task Manager";
const UNINSTALL_KEY: &str =
    "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\RustTaskManager";
const UNINSTALL_KEY_INNO: &str =
    "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\RustTaskManager_is1";

pub fn install_dir() -> PathBuf {
    let base = std::env::var_os("ProgramFiles")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("C:\\Program Files"));
    base.join(APP_NAME)
}

pub fn installed_exe() -> PathBuf {
    install_dir().join("rtm.exe")
}

fn same_path(a: &Path, b: &Path) -> bool {
    a.to_string_lossy()
        .eq_ignore_ascii_case(&b.to_string_lossy())
}

/// Is the running program the installed copy?
pub fn running_installed_copy() -> bool {
    std::env::current_exe()
        .map(|e| same_path(&e, &installed_exe()))
        .unwrap_or(false)
}

/// Has setup been run on this PC?
pub fn is_installed() -> bool {
    installed_exe().is_file()
        && (Key::open(
            HKEY_LOCAL_MACHINE,
            UNINSTALL_KEY,
            KEY_READ | KEY_WOW64_64KEY,
        )
        .is_some()
            || Key::open(
                HKEY_LOCAL_MACHINE,
                UNINSTALL_KEY_INNO,
                KEY_READ | KEY_WOW64_64KEY,
            )
            .is_some())
}

fn start_menu_shortcut() -> PathBuf {
    let base = std::env::var_os("ProgramData")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("C:\\ProgramData"));
    base.join("Microsoft\\Windows\\Start Menu\\Programs")
        .join(format!("{APP_NAME}.lnk"))
}

fn message(text: &str, error: bool) {
    let wtext = wide(text);
    let wtitle = wide(&trf("{0} Setup", &[&APP_NAME]));
    unsafe {
        MessageBoxW(
            None,
            pcwstr(&wtext),
            pcwstr(&wtitle),
            MB_OK
                | if error {
                    MB_ICONERROR
                } else {
                    MB_ICONINFORMATION
                },
        );
    }
}

/// Ask Windows to run this same command line elevated. Returns true when that was started.
fn relaunch_elevated(args: &[String]) -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let params = args
        .iter()
        .map(|a| {
            if a.contains(' ') {
                format!("\"{a}\"")
            } else {
                a.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    shell::execute(&exe.to_string_lossy(), &params, Some("runas"), 0).is_ok()
}

/// Ask Windows to delete a file or an empty folder during the next restart.
fn delete_at_restart(path: &Path) {
    use windows::Win32::Storage::FileSystem::{MOVEFILE_DELAY_UNTIL_REBOOT, MoveFileExW};
    let w = wide(&path.to_string_lossy());
    unsafe {
        let _ = MoveFileExW(
            pcwstr(&w),
            windows::core::PCWSTR::null(),
            MOVEFILE_DELAY_UNTIL_REBOOT,
        );
    }
}

/// End other running copies of the program that would block replacing or deleting its files.
fn stop_running_copies(paths: &[&Path]) {
    let mut sampler = ProcessSampler::new(1);
    let mut procs = sampler.sample();
    sampler.resolve_pending(Duration::from_secs(3));
    sampler.apply_resolved(&mut procs);
    let me = std::process::id();
    let mut stopped = false;
    for p in procs
        .iter()
        .filter(|p| p.pid != me && p.name.eq_ignore_ascii_case("rtm.exe"))
    {
        if paths.iter().any(|path| same_path(Path::new(&*p.exe), path)) {
            stopped |= process::terminate(p.pid).is_ok();
        }
    }
    if stopped {
        std::thread::sleep(Duration::from_millis(600));
    }
}

fn create_shortcut(link: &Path, target: &Path) -> Result<(), String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let shell_link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)
            .map_err(|e| crate::sys::util::err_msg(&e))?;
        let wtarget = wide(&target.to_string_lossy());
        shell_link
            .SetPath(pcwstr(&wtarget))
            .map_err(|e| crate::sys::util::err_msg(&e))?;
        let wdesc = wide(tr("See and manage what is running on this PC"));
        let _ = shell_link.SetDescription(pcwstr(&wdesc));
        let file: IPersistFile = shell_link
            .cast()
            .map_err(|e| crate::sys::util::err_msg(&e))?;
        let wlink = wide(&link.to_string_lossy());
        file.Save(pcwstr(&wlink), true)
            .map_err(|e| crate::sys::util::err_msg(&e))
    }
}

fn register_uninstaller(exe: &Path) -> Result<(), String> {
    let key = Key::create(
        HKEY_LOCAL_MACHINE,
        UNINSTALL_KEY,
        KEY_SET_VALUE | KEY_WOW64_64KEY,
    )?;
    let exe_s = exe.to_string_lossy();
    key.set_string("DisplayName", APP_NAME)?;
    key.set_string("DisplayVersion", env!("CARGO_PKG_VERSION"))?;
    key.set_string("Publisher", "Rust Task Manager contributors")?;
    key.set_string("DisplayIcon", &exe_s)?;
    key.set_string("InstallLocation", &install_dir().to_string_lossy())?;
    key.set_string("UninstallString", &format!("\"{exe_s}\" --uninstall"))?;
    key.set_string(
        "QuietUninstallString",
        &format!("\"{exe_s}\" --uninstall --quiet"),
    )?;
    key.set_u32("NoModify", 1)?;
    key.set_u32("NoRepair", 1)?;
    if let Ok(meta) = std::fs::metadata(exe) {
        key.set_u32("EstimatedSize", (meta.len() / 1024) as u32)?;
    }
    Ok(())
}

/// `rtm --install [--keep-taskmgr] [--quiet]`. Returns the process exit code.
pub fn install(args: &[String]) -> i32 {
    let quiet = args.iter().any(|a| a == "--quiet");
    let replace = !args.iter().any(|a| a == "--keep-taskmgr");
    if !process::is_elevated() {
        return if relaunch_elevated(args) {
            0
        } else {
            if !quiet {
                message(
                    tr("Setup needs administrator rights and was cancelled."),
                    true,
                );
            }
            1
        };
    }

    let result = (|| -> Result<(), String> {
        let source = std::env::current_exe().map_err(|e| e.to_string())?;
        let dir = install_dir();
        let target = installed_exe();
        stop_running_copies(&[&target]);
        std::fs::create_dir_all(&dir)
            .map_err(|e| trf("Could not create {0}: {1}", &[&dir.display(), &e]))?;
        if !same_path(&source, &target) {
            std::fs::copy(&source, &target).map_err(|e| {
                trf(
                    "Could not copy the program to {0}: {1}",
                    &[&target.display(), &e],
                )
            })?;
        }
        register_uninstaller(&target)?;
        // A missing shortcut is an inconvenience, not a failed installation.
        let _ = create_shortcut(&start_menu_shortcut(), &target);
        if replace {
            shell::set_task_manager_replacement(Some(&target.to_string_lossy()))?;
        }
        Ok(())
    })();

    match result {
        Ok(()) => {
            if !quiet {
                message(
                    &if replace {
                        trf(
                            "{0} is installed.\n\nCtrl+Shift+Esc and \"Task Manager\" in the taskbar menu now open it. Windows Task Manager is untouched and comes back when you uninstall, or when you switch this off in Settings.",
                            &[&APP_NAME],
                        )
                    } else {
                        trf(
                            "{0} is installed. You will find it in the Start menu.",
                            &[&APP_NAME],
                        )
                    },
                    false,
                );
                // Start the installed copy; it waits for a previous instance to finish closing.
                let _ =
                    shell::execute(&installed_exe().to_string_lossy(), "--after-setup", None, 0);
            }
            0
        }
        Err(e) => {
            if !quiet {
                message(&trf("Setup could not finish.\n\n{0}", &[&e]), true);
            } else {
                eprintln!("{e}");
            }
            1
        }
    }
}

/// `rtm --uninstall [--quiet] [--purge]`. Returns the process exit code.
pub fn uninstall(args: &[String]) -> i32 {
    let quiet = args.iter().any(|a| a == "--quiet");
    let purge = args.iter().any(|a| a == "--purge");
    if !process::is_elevated() {
        return if relaunch_elevated(args) { 0 } else { 1 };
    }
    let target = installed_exe();
    let target_s = target.to_string_lossy().to_string();
    let mut problems: Vec<String> = Vec::new();

    // Give Ctrl+Shift+Esc back to Windows Task Manager, but only if it points at our copy.
    if shell::replacement_is(&target_s)
        && let Err(e) = shell::set_task_manager_replacement(None)
    {
        problems.push(trf("Task Manager registration: {0}", &[&e]));
    }
    // "Start with Windows" of the current user, if it points at the installed copy.
    if shell::autostart_command()
        .map(|c| {
            c.to_ascii_lowercase()
                .contains(&target_s.to_ascii_lowercase())
        })
        .unwrap_or(false)
    {
        let _ = shell::set_autostart(false);
    }
    let _ = std::fs::remove_file(start_menu_shortcut());
    if let Err(e) = reg::delete_tree(HKEY_LOCAL_MACHINE, UNINSTALL_KEY) {
        problems.push(trf("Installed apps entry: {0}", &[&e]));
    }
    if purge {
        let _ = std::fs::remove_dir_all(crate::settings::data_dir());
    }

    stop_running_copies(&[&target]);
    let dir = install_dir();
    let mut restart_needed = false;
    let running_from_dir = std::env::current_exe()
        .map(|e| e.starts_with(&dir))
        .unwrap_or(false);
    if running_from_dir && let Ok(me) = std::env::current_exe() {
        // A running program cannot delete its own file, but Windows lets it be moved. Park it
        // in the temp folder and ask Windows to delete it at the next restart; after that the
        // program folder is an ordinary folder that can be removed right away. No helper
        // process and no script is involved.
        let parked = std::env::temp_dir().join(format!("rtm-removed-{}.exe", std::process::id()));
        if std::fs::rename(&me, &parked).is_ok() {
            delete_at_restart(&parked);
        } else {
            // The temp folder is on another drive: leave the file and let Windows remove it,
            // and then the folder, at the next restart.
            delete_at_restart(&me);
            delete_at_restart(&dir);
            restart_needed = true;
        }
    }
    if dir.exists()
        && let Err(e) = std::fs::remove_dir_all(&dir)
        && !restart_needed
    {
        problems.push(format!("{}: {e}", dir.display()));
    }

    if !quiet {
        if problems.is_empty() {
            let mut text = trf(
                "{0} was removed. Windows Task Manager is the Task Manager again.",
                &[&APP_NAME],
            );
            if restart_needed {
                text.push_str("\n\n");
                text.push_str(tr(
                    "The program folder will be removed the next time Windows restarts.",
                ));
            }
            message(&text, false);
        } else {
            message(
                &trf(
                    "{0} was removed, with these leftovers:\n\n{1}",
                    &[&APP_NAME, &(problems.join("\n"))],
                ),
                true,
            );
        }
    }
    if problems.is_empty() { 0 } else { 1 }
}
