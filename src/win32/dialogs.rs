//! Programmatic Win32 GUI dialogs for NeoUnikey (faithful to UniKeyNT 4.6 RC2).
//!
//! Includes:
//! - Main Control Panel (`CKeyDlg` / `CExpandDialog`)
//! - Toolkit Converter (`CToolkitDlg`)
//! - Macro Editor (`CMacroDlg`)
//! - Autocomplete Fix Process List Editor (`NeoUnikeyQuirkDlg`)
//! - User-defined KeyMap Editor (`CKeyMapDlg`)
//! - About Dialog (`CAboutDlg`)

use std::collections::HashMap;
use std::path::Path;
use std::ptr;
use std::sync::{Mutex, OnceLock};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, COLOR_BTNFACE, DeleteObject, EndPaint, HBRUSH, HFONT, InvalidateRect, PAINTSTRUCT,
    RDW_ALLCHILDREN, RDW_ERASE, RDW_INVALIDATE, RDW_UPDATENOW, RedrawWindow,
};
use windows_sys::Win32::System::SystemServices::SS_LEFT;
use windows_sys::Win32::UI::Controls::{
    BCM_SETIMAGELIST, BST_CHECKED, BST_UNCHECKED, BUTTON_IMAGELIST, BUTTON_IMAGELIST_ALIGN_CENTER,
    BUTTON_IMAGELIST_ALIGN_LEFT, HIMAGELIST, ILC_COLOR32, ILC_MASK, ImageList_Create,
    ImageList_Destroy, ImageList_ReplaceIcon,
};
use windows_sys::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, GetDpiForSystem, GetDpiForWindow, GetSystemMetricsForDpi,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, VK_BACK, VK_DELETE, VK_ESCAPE, VK_PACKET, VK_RETURN, VK_TAB,
};
use windows_sys::Win32::UI::Shell::{
    DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass, ShellExecuteW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BM_GETCHECK, BM_SETCHECK, BS_AUTOCHECKBOX, BS_DEFPUSHBUTTON, BS_GROUPBOX, BS_PUSHBUTTON,
    CB_ADDSTRING, CB_GETCURSEL, CB_RESETCONTENT, CB_SETCURSEL,
    CBN_SELCHANGE, CBS_DROPDOWNLIST, CreateWindowExW, DC_HASDEFID, DI_NORMAL,
    DLGC_WANTALLKEYS, DLGC_WANTMESSAGE, DM_GETDEFID, DefWindowProcW, DestroyIcon, DestroyWindow,
    DrawIconEx, ES_AUTOHSCROLL, ES_CENTER,
    GWL_EXSTYLE, GWL_STYLE, GetDlgItem, GetParent, GetWindowLongPtrW, HICON, HMENU, ICON_BIG,
    ICON_SMALL, IDC_ARROW, IDCANCEL, IsDialogMessageW, IsWindow, LB_ADDSTRING, LB_GETCURSEL,
    LB_RESETCONTENT, LB_SETCURSEL, LBN_SELCHANGE, LBS_NOINTEGRALHEIGHT, LBS_NOTIFY,
    LBS_USETABSTOPS, LoadCursorW,
    IDYES, MB_ICONERROR, MB_ICONINFORMATION, MB_ICONQUESTION, MB_ICONWARNING, MB_YESNO, MSG,
    PostMessageW, RegisterClassExW, SM_CXSCREEN, SM_CYSCREEN, SW_HIDE, SW_SHOW, SW_SHOWNORMAL,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER, SendMessageW,
    SetWindowPos, ShowWindow, WINDOW_EX_STYLE, WINDOW_STYLE, WM_CHAR,
    WM_CLOSE, WM_COMMAND, WM_CUT, WM_DEADCHAR, WM_DESTROY, WM_DPICHANGED, WM_GETDLGCODE,
    WM_KEYDOWN, WM_NCDESTROY, WM_PAINT, WM_PASTE, WM_SETFONT, WM_SETICON, WM_SYSCHAR,
    WM_SYSDEADCHAR, WM_SYSKEYDOWN, WNDCLASSEXW, WNDPROC, WS_CAPTION, WS_CHILD, WS_EX_CLIENTEDGE,
    WS_EX_DLGMODALFRAME, WS_MINIMIZEBOX, WS_OVERLAPPED, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE,
    WS_VSCROLL,
};

use crate::charsets::{
    ConvertOptions, INPUT_CHARSETS, OUTPUT_CHARSETS, TYPING_CHARSETS, convert_file,
    swap_charset_indices,
};
use crate::config::{
    SwitchHotkey, UserPref, default_keymap_path, default_macro_path, default_quirk_processes,
    normalize_quirk_process, normalize_quirk_processes, save_config,
};
use crate::input_method::{
    INPUT_METHODS, InputMethodId, KeyMapEntry, builtin_keymap_entries, load_keymap_file,
    save_keymap_file,
};
use crate::macro_table::MacroTable;
use crate::rtf::convert_rtf_file;
use crate::tables::KEY_COMMANDS;
use crate::win32::admin::{self, AdminOpResult};
use crate::win32::clipboard::convert_clipboard;
use crate::win32::hooks;
use crate::win32::theme::{self, ThemeMode};
use crate::win32::{
    create_ui_font, get_window_text, icons, instance, load_app_icon_at_size, load_app_icon_for_dpi,
    load_app_icon_shared, main_window_title, msg_box, open_file_dialog, prewarm_glyph_icons,
    render_glyph_icon, save_file_dialog, set_window_text, to_wide,
};

// Control IDs matching UniKeyNT resources
const IDC_CODETABLE: usize = 1002;
const IDC_INPUTMETHOD: usize = 1042;
const IDC_KEYMAP_BTN: usize = 1105;
const IDC_SW_CTRL: usize = 1004;
const IDC_SW_SHIFT: usize = 1005;
const IDC_SW_ALT: usize = 1006;
const IDC_SW_WIN: usize = 1007;
const IDC_SW_KEY: usize = 1009;
const IDC_CLOSE: usize = 1;
const IDC_CANCEL: usize = IDCANCEL as usize;
const IDC_EXIT: usize = 1014;
const IDC_EXPAND: usize = 1023;
const IDC_FREE_MARKING: usize = 1010;
const IDC_MODERN_STYLE: usize = 1020;
const IDC_UNI_CLIP: usize = 1070;
const IDC_SPELL_CHECK: usize = 1117;
const IDC_AUTO_RESTORE: usize = 1115;
const IDC_NOTIFICATION: usize = 1118;
const IDC_NOTIF_CONVERT: usize = 1122;
const IDC_SOUND_SWITCH: usize = 1119;
const IDC_SOUND_CONVERT: usize = 1123;
const IDC_SOUND_STARTUP: usize = 1124;
const IDC_MACRO_EN: usize = 1046;
const IDC_ALWAYS_MACRO: usize = 1113;
const IDC_MACRO_BTN: usize = 1055;
const IDC_QUIRK_BTN: usize = 1121;
const IDC_SHOW_DLG: usize = 1001;
const IDC_AUTO_START: usize = 1040;
const IDC_RUN_AS_ADMIN: usize = 1120;
const IDC_PER_APP: usize = 1041;
const IDC_VIET_GUI: usize = 1026;
const IDC_HELP: usize = 1013;
const IDC_ABOUT: usize = 1008;
const IDC_DEFAULT: usize = 1019;
const IDC_TOOLKIT_BTN: usize = 1125;

// Toolkit IDs
const IDC_TK_SRC: usize = 1045;
const IDC_TK_DST: usize = 1050;
const IDC_TK_SWAP: usize = 1073;
const IDC_TK_CLIP: usize = 1046;
const IDC_TK_IN_EDIT: usize = 1043;
const IDC_TK_IN_BROWSE: usize = 1044;
const IDC_TK_OUT_EDIT: usize = 1047;
const IDC_TK_OUT_BROWSE: usize = 1048;
const IDC_TK_CONVERT: usize = 1049;
const IDC_TK_UPPER: usize = 1074;
const IDC_TK_LOWER: usize = 1075;
const IDC_TK_NOTONE: usize = 1077;
const IDC_TK_NORTF: usize = 1078;
const IDC_TK_MINFONT: usize = 1079;

// Macro dialog IDs
const IDC_MC_KEY: usize = 1057;
const IDC_MC_VAL: usize = 1058;
const IDC_MC_LIST: usize = 1056;
const IDC_MC_ADD: usize = 1061;
const IDC_MC_DEL: usize = 1062;
const IDC_MC_LOAD_FILE: usize = 1086;
const IDC_MC_SAVE_FILE: usize = 1087;
const IDC_MC_AUTOUP: usize = 1046;

// Autocomplete fix process list dialog IDs
const IDC_QK_EDIT: usize = 1130;
const IDC_QK_ADD: usize = 1131;
const IDC_QK_BROWSE: usize = 1132;
const IDC_QK_LIST: usize = 1133;
const IDC_QK_DEL: usize = 1134;
const IDC_QK_DEFAULT: usize = 1135;

// KeyMap dialog IDs
const IDC_KM_BUILTIN: usize = 1096;
const IDC_KM_LOAD_BUILTIN: usize = 1097;
const IDC_KM_ACTION: usize = 1093;
const IDC_KM_KEY: usize = 1094;
const IDC_KM_ADD: usize = 1095;
const IDC_KM_CHANGE: usize = 1106;
const IDC_KM_LIST: usize = 1091;
const IDC_KM_LOAD_FILE: usize = 1099;
const IDC_KM_SAVE_FILE: usize = 1100;
const IDC_KM_DEL: usize = 1098;
const IDC_KM_DEL_ALL: usize = 1111;
const IDC_KM_UP: usize = 1107;
const IDC_KM_DOWN: usize = 1110;

const UI_FONT_HEIGHT_96: i32 = 12;
const HOTKEY_SUBCLASS_ID: usize = 0x4E55_484B; // "NUHK"
const ENTER_ADD_SUBCLASS_ID: usize = 0x4E55_4541; // "NUEA"

// Logical (96-DPI) client dimensions for each dialog.
const CONFIG_W: i32 = 500;
const CONFIG_H_EXPANDED: i32 = 554;
const CONFIG_H_CONTRACTED: i32 = 172;
const CONFIG_BOTTOM_ROW_Y_EXPANDED: i32 = 514;
const CONFIG_BOTTOM_ROW_Y_CONTRACTED: i32 = 132;
const CONFIG_BOTTOM_ROW_IDS: [usize; 4] = [IDC_HELP, IDC_ABOUT, IDC_DEFAULT, IDC_TOOLKIT_BTN];
const TOOLKIT_W: i32 = 468;
const TOOLKIT_H: i32 = 326;
const MACRO_W: i32 = 512;
const MACRO_H: i32 = 290;
const QUIRK_W: i32 = 470;
const QUIRK_H: i32 = 290;
const KEYMAP_W: i32 = 470;
const KEYMAP_H: i32 = 430;
const ABOUT_W: i32 = 410;
const ABOUT_H: i32 = 240;
const ABOUT_ICON_X: i32 = 18;
const ABOUT_ICON_Y: i32 = 18;
const ABOUT_ICON_SIZE: i32 = 40;
const ABOUT_TEXT_X: i32 = ABOUT_ICON_X + ABOUT_ICON_SIZE + 12;
const ABOUT_TEXT_W: i32 = ABOUT_W - ABOUT_TEXT_X - 18;

#[derive(Clone, Copy)]
enum DialogKind {
    Config,
    Toolkit,
    Macro,
    Quirk,
    KeyMap,
    About,
}

#[derive(Clone, Copy)]
struct CtrlLayout {
    hwnd: HWND,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

// SAFETY: Win32 HWND values are opaque process-wide handles, not dereferenced pointers;
// callers must make thread-affine Win32 calls from the owning UI thread.
unsafe impl Send for CtrlLayout {}

#[derive(Clone, Copy)]
struct LocalizedCtrl {
    hwnd: HWND,
    vi: &'static str,
    en: &'static str,
}

// SAFETY: Win32 HWND values are opaque process-wide handles, not dereferenced pointers;
// callers must make thread-affine Win32 calls from the owning UI thread.
unsafe impl Send for LocalizedCtrl {}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct IconListKey {
    glyph: char,
    size: i32,
    palette: theme::ButtonIconPalette,
}

struct IconListEntry {
    himl: HIMAGELIST,
    refs: usize,
}

fn icon_cache() -> &'static Mutex<HashMap<IconListKey, IconListEntry>> {
    static CACHE: OnceLock<Mutex<HashMap<IconListKey, IconListEntry>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

struct DialogCtx {
    hwnd: HWND,
    dpi: u32,
    font: HFONT,
    theme_mode: ThemeMode,
    btn_icon_colors: theme::ButtonIconPalette,
    ctrls: Vec<CtrlLayout>,
    localized_ctrls: Vec<LocalizedCtrl>,
    btn_icons: Vec<(HWND, char, bool)>,
    icon_lists: Vec<(HWND, IconListKey)>,
    icon_big: HICON,
    icon_small: HICON,
    about_icon: HICON,
}

impl Default for DialogCtx {
    fn default() -> Self {
        Self {
            hwnd: ptr::null_mut(),
            dpi: 96,
            font: ptr::null_mut(),
            theme_mode: ThemeMode::Light,
            btn_icon_colors: theme::ButtonIconPalette::Single(0),
            ctrls: Vec::new(),
            localized_ctrls: Vec::new(),
            btn_icons: Vec::new(),
            icon_lists: Vec::new(),
            icon_big: ptr::null_mut(),
            icon_small: ptr::null_mut(),
            about_icon: ptr::null_mut(),
        }
    }
}

// SAFETY: Win32 HWND/HFONT/HICON/HIMAGELIST values are opaque process-wide handles, not
// dereferenced pointers; callers must make thread-affine Win32 calls from the owning UI thread.
unsafe impl Send for DialogCtx {}

struct UiState {
    hwnd_main_parent: HWND,
    main_handles_theme_broadcasts: bool,
    config: DialogCtx,
    toolkit: DialogCtx,
    macro_dlg: DialogCtx,
    quirk: DialogCtx,
    keymap: DialogCtx,
    about: DialogCtx,
    tk_swap_to_composite: bool,
    config_expanded_ctrls: Vec<HWND>,
    hotkey_key_vk: u32,
    macro_edit: MacroTable,
    quirk_edit: Vec<String>,
    keymap_edit: Vec<KeyMapEntry>,
}

// SAFETY: All Win32 handles in UiState are opaque process-wide identifiers, not dereferenced
// pointers; callers must make thread-affine Win32 calls from the owning UI thread.
unsafe impl Send for UiState {}

fn ui_lock() -> &'static Mutex<UiState> {
    static ST: OnceLock<Mutex<UiState>> = OnceLock::new();
    ST.get_or_init(|| {
        Mutex::new(UiState {
            hwnd_main_parent: ptr::null_mut(),
            main_handles_theme_broadcasts: false,
            config: DialogCtx::default(),
            toolkit: DialogCtx::default(),
            macro_dlg: DialogCtx::default(),
            quirk: DialogCtx::default(),
            keymap: DialogCtx::default(),
            about: DialogCtx::default(),
            tk_swap_to_composite: false,
            config_expanded_ctrls: Vec::new(),
            hotkey_key_vk: 0,
            macro_edit: MacroTable::new(),
            quirk_edit: Vec::new(),
            keymap_edit: Vec::new(),
        })
    })
}

fn dialog_ctx(ui: &UiState, kind: DialogKind) -> &DialogCtx {
    match kind {
        DialogKind::Config => &ui.config,
        DialogKind::Toolkit => &ui.toolkit,
        DialogKind::Macro => &ui.macro_dlg,
        DialogKind::Quirk => &ui.quirk,
        DialogKind::KeyMap => &ui.keymap,
        DialogKind::About => &ui.about,
    }
}

fn dialog_ctx_mut(ui: &mut UiState, kind: DialogKind) -> &mut DialogCtx {
    match kind {
        DialogKind::Config => &mut ui.config,
        DialogKind::Toolkit => &mut ui.toolkit,
        DialogKind::Macro => &mut ui.macro_dlg,
        DialogKind::Quirk => &mut ui.quirk,
        DialogKind::KeyMap => &mut ui.keymap,
        DialogKind::About => &mut ui.about,
    }
}

fn dialog_class_name(kind: DialogKind) -> &'static str {
    match kind {
        DialogKind::Config => "NeoUnikeyConfigDlg",
        DialogKind::Toolkit => "NeoUnikeyToolkitDlg",
        DialogKind::Macro => "NeoUnikeyMacroDlg",
        DialogKind::Quirk => "NeoUnikeyQuirkDlg",
        DialogKind::KeyMap => "NeoUnikeyKeyMapDlg",
        DialogKind::About => "NeoUnikeyAboutDlg",
    }
}

fn dialog_window_style(kind: DialogKind) -> WINDOW_STYLE {
    let base = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU;
    match kind {
        DialogKind::Config => base | WS_MINIMIZEBOX,
        DialogKind::Toolkit
        | DialogKind::Macro
        | DialogKind::Quirk
        | DialogKind::KeyMap
        | DialogKind::About => base,
    }
}

fn dialog_window_ex_style(kind: DialogKind) -> WINDOW_EX_STYLE {
    match kind {
        // WS_EX_DLGMODALFRAME suppresses the default placeholder title-bar icon when hIcon/hIconSm are null.
        DialogKind::About => WS_EX_DLGMODALFRAME,
        DialogKind::Config
        | DialogKind::Toolkit
        | DialogKind::Macro
        | DialogKind::Quirk
        | DialogKind::KeyMap => 0,
    }
}

fn dialog_default_button_id(kind: DialogKind) -> usize {
    match kind {
        DialogKind::Toolkit => IDC_TK_CONVERT,
        DialogKind::Config
        | DialogKind::Macro
        | DialogKind::Quirk
        | DialogKind::KeyMap
        | DialogKind::About => IDC_CLOSE,
    }
}

unsafe fn handle_common_dialog_msg(
    hwnd: HWND,
    kind: DialogKind,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> Option<LRESULT> {
    if let Some(res) = theme::handle_dialog_message(hwnd, msg, wp, lp) {
        return Some(res);
    }
    if theme::is_theme_change_msg(msg, wp, lp) {
        let delegated_to_main = {
            let ui = ui_lock().lock().unwrap();
            ui.main_handles_theme_broadcasts
                && !ui.hwnd_main_parent.is_null()
                && unsafe { IsWindow(ui.hwnd_main_parent) != 0 }
        };
        if !delegated_to_main && theme::refresh_system_theme_for_msg(msg, wp, lp) {
            refresh_dialog_theme(hwnd, kind);
        }
        return Some(0);
    }
    match msg {
        DM_GETDEFID => {
            let def_id = dialog_default_button_id(kind) & 0xFFFF;
            Some((((DC_HASDEFID as usize) << 16) | def_id) as LRESULT)
        }
        WM_COMMAND if (wp & 0xFFFF) == IDC_CANCEL => {
            unsafe { DestroyWindow(hwnd) };
            Some(0)
        }
        WM_DPICHANGED => Some(handle_dpi_changed(hwnd, kind, wp, lp)),
        WM_CLOSE => {
            if matches!(kind, DialogKind::Config) {
                unsafe { apply_config_from_hwnd(hwnd) };
            }
            unsafe { DestroyWindow(hwnd) };
            Some(0)
        }
        WM_DESTROY => {
            destroy_dialog_ctx(kind);
            Some(0)
        }
        _ => None,
    }
}

fn dialog_size(kind: DialogKind, expanded: bool) -> (i32, i32) {
    match kind {
        DialogKind::Config => (
            CONFIG_W,
            if expanded { CONFIG_H_EXPANDED } else { CONFIG_H_CONTRACTED },
        ),
        DialogKind::Toolkit => (TOOLKIT_W, TOOLKIT_H),
        DialogKind::Macro => (MACRO_W, MACRO_H),
        DialogKind::Quirk => (QUIRK_W, QUIRK_H),
        DialogKind::KeyMap => (KEYMAP_W, KEYMAP_H),
        DialogKind::About => (ABOUT_W, ABOUT_H),
    }
}

fn scale_px(px: i32, dpi: u32) -> i32 {
    let dpi = if dpi == 0 { 96 } else { dpi } as i64;
    let v = px as i64;
    if v >= 0 {
        ((v * dpi + 48) / 96) as i32
    } else {
        -(((-v) * dpi + 48) / 96) as i32
    }
}

fn system_dpi() -> u32 {
    let d = unsafe { GetDpiForSystem() };
    if d == 0 { 96 } else { d }
}

fn window_dpi(hwnd: HWND) -> u32 {
    let d = unsafe { GetDpiForWindow(hwnd) };
    if d == 0 { system_dpi() } else { d }
}

fn window_size_for_client(
    style: WINDOW_STYLE,
    ex_style: WINDOW_EX_STYLE,
    client_w: i32,
    client_h: i32,
    dpi: u32,
) -> (i32, i32) {
    let mut rc = RECT {
        left: 0,
        top: 0,
        right: scale_px(client_w, dpi),
        bottom: scale_px(client_h, dpi),
    };
    if unsafe { AdjustWindowRectExForDpi(&mut rc, style, 0, ex_style, dpi) } != 0 {
        (rc.right - rc.left, rc.bottom - rc.top)
    } else {
        (rc.right, rc.bottom)
    }
}

pub fn init_dialogs(hwnd_main_parent: HWND) {
    register_dialog_classes();
    let mut ui = ui_lock().lock().unwrap();
    ui.hwnd_main_parent = hwnd_main_parent;
}

/// Marks whether the main window owns system theme broadcasts and calls `refresh_all_dialog_themes()`.
pub fn set_main_handles_theme_broadcasts(enabled: bool) {
    ui_lock().lock().unwrap().main_handles_theme_broadcasts = enabled;
}

pub fn is_any_dialog_message(msg: &mut MSG) -> bool {
    let hwnds = {
        let ui = ui_lock().lock().unwrap();
        [
            ui.config.hwnd,
            ui.toolkit.hwnd,
            ui.macro_dlg.hwnd,
            ui.quirk.hwnd,
            ui.keymap.hwnd,
            ui.about.hwnd,
        ]
    };
    for h in hwnds {
        if !h.is_null() && unsafe { IsWindow(h) != 0 && IsDialogMessageW(h, msg) != 0 } {
            return true;
        }
    }
    false
}

fn register_class(name: &str, proc: WNDPROC, with_app_icon: bool) {
    let wname = to_wide(name);
    let (h_icon, h_icon_sm) = if with_app_icon {
        (load_app_icon_shared(false), load_app_icon_shared(true))
    } else {
        (ptr::null_mut(), ptr::null_mut())
    };
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: 0,
        lpfnWndProc: proc,
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: instance(),
        hIcon: h_icon,
        hCursor: unsafe { LoadCursorW(ptr::null_mut(), IDC_ARROW) },
        hbrBackground: (COLOR_BTNFACE as usize + 1) as HBRUSH,
        lpszMenuName: ptr::null(),
        lpszClassName: wname.as_ptr(),
        hIconSm: h_icon_sm,
    };
    unsafe { RegisterClassExW(&wc) };
}

