//! Safe Win32 helpers backed by `windows-sys`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr;
use std::sync::OnceLock;

use windows_sys::Wdk::System::SystemServices::RtlGetVersion;
use windows_sys::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    ANTIALIASED_QUALITY, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CLEARTYPE_QUALITY, CreateBitmap,
    CreateCompatibleDC, CreateDIBSection, CreateFontIndirectW, DEFAULT_CHARSET, DIB_RGB_COLORS,
    DeleteDC, DeleteObject, EnumFontFamiliesExW, FIXED, FW_BOLD, FW_NORMAL, GDI_ERROR,
    GGO_GRAY8_BITMAP, GLYPHMETRICS, GetDC, GetGlyphOutlineW, GetTextMetricsW, HBITMAP, HFONT,
    LOGFONTW, MAT2, RGBQUAD, ReleaseDC, SelectObject, TEXTMETRICW,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::SystemInformation::OSVERSIONINFOW;
use windows_sys::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, GetSaveFileNameW, OFN_FILEMUSTEXIST, OFN_HIDEREADONLY, OFN_OVERWRITEPROMPT,
    OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows_sys::Win32::UI::HiDpi::GetSystemMetricsForDpi;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, CreateIconIndirect, GetSystemMetrics, GetWindowTextLengthW, GetWindowTextW,
    HICON, HWND_NOTOPMOST, HWND_TOPMOST, ICONINFO, IMAGE_ICON, IsWindow, IsWindowVisible,
    LR_DEFAULTCOLOR, LR_SHARED, LoadImageW, MESSAGEBOX_STYLE, MessageBoxW, SM_CXICON, SM_CXSMICON,
    SM_CYICON, SM_CYSMICON, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SetForegroundWindow,
    SetWindowPos, SetWindowTextW, WM_USER,
};

pub mod admin;
pub mod clipboard;
pub mod dialogs;
pub mod hooks;
pub mod msgbox;
pub mod theme;
pub mod tray;

// Custom application window messages
pub const WM_APP_TRAY: u32 = WM_USER + 1;
pub const WM_APP_SHOW_TOOLKIT: u32 = 0x0466;
pub const WM_APP_SHOW_CONFIG: u32 = 0x0467;
pub const WM_APP_CONVERT_CLIPBOARD: u32 = 0x0468;
pub const WM_APP_SET_CHARSET: u32 = 0x0469;
pub const WM_APP_SWITCH_NOTIFY: u32 = 0x046B;
pub const SWITCH_NOTIFY_SILENT: usize = 1;
pub const SWITCH_NOTIFY_TRAY_ONLY: usize = 2;

pub fn main_window_title(elevated: bool) -> &'static str {
    if elevated {
        concat!("NeoUnikey ", env!("CARGO_PKG_VERSION"), " (Admin)")
    } else {
        concat!("NeoUnikey ", env!("CARGO_PKG_VERSION"))
    }
}

pub fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

pub fn get_window_text(hwnd: HWND) -> String {
    unsafe {
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; len as usize + 1];
        GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        from_wide(&buf)
    }
}

pub fn set_window_text(hwnd: HWND, text: &str) {
    let w = to_wide(text);
    unsafe {
        SetWindowTextW(hwnd, w.as_ptr());
    }
}

/// Brings a visible top-level window to the foreground.
///
/// When Windows denies foreground activation (e.g. after a Task Scheduler launch or
/// returning from a UAC helper), temporarily promotes the window to topmost and back
/// to normal so it rises above regular windows without staying pinned on top.
pub(crate) fn bring_window_to_front(hwnd: HWND) {
    if hwnd.is_null() || unsafe { IsWindow(hwnd) == 0 || IsWindowVisible(hwnd) == 0 } {
        return;
    }
    unsafe {
        if SetForegroundWindow(hwnd) != 0 {
            BringWindowToTop(hwnd);
            return;
        }
        SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
        );
        SetWindowPos(
            hwnd,
            HWND_NOTOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
        );
        BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
    }
}

pub fn msg_box(hwnd: HWND, text: &str, caption: &str, flags: MESSAGEBOX_STYLE) -> i32 {
    if theme::is_dark_mode() && msgbox::supports_flags(flags) {
        return msgbox::show_message_box(hwnd, text, caption, flags);
    }
    let wt = to_wide(text);
    let wc = to_wide(caption);
    unsafe { MessageBoxW(hwnd, wt.as_ptr(), wc.as_ptr(), flags) }
}

