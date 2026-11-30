//! Extract the shell icon of an executable as RGBA pixels.

use super::util::{pcwstr, wide};
use crate::model::IconImage;
use std::ffi::c_void;
use std::mem::size_of;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits,
    GetObjectW, HBITMAP, HGDIOBJ, ReleaseDC,
};
use windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES;
use windows::Win32::UI::Shell::{SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGetFileInfoW};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};

pub fn extract_icon(path: &str) -> Option<IconImage> {
    if path.is_empty() {
        return None;
    }
    unsafe {
        let w = wide(path);
        let mut info = SHFILEINFOW::default();
        let r = SHGetFileInfoW(
            pcwstr(&w),
            FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut info),
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        );
        if r == 0 || info.hIcon.is_invalid() {
            return None;
        }
        let img = icon_to_rgba(info.hIcon);
        let _ = DestroyIcon(info.hIcon);
        img
    }
}

unsafe fn read_bitmap(hbm: HBITMAP, w: i32, h: i32) -> Option<Vec<u8>> {
    unsafe {
        let mut bmi = BITMAPINFO::default();
        bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = w;
        bmi.bmiHeader.biHeight = -h; // top-down
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB.0;
        let mut pixels = vec![0u8; (w * h * 4) as usize];
        let hdc = GetDC(None);
        let lines = GetDIBits(
            hdc,
            hbm,
            0,
            h as u32,
            Some(pixels.as_mut_ptr() as *mut c_void),
            &mut bmi,
            DIB_RGB_COLORS,
        );
        ReleaseDC(None, hdc);
        (lines > 0).then_some(pixels)
    }
}

unsafe fn icon_to_rgba(icon: HICON) -> Option<IconImage> {
    unsafe {
        let mut ii = ICONINFO::default();
        GetIconInfo(icon, &mut ii).ok()?;
        let result = (|| {
            if ii.hbmColor.is_invalid() {
                return None;
            }
            let mut bm = BITMAP::default();
            if GetObjectW(
                HGDIOBJ(ii.hbmColor.0),
                size_of::<BITMAP>() as i32,
                Some(&mut bm as *mut _ as *mut c_void),
            ) == 0
            {
                return None;
            }
            let (w, h) = (bm.bmWidth, bm.bmHeight);
            if w <= 0 || h <= 0 || w > 256 || h > 256 {
                return None;
            }
            let mut pixels = read_bitmap(ii.hbmColor, w, h)?;
            let any_alpha = pixels.chunks_exact(4).any(|p| p[3] != 0);
            let mask = if any_alpha || ii.hbmMask.is_invalid() {
                None
            } else {
                read_bitmap(ii.hbmMask, w, h)
            };
            for (i, p) in pixels.chunks_exact_mut(4).enumerate() {
                p.swap(0, 2); // BGRA -> RGBA
                if !any_alpha {
                    // Old-style icon without alpha channel: transparency comes from the mask.
                    let transparent = mask.as_ref().map(|m| m[i * 4] != 0).unwrap_or(false);
                    p[3] = if transparent { 0 } else { 255 };
                }
            }
            Some(IconImage {
                width: w as u32,
                height: h as u32,
                rgba: pixels,
            })
        })();
        if !ii.hbmColor.is_invalid() {
            let _ = DeleteObject(HGDIOBJ(ii.hbmColor.0));
        }
        if !ii.hbmMask.is_invalid() {
            let _ = DeleteObject(HGDIOBJ(ii.hbmMask.0));
        }
        result
    }
}
