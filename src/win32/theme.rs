//! Windows Light / Dark / High Contrast theme support for Win32 dialogs and menus.
//!
//! Follows the OS `AppsUseLightTheme` preference for dialogs and `SystemUsesLightTheme`
//! for the system tray context menu, while deferring to system colors whenever Windows
//! High Contrast mode is active.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{COLORREF, HMODULE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BeginPaint, BitBlt, COLOR_BTNTEXT, COLOR_GRAYTEXT,
    COLOR_HIGHLIGHTTEXT, CreateCompatibleDC, CreateDIBSection, CreatePen, CreateSolidBrush,
    DIB_RGB_COLORS, DT_END_ELLIPSIS, DT_HIDEPREFIX, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE,
    DT_VCENTER, DeleteDC, DeleteObject, DrawFocusRect, DrawTextW, EndPaint, ExcludeClipRect,
    FillRect, FrameRect, GetStockObject, GetSysColor, GetTextExtentPoint32W, GetWindowDC, HBITMAP,
    HBRUSH, HDC, HFONT, HPEN, InvalidateRect, NULL_BRUSH, OPAQUE, PAINTSTRUCT, PATCOPY, PS_SOLID,
    PatBlt, PtInRect,
    RDW_ALLCHILDREN, RDW_ERASE, RDW_FRAME, RDW_INVALIDATE, RDW_UPDATENOW, RGBQUAD, RedrawWindow,
    ReleaseDC, RoundRect, SRCCOPY, SelectObject, SetBkColor, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows_sys::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows_sys::Win32::UI::Controls::{
    BP_CHECKBOX, BP_PUSHBUTTON, BST_CHECKED, BST_HOT, CBS_CHECKEDDISABLED, CBS_CHECKEDHOT,
    CBS_CHECKEDNORMAL, CBS_CHECKEDPRESSED, CBS_UNCHECKEDDISABLED, CBS_UNCHECKEDHOT,
    CBS_UNCHECKEDNORMAL, CBS_UNCHECKEDPRESSED, COMBOBOXINFO, CloseThemeData, DrawThemeBackground,
    GetComboBoxInfo, GetThemeColor, GetThemeTransitionDuration, OpenThemeData, PBS_DEFAULTED,
    PBS_DISABLED, PBS_HOT, PBS_NORMAL, PBS_PRESSED, SetWindowTheme, WM_MOUSELEAVE,
};
use windows_sys::Win32::UI::HiDpi::{GetDpiForSystem, GetDpiForWindow, GetSystemMetricsForDpi};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetFocus, IsWindowEnabled, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BM_GETCHECK, BM_GETSTATE, BS_AUTOCHECKBOX, BS_CHECKBOX, BS_GROUPBOX, BS_TYPEMASK,
    BST_FOCUS, BST_PUSHED, CB_ADDSTRING, CB_DELETESTRING, CB_ERR, CB_GETCURSEL,
    CB_GETDROPPEDSTATE, CB_GETLBTEXT, CB_GETLBTEXTLEN, CB_INSERTSTRING, CB_RESETCONTENT,
    CB_SETCURSEL, CBS_DROPDOWNLIST, EnumChildWindows, GWL_EXSTYLE, GWL_STYLE, GetClassNameW,
    GetClientRect, GetCursorPos, GetWindowLongPtrW, GetWindowRect, IsWindow, IsWindowVisible,
    KillTimer, SM_CXEDGE, SM_CYEDGE, SPI_GETCLIENTAREAANIMATION, SPI_GETHIGHCONTRAST,
    SPI_SETCLIENTAREAANIMATION, SPI_SETHIGHCONTRAST, SPI_SETNONCLIENTMETRICS, SendMessageW,
    SetTimer, SystemParametersInfoW, UISF_HIDEACCEL, UISF_HIDEFOCUS, WM_CAPTURECHANGED,
    WM_CTLCOLORBTN, WM_CTLCOLORDLG, WM_CTLCOLOREDIT, WM_CTLCOLORLISTBOX, WM_CTLCOLORSTATIC,
    WM_DPICHANGED, WM_ENABLE, WM_ERASEBKGND, WM_GETFONT, WM_KILLFOCUS, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCDESTROY, WM_NCPAINT, WM_PAINT, WM_PRINTCLIENT,
    WM_QUERYUISTATE, WM_SETFOCUS, WM_SETTINGCHANGE, WM_SIZE, WM_SYSCOLORCHANGE, WM_THEMECHANGED,
    WM_TIMER, WM_UPDATEUISTATE, WS_EX_CLIENTEDGE, WS_HSCROLL, WS_VSCROLL,
};

use crate::win32::{from_wide, get_window_text, pixel_count, reg, to_wide, windows_build_number};

const PERSONALIZE_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
const DWMWA_USE_IMMERSIVE_DARK_MODE_BEFORE_20H1: u32 = 19;
const DARK_SUBCLASS_ID: usize = 0x4E55_444D; // "NUDM"

// Undocumented uxtheme.dll PreferredAppMode values (Windows 10 1903+, build 18362+)
const APP_MODE_DEFAULT: i32 = 0;
const APP_MODE_ALLOW_DARK: i32 = 1;
const APP_MODE_FORCE_DARK: i32 = 2;
const APP_MODE_FORCE_LIGHT: i32 = 3;

// UxTheme ComboBox part/state/property IDs for probing DarkMode_DarkTheme support and drawing chevrons.
const CP_READONLY: i32 = 5;
const CP_DROPDOWNBUTTONRIGHT: i32 = 6;
const CBRO_NORMAL: i32 = 1;
const CBRO_DISABLED: i32 = 4;
const TMT_TEXTCOLOR: i32 = 3803;
const TMT_TRANSITIONDURATIONS: i32 = 6000;

const COMBO_FLAG_HOT: u8 = 1;
const COMBO_FLAG_PRESSED: u8 = 2;
const COMBO_ANIM_TIMER_ID: usize = 0x4E55_4341; // "NUCA"
const COMBO_ANIM_FRAME_MS: u32 = 16;

// Dark palette modeled after Windows 11 neutral dark surfaces
pub const DARK_BG: COLORREF = 0x0020_2020; // rgb(32, 32, 32)
pub const DARK_CTRL_BG: COLORREF = 0x002B_2B2B; // rgb(43, 43, 43)
pub const DARK_BORDER: COLORREF = 0x004D_4D4D; // rgb(77, 77, 77)
pub const DARK_BORDER_FOCUS: COLORREF = 0x007A_7A7A; // rgb(122, 122, 122)
pub const DARK_TEXT: COLORREF = 0x00F0_F0F0; // rgb(240, 240, 240)
pub const DARK_TEXT_DISABLED: COLORREF = 0x008A_8A8A; // rgb(138, 138, 138)
const DARK_COMBO_BG: COLORREF = 0x002D_2D2D; // rgb(45, 45, 45)
const DARK_COMBO_BG_HOT: COLORREF = 0x003E_3E3E; // rgb(62, 62, 62)
const DARK_COMBO_BG_PRESSED: COLORREF = 0x0026_2626; // rgb(38, 38, 38)
const DARK_COMBO_BG_DISABLED: COLORREF = 0x0029_2929; // rgb(41, 41, 41)
const DARK_COMBO_BORDER: COLORREF = 0x0041_4141; // rgb(65, 65, 65)
const DARK_COMBO_BORDER_HOT: COLORREF = 0x005A_5A5A; // rgb(90, 90, 90)
const DARK_COMBO_BORDER_DISABLED: COLORREF = 0x002F_2F2F; // rgb(47, 47, 47)
const DARK_CHECK_BORDER: COLORREF = 0x0096_9696; // rgb(150, 150, 150)
const DARK_CHECK_FILL_HOT: COLORREF = 0x0038_3838; // rgb(56, 56, 56)
const DARK_CHECK_ACCENT: COLORREF = 0x00D4_7800; // rgb(0, 120, 212)

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ThemeMode {
    Light = 0,
    Dark = 1,
    HighContrast = 2,
}

impl ThemeMode {
    pub fn is_dark(self) -> bool {
        self == Self::Dark
    }
}

struct SyncBrush(usize);

impl SyncBrush {
    fn get(&self) -> HBRUSH {
        self.0 as HBRUSH
    }
}

pub(crate) fn bg_brush() -> HBRUSH {
    static BR: OnceLock<SyncBrush> = OnceLock::new();
    BR.get_or_init(|| SyncBrush(unsafe { CreateSolidBrush(DARK_BG) } as usize))
        .get()
}

pub(crate) fn ctrl_brush() -> HBRUSH {
    static BR: OnceLock<SyncBrush> = OnceLock::new();
    BR.get_or_init(|| SyncBrush(unsafe { CreateSolidBrush(DARK_CTRL_BG) } as usize))
        .get()
}

fn border_brush() -> HBRUSH {
    static BR: OnceLock<SyncBrush> = OnceLock::new();
    BR.get_or_init(|| SyncBrush(unsafe { CreateSolidBrush(DARK_BORDER) } as usize))
        .get()
}

fn border_pen() -> HPEN {
    static PEN: OnceLock<SyncBrush> = OnceLock::new();
    PEN.get_or_init(|| SyncBrush(unsafe { CreatePen(PS_SOLID, 1, DARK_BORDER) } as usize))
        .get() as HPEN
}

fn border_focus_pen() -> HPEN {
    static PEN: OnceLock<SyncBrush> = OnceLock::new();
    PEN.get_or_init(|| SyncBrush(unsafe { CreatePen(PS_SOLID, 1, DARK_BORDER_FOCUS) } as usize))
        .get() as HPEN
}

struct UxThemeFns {
    refresh_immersive_color_policy_state: Option<unsafe extern "system" fn()>,
    allow_dark_mode_for_window: Option<unsafe extern "system" fn(HWND, u8) -> u8>,
    allow_dark_mode_for_app: Option<unsafe extern "system" fn(u8) -> u8>,
    set_preferred_app_mode: Option<unsafe extern "system" fn(i32) -> i32>,
    flush_menu_themes: Option<unsafe extern "system" fn()>,
}

fn uxtheme() -> &'static UxThemeFns {
    static FNS: OnceLock<UxThemeFns> = OnceLock::new();
    FNS.get_or_init(|| {
        let build = windows_build_number();
        if build < 17763 {
            return UxThemeFns {
                refresh_immersive_color_policy_state: None,
                allow_dark_mode_for_window: None,
                allow_dark_mode_for_app: None,
                set_preferred_app_mode: None,
                flush_menu_themes: None,
            };
        }
        unsafe {
            let dll: HMODULE =
                LoadLibraryExW(to_wide("uxtheme.dll").as_ptr(), ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
            if dll.is_null() {
                return UxThemeFns {
                    refresh_immersive_color_policy_state: None,
                    allow_dark_mode_for_window: None,
                    allow_dark_mode_for_app: None,
                    set_preferred_app_mode: None,
                    flush_menu_themes: None,
                };
            }
            type FarProc = unsafe extern "system" fn() -> isize;
            let by_ord = |ord: usize| -> Option<FarProc> {
                GetProcAddress(dll, ptr::without_provenance::<u8>(ord))
            };
            // SAFETY: Undocumented uxtheme.dll ordinals gated by Windows 10 1809 (17763) and
            // 1903 (18362) build checks above.
            let refresh_immersive_color_policy_state =
                by_ord(104).map(|p| std::mem::transmute::<FarProc, unsafe extern "system" fn()>(p));
            let allow_dark_mode_for_window = by_ord(133)
                .map(|p| std::mem::transmute::<FarProc, unsafe extern "system" fn(HWND, u8) -> u8>(p));
            let (allow_dark_mode_for_app, set_preferred_app_mode) = if build >= 18362 {
                (
                    None,
                    by_ord(135)
                        .map(|p| std::mem::transmute::<FarProc, unsafe extern "system" fn(i32) -> i32>(p)),
                )
            } else {
                (
                    by_ord(135)
                        .map(|p| std::mem::transmute::<FarProc, unsafe extern "system" fn(u8) -> u8>(p)),
                    None,
                )
            };
            let flush_menu_themes =
                by_ord(136).map(|p| std::mem::transmute::<FarProc, unsafe extern "system" fn()>(p));
            UxThemeFns {
                refresh_immersive_color_policy_state,
                allow_dark_mode_for_window,
                allow_dark_mode_for_app,
                set_preferred_app_mode,
                flush_menu_themes,
            }
        }
    })
}

