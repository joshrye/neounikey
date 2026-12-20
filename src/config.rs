//! User preferences persisted to `HKCU\Software\PkLong\UniKey` and Run autostart.
//!
//! Field defaults and registry value names match UniKeyNT 4.6 RC2 (`0x140011A70`,
//! `0x140012140`, `0x140012220`).

use std::path::PathBuf;

use crate::charsets::CharsetId;
use crate::input_method::InputMethodId;

pub const REG_SUBKEY: &str = r"Software\PkLong\UniKey";
pub const RUN_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
pub const RUN_VALUE_NAME: &str = "UniKey";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserPref {
    pub show_dlg: bool,
    pub vietnamese: bool,
    pub code_table: i32,
    pub switch_key: i32, // 0 = Ctrl+Shift, 1 = Alt+Z
    pub input_method: i32,
    pub free_marking: bool,
    pub modern_style: bool,
    pub viet_gui: bool,
    pub in_conv_charset: i32,
    pub out_conv_charset: i32,
    pub clipboard_convert: bool,
    pub macro_enabled: bool,
    pub use_unicode_clipboard: bool,
    pub always_macro: bool,
    pub use_ime: bool,
    pub spell_check_enabled: bool,
    pub auto_non_vn_restore: bool,
    pub auto_update: bool,
    pub notification: bool,
    pub auto_upcase_macro: bool,
    pub sound_on_switch: bool,
    pub per_app_mode: bool,
    pub macro_path: String,
    pub auto_start: bool,
    // Toolkit transient flags
    pub conv_to_upper: bool,
    pub conv_to_lower: bool,
    pub conv_remove_tone: bool,
    pub conv_no_rich_text: bool,
    pub conv_min_font_set: bool,
}

impl Default for UserPref {
    fn default() -> Self {
        Self {
            show_dlg: true,
            vietnamese: true,
            code_table: CharsetId::Unicode as i32,
            switch_key: 0,
            input_method: InputMethodId::Telex as i32,
            free_marking: true,
            modern_style: false,
            viet_gui: true,
            in_conv_charset: 0,
            out_conv_charset: 1,
            clipboard_convert: true,
            macro_enabled: false,
            use_unicode_clipboard: false,
            always_macro: false,
            use_ime: false,
            spell_check_enabled: true,
            auto_non_vn_restore: true,
            auto_update: true,
            notification: false,
            auto_upcase_macro: true,
            sound_on_switch: true,
            per_app_mode: false,
            macro_path: default_macro_path().to_string_lossy().into_owned(),
            auto_start: false,
            conv_to_upper: false,
            conv_to_lower: false,
            conv_remove_tone: false,
            conv_no_rich_text: false,
            conv_min_font_set: false,
        }
    }
}

impl UserPref {
    pub fn validate(&mut self) {
        if !CharsetId::is_valid_typing_charset(self.code_table) {
            self.code_table = CharsetId::Unicode as i32;
        }
        if self.switch_key < 0 || self.switch_key >= 2 {
            self.switch_key = 0;
        }
        if InputMethodId::from_i32(self.input_method).is_none() {
            self.input_method = InputMethodId::Telex as i32;
        }
        if self.macro_path.is_empty() {
            self.macro_path = default_macro_path().to_string_lossy().into_owned();
        }
    }
}

pub fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn default_macro_path() -> PathBuf {
    exe_dir().join("ukmacro.txt")
}

pub fn default_keymap_path() -> PathBuf {
    exe_dir().join("keymap.txt")
}

pub fn default_process_state_path() -> PathBuf {
    exe_dir().join("uk_process_state.txt")
}

