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

/// Configurable E/V switching hotkey (`Ctrl`/`Shift`/`Alt`/`Win` + optional key).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SwitchHotkey {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub win: bool,
    /// Win32 virtual-key code (`0` = modifier-only combination, e.g. `Ctrl+Shift`).
    pub key_vk: u32,
}

impl Default for SwitchHotkey {
    fn default() -> Self {
        Self {
            ctrl: true,
            shift: true,
            alt: false,
            win: false,
            key_vk: 0,
        }
    }
}

impl SwitchHotkey {
    pub fn is_modifier_vk(vk: i32) -> bool {
        matches!(
            vk,
            0x10 | 0x11 | 0x12 | 0x5B | 0x5C | 0xA0 | 0xA1 | 0xA2 | 0xA3 | 0xA4 | 0xA5
        )
    }

    pub fn is_active(&self) -> bool {
        self.ctrl || self.shift || self.alt || self.win
    }

    pub fn matches_mods(&self, mods: Modifiers) -> bool {
        self.ctrl == mods.ctrl
            && self.shift == mods.shift
            && self.alt == mods.alt
            && self.win == mods.win
    }

    pub fn contains_modifier_vk(&self, vk: i32) -> bool {
        match vk {
            0x11 | 0xA2 | 0xA3 => self.ctrl,
            0x10 | 0xA0 | 0xA1 => self.shift,
            0x12 | 0xA4 | 0xA5 => self.alt,
            0x5B | 0x5C => self.win,
            _ => false,
        }
    }

    pub fn to_dword(self) -> u32 {
        let mut bits = 0u32;
        if self.ctrl {
            bits |= 0x01;
        }
        if self.shift {
            bits |= 0x02;
        }
        if self.alt {
            bits |= 0x04;
        }
        if self.win {
            bits |= 0x08;
        }
        bits | ((self.key_vk & 0xFF) << 8)
    }

    pub fn from_dword(v: u32) -> Self {
        let mut hk = Self {
            ctrl: (v & 0x01) != 0,
            shift: (v & 0x02) != 0,
            alt: (v & 0x04) != 0,
            win: (v & 0x08) != 0,
            key_vk: (v >> 8) & 0xFF,
        };
        hk.validate();
        hk
    }

    pub fn validate(&mut self) {
        if self.key_vk > 0xFE || self.key_vk == 0xE7 || Self::is_modifier_vk(self.key_vk as i32) {
            self.key_vk = 0;
        }
    }

    pub fn vk_to_label(vk: u32) -> String {
        match vk {
            0 => String::new(),
            0x30..=0x39 | 0x41..=0x5A => ((vk as u8) as char).to_string(),
            0x70..=0x87 => format!("F{}", vk - 0x70 + 1),
            0x60..=0x69 => format!("Num {}", vk - 0x60),
            0x08 => "Backspace".into(),
            0x09 => "Tab".into(),
            0x0D => "Enter".into(),
            0x13 => "Pause".into(),
            0x14 => "CapsLock".into(),
            0x1B => "Esc".into(),
            0x20 => "Space".into(),
            0x21 => "PageUp".into(),
            0x22 => "PageDown".into(),
            0x23 => "End".into(),
            0x24 => "Home".into(),
            0x25 => "Left".into(),
            0x26 => "Up".into(),
            0x27 => "Right".into(),
            0x28 => "Down".into(),
            0x2C => "PrtSc".into(),
            0x2D => "Insert".into(),
            0x2E => "Delete".into(),
            0x6A => "Num *".into(),
            0x6B => "Num +".into(),
            0x6D => "Num -".into(),
            0x6E => "Num .".into(),
            0x6F => "Num /".into(),
            0x90 => "NumLock".into(),
            0x91 => "Scroll".into(),
            0xBA => ";".into(),
            0xBB => "=".into(),
            0xBC => ",".into(),
            0xBD => "-".into(),
            0xBE => ".".into(),
            0xBF => "/".into(),
            0xC0 => "`".into(),
            0xDB => "[".into(),
            0xDC => "\\".into(),
            0xDD => "]".into(),
            0xDE => "'".into(),
            _ => format!("0x{vk:02X}"),
        }
    }

