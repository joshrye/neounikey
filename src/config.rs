//! User preferences persisted to `config.ini` next to the executable, plus Windows Run autostart.
//!
//! Field defaults and key names match UniKeyNT 4.6 RC2 (`0x140011A70`,
//! `0x140012140`, `0x140012220`).

use std::path::{Path, PathBuf};

use crate::charsets::CharsetId;
use crate::input_method::InputMethodId;
use crate::tables::AUTOCOMPLETE_QUIRK_APPS;

pub const CONFIG_FILE_NAME: &str = "config.ini";
const CONFIG_SECTION: &str = "NeoUnikey";
pub const RUN_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
pub const RUN_VALUE_NAME: &str = "NeoUnikey";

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

pub fn default_quirk_processes() -> Vec<String> {
    AUTOCOMPLETE_QUIRK_APPS
        .iter()
        .map(|&s| s.to_string())
        .collect()
}

pub fn normalize_quirk_process(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_matches('"').trim();
    if trimmed.is_empty() || trimmed.contains(['\r', '\n']) {
        return None;
    }
    let base = trimmed
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(trimmed)
        .trim();
    if base.is_empty() || base.contains(',') {
        None
    } else {
        Some(base.to_ascii_uppercase())
    }
}

pub fn normalize_quirk_processes<I, S>(items: I) -> Vec<String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut out: Vec<String> = Vec::new();
    for item in items {
        if let Some(norm) = normalize_quirk_process(item.as_ref()) {
            if !out.iter().any(|existing| existing == &norm) {
                out.push(norm);
            }
        }
    }
    out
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
    pub spell_check_enabled: bool,
    pub auto_non_vn_restore: bool,
    pub notification: bool,
    pub notification_on_convert: bool,
    pub auto_upcase_macro: bool,
    pub sound_on_switch: bool,
    pub sound_on_convert: bool,
    pub sound_on_startup: bool,
    pub per_app_mode: bool,
    pub auto_start: bool,
    pub run_as_admin: bool,
    pub dialog_expanded: bool,
    pub quirk_processes: Vec<String>,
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
            spell_check_enabled: true,
            auto_non_vn_restore: true,
            notification: false,
            notification_on_convert: false,
            auto_upcase_macro: true,
            sound_on_switch: true,
            sound_on_convert: true,
            sound_on_startup: true,
            per_app_mode: false,
            auto_start: false,
            run_as_admin: true,
            dialog_expanded: false,
            quirk_processes: default_quirk_processes(),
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
        self.quirk_processes = normalize_quirk_processes(&self.quirk_processes);
    }

    pub fn to_ini(&self) -> String {
        let b = |v: bool| u8::from(v);
        let quirks = normalize_quirk_processes(&self.quirk_processes).join(",");
        format!(
            "[{CONFIG_SECTION}]\r\n\
             ShowDlg={}\r\n\
             Vietnamese={}\r\n\
             CodeTable={}\r\n\
             SwitchHotkey={}\r\n\
             InputMethod={}\r\n\
             FreeMarking={}\r\n\
             ModernStyle={}\r\n\
             VietGUI={}\r\n\
             InConvCharset={}\r\n\
             OutConvCharset={}\r\n\
             ClipboardConvert={}\r\n\
             MacroEnabled={}\r\n\
             UseUnicodeClipboard={}\r\n\
             AlwaysMacro={}\r\n\
             SpellCheckEnabled={}\r\n\
             AutoNonVnRestore={}\r\n\
             Notification={}\r\n\
             NotificationOnConvert={}\r\n\
             AutoUpcaseMacro={}\r\n\
             SoundOnSwitch={}\r\n\
             SoundOnConvert={}\r\n\
             SoundOnStartup={}\r\n\
             PerAppMode={}\r\n\
             RunAsAdmin={}\r\n\
             AutoStart={}\r\n\
             DialogExpanded={}\r\n\
             QuirkProcesses={quirks}\r\n",
            b(self.show_dlg),
            b(self.vietnamese),
            self.code_table,
            self.switch_hotkey.to_dword(),
            self.input_method,
            b(self.free_marking),
            b(self.modern_style),
            b(self.viet_gui),
            self.in_conv_charset,
            self.out_conv_charset,
            b(self.clipboard_convert),
            b(self.macro_enabled),
            b(self.use_unicode_clipboard),
            b(self.always_macro),
            b(self.spell_check_enabled),
            b(self.auto_non_vn_restore),
            b(self.notification),
            b(self.notification_on_convert),
            b(self.auto_upcase_macro),
            b(self.sound_on_switch),
            b(self.sound_on_convert),
            b(self.sound_on_startup),
            b(self.per_app_mode),
            b(self.run_as_admin),
            b(self.auto_start),
            b(self.dialog_expanded),
        )
    }

    pub fn from_ini(text: &str) -> Self {
        let mut pref = Self::default();
        let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
        let mut in_section = true;
        for raw_line in text.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                let sec = line[1..line.len() - 1].trim();
                in_section = sec.eq_ignore_ascii_case(CONFIG_SECTION);
                continue;
            }
            if !in_section {
                continue;
            }
            let Some((key, val)) = line.split_once('=') else {
                continue;
            };
            let key = key.trim().to_ascii_lowercase();
            let val = val.trim();
            match key.as_str() {
                "showdlg" => {
                    if let Some(v) = parse_ini_bool(val) {
                        pref.show_dlg = v;
                    }
                }
                "vietnamese" => {
                    if let Some(v) = parse_ini_bool(val) {
                        pref.vietnamese = v;
                    }
                }
                "codetable" => {
                    if let Some(v) = parse_ini_i32(val) {
                        pref.code_table = v;
                    }
                }
                "switchhotkey" => {
                    if let Some(v) = parse_ini_u32(val) {
                        pref.switch_hotkey = SwitchHotkey::from_dword(v);
                    }
                }
                "inputmethod" => {
                    if let Some(v) = parse_ini_i32(val) {
                        pref.input_method = v;
                    }
                }
                "freemarking" => {
                    if let Some(v) = parse_ini_bool(val) {
                        pref.free_marking = v;
                    }
                }
                "modernstyle" => {
                    if let Some(v) = parse_ini_bool(val) {
                        pref.modern_style = v;
                    }
                }
                "vietgui" => {
                    if let Some(v) = parse_ini_bool(val) {
                        pref.viet_gui = v;
                    }
                }
                "inconvcharset" => {
                    if let Some(v) = parse_ini_i32(val) {
                        pref.in_conv_charset = v;
                    }
                }
                "outconvcharset" => {
                    if let Some(v) = parse_ini_i32(val) {
                        pref.out_conv_charset = v;
                    }
                }
                "clipboardconvert" => {
                    if let Some(v) = parse_ini_bool(val) {
                        pref.clipboard_convert = v;
                    }
                }
                "macroenabled" => {
                    if let Some(v) = parse_ini_bool(val) {
                        pref.macro_enabled = v;
                    }
                }
                "useunicodeclipboard" => {
                    if let Some(v) = parse_ini_bool(val) {
                        pref.use_unicode_clipboard = v;
                    }
                }
                "alwaysmacro" => {
                    if let Some(v) = parse_ini_bool(val) {
                        pref.always_macro = v;
                    }
                }
                "spellcheckenabled" => {
                    if let Some(v) = parse_ini_bool(val) {
                        pref.spell_check_enabled = v;
                    }
                }
                "autononvnrestore" => {
                    if let Some(v) = parse_ini_bool(val) {
                        pref.auto_non_vn_restore = v;
                    }
                }
                "notification" => {
                    if let Some(v) = parse_ini_bool(val) {
                        pref.notification = v;
                    }
                }
                "notificationonconvert" => {
                    if let Some(v) = parse_ini_bool(val) {
                        pref.notification_on_convert = v;
                    }
                }
                "autoupcasemacro" => {
                    if let Some(v) = parse_ini_bool(val) {
                        pref.auto_upcase_macro = v;
                    }
                }
                "soundonswitch" => {
                    if let Some(v) = parse_ini_bool(val) {
                        pref.sound_on_switch = v;
                    }
                }
                "soundonconvert" => {
                    if let Some(v) = parse_ini_bool(val) {
                        pref.sound_on_convert = v;
                    }
                }
                "soundonstartup" => {
                    if let Some(v) = parse_ini_bool(val) {
                        pref.sound_on_startup = v;
                    }
                }
                "perappmode" => {
                    if let Some(v) = parse_ini_bool(val) {
                        pref.per_app_mode = v;
                    }
                }
                "runasadmin" => {
                    if let Some(v) = parse_ini_bool(val) {
                        pref.run_as_admin = v;
                    }
                }
                "autostart" => {
                    if let Some(v) = parse_ini_bool(val) {
                        pref.auto_start = v;
                    }
                }
                "dialogexpanded" => {
                    if let Some(v) = parse_ini_bool(val) {
                        pref.dialog_expanded = v;
                    }
                }
                "quirkprocesses" => {
                    pref.quirk_processes = normalize_quirk_processes(val.split(','));
                }
                _ => {}
            }
        }
        pref.validate();
        pref
    }
}

