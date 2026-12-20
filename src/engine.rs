//! Core Vietnamese typing engine (`UkEngine`).
//!
//! Faithful 1:1 port of UniKeyNT 4.6 RC2's `UkEngine` (`0x1400E0B30..0x1400E578F`).

use std::sync::OnceLock;

use crate::charsets::{
    CharsetId, cp1252_byte_to_internal, encode_internal_slice, encoded_len_of_internal,
    unicode_to_alpha_sym,
};
use crate::input_method::{
    InputMethodId, InputProcessor, KeyMapEntry, UkKeyEvent, ch_type, ev, key_category,
};
use crate::macro_table::MacroTable;
use crate::tables::*;

const MAX_BUF_SIZE: usize = 128;
const MAX_HIST_SIZE: usize = 128;
const SPELL_CHECK_END_CON_MASK: u32 = 34_078_726; // c(1), ch(2), p(19), t(25)
const MODERN_TONE_VSEQ_MASK: u64 = 0x100_0A00_0000; // oa/oe/uy sequences (bits 25, 27, 40)
const VOWEL_AEO_MASK: u32 = 16_401; // A(0), E(4), O(14)
const VOWEL_AEIOUY_MASK: u32 = 17_842_449; // A(0), E(4), I(8), O(14), U(20), Y(24)
const UO_SECOND_VOWEL_MASK: u32 = 16_781_313; // o(97), ô(109), ơ(121) relative to 97
const UO_SEQ_MASK: u32 = 10_485_763; // seq_id 43, 44, 64, 66 relative to 43

#[inline]
fn bit_test_u32(mask: u32, bit: i32) -> bool {
    (0..32).contains(&bit) && (mask & (1u32 << bit)) != 0
}

#[inline]
fn bit_test_u64(mask: u64, bit: i32) -> bool {
    (0..64).contains(&bit) && (mask & (1u64 << bit)) != 0
}

fn sorted_vowel_lookup() -> &'static Vec<([i32; 3], i32)> {
    static T: OnceLock<Vec<([i32; 3], i32)>> = OnceLock::new();
    T.get_or_init(|| {
        let mut v: Vec<([i32; 3], i32)> = VOWEL_SEQS
            .iter()
            .enumerate()
            .map(|(i, vs)| (vs.v, i as i32))
            .collect();
        v.sort_by_key(|&(k, _)| k);
        v
    })
}

fn sorted_con_lookup() -> &'static Vec<([i32; 3], i32)> {
    static T: OnceLock<Vec<([i32; 3], i32)>> = OnceLock::new();
    T.get_or_init(|| {
        let mut v: Vec<([i32; 3], i32)> = CON_SEQS
            .iter()
            .enumerate()
            .map(|(i, cs)| (cs.c, i as i32))
            .collect();
        v.sort_by_key(|&(k, _)| k);
        v
    })
}

fn lookup_vowel_seq(v0: i32, v1: i32, v2: i32) -> i32 {
    let key = [v0, v1, v2];
    let tbl = sorted_vowel_lookup();
    tbl.binary_search_by_key(&key, |&(k, _)| k)
        .map(|i| tbl[i].1)
        .unwrap_or(-1)
}

fn lookup_con_seq(c0: i32, c1: i32, c2: i32) -> i32 {
    let key = [c0, c1, c2];
    let tbl = sorted_con_lookup();
    tbl.binary_search_by_key(&key, |&(k, _)| k)
        .map(|i| tbl[i].1)
        .unwrap_or(-1)
}

fn is_vowel_sym(sym: i32) -> bool {
    sym >= 0 && (sym as usize) < VN_ALPHA_COUNT && IS_VOWEL[sym as usize]
}

fn is_alpha_code(ch: i32) -> bool {
    (ch >= 0 && ch < 128) && (ch as u8).is_ascii_alphabetic()
}

fn to_upper_code(ch: i32) -> i32 {
    if (b'a' as i32..=b'z' as i32).contains(&ch) {
        ch - 32
    } else {
        ch
    }
}

fn to_lower_code(ch: i32) -> i32 {
    if (b'A' as i32..=b'Z' as i32).contains(&ch) {
        ch + 32
    } else {
        ch
    }
}

fn is_upper_code(ch: i32) -> bool {
    (b'A' as i32..=b'Z' as i32).contains(&ch)
}

/// Checks if leading consonant `c1` can precede vowel sequence `vseq` (matches `sub_1400E36D0`).
fn valid_c1_vowel(c1: i32, vseq: i32) -> bool {
    if c1 == -1 || vseq == -1 {
        return true;
    }
    let first = VOWEL_SEQS[vseq as usize].v[0];
    match c1 {
        8 => first != 75,                            // gi + i disallowed (handled specially)
        11 => QU_ALLOWED_VOWS.contains(&vseq),       // qu + specific vowels only
        22 => first != 143,                          // (reserved pair in UniKey table)
        _ => true,
    }
}

/// Checks if vowel sequence `vseq` can take ending consonant `c2` (matches `sub_1400E3840`).
fn valid_vowel_c2(vseq: i32, c2: i32) -> bool {
    if vseq == -1 || c2 == -1 {
        return true;
    }
    if !VOWEL_SEQS[vseq as usize].complete {
        return false;
    }
    if !CON_SEQS[c2 as usize].can_end {
        return false;
    }
    VALID_VOWEL_CON_PAIRS.binary_search(&(vseq, c2)).is_ok()
}

/// Full syllable validity check for `(c1, vseq, c2)` (matches `sub_1400E3760`).
fn valid_c1_vowel_c2(c1: i32, vseq: i32, c2: i32) -> bool {
    if vseq == -1 {
        return c1 == -1 || c2 != -1;
    }
    if c1 == -1 {
        return valid_vowel_c2(vseq, c2);
    }
    let ok_c1 = valid_c1_vowel(c1, vseq);
    if c2 != -1 {
        let ok_c2 = valid_vowel_c2(vseq, c2);
        if ok_c1 && ok_c2 {
            return true;
        }
        if !ok_c1 && ok_c2 {
            return false;
        }
        if c1 == 22 && vseq == 11 && (c2 == 15 || c2 == 18) {
            return true;
        }
        if c1 == 8 && (vseq == 3 || vseq == 4) && (c2 == 15 || c2 == 16) {
            return true;
        }
        return false;
    }
    ok_c1
}

/// Entry form in `UkEngine::buf` (matches `0..=6` in `sub_1400E23C0`/`sub_1400E29E0`).
mod form {
    pub const NON_VN: i32 = 0;
    pub const SEPARATOR: i32 = 1;
    pub const CON1: i32 = 2;
    pub const VOW1: i32 = 3;
    pub const VOW2: i32 = 4;
    pub const CON_END1: i32 = 5;
    pub const CON_END2: i32 = 6;
}

/// Single processed character slot inside `UkEngine::buf` (36 bytes in UniKeyNT).
#[derive(Clone, Copy, Debug, Default)]
struct BufEntry {
    form: i32,
    c1_offset: i32,
    v_offset: i32,
    c2_offset: i32,
    seq_id: i32,
    caps: i32,
    tone: i32,
    vn_sym: i32,
    key_code: i32,
}

impl BufEntry {
    fn to_internal(self) -> u32 {
        if self.vn_sym == -1 {
            let k = self.key_code;
            if (0..256).contains(&k) {
                cp1252_byte_to_internal(k as u8)
            } else {
                k as u32
            }
        } else {
            let mut s = self.vn_sym + 0x10000;
            if self.caps != 0 {
                s -= 1;
            }
            if self.tone != 0 {
                s += 2 * self.tone;
            }
            s as u32
        }
    }

    fn to_internal_simple(self) -> u32 {
        if self.vn_sym == -1 {
            self.key_code as u32
        } else {
            let mut s = self.vn_sym + 0x10000;
            if self.caps != 0 {
                s -= 1;
            }
            if self.tone != 0 {
                s += 2 * self.tone;
            }
            s as u32
        }
    }
}

/// Key history entry for `AutoNonVnRestore` (28 bytes in UniKeyNT).
#[derive(Clone, Copy, Debug, Default)]
struct HistEntry {
    event: UkKeyEvent,
    modified: bool,
}

/// Runtime options passed into `UkEngine` (mirrors `UkSharedMem`).
#[derive(Clone, Debug)]
pub struct EngineOptions {
    pub viet_mode: bool,
    pub free_marking: bool,
    pub modern_style: bool,
    pub macro_enabled: bool,
    pub always_macro: bool,
    pub spell_check_enabled: bool,
    pub auto_non_vn_restore: bool,
    pub auto_upcase_macro: bool,
    pub full_replace_mode: bool,
    pub extra_consonant_shortcuts: bool,
    pub charset: CharsetId,
}

impl Default for EngineOptions {
    fn default() -> Self {
        Self {
            viet_mode: true,
            free_marking: true,
            modern_style: false,
            macro_enabled: false,
            always_macro: false,
            spell_check_enabled: true,
            auto_non_vn_restore: true,
            auto_upcase_macro: true,
            full_replace_mode: false,
            extra_consonant_shortcuts: false,
            charset: CharsetId::Unicode,
        }
    }
}

/// Result produced by `UkEngine::process`, `process_backspace`, or `restore_key_strokes`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EngineOutput {
    pub modified: bool,
    pub backspaces: usize,
    pub bytes: Vec<u8>,
    pub raw_output: bool,
}

