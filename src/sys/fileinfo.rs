//! File description / company name from an executable's version resource.

use super::util::{pcwstr, wide};
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::Arc;
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};

#[derive(Clone, Debug, Default)]
pub struct FileMeta {
    pub description: Arc<str>,
    pub company: Arc<str>,
}

/// Caches version info per executable path (many processes share one image).
#[derive(Default)]
pub struct FileMetaCache {
    map: HashMap<String, FileMeta>,
}

impl FileMetaCache {
    pub fn get(&mut self, path: &str) -> FileMeta {
        if path.is_empty() {
            return FileMeta::default();
        }
        let key = path.to_ascii_lowercase();
        if let Some(m) = self.map.get(&key) {
            return m.clone();
        }
        let meta = read_meta(path).unwrap_or_default();
        self.map.insert(key, meta.clone());
        meta
    }
}

fn read_meta(path: &str) -> Option<FileMeta> {
    let wpath = wide(path);
    unsafe {
        let mut handle = 0u32;
        let size = GetFileVersionInfoSizeW(pcwstr(&wpath), Some(&mut handle));
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoW(
            pcwstr(&wpath),
            Some(0),
            size,
            data.as_mut_ptr() as *mut c_void,
        )
        .ok()?;

        // Find the available language/code page pairs.
        let mut langs: Vec<(u16, u16)> = Vec::new();
        let mut ptr: *mut c_void = std::ptr::null_mut();
        let mut len = 0u32;
        let q = wide("\\VarFileInfo\\Translation");
        if VerQueryValueW(
            data.as_ptr() as *const c_void,
            pcwstr(&q),
            &mut ptr,
            &mut len,
        )
        .as_bool()
            && !ptr.is_null()
        {
            let n = len as usize / 4;
            let words = std::slice::from_raw_parts(ptr as *const u16, n * 2);
            for i in 0..n {
                langs.push((words[i * 2], words[i * 2 + 1]));
            }
        }
        // Common fallbacks: US English with Unicode / Windows-1252 code pages.
        langs.push((0x0409, 0x04B0));
        langs.push((0x0409, 0x04E4));
        langs.push((0x0000, 0x04B0));

        let query = |name: &str| -> Option<String> {
            for (lang, cp) in &langs {
                let q = wide(&format!("\\StringFileInfo\\{lang:04x}{cp:04x}\\{name}"));
                let mut ptr: *mut c_void = std::ptr::null_mut();
                let mut len = 0u32;
                if VerQueryValueW(
                    data.as_ptr() as *const c_void,
                    pcwstr(&q),
                    &mut ptr,
                    &mut len,
                )
                .as_bool()
                    && !ptr.is_null()
                    && len > 0
                {
                    let s = std::slice::from_raw_parts(ptr as *const u16, len as usize);
                    let text = super::util::from_wide_buf(s).trim().to_string();
                    if !text.is_empty() {
                        return Some(text);
                    }
                }
            }
            None
        };

        Some(FileMeta {
            description: query("FileDescription").unwrap_or_default().into(),
            company: query("CompanyName").unwrap_or_default().into(),
        })
    }
}