    pub fn format(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        if self.ctrl {
            parts.push("Ctrl".into());
        }
        if self.shift {
            parts.push("Shift".into());
        }
        if self.alt {
            parts.push("Alt".into());
        }
        if self.win {
            parts.push("Win".into());
        }
        if self.key_vk != 0 {
            parts.push(Self::vk_to_label(self.key_vk));
        }
        if parts.is_empty() {
            "(None)".into()
        } else {
            parts.join("+")
        }
    }
}

/// Snapshot of held modifier keys (including the current key event).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub win: bool,
}

/// Result produced by `HotkeyTracker::on_key`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HotkeyAction {
    pub trigger: bool,
    pub swallow: bool,
}

/// Stateful matcher for configurable modifier-only and modifier+key hotkeys.
#[derive(Clone, Copy, Debug, Default)]
pub struct HotkeyTracker {
    armed: bool,
    key_down_swallow: bool,
}

impl HotkeyTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        self.armed = false;
        self.key_down_swallow = false;
    }

    pub fn on_key(
        &mut self,
        hk: SwitchHotkey,
        vk: i32,
        is_up: bool,
        mods: Modifiers,
    ) -> HotkeyAction {
        if !hk.is_active() {
            self.reset();
            return HotkeyAction::default();
        }
        if hk.key_vk == 0 {
            self.key_down_swallow = false;
            if !is_up {
                if SwitchHotkey::is_modifier_vk(vk) && hk.matches_mods(mods) {
                    self.armed = true;
                } else {
                    self.armed = false;
                }
                return HotkeyAction::default();
            }
            if self.armed && SwitchHotkey::is_modifier_vk(vk) && hk.contains_modifier_vk(vk) {
                self.armed = false;
                return HotkeyAction {
                    trigger: true,
                    swallow: false,
                };
            }
            HotkeyAction::default()
        } else {
            self.armed = false;
            if vk == hk.key_vk as i32 {
                if !is_up {
                    if self.key_down_swallow {
                        return HotkeyAction {
                            trigger: false,
                            swallow: true,
                        };
                    }
                    if hk.matches_mods(mods) {
                        self.key_down_swallow = true;
                        return HotkeyAction {
                            trigger: true,
                            swallow: true,
                        };
                    }
                } else if self.key_down_swallow {
                    self.key_down_swallow = false;
                    return HotkeyAction {
                        trigger: false,
                        swallow: true,
                    };
                }
            }
            HotkeyAction::default()
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserPref {
    pub show_dlg: bool,
    pub vietnamese: bool,
    pub code_table: i32,
    pub switch_hotkey: SwitchHotkey,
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
    pub auto_start: bool,
    pub run_as_admin: bool,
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
            switch_hotkey: SwitchHotkey::default(),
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
            auto_start: false,
            run_as_admin: false,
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
        self.switch_hotkey.validate();
        if InputMethodId::from_i32(self.input_method).is_none() {
            self.input_method = InputMethodId::Telex as i32;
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
    pref.switch_hotkey = reg::read_dword(hkey, "SwitchHotkey")
        .map(SwitchHotkey::from_dword)
        .unwrap_or(pref.switch_hotkey);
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
    pref.run_as_admin = reg::read_dword(hkey, "RunAsAdmin").map(|v| v != 0).unwrap_or(pref.run_as_admin);
    let saved_auto_start = reg::read_dword(hkey, "AutoStart").map(|v| v != 0);
    reg::close_key(hkey);
    pref.auto_start = if pref.run_as_admin {
        saved_auto_start.unwrap_or(false)
    } else {
        is_autostart_enabled()
    };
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
    reg::write_dword(hkey, "SwitchHotkey", pref.switch_hotkey.to_dword());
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
    reg::write_dword(hkey, "RunAsAdmin", u32::from(pref.run_as_admin));
    reg::write_dword(hkey, "AutoStart", u32::from(pref.auto_start));
    reg::close_key(hkey);
    set_autostart(pref.auto_start && !pref.run_as_admin);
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
