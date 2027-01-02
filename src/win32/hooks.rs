//! Low-level keyboard, mouse, and foreground-window hooks.
//!
//! Mirrors UniKeyNT's hook engine (`0x14001E080..0x1400209C0`, `0x140024960`).

use std::collections::{HashMap, VecDeque};
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::thread::JoinHandle;

use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::Threading::{
    GetCurrentThreadId, OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameA,
};
use windows_sys::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyState, GetKeyboardLayout, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT,
    KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE, KEYEVENTF_UNICODE, MAPVK_VK_TO_VSC,
    MapVirtualKeyA, SendInput, ToAsciiEx, VIRTUAL_KEY, VK_ADD, VK_BACK, VK_CAPITAL, VK_CONTROL,
    VK_DECIMAL, VK_DELETE, VK_DIVIDE, VK_DOWN, VK_END, VK_ESCAPE, VK_F1, VK_F2, VK_F3, VK_F4,
    VK_F5, VK_F6, VK_F9, VK_F24, VK_HOME, VK_INSERT, VK_LCONTROL, VK_LEFT, VK_LMENU, VK_LSHIFT,
    VK_LWIN, VK_MENU, VK_MULTIPLY, VK_NEXT, VK_NUMLOCK, VK_NUMPAD0, VK_NUMPAD9, VK_OEM_1,
    VK_OEM_2, VK_OEM_3, VK_OEM_4, VK_OEM_5, VK_OEM_6, VK_OEM_7, VK_OEM_COMMA, VK_OEM_MINUS,
    VK_OEM_PERIOD, VK_OEM_PLUS, VK_PACKET, VK_PRIOR, VK_RCONTROL, VK_RETURN, VK_RIGHT, VK_RMENU,
    VK_RSHIFT, VK_RWIN, VK_SCROLL, VK_SHIFT, VK_SPACE, VK_SUBTRACT, VK_TAB, VK_UP, VK_V,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, EVENT_OBJECT_FOCUS, EVENT_SYSTEM_FOREGROUND,
    EVENT_SYSTEM_MENUEND, EVENT_SYSTEM_MENUPOPUPEND, EVENT_SYSTEM_MENUPOPUPSTART,
    EVENT_SYSTEM_MENUSTART, GUI_INMENUMODE, GUI_POPUPMENUMODE, GUITHREADINFO, GW_OWNER,
    GetClassNameA, GetForegroundWindow, GetGUIThreadInfo, GetMessageExtraInfo, GetMessageW,
    GetParent, GetWindow, GetWindowThreadProcessId, HHOOK, KBDLLHOOKSTRUCT, LLKHF_INJECTED,
    LLKHF_UP, MB_ICONERROR, MSG, OBJID_CLIENT, OBJID_WINDOW, PostMessageW, PostThreadMessageW,
    SetWindowsHookExA, TranslateMessage, UnhookWindowsHookEx, WH_KEYBOARD_LL, WH_MOUSE_LL,
    WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_LBUTTONDOWN, WM_QUIT,
};

use crate::charsets::CharsetId;
use crate::config::{
    HotkeyTracker, Modifiers, UserPref, default_keymap_path, default_macro_path,
    default_process_state_path, normalize_quirk_processes,
};
use crate::engine::EngineOutBuf;
use crate::engine::UkEngine;
use crate::input_method::{InputMethodId, load_keymap_file};
use crate::process_state::ProcessStateStore;
use crate::win32::clipboard::set_clipboard_unicode;
use crate::win32::{
    SWITCH_NOTIFY_SILENT, SWITCH_NOTIFY_TRAY_ONLY, WM_APP_CONVERT_CLIPBOARD, WM_APP_SET_CHARSET,
    WM_APP_SHOW_CONFIG, WM_APP_SHOW_TOOLKIT, WM_APP_SWITCH_NOTIFY, msg_box,
};

const MAX_QUEUED_KEYS: usize = 128;
const HKL_US_QWERTY: usize = 0x0409_0409;
const SMALL_U16_CAP: usize = 32;
const STACK_INPUT_CAP: usize = 64;

#[inline]
#[allow(clippy::too_many_arguments)]
fn build_key_modifiers_snapshot(
    vk: VIRTUAL_KEY,
    is_up: bool,
    lctrl_raw: bool,
    rctrl_raw: bool,
    lshift_raw: bool,
    rshift_raw: bool,
    lalt_raw: bool,
    ralt_raw: bool,
    lwin_raw: bool,
    rwin_raw: bool,
    caps: bool,
    numlock: bool,
) -> KeyModifiersSnapshot {
    let mut lctrl = lctrl_raw;
    let mut rctrl = rctrl_raw;
    let mut lshift = lshift_raw;
    let mut rshift = rshift_raw;
    let mut lalt = lalt_raw;
    let mut ralt = ralt_raw;
    let mut lwin = lwin_raw;
    let mut rwin = rwin_raw;
    match vk {
        VK_LCONTROL => lctrl = !is_up,
        VK_RCONTROL => rctrl = !is_up,
        VK_CONTROL => {
            lctrl = !is_up;
            rctrl = !is_up;
        }
        VK_LSHIFT => lshift = !is_up,
        VK_RSHIFT => rshift = !is_up,
        VK_SHIFT => {
            lshift = !is_up;
            rshift = !is_up;
        }
        VK_LMENU => lalt = !is_up,
        VK_RMENU => ralt = !is_up,
        VK_MENU => {
            lalt = !is_up;
            ralt = !is_up;
        }
        VK_LWIN => lwin = !is_up,
        VK_RWIN => rwin = !is_up,
        _ => {}
    }

    KeyModifiersSnapshot {
        shift: lshift_raw || rshift_raw,
        ctrl: lctrl_raw || rctrl_raw,
        alt: lalt_raw || ralt_raw,
        lshift: lshift_raw,
        rshift: rshift_raw,
        lctrl: lctrl_raw,
        rctrl: rctrl_raw,
        lalt: lalt_raw,
        ralt: ralt_raw,
        win_down: lwin_raw || rwin_raw,
        caps,
        numlock,
        ev_mods: Modifiers {
            ctrl: lctrl || rctrl,
            shift: lshift || rshift,
            alt: lalt || ralt,
            win: lwin || rwin,
        },
    }
}

