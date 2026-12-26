//! Clipboard text/RTF read, write, and charset conversion helpers.

use windows_sys::Win32::Foundation::{GlobalFree, HANDLE, HWND};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalReAlloc, GlobalSize, GlobalUnlock,
};
use windows_sys::Win32::System::Ole::{CF_TEXT, CF_UNICODETEXT};

use crate::charsets::{CharsetId, ConvertOptions, convert_bytes, convert_to_utf16_and_ansi_le};
use crate::rtf::convert_rtf;
use crate::win32::to_wide;

struct ClipboardGuard;

impl Drop for ClipboardGuard {
    fn drop(&mut self) {
        unsafe { CloseClipboard() };
    }
}

struct OwnedHGlobal(HANDLE);

impl Drop for OwnedHGlobal {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { GlobalFree(self.0) };
        }
    }
}

fn alloc_clipboard_buf(
    payload_len: usize,
    nul_bytes: usize,
    fill: impl FnOnce(&mut [u8]),
) -> Option<OwnedHGlobal> {
    let total = payload_len.checked_add(nul_bytes)?;
    let h = unsafe { GlobalAlloc(GMEM_MOVEABLE, total) };
    if h.is_null() {
        return None;
    }
    let h = OwnedHGlobal(h);
    let p = unsafe { GlobalLock(h.0) }.cast::<u8>();
    if p.is_null() {
        return None;
    }
    // SAFETY: `GlobalAlloc` succeeded for `total` bytes and `GlobalLock` returned a non-null
    // writable byte pointer valid until `GlobalUnlock`.
    let buf = unsafe { std::slice::from_raw_parts_mut(p, total) };
    fill(&mut buf[..payload_len]);
    buf[payload_len..].fill(0);
    unsafe { GlobalUnlock(h.0) };
    Some(h)
}

fn alloc_raw_hglobal(total: usize) -> Option<OwnedHGlobal> {
    let h = unsafe { GlobalAlloc(GMEM_MOVEABLE, total) };
    if h.is_null() {
        None
    } else {
        Some(OwnedHGlobal(h))
    }
}

fn shrink_hglobal(h: &mut OwnedHGlobal, new_size: usize) {
    // SAFETY: `h.0` is an unlocked `GMEM_MOVEABLE` handle owned by `h`. If `GlobalReAlloc`
    // succeeds it transfers ownership to the returned handle; if it fails `h.0` stays valid.
    let resized = unsafe { GlobalReAlloc(h.0, new_size, GMEM_MOVEABLE) };
    if !resized.is_null() {
        h.0 = resized;
    }
}

fn set_clipboard_handle(format: u32, h: OwnedHGlobal) -> bool {
    if unsafe { SetClipboardData(format, h.0) }.is_null() {
        // On failure the caller still owns the handle; `h` drops and calls `GlobalFree`.
        false
    } else {
        // On success ownership transfers to the clipboard.
        std::mem::forget(h);
        true
    }
}

fn alloc_unicode_and_ansi(utf16: &[u16]) -> Option<(OwnedHGlobal, OwnedHGlobal)> {
    let uni_len = utf16.len().checked_mul(2)?;
    let h_uni = alloc_clipboard_buf(uni_len, 2, |dst| {
        for (chunk, &w) in dst.chunks_exact_mut(2).zip(utf16) {
            chunk.copy_from_slice(&w.to_le_bytes());
        }
    })?;
    let h_ansi = alloc_clipboard_buf(utf16.len(), 1, |dst| {
        for (b, &w) in dst.iter_mut().zip(utf16) {
            *b = if w > 0xFF { b'?' } else { w as u8 };
        }
    })?;
    Some((h_uni, h_ansi))
}

