//! Dark-mode-aware modal message box matching Win32 `MessageBoxW` behavior and layout.
//!
//! Standard Win32 `MessageBoxW` ignores `SetPreferredAppMode` and `DWMWA_USE_IMMERSIVE_DARK_MODE`
//! on Windows 10 and 11 (including 24H2), leaving a light-mode body and footer even when the
//! rest of the app uses dark mode. When dark mode is active, `msg_box` routes supported flags
//! through this custom modal dialog styled with the shared palette in [`crate::win32::theme`].

use std::cell::Cell;
use std::ffi::c_void;
use std::ptr;
use std::sync::OnceLock;

use windows_sys::Win32::Foundation::{COLORREF, HMODULE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    COLOR_BTNFACE, COLOR_WINDOW, COLOR_WINDOWFRAME, COLOR_WINDOWTEXT,
    CreateSolidBrush, DT_CALCRECT, DT_EDITCONTROL, DT_EXPANDTABS, DT_LEFT, DT_NOPREFIX,
    DT_SINGLELINE, DT_WORDBREAK, DeleteObject, DrawTextW, FillRect, GetDC, GetMonitorInfoW,
    GetSysColor, GetSysColorBrush, HBRUSH, HFONT, MONITOR_DEFAULTTONEAREST,
    MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint, MonitorFromWindow, ReleaseDC,
    SelectObject, SetBkColor, SetTextColor,
};
use windows_sys::Win32::System::Diagnostics::Debug::MessageBeep;
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows_sys::Win32::System::SystemServices::{SS_EDITCONTROL, SS_LEFT, SS_NOPREFIX};
use windows_sys::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForSystem, GetDpiForWindow};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, GetKeyState, IsWindowEnabled, SetActiveWindow, SetFocus, VK_CONTROL,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BS_DEFPUSHBUTTON, BS_PUSHBUTTON, CREATESTRUCTW, CreateWindowExW, DI_NORMAL, DefWindowProcW,
    DestroyWindow, DispatchMessageW, DrawIconEx, EnableMenuItem, GWLP_USERDATA, GetClientRect,
    GetCursorPos, GetMessageW, GetSystemMenu, GetWindowLongPtrW, GetWindowRect, HICON, HMENU,
    IDABORT, IDC_ARROW, IDCANCEL, IDCONTINUE, IDI_ERROR, IDI_INFORMATION, IDI_QUESTION,
    IDI_WARNING, IDIGNORE, IDNO, IDOK, IDRETRY, IDTRYAGAIN, IDYES, IMAGE_ICON, IsDialogMessageW,
    IsWindow, LR_SHARED, LoadCursorW, LoadIconW, LoadImageW, MB_ABORTRETRYIGNORE,
    MB_CANCELTRYCONTINUE, MB_DEFMASK, MB_ICONERROR, MB_ICONINFORMATION, MB_ICONMASK,
    MB_ICONQUESTION, MB_ICONWARNING, MB_OK, MB_OKCANCEL, MB_RETRYCANCEL, MB_SERVICE_NOTIFICATION,
    MB_SETFOREGROUND, MB_TOPMOST, MB_TYPEMASK, MB_YESNO, MB_YESNOCANCEL, MESSAGEBOX_STYLE,
    MF_BYCOMMAND, MF_GRAYED, MSG, PostQuitMessage, RegisterClassExW, SC_CLOSE, SW_SHOW,
    SendMessageW, SetForegroundWindow, SetWindowLongPtrW, ShowWindow, TranslateMessage,
    UIS_SET, UISF_HIDEACCEL, UISF_HIDEFOCUS, WINDOW_EX_STYLE, WINDOW_STYLE, WM_CLOSE, WM_COMMAND,
    WM_CTLCOLORBTN, WM_CTLCOLORDLG, WM_CTLCOLORSTATIC, WM_ERASEBKGND, WM_KEYDOWN, WM_NCCREATE,
    WM_NCDESTROY, WM_PAINT, WM_SETFONT, WM_UPDATEUISTATE, WNDCLASSEXW, WS_CAPTION, WS_CHILD,
    WS_EX_DLGMODALFRAME, WS_EX_TOPMOST, WS_POPUP, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE,
};

use crate::win32::clipboard;
use crate::win32::theme::{self, ThemeMode};
use crate::win32::{create_ui_font, instance, to_wide};

const MSGBOX_CLASS_NAME: &str = "NeoUnikeyMsgBox";
const IDC_TEXT: usize = 100;
const UI_FONT_HEIGHT_96: i32 = 12;

// Logical (96-DPI) layout metrics matching Windows 11 MessageBox proportions.
const PAD_X_96: i32 = 24;
const PAD_Y_96: i32 = 24;
const ICON_SIZE_96: i32 = 32;
const ICON_GAP_96: i32 = 12;
const MAX_TEXT_W_96: i32 = 380;
const MIN_CLIENT_W_96: i32 = 260;
const FOOTER_H_96: i32 = 48;
const BTN_H_96: i32 = 26;
const BTN_MIN_W_96: i32 = 80;
const BTN_PAD_X_96: i32 = 24;
const BTN_GAP_96: i32 = 8;
const FOOTER_PAD_RIGHT_96: i32 = 12;