/// Pure-Rust Vietnamese typing state machine mirroring `UkEngine`.
pub struct UkEngine {
    pub options: EngineOptions,
    pub input: InputProcessor,
    pub macros: MacroTable,

    buf: Vec<BufEntry>,
    pos: i32,
    hist: Vec<HistEntry>,
    hist_pos: i32,

    last_change_pos: i32,
    pending_backspaces: usize,
    d_state: i32,
    escape_next: bool,
    macro_applied: bool,
    reprocess_flag: bool,
    auto_restored: bool,
    restoring: bool,
    output_is_raw: bool,
    last_w_was_u_horn: bool,
    /// Current live modifier states (shift_down, caps_lock_on) used by macros & MapChar.
    shift_down: bool,
    caps_lock: bool,
}

impl Default for UkEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl UkEngine {
    pub fn new() -> Self {
        Self {
            options: EngineOptions::default(),
            input: InputProcessor::new(InputMethodId::Telex),
            macros: MacroTable::new(),
            buf: vec![BufEntry::default(); MAX_BUF_SIZE],
            pos: -1,
            hist: vec![HistEntry::default(); MAX_HIST_SIZE],
            hist_pos: -1,
            last_change_pos: 0,
            pending_backspaces: 0,
            d_state: 0,
            escape_next: false,
            macro_applied: false,
            reprocess_flag: false,
            auto_restored: false,
            restoring: false,
            output_is_raw: false,
            last_w_was_u_horn: false,
            shift_down: false,
            caps_lock: false,
        }
    }

    pub fn set_input_method(&mut self, method: InputMethodId) {
        self.input.set_method(method);
        self.reset();
    }

    pub fn set_user_keymap(&mut self, entries: &[KeyMapEntry]) {
        self.input.set_user_defined(entries);
        self.reset();
    }

    pub fn set_charset(&mut self, charset: CharsetId) {
        self.options.charset = charset;
        self.reset();
    }

    pub fn set_modifiers(&mut self, shift_down: bool, caps_lock: bool) {
        self.shift_down = shift_down;
        self.caps_lock = caps_lock;
    }

    /// Resets the syllable buffer and transient state (matches `sub_1400E53E0`).
    pub fn reset(&mut self) {
        self.pos = -1;
        self.hist_pos = -1;
        self.d_state = 0;
        self.escape_next = false;
        self.last_w_was_u_horn = false;
    }

    /// Returns true if the current syllable buffer is at a word boundary (matches `sub_1400E3060`).
    pub fn at_word_break(&self) -> bool {
        self.pos < 0 || self.buf[self.pos as usize].form == form::SEPARATOR
    }

    /// Processes a single character keystroke (e.g. from `ToAsciiEx` or tests).
    pub fn process(&mut self, ch: i32) -> EngineOutput {
        let ev_obj = self.input.key_event(ch);
        self.process_event(ev_obj)
    }

    /// Appends a raw character (e.g. numpad digits `0..9`, matches `sub_1400E4090`).
    pub fn process_raw_append(&mut self, ch: i32) -> EngineOutput {
        let ev_obj = self.input.key_event(ch);
        let mut out_bytes = Vec::new();
        self.append_event(ev_obj, &mut out_bytes);
        EngineOutput {
            modified: false,
            backspaces: 0,
            bytes: out_bytes,
            raw_output: self.output_is_raw,
        }
    }

    /// Processes an already-classified `UkKeyEvent` (matches `sub_1400E4590`).
    pub fn process_event(&mut self, mut e: UkKeyEvent) -> EngineOutput {
        self.compact_buffers();

        self.pending_backspaces = 0;
        self.last_change_pos = self.pos + 1;
        self.macro_applied = false;
        self.reprocess_flag = false;
        self.auto_restored = false;
        self.output_is_raw = false;
        let mut out_bytes = Vec::new();

        let modified = if self.escape_next {
            self.escape_next = false;
            if self.pos < 0 || e.ev_type == ev::ESC_CHAR || e.ev_type == ev::NORMAL {
                self.append_event(e, &mut out_bytes)
            } else {
                self.pos -= 1;
                let _ = self.append_event(e, &mut out_bytes);
                self.mark_change(self.pos);
                true
            }
        } else {
            self.dispatch_event(&mut e, &mut out_bytes)
        };

        let mut final_mod = modified;
        if self.options.viet_mode && self.pos >= 0 {
            let p = self.pos as usize;
            if self.buf[p].form == form::NON_VN
                && e.ch_type == ch_type::VN_CHAR
                && (!self.options.spell_check_enabled || self.d_state != 0)
            {
                let sym = self.buf[p].vn_sym;
                if is_vowel_sym(sym) {
                    let vseq = lookup_vowel_seq(sym, -1, -1);
                    if vseq != -1 {
                        self.buf[p].form = form::VOW1;
                        self.buf[p].v_offset = 0;
                        self.buf[p].seq_id = vseq;
                        self.buf[p].c1_offset = -1;
                        self.buf[p].c2_offset = -1;
                    }
                } else {
                    let cseq = lookup_con_seq(sym, -1, -1);
                    if cseq != -1 {
                        self.buf[p].form = form::CON1;
                        self.buf[p].c1_offset = 0;
                        self.buf[p].v_offset = -1;
                        self.buf[p].c2_offset = -1;
                        self.buf[p].seq_id = cseq;
                    }
                }
                if self.buf[p].form != form::NON_VN {
                    if e.ev_type == ev::NORMAL && is_alpha_code(self.buf[p].key_code) {
                        final_mod = false;
                    } else {
                        self.mark_change(self.pos);
                        final_mod = true;
                    }
                }
            }
        }

        if self.pos >= 0 {
            e.ch_type = key_category(e.key_code);
            self.hist_pos += 1;
            let hp = self.hist_pos as usize;
            if hp < MAX_HIST_SIZE {
                self.hist[hp] = HistEntry {
                    event: e,
                    modified: final_mod && !self.auto_restored,
                };
            }
        }

        let backspaces;
        let bytes;
        if self.options.full_replace_mode {
            backspaces = 0;
            if !self.macro_applied {
                out_bytes = self.encode_range(0, self.pos);
            }
            bytes = out_bytes;
        } else if final_mod {
            backspaces = self.pending_backspaces;
            if !self.macro_applied {
                out_bytes = self.encode_range(self.last_change_pos, self.pos);
            }
            bytes = out_bytes;
        } else {
            backspaces = 0;
            bytes = Vec::new();
        }

        EngineOutput {
            modified: final_mod,
            backspaces,
            bytes,
            raw_output: self.output_is_raw,
        }
    }

    /// Processes a Backspace keystroke (matches `sub_1400E4250`).
    pub fn process_backspace(&mut self) -> EngineOutput {
        self.output_is_raw = false;
        if !self.options.viet_mode || self.pos < 0 {
            return EngineOutput::default();
        }
        self.last_change_pos = self.pos + 1;
        self.pending_backspaces = 0;
        self.mark_change(self.pos);

        let p = self.pos as usize;
        let cur_form = self.buf[p].form;
        if self.pos == 0
            || cur_form <= form::CON1
            || !matches!(self.buf[p - 1].form, form::VOW1 | form::VOW2)
        {
            self.pos -= 1;
            self.pop_history();
            let (bs, bytes) = if self.options.full_replace_mode {
                (0, self.encode_range(0, self.pos))
            } else {
                (self.pending_backspaces, Vec::new())
            };
            return EngineOutput {
                modified: bs > 1,
                backspaces: bs,
                bytes,
                raw_output: false,
            };
        }

        let v_idx = self.pos - self.buf[p].v_offset;
        let v_seq = if v_idx >= 0 && (v_idx as usize) < MAX_BUF_SIZE {
            self.buf[v_idx as usize].seq_id
        } else {
            -1
        };
        let prev_seq = self.buf[p - 1].seq_id;
        if !(0..VOWEL_SEQ_COUNT as i32).contains(&v_seq)
            || !(0..VOWEL_SEQ_COUNT as i32).contains(&prev_seq)
        {
            self.pos -= 1;
            self.pop_history();
            let (bs, bytes) = if self.options.full_replace_mode {
                (0, self.encode_range(0, self.pos))
            } else {
                (self.pending_backspaces, Vec::new())
            };
            return EngineOutput {
                modified: bs > 1,
                backspaces: bs,
                bytes,
                raw_output: false,
            };
        }
        let v_start = v_idx - VOWEL_SEQS[v_seq as usize].len + 1;
        let old_tone_pos = v_start + self.get_tone_pos(v_seq, v_idx == self.pos);
        let new_tone_pos = v_start + self.get_tone_pos(prev_seq, true);
        if old_tone_pos < 0
            || new_tone_pos < 0
            || (old_tone_pos as usize) >= MAX_BUF_SIZE
            || (new_tone_pos as usize) >= MAX_BUF_SIZE
        {
            self.pos -= 1;
            self.pop_history();
            let (bs, bytes) = if self.options.full_replace_mode {
                (0, self.encode_range(0, self.pos))
            } else {
                (self.pending_backspaces, Vec::new())
            };
            return EngineOutput {
                modified: bs > 1,
                backspaces: bs,
                bytes,
                raw_output: false,
            };
        }
        let tone = self.buf[old_tone_pos as usize].tone;

        if tone == 0
            || old_tone_pos == new_tone_pos
            || (old_tone_pos == self.pos && self.buf[p].tone != 0)
        {
            self.pos -= 1;
            self.pop_history();
            let (bs, bytes) = if self.options.full_replace_mode {
                (0, self.encode_range(0, self.pos))
            } else {
                (self.pending_backspaces, Vec::new())
            };
            return EngineOutput {
                modified: bs > 1,
                backspaces: bs,
                bytes,
                raw_output: false,
            };
        }

        self.mark_change(new_tone_pos);
        self.buf[new_tone_pos as usize].tone = tone;
        self.mark_change(old_tone_pos);
        self.buf[old_tone_pos as usize].tone = 0;
        self.pos -= 1;
        self.pop_history();

        let (bs, start_enc) = if self.options.full_replace_mode {
            (0, 0)
        } else {
            (self.pending_backspaces, self.last_change_pos)
        };
        EngineOutput {
            modified: true,
            backspaces: bs,
            bytes: self.encode_range(start_enc, self.pos),
            raw_output: false,
        }
    }

