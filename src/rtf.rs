//! Rich Text Format (RTF) Vietnamese charset converter.
//!
//! Mirrors UniKeyNT's `RtfBIStream`/`RtfBOStream` (`0x1400274A0..0x140029AD0`):
//! - Preserves RTF structure, control words, and brace nesting.
//! - Skips non-content metadata groups (`fonttbl`, `colortbl`, `stylesheet`,
//!   `author`, `comment`, `creatim`, `revtim`, `printim`, `buptim`, `doccomm`,
//!   `keywords`, `operator`, `subject`, `title`, `userprops`, `panose`, `ftnsep`,
//!   `ftnsepc`, `ftncn`, `private1`).
//! - Decodes `\'hh` hex bytes and `\uN` signed decimal Unicode escapes (skipping
//!   the fallback replacement byte following `\uN`).
//! - Rewrites font names between legacy TCVN3 (`.Vn*`), VNI (`VNI-*`), VPS
//!   (`VPS *`), and Unicode fonts (`Times New Roman`, `Arial`, `Courier New`,
//!   `Verdana`, `Tahoma`, `Palatino Linotype`) and updates `\fcharset` / `\ansicpg`.

use crate::charsets::{CharsetDecoder, CharsetEncoder, CharsetId, ConvertOptions};

const SKIP_GROUPS: &[&str] = &[
    "author", "buptim", "colortbl", "comment", "creatim", "doccomm", "fonttbl", "ftncn", "ftnsep",
    "ftnsepc", "keywords", "operator", "panose", "printim", "private1", "revtim", "stylesheet",
    "subject", "title", "userprops",
];

const FONT_MAP: &[(&str, &str, &str, &str)] = &[
    // (Unicode, TCVN3, VNI, VPS)
    ("Times New Roman", ".VnTime", "VNI-Times", "VPS Times"),
    ("Arial", ".VnArial", "VNI-Helve", "VPS Helv"),
    ("Courier New", ".VnCourier New", "VNI-Couri", "VPS Courier"),
    ("Verdana", ".VnArial", "VNI-Helve", "VPS Helv"),
    ("Tahoma", ".VnArial", "VNI-Helve", "VPS Helv"),
    ("Palatino Linotype", ".VnTime", "VNI-Palatin", "VPS Times"),
];

fn map_font_name(name: &str, out_charset: CharsetId, min_font_set: bool) -> String {
    let trimmed = name.trim();
    if min_font_set {
        return match out_charset {
            CharsetId::Tcvn3 => ".VnTime".to_string(),
            CharsetId::VniWin => "VNI-Times".to_string(),
            CharsetId::Vps => "VPS Times".to_string(),
            _ => "Times New Roman".to_string(),
        };
    }
    let is_lower_legacy = trimmed.to_ascii_lowercase();
    for &(uni, tcvn, vni, vps) in FONT_MAP {
        if is_lower_legacy == uni.to_ascii_lowercase()
            || is_lower_legacy == tcvn.to_ascii_lowercase()
            || is_lower_legacy == vni.to_ascii_lowercase()
            || is_lower_legacy == vps.to_ascii_lowercase()
        {
            return match out_charset {
                CharsetId::Tcvn3 => tcvn.to_string(),
                CharsetId::VniWin => vni.to_string(),
                CharsetId::Vps => vps.to_string(),
                _ => uni.to_string(),
            };
        }
    }
    if is_lower_legacy.starts_with(".vn") && matches!(out_charset, CharsetId::Unicode | CharsetId::Utf8) {
        return if is_lower_legacy.contains("arial") {
            "Arial".to_string()
        } else if is_lower_legacy.contains("courier") {
            "Courier New".to_string()
        } else {
            "Times New Roman".to_string()
        };
    }
    if is_lower_legacy.starts_with("vni-") && matches!(out_charset, CharsetId::Unicode | CharsetId::Utf8) {
        return if is_lower_legacy.contains("helve") {
            "Arial".to_string()
        } else if is_lower_legacy.contains("couri") {
            "Courier New".to_string()
        } else {
            "Times New Roman".to_string()
        };
    }
    trimmed.to_string()
}