fn register_dialog_classes() {
    register_class(dialog_class_name(DialogKind::Config), Some(config_wnd_proc), true);
    register_class(dialog_class_name(DialogKind::Toolkit), Some(toolkit_wnd_proc), true);
    register_class(dialog_class_name(DialogKind::Macro), Some(macro_wnd_proc), true);
    register_class(dialog_class_name(DialogKind::Quirk), Some(quirk_wnd_proc), true);
    register_class(dialog_class_name(DialogKind::KeyMap), Some(keymap_wnd_proc), true);
    register_class(dialog_class_name(DialogKind::About), Some(about_wnd_proc), false);
}

fn center_window(w: i32, h: i32, dpi: u32) -> (i32, i32) {
    let sw = unsafe { GetSystemMetricsForDpi(SM_CXSCREEN, dpi) };
    let sh = unsafe { GetSystemMetricsForDpi(SM_CYSCREEN, dpi) };
    (((sw - w) / 2).max(0), ((sh - h) / 2).max(0))
}

fn create_dialog_window(
    cls_name: &str,
    title: &str,
    style: WINDOW_STYLE,
    ex_style: WINDOW_EX_STYLE,
    client_w: i32,
    client_h: i32,
) -> (HWND, u32, HFONT) {
    let dpi = system_dpi();
    // Created hidden so dark-mode styling and DPI sizing apply before the first paint.
    let (w, h) = window_size_for_client(style, ex_style, client_w, client_h, dpi);
    let (x, y) = center_window(w, h, dpi);
    let cls = to_wide(cls_name);
    let title = to_wide(title);
    let hwnd = unsafe {
        CreateWindowExW(
            ex_style,
            cls.as_ptr(),
            title.as_ptr(),
            style,
            x,
            y,
            w,
            h,
            ptr::null_mut(),
            ptr::null_mut(),
            instance(),
            ptr::null_mut(),
        )
    };
    let font = if hwnd.is_null() {
        ptr::null_mut()
    } else {
        create_ui_font(-scale_px(UI_FONT_HEIGHT_96, dpi), false)
    };
    (hwnd, dpi, font)
}

fn open_dialog<F>(kind: DialogKind, build: F)
where
    F: FnOnce(HWND, &mut CtrlBuilder, &UserPref),
{
    let existing = {
        let ui = ui_lock().lock().unwrap();
        dialog_ctx(&ui, kind).hwnd
    };
    if !existing.is_null() && unsafe { IsWindow(existing) != 0 } {
        unsafe { ShowWindow(existing, SW_SHOW) };
        crate::win32::bring_window_to_front(existing);
        return;
    }
    let pref = hooks::get_pref_snapshot();
    let title = match kind {
        DialogKind::Config => main_window_title(admin::is_elevated()),
        _ => dialog_title(kind, pref.viet_gui).unwrap(),
    };
    let (client_w, client_h) = dialog_size(kind, pref.dialog_expanded);
    let (hwnd, dpi, font) = create_dialog_window(
        dialog_class_name(kind),
        title,
        dialog_window_style(kind),
        dialog_window_ex_style(kind),
        client_w,
        client_h,
    );
    if hwnd.is_null() {
        return;
    }
    let mut cb = CtrlBuilder::new(hwnd, font, dpi, pref.viet_gui);
    build(hwnd, &mut cb, &pref);
    finalize_dialog(hwnd, kind, cb);
}

fn button_icon_size(dpi: u32) -> i32 {
    scale_px(16, dpi).max(12)
}

fn prewarm_button_icons(btn_icons: &[(HWND, char, bool)], dpi: u32) {
    if btn_icons.is_empty() {
        return;
    }
    let glyphs: Vec<char> = btn_icons.iter().map(|&(_, g, _)| g).collect();
    prewarm_glyph_icons(&glyphs, button_icon_size(dpi));
}

fn create_button_icon_list(key: IconListKey) -> HIMAGELIST {
    let colors = key.palette.as_slice();
    let himl =
        unsafe { ImageList_Create(key.size, key.size, ILC_COLOR32 | ILC_MASK, colors.len() as i32, 0) };
    if himl == 0 {
        return 0;
    }
    for &color in colors {
        let hicon = render_glyph_icon(key.glyph, key.size, color);
        if hicon.is_null() {
            unsafe { ImageList_Destroy(himl) };
            return 0;
        }
        let idx = unsafe { ImageList_ReplaceIcon(himl, -1, hicon) };
        unsafe { DestroyIcon(hicon) };
        if idx < 0 {
            unsafe { ImageList_Destroy(himl) };
            return 0;
        }
    }
    himl
}

fn acquire_button_icon_list(
    glyph: char,
    dpi: u32,
    palette: theme::ButtonIconPalette,
) -> Option<(IconListKey, HIMAGELIST)> {
    let key = IconListKey {
        glyph,
        size: button_icon_size(dpi),
        palette,
    };
    {
        let mut cache = icon_cache().lock().unwrap();
        if let Some(entry) = cache.get_mut(&key) {
            entry.refs += 1;
            return Some((key, entry.himl));
        }
    }
    let himl = create_button_icon_list(key);
    if himl == 0 {
        return None;
    }
    let (chosen, duplicate) = {
        let mut cache = icon_cache().lock().unwrap();
        if let Some(entry) = cache.get_mut(&key) {
            entry.refs += 1;
            (entry.himl, himl)
        } else {
            cache.insert(key, IconListEntry { himl, refs: 1 });
            (himl, 0)
        }
    };
    if duplicate != 0 {
        unsafe { ImageList_Destroy(duplicate) };
    }
    Some((key, chosen))
}

fn release_button_icon_lists(keys: Vec<IconListKey>) {
    if keys.is_empty() {
        return;
    }
    let dead: Vec<HIMAGELIST> = {
        let mut cache = icon_cache().lock().unwrap();
        let mut to_destroy = Vec::new();
        for key in keys {
            if let Some(entry) = cache.get_mut(&key) {
                entry.refs = entry.refs.saturating_sub(1);
                if entry.refs == 0 {
                    let himl = entry.himl;
                    cache.remove(&key);
                    if himl != 0 {
                        to_destroy.push(himl);
                    }
                }
            }
        }
        to_destroy
    };
    for himl in dead {
        unsafe { ImageList_Destroy(himl) };
    }
}

unsafe fn set_button_icon(
    btn: HWND,
    glyph: char,
    dpi: u32,
    centered: bool,
    palette: theme::ButtonIconPalette,
) -> Option<IconListKey> {
    let (key, himl) = acquire_button_icon_list(glyph, dpi, palette)?;
    let (u_align, margin) = if centered {
        (
            BUTTON_IMAGELIST_ALIGN_CENTER,
            RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            },
        )
    } else {
        (
            BUTTON_IMAGELIST_ALIGN_LEFT,
            RECT {
                left: scale_px(4, dpi),
                top: 0,
                right: scale_px(2, dpi),
                bottom: 0,
            },
        )
    };
    let bil = BUTTON_IMAGELIST {
        himl,
        margin,
        uAlign: u_align,
    };
    unsafe {
        SendMessageW(
            btn,
            BCM_SETIMAGELIST,
            0,
            &bil as *const BUTTON_IMAGELIST as LPARAM,
        );
    }
    Some(key)
}

fn bind_dialog_button_icons(
    btn_icons: &[(HWND, char, bool)],
    dpi: u32,
    palette: theme::ButtonIconPalette,
) -> Vec<(HWND, IconListKey)> {
    prewarm_button_icons(btn_icons, dpi);
    let mut new_lists = Vec::with_capacity(btn_icons.len());
    for &(btn, glyph, centered) in btn_icons {
        if unsafe { IsWindow(btn) != 0 } {
            if let Some(key) = unsafe { set_button_icon(btn, glyph, dpi, centered, palette) } {
                new_lists.push((btn, key));
            }
        }
    }
    new_lists
}

fn release_dialog_icon_lists(lists: Vec<(HWND, IconListKey)>) {
    if !lists.is_empty() {
        release_button_icon_lists(lists.into_iter().map(|(_, key)| key).collect());
    }
}

fn update_button_icon(kind: DialogKind, btn: HWND, glyph: char, dpi: u32) {
    if btn.is_null() || unsafe { IsWindow(btn) } == 0 {
        return;
    }
    let palette = theme::button_icon_palette();
    let Some(new_key) = (unsafe { set_button_icon(btn, glyph, dpi, false, palette) }) else {
        return;
    };
    let old_key = {
        let mut ui = ui_lock().lock().unwrap();
        let ctx = dialog_ctx_mut(&mut ui, kind);
        if let Some((_, g, centered)) = ctx.btn_icons.iter_mut().find(|(h, _, _)| *h == btn) {
            *g = glyph;
            *centered = false;
        } else {
            ctx.btn_icons.push((btn, glyph, false));
        }
        if let Some((_, old)) = ctx.icon_lists.iter_mut().find(|(h, _)| *h == btn) {
            Some(std::mem::replace(old, new_key))
        } else {
            ctx.icon_lists.push((btn, new_key));
            None
        }
    };
    if let Some(old_key) = old_key {
        release_button_icon_lists(vec![old_key]);
    }
}

fn finalize_dialog(hwnd: HWND, kind: DialogKind, cb: CtrlBuilder) {
    let dpi = cb.dpi;
    let font = cb.font;
    let (old_font, old_lists) = {
        let mut ui = ui_lock().lock().unwrap();
        let ctx = dialog_ctx_mut(&mut ui, kind);
        let prev_font = ctx.font;
        let prev_lists = std::mem::take(&mut ctx.icon_lists);
        ctx.hwnd = hwnd;
        ctx.dpi = dpi;
        ctx.font = font;
        ctx.ctrls = cb.ctrls;
        ctx.localized_ctrls = cb.localized_ctrls;
        ctx.btn_icons = cb.btn_icons;
        (prev_font, prev_lists)
    };
    release_dialog_icon_lists(old_lists);
    if !old_font.is_null() && old_font != font {
        unsafe { DeleteObject(old_font) };
    }
    let actual_dpi = window_dpi(hwnd);
    if actual_dpi != dpi {
        apply_dpi_to_dialog(hwnd, kind, actual_dpi, None);
    } else {
        let palette = theme::button_icon_palette();
        let btn_icons = {
            let ui = ui_lock().lock().unwrap();
            dialog_ctx(&ui, kind).btn_icons.clone()
        };
        let new_lists = bind_dialog_button_icons(&btn_icons, actual_dpi, palette);
        let stale_lists = {
            let mut ui = ui_lock().lock().unwrap();
            let ctx = dialog_ctx_mut(&mut ui, kind);
            if ctx.dpi == actual_dpi {
                ctx.btn_icon_colors = palette;
                std::mem::replace(&mut ctx.icon_lists, new_lists)
            } else {
                new_lists
            }
        };
        release_dialog_icon_lists(stale_lists);
        apply_dialog_app_icons(hwnd, kind, actual_dpi);
    }
    let mode = theme::apply_dialog_theme(hwnd);
    {
        let mut ui = ui_lock().lock().unwrap();
        dialog_ctx_mut(&mut ui, kind).theme_mode = mode;
    }
    unsafe { ShowWindow(hwnd, SW_SHOW) };
    crate::win32::bring_window_to_front(hwnd);
}

fn apply_dialog_app_icons(hwnd: HWND, kind: DialogKind, dpi: u32) {
    if matches!(kind, DialogKind::About) {
        let body_icon = load_app_icon_at_size(scale_px(ABOUT_ICON_SIZE, dpi));
        let old_body = {
            let mut ui = ui_lock().lock().unwrap();
            let ctx = dialog_ctx_mut(&mut ui, kind);
            if ctx.dpi != dpi {
                body_icon
            } else if !body_icon.is_null() {
                std::mem::replace(&mut ctx.about_icon, body_icon)
            } else {
                ptr::null_mut()
            }
        };
        if !old_body.is_null() {
            unsafe { DestroyIcon(old_body) };
        }
        return;
    }
    let big = load_app_icon_for_dpi(dpi, false);
    let small = load_app_icon_for_dpi(dpi, true);
    let (apply, old_big, old_small) = {
        let mut ui = ui_lock().lock().unwrap();
        let ctx = dialog_ctx_mut(&mut ui, kind);
        if ctx.dpi != dpi {
            (false, big, small)
        } else {
            let prev_big = if !big.is_null() {
                std::mem::replace(&mut ctx.icon_big, big)
            } else {
                ptr::null_mut()
            };
            let prev_small = if !small.is_null() {
                std::mem::replace(&mut ctx.icon_small, small)
            } else {
                ptr::null_mut()
            };
            (true, prev_big, prev_small)
        }
    };
    unsafe {
        if apply {
            if !big.is_null() {
                SendMessageW(hwnd, WM_SETICON, ICON_BIG as WPARAM, big as LPARAM);
            }
            if !small.is_null() {
                SendMessageW(hwnd, WM_SETICON, ICON_SMALL as WPARAM, small as LPARAM);
            }
        }
        if !old_big.is_null() {
            DestroyIcon(old_big);
        }
        if !old_small.is_null() {
            DestroyIcon(old_small);
        }
    }
}

fn rebuild_dialog_icons(kind: DialogKind, palette: theme::ButtonIconPalette) {
    let (dpi, btn_icons) = {
        let ui = ui_lock().lock().unwrap();
        let ctx = dialog_ctx(&ui, kind);
        (ctx.dpi, ctx.btn_icons.clone())
    };
    let new_lists = bind_dialog_button_icons(&btn_icons, dpi, palette);
    let old_lists = {
        let mut ui = ui_lock().lock().unwrap();
        let ctx = dialog_ctx_mut(&mut ui, kind);
        ctx.btn_icon_colors = palette;
        std::mem::replace(&mut ctx.icon_lists, new_lists)
    };
    release_dialog_icon_lists(old_lists);
}

fn refresh_dialog_theme(hwnd: HWND, kind: DialogKind) {
    let cur = theme::current_mode();
    let palette = theme::button_icon_palette();
    let changed = {
        let ui = ui_lock().lock().unwrap();
        let ctx = match kind {
            DialogKind::Config => &ui.config,
            DialogKind::Toolkit => &ui.toolkit,
            DialogKind::Macro => &ui.macro_dlg,
            DialogKind::Quirk => &ui.quirk,
            DialogKind::KeyMap => &ui.keymap,
            DialogKind::About => &ui.about,
        };
        ctx.theme_mode != cur || ctx.btn_icon_colors != palette
    };
    if !changed {
        return;
    }
    rebuild_dialog_icons(kind, palette);
    let applied = theme::apply_dialog_theme(hwnd);
    let mut ui = ui_lock().lock().unwrap();
    dialog_ctx_mut(&mut ui, kind).theme_mode = applied;
}

pub fn refresh_all_dialog_themes() {
    let hwnds = {
        let ui = ui_lock().lock().unwrap();
        [
            (ui.config.hwnd, DialogKind::Config),
            (ui.toolkit.hwnd, DialogKind::Toolkit),
            (ui.macro_dlg.hwnd, DialogKind::Macro),
            (ui.quirk.hwnd, DialogKind::Quirk),
            (ui.keymap.hwnd, DialogKind::KeyMap),
            (ui.about.hwnd, DialogKind::About),
        ]
    };
    for (h, kind) in hwnds {
        if !h.is_null() && unsafe { IsWindow(h) != 0 } {
            refresh_dialog_theme(h, kind);
        }
    }
}