    /// Manually restores the current word's raw keystrokes (matches `sub_1400E5410`).
    pub fn restore_key_strokes(&mut self) -> EngineOutput {
        let mut raw_bytes = Vec::new();
        let mut bs = 0usize;
        let ok = self.restore_key_strokes_internal(&mut bs, &mut raw_bytes);
        EngineOutput {
            modified: ok && (bs > 0 || !raw_bytes.is_empty()),
            backspaces: bs,
            bytes: raw_bytes,
            raw_output: true,
        }
    }

    /// Helper: encodes a slice of `buf[start..=end]` using the configured charset.
    fn encode_range(&self, start: i32, end: i32) -> Vec<u8> {
        if start > end || end < 0 {
            return Vec::new();
        }
        let codes: Vec<u32> = (start..=end)
            .map(|i| self.buf[i as usize].to_internal())
            .collect();
        encode_internal_slice(self.options.charset, &codes)
    }

    /// Marks `buf[pos..]` as changed and accumulates backspace count (matches `sub_1400E3F60`).
    fn mark_change(&mut self, pos: i32) {
        if pos < self.last_change_pos {
            let end = self.last_change_pos - 1;
            let units = self.count_output_units(pos, end);
            self.pending_backspaces += units;
            self.last_change_pos = pos;
        }
    }

    fn count_output_units(&self, start: i32, end: i32) -> usize {
        if end < start {
            return 0;
        }
        let cs = self.options.charset;
        if cs == CharsetId::Unicode || cs == CharsetId::XUtf8 {
            return (end - start + 1) as usize;
        }
        let mut total_bytes = 0usize;
        for i in start..=end {
            let code = self.buf[i as usize].to_internal_simple();
            total_bytes += encoded_len_of_internal(cs, code);
        }
        if cs == CharsetId::UnicodeComp {
            total_bytes / 2
        } else {
            total_bytes
        }
    }

    fn get_tone_pos(&self, vseq_id: i32, is_last: bool) -> i32 {
        let vs = &VOWEL_SEQS[vseq_id as usize];
        if vs.len == 1 {
            return 0;
        }
        if vs.roof_pos != -1 {
            return vs.roof_pos;
        }
        if vs.hook_pos != -1 {
            return if vseq_id == 44 || vseq_id == 66 || vseq_id == 67 {
                1
            } else {
                vs.hook_pos
            };
        }
        if vs.len == 3 {
            return 1;
        }
        if self.options.modern_style && bit_test_u64(MODERN_TONE_VSEQ_MASK, vseq_id) {
            1
        } else {
            i32::from(!is_last)
        }
    }

    fn compact_buffers(&mut self) {
        if self.pos >= 0 && (self.pos + 10) >= MAX_BUF_SIZE as i32 {
            let mut cut = self.pos / 2;
            while cut < self.pos && self.buf[cut as usize].form != form::SEPARATOR {
                cut += 1;
            }
            if cut == self.pos {
                self.pos = -1;
                self.hist_pos = -1;
            } else {
                let start = (cut + 1) as usize;
                let count = (self.pos - cut) as usize;
                self.buf.copy_within(start..start + count, 0);
                self.pos -= cut + 1;
            }
        }
        if self.hist_pos > 0 && (self.hist_pos + 1) >= MAX_HIST_SIZE as i32 {
            let cut = (self.hist_pos / 2) as usize;
            let count = (self.hist_pos as usize) - cut + 1;
            self.hist.copy_within(cut..cut + count, 0);
            self.hist_pos -= cut as i32;
        }
    }

    fn pop_history(&mut self) {
        if self.hist_pos >= 0 {
            self.hist_pos -= 1;
        }
        if self.pos >= 0 && self.buf[self.pos as usize].form == form::SEPARATOR {
            while self.hist_pos >= 0
                && self.hist[self.hist_pos as usize].event.ch_type != ch_type::WORD_SEP
            {
                self.hist_pos -= 1;
            }
        }
    }

    fn dispatch_event(&mut self, e: &mut UkKeyEvent, out_bytes: &mut Vec<u8>) -> bool {
        match e.ev_type {
            ev::ROOF_ALL | ev::ROOF_A | ev::ROOF_E | ev::ROOF_O => self.process_roof(*e, out_bytes),
            ev::HOOK_BOWL | ev::HOOK_UO | ev::HOOK_U | ev::HOOK_O | ev::BOWL => {
                self.process_hook(*e, out_bytes)
            }
            ev::D_MARK => self.process_d_mark(*e, out_bytes),
            ev::TONE0..=ev::TONE5 => self.process_tone(*e, out_bytes),
            ev::TELEX_W => self.process_telex_w(e, out_bytes),
            ev::MAP_CHAR => self.process_map_char(e, out_bytes),
            ev::ESC_CHAR => self.process_escape(*e, out_bytes),
            _ => self.append_event(*e, out_bytes),
        }
    }

    /// Appends a character without diacritic action (matches `sub_1400E1610`).
    fn append_event(&mut self, e: UkKeyEvent, out_bytes: &mut Vec<u8>) -> bool {
        if e.active == 0 {
            return false;
        }
        match e.ch_type {
            ch_type::VN_CHAR => {
                let mut sym = e.vn_sym;
                if sym != -1 && (sym & 1) == 0 {
                    sym += 1;
                }
                if sym >= 0 && (sym as usize) < VN_ALPHA_COUNT && is_vowel_sym(sym) {
                    let base = VN_TO_BASE_NO_TONE[sym as usize];
                    if self.pos >= 0 && self.buf[self.pos as usize].form == form::CON1 {
                        let cseq = self.buf[self.pos as usize].seq_id;
                        if (cseq == 21 && base == 143) || (cseq == 6 && base == 75) {
                            return self.append_consonant(e);
                        }
                    }
                    return self.append_vowel(e);
                }
                self.append_consonant(e)
            }
            ch_type::WORD_SEP => {
                self.d_state = 0;
                self.process_separator(e, out_bytes)
            }
            ch_type::NON_VN => {
                // VIQR escape check for literal punctuation after a Vietnamese vowel
                let mut viqr_escaped = false;
                if self.options.viet_mode
                    && self.input.method == InputMethodId::Viqr
                    && self.pos >= 0
                {
                    let b = &self.buf[self.pos as usize];
                    let match_char = match b.form {
                        form::VOW1 | form::VOW2 => match e.key_code as u8 {
                            b'\'' | b'.' | b'?' | b'`' | b'~' => b.tone == 0,
                            b'(' => b.vn_sym == 1,
                            b'+' => b.vn_sym == 97 || b.vn_sym == 143,
                            b'^' => b.vn_sym == 1 || b.vn_sym == 97 || b.vn_sym == 45,
                            _ => false,
                        },
                        form::NON_VN => {
                            let up = to_upper_code(b.key_code);
                            match e.key_code as u8 {
                                b'\'' | b'.' | b'?' | b'`' | b'~' => {
                                    (b'A' as i32..=b'Z' as i32).contains(&up)
                                        && bit_test_u32(VOWEL_AEIOUY_MASK, up - b'A' as i32)
                                }
                                b'(' => up == b'A' as i32,
                                b'+' => up == b'O' as i32 || up == b'U' as i32,
                                b'^' => {
                                    (b'A' as i32..=b'Z' as i32).contains(&up)
                                        && bit_test_u32(VOWEL_AEO_MASK, up - b'A' as i32)
                                }
                                _ => false,
                            }
                        }
                        _ => false,
                    };
                    if match_char {
                        self.pos += 1;
                        self.buf[self.pos as usize] = BufEntry {
                            form: form::SEPARATOR,
                            c1_offset: -1,
                            v_offset: -1,
                            c2_offset: -1,
                            seq_id: -1,
                            caps: 0,
                            tone: 0,
                            vn_sym: -1,
                            key_code: b'?' as i32,
                        };
                        self.pos += 1;
                        self.buf[self.pos as usize] = BufEntry {
                            form: form::SEPARATOR,
                            c1_offset: -1,
                            v_offset: -1,
                            c2_offset: -1,
                            seq_id: -1,
                            caps: 0,
                            tone: 0,
                            vn_sym: -1,
                            key_code: e.key_code,
                        };
                        out_bytes.clear();
                        out_bytes.push(b'\\');
                        out_bytes.push(e.key_code as u8);
                        self.macro_applied = true;
                        viqr_escaped = true;
                    }
                }
                if viqr_escaped {
                    return true;
                }
                self.pos += 1;
                let norm_sym = if e.vn_sym == -1 {
                    -1
                } else if (e.vn_sym & 1) == 0 {
                    e.vn_sym + 1
                } else {
                    e.vn_sym
                };
                self.buf[self.pos as usize] = BufEntry {
                    form: form::NON_VN,
                    c1_offset: -1,
                    v_offset: -1,
                    c2_offset: -1,
                    seq_id: -1,
                    caps: i32::from(norm_sym != e.vn_sym),
                    tone: 0,
                    vn_sym: norm_sym,
                    key_code: e.key_code,
                };
                if self.options.viet_mode && self.options.charset == CharsetId::UnicodeCString {
                    self.mark_change(self.pos);
                    return true;
                }
                false
            }
            ch_type::BREAK => {
                if e.key_code == 13 && self.options.macro_enabled && self.try_expand_macro(e, out_bytes) {
                    return true;
                }
                self.pos = -1;
                self.hist_pos = -1;
                self.d_state = 0;
                self.escape_next = false;
                false
            }
            _ => false,
        }
    }