fn parse_ini_bool(s: &str) -> Option<bool> {
    match s.to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

fn parse_ini_i32(s: &str) -> Option<i32> {
    s.parse::<i32>().ok()
}

fn parse_ini_u32(s: &str) -> Option<u32> {
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u32::from_str_radix(hex, 16).ok()
    } else {
        s.parse::<u32>().ok()
    }
}

pub fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn default_config_path() -> PathBuf {
    exe_dir().join(CONFIG_FILE_NAME)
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

pub fn load_config_from_file(path: &Path) -> Result<UserPref, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("Failed to read config file {}: {e}", path.display()))?;
    Ok(UserPref::from_ini(&text))
}

pub fn save_config_to_file(path: &Path, pref: &UserPref) -> Result<(), String> {
    let content = pref.to_ini();
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy())
        .unwrap_or_default();
    let tmp_path = path.with_file_name(format!("{file_name}.{}.tmp", std::process::id()));
    std::fs::write(&tmp_path, content)
        .map_err(|e| format!("Failed to write temp config file {}: {e}", tmp_path.display()))?;
    std::fs::rename(&tmp_path, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp_path);
        format!("Failed to save config file {}: {e}", path.display())
    })
}

#[cfg(windows)]
pub fn load_config() -> UserPref {
    let mut pref = load_config_from_file(&default_config_path()).unwrap_or_default();
    pref.auto_start = is_autostart_enabled();
    pref.validate();
    pref
}

#[cfg(windows)]
pub fn save_config(pref: &UserPref) -> bool {
    if save_config_to_file(&default_config_path(), pref).is_err() {
        return false;
    }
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
pub fn load_config() -> UserPref {
    load_config_from_file(&default_config_path()).unwrap_or_default()
}

#[cfg(not(windows))]
pub fn save_config(pref: &UserPref) -> bool {
    save_config_to_file(&default_config_path(), pref).is_ok()
}
