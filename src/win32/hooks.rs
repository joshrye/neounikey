//! Low-level keyboard, mouse, and foreground-window hooks.
//!
//! Mirrors UniKeyNT's hook engine (`0x14001E080..0x1400209C0`, `0x140024960`).

use std::collections::{HashMap, VecDeque};
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};
use std::thread::JoinHandle;

use crate::charsets::CharsetId;
use crate::config::{
    HotkeyTracker, Modifiers, UserPref, default_keymap_path, default_process_state_path,
};
use crate::engine::{EngineOutput, UkEngine};
use crate::input_method::{InputMethodId, load_keymap_file};
use crate::process_state::ProcessStateStore;
use crate::tables::AUTOCOMPLETE_QUIRK_APPS;
use crate::win32::clipboard::set_clipboard_unicode;
use crate::win32::*;

const MAX_QUEUED_KEYS: usize = 128;

#[derive(Clone, Copy)]
struct QueuedKey {
    ch: u8,
    vk: u32,
    dead_key: bool,
}

struct HookState {
    hwnd_main: HWND,
    engine: UkEngine,
    pref: UserPref,
    process_states: ProcessStateStore,
    exe_cache: HashMap<u32, bool>,

    hooks_active: bool,
    is_injecting: bool,
    shift_released_extern: bool,
    left_shift_was_down: bool,
    right_shift_was_down: bool,

    // Switch hotkey tracking
    hotkey_tracker: HotkeyTracker,
    ctrl_tap_pending: bool,
    shift_tap_pending: bool,
    fn_swallow_up: bool,

    // Shift+F1..F4/F5/F6/F9 guard
    ctrl_was_pressed: bool,
    shift_was_pressed: bool,

    // Active foreground window context
    fg_pid: u32,
    fg_tid: u32,
    fg_focus: HWND,
    fg_active: HWND,
    fg_is_autocomplete: bool,
    fg_is_gdk: bool,

    // Pending mode change flag for PerAppMode
    pending_per_app_save: bool,

    // Queued keystrokes typed during injection
    key_queue: VecDeque<QueuedKey>,

    // Cached scan codes
    scan_back: WORD,
    scan_lshift: WORD,
    scan_rshift: WORD,
    scan_ctrl: WORD,
    scan_shift: WORD,
}

// HWND is only accessed through Win32 APIs and guarded by Mutex.
unsafe impl Send for HookState {}

impl HookState {
    fn new() -> Self {
        let engine = UkEngine::new();
        let mut process_states = ProcessStateStore::new();
        process_states.load(&default_process_state_path());

        let mut st = Self {
            hwnd_main: ptr::null_mut(),
            engine,
            pref: UserPref::default(),
            process_states,
            exe_cache: HashMap::new(),
            hooks_active: true,
            is_injecting: false,
            shift_released_extern: false,
            left_shift_was_down: false,
            right_shift_was_down: false,
            hotkey_tracker: HotkeyTracker::new(),
            ctrl_tap_pending: false,
            shift_tap_pending: false,
            fn_swallow_up: false,
            ctrl_was_pressed: false,
            shift_was_pressed: false,
            fg_pid: 0,
            fg_tid: 0,
            fg_focus: ptr::null_mut(),
            fg_active: ptr::null_mut(),
            fg_is_autocomplete: false,
            fg_is_gdk: false,
            pending_per_app_save: false,
            key_queue: VecDeque::new(),
            scan_back: 0,
            scan_lshift: 0,
            scan_rshift: 0,
            scan_ctrl: 0,
            scan_shift: 0,
        };
        unsafe {
            st.scan_back = MapVirtualKeyA(VK_BACK as UINT, 0) as WORD;
            st.scan_lshift = MapVirtualKeyA(VK_LSHIFT as UINT, 0) as WORD;
            st.scan_rshift = MapVirtualKeyA(VK_RSHIFT as UINT, 0) as WORD;
            st.scan_ctrl = MapVirtualKeyA(VK_CONTROL as UINT, 0) as WORD;
            st.scan_shift = MapVirtualKeyA(VK_SHIFT as UINT, 0) as WORD;
        }
        st.apply_pref(&UserPref::default());
        st
    }

