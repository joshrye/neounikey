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
}

impl MacroTable {
    pub fn new() -> Self {
        Self { items: Vec::new() }
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }

    pub fn items(&self) -> &[MacroItem] {
        &self.items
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

    pub fn insert_internal(&mut self, key: Vec<u32>, value: Vec<u32>) -> Option<usize> {
        if let Ok(pos) = self.items.binary_search_by(|it| Self::cmp_ci(&it.key, &key)) {
            self.items[pos].value = value;
            return Some(pos);
        }
        if self.items.len() >= MAX_MACROS {
            return None;
        }
        let pos = self
            .items
            .binary_search_by(|it| Self::cmp_ci(&it.key, &key))
            .unwrap_err();
        self.items.insert(pos, MacroItem { key, value });
        Some(pos)
    }

    pub fn remove_index(&mut self, idx: usize) {
        if idx < self.items.len() {
            self.items.remove(idx);
        }
    }

    /// Case-insensitive lookup returning the raw replacement internal sequence.
    pub fn lookup(&self, key: &[u32]) -> Option<&[u32]> {
        self.items
            .binary_search_by(|it| Self::cmp_ci(&it.key, key))
            .ok()
            .map(|idx| self.items[idx].value.as_slice())
    }

    /// Looks up `key` and applies UniKeyNT's auto-upcase rule:
    /// - All-upper key (`VN`): uppercases entire replacement
    /// - Capitalized first char (`Vn`): uppercases first char only
    /// - Otherwise: returns replacement verbatim
    pub fn lookup_with_case(&self, key: &[u32], auto_upcase: bool) -> Option<Vec<u32>> {
        let val = self.lookup(key)?;
        let mode = if auto_upcase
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
        };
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
                self.add_line(clean);
            }
        }
        for line in lines {
            self.add_line(line);
        }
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