const DARK_DIVIDER: COLORREF = 0x0038_3838; // rgb(56, 56, 56)
const LIGHT_DIVIDER: COLORREF = 0x00DF_DFDF; // rgb(223, 223, 223)

const MB_HELP_FLAG: MESSAGEBOX_STYLE = 0x0000_4000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct MsgBoxSpec {
    buttons: &'static [i32],
    default_index: usize,
    cancel_result: Option<i32>,
}

const OK_BTNS: &[i32] = &[IDOK];
const OKCANCEL_BTNS: &[i32] = &[IDOK, IDCANCEL];
const ABORTRETRYIGNORE_BTNS: &[i32] = &[IDABORT, IDRETRY, IDIGNORE];
const YESNOCANCEL_BTNS: &[i32] = &[IDYES, IDNO, IDCANCEL];
const YESNO_BTNS: &[i32] = &[IDYES, IDNO];
const RETRYCANCEL_BTNS: &[i32] = &[IDRETRY, IDCANCEL];
const CANCELTRYCONTINUE_BTNS: &[i32] = &[IDCANCEL, IDTRYAGAIN, IDCONTINUE];

pub(crate) fn supports_flags(flags: MESSAGEBOX_STYLE) -> bool {
    let mb_type = flags & MB_TYPEMASK;
    mb_type <= MB_CANCELTRYCONTINUE
        && (flags & (MB_SERVICE_NOTIFICATION | MB_HELP_FLAG)) == 0
}

fn button_spec(flags: MESSAGEBOX_STYLE) -> Option<MsgBoxSpec> {
    let (buttons, cancel_result) = match flags & MB_TYPEMASK {
        MB_OK => (OK_BTNS, Some(IDOK)),
        MB_OKCANCEL => (OKCANCEL_BTNS, Some(IDCANCEL)),
        MB_ABORTRETRYIGNORE => (ABORTRETRYIGNORE_BTNS, None),
        MB_YESNOCANCEL => (YESNOCANCEL_BTNS, Some(IDCANCEL)),
        MB_YESNO => (YESNO_BTNS, None),
        MB_RETRYCANCEL => (RETRYCANCEL_BTNS, Some(IDCANCEL)),
        MB_CANCELTRYCONTINUE => (CANCELTRYCONTINUE_BTNS, Some(IDCANCEL)),
        _ => return None,
    };
    let raw_def = ((flags & MB_DEFMASK) >> 8) as usize;
    let default_index = raw_def.min(buttons.len() - 1);
    Some(MsgBoxSpec {
        buttons,
        default_index,
        cancel_result,
    })
}

fn icon_resource_for_flags(flags: MESSAGEBOX_STYLE) -> Option<*const u16> {
    match flags & MB_ICONMASK {
        MB_ICONERROR => Some(IDI_ERROR),
        MB_ICONQUESTION => Some(IDI_QUESTION),
        MB_ICONWARNING => Some(IDI_WARNING),
        MB_ICONINFORMATION => Some(IDI_INFORMATION),
        _ => None,
    }
}

fn fallback_button_label(id: i32) -> &'static str {
    match id {
        IDOK => "OK",
        IDCANCEL => "Cancel",
        IDABORT => "&Abort",
        IDRETRY => "&Retry",
        IDIGNORE => "&Ignore",
        IDYES => "&Yes",
        IDNO => "&No",
        IDTRYAGAIN => "&Try Again",
        IDCONTINUE => "&Continue",
        _ => "OK",
    }
}

fn mb_get_string(id: i32) -> Option<String> {
    type MbGetStringFn = unsafe extern "system" fn(u32) -> *const u16;
    static FN: OnceLock<Option<MbGetStringFn>> = OnceLock::new();
    let get_str = (*FN.get_or_init(|| unsafe {
        let dll: HMODULE = LoadLibraryExW(
            to_wide("user32.dll").as_ptr(),
            ptr::null_mut(),
            LOAD_LIBRARY_SEARCH_SYSTEM32,
        );
        if dll.is_null() {
            return None;
        }
        GetProcAddress(dll, c"MB_GetString".as_ptr().cast::<u8>())
            .map(|p| std::mem::transmute::<_, MbGetStringFn>(p))
    }))?;
    if id < IDOK {
        return None;
    }
    let ptr = unsafe { get_str((id - 1) as u32) };
    if ptr.is_null() {
        return None;
    }
    let mut len = 0usize;
    unsafe {
        while len < 64 && *ptr.add(len) != 0 {
            len += 1;
        }
        if len == 0 {
            None
        } else {
            Some(crate::win32::from_wide(std::slice::from_raw_parts(ptr, len)))
        }
    }
}

fn button_label(id: i32) -> String {
    mb_get_string(id).unwrap_or_else(|| fallback_button_label(id).to_string())
}

