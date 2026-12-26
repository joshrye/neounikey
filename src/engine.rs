//! Core Vietnamese typing engine (`UkEngine`).
//!
//! Faithful 1:1 port of UniKeyNT 4.6 RC2's `UkEngine` (`0x1400E0B30..0x1400E578F`).

use crate::charsets::{
    CharsetEncoder, CharsetId, ConvertOptions, cp1252_byte_to_internal, double_table,
    encoded_len_of_internal, internal_to_unicode, internal_to_upper, push_utf16_scalar,
    single_table, unicode_to_alpha_sym, wincp1258_table,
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

#[inline]
fn bit_test_u32(mask: u32, bit: i32) -> bool {
    (0..32).contains(&bit) && (mask & (1u32 << bit)) != 0
}

#[inline]
fn bit_test_u64(mask: u64, bit: i32) -> bool {
    (0..64).contains(&bit) && (mask & (1u64 << bit)) != 0
}

const VOWEL_BASES: [i32; 12] = [1, 13, 25, 45, 57, 75, 97, 109, 121, 143, 155, 173];

const fn build_vowel_sym_id() -> [i8; VN_ALPHA_COUNT] {
    let mut t = [-1i8; VN_ALPHA_COUNT];
    let mut i = 0usize;
    while i < VOWEL_BASES.len() {
        t[VOWEL_BASES[i] as usize] = i as i8;
        i += 1;
    }
    t
}

const VOWEL_SYM_ID: [i8; VN_ALPHA_COUNT] = build_vowel_sym_id();

const fn vowel_id_of(sym: i32) -> i8 {
    if (sym as u32) < VN_ALPHA_COUNT as u32 {
        VOWEL_SYM_ID[sym as usize]
    } else {
        -1
    }
}

const fn build_vowel_single() -> [i8; 12] {
    let mut t = [-1i8; 12];
    let mut i = 0usize;
    while i < VOWEL_SEQ_COUNT {
        let vs = VOWEL_SEQS[i];
        if vs.len == 1 {
            let i0 = vowel_id_of(vs.v[0]);
            if i0 < 0 {
                panic!("unknown vowel");
            }
            t[i0 as usize] = i as i8;
        }
        i += 1;
    }
    t
}

const fn build_vowel_pair() -> [[i8; 12]; 12] {
    let mut t = [[-1i8; 12]; 12];
    let mut i = 0usize;
    while i < VOWEL_SEQ_COUNT {
        let vs = VOWEL_SEQS[i];
        if vs.len == 2 {
            let i0 = vowel_id_of(vs.v[0]);
            let i1 = vowel_id_of(vs.v[1]);
            if i0 < 0 || i1 < 0 {
                panic!("unknown vowel");
            }
            t[i0 as usize][i1 as usize] = i as i8;
        }
        i += 1;
    }
    t
}

const VOWEL_SINGLE: [i8; 12] = build_vowel_single();
const VOWEL_PAIR: [[i8; 12]; 12] = build_vowel_pair();

const fn build_vowel_extend() -> [[i8; 12]; VOWEL_SEQ_COUNT] {
    let mut t = [[-1i8; 12]; VOWEL_SEQ_COUNT];
    let mut i = 0usize;
    while i < VOWEL_SEQ_COUNT {
        let vs = VOWEL_SEQS[i];
        if vs.len == 2 {
            let p0 = vs.prefix_seq[0];
            let i1 = vowel_id_of(vs.v[1]);
            t[p0 as usize][i1 as usize] = i as i8;
        } else if vs.len == 3 {
            let p1 = vs.prefix_seq[1];
            let i2 = vowel_id_of(vs.v[2]);
            let i0 = vowel_id_of(vs.v[0]);
            let i1 = vowel_id_of(vs.v[1]);
            if VOWEL_PAIR[i0 as usize][i1 as usize] != p1 as i8 {
                panic!("vowel prefix mismatch");
            }
            t[p1 as usize][i2 as usize] = i as i8;
        }
        i += 1;
    }
    t
}

const VOWEL_EXTEND: [[i8; 12]; VOWEL_SEQ_COUNT] = build_vowel_extend();

const CON_BASES: [i32; 20] = [
    37, 39, 41, 43, 71, 73, 75, 89, 91, 93, 95, 133, 135, 137, 139, 141, 143, 167, 171, 185,
];

const fn build_con_sym_id() -> [i8; VN_ALPHA_COUNT] {
    let mut t = [-1i8; VN_ALPHA_COUNT];
    let mut i = 0usize;
    while i < CON_BASES.len() {
        t[CON_BASES[i] as usize] = i as i8;
        i += 1;
    }
    t
}

const CON_SYM_ID: [i8; VN_ALPHA_COUNT] = build_con_sym_id();

const fn con_id_of(sym: i32) -> i8 {
    if (sym as u32) < VN_ALPHA_COUNT as u32 {
        CON_SYM_ID[sym as usize]
    } else {
        -1
    }
}

const fn build_con_single() -> [i8; 20] {
    let mut t = [-1i8; 20];
    let mut i = 0usize;
    while i < CON_SEQ_COUNT {
        let cs = CON_SEQS[i];
        if cs.len == 1 {
            let c0 = con_id_of(cs.c[0]);
            if c0 < 0 {
                panic!("unknown consonant");
            }
            t[c0 as usize] = i as i8;
        }
        i += 1;
    }
    t
}

const CON_SINGLE: [i8; 20] = build_con_single();

const fn build_con_extend() -> [[i8; 20]; CON_SEQ_COUNT] {
    let mut t = [[-1i8; 20]; CON_SEQ_COUNT];
    let mut i = 0usize;
    while i < CON_SEQ_COUNT {
        let cs = CON_SEQS[i];
        if cs.len == 2 {
            let c0 = con_id_of(cs.c[0]);
            let c1 = con_id_of(cs.c[1]);
            let p0 = CON_SINGLE[c0 as usize];
            if p0 < 0 || c1 < 0 {
                panic!("missing con prefix");
            }
            t[p0 as usize][c1 as usize] = i as i8;
        }
        i += 1;
    }
    let mut j = 0usize;
    while j < CON_SEQ_COUNT {
        let cs = CON_SEQS[j];
        if cs.len == 3 {
            let c0 = con_id_of(cs.c[0]);
            let c1 = con_id_of(cs.c[1]);
            let c2 = con_id_of(cs.c[2]);
            let p0 = CON_SINGLE[c0 as usize];
            let p1 = t[p0 as usize][c1 as usize];
            if p1 < 0 || c2 < 0 {
                panic!("missing con2 prefix");
            }
            t[p1 as usize][c2 as usize] = j as i8;
        }
        j += 1;
    }
    t
}

const CON_EXTEND: [[i8; 20]; CON_SEQ_COUNT] = build_con_extend();

const fn build_valid_c2_mask() -> [u32; VOWEL_SEQ_COUNT] {
    let mut m = [0u32; VOWEL_SEQ_COUNT];
    let mut i = 0usize;
    while i < VALID_VOWEL_CON_PAIRS.len() {
        let (v, c) = VALID_VOWEL_CON_PAIRS[i];
        if VOWEL_SEQS[v as usize].complete && CON_SEQS[c as usize].can_end {
            m[v as usize] |= 1u32 << c;
        }
        i += 1;
    }
    m
}

const fn build_qu_allowed_mask() -> u64 {
    let mut m = 0u64;
    let mut i = 0usize;
    while i < QU_ALLOWED_VOWS.len() {
        m |= 1u64 << QU_ALLOWED_VOWS[i];
        i += 1;
    }
    m
}

const VALID_C2_MASK: [u32; VOWEL_SEQ_COUNT] = build_valid_c2_mask();
const QU_ALLOWED_MASK: u64 = build_qu_allowed_mask();

#[inline]
fn lookup_vowel_seq(v0: i32, v1: i32, v2: i32) -> i32 {
    let i0 = vowel_id_of(v0);
    if i0 < 0 {
        return -1;
    }
    if v1 == -1 {
        return VOWEL_SINGLE[i0 as usize] as i32;
    }
    let i1 = vowel_id_of(v1);
    if i1 < 0 {
        return -1;
    }
    let p1 = VOWEL_PAIR[i0 as usize][i1 as usize];
    if v2 == -1 || p1 < 0 {
        return p1 as i32;
    }
    let i2 = vowel_id_of(v2);
    if i2 < 0 {
        return -1;
    }
    VOWEL_EXTEND[p1 as usize][i2 as usize] as i32
}

#[inline]
fn lookup_vowel_extend(prev_seq: i32, sym: i32) -> i32 {
    let id = vowel_id_of(sym);
    if id < 0 {
        return -1;
    }
    VOWEL_EXTEND[prev_seq as usize][id as usize] as i32
}

#[inline]
fn lookup_con_seq(c0: i32, c1: i32, c2: i32) -> i32 {
    let i0 = con_id_of(c0);
    if i0 < 0 {
        return -1;
    }
    let p0 = CON_SINGLE[i0 as usize];
    if c1 == -1 || p0 < 0 {
        return p0 as i32;
    }
    let i1 = con_id_of(c1);
    if i1 < 0 {
        return -1;
    }
    let p1 = CON_EXTEND[p0 as usize][i1 as usize];
    if c2 == -1 || p1 < 0 {
        return p1 as i32;
    }
    let i2 = con_id_of(c2);
    if i2 < 0 {
        return -1;
    }
    CON_EXTEND[p1 as usize][i2 as usize] as i32
}

#[inline]
fn lookup_con_extend(prev_seq: i32, sym: i32) -> i32 {
    let id = con_id_of(sym);
    if id < 0 {
        return -1;
    }
    CON_EXTEND[prev_seq as usize][id as usize] as i32
}

#[inline]
fn is_vowel_sym(sym: i32) -> bool {
    (sym as u32) < VN_ALPHA_COUNT as u32 && IS_VOWEL[sym as usize]
}

#[inline]
fn is_alpha_code(ch: i32) -> bool {
    (ch as u32) < 128 && (ch as u8).is_ascii_alphabetic()
}

#[inline]
fn to_upper_code(ch: i32) -> i32 {
    if (b'a' as i32..=b'z' as i32).contains(&ch) {
        ch - 32
    } else {
        ch
    }
}

#[inline]
fn to_lower_code(ch: i32) -> i32 {
    if (b'A' as i32..=b'Z' as i32).contains(&ch) {
        ch + 32
    } else {
        ch
    }
}

#[inline]
fn is_upper_code(ch: i32) -> bool {
    (b'A' as i32..=b'Z' as i32).contains(&ch)
}

/// Checks if leading consonant `c1` can precede vowel sequence `vseq` (matches `sub_1400E36D0`).
#[inline]
fn valid_c1_vowel(c1: i32, vseq: i32) -> bool {
    if c1 == -1 || vseq == -1 {
        return true;
    }
    match c1 {
        8 => VOWEL_SEQS[vseq as usize].v[0] != 75, // gi + i disallowed (handled specially)
        11 => bit_test_u64(QU_ALLOWED_MASK, vseq), // qu + specific vowels only
        22 => VOWEL_SEQS[vseq as usize].v[0] != 143, // (reserved pair in UniKey table)
        _ => true,
    }
}

/// Checks if vowel sequence `vseq` can take ending consonant `c2` (matches `sub_1400E3840`).
#[inline]
fn valid_vowel_c2(vseq: i32, c2: i32) -> bool {
    if vseq == -1 || c2 == -1 {
        return true;
    }
    bit_test_u32(VALID_C2_MASK[vseq as usize], c2)
}

/// Full syllable validity check for `(c1, vseq, c2)` (matches `sub_1400E3760`).
#[inline]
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
    pub const NON_VN: i8 = 0;
    pub const SEPARATOR: i8 = 1;
    pub const CON1: i8 = 2;
    pub const VOW1: i8 = 3;
    pub const VOW2: i8 = 4;
    pub const CON_END1: i8 = 5;
    pub const CON_END2: i8 = 6;
}