fn read_key_modifiers(vk: VIRTUAL_KEY, is_up: bool) -> KeyModifiersSnapshot {
    unsafe {
        let down = |k: VIRTUAL_KEY| (GetAsyncKeyState(i32::from(k)) as u16 & 0x8000) != 0;
        let lctrl_raw = down(VK_LCONTROL);
        let rctrl_raw = down(VK_RCONTROL);
        let lshift_raw = down(VK_LSHIFT);
        let rshift_raw = down(VK_RSHIFT);
        let lalt_raw = down(VK_LMENU);
        let ralt_raw = down(VK_RMENU);
        let lwin_raw = down(VK_LWIN);
        let rwin_raw = down(VK_RWIN);
        let caps = (GetKeyState(i32::from(VK_CAPITAL)) & 1) != 0;
        let numlock = (GetKeyState(i32::from(VK_NUMLOCK)) & 1) != 0;
        build_key_modifiers_snapshot(
            vk, is_up, lctrl_raw, rctrl_raw, lshift_raw, rshift_raw, lalt_raw, ralt_raw, lwin_raw,
            rwin_raw, caps, numlock,
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TranslateResult {
    Char(u8),
    None,
    Fallback,
}

#[inline]
fn vk_to_us_ascii(vk: VIRTUAL_KEY, shift: bool, caps: bool, numlock: bool) -> TranslateResult {
    match vk {
        0x41..=0x5A => {
            let b = vk as u8;
            TranslateResult::Char(if shift ^ caps { b } else { b + 32 })
        }
        0x30..=0x39 => {
            const SHIFTED: &[u8; 10] = b")!@#$%^&*(";
            TranslateResult::Char(if shift {
                SHIFTED[(vk - 0x30) as usize]
            } else {
                vk as u8
            })
        }
        VK_SPACE => TranslateResult::Char(b' '),
        VK_BACK => TranslateResult::Char(0x08),
        VK_TAB => TranslateResult::Char(b'\t'),
        VK_RETURN => TranslateResult::Char(b'\r'),
        VK_ESCAPE => TranslateResult::Char(0x1B),
        VK_NUMPAD0..=VK_NUMPAD9 => {
            if numlock && !shift {
                TranslateResult::Char(b'0' + (vk - VK_NUMPAD0) as u8)
            } else {
                TranslateResult::Fallback
            }
        }
        VK_DECIMAL => {
            if numlock && !shift {
                TranslateResult::Char(b'.')
            } else {
                TranslateResult::Fallback
            }
        }
        VK_MULTIPLY => TranslateResult::Char(b'*'),
        VK_ADD => TranslateResult::Char(b'+'),
        VK_SUBTRACT => TranslateResult::Char(b'-'),
        VK_DIVIDE => TranslateResult::Char(b'/'),
        VK_OEM_1 => TranslateResult::Char(if shift { b':' } else { b';' }),
        VK_OEM_PLUS => TranslateResult::Char(if shift { b'+' } else { b'=' }),
        VK_OEM_COMMA => TranslateResult::Char(if shift { b'<' } else { b',' }),
        VK_OEM_MINUS => TranslateResult::Char(if shift { b'_' } else { b'-' }),
        VK_OEM_PERIOD => TranslateResult::Char(if shift { b'>' } else { b'.' }),
        VK_OEM_2 => TranslateResult::Char(if shift { b'?' } else { b'/' }),
        VK_OEM_3 => TranslateResult::Char(if shift { b'~' } else { b'`' }),
        VK_OEM_4 => TranslateResult::Char(if shift { b'{' } else { b'[' }),
        VK_OEM_5 => TranslateResult::Char(if shift { b'|' } else { b'\\' }),
        VK_OEM_6 => TranslateResult::Char(if shift { b'}' } else { b']' }),
        VK_OEM_7 => TranslateResult::Char(if shift { b'"' } else { b'\'' }),
        VK_SHIFT | VK_LSHIFT | VK_RSHIFT | VK_CONTROL | VK_LCONTROL | VK_RCONTROL | VK_MENU
        | VK_LMENU | VK_RMENU | VK_INSERT | VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN | VK_HOME
        | VK_END | VK_PRIOR | VK_NEXT | VK_DELETE | VK_CAPITAL | VK_NUMLOCK | VK_SCROLL
        | VK_F1..=VK_F24 => TranslateResult::None,
        _ => TranslateResult::Fallback,
    }
}

#[derive(Clone, Copy)]
struct QueuedKey {
    ch: u8,
    vk: u32,
    dead_key: bool,
}

struct HookState {
    hwnd_main: HWND,
    engine: UkEngine,
    out_buf: EngineOutBuf,
    pref: UserPref,
    process_states: ProcessStateStore,
    exe_cache: HashMap<u32, (String, bool)>,

    hooks_active: bool,
    is_injecting: bool,
    left_shift_was_down: bool,
    right_shift_was_down: bool,

    // Switch hotkey tracking
    hotkey_tracker: HotkeyTracker,
    ctrl_tap_pending: bool,
    shift_tap_pending: bool,
    fn_swallow_up: bool,

    // Active foreground window context
    cached_fg: HWND,
    cached_focus: HWND,
    fg_tid: u32,
    focus_dirty: bool,
    fg_is_autocomplete: bool,
    fg_is_gdk: bool,
    fg_is_win_x_host: bool,
    win_x_menu_active: bool,

    // Cached keyboard layout for the foreground thread
    cached_hkl: isize,
    cached_hkl_tid: u32,
    hkl_is_us_qwerty: bool,

    // Last non-ignored foreground app for PerAppMode (so tray clicks target the real app)
    last_app_pid: u32,
    last_app_exe: String,
    // Pending mode change flag for PerAppMode when no target app is known yet
    pending_per_app_save: bool,

    // Queued keystrokes typed during injection
    key_queue: VecDeque<QueuedKey>,

    // Cached scan codes
    scan_back: u16,
    scan_lshift: u16,
    scan_rshift: u16,
    scan_ctrl: u16,
    scan_shift: u16,
}

// SAFETY: HWND values are opaque process-wide window handles, not dereferenced pointers;
// callers must make thread-affine Win32 calls from their owning thread.
unsafe impl Send for HookState {}

impl HookState {
    fn new() -> Self {
        let engine = UkEngine::new();
        let mut process_states = ProcessStateStore::new();
        process_states.load(&default_process_state_path());

        let mut st = Self {
            hwnd_main: ptr::null_mut(),
            engine,
            out_buf: EngineOutBuf::with_capacity(64),
            pref: UserPref::default(),
            process_states,
            exe_cache: HashMap::new(),
            hooks_active: true,
            is_injecting: false,
            left_shift_was_down: false,
            right_shift_was_down: false,
            hotkey_tracker: HotkeyTracker::new(),
            ctrl_tap_pending: false,
            shift_tap_pending: false,
            fn_swallow_up: false,
            cached_fg: ptr::null_mut(),
            cached_focus: ptr::null_mut(),
            fg_tid: 0,
            focus_dirty: true,
            fg_is_autocomplete: false,
            fg_is_gdk: false,
            fg_is_win_x_host: false,
            win_x_menu_active: false,
            cached_hkl: 0,
            cached_hkl_tid: 0,
            hkl_is_us_qwerty: false,
            last_app_pid: 0,
            last_app_exe: String::new(),
            pending_per_app_save: false,
            key_queue: VecDeque::new(),
            scan_back: 0,
            scan_lshift: 0,
            scan_rshift: 0,
            scan_ctrl: 0,
            scan_shift: 0,
        };
        unsafe {
            st.scan_back = MapVirtualKeyA(u32::from(VK_BACK), MAPVK_VK_TO_VSC) as u16;
            st.scan_lshift = MapVirtualKeyA(u32::from(VK_LSHIFT), MAPVK_VK_TO_VSC) as u16;
            st.scan_rshift = MapVirtualKeyA(u32::from(VK_RSHIFT), MAPVK_VK_TO_VSC) as u16;
            st.scan_ctrl = MapVirtualKeyA(u32::from(VK_CONTROL), MAPVK_VK_TO_VSC) as u16;
            st.scan_shift = MapVirtualKeyA(u32::from(VK_SHIFT), MAPVK_VK_TO_VSC) as u16;
        }
        st.apply_pref(&UserPref::default());
        st
    }

    fn apply_pref(&mut self, pref: &UserPref) {
        let normalized_quirks = normalize_quirk_processes(&pref.quirk_processes);
        let quirks_changed = self.pref.quirk_processes != normalized_quirks;
        self.pref = pref.clone();
        self.pref.quirk_processes = normalized_quirks;
        self.engine.options.viet_mode = self.effective_vietnamese();
        self.engine.options.free_marking = pref.free_marking;
        self.engine.options.modern_style = pref.modern_style;
        self.engine.options.macro_enabled = pref.macro_enabled;
        self.engine.options.spell_check_enabled = pref.spell_check_enabled;
        self.engine.options.auto_non_vn_restore = pref.auto_non_vn_restore;
        self.engine.options.auto_upcase_macro = pref.auto_upcase_macro;
        if let Some(cs) = CharsetId::from_i32(pref.code_table) {
            self.engine.set_charset(cs);
        }
        if let Some(im) = InputMethodId::from_i32(pref.input_method) {
            if im == InputMethodId::UserDefined {
                if let Ok(entries) = load_keymap_file(&default_keymap_path()) {
                    self.engine.set_user_keymap(&entries);
                } else {
                    self.engine.set_input_method(InputMethodId::Telex);
                }
            } else {
                self.engine.set_input_method(im);
            }
        }
        if quirks_changed {
            let quirks = &self.pref.quirk_processes;
            for (exe_upper, is_quirk) in self.exe_cache.values_mut() {
                *is_quirk = is_autocomplete_quirk_exe(exe_upper, quirks);
            }
            self.cached_fg = ptr::null_mut();
            self.cached_focus = ptr::null_mut();
            self.fg_tid = 0;
            self.focus_dirty = true;
            self.cached_hkl_tid = 0;
            self.fg_is_autocomplete = false;
            self.fg_is_gdk = false;
            self.fg_is_win_x_host = false;
        }
        if !pref.per_app_mode {
            self.last_app_pid = 0;
            self.last_app_exe.clear();
            self.pending_per_app_save = false;
        }
        self.hotkey_tracker.reset();
        self.engine.reset();
    }

    #[inline]
    fn effective_vietnamese(&self) -> bool {
        self.pref.vietnamese && !self.win_x_menu_active
    }

    /// Updates the temporary Win+X menu override without mutating `pref.vietnamese`.
    /// Returns `true` if the effective E/V mode changed and the tray icon should refresh.
    fn set_win_x_menu_active(&mut self, active: bool) -> bool {
        if self.win_x_menu_active == active {
            return false;
        }
        let prev_effective = self.effective_vietnamese();
        self.win_x_menu_active = active;
        let new_effective = self.effective_vietnamese();
        self.engine.options.viet_mode = new_effective;
        self.engine.reset();
        if active {
            self.shift_tap_pending = false;
            self.ctrl_tap_pending = false;
            self.hotkey_tracker.reset();
        }
        prev_effective != new_effective
    }

    fn record_mode_for_target(
        &mut self,
        fg_app: Option<(u32, String)>,
        enabled: bool,
        use_last_app: bool,
    ) {
        if !self.pref.per_app_mode {
            return;
        }
        if let Some((pid, exe)) = fg_app {
            self.last_app_pid = pid;
            self.last_app_exe = exe.clone();
            self.pending_per_app_save = false;
            self.process_states.set_for_pid(pid, &exe, enabled);
        } else if use_last_app && self.last_app_pid != 0 {
            self.pending_per_app_save = false;
            self.process_states
                .set_for_pid(self.last_app_pid, &self.last_app_exe, enabled);
        } else if use_last_app {
            self.pending_per_app_save = true;
        }
    }

    /// Updates per-app mode state for a non-ignored foreground app window.
    /// Returns `true` if `vietnamese` mode changed and the tray icon should update silently.
    fn handle_per_app_focus(&mut self, pid: u32, exe: &str) -> bool {
        if !self.pref.per_app_mode {
            return false;
        }
        self.last_app_pid = pid;
        self.last_app_exe.clear();
        self.last_app_exe.push_str(exe);
        if self.pending_per_app_save {
            self.pending_per_app_save = false;
            let cur = self.pref.vietnamese;
            self.process_states.set_for_pid(pid, exe, cur);
            return false;
        }
        if let Some(target_mode) = self.process_states.get_for_pid(pid, exe) {
            if target_mode != self.pref.vietnamese {
                self.pref.vietnamese = target_mode;
                self.engine.options.viet_mode = self.effective_vietnamese();
                self.engine.reset();
                return true;
            }
        } else {
            let cur = self.pref.vietnamese;
            self.process_states.set_for_pid(pid, exe, cur);
        }
        false
    }
}

fn state_lock() -> &'static Mutex<HookState> {
    static STATE: OnceLock<Mutex<HookState>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(HookState::new()))
}

static HOOK_THREAD_ID: AtomicU32 = AtomicU32::new(0);
static HOOK_RUNNING: AtomicBool = AtomicBool::new(false);
static FOCUS_HOOK_ACTIVE: AtomicBool = AtomicBool::new(false);
static KBD_HOOK: AtomicUsize = AtomicUsize::new(0);
static MOUSE_HOOK: AtomicUsize = AtomicUsize::new(0);

pub fn init_engine(hwnd_main: HWND, pref: &UserPref) {
    let fg_app = if pref.per_app_mode {
        resolve_foreground_app()
    } else {
        None
    };
    let mut st = state_lock().lock().unwrap();
    st.hwnd_main = hwnd_main;
    st.apply_pref(pref);
    if let Some((pid, exe)) = fg_app {
        st.last_app_pid = pid;
        st.last_app_exe = exe;
    }
    let _ = st.engine.macros.load_from_file(&default_macro_path());
}

pub fn update_pref(pref: &UserPref) {
    let mut st = state_lock().lock().unwrap();
    st.apply_pref(pref);
}

pub fn reload_macros(path: &std::path::Path) {
    let mut st = state_lock().lock().unwrap();
    let _ = st.engine.macros.load_from_file(path);
}

pub fn reload_user_keymap(path: &std::path::Path) {
    let mut st = state_lock().lock().unwrap();
    if let Ok(entries) = load_keymap_file(path) {
        st.engine.set_user_keymap(&entries);
    }
}

pub fn toggle_vietnamese_mode() -> bool {
    let fg = unsafe { GetForegroundWindow() };
    let win_x_open = is_win_x_menu_open_now(fg);
    let per_app = state_lock().lock().unwrap().pref.per_app_mode;
    let fg_app = if per_app && !win_x_open {
        resolve_foreground_app()
    } else {
        None
    };
    let mut st = state_lock().lock().unwrap();
    st.set_win_x_menu_active(win_x_open);
    if win_x_open {
        return false;
    }
    let new_mode = !st.pref.vietnamese;
    st.pref.vietnamese = new_mode;
    st.engine.options.viet_mode = new_mode;
    st.engine.reset();
    st.record_mode_for_target(fg_app, new_mode, true);
    new_mode
}

pub fn is_vietnamese_mode() -> bool {
    state_lock().lock().unwrap().effective_vietnamese()
}

pub fn get_pref_snapshot() -> UserPref {
    state_lock().lock().unwrap().pref.clone()
}

pub fn start_hooks() -> JoinHandle<()> {
    HOOK_RUNNING.store(true, Ordering::SeqCst);
    std::thread::spawn(|| unsafe {
        HOOK_THREAD_ID.store(GetCurrentThreadId(), Ordering::SeqCst);
        let kbd = SetWindowsHookExA(WH_KEYBOARD_LL, Some(kbd_hook_proc), ptr::null_mut(), 0);
        let mouse = SetWindowsHookExA(WH_MOUSE_LL, Some(mouse_hook_proc), ptr::null_mut(), 0);
        let win_ev = SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_MENUPOPUPEND,
            ptr::null_mut(),
            Some(win_event_proc),
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        );
        let focus_ev = SetWinEventHook(
            EVENT_OBJECT_FOCUS,
            EVENT_OBJECT_FOCUS,
            ptr::null_mut(),
            Some(focus_event_proc),
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        );
        FOCUS_HOOK_ACTIVE.store(!focus_ev.is_null(), Ordering::Release);
        KBD_HOOK.store(kbd as usize, Ordering::Release);
        MOUSE_HOOK.store(mouse as usize, Ordering::Release);

        if kbd.is_null() {
            let vi = get_pref_snapshot().viet_gui;
            let (msg, cap) = if vi {
                ("Không thể thiết lập hook bàn phím", "Lỗi")
            } else {
                ("Failed to set up keyboard hook", "Error")
            };
            msg_box(ptr::null_mut(), msg, cap, MB_ICONERROR);
        } else if mouse.is_null() {
            let vi = get_pref_snapshot().viet_gui;
            let (msg, cap) = if vi {
                ("Không thể thiết lập hook chuột", "Lỗi")
            } else {
                ("Failed to set up mouse hook", "Error")
            };
            msg_box(ptr::null_mut(), msg, cap, MB_ICONERROR);
        } else {
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }

        if !kbd.is_null() {
            UnhookWindowsHookEx(kbd);
        }
        if !mouse.is_null() {
            UnhookWindowsHookEx(mouse);
        }
        if !win_ev.is_null() {
            UnhookWinEvent(win_ev);
        }
        if !focus_ev.is_null() {
            UnhookWinEvent(focus_ev);
        }
        FOCUS_HOOK_ACTIVE.store(false, Ordering::Release);
        KBD_HOOK.store(0, Ordering::Release);
        MOUSE_HOOK.store(0, Ordering::Release);
        let st = state_lock().lock().unwrap();
        let _ = st.process_states.save(&default_process_state_path());
        HOOK_RUNNING.store(false, Ordering::SeqCst);
    })
}