/// Icon codepoints present in both `Segoe Fluent Icons` (Windows 11) and `Segoe MDL2 Assets` (Windows 10).
pub mod icons {
    pub const QUICK_NOTE: char = '\u{E70B}';
    pub const CHEVRON_DOWN: char = '\u{E70D}';
    pub const CHEVRON_UP: char = '\u{E70E}';
    pub const EDIT: char = '\u{E70F}';
    pub const ADD: char = '\u{E710}';
    pub const CANCEL: char = '\u{E711}';
    pub const MORE: char = '\u{E712}';
    pub const SETTINGS: char = '\u{E713}';
    pub const REFRESH: char = '\u{E72C}';
    pub const CHECK_MARK: char = '\u{E73E}';
    pub const UP: char = '\u{E74A}';
    pub const DOWN: char = '\u{E74B}';
    pub const DELETE: char = '\u{E74D}';
    pub const SAVE: char = '\u{E74E}';
    pub const KEYBOARD: char = '\u{E765}';
    pub const GLOBE: char = '\u{E774}';
    pub const POWER_BUTTON: char = '\u{E7E8}';
    pub const CLEAR: char = '\u{E894}';
    pub const SYNC: char = '\u{E895}';
    pub const HELP: char = '\u{E897}';
    pub const SWITCH: char = '\u{E8AB}';
    pub const FOLDER_OPEN: char = '\u{E8E5}';
    pub const REPAIR: char = '\u{E90F}';
    pub const INFO: char = '\u{E946}';
}

/// Returns the Windows NT build number (e.g. 22000+ for Windows 11), or `0` on failure.
pub fn windows_build_number() -> u32 {
    static BUILD: OnceLock<u32> = OnceLock::new();
    *BUILD.get_or_init(|| {
        let mut info = OSVERSIONINFOW::default();
        info.dwOSVersionInfoSize = std::mem::size_of::<OSVERSIONINFOW>() as u32;
        if unsafe { RtlGetVersion(&mut info) } == 0 && info.dwMajorVersion >= 10 {
            info.dwBuildNumber
        } else {
            0
        }
    })
}

/// Returns `true` when running on Windows 11 (NT 10.0 build 22000 or newer).
pub fn is_windows_11() -> bool {
    windows_build_number() >= 22000
}

/// Returns `w * h` as `usize` when both dimensions are strictly positive and their product fits in `i32` and `usize`.
pub(crate) fn pixel_count(w: i32, h: i32) -> Option<usize> {
    if w <= 0 || h <= 0 {
        return None;
    }
    let prod = w.checked_mul(h)?;
    usize::try_from(prod).ok()
}

fn font_exists(face: &str) -> bool {
    unsafe extern "system" fn enum_proc(
        _lf: *const LOGFONTW,
        _tm: *const TEXTMETRICW,
        _font_type: u32,
        lp: LPARAM,
    ) -> i32 {
        let found = lp as *mut bool;
        if !found.is_null() {
            unsafe { *found = true };
        }
        0
    }
    let mut lf = LOGFONTW::default();
    lf.lfCharSet = DEFAULT_CHARSET;
    let w = to_wide(face);
    let copy_len = w.len().min(lf.lfFaceName.len());
    lf.lfFaceName[..copy_len].copy_from_slice(&w[..copy_len]);
    let mut found = false;
    unsafe {
        let dc = GetDC(ptr::null_mut());
        if !dc.is_null() {
            EnumFontFamiliesExW(dc, &lf, Some(enum_proc), &mut found as *mut bool as LPARAM, 0);
            ReleaseDC(ptr::null_mut(), dc);
        }
    }
    found
}

/// Returns `"Segoe UI Variable Text"` on Windows 11 (when installed), else `"Segoe UI"`.
pub fn ui_font_family() -> &'static str {
    static FACE: OnceLock<&'static str> = OnceLock::new();
    FACE.get_or_init(|| {
        if is_windows_11() && font_exists("Segoe UI Variable Text") {
            "Segoe UI Variable Text"
        } else {
            "Segoe UI"
        }
    })
}

/// Returns `"Segoe Fluent Icons"` on Windows 11 (when installed), else `"Segoe MDL2 Assets"`.
pub fn icon_font_family() -> &'static str {
    static FACE: OnceLock<&'static str> = OnceLock::new();
    FACE.get_or_init(|| {
        if is_windows_11() && font_exists("Segoe Fluent Icons") {
            "Segoe Fluent Icons"
        } else {
            "Segoe MDL2 Assets"
        }
    })
}

fn create_font(face: &str, height: i32, bold: bool, quality: u8) -> HFONT {
    let mut lf = LOGFONTW::default();
    lf.lfHeight = height;
    lf.lfWeight = if bold { FW_BOLD } else { FW_NORMAL } as i32;
    lf.lfCharSet = DEFAULT_CHARSET;
    lf.lfQuality = quality;
    let wface = to_wide(face);
    let copy_len = wface.len().min(lf.lfFaceName.len());
    lf.lfFaceName[..copy_len].copy_from_slice(&wface[..copy_len]);
    unsafe { CreateFontIndirectW(&lf) }
}

pub fn create_ui_font(height: i32, bold: bool) -> HFONT {
    create_font(ui_font_family(), height, bold, CLEARTYPE_QUALITY)
}

pub fn create_icon_font(height: i32) -> HFONT {
    create_font(icon_font_family(), height, false, ANTIALIASED_QUALITY)
}

thread_local! {
    static GLYPH_ALPHA_CACHE: RefCell<HashMap<(char, i32), Box<[u8]>>> =
        RefCell::new(HashMap::new());
}

