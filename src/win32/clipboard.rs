//! Clipboard text/RTF read, write, and charset conversion helpers.

use std::ptr;

use windows_sys::Win32::Foundation::{GlobalFree, HANDLE, HWND};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{
    GMEM_MOVEABLE, GMEM_ZEROINIT, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows_sys::Win32::System::Ole::{CF_TEXT, CF_UNICODETEXT};

use crate::charsets::{CharsetId, ConvertOptions, convert_bytes};
use crate::rtf::convert_rtf;
use crate::win32::to_wide;

/// Puts both `CF_UNICODETEXT` and fallback `CF_TEXT` onto the clipboard.
pub fn set_clipboard_unicode(owner: HWND, utf16: &[u16]) -> bool {
    unsafe {
        if OpenClipboard(owner) == 0 {
            return false;
        }
        EmptyClipboard();
        let ok = write_unicode_and_ansi(utf16);
        CloseClipboard();
        ok
    }
}

unsafe fn write_unicode_and_ansi(utf16: &[u16]) -> bool {
    let n = utf16.len();
    let h_uni = unsafe { GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, (n + 1) * 2) };
    let h_ansi = unsafe { GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, n + 1) };
    if h_uni.is_null() || h_ansi.is_null() {
        if !h_uni.is_null() {
            unsafe { GlobalFree(h_uni) };
        }
        if !h_ansi.is_null() {
            unsafe { GlobalFree(h_ansi) };
        }
        return false;
    }
    let p_uni = unsafe { GlobalLock(h_uni) as *mut u16 };
    let p_ansi = unsafe { GlobalLock(h_ansi) as *mut u8 };
    if !p_uni.is_null() {
        unsafe {
            ptr::copy_nonoverlapping(utf16.as_ptr(), p_uni, n);
            *p_uni.add(n) = 0;
            GlobalUnlock(h_uni);
        }
    }
    if !p_ansi.is_null() {
        for (i, &w) in utf16.iter().enumerate() {
            unsafe { *p_ansi.add(i) = if w > 0xFF { b'?' } else { w as u8 } };
        }
        unsafe {
            *p_ansi.add(n) = 0;
            GlobalUnlock(h_ansi);
        }
    }
    unsafe {
        SetClipboardData(u32::from(CF_UNICODETEXT), h_uni);
        SetClipboardData(u32::from(CF_TEXT), h_ansi);
    }
    true
}