    /// Appends a consonant (matches `sub_1400E23C0`).
    fn append_consonant(&mut self, e: UkKeyEvent) -> bool {
        self.pos += 1;
        let p = self.pos as usize;
        let mut sym = e.vn_sym;
        if sym != -1 && (sym & 1) == 0 {
            sym += 1;
        }
        if sym < 0 || (sym as usize) >= VN_ALPHA_COUNT {
            return false;
        }
        let base = VN_TO_BASE_NO_TONE[sym as usize];
        let caps = i32::from(sym != e.vn_sym);
        let tone = (sym - base) / 2;

        self.buf[p] = BufEntry {
            form: form::NON_VN,
            c1_offset: -1,
            v_offset: -1,
            c2_offset: -1,
            seq_id: -1,
            caps,
            tone,
            vn_sym: base,
            key_code: e.key_code,
        };

        if p == 0 || !self.options.viet_mode {
            let cseq = lookup_con_seq(base, -1, -1);
            if cseq != -1 {
                self.buf[p].form = form::CON1;
                self.buf[p].c1_offset = 0;
                self.buf[p].v_offset = -1;
                self.buf[p].c2_offset = -1;
                self.buf[p].seq_id = cseq;
            }
            if self.options.viet_mode && self.options.charset == CharsetId::UnicodeCString {
                self.mark_change(self.pos);
                return true;
            }
            return false;
        }

        let prev = self.buf[p - 1];
        match prev.form {
            form::NON_VN => {
                self.buf[p].form = form::NON_VN;
            }
            form::SEPARATOR => {
                let cseq = lookup_con_seq(base, -1, -1);
                if cseq != -1 {
                    self.buf[p].form = form::CON1;
                    self.buf[p].c1_offset = 0;
                    self.buf[p].v_offset = -1;
                    self.buf[p].c2_offset = -1;
                    self.buf[p].seq_id = cseq;
                }
                if self.options.charset == CharsetId::UnicodeCString {
                    self.mark_change(self.pos);
                    return true;
                }
                return false;
            }
            form::CON1 | form::CON_END1 | form::CON_END2 => {
                if !(0..CON_SEQ_COUNT as i32).contains(&prev.seq_id) {
                    self.buf[p].form = form::NON_VN;
                } else {
                    if self.options.extra_consonant_shortcuts {
                        if prev.form == form::CON1 {
                            let cs = &CON_SEQS[prev.seq_id as usize];
                            if cs.suffix_sym != -1 && cs.c[0] == base {
                                self.pos -= 1;
                                let mut ne = e;
                                ne.vn_sym = if caps != 0 {
                                    cs.suffix_sym - 1
                                } else {
                                    cs.suffix_sym
                                };
                                self.append_consonant(ne);
                                return true;
                            }
                        }
                        if (prev.form == form::CON_END1 || prev.form == form::CON_END2)
                            && prev.v_offset >= 0
                            && (p as i32 - 1 - prev.v_offset) >= 0
                            && ((prev.seq_id == 15
                                && base == 95
                                && valid_vowel_c2(
                                    self.buf[(p as i32 - 1 - prev.v_offset) as usize].seq_id,
                                    16,
                                ))
                                || (prev.seq_id == 1
                                    && base == 39
                                    && valid_vowel_c2(
                                        self.buf[(p as i32 - 1 - prev.v_offset) as usize].seq_id,
                                        2,
                                    )))
                        {
                            self.pos -= 1;
                            let mut ne = e;
                            let suf = CON_SEQS[prev.seq_id as usize].suffix_sym;
                            ne.vn_sym = if caps != 0 { suf - 1 } else { suf };
                            self.append_consonant(ne);
                            return true;
                        }
                        if CON_SEQS[prev.seq_id as usize].len == 2 && self.hist_pos >= 1 {
                            let h1 = to_lower_code(self.hist[self.hist_pos as usize - 1].event.key_code);
                            let h2 = to_lower_code(self.hist[self.hist_pos as usize].event.key_code);
                            if h1 == h2 && h2 == to_lower_code(e.key_code) {
                                self.pos -= 1;
                                let np = self.pos as usize;
                                self.buf[np].form = form::NON_VN;
                                if np > 0 {
                                    self.buf[np].vn_sym = self.buf[np - 1].vn_sym;
                                }
                                self.buf[np].c1_offset = -1;
                                self.buf[np].v_offset = -1;
                                self.d_state = 0;
                                self.mark_change(self.pos);
                                return true;
                            }
                        }
                    }

                    let cs = &CON_SEQS[prev.seq_id as usize];
                    let new_cseq = match cs.len {
                        1 => lookup_con_seq(cs.c[0], base, -1),
                        2 => lookup_con_seq(cs.c[0], cs.c[1], base),
                        _ => -1,
                    };
                    if new_cseq != -1 && (prev.form == form::CON1 || {
                        let c1 = if prev.c1_offset != -1 {
                            self.buf[(p as i32 - 1 - prev.c1_offset) as usize].seq_id
                        } else {
                            -1
                        };
                        let vseq = self.buf[(p as i32 - 1 - prev.v_offset) as usize].seq_id;
                        valid_c1_vowel_c2(c1, vseq, new_cseq)
                    }) {
                        if prev.form == form::CON1 {
                            self.buf[p].form = form::CON1;
                            self.buf[p].c1_offset = 0;
                            self.buf[p].v_offset = -1;
                            self.buf[p].c2_offset = -1;
                            self.buf[p].seq_id = new_cseq;
                        } else {
                            self.buf[p].form = prev.form;
                            self.buf[p].c1_offset = if prev.form == form::CON_END1 {
                                -1
                            } else {
                                prev.c1_offset + 1
                            };
                            self.buf[p].v_offset = prev.v_offset + 1;
                            self.buf[p].c2_offset = 0;
                            self.buf[p].seq_id = new_cseq;
                        }
                    } else {
                        self.buf[p].form = form::NON_VN;
                    }
                }
            }
            form::VOW1 | form::VOW2 => {
                let mut v_seq = prev.seq_id;
                let mut v_eff = v_seq;
                if v_seq == 38 || v_seq == 43 {
                    v_eff = 44;
                }
                let c1 = if prev.c1_offset != -1 {
                    self.buf[(p as i32 - 1 - prev.c1_offset) as usize].seq_id
                } else {
                    -1
                };
                let c2 = lookup_con_seq(base, -1, -1);
                if valid_c1_vowel_c2(c1, v_eff, c2) {
                    let mut changed = false;
                    if v_seq == 43 {
                        self.mark_change(self.pos - 1);
                        self.buf[p - 1].vn_sym = 121;
                        self.buf[p - 1].seq_id = 44;
                        changed = true;
                    } else if v_seq == 38 {
                        self.mark_change(self.pos - 2);
                        self.buf[p - 2].vn_sym = 155;
                        self.buf[p - 2].seq_id = 10;
                        self.buf[p - 1].seq_id = 44;
                        changed = true;
                    }
                    let old_form = self.buf[p - 1].form;
                    self.buf[p].form = if old_form == form::VOW1 {
                        form::CON_END1
                    } else {
                        form::CON_END2
                    };
                    self.buf[p].c1_offset = if old_form == form::VOW1 {
                        -1
                    } else {
                        self.buf[p - 1].c1_offset + 1
                    };
                    self.buf[p].v_offset = 1;
                    self.buf[p].c2_offset = 0;
                    self.buf[p].seq_id = c2;
                    v_seq = prev.seq_id;
                    let v_start = self.pos - VOWEL_SEQS[v_seq as usize].len;
                    let old_tp = v_start + self.get_tone_pos(v_seq, true);
                    if self.buf[old_tp as usize].tone != 0 {
                        let new_tp = v_start + self.get_tone_pos(v_eff, false);
                        if new_tp != old_tp {
                            let t = self.buf[old_tp as usize].tone;
                            self.mark_change(new_tp);
                            self.buf[new_tp as usize].tone = t;
                            self.mark_change(old_tp);
                            self.buf[old_tp as usize].tone = 0;
                            return true;
                        }
                    }
                    if changed {
                        return true;
                    }
                } else {
                    self.buf[p].form = form::NON_VN;
                }
            }
            _ => {}
        }

        if self.options.charset == CharsetId::UnicodeCString {
            self.mark_change(self.pos);
            return true;
        }
        false
    }