/// Rasterizes a single icon glyph into a top-down `size x size` buffer of linear coverage
/// bytes (`0..=255`) using `GetGlyphOutlineW(GGO_GRAY8_BITMAP)`.
///
/// Using `GGO_GRAY8_BITMAP` avoids GDI `DrawTextW`'s gamma-encoded white-on-black alpha
/// (which collapses low coverages and boosts every edge pixel to >= 40% opacity, making icons
/// look harsh and jagged when composited onto light backgrounds).
fn rasterize_glyph_alpha_on_dc(
    mem_dc: windows_sys::Win32::Graphics::Gdi::HDC,
    glyph: char,
    size: i32,
    tm: Option<&TEXTMETRICW>,
) -> Box<[u8]> {
    let size = size.max(1);
    let mut alpha = vec![0u8; (size * size) as usize];
    let mat = MAT2 {
        eM11: FIXED { fract: 0, value: 1 },
        eM12: FIXED { fract: 0, value: 0 },
        eM21: FIXED { fract: 0, value: 0 },
        eM22: FIXED { fract: 0, value: 1 },
    };
    let mut gm = GLYPHMETRICS::default();
    let buf_size = unsafe {
        GetGlyphOutlineW(
            mem_dc,
            glyph as u32,
            GGO_GRAY8_BITMAP,
            &mut gm,
            0,
            ptr::null_mut(),
            &mat,
        )
    };
    if buf_size != 0 && buf_size != GDI_ERROR as u32 {
        let mut raw = vec![0u8; buf_size as usize];
        let ret = unsafe {
            GetGlyphOutlineW(
                mem_dc,
                glyph as u32,
                GGO_GRAY8_BITMAP,
                &mut gm,
                buf_size,
                raw.as_mut_ptr().cast::<c_void>(),
                &mat,
            )
        };
        if ret != GDI_ERROR as u32 {
            let bw = gm.gmBlackBoxX as i32;
            let bh = gm.gmBlackBoxY as i32;
            let stride = ((gm.gmBlackBoxX as usize + 3) / 4) * 4;
            // Center icon glyphs within the em cell so 16x16-grid icon fonts keep straight
            // strokes locked to whole pixels; fall back to black-box centering when requested
            // (e.g. capital letters without descenders) or if a glyph overflows the em cell.
            let (ox, oy) = if let Some(tm) = tm {
                let cell_ox = (size - gm.gmCellIncX as i32) / 2 + gm.gmptGlyphOrigin.x;
                let cell_oy = (size - tm.tmHeight) / 2 + tm.tmAscent - gm.gmptGlyphOrigin.y;
                if cell_ox < 0 || cell_oy < 0 || cell_ox + bw > size || cell_oy + bh > size {
                    ((size - bw) / 2, (size - bh) / 2)
                } else {
                    (cell_ox, cell_oy)
                }
            } else {
                ((size - bw) / 2, (size - bh) / 2)
            };

            for y in 0..bh {
                let dy = oy + y;
                if dy < 0 || dy >= size {
                    continue;
                }
                let row_off = y as usize * stride;
                for x in 0..bw {
                    let dx = ox + x;
                    if dx < 0 || dx >= size {
                        continue;
                    }
                    let cov = raw.get(row_off + x as usize).copied().unwrap_or(0).min(64) as u32;
                    if cov > 0 {
                        alpha[(dy * size + dx) as usize] = ((cov * 255 + 32) / 64) as u8;
                    }
                }
            }
        }
    }
    alpha.into_boxed_slice()
}

fn rasterize_glyph_batch_with_font(
    glyphs: &[char],
    size: i32,
    font: HFONT,
    center_black_box: bool,
) -> Vec<Box<[u8]>> {
    let size = size.max(1);
    if font.is_null() || glyphs.is_empty() {
        return glyphs
            .iter()
            .map(|_| vec![0u8; (size * size) as usize].into_boxed_slice())
            .collect();
    }
    unsafe {
        let screen_dc = GetDC(ptr::null_mut());
        if screen_dc.is_null() {
            return glyphs
                .iter()
                .map(|_| vec![0u8; (size * size) as usize].into_boxed_slice())
                .collect();
        }
        let mem_dc = CreateCompatibleDC(screen_dc);
        if mem_dc.is_null() {
            ReleaseDC(ptr::null_mut(), screen_dc);
            return glyphs
                .iter()
                .map(|_| vec![0u8; (size * size) as usize].into_boxed_slice())
                .collect();
        }
        let old_font = SelectObject(mem_dc, font);
        let mut tm = TEXTMETRICW::default();
        let tm_opt = if !center_black_box && GetTextMetricsW(mem_dc, &mut tm) != 0 {
            Some(&tm)
        } else {
            None
        };
        let out = glyphs
            .iter()
            .map(|&glyph| rasterize_glyph_alpha_on_dc(mem_dc, glyph, size, tm_opt))
            .collect();
        SelectObject(mem_dc, old_font);
        DeleteDC(mem_dc);
        ReleaseDC(ptr::null_mut(), screen_dc);
        out
    }
}