fn alloc_unicode_and_ansi_le(utf16_le: &[u8]) -> Option<(OwnedHGlobal, OwnedHGlobal)> {
    let (pairs, _) = utf16_le.as_chunks::<2>();
    let uni_len = pairs.len().checked_mul(2)?;
    let h_uni = alloc_clipboard_buf(uni_len, 2, |dst| {
        dst.copy_from_slice(&utf16_le[..uni_len]);
    })?;
    let h_ansi = alloc_clipboard_buf(pairs.len(), 1, |dst| {
        for (b, &pair) in dst.iter_mut().zip(pairs) {
            let w = u16::from_le_bytes(pair);
            *b = if w > 0xFF { b'?' } else { w as u8 };
        }
    })?;
    Some((h_uni, h_ansi))
}

enum DirectConvertError {
    BufferTooSmall,
    OutOfMemory,
}

fn convert_direct_unicode_and_ansi(
    in_cs: CharsetId,
    src: &[u8],
    opts: ConvertOptions,
) -> Result<(OwnedHGlobal, OwnedHGlobal), DirectConvertError> {
    let max_units = if matches!(in_cs, CharsetId::Unicode | CharsetId::UnicodeComp) {
        src.len() / 2
    } else {
        src.len()
    };
    let uni_payload_cap = max_units
        .checked_mul(2)
        .ok_or(DirectConvertError::OutOfMemory)?;
    let uni_total_cap = uni_payload_cap
        .checked_add(2)
        .ok_or(DirectConvertError::OutOfMemory)?;
    let ansi_total_cap = max_units
        .checked_add(1)
        .ok_or(DirectConvertError::OutOfMemory)?;

    let mut h_uni = alloc_raw_hglobal(uni_total_cap).ok_or(DirectConvertError::OutOfMemory)?;
    let mut h_ansi = alloc_raw_hglobal(ansi_total_cap).ok_or(DirectConvertError::OutOfMemory)?;
    let written = {
        let p_uni = unsafe { GlobalLock(h_uni.0) }.cast::<u8>();
        if p_uni.is_null() {
            return Err(DirectConvertError::OutOfMemory);
        }
        struct UnlockGuard(HANDLE);
        impl Drop for UnlockGuard {
            fn drop(&mut self) {
                unsafe { GlobalUnlock(self.0) };
            }
        }
        let _u1 = UnlockGuard(h_uni.0);
        let p_ansi = unsafe { GlobalLock(h_ansi.0) }.cast::<u8>();
        if p_ansi.is_null() {
            return Err(DirectConvertError::OutOfMemory);
        }
        let _u2 = UnlockGuard(h_ansi.0);
        // SAFETY: Both handles were allocated for `uni_total_cap` / `ansi_total_cap` bytes and
        // remain locked for the duration of this block.
        let uni_buf = unsafe { std::slice::from_raw_parts_mut(p_uni, uni_total_cap) };
        let ansi_buf = unsafe { std::slice::from_raw_parts_mut(p_ansi, ansi_total_cap) };
        let units = convert_to_utf16_and_ansi_le(
            in_cs,
            src,
            opts,
            &mut uni_buf[..uni_payload_cap],
            &mut ansi_buf[..max_units],
        )
        .ok_or(DirectConvertError::BufferTooSmall)?;
        let uni_used = units * 2;
        uni_buf[uni_used..uni_used + 2].fill(0);
        ansi_buf[units] = 0;
        units
    };

    if written < max_units {
        shrink_hglobal(&mut h_uni, written * 2 + 2);
        shrink_hglobal(&mut h_ansi, written + 1);
    }
    Ok((h_uni, h_ansi))
}

/// Puts both `CF_UNICODETEXT` and fallback `CF_TEXT` onto the clipboard.
pub fn set_clipboard_unicode(owner: HWND, utf16: &[u16]) -> bool {
    if unsafe { OpenClipboard(owner) } == 0 {
        return false;
    }
    let _clip = ClipboardGuard;
    // Allocate replacement handles before emptying so OOM preserves existing clipboard contents.
    let Some((h_uni, h_ansi)) = alloc_unicode_and_ansi(utf16) else {
        return false;
    };
    unsafe { EmptyClipboard() };
    let ok_uni = set_clipboard_handle(u32::from(CF_UNICODETEXT), h_uni);
    let ok_ansi = set_clipboard_handle(u32::from(CF_TEXT), h_ansi);
    ok_uni && ok_ansi
}