    /// Appends a vowel (matches `sub_1400E29E0`).
    fn append_vowel(&mut self, e: UkKeyEvent) -> bool {
        self.pos += 1;
        let p = self.pos as usize;
        let mut sym = e.vn_sym;
        if sym != -1 && (sym & 1) == 0 {
            sym += 1;
        }
        if sym < 0 || (sym as usize) >= VN_ALPHA_COUNT {
            return false;
        }
        let base = VN_TO_BASE_NO_TONE[sym as usize];
        let caps = i32::from(sym != e.vn_sym);
        let tone = (sym - base) / 2;

        self.buf[p] = BufEntry {
            form: form::NON_VN,
            c1_offset: -1,
            v_offset: -1,
            c2_offset: -1,
            seq_id: -1,
            caps,
            tone,
            vn_sym: base,
            key_code: e.key_code,
        };

        if p == 0 || !self.options.viet_mode {
            let vseq = lookup_vowel_seq(base, -1, -1);
            if vseq != -1 {
                self.buf[p].form = form::VOW1;
                self.buf[p].v_offset = 0;
                self.buf[p].seq_id = vseq;
            }
            if self.options.viet_mode
                && (self.options.charset == CharsetId::UnicodeCString || !is_alpha_code(e.key_code))
            {
                self.mark_change(self.pos);
                return true;
            }
            return false;
        }

        let prev = self.buf[p - 1];
        match prev.form {
            form::NON_VN | form::CON_END1 | form::CON_END2 => {
                self.buf[p].form = form::NON_VN;
            }
            form::SEPARATOR => {
                let vseq = lookup_vowel_seq(base, -1, -1);
                if vseq != -1 {
                    self.buf[p].form = form::VOW1;
                    self.buf[p].v_offset = 0;
                    self.buf[p].seq_id = vseq;
                }
            }
            form::CON1 => {
                let vseq = lookup_vowel_seq(base, -1, -1);
                if valid_c1_vowel(prev.seq_id, vseq) {
                    self.buf[p].form = form::VOW2;
                    self.buf[p].c1_offset = 1;
                    self.buf[p].v_offset = 0;
                    self.buf[p].c2_offset = -1;
                    self.buf[p].seq_id = vseq;
                    // Move tone from `gi` (cseq 8) onto the new vowel
                    if prev.seq_id == 8 && prev.tone != 0 {
                        if self.buf[p].tone == 0 {
                            self.buf[p].tone = prev.tone;
                        }
                        self.mark_change(self.pos - 1);
                        self.buf[p - 1].tone = 0;
                        return true;
                    }
                } else {
                    self.buf[p].form = form::NON_VN;
                }
            }
            form::VOW1 | form::VOW2 => {
                let pvs = &VOWEL_SEQS[prev.seq_id as usize];
                let v_start = self.pos - pvs.len;
                let old_tp = v_start + self.get_tone_pos(prev.seq_id, true);
                let old_tone = self.buf[old_tp as usize].tone;

                if self.options.extra_consonant_shortcuts {
                    if prev.seq_id == 9 && old_tone == 0 && sym == 143 {
                        let c1_ok = prev.form != form::VOW2
                            || valid_c1_vowel(
                                self.buf[(p as i32 - 1 - prev.c1_offset) as usize].seq_id,
                                44,
                            );
                        if c1_ok {
                            self.mark_change(self.pos - 1);
                            self.buf[p - 1].seq_id = 10;
                            self.buf[p - 1].vn_sym = 155;
                            self.pos -= 1;
                            let mut ne = e;
                            ne.vn_sym = if caps != 0 { 120 } else { 121 };
                            self.append_vowel(ne);
                            return true;
                        }
                    } else if prev.seq_id == 44
                        && old_tone == 0
                        && sym == 143
                        && (prev.key_code == b'U' as i32 || prev.key_code == b'u' as i32)
                    {
                        self.pos -= 1;
                        self.mark_change(self.pos);
                        self.buf[self.pos as usize].seq_id = 45;
                        self.buf[self.pos as usize].vn_sym = 143;
                        return true;
                    } else if prev.seq_id == 45 && old_tone == 0 && sym == 143 {
                        self.mark_change(self.pos - 2);
                        self.buf[p - 2].seq_id = 9;
                        self.buf[p - 2].vn_sym = 143;
                        self.buf[p - 1].seq_id = 39;
                        self.buf[p - 1].vn_sym = 143;
                        self.pos -= 1;
                        return true;
                    }
                }

                let new_vseq = if (sym == base || old_tone == 0) && pvs.len != 3 {
                    match pvs.len {
                        2 => lookup_vowel_seq(pvs.v[0], pvs.v[1], base),
                        _ => lookup_vowel_seq(pvs.v[0], base, -1),
                    }
                } else {
                    -1
                };

                let c1_ok = prev.form != form::VOW2
                    || (new_vseq != -1
                        && valid_c1_vowel(
                            self.buf[(p as i32 - 1 - prev.c1_offset) as usize].seq_id,
                            new_vseq,
                        ));

                if new_vseq != -1 && c1_ok {
                    let mut final_seq = new_vseq;
                    let mut uo_adjusted = false;
                    if final_seq == 58 || final_seq == 59 {
                        self.mark_change(self.pos - 2);
                        final_seq = if final_seq == 59 { 67 } else { 66 };
                        self.buf[p - 2].seq_id = 10;
                        self.buf[p - 2].vn_sym = 155;
                        self.buf[p - 1].seq_id = 44;
                        uo_adjusted = true;
                    } else if final_seq == 64 || final_seq == 65 {
                        self.mark_change(self.pos - 1);
                        final_seq = if final_seq == 65 { 67 } else { 66 };
                        self.buf[p - 1].seq_id = 44;
                        self.buf[p - 1].vn_sym = 121;
                        uo_adjusted = true;
                    }

                    self.buf[p].form = prev.form;
                    self.buf[p].c1_offset = if prev.form == form::VOW2 {
                        prev.c1_offset + 1
                    } else {
                        -1
                    };
                    self.buf[p].v_offset = 0;
                    self.buf[p].c2_offset = -1;
                    self.buf[p].seq_id = final_seq;
                    self.buf[p].tone = 0;

                    if old_tone != 0 {
                        let new_tp = v_start + self.get_tone_pos(final_seq, true);
                        if new_tp != old_tp {
                            self.mark_change(old_tp);
                            self.buf[old_tp as usize].tone = 0;
                            self.mark_change(new_tp);
                            self.buf[new_tp as usize].tone = if tone == 0 { old_tone } else { tone };
                            return true;
                        }
                        if tone != 0 && tone != old_tone {
                            self.mark_change(old_tp);
                            self.buf[old_tp as usize].tone = tone;
                            return true;
                        }
                    } else if tone != 0 {
                        let new_tp = v_start + self.get_tone_pos(final_seq, true);
                        self.mark_change(new_tp);
                        self.buf[new_tp as usize].tone = tone;
                        return true;
                    }

                    if uo_adjusted {
                        self.mark_change(self.pos);
                        return true;
                    }
                } else {
                    self.buf[p].form = form::NON_VN;
                }
            }
            _ => {
                self.buf[p].form = form::NON_VN;
            }
        }

        if self.options.charset == CharsetId::UnicodeCString || !is_alpha_code(e.key_code) {
            self.mark_change(self.pos);
            return true;
        }
        false
    }

    /// Applies circumflex roof mark (`a->â, e->ê, o->ô`, matches `sub_1400E0D50`).
    fn process_roof(&mut self, e: UkKeyEvent, out_bytes: &mut Vec<u8>) -> bool {
        if !self.options.viet_mode || self.pos < 0 {
            return self.append_event(e, out_bytes);
        }
        let p = self.pos as usize;
        let v_off = self.buf[p].v_offset;
        if v_off < 0 {
            return self.append_event(e, out_bytes);
        }
        let target_base = match e.ev_type {
            ev::ROOF_A => 13,  // â
            ev::ROOF_E => 57,  // ê
            ev::ROOF_O => 109, // ô
            _ => -1,
        };
        let v_idx = self.pos - v_off;
        let old_seq = self.buf[v_idx as usize].seq_id;
        let vs = &VOWEL_SEQS[old_seq as usize];
        let v_start = v_idx - vs.len;
        let old_tp = v_start + 1 + self.get_tone_pos(old_seq, v_idx == self.pos);
        let old_tone = self.buf[old_tp as usize].tone;

        let special_uo = matches!(old_seq, 43 | 44 | 64 | 66)
            && bit_test_u32(UO_SEQ_MASK, old_seq - 43);
        let new_seq = if special_uo {
            lookup_vowel_seq(143, 109, vs.v[2])
        } else {
            vs.with_roof
        };

        let first_pos = v_start + 1;
        let mut undo = false;
        let resolved_seq;

        if new_seq != -1 {
            let nvs = &VOWEL_SEQS[new_seq as usize];
            if target_base != -1 && nvs.v[nvs.roof_pos as usize] != target_base {
                return self.append_event(e, out_bytes);
            }
            let c1 = if self.buf[p].c1_offset != -1 {
                self.buf[(self.pos - self.buf[p].c1_offset) as usize].seq_id
            } else {
                -1
            };
            let c2 = if self.buf[p].c2_offset != -1 {
                self.buf[(self.pos - self.buf[p].c2_offset) as usize].seq_id
            } else {
                -1
            };
            if !valid_c1_vowel_c2(c1, new_seq, c2) {
                return self.append_event(e, out_bytes);
            }
            let ch_pos = if special_uo {
                v_start
            } else {
                v_start + nvs.roof_pos
            } + 1;
            if !self.options.free_marking && ch_pos != self.pos {
                return self.append_event(e, out_bytes);
            }
            self.mark_change(ch_pos);
            if special_uo {
                self.buf[first_pos as usize].vn_sym = 143;
                self.buf[(v_start + 2) as usize].vn_sym = 109;
            } else {
                self.buf[ch_pos as usize].vn_sym = nvs.v[nvs.roof_pos as usize];
            }
            resolved_seq = new_seq;
        } else {
            // Undo existing roof mark
            if vs.roof_pos == -1 {
                return self.append_event(e, out_bytes);
            }
            let rp = (v_start + vs.roof_pos + 1) as usize;
            let cur_sym = self.buf[rp].vn_sym;
            if target_base != -1 && cur_sym != target_base {
                return self.append_event(e, out_bytes);
            }
            let unroofed = match cur_sym {
                13 => 1,  // â -> a
                57 => 45, // ê -> e
                _ => 97,  // ô -> o
            };
            if !self.options.free_marking && rp as i32 != self.pos {
                return self.append_event(e, out_bytes);
            }
            self.mark_change(rp as i32);
            self.buf[rp].vn_sym = unroofed;
            let v1 = if vs.len >= 2 {
                self.buf[(v_start + 2) as usize].vn_sym
            } else {
                -1
            };
            let v2 = if vs.len == 3 {
                self.buf[(v_start + 3) as usize].vn_sym
            } else {
                -1
            };
            resolved_seq = lookup_vowel_seq(self.buf[first_pos as usize].vn_sym, v1, v2);
            undo = true;
        }

        let rvs = &VOWEL_SEQS[resolved_seq as usize];
        for i in 0..rvs.len {
            self.buf[(first_pos + i) as usize].seq_id = rvs.prefix_seq[i as usize];
        }
        let new_tp = v_start + 1 + self.get_tone_pos(resolved_seq, v_idx == self.pos);
        if old_tp != new_tp && old_tone != 0 {
            self.mark_change(new_tp);
            self.buf[new_tp as usize].tone = old_tone;
            self.mark_change(old_tp);
            self.buf[old_tp as usize].tone = 0;
        }
        if undo {
            self.d_state = 0;
            self.append_event(e, out_bytes);
            self.reprocess_flag = true;
        }
        true
    }