    fn apply_pref(&mut self, pref: &UserPref) {
        self.pref = pref.clone();
        self.engine.options.viet_mode = pref.vietnamese;
        self.engine.options.free_marking = pref.free_marking;
        self.engine.options.modern_style = pref.modern_style;
        self.engine.options.macro_enabled = pref.macro_enabled;
        self.engine.options.always_macro = pref.always_macro;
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
        self.hotkey_tracker.reset();
        self.engine.reset();
    }
}

fn state_lock() -> &'static Mutex<HookState> {
    static STATE: OnceLock<Mutex<HookState>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(HookState::new()))
}

static HOOK_THREAD_ID: AtomicU32 = AtomicU32::new(0);
static HOOK_RUNNING: AtomicBool = AtomicBool::new(false);
static KBD_HOOK: OnceLock<Mutex<usize>> = OnceLock::new();
static MOUSE_HOOK: OnceLock<Mutex<usize>> = OnceLock::new();
static WIN_EVENT_HOOK: OnceLock<Mutex<usize>> = OnceLock::new();

pub fn init_engine(hwnd_main: HWND, pref: &UserPref) {
    let mut st = state_lock().lock().unwrap();
    st.hwnd_main = hwnd_main;
    st.apply_pref(pref);
    let _ = st.engine.macros.load_from_file(std::path::Path::new(&pref.macro_path));
}

pub fn update_pref(pref: &UserPref) {
    let mut st = state_lock().lock().unwrap();
    st.apply_pref(pref);
}

pub fn reload_macros(path: &str) {
    let mut st = state_lock().lock().unwrap();
    let _ = st.engine.macros.load_from_file(std::path::Path::new(path));
}

pub fn reload_user_keymap(path: &std::path::Path) {
    let mut st = state_lock().lock().unwrap();
    if let Ok(entries) = load_keymap_file(path) {
        st.engine.set_user_keymap(&entries);
    }
}

pub fn set_vietnamese_mode(enabled: bool) {
    let mut st = state_lock().lock().unwrap();
    st.pref.vietnamese = enabled;
    st.engine.options.viet_mode = enabled;
    st.engine.reset();
    if st.pref.per_app_mode && st.fg_pid == 0 {
        st.pending_per_app_save = true;
    }
}

pub fn toggle_vietnamese_mode() -> bool {
    let mut st = state_lock().lock().unwrap();
    let new_mode = !st.pref.vietnamese;
    st.pref.vietnamese = new_mode;
    st.engine.options.viet_mode = new_mode;
    st.engine.reset();
    if st.pref.per_app_mode && st.fg_pid == 0 {
        st.pending_per_app_save = true;
    }
    new_mode
}

pub fn is_vietnamese_mode() -> bool {
    state_lock().lock().unwrap().pref.vietnamese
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
            EVENT_SYSTEM_FOREGROUND,
            ptr::null_mut(),
            Some(win_event_proc),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        );
        *KBD_HOOK.get_or_init(|| Mutex::new(0)).lock().unwrap() = kbd as usize;
        *MOUSE_HOOK.get_or_init(|| Mutex::new(0)).lock().unwrap() = mouse as usize;
        *WIN_EVENT_HOOK.get_or_init(|| Mutex::new(0)).lock().unwrap() = win_ev as usize;

        if kbd.is_null() {
            msg_box(ptr::null_mut(), "Failed to set up keyboard hook", "Error", MB_ICONERROR);
        } else if mouse.is_null() {
            msg_box(ptr::null_mut(), "Failed to set up mouse hook", "Error", MB_ICONERROR);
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
        let mut sz = buf.len() as DWORD;
        let ok = QueryFullProcessImageNameA(h, 0, buf.as_mut_ptr(), &mut sz);
        CloseHandle(h);
        if ok == 0 || sz == 0 {
            return None;
        }
        let path = String::from_utf8_lossy(&buf[..sz as usize]);
        let base = path.rsplit('\\').next().unwrap_or(&path);
        Some(base.to_ascii_uppercase())
    }
}