pub fn is_high_contrast() -> bool {
    let mut hc = HIGHCONTRASTW::default();
    hc.cbSize = std::mem::size_of::<HIGHCONTRASTW>() as u32;
    unsafe {
        if SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            hc.cbSize,
            (&mut hc as *mut HIGHCONTRASTW).cast::<c_void>(),
            0,
        ) != 0
        {
            (hc.dwFlags & HCF_HIGHCONTRASTON) != 0
        } else {
            false
        }
    }
}

fn detect_theme_state() -> (ThemeMode, bool) {
    if is_high_contrast() {
        return (ThemeMode::HighContrast, false);
    }
    if windows_build_number() < 17763 {
        return (ThemeMode::Light, false);
    }
    let Some(hkey) = reg::open_read(PERSONALIZE_SUBKEY) else {
        return (ThemeMode::Light, false);
    };
    let app_dark = matches!(reg::read_dword(hkey, "AppsUseLightTheme"), Some(0));
    let sys_dark = matches!(reg::read_dword(hkey, "SystemUsesLightTheme"), Some(0));
    reg::close_key(hkey);
    let mode = if app_dark {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    (mode, sys_dark)
}

fn detect_app_theme_mode() -> ThemeMode {
    detect_theme_state().0
}

fn detect_system_dark() -> bool {
    detect_theme_state().1
}

const CACHE_UNSET: u8 = 0;

// Cached OS preferences updated in `refresh_system_theme()` to avoid per-message registry and
// `SystemParametersInfoW` calls in dialog/control procs.
static CACHED_APP_MODE: AtomicU8 = AtomicU8::new(CACHE_UNSET);
static CACHED_SYS_DARK: AtomicU8 = AtomicU8::new(CACHE_UNSET);
static CACHED_DARK_COMBO_SUBAPP: AtomicU8 = AtomicU8::new(CACHE_UNSET);
static CACHED_CLIENT_ANIM: AtomicU8 = AtomicU8::new(CACHE_UNSET);

// Optional override (0 = none, 1 = Light, 2 = Dark, 3 = HighContrast) used by automated tests.
static MODE_OVERRIDE: AtomicU8 = AtomicU8::new(0);

#[cfg(test)]
pub(crate) fn set_theme_override_for_test(mode: Option<ThemeMode>) {
    let v = match mode {
        None => 0,
        Some(ThemeMode::Light) => 1,
        Some(ThemeMode::Dark) => 2,
        Some(ThemeMode::HighContrast) => 3,
    };
    MODE_OVERRIDE.store(v, Ordering::Relaxed);
}

fn encode_theme_mode(mode: ThemeMode) -> u8 {
    match mode {
        ThemeMode::Light => 1,
        ThemeMode::Dark => 2,
        ThemeMode::HighContrast => 3,
    }
}

fn decode_theme_mode(v: u8) -> Option<ThemeMode> {
    match v {
        1 => Some(ThemeMode::Light),
        2 => Some(ThemeMode::Dark),
        3 => Some(ThemeMode::HighContrast),
        _ => None,
    }
}

fn cached_app_theme_mode() -> ThemeMode {
    if let Some(mode) = decode_theme_mode(CACHED_APP_MODE.load(Ordering::Relaxed)) {
        return mode;
    }
    let mode = detect_app_theme_mode();
    CACHED_APP_MODE.store(encode_theme_mode(mode), Ordering::Relaxed);
    mode
}

fn cached_system_dark() -> bool {
    match CACHED_SYS_DARK.load(Ordering::Relaxed) {
        1 => false,
        2 => true,
        _ => {
            let dark = detect_system_dark();
            CACHED_SYS_DARK.store(if dark { 2 } else { 1 }, Ordering::Relaxed);
            dark
        }
    }
}

pub fn current_mode() -> ThemeMode {
    if let Some(mode) = decode_theme_mode(MODE_OVERRIDE.load(Ordering::Relaxed)) {
        return mode;
    }
    cached_app_theme_mode()
}

pub fn is_dark_mode() -> bool {
    current_mode().is_dark()
}

/// Icon colors for standard push buttons (`Single` for Light/Dark or unthemed classic;
/// 6-element `States` matching `PBS_NORMAL`, `PBS_HOT`, `PBS_PRESSED`, `PBS_DISABLED`,
/// `PBS_DEFAULTED`, `PBS_STYLUSHOT` for themed High Contrast).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ButtonIconPalette {
    Single(COLORREF),
    States([COLORREF; 6]),
}

impl ButtonIconPalette {
    pub fn as_slice(&self) -> &[COLORREF] {
        match self {
            Self::Single(c) => std::slice::from_ref(c),
            Self::States(cs) => cs.as_slice(),
        }
    }
}

fn button_icon_palette_for_mode(
    mode: ThemeMode,
    sys_btn_text: COLORREF,
    sys_highlight_text: COLORREF,
    sys_gray_text: COLORREF,
    themed_states: Option<[Option<COLORREF>; 5]>,
) -> ButtonIconPalette {
    match mode {
        ThemeMode::Dark => ButtonIconPalette::Single(DARK_TEXT),
        ThemeMode::Light => ButtonIconPalette::Single(sys_btn_text),
        ThemeMode::HighContrast => match themed_states {
            Some([normal, hot, pressed, disabled, defaulted]) => {
                let normal_c = normal.unwrap_or(sys_btn_text);
                let hot_c = hot.unwrap_or(sys_highlight_text);
                let pressed_c = pressed.unwrap_or(sys_btn_text);
                let disabled_c = disabled.unwrap_or(sys_gray_text);
                let defaulted_c = defaulted.unwrap_or(sys_highlight_text);
                ButtonIconPalette::States([
                    normal_c,
                    hot_c,
                    pressed_c,
                    disabled_c,
                    defaulted_c,
                    hot_c,
                ])
            }
            None => ButtonIconPalette::Single(sys_btn_text),
        },
    }
}

pub fn button_icon_palette() -> ButtonIconPalette {
    let mode = current_mode();
    let sys_btn_text = unsafe { GetSysColor(COLOR_BTNTEXT) };
    let sys_highlight_text = unsafe { GetSysColor(COLOR_HIGHLIGHTTEXT) };
    let sys_gray_text = unsafe { GetSysColor(COLOR_GRAYTEXT) };
    let themed_states = if mode == ThemeMode::HighContrast {
        unsafe {
            // Use a null HWND so a previously applied DarkMode_Explorer theme does not shadow the lookup.
            let ht = OpenThemeData(ptr::null_mut(), to_wide("Button").as_ptr());
            if ht != 0 {
                let read = |state: i32| -> Option<COLORREF> {
                    let mut c: COLORREF = 0;
                    if GetThemeColor(ht, BP_PUSHBUTTON, state, TMT_TEXTCOLOR, &mut c) == 0 {
                        Some(c)
                    } else {
                        None
                    }
                };
                let states = [
                    read(PBS_NORMAL),
                    read(PBS_HOT),
                    read(PBS_PRESSED),
                    read(PBS_DISABLED),
                    read(PBS_DEFAULTED),
                ];
                CloseThemeData(ht);
                Some(states)
            } else {
                None
            }
        }
    } else {
        None
    };
    button_icon_palette_for_mode(
        mode,
        sys_btn_text,
        sys_highlight_text,
        sys_gray_text,
        themed_states,
    )
}

fn set_preferred_app_mode(mode: i32) {
    let ux = uxtheme();
    unsafe {
        if let Some(f) = ux.set_preferred_app_mode {
            f(mode);
        } else if let Some(f) = ux.allow_dark_mode_for_app {
            f(u8::from(mode == APP_MODE_ALLOW_DARK || mode == APP_MODE_FORCE_DARK));
        }
    }
}

fn allow_dark_mode_for_window(hwnd: HWND, allow: bool) {
    if let Some(f) = uxtheme().allow_dark_mode_for_window {
        unsafe {
            f(hwnd, u8::from(allow));
        }
    }
}

/// Initializes process-wide dark mode policy before any windows are created.
pub fn init_app_theme() {
    refresh_system_theme();
}

fn apply_system_theme_refresh(force_invalidate: bool) -> bool {
    let (mode, sys_dark) = detect_theme_state();
    let prev_mode = decode_theme_mode(CACHED_APP_MODE.swap(encode_theme_mode(mode), Ordering::Relaxed));
    let prev_sys = match CACHED_SYS_DARK.swap(if sys_dark { 2 } else { 1 }, Ordering::Relaxed) {
        1 => Some(false),
        2 => Some(true),
        _ => None,
    };
    let changed = prev_mode != Some(mode) || prev_sys != Some(sys_dark);
    if !changed && !force_invalidate {
        return false;
    }
    let ux = uxtheme();
    unsafe {
        if let Some(f) = ux.refresh_immersive_color_policy_state {
            f();
        }
    }
    CACHED_DARK_COMBO_SUBAPP.store(CACHE_UNSET, Ordering::Relaxed);
    CACHED_CLIENT_ANIM.store(CACHE_UNSET, Ordering::Relaxed);
    invalidate_cached_themes();
    if !mode.is_dark() {
        release_combo_scratch();
    }
    match mode {
        ThemeMode::Dark => set_preferred_app_mode(APP_MODE_ALLOW_DARK),
        ThemeMode::Light | ThemeMode::HighContrast => set_preferred_app_mode(APP_MODE_DEFAULT),
    }
    unsafe {
        if let Some(f) = ux.flush_menu_themes {
            f();
        }
    }
    true
}

/// Refreshes cached UxTheme dark mode policy and menu themes from the current OS setting.
/// Skips cache invalidation and menu flushes when the detected theme state is unchanged.
pub fn refresh_system_theme() {
    let _ = apply_system_theme_refresh(false);
}

/// Handles a theme-change window message, returning `true` when dialogs should sync their theme.
/// `SPI_SETCLIENTAREAANIMATION` only clears the animation preference cache without flushing themes.
pub fn refresh_system_theme_for_msg(msg: u32, wp: WPARAM, _lp: LPARAM) -> bool {
    if msg == WM_SETTINGCHANGE && wp == SPI_SETCLIENTAREAANIMATION as WPARAM {
        CACHED_CLIENT_ANIM.store(CACHE_UNSET, Ordering::Relaxed);
        return false;
    }
    let force_invalidate = matches!(msg, WM_THEMECHANGED | WM_SYSCOLORCHANGE);
    let _ = apply_system_theme_refresh(force_invalidate);
    true
}

fn popup_menu_theme_action(
    high_contrast: bool,
    sys_dark: bool,
    app_dark: bool,
    has_set_preferred_app_mode: bool,
    has_allow_dark_mode_for_app: bool,
) -> Option<(i32, bool)> {
    if high_contrast || (!has_set_preferred_app_mode && !has_allow_dark_mode_for_app) {
        return None;
    }
    if sys_dark != app_dark {
        if sys_dark {
            if has_set_preferred_app_mode {
                Some((APP_MODE_FORCE_DARK, true))
            } else {
                // AllowDarkModeForApp(bool) cannot force dark menus when AppsUseLightTheme=1.
                Some((APP_MODE_DEFAULT, false))
            }
        } else {
            Some((APP_MODE_FORCE_LIGHT, false))
        }
    } else if sys_dark {
        Some((APP_MODE_ALLOW_DARK, true))
    } else {
        Some((APP_MODE_DEFAULT, false))
    }
}

/// Configures UxTheme for the system tray context menu to match `SystemUsesLightTheme`.
/// Returns `true` when the popup menu will actually render with a dark background.
pub fn prepare_popup_menu_theme() -> bool {
    let app_mode = current_mode();
    let sys_dark = cached_system_dark();
    let app_dark = app_mode.is_dark();
    let ux = uxtheme();
    let Some((mode, dark_menu)) = popup_menu_theme_action(
        app_mode == ThemeMode::HighContrast,
        sys_dark,
        app_dark,
        ux.set_preferred_app_mode.is_some(),
        ux.allow_dark_mode_for_app.is_some(),
    ) else {
        return false;
    };
    set_preferred_app_mode(mode);
    unsafe {
        if let Some(f) = ux.flush_menu_themes {
            f();
        }
    }
    dark_menu
}