pub fn stop_hooks() {
    let tid = HOOK_THREAD_ID.load(Ordering::SeqCst);
    if tid != 0 && HOOK_RUNNING.load(Ordering::SeqCst) {
        unsafe {
            PostThreadMessageW(tid, WM_QUIT, 0, 0);
        }
    }
}

fn query_exe_basename_upper(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        let h = if h.is_null() {
            OpenProcess(PROCESS_QUERY_INFORMATION, 0, pid)
        } else {
            h
        };
        if h.is_null() {
            return None;
        }
        let mut buf = [0u8; 512];
        let mut sz = buf.len() as u32;
        let ok = QueryFullProcessImageNameA(h, 0, buf.as_mut_ptr(), &mut sz);
        CloseHandle(h);
        if ok == 0 || sz == 0 || (sz as usize) > buf.len() {
            return None;
        }
        let path = String::from_utf8_lossy(&buf[..sz as usize]);
        let base = path.rsplit('\\').next().unwrap_or(&path);
        Some(base.to_ascii_uppercase())
    }
}

fn is_autocomplete_quirk_exe(exe_upper: &str, quirk_processes: &[String]) -> bool {
    quirk_processes
        .iter()
        .any(|app| !app.is_empty() && exe_upper.eq_ignore_ascii_case(app.as_str()))
}

fn cache_pid_exe(st: &mut HookState, pid: u32, exe_upper: String) -> bool {
    let is_quirk = is_autocomplete_quirk_exe(&exe_upper, &st.pref.quirk_processes);
    if st.exe_cache.len() > 256 {
        st.exe_cache.clear();
    }
    st.exe_cache.insert(pid, (exe_upper, is_quirk));
    is_quirk
}

const WIN_X_TRAY_CLASSES: &[&[u8]] = &[b"Shell_TrayWnd", b"Shell_SecondaryTrayWnd"];

const IGNORED_PER_APP_CLASSES: &[&[u8]] = &[
    b"Shell_TrayWnd",
    b"Shell_SecondaryTrayWnd",
    b"NotifyIconOverflowWindow",
    b"TopLevelWindowForOverflowXamlIsland",
    b"LauncherTipWnd",
];

fn matching_tray_class(class_name: &[u8]) -> Option<&'static [u8]> {
    WIN_X_TRAY_CLASSES
        .iter()
        .copied()
        .find(|c| class_name.eq_ignore_ascii_case(c))
}

fn is_tray_class(class_name: &[u8]) -> bool {
    matching_tray_class(class_name).is_some()
}

fn is_win_x_host_class(class_name: &[u8], owner_or_parent_class: Option<&[u8]>) -> bool {
    if class_name.eq_ignore_ascii_case(b"LauncherTipWnd") || is_tray_class(class_name) {
        return true;
    }
    class_name.eq_ignore_ascii_case(b"Button") && owner_or_parent_class.is_some_and(is_tray_class)
}

fn is_win_x_menu_state(
    fg_class: &[u8],
    fg_owner_or_parent_class: Option<&[u8]>,
    in_menu_mode: bool,
    menu_owner_class: Option<&[u8]>,
    menu_owner_parent_class: Option<&[u8]>,
) -> bool {
    if fg_class.eq_ignore_ascii_case(b"LauncherTipWnd") {
        return true;
    }
    if !in_menu_mode {
        return false;
    }
    if let Some(mc) = menu_owner_class {
        if is_win_x_host_class(mc, menu_owner_parent_class) {
            return true;
        }
    }
    is_win_x_host_class(fg_class, fg_owner_or_parent_class)
}

fn class_name_bytes(hwnd: HWND, buf: &mut [u8; 64]) -> Option<&[u8]> {
    if hwnd.is_null() {
        return None;
    }
    let n = unsafe { GetClassNameA(hwnd, buf.as_mut_ptr(), (buf.len() - 1) as i32) };
    if n <= 0 {
        None
    } else {
        Some(&buf[..n as usize])
    }
}

fn window_owner_or_parent_tray_class(hwnd: HWND) -> Option<&'static [u8]> {
    if hwnd.is_null() {
        return None;
    }
    let mut buf = [0u8; 64];
    let owner = unsafe { GetWindow(hwnd, GW_OWNER) };
    if let Some(cls) = class_name_bytes(owner, &mut buf).and_then(matching_tray_class) {
        return Some(cls);
    }
    let parent = unsafe { GetParent(hwnd) };
    if parent != owner {
        if let Some(cls) = class_name_bytes(parent, &mut buf).and_then(matching_tray_class) {
            return Some(cls);
        }
    }
    None
}

fn is_win_x_host_window(hwnd: HWND) -> bool {
    if hwnd.is_null() {
        return false;
    }
    let mut pid = 0u32;
    if unsafe { GetWindowThreadProcessId(hwnd, &mut pid) } == 0
        || pid == 0
        || pid == std::process::id()
    {
        return false;
    }
    let mut cls_buf = [0u8; 64];
    let Some(cls) = class_name_bytes(hwnd, &mut cls_buf) else {
        return false;
    };
    let parent_cls = if cls.eq_ignore_ascii_case(b"Button") {
        window_owner_or_parent_tray_class(hwnd)
    } else {
        None
    };
    is_win_x_host_class(cls, parent_cls)
}

fn is_win_x_menu_open_now(fg: HWND) -> bool {
    if fg.is_null() {
        return false;
    }
    let mut pid = 0u32;
    let tid = unsafe { GetWindowThreadProcessId(fg, &mut pid) };
    if tid == 0 || pid == 0 || pid == std::process::id() {
        return false;
    }
    let mut fg_cls_buf = [0u8; 64];
    let Some(fg_cls) = class_name_bytes(fg, &mut fg_cls_buf) else {
        return false;
    };
    let fg_parent_cls = if fg_cls.eq_ignore_ascii_case(b"Button") {
        window_owner_or_parent_tray_class(fg)
    } else {
        None
    };
    let mut gui = GUITHREADINFO::default();
    gui.cbSize = std::mem::size_of::<GUITHREADINFO>() as u32;
    let in_menu_mode = unsafe { GetGUIThreadInfo(tid, &mut gui) } != 0
        && (gui.flags & (GUI_INMENUMODE | GUI_POPUPMENUMODE)) != 0;
    let mut menu_cls_buf = [0u8; 64];
    let (menu_owner_cls, menu_owner_parent_cls) = if in_menu_mode && !gui.hwndMenuOwner.is_null() {
        let mc = class_name_bytes(gui.hwndMenuOwner, &mut menu_cls_buf);
        let mp = if mc.is_some_and(|c| c.eq_ignore_ascii_case(b"Button")) {
            window_owner_or_parent_tray_class(gui.hwndMenuOwner)
        } else {
            None
        };
        (mc, mp)
    } else {
        (None, None)
    };
    is_win_x_menu_state(
        fg_cls,
        fg_parent_cls,
        in_menu_mode,
        menu_owner_cls,
        menu_owner_parent_cls,
    )
}