fn apply_dpi_to_dialog(hwnd: HWND, kind: DialogKind, new_dpi: u32, suggested: Option<RECT>) {
    if hwnd.is_null() || new_dpi == 0 {
        return;
    }
    let new_font = create_ui_font(-scale_px(UI_FONT_HEIGHT_96, new_dpi), false);
    let expanded = hooks::get_pref_snapshot().dialog_expanded;
    let (client_w, client_h) = dialog_size(kind, expanded);
    let (old_font, ctrls, btn_icons) = {
        let mut ui = ui_lock().lock().unwrap();
        let ctx = dialog_ctx_mut(&mut ui, kind);
        let prev_font = ctx.font;
        ctx.dpi = new_dpi;
        ctx.font = new_font;
        (prev_font, ctx.ctrls.clone(), ctx.btn_icons.clone())
    };
    let palette = theme::button_icon_palette();
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as WINDOW_STYLE;
        let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as WINDOW_EX_STYLE;
        let (win_w, win_h) = window_size_for_client(style, ex_style, client_w, client_h, new_dpi);
        if let Some(rc) = suggested {
            SetWindowPos(
                hwnd,
                ptr::null_mut(),
                rc.left,
                rc.top,
                win_w,
                win_h,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        } else {
            SetWindowPos(
                hwnd,
                ptr::null_mut(),
                0,
                0,
                win_w,
                win_h,
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        for c in ctrls {
            if IsWindow(c.hwnd) != 0 {
                SendMessageW(c.hwnd, WM_SETFONT, new_font as WPARAM, 0);
                SetWindowPos(
                    c.hwnd,
                    ptr::null_mut(),
                    scale_px(c.x, new_dpi),
                    scale_px(c.y, new_dpi),
                    scale_px(c.w, new_dpi),
                    scale_px(c.h, new_dpi),
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
        }
    }
    let new_lists = bind_dialog_button_icons(&btn_icons, new_dpi, palette);
    let stale_lists = {
        let mut ui = ui_lock().lock().unwrap();
        let ctx = dialog_ctx_mut(&mut ui, kind);
        if ctx.dpi == new_dpi {
            ctx.btn_icon_colors = palette;
            std::mem::replace(&mut ctx.icon_lists, new_lists)
        } else {
            new_lists
        }
    };
    release_dialog_icon_lists(stale_lists);
    unsafe {
        InvalidateRect(hwnd, ptr::null(), 1);
        if !old_font.is_null() {
            DeleteObject(old_font);
        }
    }
    apply_dialog_app_icons(hwnd, kind, new_dpi);
}

fn handle_dpi_changed(hwnd: HWND, kind: DialogKind, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let new_dpi = (wp & 0xFFFF) as u32;
    let rc_ptr = lp as *const RECT;
    let suggested = if !rc_ptr.is_null() {
        Some(unsafe { *rc_ptr })
    } else {
        None
    };
    apply_dpi_to_dialog(hwnd, kind, new_dpi, suggested);
    0
}

fn destroy_dialog_ctx(kind: DialogKind) {
    let (prev_hwnd, old_font, old_lists, old_big, old_small, old_about_icon) = {
        let mut ui = ui_lock().lock().unwrap();
        if matches!(kind, DialogKind::Config) {
            ui.config_expanded_ctrls.clear();
        }
        if matches!(kind, DialogKind::Toolkit) {
            ui.tk_swap_to_composite = false;
        }
        let ctx = dialog_ctx_mut(&mut ui, kind);
        let prev_hwnd = ctx.hwnd;
        let prev_font = ctx.font;
        let prev_lists = std::mem::take(&mut ctx.icon_lists);
        let prev_big = ctx.icon_big;
        let prev_small = ctx.icon_small;
        let prev_about_icon = ctx.about_icon;
        *ctx = DialogCtx::default();
        (
            prev_hwnd,
            prev_font,
            prev_lists,
            prev_big,
            prev_small,
            prev_about_icon,
        )
    };
    theme::forget_dialog_window(prev_hwnd);
    release_dialog_icon_lists(old_lists);
    unsafe {
        if !old_big.is_null() {
            DestroyIcon(old_big);
        }
        if !old_small.is_null() {
            DestroyIcon(old_small);
        }
        if !old_about_icon.is_null() {
            DestroyIcon(old_about_icon);
        }
        if !old_font.is_null() {
            DeleteObject(old_font);
        }
    }
}

struct CtrlBuilder {
    parent: HWND,
    font: HFONT,
    dpi: u32,
    vi: bool,
    ctrls: Vec<CtrlLayout>,
    localized_ctrls: Vec<LocalizedCtrl>,
    btn_icons: Vec<(HWND, char, bool)>,
}

impl CtrlBuilder {
    fn new(parent: HWND, font: HFONT, dpi: u32, vi: bool) -> Self {
        Self {
            parent,
            font,
            dpi,
            vi,
            ctrls: Vec::new(),
            localized_ctrls: Vec::new(),
            btn_icons: Vec::new(),
        }
    }

    unsafe fn add_tr(
        &mut self,
        class: &str,
        vi_text: &'static str,
        en_text: &'static str,
        style: WINDOW_STYLE,
        ex_style: WINDOW_EX_STYLE,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        id: usize,
    ) -> HWND {
        let text = if self.vi { vi_text } else { en_text };
        let hwnd = unsafe { self.add(class, text, style, ex_style, x, y, w, h, id) };
        if !hwnd.is_null() {
            self.localized_ctrls.push(LocalizedCtrl {
                hwnd,
                vi: vi_text,
                en: en_text,
            });
        }
        hwnd
    }

    unsafe fn add_with_icon_tr(
        &mut self,
        class: &str,
        vi_text: &'static str,
        en_text: &'static str,
        style: WINDOW_STYLE,
        ex_style: WINDOW_EX_STYLE,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        id: usize,
        glyph: char,
    ) -> HWND {
        let text = if self.vi { vi_text } else { en_text };
        let hwnd = unsafe { self.add_with_icon(class, text, style, ex_style, x, y, w, h, id, glyph) };
        if !hwnd.is_null() {
            self.localized_ctrls.push(LocalizedCtrl {
                hwnd,
                vi: vi_text,
                en: en_text,
            });
        }
        hwnd
    }

    unsafe fn add(
        &mut self,
        class: &str,
        text: &str,
        style: WINDOW_STYLE,
        ex_style: WINDOW_EX_STYLE,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        id: usize,
    ) -> HWND {
        let hwnd = unsafe {
            mk_ctrl(
                self.parent,
                self.font,
                class,
                text,
                style,
                ex_style,
                scale_px(x, self.dpi),
                scale_px(y, self.dpi),
                scale_px(w, self.dpi),
                scale_px(h, self.dpi),
                id,
            )
        };
        if !hwnd.is_null() {
            self.ctrls.push(CtrlLayout { hwnd, x, y, w, h });
        }
        hwnd
    }

    unsafe fn add_with_icon(
        &mut self,
        class: &str,
        text: &str,
        style: WINDOW_STYLE,
        ex_style: WINDOW_EX_STYLE,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        id: usize,
        glyph: char,
    ) -> HWND {
        let hwnd = unsafe { self.add(class, text, style, ex_style, x, y, w, h, id) };
        if !hwnd.is_null() {
            self.btn_icons.push((hwnd, glyph, false));
        }
        hwnd
    }

    unsafe fn add_icon_only(
        &mut self,
        glyph: char,
        style: WINDOW_STYLE,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        id: usize,
    ) -> HWND {
        let hwnd = unsafe { self.add("BUTTON", "", style, 0, x, y, w, h, id) };
        if !hwnd.is_null() {
            self.btn_icons.push((hwnd, glyph, true));
        }
        hwnd
    }
}

unsafe fn mk_ctrl(
    parent: HWND,
    font: HFONT,
    class: &str,
    text: &str,
    style: WINDOW_STYLE,
    ex_style: WINDOW_EX_STYLE,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    id: usize,
) -> HWND {
    let wc = to_wide(class);
    let wt = to_wide(text);
    let hwnd = unsafe {
        CreateWindowExW(
            ex_style,
            wc.as_ptr(),
            wt.as_ptr(),
            WS_CHILD | WS_VISIBLE | style,
            x,
            y,
            w,
            h,
            parent,
            id as HMENU,
            instance(),
            ptr::null(),
        )
    };
    if !hwnd.is_null() && !font.is_null() {
        unsafe { SendMessageW(hwnd, WM_SETFONT, font as WPARAM, 1) };
    }
    hwnd
}

unsafe fn cb_add(hwnd: HWND, text: &str) {
    let w = to_wide(text);
    unsafe { SendMessageW(hwnd, CB_ADDSTRING, 0, w.as_ptr() as LPARAM) };
}

unsafe fn lb_add(hwnd: HWND, text: &str) {
    let w = to_wide(text);
    unsafe { SendMessageW(hwnd, LB_ADDSTRING, 0, w.as_ptr() as LPARAM) };
}

unsafe fn set_chk(parent: HWND, id: usize, checked: bool) {
    let h = unsafe { get_dlg_item(parent, id) };
    if !h.is_null() {
        unsafe {
            SendMessageW(
                h,
                BM_SETCHECK,
                if checked { BST_CHECKED } else { BST_UNCHECKED } as WPARAM,
                0,
            )
        };
    }
}

unsafe fn get_chk(parent: HWND, id: usize) -> bool {
    let h = unsafe { get_dlg_item(parent, id) };
    !h.is_null() && unsafe { SendMessageW(h, BM_GETCHECK, 0, 0) } == BST_CHECKED as LRESULT
}

unsafe fn get_dlg_item(parent: HWND, id: usize) -> HWND {
    unsafe { GetDlgItem(parent, id as i32) }
}

fn ui_vi() -> bool {
    hooks::get_pref_snapshot().viet_gui
}

fn dialog_title(kind: DialogKind, vi: bool) -> Option<&'static str> {
    match kind {
        DialogKind::Config => None,
        DialogKind::Toolkit => Some(if vi { "Công cụ chuyển mã" } else { "Encoding Converter" }),
        DialogKind::Macro => Some(if vi { "Bảng gõ tắt" } else { "Macro Definition" }),
        DialogKind::Quirk => Some(if vi {
            "Sửa lỗi tự điền - Danh sách tiến trình"
        } else {
            "Autocomplete fix - Process list"
        }),
        DialogKind::KeyMap => Some(if vi {
            "Định nghĩa kiểu gõ"
        } else {
            "User-defined Input Method"
        }),
        DialogKind::About => Some(if vi {
            "Thông tin về NeoUnikey"
        } else {
            "About NeoUnikey"
        }),
    }
}

unsafe fn refresh_input_method_combo(cb: HWND, vi: bool, include_user_defined: bool) {
    if cb.is_null() || unsafe { IsWindow(cb) == 0 } {
        return;
    }
    let sel = unsafe { SendMessageW(cb, CB_GETCURSEL, 0, 0) };
    unsafe { SendMessageW(cb, CB_RESETCONTENT, 0, 0) };
    let mut count = 0isize;
    for &(mid, name) in INPUT_METHODS {
        if include_user_defined || mid != InputMethodId::UserDefined {
            unsafe { cb_add(cb, input_method_label(mid, name, vi)) };
            count += 1;
        }
    }
    if sel >= 0 && sel < count {
        unsafe { SendMessageW(cb, CB_SETCURSEL, sel as WPARAM, 0) };
    }
}

fn refresh_dialog_language(hwnd: HWND, kind: DialogKind, vi: bool) {
    if hwnd.is_null() || unsafe { IsWindow(hwnd) == 0 } {
        return;
    }
    let expanded = hooks::get_pref_snapshot().dialog_expanded;
    let localized_ctrls = {
        let ui = ui_lock().lock().unwrap();
        dialog_ctx(&ui, kind).localized_ctrls.clone()
    };
    if let Some(title) = dialog_title(kind, vi) {
        set_window_text(hwnd, title);
    }
    for ctrl in localized_ctrls {
        if unsafe { IsWindow(ctrl.hwnd) != 0 } {
            set_window_text(ctrl.hwnd, if vi { ctrl.vi } else { ctrl.en });
        }
    }
    match kind {
        DialogKind::Config => unsafe {
            let expand_btn = get_dlg_item(hwnd, IDC_EXPAND);
            if !expand_btn.is_null() {
                let (expand_label, _) = expand_button_state(expanded, vi);
                set_window_text(expand_btn, expand_label);
            }
            refresh_input_method_combo(get_dlg_item(hwnd, IDC_INPUTMETHOD), vi, true);
        },
        DialogKind::KeyMap => unsafe {
            refresh_input_method_combo(get_dlg_item(hwnd, IDC_KM_BUILTIN), vi, false);
        },
        DialogKind::Toolkit | DialogKind::Macro | DialogKind::Quirk | DialogKind::About => {}
    }
    unsafe {
        RedrawWindow(
            hwnd,
            ptr::null(),
            ptr::null_mut(),
            RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN | RDW_UPDATENOW,
        );
    }
}

fn refresh_all_dialog_languages(vi: bool) {
    let hwnds = {
        let ui = ui_lock().lock().unwrap();
        [
            (ui.config.hwnd, DialogKind::Config),
            (ui.toolkit.hwnd, DialogKind::Toolkit),
            (ui.macro_dlg.hwnd, DialogKind::Macro),
            (ui.quirk.hwnd, DialogKind::Quirk),
            (ui.keymap.hwnd, DialogKind::KeyMap),
            (ui.about.hwnd, DialogKind::About),
        ]
    };
    for (h, kind) in hwnds {
        if !h.is_null() && unsafe { IsWindow(h) != 0 } {
            refresh_dialog_language(h, kind, vi);
        }
    }
}

fn input_method_label(mid: InputMethodId, fallback: &'static str, vi: bool) -> &'static str {
    if !vi {
        return fallback;
    }
    match mid {
        InputMethodId::UserDefined => "Tự định nghĩa",
        InputMethodId::SimpleTelex => "Telex giản lược",
        _ => fallback,
    }
}

fn text_file_filters(vi: bool) -> [(&'static str, &'static str); 2] {
    if vi {
        [("Văn bản thuần (*.txt)", "*.txt"), ("Tất cả tệp (*.*)", "*.*")]
    } else {
        [("Plain text (*.txt)", "*.txt"), ("All files (*.*)", "*.*")]
    }
}

fn toolkit_file_filters(vi: bool) -> [(&'static str, &'static str); 3] {
    if vi {
        [
            ("Văn bản thuần (*.txt)", "*.txt"),
            ("Định dạng Rich Text (*.rtf)", "*.rtf"),
            ("Tất cả tệp (*.*)", "*.*"),
        ]
    } else {
        [
            ("Plain text (*.txt)", "*.txt"),
            ("Rich Text Format (*.rtf)", "*.rtf"),
            ("All files (*.*)", "*.*"),
        ]
    }
}

fn exe_file_filters(vi: bool) -> [(&'static str, &'static str); 2] {
    if vi {
        [("Tệp thực thi (*.exe)", "*.exe"), ("Tất cả tệp (*.*)", "*.*")]
    } else {
        [("Executable (*.exe)", "*.exe"), ("All files (*.*)", "*.*")]
    }
}

// ============================================================================
// Main Control Panel Dialog
// ============================================================================

pub fn show_config_dialog() {
    open_dialog(DialogKind::Config, |hwnd, cb, pref| {
        let expanded = pref.dialog_expanded;
        let vi = pref.viet_gui;
        {
            let mut ui = ui_lock().lock().unwrap();
            ui.hotkey_key_vk = pref.switch_hotkey.key_vk;
        }
        unsafe {
        cb.add_tr("BUTTON", "Điều khiển", "Settings", BS_GROUPBOX as WINDOW_STYLE, 0, 12, 10, 358, 110, 0);
        cb.add_tr("STATIC", "Bảng mã:", "Character set:", SS_LEFT, 0, 22, 34, 90, 20, 0);
        let cb_cs = cb.add("COMBOBOX", "", CBS_DROPDOWNLIST as WINDOW_STYLE | WS_VSCROLL | WS_TABSTOP, 0, 114, 30, 246, 220, IDC_CODETABLE);
        let mut cs_idx = 0;
        for (i, &(cid, name)) in TYPING_CHARSETS.iter().enumerate() {
            cb_add(cb_cs, name);
            if cid as i32 == pref.code_table {
                cs_idx = i;
            }
        }
        SendMessageW(cb_cs, CB_SETCURSEL, cs_idx, 0);

        cb.add_tr("STATIC", "Kiểu gõ:", "Input method:", SS_LEFT, 0, 22, 62, 90, 20, 0);
        let cb_im = cb.add("COMBOBOX", "", CBS_DROPDOWNLIST as WINDOW_STYLE | WS_VSCROLL | WS_TABSTOP, 0, 114, 58, 210, 160, IDC_INPUTMETHOD);
        let mut im_idx = 0;
        for (i, &(mid, name)) in INPUT_METHODS.iter().enumerate() {
            cb_add(cb_im, input_method_label(mid, name, vi));
            if mid as i32 == pref.input_method {
                im_idx = i;
            }
        }
        SendMessageW(cb_im, CB_SETCURSEL, im_idx, 0);
        cb.add_icon_only(icons::MORE, BS_PUSHBUTTON as WINDOW_STYLE | WS_TABSTOP, 330, 58, 30, 23, IDC_KEYMAP_BTN);

        cb.add_tr("STATIC", "Phím chuyển:", "Switch key:", SS_LEFT, 0, 22, 90, 90, 20, 0);
        cb.add("BUTTON", "Ctrl", BS_AUTOCHECKBOX as WINDOW_STYLE | WS_TABSTOP, 0, 114, 88, 44, 20, IDC_SW_CTRL);
        cb.add("BUTTON", "Shift", BS_AUTOCHECKBOX as WINDOW_STYLE | WS_TABSTOP, 0, 160, 88, 48, 20, IDC_SW_SHIFT);
        cb.add("BUTTON", "Alt", BS_AUTOCHECKBOX as WINDOW_STYLE | WS_TABSTOP, 0, 210, 88, 38, 20, IDC_SW_ALT);
        cb.add("BUTTON", "Win", BS_AUTOCHECKBOX as WINDOW_STYLE | WS_TABSTOP, 0, 250, 88, 44, 20, IDC_SW_WIN);
        let key_edit = cb.add(
            "EDIT",
            &SwitchHotkey::vk_to_label(pref.switch_hotkey.key_vk),
            ES_CENTER as WINDOW_STYLE | ES_AUTOHSCROLL as WINDOW_STYLE | WS_TABSTOP,
            WS_EX_CLIENTEDGE,
            296,
            87,
            64,
            22,
            IDC_SW_KEY,
        );
        if !key_edit.is_null() {
            SetWindowSubclass(key_edit, Some(hotkey_edit_subclass), HOTKEY_SUBCLASS_ID, 0);
        }
        set_chk(hwnd, IDC_SW_CTRL, pref.switch_hotkey.ctrl);
        set_chk(hwnd, IDC_SW_SHIFT, pref.switch_hotkey.shift);
        set_chk(hwnd, IDC_SW_ALT, pref.switch_hotkey.alt);
        set_chk(hwnd, IDC_SW_WIN, pref.switch_hotkey.win);

        cb.add_with_icon_tr("BUTTON", "Đóng", "Close", BS_DEFPUSHBUTTON as WINDOW_STYLE | WS_TABSTOP, 0, 384, 16, 104, 26, IDC_CLOSE, icons::CANCEL);
        cb.add_with_icon_tr("BUTTON", "Kết thúc", "Exit", BS_PUSHBUTTON as WINDOW_STYLE | WS_TABSTOP, 0, 384, 50, 104, 26, IDC_EXIT, icons::POWER_BUTTON);
        let (expand_label, expand_icon) = expand_button_state(expanded, vi);
        cb.add_with_icon("BUTTON", expand_label, BS_PUSHBUTTON as WINDOW_STYLE | WS_TABSTOP, 0, 384, 84, 104, 26, IDC_EXPAND, expand_icon);

        // Advanced options group
        let expanded_start = cb.ctrls.len();
        cb.add_tr("BUTTON", "Tùy chọn nâng cao", "Advanced options", BS_GROUPBOX as WINDOW_STYLE, 0, 12, 128, 476, 98, 0);
        cb.add_tr("BUTTON", "Cho phép đặt dấu tự do", "Allow typing with more freedom", BS_AUTOCHECKBOX as WINDOW_STYLE | WS_TABSTOP, 0, 22, 150, 220, 20, IDC_FREE_MARKING);
        cb.add_tr("BUTTON", "Đặt dấu oà, uý (thay vì òa, úy)", "Use oa`, uy' (instead of o`a, u'y)", BS_AUTOCHECKBOX as WINDOW_STYLE | WS_TABSTOP, 0, 22, 174, 220, 20, IDC_MODERN_STYLE);
        cb.add_tr("BUTTON", "Luôn sử dụng clipboard cho unicode", "Always use clipboard for unicode", BS_AUTOCHECKBOX as WINDOW_STYLE | WS_TABSTOP, 0, 22, 198, 220, 20, IDC_UNI_CLIP);

        cb.add_tr("BUTTON", "Bật kiểm tra chính tả", "Enable spell check", BS_AUTOCHECKBOX as WINDOW_STYLE | WS_TABSTOP, 0, 256, 150, 222, 20, IDC_SPELL_CHECK);
        cb.add_tr("BUTTON", "Tự động khôi phục từ sai", "Auto restore keys for invalid words", BS_AUTOCHECKBOX as WINDOW_STYLE | WS_TABSTOP, 0, 256, 174, 222, 20, IDC_AUTO_RESTORE);

        // Notification group
        cb.add_tr("BUTTON", "Thông báo", "Notification", BS_GROUPBOX as WINDOW_STYLE, 0, 12, 234, 476, 98, 0);
        cb.add_tr("BUTTON", "Thông báo khi bật/tắt tiếng Việt", "Notify on E/V switch", BS_AUTOCHECKBOX as WINDOW_STYLE | WS_TABSTOP, 0, 22, 256, 222, 20, IDC_NOTIFICATION);
        cb.add_tr("BUTTON", "Thông báo khi chuyển mã", "Notify on encoding convert", BS_AUTOCHECKBOX as WINDOW_STYLE | WS_TABSTOP, 0, 22, 280, 222, 20, IDC_NOTIF_CONVERT);
        cb.add_tr("BUTTON", "Âm thanh khi khởi động thu nhỏ", "Sound on minimized startup", BS_AUTOCHECKBOX as WINDOW_STYLE | WS_TABSTOP, 0, 22, 304, 222, 20, IDC_SOUND_STARTUP);

        cb.add_tr("BUTTON", "Âm thanh khi bật/tắt tiếng Việt", "Sound on E/V switch", BS_AUTOCHECKBOX as WINDOW_STYLE | WS_TABSTOP, 0, 256, 256, 222, 20, IDC_SOUND_SWITCH);
        cb.add_tr("BUTTON", "Âm thanh khi chuyển mã", "Sound on encoding convert", BS_AUTOCHECKBOX as WINDOW_STYLE | WS_TABSTOP, 0, 256, 280, 222, 20, IDC_SOUND_CONVERT);

        // Macro group
        cb.add_tr("BUTTON", "Tùy chọn gõ tắt", "Macro options", BS_GROUPBOX as WINDOW_STYLE, 0, 12, 340, 234, 100, 0);
        cb.add_tr("BUTTON", "Cho phép gõ tắt", "Enable macro", BS_AUTOCHECKBOX as WINDOW_STYLE | WS_TABSTOP, 0, 22, 362, 214, 20, IDC_MACRO_EN);
        cb.add_tr("BUTTON", "Gõ tắt cả khi tắt tiếng Việt", "Allow macro even in off mode", BS_AUTOCHECKBOX as WINDOW_STYLE | WS_TABSTOP, 0, 22, 384, 214, 20, IDC_ALWAYS_MACRO);
        cb.add_with_icon_tr("BUTTON", "Bảng gõ tắt...", "Macro table...", BS_PUSHBUTTON as WINDOW_STYLE | WS_TABSTOP, 0, 22, 408, 120, 23, IDC_MACRO_BTN, icons::QUICK_NOTE);

        // Autocomplete fix group
        cb.add_tr("BUTTON", "Sửa lỗi tự điền", "Autocomplete fix", BS_GROUPBOX as WINDOW_STYLE, 0, 12, 446, 234, 56, 0);
        cb.add_with_icon_tr("BUTTON", "Cấu hình danh sách...", "Configure list...", BS_PUSHBUTTON as WINDOW_STYLE | WS_TABSTOP, 0, 22, 468, 180, 23, IDC_QUIRK_BTN, icons::SETTINGS);

        // System group
        cb.add_tr("BUTTON", "Hệ thống", "System settings", BS_GROUPBOX as WINDOW_STYLE, 0, 254, 340, 234, 162, 0);
        cb.add_tr("BUTTON", "Bật hộp thoại khi khởi động", "Show this dialog box at startup", BS_AUTOCHECKBOX as WINDOW_STYLE | WS_TABSTOP, 0, 264, 362, 216, 20, IDC_SHOW_DLG);
        cb.add_tr("BUTTON", "Khởi động cùng Windows", "Autostart", BS_AUTOCHECKBOX as WINDOW_STYLE | WS_TABSTOP, 0, 264, 384, 216, 20, IDC_AUTO_START);
        cb.add_tr("BUTTON", "Chạy với quyền admin", "Run as admin", BS_AUTOCHECKBOX as WINDOW_STYLE | WS_TABSTOP, 0, 264, 406, 216, 20, IDC_RUN_AS_ADMIN);
        cb.add_tr("BUTTON", "Bật/Tắt theo từng ứng dụng", "Per-app On/Off Mode", BS_AUTOCHECKBOX as WINDOW_STYLE | WS_TABSTOP, 0, 264, 428, 216, 20, IDC_PER_APP);
        cb.add("BUTTON", "Giao dien tieng Viet", BS_AUTOCHECKBOX as WINDOW_STYLE | WS_TABSTOP, 0, 264, 450, 216, 20, IDC_VIET_GUI);
        let expanded_ctrls: Vec<HWND> = cb.ctrls[expanded_start..].iter().map(|c| c.hwnd).collect();
        if !expanded {
            for &h in &expanded_ctrls {
                ShowWindow(h, SW_HIDE);
            }
        }
        ui_lock().lock().unwrap().config_expanded_ctrls = expanded_ctrls;

        // Bottom row
        let bottom_y = config_bottom_row_y(expanded);
        cb.add_with_icon_tr("BUTTON", "Hướng dẫn", "Help", BS_PUSHBUTTON as WINDOW_STYLE | WS_TABSTOP, 0, 12, bottom_y, 96, 28, IDC_HELP, icons::HELP);
        cb.add_with_icon_tr("BUTTON", "Thông tin", "About", BS_PUSHBUTTON as WINDOW_STYLE | WS_TABSTOP, 0, 118, bottom_y, 96, 28, IDC_ABOUT, icons::INFO);
        cb.add_with_icon_tr("BUTTON", "Mặc định", "Default", BS_PUSHBUTTON as WINDOW_STYLE | WS_TABSTOP, 0, 224, bottom_y, 96, 28, IDC_DEFAULT, icons::REFRESH);
        cb.add_with_icon_tr("BUTTON", "Công cụ chuyển mã", "Encoding Converter", BS_PUSHBUTTON as WINDOW_STYLE | WS_TABSTOP, 0, 330, bottom_y, 158, 28, IDC_TOOLKIT_BTN, icons::REPAIR);

        set_chk(hwnd, IDC_FREE_MARKING, pref.free_marking);
        set_chk(hwnd, IDC_MODERN_STYLE, pref.modern_style);
        set_chk(hwnd, IDC_UNI_CLIP, pref.use_unicode_clipboard);
        set_chk(hwnd, IDC_SPELL_CHECK, pref.spell_check_enabled);
        set_chk(hwnd, IDC_AUTO_RESTORE, pref.auto_non_vn_restore);
        set_chk(hwnd, IDC_NOTIFICATION, pref.notification);
        set_chk(hwnd, IDC_NOTIF_CONVERT, pref.notification_on_convert);
        set_chk(hwnd, IDC_SOUND_SWITCH, pref.sound_on_switch);
        set_chk(hwnd, IDC_SOUND_CONVERT, pref.sound_on_convert);
        set_chk(hwnd, IDC_SOUND_STARTUP, pref.sound_on_startup);
        set_chk(hwnd, IDC_MACRO_EN, pref.macro_enabled);
        set_chk(hwnd, IDC_ALWAYS_MACRO, pref.always_macro);
        set_chk(hwnd, IDC_SHOW_DLG, pref.show_dlg);
        set_chk(hwnd, IDC_AUTO_START, pref.auto_start);
        set_chk(hwnd, IDC_RUN_AS_ADMIN, pref.run_as_admin);
        set_chk(hwnd, IDC_PER_APP, pref.per_app_mode);
        set_chk(hwnd, IDC_VIET_GUI, pref.viet_gui);
        EnableWindow(get_dlg_item(hwnd, IDC_AUTO_RESTORE), i32::from(pref.spell_check_enabled));
        EnableWindow(get_dlg_item(hwnd, IDC_ALWAYS_MACRO), i32::from(pref.macro_enabled));
        EnableWindow(get_dlg_item(hwnd, IDC_KEYMAP_BTN), i32::from(pref.input_method == InputMethodId::UserDefined as i32));
        }
    });
}

unsafe extern "system" fn hotkey_edit_subclass(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _uid: usize,
    _ref_data: usize,
) -> LRESULT {
    if msg == WM_NCDESTROY {
        unsafe { RemoveWindowSubclass(hwnd, Some(hotkey_edit_subclass), HOTKEY_SUBCLASS_ID) };
        return unsafe { DefSubclassProc(hwnd, msg, wp, lp) };
    }
    let parent = ui_lock().lock().unwrap().config.hwnd;
    match msg {
        WM_GETDLGCODE => {
            let msg_ptr = lp as *const MSG;
            if !msg_ptr.is_null() {
                let m = unsafe { *msg_ptr };
                if m.message == WM_KEYDOWN && m.wParam == usize::from(VK_TAB) {
                    return 0;
                }
            }
            return DLGC_WANTALLKEYS as LRESULT;
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let vk = wp as u16;
            if SwitchHotkey::is_modifier_vk(i32::from(vk)) || vk == VK_PACKET || vk == VK_TAB {
                return 0;
            }
            let new_vk = if matches!(vk, VK_BACK | VK_DELETE | VK_ESCAPE) {
                0
            } else if (1..=0xFE).contains(&vk) {
                u32::from(vk)
            } else {
                return 0;
            };
            ui_lock().lock().unwrap().hotkey_key_vk = new_vk;
            set_window_text(hwnd, &SwitchHotkey::vk_to_label(new_vk));
            if !parent.is_null() {
                unsafe { apply_config_from_hwnd(parent) };
            }
            return 0;
        }
        WM_CHAR | WM_SYSCHAR | WM_DEADCHAR | WM_SYSDEADCHAR | WM_PASTE | WM_CUT => return 0,
        _ => {}
    }
    unsafe { DefSubclassProc(hwnd, msg, wp, lp) }
}

unsafe fn apply_config_from_hwnd(hwnd: HWND) {
    let mut pref = hooks::get_pref_snapshot();
    let cs_sel = unsafe { SendMessageW(get_dlg_item(hwnd, IDC_CODETABLE), CB_GETCURSEL, 0, 0) } as usize;
    if let Some(&(cid, _)) = TYPING_CHARSETS.get(cs_sel) {
        pref.code_table = cid as i32;
    }
    let im_sel = unsafe { SendMessageW(get_dlg_item(hwnd, IDC_INPUTMETHOD), CB_GETCURSEL, 0, 0) } as usize;
    if let Some(&(mid, _)) = INPUT_METHODS.get(im_sel) {
        pref.input_method = mid as i32;
    }
    let key_vk = ui_lock().lock().unwrap().hotkey_key_vk;
    pref.switch_hotkey = SwitchHotkey {
        ctrl: unsafe { get_chk(hwnd, IDC_SW_CTRL) },
        shift: unsafe { get_chk(hwnd, IDC_SW_SHIFT) },
        alt: unsafe { get_chk(hwnd, IDC_SW_ALT) },
        win: unsafe { get_chk(hwnd, IDC_SW_WIN) },
        key_vk,
    };
    pref.switch_hotkey.validate();
    pref.free_marking = unsafe { get_chk(hwnd, IDC_FREE_MARKING) };
    pref.modern_style = unsafe { get_chk(hwnd, IDC_MODERN_STYLE) };
    pref.use_unicode_clipboard = unsafe { get_chk(hwnd, IDC_UNI_CLIP) };
    pref.spell_check_enabled = unsafe { get_chk(hwnd, IDC_SPELL_CHECK) };
    pref.auto_non_vn_restore = unsafe { get_chk(hwnd, IDC_AUTO_RESTORE) };
    pref.notification = unsafe { get_chk(hwnd, IDC_NOTIFICATION) };
    pref.notification_on_convert = unsafe { get_chk(hwnd, IDC_NOTIF_CONVERT) };
    pref.sound_on_switch = unsafe { get_chk(hwnd, IDC_SOUND_SWITCH) };
    pref.sound_on_convert = unsafe { get_chk(hwnd, IDC_SOUND_CONVERT) };
    pref.sound_on_startup = unsafe { get_chk(hwnd, IDC_SOUND_STARTUP) };
    pref.macro_enabled = unsafe { get_chk(hwnd, IDC_MACRO_EN) };
    pref.always_macro = unsafe { get_chk(hwnd, IDC_ALWAYS_MACRO) };
    pref.show_dlg = unsafe { get_chk(hwnd, IDC_SHOW_DLG) };
    pref.auto_start = unsafe { get_chk(hwnd, IDC_AUTO_START) };
    pref.run_as_admin = unsafe { get_chk(hwnd, IDC_RUN_AS_ADMIN) };
    pref.per_app_mode = unsafe { get_chk(hwnd, IDC_PER_APP) };
    pref.viet_gui = unsafe { get_chk(hwnd, IDC_VIET_GUI) };

    hooks::update_pref(&pref);
    save_config(&pref);
}

fn prompt_admin_restart(hwnd: HWND, vi: bool) -> bool {
    let prompt = if vi {
        "NeoUnikey cần khởi động lại để chạy với quyền admin. Khởi động lại ngay?"
    } else {
        "NeoUnikey needs to restart to run as admin. Restart now?"
    };
    if msg_box(hwnd, prompt, "NeoUnikey", MB_YESNO | MB_ICONQUESTION) == IDYES {
        let parent = ui_lock().lock().unwrap().hwnd_main_parent;
        admin::request_relaunch_via_task();
        unsafe { DestroyWindow(hwnd) };
        if !parent.is_null() {
            unsafe { PostMessageW(parent, WM_CLOSE, 0, 0) };
        }
        return true;
    }
    false
}

fn config_bottom_row_y(expanded: bool) -> i32 {
    if expanded {
        CONFIG_BOTTOM_ROW_Y_EXPANDED
    } else {
        CONFIG_BOTTOM_ROW_Y_CONTRACTED
    }
}

unsafe fn apply_config_expand_layout(hwnd: HWND, expanded: bool, dpi: u32) {
    let bottom_y = config_bottom_row_y(expanded);
    let bottom_hwnds: [HWND; CONFIG_BOTTOM_ROW_IDS.len()] =
        CONFIG_BOTTOM_ROW_IDS.map(|id| unsafe { get_dlg_item(hwnd, id) });
    let (expanded_ctrls, bottom_ctrls) = {
        let mut ui = ui_lock().lock().unwrap();
        let expanded_ctrls = ui.config_expanded_ctrls.clone();
        let mut bottom_ctrls = Vec::with_capacity(CONFIG_BOTTOM_ROW_IDS.len());
        for c in &mut ui.config.ctrls {
            if !c.hwnd.is_null() && bottom_hwnds.contains(&c.hwnd) {
                c.y = bottom_y;
                bottom_ctrls.push(*c);
            }
        }
        (expanded_ctrls, bottom_ctrls)
    };
    let move_bottom = || unsafe {
        for c in &bottom_ctrls {
            if !c.hwnd.is_null() && IsWindow(c.hwnd) != 0 {
                SetWindowPos(
                    c.hwnd,
                    ptr::null_mut(),
                    scale_px(c.x, dpi),
                    scale_px(c.y, dpi),
                    scale_px(c.w, dpi),
                    scale_px(c.h, dpi),
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
        }
    };
    let set_expanded_visible = |show: bool| unsafe {
        let cmd = if show { SW_SHOW } else { SW_HIDE };
        for &h in &expanded_ctrls {
            if !h.is_null() && IsWindow(h) != 0 {
                ShowWindow(h, cmd);
            }
        }
    };
    if expanded {
        move_bottom();
        set_expanded_visible(true);
    } else {
        set_expanded_visible(false);
        move_bottom();
    }
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as WINDOW_STYLE;
        let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as WINDOW_EX_STYLE;
        let client_h = if expanded { CONFIG_H_EXPANDED } else { CONFIG_H_CONTRACTED };
        let (win_w, win_h) = window_size_for_client(style, ex_style, CONFIG_W, client_h, dpi);
        SetWindowPos(hwnd, ptr::null_mut(), 0, 0, win_w, win_h, SWP_NOMOVE | SWP_NOZORDER);
    }
}

fn expand_button_state(expanded: bool, vi: bool) -> (&'static str, char) {
    if expanded {
        (if vi { "Thu nhỏ" } else { "Contract" }, icons::CHEVRON_UP)
    } else {
        (if vi { "Mở rộng" } else { "Expand" }, icons::CHEVRON_DOWN)
    }
}

unsafe extern "system" fn config_wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if let Some(res) = unsafe { handle_common_dialog_msg(hwnd, DialogKind::Config, msg, wp, lp) } {
        return res;
    }
    match msg {
        WM_COMMAND => {
            let id = wp & 0xFFFF;
            let notif = ((wp >> 16) & 0xFFFF) as u32;
            match id {
                IDC_CLOSE => {
                    unsafe { apply_config_from_hwnd(hwnd) };
                    unsafe { DestroyWindow(hwnd) };
                    return 0;
                }
                IDC_EXIT => {
                    unsafe { apply_config_from_hwnd(hwnd) };
                    let parent = ui_lock().lock().unwrap().hwnd_main_parent;
                    unsafe { DestroyWindow(hwnd) };
                    if !parent.is_null() {
                        unsafe { PostMessageW(parent, WM_CLOSE, 0, 0) };
                    }
                    return 0;
                }
                IDC_EXPAND => {
                    let mut pref = hooks::get_pref_snapshot();
                    pref.dialog_expanded = !pref.dialog_expanded;
                    let expanded = pref.dialog_expanded;
                    let vi = pref.viet_gui;
                    hooks::update_pref(&pref);
                    save_config(&pref);
                    let dpi = window_dpi(hwnd);
                    let (expand_label, expand_icon) = expand_button_state(expanded, vi);
                    let expand_btn = unsafe {
                        apply_config_expand_layout(hwnd, expanded, dpi);
                        let btn = get_dlg_item(hwnd, IDC_EXPAND);
                        set_window_text(btn, expand_label);
                        btn
                    };
                    update_button_icon(DialogKind::Config, expand_btn, expand_icon, dpi);
                    return 0;
                }
                IDC_CODETABLE | IDC_INPUTMETHOD if notif == CBN_SELCHANGE => {
                    unsafe { apply_config_from_hwnd(hwnd) };
                    let im_idx = unsafe { SendMessageW(get_dlg_item(hwnd, IDC_INPUTMETHOD), CB_GETCURSEL, 0, 0) } as usize;
                    let is_user = INPUT_METHODS.get(im_idx).map(|&(m, _)| m == InputMethodId::UserDefined).unwrap_or(false);
                    unsafe { EnableWindow(get_dlg_item(hwnd, IDC_KEYMAP_BTN), i32::from(is_user)) };
                    return 0;
                }
                IDC_SPELL_CHECK => {
                    let en = unsafe { get_chk(hwnd, IDC_SPELL_CHECK) };
                    unsafe { EnableWindow(get_dlg_item(hwnd, IDC_AUTO_RESTORE), i32::from(en)) };
                    unsafe { apply_config_from_hwnd(hwnd) };
                    return 0;
                }
                IDC_MACRO_EN => {
                    let en = unsafe { get_chk(hwnd, IDC_MACRO_EN) };
                    unsafe { EnableWindow(get_dlg_item(hwnd, IDC_ALWAYS_MACRO), i32::from(en)) };
                    unsafe { apply_config_from_hwnd(hwnd) };
                    return 0;
                }
                IDC_KEYMAP_BTN => {
                    show_keymap_dialog();
                    return 0;
                }
                IDC_MACRO_BTN => {
                    show_macro_dialog();
                    return 0;
                }
                IDC_QUIRK_BTN => {
                    show_quirk_dialog();
                    return 0;
                }
                IDC_ABOUT => {
                    show_about_dialog();
                    return 0;
                }
                IDC_TOOLKIT_BTN => {
                    show_toolkit_dialog();
                    return 0;
                }
                IDC_HELP => {
                    let op = to_wide("open");
                    let url = to_wide("https://www.unikey.org/support/ukmanual.html");
                    unsafe { ShellExecuteW(hwnd, op.as_ptr(), url.as_ptr(), ptr::null(), ptr::null(), SW_SHOWNORMAL) };
                    return 0;
                }
                IDC_DEFAULT => {
                    let prev = hooks::get_pref_snapshot();
                    let mut def = UserPref::default();
                    let vi = prev.viet_gui;
                    let mut need_restart_prompt = false;
                    if def.run_as_admin && !prev.run_as_admin {
                        match admin::enable_admin_task(hwnd) {
                            AdminOpResult::Ok => {
                                need_restart_prompt = !admin::is_elevated();
                            }
                            AdminOpResult::Cancelled => {
                                def.run_as_admin = false;
                            }
                            AdminOpResult::Failed(e) => {
                                def.run_as_admin = false;
                                let prefix = if vi {
                                    "Không thể cấu hình tác vụ admin trong Task Scheduler:"
                                } else {
                                    "Failed to configure admin task in Task Scheduler:"
                                };
                                msg_box(hwnd, &format!("{prefix}\n{e}"), if vi { "Lỗi" } else { "Error" }, MB_ICONERROR);
                            }
                        }
                    } else if !def.run_as_admin && prev.run_as_admin {
                        match admin::disable_admin_task(hwnd) {
                            AdminOpResult::Ok => {}
                            AdminOpResult::Cancelled => {
                                def.run_as_admin = true;
                            }
                            AdminOpResult::Failed(e) => {
                                def.run_as_admin = true;
                                msg_box(hwnd, &e, if vi { "Lỗi" } else { "Error" }, MB_ICONERROR);
                            }
                        }
                    }
                    let def_vi = def.viet_gui;
                    hooks::update_pref(&def);
                    save_config(&def);
                    reset_toolkit_dialog(&def);
                    reset_quirk_editor(&def.quirk_processes);
                    reset_macro_editor(def.auto_upcase_macro);
                    if need_restart_prompt && prompt_admin_restart(hwnd, vi) {
                        return 0;
                    }
                    unsafe { DestroyWindow(hwnd) };
                    show_config_dialog();
                    if def_vi != vi {
                        refresh_all_dialog_languages(def_vi);
                    }
                    return 0;
                }
                IDC_RUN_AS_ADMIN => {
                    let want = unsafe { get_chk(hwnd, IDC_RUN_AS_ADMIN) };
                    let prev = hooks::get_pref_snapshot();
                    if want == prev.run_as_admin {
                        return 0;
                    }
                    let vi = prev.viet_gui;
                    let res = if want {
                        admin::enable_admin_task(hwnd)
                    } else {
                        admin::disable_admin_task(hwnd)
                    };
                    match res {
                        AdminOpResult::Ok => {
                            unsafe { apply_config_from_hwnd(hwnd) };
                            if want && !admin::is_elevated() && prompt_admin_restart(hwnd, vi) {
                                return 0;
                            }
                        }
                        AdminOpResult::Cancelled => {
                            unsafe { set_chk(hwnd, IDC_RUN_AS_ADMIN, !want) };
                        }
                        AdminOpResult::Failed(e) => {
                            unsafe { set_chk(hwnd, IDC_RUN_AS_ADMIN, !want) };
                            let prefix = if vi {
                                "Không thể cấu hình tác vụ admin trong Task Scheduler:"
                            } else {
                                "Failed to configure admin task in Task Scheduler:"
                            };
                            msg_box(hwnd, &format!("{prefix}\n{e}"), if vi { "Lỗi" } else { "Error" }, MB_ICONERROR);
                        }
                    }
                    return 0;
                }
                IDC_VIET_GUI => {
                    unsafe { apply_config_from_hwnd(hwnd) };
                    let vi = hooks::get_pref_snapshot().viet_gui;
                    refresh_all_dialog_languages(vi);
                    return 0;
                }
                IDC_SW_CTRL | IDC_SW_SHIFT | IDC_SW_ALT | IDC_SW_WIN
                | IDC_FREE_MARKING | IDC_MODERN_STYLE
                | IDC_UNI_CLIP | IDC_AUTO_RESTORE | IDC_NOTIFICATION | IDC_NOTIF_CONVERT
                | IDC_SOUND_SWITCH | IDC_SOUND_CONVERT | IDC_SOUND_STARTUP
                | IDC_ALWAYS_MACRO | IDC_SHOW_DLG | IDC_AUTO_START | IDC_PER_APP => {
                    unsafe { apply_config_from_hwnd(hwnd) };
                    return 0;
                }
                _ => {}
            }
        }
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

// ============================================================================
// Toolkit Converter Dialog
// ============================================================================

pub fn show_toolkit_dialog() {
    open_dialog(DialogKind::Toolkit, |hwnd, cb, pref| {
        unsafe {
        cb.add_tr("BUTTON", "Bảng mã", "Character set", BS_GROUPBOX as WINDOW_STYLE, 0, 12, 10, 260, 122, 0);
        cb.add_tr("STATIC", "Nguồn:", "Source:", SS_LEFT, 0, 22, 34, 68, 20, 0);
        let cb_src = cb.add("COMBOBOX", "", CBS_DROPDOWNLIST as WINDOW_STYLE | WS_VSCROLL | WS_TABSTOP, 0, 96, 30, 166, 200, IDC_TK_SRC);
        for &(_, name) in INPUT_CHARSETS {
            cb_add(cb_src, name);
        }
        SendMessageW(cb_src, CB_SETCURSEL, pref.in_conv_charset.max(0) as usize, 0);

        cb.add_tr("STATIC", "Đích:", "Destination:", SS_LEFT, 0, 22, 62, 68, 20, 0);
        let cb_dst = cb.add("COMBOBOX", "", CBS_DROPDOWNLIST as WINDOW_STYLE | WS_VSCROLL | WS_TABSTOP, 0, 96, 58, 166, 200, IDC_TK_DST);
        for &(_, name) in OUTPUT_CHARSETS {
            cb_add(cb_dst, name);
        }
        SendMessageW(cb_dst, CB_SETCURSEL, pref.out_conv_charset.max(0) as usize, 0);
        cb.add_with_icon_tr("BUTTON", "Đảo bảng mã", "Swap charset", BS_PUSHBUTTON as WINDOW_STYLE | WS_TABSTOP, 0, 96, 92, 118, 26, IDC_TK_SWAP, icons::SWITCH);

        cb.add_tr("BUTTON", "Lựa chọn", "Options", BS_GROUPBOX as WINDOW_STYLE, 0, 282, 10, 174, 122, 0);
        cb.add_tr("BUTTON", "Sang chữ hoa", "To upper case", BS_AUTOCHECKBOX as WINDOW_STYLE | WS_TABSTOP, 0, 294, 30, 154, 18, IDC_TK_UPPER);
        cb.add_tr("BUTTON", "Sang chữ thường", "To lower case", BS_AUTOCHECKBOX as WINDOW_STYLE | WS_TABSTOP, 0, 294, 50, 154, 18, IDC_TK_LOWER);
        cb.add_tr("BUTTON", "Loại bỏ dấu", "Remove tone marks", BS_AUTOCHECKBOX as WINDOW_STYLE | WS_TABSTOP, 0, 294, 70, 154, 18, IDC_TK_NOTONE);
        cb.add_tr("BUTTON", "Không dùng rich text", "Do not use rich text", BS_AUTOCHECKBOX as WINDOW_STYLE | WS_TABSTOP, 0, 294, 90, 154, 18, IDC_TK_NORTF);
        cb.add_tr("BUTTON", "Dùng ít font nhất", "Use minimal font set", BS_AUTOCHECKBOX as WINDOW_STYLE | WS_TABSTOP, 0, 294, 110, 154, 18, IDC_TK_MINFONT);

        cb.add_tr("BUTTON", "Chuyển mã clipboard", "Convert clipboard", BS_AUTOCHECKBOX as WINDOW_STYLE | WS_TABSTOP, 0, 14, 142, 200, 22, IDC_TK_CLIP);
        set_chk(hwnd, IDC_TK_CLIP, pref.clipboard_convert);

        cb.add_tr("BUTTON", "Tệp tin", "File", BS_GROUPBOX as WINDOW_STYLE, 0, 12, 172, 444, 100, 0);
        cb.add_tr("STATIC", "Nguồn:", "Input:", SS_LEFT, 0, 22, 198, 52, 20, 0);
        cb.add("EDIT", "", ES_AUTOHSCROLL as WINDOW_STYLE | WS_TABSTOP, WS_EX_CLIENTEDGE, 78, 194, 316, 22, IDC_TK_IN_EDIT);
        cb.add_icon_only(icons::FOLDER_OPEN, BS_PUSHBUTTON as WINDOW_STYLE | WS_TABSTOP, 400, 193, 44, 24, IDC_TK_IN_BROWSE);

        cb.add_tr("STATIC", "Đích:", "Output:", SS_LEFT, 0, 22, 228, 52, 20, 0);
        cb.add("EDIT", "", ES_AUTOHSCROLL as WINDOW_STYLE | WS_TABSTOP, WS_EX_CLIENTEDGE, 78, 224, 316, 22, IDC_TK_OUT_EDIT);
        cb.add_icon_only(icons::FOLDER_OPEN, BS_PUSHBUTTON as WINDOW_STYLE | WS_TABSTOP, 400, 223, 44, 24, IDC_TK_OUT_BROWSE);
        cb.add_tr("STATIC", "Chỉ hỗ trợ văn bản thuần và định dạng Rich Text", "Only plain text and Rich Text Format are supported", SS_LEFT, 0, 78, 250, 366, 18, 0);

        cb.add_with_icon_tr("BUTTON", "Chuyển mã", "Convert", BS_DEFPUSHBUTTON as WINDOW_STYLE | WS_TABSTOP, 0, 12, 286, 110, 28, IDC_TK_CONVERT, icons::SYNC);
        cb.add_with_icon_tr("BUTTON", "Đóng", "Close", BS_PUSHBUTTON as WINDOW_STYLE | WS_TABSTOP, 0, 366, 286, 90, 28, IDC_CANCEL, icons::CANCEL);

        set_toolkit_file_controls_enabled(hwnd, !pref.clipboard_convert);
        }
        ui_lock().lock().unwrap().tk_swap_to_composite = false;
    });
}

unsafe fn set_toolkit_file_controls_enabled(hwnd: HWND, enabled: bool) {
    let en = i32::from(enabled);
    for cid in [IDC_TK_IN_EDIT, IDC_TK_IN_BROWSE, IDC_TK_OUT_EDIT, IDC_TK_OUT_BROWSE] {
        unsafe { EnableWindow(get_dlg_item(hwnd, cid), en) };
    }
}

fn reset_toolkit_dialog(pref: &UserPref) {
    let toolkit_hwnd = {
        let mut ui = ui_lock().lock().unwrap();
        ui.tk_swap_to_composite = false;
        ui.toolkit.hwnd
    };
    if !toolkit_hwnd.is_null() && unsafe { IsWindow(toolkit_hwnd) != 0 } {
        unsafe {
            SendMessageW(
                get_dlg_item(toolkit_hwnd, IDC_TK_SRC),
                CB_SETCURSEL,
                pref.in_conv_charset.max(0) as usize,
                0,
            );
            SendMessageW(
                get_dlg_item(toolkit_hwnd, IDC_TK_DST),
                CB_SETCURSEL,
                pref.out_conv_charset.max(0) as usize,
                0,
            );
            set_chk(toolkit_hwnd, IDC_TK_CLIP, pref.clipboard_convert);
            set_toolkit_file_controls_enabled(toolkit_hwnd, !pref.clipboard_convert);
        }
    }
}

unsafe extern "system" fn toolkit_wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if let Some(res) = unsafe { handle_common_dialog_msg(hwnd, DialogKind::Toolkit, msg, wp, lp) } {
        return res;
    }
    match msg {
        WM_COMMAND => {
            let id = wp & 0xFFFF;
            let notif = ((wp >> 16) & 0xFFFF) as u32;
            match id {
                IDC_TK_SRC | IDC_TK_DST if notif == CBN_SELCHANGE => {
                    ui_lock().lock().unwrap().tk_swap_to_composite = false;
                    return 0;
                }
                IDC_TK_CLIP => {
                    let clip = unsafe { get_chk(hwnd, IDC_TK_CLIP) };
                    unsafe { set_toolkit_file_controls_enabled(hwnd, !clip) };
                    return 0;
                }
                IDC_TK_UPPER => {
                    if unsafe { get_chk(hwnd, IDC_TK_UPPER) } {
                        unsafe { set_chk(hwnd, IDC_TK_LOWER, false) };
                    }
                    return 0;
                }
                IDC_TK_LOWER => {
                    if unsafe { get_chk(hwnd, IDC_TK_LOWER) } {
                        unsafe { set_chk(hwnd, IDC_TK_UPPER, false) };
                    }
                    return 0;
                }
                IDC_TK_NORTF => {
                    let no_rtf = unsafe { get_chk(hwnd, IDC_TK_NORTF) };
                    unsafe { EnableWindow(get_dlg_item(hwnd, IDC_TK_MINFONT), i32::from(!no_rtf)) };
                    return 0;
                }
                IDC_TK_SWAP => {
                    let s = unsafe { SendMessageW(get_dlg_item(hwnd, IDC_TK_SRC), CB_GETCURSEL, 0, 0) } as usize;
                    let d = unsafe { SendMessageW(get_dlg_item(hwnd, IDC_TK_DST), CB_GETCURSEL, 0, 0) } as usize;
                    let prefer_comp = ui_lock().lock().unwrap().tk_swap_to_composite;
                    if let Some((new_s, new_d, next_prefer_comp)) = swap_charset_indices(s, d, prefer_comp) {
                        ui_lock().lock().unwrap().tk_swap_to_composite = next_prefer_comp;
                        unsafe { SendMessageW(get_dlg_item(hwnd, IDC_TK_SRC), CB_SETCURSEL, new_s, 0) };
                        unsafe { SendMessageW(get_dlg_item(hwnd, IDC_TK_DST), CB_SETCURSEL, new_d, 0) };
                    }
                    return 0;
                }
                IDC_TK_IN_BROWSE => {
                    let vi = ui_vi();
                    if let Some(path) = open_file_dialog(
                        hwnd,
                        if vi { "Chọn tệp nguồn" } else { "Select input file" },
                        &toolkit_file_filters(vi),
                    ) {
                        unsafe { set_window_text(get_dlg_item(hwnd, IDC_TK_IN_EDIT), &path) };
                    }
                    return 0;
                }
                IDC_TK_OUT_BROWSE => {
                    let vi = ui_vi();
                    if let Some(path) = save_file_dialog(
                        hwnd,
                        if vi { "Chọn tệp đích" } else { "Select output file" },
                        "txt",
                        &toolkit_file_filters(vi),
                    ) {
                        unsafe { set_window_text(get_dlg_item(hwnd, IDC_TK_OUT_EDIT), &path) };
                    }
                    return 0;
                }
                IDC_TK_CONVERT => {
                    let vi = ui_vi();
                    let s = unsafe { SendMessageW(get_dlg_item(hwnd, IDC_TK_SRC), CB_GETCURSEL, 0, 0) } as usize;
                    let d = unsafe { SendMessageW(get_dlg_item(hwnd, IDC_TK_DST), CB_GETCURSEL, 0, 0) } as usize;
                    let (Some(&(in_cs, _)), Some(&(out_cs, _))) = (INPUT_CHARSETS.get(s), OUTPUT_CHARSETS.get(d)) else {
                        msg_box(
                            hwnd,
                            if vi { "Bạn phải chọn bảng mã nguồn và bảng mã đích" } else { "You must specify input and output charsets" },
                            if vi { "Thao tác không hợp lệ" } else { "Invalid operation" },
                            MB_ICONWARNING,
                        );
                        return 0;
                    };
                    let opts = ConvertOptions {
                        viqr_esc: false,
                        smart_viqr: true,
                        to_upper: unsafe { get_chk(hwnd, IDC_TK_UPPER) },
                        to_lower: unsafe { get_chk(hwnd, IDC_TK_LOWER) },
                        remove_tone: unsafe { get_chk(hwnd, IDC_TK_NOTONE) },
                        no_rich_text: unsafe { get_chk(hwnd, IDC_TK_NORTF) },
                        min_font_set: unsafe { get_chk(hwnd, IDC_TK_MINFONT) },
                    };
                    let mut pref = hooks::get_pref_snapshot();
                    pref.in_conv_charset = s as i32;
                    pref.out_conv_charset = d as i32;
                    pref.clipboard_convert = unsafe { get_chk(hwnd, IDC_TK_CLIP) };
                    hooks::update_pref(&pref);
                    save_config(&pref);

                    let err_cap = if vi { "Lỗi" } else { "Error" };
                    let ok_msg = if vi { "Chuyển mã thành công" } else { "Successfully converted" };
                    let ok_cap = if vi { "Kết quả" } else { "Result" };
                    let invalid_cap = if vi { "Thao tác không hợp lệ" } else { "Invalid operation" };
                    if pref.clipboard_convert {
                        match convert_clipboard(hwnd, in_cs, out_cs, opts) {
                            Ok(()) => msg_box(hwnd, ok_msg, ok_cap, MB_ICONINFORMATION),
                            Err(e) => msg_box(hwnd, e.message(vi), err_cap, MB_ICONERROR),
                        };
                    } else {
                        let in_p = unsafe { get_window_text(get_dlg_item(hwnd, IDC_TK_IN_EDIT)) };
                        let out_p = unsafe { get_window_text(get_dlg_item(hwnd, IDC_TK_OUT_EDIT)) };
                        if in_p.is_empty() {
                            msg_box(
                                hwnd,
                                if vi { "Bạn phải chọn tệp nguồn" } else { "You must provide an input file" },
                                invalid_cap,
                                MB_ICONWARNING,
                            );
                            return 0;
                        }
                        if out_p.is_empty() {
                            msg_box(
                                hwnd,
                                if vi { "Bạn phải chọn tệp đích" } else { "You must provide an output file" },
                                invalid_cap,
                                MB_ICONWARNING,
                            );
                            return 0;
                        }
                        let is_rtf = !opts.no_rich_text && in_p.to_ascii_uppercase().ends_with(".RTF");
                        let res = if is_rtf {
                            convert_rtf_file(in_cs, out_cs, Path::new(&in_p), Path::new(&out_p), opts)
                        } else {
                            convert_file(in_cs, out_cs, Path::new(&in_p), Path::new(&out_p), opts)
                        };
                        match res {
                            Ok(()) => msg_box(hwnd, ok_msg, ok_cap, MB_ICONINFORMATION),
                            Err(e) => msg_box(hwnd, e.message_localized(vi), err_cap, MB_ICONERROR),
                        };
                    }
                    return 0;
                }
                _ => {}
            }
        }
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

// ============================================================================
// Macro Editor Dialog
// ============================================================================

pub fn show_macro_dialog() {
    open_dialog(DialogKind::Macro, |hwnd, cb, pref| {
        let mut mt = MacroTable::new();
        let _ = mt.load_from_file(&default_macro_path());
        ui_lock().lock().unwrap().macro_edit = mt;
        unsafe {
        cb.add_tr("STATIC", "Thay thế:", "Replace:", SS_LEFT, 0, 12, 10, 80, 18, 0);
        cb.add_tr("STATIC", "Bằng:  (Unicode)", "With:  (Unicode)", SS_LEFT, 0, 104, 10, 260, 18, 0);
        let mc_key = cb.add("EDIT", "", ES_AUTOHSCROLL as WINDOW_STYLE | WS_TABSTOP, WS_EX_CLIENTEDGE, 12, 30, 84, 22, IDC_MC_KEY);
        let mc_val = cb.add("EDIT", "", ES_AUTOHSCROLL as WINDOW_STYLE | WS_TABSTOP, WS_EX_CLIENTEDGE, 104, 30, 290, 22, IDC_MC_VAL);
        if !mc_key.is_null() {
            SetWindowSubclass(mc_key, Some(enter_to_command_subclass), ENTER_ADD_SUBCLASS_ID, IDC_MC_ADD);
        }
        if !mc_val.is_null() {
            SetWindowSubclass(mc_val, Some(enter_to_command_subclass), ENTER_ADD_SUBCLASS_ID, IDC_MC_ADD);
        }

        cb.add("LISTBOX", "", LBS_NOTIFY as WINDOW_STYLE | LBS_USETABSTOPS as WINDOW_STYLE | LBS_NOINTEGRALHEIGHT as WINDOW_STYLE | WS_VSCROLL | WS_TABSTOP, WS_EX_CLIENTEDGE, 12, 60, 382, 190, IDC_MC_LIST);

        cb.add_with_icon("BUTTON", "OK", BS_DEFPUSHBUTTON as WINDOW_STYLE | WS_TABSTOP, 0, 406, 16, 94, 26, IDC_CLOSE, icons::CHECK_MARK);
        cb.add_with_icon_tr("BUTTON", "Hủy", "Cancel", BS_PUSHBUTTON as WINDOW_STYLE | WS_TABSTOP, 0, 406, 48, 94, 26, IDC_CANCEL, icons::CANCEL);
        cb.add_with_icon_tr("BUTTON", "Mở tệp...", "Load file...", BS_PUSHBUTTON as WINDOW_STYLE | WS_TABSTOP, 0, 406, 94, 94, 26, IDC_MC_LOAD_FILE, icons::FOLDER_OPEN);
        cb.add_with_icon_tr("BUTTON", "Lưu tệp...", "Save as...", BS_PUSHBUTTON as WINDOW_STYLE | WS_TABSTOP, 0, 406, 128, 94, 26, IDC_MC_SAVE_FILE, icons::SAVE);
        cb.add_with_icon_tr("BUTTON", "Thêm", "Add", BS_PUSHBUTTON as WINDOW_STYLE | WS_TABSTOP, 0, 406, 190, 94, 26, IDC_MC_ADD, icons::ADD);
        cb.add_with_icon_tr("BUTTON", "Xóa", "Delete", BS_PUSHBUTTON as WINDOW_STYLE | WS_TABSTOP, 0, 406, 224, 94, 26, IDC_MC_DEL, icons::DELETE);

        cb.add_tr("BUTTON", "Tự động viết hoa theo chữ gõ tắt", "Auto upcase according to case of macro", BS_AUTOCHECKBOX as WINDOW_STYLE | WS_TABSTOP, 0, 12, 258, 440, 20, IDC_MC_AUTOUP);
        set_chk(hwnd, IDC_MC_AUTOUP, pref.auto_upcase_macro);
        refresh_macro_list(hwnd);
        }
    });
}

unsafe fn refresh_macro_list(hwnd: HWND) {
    let lb = unsafe { get_dlg_item(hwnd, IDC_MC_LIST) };
    unsafe { SendMessageW(lb, LB_RESETCONTENT, 0, 0) };
    let ui = ui_lock().lock().unwrap();
    for item in ui.macro_edit.items() {
        let (k, v) = MacroTable::item_as_utf8(item);
        unsafe { lb_add(lb, &format!("{k}\t{v}")) };
    }
}

fn reset_macro_editor(auto_upcase: bool) {
    let macro_hwnd = ui_lock().lock().unwrap().macro_dlg.hwnd;
    if !macro_hwnd.is_null() && unsafe { IsWindow(macro_hwnd) != 0 } {
        unsafe { set_chk(macro_hwnd, IDC_MC_AUTOUP, auto_upcase) };
    }
}

unsafe extern "system" fn macro_wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if let Some(res) = unsafe { handle_common_dialog_msg(hwnd, DialogKind::Macro, msg, wp, lp) } {
        return res;
    }
    match msg {
        WM_COMMAND => {
            let id = wp & 0xFFFF;
            let notif = ((wp >> 16) & 0xFFFF) as u32;
            match id {
                IDC_MC_ADD => {
                    let k = unsafe { get_window_text(get_dlg_item(hwnd, IDC_MC_KEY)) };
                    let v = unsafe { get_window_text(get_dlg_item(hwnd, IDC_MC_VAL)) };
                    if !k.trim().is_empty() {
                        ui_lock().lock().unwrap().macro_edit.add_from_strings(k.trim(), &v);
                        unsafe {
                            refresh_macro_list(hwnd);
                            set_window_text(get_dlg_item(hwnd, IDC_MC_KEY), "");
                            set_window_text(get_dlg_item(hwnd, IDC_MC_VAL), "");
                        }
                    }
                    return 0;
                }
                IDC_MC_DEL => {
                    let sel = unsafe { SendMessageW(get_dlg_item(hwnd, IDC_MC_LIST), LB_GETCURSEL, 0, 0) };
                    if sel >= 0 {
                        ui_lock().lock().unwrap().macro_edit.remove_index(sel as usize);
                        unsafe { refresh_macro_list(hwnd) };
                    }
                    return 0;
                }
                IDC_MC_LIST if notif == LBN_SELCHANGE => {
                    let sel = unsafe { SendMessageW(get_dlg_item(hwnd, IDC_MC_LIST), LB_GETCURSEL, 0, 0) };
                    if sel >= 0 {
                        let pair = ui_lock()
                            .lock()
                            .unwrap()
                            .macro_edit
                            .items()
                            .get(sel as usize)
                            .map(MacroTable::item_as_utf8);
                        if let Some((k, v)) = pair {
                            unsafe {
                                set_window_text(get_dlg_item(hwnd, IDC_MC_KEY), &k);
                                set_window_text(get_dlg_item(hwnd, IDC_MC_VAL), &v);
                            }
                        }
                    }
                    return 0;
                }
                IDC_MC_LOAD_FILE => {
                    let vi = ui_vi();
                    if let Some(p) = open_file_dialog(
                        hwnd,
                        if vi { "Mở tệp gõ tắt" } else { "Load macro file" },
                        &text_file_filters(vi),
                    ) {
                        let mut mt = MacroTable::new();
                        match mt.load_from_file(Path::new(&p)) {
                            Ok(()) => {
                                ui_lock().lock().unwrap().macro_edit = mt;
                                unsafe { refresh_macro_list(hwnd) };
                            }
                            Err(e) => {
                                msg_box(hwnd, &e, if vi { "Lỗi" } else { "Error" }, MB_ICONERROR);
                            }
                        }
                    }
                    return 0;
                }
                IDC_MC_SAVE_FILE => {
                    let vi = ui_vi();
                    if let Some(p) = save_file_dialog(
                        hwnd,
                        if vi { "Lưu tệp gõ tắt" } else { "Save macro file" },
                        "txt",
                        &text_file_filters(vi),
                    ) {
                        let mt = ui_lock().lock().unwrap().macro_edit.clone();
                        match mt.save_to_file(Path::new(&p)) {
                            Ok(()) => {
                                let msg = if vi {
                                    format!("Đã lưu thành công vào tệp {p}")
                                } else {
                                    format!("Successfully saved to file {p}")
                                };
                                msg_box(hwnd, &msg, if vi { "Thông báo" } else { "Information" }, MB_ICONINFORMATION);
                            }
                            Err(e) => {
                                msg_box(hwnd, &e, if vi { "Lỗi" } else { "Error" }, MB_ICONERROR);
                            }
                        }
                    }
                    return 0;
                }
                IDC_CLOSE => {
                    let auto_up = unsafe { get_chk(hwnd, IDC_MC_AUTOUP) };
                    let mt = ui_lock().lock().unwrap().macro_edit.clone();
                    let p = default_macro_path();
                    let vi = ui_vi();
                    if let Err(e) = mt.save_to_file(&p) {
                        msg_box(hwnd, &e, if vi { "Lỗi" } else { "Error" }, MB_ICONERROR);
                        return 0;
                    }
                    let mut pref = hooks::get_pref_snapshot();
                    pref.auto_upcase_macro = auto_up;
                    hooks::update_pref(&pref);
                    hooks::reload_macros(&p);
                    save_config(&pref);
                    unsafe { DestroyWindow(hwnd) };
                    return 0;
                }
                _ => {}
            }
        }
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

// ============================================================================
// Autocomplete Fix Process List Dialog
// ============================================================================

pub fn show_quirk_dialog() {
    open_dialog(DialogKind::Quirk, |hwnd, cb, pref| {
        ui_lock().lock().unwrap().quirk_edit = normalize_quirk_processes(&pref.quirk_processes);
        unsafe {
        cb.add_tr(
            "STATIC",
            "Tên tiến trình (.exe) cần áp dụng sửa lỗi tự hoàn thành:",
            "Process names (.exe) using the autocomplete fix:",
            SS_LEFT,
            0,
            12,
            10,
            340,
            18,
            0,
        );
        let qk_edit = cb.add(
            "EDIT",
            "",
            ES_AUTOHSCROLL as WINDOW_STYLE | WS_TABSTOP,
            WS_EX_CLIENTEDGE,
            12,
            30,
            292,
            22,
            IDC_QK_EDIT,
        );
        if !qk_edit.is_null() {
            SetWindowSubclass(qk_edit, Some(enter_to_command_subclass), ENTER_ADD_SUBCLASS_ID, IDC_QK_ADD);
        }
        cb.add_icon_only(
            icons::FOLDER_OPEN,
            BS_PUSHBUTTON as WINDOW_STYLE | WS_TABSTOP,
            310,
            29,
            42,
            24,
            IDC_QK_BROWSE,
        );
        cb.add(
            "LISTBOX",
            "",
            LBS_NOTIFY as WINDOW_STYLE
                | LBS_NOINTEGRALHEIGHT as WINDOW_STYLE
                | WS_VSCROLL
                | WS_TABSTOP,
            WS_EX_CLIENTEDGE,
            12,
            60,
            340,
            190,
            IDC_QK_LIST,
        );
        cb.add_tr(
            "STATIC",
            "Khớp theo tên tiến trình (không phân biệt hoa/thường, không chứa dấu phẩy).",
            "Matched case-insensitively by process name (commas are not allowed).",
            SS_LEFT,
            0,
            12,
            256,
            446,
            20,
            0,
        );

        cb.add_with_icon("BUTTON", "OK", BS_DEFPUSHBUTTON as WINDOW_STYLE | WS_TABSTOP, 0, 364, 16, 94, 26, IDC_CLOSE, icons::CHECK_MARK);
        cb.add_with_icon_tr("BUTTON", "Hủy", "Cancel", BS_PUSHBUTTON as WINDOW_STYLE | WS_TABSTOP, 0, 364, 48, 94, 26, IDC_CANCEL, icons::CANCEL);
        cb.add_with_icon_tr("BUTTON", "Thêm", "Add", BS_PUSHBUTTON as WINDOW_STYLE | WS_TABSTOP, 0, 364, 94, 94, 26, IDC_QK_ADD, icons::ADD);
        cb.add_with_icon_tr("BUTTON", "Xóa", "Delete", BS_PUSHBUTTON as WINDOW_STYLE | WS_TABSTOP, 0, 364, 128, 94, 26, IDC_QK_DEL, icons::DELETE);
        cb.add_with_icon_tr("BUTTON", "Mặc định", "Default", BS_PUSHBUTTON as WINDOW_STYLE | WS_TABSTOP, 0, 364, 190, 94, 26, IDC_QK_DEFAULT, icons::REFRESH);
        refresh_quirk_list(hwnd);
        }
    });
}

unsafe fn refresh_quirk_list(hwnd: HWND) {
    let lb = unsafe { get_dlg_item(hwnd, IDC_QK_LIST) };
    unsafe { SendMessageW(lb, LB_RESETCONTENT, 0, 0) };
    let ui = ui_lock().lock().unwrap();
    for exe in &ui.quirk_edit {
        unsafe { lb_add(lb, exe) };
    }
}

fn reset_quirk_editor(processes: &[String]) {
    let normalized = normalize_quirk_processes(processes);
    let quirk_hwnd = {
        let mut ui = ui_lock().lock().unwrap();
        ui.quirk_edit = normalized;
        ui.quirk.hwnd
    };
    if !quirk_hwnd.is_null() && unsafe { IsWindow(quirk_hwnd) != 0 } {
        unsafe {
            refresh_quirk_list(quirk_hwnd);
            set_window_text(get_dlg_item(quirk_hwnd, IDC_QK_EDIT), "");
        }
    }
}

unsafe extern "system" fn enter_to_command_subclass(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    uid: usize,
    ref_data: usize,
) -> LRESULT {
    if msg == WM_NCDESTROY {
        unsafe { RemoveWindowSubclass(hwnd, Some(enter_to_command_subclass), uid) };
        return unsafe { DefSubclassProc(hwnd, msg, wp, lp) };
    }
    match msg {
        WM_GETDLGCODE => {
            let msg_ptr = lp as *const MSG;
            if !msg_ptr.is_null() {
                let m = unsafe { *msg_ptr };
                if m.message == WM_KEYDOWN && m.wParam == usize::from(VK_RETURN) {
                    return unsafe { DefSubclassProc(hwnd, msg, wp, lp) }
                        | DLGC_WANTMESSAGE as LRESULT;
                }
            }
        }
        WM_KEYDOWN if wp == usize::from(VK_RETURN) => {
            // Ignore auto-repeat so holding Enter doesn't fire the command repeatedly.
            if (lp & (1 << 30)) == 0 {
                let parent = unsafe { GetParent(hwnd) };
                if !parent.is_null() {
                    unsafe { PostMessageW(parent, WM_COMMAND, ref_data, 0) };
                }
            }
            return 0;
        }
        WM_CHAR if wp == b'\r' as usize || wp == b'\n' as usize => return 0,
        _ => {}
    }
    unsafe { DefSubclassProc(hwnd, msg, wp, lp) }
}

unsafe extern "system" fn quirk_wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if let Some(res) = unsafe { handle_common_dialog_msg(hwnd, DialogKind::Quirk, msg, wp, lp) } {
        return res;
    }
    match msg {
        WM_COMMAND => {
            let id = wp & 0xFFFF;
            let notif = ((wp >> 16) & 0xFFFF) as u32;
            match id {
                IDC_QK_ADD => {
                    let raw = unsafe { get_window_text(get_dlg_item(hwnd, IDC_QK_EDIT)) };
                    let vi = hooks::get_pref_snapshot().viet_gui;
                    let Some(norm) = normalize_quirk_process(&raw) else {
                        let base = raw.trim().trim_matches('"').rsplit(['\\', '/']).next().unwrap_or("");
                        if base.contains(',') {
                            let msg = if vi {
                                "Tên tiến trình không được chứa dấu phẩy (,)."
                            } else {
                                "Process name cannot contain a comma (,)."
                            };
                            msg_box(hwnd, msg, if vi { "Lỗi" } else { "Invalid name" }, MB_ICONWARNING);
                        }
                        return 0;
                    };
                    let sel = {
                        let mut ui = ui_lock().lock().unwrap();
                        if let Some(pos) = ui.quirk_edit.iter().position(|e| e == &norm) {
                            pos
                        } else {
                            ui.quirk_edit.push(norm);
                            ui.quirk_edit.len() - 1
                        }
                    };
                    unsafe {
                        refresh_quirk_list(hwnd);
                        SendMessageW(get_dlg_item(hwnd, IDC_QK_LIST), LB_SETCURSEL, sel, 0);
                        set_window_text(get_dlg_item(hwnd, IDC_QK_EDIT), "");
                    }
                    return 0;
                }
                IDC_QK_BROWSE => {
                    let vi = hooks::get_pref_snapshot().viet_gui;
                    if let Some(p) = open_file_dialog(
                        hwnd,
                        if vi { "Chọn tệp thực thi" } else { "Select executable" },
                        &exe_file_filters(vi),
                    ) {
                        if let Some(norm) = normalize_quirk_process(&p) {
                            unsafe { set_window_text(get_dlg_item(hwnd, IDC_QK_EDIT), &norm) };
                        } else {
                            let msg = if vi {
                                "Tên tệp thực thi không hợp lệ (không được chứa dấu phẩy)."
                            } else {
                                "Invalid executable name (commas are not allowed)."
                            };
                            msg_box(hwnd, msg, if vi { "Lỗi" } else { "Invalid name" }, MB_ICONWARNING);
                        }
                    }
                    return 0;
                }
                IDC_QK_DEL => {
                    let sel = unsafe { SendMessageW(get_dlg_item(hwnd, IDC_QK_LIST), LB_GETCURSEL, 0, 0) };
                    if sel >= 0 {
                        let next_sel = {
                            let mut ui = ui_lock().lock().unwrap();
                            let i = sel as usize;
                            if i < ui.quirk_edit.len() {
                                ui.quirk_edit.remove(i);
                            }
                            if ui.quirk_edit.is_empty() {
                                None
                            } else {
                                Some(i.min(ui.quirk_edit.len() - 1))
                            }
                        };
                        unsafe {
                            refresh_quirk_list(hwnd);
                            if let Some(idx) = next_sel {
                                SendMessageW(get_dlg_item(hwnd, IDC_QK_LIST), LB_SETCURSEL, idx, 0);
                            }
                        }
                    }
                    return 0;
                }
                IDC_QK_DEFAULT => {
                    reset_quirk_editor(&default_quirk_processes());
                    return 0;
                }
                IDC_QK_LIST if notif == LBN_SELCHANGE => {
                    let sel = unsafe { SendMessageW(get_dlg_item(hwnd, IDC_QK_LIST), LB_GETCURSEL, 0, 0) };
                    if sel >= 0 {
                        let entry = ui_lock()
                            .lock()
                            .unwrap()
                            .quirk_edit
                            .get(sel as usize)
                            .cloned();
                        if let Some(exe) = entry {
                            unsafe { set_window_text(get_dlg_item(hwnd, IDC_QK_EDIT), &exe) };
                        }
                    }
                    return 0;
                }
                IDC_CLOSE => {
                    let entries = normalize_quirk_processes(&ui_lock().lock().unwrap().quirk_edit);
                    let mut pref = hooks::get_pref_snapshot();
                    pref.quirk_processes = entries;
                    hooks::update_pref(&pref);
                    save_config(&pref);
                    unsafe { DestroyWindow(hwnd) };
                    return 0;
                }
                _ => {}
            }
        }
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

// ============================================================================
// User-Defined KeyMap Editor Dialog
// ============================================================================

pub fn show_keymap_dialog() {
    open_dialog(DialogKind::KeyMap, |hwnd, cb, pref| {
        let entries = load_keymap_file(&default_keymap_path())
            .unwrap_or_else(|_| builtin_keymap_entries(InputMethodId::Telex));
        ui_lock().lock().unwrap().keymap_edit = entries;
        let vi = pref.viet_gui;
        unsafe {
        cb.add_tr("BUTTON", "Kiểu gõ có sẵn", "Built-in input methods", BS_GROUPBOX as WINDOW_STYLE, 0, 12, 10, 340, 56, 0);
        cb.add_tr("BUTTON", "Nạp kiểu gõ này", "Load this method", BS_PUSHBUTTON as WINDOW_STYLE | WS_TABSTOP, 0, 22, 32, 120, 24, IDC_KM_LOAD_BUILTIN);
        let cb_bi = cb.add("COMBOBOX", "", CBS_DROPDOWNLIST as WINDOW_STYLE | WS_VSCROLL | WS_TABSTOP, 0, 152, 32, 188, 160, IDC_KM_BUILTIN);
        for &(mid, name) in INPUT_METHODS {
            if mid != InputMethodId::UserDefined {
                cb_add(cb_bi, input_method_label(mid, name, vi));
            }
        }
        SendMessageW(cb_bi, CB_SETCURSEL, 0, 0);

        cb.add_tr("BUTTON", "Định nghĩa phím", "Key definition", BS_GROUPBOX as WINDOW_STYLE, 0, 12, 74, 340, 86, 0);
        let cb_act = cb.add("COMBOBOX", "", CBS_DROPDOWNLIST as WINDOW_STYLE | WS_VSCROLL | WS_TABSTOP, 0, 22, 96, 318, 220, IDC_KM_ACTION);
        for cmd in KEY_COMMANDS {
            cb_add(cb_act, cmd.name);
        }
        SendMessageW(cb_act, CB_SETCURSEL, 0, 0);
        cb.add_tr("STATIC", "Phím:", "Key:", SS_LEFT, 0, 22, 128, 36, 20, 0);
        let km_key = cb.add("EDIT", "", ES_AUTOHSCROLL as WINDOW_STYLE | WS_TABSTOP, WS_EX_CLIENTEDGE, 62, 125, 48, 22, IDC_KM_KEY);
        if !km_key.is_null() {
            SetWindowSubclass(km_key, Some(enter_to_command_subclass), ENTER_ADD_SUBCLASS_ID, IDC_KM_ADD);
        }
        cb.add_with_icon_tr("BUTTON", "Thêm", "Add", BS_PUSHBUTTON as WINDOW_STYLE | WS_TABSTOP, 0, 128, 124, 96, 24, IDC_KM_ADD, icons::ADD);
        cb.add_with_icon_tr("BUTTON", "Thay đổi", "Change", BS_PUSHBUTTON as WINDOW_STYLE | WS_TABSTOP, 0, 240, 124, 96, 24, IDC_KM_CHANGE, icons::EDIT);

        cb.add("LISTBOX", "", LBS_NOTIFY as WINDOW_STYLE | LBS_USETABSTOPS as WINDOW_STYLE | LBS_NOINTEGRALHEIGHT as WINDOW_STYLE | WS_VSCROLL | WS_TABSTOP, WS_EX_CLIENTEDGE, 12, 170, 340, 210, IDC_KM_LIST);

        cb.add_with_icon("BUTTON", "OK", BS_DEFPUSHBUTTON as WINDOW_STYLE | WS_TABSTOP, 0, 364, 16, 94, 26, IDC_CLOSE, icons::CHECK_MARK);
        cb.add_with_icon_tr("BUTTON", "Hủy", "Cancel", BS_PUSHBUTTON as WINDOW_STYLE | WS_TABSTOP, 0, 364, 48, 94, 26, IDC_CANCEL, icons::CANCEL);
        cb.add_with_icon_tr("BUTTON", "Mở tệp...", "Load file...", BS_PUSHBUTTON as WINDOW_STYLE | WS_TABSTOP, 0, 364, 170, 94, 26, IDC_KM_LOAD_FILE, icons::FOLDER_OPEN);
        cb.add_with_icon_tr("BUTTON", "Lưu tệp...", "Save as...", BS_PUSHBUTTON as WINDOW_STYLE | WS_TABSTOP, 0, 364, 204, 94, 26, IDC_KM_SAVE_FILE, icons::SAVE);
        cb.add_with_icon_tr("BUTTON", "Xóa", "Delete", BS_PUSHBUTTON as WINDOW_STYLE | WS_TABSTOP, 0, 364, 318, 94, 26, IDC_KM_DEL, icons::DELETE);
        cb.add_with_icon_tr("BUTTON", "Xóa tất cả", "Delete all", BS_PUSHBUTTON as WINDOW_STYLE | WS_TABSTOP, 0, 364, 352, 94, 26, IDC_KM_DEL_ALL, icons::CLEAR);

        cb.add_with_icon_tr("BUTTON", "Chuyển lên", "Move up", BS_PUSHBUTTON as WINDOW_STYLE | WS_TABSTOP, 0, 12, 392, 122, 26, IDC_KM_UP, icons::UP);
        cb.add_with_icon_tr("BUTTON", "Chuyển xuống", "Move down", BS_PUSHBUTTON as WINDOW_STYLE | WS_TABSTOP, 0, 146, 392, 122, 26, IDC_KM_DOWN, icons::DOWN);
        refresh_keymap_list(hwnd);
        }
    });
}

unsafe fn refresh_keymap_list(hwnd: HWND) {
    let lb = unsafe { get_dlg_item(hwnd, IDC_KM_LIST) };
    unsafe { SendMessageW(lb, LB_RESETCONTENT, 0, 0) };
    let ui = ui_lock().lock().unwrap();
    for e in &ui.keymap_edit {
        let name = KEY_COMMANDS
            .iter()
            .find(|c| c.code == e.action)
            .map(|c| c.name)
            .unwrap_or("?");
        unsafe { lb_add(lb, &format!("  {}\t{name}", e.key as char)) };
    }
}

unsafe extern "system" fn keymap_wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if let Some(res) = unsafe { handle_common_dialog_msg(hwnd, DialogKind::KeyMap, msg, wp, lp) } {
        return res;
    }
    match msg {
        WM_COMMAND => {
            let id = wp & 0xFFFF;
            match id {
                IDC_KM_LOAD_BUILTIN => {
                    let sel = unsafe { SendMessageW(get_dlg_item(hwnd, IDC_KM_BUILTIN), CB_GETCURSEL, 0, 0) } as usize;
                    let builtins: Vec<InputMethodId> = INPUT_METHODS
                        .iter()
                        .map(|&(m, _)| m)
                        .filter(|&m| m != InputMethodId::UserDefined)
                        .collect();
                    if let Some(&mid) = builtins.get(sel) {
                        ui_lock().lock().unwrap().keymap_edit = builtin_keymap_entries(mid);
                        unsafe { refresh_keymap_list(hwnd) };
                    }
                    return 0;
                }
                IDC_KM_ADD => {
                    let k = unsafe { get_window_text(get_dlg_item(hwnd, IDC_KM_KEY)) };
                    let act = unsafe { SendMessageW(get_dlg_item(hwnd, IDC_KM_ACTION), CB_GETCURSEL, 0, 0) } as usize;
                    if let (Some(ch), Some(cmd)) = (k.bytes().next(), KEY_COMMANDS.get(act)) {
                        let key = if cmd.code < 20 { (ch as char).to_ascii_uppercase() as u8 } else { ch };
                        ui_lock().lock().unwrap().keymap_edit.push(KeyMapEntry { key, action: cmd.code });
                        unsafe { refresh_keymap_list(hwnd) };
                    }
                    return 0;
                }
                IDC_KM_CHANGE => {
                    let sel = unsafe { SendMessageW(get_dlg_item(hwnd, IDC_KM_LIST), LB_GETCURSEL, 0, 0) };
                    let k = unsafe { get_window_text(get_dlg_item(hwnd, IDC_KM_KEY)) };
                    let act = unsafe { SendMessageW(get_dlg_item(hwnd, IDC_KM_ACTION), CB_GETCURSEL, 0, 0) } as usize;
                    if sel >= 0 {
                        if let (Some(ch), Some(cmd)) = (k.bytes().next(), KEY_COMMANDS.get(act)) {
                            let key = if cmd.code < 20 { (ch as char).to_ascii_uppercase() as u8 } else { ch };
                            if let Some(e) = ui_lock().lock().unwrap().keymap_edit.get_mut(sel as usize) {
                                e.key = key;
                                e.action = cmd.code;
                            }
                            unsafe { refresh_keymap_list(hwnd) };
                        }
                    }
                    return 0;
                }
                IDC_KM_DEL => {
                    let sel = unsafe { SendMessageW(get_dlg_item(hwnd, IDC_KM_LIST), LB_GETCURSEL, 0, 0) };
                    if sel >= 0 {
                        let mut ui = ui_lock().lock().unwrap();
                        if (sel as usize) < ui.keymap_edit.len() {
                            ui.keymap_edit.remove(sel as usize);
                        }
                        drop(ui);
                        unsafe { refresh_keymap_list(hwnd) };
                    }
                    return 0;
                }
                IDC_KM_DEL_ALL => {
                    ui_lock().lock().unwrap().keymap_edit.clear();
                    unsafe { refresh_keymap_list(hwnd) };
                    return 0;
                }
                IDC_KM_UP => {
                    let sel = unsafe { SendMessageW(get_dlg_item(hwnd, IDC_KM_LIST), LB_GETCURSEL, 0, 0) };
                    if sel > 0 {
                        let i = sel as usize;
                        ui_lock().lock().unwrap().keymap_edit.swap(i, i - 1);
                        unsafe {
                            refresh_keymap_list(hwnd);
                            SendMessageW(get_dlg_item(hwnd, IDC_KM_LIST), LB_SETCURSEL, i - 1, 0);
                        }
                    }
                    return 0;
                }
                IDC_KM_DOWN => {
                    let sel = unsafe { SendMessageW(get_dlg_item(hwnd, IDC_KM_LIST), LB_GETCURSEL, 0, 0) };
                    if sel >= 0 {
                        let i = sel as usize;
                        let moved = {
                            let mut ui = ui_lock().lock().unwrap();
                            if i + 1 < ui.keymap_edit.len() {
                                ui.keymap_edit.swap(i, i + 1);
                                true
                            } else {
                                false
                            }
                        };
                        if moved {
                            unsafe {
                                refresh_keymap_list(hwnd);
                                SendMessageW(get_dlg_item(hwnd, IDC_KM_LIST), LB_SETCURSEL, i + 1, 0);
                            }
                        }
                    }
                    return 0;
                }
                IDC_KM_LOAD_FILE => {
                    let vi = ui_vi();
                    if let Some(p) = open_file_dialog(
                        hwnd,
                        if vi { "Mở tệp định nghĩa kiểu gõ" } else { "Load user-defined key mapping file" },
                        &text_file_filters(vi),
                    ) {
                        match load_keymap_file(Path::new(&p)) {
                            Ok(entries) => {
                                ui_lock().lock().unwrap().keymap_edit = entries;
                                unsafe { refresh_keymap_list(hwnd) };
                            }
                            Err(e) => {
                                msg_box(hwnd, &e, if vi { "Lỗi" } else { "Error" }, MB_ICONERROR);
                            }
                        }
                    }
                    return 0;
                }
                IDC_KM_SAVE_FILE => {
                    let vi = ui_vi();
                    if let Some(p) = save_file_dialog(
                        hwnd,
                        if vi { "Lưu tệp định nghĩa kiểu gõ" } else { "Save user-defined key mapping" },
                        "txt",
                        &text_file_filters(vi),
                    ) {
                        let entries = ui_lock().lock().unwrap().keymap_edit.clone();
                        match save_keymap_file(Path::new(&p), &entries) {
                            Ok(()) => {
                                let msg = if vi {
                                    format!("Đã lưu thành công vào tệp {p}")
                                } else {
                                    format!("Successfully saved to file {p}")
                                };
                                msg_box(hwnd, &msg, if vi { "Thông báo" } else { "Information" }, MB_ICONINFORMATION);
                            }
                            Err(e) => {
                                msg_box(hwnd, &e, if vi { "Lỗi" } else { "Error" }, MB_ICONERROR);
                            }
                        }
                    }
                    return 0;
                }
                IDC_CLOSE => {
                    let entries = ui_lock().lock().unwrap().keymap_edit.clone();
                    let p = default_keymap_path();
                    let vi = ui_vi();
                    if let Err(e) = save_keymap_file(&p, &entries) {
                        msg_box(hwnd, &e, if vi { "Lỗi" } else { "Error" }, MB_ICONERROR);
                        return 0;
                    }
                    hooks::reload_user_keymap(&p);
                    unsafe { DestroyWindow(hwnd) };
                    return 0;
                }
                _ => {}
            }
        }
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

// ============================================================================
// About Dialog
// ============================================================================

pub fn show_about_dialog() {
    open_dialog(DialogKind::About, |_hwnd, cb, _pref| unsafe {
        cb.add("STATIC", concat!("NeoUnikey ", env!("CARGO_PKG_VERSION")), SS_LEFT, 0, ABOUT_TEXT_X, 18, ABOUT_TEXT_W, 20, 0);
        cb.add_tr("STATIC", "Bộ gõ tiếng Việt cho Windows", "Vietnamese Input Method for Windows", SS_LEFT, 0, ABOUT_TEXT_X, 38, ABOUT_TEXT_W, 20, 0);
        cb.add_tr("STATIC", "Viết lại từ UniKey 4.6 RC2.", "Rewritten from UniKey 4.6 RC2.", SS_LEFT, 0, 18, 70, 374, 20, 0);
        cb.add_tr("STATIC", "Dự án độc lập, không liên kết với UniKey.", "Independent project, not affiliated with UniKey.", SS_LEFT, 0, 18, 90, 374, 20, 0);
        cb.add("STATIC", "© 2026 Josh Matthew", SS_LEFT, 0, 18, 122, 374, 20, 0);
        cb.add_tr("STATIC", "Miễn phí và mã nguồn mở. Xem giấy phép trong tệp LICENSE.", "Free and open source. See LICENSE for license terms.", SS_LEFT, 0, 18, 142, 374, 20, 0);
        cb.add_tr("STATIC", "Xin cảm ơn Phạm Kim Long, tác giả của UniKey.", "Thanks to Pham Kim Long, the author of UniKey.", SS_LEFT, 0, 18, 162, 374, 20, 0);
        cb.add_with_icon("BUTTON", "OK", BS_DEFPUSHBUTTON as WINDOW_STYLE | WS_TABSTOP, 0, 162, 198, 86, 26, IDC_CLOSE, icons::CHECK_MARK);
    });
}

unsafe extern "system" fn about_wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if let Some(res) = unsafe { handle_common_dialog_msg(hwnd, DialogKind::About, msg, wp, lp) } {
        return res;
    }
    match msg {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
            if !hdc.is_null() {
                let (dpi, hicon) = {
                    let ui = ui_lock().lock().unwrap();
                    (ui.about.dpi, ui.about.about_icon)
                };
                if !hicon.is_null() {
                    let sz = scale_px(ABOUT_ICON_SIZE, dpi);
                    unsafe {
                        DrawIconEx(
                            hdc,
                            scale_px(ABOUT_ICON_X, dpi),
                            scale_px(ABOUT_ICON_Y, dpi),
                            hicon,
                            sz,
                            sz,
                            0,
                            ptr::null_mut(),
                            DI_NORMAL,
                        );
                    }
                }
                unsafe { EndPaint(hwnd, &ps) };
            }
            return 0;
        }
        WM_COMMAND if (wp & 0xFFFF) == IDC_CLOSE => {
            unsafe { DestroyWindow(hwnd) };
            return 0;
        }
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

#[cfg(test)]
mod tests {
    use super::{
        BS_AUTOCHECKBOX, DLGC_WANTMESSAGE, DialogKind, ENTER_ADD_SUBCLASS_ID, ES_AUTOHSCROLL,
        HMENU, IDC_KM_ADD, IDC_KM_KEY, IDC_MC_ADD, IDC_MC_AUTOUP, IDC_MC_KEY, IDC_MC_VAL, IDC_QK_ADD, IDC_QK_DEFAULT,
        IDC_QK_EDIT, IDC_QK_LIST, IDC_TK_CLIP, IDC_TK_DST, IDC_TK_IN_BROWSE, IDC_TK_IN_EDIT,
        IDC_TK_OUT_BROWSE, IDC_TK_OUT_EDIT, IDC_TK_SRC, KeyMapEntry, LPARAM, LRESULT, MSG,
        MacroTable, UserPref, VK_RETURN, VK_TAB, WINDOW_STYLE, WM_CHAR, WM_COMMAND, WM_GETDLGCODE,
        WM_KEYDOWN, cb_add, default_quirk_processes, dialog_title, enter_to_command_subclass,
        get_chk, get_window_text, quirk_wnd_proc, refresh_input_method_combo, reset_macro_editor,
        reset_quirk_editor, reset_toolkit_dialog, scale_px, set_chk, set_window_text,
        show_keymap_dialog, show_macro_dialog, ui_lock,
    };
    use crate::input_method::INPUT_METHODS;
    use crate::win32::{instance, to_wide};
    use std::ptr;
    use std::sync::{Mutex, MutexGuard, OnceLock};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
    use windows_sys::Win32::UI::Shell::SetWindowSubclass;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CB_GETCOUNT, CB_GETCURSEL, CB_GETLBTEXT, CB_GETLBTEXTLEN, CB_SETCURSEL, CBS_DROPDOWNLIST,
        CreateWindowExW, DestroyWindow, HWND_MESSAGE, LB_GETCOUNT, LB_GETTEXT, LB_GETTEXTLEN,
        SendMessageW, WS_CHILD,
    };

    fn test_ui_guard() -> MutexGuard<'static, ()> {
        static GUARD: OnceLock<Mutex<()>> = OnceLock::new();
        GUARD
            .get_or_init(|| Mutex::new(()))
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }

    #[test]
    fn scale_px_scales_symmetrically_and_handles_zero_dpi() {
        assert_eq!(scale_px(12, 0), 12);
        assert_eq!(scale_px(12, 96), 12);
        assert_eq!(scale_px(12, 120), 15);
        assert_eq!(scale_px(12, 144), 18);
        assert_eq!(scale_px(12, 192), 24);
        assert_eq!(scale_px(-12, 96), -12);
        assert_eq!(scale_px(-12, 120), -15);
        assert_eq!(scale_px(-12, 144), -18);
        assert_eq!(scale_px(-12, 192), -24);
        assert_eq!(scale_px(0, 192), 0);
        assert_eq!(scale_px(1, 144), 2);
        assert_eq!(scale_px(-1, 144), -2);
    }

    #[test]
    fn dialog_titles_translate_secondary_dialogs_only() {
        assert_eq!(dialog_title(DialogKind::Config, true), None);
        assert_eq!(dialog_title(DialogKind::Config, false), None);
        for kind in [
            DialogKind::Toolkit,
            DialogKind::Macro,
            DialogKind::Quirk,
            DialogKind::KeyMap,
            DialogKind::About,
        ] {
            let vi = dialog_title(kind, true).expect("vi title");
            let en = dialog_title(kind, false).expect("en title");
            assert_ne!(vi, en);
            assert!(!vi.is_empty());
            assert!(!en.is_empty());
        }
    }

    #[test]
    fn refresh_input_method_combo_preserves_selection_and_updates_labels() {
        let read_item = |cb, idx: usize| -> String {
            let len = unsafe { SendMessageW(cb, CB_GETLBTEXTLEN, idx, 0) };
            assert!(len >= 0);
            let mut buf = vec![0u16; len as usize + 1];
            unsafe { SendMessageW(cb, CB_GETLBTEXT, idx, buf.as_mut_ptr() as isize) };
            crate::win32::from_wide(&buf)
        };
        let parent = unsafe {
            CreateWindowExW(
                0,
                to_wide("STATIC").as_ptr(),
                ptr::null(),
                0,
                0,
                0,
                100,
                100,
                HWND_MESSAGE,
                ptr::null_mut(),
                instance(),
                ptr::null(),
            )
        };
        assert!(!parent.is_null());
        let cb = unsafe {
            CreateWindowExW(
                0,
                to_wide("COMBOBOX").as_ptr(),
                ptr::null(),
                WS_CHILD | CBS_DROPDOWNLIST as u32,
                0,
                0,
                100,
                100,
                parent,
                ptr::null_mut(),
                instance(),
                ptr::null(),
            )
        };
        assert!(!cb.is_null());

        let user_idx = INPUT_METHODS
            .iter()
            .position(|&(m, _)| m == crate::input_method::InputMethodId::UserDefined)
            .expect("UserDefined method");
        unsafe {
            refresh_input_method_combo(cb, false, true);
            assert_eq!(SendMessageW(cb, CB_GETCOUNT, 0, 0) as usize, INPUT_METHODS.len());
            assert_eq!(read_item(cb, 0), "Telex");
            assert_eq!(read_item(cb, 1), "Simple Telex");
            SendMessageW(cb, CB_SETCURSEL, user_idx, 0);

            refresh_input_method_combo(cb, true, true);
            assert_eq!(SendMessageW(cb, CB_GETCURSEL, 0, 0) as usize, user_idx);
            assert_eq!(read_item(cb, 0), "Telex");
            assert_eq!(read_item(cb, 1), "Telex giản lược");
            assert_eq!(read_item(cb, user_idx), "Tự định nghĩa");

            refresh_input_method_combo(cb, false, true);
            assert_eq!(SendMessageW(cb, CB_GETCURSEL, 0, 0) as usize, user_idx);
            assert_eq!(read_item(cb, user_idx), INPUT_METHODS[user_idx].1);

            SendMessageW(cb, CB_SETCURSEL, 0, 0);
            refresh_input_method_combo(cb, true, false);
            assert_eq!(SendMessageW(cb, CB_GETCOUNT, 0, 0) as usize, INPUT_METHODS.len() - 1);
            assert_eq!(SendMessageW(cb, CB_GETCURSEL, 0, 0), 0);

            DestroyWindow(parent);
        }
    }

    #[test]
    fn enter_to_command_subclass_routes_enter_to_add_and_consumes_cr() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{PM_REMOVE, PeekMessageW};
        let parent = unsafe {
            CreateWindowExW(
                0,
                to_wide("STATIC").as_ptr(),
                ptr::null(),
                0,
                0,
                0,
                100,
                100,
                HWND_MESSAGE,
                ptr::null_mut(),
                instance(),
                ptr::null(),
            )
        };
        assert!(!parent.is_null());

        for (edit_id, cmd_id) in [
            (IDC_QK_EDIT, IDC_QK_ADD),
            (IDC_MC_KEY, IDC_MC_ADD),
            (IDC_MC_VAL, IDC_MC_ADD),
            (IDC_KM_KEY, IDC_KM_ADD),
        ] {
            let edit = unsafe {
                CreateWindowExW(
                    0,
                    to_wide("EDIT").as_ptr(),
                    ptr::null(),
                    WS_CHILD | ES_AUTOHSCROLL as WINDOW_STYLE,
                    0,
                    0,
                    100,
                    22,
                    parent,
                    edit_id as HMENU,
                    instance(),
                    ptr::null(),
                )
            };
            assert!(!edit.is_null());
            unsafe {
                assert_ne!(
                    SetWindowSubclass(
                        edit,
                        Some(enter_to_command_subclass),
                        ENTER_ADD_SUBCLASS_ID,
                        cmd_id,
                    ),
                    0
                );

                let ret_msg = MSG {
                    hwnd: edit,
                    message: WM_KEYDOWN,
                    wParam: usize::from(VK_RETURN),
                    lParam: 0,
                    time: 0,
                    pt: windows_sys::Win32::Foundation::POINT { x: 0, y: 0 },
                };
                let code = SendMessageW(
                    edit,
                    WM_GETDLGCODE,
                    usize::from(VK_RETURN),
                    &ret_msg as *const MSG as LPARAM,
                );
                assert_ne!(code & DLGC_WANTMESSAGE as LRESULT, 0);

                let tab_msg = MSG {
                    message: WM_KEYDOWN,
                    wParam: usize::from(VK_TAB),
                    ..ret_msg
                };
                let tab_code = SendMessageW(
                    edit,
                    WM_GETDLGCODE,
                    usize::from(VK_TAB),
                    &tab_msg as *const MSG as LPARAM,
                );
                assert_eq!(tab_code & DLGC_WANTMESSAGE as LRESULT, 0);

                SendMessageW(edit, WM_KEYDOWN, usize::from(VK_RETURN), 0);
                // Repeated Enter should not enqueue another Add command.
                SendMessageW(edit, WM_KEYDOWN, usize::from(VK_RETURN), 1 << 30);
                assert_eq!(SendMessageW(edit, WM_CHAR, b'\r' as usize, 0), 0);
                assert_eq!(SendMessageW(edit, WM_CHAR, b'\n' as usize, 0), 0);

                let mut queued = MSG::default();
                assert_ne!(PeekMessageW(&mut queued, parent, WM_COMMAND, WM_COMMAND, PM_REMOVE), 0);
                assert_eq!(queued.wParam, cmd_id);
                assert_eq!(PeekMessageW(&mut queued, parent, WM_COMMAND, WM_COMMAND, PM_REMOVE), 0);

                DestroyWindow(edit);
            }
        }
        unsafe { DestroyWindow(parent) };
    }

    #[test]
    fn reset_quirk_editor_updates_state_listbox_and_clears_edit() {
        let _guard = test_ui_guard();
        let parent = unsafe {
            CreateWindowExW(
                0,
                to_wide("STATIC").as_ptr(),
                ptr::null(),
                0,
                0,
                0,
                100,
                100,
                HWND_MESSAGE,
                ptr::null_mut(),
                instance(),
                ptr::null(),
            )
        };
        assert!(!parent.is_null());
        let lb = unsafe {
            CreateWindowExW(
                0,
                to_wide("LISTBOX").as_ptr(),
                ptr::null(),
                WS_CHILD,
                0,
                0,
                100,
                100,
                parent,
                IDC_QK_LIST as HMENU,
                instance(),
                ptr::null(),
            )
        };
        let edit = unsafe {
            CreateWindowExW(
                0,
                to_wide("EDIT").as_ptr(),
                ptr::null(),
                WS_CHILD | ES_AUTOHSCROLL as WINDOW_STYLE,
                0,
                0,
                100,
                22,
                parent,
                IDC_QK_EDIT as HMENU,
                instance(),
                ptr::null(),
            )
        };
        assert!(!lb.is_null() && !edit.is_null());
        let (prev_hwnd, prev_edit) = {
            let mut ui = ui_lock().lock().unwrap();
            let prev_hwnd = ui.quirk.hwnd;
            let prev_edit = std::mem::replace(&mut ui.quirk_edit, vec!["OLD.EXE".into()]);
            ui.quirk.hwnd = parent;
            (prev_hwnd, prev_edit)
        };
        set_window_text(edit, "OLD.EXE");

        reset_quirk_editor(&[" chrome.exe ".into(), "CHROME.EXE".into()]);

        let count = unsafe { SendMessageW(lb, LB_GETCOUNT, 0, 0) };
        assert_eq!(count, 1);
        let len = unsafe { SendMessageW(lb, LB_GETTEXTLEN, 0, 0) };
        let mut buf = vec![0u16; len as usize + 1];
        unsafe { SendMessageW(lb, LB_GETTEXT, 0, buf.as_mut_ptr() as isize) };
        assert_eq!(crate::win32::from_wide(&buf), "CHROME.EXE");
        assert_eq!(get_window_text(edit), "");
        assert_eq!(ui_lock().lock().unwrap().quirk_edit, vec!["CHROME.EXE".to_string()]);

        {
            let mut ui = ui_lock().lock().unwrap();
            ui.quirk.hwnd = prev_hwnd;
            ui.quirk_edit = prev_edit;
        }
        unsafe { DestroyWindow(parent) };
    }

    #[test]
    fn reset_macro_editor_updates_auto_upcase_checkbox() {
        let _guard = test_ui_guard();
        let parent = unsafe {
            CreateWindowExW(
                0,
                to_wide("STATIC").as_ptr(),
                ptr::null(),
                0,
                0,
                0,
                100,
                100,
                HWND_MESSAGE,
                ptr::null_mut(),
                instance(),
                ptr::null(),
            )
        };
        assert!(!parent.is_null());
        let chk = unsafe {
            CreateWindowExW(
                0,
                to_wide("BUTTON").as_ptr(),
                ptr::null(),
                WS_CHILD | BS_AUTOCHECKBOX as WINDOW_STYLE,
                0,
                0,
                100,
                20,
                parent,
                IDC_MC_AUTOUP as HMENU,
                instance(),
                ptr::null(),
            )
        };
        assert!(!chk.is_null());
        let prev_hwnd = {
            let mut ui = ui_lock().lock().unwrap();
            std::mem::replace(&mut ui.macro_dlg.hwnd, parent)
        };
        unsafe {
            set_chk(parent, IDC_MC_AUTOUP, false);
            assert!(!get_chk(parent, IDC_MC_AUTOUP));

            reset_macro_editor(true);
            assert!(get_chk(parent, IDC_MC_AUTOUP));

            reset_macro_editor(false);
            assert!(!get_chk(parent, IDC_MC_AUTOUP));
        }

        ui_lock().lock().unwrap().macro_dlg.hwnd = prev_hwnd;
        unsafe { DestroyWindow(parent) };
    }

    #[test]
    fn reset_toolkit_dialog_updates_charsets_clipboard_and_file_controls() {
        let _guard = test_ui_guard();
        let parent = unsafe {
            CreateWindowExW(
                0,
                to_wide("STATIC").as_ptr(),
                ptr::null(),
                0,
                0,
                0,
                100,
                100,
                HWND_MESSAGE,
                ptr::null_mut(),
                instance(),
                ptr::null(),
            )
        };
        assert!(!parent.is_null());
        let create_ctrl = |cls: &str, style: WINDOW_STYLE, id: usize| unsafe {
            let h = CreateWindowExW(
                0,
                to_wide(cls).as_ptr(),
                ptr::null(),
                WS_CHILD | style,
                0,
                0,
                100,
                22,
                parent,
                id as HMENU,
                instance(),
                ptr::null(),
            );
            assert!(!h.is_null());
            h
        };
        let cb_src = create_ctrl("COMBOBOX", CBS_DROPDOWNLIST as WINDOW_STYLE, IDC_TK_SRC);
        let cb_dst = create_ctrl("COMBOBOX", CBS_DROPDOWNLIST as WINDOW_STYLE, IDC_TK_DST);
        let chk_clip = create_ctrl("BUTTON", BS_AUTOCHECKBOX as WINDOW_STYLE, IDC_TK_CLIP);
        let in_edit = create_ctrl("EDIT", ES_AUTOHSCROLL as WINDOW_STYLE, IDC_TK_IN_EDIT);
        let in_browse = create_ctrl("BUTTON", 0, IDC_TK_IN_BROWSE);
        let out_edit = create_ctrl("EDIT", ES_AUTOHSCROLL as WINDOW_STYLE, IDC_TK_OUT_EDIT);
        let out_browse = create_ctrl("BUTTON", 0, IDC_TK_OUT_BROWSE);
        let file_ctrls = [in_edit, in_browse, out_edit, out_browse];

        unsafe {
            for label in ["A", "B", "C"] {
                cb_add(cb_src, label);
                cb_add(cb_dst, label);
            }
            SendMessageW(cb_src, CB_SETCURSEL, 2, 0);
            SendMessageW(cb_dst, CB_SETCURSEL, 2, 0);
            set_chk(parent, IDC_TK_CLIP, false);
        }
        assert!(!chk_clip.is_null());

        let (prev_hwnd, prev_swap) = {
            let mut ui = ui_lock().lock().unwrap();
            let prev_hwnd = std::mem::replace(&mut ui.toolkit.hwnd, parent);
            let prev_swap = std::mem::replace(&mut ui.tk_swap_to_composite, true);
            (prev_hwnd, prev_swap)
        };

        let def = UserPref::default();
        reset_toolkit_dialog(&def);
        unsafe {
            assert_eq!(SendMessageW(cb_src, CB_GETCURSEL, 0, 0) as i32, def.in_conv_charset);
            assert_eq!(SendMessageW(cb_dst, CB_GETCURSEL, 0, 0) as i32, def.out_conv_charset);
            assert_eq!(get_chk(parent, IDC_TK_CLIP), def.clipboard_convert);
            for h in file_ctrls {
                assert_eq!(IsWindowEnabled(h) != 0, !def.clipboard_convert);
            }
        }
        assert!(!ui_lock().lock().unwrap().tk_swap_to_composite);

        let mut file_pref = def.clone();
        file_pref.in_conv_charset = 2;
        file_pref.out_conv_charset = 0;
        file_pref.clipboard_convert = false;
        reset_toolkit_dialog(&file_pref);
        unsafe {
            assert_eq!(SendMessageW(cb_src, CB_GETCURSEL, 0, 0), 2);
            assert_eq!(SendMessageW(cb_dst, CB_GETCURSEL, 0, 0), 0);
            assert!(!get_chk(parent, IDC_TK_CLIP));
            for h in file_ctrls {
                assert_ne!(IsWindowEnabled(h), 0);
            }
        }

        {
            let mut ui = ui_lock().lock().unwrap();
            ui.toolkit.hwnd = prev_hwnd;
            ui.tk_swap_to_composite = prev_swap;
        }
        unsafe { DestroyWindow(parent) };
    }

    #[test]
    fn quirk_default_command_resets_list_and_clears_edit() {
        let _guard = test_ui_guard();
        let parent = unsafe {
            CreateWindowExW(
                0,
                to_wide("STATIC").as_ptr(),
                ptr::null(),
                0,
                0,
                0,
                100,
                100,
                HWND_MESSAGE,
                ptr::null_mut(),
                instance(),
                ptr::null(),
            )
        };
        assert!(!parent.is_null());
        let lb = unsafe {
            CreateWindowExW(
                0,
                to_wide("LISTBOX").as_ptr(),
                ptr::null(),
                WS_CHILD,
                0,
                0,
                100,
                100,
                parent,
                IDC_QK_LIST as HMENU,
                instance(),
                ptr::null(),
            )
        };
        let edit = unsafe {
            CreateWindowExW(
                0,
                to_wide("EDIT").as_ptr(),
                ptr::null(),
                WS_CHILD | ES_AUTOHSCROLL as WINDOW_STYLE,
                0,
                0,
                100,
                22,
                parent,
                IDC_QK_EDIT as HMENU,
                instance(),
                ptr::null(),
            )
        };
        assert!(!lb.is_null() && !edit.is_null());
        let (prev_hwnd, prev_edit) = {
            let mut ui = ui_lock().lock().unwrap();
            let prev_hwnd = std::mem::replace(&mut ui.quirk.hwnd, parent);
            let prev_edit = std::mem::replace(&mut ui.quirk_edit, vec!["CUSTOM.EXE".into()]);
            (prev_hwnd, prev_edit)
        };
        set_window_text(edit, "CUSTOM.EXE");

        let res = unsafe { quirk_wnd_proc(parent, WM_COMMAND, IDC_QK_DEFAULT, 0) };
        assert_eq!(res, 0);

        let expected = default_quirk_processes();
        assert_eq!(ui_lock().lock().unwrap().quirk_edit, expected);
        assert_eq!(get_window_text(edit), "");
        let count = unsafe { SendMessageW(lb, LB_GETCOUNT, 0, 0) } as usize;
        assert_eq!(count, expected.len());
        for (idx, exp) in expected.iter().enumerate() {
            let len = unsafe { SendMessageW(lb, LB_GETTEXTLEN, idx, 0) };
            let mut buf = vec![0u16; len as usize + 1];
            unsafe { SendMessageW(lb, LB_GETTEXT, idx, buf.as_mut_ptr() as isize) };
            assert_eq!(&crate::win32::from_wide(&buf), exp);
        }

        {
            let mut ui = ui_lock().lock().unwrap();
            ui.quirk.hwnd = prev_hwnd;
            ui.quirk_edit = prev_edit;
        }
        unsafe { DestroyWindow(parent) };
    }

    #[test]
    fn reopening_open_macro_and_keymap_dialogs_preserves_edits() {
        let _guard = test_ui_guard();
        let make_msg_window = || unsafe {
            let h = CreateWindowExW(
                0,
                to_wide("STATIC").as_ptr(),
                ptr::null(),
                0,
                0,
                0,
                100,
                100,
                HWND_MESSAGE,
                ptr::null_mut(),
                instance(),
                ptr::null(),
            );
            assert!(!h.is_null());
            h
        };
        let macro_win = make_msg_window();
        let keymap_win = make_msg_window();

        let mut sentinel_mt = MacroTable::new();
        sentinel_mt.add_from_strings("sentinel_key", "sentinel value");
        let sentinel_km = vec![KeyMapEntry { key: b'Z', action: 1 }];

        let (prev_macro_hwnd, prev_macro_edit, prev_keymap_hwnd, prev_keymap_edit) = {
            let mut ui = ui_lock().lock().unwrap();
            (
                std::mem::replace(&mut ui.macro_dlg.hwnd, macro_win),
                std::mem::replace(&mut ui.macro_edit, sentinel_mt),
                std::mem::replace(&mut ui.keymap.hwnd, keymap_win),
                std::mem::replace(&mut ui.keymap_edit, sentinel_km),
            )
        };

        show_macro_dialog();
        show_keymap_dialog();

        let (macro_items, keymap_items) = {
            let mut ui = ui_lock().lock().unwrap();
            let macro_items: Vec<(String, String)> = ui
                .macro_edit
                .items()
                .iter()
                .map(MacroTable::item_as_utf8)
                .collect();
            let keymap_items = ui
                .keymap_edit
                .iter()
                .map(|e| (e.key, e.action))
                .collect::<Vec<_>>();
            ui.macro_dlg.hwnd = prev_macro_hwnd;
            ui.macro_edit = prev_macro_edit;
            ui.keymap.hwnd = prev_keymap_hwnd;
            ui.keymap_edit = prev_keymap_edit;
            (macro_items, keymap_items)
        };
        unsafe {
            DestroyWindow(macro_win);
            DestroyWindow(keymap_win);
        }

        assert_eq!(
            macro_items,
            vec![("sentinel_key".to_string(), "sentinel value".to_string())]
        );
        assert_eq!(keymap_items, vec![(b'Z', 1)]);
    }

    #[test]
    fn open_dialog_reuses_existing_window_and_hides_about_title_bar_icon() {
        let _guard = test_ui_guard();
        let make_msg_window = || unsafe {
            let h = CreateWindowExW(
                0,
                to_wide("STATIC").as_ptr(),
                ptr::null(),
                0,
                0,
                0,
                10,
                10,
                HWND_MESSAGE,
                ptr::null_mut(),
                instance(),
                ptr::null(),
            );
            assert!(!h.is_null());
            h
        };
        for kind in [
            DialogKind::Config,
            DialogKind::Toolkit,
            DialogKind::Macro,
            DialogKind::Quirk,
            DialogKind::KeyMap,
            DialogKind::About,
        ] {
            let dummy = make_msg_window();
            let prev = {
                let mut ui = ui_lock().lock().unwrap();
                std::mem::replace(&mut super::dialog_ctx_mut(&mut ui, kind).hwnd, dummy)
            };
            let mut built = false;
            super::open_dialog(kind, |_hwnd, _cb, _pref| {
                built = true;
            });
            {
                let mut ui = ui_lock().lock().unwrap();
                super::dialog_ctx_mut(&mut ui, kind).hwnd = prev;
            }
            unsafe { DestroyWindow(dummy) };
            assert!(
                !built,
                "expected existing window reuse for {}",
                super::dialog_class_name(kind)
            );
        }

        for (kind, expect_modal_frame) in [
            (DialogKind::About, true),
            (DialogKind::Config, false),
            (DialogKind::Toolkit, false),
            (DialogKind::Macro, false),
            (DialogKind::Quirk, false),
            (DialogKind::KeyMap, false),
        ] {
            let (client_w, client_h) = super::dialog_size(kind, false);
            let (hwnd, _dpi, font) = super::create_dialog_window(
                "STATIC",
                "test",
                super::dialog_window_style(kind),
                super::dialog_window_ex_style(kind),
                client_w,
                client_h,
            );
            assert!(!hwnd.is_null());
            let ex_style = unsafe { super::GetWindowLongPtrW(hwnd, super::GWL_EXSTYLE) } as u32;
            unsafe {
                DestroyWindow(hwnd);
                if !font.is_null() {
                    super::DeleteObject(font);
                }
            }
            let has_modal_frame =
                (ex_style & windows_sys::Win32::UI::WindowsAndMessaging::WS_EX_DLGMODALFRAME) != 0;
            assert_eq!(
                has_modal_frame,
                expect_modal_frame,
                "unexpected WS_EX_DLGMODALFRAME for {}",
                super::dialog_class_name(kind)
            );
        }

        super::register_dialog_classes();
        let mut wc = super::WNDCLASSEXW::default();
        wc.cbSize = std::mem::size_of::<super::WNDCLASSEXW>() as u32;
        let cls = to_wide(super::dialog_class_name(DialogKind::About));
        let ok = unsafe {
            windows_sys::Win32::UI::WindowsAndMessaging::GetClassInfoExW(
                instance(),
                cls.as_ptr(),
                &mut wc,
            )
        };
        assert_ne!(ok, 0);
        assert!(wc.hIcon.is_null());
        assert!(wc.hIconSm.is_null());
    }

    #[test]
    fn shared_dialog_msg_handles_defid_and_cancel_for_all_dialogs() {
        let _guard = test_ui_guard();
        assert_ne!(super::IDC_CANCEL, super::IDC_CLOSE);
        for (kind, expected_def_id) in [
            (DialogKind::Config, super::IDC_CLOSE),
            (DialogKind::Toolkit, super::IDC_TK_CONVERT),
            (DialogKind::Macro, super::IDC_CLOSE),
            (DialogKind::Quirk, super::IDC_CLOSE),
            (DialogKind::KeyMap, super::IDC_CLOSE),
            (DialogKind::About, super::IDC_CLOSE),
        ] {
            let hwnd = unsafe {
                CreateWindowExW(
                    0,
                    to_wide("STATIC").as_ptr(),
                    ptr::null(),
                    0,
                    0,
                    0,
                    10,
                    10,
                    HWND_MESSAGE,
                    ptr::null_mut(),
                    instance(),
                    ptr::null(),
                )
            };
            assert!(!hwnd.is_null());
            let def = unsafe { super::handle_common_dialog_msg(hwnd, kind, super::DM_GETDEFID, 0, 0) };
            let expected = (((super::DC_HASDEFID as usize) << 16) | expected_def_id) as LRESULT;
            assert_eq!(
                def,
                Some(expected),
                "unexpected DM_GETDEFID for {}",
                super::dialog_class_name(kind)
            );
            let cancel = unsafe {
                super::handle_common_dialog_msg(hwnd, kind, WM_COMMAND, super::IDC_CANCEL, 0)
            };
            assert_eq!(cancel, Some(0));
            assert_eq!(
                unsafe { super::IsWindow(hwnd) },
                0,
                "expected IDC_CANCEL to close {}",
                super::dialog_class_name(kind)
            );
        }
    }

    #[test]
    fn config_expand_layout_repositions_bottom_row_and_toggles_expanded_controls() {
        use windows_sys::Win32::Foundation::POINT;
        use windows_sys::Win32::Graphics::Gdi::MapWindowPoints;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetClientRect, GetWindowRect, WS_VISIBLE,
        };
        let _guard = test_ui_guard();
        let parent = unsafe {
            CreateWindowExW(
                0,
                to_wide("STATIC").as_ptr(),
                ptr::null(),
                0,
                0,
                0,
                super::CONFIG_W,
                super::CONFIG_H_EXPANDED,
                HWND_MESSAGE,
                ptr::null_mut(),
                instance(),
                ptr::null(),
            )
        };
        assert!(!parent.is_null());

        let expanded_ctrl = unsafe {
            CreateWindowExW(
                0,
                to_wide("STATIC").as_ptr(),
                ptr::null(),
                WS_CHILD | WS_VISIBLE,
                12,
                128,
                100,
                20,
                parent,
                ptr::null_mut(),
                instance(),
                ptr::null(),
            )
        };
        assert!(!expanded_ctrl.is_null());

        let layouts = [
            (super::IDC_HELP, 12, 96),
            (super::IDC_ABOUT, 118, 96),
            (super::IDC_DEFAULT, 224, 96),
            (super::IDC_TOOLKIT_BTN, 330, 158),
        ];
        let mut ctrls = Vec::new();
        for (id, x, w) in layouts {
            let h = unsafe {
                CreateWindowExW(
                    0,
                    to_wide("BUTTON").as_ptr(),
                    ptr::null(),
                    WS_CHILD | WS_VISIBLE,
                    x,
                    super::CONFIG_BOTTOM_ROW_Y_EXPANDED,
                    w,
                    28,
                    parent,
                    id as HMENU,
                    instance(),
                    ptr::null(),
                )
            };
            assert!(!h.is_null());
            ctrls.push(super::CtrlLayout {
                hwnd: h,
                x,
                y: super::CONFIG_BOTTOM_ROW_Y_EXPANDED,
                w,
                h: 28,
            });
        }

        let (prev_ctrls, prev_expanded) = {
            let mut ui = ui_lock().lock().unwrap();
            (
                std::mem::replace(&mut ui.config.ctrls, ctrls.clone()),
                std::mem::replace(&mut ui.config_expanded_ctrls, vec![expanded_ctrl]),
            )
        };

        let child_y = |child| unsafe {
            let mut rc = super::RECT::default();
            GetWindowRect(child, &mut rc);
            let mut pt = POINT { x: rc.left, y: rc.top };
            MapWindowPoints(ptr::null_mut(), parent, &mut pt, 1);
            pt.y
        };

        for (expanded, expected_y, expected_h) in [
            (false, super::CONFIG_BOTTOM_ROW_Y_CONTRACTED, super::CONFIG_H_CONTRACTED),
            (true, super::CONFIG_BOTTOM_ROW_Y_EXPANDED, super::CONFIG_H_EXPANDED),
        ] {
            unsafe { super::apply_config_expand_layout(parent, expanded, 96) };
            let mut client = super::RECT::default();
            unsafe { GetClientRect(parent, &mut client) };
            assert_eq!(client.bottom - client.top, expected_h);
            let style = unsafe { super::GetWindowLongPtrW(expanded_ctrl, super::GWL_STYLE) } as WINDOW_STYLE;
            assert_eq!((style & WS_VISIBLE) != 0, expanded);
            for c in &ctrls {
                assert_eq!(child_y(c.hwnd), expected_y);
            }
            let stored_ys: Vec<i32> = ui_lock().lock().unwrap().config.ctrls.iter().map(|c| c.y).collect();
            assert_eq!(stored_ys, vec![expected_y; ctrls.len()]);
        }

        {
            let mut ui = ui_lock().lock().unwrap();
            ui.config.ctrls = prev_ctrls;
            ui.config_expanded_ctrls = prev_expanded;
        }
        unsafe { DestroyWindow(parent) };
    }

    #[test]
    fn icon_cache_shares_and_refcounts_handles() {
        let _guard = test_ui_guard();
        let palette = super::theme::ButtonIconPalette::Single(0x0012_3456);
        let (k1, h1) =
            super::acquire_button_icon_list(super::icons::CANCEL, 96, palette).unwrap();
        let (k2, h2) =
            super::acquire_button_icon_list(super::icons::CANCEL, 96, palette).unwrap();
        assert_eq!(k1, k2);
        assert_eq!(h1, h2);
        assert_eq!(super::icon_cache().lock().unwrap().get(&k1).unwrap().refs, 2);

        super::release_button_icon_lists(vec![k1]);
        assert_eq!(super::icon_cache().lock().unwrap().get(&k2).unwrap().refs, 1);

        super::release_button_icon_lists(vec![k2]);
        assert!(!super::icon_cache().lock().unwrap().contains_key(&k1));
    }
}
