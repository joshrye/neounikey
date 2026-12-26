//! Input method definitions, key classification, and `keymap.txt` parser/writer.
//!
//! Mirrors UniKeyNT's `UkInputMethod` (`sub_140014670`..`sub_1400155D0`).

use std::path::Path;

use crate::charsets::{ASCII_ALPHA_SYM, unicode_to_alpha_sym};
use crate::tables::*;

/// Input method identifiers stored in registry value `InputMethod`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum InputMethodId {
    Telex = 0,
    Vni = 1,
    Viqr = 2,
    MicrosoftVi = 3,
    UserDefined = 4,
    SimpleTelex = 5,
}

impl InputMethodId {
    pub fn from_i32(id: i32) -> Option<Self> {
        Some(match id {
            0 => Self::Telex,
            1 => Self::Vni,
            2 => Self::Viqr,
            3 => Self::MicrosoftVi,
            4 => Self::UserDefined,
            5 => Self::SimpleTelex,
            _ => return None,
        })
    }
}

/// Ordered input methods shown in the UI combo box.
pub const INPUT_METHODS: &[(InputMethodId, &str)] = &[
    (InputMethodId::Telex, "Telex"),
    (InputMethodId::SimpleTelex, "Simple Telex"),
    (InputMethodId::Vni, "VNI"),
    (InputMethodId::Viqr, "VIQR"),
    (InputMethodId::MicrosoftVi, "Microsoft"),
    (InputMethodId::UserDefined, "User defined"),
];

/// Event kinds produced by `InputProcessor::classify_key` (0..=19).
pub mod ev {
    pub const ROOF_ALL: i32 = 0;
    pub const ROOF_A: i32 = 1;
    pub const ROOF_E: i32 = 2;
    pub const ROOF_O: i32 = 3;
    pub const HOOK_BOWL: i32 = 4;
    pub const HOOK_UO: i32 = 5;
    pub const HOOK_U: i32 = 6;
    pub const HOOK_O: i32 = 7;
    pub const BOWL: i32 = 8;
    pub const D_MARK: i32 = 9;
    pub const TONE0: i32 = 10;
    pub const TONE5: i32 = 15;
    pub const TELEX_W: i32 = 16;
    pub const MAP_CHAR: i32 = 17;
    pub const ESC_CHAR: i32 = 18;
    pub const NORMAL: i32 = 19;
}

/// Character category returned by `key_category` (matches `dword_1401DBA90`).
pub mod ch_type {
    pub const VN_CHAR: i32 = 0;
    pub const WORD_SEP: i32 = 1;
    pub const NON_VN: i32 = 2;
    pub const BREAK: i32 = 3;
}

/// Parsed single keystroke event passed into `UkEngine` (`UkKeyEvent`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UkKeyEvent {
    pub ev_type: i32,
    pub ch_type: i32,
    pub vn_sym: i32,
    pub key_code: i32,
    pub tone: i32,
    pub active: i32,
}

/// Single key->action binding stored in `keymap.txt`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyMapEntry {
    pub key: u8,
    pub action: i32,
}

const fn build_key_cat_ascii() -> [u8; 256] {
    let mut t = [ch_type::NON_VN as u8; 256];
    let mut i = 0usize;
    while i <= 32 {
        t[i] = ch_type::BREAK as u8;
        i += 1;
    }
    let mut b = b'A' as usize;
    while b <= b'Z' as usize {
        t[b] = ch_type::VN_CHAR as u8;
        b += 1;
    }
    let mut b = b'a' as usize;
    while b <= b'z' as usize {
        t[b] = ch_type::VN_CHAR as u8;
        b += 1;
    }
    let mut k = 0usize;
    while k < LATIN1_TO_VN_SYM.len() {
        t[LATIN1_TO_VN_SYM[k].0 as usize] = ch_type::VN_CHAR as u8;
        k += 1;
    }
    t[b'F' as usize] = ch_type::NON_VN as u8;
    t[b'f' as usize] = ch_type::NON_VN as u8;
    t[b'J' as usize] = ch_type::NON_VN as u8;
    t[b'j' as usize] = ch_type::NON_VN as u8;
    t[b'W' as usize] = ch_type::NON_VN as u8;
    t[b'w' as usize] = ch_type::NON_VN as u8;
    let mut s = 0usize;
    while s < WORD_BREAK_CHARS.len() {
        t[WORD_BREAK_CHARS[s] as usize] = ch_type::WORD_SEP as u8;
        s += 1;
    }
    t
}

