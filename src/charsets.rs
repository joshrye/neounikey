//! Vietnamese character-set encoders, decoders, and stream conversion.
//!
//! Faithfully mirrors UniKeyNT's `VnCharset` hierarchy:
//! - Unicode (UTF-16LE), Composite Unicode (NFD-style UTF-16LE)
//! - UTF-8 / X-UTF-8
//! - NCR Decimal (`&#DDD;`), NCR Hex (`&#xHHH;`), Unicode C String (`\xHH`)
//! - Windows CP 1258
//! - VIQR and UTF-8+VIQR
//! - Single-byte: TCVN3 (ABC), VPS, VISCII, BK HCM 1, Vietware F, TCVN3-H
//! - Double-byte: VNI Windows, BK HCM 2, Vietware X, VNI Mac
//! - Internal 32-bit symbol stream (`VnInternal`)

use std::sync::OnceLock;

use crate::tables::*;

/// Numeric charset IDs matching UniKeyNT registry & UI tables.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum CharsetId {
    Unicode = 0,
    Utf8 = 1,
    NcrDec = 2,
    NcrHex = 3,
    UnicodeComp = 4,
    WinCp1258 = 5,
    UnicodeCString = 6,
    VnInternal = 7,
    Viqr = 10,
    Utf8Viqr = 11,
    XUtf8 = 12,
    Tcvn3 = 20,
    Vps = 21,
    Viscii = 22,
    BkHcm1 = 23,
    VietwareF = 24,
    Tcvn3H = 25,
    VniWin = 40,
    BkHcm2 = 41,
    VietwareX = 42,
    VniMac = 43,
}

impl CharsetId {
    pub fn from_i32(id: i32) -> Option<Self> {
        Some(match id {
            0 => Self::Unicode,
            1 => Self::Utf8,
            2 => Self::NcrDec,
            3 => Self::NcrHex,
            4 => Self::UnicodeComp,
            5 => Self::WinCp1258,
            6 => Self::UnicodeCString,
            7 => Self::VnInternal,
            10 => Self::Viqr,
            11 => Self::Utf8Viqr,
            12 => Self::XUtf8,
            20 => Self::Tcvn3,
            21 => Self::Vps,
            22 => Self::Viscii,
            23 => Self::BkHcm1,
            24 => Self::VietwareF,
            25 => Self::Tcvn3H,
            40 => Self::VniWin,
            41 => Self::BkHcm2,
            42 => Self::VietwareX,
            43 => Self::VniMac,
            _ => return None,
        })
    }

    pub fn is_valid_typing_charset(id: i32) -> bool {
        matches!(
            id,
            0 | 1 | 2 | 3 | 4 | 5 | 6 | 10 | 12 | 20 | 21 | 22 | 23 | 24 | 40 | 41 | 42
        )
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Unicode => "Unicode",
            Self::Utf8 => "UTF-8 Literal",
            Self::NcrDec => "NCR Decimal",
            Self::NcrHex => "NCR Hex",
            Self::UnicodeComp => "Composite Unicode",
            Self::WinCp1258 => "Vietnamese locale CP 1258",
            Self::UnicodeCString => "Unicode C String",
            Self::VnInternal => "Internal",
            Self::Viqr => "VIQR",
            Self::Utf8Viqr => "UTF-8 + VIQR",
            Self::XUtf8 => "X UTF-8",
            Self::Tcvn3 => "TCVN3 (ABC)",
            Self::Vps => "VPS",
            Self::Viscii => "VISCII",
            Self::BkHcm1 => "BK HCM 1",
            Self::VietwareF => "Vietware F",
            Self::Tcvn3H => "TCVN3 (ABC-H)",
            Self::VniWin => "VNI Windows",
            Self::BkHcm2 => "BK HCM 2",
            Self::VietwareX => "Vietware X",
            Self::VniMac => "VNI Mac",
        }
    }
}

/// Ordered input charsets displayed in the Toolkit dialog (matches `0x1401C51A0`).
pub const INPUT_CHARSETS: &[(CharsetId, &str)] = &[
    (CharsetId::Tcvn3, "TCVN3 (ABC)"),
    (CharsetId::UnicodeComp, "Unicode"),
    (CharsetId::VniWin, "VNI Windows"),
    (CharsetId::WinCp1258, "Windows CP 1258"),
    (CharsetId::Viqr, "VIQR"),
    (CharsetId::Viscii, "VISCII"),
    (CharsetId::Vps, "VPS"),
    (CharsetId::BkHcm2, "BK HCM 2"),
    (CharsetId::BkHcm1, "BK HCM 1"),
    (CharsetId::VietwareX, "Vietware X"),
    (CharsetId::VietwareF, "Vietware F"),
    (CharsetId::Utf8, "UTF-8"),
    (CharsetId::NcrDec, "NCR Decimal"),
    (CharsetId::NcrHex, "NCR Hex"),
    (CharsetId::UnicodeCString, "Unicode C string"),
];

/// Ordered output charsets displayed in the Toolkit dialog (matches `0x1401C5690`).
pub const OUTPUT_CHARSETS: &[(CharsetId, &str)] = &[
    (CharsetId::Tcvn3, "TCVN3 (ABC)"),
    (CharsetId::Unicode, "Unicode"),
    (CharsetId::VniWin, "VNI Windows"),
    (CharsetId::UnicodeComp, "Unicode (Composite - To hop)"),
    (CharsetId::WinCp1258, "Windows CP 1258"),
    (CharsetId::Viqr, "VIQR"),
    (CharsetId::Viscii, "VISCII"),
    (CharsetId::Vps, "VPS"),
    (CharsetId::BkHcm2, "BK HCM 2"),
    (CharsetId::BkHcm1, "BK HCM 1"),
    (CharsetId::VietwareX, "Vietware X"),
    (CharsetId::VietwareF, "Vietware F"),
    (CharsetId::Utf8, "UTF-8"),
    (CharsetId::NcrDec, "NCR Decimal"),
    (CharsetId::NcrHex, "NCR Hex"),
    (CharsetId::UnicodeCString, "Unicode C string"),
];

/// Returns `(new_src_idx, new_dst_idx, next_prefer_composite)` for the Toolkit
/// dialog's Swap button.
///
/// `INPUT_CHARSETS` uses a single `"Unicode"` entry (`CharsetId::UnicodeComp`)
/// because its decoder handles both precomposed and composite Unicode:
/// - `Output::Unicode` swaps to `Input::Unicode` (`UnicodeComp`) with
///   `next_prefer_composite = false`.
/// - `Output::UnicodeComp` swaps to `Input::Unicode` (`UnicodeComp`) with
///   `next_prefer_composite = true`.
/// - `Input::Unicode` (`UnicodeComp`) swaps to `Output::UnicodeComp` when
///   `prefer_composite` is true, or precomposed `Output::Unicode` otherwise.
pub fn swap_charset_indices(
    src_idx: usize,
    dst_idx: usize,
    prefer_composite: bool,
) -> Option<(usize, usize, bool)> {
    let &(src_id, _) = INPUT_CHARSETS.get(src_idx)?;
    let &(dst_id, _) = OUTPUT_CHARSETS.get(dst_idx)?;
    let target_src = if dst_id == CharsetId::Unicode {
        CharsetId::UnicodeComp
    } else {
        dst_id
    };
    let target_dst = if src_id == CharsetId::UnicodeComp && !prefer_composite {
        CharsetId::Unicode
    } else {
        src_id
    };
    let new_src = INPUT_CHARSETS.iter().position(|&(c, _)| c == target_src)?;
    let new_dst = OUTPUT_CHARSETS.iter().position(|&(c, _)| c == target_dst)?;
    Some((new_src, new_dst, dst_id == CharsetId::UnicodeComp))
}

