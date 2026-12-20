//! Minimal, zero-dependency Win32 FFI bindings and safe helpers.

#![allow(non_snake_case, non_camel_case_types, dead_code, clippy::upper_case_acronyms)]

use std::ffi::c_void;
use std::ptr;

pub mod clipboard;
pub mod dialogs;
pub mod hooks;
pub mod tray;

pub type BOOL = i32;
pub type BYTE = u8;
pub type WORD = u16;
pub type DWORD = u32;
pub type UINT = u32;
pub type LONG = i32;
pub type ULONG = u32;
pub type WPARAM = usize;
pub type LPARAM = isize;
pub type LRESULT = isize;
pub type ULONG_PTR = usize;
pub type ATOM = u16;
pub type COLORREF = u32;
pub type HANDLE = *mut c_void;
pub type HWND = HANDLE;
pub type HINSTANCE = HANDLE;
pub type HMODULE = HANDLE;
pub type HICON = HANDLE;
pub type HCURSOR = HANDLE;
pub type HBRUSH = HANDLE;
pub type HFONT = HANDLE;
pub type HMENU = HANDLE;
pub type HDC = HANDLE;
pub type HBITMAP = HANDLE;
pub type HGDIOBJ = HANDLE;
pub type HGLOBAL = HANDLE;
pub type HHOOK = HANDLE;
pub type HWINEVENTHOOK = HANDLE;
pub type HKEY = HANDLE;
pub type HKL = HANDLE;
pub type HIMC = HANDLE;
pub type LPVOID = *mut c_void;
pub type LPCVOID = *const c_void;
pub type LPWSTR = *mut u16;
pub type LPCWSTR = *const u16;
pub type LPSTR = *mut u8;
pub type LPCSTR = *const u8;
pub type LSTATUS = i32;

pub type WNDPROC = Option<unsafe extern "system" fn(HWND, UINT, WPARAM, LPARAM) -> LRESULT>;
pub type HOOKPROC = Option<unsafe extern "system" fn(i32, WPARAM, LPARAM) -> LRESULT>;
pub type WINEVENTPROC =
    Option<unsafe extern "system" fn(HWINEVENTHOOK, DWORD, HWND, LONG, LONG, DWORD, DWORD)>;

// Window messages
pub const WM_NULL: UINT = 0x0000;
pub const WM_CREATE: UINT = 0x0001;
pub const WM_DESTROY: UINT = 0x0002;
pub const WM_CLOSE: UINT = 0x0010;
pub const WM_QUIT: UINT = 0x0012;
pub const WM_SETFONT: UINT = 0x0030;
pub const WM_GETTEXT: UINT = 0x000D;
pub const WM_GETTEXTLENGTH: UINT = 0x000E;
pub const WM_SETTEXT: UINT = 0x000C;
pub const WM_COMMAND: UINT = 0x0111;
pub const WM_SYSCOMMAND: UINT = 0x0112;
pub const WM_TIMER: UINT = 0x0113;
pub const WM_GETDLGCODE: UINT = 0x0087;
pub const WM_KEYDOWN: UINT = 0x0100;
pub const WM_KEYUP: UINT = 0x0101;
pub const WM_CHAR: UINT = 0x0102;
pub const WM_DEADCHAR: UINT = 0x0103;
pub const WM_SYSKEYDOWN: UINT = 0x0104;
pub const WM_SYSKEYUP: UINT = 0x0105;
pub const WM_SYSCHAR: UINT = 0x0106;
pub const WM_SYSDEADCHAR: UINT = 0x0107;
pub const WM_CUT: UINT = 0x0300;
pub const WM_PASTE: UINT = 0x0302;
pub const WM_IME_COMPOSITION: UINT = 0x010F;
pub const WM_LBUTTONDOWN: UINT = 0x0201;
pub const WM_LBUTTONDBLCLK: UINT = 0x0203;
pub const WM_RBUTTONDOWN: UINT = 0x0204;
pub const WM_RBUTTONUP: UINT = 0x0205;
pub const WM_USER: UINT = 0x0400;
pub const WM_APP_TRAY: UINT = WM_USER + 1;
pub const WM_APP_SHOW_CONFIG: UINT = 0x0466;
pub const WM_APP_SHOW_TOOLKIT: UINT = 0x0467;
pub const WM_APP_CONVERT_CLIPBOARD: UINT = 0x0468;
pub const WM_APP_SET_CHARSET: UINT = 0x0469;
pub const WM_APP_SWITCH_NOTIFY: UINT = 0x046B;