/// Single processed character slot inside `UkEngine::buf` (16 bytes, down from 36).
#[derive(Clone, Copy, Debug, Default)]
struct BufEntry {
    key_code: i32,
    vn_sym: i16,
    form: i8,
    c1_offset: i8,
    v_offset: i8,
    c2_offset: i8,
    seq_id: i8,
    caps: i8,
    tone: i8,
}

impl BufEntry {
    #[inline]
    fn to_internal(self) -> u32 {
        if self.vn_sym == -1 {
            let k = self.key_code;
            if (0..256).contains(&k) {
                cp1252_byte_to_internal(k as u8)
            } else {
                k as u32
            }
        } else {
            let mut s = self.vn_sym as i32 + 0x10000;
            if self.caps != 0 {
                s -= 1;
            }
            if self.tone != 0 {
                s += 2 * self.tone as i32;
            }
            s as u32
        }
    }

    #[inline]
    fn to_internal_simple(self) -> u32 {
        if self.vn_sym == -1 {
            self.key_code as u32
        } else {
            let mut s = self.vn_sym as i32 + 0x10000;
            if self.caps != 0 {
                s -= 1;
            }
            if self.tone != 0 {
                s += 2 * self.tone as i32;
            }
            s as u32
        }
    }
}

/// Key history entry for `AutoNonVnRestore`.
#[derive(Clone, Copy, Debug, Default)]
struct HistEntry {
    key_code: i32,
    ch_type: u8,
    modified: bool,
}

/// Cached full-document encoding for `full_replace_mode`.
struct FullCache {
    bytes: Vec<u8>,
    offs: Vec<u32>,
    charset: CharsetId,
    epoch: u32,
}

/// Runtime options passed into `UkEngine` (mirrors `UkSharedMem`).
#[derive(Clone, Debug)]
pub struct EngineOptions {
    pub viet_mode: bool,
    pub free_marking: bool,
    pub modern_style: bool,
    pub macro_enabled: bool,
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

/// Reusable zero-allocation output buffer for `UkEngine::process_into` / `process_backspace_into`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EngineOutBuf {
    pub modified: bool,
    pub backspaces: usize,
    pub bytes: Vec<u8>,
    pub raw_output: bool,
}

impl EngineOutBuf {
    #[inline]
    pub fn with_capacity(cap: usize) -> Self {
        Self {
            modified: false,
            backspaces: 0,
            bytes: Vec::with_capacity(cap),
            raw_output: false,
        }
    }

    #[inline]
    pub fn clear(&mut self) {
        self.modified = false;
        self.backspaces = 0;
        self.bytes.clear();
        self.raw_output = false;
    }
}

/// Pure-Rust Vietnamese typing state machine mirroring `UkEngine`.
///
/// `#[repr(C)]` keeps hot fields at stable cache-line offsets; history is
/// stored as parallel arrays (smaller than the old struct entry layout).
#[repr(C)]
pub struct UkEngine {
    pub macros: MacroTable,
    pub options: EngineOptions,
    hist: [HistEntry; MAX_HIST_SIZE],
    buf: [BufEntry; MAX_BUF_SIZE],
    pending_backspaces: usize,
    pub input: InputProcessor,
    pos: i32,
    hist_pos: i32,
    last_change_pos: i32,
    d_state: i32,
    escape_next: bool,
    macro_applied: bool,
    auto_restored: bool,
    restoring: bool,
    output_is_raw: bool,
    last_w_was_u_horn: bool,
    /// Current live modifier states (shift_down, caps_lock_on) used by macros & MapChar.
    shift_down: bool,
    caps_lock: bool,
    event_epoch: u32,
    full_cache: Option<Box<FullCache>>,
}