fn is_ignored_per_app_class(class_name: &[u8]) -> bool {
    IGNORED_PER_APP_CLASSES
        .iter()
        .any(|c| class_name.eq_ignore_ascii_case(c))
}

fn is_ignored_per_app_window(hwnd: HWND, pid: u32) -> bool {
    if hwnd.is_null() || pid == 0 {
        return true;
    }
    // Ignore NeoUnikey's own windows (hidden tray anchor for context menu, Config dialog, etc.).
    if pid == std::process::id() {
        return true;
    }
    let mut cls = [0u8; 64];
    let Some(class_name) = class_name_bytes(hwnd, &mut cls) else {
        return false;
    };
    if is_ignored_per_app_class(class_name) {
        return true;
    }
    class_name.eq_ignore_ascii_case(b"Button") && window_owner_or_parent_tray_class(hwnd).is_some()
}

fn resolve_exe_for_pid(pid: u32) -> String {
    let cached = state_lock()
        .lock()
        .unwrap()
        .exe_cache
        .get(&pid)
        .map(|(e, _)| e.clone());
    match cached {
        Some(e) => e,
        None => {
            let e = query_exe_basename_upper(pid).unwrap_or_default();
            let mut st = state_lock().lock().unwrap();
            cache_pid_exe(&mut st, pid, e.clone());
            e
        }
    }
}

fn resolve_foreground_app() -> Option<(u32, String)> {
    let fg = unsafe { GetForegroundWindow() };
    let mut pid = 0u32;
    if fg.is_null() || unsafe { GetWindowThreadProcessId(fg, &mut pid) } == 0 || pid == 0 {
        return None;
    }
    if is_ignored_per_app_window(fg, pid) {
        return None;
    }
    Some((pid, resolve_exe_for_pid(pid)))
}

fn refresh_foreground(st: &mut HookState) {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.is_null() {
            st.cached_fg = ptr::null_mut();
            st.cached_focus = ptr::null_mut();
            st.fg_is_autocomplete = false;
            st.fg_is_gdk = false;
            st.fg_is_win_x_host = false;
            st.fg_tid = 0;
            st.focus_dirty = false;
            st.cached_hkl_tid = 0;
            return;
        }
        let fg_changed = fg != st.cached_fg;
        if !fg_changed && !st.focus_dirty && FOCUS_HOOK_ACTIVE.load(Ordering::Acquire) {
            return;
        }
        if fg_changed {
            st.cached_hkl_tid = 0;
        }
        st.focus_dirty = false;
        let mut pid = 0u32;
        let tid = GetWindowThreadProcessId(fg, &mut pid);
        if tid == 0 {
            st.cached_fg = fg;
            st.cached_focus = ptr::null_mut();
            st.fg_tid = 0;
            st.cached_hkl_tid = 0;
            st.fg_is_autocomplete = false;
            st.fg_is_gdk = false;
            st.fg_is_win_x_host = false;
            return;
        }
        let mut gui = GUITHREADINFO::default();
        gui.cbSize = std::mem::size_of::<GUITHREADINFO>() as u32;
        let has_gui = GetGUIThreadInfo(tid, &mut gui) != 0;
        let focus = if has_gui { gui.hwndFocus } else { fg };
        if !fg_changed && focus == st.cached_focus && tid == st.fg_tid {
            return;
        }
        st.cached_fg = fg;
        st.cached_focus = focus;
        st.fg_tid = tid;
        st.cached_hkl_tid = 0;
        st.fg_is_autocomplete = false;
        st.fg_is_gdk = false;
        st.fg_is_win_x_host = is_win_x_host_window(fg);

        if has_gui {
            let mut fpid = 0u32;
            if !focus.is_null() && GetWindowThreadProcessId(focus, &mut fpid) != 0 && fpid != 0 {
                if let Some(&(_, cached_quirk)) = st.exe_cache.get(&fpid) {
                    st.fg_is_autocomplete = cached_quirk;
                } else {
                    let exe_upper = query_exe_basename_upper(fpid).unwrap_or_default();
                    st.fg_is_autocomplete = cache_pid_exe(st, fpid, exe_upper);
                }
            }
            if !focus.is_null() {
                let mut cls = [0u8; 128];
                let n = GetClassNameA(focus, cls.as_mut_ptr(), 127);
                if n >= 9 && cls[..9].eq_ignore_ascii_case(b"gdkWindow") {
                    st.fg_is_gdk = true;
                }
            }
        }
    }
}

#[derive(Clone, Copy)]
struct KeyModifiersSnapshot {
    shift: bool,
    ctrl: bool,
    alt: bool,
    lshift: bool,
    rshift: bool,
    lctrl: bool,
    rctrl: bool,
    lalt: bool,
    ralt: bool,
    win_down: bool,
    caps: bool,
    numlock: bool,
    ev_mods: Modifiers,
}

impl KeyModifiersSnapshot {
    fn build_ks_buffer(&self) -> [u8; 256] {
        let mut ks = [0u8; 256];
        if self.lshift {
            ks[VK_LSHIFT as usize] = 0x80;
        }
        if self.rshift {
            ks[VK_RSHIFT as usize] = 0x80;
        }
        if self.shift {
            ks[VK_SHIFT as usize] = 0x80;
        }
        if self.lctrl {
            ks[VK_LCONTROL as usize] = 0x80;
        }
        if self.rctrl {
            ks[VK_RCONTROL as usize] = 0x80;
        }
        if self.ctrl {
            ks[VK_CONTROL as usize] = 0x80;
        }
        if self.lalt {
            ks[VK_LMENU as usize] = 0x80;
        }
        if self.ralt {
            ks[VK_RMENU as usize] = 0x80;
        }
        if self.alt {
            ks[VK_MENU as usize] = 0x80;
        }
        if self.caps {
            ks[VK_CAPITAL as usize] = 0x01;
        }
        if self.numlock {
            ks[VK_NUMLOCK as usize] = 0x01;
        }
        ks
    }
}

enum SmallU16Buf {
    Inline { len: usize, buf: [u16; SMALL_U16_CAP] },
    Heap(Vec<u16>),
}

impl SmallU16Buf {
    #[inline]
    fn from_utf16le_bytes(bytes: &[u8]) -> Self {
        let count = bytes.len() / 2;
        if count <= SMALL_U16_CAP {
            let mut buf = [0u16; SMALL_U16_CAP];
            for (dst, chunk) in buf[..count].iter_mut().zip(bytes.chunks_exact(2)) {
                *dst = u16::from_le_bytes([chunk[0], chunk[1]]);
            }
            Self::Inline { len: count, buf }
        } else {
            Self::Heap(
                bytes
                    .chunks_exact(2)
                    .map(|c| u16::from_le_bytes([c[0], c[1]]))
                    .collect(),
            )
        }
    }

    #[inline]
    fn from_raw_bytes(bytes: &[u8]) -> Self {
        if bytes.len() <= SMALL_U16_CAP {
            let mut buf = [0u16; SMALL_U16_CAP];
            for (dst, &b) in buf[..bytes.len()].iter_mut().zip(bytes.iter()) {
                *dst = b as u16;
            }
            Self::Inline { len: bytes.len(), buf }
        } else {
            Self::Heap(bytes.iter().map(|&b| b as u16).collect())
        }
    }

    #[inline]
    fn from_single(w: u16) -> Self {
        let mut buf = [0u16; SMALL_U16_CAP];
        buf[0] = w;
        Self::Inline { len: 1, buf }
    }

    #[inline]
    fn as_slice(&self) -> &[u16] {
        match self {
            Self::Inline { len, buf } => &buf[..*len],
            Self::Heap(v) => v.as_slice(),
        }
    }
}

enum InjectAction {
    None,
    SendUnicode {
        backspaces: usize,
        scan_back: u16,
        autocomplete_quirk: bool,
        utf16: SmallU16Buf,
        use_clipboard: bool,
        hwnd_main: HWND,
    },
    SendRaw {
        backspaces: usize,
        scan_back: u16,
        autocomplete_quirk: bool,
        units: SmallU16Buf,
    },
}

fn build_inject_action(st: &HookState, out: &EngineOutBuf, extra_backspaces: usize) -> InjectAction {
    let backspaces = out.backspaces + extra_backspaces;
    if backspaces == 0 && out.bytes.is_empty() {
        return InjectAction::None;
    }
    let cs = st.engine.options.charset;
    let is_uni = cs == CharsetId::Unicode || cs == CharsetId::UnicodeComp;
    if out.raw_output || !is_uni {
        InjectAction::SendRaw {
            backspaces,
            scan_back: st.scan_back,
            autocomplete_quirk: st.fg_is_autocomplete,
            units: SmallU16Buf::from_raw_bytes(&out.bytes),
        }
    } else {
        InjectAction::SendUnicode {
            backspaces,
            scan_back: st.scan_back,
            autocomplete_quirk: st.fg_is_autocomplete,
            utf16: SmallU16Buf::from_utf16le_bytes(&out.bytes),
            use_clipboard: st.pref.use_unicode_clipboard || st.fg_is_gdk,
            hwnd_main: st.hwnd_main,
        }
    }
}

enum InputBuf {
    Inline { len: usize, buf: [INPUT; STACK_INPUT_CAP] },
    Heap(Vec<INPUT>),
}

impl InputBuf {
    #[inline]
    fn with_capacity(cap: usize) -> Self {
        if cap <= STACK_INPUT_CAP {
            Self::Inline {
                len: 0,
                buf: [INPUT::default(); STACK_INPUT_CAP],
            }
        } else {
            Self::Heap(Vec::with_capacity(cap))
        }
    }

    #[inline]
    fn push(&mut self, input: INPUT) {
        match self {
            Self::Inline { len, buf } => {
                if *len < STACK_INPUT_CAP {
                    buf[*len] = input;
                    *len += 1;
                } else {
                    let mut v = Vec::with_capacity(STACK_INPUT_CAP * 2);
                    v.extend_from_slice(&buf[..*len]);
                    v.push(input);
                    *self = Self::Heap(v);
                }
            }
            Self::Heap(v) => v.push(input),
        }
    }