/// Restores the process-wide app theme preference after a tray context menu closes.
pub fn restore_app_theme() {
    let mode = current_mode();
    set_preferred_app_mode(if mode.is_dark() {
        APP_MODE_ALLOW_DARK
    } else {
        APP_MODE_DEFAULT
    });
    unsafe {
        if let Some(f) = uxtheme().flush_menu_themes {
            f();
        }
    }
}

/// Returns `true` if a window message indicates a theme or High Contrast change.
pub fn is_theme_change_msg(msg: u32, wp: WPARAM, lp: LPARAM) -> bool {
    match msg {
        WM_THEMECHANGED | WM_SYSCOLORCHANGE => true,
        WM_SETTINGCHANGE => {
            if wp == SPI_SETHIGHCONTRAST as WPARAM || wp == SPI_SETCLIENTAREAANIMATION as WPARAM {
                return true;
            }
            if lp == 0 {
                return wp == 0 || wp == SPI_SETNONCLIENTMETRICS as WPARAM;
            }
            let ptr = lp as *const u16;
            let s = unsafe {
                let mut len = 0usize;
                while len < 64 && *ptr.add(len) != 0 {
                    len += 1;
                }
                from_wide(std::slice::from_raw_parts(ptr, len))
            };
            s.eq_ignore_ascii_case("ImmersiveColorSet")
        }
        _ => false,
    }
}

fn class_name_buf(hwnd: HWND, buf: &mut [u16; 32]) -> usize {
    let len = unsafe { GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    if len > 0 { len as usize } else { 0 }
}

fn eq_ascii_wide(wide: &[u16], ascii: &str) -> bool {
    wide.len() == ascii.len()
        && wide
            .iter()
            .zip(ascii.bytes())
            .all(|(&w, b)| w <= 0x7F && (w as u8).eq_ignore_ascii_case(&b))
}

fn is_class(hwnd: HWND, name: &str) -> bool {
    let mut buf = [0u16; 32];
    let len = class_name_buf(hwnd, &mut buf);
    eq_ascii_wide(&buf[..len], name)
}

fn apply_dwm_dark_mode(hwnd: HWND, dark: bool) {
    let build = windows_build_number();
    if build < 17763 {
        return;
    }
    let attr = if build >= 18985 {
        DWMWA_USE_IMMERSIVE_DARK_MODE as u32
    } else {
        DWMWA_USE_IMMERSIVE_DARK_MODE_BEFORE_20H1
    };
    let val: i32 = i32::from(dark);
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            attr,
            (&val as *const i32).cast::<c_void>(),
            std::mem::size_of::<i32>() as u32,
        );
    }
}

fn set_window_theme_opt(hwnd: HWND, subapp: Option<&str>, sub_id: Option<&str>) {
    let w_app = subapp.map(to_wide);
    let w_id = sub_id.map(to_wide);
    unsafe {
        SetWindowTheme(
            hwnd,
            w_app.as_ref().map_or(ptr::null(), |v| v.as_ptr()),
            w_id.as_ref().map_or(ptr::null(), |v| v.as_ptr()),
        );
    }
}

fn color_luminance(c: COLORREF) -> u32 {
    let r = c & 0xFF;
    let g = (c >> 8) & 0xFF;
    let b = (c >> 16) & 0xFF;
    (2126 * r + 7152 * g + 722 * b) / 10_000
}

fn select_dark_combo_subapp(text_color: Option<COLORREF>) -> &'static str {
    // Windows 11 24H2+ provides DarkMode_DarkTheme::ComboBox with rounded corners and light text;
    // older builds silently fall back to the light ComboBox theme (missing or dark TMT_TEXTCOLOR).
    if matches!(text_color, Some(c) if color_luminance(c) > 128) {
        "DarkMode_DarkTheme"
    } else {
        "DarkMode_CFD"
    }
}

fn dark_combo_subapp() -> &'static str {
    match CACHED_DARK_COMBO_SUBAPP.load(Ordering::Relaxed) {
        1 => "DarkMode_CFD",
        2 => "DarkMode_DarkTheme",
        _ => {
            let text_color = unsafe {
                // Use a null HWND so a previously applied SetWindowTheme does not shadow the lookup.
                let ht = OpenThemeData(ptr::null_mut(), to_wide("DarkMode_DarkTheme::ComboBox").as_ptr());
                if ht != 0 {
                    let mut color: COLORREF = 0;
                    let hr = GetThemeColor(ht, CP_READONLY, CBRO_NORMAL, TMT_TEXTCOLOR, &mut color);
                    CloseThemeData(ht);
                    if hr == 0 { Some(color) } else { None }
                } else {
                    None
                }
            };
            let subapp = select_dark_combo_subapp(text_color);
            CACHED_DARK_COMBO_SUBAPP.store(
                if subapp == "DarkMode_DarkTheme" { 2 } else { 1 },
                Ordering::Relaxed,
            );
            subapp
        }
    }
}

/// Returns `(subapp, sub_id)` for `ListBox` and `ComboLBox` (`ComboBox` popup list).
///
/// Restricting `DarkMode_Explorer` to `"ScrollBar"` keeps the scrollbar dark while avoiding
/// the Windows 11 rendering bug where applying `DarkMode_Explorer` to the whole list draws
/// the selected/hovered item as a solid white rectangle with unreadable white text.
fn list_theme_parts(dark: bool) -> (Option<&'static str>, Option<&'static str>) {
    if dark {
        (Some("DarkMode_Explorer"), Some("ScrollBar"))
    } else {
        (None, None)
    }
}

fn apply_child_theme(child: HWND, dark: bool) {
    if child.is_null() || unsafe { IsWindow(child) == 0 } {
        return;
    }
    allow_dark_mode_for_window(child, dark);

    let mut buf = [0u16; 32];
    let len = class_name_buf(child, &mut buf);
    let cls = &buf[..len];

    if eq_ascii_wide(cls, "Button") {
        let style = unsafe { GetWindowLongPtrW(child, GWL_STYLE) } as i32;
        let btn_type = style & BS_TYPEMASK;
        set_window_theme_opt(child, if dark { Some("DarkMode_Explorer") } else { None }, None);
        if matches!(btn_type, BS_AUTOCHECKBOX | BS_CHECKBOX | BS_GROUPBOX) {
            unsafe {
                SetWindowSubclass(child, Some(dark_ctrl_subclass), DARK_SUBCLASS_ID, 0);
            }
        }
    } else if eq_ascii_wide(cls, "Edit") {
        set_window_theme_opt(child, if dark { Some("DarkMode_Explorer") } else { None }, None);
        unsafe {
            SetWindowSubclass(child, Some(dark_ctrl_subclass), DARK_SUBCLASS_ID, 0);
        }
    } else if eq_ascii_wide(cls, "ListBox") {
        let (subapp, sub_id) = list_theme_parts(dark);
        set_window_theme_opt(child, subapp, sub_id);
        unsafe {
            SetWindowSubclass(child, Some(dark_ctrl_subclass), DARK_SUBCLASS_ID, 0);
        }
    } else if eq_ascii_wide(cls, "ComboBox") {
        let subapp = if dark {
            Some(dark_combo_subapp())
        } else {
            None
        };
        set_window_theme_opt(child, subapp, None);
        let style = unsafe { GetWindowLongPtrW(child, GWL_STYLE) } as i32;
        if (style & 0x0F) == CBS_DROPDOWNLIST {
            let custom_paint = usize::from(subapp == Some("DarkMode_DarkTheme"));
            unsafe {
                SetWindowSubclass(child, Some(dark_ctrl_subclass), DARK_SUBCLASS_ID, custom_paint);
            }
            if custom_paint == 0 {
                clear_combo_state(child);
            }
        }
        unsafe {
            let mut cbi = COMBOBOXINFO::default();
            cbi.cbSize = std::mem::size_of::<COMBOBOXINFO>() as u32;
            if GetComboBoxInfo(child, &mut cbi) != 0 && !cbi.hwndList.is_null() {
                allow_dark_mode_for_window(cbi.hwndList, dark);
                let (subapp, sub_id) = list_theme_parts(dark);
                set_window_theme_opt(cbi.hwndList, subapp, sub_id);
                SetWindowSubclass(cbi.hwndList, Some(dark_ctrl_subclass), DARK_SUBCLASS_ID, 0);
            }
        }
    }
}

unsafe extern "system" fn enum_child_apply_theme(child: HWND, lp: LPARAM) -> i32 {
    apply_child_theme(child, lp != 0);
    1
}

fn darkened_windows() -> &'static Mutex<HashSet<usize>> {
    static SET: OnceLock<Mutex<HashSet<usize>>> = OnceLock::new();
    SET.get_or_init(|| Mutex::new(HashSet::new()))
}

/// Removes `hwnd` from the set of dialogs that have had dark mode applied.
pub fn forget_dialog_window(hwnd: HWND) {
    if !hwnd.is_null() {
        darkened_windows().lock().unwrap().remove(&(hwnd as usize));
    }
}

fn apply_dialog_theme_for_mode(hwnd: HWND, mode: ThemeMode) -> ThemeMode {
    let dark = mode.is_dark();
    if hwnd.is_null() || unsafe { IsWindow(hwnd) == 0 } {
        return mode;
    }
    let key = hwnd as usize;
    let had_dark = {
        let mut set = darkened_windows().lock().unwrap();
        if dark {
            !set.insert(key)
        } else {
            set.remove(&key)
        }
    };
    let visible = unsafe { IsWindowVisible(hwnd) != 0 };
    // Newly created Light/High-Contrast windows already carry default native themes and need
    // no SetWindowTheme/subclass pass; hidden windows skip synchronous RDW_UPDATENOW so ShowWindow
    // performs the single initial paint.
    if dark || had_dark {
        allow_dark_mode_for_window(hwnd, dark);
        apply_dwm_dark_mode(hwnd, dark);
        unsafe {
            EnumChildWindows(hwnd, Some(enum_child_apply_theme), isize::from(dark));
        }
    }
    let base_flags = RDW_INVALIDATE | RDW_ERASE | RDW_FRAME | RDW_ALLCHILDREN;
    if visible {
        unsafe {
            RedrawWindow(hwnd, ptr::null(), ptr::null_mut(), base_flags | RDW_UPDATENOW);
        }
    } else if dark || had_dark {
        unsafe {
            RedrawWindow(hwnd, ptr::null(), ptr::null_mut(), base_flags);
        }
    }
    mode
}

/// Applies the current theme (Light / Dark / High Contrast) to a dialog and its child controls.
/// Returns the applied `ThemeMode`.
pub fn apply_dialog_theme(hwnd: HWND) -> ThemeMode {
    apply_dialog_theme_for_mode(hwnd, current_mode())
}

/// Handles dialog background and child control color messages in dark mode.
/// Returns `Some(lresult)` when handled.
pub fn handle_dialog_message(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    if !is_dark_mode() {
        return None;
    }
    match msg {
        WM_ERASEBKGND => {
            let hdc = wp as HDC;
            if !hdc.is_null() {
                let mut rc = RECT::default();
                unsafe {
                    GetClientRect(hwnd, &mut rc);
                    FillRect(hdc, &rc, bg_brush());
                }
            }
            Some(1)
        }
        WM_CTLCOLORDLG => Some(bg_brush() as LRESULT),
        WM_CTLCOLORBTN => {
            let hdc = wp as HDC;
            unsafe {
                SetTextColor(hdc, DARK_TEXT);
                SetBkColor(hdc, DARK_BG);
            }
            Some(bg_brush() as LRESULT)
        }
        WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
            let hdc = wp as HDC;
            let ctrl = lp as HWND;
            let enabled = !ctrl.is_null() && unsafe { IsWindowEnabled(ctrl) != 0 };
            unsafe {
                SetTextColor(hdc, if enabled { DARK_TEXT } else { DARK_TEXT_DISABLED });
                SetBkColor(hdc, DARK_CTRL_BG);
            }
            Some(ctrl_brush() as LRESULT)
        }
        WM_CTLCOLORSTATIC => {
            let hdc = wp as HDC;
            let ctrl = lp as HWND;
            let enabled = !ctrl.is_null() && unsafe { IsWindowEnabled(ctrl) != 0 };
            let text_color = if enabled { DARK_TEXT } else { DARK_TEXT_DISABLED };
            if !ctrl.is_null() && is_class(ctrl, "Edit") {
                // Read-only and disabled EDIT controls send WM_CTLCOLORSTATIC instead of WM_CTLCOLOREDIT.
                unsafe {
                    SetTextColor(hdc, text_color);
                    SetBkColor(hdc, DARK_CTRL_BG);
                }
                Some(ctrl_brush() as LRESULT)
            } else {
                unsafe {
                    SetTextColor(hdc, text_color);
                    SetBkColor(hdc, DARK_BG);
                }
                Some(bg_brush() as LRESULT)
            }
        }
        _ => None,
    }
}

