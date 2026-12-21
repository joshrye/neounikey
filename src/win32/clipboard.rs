//! Clipboard text/RTF read, write, and charset conversion helpers.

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

struct ClipboardGuard;

impl Drop for ClipboardGuard {
    fn drop(&mut self) {
        unsafe { CloseClipboard() };
    }
}

fn alloc_clipboard_buf(
    payload_len: usize,
    nul_bytes: usize,
    fill: impl FnOnce(&mut [u8]),
) -> Option<HANDLE> {
    let total = payload_len.checked_add(nul_bytes)?;
    let h = unsafe { GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, total) };
    if h.is_null() {
        return None;
    }
    let p = unsafe { GlobalLock(h) }.cast::<u8>();
    if p.is_null() {
        unsafe { GlobalFree(h) };
        return None;
    }
    // SAFETY: `GlobalAlloc` succeeded for `total` bytes and `GlobalLock` returned a non-null
    // writable byte pointer valid until `GlobalUnlock`.
    let buf = unsafe { std::slice::from_raw_parts_mut(p, total) };
    fill(&mut buf[..payload_len]);
    buf[payload_len..].fill(0);
    unsafe { GlobalUnlock(h) };
    Some(h)
}

fn set_clipboard_handle(format: u32, h: HANDLE) -> bool {
    if unsafe { SetClipboardData(format, h) }.is_null() {
        // On failure the caller still owns the handle and must free it.
        unsafe { GlobalFree(h) };
        false
    } else {
        true
    }
}

fn set_clipboard_bytes(format: u32, bytes: &[u8], nul_bytes: usize) -> bool {
    let Some(h) = alloc_clipboard_buf(bytes.len(), nul_bytes, |dst| {
        dst.copy_from_slice(bytes);
    }) else {
        return false;
    };
    set_clipboard_handle(format, h)
}

/// Puts both `CF_UNICODETEXT` and fallback `CF_TEXT` onto the clipboard.
pub fn set_clipboard_unicode(owner: HWND, utf16: &[u16]) -> bool {
    if unsafe { OpenClipboard(owner) } == 0 {
        return false;
    }
    let _clip = ClipboardGuard;
    unsafe { EmptyClipboard() };
    write_unicode_and_ansi(utf16)
}

fn write_unicode_and_ansi(utf16: &[u16]) -> bool {
    let Some(uni_len) = utf16.len().checked_mul(2) else {
        return false;
    };
    let Some(h_uni) = alloc_clipboard_buf(uni_len, 2, |dst| {
        for (chunk, &w) in dst.chunks_exact_mut(2).zip(utf16) {
            chunk.copy_from_slice(&w.to_le_bytes());
        }
    }) else {
        return false;
    };
    let Some(h_ansi) = alloc_clipboard_buf(utf16.len(), 1, |dst| {
        for (b, &w) in dst.iter_mut().zip(utf16) {
            *b = if w > 0xFF { b'?' } else { w as u8 };
        }
    }) else {
        unsafe { GlobalFree(h_uni) };
        return false;
    };
    let ok_uni = set_clipboard_handle(u32::from(CF_UNICODETEXT), h_uni);
    let ok_ansi = set_clipboard_handle(u32::from(CF_TEXT), h_ansi);
    ok_uni && ok_ansi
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
    let _clip = ClipboardGuard;

    let has_rtf = !opts.no_rich_text
        && rtf_fmt != 0
        && unsafe { IsClipboardFormatAvailable(rtf_fmt) } != 0;

    // Read RTF if present
    let converted_rtf = if has_rtf {
        read_hglobal_nul_bytes(unsafe { GetClipboardData(rtf_fmt) })
            .map(|bytes| convert_rtf(in_cs, out_cs, &bytes, opts))
    } else {
        None
    };

    // Read plain text (prefer CF_UNICODETEXT for Unicode inputs, else CF_TEXT)
    let prefer_uni = matches!(in_cs, CharsetId::Unicode | CharsetId::UnicodeComp);
    let plain =
        if prefer_uni && unsafe { IsClipboardFormatAvailable(u32::from(CF_UNICODETEXT)) } != 0 {
            read_hglobal_nul_u16_as_le(unsafe { GetClipboardData(u32::from(CF_UNICODETEXT)) })
                .map(|b| (b, in_cs))
        } else if unsafe { IsClipboardFormatAvailable(u32::from(CF_TEXT)) } != 0 {
            read_hglobal_nul_bytes(unsafe { GetClipboardData(u32::from(CF_TEXT)) })
                .map(|b| (b, in_cs))
        } else if unsafe { IsClipboardFormatAvailable(u32::from(CF_UNICODETEXT)) } != 0 {
            read_hglobal_nul_u16_as_le(unsafe { GetClipboardData(u32::from(CF_UNICODETEXT)) })
                .map(|b| (b, CharsetId::Unicode))
        } else {
            None
        };

    let Some((src_bytes, eff_in)) = plain else {
        return Err("Cannot read clipboard".to_string());
    };

    let conv_plain = convert_bytes(eff_in, out_cs, &src_bytes, opts);
    unsafe { EmptyClipboard() };

    if matches!(out_cs, CharsetId::Unicode | CharsetId::UnicodeComp) {
        let utf16: Vec<u16> = conv_plain
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| u16::from_le_bytes(c))
            .collect();
        if !write_unicode_and_ansi(&utf16) {
            return Err("Not enough memory".to_string());
        }
    } else if !set_clipboard_bytes(u32::from(CF_TEXT), &conv_plain, 1) {
        return Err("Not enough memory".to_string());
    }

    if let Some(rtf_out) = converted_rtf {
        let _ = set_clipboard_bytes(rtf_fmt, &rtf_out, 1);
    }
    Ok(())
}

