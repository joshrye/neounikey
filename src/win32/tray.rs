//! System tray icon rendering, context menu, and balloon notifications.

use std::ptr;

use windows_sys::Win32::Foundation::{HWND, POINT};
use windows_sys::Win32::Graphics::Gdi::{COLOR_MENUTEXT, DeleteObject, GetSysColor, HBITMAP};
use windows_sys::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIIF_NOSOUND, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, GetMenuItemCount, HICON, HMENU,
    MENU_ITEM_FLAGS, MENUITEMINFOW, MF_CHECKED, MF_POPUP, MF_SEPARATOR, MF_STRING, MF_UNCHECKED,
    MIIM_BITMAP, PostMessageW, SM_CXSMICON, SetForegroundWindow, SetMenuDefaultItem,
    SetMenuItemInfoW, TPM_BOTTOMALIGN, TPM_RIGHTALIGN, TPM_RIGHTBUTTON, TrackPopupMenu, WM_NULL,
};

use crate::charsets::CharsetId;
use crate::config::UserPref;
use crate::input_method::InputMethodId;
use crate::win32::{
    WM_APP_TRAY, icons, render_glyph_bitmap, render_letter_icon, render_letter_icon_pair, rgb,
    theme, to_wide,
};

pub const TRAY_ICON_ID: u32 = 6847;

// Menu command IDs matching UniKeyNT resource MENU 104
pub const IDM_CONFIG: usize = 40002;
pub const IDM_HELP: usize = 40015;
pub const IDM_TOOLKIT: usize = 40019;
pub const IDM_CONVERT_CLIP: usize = 40020;
pub const IDM_EXIT: usize = 1000;

pub const IDM_IM_TELEX: usize = 40050;
pub const IDM_IM_VNI: usize = 40051;
pub const IDM_IM_VIQR: usize = 40052;
pub const IDM_IM_USER: usize = 40055;
pub const IDM_IM_MSVI: usize = 40090;
pub const IDM_IM_SIMPLE_TELEX: usize = 40102;

pub const IDM_CS_UNICODE: usize = 40056;
pub const IDM_CS_TCVN3: usize = 40057;
pub const IDM_CS_VNI: usize = 40058;
pub const IDM_CS_VIQR: usize = 40073;
pub const IDM_CS_CP1258: usize = 40074;
pub const IDM_CS_UNICOMP: usize = 40076;
pub const IDM_CS_UTF8: usize = 40078;
pub const IDM_CS_NCR_DEC: usize = 40080;
pub const IDM_CS_NCR_HEX: usize = 40081;
pub const IDM_CS_CSTRING: usize = 40082;
pub const IDM_CS_XUTF8: usize = 40083;
pub const IDM_CS_VISCII: usize = 40084;
pub const IDM_CS_VPS: usize = 40085;
pub const IDM_CS_BKHCM2: usize = 40086;
pub const IDM_CS_BKHCM1: usize = 40087;
pub const IDM_CS_VIETWARE_X: usize = 40088;
pub const IDM_CS_VIETWARE_F: usize = 40089;

pub const IDM_TOGGLE_MACRO: usize = 40093;
pub const IDM_EDIT_MACRO: usize = 40094;
pub const IDM_TOGGLE_SPELL: usize = 40097;

/// Dynamically generates a transparent tray icon (`V` in red or `E` in blue).
pub fn create_mode_icon(vietnamese: bool) -> HICON {
    let size: i32 = 32;
    let color = if vietnamese {
        rgb(232, 48, 48)
    } else {
        rgb(47, 128, 237)
    };
    let letter = if vietnamese { 'V' } else { 'E' };
    // -40 em height yields a ~28-29 px cap height so V/E fill the 32x32 canvas without clipping.
    render_letter_icon(letter, size, -40, true, color)
}

/// Generates both tray mode icons (`V` and `E`) sharing a single font and memory DC.
pub fn create_mode_icons() -> (HICON, HICON) {
    render_letter_icon_pair(
        ('V', rgb(232, 48, 48)),
        ('E', rgb(47, 128, 237)),
        32,
        -40,
        true,
    )
}

fn new_notify_icon_data(hwnd: HWND) -> NOTIFYICONDATAW {
    let mut nid = NOTIFYICONDATAW::default();
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = TRAY_ICON_ID;
    nid
}