    /// Applies horn/breve mark (`u->ư, o->ơ, a->ă`, matches `sub_1400E11B0`).
    fn process_hook(&mut self, e: UkKeyEvent, out_bytes: &mut Vec<u8>) -> bool {
        if !self.options.viet_mode || self.pos < 0 {
            return self.append_event(e, out_bytes);
        }
        let p = self.pos as usize;
        let v_off = self.buf[p].v_offset;
        if v_off < 0 {
            return self.append_event(e, out_bytes);
        }
        let v_idx = self.pos - v_off;
        let old_seq = self.buf[v_idx as usize].seq_id;
        let vs = &VOWEL_SEQS[old_seq as usize];

        if vs.len > 1
            && e.ev_type != ev::BOWL
            && (vs.v[0] == 143 || vs.v[0] == 155)
            && bit_test_u32(UO_SECOND_VOWEL_MASK, vs.v[1] - 97)
        {
            return self.process_uo_hook(e, out_bytes);
        }

        let v_start = v_idx - vs.len;
        let first_pos = v_start + 1;
        let old_tp = first_pos + self.get_tone_pos(old_seq, v_idx == self.pos);
        let old_tone = self.buf[old_tp as usize].tone;

        let new_seq = vs.with_hook;
        let resolved_seq;
        let mut undo = false;

        if new_seq != -1 {
            let nvs = &VOWEL_SEQS[new_seq as usize];
            let target = nvs.v[nvs.hook_pos as usize];
            let ok_ev = match e.ev_type {
                ev::HOOK_U => target == 155,
                ev::HOOK_O => target == 121,
                ev::BOWL => target == 25,
                ev::HOOK_UO => target != 25,
                _ => true,
            };
            if !ok_ev {
                return self.append_event(e, out_bytes);
            }
            let c1 = if self.buf[p].c1_offset != -1 {
                self.buf[(self.pos - self.buf[p].c1_offset) as usize].seq_id
            } else {
                -1
            };
            let c2 = if self.buf[p].c2_offset != -1 {
                self.buf[(self.pos - self.buf[p].c2_offset) as usize].seq_id
            } else {
                -1
            };
            if !valid_c1_vowel_c2(c1, new_seq, c2) {
                return self.append_event(e, out_bytes);
            }
            let ch_pos = first_pos + nvs.hook_pos;
            if !self.options.free_marking && ch_pos != self.pos {
                return self.append_event(e, out_bytes);
            }
            self.mark_change(ch_pos);
            self.buf[ch_pos as usize].vn_sym = target;
            resolved_seq = new_seq;
        } else {
            // Undo existing hook/breve
            if vs.hook_pos == -1 {
                return self.append_event(e, out_bytes);
            }
            let hp = first_pos + vs.hook_pos;
            let cur_sym = self.buf[hp as usize].vn_sym;
            if !self.options.free_marking && hp != self.pos {
                return self.append_event(e, out_bytes);
            }
            let ok_ev = match e.ev_type {
                ev::HOOK_U => cur_sym == 155,
                ev::HOOK_O => cur_sym == 121,
                ev::BOWL => cur_sym == 25,
                ev::HOOK_UO => cur_sym != 25,
                _ => true,
            };
            if !ok_ev {
                return self.append_event(e, out_bytes);
            }
            let unhooked = match cur_sym {
                25 => 1,    // ă -> a
                155 => 143, // ư -> u
                _ => 97,    // ơ -> o
            };
            self.mark_change(hp);
            self.buf[hp as usize].vn_sym = unhooked;
            let v1 = if vs.len >= 2 {
                self.buf[(v_start + 2) as usize].vn_sym
            } else {
                -1
            };
            let v2 = if vs.len == 3 {
                self.buf[(v_start + 3) as usize].vn_sym
            } else {
                -1
            };
            resolved_seq = lookup_vowel_seq(self.buf[first_pos as usize].vn_sym, v1, v2);
            undo = true;
        }

        let rvs = &VOWEL_SEQS[resolved_seq as usize];
        for i in 0..rvs.len {
            self.buf[(first_pos + i) as usize].seq_id = rvs.prefix_seq[i as usize];
        }
        let new_tp = first_pos + self.get_tone_pos(resolved_seq, v_idx == self.pos);
        if old_tp != new_tp && old_tone != 0 {
            self.mark_change(new_tp);
            self.buf[new_tp as usize].tone = old_tone;
            self.mark_change(old_tp);
            self.buf[old_tp as usize].tone = 0;
        }
        if undo {
            self.d_state = 0;
            self.append_event(e, out_bytes);
            self.reprocess_flag = true;
        }
        true
    }

    /// Special horn handling for `uo`/`uô`/`uơ`/`ươ` sequences (matches `sub_1400E4A50`).
    fn process_uo_hook(&mut self, e: UkKeyEvent, out_bytes: &mut Vec<u8>) -> bool {
        let p = self.pos as usize;
        if !self.options.free_marking && self.buf[p].v_offset != 0 {
            return self.append_event(e, out_bytes);
        }
        let v_idx = self.pos - self.buf[p].v_offset;
        let old_seq = self.buf[v_idx as usize].seq_id;
        let vs = &VOWEL_SEQS[old_seq as usize];
        let v_start = v_idx - vs.len;
        let first_pos = v_start + 1;
        let old_tp = first_pos + self.get_tone_pos(old_seq, v_idx == self.pos);
        let old_tone = self.buf[old_tp as usize].tone;

        let new_seq;
        let mut undo = false;

        if e.ev_type == ev::HOOK_U {
            if vs.v[0] == 143 {
                new_seq = vs.with_hook;
                self.mark_change(first_pos);
                self.buf[first_pos as usize].vn_sym = 155;
            } else {
                new_seq = lookup_vowel_seq(143, 97, vs.v[2]);
                self.mark_change(first_pos);
                self.buf[first_pos as usize].vn_sym = 143;
                self.buf[(v_start + 2) as usize].vn_sym = 97;
                undo = true;
            }
        } else if e.ev_type == ev::HOOK_O {
            if vs.v[1] == 97 || vs.v[1] == 109 {
                if v_idx == self.pos
                    && vs.len == 2
                    && self.buf[p].form == form::VOW2
                    && self.buf[p - 1].seq_id == 26
                {
                    new_seq = vs.with_hook;
                    self.mark_change(v_start + 2);
                    self.buf[(v_start + 2) as usize].vn_sym = 121;
                } else {
                    new_seq = lookup_vowel_seq(155, 121, vs.v[2]);
                    if vs.v[0] == 143 {
                        self.mark_change(first_pos);
                        self.buf[first_pos as usize].vn_sym = 155;
                    } else {
                        self.mark_change(v_start + 2);
                    }
                    self.buf[(v_start + 2) as usize].vn_sym = 121;
                }
            } else {
                new_seq = lookup_vowel_seq(143, 97, vs.v[2]);
                if vs.v[0] == 155 {
                    self.mark_change(first_pos);
                    self.buf[first_pos as usize].vn_sym = 143;
                } else {
                    self.mark_change(v_start + 2);
                }
                self.buf[(v_start + 2) as usize].vn_sym = 97;
                undo = true;
            }
        } else if vs.v[0] == 143 {
            if vs.v[1] == 97 || vs.v[1] == 109 {
                let c1_prev = self.buf[p - 1].seq_id;
                if (old_seq == 36 || old_seq == 37)
                    && v_idx == self.pos
                    && self.buf[p].form == form::VOW2
                    && (c1_prev == 10 || c1_prev == 26)
                {
                    new_seq = 38;
                    self.mark_change(v_start + 2);
                    self.buf[(v_start + 2) as usize].vn_sym = 121;
                } else {
                    let mid = vs.with_hook;
                    self.mark_change(first_pos);
                    self.buf[first_pos as usize].vn_sym = 155;
                    self.buf[(v_start + 2) as usize].vn_sym = 121;
                    new_seq = VOWEL_SEQS[mid as usize].with_hook;
                }
            } else {
                new_seq = vs.with_hook;
                self.mark_change(first_pos);
                self.buf[first_pos as usize].vn_sym = 155;
            }
        } else if vs.v[1] == 97 {
            new_seq = vs.with_hook;
            self.mark_change(v_start + 2);
            self.buf[(v_start + 2) as usize].vn_sym = 121;
        } else {
            new_seq = lookup_vowel_seq(143, 97, vs.v[2]);
            self.mark_change(first_pos);
            self.buf[first_pos as usize].vn_sym = 143;
            self.buf[(v_start + 2) as usize].vn_sym = 97;
            undo = true;
        }

        let nvs = &VOWEL_SEQS[new_seq as usize];
        for i in 0..nvs.len {
            self.buf[(first_pos + i) as usize].seq_id = nvs.prefix_seq[i as usize];
        }
        let new_tp = first_pos + self.get_tone_pos(new_seq, v_idx == self.pos);
        if old_tp != new_tp && old_tone != 0 {
            self.mark_change(new_tp);
            self.buf[new_tp as usize].tone = old_tone;
            self.mark_change(old_tp);
            self.buf[old_tp as usize].tone = 0;
        }
        if undo {
            self.d_state = 0;
            self.append_event(e, out_bytes);
            self.reprocess_flag = true;
        }
        true
    }