/// Pre-rasterizes any uncached icon glyphs at `size` using a single font and memory DC.
pub fn prewarm_glyph_icons(glyphs: &[char], size: i32) {
    let size = size.max(1);
    if pixel_count(size, size).is_none() || glyphs.is_empty() {
        return;
    }
    let missing: Vec<char> = GLYPH_ALPHA_CACHE.with(|cache| {
        let map = cache.borrow();
        let mut out = Vec::new();
        for &glyph in glyphs {
            if !map.contains_key(&(glyph, size)) && !out.contains(&glyph) {
                out.push(glyph);
            }
        }
        out
    });
    if missing.is_empty() {
        return;
    }
    let font = create_icon_font(-size);
    let alphas = rasterize_glyph_batch_with_font(&missing, size, font, false);
    if !font.is_null() {
        unsafe { DeleteObject(font) };
    }
    GLYPH_ALPHA_CACHE.with(|cache| {
        let mut map = cache.borrow_mut();
        for (glyph, alpha) in missing.into_iter().zip(alphas) {
            map.entry((glyph, size)).or_insert(alpha);
        }
    });
}

fn with_glyph_alpha<R>(glyph: char, size: i32, f: impl FnOnce(&[u8]) -> R) -> R {
    let size = size.max(1);
    let cached = GLYPH_ALPHA_CACHE.with(|cache| cache.borrow().contains_key(&(glyph, size)));
    if !cached {
        prewarm_glyph_icons(&[glyph], size);
    }
    GLYPH_ALPHA_CACHE.with(|cache| {
        let map = cache.borrow();
        if let Some(alpha) = map.get(&(glyph, size)) {
            f(alpha)
        } else {
            let empty = vec![0u8; (size * size) as usize];
            f(&empty)
        }
    })
}

#[cfg(test)]
fn rasterize_glyph_alpha(glyph: char, size: i32) -> Vec<u8> {
    with_glyph_alpha(glyph, size, |alpha| alpha.to_vec())
}

/// Renders a single icon glyph into a 32-bit premultiplied-alpha ARGB `HBITMAP`
/// (for APIs such as `MENUITEMINFOW::hbmpItem` / `GdiAlphaBlend`).
pub fn render_glyph_bitmap(glyph: char, size: i32, color: COLORREF) -> HBITMAP {
    let size = size.max(1);
    with_glyph_alpha(glyph, size, |alpha| {
        render_glyph_bitmap_from_alpha(alpha, size, color, true)
    })
}

fn render_glyph_bitmap_from_alpha(
    alpha: &[u8],
    size: i32,
    color: COLORREF,
    premultiply: bool,
) -> HBITMAP {
    let Some(px_count) = pixel_count(size, size) else {
        return ptr::null_mut();
    };
    if alpha.len() < px_count {
        return ptr::null_mut();
    }
    let tr = color & 0xFF;
    let tg = (color >> 8) & 0xFF;
    let tb = (color >> 16) & 0xFF;

    unsafe {
        let bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size,
                biHeight: size, // bottom-up 32-bit DIB
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            },
            bmiColors: [RGBQUAD {
                rgbBlue: 0,
                rgbGreen: 0,
                rgbRed: 0,
                rgbReserved: 0,
            }],
        };
        let mut bits: *mut c_void = ptr::null_mut();
        // With DIB_RGB_COLORS, CreateDIBSection does not use the HDC argument.
        let hbm = CreateDIBSection(
            ptr::null_mut(),
            &bi,
            DIB_RGB_COLORS,
            &mut bits,
            ptr::null_mut(),
            0,
        );
        let px_ptr = bits.cast::<u32>();
        if hbm.is_null() || px_ptr.is_null() {
            if !hbm.is_null() {
                DeleteObject(hbm);
            }
            return ptr::null_mut();
        }

        // `CreateDIBSection` guarantees 4-byte alignment for 32-bpp DIB buffers.
        let pixels = std::slice::from_raw_parts_mut(px_ptr, px_count);
        for y in 0..size {
            let src_row = (y * size) as usize;
            let dst_row = ((size - 1 - y) * size) as usize;
            for x in 0..size as usize {
                let a = alpha[src_row + x] as u32;
                if a > 0 {
                    let (r, g, b) = if premultiply {
                        (
                            (tr * a + 127) / 255,
                            (tg * a + 127) / 255,
                            (tb * a + 127) / 255,
                        )
                    } else {
                        (tr, tg, tb)
                    };
                    pixels[dst_row + x] = (a << 24) | (r << 16) | (g << 8) | b;
                }
            }
        }
        hbm
    }
}

