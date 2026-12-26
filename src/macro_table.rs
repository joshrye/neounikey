//! Macro table management (`ukmacro.txt`, Unicode UTF-8).
//!
//! - Header: `;DO NOT DELETE THIS LINE*** version=1 ***`
//! - Lines: `<key>:<replacement>` (UTF-8, optional BOM on load)
//! - Case-insensitive sorting and binary-search lookup on internal `u32` symbol sequences.
//! - Auto-upcase matching (`vn` -> `việt nam`, `Vn` -> `Việt nam`, `VN` -> `VIỆT NAM`).

use std::cmp::Ordering;
use std::path::Path;

use crate::charsets::{
    CharsetId, decode_to_internal, encode_internal_slice, internal_to_lower, internal_to_upper,
};

const MAX_MACROS: usize = 0x2000;
const MAX_MACRO_KEY_LEN: usize = 15;
const MACRO_FILE_HEADER: &str = ";DO NOT DELETE THIS LINE*** version=1 ***\n";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MacroItem {
    pub key: Vec<u32>,
    pub value: Vec<u32>,
}

#[derive(Clone, Debug, Default)]
pub struct MacroTable {
    items: Vec<MacroItem>,
    /// Bit `len` is set when at least one macro key has length `len` (1..=15).
    len_mask: u16,
    /// True if any macro key contains a word separator (`ch_type::WORD_SEP`).
    has_sep_key: bool,
    /// Open-addressed hash table: 0 = empty, else `(tag48 << 16) | (item_idx + 1)`.
    index: Vec<u64>,
    index_mask: usize,
}