    #[inline]
    fn as_slice(&self) -> &[INPUT] {
        match self {
            Self::Inline { len, buf } => &buf[..*len],
            Self::Heap(v) => v.as_slice(),
        }
    }
}

#[inline]
fn push_vk_input(
    inputs: &mut InputBuf,
    vk: VIRTUAL_KEY,
    scan: u16,
    flags: KEYBD_EVENT_FLAGS,
    extra: usize,
) {
    inputs.push(INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: extra,
            },
        },
    });
}

#[inline]
fn push_unicode_inputs(inputs: &mut InputBuf, chars: &[u16], extra: usize) {
    for &w in chars {
        push_vk_input(inputs, 0, w, KEYEVENTF_UNICODE, extra);
        push_vk_input(inputs, 0, w, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP, extra);
    }
}

#[inline]
fn push_backspace_inputs(inputs: &mut InputBuf, scan_back: u16, count: usize, extra: usize) {
    for _ in 0..count {
        push_vk_input(inputs, VK_BACK, scan_back, KEYEVENTF_SCANCODE, extra);
        push_vk_input(
            inputs,
            VK_BACK,
            scan_back,
            KEYEVENTF_SCANCODE | KEYEVENTF_KEYUP,
            extra,
        );
    }
}

fn flush_inputs(inputs: &[INPUT]) {
    if !inputs.is_empty() {
        unsafe {
            SendInput(
                inputs.len() as u32,
                inputs.as_ptr(),
                std::mem::size_of::<INPUT>() as i32,
            );
        }
    }
}

struct InjectGuard;

impl Drop for InjectGuard {
    fn drop(&mut self) {
        let mut st = state_lock().lock().unwrap();
        st.is_injecting = false;
    }
}

struct HooksPauseGuard;

impl Drop for HooksPauseGuard {
    fn drop(&mut self) {
        let mut st = state_lock().lock().unwrap();
        st.hooks_active = true;
        st.cached_hkl_tid = 0;
    }
}

fn send_batched_replace(
    backspaces: usize,
    scan_back: u16,
    autocomplete_quirk: bool,
    utf16: &[u16],
    release_lshift: bool,
    release_rshift: bool,
    scan_lshift: u16,
    scan_rshift: u16,
) {
    let extra = unsafe { GetMessageExtraInfo() as usize };
    let extra_bs = usize::from(backspaces > 0 && autocomplete_quirk);
    let shift_events = usize::from(release_lshift) * 2 + usize::from(release_rshift) * 2;
    let total = shift_events + extra_bs * 2 + (backspaces + extra_bs) * 2 + utf16.len() * 2;
    if total == 0 {
        return;
    }
    let mut inputs = InputBuf::with_capacity(total);
    if release_lshift {
        push_vk_input(&mut inputs, VK_LSHIFT, scan_lshift, KEYEVENTF_KEYUP, extra);
    }
    if release_rshift {
        push_vk_input(&mut inputs, VK_RSHIFT, scan_rshift, KEYEVENTF_KEYUP, extra);
    }
    if backspaces > 0 {
        if autocomplete_quirk {
            push_unicode_inputs(&mut inputs, &[0x00B7], extra);
        }
        push_backspace_inputs(&mut inputs, scan_back, backspaces + extra_bs, extra);
    }
    push_unicode_inputs(&mut inputs, utf16, extra);
    if release_lshift {
        push_vk_input(&mut inputs, VK_LSHIFT, scan_lshift, 0, extra);
    }
    if release_rshift {
        push_vk_input(&mut inputs, VK_RSHIFT, scan_rshift, 0, extra);
    }
    flush_inputs(inputs.as_slice());
}

fn execute_injection(action: InjectAction) {
    // Release held Shift keys temporarily (atomically inside SendInput) when injecting backspaces.
    let (lshift_down, rshift_down, scan_lshift, scan_rshift) = {
        let mut st = state_lock().lock().unwrap();
        st.is_injecting = true;
        (
            st.left_shift_was_down,
            st.right_shift_was_down,
            st.scan_lshift,
            st.scan_rshift,
        )
    };
    let _inject_guard = InjectGuard;

    match action {
        InjectAction::None => {}
        InjectAction::SendRaw {
            backspaces,
            scan_back,
            autocomplete_quirk,
            units,
        } => {
            let rel_l = backspaces > 0 && lshift_down;
            let rel_r = backspaces > 0 && rshift_down;
            send_batched_replace(
                backspaces,
                scan_back,
                autocomplete_quirk,
                units.as_slice(),
                rel_l,
                rel_r,
                scan_lshift,
                scan_rshift,
            );
        }
        InjectAction::SendUnicode {
            backspaces,
            scan_back,
            autocomplete_quirk,
            utf16,
            use_clipboard,
            hwnd_main,
        } => {
            let rel_l = backspaces > 0 && lshift_down;
            let rel_r = backspaces > 0 && rshift_down;
            if use_clipboard {
                let extra = unsafe { GetMessageExtraInfo() as usize };
                if backspaces > 0 || rel_l || rel_r {
                    let extra_bs = usize::from(backspaces > 0 && autocomplete_quirk);
                    let mut pre =
                        InputBuf::with_capacity(2 + extra_bs * 2 + (backspaces + extra_bs) * 2);
                    if rel_l {
                        push_vk_input(&mut pre, VK_LSHIFT, scan_lshift, KEYEVENTF_KEYUP, extra);
                    }
                    if rel_r {
                        push_vk_input(&mut pre, VK_RSHIFT, scan_rshift, KEYEVENTF_KEYUP, extra);
                    }
                    if backspaces > 0 {
                        if autocomplete_quirk {
                            push_unicode_inputs(&mut pre, &[0x00B7], extra);
                        }
                        push_backspace_inputs(&mut pre, scan_back, backspaces + extra_bs, extra);
                    }
                    flush_inputs(pre.as_slice());
                }
                {
                    let mut st = state_lock().lock().unwrap();
                    st.hooks_active = false;
                }
                let _pause_guard = HooksPauseGuard;
                set_clipboard_unicode(hwnd_main, utf16.as_slice());
                let mut inputs = InputBuf::with_capacity(6);
                push_vk_input(&mut inputs, VK_LCONTROL, 0, 0, extra);
                push_vk_input(&mut inputs, VK_V, 0, 0, extra);
                push_vk_input(&mut inputs, VK_V, 0, KEYEVENTF_KEYUP, extra);
                push_vk_input(&mut inputs, VK_LCONTROL, 0, KEYEVENTF_KEYUP, extra);
                if rel_l {
                    push_vk_input(&mut inputs, VK_LSHIFT, scan_lshift, 0, extra);
                }
                if rel_r {
                    push_vk_input(&mut inputs, VK_RSHIFT, scan_rshift, 0, extra);
                }
                flush_inputs(inputs.as_slice());
            } else {
                send_batched_replace(
                    backspaces,
                    scan_back,
                    autocomplete_quirk,
                    utf16.as_slice(),
                    rel_l,
                    rel_r,
                    scan_lshift,
                    scan_rshift,
                );
            }
        }
    }

    // Drain any real keystrokes queued while injection ran
    loop {
        let next = {
            let mut st = state_lock().lock().unwrap();
            let st = &mut *st;
            if let Some(qk) = st.key_queue.pop_front() {
                if (VK_NUMPAD0 as u32..=VK_NUMPAD9 as u32).contains(&qk.vk) {
                    let out = st.engine.process_raw_append(qk.ch as i32);
                    st.out_buf.modified = out.modified;
                    st.out_buf.backspaces = out.backspaces;
                    st.out_buf.bytes = out.bytes;
                    st.out_buf.raw_output = out.raw_output;
                } else if qk.vk == VK_BACK as u32 {
                    st.engine.process_backspace_into(&mut st.out_buf);
                } else {
                    st.engine.process_into(qk.ch as i32, &mut st.out_buf);
                }
                if st.out_buf.backspaces == 0 && st.out_buf.bytes.is_empty() {
                    let ch = qk.ch as u16;
                    if (0x20..=0x7E).contains(&ch) {
                        Some(InjectAction::SendRaw {
                            backspaces: 0,
                            scan_back: st.scan_back,
                            autocomplete_quirk: false,
                            units: SmallU16Buf::from_single(ch),
                        })
                    } else {
                        Some(InjectAction::None)
                    }
                } else {
                    Some(build_inject_action(st, &st.out_buf, usize::from(qk.dead_key)))
                }
            } else {
                None
            }
        };
        match next {
            None => break,
            Some(InjectAction::None) => continue,
            Some(act) => execute_injection_inner(act),
        }
    }
}

fn execute_injection_inner(action: InjectAction) {
    match action {
        InjectAction::None => {}
        InjectAction::SendRaw {
            backspaces,
            scan_back,
            autocomplete_quirk,
            units,
        } => {
            send_batched_replace(
                backspaces,
                scan_back,
                autocomplete_quirk,
                units.as_slice(),
                false,
                false,
                0,
                0,
            );
        }
        InjectAction::SendUnicode {
            backspaces,
            scan_back,
            autocomplete_quirk,
            utf16,
            ..
        } => {
            send_batched_replace(
                backspaces,
                scan_back,
                autocomplete_quirk,
                utf16.as_slice(),
                false,
                false,
                0,
                0,
            );
        }
    }
}