fn dpi_for_window(hwnd: HWND) -> u32 {
    let d = unsafe { GetDpiForWindow(hwnd) };
    if d != 0 {
        d
    } else {
        let sd = unsafe { GetDpiForSystem() };
        if sd == 0 { 96 } else { sd }
    }
}

pub(crate) fn scale(px: i32, dpi: u32) -> i32 {
    let v = px as i64;
    let d = dpi as i64;
    if v >= 0 {
        ((v * d + 48) / 96) as i32
    } else {
        -(((-v) * d + 48) / 96) as i32
    }
}

/// Paints the dark rounded client-edge frame and returns `true` when the window had
/// `WS_EX_CLIENTEDGE` and was handled.
fn paint_client_edge_border(hwnd: HWND) -> bool {
    let ex_style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
    if (ex_style & WS_EX_CLIENTEDGE) == 0 {
        return false;
    }
    let dpi = dpi_for_window(hwnd);
    let edge_x = unsafe { GetSystemMetricsForDpi(SM_CXEDGE, dpi) }.max(1);
    let edge_y = unsafe { GetSystemMetricsForDpi(SM_CYEDGE, dpi) }.max(1);
    let mut rc = RECT::default();
    unsafe {
        if GetWindowRect(hwnd, &mut rc) == 0 {
            return true;
        }
    }
    let w = rc.right - rc.left;
    let h = rc.bottom - rc.top;
    if w <= edge_x * 2 || h <= edge_y * 2 {
        return true;
    }
    let focused = unsafe { GetFocus() == hwnd };

    unsafe {
        let hdc = GetWindowDC(hwnd);
        if hdc.is_null() {
            return true;
        }
        let old_brush = SelectObject(hdc, ctrl_brush());
        let mid_h = h - edge_y * 2;
        PatBlt(hdc, 0, 0, w, edge_y, PATCOPY);
        PatBlt(hdc, 0, h - edge_y, w, edge_y, PATCOPY);
        PatBlt(hdc, 0, edge_y, edge_x, mid_h, PATCOPY);
        PatBlt(hdc, w - edge_x, edge_y, edge_x, mid_h, PATCOPY);

        let pen = if focused { border_focus_pen() } else { border_pen() };
        let old_pen = SelectObject(hdc, pen);
        SelectObject(hdc, GetStockObject(NULL_BRUSH));
        let radius = scale(3, dpi);
        RoundRect(hdc, 0, 0, w, h, radius, radius);
        SelectObject(hdc, old_pen);
        SelectObject(hdc, old_brush);
        ReleaseDC(hwnd, hdc);
    }
    true
}

fn paint_popup_border(hwnd: HWND) {
    let mut rc = RECT::default();
    if unsafe { GetWindowRect(hwnd, &mut rc) } == 0 {
        return;
    }
    let w = rc.right - rc.left;
    let h = rc.bottom - rc.top;
    if w <= 0 || h <= 0 {
        return;
    }
    unsafe {
        let hdc = GetWindowDC(hwnd);
        if hdc.is_null() {
            return;
        }
        let border_rc = RECT { left: 0, top: 0, right: w, bottom: h };
        FrameRect(hdc, &border_rc, border_brush());
        ReleaseDC(hwnd, hdc);
    }
}

fn paint_dark_checkbox(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
    if hdc.is_null() {
        return;
    }
    let mut rc = RECT::default();
    unsafe { GetClientRect(hwnd, &mut rc) };
    let dpi = dpi_for_window(hwnd);
    let enabled = unsafe { IsWindowEnabled(hwnd) != 0 };
    let checked = unsafe { SendMessageW(hwnd, BM_GETCHECK, 0, 0) } == BST_CHECKED as LRESULT;
    let state = unsafe { SendMessageW(hwnd, BM_GETSTATE, 0, 0) } as u32;
    let pushed = (state & BST_PUSHED) != 0;
    let hot = (state & BST_HOT) != 0;
    let focused = (state & BST_FOCUS) != 0;
    let ui_state = unsafe { SendMessageW(hwnd, WM_QUERYUISTATE, 0, 0) } as u32;

    unsafe {
        FillRect(hdc, &rc, bg_brush());

        let font = SendMessageW(hwnd, WM_GETFONT, 0, 0) as HFONT;
        let old_font = if !font.is_null() {
            SelectObject(hdc, font)
        } else {
            ptr::null_mut()
        };

        let box_size = scale(14, dpi).max(12);
        let box_top = (rc.bottom - rc.top - box_size) / 2;
        let box_rc = RECT {
            left: rc.left,
            top: box_top,
            right: rc.left + box_size,
            bottom: box_top + box_size,
        };

        let theme_part_state = match (checked, enabled, pushed, hot) {
            (true, false, _, _) => CBS_CHECKEDDISABLED,
            (true, true, true, _) => CBS_CHECKEDPRESSED,
            (true, true, false, true) => CBS_CHECKEDHOT,
            (true, true, false, false) => CBS_CHECKEDNORMAL,
            (false, false, _, _) => CBS_UNCHECKEDDISABLED,
            (false, true, true, _) => CBS_UNCHECKEDPRESSED,
            (false, true, false, true) => CBS_UNCHECKEDHOT,
            (false, true, false, false) => CBS_UNCHECKEDNORMAL,
        };

        let htheme = cached_button_theme(hwnd);
        let drew_themed = htheme != 0
            && DrawThemeBackground(htheme, hdc, BP_CHECKBOX, theme_part_state, &box_rc, ptr::null())
                == 0;
        if !drew_themed {
            let fill_color = if checked && enabled {
                DARK_CHECK_ACCENT
            } else if hot || pushed {
                DARK_CHECK_FILL_HOT
            } else {
                DARK_CTRL_BG
            };
            let border_color = if !enabled {
                DARK_BORDER
            } else if checked {
                DARK_CHECK_ACCENT
            } else {
                DARK_CHECK_BORDER
            };
            let brush = CreateSolidBrush(fill_color);
            let pen = CreatePen(PS_SOLID, 1, border_color);
            let old_b = SelectObject(hdc, brush);
            let old_p = SelectObject(hdc, pen);
            let r = scale(3, dpi);
            RoundRect(hdc, box_rc.left, box_rc.top, box_rc.right, box_rc.bottom, r, r);
            SelectObject(hdc, old_b);
            SelectObject(hdc, old_p);
            DeleteObject(brush);
            DeleteObject(pen);
        }

        let text = get_window_text(hwnd);
        let wtext = to_wide(&text);
        let gap = scale(6, dpi);
        let mut text_rc = RECT {
            left: box_rc.right + gap,
            top: rc.top,
            right: rc.right,
            bottom: rc.bottom,
        };
        let mut dt_flags = DT_LEFT | DT_VCENTER | DT_SINGLELINE;
        if (ui_state & UISF_HIDEACCEL) != 0 {
            dt_flags |= DT_HIDEPREFIX;
        }
        SetBkMode(hdc, TRANSPARENT as i32);
        SetTextColor(hdc, if enabled { DARK_TEXT } else { DARK_TEXT_DISABLED });
        DrawTextW(hdc, wtext.as_ptr(), -1, &mut text_rc, dt_flags);

        if focused && (ui_state & UISF_HIDEFOCUS) == 0 && !text.is_empty() {
            let mut sz = windows_sys::Win32::Foundation::SIZE::default();
            GetTextExtentPoint32W(hdc, wtext.as_ptr(), (wtext.len() - 1) as i32, &mut sz);
            let focus_rc = RECT {
                left: (text_rc.left - 1).max(box_rc.right + 1),
                top: ((rc.bottom - sz.cy) / 2 - 1).max(rc.top),
                right: (text_rc.left + sz.cx + 2).min(rc.right),
                bottom: ((rc.bottom + sz.cy) / 2 + 1).min(rc.bottom),
            };
            SetTextColor(hdc, DARK_TEXT);
            SetBkColor(hdc, DARK_BG);
            DrawFocusRect(hdc, &focus_rc);
        }

        if !old_font.is_null() {
            SelectObject(hdc, old_font);
        }
        EndPaint(hwnd, &ps);
    }
}