fn format_copy_text(caption: &str, text: &str, labels: &[String]) -> String {
    let sep = "---------------------------";
    let clean_labels: Vec<String> = labels.iter().map(|s| s.replace('&', "")).collect();
    let btn_row = clean_labels.join("   ");
    format!("{sep}\r\n{caption}\r\n{sep}\r\n{text}\r\n{sep}\r\n{btn_row}\r\n{sep}\r\n")
}

struct SyncBrush(usize);

impl SyncBrush {
    fn get(&self) -> HBRUSH {
        self.0 as HBRUSH
    }
}

fn dark_divider_brush() -> HBRUSH {
    static BR: OnceLock<SyncBrush> = OnceLock::new();
    BR.get_or_init(|| SyncBrush(unsafe { CreateSolidBrush(DARK_DIVIDER) } as usize))
        .get()
}

fn light_divider_brush() -> HBRUSH {
    static BR: OnceLock<SyncBrush> = OnceLock::new();
    BR.get_or_init(|| SyncBrush(unsafe { CreateSolidBrush(LIGHT_DIVIDER) } as usize))
        .get()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RectPx {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct MsgBoxLayout {
    client_w: i32,
    client_h: i32,
    body_h: i32,
    divider_y: i32,
    divider_h: i32,
    icon_rc: Option<RectPx>,
    text_rc: RectPx,
    button_rcs: Vec<RectPx>,
}

struct LayoutInput {
    dpi: u32,
    has_icon: bool,
    text_w: i32,
    text_h: i32,
    button_count: usize,
    max_btn_label_w: i32,
}

fn compute_layout(input: &LayoutInput) -> MsgBoxLayout {
    let s = |px: i32| theme::scale(px, input.dpi);
    let pad_x = s(PAD_X_96);
    let pad_y = s(PAD_Y_96);
    let icon_sz = if input.has_icon { s(ICON_SIZE_96) } else { 0 };
    let icon_gap = if input.has_icon { s(ICON_GAP_96) } else { 0 };
    let text_x = pad_x + icon_sz + icon_gap;
    let footer_h = s(FOOTER_H_96);
    let divider_h = 1;
    let btn_h = s(BTN_H_96);
    let btn_gap = s(BTN_GAP_96);
    let footer_pad_r = s(FOOTER_PAD_RIGHT_96);
    let btn_w = s(BTN_MIN_W_96).max(input.max_btn_label_w + s(BTN_PAD_X_96));

    let content_w = text_x + input.text_w.max(1) + pad_x;
    let buttons_total_w = if input.button_count > 0 {
        input.button_count as i32 * btn_w + (input.button_count as i32 - 1) * btn_gap
    } else {
        0
    };
    let min_buttons_w = buttons_total_w + footer_pad_r * 2;
    let client_w = s(MIN_CLIENT_W_96).max(content_w).max(min_buttons_w);

    let inner_body_h = input.text_h.max(icon_sz).max(1);
    let body_h = pad_y * 2 + inner_body_h;
    let divider_y = body_h;
    let client_h = body_h + divider_h + footer_h;

    let icon_rc = if input.has_icon {
        let icon_y = if input.text_h <= icon_sz {
            (body_h - icon_sz) / 2
        } else {
            pad_y
        };
        Some(RectPx {
            x: pad_x,
            y: icon_y,
            w: icon_sz,
            h: icon_sz,
        })
    } else {
        None
    };

    let text_y = if input.text_h < icon_sz {
        (body_h - input.text_h) / 2
    } else {
        pad_y
    };
    let text_rc = RectPx {
        x: text_x,
        y: text_y,
        w: (client_w - text_x - pad_x).max(1),
        h: input.text_h.max(1),
    };

    let btn_y = divider_y + divider_h + (footer_h - btn_h) / 2;
    let mut btn_x = client_w - footer_pad_r - buttons_total_w;
    let mut button_rcs = Vec::with_capacity(input.button_count);
    for _ in 0..input.button_count {
        button_rcs.push(RectPx {
            x: btn_x,
            y: btn_y,
            w: btn_w,
            h: btn_h,
        });
        btn_x += btn_w + btn_gap;
    }

    MsgBoxLayout {
        client_w,
        client_h,
        body_h,
        divider_y,
        divider_h,
        icon_rc,
        text_rc,
        button_rcs,
    }
}

fn target_monitor_work_area(owner: HWND) -> RECT {
    let hmon = unsafe {
        if !owner.is_null() && IsWindow(owner) != 0 {
            MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST)
        } else {
            let mut pt = POINT::default();
            if GetCursorPos(&mut pt) != 0 {
                MonitorFromPoint(pt, MONITOR_DEFAULTTOPRIMARY)
            } else {
                MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY)
            }
        }
    };
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        rcMonitor: RECT::default(),
        rcWork: RECT::default(),
        dwFlags: 0,
    };
    if !hmon.is_null() && unsafe { GetMonitorInfoW(hmon, &mut mi) } != 0 {
        mi.rcWork
    } else {
        RECT {
            left: 0,
            top: 0,
            right: 1280,
            bottom: 720,
        }
    }
}