unsafe extern "system" fn kbd_hook_proc(n_code: i32, w_param: WPARAM, l_param: LPARAM) -> LRESULT {
    let kbd_hook = KBD_HOOK.load(Ordering::Acquire) as HHOOK;
    let kb_ptr = l_param as *const KBDLLHOOKSTRUCT;
    if n_code < 0 || kb_ptr.is_null() {
        return unsafe { CallNextHookEx(kbd_hook, n_code, w_param, l_param) };
    }
    let kb = unsafe { *kb_ptr };
    let vk = kb.vkCode as VIRTUAL_KEY;
    let is_up = (kb.flags & LLKHF_UP) != 0;
    let is_injected = (kb.flags & LLKHF_INJECTED) != 0;

    if vk == VK_PACKET || is_injected {
        return unsafe { CallNextHookEx(kbd_hook, n_code, w_param, l_param) };
    }

    let mut post_msg: Option<(HWND, u32, WPARAM)> = None;
    let mut inject = InjectAction::None;
    let mut swallow = false;
    let mut pending_per_app_toggle: Option<bool> = None;

    {
        let mut st_guard = state_lock().lock().unwrap();
        let st = &mut *st_guard;
        if !st.hooks_active {
            return unsafe { CallNextHookEx(kbd_hook, n_code, w_param, l_param) };
        }
        if !is_up
            && (st.pref.vietnamese
                || (st.pref.macro_enabled && st.pref.always_macro)
                || st.win_x_menu_active
                || st.fg_is_win_x_host)
        {
            refresh_foreground(st);
            if (st.win_x_menu_active || st.fg_is_win_x_host)
                && st.set_win_x_menu_active(is_win_x_menu_open_now(st.cached_fg))
            {
                post_msg = Some((st.hwnd_main, WM_APP_SWITCH_NOTIFY, SWITCH_NOTIFY_TRAY_ONLY));
            }
        }
        let mods = read_key_modifiers(vk, is_up);
        let (shift, ctrl, alt, lshift, rshift, win_down, caps, numlock) = (
            mods.shift,
            mods.ctrl,
            mods.alt,
            mods.lshift,
            mods.rshift,
            mods.win_down,
            mods.caps,
            mods.numlock,
        );
        if (alt && shift) || (ctrl && shift) || win_down {
            // Layout-switching hotkeys (Alt+Shift, Ctrl+Shift, Win+Space) can change HKL in-thread.
            st.cached_hkl_tid = 0;
        }
        st.engine.set_modifiers(shift, caps);
        st.left_shift_was_down = lshift;
        st.right_shift_was_down = rshift;

        // 1. Configurable E/V switch hotkey tracking (disabled while Win+X menu is open)
        let mut hk_trigger = false;
        if !st.win_x_menu_active {
            let hk = st.pref.switch_hotkey;
            let hk_act = st.hotkey_tracker.on_key(hk, i32::from(vk), is_up, mods.ev_mods);
            if hk_act.swallow {
                swallow = true;
            }
            hk_trigger = hk_act.trigger;
        }

        if !is_up {
            if !alt && (vk == VK_CONTROL || vk == VK_LCONTROL || vk == VK_RCONTROL) {
                st.ctrl_tap_pending = true;
            }
            if vk == VK_MENU || vk == VK_LMENU || vk == VK_RMENU {
                st.ctrl_tap_pending = false;
            } else if st.ctrl_tap_pending && vk != VK_CONTROL && vk != VK_LCONTROL && vk != VK_RCONTROL {
                st.ctrl_tap_pending = false;
                st.engine.reset();
            }

            if matches!(vk, VK_SHIFT | VK_LSHIFT | VK_RSHIFT) && !ctrl && !alt && !win_down {
                st.shift_tap_pending = true;
            } else {
                st.shift_tap_pending = false;
            }
        } else if st.ctrl_tap_pending && (vk == VK_CONTROL || vk == VK_LCONTROL || vk == VK_RCONTROL) {
            st.ctrl_tap_pending = false;
            st.engine.reset();
        }

        if hk_trigger {
            let new_mode = !st.pref.vietnamese;
            st.pref.vietnamese = new_mode;
            st.engine.options.viet_mode = new_mode;
            st.engine.reset();
            st.shift_tap_pending = false;
            if st.pref.per_app_mode {
                pending_per_app_toggle = Some(new_mode);
            }
            post_msg = Some((st.hwnd_main, WM_APP_SWITCH_NOTIFY, 0));
        }

        // 2. Global shortcuts (Ctrl+Shift+F1..F6 / F9)
        if !swallow {
            if is_up {
                if st.fn_swallow_up && ((VK_F1..=VK_F6).contains(&vk) || vk == VK_F9) {
                    st.fn_swallow_up = false;
                    swallow = true;
                }
            } else if ctrl && shift {
                let shortcut = match vk {
                    VK_F1 => Some((WM_APP_SET_CHARSET, CharsetId::Unicode as WPARAM)),
                    VK_F2 => Some((WM_APP_SET_CHARSET, CharsetId::Tcvn3 as WPARAM)),
                    VK_F3 => Some((WM_APP_SET_CHARSET, CharsetId::VniWin as WPARAM)),
                    VK_F4 => Some((WM_APP_SET_CHARSET, CharsetId::Viqr as WPARAM)),
                    VK_F5 => Some((WM_APP_SHOW_CONFIG, 0)),
                    VK_F6 => Some((WM_APP_SHOW_TOOLKIT, 0)),
                    VK_F9 => Some((WM_APP_CONVERT_CLIPBOARD, 0)),
                    _ => None,
                };
                if let Some((msg, wp)) = shortcut {
                    post_msg = Some((st.hwnd_main, msg, wp));
                    st.fn_swallow_up = true;
                    swallow = true;
                }
            }
        }

        // 3. Shift-release manual non-VN restore (clean standalone Shift tap)
        if !swallow
            && !hk_trigger
            && !st.win_x_menu_active
            && is_up
            && (vk == VK_SHIFT || vk == VK_LSHIFT || vk == VK_RSHIFT)
        {
            let tapped = st.shift_tap_pending;
            st.shift_tap_pending = false;
            if tapped
                && st.pref.vietnamese
                && st.pref.auto_non_vn_restore
                && !st.engine.at_word_break()
                && !st.is_injecting
            {
                st.engine.restore_key_strokes_into(&mut st.out_buf);
                if st.out_buf.modified {
                    inject = build_inject_action(st, &st.out_buf, 0);
                }
            }
        }

        // 4. Main key processing
        if !swallow
            && !is_up
            && !st.win_x_menu_active
            && (st.pref.vietnamese || (st.pref.macro_enabled && st.pref.always_macro))
        {
            if ctrl || alt || win_down {
                if !matches!(vk, VK_CONTROL | VK_LCONTROL | VK_RCONTROL | VK_MENU | VK_LMENU | VK_RMENU) {
                    st.engine.reset();
                }
            } else {
                let tid = st.fg_tid;
                if st.cached_hkl_tid != tid || tid == 0 {
                    let hkl = unsafe { GetKeyboardLayout(tid) };
                    st.cached_hkl = hkl as isize;
                    st.cached_hkl_tid = tid;
                    st.hkl_is_us_qwerty = (hkl as usize) == HKL_US_QWERTY;
                }
                let (res, ch_byte) = if st.hkl_is_us_qwerty {
                    match vk_to_us_ascii(vk, shift, caps, numlock) {
                        TranslateResult::Char(b) => (1, b),
                        TranslateResult::None => (0, 0),
                        TranslateResult::Fallback => {
                            let ks = mods.build_ks_buffer();
                            let mut ch_word = 0u16;
                            let r = unsafe {
                                ToAsciiEx(
                                    u32::from(vk),
                                    kb.scanCode,
                                    ks.as_ptr(),
                                    &mut ch_word,
                                    0,
                                    st.cached_hkl as *mut _,
                                )
                            };
                            (r, (ch_word & 0xFF) as u8)
                        }
                    }
                } else {
                    let ks = mods.build_ks_buffer();
                    let mut ch_word = 0u16;
                    let r = unsafe {
                        ToAsciiEx(
                            u32::from(vk),
                            kb.scanCode,
                            ks.as_ptr(),
                            &mut ch_word,
                            0,
                            st.cached_hkl as *mut _,
                        )
                    };
                    (r, (ch_word & 0xFF) as u8)
                };

                if st.is_injecting {
                    if vk != VK_BACK && st.key_queue.len() < MAX_QUEUED_KEYS {
                        st.key_queue.push_back(QueuedKey {
                            ch: ch_byte,
                            vk: kb.vkCode,
                            dead_key: res < 0,
                        });
                        swallow = true;
                    }
                } else if res < 0 || res == 1 {
                    if (VK_NUMPAD0..=VK_NUMPAD9).contains(&vk) {
                        st.engine.process_raw_append(ch_byte as i32);
                    } else if vk == VK_BACK {
                        st.engine.process_backspace_into(&mut st.out_buf);
                        if st.out_buf.modified {
                            inject = build_inject_action(st, &st.out_buf, 0);
                            swallow = true;
                        }
                    } else {
                        st.engine.process_into(ch_byte as i32, &mut st.out_buf);
                        if st.out_buf.modified {
                            inject = build_inject_action(st, &st.out_buf, 0);
                            swallow = true;
                        }
                    }
                } else if !matches!(
                    vk,
                    VK_SHIFT | VK_LSHIFT | VK_RSHIFT | VK_CONTROL | VK_LCONTROL | VK_RCONTROL | VK_MENU | VK_LMENU | VK_RMENU | VK_INSERT
                ) {
                    st.engine.reset();
                }
            }
        }
    }

    if let Some(new_mode) = pending_per_app_toggle {
        if let Some(fg_app) = resolve_foreground_app() {
            let mut st = state_lock().lock().unwrap();
            st.record_mode_for_target(Some(fg_app), new_mode, false);
        }
    }
    if let Some((hwnd, msg, wp)) = post_msg {
        if !hwnd.is_null() {
            unsafe {
                PostMessageW(hwnd, msg, wp, 0);
            }
        }
    }
    if !matches!(inject, InjectAction::None) {
        execute_injection(inject);
    }
    if swallow {
        1
    } else {
        unsafe { CallNextHookEx(kbd_hook, n_code, w_param, l_param) }
    }
}

unsafe extern "system" fn mouse_hook_proc(n_code: i32, w_param: WPARAM, l_param: LPARAM) -> LRESULT {
    if n_code == 0 && w_param == WM_LBUTTONDOWN as WPARAM {
        if let Ok(mut st) = state_lock().lock() {
            st.engine.reset();
        }
    }
    let mouse_hook = MOUSE_HOOK.load(Ordering::Acquire) as HHOOK;
    unsafe { CallNextHookEx(mouse_hook, n_code, w_param, l_param) }
}