fn paint_dark_groupbox(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
    if hdc.is_null() {
        return;
    }
    let mut rc = RECT::default();
    unsafe { GetClientRect(hwnd, &mut rc) };
    let dpi = dpi_for_window(hwnd);
    let enabled = unsafe { IsWindowEnabled(hwnd) != 0 };
    let text = get_window_text(hwnd);
    let wtext = to_wide(&text);

    unsafe {
        let font = SendMessageW(hwnd, WM_GETFONT, 0, 0) as HFONT;
        let old_font = if !font.is_null() {
            SelectObject(hdc, font)
        } else {
            ptr::null_mut()
        };

        let mut sz = windows_sys::Win32::Foundation::SIZE::default();
        if !text.is_empty() {
            GetTextExtentPoint32W(hdc, wtext.as_ptr(), (wtext.len() - 1) as i32, &mut sz);
        }
        let line_top = if sz.cy > 0 { sz.cy / 2 } else { scale(6, dpi) };
        let text_left = scale(9, dpi);
        let pad_x = scale(4, dpi);

        if !text.is_empty() {
            let mut text_rc = RECT {
                left: text_left,
                top: 0,
                right: (text_left + sz.cx + pad_x).min(rc.right),
                bottom: sz.cy.min(rc.bottom),
            };
            SetBkMode(hdc, OPAQUE as i32);
            SetBkColor(hdc, DARK_BG);
            SetTextColor(hdc, if enabled { DARK_TEXT } else { DARK_TEXT_DISABLED });
            DrawTextW(
                hdc,
                wtext.as_ptr(),
                -1,
                &mut text_rc,
                DT_LEFT | DT_SINGLELINE | DT_HIDEPREFIX,
            );
            ExcludeClipRect(
                hdc,
                text_left - pad_x,
                0,
                text_left + sz.cx + pad_x,
                sz.cy + 1,
            );
        }

        let old_pen = SelectObject(hdc, border_pen());
        let old_brush = SelectObject(hdc, GetStockObject(NULL_BRUSH));
        let radius = scale(6, dpi);
        RoundRect(hdc, rc.left, line_top, rc.right, rc.bottom, radius, radius);
        SelectObject(hdc, old_brush);
        SelectObject(hdc, old_pen);

        if !old_font.is_null() {
            SelectObject(hdc, old_font);
        }
        EndPaint(hwnd, &ps);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
enum ComboVisualState {
    Normal = 1,
    Hot = 2,
    Pressed = 3,
    Disabled = 4,
}

impl ComboVisualState {
    fn from_flags(enabled: bool, hot: bool, pressed: bool) -> Self {
        if !enabled {
            Self::Disabled
        } else if pressed {
            Self::Pressed
        } else if hot {
            Self::Hot
        } else {
            Self::Normal
        }
    }

    fn colors(self) -> (COLORREF, COLORREF, COLORREF) {
        // Windows 11 DarkMode_DarkTheme hover (#313131) is only +4 RGB above normal (#2D2D2D),
        // so lift both fill and border on hover for clearer feedback while staying in the dark palette.
        match self {
            Self::Disabled => (DARK_COMBO_BG_DISABLED, DARK_COMBO_BORDER_DISABLED, DARK_TEXT_DISABLED),
            Self::Pressed => (DARK_COMBO_BG_PRESSED, DARK_COMBO_BORDER, DARK_TEXT),
            Self::Hot => (DARK_COMBO_BG_HOT, DARK_COMBO_BORDER_HOT, DARK_TEXT),
            Self::Normal => (DARK_COMBO_BG, DARK_COMBO_BORDER, DARK_TEXT),
        }
    }
}

fn ease_out_cubic(t: f32) -> f32 {
    let u = 1.0 - t.clamp(0.0, 1.0);
    1.0 - u * u * u
}

#[derive(Clone, Copy)]
struct ComboRects {
    item: RECT,
    button: RECT,
}

struct ComboAnim {
    flags: u8,
    state: ComboVisualState,
    from_fill: COLORREF,
    from_border: COLORREF,
    to_fill: COLORREF,
    to_border: COLORREF,
    start: Instant,
    duration_ms: u32,
    timer_active: bool,
    htheme: isize,
    theme_loaded: bool,
    transition_durations: [i32; 16],
    cached_text: Vec<u16>,
    text_dirty: bool,
    cached_rects: Option<ComboRects>,
    cached_size: (i32, i32),
    cached_dpi: u32,
}

impl ComboAnim {
    fn new(state: ComboVisualState, now: Instant) -> Self {
        let (fill, border, _) = state.colors();
        Self {
            flags: 0,
            state,
            from_fill: fill,
            from_border: border,
            to_fill: fill,
            to_border: border,
            start: now,
            duration_ms: 0,
            timer_active: false,
            htheme: 0,
            theme_loaded: false,
            transition_durations: [-1; 16],
            cached_text: Vec::new(),
            text_dirty: true,
            cached_rects: None,
            cached_size: (0, 0),
            cached_dpi: 0,
        }
    }

    fn invalidate_theme(&mut self) -> isize {
        let old = self.htheme;
        self.htheme = 0;
        self.theme_loaded = false;
        self.transition_durations = [-1; 16];
        self.cached_rects = None;
        self.text_dirty = true;
        old
    }

    fn sample(&self, now: Instant) -> (COLORREF, COLORREF, bool) {
        if self.duration_ms == 0 {
            return (self.to_fill, self.to_border, true);
        }
        let elapsed_ms = now.saturating_duration_since(self.start).as_secs_f32() * 1000.0;
        let raw_t = (elapsed_ms / self.duration_ms as f32).clamp(0.0, 1.0);
        let t = ease_out_cubic(raw_t);
        (
            blend_colorref(self.from_fill, self.to_fill, t),
            blend_colorref(self.from_border, self.to_border, t),
            raw_t >= 1.0,
        )
    }

    fn transition_to(&mut self, next: ComboVisualState, now: Instant, duration_ms: u32) -> bool {
        if self.state == next {
            return false;
        }
        let (cur_fill, cur_border, _) = self.sample(now);
        let (next_fill, next_border, _) = next.colors();
        self.state = next;
        self.from_fill = cur_fill;
        self.from_border = cur_border;
        self.to_fill = next_fill;
        self.to_border = next_border;
        self.start = now;
        self.duration_ms = duration_ms;
        true
    }
}

struct ComboScratch {
    mem_dc: HDC,
    hbmp: HBITMAP,
    old_bmp: *mut c_void,
    bits: *mut u32,
    cap_w: i32,
    cap_h: i32,
}

impl Default for ComboScratch {
    fn default() -> Self {
        Self {
            mem_dc: ptr::null_mut(),
            hbmp: ptr::null_mut(),
            old_bmp: ptr::null_mut(),
            bits: ptr::null_mut(),
            cap_w: 0,
            cap_h: 0,
        }
    }
}

impl ComboScratch {
    unsafe fn release(&mut self) {
        if !self.mem_dc.is_null() {
            if !self.old_bmp.is_null() {
                unsafe { SelectObject(self.mem_dc, self.old_bmp) };
                self.old_bmp = ptr::null_mut();
            }
            unsafe { DeleteDC(self.mem_dc) };
            self.mem_dc = ptr::null_mut();
        }
        if !self.hbmp.is_null() {
            unsafe { DeleteObject(self.hbmp) };
            self.hbmp = ptr::null_mut();
        }
        self.bits = ptr::null_mut();
        self.cap_w = 0;
        self.cap_h = 0;
    }

    unsafe fn ensure(&mut self, hdc: HDC, w: i32, h: i32) -> Option<(HDC, &mut [u32], usize)> {
        if w <= 0 || h <= 0 {
            return None;
        }
        if self.mem_dc.is_null() || self.hbmp.is_null() || w > self.cap_w || h > self.cap_h {
            let new_w = w.max(self.cap_w);
            let new_h = h.max(self.cap_h);
            let px_count = pixel_count(new_w, new_h)?;
            unsafe { self.release() };
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: new_w,
                    biHeight: -new_h, // top-down DIB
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
            let hbmp = unsafe {
                CreateDIBSection(hdc, &bmi, DIB_RGB_COLORS, &mut bits, ptr::null_mut(), 0)
            };
            let mem_dc = unsafe { CreateCompatibleDC(hdc) };
            let px_ptr = bits.cast::<u32>();
            if hbmp.is_null() || px_ptr.is_null() || mem_dc.is_null() {
                if !mem_dc.is_null() {
                    unsafe { DeleteDC(mem_dc) };
                }
                if !hbmp.is_null() {
                    unsafe { DeleteObject(hbmp) };
                }
                return None;
            }
            let old_bmp = unsafe { SelectObject(mem_dc, hbmp) };
            let _ = px_count;
            self.mem_dc = mem_dc;
            self.hbmp = hbmp;
            self.old_bmp = old_bmp;
            self.bits = px_ptr;
            self.cap_w = new_w;
            self.cap_h = new_h;
        }
        let total = pixel_count(self.cap_w, self.cap_h)?;
        // `CreateDIBSection` guarantees 4-byte alignment for 32-bpp DIB buffers.
        let pixels = unsafe { std::slice::from_raw_parts_mut(self.bits, total) };
        Some((self.mem_dc, pixels, self.cap_w as usize))
    }
}

impl Drop for ComboScratch {
    fn drop(&mut self) {
        unsafe { self.release() };
    }
}

thread_local! {
    static COMBO_SCRATCH: RefCell<ComboScratch> = RefCell::new(ComboScratch::default());
}

fn release_combo_scratch() {
    COMBO_SCRATCH.with(|s| unsafe { s.borrow_mut().release() });
}

fn button_themes() -> &'static Mutex<HashMap<usize, isize>> {
    static MAP: OnceLock<Mutex<HashMap<usize, isize>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

fn cached_button_theme(hwnd: HWND) -> isize {
    let key = hwnd as usize;
    if let Some(&ht) = button_themes().lock().unwrap().get(&key) {
        return ht;
    }
    let ht = unsafe { OpenThemeData(hwnd, to_wide("Button").as_ptr()) };
    button_themes().lock().unwrap().insert(key, ht);
    ht
}

fn clear_button_theme(hwnd: HWND) {
    if let Some(ht) = button_themes().lock().unwrap().remove(&(hwnd as usize)) {
        if ht != 0 {
            unsafe { CloseThemeData(ht) };
        }
    }
}

fn invalidate_cached_themes() {
    let old_btn: Vec<isize> = button_themes()
        .lock()
        .unwrap()
        .drain()
        .map(|(_, ht)| ht)
        .collect();
    for ht in old_btn {
        if ht != 0 {
            unsafe { CloseThemeData(ht) };
        }
    }
    let old_combo: Vec<isize> = {
        let mut map = combo_states().lock().unwrap();
        map.values_mut().map(|s| s.invalidate_theme()).collect()
    };
    for ht in old_combo {
        if ht != 0 {
            unsafe { CloseThemeData(ht) };
        }
    }
}

fn combo_states() -> &'static Mutex<HashMap<usize, ComboAnim>> {
    static STATES: OnceLock<Mutex<HashMap<usize, ComboAnim>>> = OnceLock::new();
    STATES.get_or_init(|| Mutex::new(HashMap::new()))
}

fn combo_flags(hwnd: HWND) -> u8 {
    combo_states()
        .lock()
        .unwrap()
        .get(&(hwnd as usize))
        .map_or(0, |s| s.flags)
}

fn update_combo_flags(hwnd: HWND, f: impl FnOnce(u8) -> u8) -> bool {
    let mut map = combo_states().lock().unwrap();
    let key = hwnd as usize;
    let entry = map.entry(key).or_insert_with(|| {
        let enabled = unsafe { IsWindowEnabled(hwnd) != 0 };
        ComboAnim::new(ComboVisualState::from_flags(enabled, false, false), Instant::now())
    });
    let old = entry.flags;
    entry.flags = f(old);
    old != entry.flags
}

fn invalidate_combo_text(hwnd: HWND) {
    if let Some(entry) = combo_states().lock().unwrap().get_mut(&(hwnd as usize)) {
        entry.text_dirty = true;
    }
}

fn invalidate_combo_layout(hwnd: HWND) {
    if let Some(entry) = combo_states().lock().unwrap().get_mut(&(hwnd as usize)) {
        entry.cached_rects = None;
    }
}

fn invalidate_combo_theme(hwnd: HWND) {
    let old_ht = combo_states()
        .lock()
        .unwrap()
        .get_mut(&(hwnd as usize))
        .map_or(0, |entry| entry.invalidate_theme());
    if old_ht != 0 {
        unsafe { CloseThemeData(old_ht) };
    }
}

fn clear_combo_state(hwnd: HWND) {
    let (removed, is_empty) = {
        let mut map = combo_states().lock().unwrap();
        let removed = map.remove(&(hwnd as usize));
        (removed, map.is_empty())
    };
    if let Some(s) = removed {
        if s.timer_active {
            unsafe { KillTimer(hwnd, COMBO_ANIM_TIMER_ID) };
        }
        if s.htheme != 0 {
            unsafe { CloseThemeData(s.htheme) };
        }
    }
    if is_empty {
        release_combo_scratch();
    }
}

fn query_client_area_animations_enabled() -> bool {
    let mut enabled: i32 = 1;
    unsafe {
        if SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            (&mut enabled as *mut i32).cast::<c_void>(),
            0,
        ) != 0
        {
            enabled != 0
        } else {
            true
        }
    }
}

fn client_area_animations_enabled() -> bool {
    match CACHED_CLIENT_ANIM.load(Ordering::Relaxed) {
        1 => false,
        2 => true,
        _ => {
            let enabled = query_client_area_animations_enabled();
            CACHED_CLIENT_ANIM.store(if enabled { 2 } else { 1 }, Ordering::Relaxed);
            enabled
        }
    }
}

fn ensure_combo_theme(hwnd: HWND) -> isize {
    let key = hwnd as usize;
    {
        let map = combo_states().lock().unwrap();
        if let Some(entry) = map.get(&key) {
            if entry.theme_loaded {
                return entry.htheme;
            }
        }
    }
    let ht = unsafe { OpenThemeData(hwnd, to_wide("ComboBox").as_ptr()) };
    let mut map = combo_states().lock().unwrap();
    if let Some(entry) = map.get_mut(&key) {
        if entry.htheme != 0 && entry.htheme != ht {
            let old = entry.htheme;
            entry.htheme = ht;
            entry.theme_loaded = true;
            drop(map);
            unsafe { CloseThemeData(old) };
            return ht;
        }
        entry.htheme = ht;
        entry.theme_loaded = true;
        return ht;
    }
    drop(map);
    if ht != 0 {
        unsafe { CloseThemeData(ht) };
    }
    0
}

fn combo_transition_idx(from: ComboVisualState, to: ComboVisualState) -> usize {
    ((from as usize - 1) << 2) | (to as usize - 1)
}

fn combo_transition_fallback_ms(from: ComboVisualState, to: ComboVisualState) -> u32 {
    match (from, to) {
        (ComboVisualState::Normal, ComboVisualState::Hot) => 225,
        (ComboVisualState::Hot, ComboVisualState::Normal) => 635,
        (_, ComboVisualState::Pressed) => 150,
        (ComboVisualState::Pressed, _) => 225,
        (_, ComboVisualState::Disabled) => 150,
        (ComboVisualState::Disabled, _) => 375,
        _ => 0,
    }
}