fn render_icon_from_alpha(alpha: &[u8], size: i32, color: COLORREF) -> HICON {
    // Win32 icon consumers (`ImageList_ReplaceIcon`, `DrawIconEx`, `Shell_NotifyIconW`) expect
    // straight (non-premultiplied) RGB in `hbmColor` and premultiply during blending.
    let hbm_color = render_glyph_bitmap_from_alpha(alpha, size, color, false);
    if hbm_color.is_null() {
        return ptr::null_mut();
    }
    let row_bytes = (((size + 15) / 16) * 2) as usize;
    let mut mask_bits = vec![0u8; row_bytes * size as usize];
    // 1-bpp AND mask is top-down MSB-first; 1 = transparent, 0 = opaque.
    for y in 0..size {
        for x in 0..size {
            if alpha[(y * size + x) as usize] == 0 {
                mask_bits[y as usize * row_bytes + (x as usize / 8)] |= 0x80 >> (x & 7);
            }
        }
    }
    unsafe {
        let hbm_mask = CreateBitmap(size, size, 1, 1, mask_bits.as_ptr().cast::<c_void>());
        let ii = ICONINFO {
            fIcon: 1,
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: hbm_mask,
            hbmColor: hbm_color,
        };
        let icon = CreateIconIndirect(&ii);
        DeleteObject(hbm_color);
        DeleteObject(hbm_mask);
        icon
    }
}

/// Renders a single icon glyph into a 32-bit straight-alpha `HICON` (caller must call `DestroyIcon`).
pub fn render_glyph_icon(glyph: char, size: i32, color: COLORREF) -> HICON {
    let size = size.max(1);
    with_glyph_alpha(glyph, size, |alpha| {
        render_icon_from_alpha(alpha, size, color)
    })
}

/// Renders a single UI-font character centered by its black box into a 32-bit straight-alpha
/// `HICON` (caller must call `DestroyIcon`).
pub fn render_letter_icon(
    glyph: char,
    size: i32,
    font_height: i32,
    bold: bool,
    color: COLORREF,
) -> HICON {
    if pixel_count(size, size).is_none() {
        return ptr::null_mut();
    }
    let font = create_ui_font(font_height, bold);
    if font.is_null() {
        return ptr::null_mut();
    }
    let alphas = rasterize_glyph_batch_with_font(&[glyph], size, font, true);
    unsafe { DeleteObject(font) };
    render_icon_from_alpha(&alphas[0], size, color)
}

/// Renders two UI-font characters sharing one font and memory DC into 32-bit straight-alpha
/// `HICON`s (caller must call `DestroyIcon` on non-null handles).
pub fn render_letter_icon_pair(
    first: (char, COLORREF),
    second: (char, COLORREF),
    size: i32,
    font_height: i32,
    bold: bool,
) -> (HICON, HICON) {
    if pixel_count(size, size).is_none() {
        return (ptr::null_mut(), ptr::null_mut());
    }
    let font = create_ui_font(font_height, bold);
    if font.is_null() {
        return (ptr::null_mut(), ptr::null_mut());
    }
    let alphas = rasterize_glyph_batch_with_font(&[first.0, second.0], size, font, true);
    unsafe { DeleteObject(font) };
    (
        render_icon_from_alpha(&alphas[0], size, first.1),
        render_icon_from_alpha(&alphas[1], size, second.1),
    )
}

pub fn open_file_dialog(owner: HWND, title: &str, filter_pairs: &[(&str, &str)]) -> Option<String> {
    let mut filter = Vec::<u16>::new();
    for &(label, pat) in filter_pairs {
        filter.extend(label.encode_utf16());
        filter.push(0);
        filter.extend(pat.encode_utf16());
        filter.push(0);
    }
    filter.push(0);
    let mut file_buf = vec![0u16; 1024];
    let wtitle = to_wide(title);
    let mut ofn = OPENFILENAMEW::default();
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.hwndOwner = owner;
    ofn.lpstrFilter = filter.as_ptr();
    ofn.lpstrFile = file_buf.as_mut_ptr();
    ofn.nMaxFile = file_buf.len() as u32;
    ofn.lpstrTitle = wtitle.as_ptr();
    ofn.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_HIDEREADONLY;
    if unsafe { GetOpenFileNameW(&mut ofn) } != 0 {
        Some(from_wide(&file_buf))
    } else {
        None
    }
}

pub fn save_file_dialog(
    owner: HWND,
    title: &str,
    default_ext: &str,
    filter_pairs: &[(&str, &str)],
) -> Option<String> {
    let mut filter = Vec::<u16>::new();
    for &(label, pat) in filter_pairs {
        filter.extend(label.encode_utf16());
        filter.push(0);
        filter.extend(pat.encode_utf16());
        filter.push(0);
    }
    filter.push(0);
    let mut file_buf = vec![0u16; 1024];
    let wtitle = to_wide(title);
    let wext = to_wide(default_ext);
    let mut ofn = OPENFILENAMEW::default();
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.hwndOwner = owner;
    ofn.lpstrFilter = filter.as_ptr();
    ofn.lpstrFile = file_buf.as_mut_ptr();
    ofn.nMaxFile = file_buf.len() as u32;
    ofn.lpstrTitle = wtitle.as_ptr();
    ofn.lpstrDefExt = wext.as_ptr();
    ofn.Flags = OFN_OVERWRITEPROMPT | OFN_HIDEREADONLY;
    if unsafe { GetSaveFileNameW(&mut ofn) } != 0 {
        Some(from_wide(&file_buf))
    } else {
        None
    }
}

/// Resource ID of the embedded application icon (`RT_GROUP_ICON`).
pub const IDI_APP_ICON: u16 = 1;