/// Converts clipboard text (plain or RTF) from `in_cs` to `out_cs`.
pub fn convert_clipboard(
    owner: HWND,
    in_cs: CharsetId,
    out_cs: CharsetId,
    opts: ConvertOptions,
) -> Result<(), String> {
    let rtf_fmt = unsafe {
        let name = to_wide("Rich Text Format");
        RegisterClipboardFormatW(name.as_ptr())
    };
    if unsafe { OpenClipboard(owner) } == 0 {
        return Err("Cannot open clipboard".to_string());
    }

    let result = (|| -> Result<(), String> {
        let has_rtf = !opts.no_rich_text
            && rtf_fmt != 0
            && unsafe { IsClipboardFormatAvailable(rtf_fmt) } != 0;

        // Read RTF if present
        let converted_rtf = if has_rtf {
            let h = unsafe { GetClipboardData(rtf_fmt) };
            if !h.is_null() {
                let sz = unsafe { GlobalSize(h) };
                let p = unsafe { GlobalLock(h) as *const u8 };
                if !p.is_null() && sz > 0 {
                    let slice = unsafe { std::slice::from_raw_parts(p, sz) };
                    let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
                    let conv = convert_rtf(in_cs, out_cs, &slice[..end], opts);
                    unsafe { GlobalUnlock(h) };
                    Some(conv)
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        };

        // Read plain text (prefer CF_UNICODETEXT for Unicode inputs, else CF_TEXT)
        let prefer_uni = matches!(in_cs, CharsetId::Unicode | CharsetId::UnicodeComp);
        let plain_bytes: Option<Vec<u8>> = if prefer_uni
            && unsafe { IsClipboardFormatAvailable(u32::from(CF_UNICODETEXT)) } != 0
        {
            let h = unsafe { GetClipboardData(u32::from(CF_UNICODETEXT)) };
            read_hglobal_nul_u16_as_le(h)
        } else if unsafe { IsClipboardFormatAvailable(u32::from(CF_TEXT)) } != 0 {
            let h = unsafe { GetClipboardData(u32::from(CF_TEXT)) };
            read_hglobal_nul_bytes(h)
        } else if unsafe { IsClipboardFormatAvailable(u32::from(CF_UNICODETEXT)) } != 0 {
            let h = unsafe { GetClipboardData(u32::from(CF_UNICODETEXT)) };
            read_hglobal_nul_u16_as_le(h)
        } else {
            None
        };

        let Some(src_bytes) = plain_bytes else {
            return Err("Cannot read clipboard".to_string());
        };
        let eff_in =
            if prefer_uni && unsafe { IsClipboardFormatAvailable(u32::from(CF_UNICODETEXT)) } != 0 {
                in_cs
            } else if unsafe { IsClipboardFormatAvailable(u32::from(CF_TEXT)) } != 0 {
                in_cs
            } else {
                CharsetId::Unicode
            };

        let conv_plain = convert_bytes(eff_in, out_cs, &src_bytes, opts);
        unsafe { EmptyClipboard() };

        if matches!(out_cs, CharsetId::Unicode | CharsetId::UnicodeComp) {
            let utf16: Vec<u16> = conv_plain
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            unsafe {
                if !write_unicode_and_ansi(&utf16) {
                    return Err("Not enough memory".to_string());
                }
            }
        } else {
            let h_ansi = unsafe { GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, conv_plain.len() + 1) };
            if h_ansi.is_null() {
                return Err("Not enough memory".to_string());
            }
            let p_ansi = unsafe { GlobalLock(h_ansi) as *mut u8 };
            if !p_ansi.is_null() {
                unsafe {
                    ptr::copy_nonoverlapping(conv_plain.as_ptr(), p_ansi, conv_plain.len());
                    *p_ansi.add(conv_plain.len()) = 0;
                    GlobalUnlock(h_ansi);
                }
            }
            unsafe { SetClipboardData(u32::from(CF_TEXT), h_ansi) };
        }

        if let Some(rtf_out) = converted_rtf {
            let h_rtf = unsafe { GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, rtf_out.len() + 1) };
            if !h_rtf.is_null() {
                let p_rtf = unsafe { GlobalLock(h_rtf) as *mut u8 };
                if !p_rtf.is_null() {
                    unsafe {
                        ptr::copy_nonoverlapping(rtf_out.as_ptr(), p_rtf, rtf_out.len());
                        *p_rtf.add(rtf_out.len()) = 0;
                        GlobalUnlock(h_rtf);
                    }
                }
                unsafe { SetClipboardData(rtf_fmt, h_rtf) };
            }
        }
        Ok(())
    })();

    unsafe { CloseClipboard() };
    result
}

fn read_hglobal_nul_bytes(h: HANDLE) -> Option<Vec<u8>> {
    if h.is_null() {
        return None;
    }
    let sz = unsafe { GlobalSize(h) };
    let p = unsafe { GlobalLock(h) as *const u8 };
    if p.is_null() || sz == 0 {
        return None;
    }
    let slice = unsafe { std::slice::from_raw_parts(p, sz) };
    let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
    let out = slice[..end].to_vec();
    unsafe { GlobalUnlock(h) };
    Some(out)
}

fn read_hglobal_nul_u16_as_le(h: HANDLE) -> Option<Vec<u8>> {
    if h.is_null() {
        return None;
    }
    let sz = unsafe { GlobalSize(h) };
    let p = unsafe { GlobalLock(h) as *const u16 };
    if p.is_null() || sz < 2 {
        return None;
    }
    let slice = unsafe { std::slice::from_raw_parts(p, sz / 2) };
    let end = slice.iter().position(|&w| w == 0).unwrap_or(slice.len());
    let mut out = Vec::with_capacity(end * 2);
    for &w in &slice[..end] {
        out.extend_from_slice(&w.to_le_bytes());
    }
    unsafe { GlobalUnlock(h) };
    Some(out)
}