    /// Applies or toggles stroke `d <-> đ` (matches `sub_1400E1AC0`).
    fn process_d_mark(&mut self, e: UkKeyEvent, out_bytes: &mut Vec<u8>) -> bool {
        if !self.options.viet_mode || self.pos < 0 {
            return self.append_event(e, out_bytes);
        }
        let p = self.pos as usize;
        if self.buf[p].form == form::NON_VN && self.buf[p].vn_sym == 41 {
            let prev_is_vowel = p > 0
                && self.buf[p - 1].vn_sym != -1
                && is_vowel_sym(self.buf[p - 1].vn_sym);
            if !prev_is_vowel {
                self.d_state = 1;
                self.mark_change(self.pos);
                self.buf[p].vn_sym = 43;
                self.buf[p].seq_id = 4;
                self.buf[p].form = form::CON1;
                self.buf[p].c1_offset = 0;
                self.buf[p].v_offset = -1;
                self.buf[p].c2_offset = -1;
                return true;
            }
        }
        let c1_off = self.buf[p].c1_offset;
        if c1_off >= 0 && (self.options.free_marking || c1_off == 0) {
            let c1_pos = (self.pos - c1_off) as usize;
            if self.buf[c1_pos].seq_id == 3 {
                self.mark_change(c1_pos as i32);
                self.buf[c1_pos].seq_id = 4;
                self.buf[c1_pos].vn_sym = 43;
                self.d_state = 1;
                return true;
            }
            if self.buf[c1_pos].seq_id == 4 {
                self.mark_change(c1_pos as i32);
                self.buf[c1_pos].seq_id = 3;
                self.buf[c1_pos].vn_sym = 41;
                self.d_state = 0;
                self.append_event(e, out_bytes);
                self.reprocess_flag = true;
                return true;
            }
        }
        self.append_event(e, out_bytes)
    }

    /// Applies or toggles tone marks `0..=5` (matches `sub_1400E0B30`).
    fn process_tone(&mut self, e: UkKeyEvent, out_bytes: &mut Vec<u8>) -> bool {
        if !self.options.viet_mode || self.pos < 0 {
            return self.append_event(e, out_bytes);
        }
        let p = self.pos as usize;
        // Special case: `gi` (8) or `gin` (9)
        if self.buf[p].form == form::CON1 && (self.buf[p].seq_id == 8 || self.buf[p].seq_id == 9) {
            let tp = if self.buf[p].seq_id == 8 { p } else { p - 1 };
            if self.buf[tp].tone == 0 && e.tone == 0 {
                return self.append_event(e, out_bytes);
            }
            self.mark_change(tp as i32);
            if self.buf[tp].tone == e.tone {
                self.buf[tp].tone = 0;
                self.d_state = 0;
                self.append_event(e, out_bytes);
                self.reprocess_flag = true;
            } else {
                self.buf[tp].tone = e.tone;
            }
            return true;
        }
        let v_off = self.buf[p].v_offset;
        if v_off < 0 {
            return self.append_event(e, out_bytes);
        }
        let v_idx = self.pos - v_off;
        let v_seq = self.buf[v_idx as usize].seq_id;
        let vs = &VOWEL_SEQS[v_seq as usize];
        if self.options.spell_check_enabled && !self.options.free_marking && !vs.can_stand_alone {
            return self.append_event(e, out_bytes);
        }
        // Only acute(1) and dot(5) allowed on syllables ending in c/ch/p/t
        if (self.buf[p].form == form::CON_END1 || self.buf[p].form == form::CON_END2)
            && bit_test_u32(SPELL_CHECK_END_CON_MASK, self.buf[p].seq_id)
            && (2..=4).contains(&e.tone)
        {
            return self.append_event(e, out_bytes);
        }
        let v_start = v_idx - vs.len + 1;
        let tp = (v_start + self.get_tone_pos(v_seq, v_idx == self.pos)) as usize;
        if self.buf[tp].tone == 0 && e.tone == 0 {
            return self.append_event(e, out_bytes);
        }
        self.mark_change(tp as i32);
        if self.buf[tp].tone == e.tone {
            self.buf[tp].tone = 0;
            self.d_state = 0;
            self.append_event(e, out_bytes);
            self.reprocess_flag = true;
        } else {
            self.buf[tp].tone = e.tone;
        }
        true
    }

    /// Handles Telex `w` toggling between hook/breve modifier and standalone `ư` (`sub_1400E1F30`).
    fn process_telex_w(&mut self, e: &mut UkKeyEvent, out_bytes: &mut Vec<u8>) -> bool {
        if !self.options.viet_mode {
            return self.append_event(*e, out_bytes);
        }
        if self.last_w_was_u_horn {
            e.ev_type = ev::MAP_CHAR;
            e.ch_type = ch_type::VN_CHAR;
            e.vn_sym = if is_upper_code(e.key_code) { 154 } else { 155 };
            let res = self.process_map_char(e, out_bytes);
            if !res {
                if self.pos >= 0 {
                    self.pos -= 1;
                }
                self.last_w_was_u_horn = false;
                e.ev_type = ev::HOOK_BOWL;
                return self.process_hook(*e, out_bytes);
            }
            return true;
        }
        e.ev_type = ev::HOOK_BOWL;
        self.last_w_was_u_horn = false;
        let res = self.process_hook(*e, out_bytes);
        if !res {
            if self.pos >= 0 {
                self.pos -= 1;
            }
            e.ev_type = ev::MAP_CHAR;
            e.ch_type = ch_type::VN_CHAR;
            e.vn_sym = if is_upper_code(e.key_code) { 154 } else { 155 };
            self.last_w_was_u_horn = true;
            return self.process_map_char(e, out_bytes);
        }
        true
    }

    /// Handles direct mapped characters like Telex `[` -> `ơ`, `]` -> `ư`, `w` -> `ư` (`sub_1400E1C60`).
    fn process_map_char(&mut self, e: &mut UkKeyEvent, out_bytes: &mut Vec<u8>) -> bool {
        if self.caps_lock && !is_alpha_code(e.key_code) && e.vn_sym != -1 {
            e.vn_sym = if (e.vn_sym & 1) != 0 {
                e.vn_sym - 1
            } else {
                e.vn_sym + 1
            };
        }
        let _ = self.append_event(*e, out_bytes);
        if !self.options.viet_mode {
            return false;
        }
        if self.pos < 0 {
            return false;
        }
        let p = self.pos as usize;
        if self.buf[p].form > form::SEPARATOR {
            return true;
        }
        // Check double-tap undo (e.g. `ww` -> `w`, `[[` -> `[`)
        let cur = self.buf[p];
        self.pos -= 1;
        let mut undone = false;
        if self.pos >= 0 {
            let prev = self.buf[self.pos as usize];
            if prev.vn_sym == e.vn_sym || (prev.caps != 0 && prev.vn_sym - 1 == e.vn_sym) {
                if !matches!(prev.form, form::VOW1 | form::VOW2) || prev.v_offset < 0 {
                    self.mark_change(self.pos);
                    self.pos -= 1;
                } else {
                    let v_idx = self.pos - prev.v_offset;
                    let v_seq = if v_idx >= 0 && (v_idx as usize) < MAX_BUF_SIZE {
                        self.buf[v_idx as usize].seq_id
                    } else {
                        -1
                    };
                    if !(0..VOWEL_SEQ_COUNT as i32).contains(&v_seq) {
                        self.mark_change(self.pos);
                        self.pos -= 1;
                    } else {
                        let v_start = v_idx - VOWEL_SEQS[v_seq as usize].len + 1;
                        let old_tp_i = v_start + self.get_tone_pos(v_seq, v_idx == self.pos);
                        let old_tp = old_tp_i as usize;
                        let old_tone = if old_tp_i >= 0 && old_tp < MAX_BUF_SIZE {
                            self.buf[old_tp].tone
                        } else {
                            0
                        };
                        self.mark_change(self.pos);
                        self.pos -= 1;
                        if old_tone != 0
                            && self.pos >= 0
                            && matches!(
                                self.buf[self.pos as usize].form,
                                form::VOW1 | form::VOW2
                            )
                        {
                            let nseq = self.buf[self.pos as usize].seq_id;
                            if (0..VOWEL_SEQ_COUNT as i32).contains(&nseq) {
                                let new_tp_i = v_start + self.get_tone_pos(nseq, true);
                                let new_tp = new_tp_i as usize;
                                if new_tp_i >= 0 && new_tp < MAX_BUF_SIZE && new_tp != old_tp {
                                    self.mark_change(new_tp_i);
                                    self.buf[new_tp].tone = old_tone;
                                    self.mark_change(old_tp_i);
                                    self.buf[old_tp].tone = 0;
                                }
                            }
                        }
                    }
                }
                undone = true;
            }
        }
        e.ev_type = ev::NORMAL;
        e.ch_type = key_category(e.key_code);
        e.vn_sym = unicode_to_alpha_sym(e.key_code);
        if undone {
            if cur.caps != 0 {
                if e.vn_sym != -1 && (e.vn_sym & 1) == 0 {
                    e.vn_sym += 1;
                }
                if e.vn_sym != -1 {
                    e.vn_sym -= 1;
                }
                e.key_code = to_upper_code(e.key_code);
            } else {
                if e.vn_sym != -1 && (e.vn_sym & 1) == 0 {
                    e.vn_sym += 1;
                }
                e.key_code = to_lower_code(e.key_code);
            }
            self.append_event(*e, out_bytes);
            self.d_state = 0;
            self.reprocess_flag = true;
            true
        } else {
            self.append_event(*e, out_bytes)
        }
    }