// Control messages
pub const BM_GETCHECK: UINT = 0x00F0;
pub const BM_SETCHECK: UINT = 0x00F1;
pub const BST_UNCHECKED: WPARAM = 0;
pub const BST_CHECKED: WPARAM = 1;
pub const CB_ADDSTRING: UINT = 0x0143;
pub const CB_GETCURSEL: UINT = 0x0147;
pub const CB_SETCURSEL: UINT = 0x014E;
pub const CB_RESETCONTENT: UINT = 0x014B;
pub const CBN_SELCHANGE: u16 = 1;
pub const LB_ADDSTRING: UINT = 0x0180;
pub const LB_DELETESTRING: UINT = 0x0182;
pub const LB_RESETCONTENT: UINT = 0x0184;
pub const LB_GETCURSEL: UINT = 0x0188;
pub const LB_SETCURSEL: UINT = 0x0186;
pub const LB_GETCOUNT: UINT = 0x018B;
pub const LBN_SELCHANGE: u16 = 1;
pub const LBN_DBLCLK: u16 = 2;

// Window styles
pub const WS_OVERLAPPED: DWORD = 0x0000_0000;
pub const WS_CHILD: DWORD = 0x4000_0000;
pub const WS_VISIBLE: DWORD = 0x1000_0000;
pub const WS_DISABLED: DWORD = 0x0800_0000;
pub const WS_VSCROLL: DWORD = 0x0020_0000;
pub const WS_BORDER: DWORD = 0x0080_0000;
pub const WS_CAPTION: DWORD = 0x00C0_0000;
pub const WS_SYSMENU: DWORD = 0x0008_0000;
pub const WS_MINIMIZEBOX: DWORD = 0x0002_0000;
pub const WS_TABSTOP: DWORD = 0x0001_0000;
pub const WS_GROUP: DWORD = 0x0002_0000;
pub const WS_OVERLAPPEDWINDOW: DWORD = 0x00CF_0000;
pub const WS_EX_TOOLWINDOW: DWORD = 0x0000_0080;
pub const WS_EX_CLIENTEDGE: DWORD = 0x0000_0200;
pub const WS_EX_TOPMOST: DWORD = 0x0000_0008;

pub const BS_PUSHBUTTON: DWORD = 0x0000_0000;
pub const BS_DEFPUSHBUTTON: DWORD = 0x0000_0001;
pub const BS_AUTOCHECKBOX: DWORD = 0x0000_0003;
pub const BS_GROUPBOX: DWORD = 0x0000_0007;
pub const BS_AUTORADIOBUTTON: DWORD = 0x0000_0009;
pub const CBS_DROPDOWNLIST: DWORD = 0x0000_0003;
pub const ES_CENTER: DWORD = 0x0000_0001;
pub const ES_AUTOHSCROLL: DWORD = 0x0000_0080;
pub const ES_MULTILINE: DWORD = 0x0000_0004;
pub const ES_READONLY: DWORD = 0x0000_0800;
pub const LBS_NOTIFY: DWORD = 0x0000_0001;
pub const LBS_NOINTEGRALHEIGHT: DWORD = 0x0000_0100;
pub const LBS_USETABSTOPS: DWORD = 0x0000_0080;
pub const SS_LEFT: DWORD = 0x0000_0000;
pub const SS_NOTIFY: DWORD = 0x0000_0100;

// Misc constants
pub const CW_USEDEFAULT: i32 = i32::MIN;
pub const SW_HIDE: i32 = 0;
pub const SW_SHOW: i32 = 5;
pub const SW_SHOWNORMAL: i32 = 1;
pub const SWP_NOMOVE: UINT = 0x0002;
pub const SWP_NOZORDER: UINT = 0x0004;
pub const COLOR_BTNFACE: i32 = 15;
pub const DEFAULT_GUI_FONT: i32 = 17;
pub const SM_CXSCREEN: i32 = 0;
pub const SM_CYSCREEN: i32 = 1;
pub const SM_CXSMICON: i32 = 49;
pub const SM_CYSMICON: i32 = 50;
pub const MB_OK: UINT = 0x00;
pub const MB_YESNO: UINT = 0x04;
pub const MB_ICONERROR: UINT = 0x10;
pub const MB_ICONQUESTION: UINT = 0x20;
pub const MB_ICONWARNING: UINT = 0x30;
pub const MB_ICONINFORMATION: UINT = 0x40;
pub const IDYES: i32 = 6;
pub const GWLP_WNDPROC: i32 = -4;
pub const GWLP_USERDATA: i32 = -21;
pub const DLGC_WANTALLKEYS: LRESULT = 0x0004;

