//! Minimal registry wrapper.

use super::util::{from_wide_buf, pcwstr, wide, win32_msg};
use windows::Win32::Foundation::{ERROR_MORE_DATA, ERROR_SUCCESS};
use windows::Win32::System::Registry::{
    HKEY, KEY_READ, REG_BINARY, REG_DWORD, REG_EXPAND_SZ, REG_OPTION_NON_VOLATILE, REG_SAM_FLAGS,
    REG_SZ, REG_VALUE_TYPE, RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegEnumKeyExW,
    RegEnumValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};
use windows::core::PWSTR;

pub struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

impl Key {
    pub fn open(root: HKEY, path: &str, access: REG_SAM_FLAGS) -> Option<Key> {
        let wpath = wide(path);
        let mut hkey = HKEY::default();
        let rc = unsafe { RegOpenKeyExW(root, pcwstr(&wpath), Some(0), access, &mut hkey) };
        (rc == ERROR_SUCCESS).then_some(Key(hkey))
    }

    pub fn open_read(root: HKEY, path: &str) -> Option<Key> {
        Self::open(root, path, KEY_READ)
    }

    pub fn create(root: HKEY, path: &str, access: REG_SAM_FLAGS) -> Result<Key, String> {
        let wpath = wide(path);
        let mut hkey = HKEY::default();
        let rc = unsafe {
            RegCreateKeyExW(
                root,
                pcwstr(&wpath),
                Some(0),
                windows::core::PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                access,
                None,
                &mut hkey,
                None,
            )
        };
        if rc == ERROR_SUCCESS {
            Ok(Key(hkey))
        } else {
            Err(win32_msg(rc.0))
        }
    }

    fn raw(&self, name: &str) -> Option<(REG_VALUE_TYPE, Vec<u8>)> {
        let wname = wide(name);
        let mut ty = REG_VALUE_TYPE::default();
        let mut size = 0u32;
        unsafe {
            let rc = RegQueryValueExW(
                self.0,
                pcwstr(&wname),
                None,
                Some(&mut ty),
                None,
                Some(&mut size),
            );
            if rc != ERROR_SUCCESS && rc != ERROR_MORE_DATA {
                return None;
            }
            let mut data = vec![0u8; size as usize + 2];
            let mut size2 = data.len() as u32;
            let rc = RegQueryValueExW(
                self.0,
                pcwstr(&wname),
                None,
                Some(&mut ty),
                Some(data.as_mut_ptr()),
                Some(&mut size2),
            );
            if rc != ERROR_SUCCESS {
                return None;
            }
            data.truncate(size2 as usize);
            Some((ty, data))
        }
    }

    pub fn get_string(&self, name: &str) -> Option<String> {
        let (ty, data) = self.raw(name)?;
        if ty != REG_SZ && ty != REG_EXPAND_SZ {
            return None;
        }
        Some(bytes_to_string(&data))
    }

    pub fn get_u32(&self, name: &str) -> Option<u32> {
        let (ty, data) = self.raw(name)?;
        if ty != REG_DWORD || data.len() < 4 {
            return None;
        }
        Some(u32::from_le_bytes([data[0], data[1], data[2], data[3]]))
    }

    pub fn get_binary(&self, name: &str) -> Option<Vec<u8>> {
        self.raw(name).map(|(_, d)| d)
    }

    /// All string values of the key as `(name, data)`.
    pub fn string_values(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let mut index = 0u32;
        loop {
            let mut name = vec![0u16; 16_384];
            let mut name_len = name.len() as u32;
            let mut ty = 0u32;
            let mut data = vec![0u8; 8192];
            let mut data_len = data.len() as u32;
            let rc = unsafe {
                RegEnumValueW(
                    self.0,
                    index,
                    Some(PWSTR(name.as_mut_ptr())),
                    &mut name_len,
                    None,
                    Some(&mut ty),
                    Some(data.as_mut_ptr()),
                    Some(&mut data_len),
                )
            };
            if rc == ERROR_MORE_DATA {
                index += 1;
                continue;
            }
            if rc != ERROR_SUCCESS {
                break;
            }
            if ty == REG_SZ.0 || ty == REG_EXPAND_SZ.0 {
                let n = String::from_utf16_lossy(&name[..name_len as usize]);
                out.push((n, bytes_to_string(&data[..data_len as usize])));
            }
            index += 1;
        }
        out
    }

    pub fn subkeys(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut index = 0u32;
        loop {
            let mut name = vec![0u16; 512];
            let mut name_len = name.len() as u32;
            let rc = unsafe {
                RegEnumKeyExW(
                    self.0,
                    index,
                    Some(PWSTR(name.as_mut_ptr())),
                    &mut name_len,
                    None,
                    None,
                    None,
                    None,
                )
            };
            if rc != ERROR_SUCCESS {
                break;
            }
            out.push(String::from_utf16_lossy(&name[..name_len as usize]));
            index += 1;
        }
        out
    }

    pub fn set_binary(&self, name: &str, data: &[u8]) -> Result<(), String> {
        let wname = wide(name);
        let rc = unsafe { RegSetValueExW(self.0, pcwstr(&wname), Some(0), REG_BINARY, Some(data)) };
        if rc == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(win32_msg(rc.0))
        }
    }

    pub fn set_string(&self, name: &str, value: &str) -> Result<(), String> {
        let wname = wide(name);
        let wvalue = wide(value);
        let bytes: Vec<u8> = wvalue.iter().flat_map(|c| c.to_le_bytes()).collect();
        let rc = unsafe { RegSetValueExW(self.0, pcwstr(&wname), Some(0), REG_SZ, Some(&bytes)) };
        if rc == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(win32_msg(rc.0))
        }
    }

    pub fn set_u32(&self, name: &str, value: u32) -> Result<(), String> {
        let wname = wide(name);
        let rc = unsafe {
            RegSetValueExW(
                self.0,
                pcwstr(&wname),
                Some(0),
                REG_DWORD,
                Some(&value.to_le_bytes()),
            )
        };
        if rc == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(win32_msg(rc.0))
        }
    }

    pub fn delete_value(&self, name: &str) -> Result<(), String> {
        let wname = wide(name);
        let rc = unsafe { RegDeleteValueW(self.0, pcwstr(&wname)) };
        if rc == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(win32_msg(rc.0))
        }
    }
}

fn bytes_to_string(data: &[u8]) -> String {
    let words: Vec<u16> = data
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    from_wide_buf(&words)
}

/// Delete a key with everything below it.
pub fn delete_tree(root: HKEY, path: &str) -> Result<(), String> {
    use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
    use windows::Win32::System::Registry::RegDeleteTreeW;
    let wpath = wide(path);
    let rc = unsafe { RegDeleteTreeW(root, pcwstr(&wpath)) };
    if rc == ERROR_SUCCESS || rc == ERROR_FILE_NOT_FOUND {
        Ok(())
    } else {
        Err(win32_msg(rc.0))
    }
}