fn combo_transition_duration_ms(hwnd: HWND, from: ComboVisualState, to: ComboVisualState) -> u32 {
    if from == to || !client_area_animations_enabled() {
        return 0;
    }
    let idx = combo_transition_idx(from, to);
    {
        let map = combo_states().lock().unwrap();
        if let Some(entry) = map.get(&(hwnd as usize)) {
            let cached = entry.transition_durations[idx];
            if cached >= 0 {
                return cached as u32;
            }
        }
    }
    let ht = ensure_combo_theme(hwnd);
    let native = if ht != 0 {
        unsafe {
            let mut ms: u32 = 0;
            let hr = GetThemeTransitionDuration(
                ht,
                CP_READONLY,
                from as i32,
                to as i32,
                TMT_TRANSITIONDURATIONS,
                &mut ms,
            );
            if hr == 0 && ms > 0 { Some(ms) } else { None }
        }
    } else {
        None
    };
    let resolved = native.unwrap_or_else(|| combo_transition_fallback_ms(from, to));
    if let Some(entry) = combo_states().lock().unwrap().get_mut(&(hwnd as usize)) {
        entry.transition_durations[idx] = resolved as i32;
    }
    resolved
}

fn current_combo_visual_state(hwnd: HWND) -> ComboVisualState {
    let enabled = unsafe { IsWindowEnabled(hwnd) != 0 };
    let flags = combo_flags(hwnd);
    let hot = (flags & COMBO_FLAG_HOT) != 0;
    let dropped = unsafe { SendMessageW(hwnd, CB_GETDROPPEDSTATE, 0, 0) } != 0;
    let pressed = (flags & COMBO_FLAG_PRESSED) != 0 || dropped;
    ComboVisualState::from_flags(enabled, hot, pressed)
}

fn sync_combo_animation(hwnd: HWND, target: ComboVisualState) -> (COLORREF, COLORREF, COLORREF) {
    let now = Instant::now();
    let (_, _, text_color) = target.colors();
    let key = hwnd as usize;
    let prev_state = {
        let mut map = combo_states().lock().unwrap();
        let entry = map.entry(key).or_insert_with(|| ComboAnim::new(target, now));
        entry.state
    };
    let duration_ms = if prev_state != target {
        combo_transition_duration_ms(hwnd, prev_state, target)
    } else {
        0
    };
    let (fill, border, start_timer, stop_timer) = {
        let mut map = combo_states().lock().unwrap();
        let entry = map.entry(key).or_insert_with(|| ComboAnim::new(target, now));
        let transitioned = entry.transition_to(target, now, duration_ms);
        let (fill, border, done) = entry.sample(now);
        let start_timer = transitioned && duration_ms > 0 && !entry.timer_active;
        let stop_timer = done && entry.timer_active;
        if stop_timer {
            entry.timer_active = false;
        }
        (fill, border, start_timer, stop_timer)
    };
    if stop_timer {
        unsafe { KillTimer(hwnd, COMBO_ANIM_TIMER_ID) };
    }
    if start_timer {
        let started = unsafe { SetTimer(hwnd, COMBO_ANIM_TIMER_ID, COMBO_ANIM_FRAME_MS, None) != 0 };
        if started {
            if let Some(entry) = combo_states().lock().unwrap().get_mut(&key) {
                entry.timer_active = true;
            }
        }
    }
    (fill, border, text_color)
}

fn handle_combo_anim_timer(hwnd: HWND) {
    if !is_dark_mode() {
        clear_combo_state(hwnd);
        return;
    }
    if unsafe { IsWindowVisible(hwnd) == 0 } {
        let (stop_timer, _) = {
            let mut map = combo_states().lock().unwrap();
            if let Some(entry) = map.get_mut(&(hwnd as usize)) {
                let stop = entry.timer_active;
                entry.timer_active = false;
                entry.duration_ms = 0;
                (stop, ())
            } else {
                (false, ())
            }
        };
        if stop_timer {
            unsafe { KillTimer(hwnd, COMBO_ANIM_TIMER_ID) };
        }
        return;
    }
    let now = Instant::now();
    let stop_timer = {
        let mut map = combo_states().lock().unwrap();
        if let Some(entry) = map.get_mut(&(hwnd as usize)) {
            let done = entry.duration_ms == 0
                || now.saturating_duration_since(entry.start)
                    >= Duration::from_millis(entry.duration_ms as u64);
            if done && entry.timer_active {
                entry.timer_active = false;
                true
            } else {
                false
            }
        } else {
            true
        }
    };
    if stop_timer {
        unsafe { KillTimer(hwnd, COMBO_ANIM_TIMER_ID) };
    }
    unsafe { InvalidateRect(hwnd, ptr::null(), 0) };
}

#[cfg(test)]
fn dark_combo_colors(enabled: bool, hot: bool, pressed: bool) -> (COLORREF, COLORREF, COLORREF) {
    ComboVisualState::from_flags(enabled, hot, pressed).colors()
}