#[cfg(windows)]
pub fn load_from_registry() -> UserPref {
    use crate::win32::reg;
    let mut pref = UserPref::default();
    let Some(hkey) = reg::open_read(REG_SUBKEY) else {
        pref.auto_start = is_autostart_enabled();
        return pref;
    };
    pref.show_dlg = reg::read_dword(hkey, "ShowDlg").map(|v| v != 0).unwrap_or(pref.show_dlg);
    pref.vietnamese = reg::read_dword(hkey, "Vietnamese").map(|v| v != 0).unwrap_or(pref.vietnamese);
    pref.code_table = reg::read_dword(hkey, "CodeTable").map(|v| v as i32).unwrap_or(pref.code_table);
    pref.switch_key = reg::read_dword(hkey, "SwitchKey").map(|v| v as i32).unwrap_or(pref.switch_key);
    pref.input_method = reg::read_dword(hkey, "InputMethod").map(|v| v as i32).unwrap_or(pref.input_method);
    pref.free_marking = reg::read_dword(hkey, "FreeMarking").map(|v| v != 0).unwrap_or(pref.free_marking);
    pref.modern_style = reg::read_dword(hkey, "ModernStyle").map(|v| v != 0).unwrap_or(pref.modern_style);
    pref.viet_gui = reg::read_dword(hkey, "VietGUI").map(|v| v != 0).unwrap_or(pref.viet_gui);
    pref.in_conv_charset = reg::read_dword(hkey, "InConvCharset").map(|v| v as i32).unwrap_or(pref.in_conv_charset);
    pref.out_conv_charset = reg::read_dword(hkey, "OutConvCharset").map(|v| v as i32).unwrap_or(pref.out_conv_charset);
    pref.clipboard_convert = reg::read_dword(hkey, "ClipboardConvert").map(|v| v != 0).unwrap_or(pref.clipboard_convert);
    pref.macro_enabled = reg::read_dword(hkey, "MacroEnabled").map(|v| v != 0).unwrap_or(pref.macro_enabled);
    pref.use_unicode_clipboard = reg::read_dword(hkey, "UseUnicodeClipboard").map(|v| v != 0).unwrap_or(pref.use_unicode_clipboard);
    pref.always_macro = reg::read_dword(hkey, "AlwaysMacro").map(|v| v != 0).unwrap_or(pref.always_macro);
    pref.use_ime = reg::read_dword(hkey, "UseIME").map(|v| v != 0).unwrap_or(pref.use_ime);
    pref.spell_check_enabled = reg::read_dword(hkey, "SpellCheckEnabled").map(|v| v != 0).unwrap_or(pref.spell_check_enabled);
    pref.auto_non_vn_restore = reg::read_dword(hkey, "AutoNonVnRestore").map(|v| v != 0).unwrap_or(pref.auto_non_vn_restore);
    pref.auto_update = reg::read_dword(hkey, "AutoUpdate").map(|v| v != 0).unwrap_or(pref.auto_update);
    pref.notification = reg::read_dword(hkey, "Notification").map(|v| v != 0).unwrap_or(pref.notification);
    pref.auto_upcase_macro = reg::read_dword(hkey, "AutoUpcaseMacro").map(|v| v != 0).unwrap_or(pref.auto_upcase_macro);
    pref.sound_on_switch = reg::read_dword(hkey, "SoundOnSwitch").map(|v| v != 0).unwrap_or(pref.sound_on_switch);
    pref.per_app_mode = reg::read_dword(hkey, "PerAppMode").map(|v| v != 0).unwrap_or(pref.per_app_mode);
    if let Some(s) = reg::read_string(hkey, "MacroPath") {
        if !s.is_empty() {
            pref.macro_path = s;
        }
    }
    reg::close_key(hkey);
    pref.auto_start = is_autostart_enabled();
    pref.validate();
    pref
}

#[cfg(windows)]
pub fn save_to_registry(pref: &UserPref) -> bool {
    use crate::win32::reg;
    let Some(hkey) = reg::create_write(REG_SUBKEY) else {
        return false;
    };
    reg::write_dword(hkey, "ShowDlg", u32::from(pref.show_dlg));
    reg::write_dword(hkey, "Vietnamese", u32::from(pref.vietnamese));
    reg::write_dword(hkey, "CodeTable", pref.code_table as u32);
    reg::write_dword(hkey, "SwitchKey", pref.switch_key as u32);
    reg::write_dword(hkey, "InputMethod", pref.input_method as u32);
    reg::write_dword(hkey, "FreeMarking", u32::from(pref.free_marking));
    reg::write_dword(hkey, "ModernStyle", u32::from(pref.modern_style));
    reg::write_dword(hkey, "VietGUI", u32::from(pref.viet_gui));
    reg::write_dword(hkey, "InConvCharset", pref.in_conv_charset as u32);
    reg::write_dword(hkey, "OutConvCharset", pref.out_conv_charset as u32);
    reg::write_dword(hkey, "ClipboardConvert", u32::from(pref.clipboard_convert));
    reg::write_dword(hkey, "MacroEnabled", u32::from(pref.macro_enabled));
    reg::write_dword(hkey, "AutoNonVnRestore", u32::from(pref.auto_non_vn_restore));
    reg::write_dword(hkey, "UseUnicodeClipboard", u32::from(pref.use_unicode_clipboard));
    reg::write_dword(hkey, "AlwaysMacro", u32::from(pref.always_macro));
    reg::write_dword(hkey, "UseIME", u32::from(pref.use_ime));
    reg::write_dword(hkey, "SpellCheckEnabled", u32::from(pref.spell_check_enabled));
    reg::write_dword(hkey, "AutoUpdate", u32::from(pref.auto_update));
    reg::write_dword(hkey, "Notification", u32::from(pref.notification));
    reg::write_dword(hkey, "AutoUpcaseMacro", u32::from(pref.auto_upcase_macro));
    reg::write_dword(hkey, "SoundOnSwitch", u32::from(pref.sound_on_switch));
    reg::write_dword(hkey, "PerAppMode", u32::from(pref.per_app_mode));
    reg::write_string(hkey, "MacroPath", &pref.macro_path);
    reg::close_key(hkey);
    set_autostart(pref.auto_start);
    true
}

#[cfg(windows)]
pub fn is_autostart_enabled() -> bool {
    use crate::win32::reg;
    let Some(hkey) = reg::open_read(RUN_SUBKEY) else {
        return false;
    };
    let exists = reg::read_string(hkey, RUN_VALUE_NAME).is_some();
    reg::close_key(hkey);
    exists
}

#[cfg(windows)]
pub fn set_autostart(enabled: bool) {
    use crate::win32::reg;
    let Some(hkey) = reg::create_write(RUN_SUBKEY) else {
        return;
    };
    if enabled {
        if let Ok(exe) = std::env::current_exe() {
            reg::write_string(hkey, RUN_VALUE_NAME, &exe.to_string_lossy());
        }
    } else {
        reg::delete_value(hkey, RUN_VALUE_NAME);
    }
    reg::close_key(hkey);
}

#[cfg(not(windows))]
pub fn load_from_registry() -> UserPref {
    UserPref::default()
}

#[cfg(not(windows))]
pub fn save_to_registry(_pref: &UserPref) -> bool {
    false
}