/// Typing code-table list exposed in the main dialog combo box.
pub const TYPING_CHARSETS: &[(CharsetId, &str)] = &[
    (CharsetId::Unicode, "Unicode"),
    (CharsetId::Tcvn3, "TCVN3 (ABC)"),
    (CharsetId::VniWin, "VNI Windows"),
    (CharsetId::Viqr, "VIQR"),
    (CharsetId::WinCp1258, "Vietnamese locale CP 1258"),
    (CharsetId::UnicodeComp, "Composite Unicode"),
    (CharsetId::Utf8, "UTF-8 Literal"),
    (CharsetId::NcrDec, "NCR Decimal"),
    (CharsetId::NcrHex, "NCR Hex"),
    (CharsetId::UnicodeCString, "Unicode C String"),
    (CharsetId::XUtf8, "X UTF-8"),
    (CharsetId::Viscii, "VISCII"),
    (CharsetId::Vps, "VPS"),
    (CharsetId::BkHcm2, "BK HCM 2"),
    (CharsetId::BkHcm1, "BK HCM 1"),
    (CharsetId::VietwareX, "Vietware X"),
    (CharsetId::VietwareF, "Vietware F"),
];

/// Conversion post-processing options (`VnConvOptions`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConvertOptions {
    pub viqr_esc: bool,
    pub smart_viqr: bool,
    pub to_upper: bool,
    pub to_lower: bool,
    pub remove_tone: bool,
    pub no_rich_text: bool,
    pub min_font_set: bool,
}

impl Default for ConvertOptions {
    fn default() -> Self {
        Self {
            viqr_esc: false,
            smart_viqr: true,
            to_upper: false,
            to_lower: false,
            remove_tone: false,
            no_rich_text: false,
            min_font_set: false,
        }
    }
}

/// Errors returned by conversion routines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConvertError {
    InputOpenFailed,
    OutputOpenFailed,
    OutputWriteFailed,
}

impl ConvertError {
    pub fn message(self) -> &'static str {
        self.message_localized(false)
    }

    pub fn message_localized(self, vi: bool) -> &'static str {
        match self {
            Self::InputOpenFailed => {
                if vi {
                    "Không thể mở tệp nguồn"
                } else {
                    "Error opening input file"
                }
            }
            Self::OutputOpenFailed => {
                if vi {
                    "Không thể mở tệp đích"
                } else {
                    "Error opening output file"
                }
            }
            Self::OutputWriteFailed => {
                if vi {
                    "Lỗi khi ghi tệp đích"
                } else {
                    "Error writing to output stream"
                }
            }
        }
    }
}

/// Converts a single internal code (`0x10000 + sym` or Unicode scalar) to lowercase.
#[inline]
pub fn internal_to_lower(ch: u32) -> u32 {
    if (0x10000..=0x10000 + 0xB9).contains(&ch) && (ch & 1) == 0 {
        ch + 1
    } else {
        ch
    }
}

/// Converts a single internal code (`0x10000 + sym` or Unicode scalar) to uppercase.
#[inline]
pub fn internal_to_upper(ch: u32) -> u32 {
    if (0x10000..=0x10000 + 0xB9).contains(&ch) && (ch & 1) != 0 {
        ch - 1
    } else {
        ch
    }
}

/// Strips Vietnamese tone, circumflex, horn, breve, and stroke from an internal code.
#[inline]
pub fn internal_strip_tone(ch: u32) -> u32 {
    if (0x10000..=0x10000 + 0xD4).contains(&ch) {
        (VN_TO_PLAIN_BASE[(ch - 0x10000) as usize] as u32) + 0x10000
    } else {
        ch
    }
}

const fn build_uni_low() -> [u8; 0x1B1] {
    let mut t = [0xFFu8; 0x1B1];
    let mut i = 0usize;
    while i < VN_SYM_COUNT {
        let u = TABLE_UNICODE[i] as usize;
        if u < t.len() {
            t[u] = i as u8;
        }
        i += 1;
    }
    t
}

const fn build_uni_ext() -> [u8; 0x1EFA - 0x1EA0] {
    let mut t = [0xFFu8; 0x1EFA - 0x1EA0];
    let mut i = 0usize;
    while i < VN_SYM_COUNT {
        let u = TABLE_UNICODE[i] as usize;
        if u >= 0x1EA0 && u < 0x1EFA {
            t[u - 0x1EA0] = i as u8;
        }
        i += 1;
    }
    t
}

const UNI_LOW: [u8; 0x1B1] = build_uni_low();
const UNI_EXT: [u8; 0x1EFA - 0x1EA0] = build_uni_ext();

/// Maps a Unicode code unit to a Vietnamese internal symbol (`0..213`), or `None`.
#[inline]
pub fn unicode_to_vn_sym_opt(cp: u16) -> Option<usize> {
    let idx = if cp <= 0x01B0 {
        UNI_LOW[cp as usize]
    } else if (0x1EA0..=0x1EF9).contains(&cp) {
        UNI_EXT[(cp - 0x1EA0) as usize]
    } else {
        match cp {
            0x02C6 => 193,
            0x02DC => 206,
            0x2013 => 204,
            0x2014 => 205,
            0x2018 => 199,
            0x2019 => 200,
            0x201C => 201,
            0x201D => 202,
            0x201E => 189,
            0x2020 => 191,
            0x2021 => 192,
            0x2022 => 203,
            0x2026 => 190,
            0x2030 => 194,
            0x2039 => 196,
            0x203A => 209,
            0x20A1 => 187,
            0x20AC => 186,
            0x2122 => 207,
            _ => 0xFF,
        }
    };
    if idx == 0xFF { None } else { Some(idx as usize) }
}

/// Maps a Unicode code point to internal format (`0x10000 + sym` if Vietnamese, else raw).
#[inline]
pub fn unicode_to_internal(cp: u32) -> u32 {
    if cp <= 0xFFFF {
        if let Some(sym) = unicode_to_vn_sym_opt(cp as u16) {
            return 0x10000 + sym as u32;
        }
    }
    cp
}

/// Maps an internal code (`0x10000 + sym`) back to Unicode `u16` (or truncates raw).
#[inline]
pub fn internal_to_unicode(ch: u32) -> u32 {
    if (0x10000..0x10000 + VN_SYM_COUNT as u32).contains(&ch) {
        TABLE_UNICODE[(ch - 0x10000) as usize] as u32
    } else {
        ch
    }
}

const fn build_ascii_alpha_sym() -> [i16; 256] {
    let mut m = [-1i16; 256];
    let mut i = 0usize;
    while i < 26 {
        m[b'A' as usize + i] = UPPER_ALPHA_SYM[i] as i16;
        m[b'a' as usize + i] = LOWER_ALPHA_SYM[i] as i16;
        i += 1;
    }
    let mut j = 0usize;
    while j < LATIN1_TO_VN_SYM.len() {
        let (b, sym) = LATIN1_TO_VN_SYM[j];
        m[b as usize] = sym as i16;
        j += 1;
    }
    m
}

pub(crate) const ASCII_ALPHA_SYM: [i16; 256] = build_ascii_alpha_sym();

/// Maps a Unicode code point to its engine alphabet index (`0..186`), or `-1`.
#[inline]
pub fn unicode_to_alpha_sym(cp: i32) -> i32 {
    if (cp as u32) < 256 {
        return ASCII_ALPHA_SYM[cp as usize] as i32;
    }
    if (cp as u32) <= 0xFFFF {
        if let Some(sym) = unicode_to_vn_sym_opt(cp as u16) {
            if sym < VN_ALPHA_COUNT {
                return sym as i32;
            }
        }
    }
    -1
}