unsafe extern "system" fn win_event_proc(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    _id_obj: i32,
    _id_child: i32,
    _thread: u32,
    _time: u32,
) {
    let fg = unsafe { GetForegroundWindow() };
    let fg_is_win_x_host = is_win_x_host_window(fg);
    let win_x_open = match event {
        EVENT_SYSTEM_MENUSTART => is_win_x_menu_open_now(fg) || is_win_x_host_window(hwnd),
        EVENT_SYSTEM_MENUEND => {
            if is_win_x_host_window(hwnd) {
                false
            } else {
                is_win_x_menu_open_now(fg)
            }
        }
        EVENT_SYSTEM_MENUPOPUPSTART | EVENT_SYSTEM_MENUPOPUPEND | EVENT_SYSTEM_FOREGROUND => {
            is_win_x_menu_open_now(fg)
        }
        _ => return,
    };

    if event != EVENT_SYSTEM_FOREGROUND {
        let notify = {
            let Ok(mut st) = state_lock().lock() else {
                return;
            };
            st.fg_is_win_x_host = fg_is_win_x_host;
            if st.set_win_x_menu_active(win_x_open) {
                Some(st.hwnd_main)
            } else {
                None
            }
        };
        if let Some(hwnd_main) = notify {
            if !hwnd_main.is_null() {
                unsafe { PostMessageW(hwnd_main, WM_APP_SWITCH_NOTIFY, SWITCH_NOTIFY_TRAY_ONLY, 0) };
            }
        }
        return;
    }

    let mut pid = 0u32;
    if !fg.is_null() {
        unsafe { GetWindowThreadProcessId(fg, &mut pid) };
    }
    let ignored = fg.is_null() || pid == 0 || is_ignored_per_app_window(fg, pid);
    let (per_app, notify_early) = {
        let Ok(mut st) = state_lock().lock() else {
            return;
        };
        st.cached_fg = ptr::null_mut();
        st.cached_focus = ptr::null_mut();
        st.focus_dirty = true;
        st.cached_hkl_tid = 0;
        st.fg_is_win_x_host = fg_is_win_x_host;
        if !st.pref.per_app_mode || ignored {
            let notify = if st.set_win_x_menu_active(win_x_open) {
                Some((st.hwnd_main, SWITCH_NOTIFY_TRAY_ONLY))
            } else {
                None
            };
            (false, notify)
        } else {
            (true, None)
        }
    };
    if !per_app {
        if let Some((hwnd_main, wp)) = notify_early {
            if !hwnd_main.is_null() {
                unsafe { PostMessageW(hwnd_main, WM_APP_SWITCH_NOTIFY, wp, 0) };
            }
        }
        return;
    }
    let exe = resolve_exe_for_pid(pid);
    let notify = {
        let Ok(mut st) = state_lock().lock() else {
            return;
        };
        let prev_eff = st.effective_vietnamese();
        let win_x_changed = st.set_win_x_menu_active(win_x_open);
        let per_app_changed = st.handle_per_app_focus(pid, &exe);
        let new_eff = st.effective_vietnamese();
        if per_app_changed && !st.win_x_menu_active && !win_x_changed {
            // wParam = 1 suppresses switch sound for automatic per-app window switches.
            Some((st.hwnd_main, SWITCH_NOTIFY_SILENT))
        } else if prev_eff != new_eff {
            Some((st.hwnd_main, SWITCH_NOTIFY_TRAY_ONLY))
        } else {
            None
        }
    };
    if let Some((hwnd_main, wp)) = notify {
        if !hwnd_main.is_null() {
            unsafe { PostMessageW(hwnd_main, WM_APP_SWITCH_NOTIFY, wp, 0) };
        }
    }
}

