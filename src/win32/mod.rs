//! Safe Win32 helpers backed by `windows-sys`.

use std::ptr;

use windows_sys::Win32::Foundation::{COLORREF, HINSTANCE, HWND};
use windows_sys::Win32::Graphics::Gdi::{
    CLEARTYPE_QUALITY, CreateFontIndirectW, DEFAULT_CHARSET, FW_BOLD, FW_NORMAL, HFONT, LOGFONTW,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, GetSaveFileNameW, OFN_FILEMUSTEXIST, OFN_HIDEREADONLY, OFN_OVERWRITEPROMPT,
    OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetWindowTextLengthW, GetWindowTextW, MESSAGEBOX_STYLE, MessageBoxW, SetWindowTextW, WM_USER,
};

pub mod clipboard;
pub mod dialogs;
pub mod hooks;
pub mod tray;

// Custom application window messages
pub const WM_APP_TRAY: u32 = WM_USER + 1;
pub const WM_APP_SHOW_CONFIG: u32 = 0x0466;
pub const WM_APP_SHOW_TOOLKIT: u32 = 0x0467;
pub const WM_APP_CONVERT_CLIPBOARD: u32 = 0x0468;
pub const WM_APP_SET_CHARSET: u32 = 0x0469;
pub const WM_APP_SWITCH_NOTIFY: u32 = 0x046B;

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

pub fn msg_box(hwnd: HWND, text: &str, caption: &str, flags: MESSAGEBOX_STYLE) -> i32 {
    let wt = to_wide(text);
    let wc = to_wide(caption);
    unsafe { MessageBoxW(hwnd, wt.as_ptr(), wc.as_ptr(), flags) }
}

pub fn create_ui_font(height: i32, bold: bool) -> HFONT {
    let mut lf: LOGFONTW = unsafe { std::mem::zeroed() };
    lf.lfHeight = height;
    lf.lfWeight = if bold { FW_BOLD } else { FW_NORMAL } as i32;
    lf.lfCharSet = DEFAULT_CHARSET;
    lf.lfQuality = CLEARTYPE_QUALITY;
    let face = to_wide("Segoe UI");
    let copy_len = face.len().min(lf.lfFaceName.len());
    lf.lfFaceName[..copy_len].copy_from_slice(&face[..copy_len]);
    unsafe { CreateFontIndirectW(&lf) }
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
    let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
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
    let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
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

pub fn instance() -> HINSTANCE {
    unsafe { GetModuleHandleW(ptr::null()) }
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

    pub fn read_dword(hkey: HKEY, name: &str) -> Option<u32> {
        let wn = to_wide(name);
        let mut val = 0u32;
        let mut ty: REG_VALUE_TYPE = 0;
        let mut cb = 4u32;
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
        if st == 0 { Some(val) } else { None }
    }

    pub fn write_dword(hkey: HKEY, name: &str, val: u32) {
        let wn = to_wide(name);
        unsafe {
            RegSetValueExW(
                hkey,
                wn.as_ptr(),
                0,
                REG_DWORD,
                (&val as *const u32).cast::<u8>(),
                4,
            );
        }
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