const fn build_cp1252_map() -> [u32; 256] {
    let mut arr = [0u32; 256];
    let mut i = 0usize;
    while i < 256 {
        arr[i] = i as u32;
        i += 1;
    }
    let mut idx = 0usize;
    while idx < CP1252_EXTRA_BYTES.len() {
        arr[CP1252_EXTRA_BYTES[idx] as usize] = 0x10000 + 186 + idx as u32;
        idx += 1;
    }
    let mut k = 0usize;
    while k < 256 {
        let sym = ASCII_ALPHA_SYM[k] as i32;
        if sym != -1 {
            arr[k] = 0x10000 + sym as u32;
        }
        k += 1;
    }
    arr
}

const CP1252_TO_INTERNAL: [u32; 256] = build_cp1252_map();

/// Builds the CP1252-compatible byte-to-internal lookup table (matches `dword_1401E1540`).
#[inline]
pub fn cp1252_byte_to_internal(b: u8) -> u32 {
    CP1252_TO_INTERNAL[b as usize]
}

/// Precomputed reverse lookup for single-byte charsets (`20..=25`).
pub(crate) struct SingleByteTables {
    pub(crate) encode: &'static [u8; VN_SYM_COUNT],
    pub(crate) decode: [u16; 256], // 0 = pass-through, else sym + 1
}

impl SingleByteTables {
    fn new(encode: &'static [u8; VN_SYM_COUNT]) -> Self {
        let mut decode = [0u16; 256];
        for i in 0..VN_SYM_COUNT {
            let b = encode[i];
            if b != 0
                && (i == VN_SYM_COUNT - 1 || b != encode[i + 1])
                && (i < VN_ALPHA_COUNT || decode[b as usize] == 0)
            {
                decode[b as usize] = (i + 1) as u16;
            }
        }
        Self { encode, decode }
    }
}

/// Precomputed reverse lookup for double-byte charsets (`40..=43`).
pub(crate) struct DoubleByteTables {
    pub(crate) encode: &'static [u16; VN_SYM_COUNT],
    pub(crate) first_byte: [u16; 256], // 0 = pass, 0xFFFF = lead-only, else sym + 1
    sorted: Vec<(u16, u16)>,
}

impl DoubleByteTables {
    fn new(encode: &'static [u16; VN_SYM_COUNT]) -> Self {
        let mut first_byte = [0u16; 256];
        let mut sorted = Vec::with_capacity(VN_SYM_COUNT);
        for i in 0..VN_SYM_COUNT {
            let w = encode[i];
            if (w & 0xFF00) != 0 {
                first_byte[(w >> 8) as usize] = 0xFFFF;
            } else if first_byte[w as usize] == 0 {
                first_byte[w as usize] = (i + 1) as u16;
            }
            sorted.push((w, i as u16));
        }
        sorted.sort_by_key(|&(w, _)| w);
        Self {
            encode,
            first_byte,
            sorted,
        }
    }
}

/// Precomputed lookup for Windows CP 1258 (primary + alternate combining encodings).
pub(crate) struct WinCp1258Tables {
    pub(crate) encode: &'static [u16; VN_SYM_COUNT],
    pub(crate) first_byte: [u16; 256],
    sorted: Vec<(u16, u16)>,
}

impl WinCp1258Tables {
    fn new(primary: &'static [u16; VN_SYM_COUNT], alt: &'static [u16; VN_SYM_COUNT]) -> Self {
        let mut first_byte = [0u16; 256];
        let mut sorted = Vec::with_capacity(VN_SYM_COUNT * 2);
        for i in 0..VN_SYM_COUNT {
            let w = primary[i];
            if (w & 0xFF00) != 0 {
                first_byte[(w >> 8) as usize] = 0xFFFF;
            } else if first_byte[w as usize] == 0 {
                first_byte[w as usize] = (i + 1) as u16;
            }
            sorted.push((w, i as u16));
        }
        for i in 0..VN_SYM_COUNT {
            let w = alt[i];
            if w != primary[i] {
                if (w & 0xFF00) != 0 {
                    first_byte[(w >> 8) as usize] = 0xFFFF;
                } else if first_byte[w as usize] == 0 {
                    first_byte[w as usize] = (i + 1) as u16;
                }
                sorted.push((w, i as u16));
            }
        }
        sorted.sort_by_key(|&(w, _)| w);
        Self {
            encode: primary,
            first_byte,
            sorted,
        }
    }
}

/// Precomputed lookup for Composite Unicode (`base | (mark << 16)`).
struct UnicodeCompTables {
    sorted: Vec<(u32, u16)>,
}

impl UnicodeCompTables {
    fn new() -> Self {
        let mut sorted = Vec::with_capacity(VN_SYM_COUNT * 2);
        for i in 0..VN_SYM_COUNT {
            sorted.push((TABLE_UNICODE_COMP[i], i as u16));
        }
        for i in 0..VN_SYM_COUNT {
            let pre = TABLE_UNICODE[i] as u32;
            if pre != TABLE_UNICODE_COMP[i] {
                sorted.push((pre, i as u16));
            }
        }
        sorted.sort_by_key(|&(k, _)| k);
        Self { sorted }
    }
}

pub(crate) fn single_table(id: CharsetId) -> &'static SingleByteTables {
    static T20: OnceLock<SingleByteTables> = OnceLock::new();
    static T21: OnceLock<SingleByteTables> = OnceLock::new();
    static T22: OnceLock<SingleByteTables> = OnceLock::new();
    static T23: OnceLock<SingleByteTables> = OnceLock::new();
    static T24: OnceLock<SingleByteTables> = OnceLock::new();
    static T25: OnceLock<SingleByteTables> = OnceLock::new();
    match id {
        CharsetId::Tcvn3 => T20.get_or_init(|| SingleByteTables::new(&TABLE_TCVN3)),
        CharsetId::Vps => T21.get_or_init(|| SingleByteTables::new(&TABLE_VPS)),
        CharsetId::Viscii => T22.get_or_init(|| SingleByteTables::new(&TABLE_VISCII)),
        CharsetId::BkHcm1 => T23.get_or_init(|| SingleByteTables::new(&TABLE_BKHCM1)),
        CharsetId::VietwareF => T24.get_or_init(|| SingleByteTables::new(&TABLE_VIETWARE_F)),
        CharsetId::Tcvn3H => T25.get_or_init(|| SingleByteTables::new(&TABLE_TCVN3_H)),
        _ => unreachable!(),
    }
}

pub(crate) fn double_table(id: CharsetId) -> &'static DoubleByteTables {
    static T40: OnceLock<DoubleByteTables> = OnceLock::new();
    static T41: OnceLock<DoubleByteTables> = OnceLock::new();
    static T42: OnceLock<DoubleByteTables> = OnceLock::new();
    static T43: OnceLock<DoubleByteTables> = OnceLock::new();
    match id {
        CharsetId::VniWin => T40.get_or_init(|| DoubleByteTables::new(&TABLE_VNI_WIN)),
        CharsetId::BkHcm2 => T41.get_or_init(|| DoubleByteTables::new(&TABLE_BKHCM2)),
        CharsetId::VietwareX => T42.get_or_init(|| DoubleByteTables::new(&TABLE_VIETWARE_X)),
        CharsetId::VniMac => T43.get_or_init(|| DoubleByteTables::new(&TABLE_VNI_MAC)),
        _ => unreachable!(),
    }
}