// Hooks & Input
pub const WH_KEYBOARD_LL: i32 = 13;
pub const WH_MOUSE_LL: i32 = 14;
pub const EVENT_SYSTEM_FOREGROUND: DWORD = 3;
pub const WINEVENT_OUTOFCONTEXT: DWORD = 2;
pub const INPUT_KEYBOARD: DWORD = 1;
pub const KEYEVENTF_EXTENDEDKEY: DWORD = 0x0001;
pub const KEYEVENTF_KEYUP: DWORD = 0x0002;
pub const KEYEVENTF_UNICODE: DWORD = 0x0004;
pub const KEYEVENTF_SCANCODE: DWORD = 0x0008;
pub const LLKHF_UP: DWORD = 0x80;
pub const LLKHF_INJECTED: DWORD = 0x10;
pub const PROCESS_QUERY_LIMITED_INFORMATION: DWORD = 0x1000;
pub const PROCESS_QUERY_INFORMATION: DWORD = 0x0400;

// Virtual keys
pub const VK_BACK: i32 = 0x08;
pub const VK_TAB: i32 = 0x09;
pub const VK_RETURN: i32 = 0x0D;
pub const VK_SHIFT: i32 = 0x10;
pub const VK_CONTROL: i32 = 0x11;
pub const VK_MENU: i32 = 0x12;
pub const VK_CAPITAL: i32 = 0x14;
pub const VK_ESCAPE: i32 = 0x1B;
pub const VK_INSERT: i32 = 0x2D;
pub const VK_DELETE: i32 = 0x2E;
pub const VK_V: i32 = 0x56;
pub const VK_Z: i32 = 0x5A;
pub const VK_LWIN: i32 = 0x5B;
pub const VK_RWIN: i32 = 0x5C;
pub const VK_NUMPAD0: i32 = 0x60;
pub const VK_NUMPAD9: i32 = 0x69;
pub const VK_F1: i32 = 0x70;
pub const VK_F2: i32 = 0x71;
pub const VK_F3: i32 = 0x72;
pub const VK_F4: i32 = 0x73;
pub const VK_F5: i32 = 0x74;
pub const VK_F6: i32 = 0x75;
pub const VK_F9: i32 = 0x78;
pub const VK_LSHIFT: i32 = 0xA0;
pub const VK_RSHIFT: i32 = 0xA1;
pub const VK_LCONTROL: i32 = 0xA2;
pub const VK_RCONTROL: i32 = 0xA3;
pub const VK_LMENU: i32 = 0xA4;
pub const VK_RMENU: i32 = 0xA5;
pub const VK_PACKET: i32 = 0xE7;

// Clipboard
pub const CF_TEXT: UINT = 1;
pub const CF_UNICODETEXT: UINT = 13;
pub const GMEM_MOVEABLE: UINT = 0x0002;
pub const GMEM_ZEROINIT: UINT = 0x0040;

// Tray
pub const NIM_ADD: DWORD = 0;
pub const NIM_MODIFY: DWORD = 1;
pub const NIM_DELETE: DWORD = 2;
pub const NIF_MESSAGE: UINT = 0x01;
pub const NIF_ICON: UINT = 0x02;
pub const NIF_TIP: UINT = 0x04;
pub const NIF_INFO: UINT = 0x10;
pub const NIIF_INFO: DWORD = 0x01;
pub const NIIF_NOSOUND: DWORD = 0x10;

// Menu
pub const MF_STRING: UINT = 0x0000;
pub const MF_POPUP: UINT = 0x0010;
pub const MF_SEPARATOR: UINT = 0x0800;
pub const MF_CHECKED: UINT = 0x0008;
pub const MF_UNCHECKED: UINT = 0x0000;
pub const TPM_RIGHTALIGN: UINT = 0x0008;
pub const TPM_BOTTOMALIGN: UINT = 0x0020;
pub const TPM_RIGHTBUTTON: UINT = 0x0002;
pub const TPM_RETURNCMD: UINT = 0x0100;

// Registry
pub const HKEY_CURRENT_USER: HKEY = (-2147483647i32) as isize as HKEY;
pub const KEY_READ: DWORD = 0x20019;
pub const KEY_WRITE: DWORD = 0x20006;
pub const REG_SZ: DWORD = 1;
pub const REG_DWORD: DWORD = 4;

// GDI
pub const TRANSPARENT: i32 = 1;
pub const FW_BOLD: i32 = 700;
pub const FW_NORMAL: i32 = 400;
pub const DEFAULT_CHARSET: DWORD = 1;
pub const CLEARTYPE_QUALITY: DWORD = 5;
pub const BI_RGB: DWORD = 0;
pub const DIB_RGB_COLORS: UINT = 0;
pub const DT_CENTER: UINT = 0x01;
pub const DT_VCENTER: UINT = 0x04;
pub const DT_SINGLELINE: UINT = 0x20;
pub const IDC_ARROW: usize = 32512;
pub const IDC_HAND: usize = 32649;

// Open/Save File Dialog
pub const OFN_FILEMUSTEXIST: DWORD = 0x0000_1000;
pub const OFN_PATHMUSTEXIST: DWORD = 0x0000_0800;
pub const OFN_OVERWRITEPROMPT: DWORD = 0x0000_0002;
pub const OFN_HIDEREADONLY: DWORD = 0x0000_0004;