/// Errors returned by [`convert_clipboard`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipboardError {
    OpenFailed,
    ReadFailed,
    OutOfMemory,
}

impl ClipboardError {
    pub fn message(self, vi: bool) -> &'static str {
        match self {
            Self::OpenFailed => {
                if vi {
                    "Không thể mở clipboard"
                } else {
                    "Cannot open clipboard"
                }
            }
            Self::ReadFailed => {
                if vi {
                    "Không thể đọc clipboard"
                } else {
                    "Cannot read clipboard"
                }
            }
            Self::OutOfMemory => {
                if vi {
                    "Không đủ bộ nhớ"
                } else {
                    "Not enough memory"
                }
            }
        }
    }
}

/// Converts clipboard text (plain or RTF) from `in_cs` to `out_cs`.
pub fn convert_clipboard(
    owner: HWND,
    in_cs: CharsetId,
    out_cs: CharsetId,
    opts: ConvertOptions,
) -> Result<(), ClipboardError> {
    let rtf_fmt = unsafe {
        let name = to_wide("Rich Text Format");
        RegisterClipboardFormatW(name.as_ptr())
    };
    if unsafe { OpenClipboard(owner) } == 0 {
        return Err(ClipboardError::OpenFailed);
    }
    let _clip = ClipboardGuard;

    let has_rtf = !opts.no_rich_text
        && rtf_fmt != 0
        && unsafe { IsClipboardFormatAvailable(rtf_fmt) } != 0;

    // Read and convert RTF directly from the locked clipboard handle (no input copy).
    let converted_rtf = if has_rtf {
        with_locked_nul_bytes(unsafe { GetClipboardData(rtf_fmt) }, |bytes| {
            convert_rtf(in_cs, out_cs, bytes, opts)
        })
    } else {
        None
    };

    enum PlainHandles {
        Unicode {
            uni: OwnedHGlobal,
            ansi: OwnedHGlobal,
        },
        Ansi(OwnedHGlobal),
    }

    let convert_plain = |src_bytes: &[u8], eff_in: CharsetId| -> Option<PlainHandles> {
        if out_cs == CharsetId::Unicode {
            match convert_direct_unicode_and_ansi(eff_in, src_bytes, opts) {
                Ok((uni, ansi)) => return Some(PlainHandles::Unicode { uni, ansi }),
                Err(DirectConvertError::OutOfMemory) => return None,
                Err(DirectConvertError::BufferTooSmall) => {}
            }
            let conv_plain = convert_bytes(eff_in, out_cs, src_bytes, opts);
            let (uni, ansi) = alloc_unicode_and_ansi_le(&conv_plain)?;
            Some(PlainHandles::Unicode { uni, ansi })
        } else if out_cs == CharsetId::UnicodeComp {
            let conv_plain = convert_bytes(eff_in, out_cs, src_bytes, opts);
            let (uni, ansi) = alloc_unicode_and_ansi_le(&conv_plain)?;
            Some(PlainHandles::Unicode { uni, ansi })
        } else {
            let conv_plain = convert_bytes(eff_in, out_cs, src_bytes, opts);
            let h = alloc_clipboard_buf(conv_plain.len(), 1, |dst| {
                dst.copy_from_slice(&conv_plain);
            })?;
            Some(PlainHandles::Ansi(h))
        }
    };

    // Read and convert plain text directly from the locked clipboard handle (prefer
    // CF_UNICODETEXT for Unicode inputs, else CF_TEXT).
    let prefer_uni = matches!(in_cs, CharsetId::Unicode | CharsetId::UnicodeComp);
    let plain_result =
        if prefer_uni && unsafe { IsClipboardFormatAvailable(u32::from(CF_UNICODETEXT)) } != 0 {
            with_locked_nul_u16_bytes(unsafe { GetClipboardData(u32::from(CF_UNICODETEXT)) }, |b| {
                convert_plain(b, in_cs)
            })
        } else if unsafe { IsClipboardFormatAvailable(u32::from(CF_TEXT)) } != 0 {
            with_locked_nul_bytes(unsafe { GetClipboardData(u32::from(CF_TEXT)) }, |b| {
                convert_plain(b, in_cs)
            })
        } else if unsafe { IsClipboardFormatAvailable(u32::from(CF_UNICODETEXT)) } != 0 {
            with_locked_nul_u16_bytes(unsafe { GetClipboardData(u32::from(CF_UNICODETEXT)) }, |b| {
                convert_plain(b, CharsetId::Unicode)
            })
        } else {
            None
        };

    let Some(plain_res) = plain_result else {
        return Err(ClipboardError::ReadFailed);
    };
    let Some(plain_handles) = plain_res else {
        return Err(ClipboardError::OutOfMemory);
    };
    // RTF is best-effort: drop it on allocation failure so plain-text conversion still succeeds.
    let rtf_handle = converted_rtf.and_then(|rtf_out| {
        alloc_clipboard_buf(rtf_out.len(), 1, |dst| {
            dst.copy_from_slice(&rtf_out);
        })
    });

    // Only clear the existing clipboard once all replacement handles are allocated.
    unsafe { EmptyClipboard() };

    let ok = match plain_handles {
        PlainHandles::Unicode { uni, ansi } => {
            let ok_uni = set_clipboard_handle(u32::from(CF_UNICODETEXT), uni);
            let ok_ansi = set_clipboard_handle(u32::from(CF_TEXT), ansi);
            ok_uni && ok_ansi
        }
        PlainHandles::Ansi(h) => set_clipboard_handle(u32::from(CF_TEXT), h),
    };
    if !ok {
        return Err(ClipboardError::OutOfMemory);
    }

    if let Some(h_rtf) = rtf_handle {
        let _ = set_clipboard_handle(rtf_fmt, h_rtf);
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

fn with_locked_nul_bytes<R>(h: HANDLE, f: impl FnOnce(&[u8]) -> R) -> Option<R> {
    with_locked_bytes(h, 1, |slice| {
        let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
        f(&slice[..end])
    })
}

fn with_locked_nul_u16_bytes<R>(h: HANDLE, f: impl FnOnce(&[u8]) -> R) -> Option<R> {
    with_locked_bytes(h, 2, |slice| {
        let (pairs, _) = slice.as_chunks::<2>();
        let end = pairs.iter().position(|&w| w == [0, 0]).unwrap_or(pairs.len());
        f(&slice[..end * 2])
    })
}

#[cfg(test)]
fn read_hglobal_nul_bytes(h: HANDLE) -> Option<Vec<u8>> {
    with_locked_nul_bytes(h, |s| s.to_vec())
}

#[cfg(test)]
fn read_hglobal_nul_u16_as_le(h: HANDLE) -> Option<Vec<u8>> {
    with_locked_nul_u16_bytes(h, |s| s.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hglobal_helpers_round_trip_and_unlock_on_short_buffers() {
        let h_bytes = alloc_clipboard_buf(5, 1, |dst| dst.copy_from_slice(b"ab\0cd"))
            .expect("alloc bytes");
        assert_eq!(read_hglobal_nul_bytes(h_bytes.0), Some(b"ab".to_vec()));

        let utf16: Vec<u16> = "Tiếng".encode_utf16().collect();
        let h_uni = alloc_clipboard_buf(utf16.len() * 2, 2, |dst| {
            for (chunk, &w) in dst.chunks_exact_mut(2).zip(&utf16) {
                chunk.copy_from_slice(&w.to_le_bytes());
            }
        })
        .expect("alloc utf16");
        let expected: Vec<u8> = utf16.iter().flat_map(|w| w.to_le_bytes()).collect();
        assert_eq!(read_hglobal_nul_u16_as_le(h_uni.0), Some(expected));

        // Verify the `sz < min_len` path without assuming GlobalSize returns exact requested size.
        let h_short = alloc_clipboard_buf(0, 1, |_| {}).expect("alloc 1-byte");
        let actual_sz = unsafe { GlobalSize(h_short.0) };
        assert!(actual_sz >= 1);
        assert_eq!(with_locked_bytes(h_short.0, actual_sz + 1, |b| b.len()), None);
        if actual_sz < 2 {
            assert_eq!(read_hglobal_nul_u16_as_le(h_short.0), None);
        }
        assert_eq!(read_hglobal_nul_bytes(h_short.0), Some(Vec::new()));

        assert_eq!(read_hglobal_nul_bytes(std::ptr::null_mut()), None);
        assert_eq!(read_hglobal_nul_u16_as_le(std::ptr::null_mut()), None);
        // Overflow check in payload_len + nul_bytes.
        assert!(alloc_clipboard_buf(usize::MAX, 1, |_| {}).is_none());
    }

    #[test]
    fn direct_unicode_and_ansi_matches_convert_bytes_and_shrinks() {
        let samples: &[(CharsetId, &[u8])] = &[
            (CharsetId::Tcvn3, b""),
            (CharsetId::Tcvn3, b"Xin ch\xb5o Vi\xd6t Nam! C\xb8m \xacn b\xb9n."),
            (CharsetId::Utf8, "Tiếng Việt 😀 ăâđêôơư".as_bytes()),
            (CharsetId::VniWin, b"Vie\xe4t Nam - o\xe2ng \xf1i"),
        ];
        for &(in_cs, src) in samples {
            for opts in [
                ConvertOptions::default(),
                ConvertOptions {
                    to_upper: true,
                    ..ConvertOptions::default()
                },
                ConvertOptions {
                    remove_tone: true,
                    ..ConvertOptions::default()
                },
            ] {
                let expected_le = convert_bytes(in_cs, CharsetId::Unicode, src, opts);
                let (h_uni, h_ansi) = match convert_direct_unicode_and_ansi(in_cs, src, opts) {
                    Ok(pair) => pair,
                    Err(_) => panic!("direct convert failed for in_cs={in_cs:?} opts={opts:?}"),
                };
                let got_le = read_hglobal_nul_u16_as_le(h_uni.0).expect("read uni");
                assert_eq!(got_le, expected_le, "in_cs={in_cs:?} opts={opts:?}");
                let expected_ansi: Vec<u8> = expected_le
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|&p| {
                        let w = u16::from_le_bytes(p);
                        if w > 0xFF { b'?' } else { w as u8 }
                    })
                    .collect();
                let got_ansi = read_hglobal_nul_bytes(h_ansi.0).expect("read ansi");
                assert_eq!(got_ansi, expected_ansi);
            }
        }
        // Fallback helper matches direct output as well.
        let utf16_le = convert_bytes(
            CharsetId::Utf8,
            CharsetId::Unicode,
            "Tiếng Việt 😀".as_bytes(),
            ConvertOptions::default(),
        );
        let (h_uni, h_ansi) = alloc_unicode_and_ansi_le(&utf16_le).expect("alloc le");
        assert_eq!(read_hglobal_nul_u16_as_le(h_uni.0), Some(utf16_le));
        assert!(read_hglobal_nul_bytes(h_ansi.0).is_some());
    }

    #[test]
    fn clipboard_error_messages_localize() {
        for err in [
            ClipboardError::OpenFailed,
            ClipboardError::ReadFailed,
            ClipboardError::OutOfMemory,
        ] {
            let vi = err.message(true);
            let en = err.message(false);
            assert_ne!(vi, en);
            assert!(!vi.is_empty());
            assert!(!en.is_empty());
        }
    }
}