pub(crate) fn wincp1258_table() -> &'static WinCp1258Tables {
    static T: OnceLock<WinCp1258Tables> = OnceLock::new();
    T.get_or_init(|| WinCp1258Tables::new(&TABLE_WINCP1258, &TABLE_WINCP1258_ALT))
}

fn unicode_comp_table() -> &'static UnicodeCompTables {
    static T: OnceLock<UnicodeCompTables> = OnceLock::new();
    T.get_or_init(UnicodeCompTables::new)
}

/// Simple case-sensitive multi-pattern streaming matcher (mirrors UniKey's `PatternMatcher`).
struct MultiPatternMatcher {
    states: [u8; VIQR_ESC_PATTERNS.len()],
}

impl MultiPatternMatcher {
    fn new() -> Self {
        Self {
            states: [0; VIQR_ESC_PATTERNS.len()],
        }
    }

    fn reset(&mut self) {
        self.states = [0; VIQR_ESC_PATTERNS.len()];
    }

    fn feed(&mut self, b: u8) -> bool {
        let mut matched = false;
        for (i, pat) in VIQR_ESC_PATTERNS.iter().enumerate() {
            let bytes = pat.as_bytes();
            let mut s = self.states[i] as usize;
            if bytes[s] == b {
                s += 1;
            } else if bytes[0] == b {
                s = 1;
            } else {
                s = 0;
            }
            if s == bytes.len() {
                matched = true;
                s = 0;
            }
            self.states[i] = s as u8;
        }
        matched
    }
}

fn is_viqr_vowel_ascii(b: u8) -> bool {
    matches!(
        b.to_ascii_uppercase(),
        b'A' | b'E' | b'I' | b'O' | b'U' | b'Y'
    )
}

fn viqr_mark_table() -> &'static [u16; 256] {
    static T: OnceLock<[u16; 256]> = OnceLock::new();
    T.get_or_init(|| {
        let mut m = [0u16; 256];
        for i in 0..VN_SYM_COUNT {
            let v = TABLE_VIQR[i];
            if (v & 0xFFFF_FF00) == 0 {
                m[(v & 0xFF) as usize] = (i as u16) + 256;
            }
        }
        m[b'\'' as usize] = 2;
        m[b'`' as usize] = 4;
        m[b'?' as usize] = 6;
        m[b'~' as usize] = 8;
        m[b'.' as usize] = 10;
        m[b'^' as usize] = 12;
        m[b'(' as usize] = 24;
        m[b'+' as usize] = 26;
        m[b'*' as usize] = 26;
        m
    })
}

/// Stateful decoder converting an encoded byte stream into internal symbols.
pub struct CharsetDecoder {
    id: CharsetId,
    opts: ConvertOptions,
    // VIQR state
    viqr_no_esc: bool,
    viqr_in_url: bool,
    viqr_after_tone: bool,
    viqr_matcher: MultiPatternMatcher,
    // UTF8+VIQR delegation
    utf8_viqr_use_utf8: bool,
}

impl CharsetDecoder {
    pub fn new(id: CharsetId, opts: ConvertOptions) -> Self {
        Self {
            id,
            opts,
            viqr_no_esc: true,
            viqr_in_url: false,
            viqr_after_tone: false,
            viqr_matcher: MultiPatternMatcher::new(),
            utf8_viqr_use_utf8: false,
        }
    }

    pub fn next_char(&mut self, input: &[u8], pos: &mut usize) -> Option<u32> {
        if *pos >= input.len() {
            return None;
        }
        let res = match self.id {
            CharsetId::Unicode => {
                if *pos + 2 > input.len() {
                    *pos = input.len();
                    return None;
                }
                let w = u16::from_le_bytes([input[*pos], input[*pos + 1]]);
                *pos += 2;
                unicode_to_internal(w as u32)
            }
            CharsetId::UnicodeComp => {
                if *pos + 2 > input.len() {
                    *pos = input.len();
                    return None;
                }
                let w1 = u16::from_le_bytes([input[*pos], input[*pos + 1]]);
                *pos += 2;
                let tbl = unicode_comp_table();
                if let Ok(idx) = tbl.sorted.binary_search_by_key(&(w1 as u32), |&(k, _)| k) {
                    let mut out = 0x10000 + tbl.sorted[idx].1 as u32;
                    if *pos + 2 <= input.len() {
                        let w2 = u16::from_le_bytes([input[*pos], input[*pos + 1]]);
                        if w2 != 0 {
                            let pair = (w1 as u32) | ((w2 as u32) << 16);
                            if let Ok(idx2) = tbl.sorted.binary_search_by_key(&pair, |&(k, _)| k) {
                                *pos += 2;
                                out = 0x10000 + tbl.sorted[idx2].1 as u32;
                            }
                        }
                    }
                    out
                } else {
                    w1 as u32
                }
            }
            CharsetId::Utf8 | CharsetId::XUtf8 => self.decode_utf8(input, pos)?,
            CharsetId::Utf8Viqr => {
                let b = input[*pos];
                if (0xC0..=0xFD).contains(&b) {
                    self.utf8_viqr_use_utf8 = true;
                    return self.decode_utf8(input, pos);
                }
                if self.utf8_viqr_use_utf8 {
                    self.utf8_viqr_use_utf8 = false;
                    self.viqr_no_esc = true;
                }
                self.decode_viqr(input, pos)?
            }
            CharsetId::Viqr => self.decode_viqr(input, pos)?,
            CharsetId::NcrDec | CharsetId::NcrHex => self.decode_ncr(input, pos),
            CharsetId::UnicodeCString => self.decode_cstring(input, pos),
            CharsetId::WinCp1258 => {
                let b = input[*pos];
                *pos += 1;
                let tbl = wincp1258_table();
                let entry = tbl.first_byte[b as usize];
                if entry == 0 {
                    b as u32
                } else if entry == 0xFFFF {
                    u32::MAX
                } else {
                    let mut out = 0x10000 + (entry - 1) as u32;
                    if *pos < input.len() && input[*pos] != 0 {
                        let key = (b as u16) | ((input[*pos] as u16) << 8);
                        if let Ok(idx) = tbl.sorted.binary_search_by_key(&key, |&(k, _)| k) {
                            *pos += 1;
                            out = 0x10000 + tbl.sorted[idx].1 as u32;
                        }
                    }
                    out
                }
            }
            CharsetId::VnInternal => {
                if *pos + 4 > input.len() {
                    *pos = input.len();
                    return None;
                }
                let val = u32::from_le_bytes([
                    input[*pos],
                    input[*pos + 1],
                    input[*pos + 2],
                    input[*pos + 3],
                ]);
                *pos += 4;
                val
            }
            CharsetId::Tcvn3
            | CharsetId::Vps
            | CharsetId::Viscii
            | CharsetId::BkHcm1
            | CharsetId::VietwareF
            | CharsetId::Tcvn3H => {
                let b = input[*pos];
                *pos += 1;
                let entry = single_table(self.id).decode[b as usize];
                if entry == 0 {
                    b as u32
                } else {
                    0x10000 + (entry - 1) as u32
                }
            }
            CharsetId::VniWin | CharsetId::BkHcm2 | CharsetId::VietwareX | CharsetId::VniMac => {
                let b = input[*pos];
                *pos += 1;
                let tbl = double_table(self.id);
                let entry = tbl.first_byte[b as usize];
                if entry == 0 {
                    b as u32
                } else if entry == 0xFFFF {
                    u32::MAX
                } else {
                    let mut out = 0x10000 + (entry - 1) as u32;
                    if *pos < input.len() && input[*pos] != 0 {
                        let key = (b as u16) | ((input[*pos] as u16) << 8);
                        if let Ok(idx) = tbl.sorted.binary_search_by_key(&key, |&(k, _)| k) {
                            *pos += 1;
                            out = 0x10000 + tbl.sorted[idx].1 as u32;
                        }
                    }
                    out
                }
            }
        };
        Some(res)
    }