const KEY_CAT_ASCII: [u8; 256] = build_key_cat_ascii();

/// Precomputed ASCII key-category table (`dword_1401DBA90`).
#[inline]
pub fn key_category_ascii(b: u8) -> i32 {
    KEY_CAT_ASCII[b as usize] as i32
}

/// Classifies any Unicode code point into `ch_type::*` (matches `sub_140015260`).
#[inline]
pub fn key_category(cp: i32) -> i32 {
    if (cp as u32) <= 255 {
        return KEY_CAT_ASCII[cp as usize] as i32;
    }
    if unicode_to_alpha_sym(cp) == -1 {
        ch_type::NON_VN
    } else {
        ch_type::VN_CHAR
    }
}

/// Active input-method mapping table (256-entry lookup from ASCII byte to `ev::*` or `20+sym`).
#[derive(Clone, Debug)]
pub struct InputProcessor {
    pub method: InputMethodId,
    pub key_map: [i32; 256],
}

const fn build_builtin_keymap(pairs: &[(u8, i32)]) -> [i32; 256] {
    let mut km = [ev::NORMAL; 256];
    let mut i = 0usize;
    while i < pairs.len() {
        let (ch, action) = pairs[i];
        km[ch as usize] = action;
        if action < 20 {
            if ch >= b'a' && ch <= b'z' {
                km[(ch - 32) as usize] = action;
            } else if ch >= b'A' && ch <= b'Z' {
                km[(ch + 32) as usize] = action;
            }
        }
        i += 1;
    }
    km
}

const KEYMAP_TELEX_FULL: [i32; 256] = build_builtin_keymap(KEYMAP_TELEX);
const KEYMAP_SIMPLE_TELEX_FULL: [i32; 256] = build_builtin_keymap(KEYMAP_SIMPLE_TELEX);
const KEYMAP_VNI_FULL: [i32; 256] = build_builtin_keymap(KEYMAP_VNI);
const KEYMAP_VIQR_FULL: [i32; 256] = build_builtin_keymap(KEYMAP_VIQR);
const KEYMAP_MICROSOFT_VI_FULL: [i32; 256] = build_builtin_keymap(KEYMAP_MICROSOFT_VI);

#[inline]
fn builtin_keymap(method: InputMethodId) -> &'static [i32; 256] {
    match method {
        InputMethodId::Telex => &KEYMAP_TELEX_FULL,
        InputMethodId::SimpleTelex => &KEYMAP_SIMPLE_TELEX_FULL,
        InputMethodId::Vni => &KEYMAP_VNI_FULL,
        InputMethodId::Viqr => &KEYMAP_VIQR_FULL,
        InputMethodId::MicrosoftVi => &KEYMAP_MICROSOFT_VI_FULL,
        InputMethodId::UserDefined => &KEYMAP_TELEX_FULL,
    }
}

impl Default for InputProcessor {
    fn default() -> Self {
        Self::new(InputMethodId::Telex)
    }
}

impl InputProcessor {
    pub fn new(method: InputMethodId) -> Self {
        Self {
            method,
            key_map: *builtin_keymap(method),
        }
    }

    pub fn set_method(&mut self, method: InputMethodId) {
        self.method = method;
        self.key_map = *builtin_keymap(method);
    }

    pub fn load_pairs(&mut self, pairs: &[(u8, i32)]) {
        self.key_map = [ev::NORMAL; 256];
        for &(ch, action) in pairs {
            self.key_map[ch as usize] = action;
            if action < 20 {
                let c = ch as char;
                if c.is_ascii_lowercase() {
                    self.key_map[c.to_ascii_uppercase() as usize] = action;
                } else if c.is_ascii_uppercase() {
                    self.key_map[c.to_ascii_lowercase() as usize] = action;
                }
            }
        }
    }

    pub fn set_user_defined(&mut self, entries: &[KeyMapEntry]) {
        self.method = InputMethodId::UserDefined;
        self.key_map = [ev::NORMAL; 256];
        for e in entries {
            self.key_map[e.key as usize] = e.action;
            if e.action < 20 {
                self.key_map[(e.key as char).to_ascii_lowercase() as usize] = e.action;
            }
        }
    }