pub fn update_tray_icon(hwnd: HWND, icon: HICON, vietnamese: bool, exists: bool) {
    let mut nid = new_notify_icon_data(hwnd);
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    nid.uCallbackMessage = WM_APP_TRAY;
    nid.hIcon = icon;
    let tip = if vietnamese {
        "Click to turn off Vietnamese mode"
    } else {
        "Click to turn on Vietnamese mode"
    };
    let wt = to_wide(tip);
    let len = wt.len().min(nid.szTip.len());
    nid.szTip[..len].copy_from_slice(&wt[..len]);
    unsafe {
        Shell_NotifyIconW(if exists { NIM_MODIFY } else { NIM_ADD }, &nid);
    }
}

pub fn remove_tray_icon(hwnd: HWND) {
    let nid = new_notify_icon_data(hwnd);
    unsafe {
        Shell_NotifyIconW(NIM_DELETE, &nid);
    }
}

pub fn show_balloon(hwnd: HWND, title: &str, body: &str, silent: bool) {
    let mut nid = new_notify_icon_data(hwnd);
    nid.uFlags = NIF_INFO;
    nid.dwInfoFlags = NIIF_INFO | if silent { NIIF_NOSOUND } else { 0 };
    let wt = to_wide(title);
    let wb = to_wide(body);
    nid.szInfoTitle[..wt.len().min(64)].copy_from_slice(&wt[..wt.len().min(64)]);
    nid.szInfo[..wb.len().min(256)].copy_from_slice(&wb[..wb.len().min(256)]);
    unsafe {
        Shell_NotifyIconW(NIM_MODIFY, &nid);
    }
}