unsafe extern "system" fn focus_event_proc(
    _hook: HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    id_obj: i32,
    id_child: i32,
    _thread: u32,
    _time: u32,
) {
    if hwnd.is_null() || id_child != 0 || (id_obj != OBJID_WINDOW && id_obj != OBJID_CLIENT) {
        return;
    }
    if let Ok(mut st) = state_lock().lock() {
        if hwnd != st.cached_focus {
            st.focus_dirty = true;
            st.cached_hkl_tid = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn new_per_app_state() -> HookState {
        let mut st = HookState::new();
        st.process_states = ProcessStateStore::new();
        st.pref.per_app_mode = true;
        st.pref.vietnamese = true;
        st.engine.options.viet_mode = true;
        st
    }

    #[test]
    fn ignores_taskbar_and_tray_overflow_classes_only() {
        for cls in [
            b"Shell_TrayWnd".as_slice(),
            b"Shell_SecondaryTrayWnd",
            b"NotifyIconOverflowWindow",
            b"TopLevelWindowForOverflowXamlIsland",
            b"LauncherTipWnd",
            b"shell_traywnd",
        ] {
            assert!(is_ignored_per_app_class(cls), "expected ignored: {:?}", std::str::from_utf8(cls));
        }
        for cls in [
            b"CabinetWClass".as_slice(),
            b"Progman",
            b"WorkerW",
            b"Notepad",
            b"Chrome_WidgetWin_1",
            b"Windows.UI.Core.CoreWindow",
        ] {
            assert!(!is_ignored_per_app_class(cls), "expected tracked: {:?}", std::str::from_utf8(cls));
        }
    }

    #[test]
    fn win_x_host_and_menu_state_match_shell_hosts_only() {
        assert!(is_win_x_host_class(b"LauncherTipWnd", None));
        assert!(is_win_x_host_class(b"launchertipwnd", None));
        assert!(is_win_x_host_class(b"Shell_TrayWnd", None));
        assert!(is_win_x_host_class(b"Shell_SecondaryTrayWnd", None));
        assert!(is_win_x_host_class(b"Button", Some(b"Shell_TrayWnd")));
        assert!(is_win_x_host_class(b"button", Some(b"shell_secondarytraywnd")));
        assert!(!is_win_x_host_class(b"Button", None));
        assert!(!is_win_x_host_class(b"Button", Some(b"CabinetWClass")));
        assert!(!is_win_x_host_class(b"CabinetWClass", None));
        assert!(!is_win_x_host_class(b"Chrome_WidgetWin_1", None));

        // Windows 10/older Win+X host matches even without GUI menu flag.
        assert!(is_win_x_menu_state(b"LauncherTipWnd", None, false, None, None));
        // Windows 11 Start button (owned by Shell_TrayWnd) matches only while in menu mode.
        assert!(!is_win_x_menu_state(b"Button", Some(b"Shell_TrayWnd"), false, None, None));
        assert!(is_win_x_menu_state(
            b"Button",
            Some(b"Shell_TrayWnd"),
            true,
            Some(b"Button"),
            Some(b"Shell_TrayWnd"),
        ));
        // Popup menu (#32768) owned by Start button or taskbar matches.
        assert!(is_win_x_menu_state(
            b"#32768",
            None,
            true,
            Some(b"Button"),
            Some(b"Shell_TrayWnd"),
        ));
        assert!(is_win_x_menu_state(
            b"#32768",
            None,
            true,
            Some(b"Shell_TrayWnd"),
            None,
        ));
        // Context menus in File Explorer / normal apps do not match.
        assert!(!is_win_x_menu_state(
            b"CabinetWClass",
            None,
            true,
            Some(b"CabinetWClass"),
            None,
        ));
        assert!(!is_win_x_menu_state(
            b"#32768",
            None,
            true,
            Some(b"Notepad"),
            None,
        ));
    }

    #[test]
    fn win_x_menu_forces_english_without_mutating_pref_or_per_app_state() {
        let mut st = new_per_app_state();
        st.process_states.set_for_pid(20, "CODE.EXE", true);
        st.process_states.set_for_pid(10, "EXPLORER.EXE", true);
        assert!(!st.handle_per_app_focus(20, "CODE.EXE"));
        assert!(st.effective_vietnamese());
        assert!(st.engine.options.viet_mode);

        // Opening Win+X forces E and clears pending tap/hotkey state while keeping pref V.
        st.shift_tap_pending = true;
        st.ctrl_tap_pending = true;
        assert!(st.set_win_x_menu_active(true));
        assert!(st.pref.vietnamese);
        assert!(!st.effective_vietnamese());
        assert!(!st.engine.options.viet_mode);
        assert!(!st.shift_tap_pending);
        assert!(!st.ctrl_tap_pending);
        // Repeated active=true is a no-op.
        assert!(!st.set_win_x_menu_active(true));

        // Applying pref while Win+X is open keeps engine forced to E.
        let mut updated = st.pref.clone();
        updated.vietnamese = true;
        st.apply_pref(&updated);
        assert!(st.pref.vietnamese);
        assert!(!st.effective_vietnamese());
        assert!(!st.engine.options.viet_mode);

        // Closing Win+X restores V without touching saved per-app states.
        assert!(st.set_win_x_menu_active(false));
        assert!(st.effective_vietnamese());
        assert!(st.engine.options.viet_mode);
        assert_eq!(st.process_states.get_for_pid(20, "CODE.EXE"), Some(true));
        assert_eq!(st.process_states.get_for_pid(10, "EXPLORER.EXE"), Some(true));

        // When already in E mode, entering/leaving Win+X reports no tray change.
        st.pref.vietnamese = false;
        st.engine.options.viet_mode = false;
        assert!(!st.set_win_x_menu_active(true));
        assert!(!st.effective_vietnamese());
        assert!(!st.set_win_x_menu_active(false));
        assert!(!st.effective_vietnamese());

        // Closing Win+X directly into an app saved as E leaves engine in E.
        st.pref.vietnamese = true;
        st.engine.options.viet_mode = true;
        st.process_states.set_for_pid(30, "WINDOWSTERMINAL.EXE", false);
        assert!(st.set_win_x_menu_active(true));
        let prev_eff = st.effective_vietnamese();
        st.set_win_x_menu_active(false);
        assert!(st.handle_per_app_focus(30, "WINDOWSTERMINAL.EXE"));
        assert_eq!(prev_eff, st.effective_vietnamese());
        assert!(!st.engine.options.viet_mode);
    }

    #[test]
    fn tray_click_toggles_last_app_without_touching_explorer() {
        let mut st = new_per_app_state();
        st.process_states.set_for_pid(10, "EXPLORER.EXE", false);
        st.process_states.set_for_pid(20, "T3 CODE (BETA).EXE", true);

        // User focuses T3 Code, then opens tray overflow / clicks tray (fg_app = None).
        assert!(!st.handle_per_app_focus(20, "T3 CODE (BETA).EXE"));
        assert!(st.pref.vietnamese);

        // Single tray click toggles V -> E and records E on T3 Code, not Explorer.
        st.pref.vietnamese = false;
        st.engine.options.viet_mode = false;
        st.record_mode_for_target(None, false, true);
        assert!(!st.pending_per_app_save);
        assert_eq!(st.process_states.get_for_pid(20, "T3 CODE (BETA).EXE"), Some(false));
        assert_eq!(st.process_states.get_for_pid(10, "EXPLORER.EXE"), Some(false));

        // Returning to T3 Code keeps E (does not snap back to V).
        assert!(!st.handle_per_app_focus(20, "T3 CODE (BETA).EXE"));
        assert!(!st.pref.vietnamese);

        // Same when Explorer happens to be V: tray click still targets T3 Code only.
        st.process_states.set_for_pid(10, "EXPLORER.EXE", true);
        st.pref.vietnamese = true;
        st.record_mode_for_target(None, true, true);
        assert_eq!(st.process_states.get_for_pid(20, "T3 CODE (BETA).EXE"), Some(true));
        assert_eq!(st.process_states.get_for_pid(10, "EXPLORER.EXE"), Some(true));

        // Double-click (two toggles while fg_app = None) leaves T3 Code unchanged.
        st.pref.vietnamese = false;
        st.record_mode_for_target(None, false, true);
        st.pref.vietnamese = true;
        st.record_mode_for_target(None, true, true);
        assert_eq!(st.process_states.get_for_pid(20, "T3 CODE (BETA).EXE"), Some(true));
        assert!(!st.pending_per_app_save);
    }

    #[test]
    fn tray_click_before_any_app_focus_defers_to_next_real_app() {
        let mut st = new_per_app_state();
        st.pref.vietnamese = false;
        st.record_mode_for_target(None, false, true);
        assert!(st.pending_per_app_save);

        assert!(!st.handle_per_app_focus(42, "NOTEPAD.EXE"));
        assert!(!st.pending_per_app_save);
        assert_eq!(st.process_states.get_for_pid(42, "NOTEPAD.EXE"), Some(false));
    }

    #[test]
    fn hotkey_on_ignored_window_and_disabling_per_app_mode_do_not_corrupt_state() {
        let mut st = new_per_app_state();
        st.handle_per_app_focus(20, "CODE.EXE");
        st.record_mode_for_target(None, false, false);
        assert_eq!(st.process_states.get_for_pid(20, "CODE.EXE"), Some(true));
        assert!(!st.pending_per_app_save);

        let mut st2 = new_per_app_state();
        st2.record_mode_for_target(None, false, true);
        assert!(st2.pending_per_app_save);
        let mut off_pref = st2.pref.clone();
        off_pref.per_app_mode = false;
        st2.apply_pref(&off_pref);
        assert!(!st2.pending_per_app_save);
        assert_eq!(st2.last_app_pid, 0);
        assert!(st2.last_app_exe.is_empty());
    }

    #[test]
    fn updating_quirk_processes_refreshes_exe_cache_and_matching() {
        let mut st = HookState::new();
        assert!(cache_pid_exe(&mut st, 1, "CHROME.EXE".into()));
        assert!(!cache_pid_exe(&mut st, 2, "MYAPP.EXE".into()));
        st.cached_fg = 1 as HWND;
        st.cached_focus = 2 as HWND;
        st.fg_tid = 99;
        st.fg_is_autocomplete = true;

        let mut pref = st.pref.clone();
        pref.quirk_processes = vec![" C:\\Tools\\myapp.exe ".into(), "MYAPP.EXE".into()];
        st.apply_pref(&pref);

        assert_eq!(st.pref.quirk_processes, vec!["MYAPP.EXE".to_string()]);
        assert_eq!(st.exe_cache.get(&1).map(|&(_, q)| q), Some(false));
        assert_eq!(st.exe_cache.get(&2).map(|&(_, q)| q), Some(true));
        assert!(st.cached_fg.is_null());
        assert!(st.cached_focus.is_null());
        assert_eq!(st.fg_tid, 0);
        assert!(!st.fg_is_autocomplete);

        pref.quirk_processes.clear();
        st.apply_pref(&pref);
        assert_eq!(st.exe_cache.get(&1).map(|&(_, q)| q), Some(false));
        assert_eq!(st.exe_cache.get(&2).map(|&(_, q)| q), Some(false));
    }

    #[test]
    fn quirk_process_matching_requires_exact_case_insensitive_name() {
        let code_list = vec!["CODE.EXE".to_string()];
        assert!(is_autocomplete_quirk_exe("CODE.EXE", &code_list));
        assert!(is_autocomplete_quirk_exe("code.exe", &code_list));
        assert!(!is_autocomplete_quirk_exe("VSCODE.EXE", &code_list));
        assert!(!is_autocomplete_quirk_exe("CODE.EXE.BAK", &code_list));

        let single_letter = vec!["E".to_string()];
        assert!(is_autocomplete_quirk_exe("E", &single_letter));
        assert!(!is_autocomplete_quirk_exe("NOTEPAD.EXE", &single_letter));
        assert!(!is_autocomplete_quirk_exe("CHROME.EXE", &[String::new()]));
    }

    #[test]
    fn key_modifiers_snapshot_preserves_raw_os_state_and_applies_event_to_ev_mods() {
        // Simulates an injected Ctrl (e.g. AutoHotkey/PowerToys CapsLock->Ctrl) on a plain 'S' press.
        let s = build_key_modifiers_snapshot(
            b'S' as u16, false, true, false, false, false, false, false, false, false, false, true,
        );
        assert!(s.ctrl && s.lctrl && !s.rctrl && s.ev_mods.ctrl && !s.shift && s.numlock);
        let ks = s.build_ks_buffer();
        assert_eq!(ks[VK_LCONTROL as usize], 0x80);
        assert_eq!(ks[VK_CONTROL as usize], 0x80);
        assert_eq!(ks[VK_NUMLOCK as usize], 0x01);

        // On VK_LSHIFT release, raw lshift remains as OS reported (for Shift-tap restore lifting),
        // while ev_mods reflects the post-release state for hotkey tracking.
        let rel = build_key_modifiers_snapshot(
            VK_LSHIFT, true, false, false, true, false, false, false, false, false, true, false,
        );
        assert!(rel.shift && rel.lshift && !rel.rshift && rel.caps);
        assert!(!rel.ev_mods.shift);

        // Generic VK_CONTROL press updates ev_mods without mutating raw fields.
        let down = build_key_modifiers_snapshot(
            VK_CONTROL, false, false, false, false, false, false, false, false, false, false, false,
        );
        assert!(!down.ctrl && down.ev_mods.ctrl);
    }

    #[test]
    fn vk_to_us_ascii_covers_letters_digits_oem_and_specials() {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_NUMPAD5;
        assert_eq!(vk_to_us_ascii(b'A' as u16, false, false, true), TranslateResult::Char(b'a'));
        assert_eq!(vk_to_us_ascii(b'A' as u16, true, false, true), TranslateResult::Char(b'A'));
        assert_eq!(vk_to_us_ascii(b'A' as u16, false, true, true), TranslateResult::Char(b'A'));
        assert_eq!(vk_to_us_ascii(b'A' as u16, true, true, true), TranslateResult::Char(b'a'));
        assert_eq!(vk_to_us_ascii(b'1' as u16, false, true, true), TranslateResult::Char(b'1'));
        assert_eq!(vk_to_us_ascii(b'1' as u16, true, false, true), TranslateResult::Char(b'!'));
        assert_eq!(vk_to_us_ascii(b'0' as u16, true, false, true), TranslateResult::Char(b')'));
        assert_eq!(vk_to_us_ascii(VK_OEM_4, false, false, true), TranslateResult::Char(b'['));
        assert_eq!(vk_to_us_ascii(VK_OEM_4, true, false, true), TranslateResult::Char(b'{'));
        assert_eq!(vk_to_us_ascii(VK_OEM_6, false, false, true), TranslateResult::Char(b']'));
        assert_eq!(vk_to_us_ascii(VK_OEM_7, true, false, true), TranslateResult::Char(b'"'));
        assert_eq!(vk_to_us_ascii(VK_NUMPAD5, false, false, true), TranslateResult::Char(b'5'));
        assert_eq!(vk_to_us_ascii(VK_NUMPAD5, false, false, false), TranslateResult::Fallback);
        assert_eq!(vk_to_us_ascii(VK_NUMPAD5, true, false, true), TranslateResult::Fallback);
        assert_eq!(vk_to_us_ascii(VK_BACK, false, false, true), TranslateResult::Char(0x08));
        assert_eq!(vk_to_us_ascii(VK_SPACE, false, false, true), TranslateResult::Char(b' '));
        assert_eq!(vk_to_us_ascii(VK_ESCAPE, false, false, true), TranslateResult::Char(0x1B));
        assert_eq!(vk_to_us_ascii(VK_LEFT, false, false, true), TranslateResult::None);
        assert_eq!(vk_to_us_ascii(VK_SHIFT, false, false, true), TranslateResult::None);
    }

    #[test]
    fn small_u16_buf_and_input_buf_inline_and_heap_spill() {
        let short_le: Vec<u8> = "tiếng".encode_utf16().flat_map(|w| w.to_le_bytes()).collect();
        let s = SmallU16Buf::from_utf16le_bytes(&short_le);
        assert!(matches!(s, SmallU16Buf::Inline { .. }));
        assert_eq!(String::from_utf16_lossy(s.as_slice()), "tiếng");

        let long_str = "a".repeat(40);
        let long_le: Vec<u8> = long_str.encode_utf16().flat_map(|w| w.to_le_bytes()).collect();
        let l = SmallU16Buf::from_utf16le_bytes(&long_le);
        assert!(matches!(l, SmallU16Buf::Heap(_)));
        assert_eq!(String::from_utf16_lossy(l.as_slice()), long_str);

        let r_short = SmallU16Buf::from_raw_bytes(b"hello");
        assert!(matches!(r_short, SmallU16Buf::Inline { .. }));
        assert_eq!(r_short.as_slice(), &[b'h' as u16, b'e' as u16, b'l' as u16, b'l' as u16, b'o' as u16]);

        let mut ib = InputBuf::with_capacity(4);
        for i in 0..70u16 {
            push_vk_input(&mut ib, i, 0, 0, 0);
        }
        assert!(matches!(ib, InputBuf::Heap(_)));
        assert_eq!(ib.as_slice().len(), 70);
    }
}