    fn decode_utf8(&self, input: &[u8], pos: &mut usize) -> Option<u32> {
        let b0 = input[*pos];
        *pos += 1;
        let cp: u32 = if b0 < 0x80 {
            b0 as u32
        } else if (b0 & 0xE0) == 0xC0 {
            if *pos >= input.len() {
                return None;
            }
            let b1 = input[*pos];
            if (b1 & 0xC0) != 0x80 {
                return Some(u32::MAX);
            }
            *pos += 1;
            (((b0 & 0x1F) as u32) << 6) | ((b1 & 0x3F) as u32)
        } else if (b0 & 0xF0) == 0xE0 {
            if *pos >= input.len() {
                return None;
            }
            let b1 = input[*pos];
            if (b1 & 0xC0) != 0x80 {
                return Some(u32::MAX);
            }
            *pos += 1;
            if *pos >= input.len() {
                return None;
            }
            let b2 = input[*pos];
            if (b2 & 0xC0) != 0x80 {
                return Some(u32::MAX);
            }
            *pos += 1;
            (((b0 & 0x0F) as u32) << 12) | (((b1 & 0x3F) as u32) << 6) | ((b2 & 0x3F) as u32)
        } else if (b0 & 0xF8) == 0xF0 {
            if *pos + 3 > input.len() {
                return None;
            }
            let (b1, b2, b3) = (input[*pos], input[*pos + 1], input[*pos + 2]);
            if (b1 & 0xC0) != 0x80 || (b2 & 0xC0) != 0x80 || (b3 & 0xC0) != 0x80 {
                return Some(u32::MAX);
            }
            *pos += 3;
            (((b0 & 0x07) as u32) << 18)
                | (((b1 & 0x3F) as u32) << 12)
                | (((b2 & 0x3F) as u32) << 6)
                | ((b3 & 0x3F) as u32)
        } else {
            return Some(u32::MAX);
        };
        Some(unicode_to_internal(cp))
    }

    fn decode_ncr(&self, input: &[u8], pos: &mut usize) -> u32 {
        let b0 = input[*pos];
        *pos += 1;
        let mut val: u32 = b0 as u32;
        if b0 == b'&' && *pos < input.len() && input[*pos] == b'#' {
            let save = *pos;
            *pos += 1;
            let mut acc: u32 = 0;
            let mut any = false;
            if *pos < input.len() && (input[*pos] == b'x' || input[*pos] == b'X') {
                *pos += 1;
                let mut count = 0;
                while *pos < input.len() && input[*pos].is_ascii_hexdigit() && count < 4 {
                    acc = (acc << 4) + hex_val(input[*pos]);
                    *pos += 1;
                    count += 1;
                    any = true;
                }
            } else {
                let mut count = 0;
                while *pos < input.len() && input[*pos].is_ascii_digit() && count < 5 {
                    acc = acc * 10 + (input[*pos] - b'0') as u32;
                    *pos += 1;
                    count += 1;
                    any = true;
                }
            }
            if any && *pos < input.len() && input[*pos] == b';' {
                *pos += 1;
                val = acc;
            } else {
                *pos = save;
            }
        }
        unicode_to_internal(val)
    }

    fn decode_cstring(&self, input: &[u8], pos: &mut usize) -> u32 {
        let b0 = input[*pos];
        *pos += 1;
        let mut val: u32 = b0 as u32;
        if b0 == b'\\' && *pos < input.len() && (input[*pos] == b'x' || input[*pos] == b'X') {
            *pos += 1;
            let mut acc: u32 = 0;
            let mut count = 0;
            while *pos < input.len() && input[*pos].is_ascii_hexdigit() && count < 4 {
                acc = (acc << 4) + hex_val(input[*pos]);
                *pos += 1;
                count += 1;
            }
            val = acc;
        }
        unicode_to_internal(val)
    }

    fn decode_viqr(&mut self, input: &[u8], pos: &mut usize) -> Option<u32> {
        let marks = viqr_mark_table();
        let mut b = input[*pos];
        *pos += 1;
        let mut sym = marks[b as usize] as u32;
        if self.opts.smart_viqr && self.viqr_matcher.feed(b) {
            self.viqr_in_url = true;
        }
        if self.viqr_in_url && matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
            self.viqr_in_url = false;
        }
        // Backslash escapes the following character.
        if b == b'\\' && *pos < input.len() {
            b = input[*pos];
            *pos += 1;
            sym = marks[b as usize] as u32;
            let out = if sym >= 256 { 0x10000 + (sym - 256) } else { b as u32 };
            self.viqr_no_esc = out < 0x100;
            if out < 0x100 {
                self.viqr_after_tone = false;
            }
            return Some(out);
        }

        let out = if sym >= 256 {
            let mut s = sym;
            if !self.viqr_in_url && *pos < input.len() {
                let b2 = input[*pos];
                let upper = b.to_ascii_uppercase();
                // DD / dd -> Đ / đ
                if (!self.opts.viqr_esc || self.viqr_no_esc)
                    && upper == b'D'
                    && b2.to_ascii_uppercase() == b'D'
                {
                    *pos += 1;
                    s += 2;
                    self.viqr_no_esc = false;
                    return Some(0x10000 + (s - 256));
                }
                let m2 = marks[b2 as usize];
                let is_vowel = is_viqr_vowel_ascii(b);
                let accept = if is_vowel {
                    let tone_ok = (1..=10).contains(&m2)
                        && (!self.viqr_after_tone || (m2 != 6 && m2 != 10));
                    let roof_ok = m2 == 12 && matches!(upper, b'A' | b'E' | b'O');
                    let breve_ok = m2 == 24 && upper == b'A';
                    let horn_ok = m2 == 26 && matches!(upper, b'O' | b'U');
                    if tone_ok || roof_ok || breve_ok || horn_ok {
                        self.viqr_after_tone = true;
                        true
                    } else {
                        false
                    }
                } else {
                    false
                };
                if accept {
                    *pos += 1;
                    let mut delta = m2 as u32;
                    if delta == 26 {
                        delta = 24;
                    }
                    if delta == 24 && upper == b'U' {
                        delta = 12;
                    }
                    s += delta;
                    if m2 > 10 && *pos < input.len() {
                        let m3 = marks[input[*pos] as usize];
                        if (1..=10).contains(&m3) {
                            *pos += 1;
                            s += m3 as u32;
                        }
                    }
                }
            }
            0x10000 + (s - 256)
        } else {
            b as u32
        };

        if out < 0x100 {
            self.viqr_no_esc = true;
            self.viqr_after_tone = false;
        } else {
            self.viqr_no_esc = false;
        }
        Some(out)
    }
}

/// Stateful encoder writing internal symbols into an encoded byte stream.
pub struct CharsetEncoder {
    id: CharsetId,
    opts: ConvertOptions,
    // VIQR state
    viqr_in_url: bool,
    viqr_prev_vowel: bool,
    viqr_prev_a: bool,
    viqr_prev_aeo: bool,
    viqr_prev_ou: bool,
    viqr_matcher: MultiPatternMatcher,
}

impl CharsetEncoder {
    pub fn new(id: CharsetId, opts: ConvertOptions) -> Self {
        Self {
            id,
            opts,
            viqr_in_url: false,
            viqr_prev_vowel: false,
            viqr_prev_a: false,
            viqr_prev_aeo: false,
            viqr_prev_ou: false,
            viqr_matcher: MultiPatternMatcher::new(),
        }
    }