fn rounded_box_sdf(px: f32, py: f32, w: f32, h: f32, r: f32) -> f32 {
    let hx = w * 0.5;
    let hy = h * 0.5;
    let qx = (px - hx).abs() - hx + r;
    let qy = (py - hy).abs() - hy + r;
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

fn blend_channel(bg: u32, fg: u32, alpha: f32) -> u32 {
    ((bg as f32) + ((fg as f32) - (bg as f32)) * alpha)
        .round()
        .clamp(0.0, 255.0) as u32
}

fn blend_colorref(bg: COLORREF, fg: COLORREF, alpha: f32) -> COLORREF {
    let a = alpha.clamp(0.0, 1.0);
    let r = blend_channel(bg & 0xFF, fg & 0xFF, a);
    let g = blend_channel((bg >> 8) & 0xFF, (fg >> 8) & 0xFF, a);
    let b = blend_channel((bg >> 16) & 0xFF, (fg >> 16) & 0xFF, a);
    r | (g << 8) | (b << 16)
}

fn blend_bgra(bg: COLORREF, fg: COLORREF, alpha: f32) -> u32 {
    let c = blend_colorref(bg, fg, alpha);
    let r = c & 0xFF;
    let g = (c >> 8) & 0xFF;
    let b = (c >> 16) & 0xFF;
    0xFF00_0000 | (r << 16) | (g << 8) | b
}

fn fill_rounded_box_dib_strided(
    pixels: &mut [u32],
    stride: usize,
    w: usize,
    h: usize,
    radius: f32,
    bg: COLORREF,
    border: COLORREF,
    fill: COLORREF,
) {
    let wf = w as f32;
    let hf = h as f32;
    let r = radius.min(wf * 0.5).min(hf * 0.5).max(0.0);
    let band = (r + 1.5).ceil() as usize;
    let eval_px = |px: f32, py: f32| -> u32 {
        let sd = rounded_box_sdf(px, py, wf, hf, r);
        let outer_cov = (0.5 - sd).clamp(0.0, 1.0);
        let inner_cov = (-0.5 - sd).clamp(0.0, 1.0);
        let with_border = blend_colorref(bg, border, outer_cov);
        blend_bgra(with_border, fill, inner_cov)
    };

    if w <= band * 2 || h <= band * 2 {
        for y in 0..h {
            let py = y as f32 + 0.5;
            let row = y * stride;
            for x in 0..w {
                pixels[row + x] = eval_px(x as f32 + 0.5, py);
            }
        }
        return;
    }

    let mid_y = h / 2;
    let mid_py = mid_y as f32 + 0.5;
    let border_edge_l = eval_px(0.5, mid_py);
    let border_edge_r = eval_px(wf - 0.5, mid_py);
    let fill_px = blend_bgra(fill, fill, 0.0);

    for y in 0..h {
        let py = y as f32 + 0.5;
        let row = y * stride;
        if y < band || y >= h - band {
            for x in 0..band {
                pixels[row + x] = eval_px(x as f32 + 0.5, py);
            }
            let mid_px = eval_px(band as f32 + 0.5, py);
            pixels[row + band..row + w - band].fill(mid_px);
            for x in (w - band)..w {
                pixels[row + x] = eval_px(x as f32 + 0.5, py);
            }
        } else {
            pixels[row] = border_edge_l;
            pixels[row + 1..row + w - 1].fill(fill_px);
            pixels[row + w - 1] = border_edge_r;
        }
    }
}

#[cfg(test)]
fn fill_rounded_box_dib(
    pixels: &mut [u32],
    w: usize,
    h: usize,
    radius: f32,
    bg: COLORREF,
    border: COLORREF,
    fill: COLORREF,
) {
    fill_rounded_box_dib_strided(pixels, w, w, h, radius, bg, border, fill);
}

fn read_combo_selected_text_wide(hwnd: HWND, out: &mut Vec<u16>) {
    out.clear();
    let sel = unsafe { SendMessageW(hwnd, CB_GETCURSEL, 0, 0) } as i32;
    if sel == CB_ERR {
        return;
    }
    let len = unsafe { SendMessageW(hwnd, CB_GETLBTEXTLEN, sel as WPARAM, 0) } as i32;
    if len <= 0 {
        return;
    }
    out.resize(len as usize + 1, 0);
    let copied =
        unsafe { SendMessageW(hwnd, CB_GETLBTEXT, sel as WPARAM, out.as_mut_ptr() as LPARAM) }
            as i32;
    if copied <= 0 {
        out.clear();
        return;
    }
    out.truncate(copied as usize);
    out.push(0);
}

fn cached_combo_text_and_rects(hwnd: HWND, w: i32, h: i32, dpi: u32) -> (Vec<u16>, Option<ComboRects>) {
    let key = hwnd as usize;
    let (need_text, need_rects, existing_text, existing_rects) = {
        let map = combo_states().lock().unwrap();
        if let Some(entry) = map.get(&key) {
            let need_rects = entry.cached_rects.is_none()
                || entry.cached_size != (w, h)
                || entry.cached_dpi != dpi;
            (
                entry.text_dirty,
                need_rects,
                if entry.text_dirty {
                    Vec::new()
                } else {
                    entry.cached_text.clone()
                },
                if need_rects { None } else { entry.cached_rects },
            )
        } else {
            (true, true, Vec::new(), None)
        }
    };

    let text = if need_text {
        let mut buf = Vec::new();
        read_combo_selected_text_wide(hwnd, &mut buf);
        buf
    } else {
        existing_text
    };

    let rects = if need_rects {
        let mut info = COMBOBOXINFO::default();
        info.cbSize = std::mem::size_of::<COMBOBOXINFO>() as u32;
        if unsafe { GetComboBoxInfo(hwnd, &mut info) } != 0 {
            Some(ComboRects {
                item: info.rcItem,
                button: info.rcButton,
            })
        } else {
            None
        }
    } else {
        existing_rects
    };

    if need_text || need_rects {
        if let Some(entry) = combo_states().lock().unwrap().get_mut(&key) {
            if need_text {
                entry.cached_text.clone_from(&text);
                entry.text_dirty = false;
            }
            if need_rects {
                entry.cached_rects = rects;
                entry.cached_size = (w, h);
                entry.cached_dpi = dpi;
            }
        }
    }

    (text, rects)
}

fn paint_dark_combobox(hwnd: HWND, print_hdc: HDC) {
    let mut ps = PAINTSTRUCT::default();
    let hdc = if !print_hdc.is_null() {
        print_hdc
    } else {
        unsafe { BeginPaint(hwnd, &mut ps) }
    };
    if hdc.is_null() {
        return;
    }

    let mut rc = RECT::default();
    unsafe { GetClientRect(hwnd, &mut rc) };
    let w = rc.right - rc.left;
    let h = rc.bottom - rc.top;
    if pixel_count(w, h).is_some() {
        let dpi = dpi_for_window(hwnd);
        let target = current_combo_visual_state(hwnd);
        let enabled = target != ComboVisualState::Disabled;
        let focused = unsafe { GetFocus() == hwnd };
        let ui_state = unsafe { SendMessageW(hwnd, WM_QUERYUISTATE, 0, 0) } as u32;
        let (fill, border, text_color) = sync_combo_animation(hwnd, target);
        let (wtext, rects_opt) = cached_combo_text_and_rects(hwnd, w, h, dpi);
        let ht = ensure_combo_theme(hwnd);

        COMBO_SCRATCH.with(|scratch| {
            let mut scratch = scratch.borrow_mut();
            let Some((mem_dc, pixels, stride)) = (unsafe { scratch.ensure(hdc, w, h) }) else {
                return;
            };
            let radius = 3.5 * (dpi as f32 / 96.0);
            fill_rounded_box_dib_strided(
                pixels,
                stride,
                w as usize,
                h as usize,
                radius,
                DARK_BG,
                border,
                fill,
            );

            let btn_rc = match rects_opt {
                Some(r) if r.button.right > r.button.left => r.button,
                _ => RECT {
                    left: (w - scale(20, dpi)).max(0),
                    top: 0,
                    right: (w - scale(2, dpi)).max(0),
                    bottom: h,
                },
            };
            let mut text_rc = match rects_opt {
                Some(r) if r.item.right > r.item.left => RECT {
                    left: r.item.left + scale(1, dpi),
                    top: 0,
                    right: r.item.right.min(btn_rc.left),
                    bottom: h,
                },
                _ => RECT {
                    left: scale(4, dpi),
                    top: 0,
                    right: btn_rc.left,
                    bottom: h,
                },
            };

            unsafe {
                if !wtext.is_empty() {
                    let font = SendMessageW(hwnd, WM_GETFONT, 0, 0) as HFONT;
                    let old_font = if !font.is_null() {
                        SelectObject(mem_dc, font)
                    } else {
                        ptr::null_mut()
                    };
                    SetBkMode(mem_dc, TRANSPARENT as i32);
                    SetTextColor(mem_dc, text_color);
                    DrawTextW(
                        mem_dc,
                        wtext.as_ptr(),
                        -1,
                        &mut text_rc,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                    );
                    if !old_font.is_null() {
                        SelectObject(mem_dc, old_font);
                    }
                }

                // Draw only the transparent chevron glyph from the cached ComboBox theme handle.
                if ht != 0 {
                    let state = if enabled { CBRO_NORMAL } else { CBRO_DISABLED };
                    DrawThemeBackground(
                        ht,
                        mem_dc,
                        CP_DROPDOWNBUTTONRIGHT,
                        state,
                        &btn_rc,
                        ptr::null(),
                    );
                }

                if focused && enabled && (ui_state & UISF_HIDEFOCUS) == 0 {
                    if let Some(r) = rects_opt {
                        let focus_rc = r.item;
                        if focus_rc.right > focus_rc.left && focus_rc.bottom > focus_rc.top {
                            SetTextColor(mem_dc, DARK_TEXT);
                            SetBkColor(mem_dc, fill);
                            DrawFocusRect(mem_dc, &focus_rc);
                        }
                    }
                }

                BitBlt(hdc, 0, 0, w, h, mem_dc, 0, 0, SRCCOPY);
            }
        });
    }

    if print_hdc.is_null() {
        unsafe { EndPaint(hwnd, &ps) };
    }
}

fn repaint_now(hwnd: HWND) {
    unsafe {
        RedrawWindow(hwnd, ptr::null(), ptr::null_mut(), RDW_INVALIDATE | RDW_UPDATENOW);
    }
}

unsafe extern "system" fn dark_ctrl_subclass(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _uid: usize,
    ref_data: usize,
) -> LRESULT {
    if msg == WM_NCDESTROY {
        clear_combo_state(hwnd);
        clear_button_theme(hwnd);
        unsafe { RemoveWindowSubclass(hwnd, Some(dark_ctrl_subclass), DARK_SUBCLASS_ID) };
        return unsafe { DefSubclassProc(hwnd, msg, wp, lp) };
    }
    if msg == WM_THEMECHANGED {
        clear_button_theme(hwnd);
        invalidate_combo_theme(hwnd);
        return unsafe { DefSubclassProc(hwnd, msg, wp, lp) };
    }
    if msg == WM_TIMER && wp == COMBO_ANIM_TIMER_ID {
        handle_combo_anim_timer(hwnd);
        return 0;
    }
    if is_dark_mode() {
        let mut buf = [0u16; 32];
        let len = class_name_buf(hwnd, &mut buf);
        let cls = &buf[..len];

        if eq_ascii_wide(cls, "Button") {
            let btn_type = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) } as i32 & BS_TYPEMASK;
            match btn_type {
                BS_AUTOCHECKBOX | BS_CHECKBOX => match msg {
                    WM_ERASEBKGND => return 1,
                    WM_PAINT => {
                        paint_dark_checkbox(hwnd);
                        return 0;
                    }
                    _ => {}
                },
                BS_GROUPBOX => match msg {
                    WM_ERASEBKGND => return 1,
                    WM_PAINT => {
                        paint_dark_groupbox(hwnd);
                        return 0;
                    }
                    _ => {}
                },
                _ => {}
            }
        } else if eq_ascii_wide(cls, "ComboBox") && ref_data != 0 {
            let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) } as i32;
            if (style & 0x0F) == CBS_DROPDOWNLIST {
                match msg {
                    WM_ERASEBKGND => return 1,
                    WM_PAINT => {
                        paint_dark_combobox(hwnd, ptr::null_mut());
                        return 0;
                    }
                    WM_PRINTCLIENT => {
                        paint_dark_combobox(hwnd, wp as HDC);
                        return 0;
                    }
                    WM_MOUSEMOVE => {
                        let changed = update_combo_flags(hwnd, |f| f | COMBO_FLAG_HOT);
                        if changed {
                            let mut tme = TRACKMOUSEEVENT {
                                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                                dwFlags: TME_LEAVE,
                                hwndTrack: hwnd,
                                dwHoverTime: 0,
                            };
                            unsafe { TrackMouseEvent(&mut tme) };
                        }
                        let ret = unsafe { DefSubclassProc(hwnd, msg, wp, lp) };
                        if changed {
                            repaint_now(hwnd);
                        }
                        return ret;
                    }
                    WM_MOUSELEAVE => {
                        let changed = update_combo_flags(hwnd, |f| f & !COMBO_FLAG_HOT);
                        let ret = unsafe { DefSubclassProc(hwnd, msg, wp, lp) };
                        if changed {
                            repaint_now(hwnd);
                        }
                        return ret;
                    }
                    WM_LBUTTONDOWN => {
                        update_combo_flags(hwnd, |f| f | COMBO_FLAG_PRESSED);
                        let ret = unsafe { DefSubclassProc(hwnd, msg, wp, lp) };
                        repaint_now(hwnd);
                        return ret;
                    }
                    WM_LBUTTONUP => {
                        update_combo_flags(hwnd, |f| f & !COMBO_FLAG_PRESSED);
                        let ret = unsafe { DefSubclassProc(hwnd, msg, wp, lp) };
                        repaint_now(hwnd);
                        return ret;
                    }
                    WM_CAPTURECHANGED => {
                        let mut pt = POINT::default();
                        let mut rc = RECT::default();
                        let still_inside = unsafe {
                            GetCursorPos(&mut pt) != 0
                                && GetWindowRect(hwnd, &mut rc) != 0
                                && PtInRect(&rc, pt) != 0
                        };
                        update_combo_flags(hwnd, |f| {
                            let f = f & !COMBO_FLAG_PRESSED;
                            if still_inside { f } else { f & !COMBO_FLAG_HOT }
                        });
                        let ret = unsafe { DefSubclassProc(hwnd, msg, wp, lp) };
                        repaint_now(hwnd);
                        return ret;
                    }
                    WM_ENABLE => {
                        if wp == 0 {
                            update_combo_flags(hwnd, |_| 0);
                        }
                        let ret = unsafe { DefSubclassProc(hwnd, msg, wp, lp) };
                        repaint_now(hwnd);
                        return ret;
                    }
                    WM_KILLFOCUS => {
                        update_combo_flags(hwnd, |f| f & !COMBO_FLAG_PRESSED);
                        let ret = unsafe { DefSubclassProc(hwnd, msg, wp, lp) };
                        repaint_now(hwnd);
                        return ret;
                    }
                    WM_SIZE | WM_DPICHANGED => {
                        let ret = unsafe { DefSubclassProc(hwnd, msg, wp, lp) };
                        invalidate_combo_layout(hwnd);
                        return ret;
                    }
                    CB_ADDSTRING | CB_DELETESTRING | CB_INSERTSTRING | CB_RESETCONTENT => {
                        let ret = unsafe { DefSubclassProc(hwnd, msg, wp, lp) };
                        invalidate_combo_text(hwnd);
                        return ret;
                    }
                    CB_SETCURSEL => {
                        let ret = unsafe { DefSubclassProc(hwnd, msg, wp, lp) };
                        invalidate_combo_text(hwnd);
                        repaint_now(hwnd);
                        return ret;
                    }
                    WM_SETFOCUS | WM_UPDATEUISTATE => {
                        let ret = unsafe { DefSubclassProc(hwnd, msg, wp, lp) };
                        repaint_now(hwnd);
                        return ret;
                    }
                    _ => {}
                }
            }
        } else if eq_ascii_wide(cls, "Edit") || eq_ascii_wide(cls, "ListBox") {
            match msg {
                WM_NCPAINT => {
                    if eq_ascii_wide(cls, "Edit") {
                        let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) } as u32;
                        if (style & (WS_VSCROLL | WS_HSCROLL)) == 0 {
                            if paint_client_edge_border(hwnd) {
                                return 0;
                            }
                            return unsafe { DefSubclassProc(hwnd, msg, wp, lp) };
                        }
                    }
                    let ret = unsafe { DefSubclassProc(hwnd, msg, wp, lp) };
                    paint_client_edge_border(hwnd);
                    return ret;
                }
                WM_SETFOCUS | WM_KILLFOCUS if eq_ascii_wide(cls, "Edit") => {
                    let ret = unsafe { DefSubclassProc(hwnd, msg, wp, lp) };
                    unsafe {
                        RedrawWindow(
                            hwnd,
                            ptr::null(),
                            ptr::null_mut(),
                            RDW_FRAME | RDW_INVALIDATE,
                        );
                    }
                    return ret;
                }
                _ => {}
            }
        } else if eq_ascii_wide(cls, "ComboLBox") {
            if msg == WM_NCPAINT {
                let ret = unsafe { DefSubclassProc(hwnd, msg, wp, lp) };
                paint_popup_border(hwnd);
                return ret;
            }
        }
    }
    unsafe { DefSubclassProc(hwnd, msg, wp, lp) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_override_switches_modes_consistently() {
        set_theme_override_for_test(Some(ThemeMode::Dark));
        assert_eq!(current_mode(), ThemeMode::Dark);
        assert!(is_dark_mode());

        set_theme_override_for_test(Some(ThemeMode::Light));
        assert_eq!(current_mode(), ThemeMode::Light);
        assert!(!is_dark_mode());

        set_theme_override_for_test(Some(ThemeMode::HighContrast));
        assert_eq!(current_mode(), ThemeMode::HighContrast);
        assert!(!is_dark_mode());

        set_theme_override_for_test(None);
    }

    #[test]
    fn high_contrast_button_icon_palette_maps_states_and_fallbacks() {
        let btn = 0x0020_2020;
        let hi = 0x00E3_F5FF;
        let gray = 0x0067_6767;
        let press = 0x0011_2233;
        let def = 0x0044_5566;

        assert_eq!(
            button_icon_palette_for_mode(ThemeMode::Dark, btn, hi, gray, None),
            ButtonIconPalette::Single(DARK_TEXT)
        );
        assert_eq!(
            button_icon_palette_for_mode(ThemeMode::Light, btn, hi, gray, None),
            ButtonIconPalette::Single(btn)
        );
        assert_eq!(
            button_icon_palette_for_mode(ThemeMode::HighContrast, btn, hi, gray, None),
            ButtonIconPalette::Single(btn)
        );
        assert_eq!(
            button_icon_palette_for_mode(
                ThemeMode::HighContrast,
                btn,
                hi,
                gray,
                Some([None, None, None, None, None]),
            ),
            ButtonIconPalette::States([btn, hi, btn, gray, hi, hi])
        );
        assert_eq!(
            button_icon_palette_for_mode(
                ThemeMode::HighContrast,
                btn,
                hi,
                gray,
                Some([Some(btn), Some(hi), Some(press), Some(gray), Some(def)]),
            ),
            ButtonIconPalette::States([btn, hi, press, gray, def, hi])
        );
        if is_high_contrast() {
            let live = button_icon_palette();
            assert_eq!(live.as_slice()[0], unsafe { GetSysColor(COLOR_BTNTEXT) });
        }
    }

    #[test]
    fn popup_menu_theme_action_handles_1809_dark_system_light_app() {
        // High contrast or missing uxtheme entry points skip theme switching.
        assert_eq!(popup_menu_theme_action(true, true, true, true, false), None);
        assert_eq!(popup_menu_theme_action(false, true, false, false, false), None);

        // Windows 10 1903+ (SetPreferredAppMode available) can force either way.
        assert_eq!(
            popup_menu_theme_action(false, true, false, true, false),
            Some((APP_MODE_FORCE_DARK, true))
        );
        assert_eq!(
            popup_menu_theme_action(false, false, true, true, false),
            Some((APP_MODE_FORCE_LIGHT, false))
        );
        assert_eq!(
            popup_menu_theme_action(false, true, true, true, false),
            Some((APP_MODE_ALLOW_DARK, true))
        );
        assert_eq!(
            popup_menu_theme_action(false, false, false, true, false),
            Some((APP_MODE_DEFAULT, false))
        );

        // Windows 10 1809 (AllowDarkModeForApp only) cannot force dark when app mode is light.
        assert_eq!(
            popup_menu_theme_action(false, true, false, false, true),
            Some((APP_MODE_DEFAULT, false))
        );
        assert_eq!(
            popup_menu_theme_action(false, false, true, false, true),
            Some((APP_MODE_FORCE_LIGHT, false))
        );
        assert_eq!(
            popup_menu_theme_action(false, true, true, false, true),
            Some((APP_MODE_ALLOW_DARK, true))
        );
        assert_eq!(
            popup_menu_theme_action(false, false, false, false, true),
            Some((APP_MODE_DEFAULT, false))
        );
    }

    #[test]
    fn detects_immersive_color_set_settingchange() {
        let wide = to_wide("ImmersiveColorSet");
        assert!(is_theme_change_msg(WM_THEMECHANGED, 0, 0));
        assert!(is_theme_change_msg(WM_SYSCOLORCHANGE, 0, 0));
        assert!(is_theme_change_msg(
            WM_SETTINGCHANGE,
            0,
            wide.as_ptr() as LPARAM
        ));
        let other = to_wide("Environment");
        assert!(!is_theme_change_msg(
            WM_SETTINGCHANGE,
            0,
            other.as_ptr() as LPARAM
        ));
        assert!(is_theme_change_msg(
            WM_SETTINGCHANGE,
            SPI_SETHIGHCONTRAST as WPARAM,
            0
        ));
        assert!(is_theme_change_msg(
            WM_SETTINGCHANGE,
            SPI_SETHIGHCONTRAST as WPARAM,
            1
        ));
        assert!(is_theme_change_msg(
            WM_SETTINGCHANGE,
            SPI_SETCLIENTAREAANIMATION as WPARAM,
            0
        ));
        assert!(!is_theme_change_msg(WM_SETTINGCHANGE, 999, 0));
    }

    #[test]
    fn dark_palette_has_readable_contrast() {
        let lum = |c: COLORREF| -> f64 {
            let r = (c & 0xFF) as f64;
            let g = ((c >> 8) & 0xFF) as f64;
            let b = ((c >> 16) & 0xFF) as f64;
            0.2126 * r + 0.7152 * g + 0.0722 * b
        };
        assert!(lum(DARK_BG) < 40.0);
        assert!(lum(DARK_CTRL_BG) < 55.0);
        assert!(lum(DARK_TEXT) > 220.0);
        assert!(lum(DARK_TEXT_DISABLED) > 120.0);
    }

    #[test]
    fn list_theme_parts_scopes_dark_explorer_to_scrollbar() {
        assert_eq!(
            list_theme_parts(true),
            (Some("DarkMode_Explorer"), Some("ScrollBar"))
        );
        assert_eq!(list_theme_parts(false), (None, None));
    }

    #[test]
    fn dark_combo_subapp_requires_light_text_color() {
        assert_eq!(select_dark_combo_subapp(Some(0x00FF_FFFF)), "DarkMode_DarkTheme");
        assert_eq!(select_dark_combo_subapp(Some(0x0000_0000)), "DarkMode_CFD");
        assert_eq!(select_dark_combo_subapp(None), "DarkMode_CFD");
    }

    #[test]
    fn dark_combo_hover_has_clear_contrast_over_normal() {
        let (norm_bg, norm_border, norm_text) = dark_combo_colors(true, false, false);
        let (hot_bg, hot_border, hot_text) = dark_combo_colors(true, true, false);
        let (press_bg, _, _) = dark_combo_colors(true, true, true);
        let (dis_bg, _, dis_text) = dark_combo_colors(false, true, true);

        assert_eq!(norm_text, DARK_TEXT);
        assert_eq!(hot_text, DARK_TEXT);
        assert_eq!(dis_text, DARK_TEXT_DISABLED);
        assert!(color_luminance(hot_bg) >= color_luminance(norm_bg) + 12);
        assert!(color_luminance(hot_border) >= color_luminance(norm_border) + 15);
        assert!(color_luminance(press_bg) < color_luminance(norm_bg));
        assert!(color_luminance(dis_bg) < color_luminance(norm_bg));
    }

    #[test]
    fn dark_combo_anim_eases_and_reverses_mid_flight() {
        use std::time::Duration;

        let t0 = Instant::now();
        let mut anim = ComboAnim::new(ComboVisualState::Normal, t0);
        assert_eq!(anim.sample(t0), (DARK_COMBO_BG, DARK_COMBO_BORDER, true));

        assert!(anim.transition_to(ComboVisualState::Hot, t0, 200));
        assert!(!anim.transition_to(ComboVisualState::Hot, t0, 200));

        let mid = t0 + Duration::from_millis(100);
        let (mid_fill, mid_border, mid_done) = anim.sample(mid);
        assert!(!mid_done);
        // ease_out_cubic(0.5) = 0.875, so halfway through time it is well past the linear midpoint.
        assert!(color_luminance(mid_fill) > (color_luminance(DARK_COMBO_BG) + color_luminance(DARK_COMBO_BG_HOT)) / 2);
        assert!(color_luminance(mid_fill) < color_luminance(DARK_COMBO_BG_HOT));
        assert!(color_luminance(mid_border) > color_luminance(DARK_COMBO_BORDER));

        // Reversing mid-flight starts from the exact current color with no snap.
        assert!(anim.transition_to(ComboVisualState::Normal, mid, 400));
        assert_eq!(anim.sample(mid), (mid_fill, mid_border, false));

        let end = mid + Duration::from_millis(400);
        assert_eq!(anim.sample(end), (DARK_COMBO_BG, DARK_COMBO_BORDER, true));
    }

    #[test]
    fn rounded_box_dib_antialiases_corners_and_preserves_interior() {
        let (w, h) = (32, 24);
        let mut pixels = vec![0u32; w * h];
        fill_rounded_box_dib(
            &mut pixels,
            w,
            h,
            3.5,
            DARK_BG,
            DARK_COMBO_BORDER_HOT,
            DARK_COMBO_BG_HOT,
        );
        // Outer corner stays dialog background; straight top edge is border; center is fill.
        assert_eq!(pixels[0], blend_bgra(DARK_BG, DARK_BG, 0.0));
        assert_eq!(pixels[w / 2], blend_bgra(DARK_COMBO_BORDER_HOT, DARK_COMBO_BORDER_HOT, 0.0));
        assert_eq!(
            pixels[(h / 2) * w + (w / 2)],
            blend_bgra(DARK_COMBO_BG_HOT, DARK_COMBO_BG_HOT, 0.0)
        );
        // Adjacent corner pixel is anti-aliased between background and border.
        let aa = pixels[1];
        assert_ne!(aa, pixels[0]);
        assert_ne!(aa, pixels[w / 2]);
    }

    #[test]
    fn rounded_box_corner_fast_path_matches_full_sdf() {
        for &(w, h) in &[(1, 1), (5, 5), (20, 12), (32, 24), (246, 23)] {
            for &radius in &[0.0f32, 3.5, 7.0] {
                let mut fast = vec![0u32; w * h];
                fill_rounded_box_dib_strided(
                    &mut fast,
                    w,
                    w,
                    h,
                    radius,
                    DARK_BG,
                    DARK_COMBO_BORDER_HOT,
                    DARK_COMBO_BG_HOT,
                );
                // Also verify strided layout writes only the logical width inside a larger buffer.
                let stride = w + 7;
                let mut strided = vec![0xDEAD_BEEFu32; stride * h];
                fill_rounded_box_dib_strided(
                    &mut strided,
                    stride,
                    w,
                    h,
                    radius,
                    DARK_BG,
                    DARK_COMBO_BORDER_HOT,
                    DARK_COMBO_BG_HOT,
                );

                let wf = w as f32;
                let hf = h as f32;
                let r = radius.min(wf * 0.5).min(hf * 0.5).max(0.0);
                for y in 0..h {
                    for x in 0..w {
                        let sd = rounded_box_sdf(x as f32 + 0.5, y as f32 + 0.5, wf, hf, r);
                        let outer_cov = (0.5 - sd).clamp(0.0, 1.0);
                        let inner_cov = (-0.5 - sd).clamp(0.0, 1.0);
                        let with_border = blend_colorref(DARK_BG, DARK_COMBO_BORDER_HOT, outer_cov);
                        let expected = blend_bgra(with_border, DARK_COMBO_BG_HOT, inner_cov);
                        assert_eq!(fast[y * w + x], expected, "mismatch at ({x},{y}) for {w}x{h} r={radius}");
                        assert_eq!(strided[y * stride + x], expected);
                    }
                    for x in w..stride {
                        assert_eq!(strided[y * stride + x], 0xDEAD_BEEF);
                    }
                }
            }
        }
    }

    #[test]
    fn combo_transition_idx_is_unique_per_pair() {
        let states = [
            ComboVisualState::Normal,
            ComboVisualState::Hot,
            ComboVisualState::Pressed,
            ComboVisualState::Disabled,
        ];
        let mut seen = [false; 16];
        for from in states {
            for to in states {
                let idx = combo_transition_idx(from, to);
                assert!(idx < 16);
                assert!(!seen[idx]);
                seen[idx] = true;
            }
        }
    }

    #[test]
    fn theme_cache_round_trips_and_invalidates() {
        assert_eq!(decode_theme_mode(CACHE_UNSET), None);
        for mode in [ThemeMode::Light, ThemeMode::Dark, ThemeMode::HighContrast] {
            assert_eq!(decode_theme_mode(encode_theme_mode(mode)), Some(mode));
        }
        // Populate caches and ensure `refresh_system_theme` leaves valid populated values.
        refresh_system_theme();
        assert_ne!(CACHED_APP_MODE.load(Ordering::Relaxed), CACHE_UNSET);
        assert_ne!(CACHED_SYS_DARK.load(Ordering::Relaxed), CACHE_UNSET);
        // Animation setting change clears only CACHED_CLIENT_ANIM and does not request theme sync.
        CACHED_CLIENT_ANIM.store(2, Ordering::Relaxed);
        assert!(!refresh_system_theme_for_msg(
            WM_SETTINGCHANGE,
            SPI_SETCLIENTAREAANIMATION as WPARAM,
            0
        ));
        assert_eq!(CACHED_CLIENT_ANIM.load(Ordering::Relaxed), CACHE_UNSET);
        // No-op refresh returns false once caches are warm.
        assert!(!apply_system_theme_refresh(false));
    }

    #[test]
    fn apply_dialog_theme_tracks_only_darkened_windows() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, HWND_MESSAGE,
        };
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
                crate::win32::instance(),
                ptr::null(),
            )
        };
        assert!(!hwnd.is_null());
        let key = hwnd as usize;
        assert_eq!(apply_dialog_theme_for_mode(hwnd, ThemeMode::Light), ThemeMode::Light);
        assert!(!darkened_windows().lock().unwrap().contains(&key));
        assert_eq!(apply_dialog_theme_for_mode(hwnd, ThemeMode::Dark), ThemeMode::Dark);
        assert!(darkened_windows().lock().unwrap().contains(&key));
        assert_eq!(apply_dialog_theme_for_mode(hwnd, ThemeMode::Light), ThemeMode::Light);
        assert!(!darkened_windows().lock().unwrap().contains(&key));
        assert_eq!(apply_dialog_theme_for_mode(hwnd, ThemeMode::Dark), ThemeMode::Dark);
        assert!(darkened_windows().lock().unwrap().contains(&key));
        forget_dialog_window(hwnd);
        assert!(!darkened_windows().lock().unwrap().contains(&key));
        unsafe { DestroyWindow(hwnd) };
    }
}
