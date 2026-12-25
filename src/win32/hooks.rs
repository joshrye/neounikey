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
    MapVirtualKeyA, SendInput, ToAsciiEx, VIRTUAL_KEY, VK_BACK, VK_CAPITAL, VK_CONTROL, VK_F1,
    VK_F2, VK_F3, VK_F4, VK_F5, VK_F6, VK_F9, VK_INSERT, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN,
    VK_MENU, VK_NUMLOCK, VK_NUMPAD0, VK_NUMPAD9, VK_PACKET, VK_RCONTROL, VK_RMENU, VK_RSHIFT,
    VK_RWIN, VK_SHIFT, VK_V,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, EVENT_SYSTEM_FOREGROUND, GUITHREADINFO, GetClassNameA,
    GetForegroundWindow, GetGUIThreadInfo, GetMessageExtraInfo, GetMessageW,
    GetWindowThreadProcessId, HHOOK, KBDLLHOOKSTRUCT, LLKHF_INJECTED, LLKHF_UP, MB_ICONERROR, MSG,
    PostMessageW, PostThreadMessageW, SetWindowsHookExA, TranslateMessage, UnhookWindowsHookEx,
    WH_KEYBOARD_LL, WH_MOUSE_LL, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS,
    WM_LBUTTONDOWN, WM_QUIT,
};

use crate::charsets::CharsetId;
use crate::config::{
    HotkeyTracker, Modifiers, UserPref, default_keymap_path, default_macro_path,
    default_process_state_path, normalize_quirk_processes,
};
use crate::engine::{EngineOutput, UkEngine};
use crate::input_method::{InputMethodId, load_keymap_file};
use crate::process_state::ProcessStateStore;
use crate::win32::clipboard::set_clipboard_unicode;
use crate::win32::{
    WM_APP_CONVERT_CLIPBOARD, WM_APP_SET_CHARSET, WM_APP_SHOW_CONFIG, WM_APP_SHOW_TOOLKIT,
    WM_APP_SWITCH_NOTIFY, msg_box,
};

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
    fg_is_autocomplete: bool,
    fg_is_gdk: bool,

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
            fg_is_autocomplete: false,
            fg_is_gdk: false,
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
        self.engine.options.viet_mode = pref.vietnamese;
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
            self.fg_is_autocomplete = false;
            self.fg_is_gdk = false;
        }
        if !pref.per_app_mode {
            self.last_app_pid = 0;
            self.last_app_exe.clear();
            self.pending_per_app_save = false;
        }
        self.hotkey_tracker.reset();
        self.engine.reset();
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
                self.engine.options.viet_mode = target_mode;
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
    let fg_app = if state_lock().lock().unwrap().pref.per_app_mode {
        resolve_foreground_app()
    } else {
        None
    };
    let mut st = state_lock().lock().unwrap();
    let new_mode = !st.pref.vietnamese;
    st.pref.vietnamese = new_mode;
    st.engine.options.viet_mode = new_mode;
    st.engine.reset();
    st.record_mode_for_target(fg_app, new_mode, true);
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
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        );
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

const IGNORED_PER_APP_CLASSES: &[&[u8]] = &[
    b"Shell_TrayWnd",
    b"Shell_SecondaryTrayWnd",
    b"NotifyIconOverflowWindow",
    b"TopLevelWindowForOverflowXamlIsland",
];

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
    let n = unsafe { GetClassNameA(hwnd, cls.as_mut_ptr(), (cls.len() - 1) as i32) };
    if n <= 0 {
        return false;
    }
    is_ignored_per_app_class(&cls[..n as usize])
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
            st.fg_tid = 0;
            return;
        }
        let mut pid = 0u32;
        let tid = GetWindowThreadProcessId(fg, &mut pid);
        if tid == 0 {
            st.cached_fg = fg;
            st.cached_focus = ptr::null_mut();
            st.fg_tid = 0;
            st.fg_is_autocomplete = false;
            st.fg_is_gdk = false;
            return;
        }
        let mut gui = GUITHREADINFO::default();
        gui.cbSize = std::mem::size_of::<GUITHREADINFO>() as u32;
        let has_gui = GetGUIThreadInfo(tid, &mut gui) != 0;
        let focus = if has_gui { gui.hwndFocus } else { fg };
        if fg == st.cached_fg && focus == st.cached_focus && tid == st.fg_tid {
            return;
        }
        st.cached_fg = fg;
        st.cached_focus = focus;
        st.fg_tid = tid;
        st.fg_is_autocomplete = false;
        st.fg_is_gdk = false;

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

struct KeyModifiersSnapshot {
    shift: bool,
    ctrl: bool,
    alt: bool,
    lshift: bool,
    rshift: bool,
    win_down: bool,
    caps: bool,
    ks: [u8; 256],
    ev_mods: Modifiers,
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

        let mut ks = [0u8; 256];
        if lshift_raw {
            ks[VK_LSHIFT as usize] = 0x80;
        }
        if rshift_raw {
            ks[VK_RSHIFT as usize] = 0x80;
        }
        if lshift_raw || rshift_raw {
            ks[VK_SHIFT as usize] = 0x80;
        }
        if lctrl_raw {
            ks[VK_LCONTROL as usize] = 0x80;
        }
        if rctrl_raw {
            ks[VK_RCONTROL as usize] = 0x80;
        }
        if lctrl_raw || rctrl_raw {
            ks[VK_CONTROL as usize] = 0x80;
        }
        if lalt_raw {
            ks[VK_LMENU as usize] = 0x80;
        }
        if ralt_raw {
            ks[VK_RMENU as usize] = 0x80;
        }
        if lalt_raw || ralt_raw {
            ks[VK_MENU as usize] = 0x80;
        }
        if caps {
            ks[VK_CAPITAL as usize] = 0x01;
        }
        if numlock {
            ks[VK_NUMLOCK as usize] = 0x01;
        }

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
            win_down: lwin_raw || rwin_raw,
            caps,
            ks,
            ev_mods: Modifiers {
                ctrl: lctrl || rctrl,
                shift: lshift || rshift,
                alt: lalt || ralt,
                win: lwin || rwin,
            },
        }
    }
}