fn with_locked_bytes<R>(h: HANDLE, min_len: usize, f: impl FnOnce(&[u8]) -> R) -> Option<R> {
    if h.is_null() {
        return None;
    }
    let sz = unsafe { GlobalSize(h) };
    if sz < min_len {
        return None;
    }
    let p = unsafe { GlobalLock(h) }.cast::<u8>();
    if p.is_null() {
        return None;
    }
    struct UnlockGuard(HANDLE);
    impl Drop for UnlockGuard {
        fn drop(&mut self) {
            unsafe { GlobalUnlock(self.0) };
        }
    }
    let _unlock = UnlockGuard(h);
    // SAFETY: `GlobalLock` succeeded and `GlobalSize` reported `sz` bytes (`>= min_len`).
    let slice = unsafe { std::slice::from_raw_parts(p, sz) };
    Some(f(slice))
}

fn read_hglobal_nul_bytes(h: HANDLE) -> Option<Vec<u8>> {
    with_locked_bytes(h, 1, |slice| {
        let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
        slice[..end].to_vec()
    })
}

fn read_hglobal_nul_u16_as_le(h: HANDLE) -> Option<Vec<u8>> {
    with_locked_bytes(h, 2, |slice| {
        let (pairs, _) = slice.as_chunks::<2>();
        let end = pairs.iter().position(|&w| w == [0, 0]).unwrap_or(pairs.len());
        let mut out = Vec::with_capacity(end * 2);
        for &pair in &pairs[..end] {
            out.extend_from_slice(&pair);
        }
        out
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hglobal_helpers_round_trip_and_unlock_on_short_buffers() {
        let h_bytes = alloc_clipboard_buf(5, 1, |dst| dst.copy_from_slice(b"ab\0cd"))
            .expect("alloc bytes");
        assert_eq!(read_hglobal_nul_bytes(h_bytes), Some(b"ab".to_vec()));
        unsafe { GlobalFree(h_bytes) };

        let utf16: Vec<u16> = "Tiếng".encode_utf16().collect();
        let h_uni = alloc_clipboard_buf(utf16.len() * 2, 2, |dst| {
            for (chunk, &w) in dst.chunks_exact_mut(2).zip(&utf16) {
                chunk.copy_from_slice(&w.to_le_bytes());
            }
        })
        .expect("alloc utf16");
        let expected: Vec<u8> = utf16.iter().flat_map(|w| w.to_le_bytes()).collect();
        assert_eq!(read_hglobal_nul_u16_as_le(h_uni), Some(expected));
        unsafe { GlobalFree(h_uni) };

        // A 1-byte buffer is too short for UTF-16 and must return None without leaking a lock.
        let h_short = alloc_clipboard_buf(0, 1, |_| {}).expect("alloc 1-byte");
        assert_eq!(read_hglobal_nul_u16_as_le(h_short), None);
        assert_eq!(read_hglobal_nul_bytes(h_short), Some(Vec::new()));
        unsafe { GlobalFree(h_short) };

        assert_eq!(read_hglobal_nul_bytes(std::ptr::null_mut()), None);
        assert_eq!(read_hglobal_nul_u16_as_le(std::ptr::null_mut()), None);
        // Overflow check in payload_len + nul_bytes.
        assert!(alloc_clipboard_buf(usize::MAX, 1, |_| {}).is_none());
    }
}