// Structs
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct POINT {
    pub x: LONG,
    pub y: LONG,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct RECT {
    pub left: LONG,
    pub top: LONG,
    pub right: LONG,
    pub bottom: LONG,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct MSG {
    pub hwnd: HWND,
    pub message: UINT,
    pub wParam: WPARAM,
    pub lParam: LPARAM,
    pub time: DWORD,
    pub pt: POINT,
}

impl Default for MSG {
    fn default() -> Self {
        unsafe { std::mem::zeroed() }
    }
}

#[repr(C)]
pub struct WNDCLASSEXW {
    pub cbSize: UINT,
    pub style: UINT,
    pub lpfnWndProc: WNDPROC,
    pub cbClsExtra: i32,
    pub cbWndExtra: i32,
    pub hInstance: HINSTANCE,
    pub hIcon: HICON,
    pub hCursor: HCURSOR,
    pub hbrBackground: HBRUSH,
    pub lpszMenuName: LPCWSTR,
    pub lpszClassName: LPCWSTR,
    pub hIconSm: HICON,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct KBDLLHOOKSTRUCT {
    pub vkCode: DWORD,
    pub scanCode: DWORD,
    pub flags: DWORD,
    pub time: DWORD,
    pub dwExtraInfo: ULONG_PTR,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct GUITHREADINFO {
    pub cbSize: DWORD,
    pub flags: DWORD,
    pub hwndActive: HWND,
    pub hwndFocus: HWND,
    pub hwndCapture: HWND,
    pub hwndMenuOwner: HWND,
    pub hwndMoveSize: HWND,
    pub hwndCaret: HWND,
    pub rcCaret: RECT,
}

impl Default for GUITHREADINFO {
    fn default() -> Self {
        let mut s: Self = unsafe { std::mem::zeroed() };
        s.cbSize = std::mem::size_of::<Self>() as DWORD;
        s
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct KEYBDINPUT {
    pub wVk: WORD,
    pub wScan: WORD,
    pub dwFlags: DWORD,
    pub time: DWORD,
    pub dwExtraInfo: ULONG_PTR,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct MOUSEINPUT {
    pub dx: LONG,
    pub dy: LONG,
    pub mouseData: DWORD,
    pub dwFlags: DWORD,
    pub time: DWORD,
    pub dwExtraInfo: ULONG_PTR,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub union INPUT_UNION {
    pub mi: MOUSEINPUT,
    pub ki: KEYBDINPUT,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct INPUT {
    pub r#type: DWORD,
    pub u: INPUT_UNION,
}

#[repr(C)]
pub struct NOTIFYICONDATAW {
    pub cbSize: DWORD,
    pub hWnd: HWND,
    pub uID: UINT,
    pub uFlags: UINT,
    pub uCallbackMessage: UINT,
    pub hIcon: HICON,
    pub szTip: [u16; 128],
    pub dwState: DWORD,
    pub dwStateMask: DWORD,
    pub szInfo: [u16; 256],
    pub uTimeoutOrVersion: UINT,
    pub szInfoTitle: [u16; 64],
    pub dwInfoFlags: DWORD,
    pub guidItem: [u8; 16],
    pub hBalloonIcon: HICON,
}

impl Default for NOTIFYICONDATAW {
    fn default() -> Self {
        let mut s: Self = unsafe { std::mem::zeroed() };
        s.cbSize = std::mem::size_of::<Self>() as DWORD;
        s
    }
}

#[repr(C)]
pub struct BITMAPINFOHEADER {
    pub biSize: DWORD,
    pub biWidth: LONG,
    pub biHeight: LONG,
    pub biPlanes: WORD,
    pub biBitCount: WORD,
    pub biCompression: DWORD,
    pub biSizeImage: DWORD,
    pub biXPelsPerMeter: LONG,
    pub biYPelsPerMeter: LONG,
    pub biClrUsed: DWORD,
    pub biClrImportant: DWORD,
}

#[repr(C)]
pub struct BITMAPINFO {
    pub bmiHeader: BITMAPINFOHEADER,
    pub bmiColors: [u32; 1],
}

#[repr(C)]
pub struct ICONINFO {
    pub fIcon: BOOL,
    pub xHotspot: DWORD,
    pub yHotspot: DWORD,
    pub hbmMask: HBITMAP,
    pub hbmColor: HBITMAP,
}

#[repr(C)]
pub struct LOGFONTW {
    pub lfHeight: LONG,
    pub lfWidth: LONG,
    pub lfEscapement: LONG,
    pub lfOrientation: LONG,
    pub lfWeight: LONG,
    pub lfItalic: BYTE,
    pub lfUnderline: BYTE,
    pub lfStrikeOut: BYTE,
    pub lfCharSet: BYTE,
    pub lfOutPrecision: BYTE,
    pub lfClipPrecision: BYTE,
    pub lfQuality: BYTE,
    pub lfPitchAndFamily: BYTE,
    pub lfFaceName: [u16; 32],
}

impl Default for LOGFONTW {
    fn default() -> Self {
        unsafe { std::mem::zeroed() }
    }
}

#[repr(C)]
pub struct OPENFILENAMEW {
    pub lStructSize: DWORD,
    pub hwndOwner: HWND,
    pub hInstance: HINSTANCE,
    pub lpstrFilter: LPCWSTR,
    pub lpstrCustomFilter: LPWSTR,
    pub nMaxCustFilter: DWORD,
    pub nFilterIndex: DWORD,
    pub lpstrFile: LPWSTR,
    pub nMaxFile: DWORD,
    pub lpstrFileTitle: LPWSTR,
    pub nMaxFileTitle: DWORD,
    pub lpstrInitialDir: LPCWSTR,
    pub lpstrTitle: LPCWSTR,
    pub Flags: DWORD,
    pub nFileOffset: WORD,
    pub nFileExtension: WORD,
    pub lpstrDefExt: LPCWSTR,
    pub lCustData: LPARAM,
    pub lpfnHook: *mut c_void,
    pub lpTemplateName: LPCWSTR,
    pub pvReserved: *mut c_void,
    pub dwReserved: DWORD,
    pub FlagsEx: DWORD,
}

impl Default for OPENFILENAMEW {
    fn default() -> Self {
        let mut s: Self = unsafe { std::mem::zeroed() };
        s.lStructSize = std::mem::size_of::<Self>() as DWORD;
        s
    }
}

#[repr(C)]
pub struct INITCOMMONCONTROLSEX {
    pub dwSize: DWORD,
    pub dwICC: DWORD,
}

#[link(name = "user32")]
unsafe extern "system" {
    pub fn RegisterClassExW(lpwcx: *const WNDCLASSEXW) -> ATOM;
    pub fn CreateWindowExW(
        dwExStyle: DWORD,
        lpClassName: LPCWSTR,
        lpWindowName: LPCWSTR,
        dwStyle: DWORD,
        X: i32,
        Y: i32,
        nWidth: i32,
        nHeight: i32,
        hWndParent: HWND,
        hMenu: HMENU,
        hInstance: HINSTANCE,
        lpParam: LPVOID,
    ) -> HWND;
    pub fn DestroyWindow(hWnd: HWND) -> BOOL;
    pub fn DefWindowProcW(hWnd: HWND, Msg: UINT, wParam: WPARAM, lParam: LPARAM) -> LRESULT;
    pub fn ShowWindow(hWnd: HWND, nCmdShow: i32) -> BOOL;
    pub fn UpdateWindow(hWnd: HWND) -> BOOL;
    pub fn IsWindow(hWnd: HWND) -> BOOL;
    pub fn IsWindowVisible(hWnd: HWND) -> BOOL;
    pub fn EnableWindow(hWnd: HWND, bEnable: BOOL) -> BOOL;
    pub fn SetForegroundWindow(hWnd: HWND) -> BOOL;
    pub fn BringWindowToTop(hWnd: HWND) -> BOOL;
    pub fn GetForegroundWindow() -> HWND;
    pub fn FindWindowW(lpClassName: LPCWSTR, lpWindowName: LPCWSTR) -> HWND;
    pub fn GetWindowThreadProcessId(hWnd: HWND, lpdwProcessId: *mut DWORD) -> DWORD;
    pub fn GetGUIThreadInfo(idThread: DWORD, pgui: *mut GUITHREADINFO) -> BOOL;
    pub fn GetClassNameA(hWnd: HWND, lpClassName: LPSTR, nMaxCount: i32) -> i32;
    pub fn SetWindowPos(
        hWnd: HWND,
        hWndInsertAfter: HWND,
        X: i32,
        Y: i32,
        cx: i32,
        cy: i32,
        uFlags: UINT,
    ) -> BOOL;
    pub fn GetWindowTextW(hWnd: HWND, lpString: LPWSTR, nMaxCount: i32) -> i32;
    pub fn GetWindowTextLengthW(hWnd: HWND) -> i32;
    pub fn SetWindowTextW(hWnd: HWND, lpString: LPCWSTR) -> BOOL;
    pub fn GetMessageW(lpMsg: *mut MSG, hWnd: HWND, wMsgFilterMin: UINT, wMsgFilterMax: UINT) -> BOOL;
    pub fn TranslateMessage(lpMsg: *const MSG) -> BOOL;
    pub fn DispatchMessageW(lpMsg: *const MSG) -> LRESULT;
    pub fn IsDialogMessageW(hDlg: HWND, lpMsg: *const MSG) -> BOOL;
    pub fn PostQuitMessage(nExitCode: i32);
    pub fn PostMessageW(hWnd: HWND, Msg: UINT, wParam: WPARAM, lParam: LPARAM) -> BOOL;
    pub fn SendMessageW(hWnd: HWND, Msg: UINT, wParam: WPARAM, lParam: LPARAM) -> LRESULT;
    pub fn RegisterWindowMessageW(lpString: LPCWSTR) -> UINT;
    pub fn MessageBoxW(hWnd: HWND, lpText: LPCWSTR, lpCaption: LPCWSTR, uType: UINT) -> i32;
    pub fn MessageBeep(uType: UINT) -> BOOL;
    pub fn GetSystemMetrics(nIndex: i32) -> i32;
    pub fn GetCursorPos(lpPoint: *mut POINT) -> BOOL;
    pub fn LoadCursorW(hInstance: HINSTANCE, lpCursorName: LPCWSTR) -> HCURSOR;
    pub fn GetWindowLongPtrW(hWnd: HWND, nIndex: i32) -> isize;
    pub fn SetWindowLongPtrW(hWnd: HWND, nIndex: i32, dwNewLong: isize) -> isize;
    pub fn CallWindowProcW(
        lpPrevWndFunc: isize,
        hWnd: HWND,
        Msg: UINT,
        wParam: WPARAM,
        lParam: LPARAM,
    ) -> LRESULT;
    pub fn SetWindowsHookExA(idHook: i32, lpfn: HOOKPROC, hmod: HINSTANCE, dwThreadId: DWORD) -> HHOOK;
    pub fn UnhookWindowsHookEx(hhk: HHOOK) -> BOOL;
    pub fn CallNextHookEx(hhk: HHOOK, nCode: i32, wParam: WPARAM, lParam: LPARAM) -> LRESULT;
    pub fn SetWinEventHook(
        eventMin: DWORD,
        eventMax: DWORD,
        hmodWinEventProc: HMODULE,
        pfnWinEventProc: WINEVENTPROC,
        idProcess: DWORD,
        idThread: DWORD,
        dwFlags: DWORD,
    ) -> HWINEVENTHOOK;
    pub fn UnhookWinEvent(hWinEventHook: HWINEVENTHOOK) -> BOOL;
    pub fn GetKeyState(nVirtKey: i32) -> i16;
    pub fn GetAsyncKeyState(vKey: i32) -> i16;
    pub fn GetKeyboardState(lpKeyState: *mut BYTE) -> BOOL;
    pub fn GetKeyboardLayout(idThread: DWORD) -> HKL;
    pub fn MapVirtualKeyA(uCode: UINT, uMapType: UINT) -> UINT;
    pub fn ToAsciiEx(
        uVirtKey: UINT,
        uScanCode: UINT,
        lpKeyState: *const BYTE,
        lpChar: *mut WORD,
        uFlags: UINT,
        dwhkl: HKL,
    ) -> i32;
    pub fn SendInput(cInputs: UINT, pInputs: *const INPUT, cbSize: i32) -> UINT;
    pub fn keybd_event(bVk: BYTE, bScan: BYTE, dwFlags: DWORD, dwExtraInfo: ULONG_PTR);
    pub fn GetMessageExtraInfo() -> LPARAM;
    pub fn CreatePopupMenu() -> HMENU;
    pub fn DestroyMenu(hMenu: HMENU) -> BOOL;
    pub fn AppendMenuW(hMenu: HMENU, uFlags: UINT, uIDNewItem: usize, lpNewItem: LPCWSTR) -> BOOL;
    pub fn SetMenuDefaultItem(hMenu: HMENU, uItem: UINT, fByPos: UINT) -> BOOL;
    pub fn TrackPopupMenu(
        hMenu: HMENU,
        uFlags: UINT,
        x: i32,
        y: i32,
        nReserved: i32,
        hWnd: HWND,
        prcRect: *const RECT,
    ) -> BOOL;
    pub fn CreateIconIndirect(piconinfo: *const ICONINFO) -> HICON;
    pub fn DestroyIcon(hIcon: HICON) -> BOOL;
    pub fn OpenClipboard(hWndNewOwner: HWND) -> BOOL;
    pub fn CloseClipboard() -> BOOL;
    pub fn EmptyClipboard() -> BOOL;
    pub fn IsClipboardFormatAvailable(format: UINT) -> BOOL;
    pub fn GetClipboardData(uFormat: UINT) -> HANDLE;
    pub fn SetClipboardData(uFormat: UINT, hMem: HANDLE) -> HANDLE;
    pub fn RegisterClipboardFormatW(lpszFormat: LPCWSTR) -> UINT;
    pub fn GetDC(hWnd: HWND) -> HDC;
    pub fn ReleaseDC(hWnd: HWND, hDC: HDC) -> i32;
    pub fn DrawTextW(hdc: HDC, lpchText: LPCWSTR, cchText: i32, lprc: *mut RECT, format: UINT) -> i32;
    pub fn FillRect(hdc: HDC, lprc: *const RECT, hbr: HBRUSH) -> i32;
    pub fn PostThreadMessageW(idThread: DWORD, Msg: UINT, wParam: WPARAM, lParam: LPARAM) -> BOOL;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    pub fn GetModuleHandleW(lpModuleName: LPCWSTR) -> HMODULE;
    pub fn GetCurrentThreadId() -> DWORD;
    pub fn OpenProcess(dwDesiredAccess: DWORD, bInheritHandle: BOOL, dwProcessId: DWORD) -> HANDLE;
    pub fn CloseHandle(hObject: HANDLE) -> BOOL;
    pub fn QueryFullProcessImageNameA(
        hProcess: HANDLE,
        dwFlags: DWORD,
        lpExeName: LPSTR,
        lpdwSize: *mut DWORD,
    ) -> BOOL;
    pub fn GlobalAlloc(uFlags: UINT, dwBytes: usize) -> HGLOBAL;
    pub fn GlobalLock(hMem: HGLOBAL) -> LPVOID;
    pub fn GlobalUnlock(hMem: HGLOBAL) -> BOOL;
    pub fn GlobalFree(hMem: HGLOBAL) -> HGLOBAL;
    pub fn GlobalSize(hMem: HGLOBAL) -> usize;
    pub fn Sleep(dwMilliseconds: DWORD);
}

#[link(name = "gdi32")]
unsafe extern "system" {
    pub fn GetStockObject(i: i32) -> HGDIOBJ;
    pub fn CreateFontIndirectW(lplf: *const LOGFONTW) -> HFONT;
    pub fn CreateCompatibleDC(hdc: HDC) -> HDC;
    pub fn DeleteDC(hdc: HDC) -> BOOL;
    pub fn CreateDIBSection(
        hdc: HDC,
        pbmi: *const BITMAPINFO,
        usage: UINT,
        ppvBits: *mut LPVOID,
        hSection: HANDLE,
        offset: DWORD,
    ) -> HBITMAP;
    pub fn CreateBitmap(
        nWidth: i32,
        nHeight: i32,
        nPlanes: UINT,
        nBitCount: UINT,
        lpBits: LPCVOID,
    ) -> HBITMAP;
    pub fn CreateSolidBrush(color: COLORREF) -> HBRUSH;
    pub fn SelectObject(hdc: HDC, h: HGDIOBJ) -> HGDIOBJ;
    pub fn DeleteObject(ho: HGDIOBJ) -> BOOL;
    pub fn SetBkMode(hdc: HDC, mode: i32) -> i32;
    pub fn SetTextColor(hdc: HDC, color: COLORREF) -> COLORREF;
}

#[link(name = "shell32")]
unsafe extern "system" {
    pub fn Shell_NotifyIconW(dwMessage: DWORD, lpData: *const NOTIFYICONDATAW) -> BOOL;
    pub fn ShellExecuteW(
        hwnd: HWND,
        lpOperation: LPCWSTR,
        lpFile: LPCWSTR,
        lpParameters: LPCWSTR,
        lpDirectory: LPCWSTR,
        nShowCmd: i32,
    ) -> HINSTANCE;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    pub fn RegOpenKeyExW(
        hKey: HKEY,
        lpSubKey: LPCWSTR,
        ulOptions: DWORD,
        samDesired: DWORD,
        phkResult: *mut HKEY,
    ) -> LSTATUS;
    pub fn RegCreateKeyExW(
        hKey: HKEY,
        lpSubKey: LPCWSTR,
        Reserved: DWORD,
        lpClass: LPWSTR,
        dwOptions: DWORD,
        samDesired: DWORD,
        lpSecurityAttributes: LPVOID,
        phkResult: *mut HKEY,
        lpdwDisposition: *mut DWORD,
    ) -> LSTATUS;
    pub fn RegQueryValueExW(
        hKey: HKEY,
        lpValueName: LPCWSTR,
        lpReserved: *mut DWORD,
        lpType: *mut DWORD,
        lpData: *mut BYTE,
        lpcbData: *mut DWORD,
    ) -> LSTATUS;
    pub fn RegSetValueExW(
        hKey: HKEY,
        lpValueName: LPCWSTR,
        Reserved: DWORD,
        dwType: DWORD,
        lpData: *const BYTE,
        cbData: DWORD,
    ) -> LSTATUS;
    pub fn RegDeleteValueW(hKey: HKEY, lpValueName: LPCWSTR) -> LSTATUS;
    pub fn RegCloseKey(hKey: HKEY) -> LSTATUS;
}

#[link(name = "comctl32")]
unsafe extern "system" {
    pub fn InitCommonControlsEx(picce: *const INITCOMMONCONTROLSEX) -> BOOL;
}

#[link(name = "comdlg32")]
unsafe extern "system" {
    pub fn GetOpenFileNameW(lpofn: *mut OPENFILENAMEW) -> BOOL;
    pub fn GetSaveFileNameW(lpofn: *mut OPENFILENAMEW) -> BOOL;
}

#[link(name = "imm32")]
unsafe extern "system" {
    pub fn ImmGetContext(hWnd: HWND) -> HIMC;
    pub fn ImmCreateContext() -> HIMC;
    pub fn ImmAssociateContext(hWnd: HWND, hIMC: HIMC) -> HIMC;
    pub fn ImmSetOpenStatus(hIMC: HIMC, fOpen: BOOL) -> BOOL;
    pub fn ImmSetCompositionStringW(
        hIMC: HIMC,
        dwIndex: DWORD,
        lpComp: LPCVOID,
        dwCompLen: DWORD,
        lpRead: LPCVOID,
        dwReadLen: DWORD,
    ) -> BOOL;
    pub fn ImmReleaseContext(hWnd: HWND, hIMC: HIMC) -> BOOL;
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

pub fn msg_box(hwnd: HWND, text: &str, caption: &str, flags: UINT) -> i32 {
    let wt = to_wide(text);
    let wc = to_wide(caption);
    unsafe { MessageBoxW(hwnd, wt.as_ptr(), wc.as_ptr(), flags) }
}

pub fn create_ui_font(height: i32, bold: bool) -> HFONT {
    let mut lf = LOGFONTW::default();
    lf.lfHeight = height;
    lf.lfWeight = if bold { FW_BOLD } else { FW_NORMAL };
    lf.lfCharSet = DEFAULT_CHARSET as u8;
    lf.lfQuality = CLEARTYPE_QUALITY as u8;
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
    let mut ofn = OPENFILENAMEW::default();
    ofn.hwndOwner = owner;
    ofn.lpstrFilter = filter.as_ptr();
    ofn.lpstrFile = file_buf.as_mut_ptr();
    ofn.nMaxFile = file_buf.len() as DWORD;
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
    ofn.hwndOwner = owner;
    ofn.lpstrFilter = filter.as_ptr();
    ofn.lpstrFile = file_buf.as_mut_ptr();
    ofn.nMaxFile = file_buf.len() as DWORD;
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
    use super::*;

    pub fn open_read(subkey: &str) -> Option<HKEY> {
        let mut hkey: HKEY = ptr::null_mut();
        let ws = to_wide(subkey);
        let st = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, ws.as_ptr(), 0, KEY_READ, &mut hkey) };
        if st == 0 { Some(hkey) } else { None }
    }

    pub fn create_write(subkey: &str) -> Option<HKEY> {
        let mut hkey: HKEY = ptr::null_mut();
        let mut disp: DWORD = 0;
        let ws = to_wide(subkey);
        let st = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                ws.as_ptr(),
                0,
                ptr::null_mut(),
                0,
                KEY_READ | KEY_WRITE,
                ptr::null_mut(),
                &mut hkey,
                &mut disp,
            )
        };
        if st == 0 { Some(hkey) } else { None }
    }

    pub fn read_dword(hkey: HKEY, name: &str) -> Option<u32> {
        let wn = to_wide(name);
        let mut val: DWORD = 0;
        let mut ty: DWORD = 0;
        let mut cb: DWORD = 4;
        let st = unsafe {
            RegQueryValueExW(
                hkey,
                wn.as_ptr(),
                ptr::null_mut(),
                &mut ty,
                (&mut val as *mut DWORD).cast::<BYTE>(),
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
                (&val as *const DWORD).cast::<BYTE>(),
                4,
            );
        }
    }

    pub fn read_string(hkey: HKEY, name: &str) -> Option<String> {
        let wn = to_wide(name);
        let mut ty: DWORD = 0;
        let mut cb: DWORD = 0;
        let st = unsafe {
            RegQueryValueExW(hkey, wn.as_ptr(), ptr::null_mut(), &mut ty, ptr::null_mut(), &mut cb)
        };
        if st != 0 || cb == 0 {
            return None;
        }
        let mut buf = vec![0u16; (cb as usize + 1) / 2];
        let st = unsafe {
            RegQueryValueExW(
                hkey,
                wn.as_ptr(),
                ptr::null_mut(),
                &mut ty,
                buf.as_mut_ptr().cast::<BYTE>(),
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
                wv.as_ptr().cast::<BYTE>(),
                (wv.len() * 2) as DWORD,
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