    pub fn write_char(&mut self, ch: u32, out: &mut Vec<u8>) {
        match self.id {
            CharsetId::Unicode => {
                push_utf16_scalar(internal_to_unicode(ch), out);
            }
            CharsetId::UnicodeComp => {
                if ch >= 0x10000 && (ch - 0x10000) < VN_SYM_COUNT as u32 {
                    let packed = TABLE_UNICODE_COMP[(ch - 0x10000) as usize];
                    let base = (packed & 0xFFFF) as u16;
                    let comb = (packed >> 16) as u16;
                    out.extend_from_slice(&base.to_le_bytes());
                    if comb != 0 {
                        out.extend_from_slice(&comb.to_le_bytes());
                    }
                } else {
                    push_utf16_scalar(ch, out);
                }
            }
            CharsetId::Utf8 | CharsetId::XUtf8 => {
                let u = internal_to_unicode(ch);
                let mut buf = [0u8; 4];
                if let Some(c) = char::from_u32(u) {
                    out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
                } else {
                    out.push(b'?');
                }
            }
            CharsetId::NcrDec => {
                let u = internal_to_unicode(ch);
                if u < 0x80 {
                    out.push(u as u8);
                } else {
                    push_ncr_dec(u, out);
                }
            }
            CharsetId::NcrHex => {
                let u = internal_to_unicode(ch);
                if u < 0x100 {
                    out.push(u as u8);
                } else {
                    push_ncr_hex(u, out);
                }
            }
            CharsetId::UnicodeCString => {
                let u = internal_to_unicode(ch);
                if u < 0x80 && !(u as u8).is_ascii_hexdigit() && u != b'x' as u32 && u != b'X' as u32
                {
                    out.push(u as u8);
                } else {
                    push_cstring_hex(u, out);
                }
            }
            CharsetId::VnInternal => {
                out.extend_from_slice(&ch.to_le_bytes());
            }
            CharsetId::Viqr | CharsetId::Utf8Viqr => {
                self.encode_viqr(ch, out);
            }
            CharsetId::WinCp1258 => {
                let tbl = wincp1258_table();
                if ch < 0x10000 {
                    if ch > 0xFF || tbl.first_byte[ch as usize] != 0 {
                        out.push(b'#');
                    } else {
                        out.push(ch as u8);
                    }
                } else {
                    let sym = (ch - 0x10000) as usize;
                    let w = tbl.encode[sym];
                    if (w & 0xFF00) != 0 {
                        out.push((w & 0xFF) as u8);
                        out.push((w >> 8) as u8);
                    } else {
                        let b = w as u8;
                        out.push(if tbl.first_byte[b as usize] == 0xFFFF {
                            b'#'
                        } else {
                            b
                        });
                    }
                }
            }
            CharsetId::Tcvn3
            | CharsetId::Vps
            | CharsetId::Viscii
            | CharsetId::BkHcm1
            | CharsetId::VietwareF
            | CharsetId::Tcvn3H => {
                let tbl = single_table(self.id);
                if ch < 0x10000 {
                    if ch > 0xFF || tbl.decode[ch as usize] != 0 {
                        out.push(b'#');
                    } else {
                        out.push(ch as u8);
                    }
                } else {
                    let sym = (ch - 0x10000) as usize;
                    let b = tbl.encode[sym];
                    if b == 0 && (ch == 65737 || ch == 65738) {
                        out.push(b'"');
                    } else {
                        out.push(b);
                    }
                }
            }
            CharsetId::VniWin | CharsetId::BkHcm2 | CharsetId::VietwareX | CharsetId::VniMac => {
                let tbl = double_table(self.id);
                if ch < 0x10000 {
                    if ch > 0xFF || tbl.first_byte[ch as usize] != 0 {
                        out.push(b'#');
                    } else {
                        out.push(ch as u8);
                    }
                } else {
                    let sym = (ch - 0x10000) as usize;
                    let w = tbl.encode[sym];
                    if (w & 0xFF00) != 0 {
                        out.push((w & 0xFF) as u8);
                        out.push((w >> 8) as u8);
                    } else {
                        let b = w as u8;
                        out.push(if tbl.first_byte[b as usize] == 0xFFFF {
                            b'#'
                        } else {
                            b
                        });
                    }
                }
            }
        }
    }

    fn encode_viqr(&mut self, ch: u32, out: &mut Vec<u8>) {
        let marks = viqr_mark_table();
        if ch >= 0x10000 && (ch - 0x10000) < VN_SYM_COUNT as u32 {
            let v = TABLE_VIQR[(ch - 0x10000) as usize];
            let b0 = (v & 0xFF) as u8;
            out.push(b0);
            if self.viqr_matcher.feed(b0) {
                self.viqr_in_url = true;
            }
            if self.viqr_in_url && matches!(b0, b' ' | b'\t' | b'\r' | b'\n') {
                self.viqr_in_url = false;
            }
            if (v & 0xFF00) == 0 {
                let upper = b0.to_ascii_uppercase();
                self.viqr_prev_vowel = is_viqr_vowel_ascii(b0);
                self.viqr_prev_a = upper == b'A';
                self.viqr_prev_ou = upper == b'O' || upper == b'U';
                self.viqr_prev_aeo = matches!(upper, b'A' | b'E' | b'O');
            } else {
                let b1 = ((v >> 8) & 0xFF) as u8;
                out.push(b1);
                if (v & 0x00FF_0000) != 0 {
                    out.push(((v >> 16) & 0xFF) as u8);
                    self.viqr_prev_vowel = false;
                } else {
                    let m = marks[b1 as usize];
                    self.viqr_prev_vowel = matches!(m, 12 | 24 | 26);
                }
                self.viqr_matcher.reset();
                self.viqr_prev_a = false;
                self.viqr_prev_ou = false;
                self.viqr_prev_aeo = false;
            }
            return;
        }
        if ch > 0xFF {
            out.push(b'#');
            if self.viqr_matcher.feed(b'#') {
                self.viqr_in_url = true;
            }
            self.viqr_prev_vowel = false;
            self.viqr_prev_a = false;
            self.viqr_prev_ou = false;
            self.viqr_prev_aeo = false;
            return;
        }
        let b = ch as u8;
        let m = marks[b as usize];
        let need_esc = !self.opts.viqr_esc
            && !self.viqr_in_url
            && (b == b'\\'
                || ((1..=10).contains(&m) && self.viqr_prev_vowel)
                || (m == 12 && self.viqr_prev_aeo)
                || (m == 24 && self.viqr_prev_a)
                || (m == 26 && self.viqr_prev_ou));
        if need_esc {
            out.push(b'\\');
            if self.viqr_matcher.feed(b'\\') {
                self.viqr_in_url = true;
            }
        }
        out.push(b);
        if self.viqr_matcher.feed(b) {
            self.viqr_in_url = true;
        }
        if self.viqr_in_url && matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
            self.viqr_in_url = false;
        }
        self.viqr_prev_vowel = false;
        self.viqr_prev_a = false;
        self.viqr_prev_ou = false;
        self.viqr_prev_aeo = false;
    }
}

#[inline]
pub(crate) fn push_utf16_scalar(ch: u32, out: &mut Vec<u8>) {
    if ch < 0x10000 {
        out.extend_from_slice(&(ch as u16).to_le_bytes());
    } else if let Some(c) = char::from_u32(ch) {
        let mut buf = [0u16; 2];
        for w in c.encode_utf16(&mut buf) {
            out.extend_from_slice(&w.to_le_bytes());
        }
    } else {
        out.extend_from_slice(&(ch as u16).to_le_bytes());
    }
}

const HEX_UPPER: &[u8; 16] = b"0123456789ABCDEF";