    /// Escapes the next diacritic keystroke (`\` in VIQR, matches `sub_1400E2030`).
    fn process_escape(&mut self, e: UkKeyEvent, out_bytes: &mut Vec<u8>) -> bool {
        if self.options.viet_mode && self.pos >= 0 && self.buf[self.pos as usize].form > form::SEPARATOR {
            self.escape_next = true;
        }
        self.append_event(e, out_bytes)
    }

    /// Handles word separators: macro expansion, auto-non-vn-restore, and boundary reset (`sub_1400E50B0`).
    fn process_separator(&mut self, e: UkKeyEvent, out_bytes: &mut Vec<u8>) -> bool {
        self.last_w_was_u_horn = false;
        if self.options.macro_enabled && self.try_expand_macro(e, out_bytes) {
            return true;
        }
        let mut restored = false;
        let mut restored_bytes = Vec::new();
        if self.options.auto_non_vn_restore && self.d_state == 0 && self.pos >= 0 && !self.restoring {
            if self.options.spell_check_enabled && !self.is_current_word_valid() {
                let mut bs = 0usize;
                if self.restore_key_strokes_internal(&mut bs, &mut restored_bytes) {
                    self.pending_backspaces = bs;
                    self.auto_restored = true;
                    self.macro_applied = true;
                    restored = true;
                }
            }
        }
        self.pos += 1;
        let p = self.pos as usize;
        let norm_sym = if e.vn_sym == -1 {
            -1
        } else if (e.vn_sym & 1) == 0 {
            e.vn_sym + 1
        } else {
            e.vn_sym
        };
        self.buf[p] = BufEntry {
            form: form::SEPARATOR,
            c1_offset: -1,
            v_offset: -1,
            c2_offset: -1,
            seq_id: -1,
            caps: i32::from(norm_sym != e.vn_sym),
            tone: 0,
            vn_sym: norm_sym,
            key_code: e.key_code,
        };
        if restored {
            restored_bytes.push(e.key_code as u8);
            *out_bytes = restored_bytes;
            true
        } else {
            false
        }
    }

    fn is_current_word_valid(&self) -> bool {
        if self.pos < 0 {
            return true;
        }
        let p = self.pos as usize;
        let entry = self.buf[p];
        match entry.form {
            form::NON_VN => false,
            form::VOW1 | form::VOW2 => VOWEL_SEQS[entry.seq_id as usize].can_stand_alone,
            form::CON_END1 | form::CON_END2 => {
                let v_idx = (self.pos - entry.v_offset) as usize;
                let v_seq = self.buf[v_idx].seq_id;
                if !VOWEL_SEQS[v_seq as usize].can_stand_alone {
                    return false;
                }
                let c1 = if entry.c1_offset != -1 {
                    self.buf[(self.pos - entry.c1_offset) as usize].seq_id
                } else {
                    -1
                };
                if !valid_c1_vowel_c2(c1, v_seq, entry.seq_id) {
                    return false;
                }
                if bit_test_u32(SPELL_CHECK_END_CON_MASK, entry.seq_id) {
                    let v_start = v_idx as i32 - VOWEL_SEQS[v_seq as usize].len;
                    let tp = (v_start + 1 + self.get_tone_pos(v_seq, false)) as usize;
                    if (2..=4).contains(&self.buf[tp].tone) {
                        return false;
                    }
                }
                true
            }
            _ => true,
        }
    }

    /// Attempts to expand a macro ending at `self.pos` (matches `sub_1400E3B80`).
    fn try_expand_macro(&mut self, sep_event: UkKeyEvent, out_bytes: &mut Vec<u8>) -> bool {
        if self.shift_down && (sep_event.key_code == 32 || sep_event.key_code == 13) {
            return false;
        }
        if self.pos < 0 || self.macros.is_empty() {
            return false;
        }
        let mut start = self.pos;
        let mut word: Vec<u32> = Vec::with_capacity(16);
        let mut found: Option<(i32, Vec<u32>)> = None;

        while start >= 0 {
            let len = self.pos - start + 1;
            if len >= 16 {
                break;
            }
            let mut idx = start;
            while idx >= 0 && self.buf[idx as usize].form != form::SEPARATOR {
                if self.pos - idx + 1 >= 16 {
                    break;
                }
                idx -= 1;
            }
            if idx >= 0 && self.buf[idx as usize].form != form::SEPARATOR {
                break;
            }
            word.clear();
            let sym_start = idx + 1;
            for j in sym_start..=self.pos {
                word.push(self.buf[j as usize].to_internal());
            }
            if let Some(exp) = self
                .macros
                .lookup_with_case(&word, self.options.auto_upcase_macro)
            {
                found = Some((sym_start, exp));
                break;
            }
            if idx >= 0 {
                let mut with_sep = Vec::with_capacity(word.len() + 1);
                with_sep.push(self.buf[idx as usize].to_internal());
                with_sep.extend_from_slice(&word);
                if let Some(exp) = self
                    .macros
                    .lookup_with_case(&with_sep, self.options.auto_upcase_macro)
                {
                    found = Some((idx, exp));
                    break;
                }
            }
            start = idx - 1;
        }

        let Some((replace_from, mut expanded)) = found else {
            return false;
        };
        self.mark_change(replace_from);
        let sep_code = if sep_event.vn_sym == -1 {
            sep_event.key_code as u32
        } else {
            (sep_event.vn_sym + 0x10000) as u32
        };
        expanded.push(sep_code);
        *out_bytes = encode_internal_slice(self.options.charset, &expanded);
        self.pos = -1;
        self.hist_pos = -1;
        self.d_state = 0;
        self.escape_next = false;
        self.macro_applied = true;
        true
    }

    /// Replays raw un-transformed keystrokes for the current word (`sub_1400E5410`).
    fn restore_key_strokes_internal(&mut self, backspaces: &mut usize, raw_bytes: &mut Vec<u8>) -> bool {
        self.output_is_raw = true;
        let mut p = self.pos;
        let mut has_vn_mod = false;
        while p >= 0 && self.buf[p as usize].form != form::SEPARATOR {
            let e = self.buf[p as usize];
            if e.vn_sym != -1 {
                let is_v = is_vowel_sym(e.vn_sym);
                if (is_v && e.tone != 0) || e.vn_sym != VN_TO_PLAIN_BASE[e.vn_sym as usize] {
                    has_vn_mod = true;
                    break;
                }
            }
            p -= 1;
        }
        if !has_vn_mod {
            *backspaces = 0;
            return false;
        }
        self.last_change_pos = self.pos + 1;
        self.pending_backspaces = 0;
        let mut hp = self.hist_pos;
        let mut any_modified = false;
        while hp >= 0 {
            let he = self.hist[hp as usize];
            if he.event.ch_type == ch_type::WORD_SEP {
                break;
            }
            if he.modified {
                any_modified = true;
            }
            hp -= 1;
        }
        if !any_modified {
            *backspaces = 0;
            return false;
        }
        let h_start = (hp + 1) as usize;
        while self.pos >= 0 && self.buf[self.pos as usize].form != form::SEPARATOR {
            self.pos -= 1;
        }
        self.mark_change(self.pos + 1);
        *backspaces = self.pending_backspaces;
        self.restoring = true;
        raw_bytes.clear();
        let mut dummy = Vec::new();
        for i in h_start..=(self.hist_pos as usize) {
            let ch = self.hist[i].event.key_code;
            if (0..=255).contains(&ch) {
                raw_bytes.push(ch as u8);
            }
            let raw_ev = self.input.key_event_raw(ch);
            self.hist[i].modified = false;
            self.append_event(raw_ev, &mut dummy);
        }
        self.restoring = false;
        true
    }
}