impl Default for UkEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl UkEngine {
    pub fn new() -> Self {
        Self {
            macros: MacroTable::new(),
            options: EngineOptions::default(),
            hist: [HistEntry::default(); MAX_HIST_SIZE],
            buf: [BufEntry::default(); MAX_BUF_SIZE],
            pending_backspaces: 0,
            input: InputProcessor::new(InputMethodId::Telex),
            pos: -1,
            hist_pos: -1,
            last_change_pos: 0,
            d_state: 0,
            event_epoch: 0,
            escape_next: false,
            macro_applied: false,
            auto_restored: false,
            restoring: false,
            output_is_raw: false,
            last_w_was_u_horn: false,
            shift_down: false,
            caps_lock: false,
            full_cache: None,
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

    #[inline]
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
        self.invalidate_full_cache();
    }

    /// Returns true if the current syllable buffer is at a word boundary (matches `sub_1400E3060`).
    pub fn at_word_break(&self) -> bool {
        self.pos < 0 || self.buf[self.pos as usize].form == form::SEPARATOR
    }

    /// Processes a single character keystroke (e.g. from `ToAsciiEx` or tests).
    #[inline]
    pub fn process(&mut self, ch: i32) -> EngineOutput {
        let ev_obj = self.input.key_event(ch);
        self.process_event(ev_obj)
    }

    /// Zero-allocation variant of `process` reusing caller-owned `out`.
    #[inline]
    pub fn process_into(&mut self, ch: i32, out: &mut EngineOutBuf) {
        let ev_obj = self.input.key_event(ch);
        self.process_event_into(ev_obj, out);
    }

    /// Appends a raw character (e.g. numpad digits `0..9`, matches `sub_1400E4090`).
    pub fn process_raw_append(&mut self, ch: i32) -> EngineOutput {
        self.event_epoch = self.event_epoch.wrapping_add(1);
        let ev_obj = self.input.key_event(ch);
        let mut out_bytes = Vec::new();
        self.append_event(&ev_obj, &mut out_bytes);
        EngineOutput {
            modified: false,
            backspaces: 0,
            bytes: out_bytes,
            raw_output: self.output_is_raw,
        }
    }

    /// Processes an already-classified `UkKeyEvent` (matches `sub_1400E4590`).
    pub fn process_event(&mut self, e: UkKeyEvent) -> EngineOutput {
        let mut buf = EngineOutBuf::default();
        self.process_event_into(e, &mut buf);
        EngineOutput {
            modified: buf.modified,
            backspaces: buf.backspaces,
            bytes: buf.bytes,
            raw_output: buf.raw_output,
        }
    }

    /// Zero-allocation variant of `process_event` reusing caller-owned `out`.
    pub fn process_event_into(&mut self, mut e: UkKeyEvent, out: &mut EngineOutBuf) {
        if !self.options.viet_mode
            && !self.options.macro_enabled
            && !self.options.full_replace_mode
        {
            out.modified = false;
            out.backspaces = 0;
            out.bytes.clear();
            out.raw_output = false;
            return;
        }
        self.event_epoch = self.event_epoch.wrapping_add(1);
        out.bytes.clear();
        self.compact_buffers();

        self.pending_backspaces = 0;
        self.last_change_pos = self.pos + 1;
        self.macro_applied = false;
        self.auto_restored = false;
        self.output_is_raw = false;

        let modified = if self.escape_next {
            self.escape_next = false;
            if self.pos < 0 || e.ev_type == ev::ESC_CHAR || e.ev_type == ev::NORMAL {
                self.append_event(&e, &mut out.bytes)
            } else {
                self.pos -= 1;
                let _ = self.append_event(&e, &mut out.bytes);
                self.mark_change(self.pos);
                true
            }
        } else {
            self.dispatch_event(&mut e, &mut out.bytes)
        };

        let mut final_mod = modified;
        if self.options.viet_mode && self.pos >= 0 {
            let p = self.pos as usize;
            if self.buf[p].form == form::NON_VN
                && e.ch_type == ch_type::VN_CHAR
                && (!self.options.spell_check_enabled || self.d_state != 0)
            {
                let sym = self.buf[p].vn_sym;
                if is_vowel_sym(sym.into()) {
                    let vseq = lookup_vowel_seq(sym.into(), -1, -1);
                    if vseq != -1 {
                        self.buf[p].form = form::VOW1;
                        self.buf[p].v_offset = 0;
                        self.buf[p].seq_id = (vseq) as i8;
                        self.buf[p].c1_offset = -1;
                        self.buf[p].c2_offset = -1;
                    }
                } else {
                    let cseq = lookup_con_seq(sym.into(), -1, -1);
                    if cseq != -1 {
                        self.buf[p].form = form::CON1;
                        self.buf[p].c1_offset = 0;
                        self.buf[p].v_offset = -1;
                        self.buf[p].c2_offset = -1;
                        self.buf[p].seq_id = (cseq) as i8;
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
            let hist_ch_type = if e.ev_type == ev::MAP_CHAR {
                key_category(e.key_code)
            } else {
                e.ch_type
            };
            self.hist_pos += 1;
            let hp = self.hist_pos as usize;
            if hp < MAX_HIST_SIZE {
                self.hist[hp] = HistEntry {
                    key_code: e.key_code,
                    ch_type: hist_ch_type as u8,
                    modified: final_mod && !self.auto_restored,
                };
            }
        }

        if self.options.full_replace_mode {
            out.backspaces = 0;
            if !self.macro_applied {
                out.bytes.clear();
                self.emit_full_replace(&mut out.bytes);
            } else {
                self.invalidate_full_cache();
            }
        } else if final_mod {
            out.backspaces = self.pending_backspaces;
            if !self.macro_applied {
                out.bytes.clear();
                self.encode_range_into(self.last_change_pos, self.pos, &mut out.bytes);
            }
        } else {
            out.backspaces = 0;
            out.bytes.clear();
        }
        out.modified = final_mod;
        out.raw_output = self.output_is_raw;
    }

    /// Zero-allocation variant of `process_backspace` reusing caller-owned `out`.
    pub fn process_backspace_into(&mut self, out: &mut EngineOutBuf) {
        self.event_epoch = self.event_epoch.wrapping_add(1);
        out.clear();
        self.output_is_raw = false;
        if !self.options.viet_mode || self.pos < 0 {
            return;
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
            if self.options.full_replace_mode {
                self.encode_range_into(0, self.pos, &mut out.bytes);
                out.backspaces = 0;
            } else {
                out.backspaces = self.pending_backspaces;
            }
            out.modified = out.backspaces > 1;
            return;
        }

        let v_idx = self.pos - (self.buf[p].v_offset) as i32;
        let v_seq = if v_idx >= 0 && (v_idx as usize) < MAX_BUF_SIZE {
            self.buf[v_idx as usize].seq_id
        } else {
            -1
        };
        let prev_seq = self.buf[p - 1].seq_id;
        if !(0..VOWEL_SEQ_COUNT as i32).contains(&(v_seq as i32))
            || !(0..VOWEL_SEQ_COUNT as i32).contains(&(prev_seq as i32))
        {
            self.pos -= 1;
            self.pop_history();
            if self.options.full_replace_mode {
                self.encode_range_into(0, self.pos, &mut out.bytes);
                out.backspaces = 0;
            } else {
                out.backspaces = self.pending_backspaces;
            }
            out.modified = out.backspaces > 1;
            return;
        }
        let v_start = v_idx - VOWEL_SEQS[v_seq as usize].len + 1;
        let old_tone_pos = v_start + self.get_tone_pos(v_seq.into(), v_idx == self.pos);
        let new_tone_pos = v_start + self.get_tone_pos(prev_seq.into(), true);
        if old_tone_pos < 0
            || new_tone_pos < 0
            || (old_tone_pos as usize) >= MAX_BUF_SIZE
            || (new_tone_pos as usize) >= MAX_BUF_SIZE
        {
            self.pos -= 1;
            self.pop_history();
            if self.options.full_replace_mode {
                self.encode_range_into(0, self.pos, &mut out.bytes);
                out.backspaces = 0;
            } else {
                out.backspaces = self.pending_backspaces;
            }
            out.modified = out.backspaces > 1;
            return;
        }
        let tone = self.buf[old_tone_pos as usize].tone;

        if tone == 0
            || old_tone_pos == new_tone_pos
            || (old_tone_pos == self.pos && self.buf[p].tone != 0)
        {
            self.pos -= 1;
            self.pop_history();
            if self.options.full_replace_mode {
                self.encode_range_into(0, self.pos, &mut out.bytes);
                out.backspaces = 0;
            } else {
                out.backspaces = self.pending_backspaces;
            }
            out.modified = out.backspaces > 1;
            return;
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
        out.modified = true;
        out.backspaces = bs;
        self.encode_range_into(start_enc, self.pos, &mut out.bytes);
    }

    /// Processes a Backspace keystroke (matches `sub_1400E4250`).
    pub fn process_backspace(&mut self) -> EngineOutput {
        let mut buf = EngineOutBuf::default();
        self.process_backspace_into(&mut buf);
        EngineOutput {
            modified: buf.modified,
            backspaces: buf.backspaces,
            bytes: buf.bytes,
            raw_output: buf.raw_output,
        }
    }

    /// Zero-allocation variant of `restore_key_strokes` reusing caller-owned `out`.
    pub fn restore_key_strokes_into(&mut self, out: &mut EngineOutBuf) {
        self.event_epoch = self.event_epoch.wrapping_add(1);
        out.bytes.clear();
        let mut bs = 0usize;
        let ok = self.restore_key_strokes_internal(&mut bs, &mut out.bytes);
        out.modified = ok && (bs > 0 || !out.bytes.is_empty());
        out.backspaces = bs;
        out.raw_output = true;
    }

    /// Manually restores the current word's raw keystrokes (matches `sub_1400E5410`).
    pub fn restore_key_strokes(&mut self) -> EngineOutput {
        let mut buf = EngineOutBuf::default();
        self.restore_key_strokes_into(&mut buf);
        EngineOutput {
            modified: buf.modified,
            backspaces: buf.backspaces,
            bytes: buf.bytes,
            raw_output: buf.raw_output,
        }
    }

    /// Helper: encodes a slice of `buf[start..=end]` directly into `out` without intermediate `Vec<u32>`.
    #[inline]
    fn encode_range_into(&self, start: i32, end: i32, out: &mut Vec<u8>) {
        Self::encode_buf_range(&self.buf, self.options.charset, start, end, out);
    }

    fn encode_buf_range(
        buf: &[BufEntry],
        cs: CharsetId,
        start: i32,
        end: i32,
        out: &mut Vec<u8>,
    ) {
        if start > end || end < 0 {
            return;
        }
        let s = start as usize;
        let e = end as usize;
        let count = e - s + 1;
        if count == 1 {
            let entry = buf[s];
            match cs {
                CharsetId::Unicode => {
                    if entry.vn_sym != -1 {
                        let sym = entry.vn_sym as i32
                            - entry.caps as i32
                            + (entry.tone as i32) * 2;
                        if (sym as u32) < VN_SYM_COUNT as u32 {
                            let v = TABLE_UNICODE[sym as usize];
                            out.reserve(2);
                            unsafe {
                                let base = out.len();
                                out.as_mut_ptr().add(base).cast::<u16>().write_unaligned(v.to_le());
                                out.set_len(base + 2);
                            }
                            return;
                        }
                    } else if (entry.key_code as u32) < 128 {
                        let v = entry.key_code as u16;
                        out.reserve(2);
                        unsafe {
                            let base = out.len();
                            out.as_mut_ptr().add(base).cast::<u16>().write_unaligned(v.to_le());
                            out.set_len(base + 2);
                        }
                        return;
                    }
                }
                CharsetId::Tcvn3
                | CharsetId::Vps
                | CharsetId::Viscii
                | CharsetId::BkHcm1
                | CharsetId::VietwareF
                | CharsetId::Tcvn3H => {
                    let code = entry.to_internal();
                    if code == u32::MAX {
                        return;
                    }
                    let tbl = single_table(cs);
                    if code < 0x10000 {
                        let b = if code > 0xFF || tbl.decode[code as usize] != 0 {
                            b'#'
                        } else {
                            code as u8
                        };
                        out.push(b);
                        return;
                    }
                    let sym = code - 0x10000;
                    if (sym as usize) < VN_SYM_COUNT {
                        let b = tbl.encode[sym as usize];
                        let b = if b == 0 && (code == 65737 || code == 65738) {
                            b'"'
                        } else {
                            b
                        };
                        out.push(b);
                        return;
                    }
                }
                CharsetId::VniWin
                | CharsetId::BkHcm2
                | CharsetId::VietwareX
                | CharsetId::VniMac => {
                    let code = entry.to_internal();
                    if code == u32::MAX {
                        return;
                    }
                    let tbl = double_table(cs);
                    if code < 0x10000 {
                        let b = if code > 0xFF || tbl.first_byte[code as usize] != 0 {
                            b'#'
                        } else {
                            code as u8
                        };
                        out.push(b);
                        return;
                    }
                    let sym = code - 0x10000;
                    if (sym as usize) < VN_SYM_COUNT {
                        let word = tbl.encode[sym as usize];
                        if (word & 0xFF00) != 0 {
                            out.push((word & 0xFF) as u8);
                            out.push((word >> 8) as u8);
                        } else {
                            let b = word as u8;
                            let b = if tbl.first_byte[b as usize] == 0xFFFF {
                                b'#'
                            } else {
                                b
                            };
                            out.push(b);
                        }
                        return;
                    }
                }
                CharsetId::WinCp1258 => {
                    let code = entry.to_internal();
                    if code == u32::MAX {
                        return;
                    }
                    let tbl = wincp1258_table();
                    if code < 0x10000 {
                        let b = if code > 0xFF || tbl.first_byte[code as usize] != 0 {
                            b'#'
                        } else {
                            code as u8
                        };
                        out.push(b);
                        return;
                    }
                    let sym = code - 0x10000;
                    if (sym as usize) < VN_SYM_COUNT {
                        let word = tbl.encode[sym as usize];
                        if (word & 0xFF00) != 0 {
                            out.push((word & 0xFF) as u8);
                            out.push((word >> 8) as u8);
                        } else {
                            let b = word as u8;
                            let b = if tbl.first_byte[b as usize] == 0xFFFF {
                                b'#'
                            } else {
                                b
                            };
                            out.push(b);
                        }
                        return;
                    }
                }
                CharsetId::UnicodeComp => {
                    let code = entry.to_internal();
                    if code == u32::MAX {
                        return;
                    }
                    if code < 0x10000 {
                        out.reserve(2);
                        unsafe {
                            let base = out.len();
                            out.as_mut_ptr().add(base).cast::<u16>().write_unaligned((code as u16).to_le());
                            out.set_len(base + 2);
                        }
                        return;
                    } else if code - 0x10000 < VN_SYM_COUNT as u32 {
                        let packed = TABLE_UNICODE_COMP[(code - 0x10000) as usize];
                        let base_w = (packed & 0xFFFF) as u16;
                        let comb = (packed >> 16) as u16;
                        let n = if comb != 0 { 4 } else { 2 };
                        out.reserve(n);
                        unsafe {
                            let base = out.len();
                            let ptr = out.as_mut_ptr().add(base);
                            ptr.cast::<u16>().write_unaligned(base_w.to_le());
                            if comb != 0 {
                                ptr.add(2).cast::<u16>().write_unaligned(comb.to_le());
                            }
                            out.set_len(base + n);
                        }
                        return;
                    }
                }
                _ => {}
            }
        }
        let slice = &buf[s..=e];
        match cs {
            CharsetId::Unicode => {
                out.reserve(count * 2);
                unsafe {
                    let mut base = out.len();
                    let mut w = 0usize;
                    let mut ptr = out.as_mut_ptr().add(base);
                    for entry in slice {
                        let fast: Option<u16> = if entry.vn_sym != -1 {
                            let sym = entry.vn_sym as i32
                                - entry.caps as i32
                                + (entry.tone as i32) * 2;
                            if (sym as u32) < VN_SYM_COUNT as u32 {
                                Some(TABLE_UNICODE[sym as usize])
                            } else {
                                None
                            }
                        } else if (entry.key_code as u32) < 128 {
                            Some(entry.key_code as u16)
                        } else {
                            None
                        };
                        if let Some(v) = fast {
                            ptr.add(w).cast::<u16>().write_unaligned(v.to_le());
                            w += 2;
                        } else {
                            out.set_len(base + w);
                            let code = entry.to_internal();
                            if code != u32::MAX {
                                push_utf16_scalar(internal_to_unicode(code), out);
                            }
                            base = out.len();
                            out.reserve(count * 2);
                            ptr = out.as_mut_ptr().add(base);
                            w = 0;
                        }
                    }
                    out.set_len(base + w);
                }
            }
            CharsetId::Tcvn3
            | CharsetId::Vps
            | CharsetId::Viscii
            | CharsetId::BkHcm1
            | CharsetId::VietwareF
            | CharsetId::Tcvn3H => {
                let tbl = single_table(cs);
                out.reserve(count);
                unsafe {
                    let base = out.len();
                    let mut w = 0usize;
                    let ptr = out.as_mut_ptr().add(base);
                    for (k, entry) in slice.iter().enumerate() {
                        let code = entry.to_internal();
                        if code == u32::MAX {
                            continue;
                        }
                        if code < 0x10000 {
                            let b = if code > 0xFF || tbl.decode[code as usize] != 0 {
                                b'#'
                            } else {
                                code as u8
                            };
                            ptr.add(w).write(b);
                            w += 1;
                        } else {
                            let sym = code - 0x10000;
                            if (sym as usize) < VN_SYM_COUNT {
                                let b = tbl.encode[sym as usize];
                                let b = if b == 0 && (code == 65737 || code == 65738) {
                                    b'"'
                                } else {
                                    b
                                };
                                ptr.add(w).write(b);
                                w += 1;
                            } else {
                                out.set_len(base + w);
                                let mut enc = CharsetEncoder::new(cs, ConvertOptions::default());
                                enc.write_char(code, out);
                                for e2 in &slice[k + 1..] {
                                    let c2 = e2.to_internal();
                                    if c2 != u32::MAX {
                                        enc.write_char(c2, out);
                                    }
                                }
                                return;
                            }
                        }
                    }
                    out.set_len(base + w);
                }
            }
            CharsetId::VniWin
            | CharsetId::BkHcm2
            | CharsetId::VietwareX
            | CharsetId::VniMac => {
                let tbl = double_table(cs);
                out.reserve(count * 2);
                unsafe {
                    let base = out.len();
                    let mut w = 0usize;
                    let ptr = out.as_mut_ptr().add(base);
                    for (k, entry) in slice.iter().enumerate() {
                        let code = entry.to_internal();
                        if code == u32::MAX {
                            continue;
                        }
                        if code < 0x10000 {
                            let b = if code > 0xFF || tbl.first_byte[code as usize] != 0 {
                                b'#'
                            } else {
                                code as u8
                            };
                            ptr.add(w).write(b);
                            w += 1;
                        } else {
                            let sym = code - 0x10000;
                            if (sym as usize) < VN_SYM_COUNT {
                                let word = tbl.encode[sym as usize];
                                if (word & 0xFF00) != 0 {
                                    ptr.add(w).write((word & 0xFF) as u8);
                                    ptr.add(w + 1).write((word >> 8) as u8);
                                    w += 2;
                                } else {
                                    let b = word as u8;
                                    let b = if tbl.first_byte[b as usize] == 0xFFFF {
                                        b'#'
                                    } else {
                                        b
                                    };
                                    ptr.add(w).write(b);
                                    w += 1;
                                }
                            } else {
                                out.set_len(base + w);
                                let mut enc = CharsetEncoder::new(cs, ConvertOptions::default());
                                enc.write_char(code, out);
                                for e2 in &slice[k + 1..] {
                                    let c2 = e2.to_internal();
                                    if c2 != u32::MAX {
                                        enc.write_char(c2, out);
                                    }
                                }
                                return;
                            }
                        }
                    }
                    out.set_len(base + w);
                }
            }
            CharsetId::WinCp1258 => {
                let tbl = wincp1258_table();
                out.reserve(count * 2);
                unsafe {
                    let base = out.len();
                    let mut w = 0usize;
                    let ptr = out.as_mut_ptr().add(base);
                    for (k, entry) in slice.iter().enumerate() {
                        let code = entry.to_internal();
                        if code == u32::MAX {
                            continue;
                        }
                        if code < 0x10000 {
                            let b = if code > 0xFF || tbl.first_byte[code as usize] != 0 {
                                b'#'
                            } else {
                                code as u8
                            };
                            ptr.add(w).write(b);
                            w += 1;
                        } else {
                            let sym = code - 0x10000;
                            if (sym as usize) < VN_SYM_COUNT {
                                let word = tbl.encode[sym as usize];
                                if (word & 0xFF00) != 0 {
                                    ptr.add(w).write((word & 0xFF) as u8);
                                    ptr.add(w + 1).write((word >> 8) as u8);
                                    w += 2;
                                } else {
                                    let b = word as u8;
                                    let b = if tbl.first_byte[b as usize] == 0xFFFF {
                                        b'#'
                                    } else {
                                        b
                                    };
                                    ptr.add(w).write(b);
                                    w += 1;
                                }
                            } else {
                                out.set_len(base + w);
                                let mut enc = CharsetEncoder::new(cs, ConvertOptions::default());
                                enc.write_char(code, out);
                                for e2 in &slice[k + 1..] {
                                    let c2 = e2.to_internal();
                                    if c2 != u32::MAX {
                                        enc.write_char(c2, out);
                                    }
                                }
                                return;
                            }
                        }
                    }
                    out.set_len(base + w);
                }
            }
            CharsetId::UnicodeComp => {
                out.reserve(count * 4);
                unsafe {
                    let base = out.len();
                    let mut w = 0usize;
                    let ptr = out.as_mut_ptr().add(base);
                    for (k, entry) in slice.iter().enumerate() {
                        let code = entry.to_internal();
                        if code == u32::MAX {
                            continue;
                        }
                        if code < 0x10000 {
                            ptr.add(w).cast::<u16>().write_unaligned((code as u16).to_le());
                            w += 2;
                        } else if code - 0x10000 < VN_SYM_COUNT as u32 {
                            let packed = TABLE_UNICODE_COMP[(code - 0x10000) as usize];
                            let base_w = (packed & 0xFFFF) as u16;
                            let comb = (packed >> 16) as u16;
                            ptr.add(w).cast::<u16>().write_unaligned(base_w.to_le());
                            w += 2;
                            if comb != 0 {
                                ptr.add(w).cast::<u16>().write_unaligned(comb.to_le());
                                w += 2;
                            }
                        } else {
                            out.set_len(base + w);
                            let mut enc = CharsetEncoder::new(cs, ConvertOptions::default());
                            enc.write_char(code, out);
                            for e2 in &slice[k + 1..] {
                                let c2 = e2.to_internal();
                                if c2 != u32::MAX {
                                    enc.write_char(c2, out);
                                }
                            }
                            return;
                        }
                    }
                    out.set_len(base + w);
                }
            }
            _ => {
                let mut enc = CharsetEncoder::new(cs, ConvertOptions::default());
                out.reserve(count * 2);
                for entry in slice {
                    let code = entry.to_internal();
                    if code != u32::MAX {
                        enc.write_char(code, out);
                    }
                }
            }
        }
    }

    #[inline]
    fn invalidate_full_cache(&mut self) {
        if let Some(cache) = self.full_cache.as_deref_mut() {
            cache.bytes.clear();
            cache.offs.clear();
            cache.epoch = self.event_epoch.wrapping_sub(2);
        }
    }

    /// Encodes the full document for `full_replace_mode`, reusing the cached
    /// prefix incrementally when the previous event was also a full_replace event.
    #[inline(never)]
    fn emit_full_replace(&mut self, out: &mut Vec<u8>) {
        let cs = self.options.charset;
        if matches!(cs, CharsetId::Viqr | CharsetId::Utf8Viqr) {
            self.invalidate_full_cache();
            Self::encode_buf_range(&self.buf, cs, 0, self.pos, out);
            return;
        }
        let epoch = self.event_epoch;
        if self.full_cache.is_none() {
            self.full_cache = Some(Box::new(FullCache {
                bytes: Vec::new(),
                offs: Vec::new(),
                charset: cs,
                epoch: epoch.wrapping_sub(1),
            }));
        }
        let cache = self.full_cache.as_deref_mut().unwrap();
        let reuse = cache.charset == cs && cache.epoch == epoch.wrapping_sub(1);
        if !reuse {
            cache.bytes.clear();
            cache.offs.clear();
            cache.charset = cs;
        }
        if self.pos < 0 {
            cache.bytes.clear();
            cache.offs.clear();
            cache.epoch = epoch;
            return;
        }
        let new_entries = (self.pos + 1) as usize;
        let dirty = if reuse {
            self.last_change_pos.max(0) as usize
        } else {
            0
        };
        let keep = dirty.min(cache.offs.len()).min(new_entries);
        let keep_bytes = if keep == 0 {
            0
        } else {
            cache.offs[keep - 1] as usize
        };
        cache.bytes.truncate(keep_bytes);
        cache.offs.truncate(keep);
        if keep < new_entries {
            let encoded_before = cache.bytes.len();
            Self::encode_buf_range(&self.buf, cs, keep as i32, self.pos, &mut cache.bytes);
            let mut off = encoded_before as u32;
            for idx in keep..new_entries {
                let len = encoded_len_of_internal(cs, self.buf[idx].to_internal());
                off += len as u32;
                cache.offs.push(off);
            }
            debug_assert_eq!(off as usize, cache.bytes.len());
        }
        out.extend_from_slice(&cache.bytes);
        cache.epoch = epoch;
    }

    /// Marks `buf[pos..]` as changed and accumulates backspace count (matches `sub_1400E3F60`).
    #[inline]
    fn mark_change(&mut self, pos: i32) {
        if pos < self.last_change_pos {
            let end = self.last_change_pos - 1;
            let cs = self.options.charset;
            let units = if cs == CharsetId::Unicode || cs == CharsetId::XUtf8 {
                (end - pos + 1) as usize
            } else {
                self.count_output_units_slow(pos, end)
            };
            self.pending_backspaces += units;
            self.last_change_pos = pos;
        }
    }

    fn count_output_units_slow(&self, start: i32, end: i32) -> usize {
        let cs = self.options.charset;
        match cs {
            CharsetId::Tcvn3
            | CharsetId::Vps
            | CharsetId::Viscii
            | CharsetId::BkHcm1
            | CharsetId::VietwareF
            | CharsetId::Tcvn3H => {
                let mut n = 0usize;
                for i in start..=end {
                    if self.buf[i as usize].to_internal_simple() != u32::MAX {
                        n += 1;
                    }
                }
                n
            }
            CharsetId::UnicodeComp => {
                let mut n = 0usize;
                for i in start..=end {
                    let code = self.buf[i as usize].to_internal_simple();
                    if code == u32::MAX {
                        continue;
                    }
                    if code >= 0x10000 && (code - 0x10000) < VN_SYM_COUNT as u32 {
                        if (TABLE_UNICODE_COMP[(code - 0x10000) as usize] >> 16) != 0 {
                            n += 2;
                        } else {
                            n += 1;
                        }
                    } else {
                        n += char::from_u32(code).map_or(1, char::len_utf16);
                    }
                }
                n
            }
            CharsetId::VniWin
            | CharsetId::BkHcm2
            | CharsetId::VietwareX
            | CharsetId::VniMac => {
                let tbl = double_table(cs);
                let mut total = 0usize;
                for i in start..=end {
                    let code = self.buf[i as usize].to_internal_simple();
                    if code == u32::MAX {
                        continue;
                    }
                    if code >= 0x10000 && (code - 0x10000) < VN_SYM_COUNT as u32 {
                        let w = tbl.encode[(code - 0x10000) as usize];
                        total += if (w & 0xFF00) != 0 { 2 } else { 1 };
                    } else {
                        total += 1;
                    }
                }
                total
            }
            CharsetId::WinCp1258 => {
                let tbl = wincp1258_table();
                let mut total = 0usize;
                for i in start..=end {
                    let code = self.buf[i as usize].to_internal_simple();
                    if code == u32::MAX {
                        continue;
                    }
                    if code >= 0x10000 && (code - 0x10000) < VN_SYM_COUNT as u32 {
                        let w = tbl.encode[(code - 0x10000) as usize];
                        total += if (w & 0xFF00) != 0 { 2 } else { 1 };
                    } else {
                        total += 1;
                    }
                }
                total
            }
            _ => {
                let mut total_bytes = 0usize;
                for i in start..=end {
                    let code = self.buf[i as usize].to_internal_simple();
                    total_bytes += encoded_len_of_internal(cs, code);
                }
                total_bytes
            }
        }
    }

    #[inline]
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

    #[inline]
    fn compact_buffers(&mut self) {
        if self.pos >= (MAX_BUF_SIZE as i32 - 10) || self.hist_pos >= (MAX_HIST_SIZE as i32 - 1) {
            self.compact_buffers_slow();
        }
    }

    #[cold]
    fn compact_buffers_slow(&mut self) {
        self.invalidate_full_cache();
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
                && self.hist[self.hist_pos as usize].ch_type as i32 != ch_type::WORD_SEP
            {
                self.hist_pos -= 1;
            }
        }
    }

    fn dispatch_event(&mut self, e: &mut UkKeyEvent, out_bytes: &mut Vec<u8>) -> bool {
        match e.ev_type {
            ev::ROOF_ALL | ev::ROOF_A | ev::ROOF_E | ev::ROOF_O => self.process_roof(e, out_bytes),
            ev::HOOK_BOWL | ev::HOOK_UO | ev::HOOK_U | ev::HOOK_O | ev::BOWL => {
                self.process_hook(e, out_bytes)
            }
            ev::D_MARK => self.process_d_mark(e, out_bytes),
            ev::TONE0..=ev::TONE5 => self.process_tone(e, out_bytes),
            ev::TELEX_W => self.process_telex_w(e, out_bytes),
            ev::MAP_CHAR => self.process_map_char(e, out_bytes),
            ev::ESC_CHAR => self.process_escape(e, out_bytes),
            _ => self.append_event(e, out_bytes),
        }
    }

    /// Appends a character without diacritic action (matches `sub_1400E1610`).
    #[inline]
    fn append_event(&mut self, e: &UkKeyEvent, out_bytes: &mut Vec<u8>) -> bool {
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
                    caps: (i32::from(norm_sym != e.vn_sym)) as i8,
                    tone: 0,
                    vn_sym: (norm_sym) as i16,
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
    fn append_consonant(&mut self, e: &UkKeyEvent) -> bool {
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
            caps: caps as i8,
            tone: tone as i8,
            vn_sym: (base) as i16,
            key_code: e.key_code,
        };

        if p == 0 || !self.options.viet_mode {
            let cseq = lookup_con_seq(base, -1, -1);
            if cseq != -1 {
                self.buf[p].form = form::CON1;
                self.buf[p].c1_offset = 0;
                self.buf[p].v_offset = -1;
                self.buf[p].c2_offset = -1;
                self.buf[p].seq_id = (cseq) as i8;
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
                    self.buf[p].seq_id = (cseq) as i8;
                }
                if self.options.charset == CharsetId::UnicodeCString {
                    self.mark_change(self.pos);
                    return true;
                }
                return false;
            }
            form::CON1 | form::CON_END1 | form::CON_END2 => {
                if !(0..CON_SEQ_COUNT as i32).contains(&(prev.seq_id as i32)) {
                    self.buf[p].form = form::NON_VN;
                } else {
                    if self.options.extra_consonant_shortcuts {
                        if prev.form == form::CON1 {
                            let cs = &CON_SEQS[prev.seq_id as usize];
                            if cs.suffix_sym != -1 && cs.c[0] == base {
                                self.pos -= 1;
                                let mut ne = *e;
                                ne.vn_sym = if caps != 0 {
                                    cs.suffix_sym - 1
                                } else {
                                    cs.suffix_sym
                                };
                                self.append_consonant(&ne);
                                return true;
                            }
                        }
                        if (prev.form == form::CON_END1 || prev.form == form::CON_END2)
                            && prev.v_offset >= 0
                            && (p as i32 - 1 - (prev.v_offset) as i32) >= 0
                            && ((prev.seq_id == 15
                                && base == 95
                                && valid_vowel_c2(
                                    self.buf[(p as i32 - 1 - (prev.v_offset) as i32) as usize].seq_id.into(),
                                    16,
                                ))
                                || (prev.seq_id == 1
                                    && base == 39
                                    && valid_vowel_c2(
                                        self.buf[(p as i32 - 1 - (prev.v_offset) as i32) as usize].seq_id.into(),
                                        2,
                                    )))
                        {
                            self.pos -= 1;
                            let mut ne = *e;
                            let suf = CON_SEQS[prev.seq_id as usize].suffix_sym;
                            ne.vn_sym = if caps != 0 { suf - 1 } else { suf };
                            self.append_consonant(&ne);
                            return true;
                        }
                        if CON_SEQS[prev.seq_id as usize].len == 2 && self.hist_pos >= 1 {
                            let h1 = to_lower_code(self.hist[self.hist_pos as usize - 1].key_code);
                            let h2 = to_lower_code(self.hist[self.hist_pos as usize].key_code);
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

                    let new_cseq = lookup_con_extend(prev.seq_id.into(), base);
                    if new_cseq != -1 && (prev.form == form::CON1 || {
                        let c1 = if prev.c1_offset != -1 {
                            self.buf[(p as i32 - 1 - (prev.c1_offset) as i32) as usize].seq_id
                        } else {
                            -1
                        };
                        let vseq = self.buf[(p as i32 - 1 - (prev.v_offset) as i32) as usize].seq_id;
                        valid_c1_vowel_c2(c1.into(), vseq.into(), new_cseq)
                    }) {
                        if prev.form == form::CON1 {
                            self.buf[p].form = form::CON1;
                            self.buf[p].c1_offset = 0;
                            self.buf[p].v_offset = -1;
                            self.buf[p].c2_offset = -1;
                            self.buf[p].seq_id = (new_cseq) as i8;
                        } else {
                            self.buf[p].form = prev.form;
                            self.buf[p].c1_offset = if prev.form == form::CON_END1 {
                                -1
                            } else {
                                prev.c1_offset + 1
                            };
                            self.buf[p].v_offset = prev.v_offset + 1;
                            self.buf[p].c2_offset = 0;
                            self.buf[p].seq_id = (new_cseq) as i8;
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
                    self.buf[(p as i32 - 1 - (prev.c1_offset) as i32) as usize].seq_id
                } else {
                    -1
                };
                let c2 = lookup_con_seq(base, -1, -1);
                if valid_c1_vowel_c2(c1.into(), v_eff.into(), c2) {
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
                    self.buf[p].seq_id = (c2) as i8;
                    v_seq = prev.seq_id;
                    let v_start = self.pos - VOWEL_SEQS[v_seq as usize].len;
                    let old_tp = v_start + self.get_tone_pos(v_seq.into(), true);
                    if self.buf[old_tp as usize].tone != 0 {
                        let new_tp = v_start + self.get_tone_pos(v_eff.into(), false);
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
    fn append_vowel(&mut self, e: &UkKeyEvent) -> bool {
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
            caps: caps as i8,
            tone: tone as i8,
            vn_sym: (base) as i16,
            key_code: e.key_code,
        };

        if p == 0 || !self.options.viet_mode {
            let vseq = lookup_vowel_seq(base, -1, -1);
            if vseq != -1 {
                self.buf[p].form = form::VOW1;
                self.buf[p].v_offset = 0;
                self.buf[p].seq_id = (vseq) as i8;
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
                    self.buf[p].seq_id = (vseq) as i8;
                }
            }
            form::CON1 => {
                let vseq = lookup_vowel_seq(base, -1, -1);
                if valid_c1_vowel(prev.seq_id.into(), vseq) {
                    self.buf[p].form = form::VOW2;
                    self.buf[p].c1_offset = 1;
                    self.buf[p].v_offset = 0;
                    self.buf[p].c2_offset = -1;
                    self.buf[p].seq_id = (vseq) as i8;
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
                let old_tp = v_start + self.get_tone_pos(prev.seq_id.into(), true);
                let old_tone = self.buf[old_tp as usize].tone;

                if self.options.extra_consonant_shortcuts {
                    if prev.seq_id == 9 && old_tone == 0 && sym == 143 {
                        let c1_ok = prev.form != form::VOW2
                            || valid_c1_vowel(
                                self.buf[(p as i32 - 1 - (prev.c1_offset) as i32) as usize].seq_id.into(),
                                44,
                            );
                        if c1_ok {
                            self.mark_change(self.pos - 1);
                            self.buf[p - 1].seq_id = 10;
                            self.buf[p - 1].vn_sym = 155;
                            self.pos -= 1;
                            let mut ne = *e;
                            ne.vn_sym = if caps != 0 { 120 } else { 121 };
                            self.append_vowel(&ne);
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
                    lookup_vowel_extend(prev.seq_id.into(), base)
                } else {
                    -1
                };

                let c1_ok = prev.form != form::VOW2
                    || (new_vseq != -1
                        && valid_c1_vowel(
                            self.buf[(p as i32 - 1 - (prev.c1_offset) as i32) as usize].seq_id.into(),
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
                    self.buf[p].seq_id = (final_seq) as i8;
                    self.buf[p].tone = 0;

                    if old_tone != 0 {
                        let new_tp = v_start + self.get_tone_pos(final_seq, true);
                        if new_tp != old_tp {
                            self.mark_change(old_tp);
                            self.buf[old_tp as usize].tone = 0;
                            self.mark_change(new_tp);
                            self.buf[new_tp as usize].tone = if tone == 0 { old_tone } else { (tone) as i8 };
                            return true;
                        }
                        if tone != 0 && tone != old_tone.into() {
                            self.mark_change(old_tp);
                            self.buf[old_tp as usize].tone = (tone) as i8;
                            return true;
                        }
                    } else if tone != 0 {
                        let new_tp = v_start + self.get_tone_pos(final_seq, true);
                        self.mark_change(new_tp);
                        self.buf[new_tp as usize].tone = (tone) as i8;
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
    fn process_roof(&mut self, e: &UkKeyEvent, out_bytes: &mut Vec<u8>) -> bool {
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
        let v_idx = self.pos - (v_off) as i32;
        let old_seq = self.buf[v_idx as usize].seq_id;
        let vs = &VOWEL_SEQS[old_seq as usize];
        let v_start = v_idx - vs.len;
        let old_tp = v_start + 1 + self.get_tone_pos(old_seq.into(), v_idx == self.pos);
        let old_tone = self.buf[old_tp as usize].tone;

        let special_uo = matches!(old_seq, 43 | 44 | 64 | 66);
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
                self.buf[(self.pos - (self.buf[p].c1_offset) as i32) as usize].seq_id
            } else {
                -1
            };
            let c2 = if self.buf[p].c2_offset != -1 {
                self.buf[(self.pos - (self.buf[p].c2_offset) as i32) as usize].seq_id
            } else {
                -1
            };
            if !valid_c1_vowel_c2(c1.into(), new_seq, c2.into()) {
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
                self.buf[ch_pos as usize].vn_sym = (nvs.v[nvs.roof_pos as usize]) as i16;
            }
            resolved_seq = new_seq;
        } else {
            // Undo existing roof mark
            if vs.roof_pos == -1 {
                return self.append_event(e, out_bytes);
            }
            let rp = (v_start + vs.roof_pos + 1) as usize;
            let cur_sym = self.buf[rp].vn_sym;
            if target_base != -1 && i32::from(cur_sym) != target_base {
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
            resolved_seq = lookup_vowel_seq(self.buf[first_pos as usize].vn_sym.into(), v1.into(), v2.into());
            undo = true;
        }

        let rvs = &VOWEL_SEQS[resolved_seq as usize];
        for i in 0..rvs.len {
            self.buf[(first_pos + i) as usize].seq_id = (rvs.prefix_seq[i as usize]) as i8;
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
        }
        true
    }

    /// Applies horn/breve mark (`u->ư, o->ơ, a->ă`, matches `sub_1400E11B0`).
    fn process_hook(&mut self, e: &UkKeyEvent, out_bytes: &mut Vec<u8>) -> bool {
        if !self.options.viet_mode || self.pos < 0 {
            return self.append_event(e, out_bytes);
        }
        let p = self.pos as usize;
        let v_off = self.buf[p].v_offset;
        if v_off < 0 {
            return self.append_event(e, out_bytes);
        }
        let v_idx = self.pos - (v_off) as i32;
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
        let old_tp = first_pos + self.get_tone_pos(old_seq.into(), v_idx == self.pos);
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
                self.buf[(self.pos - (self.buf[p].c1_offset) as i32) as usize].seq_id
            } else {
                -1
            };
            let c2 = if self.buf[p].c2_offset != -1 {
                self.buf[(self.pos - (self.buf[p].c2_offset) as i32) as usize].seq_id
            } else {
                -1
            };
            if !valid_c1_vowel_c2(c1.into(), new_seq, c2.into()) {
                return self.append_event(e, out_bytes);
            }
            let ch_pos = first_pos + nvs.hook_pos;
            if !self.options.free_marking && ch_pos != self.pos {
                return self.append_event(e, out_bytes);
            }
            self.mark_change(ch_pos);
            self.buf[ch_pos as usize].vn_sym = (target) as i16;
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
            resolved_seq = lookup_vowel_seq(self.buf[first_pos as usize].vn_sym.into(), v1.into(), v2.into());
            undo = true;
        }

        let rvs = &VOWEL_SEQS[resolved_seq as usize];
        for i in 0..rvs.len {
            self.buf[(first_pos + i) as usize].seq_id = (rvs.prefix_seq[i as usize]) as i8;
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
        }
        true
    }

    /// Special horn handling for `uo`/`uô`/`uơ`/`ươ` sequences (matches `sub_1400E4A50`).
    fn process_uo_hook(&mut self, e: &UkKeyEvent, out_bytes: &mut Vec<u8>) -> bool {
        let p = self.pos as usize;
        if !self.options.free_marking && self.buf[p].v_offset != 0 {
            return self.append_event(e, out_bytes);
        }
        let v_idx = self.pos - (self.buf[p].v_offset) as i32;
        let old_seq = self.buf[v_idx as usize].seq_id;
        let vs = &VOWEL_SEQS[old_seq as usize];
        let v_start = v_idx - vs.len;
        let first_pos = v_start + 1;
        let old_tp = first_pos + self.get_tone_pos(old_seq.into(), v_idx == self.pos);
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
            self.buf[(first_pos + i) as usize].seq_id = (nvs.prefix_seq[i as usize]) as i8;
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
        }
        true
    }

    /// Applies or toggles stroke `d <-> đ` (matches `sub_1400E1AC0`).
    fn process_d_mark(&mut self, e: &UkKeyEvent, out_bytes: &mut Vec<u8>) -> bool {
        if !self.options.viet_mode || self.pos < 0 {
            return self.append_event(e, out_bytes);
        }
        let p = self.pos as usize;
        if self.buf[p].form == form::NON_VN && self.buf[p].vn_sym == 41 {
            let prev_is_vowel = p > 0
                && self.buf[p - 1].vn_sym != -1
                && is_vowel_sym(self.buf[p - 1].vn_sym.into());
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
            let c1_pos = (self.pos - (c1_off) as i32) as usize;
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
                return true;
            }
        }
        self.append_event(e, out_bytes)
    }

    /// Applies or toggles tone marks `0..=5` (matches `sub_1400E0B30`).
    fn process_tone(&mut self, e: &UkKeyEvent, out_bytes: &mut Vec<u8>) -> bool {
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
            if i32::from(self.buf[tp].tone) == e.tone {
                self.buf[tp].tone = 0;
                self.d_state = 0;
                self.append_event(e, out_bytes);
            } else {
                self.buf[tp].tone = (e.tone) as i8;
            }
            return true;
        }
        let v_off = self.buf[p].v_offset;
        if v_off < 0 {
            return self.append_event(e, out_bytes);
        }
        let v_idx = self.pos - (v_off) as i32;
        let v_seq = self.buf[v_idx as usize].seq_id;
        let vs = &VOWEL_SEQS[v_seq as usize];
        if self.options.spell_check_enabled && !self.options.free_marking && !vs.can_stand_alone {
            return self.append_event(e, out_bytes);
        }
        // Only acute(1) and dot(5) allowed on syllables ending in c/ch/p/t
        if (self.buf[p].form == form::CON_END1 || self.buf[p].form == form::CON_END2)
            && bit_test_u32(SPELL_CHECK_END_CON_MASK, self.buf[p].seq_id.into())
            && (2..=4).contains(&e.tone)
        {
            return self.append_event(e, out_bytes);
        }
        let v_start = v_idx - vs.len + 1;
        let tp = (v_start + self.get_tone_pos(v_seq.into(), v_idx == self.pos)) as usize;
        if self.buf[tp].tone == 0 && e.tone == 0 {
            return self.append_event(e, out_bytes);
        }
        self.mark_change(tp as i32);
        if i32::from(self.buf[tp].tone) == e.tone {
            self.buf[tp].tone = 0;
            self.d_state = 0;
            self.append_event(e, out_bytes);
        } else {
            self.buf[tp].tone = (e.tone) as i8;
        }
        true
    }

    /// Handles Telex `w` toggling between hook/breve modifier and standalone `ư` (`sub_1400E1F30`).
    fn process_telex_w(&mut self, e: &mut UkKeyEvent, out_bytes: &mut Vec<u8>) -> bool {
        if !self.options.viet_mode {
            return self.append_event(e, out_bytes);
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
                return self.process_hook(e, out_bytes);
            }
            return true;
        }
        e.ev_type = ev::HOOK_BOWL;
        self.last_w_was_u_horn = false;
        let res = self.process_hook(e, out_bytes);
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
        let _ = self.append_event(e, out_bytes);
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
            if i32::from(prev.vn_sym) == e.vn_sym || (prev.caps != 0 && i32::from(prev.vn_sym - 1) == e.vn_sym) {
                if !matches!(prev.form, form::VOW1 | form::VOW2) || prev.v_offset < 0 {
                    self.mark_change(self.pos);
                    self.pos -= 1;
                } else {
                    let v_idx = self.pos - (prev.v_offset) as i32;
                    let v_seq = if v_idx >= 0 && (v_idx as usize) < MAX_BUF_SIZE {
                        self.buf[v_idx as usize].seq_id
                    } else {
                        -1
                    };
                    if !(0..VOWEL_SEQ_COUNT as i32).contains(&(v_seq as i32)) {
                        self.mark_change(self.pos);
                        self.pos -= 1;
                    } else {
                        let v_start = v_idx - VOWEL_SEQS[v_seq as usize].len + 1;
                        let old_tp_i = v_start + self.get_tone_pos(v_seq.into(), v_idx == self.pos);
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
                            if (0..VOWEL_SEQ_COUNT as i32).contains(&(nseq as i32)) {
                                let new_tp_i = v_start + self.get_tone_pos(nseq.into(), true);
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
            self.append_event(e, out_bytes);
            self.d_state = 0;
            true
        } else {
            self.append_event(e, out_bytes)
        }
    }

    /// Escapes the next diacritic keystroke (`\` in VIQR, matches `sub_1400E2030`).
    fn process_escape(&mut self, e: &UkKeyEvent, out_bytes: &mut Vec<u8>) -> bool {
        if self.options.viet_mode && self.pos >= 0 && self.buf[self.pos as usize].form > form::SEPARATOR {
            self.escape_next = true;
        }
        self.append_event(e, out_bytes)
    }

    /// Handles word separators: macro expansion, auto-non-vn-restore, and boundary reset (`sub_1400E50B0`).
    fn process_separator(&mut self, e: &UkKeyEvent, out_bytes: &mut Vec<u8>) -> bool {
        self.last_w_was_u_horn = false;
        if self.options.macro_enabled && self.try_expand_macro(e, out_bytes) {
            return true;
        }
        let mut restored = false;
        if self.options.auto_non_vn_restore && self.d_state == 0 && self.pos >= 0 && !self.restoring {
            if self.options.spell_check_enabled && !self.is_current_word_valid() {
                let mut bs = 0usize;
                if self.restore_key_strokes_internal(&mut bs, out_bytes) {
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
            caps: (i32::from(norm_sym != e.vn_sym)) as i8,
            tone: 0,
            vn_sym: (norm_sym) as i16,
            key_code: e.key_code,
        };
        if restored {
            out_bytes.push(e.key_code as u8);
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
                let v_idx = (self.pos - (entry.v_offset) as i32) as usize;
                let v_seq = self.buf[v_idx].seq_id;
                if !VOWEL_SEQS[v_seq as usize].can_stand_alone {
                    return false;
                }
                let c1 = if entry.c1_offset != -1 {
                    self.buf[(self.pos - (entry.c1_offset) as i32) as usize].seq_id
                } else {
                    -1
                };
                if !valid_c1_vowel_c2(c1.into(), v_seq.into(), entry.seq_id.into()) {
                    return false;
                }
                if bit_test_u32(SPELL_CHECK_END_CON_MASK, entry.seq_id.into()) {
                    let v_start = v_idx as i32 - VOWEL_SEQS[v_seq as usize].len;
                    let tp = (v_start + 1 + self.get_tone_pos(v_seq.into(), false)) as usize;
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
    fn try_expand_macro(&mut self, sep_event: &UkKeyEvent, out_bytes: &mut Vec<u8>) -> bool {
        if self.shift_down && (sep_event.key_code == 32 || sep_event.key_code == 13) {
            return false;
        }
        if self.pos < 0 || self.macros.is_empty() {
            return false;
        }
        let mut word_buf = [0u32; 16];
        let mut fill = 16usize;
        let mut cursor = self.pos;
        let mut found: Option<(i32, &[u32], u8)> = None;
        let allow_sep = self.macros.has_sep_key();

        if !allow_sep {
            let mut idx = self.pos;
            while idx >= 0 && self.buf[idx as usize].form != form::SEPARATOR {
                if self.pos - idx >= 15 {
                    return false;
                }
                word_buf[(15 - (self.pos - idx)) as usize] =
                    self.buf[idx as usize].to_internal();
                idx -= 1;
            }
            let len = (self.pos - idx) as usize;
            fill = 16 - len;
            if !self.macros.can_match_len(len) {
                return false;
            }
            if let Some((val, mode)) = self
                .macros
                .lookup_ref_with_mode(&word_buf[fill..], self.options.auto_upcase_macro)
            {
                found = Some((idx + 1, val, mode));
            }
        } else {
            while cursor >= 0 {
                let len = (self.pos - cursor + 1) as usize;
                if len >= 16 {
                    break;
                }
                let mut idx = cursor;
                while idx >= 0 && self.buf[idx as usize].form != form::SEPARATOR {
                    if (self.pos - idx + 1) as usize >= 16 {
                        break;
                    }
                    idx -= 1;
                }
                if idx >= 0 && self.buf[idx as usize].form != form::SEPARATOR {
                    break;
                }
                let sym_start = idx + 1;
                let mut j = cursor;
                while j >= sym_start {
                    fill -= 1;
                    word_buf[fill] = self.buf[j as usize].to_internal();
                    j -= 1;
                }
                if let Some((val, mode)) = self
                    .macros
                    .lookup_ref_with_mode(&word_buf[fill..], self.options.auto_upcase_macro)
                {
                    found = Some((sym_start, val, mode));
                    break;
                }
                if idx >= 0 {
                    fill -= 1;
                    word_buf[fill] = self.buf[idx as usize].to_internal();
                    if let Some((val, mode)) = self
                        .macros
                        .lookup_ref_with_mode(&word_buf[fill..], self.options.auto_upcase_macro)
                    {
                        found = Some((idx, val, mode));
                        break;
                    }
                }
                cursor = idx - 1;
            }
        }

        let Some((replace_from, val, mode)) = found else {
            return false;
        };
        let sep_code = if sep_event.vn_sym == -1 {
            sep_event.key_code as u32
        } else {
            (sep_event.vn_sym + 0x10000) as u32
        };
        let cs = self.options.charset;
        if cs == CharsetId::Unicode {
            out_bytes.reserve((val.len() + 1) * 2);
            for (i, &c) in val.iter().enumerate() {
                let ch = if mode == 1 || (mode == 3 && i == 0) {
                    internal_to_upper(c)
                } else {
                    c
                };
                if ch != u32::MAX {
                    push_utf16_scalar(internal_to_unicode(ch), out_bytes);
                }
            }
            if sep_code != u32::MAX {
                push_utf16_scalar(internal_to_unicode(sep_code), out_bytes);
            }
        } else {
            let mut enc = CharsetEncoder::new(cs, ConvertOptions::default());
            out_bytes.reserve((val.len() + 1) * 2);
            for (i, &c) in val.iter().enumerate() {
                let ch = if mode == 1 || (mode == 3 && i == 0) {
                    internal_to_upper(c)
                } else {
                    c
                };
                if ch != u32::MAX {
                    enc.write_char(ch, out_bytes);
                }
            }
            if sep_code != u32::MAX {
                enc.write_char(sep_code, out_bytes);
            }
        }
        self.mark_change(replace_from);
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
                let is_v = is_vowel_sym(e.vn_sym.into());
                if (is_v && e.tone != 0) || i32::from(e.vn_sym) != VN_TO_PLAIN_BASE[e.vn_sym as usize] {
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
            if he.ch_type as i32 == ch_type::WORD_SEP {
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
            let ch = self.hist[i].key_code;
            if (0..=255).contains(&ch) {
                raw_bytes.push(ch as u8);
            }
            let raw_ev = self.input.key_event_raw(ch);
            self.hist[i].modified = false;
            self.append_event(&raw_ev, &mut dummy);
        }
        self.restoring = false;
        true
    }
}