#[inline]
fn push_ncr_dec(mut u: u32, out: &mut Vec<u8>) {
    let mut buf = [0u8; 16];
    let mut i = buf.len();
    i -= 1;
    buf[i] = b';';
    if u == 0 {
        i -= 1;
        buf[i] = b'0';
    } else {
        while u > 0 {
            i -= 1;
            buf[i] = b'0' + (u % 10) as u8;
            u /= 10;
        }
    }
    i -= 1;
    buf[i] = b'#';
    i -= 1;
    buf[i] = b'&';
    out.extend_from_slice(&buf[i..]);
}

#[inline]
fn push_ncr_hex(mut u: u32, out: &mut Vec<u8>) {
    let mut buf = [0u8; 16];
    let mut i = buf.len();
    i -= 1;
    buf[i] = b';';
    if u == 0 {
        i -= 1;
        buf[i] = b'0';
    } else {
        while u > 0 {
            i -= 1;
            buf[i] = HEX_UPPER[(u & 0xF) as usize];
            u >>= 4;
        }
    }
    i -= 1;
    buf[i] = b'x';
    i -= 1;
    buf[i] = b'#';
    i -= 1;
    buf[i] = b'&';
    out.extend_from_slice(&buf[i..]);
}

#[inline]
fn push_cstring_hex(mut u: u32, out: &mut Vec<u8>) {
    let mut buf = [0u8; 12];
    let mut i = buf.len();
    if u == 0 {
        i -= 1;
        buf[i] = b'0';
    } else {
        while u > 0 {
            i -= 1;
            buf[i] = HEX_UPPER[(u & 0xF) as usize];
            u >>= 4;
        }
    }
    i -= 1;
    buf[i] = b'x';
    i -= 1;
    buf[i] = b'\\';
    out.extend_from_slice(&buf[i..]);
}

fn hex_val(b: u8) -> u32 {
    match b {
        b'0'..=b'9' => (b - b'0') as u32,
        b'a'..=b'f' => (b - b'a' + 10) as u32,
        b'A'..=b'F' => (b - b'A' + 10) as u32,
        _ => 0,
    }
}

fn estimate_output_capacity(
    in_charset: CharsetId,
    out_charset: CharsetId,
    input_len: usize,
) -> usize {
    let in_utf16 = matches!(in_charset, CharsetId::Unicode | CharsetId::UnicodeComp);
    let out_utf16 = matches!(out_charset, CharsetId::Unicode | CharsetId::UnicodeComp);
    let out_single_byte = matches!(
        out_charset,
        CharsetId::Tcvn3
            | CharsetId::Viscii
            | CharsetId::Vps
            | CharsetId::BkHcm1
            | CharsetId::VietwareF
            | CharsetId::WinCp1258
    );
    if !in_utf16 && out_utf16 {
        input_len.saturating_mul(2)
    } else if in_utf16 && out_single_byte {
        input_len / 2 + 16
    } else {
        input_len
    }
}

#[inline]
fn apply_convert_transforms(mut ch: u32, opts: ConvertOptions) -> u32 {
    if opts.to_upper {
        ch = internal_to_upper(ch);
    } else if opts.to_lower {
        ch = internal_to_lower(ch);
    }
    if opts.remove_tone {
        ch = internal_strip_tone(ch);
    }
    ch
}

/// Converts a byte slice from `in_charset` to `out_charset` using `opts`.
pub fn convert_bytes(
    in_charset: CharsetId,
    out_charset: CharsetId,
    input: &[u8],
    opts: ConvertOptions,
) -> Vec<u8> {
    let mut dec = CharsetDecoder::new(in_charset, opts);
    let mut enc = CharsetEncoder::new(out_charset, opts);
    let mut out = Vec::with_capacity(estimate_output_capacity(in_charset, out_charset, input.len()));
    let mut pos = 0;
    while let Some(ch) = dec.next_char(input, &mut pos) {
        if ch == u32::MAX {
            continue;
        }
        enc.write_char(apply_convert_transforms(ch, opts), &mut out);
    }
    out
}

/// Decodes `input` to precomposed UTF-16LE (`uni_dst`) and lossy ANSI fallback (`ansi_dst`)
/// in a single pass. Returns `Some(utf16_units_written)` on success, or `None` if either
/// destination buffer is too small.
pub fn convert_to_utf16_and_ansi_le(
    in_charset: CharsetId,
    input: &[u8],
    opts: ConvertOptions,
    uni_dst: &mut [u8],
    ansi_dst: &mut [u8],
) -> Option<usize> {
    let mut dec = CharsetDecoder::new(in_charset, opts);
    let mut pos = 0;
    let mut units = 0usize;
    while let Some(ch) = dec.next_char(input, &mut pos) {
        if ch == u32::MAX {
            continue;
        }
        let u = internal_to_unicode(apply_convert_transforms(ch, opts));
        if u >= 0x10000
            && let Some(c) = char::from_u32(u)
        {
            let mut buf = [0u16; 2];
            let encoded = c.encode_utf16(&mut buf);
            let next_units = units.checked_add(encoded.len())?;
            if next_units.checked_mul(2)? > uni_dst.len() || next_units > ansi_dst.len() {
                return None;
            }
            for &w in &*encoded {
                let off = units * 2;
                uni_dst[off..off + 2].copy_from_slice(&w.to_le_bytes());
                ansi_dst[units] = if w > 0xFF { b'?' } else { w as u8 };
                units += 1;
            }
        } else {
            let next_units = units.checked_add(1)?;
            if next_units.checked_mul(2)? > uni_dst.len() || next_units > ansi_dst.len() {
                return None;
            }
            let w = u as u16;
            let off = units * 2;
            uni_dst[off..off + 2].copy_from_slice(&w.to_le_bytes());
            ansi_dst[units] = if w > 0xFF { b'?' } else { w as u8 };
            units = next_units;
        }
    }
    Some(units)
}

/// Encodes a slice of internal `u32` codes into `out_charset`.
pub fn encode_internal_slice(out_charset: CharsetId, codes: &[u32]) -> Vec<u8> {
    if out_charset == CharsetId::Unicode {
        let mut out = Vec::with_capacity(codes.len() * 2);
        for &ch in codes {
            if ch != u32::MAX {
                push_utf16_scalar(internal_to_unicode(ch), &mut out);
            }
        }
        return out;
    }
    let mut enc = CharsetEncoder::new(out_charset, ConvertOptions::default());
    let mut out = Vec::with_capacity(codes.len() * 2);
    for &ch in codes {
        if ch != u32::MAX {
            enc.write_char(ch, &mut out);
        }
    }
    out
}

/// Decodes bytes in `in_charset` into internal `u32` codes.
pub fn decode_to_internal(in_charset: CharsetId, input: &[u8]) -> Vec<u32> {
    let mut dec = CharsetDecoder::new(in_charset, ConvertOptions::default());
    let mut out = Vec::with_capacity(input.len());
    let mut pos = 0;
    while let Some(ch) = dec.next_char(input, &mut pos) {
        if ch != u32::MAX {
            out.push(ch);
        }
    }
    out
}

#[inline]
fn hex_len(u: u32) -> usize {
    if u == 0 {
        1
    } else {
        ((35 - u.leading_zeros()) >> 2) as usize
    }
}