fn refresh_foreground(st: &mut HookState) {
    st.fg_is_autocomplete = false;
    st.fg_is_gdk = false;
    st.fg_pid = 0;
    st.fg_tid = 0;
    st.fg_focus = ptr::null_mut();
    st.fg_active = ptr::null_mut();

    unsafe {
        let fg = GetForegroundWindow();
        if fg.is_null() {
            return;
        }
        st.fg_focus = fg;
        st.fg_active = fg;
        let mut pid: DWORD = 0;
        let tid = GetWindowThreadProcessId(fg, &mut pid);
        st.fg_pid = pid;
        st.fg_tid = tid;
        if tid == 0 {
            return;
        }
        let mut gui = GUITHREADINFO::default();
        if GetGUIThreadInfo(tid, &mut gui) != 0 {
            st.fg_focus = gui.hwndFocus;
            st.fg_active = gui.hwndActive;
            let mut fpid: DWORD = 0;
            if !gui.hwndFocus.is_null() && GetWindowThreadProcessId(gui.hwndFocus, &mut fpid) != 0 && fpid != 0 {
                if let Some(&cached) = st.exe_cache.get(&fpid) {
                    st.fg_is_autocomplete = cached;
                } else {
                    let is_quirk = query_exe_basename_upper(fpid)
                        .map(|name| AUTOCOMPLETE_QUIRK_APPS.iter().any(|&app| name.contains(app)))
                        .unwrap_or(false);
                    if st.exe_cache.len() > 256 {
                        st.exe_cache.clear();
                    }
                    st.exe_cache.insert(fpid, is_quirk);
                    st.fg_is_autocomplete = is_quirk;
                }
            }
            let mut cls = [0u8; 128];
            let n = GetClassNameA(st.fg_focus, cls.as_mut_ptr(), 127);
            if n > 0 {
                let s = String::from_utf8_lossy(&cls[..n as usize]);
                if s.len() >= 9 && s[..9].eq_ignore_ascii_case("gdkWindow") {
                    st.fg_is_gdk = true;
                }
            }
        }
    }
}

/// Checks whether the active foreground window is a UWP `Windows.UI.Core.CoreWindow`.
pub fn is_foreground_core_window() -> bool {
    let fg = unsafe { GetForegroundWindow() };
    if fg.is_null() {
        return false;
    }
    let mut cls = [0u8; 256];
    let n = unsafe { GetClassNameA(fg, cls.as_mut_ptr(), 255) };
    if n <= 0 {
        return false;
    }
    let name = std::str::from_utf8(&cls[..n as usize]).unwrap_or("");
    name == "Windows.UI.Core.CoreWindow"
}

fn read_modifiers() -> (bool, bool, bool, bool, bool, bool, [u8; 256]) {
    unsafe {
        GetKeyState(VK_SHIFT);
        let mut ks = [0u8; 256];
        GetKeyboardState(ks.as_mut_ptr());
        let shift = (ks[VK_SHIFT as usize] & 0x80) != 0;
        let ctrl = (ks[VK_CONTROL as usize] & 0x80) != 0;
        let alt = (ks[VK_MENU as usize] & 0x80) != 0;
        let lshift = (ks[VK_LSHIFT as usize] & 0x80) != 0;
        let rshift = (ks[VK_RSHIFT as usize] & 0x80) != 0;
        let caps = (ks[VK_CAPITAL as usize] & 1) != 0;
        (shift, ctrl, alt, lshift, rshift, caps, ks)
    }
}

enum InjectAction {
    None,
    SendUnicode {
        backspaces: usize,
        scan_back: WORD,
        autocomplete_quirk: bool,
        utf16: Vec<u16>,
        use_clipboard: bool,
        use_ime: bool,
        hwnd_main: HWND,
        hwnd_focus: HWND,
    },
    SendRaw {
        backspaces: usize,
        scan_back: WORD,
        autocomplete_quirk: bool,
        bytes: Vec<u8>,
    },
}

