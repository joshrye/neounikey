//! NeoUnikey entry point (Windows GUI subsystem in release builds).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(windows)]
mod app {
    use std::ptr;
    use std::sync::{Mutex, OnceLock};

    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::Diagnostics::Debug::MessageBeep;
    use windows_sys::Win32::UI::Controls::{INITCOMMONCONTROLSEX, InitCommonControlsEx};
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        BringWindowToTop, CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DestroyIcon,
        DestroyWindow, DispatchMessageW, FindWindowW, GetMessageW, HICON, MB_ICONWARNING, MSG,
        PostMessageW, PostQuitMessage, RegisterClassExW, RegisterWindowMessageW,
        SetForegroundWindow, ShowWindow, SW_HIDE, SW_SHOWNORMAL, TranslateMessage,
        WM_CLOSE, WM_COMMAND, WM_CREATE, WM_DESTROY, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN,
        WM_RBUTTONUP, WNDCLASSEXW, WS_EX_TOOLWINDOW, WS_OVERLAPPEDWINDOW,
    };

    use neounikey::charsets::{CharsetId, ConvertOptions, INPUT_CHARSETS, OUTPUT_CHARSETS};
    use neounikey::config::{
        default_config_path, load_config, load_config_from_file, save_config, save_config_to_file,
    };
    use neounikey::input_method::InputMethodId;
    use neounikey::win32::admin::{self, AdminLaunchOutcome};
    use neounikey::win32::clipboard::convert_clipboard;
    use neounikey::win32::dialogs;
    use neounikey::win32::hooks;
    use neounikey::win32::theme;
    use neounikey::win32::tray;
    use neounikey::win32::{
        SWITCH_NOTIFY_TRAY_ONLY, WM_APP_CONVERT_CLIPBOARD, WM_APP_SET_CHARSET, WM_APP_SHOW_CONFIG,
        WM_APP_SHOW_TOOLKIT, WM_APP_SWITCH_NOTIFY, WM_APP_TRAY, instance, load_app_icon_shared,
        main_window_title, msg_box, to_wide,
    };

    struct MainState {
        hwnd: HWND,
        icon_vie: HICON,
        icon_eng: HICON,
        tray_exists: bool,
        wm_taskbar_created: u32,
    }

    // SAFETY: Win32 HWND/HICON values are opaque process-wide handles, not dereferenced pointers;
    // callers must make thread-affine Win32 calls from the owning UI thread.
    unsafe impl Send for MainState {}

    fn main_state() -> &'static Mutex<MainState> {
        static ST: OnceLock<Mutex<MainState>> = OnceLock::new();
        ST.get_or_init(|| {
            Mutex::new(MainState {
                hwnd: ptr::null_mut(),
                icon_vie: ptr::null_mut(),
                icon_eng: ptr::null_mut(),
                tray_exists: false,
                wm_taskbar_created: 0,
            })
        })
    }

    fn refresh_tray(vietnamese: bool) {
        let mut ms = main_state().lock().unwrap();
        let icon = if vietnamese { ms.icon_vie } else { ms.icon_eng };
        tray::update_tray_icon(ms.hwnd, icon, vietnamese, ms.tray_exists);
        ms.tray_exists = true;
    }

    fn notify_mode_switch(vietnamese: bool, silent: bool) {
        let pref = hooks::get_pref_snapshot();
        refresh_tray(vietnamese);
        let hwnd = main_state().lock().unwrap().hwnd;
        let play_sound = pref.sound_on_switch && !silent;
        if pref.notification {
            let msg = if pref.viet_gui {
                if vietnamese { "Chế độ gõ tiếng Việt" } else { "Chế độ gõ tiếng Anh" }
            } else if vietnamese {
                "Vietnamese mode ON"
            } else {
                "English mode ON"
            };
            tray::show_balloon(hwnd, "NeoUnikey", msg, !play_sound);
        } else if play_sound {
            unsafe { MessageBeep(0) };
        }
    }

    fn convert_clipboard_on_the_fly(hwnd: HWND) {
        let pref = hooks::get_pref_snapshot();
        let in_cs = INPUT_CHARSETS
            .get(pref.in_conv_charset.max(0) as usize)
            .map(|&(c, _)| c)
            .unwrap_or(CharsetId::Tcvn3);
        let out_cs = OUTPUT_CHARSETS
            .get(pref.out_conv_charset.max(0) as usize)
            .map(|&(c, _)| c)
            .unwrap_or(CharsetId::Unicode);
        let res = convert_clipboard(hwnd, in_cs, out_cs, ConvertOptions::default());
        if res.is_ok() {
            if pref.notification_on_convert {
                let msg = if pref.viet_gui {
                    "Đã chuyển mã văn bản trong clipboard"
                } else {
                    "Text in clipboard converted"
                };
                tray::show_balloon(hwnd, "NeoUnikey", msg, !pref.sound_on_convert);
            } else if pref.sound_on_convert {
                unsafe { MessageBeep(0) };
            }
        }
    }

    fn set_charset_quick(cs_id: i32) {
        let mut pref = hooks::get_pref_snapshot();
        pref.code_table = cs_id;
        hooks::update_pref(&pref);
        save_config(&pref);
        let hwnd = main_state().lock().unwrap().hwnd;
        if pref.notification {
            let label = match CharsetId::from_i32(cs_id) {
                Some(CharsetId::Unicode) => "Unicode",
                Some(CharsetId::Tcvn3) => "TCVN3/ABC",
                Some(CharsetId::VniWin) => "VNI Windows",
                Some(CharsetId::Viqr) => "VIQR",
                Some(c) => c.display_name(),
                None => "Unicode",
            };
            let msg = if pref.viet_gui {
                format!("Đã chọn bảng mã: {label}")
            } else {
                format!("Selected charset: {label}")
            };
            tray::show_balloon(hwnd, "NeoUnikey", &msg, !pref.sound_on_switch);
        } else if pref.sound_on_switch {
            unsafe { MessageBeep(0) };
        }
    }

    fn set_input_method_quick(im: InputMethodId) {
        let mut pref = hooks::get_pref_snapshot();
        pref.input_method = im as i32;
        hooks::update_pref(&pref);
        save_config(&pref);
    }

    unsafe extern "system" fn main_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wp: WPARAM,
        lp: LPARAM,
    ) -> LRESULT {
        let taskbar_msg = main_state().lock().unwrap().wm_taskbar_created;
        if taskbar_msg != 0 && msg == taskbar_msg {
            main_state().lock().unwrap().tray_exists = false;
            refresh_tray(hooks::is_vietnamese_mode());
            return 0;
        }
        if theme::is_theme_change_msg(msg, wp, lp) {
            if theme::refresh_system_theme_for_msg(msg, wp, lp) {
                dialogs::refresh_all_dialog_themes();
            }
        }
        match msg {
            WM_CREATE => {
                let name = to_wide("TaskbarCreated");
                let reg_msg = unsafe { RegisterWindowMessageW(name.as_ptr()) };
                main_state().lock().unwrap().wm_taskbar_created = reg_msg;
                return 0;
            }
            WM_APP_TRAY => {
                let mouse_msg = (lp & 0xFFFF) as u32;
                match mouse_msg {
                    WM_LBUTTONDOWN => {
                        let new_mode = hooks::toggle_vietnamese_mode();
                        refresh_tray(new_mode);
                    }
                    WM_LBUTTONDBLCLK => {
                        let new_mode = hooks::toggle_vietnamese_mode();
                        refresh_tray(new_mode);
                        unsafe {
                            PostMessageW(hwnd, WM_COMMAND, tray::IDM_CONFIG, 0);
                        }
                    }
                    WM_RBUTTONUP => {
                        let pref = hooks::get_pref_snapshot();
                        tray::show_context_menu(hwnd, &pref);
                    }
                    _ => {}
                }
                return 0;
            }
            WM_APP_SHOW_CONFIG => {
                dialogs::show_config_dialog();
                return 0;
            }
            WM_APP_SHOW_TOOLKIT => {
                dialogs::show_toolkit_dialog();
                return 0;
            }
            WM_APP_CONVERT_CLIPBOARD => {
                convert_clipboard_on_the_fly(hwnd);
                return 0;
            }
            WM_APP_SET_CHARSET => {
                set_charset_quick(wp as i32);
                return 0;
            }
            WM_APP_SWITCH_NOTIFY => {
                if wp == SWITCH_NOTIFY_TRAY_ONLY {
                    refresh_tray(hooks::is_vietnamese_mode());
                } else {
                    notify_mode_switch(hooks::is_vietnamese_mode(), wp != 0);
                }
                return 0;
            }
            WM_COMMAND => {
                let id = wp & 0xFFFF;
                match id {
                    tray::IDM_CONFIG => dialogs::show_config_dialog(),
                    tray::IDM_TOOLKIT => dialogs::show_toolkit_dialog(),
                    tray::IDM_CONVERT_CLIP => convert_clipboard_on_the_fly(hwnd),
                    tray::IDM_EDIT_MACRO => dialogs::show_macro_dialog(),
                    tray::IDM_HELP => {
                        let op = to_wide("open");
                        let url = to_wide("https://joshrye.github.io/neounikey/manual/");
                        unsafe {
                            ShellExecuteW(hwnd, op.as_ptr(), url.as_ptr(), ptr::null(), ptr::null(), SW_SHOWNORMAL);
                        }
                    }
                    tray::IDM_TOGGLE_MACRO => {
                        let mut pref = hooks::get_pref_snapshot();
                        pref.macro_enabled = !pref.macro_enabled;
                        hooks::update_pref(&pref);
                        save_config(&pref);
                    }
                    tray::IDM_TOGGLE_SPELL => {
                        let mut pref = hooks::get_pref_snapshot();
                        pref.spell_check_enabled = !pref.spell_check_enabled;
                        hooks::update_pref(&pref);
                        save_config(&pref);
                    }
                    tray::IDM_IM_TELEX => set_input_method_quick(InputMethodId::Telex),
                    tray::IDM_IM_SIMPLE_TELEX => set_input_method_quick(InputMethodId::SimpleTelex),
                    tray::IDM_IM_VNI => set_input_method_quick(InputMethodId::Vni),
                    tray::IDM_IM_VIQR => set_input_method_quick(InputMethodId::Viqr),
                    tray::IDM_IM_MSVI => set_input_method_quick(InputMethodId::MicrosoftVi),
                    tray::IDM_IM_USER => set_input_method_quick(InputMethodId::UserDefined),
                    tray::IDM_CS_UNICODE => set_charset_quick(CharsetId::Unicode as i32),
                    tray::IDM_CS_TCVN3 => set_charset_quick(CharsetId::Tcvn3 as i32),
                    tray::IDM_CS_VNI => set_charset_quick(CharsetId::VniWin as i32),
                    tray::IDM_CS_VIQR => set_charset_quick(CharsetId::Viqr as i32),
                    tray::IDM_CS_CP1258 => set_charset_quick(CharsetId::WinCp1258 as i32),
                    tray::IDM_CS_UNICOMP => set_charset_quick(CharsetId::UnicodeComp as i32),
                    tray::IDM_CS_UTF8 => set_charset_quick(CharsetId::Utf8 as i32),
                    tray::IDM_CS_NCR_DEC => set_charset_quick(CharsetId::NcrDec as i32),
                    tray::IDM_CS_NCR_HEX => set_charset_quick(CharsetId::NcrHex as i32),
                    tray::IDM_CS_CSTRING => set_charset_quick(CharsetId::UnicodeCString as i32),
                    tray::IDM_CS_XUTF8 => set_charset_quick(CharsetId::XUtf8 as i32),
                    tray::IDM_CS_VISCII => set_charset_quick(CharsetId::Viscii as i32),
                    tray::IDM_CS_VPS => set_charset_quick(CharsetId::Vps as i32),
                    tray::IDM_CS_BKHCM2 => set_charset_quick(CharsetId::BkHcm2 as i32),
                    tray::IDM_CS_BKHCM1 => set_charset_quick(CharsetId::BkHcm1 as i32),
                    tray::IDM_CS_VIETWARE_X => set_charset_quick(CharsetId::VietwareX as i32),
                    tray::IDM_CS_VIETWARE_F => set_charset_quick(CharsetId::VietwareF as i32),
                    tray::IDM_EXIT => {
                        unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0) };
                    }
                    _ => {}
                }
                return 0;
            }
            WM_CLOSE => {
                tray::remove_tray_icon(hwnd);
                unsafe { DestroyWindow(hwnd) };
                return 0;
            }
            WM_DESTROY => {
                let pref = hooks::get_pref_snapshot();
                save_config(&pref);
                unsafe { PostQuitMessage(0) };
                return 0;
            }
            _ => {}
        }
        unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
    }

    pub fn run() {
        if let Some(code) = admin::handle_cli_command() {
            std::process::exit(code);
        }

        let icc = INITCOMMONCONTROLSEX {
            dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: 0x0000_FFFF,
        };
        unsafe { InitCommonControlsEx(&icc) };
        theme::init_app_theme();

        let cls = to_wide("NeoUnikey MainWnd");
        let existing = unsafe { FindWindowW(cls.as_ptr(), ptr::null()) };
        if !existing.is_null() {
            let vi = load_config_from_file(&default_config_path())
                .map(|p| p.viet_gui)
                .unwrap_or_else(|_| neounikey::config::UserPref::default().viet_gui);
            let (msg, caption) = if vi {
                (
                    "Một phiên bản NeoUnikey khác đang chạy. Hãy tìm biểu tượng NeoUnikey ở góc dưới bên phải màn hình.",
                    "Cảnh báo",
                )
            } else {
                (
                    "A previous instance of NeoUnikey is already running. Look for NeoUnikey icon at the bottom right of the screen.",
                    "Warning",
                )
            };
            msg_box(ptr::null_mut(), msg, caption, MB_ICONWARNING);
            unsafe {
                BringWindowToTop(existing);
                SetForegroundWindow(existing);
                PostMessageW(existing, WM_COMMAND, tray::IDM_CONFIG, 0);
            }
            return;
        }

        let mut pref = load_config();
        if pref.run_as_admin {
            match admin::try_launch_task_for_current_exe() {
                AdminLaunchOutcome::LaunchedTask => return,
                AdminLaunchOutcome::FallbackToStandard { error } => {
                    pref.run_as_admin = false;
                    let _ = save_config_to_file(&default_config_path(), &pref);
                    if let Some(e) = error {
                        let prefix = if pref.viet_gui {
                            "Không thể cấu hình tác vụ admin trong Task Scheduler. NeoUnikey sẽ chạy ở chế độ thường:"
                        } else {
                            "Failed to configure admin task in Task Scheduler. NeoUnikey will run without admin privileges:"
                        };
                        msg_box(
                            ptr::null_mut(),
                            &format!("{prefix}\n{e}"),
                            "NeoUnikey",
                            MB_ICONWARNING,
                        );
                    }
                }
                AdminLaunchOutcome::Continue => {}
            }
        }

        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(main_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: instance(),
            hIcon: load_app_icon_shared(false),
            hCursor: ptr::null_mut(),
            hbrBackground: ptr::null_mut(),
            lpszMenuName: ptr::null(),
            lpszClassName: cls.as_ptr(),
            hIconSm: load_app_icon_shared(true),
        };
        unsafe { RegisterClassExW(&wc) };

        let title = to_wide(main_window_title(admin::is_elevated()));
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                cls.as_ptr(),
                title.as_ptr(),
                WS_OVERLAPPEDWINDOW,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                0,
                0,
                ptr::null_mut(),
                ptr::null_mut(),
                instance(),
                ptr::null(),
            )
        };
        if hwnd.is_null() {
            return;
        }
        unsafe { ShowWindow(hwnd, SW_HIDE) };

        {
            let (icon_vie, icon_eng) = tray::create_mode_icons();
            let mut ms = main_state().lock().unwrap();
            ms.hwnd = hwnd;
            ms.icon_vie = icon_vie;
            ms.icon_eng = icon_eng;
        }

        hooks::init_engine(hwnd, &pref);
        dialogs::init_dialogs(hwnd);
        dialogs::set_main_handles_theme_broadcasts(true);
        let hook_thread = hooks::start_hooks();
        refresh_tray(pref.vietnamese);

        if pref.show_dlg {
            unsafe { PostMessageW(hwnd, WM_APP_SHOW_CONFIG, 0, 0) };
        } else if pref.sound_on_startup {
            unsafe { MessageBeep(u32::MAX) };
        }

        let mut msg = MSG::default();
        while unsafe { GetMessageW(&mut msg, ptr::null_mut(), 0, 0) } > 0 {
            if !dialogs::is_any_dialog_message(&mut msg) {
                unsafe {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        }

        hooks::stop_hooks();
        let _ = hook_thread.join();

        let ms = main_state().lock().unwrap();
        unsafe {
            if !ms.icon_vie.is_null() {
                DestroyIcon(ms.icon_vie);
            }
            if !ms.icon_eng.is_null() {
                DestroyIcon(ms.icon_eng);
            }
        }
        drop(ms);

        if admin::take_relaunch_via_task() {
            if let Err(e) = admin::run_task() {
                let prefix = if hooks::get_pref_snapshot().viet_gui {
                    "Không thể khởi động NeoUnikey với quyền admin qua Task Scheduler:"
                } else {
                    "Failed to start NeoUnikey as admin via Task Scheduler:"
                };
                msg_box(
                    ptr::null_mut(),
                    &format!("{prefix}\n{e}"),
                    "NeoUnikey",
                    MB_ICONWARNING,
                );
            }
        }
    }
}

fn main() {
    #[cfg(windows)]
    app::run();
    #[cfg(not(windows))]
    eprintln!("NeoUnikey GUI requires Windows; run `cargo test` for the pure-Rust engine.");
}