/// Returns the encoded byte length of a single internal `u32` code without allocating.
#[inline]
pub fn encoded_len_of_internal(out_charset: CharsetId, ch: u32) -> usize {
    if ch == u32::MAX {
        return 0;
    }
    match out_charset {
        CharsetId::Unicode => char::from_u32(internal_to_unicode(ch)).map_or(2, |c| c.len_utf16() * 2),
        CharsetId::UnicodeComp => {
            if ch >= 0x10000 && (ch - 0x10000) < VN_SYM_COUNT as u32 {
                if (TABLE_UNICODE_COMP[(ch - 0x10000) as usize] >> 16) != 0 {
                    4
                } else {
                    2
                }
            } else {
                char::from_u32(ch).map_or(2, |c| c.len_utf16() * 2)
            }
        }
        CharsetId::Utf8 | CharsetId::XUtf8 => {
            char::from_u32(internal_to_unicode(ch)).map_or(1, |c| c.len_utf8())
        }
        CharsetId::Tcvn3
        | CharsetId::Vps
        | CharsetId::Viscii
        | CharsetId::BkHcm1
        | CharsetId::VietwareF
        | CharsetId::Tcvn3H => 1,
        CharsetId::VniWin | CharsetId::BkHcm2 | CharsetId::VietwareX | CharsetId::VniMac => {
            if !(0x10000..0x10000 + VN_SYM_COUNT as u32).contains(&ch) {
                1
            } else {
                let w = double_table(out_charset).encode[(ch - 0x10000) as usize];
                if (w & 0xFF00) != 0 { 2 } else { 1 }
            }
        }
        CharsetId::WinCp1258 => {
            if !(0x10000..0x10000 + VN_SYM_COUNT as u32).contains(&ch) {
                1
            } else {
                let w = wincp1258_table().encode[(ch - 0x10000) as usize];
                if (w & 0xFF00) != 0 { 2 } else { 1 }
            }
        }
        CharsetId::VnInternal => 4,
        CharsetId::NcrDec => {
            let u = internal_to_unicode(ch);
            if u < 0x80 {
                1
            } else {
                3 + u.ilog10() as usize + 1
            }
        }
        CharsetId::NcrHex => {
            let u = internal_to_unicode(ch);
            if u < 0x100 { 1 } else { 4 + hex_len(u) }
        }
        CharsetId::UnicodeCString => {
            let u = internal_to_unicode(ch);
            if u < 0x80 && !(u as u8).is_ascii_hexdigit() && u != b'x' as u32 && u != b'X' as u32 {
                1
            } else {
                2 + hex_len(u)
            }
        }
        CharsetId::Viqr | CharsetId::Utf8Viqr => {
            if ch >= 0x10000 && (ch - 0x10000) < VN_SYM_COUNT as u32 {
                let v = TABLE_VIQR[(ch - 0x10000) as usize];
                if (v & 0x00FF_0000) != 0 {
                    3
                } else if (v & 0xFF00) != 0 {
                    2
                } else {
                    1
                }
            } else if ch == b'\\' as u32 {
                2
            } else {
                1
            }
        }
    }
}

/// Converts a file atomically via a temp file in the destination directory.
pub fn convert_file(
    in_charset: CharsetId,
    out_charset: CharsetId,
    in_path: &std::path::Path,
    out_path: &std::path::Path,
    opts: ConvertOptions,
) -> Result<(), ConvertError> {
    let data = std::fs::read(in_path).map_err(|_| ConvertError::InputOpenFailed)?;
    let mut converted = Vec::new();
    if out_charset == CharsetId::Unicode {
        converted.extend_from_slice(&[0xFF, 0xFE]); // UTF-16LE BOM as UniKeyNT writes
    }
    // Strip input UTF-16LE BOM when reading Unicode input
    let slice = if matches!(in_charset, CharsetId::Unicode | CharsetId::UnicodeComp)
        && data.len() >= 2
        && data[0] == 0xFF
        && data[1] == 0xFE
    {
        &data[2..]
    } else if matches!(in_charset, CharsetId::Utf8 | CharsetId::XUtf8)
        && data.len() >= 3
        && data[0] == 0xEF
        && data[1] == 0xBB
        && data[2] == 0xBF
    {
        &data[3..]
    } else {
        &data
    };
    converted.extend_from_slice(&convert_bytes(in_charset, out_charset, slice, opts));

    let tmp_path = out_path.with_extension("uktmp");
    std::fs::write(&tmp_path, &converted).map_err(|_| ConvertError::OutputOpenFailed)?;
    if let Err(_) = std::fs::rename(&tmp_path, out_path) {
        let _ = std::fs::remove_file(out_path);
        std::fs::rename(&tmp_path, out_path).map_err(|_| {
            let _ = std::fs::remove_file(&tmp_path);
            ConvertError::OutputWriteFailed
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unicode_to_vn_sym_opt_matches_table_unicode_exhaustively() {
        let mut expected = [None; 65536];
        for (i, &u) in TABLE_UNICODE.iter().enumerate() {
            assert!(
                expected[u as usize].is_none(),
                "duplicate code unit U+{u:04X} in TABLE_UNICODE"
            );
            expected[u as usize] = Some(i);
        }
        for cp in 0u32..=0xFFFF {
            assert_eq!(
                unicode_to_vn_sym_opt(cp as u16),
                expected[cp as usize],
                "mismatch at U+{cp:04X}"
            );
        }
    }

    #[test]
    fn encoded_len_of_internal_matches_encoder() {
        let charsets = [
            CharsetId::Unicode,
            CharsetId::Utf8,
            CharsetId::NcrDec,
            CharsetId::NcrHex,
            CharsetId::UnicodeComp,
            CharsetId::WinCp1258,
            CharsetId::UnicodeCString,
            CharsetId::VnInternal,
            CharsetId::Viqr,
            CharsetId::Utf8Viqr,
            CharsetId::XUtf8,
            CharsetId::Tcvn3,
            CharsetId::Vps,
            CharsetId::Viscii,
            CharsetId::BkHcm1,
            CharsetId::VietwareF,
            CharsetId::Tcvn3H,
            CharsetId::VniWin,
            CharsetId::BkHcm2,
            CharsetId::VietwareX,
            CharsetId::VniMac,
        ];
        let mut samples = vec![
            0u32,
            b'a' as u32,
            b'Z' as u32,
            b'0' as u32,
            b'f' as u32,
            b'x' as u32,
            b'X' as u32,
            b'\\' as u32,
            b' ' as u32,
            0x7F,
            0x80,
            0xE9,
            0xFF,
            0x100,
            0x1EA1,
            0xD800,
            0x1F60A,
            u32::MAX,
        ];
        for i in 0..VN_SYM_COUNT as u32 {
            samples.push(0x10000 + i);
        }
        let mut tmp = Vec::with_capacity(16);
        for cs in charsets {
            let is_table_byte_cs = matches!(
                cs,
                CharsetId::WinCp1258
                    | CharsetId::Tcvn3
                    | CharsetId::Vps
                    | CharsetId::Viscii
                    | CharsetId::BkHcm1
                    | CharsetId::VietwareF
                    | CharsetId::Tcvn3H
                    | CharsetId::VniWin
                    | CharsetId::BkHcm2
                    | CharsetId::VietwareX
                    | CharsetId::VniMac
            );
            for &ch in &samples {
                // Single/double-byte CharsetEncoder::write_char assumes ch > 0xFFFF is in VN_SYM_COUNT.
                if is_table_byte_cs && ch >= 0x10000 + VN_SYM_COUNT as u32 {
                    continue;
                }
                tmp.clear();
                if ch != u32::MAX {
                    let mut enc = CharsetEncoder::new(cs, ConvertOptions::default());
                    enc.write_char(ch, &mut tmp);
                }
                assert_eq!(
                    encoded_len_of_internal(cs, ch),
                    tmp.len(),
                    "len mismatch for charset={cs:?} ch=0x{ch:X}"
                );
            }
        }
    }
}