fn build_inject_action(st: &HookState, out: &EngineOutput) -> InjectAction {
    if out.backspaces == 0 && out.bytes.is_empty() {
        return InjectAction::None;
    }
    let cs = st.engine.options.charset;
    let is_uni = cs == CharsetId::Unicode || cs == CharsetId::UnicodeComp;
    if out.raw_output || !is_uni {
        InjectAction::SendRaw {
            backspaces: out.backspaces,
            scan_back: st.scan_back,
            autocomplete_quirk: st.fg_is_autocomplete,
            bytes: out.bytes.clone(),
        }
    } else {
        let utf16: Vec<u16> = out
            .bytes
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        InjectAction::SendUnicode {
            backspaces: out.backspaces,
            scan_back: st.scan_back,
            autocomplete_quirk: st.fg_is_autocomplete,
            utf16,
            use_clipboard: st.pref.use_unicode_clipboard || st.fg_is_gdk,
            use_ime: st.pref.use_ime,
            hwnd_main: st.hwnd_main,
            hwnd_focus: st.fg_focus,
        }
    }
}

unsafe fn send_unicode_chars(chars: &[u16]) {
    if chars.is_empty() {
        return;
    }
    let extra = unsafe { GetMessageExtraInfo() as ULONG_PTR };
    let mut inputs = Vec::with_capacity(chars.len() * 2);
    for &w in chars {
        inputs.push(INPUT {
            r#type: INPUT_KEYBOARD,
            u: INPUT_UNION {
                ki: KEYBDINPUT {
                    wVk: 0,
                    wScan: w,
                    dwFlags: KEYEVENTF_UNICODE,
                    time: 0,
                    dwExtraInfo: extra,
                },
            },
        });
        inputs.push(INPUT {
            r#type: INPUT_KEYBOARD,
            u: INPUT_UNION {
                ki: KEYBDINPUT {
                    wVk: 0,
                    wScan: w,
                    dwFlags: KEYEVENTF_UNICODE | KEYEVENTF_KEYUP,
                    time: 0,
                    dwExtraInfo: extra,
                },
            },
        });
    }
    unsafe {
        SendInput(inputs.len() as UINT, inputs.as_ptr(), std::mem::size_of::<INPUT>() as i32);
    }
}

unsafe fn send_backspaces(scan_back: WORD, count: usize) {
    if count == 0 {
        return;
    }
    let extra = unsafe { GetMessageExtraInfo() as ULONG_PTR };
    let mut inputs = Vec::with_capacity(count * 2);
    for _ in 0..count {
        inputs.push(INPUT {
            r#type: INPUT_KEYBOARD,
            u: INPUT_UNION {
                ki: KEYBDINPUT {
                    wVk: VK_BACK as WORD,
                    wScan: scan_back,
                    dwFlags: KEYEVENTF_SCANCODE,
                    time: 0,
                    dwExtraInfo: extra,
                },
            },
        });
        inputs.push(INPUT {
            r#type: INPUT_KEYBOARD,
            u: INPUT_UNION {
                ki: KEYBDINPUT {
                    wVk: VK_BACK as WORD,
                    wScan: scan_back,
                    dwFlags: KEYEVENTF_SCANCODE | KEYEVENTF_KEYUP,
                    time: 0,
                    dwExtraInfo: extra,
                },
            },
        });
    }
    unsafe {
        SendInput(inputs.len() as UINT, inputs.as_ptr(), std::mem::size_of::<INPUT>() as i32);
    }
}

unsafe fn send_ime_ping(hwnd_focus: HWND) {
    unsafe {
        let mut himc = ImmGetContext(hwnd_focus);
        if himc.is_null() {
            himc = ImmCreateContext();
            if !himc.is_null() {
                ImmAssociateContext(hwnd_focus, himc);
            }
        }
        if !himc.is_null() {
            let comp = [b'a', b'b', 0];
            ImmSetOpenStatus(himc, 1);
            ImmSetCompositionStringW(himc, 9, comp.as_ptr() as LPCVOID, 2, ptr::null(), 0);
            ImmReleaseContext(hwnd_focus, himc);
            PostMessageW(ptr::null_mut(), WM_IME_COMPOSITION, 0, 2048);
        }
    }
}