fn target_fcharset(out_charset: CharsetId) -> u32 {
    match out_charset {
        CharsetId::Unicode | CharsetId::UnicodeComp | CharsetId::Utf8 | CharsetId::WinCp1258 => 163,
        _ => 0,
    }
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn write_rtf_escaped_bytes(bytes: &[u8], out: &mut Vec<u8>) {
    for &b in bytes {
        match b {
            b'\\' | b'{' | b'}' => {
                out.push(b'\\');
                out.push(b);
            }
            0x20..=0x7E => out.push(b),
            _ => {
                out.extend_from_slice(format!("\\'{b:02x}").as_bytes());
            }
        }
    }
}

fn write_rtf_internal(
    ch: u32,
    out_charset: CharsetId,
    enc: &mut CharsetEncoder,
    out: &mut Vec<u8>,
) {
    match out_charset {
        CharsetId::Unicode | CharsetId::UnicodeComp => {
            let mut raw = Vec::new();
            enc.write_char(ch, &mut raw);
            let mut i = 0;
            while i + 1 < raw.len() {
                let u = u16::from_le_bytes([raw[i], raw[i + 1]]);
                i += 2;
                if u < 0x80 && u >= 0x20 {
                    write_rtf_escaped_bytes(&[u as u8], out);
                } else if u < 0x20 {
                    out.push(u as u8);
                } else {
                    let signed = u as i16;
                    out.extend_from_slice(format!("\\u{signed}?").as_bytes());
                }
            }
        }
        _ => {
            let mut raw = Vec::new();
            enc.write_char(ch, &mut raw);
            write_rtf_escaped_bytes(&raw, out);
        }
    }
}

fn rewrite_fonttbl(block: &str, out_charset: CharsetId, min_font_set: bool) -> String {
    let mut result = String::with_capacity(block.len());
    let fcharset = target_fcharset(out_charset);
    let mut i = 0;
    let bytes = block.as_bytes();
    while i < bytes.len() {
        if block[i..].starts_with("\\fcharset") {
            result.push_str("\\fcharset");
            i += 9;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            result.push_str(&fcharset.to_string());
        } else if bytes[i] == b' ' {
            // Look ahead to font name terminating with `;`
            let mut j = i + 1;
            while j < bytes.len() && bytes[j] != b';' && bytes[j] != b'{' && bytes[j] != b'}' && bytes[j] != b'\\' {
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b';' && j > i + 1 {
                let mapped = map_font_name(&block[i + 1..j], out_charset, min_font_set);
                result.push(' ');
                result.push_str(&mapped);
                result.push(';');
                i = j + 1;
            } else {
                result.push(' ');
                i += 1;
            }
        } else {
            let ch = block[i..].chars().next().unwrap();
            result.push(ch);
            i += ch.len_utf8();
        }
    }
    result
}

/// Converts an RTF document buffer from `in_charset` to `out_charset`.
pub fn convert_rtf(
    in_charset: CharsetId,
    out_charset: CharsetId,
    input: &[u8],
    opts: ConvertOptions,
) -> Vec<u8> {
    let mut dec = CharsetDecoder::new(in_charset, opts);
    let mut enc = CharsetEncoder::new(out_charset, opts);
    let mut out = Vec::with_capacity(input.len() + 64);
    let mut depth: usize = 0;
    let mut skip_stack: Vec<usize> = Vec::new();
    let mut text_buf: Vec<u8> = Vec::new();
    let mut i = 0;

    let flush_text = |buf: &mut Vec<u8>, dec: &mut CharsetDecoder, enc: &mut CharsetEncoder, out: &mut Vec<u8>| {
        if buf.is_empty() {
            return;
        }
        if matches!(in_charset, CharsetId::Unicode | CharsetId::UnicodeComp) {
            for &b in buf.iter() {
                let mut ch = crate::charsets::cp1252_byte_to_internal(b);
                if opts.to_upper {
                    ch = crate::charsets::internal_to_upper(ch);
                } else if opts.to_lower {
                    ch = crate::charsets::internal_to_lower(ch);
                }
                if opts.remove_tone {
                    ch = crate::charsets::internal_strip_tone(ch);
                }
                write_rtf_internal(ch, out_charset, enc, out);
            }
            buf.clear();
            return;
        }
        let mut pos = 0;
        while let Some(mut ch) = dec.next_char(buf, &mut pos) {
            if ch == u32::MAX {
                continue;
            }
            if opts.to_upper {
                ch = crate::charsets::internal_to_upper(ch);
            } else if opts.to_lower {
                ch = crate::charsets::internal_to_lower(ch);
            }
            if opts.remove_tone {
                ch = crate::charsets::internal_strip_tone(ch);
            }
            write_rtf_internal(ch, out_charset, enc, out);
        }
        buf.clear();
    };

    while i < input.len() {
        let b = input[i];
        let skipping = !skip_stack.is_empty();
        if b == b'{' {
            flush_text(&mut text_buf, &mut dec, &mut enc, &mut out);
            depth += 1;
            // Peek for control word right after `{`
            let mut j = i + 1;
            let mut is_star = false;
            if j < input.len() && input[j] == b'\\' {
                j += 1;
                if j < input.len() && input[j] == b'*' {
                    is_star = true;
                    j += 1;
                    while j < input.len() && input[j].is_ascii_whitespace() {
                        j += 1;
                    }
                    if j < input.len() && input[j] == b'\\' {
                        j += 1;
                    }
                }
                let start = j;
                while j < input.len() && input[j].is_ascii_alphabetic() {
                    j += 1;
                }
                let word = std::str::from_utf8(&input[start..j]).unwrap_or("");
                if word == "fonttbl" && !skipping {
                    // Capture entire fonttbl group to rewrite fonts cleanly
                    let mut d = 1usize;
                    let mut k = i + 1;
                    while k < input.len() && d > 0 {
                        match input[k] {
                            b'\\' => k += 2,
                            b'{' => {
                                d += 1;
                                k += 1;
                            }
                            b'}' => {
                                d -= 1;
                                k += 1;
                            }
                            _ => k += 1,
                        }
                    }
                    let tbl = String::from_utf8_lossy(&input[i..k.min(input.len())]);
                    out.extend_from_slice(rewrite_fonttbl(&tbl, out_charset, opts.min_font_set).as_bytes());
                    depth -= 1;
                    i = k;
                    continue;
                }
                if is_star || SKIP_GROUPS.contains(&word) {
                    skip_stack.push(depth);
                }
            }
            out.push(b'{');
            i += 1;
        } else if b == b'}' {
            flush_text(&mut text_buf, &mut dec, &mut enc, &mut out);
            out.push(b'}');
            if let Some(&sd) = skip_stack.last() {
                if depth == sd {
                    skip_stack.pop();
                }
            }
            depth = depth.saturating_sub(1);
            i += 1;
        } else if b == b'\\' && i + 1 < input.len() {
            let next = input[i + 1];
            if next == b'\'' && i + 3 < input.len() && !skipping {
                if let (Some(hi), Some(lo)) = (hex_nibble(input[i + 2]), hex_nibble(input[i + 3])) {
                    text_buf.push((hi << 4) | lo);
                    i += 4;
                    continue;
                }
            }
            if matches!(next, b'\\' | b'{' | b'}') {
                if skipping {
                    out.push(b'\\');
                    out.push(next);
                } else {
                    text_buf.push(next);
                }
                i += 2;
                continue;
            }
            // Control word
            let mut j = i + 1;
            while j < input.len() && input[j].is_ascii_alphabetic() {
                j += 1;
            }
            let word = std::str::from_utf8(&input[i + 1..j]).unwrap_or("");
            let param_start = j;
            if j < input.len() && input[j] == b'-' {
                j += 1;
            }
            while j < input.len() && input[j].is_ascii_digit() {
                j += 1;
            }
            let param = std::str::from_utf8(&input[param_start..j]).unwrap_or("");
            let has_space = j < input.len() && input[j] == b' ';
            if has_space {
                j += 1;
            }
            if !skipping && word == "u" {
                if let Ok(n) = param.parse::<i32>() {
                    let u = (n & 0xFFFF) as u16;
                    flush_text(&mut text_buf, &mut dec, &mut enc, &mut out);
                    let mut ch = crate::charsets::unicode_to_internal(u as u32);
                    if opts.to_upper {
                        ch = crate::charsets::internal_to_upper(ch);
                    } else if opts.to_lower {
                        ch = crate::charsets::internal_to_lower(ch);
                    }
                    if opts.remove_tone {
                        ch = crate::charsets::internal_strip_tone(ch);
                    }
                    write_rtf_internal(ch, out_charset, &mut enc, &mut out);
                    // Skip fallback replacement char (`?` or `\'xx`)
                    if j < input.len() {
                        if input[j] == b'\\' && j + 3 < input.len() && input[j + 1] == b'\'' {
                            j += 4;
                        } else if input[j] != b'{' && input[j] != b'}' && input[j] != b'\\' {
                            j += 1;
                        }
                    }
                    i = j;
                    continue;
                }
            }
            if word == "ansicpg" && !skipping {
                flush_text(&mut text_buf, &mut dec, &mut enc, &mut out);
                let cp = if matches!(out_charset, CharsetId::WinCp1258) {
                    1258
                } else {
                    1252
                };
                out.extend_from_slice(format!("\\ansicpg{cp} ").as_bytes());
                i = j;
                continue;
            }
            if word == "plain" || word == "ldblquote" || word == "rdblquote" || word == "emdash" || word == "endash" {
                flush_text(&mut text_buf, &mut dec, &mut enc, &mut out);
                out.extend_from_slice(&input[i..j]);
                i = j;
                continue;
            }
            flush_text(&mut text_buf, &mut dec, &mut enc, &mut out);
            out.extend_from_slice(&input[i..j]);
            i = j;
        } else if b == b'\r' || b == b'\n' {
            flush_text(&mut text_buf, &mut dec, &mut enc, &mut out);
            out.push(b);
            i += 1;
        } else {
            if skipping {
                out.push(b);
            } else {
                text_buf.push(b);
            }
            i += 1;
        }
    }
    flush_text(&mut text_buf, &mut dec, &mut enc, &mut out);
    out
}

/// Converts an RTF file from `in_charset` to `out_charset`.
pub fn convert_rtf_file(
    in_charset: CharsetId,
    out_charset: CharsetId,
    in_path: &std::path::Path,
    out_path: &std::path::Path,
    opts: ConvertOptions,
) -> Result<(), crate::charsets::ConvertError> {
    let data = std::fs::read(in_path).map_err(|_| crate::charsets::ConvertError::InputOpenFailed)?;
    let out = convert_rtf(in_charset, out_charset, &data, opts);
    let tmp_path = out_path.with_extension("uktmp");
    std::fs::write(&tmp_path, &out).map_err(|_| crate::charsets::ConvertError::OutputOpenFailed)?;
    if std::fs::rename(&tmp_path, out_path).is_err() {
        let _ = std::fs::remove_file(out_path);
        std::fs::rename(&tmp_path, out_path).map_err(|_| {
            let _ = std::fs::remove_file(&tmp_path);
            crate::charsets::ConvertError::OutputWriteFailed
        })?;
    }
    Ok(())
}