pub fn instance() -> HINSTANCE {
    unsafe { GetModuleHandleW(ptr::null()) }
}

/// Loads a shared handle to the embedded application icon sized for the system DPI.
/// Callers must not pass the returned handle to `DestroyIcon`.
pub fn load_app_icon_shared(small: bool) -> HICON {
    let (cx_metric, cy_metric) = if small {
        (SM_CXSMICON, SM_CYSMICON)
    } else {
        (SM_CXICON, SM_CYICON)
    };
    unsafe {
        let cx = GetSystemMetrics(cx_metric);
        let cy = GetSystemMetrics(cy_metric);
        LoadImageW(
            instance(),
            ptr::without_provenance::<u16>(IDI_APP_ICON as usize),
            IMAGE_ICON,
            cx,
            cy,
            LR_SHARED,
        ) as HICON
    }
}

/// Loads an owned handle to the embedded application icon sized to `size x size` pixels.
/// Callers must release non-null handles with `DestroyIcon`.
pub fn load_app_icon_at_size(size: i32) -> HICON {
    let size = size.max(1);
    unsafe {
        LoadImageW(
            instance(),
            ptr::without_provenance::<u16>(IDI_APP_ICON as usize),
            IMAGE_ICON,
            size,
            size,
            LR_DEFAULTCOLOR,
        ) as HICON
    }
}

/// Loads an owned handle to the embedded application icon sized for `dpi`.
/// Callers must release non-null handles with `DestroyIcon`.
pub fn load_app_icon_for_dpi(dpi: u32, small: bool) -> HICON {
    let (cx_metric, cy_metric) = if small {
        (SM_CXSMICON, SM_CYSMICON)
    } else {
        (SM_CXICON, SM_CYICON)
    };
    unsafe {
        let (cx, cy) = if dpi == 0 {
            (GetSystemMetrics(cx_metric), GetSystemMetrics(cy_metric))
        } else {
            (
                GetSystemMetricsForDpi(cx_metric, dpi),
                GetSystemMetricsForDpi(cy_metric, dpi),
            )
        };
        LoadImageW(
            instance(),
            ptr::without_provenance::<u16>(IDI_APP_ICON as usize),
            IMAGE_ICON,
            cx,
            cy,
            LR_DEFAULTCOLOR,
        ) as HICON
    }
}

pub fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