pub fn show_context_menu(hwnd: HWND, pref: &UserPref) {
    let vi = pref.viet_gui;
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        let dpi = {
            let d = GetDpiForWindow(hwnd);
            if d == 0 { 96 } else { d }
        };
        let icon_size = GetSystemMetricsForDpi(SM_CXSMICON, dpi).max(16);
        let dark_menu = theme::prepare_popup_menu_theme();
        let icon_color = if dark_menu {
            theme::DARK_TEXT
        } else {
            GetSysColor(COLOR_MENUTEXT)
        };
        let mut bitmaps: Vec<HBITMAP> = Vec::new();
        let add = |m: HMENU, flags: MENU_ITEM_FLAGS, id: usize, label: &str| {
            let w = to_wide(label);
            AppendMenuW(m, flags, id, w.as_ptr());
        };
        let add_icon = |m: HMENU,
                        flags: MENU_ITEM_FLAGS,
                        id: usize,
                        label: &str,
                        glyph: char,
                        bmps: &mut Vec<HBITMAP>| {
            add(m, flags, id, label);
            let pos = GetMenuItemCount(m) - 1;
            if pos >= 0 {
                let hbm = render_glyph_bitmap(glyph, icon_size, icon_color);
                if !hbm.is_null() {
                    let mut mii = MENUITEMINFOW::default();
                    mii.cbSize = std::mem::size_of::<MENUITEMINFOW>() as u32;
                    mii.fMask = MIIM_BITMAP;
                    mii.hbmpItem = hbm;
                    if SetMenuItemInfoW(m, pos as u32, 1, &mii) != 0 {
                        bmps.push(hbm);
                    } else {
                        DeleteObject(hbm);
                    }
                }
            }
        };
        let chk = |cond: bool| if cond { MF_CHECKED } else { MF_UNCHECKED };

        add_icon(menu, MF_STRING, IDM_HELP, if vi { "Hướng dẫn" } else { "Help" }, icons::HELP, &mut bitmaps);
        add_icon(menu, MF_STRING, IDM_TOOLKIT, if vi { "Công cụ chuyển mã...[CS+F6]" } else { "Encoding Converter...[CS+F6]" }, icons::REPAIR, &mut bitmaps);
        add_icon(menu, MF_STRING, IDM_CONVERT_CLIP, if vi { "Chuyển mã nhanh - [CS+F9]" } else { "Convert on the fly - [CS+F9]" }, icons::SWITCH, &mut bitmaps);
        AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());
        add(menu, MF_STRING | chk(pref.spell_check_enabled), IDM_TOGGLE_SPELL, if vi { "Bật kiểm tra chính tả" } else { "Enable spell checking" });
        add(menu, MF_STRING | chk(pref.macro_enabled), IDM_TOGGLE_MACRO, if vi { "Cho phép gõ tắt" } else { "Enable macro" });
        add_icon(menu, MF_STRING, IDM_EDIT_MACRO, if vi { "Soạn bảng gõ tắt..." } else { "Edit macro table..." }, icons::EDIT, &mut bitmaps);

        let im_menu = CreatePopupMenu();
        let cur_im = pref.input_method;
        add(im_menu, MF_STRING | chk(cur_im == InputMethodId::Telex as i32), IDM_IM_TELEX, "Telex");
        add(im_menu, MF_STRING | chk(cur_im == InputMethodId::SimpleTelex as i32), IDM_IM_SIMPLE_TELEX, if vi { "Telex giản lược" } else { "Simple Telex" });
        add(im_menu, MF_STRING | chk(cur_im == InputMethodId::Vni as i32), IDM_IM_VNI, "VNI");
        add(im_menu, MF_STRING | chk(cur_im == InputMethodId::Viqr as i32), IDM_IM_VIQR, "VIQR");
        add(im_menu, MF_STRING | chk(cur_im == InputMethodId::MicrosoftVi as i32), IDM_IM_MSVI, "Microsoft VI Layout");
        add(im_menu, MF_STRING | chk(cur_im == InputMethodId::UserDefined as i32), IDM_IM_USER, if vi { "Tự định nghĩa" } else { "User-defined" });
        add_icon(menu, MF_POPUP, im_menu as usize, if vi { "Kiểu gõ" } else { "Input Method" }, icons::KEYBOARD, &mut bitmaps);

        AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());
        let cs = pref.code_table;
        add(menu, MF_STRING | chk(cs == CharsetId::Unicode as i32), IDM_CS_UNICODE, "Unicode");
        add(menu, MF_STRING | chk(cs == CharsetId::Tcvn3 as i32), IDM_CS_TCVN3, "TCVN3 (ABC)");
        add(menu, MF_STRING | chk(cs == CharsetId::VniWin as i32), IDM_CS_VNI, "VNI Windows");

        let other = CreatePopupMenu();
        for &(id, cs_id, label) in &[
            (IDM_CS_VISCII, CharsetId::Viscii, "VISCII"),
            (IDM_CS_VPS, CharsetId::Vps, "VPS"),
            (IDM_CS_BKHCM2, CharsetId::BkHcm2, "BK HCM 2"),
            (IDM_CS_BKHCM1, CharsetId::BkHcm1, "BK HCM 1"),
            (IDM_CS_VIETWARE_X, CharsetId::VietwareX, "Vietware X"),
            (IDM_CS_VIETWARE_F, CharsetId::VietwareF, "Vietware F"),
        ] {
            add(other, MF_STRING | chk(cs == cs_id as i32), id, label);
        }
        AppendMenuW(other, MF_SEPARATOR, 0, ptr::null());
        for &(id, cs_id, label) in &[
            (IDM_CS_UTF8, CharsetId::Utf8, "UTF-8 Literal"),
            (IDM_CS_NCR_DEC, CharsetId::NcrDec, "NCR Decimal"),
            (IDM_CS_NCR_HEX, CharsetId::NcrHex, "NCR Hex"),
            (IDM_CS_CSTRING, CharsetId::UnicodeCString, "Unicode C String"),
            (IDM_CS_XUTF8, CharsetId::XUtf8, "X UTF-8"),
        ] {
            add(other, MF_STRING | chk(cs == cs_id as i32), id, label);
        }
        AppendMenuW(other, MF_SEPARATOR, 0, ptr::null());
        add(other, MF_STRING | chk(cs == CharsetId::Viqr as i32), IDM_CS_VIQR, "VIQR");
        add(other, MF_STRING | chk(cs == CharsetId::UnicodeComp as i32), IDM_CS_UNICOMP, if vi { "Unicode tổ hợp" } else { "Composite Unicode" });
        add(other, MF_STRING | chk(cs == CharsetId::WinCp1258 as i32), IDM_CS_CP1258, "Vietnamese locale CP 1258");
        add_icon(menu, MF_POPUP, other as usize, if vi { "Bảng mã khác" } else { "Other output character sets" }, icons::GLOBE, &mut bitmaps);

        AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());
        add_icon(menu, MF_STRING, IDM_CONFIG, if vi { "Bảng điều khiển...[CS+F5]" } else { "Configuration...[CS+F5]" }, icons::SETTINGS, &mut bitmaps);
        add_icon(menu, MF_STRING, IDM_EXIT, if vi { "Kết thúc" } else { "Exit" }, icons::POWER_BUTTON, &mut bitmaps);
        SetMenuDefaultItem(menu, IDM_CONFIG as u32, 0);

        let mut pt = POINT::default();
        GetCursorPos(&mut pt);
        SetForegroundWindow(hwnd);
        TrackPopupMenu(menu, TPM_RIGHTALIGN | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON, pt.x, pt.y, 0, hwnd, ptr::null());
        PostMessageW(hwnd, WM_NULL, 0, 0);
        theme::restore_app_theme();
        DestroyMenu(menu);
        for hbm in bitmaps {
            DeleteObject(hbm);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::c_void;
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection,
        CreateSolidBrush, DIB_RGB_COLORS, DeleteDC, FillRect, GdiFlush, GetDC, RGBQUAD, ReleaseDC,
        SelectObject,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{DI_NORMAL, DestroyIcon, DrawIconEx};

    fn render_icon_onto(icon: HICON, size: i32, bg: (u8, u8, u8)) -> Vec<u32> {
        unsafe {
            let screen_dc = GetDC(ptr::null_mut());
            assert!(!screen_dc.is_null());
            let mem_dc = CreateCompatibleDC(screen_dc);
            assert!(!mem_dc.is_null());
            let bi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: size,
                    biHeight: -size, // top-down
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    biSizeImage: 0,
                    biXPelsPerMeter: 0,
                    biYPelsPerMeter: 0,
                    biClrUsed: 0,
                    biClrImportant: 0,
                },
                bmiColors: [RGBQUAD::default()],
            };
            let mut bits: *mut c_void = ptr::null_mut();
            let hbm = CreateDIBSection(screen_dc, &bi, DIB_RGB_COLORS, &mut bits, ptr::null_mut(), 0);
            assert!(!hbm.is_null() && !bits.is_null());
            let old = SelectObject(mem_dc, hbm);
            let br = CreateSolidBrush(rgb(bg.0, bg.1, bg.2));
            let rc = RECT {
                left: 0,
                top: 0,
                right: size,
                bottom: size,
            };
            FillRect(mem_dc, &rc, br);
            DeleteObject(br);
            assert_ne!(DrawIconEx(mem_dc, 0, 0, icon, size, size, 0, ptr::null_mut(), DI_NORMAL), 0);
            GdiFlush();
            let px = std::slice::from_raw_parts(bits.cast::<u32>(), (size * size) as usize).to_vec();
            SelectObject(mem_dc, old);
            DeleteObject(hbm);
            DeleteDC(mem_dc);
            ReleaseDC(ptr::null_mut(), screen_dc);
            px
        }
    }

    #[test]
    fn mode_icons_have_transparent_background_and_colored_letters() {
        let size = 32;
        let bg = (32u8, 32u8, 32u8);
        let bg_px = ((bg.0 as u32) << 16) | ((bg.1 as u32) << 8) | (bg.2 as u32);
        for (vietnamese, expected_fg) in [
            (true, (232u8, 48u8, 48u8)),
            (false, (47u8, 128u8, 237u8)),
        ] {
            let icon = create_mode_icon(vietnamese);
            assert!(!icon.is_null());
            let px = render_icon_onto(icon, size, bg);
            unsafe { DestroyIcon(icon) };

            let rgb_of = |x: i32, y: i32| px[(y * size + x) as usize] & 0x00FF_FFFF;
            // All four borders must remain pure background (no surrounding box).
            for i in 0..size {
                assert_eq!(rgb_of(i, 0), bg_px, "top edge drawn at x={i}");
                assert_eq!(rgb_of(i, size - 1), bg_px, "bottom edge drawn at x={i}");
                assert_eq!(rgb_of(0, i), bg_px, "left edge drawn at y={i}");
                assert_eq!(rgb_of(size - 1, i), bg_px, "right edge drawn at y={i}");
            }
            // At least one interior pixel must be solidly filled with the mode color.
            let expected_px = ((expected_fg.0 as u32) << 16)
                | ((expected_fg.1 as u32) << 8)
                | (expected_fg.2 as u32);
            assert!(
                px.iter().any(|&p| (p & 0x00FF_FFFF) == expected_px),
                "missing solid letter pixels for vietnamese={vietnamese}"
            );
            // Majority of the 32x32 canvas must remain transparent background (not a filled badge).
            let untouched = px.iter().filter(|&&p| (p & 0x00FF_FFFF) == bg_px).count();
            assert!(
                untouched > (size * size / 2) as usize,
                "too few background pixels ({untouched}) for vietnamese={vietnamese}"
            );
        }
    }
}