enum InjectAction {
    None,
    SendUnicode {
        backspaces: usize,
        scan_back: u16,
        autocomplete_quirk: bool,
        utf16: Vec<u16>,
        use_clipboard: bool,
        hwnd_main: HWND,
    },
    SendRaw {
        backspaces: usize,
        scan_back: u16,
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
            hwnd_main: st.hwnd_main,
        }
    }
}

#[inline]
fn push_vk_input(
    inputs: &mut Vec<INPUT>,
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
fn push_unicode_inputs(inputs: &mut Vec<INPUT>, chars: &[u16], extra: usize) {
    for &w in chars {
        push_vk_input(inputs, 0, w, KEYEVENTF_UNICODE, extra);
        push_vk_input(inputs, 0, w, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP, extra);
    }
}

#[inline]
fn push_backspace_inputs(inputs: &mut Vec<INPUT>, scan_back: u16, count: usize, extra: usize) {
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
    let mut inputs = Vec::with_capacity(total);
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
    flush_inputs(&inputs);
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
            bytes,
        } => {
            let u16s: Vec<u16> = bytes.iter().map(|&b| b as u16).collect();
            let rel_l = backspaces > 0 && lshift_down;
            let rel_r = backspaces > 0 && rshift_down;
            send_batched_replace(
                backspaces,
                scan_back,
                autocomplete_quirk,
                &u16s,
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
                    let mut pre = Vec::with_capacity(2 + extra_bs * 2 + (backspaces + extra_bs) * 2);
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
                    flush_inputs(&pre);
                }
                {
                    let mut st = state_lock().lock().unwrap();
                    st.hooks_active = false;
                }
                let _pause_guard = HooksPauseGuard;
                set_clipboard_unicode(hwnd_main, &utf16);
                let mut inputs = Vec::with_capacity(6);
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
                flush_inputs(&inputs);
            } else {
                send_batched_replace(
                    backspaces,
                    scan_back,
                    autocomplete_quirk,
                    &utf16,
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
            bytes,
        } => {
            let u16s: Vec<u16> = bytes.iter().map(|&b| b as u16).collect();
            send_batched_replace(backspaces, scan_back, autocomplete_quirk, &u16s, false, false, 0, 0);
        }
        InjectAction::SendUnicode {
            backspaces,
            scan_back,
            autocomplete_quirk,
            utf16,
            ..
        } => {
            send_batched_replace(backspaces, scan_back, autocomplete_quirk, &utf16, false, false, 0, 0);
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

    let mods = read_key_modifiers(vk, is_up);
    let (shift, ctrl, alt, lshift, rshift, win_down, caps, ks) = (
        mods.shift,
        mods.ctrl,
        mods.alt,
        mods.lshift,
        mods.rshift,
        mods.win_down,
        mods.caps,
        mods.ks,
    );

    let mut post_msg: Option<(HWND, u32, WPARAM)> = None;
    let mut inject = InjectAction::None;
    let mut swallow = false;
    let mut pending_per_app_toggle: Option<bool> = None;

    {
        let mut st = state_lock().lock().unwrap();
        if !st.hooks_active {
            return unsafe { CallNextHookEx(kbd_hook, n_code, w_param, l_param) };
        }
        if !is_up && (st.pref.vietnamese || (st.pref.macro_enabled && st.pref.always_macro)) {
            refresh_foreground(&mut st);
        }
        st.engine.set_modifiers(shift, caps);
        st.left_shift_was_down = lshift;
        st.right_shift_was_down = rshift;

        // 1. Configurable E/V switch hotkey tracking
        let hk = st.pref.switch_hotkey;
        let hk_act = st.hotkey_tracker.on_key(hk, i32::from(vk), is_up, mods.ev_mods);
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
            if st.pref.per_app_mode {
                pending_per_app_toggle = Some(new_mode);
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
                let mut ch_word = 0u16;
                let res = unsafe {
                    ToAsciiEx(u32::from(vk), kb.scanCode, ks.as_ptr(), &mut ch_word, 0, dwhkl)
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
    _event: u32,
    _hwnd: HWND,
    _id_obj: i32,
    _id_child: i32,
    _thread: u32,
    _time: u32,
) {
    let fg = unsafe { GetForegroundWindow() };
    let mut pid = 0u32;
    if !fg.is_null() {
        unsafe { GetWindowThreadProcessId(fg, &mut pid) };
    }
    let per_app = {
        let Ok(mut st) = state_lock().lock() else {
            return;
        };
        st.cached_fg = ptr::null_mut();
        st.cached_focus = ptr::null_mut();
        if !st.pref.per_app_mode || fg.is_null() || pid == 0 {
            return;
        }
        st.pref.per_app_mode
    };
    if !per_app || is_ignored_per_app_window(fg, pid) {
        return;
    }
    let exe = resolve_exe_for_pid(pid);
    let mut notify: Option<HWND> = None;
    {
        let Ok(mut st) = state_lock().lock() else {
            return;
        };
        if st.handle_per_app_focus(pid, &exe) {
            notify = Some(st.hwnd_main);
        }
    }
    if let Some(hwnd) = notify {
        if !hwnd.is_null() {
            // wParam = 1 suppresses switch sound for automatic per-app window switches.
            unsafe { PostMessageW(hwnd, WM_APP_SWITCH_NOTIFY, 1, 0) };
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
}