    /// Maps an input character into a `UkKeyEvent` (matches `sub_140015360`).
    #[inline]
    pub fn key_event(&self, ch: i32) -> UkKeyEvent {
        let mut e = UkKeyEvent {
            ev_type: ev::NORMAL,
            ch_type: ch_type::VN_CHAR,
            vn_sym: -1,
            key_code: ch,
            tone: 0,
            active: 1,
        };
        if (ch as u32) <= 255 {
            e.ch_type = KEY_CAT_ASCII[ch as usize] as i32;
            let mapped = self.key_map[ch as usize];
            e.ev_type = mapped;
            if (ev::TONE0..=ev::TONE5).contains(&mapped) {
                e.tone = mapped - ev::TONE0;
            } else if mapped >= 20 {
                e.ev_type = ev::MAP_CHAR;
                e.ch_type = ch_type::VN_CHAR;
                e.vn_sym = mapped - 20;
                return e;
            }
            e.vn_sym = ASCII_ALPHA_SYM[(ch as u8) as usize] as i32;
        } else {
            e.vn_sym = unicode_to_alpha_sym(ch);
            e.ch_type = if e.vn_sym == -1 {
                ch_type::NON_VN
            } else {
                ch_type::VN_CHAR
            };
        }
        e
    }

    /// Creates a raw (unmapped) `UkKeyEvent` for non-transformed replay (matches `sub_140015440`).
    #[inline]
    pub fn key_event_raw(&self, ch: i32) -> UkKeyEvent {
        let vn_sym = unicode_to_alpha_sym(ch);
        let ch_type = if (ch as u32) <= 255 {
            KEY_CAT_ASCII[ch as usize] as i32
        } else if vn_sym == -1 {
            ch_type::NON_VN
        } else {
            ch_type::VN_CHAR
        };
        UkKeyEvent {
            ev_type: ev::NORMAL,
            ch_type,
            vn_sym,
            key_code: ch,
            tone: 0,
            active: 1,
        }
    }
}

/// Parses a UniKey `keymap.txt` file into `Vec<KeyMapEntry>` (matches `sub_140014780`).
pub fn load_keymap_file(path: &Path) -> Result<Vec<KeyMapEntry>, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("Failed to open file {}: {e}", path.display()))?;
    Ok(parse_keymap_str(&text))
}

/// Parses keymap text content (handles CRLF, LF, `;` comments, and duplicate keys).
pub fn parse_keymap_str(text: &str) -> Vec<KeyMapEntry> {
    let mut entries = Vec::new();
    let mut seen = [false; 256];
    for raw_line in text.lines() {
        let line = raw_line.split(';').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let key_str = k.trim();
        let cmd_str = v.trim();
        if key_str.len() != 1 || cmd_str.is_empty() {
            continue;
        }
        let key_byte = key_str.as_bytes()[0];
        let Some(cmd) = KEY_COMMANDS.iter().find(|c| c.name == cmd_str) else {
            continue;
        };
        if seen[key_byte as usize] {
            continue;
        }
        seen[key_byte as usize] = true;
        let stored_key = if cmd.code < 20 {
            let upper = (key_byte as char).to_ascii_uppercase() as u8;
            seen[upper as usize] = true;
            upper
        } else {
            key_byte
        };
        entries.push(KeyMapEntry {
            key: stored_key,
            action: cmd.code,
        });
    }
    entries
}

/// Saves entries in standard UniKey `keymap.txt` format (matches `sub_140014AF0`).
pub fn save_keymap_file(path: &Path, entries: &[KeyMapEntry]) -> Result<(), String> {
    let mut out = String::from(
        "; This is UniKey user-defined key mapping file, generated from UniKey (Windows)\r\n\r\n",
    );
    for e in entries {
        if let Some(cmd) = KEY_COMMANDS.iter().find(|c| c.code == e.action) {
            out.push(e.key as char);
            out.push_str(" = ");
            out.push_str(cmd.name);
            out.push_str("\r\n");
        }
    }
    std::fs::write(path, out).map_err(|e| format!("Failed to save file {}: {e}", path.display()))
}

/// Returns the built-in keymap entries for a given method (used by the KeyMap dialog).
pub fn builtin_keymap_entries(method: InputMethodId) -> Vec<KeyMapEntry> {
    let pairs = match method {
        InputMethodId::Telex => KEYMAP_TELEX,
        InputMethodId::SimpleTelex => KEYMAP_SIMPLE_TELEX,
        InputMethodId::Vni => KEYMAP_VNI,
        InputMethodId::Viqr => KEYMAP_VIQR,
        InputMethodId::MicrosoftVi => KEYMAP_MICROSOFT_VI,
        InputMethodId::UserDefined => &[],
    };
    pairs
        .iter()
        .map(|&(key, action)| KeyMapEntry { key, action })
        .collect()
}