fn center_in_work_area(owner: HWND, work: RECT, w: i32, h: i32) -> (i32, i32) {
    let (anchor_cx, anchor_cy) = if !owner.is_null() && unsafe { IsWindow(owner) != 0 } {
        let mut orc = RECT::default();
        if unsafe { GetWindowRect(owner, &mut orc) } != 0
            && orc.right > orc.left
            && orc.bottom > orc.top
        {
            ((orc.left + orc.right) / 2, (orc.top + orc.bottom) / 2)
        } else {
            ((work.left + work.right) / 2, (work.top + work.bottom) / 2)
        }
    } else {
        ((work.left + work.right) / 2, (work.top + work.bottom) / 2)
    };
    let x = (anchor_cx - w / 2).clamp(work.left, (work.right - w).max(work.left));
    let y = (anchor_cy - h / 2).clamp(work.top, (work.bottom - h).max(work.top));
    (x, y)
}

fn load_system_icon(res: *const u16, size: i32) -> HICON {
    unsafe {
        let h = LoadImageW(ptr::null_mut(), res, IMAGE_ICON, size, size, LR_SHARED);
        if !h.is_null() {
            h as HICON
        } else {
            LoadIconW(ptr::null_mut(), res)
        }
    }
}

struct MsgBoxState {
    spec: MsgBoxSpec,
    caption: String,
    text: String,
    labels: Vec<String>,
    hicon: HICON,
    layout: MsgBoxLayout,
    result: Cell<i32>,
    done: Cell<bool>,
}

fn paint_palette(mode: ThemeMode) -> (HBRUSH, COLORREF, HBRUSH, HBRUSH) {
    unsafe {
        match mode {
            ThemeMode::Dark => (
                theme::ctrl_brush(),
                theme::DARK_TEXT,
                dark_divider_brush(),
                theme::bg_brush(),
            ),
            ThemeMode::Light => (
                GetSysColorBrush(COLOR_WINDOW),
                GetSysColor(COLOR_WINDOWTEXT),
                light_divider_brush(),
                GetSysColorBrush(COLOR_BTNFACE),
            ),
            ThemeMode::HighContrast => (
                GetSysColorBrush(COLOR_WINDOW),
                GetSysColor(COLOR_WINDOWTEXT),
                GetSysColorBrush(COLOR_WINDOWFRAME),
                GetSysColorBrush(COLOR_BTNFACE),
            ),
        }
    }
}

fn paint_colors(mode: ThemeMode) -> (COLORREF, COLORREF, COLORREF) {
    unsafe {
        match mode {
            ThemeMode::Dark => (theme::DARK_CTRL_BG, theme::DARK_TEXT, theme::DARK_BG),
            ThemeMode::Light | ThemeMode::HighContrast => (
                GetSysColor(COLOR_WINDOW),
                GetSysColor(COLOR_WINDOWTEXT),
                GetSysColor(COLOR_BTNFACE),
            ),
        }
    }
}

fn with_state<R>(hwnd: HWND, f: impl FnOnce(&MsgBoxState) -> R) -> Option<R> {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const MsgBoxState;
    if ptr.is_null() {
        None
    } else {
        // SAFETY: `hwnd` stores `&state` from `show_message_box` for the dialog's lifetime,
        // cleared in `WM_NCDESTROY` and before `show_message_box` returns or unwinds.
        // Only shared `&MsgBoxState` references (with `Cell` for `result`/`done`) are created
        // on the single owner thread, so re-entrant window messages cannot alias `&mut`.
        Some(f(unsafe { &*ptr }))
    }
}