#[inline]
fn hash_key_ci(key: &[u32]) -> u64 {
    let mut h: u64 = 0x9e37_79b9_7f4a_7c15 ^ (key.len() as u64);
    for &c in key {
        let lc = internal_to_lower(c) as u64;
        h = (h.rotate_left(5) ^ lc).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
    h ^= h >> 32;
    h = h.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    h ^ (h >> 29)
}

#[inline]
fn eq_ci(a: &[u32], b: &[u32]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    for (&ca, &cb) in a.iter().zip(b.iter()) {
        if internal_to_lower(ca) != internal_to_lower(cb) {
            return false;
        }
    }
    true
}

impl MacroTable {
    pub fn new() -> Self {
        Self {
            items: Vec::new(),
            len_mask: 0,
            has_sep_key: false,
            index: Vec::new(),
            index_mask: 0,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    #[inline]
    pub fn has_sep_key(&self) -> bool {
        self.has_sep_key
    }

    #[inline]
    pub fn can_match_len(&self, len: usize) -> bool {
        len > 0
            && len <= MAX_MACRO_KEY_LEN
            && (self.len_mask & (1u16 << len)) != 0
            && !self.index.is_empty()
    }

    pub fn items(&self) -> &[MacroItem] {
        &self.items
    }

    fn rebuild_index(&mut self) {
        self.len_mask = 0;
        self.has_sep_key = false;
        if self.items.is_empty() {
            self.index.clear();
            self.index_mask = 0;
            return;
        }
        let needed = (self.items.len() * 2).next_power_of_two().max(16);
        self.index.clear();
        self.index.resize(needed, 0);
        self.index_mask = needed - 1;
        for (idx, it) in self.items.iter().enumerate() {
            if (1..=MAX_MACRO_KEY_LEN).contains(&it.key.len()) {
                self.len_mask |= 1u16 << it.key.len();
            }
            if !self.has_sep_key
                && it.key.iter().any(|&c| {
                    c < 0x10000
                        && crate::input_method::key_category(c as i32)
                            == crate::input_method::ch_type::WORD_SEP
                })
            {
                self.has_sep_key = true;
            }
            let h = hash_key_ci(&it.key);
            let tag = h & 0xFFFF_FFFF_FFFF_0000;
            let entry = tag | ((idx as u64) + 1);
            let mut slot = (h as usize) & self.index_mask;
            while self.index[slot] != 0 {
                slot = (slot + 1) & self.index_mask;
            }
            self.index[slot] = entry;
        }
    }

    /// Compares two internal `u32` strings case-insensitively (matches `sub_140015E20`).
    fn cmp_ci(a: &[u32], b: &[u32]) -> Ordering {
        for (&ca, &cb) in a.iter().zip(b.iter()) {
            let la = internal_to_lower(ca);
            let lb = internal_to_lower(cb);
            if la != lb {
                return la.cmp(&lb);
            }
        }
        a.len().cmp(&b.len())
    }

    pub fn add_from_strings(&mut self, key: &str, value: &str) -> Option<usize> {
        let mut k = decode_to_internal(CharsetId::Utf8, key.as_bytes());
        if k.is_empty() {
            return None;
        }
        k.truncate(MAX_MACRO_KEY_LEN);
        let v = decode_to_internal(CharsetId::Utf8, value.as_bytes());
        self.insert_internal(k, v)
    }

    pub fn add_line(&mut self, line: &str) -> Option<usize> {
        let (k, v) = line.split_once(':')?;
        self.add_from_strings(k, v)
    }

    fn add_line_no_index(&mut self, line: &str) -> Option<usize> {
        let (k, v) = line.split_once(':')?;
        let mut ki = decode_to_internal(CharsetId::Utf8, k.as_bytes());
        if ki.is_empty() {
            return None;
        }
        ki.truncate(MAX_MACRO_KEY_LEN);
        let vi = decode_to_internal(CharsetId::Utf8, v.as_bytes());
        self.insert_internal_no_index(ki, vi)
    }

    fn insert_internal_no_index(&mut self, key: Vec<u32>, value: Vec<u32>) -> Option<usize> {
        match self.items.binary_search_by(|it| Self::cmp_ci(&it.key, &key)) {
            Ok(pos) => {
                self.items[pos].value = value;
                Some(pos)
            }
            Err(pos) => {
                if self.items.len() >= MAX_MACROS {
                    return None;
                }
                self.items.insert(pos, MacroItem { key, value });
                Some(pos)
            }
        }
    }

    pub fn insert_internal(&mut self, key: Vec<u32>, value: Vec<u32>) -> Option<usize> {
        let pos = self.insert_internal_no_index(key, value)?;
        self.rebuild_index();
        Some(pos)
    }

    pub fn remove_index(&mut self, idx: usize) {
        if idx < self.items.len() {
            self.items.remove(idx);
            self.rebuild_index();
        }
    }

    /// Case-insensitive O(1) lookup returning the raw replacement internal sequence.
    #[inline]
    pub fn lookup(&self, key: &[u32]) -> Option<&[u32]> {
        let len = key.len();
        if len == 0 || len > MAX_MACRO_KEY_LEN || (self.len_mask & (1u16 << len)) == 0 {
            return None;
        }
        if self.index.is_empty() {
            return None;
        }
        let h = hash_key_ci(key);
        let tag = h & 0xFFFF_FFFF_FFFF_0000;
        let mut slot = (h as usize) & self.index_mask;
        loop {
            let entry = self.index[slot];
            if entry == 0 {
                return None;
            }
            if (entry & 0xFFFF_FFFF_FFFF_0000) == tag {
                let idx = (entry & 0xFFFF) as usize - 1;
                let it = &self.items[idx];
                if eq_ci(&it.key, key) {
                    return Some(it.value.as_slice());
                }
            }
            slot = (slot + 1) & self.index_mask;
        }
    }

    /// Computes UniKeyNT's auto-upcase mode (0 = verbatim, 1 = all upper, 3 = capitalize first).
    #[inline]
    pub fn upcase_mode(key: &[u32], auto_upcase: bool) -> u8 {
        if auto_upcase
            && !key.is_empty()
            && (0x10000..=0x10000 + 0xB9).contains(&key[0])
            && (key[0] & 1) == 0
        {
            if key[1..]
                .iter()
                .any(|&c| (0x10000..=0x10000 + 0xB9).contains(&c) && (c & 1) != 0)
            {
                3 // Capitalize first char
            } else {
                1 // All uppercase
            }
        } else {
            0
        }
    }

    /// Case-insensitive lookup returning the raw replacement slice and auto-upcase mode without allocating.
    #[inline]
    pub fn lookup_ref_with_mode(&self, key: &[u32], auto_upcase: bool) -> Option<(&[u32], u8)> {
        let val = self.lookup(key)?;
        Some((val, Self::upcase_mode(key, auto_upcase)))
    }

    /// Looks up `key` and applies UniKeyNT's auto-upcase rule:
    /// - All-upper key (`VN`): uppercases entire replacement
    /// - Capitalized first char (`Vn`): uppercases first char only
    /// - Otherwise: returns replacement verbatim
    pub fn lookup_with_case(&self, key: &[u32], auto_upcase: bool) -> Option<Vec<u32>> {
        let (val, mode) = self.lookup_ref_with_mode(key, auto_upcase)?;
        let out = val
            .iter()
            .enumerate()
            .map(|(i, &c)| {
                if mode == 1 || (mode == 3 && i == 0) {
                    internal_to_upper(c)
                } else {
                    c
                }
            })
            .collect();
        Some(out)
    }

    /// Loads a UTF-8 `ukmacro.txt` file (with optional UTF-8 BOM and `version=1` header).
    pub fn load_from_file(&mut self, path: &Path) -> Result<(), String> {
        let raw = std::fs::read(path)
            .map_err(|e| format!("Failed to open macro file {}: {e}", path.display()))?;
        let body = raw.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&raw);
        let text = std::str::from_utf8(body)
            .map_err(|e| format!("Macro file {} is not valid UTF-8: {e}", path.display()))?;
        self.parse_str(text);
        Ok(())
    }

    /// Parses UTF-8 macro file contents, skipping the `version=1` header if present.
    pub fn parse_str(&mut self, text: &str) {
        self.items.clear();
        let mut lines = text.lines();
        if let Some(first) = lines.next() {
            let clean = first.strip_prefix('\u{FEFF}').unwrap_or(first);
            if !is_version_header(clean) {
                self.add_line_no_index(clean);
            }
        }
        for line in lines {
            self.add_line_no_index(line);
        }
        self.rebuild_index();
    }

    /// Saves the macro table in UTF-8 format (`version=1` header).
    pub fn save_to_file(&self, path: &Path) -> Result<(), String> {
        let mut out = String::from(MACRO_FILE_HEADER);
        for (i, item) in self.items.iter().enumerate() {
            let kb = encode_internal_slice(CharsetId::Utf8, &item.key);
            let vb = encode_internal_slice(CharsetId::Utf8, &item.value);
            let k = String::from_utf8_lossy(&kb);
            let v = String::from_utf8_lossy(&vb);
            out.push_str(&k);
            out.push(':');
            out.push_str(&v);
            if i + 1 < self.items.len() {
                out.push('\n');
            }
        }
        std::fs::write(path, out)
            .map_err(|e| format!("Failed to save macro file {}: {e}", path.display()))
    }

    /// Formats `(key, value)` as UTF-8 strings.
    pub fn item_as_utf8(item: &MacroItem) -> (String, String) {
        let k = String::from_utf8_lossy(&encode_internal_slice(CharsetId::Utf8, &item.key))
            .into_owned();
        let v = String::from_utf8_lossy(&encode_internal_slice(CharsetId::Utf8, &item.value))
            .into_owned();
        (k, v)
    }
}

fn is_version_header(line: &str) -> bool {
    line.starts_with(';')
        && line
            .find("***")
            .and_then(|idx| line[idx + 3..].trim_start().strip_prefix("version=1"))
            .is_some_and(|rest| !rest.starts_with(|c: char| c.is_ascii_digit()))
}