/// Registry helper functions.
pub mod reg {
    use std::ptr;

    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_DWORD, REG_SZ, REG_VALUE_TYPE,
        RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW,
        RegSetValueExW,
    };

    use super::{from_wide, to_wide};

    pub fn open_read(subkey: &str) -> Option<HKEY> {
        let mut hkey: HKEY = ptr::null_mut();
        let ws = to_wide(subkey);
        let st = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, ws.as_ptr(), 0, KEY_READ, &mut hkey) };
        if st == 0 { Some(hkey) } else { None }
    }

    pub fn create_write(subkey: &str) -> Option<HKEY> {
        let mut hkey: HKEY = ptr::null_mut();
        let mut disp = 0u32;
        let ws = to_wide(subkey);
        let st = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                ws.as_ptr(),
                0,
                ptr::null(),
                0,
                KEY_READ | KEY_WRITE,
                ptr::null(),
                &mut hkey,
                &mut disp,
            )
        };
        if st == 0 { Some(hkey) } else { None }
    }

    pub fn read_string(hkey: HKEY, name: &str) -> Option<String> {
        let wn = to_wide(name);
        let mut ty: REG_VALUE_TYPE = 0;
        let mut cb = 0u32;
        let st = unsafe {
            RegQueryValueExW(hkey, wn.as_ptr(), ptr::null(), &mut ty, ptr::null_mut(), &mut cb)
        };
        if st != 0 || cb == 0 {
            return None;
        }
        let mut buf = vec![0u16; (cb as usize + 1) / 2];
        let st = unsafe {
            RegQueryValueExW(
                hkey,
                wn.as_ptr(),
                ptr::null(),
                &mut ty,
                buf.as_mut_ptr().cast::<u8>(),
                &mut cb,
            )
        };
        if st == 0 { Some(from_wide(&buf)) } else { None }
    }

    pub fn read_dword(hkey: HKEY, name: &str) -> Option<u32> {
        let wn = to_wide(name);
        let mut ty: REG_VALUE_TYPE = 0;
        let mut val = 0u32;
        let mut cb = std::mem::size_of::<u32>() as u32;
        let st = unsafe {
            RegQueryValueExW(
                hkey,
                wn.as_ptr(),
                ptr::null(),
                &mut ty,
                (&mut val as *mut u32).cast::<u8>(),
                &mut cb,
            )
        };
        if st == 0 && ty == REG_DWORD && cb == std::mem::size_of::<u32>() as u32 {
            Some(val)
        } else {
            None
        }
    }

    pub fn write_string(hkey: HKEY, name: &str, val: &str) {
        let wn = to_wide(name);
        let wv = to_wide(val);
        unsafe {
            RegSetValueExW(
                hkey,
                wn.as_ptr(),
                0,
                REG_SZ,
                wv.as_ptr().cast::<u8>(),
                (wv.len() * 2) as u32,
            );
        }
    }

    pub fn delete_value(hkey: HKEY, name: &str) {
        let wn = to_wide(name);
        unsafe {
            RegDeleteValueW(hkey, wn.as_ptr());
        }
    }

    pub fn close_key(hkey: HKEY) {
        unsafe {
            RegCloseKey(hkey);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::DestroyIcon;

    #[test]
    fn font_selection_matches_os_and_fits_logfont() {
        let ui_face = ui_font_family();
        let icon_face = icon_font_family();
        assert!(ui_face.encode_utf16().count() < 32);
        assert!(icon_face.encode_utf16().count() < 32);
        if is_windows_11() {
            assert!(matches!(ui_face, "Segoe UI Variable Text" | "Segoe UI"));
            assert!(matches!(icon_face, "Segoe Fluent Icons" | "Segoe MDL2 Assets"));
        } else {
            assert_eq!(ui_face, "Segoe UI");
            assert_eq!(icon_face, "Segoe MDL2 Assets");
        }
    }

    #[test]
    fn all_shared_icons_render_to_bitmap_and_icon() {
        let all_icons = [
            icons::QUICK_NOTE,
            icons::CHEVRON_DOWN,
            icons::CHEVRON_UP,
            icons::EDIT,
            icons::ADD,
            icons::CANCEL,
            icons::MORE,
            icons::SETTINGS,
            icons::REFRESH,
            icons::CHECK_MARK,
            icons::UP,
            icons::DOWN,
            icons::DELETE,
            icons::SAVE,
            icons::KEYBOARD,
            icons::GLOBE,
            icons::POWER_BUTTON,
            icons::CLEAR,
            icons::SYNC,
            icons::HELP,
            icons::SWITCH,
            icons::FOLDER_OPEN,
            icons::REPAIR,
            icons::INFO,
        ];
        for glyph in all_icons {
            let alpha = rasterize_glyph_alpha(glyph, 16);
            assert!(
                alpha.iter().any(|&a| a > 0),
                "empty alpha for U+{:04X}",
                glyph as u32
            );
            let hbm = render_glyph_bitmap(glyph, 16, rgb(0, 0, 0));
            assert!(!hbm.is_null(), "bitmap failed for U+{:04X}", glyph as u32);
            unsafe { DeleteObject(hbm) };
        }
        // Curved/diagonal glyphs must keep true linear low-alpha edge coverage (< 96),
        // rather than GDI DrawTextW's gamma-boosted white-on-black alpha (min non-zero >= 104).
        for glyph in [icons::SETTINGS, icons::REFRESH, icons::GLOBE] {
            let alpha = rasterize_glyph_alpha(glyph, 16);
            assert!(
                alpha.iter().any(|&a| (1..96).contains(&a)),
                "missing low-alpha AA edge pixels for U+{:04X}",
                glyph as u32
            );
        }
        // Test common DPI sizes including odd non-multiple-of-8 20px (125% DPI) for 1-bpp mask stride
        for size in [16, 20, 24, 32] {
            let hicon = render_glyph_icon(icons::SETTINGS, size, rgb(0, 0, 0));
            assert!(!hicon.is_null(), "icon failed at size {size}");
            unsafe { DestroyIcon(hicon) };
        }
    }

    #[test]
    fn light_icon_blends_without_double_premultiplication() {
        use windows_sys::Win32::Foundation::RECT;
        use windows_sys::Win32::Graphics::Gdi::{BITMAP, CreateSolidBrush, FillRect, GdiFlush, GetObjectW};

        let size: i32 = 16;
        let bg: u8 = 51;
        let fg: u8 = 240;
        let alpha = rasterize_glyph_alpha(icons::POWER_BUTTON, size);

        // Premultiplied bitmap (for MIIM_BITMAP / GdiAlphaBlend) must store rgb <= alpha.
        let hbm_premul = render_glyph_bitmap_from_alpha(&alpha, size, rgb(fg, fg, fg), true);
        assert!(!hbm_premul.is_null());
        unsafe {
            let mut bm = BITMAP::default();
            assert_ne!(
                GetObjectW(
                    hbm_premul,
                    std::mem::size_of::<BITMAP>() as i32,
                    (&mut bm as *mut BITMAP).cast::<c_void>(),
                ),
                0
            );
            assert!(!bm.bmBits.is_null());
            let px = std::slice::from_raw_parts(bm.bmBits as *const u32, (size * size) as usize);
            assert!(px.iter().any(|&p| {
                let a = (p >> 24) & 0xFF;
                let r = (p >> 16) & 0xFF;
                a > 0 && a < 200 && r < fg as u32 && r <= a
            }));
            DeleteObject(hbm_premul);
        }

        // Icon drawn via DrawIconEx must blend linearly onto a dark background (no double-premultiplication
        // darkening below bg). ComCtl32 v6 ImageList_Draw uses the same straight-alpha HICON contract;
        // the unit-test binary has no ComCtl32 v6 manifest so it cannot exercise v6 ImageList_Draw directly.
        let hicon = render_glyph_icon(icons::POWER_BUTTON, size, rgb(fg, fg, fg));
        assert!(!hicon.is_null());
        unsafe {
            use windows_sys::Win32::UI::WindowsAndMessaging::{DI_NORMAL, DrawIconEx};

            let screen_dc = GetDC(ptr::null_mut());
            let mem_dc = CreateCompatibleDC(screen_dc);
            let bi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: size,
                    biHeight: size,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    biSizeImage: 0,
                    biXPelsPerMeter: 0,
                    biYPelsPerMeter: 0,
                    biClrUsed: 0,
                    biClrImportant: 0,
                },
                bmiColors: [RGBQUAD {
                    rgbBlue: 0,
                    rgbGreen: 0,
                    rgbRed: 0,
                    rgbReserved: 0,
                }],
            };
            let mut bits: *mut c_void = ptr::null_mut();
            let dst = CreateDIBSection(screen_dc, &bi, DIB_RGB_COLORS, &mut bits, ptr::null_mut(), 0);
            let old = SelectObject(mem_dc, dst);
            let br = CreateSolidBrush(rgb(bg, bg, bg));
            let rc = RECT {
                left: 0,
                top: 0,
                right: size,
                bottom: size,
            };
            FillRect(mem_dc, &rc, br);
            DeleteObject(br);
            assert_ne!(DrawIconEx(mem_dc, 0, 0, hicon, size, size, 0, ptr::null_mut(), DI_NORMAL), 0);
            GdiFlush();
            assert!(!bits.is_null());

            let pixels = std::slice::from_raw_parts(bits as *const u32, (size * size) as usize);
            let mut checked_semi = false;
            for y in 0..size {
                let dst_row = ((size - 1 - y) * size) as usize;
                let src_row = (y * size) as usize;
                for x in 0..size as usize {
                    let a = alpha[src_row + x] as i32;
                    let r = ((pixels[dst_row + x] >> 16) & 0xFF) as i32;
                    let expected = (fg as i32 * a + bg as i32 * (255 - a) + 127) / 255;
                    assert!(
                        (r - expected).abs() <= 2,
                        "pixel ({x},{y}) a={a}: got {r}, expected ~{expected}"
                    );
                    if (100..=160).contains(&a) {
                        checked_semi = true;
                    }
                }
            }
            assert!(checked_semi, "expected semi-transparent stem pixels");

            SelectObject(mem_dc, old);
            DeleteObject(dst);
            DeleteDC(mem_dc);
            ReleaseDC(ptr::null_mut(), screen_dc);
            DestroyIcon(hicon);
        }
    }

    #[test]
    fn pixel_count_and_glyph_bitmap_reject_invalid_inputs() {
        assert_eq!(pixel_count(16, 16), Some(256));
        assert_eq!(pixel_count(0, 16), None);
        assert_eq!(pixel_count(16, 0), None);
        assert_eq!(pixel_count(-1, 16), None);
        assert_eq!(pixel_count(16, -1), None);
        assert_eq!(pixel_count(-1, -1), None);
        assert_eq!(pixel_count(i32::MAX, i32::MAX), None);

        assert!(render_glyph_bitmap_from_alpha(&[], 0, rgb(0, 0, 0), true).is_null());
        assert!(render_glyph_bitmap_from_alpha(&[0u8; 4], -4, rgb(0, 0, 0), true).is_null());
        assert!(render_glyph_bitmap_from_alpha(&[0u8; 15], 4, rgb(0, 0, 0), true).is_null());
    }

    #[test]
    fn main_window_title_appends_admin_when_elevated() {
        assert_eq!(
            main_window_title(false),
            concat!("NeoUnikey ", env!("CARGO_PKG_VERSION"))
        );
        assert_eq!(
            main_window_title(true),
            concat!("NeoUnikey ", env!("CARGO_PKG_VERSION"), " (Admin)")
        );
    }

    #[test]
    fn ipc_message_ids_match_unikeynt() {
        assert_eq!(WM_APP_SHOW_TOOLKIT, 0x0466);
        assert_eq!(WM_APP_SHOW_CONFIG, 0x0467);
    }

    #[test]
    fn glyph_prewarm_populates_cache_and_pair_renders_icons() {
        prewarm_glyph_icons(&[icons::ADD, icons::CANCEL, icons::ADD], 18);
        let cached_add = GLYPH_ALPHA_CACHE.with(|cache| {
            let map = cache.borrow();
            assert!(map.contains_key(&(icons::ADD, 18)));
            assert!(map.contains_key(&(icons::CANCEL, 18)));
            map[&(icons::ADD, 18)].to_vec()
        });
        assert_eq!(rasterize_glyph_alpha(icons::ADD, 18), cached_add);
        assert!(cached_add.iter().any(|&a| a > 0));

        let (v_icon, e_icon) =
            render_letter_icon_pair(('V', rgb(232, 48, 48)), ('E', rgb(47, 128, 237)), 32, -40, true);
        assert!(!v_icon.is_null());
        assert!(!e_icon.is_null());
        unsafe {
            DestroyIcon(v_icon);
            DestroyIcon(e_icon);
        }
    }
}