unsafe extern "system" fn msgbox_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    if msg == WM_NCCREATE {
        let cs = lp as *const CREATESTRUCTW;
        if !cs.is_null() {
            unsafe {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, (*cs).lpCreateParams as isize);
            }
        }
        return unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
    }
    if msg == WM_NCDESTROY {
        theme::forget_dialog_window(hwnd);
        unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) };
        return unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
    }
    if theme::is_theme_change_msg(msg, wp, lp) {
        if theme::refresh_system_theme_for_msg(msg, wp, lp) {
            theme::apply_dialog_theme(hwnd);
        }
    }

    match msg {
        WM_ERASEBKGND => {
            if let Some((body_h, divider_y, divider_h)) = with_state(hwnd, |st| {
                (st.layout.body_h, st.layout.divider_y, st.layout.divider_h)
            }) {
                let hdc = wp as windows_sys::Win32::Graphics::Gdi::HDC;
                if !hdc.is_null() {
                    let mut rc = RECT::default();
                    unsafe { GetClientRect(hwnd, &mut rc) };
                    let (body_br, _, div_br, footer_br) = paint_palette(theme::current_mode());
                    let body_rc = RECT {
                        left: 0,
                        top: 0,
                        right: rc.right,
                        bottom: body_h,
                    };
                    let div_rc = RECT {
                        left: 0,
                        top: divider_y,
                        right: rc.right,
                        bottom: divider_y + divider_h,
                    };
                    let footer_rc = RECT {
                        left: 0,
                        top: divider_y + divider_h,
                        right: rc.right,
                        bottom: rc.bottom,
                    };
                    unsafe {
                        FillRect(hdc, &body_rc, body_br);
                        FillRect(hdc, &div_rc, div_br);
                        FillRect(hdc, &footer_rc, footer_br);
                    }
                    return 1;
                }
            }
            0
        }
        WM_PAINT => {
            let mut ps = windows_sys::Win32::Graphics::Gdi::PAINTSTRUCT::default();
            let hdc = unsafe { windows_sys::Win32::Graphics::Gdi::BeginPaint(hwnd, &mut ps) };
            if !hdc.is_null() {
                if let Some((Some(icon_rc), hicon)) =
                    with_state(hwnd, |st| (st.layout.icon_rc, st.hicon))
                {
                    if !hicon.is_null() {
                        unsafe {
                            DrawIconEx(
                                hdc,
                                icon_rc.x,
                                icon_rc.y,
                                hicon,
                                icon_rc.w,
                                icon_rc.h,
                                0,
                                ptr::null_mut(),
                                DI_NORMAL,
                            );
                        }
                    }
                }
                unsafe { windows_sys::Win32::Graphics::Gdi::EndPaint(hwnd, &ps) };
            }
            0
        }
        WM_CTLCOLORDLG => {
            let (body_br, _, _, _) = paint_palette(theme::current_mode());
            body_br as LRESULT
        }
        WM_CTLCOLORSTATIC => {
            let hdc = wp as windows_sys::Win32::Graphics::Gdi::HDC;
            let mode = theme::current_mode();
            let (body_br, _, _, _) = paint_palette(mode);
            let (body_bg, text_fg, _) = paint_colors(mode);
            unsafe {
                SetTextColor(hdc, text_fg);
                SetBkColor(hdc, body_bg);
            }
            body_br as LRESULT
        }
        WM_CTLCOLORBTN => {
            let hdc = wp as windows_sys::Win32::Graphics::Gdi::HDC;
            let mode = theme::current_mode();
            let (_, _, _, footer_br) = paint_palette(mode);
            let (_, text_fg, footer_bg) = paint_colors(mode);
            unsafe {
                SetTextColor(hdc, text_fg);
                SetBkColor(hdc, footer_bg);
            }
            footer_br as LRESULT
        }
        WM_COMMAND => {
            let id = (wp & 0xFFFF) as i32;
            let notify = (wp >> 16) as u32;
            if notify != 0 {
                return 0;
            }
            with_state(hwnd, |st| {
                if st.spec.buttons.contains(&id) {
                    st.result.set(id);
                    st.done.set(true);
                } else if id == IDCANCEL
                    && let Some(cancel_res) = st.spec.cancel_result
                {
                    st.result.set(cancel_res);
                    st.done.set(true);
                }
            });
            0
        }
        WM_CLOSE => {
            with_state(hwnd, |st| {
                if let Some(cancel_res) = st.spec.cancel_result {
                    st.result.set(cancel_res);
                    st.done.set(true);
                }
            });
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

fn ensure_class_registered() {
    static REGISTERED: OnceLock<()> = OnceLock::new();
    REGISTERED.get_or_init(|| {
        let wname = to_wide(MSGBOX_CLASS_NAME);
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(msgbox_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: instance(),
            hIcon: ptr::null_mut(),
            hCursor: unsafe { LoadCursorW(ptr::null_mut(), IDC_ARROW) },
            hbrBackground: ptr::null_mut(),
            lpszMenuName: ptr::null(),
            lpszClassName: wname.as_ptr(),
            hIconSm: ptr::null_mut(),
        };
        unsafe { RegisterClassExW(&wc) };
    });
}

fn measure_text_and_buttons(
    font: HFONT,
    dpi: u32,
    text: &str,
    labels: &[String],
    max_text_w: i32,
) -> (i32, i32, i32) {
    let mut text_w = theme::scale(80, dpi);
    let mut text_h = theme::scale(18, dpi);
    let mut max_btn_w = 0;

    unsafe {
        let dc = GetDC(ptr::null_mut());
        if !dc.is_null() {
            let old_font = if !font.is_null() {
                SelectObject(dc, font)
            } else {
                ptr::null_mut()
            };
            if !text.is_empty() {
                let wtext = to_wide(text);
                let mut rc = RECT {
                    left: 0,
                    top: 0,
                    right: max_text_w.max(1),
                    bottom: 0,
                };
                DrawTextW(
                    dc,
                    wtext.as_ptr(),
                    -1,
                    &mut rc,
                    DT_CALCRECT | DT_LEFT | DT_WORDBREAK | DT_NOPREFIX | DT_EDITCONTROL | DT_EXPANDTABS,
                );
                // Small slack prevents Static control line-wrap rounding from clipping the last word/line.
                text_w = (rc.right - rc.left + 2).min(max_text_w + 2);
                text_h = (rc.bottom - rc.top + 2).max(1);
            }
            for label in labels {
                let wlabel = to_wide(label);
                let mut rc = RECT::default();
                DrawTextW(
                    dc,
                    wlabel.as_ptr(),
                    -1,
                    &mut rc,
                    DT_CALCRECT | DT_SINGLELINE,
                );
                max_btn_w = max_btn_w.max(rc.right - rc.left);
            }
            if !old_font.is_null() {
                SelectObject(dc, old_font);
            }
            ReleaseDC(ptr::null_mut(), dc);
        }
    }
    (text_w, text_h, max_btn_w)
}

fn copy_state_to_clipboard(hwnd: HWND, st: &MsgBoxState) {
    let formatted = format_copy_text(&st.caption, &st.text, &st.labels);
    let utf16: Vec<u16> = formatted.encode_utf16().collect();
    clipboard::set_clipboard_unicode(hwnd, &utf16);
}

fn make_wparam(lo: u16, hi: u16) -> WPARAM {
    (lo as WPARAM) | ((hi as WPARAM) << 16)
}

/// Shows a themed modal message box matching Win32 `MessageBoxW` semantics.
pub fn show_message_box(
    owner: HWND,
    text: &str,
    caption: &str,
    flags: MESSAGEBOX_STYLE,
) -> i32 {
    let Some(spec) = button_spec(flags) else {
        let wt = to_wide(text);
        let wc = to_wide(caption);
        return unsafe { windows_sys::Win32::UI::WindowsAndMessaging::MessageBoxW(owner, wt.as_ptr(), wc.as_ptr(), flags) };
    };

    ensure_class_registered();

    let dpi = if !owner.is_null() && unsafe { IsWindow(owner) != 0 } {
        let d = unsafe { GetDpiForWindow(owner) };
        if d == 0 { unsafe { GetDpiForSystem() } } else { d }
    } else {
        let d = unsafe { GetDpiForSystem() };
        if d == 0 { 96 } else { d }
    };
    let font = create_ui_font(-theme::scale(UI_FONT_HEIGHT_96, dpi), false);
    let labels: Vec<String> = spec.buttons.iter().map(|&id| button_label(id)).collect();
    let icon_res = icon_resource_for_flags(flags);
    let hicon = icon_res
        .map(|res| load_system_icon(res, theme::scale(ICON_SIZE_96, dpi)))
        .unwrap_or(ptr::null_mut());

    let work = target_monitor_work_area(owner);
    let work_w = (work.right - work.left).max(320);
    let chrome_reserve = theme::scale(PAD_X_96 * 2 + if icon_res.is_some() { ICON_SIZE_96 + ICON_GAP_96 } else { 0 }, dpi);
    let max_text_w = theme::scale(MAX_TEXT_W_96, dpi).min((work_w * 2 / 3 - chrome_reserve).max(theme::scale(180, dpi)));

    let (text_w, text_h, max_btn_label_w) =
        measure_text_and_buttons(font, dpi, text, &labels, max_text_w);
    let layout = compute_layout(&LayoutInput {
        dpi,
        has_icon: icon_res.is_some(),
        text_w,
        text_h,
        button_count: spec.buttons.len(),
        max_btn_label_w,
    });

    let style: WINDOW_STYLE = WS_POPUP | WS_CAPTION | WS_SYSMENU;
    let mut ex_style: WINDOW_EX_STYLE = WS_EX_DLGMODALFRAME;
    if (flags & MB_TOPMOST) != 0 {
        ex_style |= WS_EX_TOPMOST;
    }

    let mut frame_rc = RECT {
        left: 0,
        top: 0,
        right: layout.client_w,
        bottom: layout.client_h,
    };
    let (win_w, win_h) = if unsafe { AdjustWindowRectExForDpi(&mut frame_rc, style, 0, ex_style, dpi) } != 0 {
        (frame_rc.right - frame_rc.left, frame_rc.bottom - frame_rc.top)
    } else {
        (layout.client_w, layout.client_h)
    };
    let (win_x, win_y) = center_in_work_area(owner, work, win_w, win_h);

    let state = MsgBoxState {
        spec,
        caption: caption.to_string(),
        text: text.to_string(),
        labels,
        hicon,
        layout: layout.clone(),
        result: Cell::new(spec.cancel_result.unwrap_or(spec.buttons[spec.default_index])),
        done: Cell::new(false),
    };

    let owner_valid = !owner.is_null() && unsafe { IsWindow(owner) != 0 };
    let owner_was_enabled = owner_valid && unsafe { IsWindowEnabled(owner) != 0 };
    if owner_was_enabled {
        unsafe { EnableWindow(owner, 0) };
    }

    // Declared after `state` so drop clears `GWLP_USERDATA` and destroys `hwnd` before `state` drops.
    struct ModalWindowGuard {
        hwnd: HWND,
        owner: HWND,
        owner_was_enabled: bool,
        font: HFONT,
    }
    impl Drop for ModalWindowGuard {
        fn drop(&mut self) {
            // Re-enable owner before destroying the modal dialog so Windows keeps activation in-app.
            if self.owner_was_enabled && unsafe { IsWindow(self.owner) != 0 } {
                unsafe {
                    EnableWindow(self.owner, 1);
                    SetActiveWindow(self.owner);
                }
            }
            if !self.hwnd.is_null() && unsafe { IsWindow(self.hwnd) != 0 } {
                unsafe {
                    SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
                    DestroyWindow(self.hwnd);
                }
            }
            if !self.font.is_null() {
                unsafe { DeleteObject(self.font) };
            }
        }
    }
    let mut guard = ModalWindowGuard {
        hwnd: ptr::null_mut(),
        owner,
        owner_was_enabled,
        font,
    };

    let cls = to_wide(MSGBOX_CLASS_NAME);
    let wcap = to_wide(caption);
    let hwnd = unsafe {
        CreateWindowExW(
            ex_style,
            cls.as_ptr(),
            wcap.as_ptr(),
            style,
            win_x,
            win_y,
            win_w,
            win_h,
            if owner_valid { owner } else { ptr::null_mut() },
            ptr::null_mut(),
            instance(),
            (&state as *const MsgBoxState).cast_mut().cast::<c_void>(),
        )
    };
    if hwnd.is_null() {
        drop(guard);
        let wt = to_wide(text);
        let wc = to_wide(caption);
        return unsafe { windows_sys::Win32::UI::WindowsAndMessaging::MessageBoxW(owner, wt.as_ptr(), wc.as_ptr(), flags) };
    }
    guard.hwnd = hwnd;

    let static_cls = to_wide("STATIC");
    let wtext = to_wide(text);
    let text_hwnd = unsafe {
        CreateWindowExW(
            0,
            static_cls.as_ptr(),
            wtext.as_ptr(),
            WS_CHILD | WS_VISIBLE | SS_LEFT | SS_NOPREFIX | SS_EDITCONTROL,
            layout.text_rc.x,
            layout.text_rc.y,
            layout.text_rc.w,
            layout.text_rc.h,
            hwnd,
            IDC_TEXT as HMENU,
            instance(),
            ptr::null(),
        )
    };
    if !text_hwnd.is_null() && !font.is_null() {
        unsafe { SendMessageW(text_hwnd, WM_SETFONT, font as WPARAM, 0) };
    }

    let btn_cls = to_wide("BUTTON");
    let mut default_btn: HWND = ptr::null_mut();
    for (i, (&btn_id, &btn_rc)) in state.spec.buttons.iter().zip(layout.button_rcs.iter()).enumerate() {
        let is_default = i == state.spec.default_index;
        let btn_style = WS_CHILD
            | WS_VISIBLE
            | WS_TABSTOP
            | if is_default {
                BS_DEFPUSHBUTTON as u32
            } else {
                BS_PUSHBUTTON as u32
            };
        let wlabel = to_wide(&state.labels[i]);
        let btn_hwnd = unsafe {
            CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                wlabel.as_ptr(),
                btn_style,
                btn_rc.x,
                btn_rc.y,
                btn_rc.w,
                btn_rc.h,
                hwnd,
                btn_id as usize as HMENU,
                instance(),
                ptr::null(),
            )
        };
        if !btn_hwnd.is_null() {
            if !font.is_null() {
                unsafe { SendMessageW(btn_hwnd, WM_SETFONT, font as WPARAM, 0) };
            }
            if is_default {
                default_btn = btn_hwnd;
            }
        }
    }

    if state.spec.cancel_result.is_none() {
        let sys_menu = unsafe { GetSystemMenu(hwnd, 0) };
        if !sys_menu.is_null() {
            unsafe { EnableMenuItem(sys_menu, SC_CLOSE, MF_BYCOMMAND | MF_GRAYED) };
        }
    }

    unsafe {
        SendMessageW(
            hwnd,
            WM_UPDATEUISTATE,
            make_wparam(UIS_SET as u16, (UISF_HIDEFOCUS | UISF_HIDEACCEL) as u16),
            0,
        );
    }

    theme::apply_dialog_theme(hwnd);

    let icon_flags = flags & MB_ICONMASK;
    if icon_flags != 0 {
        unsafe { MessageBeep(icon_flags) };
    }

    unsafe {
        ShowWindow(hwnd, SW_SHOW);
        if !owner_valid || (flags & MB_SETFOREGROUND) != 0 {
            SetForegroundWindow(hwnd);
        }
        if !default_btn.is_null() {
            SetFocus(default_btn);
        }
    }

    let mut received_quit: Option<i32> = None;
    let mut msg = MSG::default();
    while !state.done.get() {
        let got = unsafe { GetMessageW(&mut msg, ptr::null_mut(), 0, 0) };
        if got <= 0 {
            if got == 0 {
                received_quit = Some(msg.wParam as i32);
            }
            break;
        }
        if msg.message == WM_KEYDOWN
            && msg.wParam == 'C' as usize
            && unsafe { GetKeyState(VK_CONTROL as i32) < 0 }
        {
            copy_state_to_clipboard(hwnd, &state);
            continue;
        }
        if unsafe { IsDialogMessageW(hwnd, &mut msg) == 0 } {
            unsafe {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }

    drop(guard);
    if let Some(code) = received_quit {
        unsafe { PostQuitMessage(code) };
    }
    state.result.get()
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_DEFBUTTON2, MB_DEFBUTTON4};

    #[test]
    fn button_specs_match_win32_semantics() {
        let ok = button_spec(MB_OK | MB_ICONWARNING).unwrap();
        assert_eq!(ok.buttons, &[IDOK]);
        assert_eq!(ok.default_index, 0);
        assert_eq!(ok.cancel_result, Some(IDOK));

        let yes_no = button_spec(MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2).unwrap();
        assert_eq!(yes_no.buttons, &[IDYES, IDNO]);
        assert_eq!(yes_no.default_index, 1);
        assert_eq!(yes_no.cancel_result, None);

        let yes_no_cancel = button_spec(MB_YESNOCANCEL | MB_DEFBUTTON4).unwrap();
        assert_eq!(yes_no_cancel.buttons, &[IDYES, IDNO, IDCANCEL]);
        assert_eq!(yes_no_cancel.default_index, 2);
        assert_eq!(yes_no_cancel.cancel_result, Some(IDCANCEL));

        let ari = button_spec(MB_ABORTRETRYIGNORE).unwrap();
        assert_eq!(ari.buttons, &[IDABORT, IDRETRY, IDIGNORE]);
        assert_eq!(ari.cancel_result, None);

        assert!(button_spec(7).is_none());
        assert!(supports_flags(MB_OK | MB_ICONWARNING));
        assert!(supports_flags(MB_YESNO | MB_ICONQUESTION));
        assert!(!supports_flags(MB_OK | MB_SERVICE_NOTIFICATION));
        assert!(!supports_flags(MB_OK | MB_HELP_FLAG));
        assert!(!supports_flags(7));
    }

    #[test]
    fn icon_mapping_handles_all_standard_icons() {
        assert_eq!(icon_resource_for_flags(MB_ICONERROR), Some(IDI_ERROR));
        assert_eq!(icon_resource_for_flags(MB_ICONQUESTION), Some(IDI_QUESTION));
        assert_eq!(icon_resource_for_flags(MB_ICONWARNING), Some(IDI_WARNING));
        assert_eq!(
            icon_resource_for_flags(MB_ICONINFORMATION),
            Some(IDI_INFORMATION)
        );
        assert_eq!(icon_resource_for_flags(MB_OK), None);
    }

    #[test]
    fn layout_aligns_icon_text_divider_and_footer_buttons() {
        let short = compute_layout(&LayoutInput {
            dpi: 96,
            has_icon: true,
            text_w: 120,
            text_h: 16,
            button_count: 1,
            max_btn_label_w: 20,
        });
        assert_eq!(short.client_w, MIN_CLIENT_W_96);
        assert_eq!(short.divider_y, short.body_h);
        assert_eq!(short.client_h, short.body_h + 1 + FOOTER_H_96);
        let icon = short.icon_rc.unwrap();
        assert_eq!(icon.y, (short.body_h - icon.h) / 2);
        assert_eq!(short.text_rc.y, (short.body_h - short.text_rc.h) / 2);
        assert_eq!(short.button_rcs.len(), 1);
        assert_eq!(
            short.button_rcs[0].x + short.button_rcs[0].w,
            short.client_w - FOOTER_PAD_RIGHT_96
        );

        let tall = compute_layout(&LayoutInput {
            dpi: 96,
            has_icon: true,
            text_w: 320,
            text_h: 80,
            button_count: 3,
            max_btn_label_w: 90,
        });
        assert_eq!(tall.icon_rc.unwrap().y, PAD_Y_96);
        assert_eq!(tall.text_rc.y, PAD_Y_96);
        assert_eq!(tall.button_rcs.len(), 3);
        assert!(tall.button_rcs[0].w >= 90 + BTN_PAD_X_96);
        assert_eq!(
            tall.button_rcs[1].x,
            tall.button_rcs[0].x + tall.button_rcs[0].w + BTN_GAP_96
        );
        assert_eq!(
            tall.button_rcs[2].x + tall.button_rcs[2].w,
            tall.client_w - FOOTER_PAD_RIGHT_96
        );
    }

    #[test]
    fn mb_get_string_and_copy_format_work() {
        let ok = button_label(IDOK);
        assert!(!ok.is_empty());
        let formatted = format_copy_text("Warning", "Hello", &["&Yes".into(), "&No".into()]);
        assert!(formatted.contains("Warning"));
        assert!(formatted.contains("Hello"));
        assert!(formatted.contains("Yes   No"));
        assert!(!formatted.contains('&'));
    }

    #[test]
    fn dark_divider_sits_between_footer_and_body_luminance() {
        let lum = |c: COLORREF| -> u32 {
            let r = c & 0xFF;
            let g = (c >> 8) & 0xFF;
            let b = (c >> 16) & 0xFF;
            (2126 * r + 7152 * g + 722 * b) / 10_000
        };
        assert!(lum(DARK_DIVIDER) > lum(theme::DARK_CTRL_BG));
        assert!(lum(theme::DARK_CTRL_BG) > lum(theme::DARK_BG));
    }
}