fn execute_injection(action: InjectAction) {
    // Release held Shift keys temporarily before injecting backspaces/unicode
    let (lshift_down, rshift_down, scan_lshift, scan_rshift) = {
        let mut st = state_lock().lock().unwrap();
        st.is_injecting = true;
        let ls = st.left_shift_was_down;
        let rs = st.right_shift_was_down;
        (ls, rs, st.scan_lshift, st.scan_rshift)
    };

    unsafe {
        match action {
            InjectAction::None => {}
            InjectAction::SendRaw {
                backspaces,
                scan_back,
                autocomplete_quirk,
                bytes,
            } => {
                if backspaces > 0 {
                    if lshift_down {
                        keybd_event(VK_LSHIFT as BYTE, scan_lshift as BYTE, KEYEVENTF_KEYUP, 0);
                    }
                    if rshift_down {
                        keybd_event(VK_RSHIFT as BYTE, scan_rshift as BYTE, KEYEVENTF_KEYUP, 0);
                    }
                    let extra_bs = if autocomplete_quirk {
                        send_unicode_chars(&[0x00B7]);
                        1
                    } else {
                        0
                    };
                    send_backspaces(scan_back, backspaces + extra_bs);
                }
                let u16s: Vec<u16> = bytes.iter().map(|&b| b as u16).collect();
                send_unicode_chars(&u16s);
            }
            InjectAction::SendUnicode {
                backspaces,
                scan_back,
                autocomplete_quirk,
                utf16,
                use_clipboard,
                use_ime,
                hwnd_main,
                hwnd_focus,
            } => {
                if backspaces > 0 {
                    if lshift_down {
                        keybd_event(VK_LSHIFT as BYTE, scan_lshift as BYTE, KEYEVENTF_KEYUP, 0);
                    }
                    if rshift_down {
                        keybd_event(VK_RSHIFT as BYTE, scan_rshift as BYTE, KEYEVENTF_KEYUP, 0);
                    }
                    let extra_bs = if autocomplete_quirk {
                        send_unicode_chars(&[0x00B7]);
                        1
                    } else {
                        0
                    };
                    send_backspaces(scan_back, backspaces + extra_bs);
                }
                if use_clipboard {
                    {
                        let mut st = state_lock().lock().unwrap();
                        st.hooks_active = false;
                    }
                    set_clipboard_unicode(hwnd_main, &utf16);
                    keybd_event(VK_LCONTROL as BYTE, 0, 0, 0);
                    keybd_event(VK_V as BYTE, 0, 0, 0);
                    keybd_event(VK_V as BYTE, 0, KEYEVENTF_KEYUP, 0);
                    keybd_event(VK_LCONTROL as BYTE, 0, KEYEVENTF_KEYUP, 0);
                    {
                        let mut st = state_lock().lock().unwrap();
                        st.hooks_active = true;
                    }
                } else if use_ime {
                    send_ime_ping(hwnd_focus);
                    send_unicode_chars(&utf16);
                } else {
                    send_unicode_chars(&utf16);
                }
            }
        }

        // Restore Shift state
        if lshift_down {
            keybd_event(VK_LSHIFT as BYTE, scan_lshift as BYTE, 0, 0);
        }
        if rshift_down {
            keybd_event(VK_RSHIFT as BYTE, scan_rshift as BYTE, 0, 0);
        }
    }

    // Drain any real keystrokes queued while injection ran
    loop {
        let next = {
            let mut st = state_lock().lock().unwrap();
            if let Some(qk) = st.key_queue.pop_front() {
                let out = if (VK_NUMPAD0 as u32..=VK_NUMPAD9 as u32).contains(&qk.vk) {
                    st.engine.process_raw_append(qk.ch as i32)
                } else if qk.vk == VK_BACK as u32 {
                    st.engine.process_backspace()
                } else {
                    st.engine.process(qk.ch as i32)
                };
                if out.backspaces == 0 && out.bytes.is_empty() {
                    let ch = qk.ch as u16;
                    if (0x20..=0x7E).contains(&ch) {
                        Some(InjectAction::SendRaw {
                            backspaces: 0,
                            scan_back: st.scan_back,
                            autocomplete_quirk: false,
                            bytes: vec![qk.ch],
                        })
                    } else {
                        Some(InjectAction::None)
                    }
                } else {
                    let mut out_adj = out;
                    if qk.dead_key {
                        out_adj.backspaces += 1;
                    }
                    Some(build_inject_action(&st, &out_adj))
                }
            } else {
                st.is_injecting = false;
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
    unsafe {
        match action {
            InjectAction::None => {}
            InjectAction::SendRaw {
                backspaces,
                scan_back,
                autocomplete_quirk,
                bytes,
            } => {
                if backspaces > 0 {
                    let extra_bs = if autocomplete_quirk {
                        send_unicode_chars(&[0x00B7]);
                        1
                    } else {
                        0
                    };
                    send_backspaces(scan_back, backspaces + extra_bs);
                }
                let u16s: Vec<u16> = bytes.iter().map(|&b| b as u16).collect();
                send_unicode_chars(&u16s);
            }
            InjectAction::SendUnicode {
                backspaces,
                scan_back,
                autocomplete_quirk,
                utf16,
                ..
            } => {
                if backspaces > 0 {
                    let extra_bs = if autocomplete_quirk {
                        send_unicode_chars(&[0x00B7]);
                        1
                    } else {
                        0
                    };
                    send_backspaces(scan_back, backspaces + extra_bs);
                }
                send_unicode_chars(&utf16);
            }
        }
    }
}

fn read_event_modifiers(vk: i32, is_up: bool) -> Modifiers {
    unsafe {
        let down = |k: i32| (GetAsyncKeyState(k) as u16 & 0x8000) != 0;
        let mut lctrl = down(VK_LCONTROL);
        let mut rctrl = down(VK_RCONTROL);
        let mut lshift = down(VK_LSHIFT);
        let mut rshift = down(VK_RSHIFT);
        let mut lalt = down(VK_LMENU);
        let mut ralt = down(VK_RMENU);
        let mut lwin = down(VK_LWIN);
        let mut rwin = down(VK_RWIN);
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
        Modifiers {
            ctrl: lctrl || rctrl,
            shift: lshift || rshift,
            alt: lalt || ralt,
            win: lwin || rwin,
        }
    }
}

unsafe extern "system" fn kbd_hook_proc(n_code: i32, w_param: WPARAM, l_param: LPARAM) -> LRESULT {
    let kbd_hook = KBD_HOOK.get().map(|m| *m.lock().unwrap() as HHOOK).unwrap_or(ptr::null_mut());
    if n_code < 0 || l_param == 0 {
        return unsafe { CallNextHookEx(kbd_hook, n_code, w_param, l_param) };
    }
    let kb = unsafe { *(l_param as *const KBDLLHOOKSTRUCT) };
    let vk = kb.vkCode as i32;
    let is_up = (kb.flags & LLKHF_UP) != 0;
    let is_injected = (kb.flags & LLKHF_INJECTED) != 0;

    if vk == VK_PACKET || is_injected {
        return unsafe { CallNextHookEx(kbd_hook, n_code, w_param, l_param) };
    }

    let (shift, ctrl, alt, lshift, rshift, caps, ks) = read_modifiers();
    let win_down = (ks[0x5B] & 0x80) != 0 || (ks[0x5C] & 0x80) != 0;

    let mut post_msg: Option<(HWND, UINT, WPARAM)> = None;
    let mut inject = InjectAction::None;
    let mut swallow = false;

    {
        let mut st = state_lock().lock().unwrap();
        refresh_foreground(&mut st);
        st.engine.set_modifiers(shift, caps);
        st.left_shift_was_down = lshift;
        st.right_shift_was_down = rshift;

        if !st.hooks_active {
            return unsafe { CallNextHookEx(kbd_hook, n_code, w_param, l_param) };
        }

        // 1. Configurable E/V switch hotkey tracking
        let ev_mods = read_event_modifiers(vk, is_up);
        let hk = st.pref.switch_hotkey;
        let hk_act = st.hotkey_tracker.on_key(hk, vk, is_up, ev_mods);
        if hk_act.swallow {
            swallow = true;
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

        if hk_act.trigger {
            let new_mode = !st.pref.vietnamese;
            st.pref.vietnamese = new_mode;
            st.engine.options.viet_mode = new_mode;
            st.engine.reset();
            st.shift_tap_pending = false;
            let pid = st.fg_pid;
            if st.pref.per_app_mode && pid != 0 {
                let exe = query_exe_basename_upper(pid).unwrap_or_default();
                st.process_states.set_for_pid(pid, &exe, new_mode);
            }
            post_msg = Some((st.hwnd_main, WM_APP_SWITCH_NOTIFY, 0));
        }

        // 2. Global shortcuts (Ctrl+Shift+F1..F6 / F9)
        if !swallow {
            if is_up {
                if st.fn_swallow_up && (VK_F1..=VK_F6).contains(&vk) {
                    st.fn_swallow_up = false;
                    swallow = true;
                } else if ctrl && shift && vk == VK_F9 {
                    post_msg = Some((st.hwnd_main, WM_APP_CONVERT_CLIPBOARD, 0));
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
                    VK_F9 => {
                        swallow = true;
                        None
                    }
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
            && !hk_act.trigger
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
                let out = st.engine.restore_key_strokes();
                if out.modified {
                    inject = build_inject_action(&st, &out);
                }
            }
        }

        // 4. Main key processing
        if !swallow
            && !is_up
            && (st.pref.vietnamese || (st.pref.macro_enabled && st.pref.always_macro))
        {
            if ctrl || alt || win_down {
                if !matches!(vk, VK_CONTROL | VK_LCONTROL | VK_RCONTROL | VK_MENU | VK_LMENU | VK_RMENU) {
                    st.engine.reset();
                }
            } else {
                let dwhkl = unsafe { GetKeyboardLayout(st.fg_tid) };
                let mut ch_word: WORD = 0;
                let res = unsafe {
                    ToAsciiEx(vk as UINT, kb.scanCode, ks.as_ptr(), &mut ch_word, 0, dwhkl)
                };
                let ch_byte = (ch_word & 0xFF) as u8;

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
                        let out = st.engine.process_backspace();
                        if out.modified {
                            inject = build_inject_action(&st, &out);
                            swallow = true;
                        }
                    } else {
                        let out = st.engine.process(ch_byte as i32);
                        if out.modified {
                            inject = build_inject_action(&st, &out);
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
    let mouse_hook = MOUSE_HOOK.get().map(|m| *m.lock().unwrap() as HHOOK).unwrap_or(ptr::null_mut());
    unsafe { CallNextHookEx(mouse_hook, n_code, w_param, l_param) }
}

unsafe extern "system" fn win_event_proc(
    _hook: HWINEVENTHOOK,
    _event: DWORD,
    _hwnd: HWND,
    _id_obj: LONG,
    _id_child: LONG,
    _thread: DWORD,
    _time: DWORD,
) {
    let mut notify: Option<HWND> = None;
    {
        let Ok(mut st) = state_lock().lock() else {
            return;
        };
        if !st.pref.per_app_mode {
            return;
        }
        let fg = unsafe { GetForegroundWindow() };
        if fg.is_null() {
            return;
        }
        let mut pid: DWORD = 0;
        if unsafe { GetWindowThreadProcessId(fg, &mut pid) } == 0 || pid == 0 {
            return;
        }
        let exe = query_exe_basename_upper(pid).unwrap_or_default();
        if st.pending_per_app_save {
            st.pending_per_app_save = false;
            let cur = st.pref.vietnamese;
            st.process_states.set_for_pid(pid, &exe, cur);
            return;
        }
        if let Some(target_mode) = st.process_states.get_for_pid(pid, &exe) {
            if target_mode != st.pref.vietnamese {
                st.pref.vietnamese = target_mode;
                st.engine.options.viet_mode = target_mode;
                st.engine.reset();
                notify = Some(st.hwnd_main);
            }
        } else {
            let cur = st.pref.vietnamese;
            st.process_states.set_for_pid(pid, &exe, cur);
        }
    }
    if let Some(hwnd) = notify {
        if !hwnd.is_null() {
            // wParam = 1 suppresses switch sound for automatic per-app window switches.
            unsafe { PostMessageW(hwnd, WM_APP_SWITCH_NOTIFY, 1, 0) };
        }
    }
}
