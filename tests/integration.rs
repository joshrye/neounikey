use neounikey::charsets::{
    CharsetId, ConvertOptions, INPUT_CHARSETS, OUTPUT_CHARSETS, convert_bytes, convert_file,
    decode_to_internal, encode_internal_slice, swap_charset_indices,
};
use neounikey::config::{
    HotkeyTracker, Modifiers, SwitchHotkey, UserPref, default_config_path,
    default_quirk_processes, load_config_from_file, normalize_quirk_process,
    normalize_quirk_processes, save_config_to_file,
};
use neounikey::engine::UkEngine;
use neounikey::input_method::{InputMethodId, load_keymap_file, parse_keymap_str, save_keymap_file};
use neounikey::macro_table::MacroTable;
use neounikey::process_state::ProcessStateStore;
use neounikey::rtf::convert_rtf;

/// Simulates typing ASCII keys (use `\x08` for Backspace) into a Unicode editor buffer.
fn type_seq(engine: &mut UkEngine, keys: &str) -> String {
    let mut screen: Vec<u16> = Vec::new();
    for b in keys.bytes() {
        let out = if b == 0x08 {
            engine.process_backspace()
        } else {
            let shift = b.is_ascii_uppercase();
            engine.set_modifiers(shift, false);
            engine.process(b as i32)
        };
        if out.modified {
            let keep = screen.len().saturating_sub(out.backspaces);
            screen.truncate(keep);
            if out.raw_output {
                for &rb in &out.bytes {
                    screen.push(rb as u16);
                }
            } else {
                for chunk in out.bytes.chunks_exact(2) {
                    screen.push(u16::from_le_bytes([chunk[0], chunk[1]]));
                }
            }
        } else if b == 0x08 {
            screen.pop();
        } else {
            screen.push(b as u16);
        }
    }
    String::from_utf16_lossy(&screen)
}

fn new_telex() -> UkEngine {
    let mut e = UkEngine::new();
    e.set_input_method(InputMethodId::Telex);
    e.options.viet_mode = true;
    e.options.free_marking = true;
    e.options.modern_style = false;
    e.options.spell_check_enabled = true;
    e.options.auto_non_vn_restore = true;
    e.options.charset = CharsetId::Unicode;
    e
}

#[test]
fn telex_basic_tones_and_marks() {
    let cases = [
        ("as", "á"),
        ("af", "à"),
        ("ar", "ả"),
        ("ax", "ã"),
        ("aj", "ạ"),
        ("asz", "a"),
        ("aa", "â"),
        ("ee", "ê"),
        ("oo", "ô"),
        ("aw", "ă"),
        ("ow", "ơ"),
        ("uw", "ư"),
        ("w", "ư"),
        ("W", "Ư"),
        ("dd", "đ"),
        ("DD", "Đ"),
        ("Dd", "Đ"),
        ("ddi", "đi"),
        ("Ddi", "Đi"),
        ("DDI", "ĐI"),
        ("tieengs", "tiếng"),
        ("tieesng", "tiếng"),
        ("ddieefn", "điền"),
        ("vieetj", "việt"),
        ("VIEETJ NAM", "VIỆT NAM"),
        ("nhawsm", "nhắm"),
        ("truowfng", "trường"),
        ("duwowng", "dương"),
        ("duowng", "dương"),
        ("tuwowng", "tương"),
        ("tuowng", "tương"),
        ("huowng", "hương"),
        ("thuwowng", "thương"),
        ("toanf", "toàn"),
        ("tieenf", "tiền"),
        ("tieengs vieetj", "tiếng việt"),
        ("[", "ơ"),
        ("]", "ư"),
    ];
    for (keys, expected) in cases {
        let mut e = new_telex();
        assert_eq!(type_seq(&mut e, keys), expected, "keys={keys:?}");
    }
}

#[test]
fn telex_double_tap_undo_and_restore() {
    let cases = [
        ("aaa", "aa"),
        ("eee", "ee"),
        ("ooo", "oo"),
        ("aww", "aw"),
        ("oww", "ow"),
        ("uww", "uw"),
        ("ddd", "dd"),
        ("ass", "as"),
        ("aff", "af"),
        ("ww", "w"),
        ("www", "ww"),
    ];
    for (keys, expected) in cases {
        let mut e = new_telex();
        assert_eq!(type_seq(&mut e, keys), expected, "keys={keys:?}");
    }
}

#[test]
fn telex_modern_vs_classic_tone_placement() {
    let mut classic = new_telex();
    classic.options.modern_style = false;
    assert_eq!(type_seq(&mut classic, "hoaf"), "hòa");
    classic.reset();
    assert_eq!(type_seq(&mut classic, "thuyf"), "thùy");
    classic.reset();
    assert_eq!(type_seq(&mut classic, "hoef"), "hòe");

    let mut modern = new_telex();
    modern.options.modern_style = true;
    assert_eq!(type_seq(&mut modern, "hoaf"), "hoà");
    modern.reset();
    assert_eq!(type_seq(&mut modern, "thuyf"), "thuỳ");
    modern.reset();
    assert_eq!(type_seq(&mut modern, "hoef"), "hoè");
}

#[test]
fn telex_gi_qu_and_end_consonants() {
    let cases = [
        ("gif", "gì"),
        ("giaf", "già"),
        ("gis", "gí"),
        ("gias", "giá"),
        ("quas", "quá"),
        ("quyf", "quỳ"),
        ("mats", "mát"),
        ("mawtj", "mặt"),
    ];
    for (keys, expected) in cases {
        let mut e = new_telex();
        assert_eq!(type_seq(&mut e, keys), expected, "keys={keys:?}");
    }

    // Disallowed tone on ending t/c/ch/p (f/r/x)
    let mut e = new_telex();
    assert_eq!(type_seq(&mut e, "matf"), "matf");
}

#[test]
fn telex_backspace_and_auto_non_vn_restore() {
    let mut e = new_telex();
    assert_eq!(type_seq(&mut e, "hoaf\x08"), "hò");

    let mut e2 = new_telex();
    assert_eq!(type_seq(&mut e2, "windows "), "windows ");
    assert_eq!(type_seq(&mut e2, "google "), "google ");
    assert_eq!(type_seq(&mut e2, "github "), "github ");
    assert_eq!(type_seq(&mut e2, "apple "), "apple ");
    assert_eq!(type_seq(&mut e2, "test "), "tét "); // valid Vietnamese syllable
    assert_eq!(type_seq(&mut e2, "teexs "), "tế "); // x replaced by s -> valid VN syllable
    assert_eq!(type_seq(&mut e2, "asss "), "ass "); // double-tap undo -> `as`, then literal `s` -> `ass`
    assert_eq!(type_seq(&mut e2, "asdg "), "asdg "); // auto-restore on space
    assert_eq!(type_seq(&mut e2, "tieefg "), "tieefg "); // auto-restore invalid ending consonant

    // Manual restore_key_strokes
    let mut e3 = new_telex();
    let typed = type_seq(&mut e3, "tieengs");
    assert_eq!(typed, "tiếng");
    let out = e3.restore_key_strokes();
    assert!(out.modified);
    let restored: String = if out.raw_output {
        out.bytes.iter().map(|&b| b as char).collect()
    } else {
        String::from_utf16_lossy(
            &out.bytes
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect::<Vec<_>>(),
        )
    };
    assert_eq!(restored, "tieengs");
}

#[test]
fn simple_telex_does_not_emit_standalone_u_horn() {
    let mut e = UkEngine::new();
    e.set_input_method(InputMethodId::SimpleTelex);
    assert_eq!(type_seq(&mut e, "w"), "w");
    e.reset();
    assert_eq!(type_seq(&mut e, "aw"), "ă");
    e.reset();
    assert_eq!(type_seq(&mut e, "ow"), "ơ");
    e.reset();
    assert_eq!(type_seq(&mut e, "uw"), "ư");
    e.reset();
    assert_eq!(type_seq(&mut e, "tieengs"), "tiếng");
    e.reset();
    assert_eq!(type_seq(&mut e, "ddi"), "đi");
}

#[test]
fn vni_and_viqr_and_msvi() {
    let mut vni = UkEngine::new();
    vni.set_input_method(InputMethodId::Vni);
    for (keys, expected) in [
        ("tie6ng1", "tiếng"),
        ("d9i", "đi"),
        ("d9ie6n2", "điền"),
        ("tru7o7ng2", "trường"),
        ("a8", "ă"),
        ("a6", "â"),
        ("o7", "ơ"),
        ("u7", "ư"),
        ("a66", "a6"),
    ] {
        vni.reset();
        assert_eq!(type_seq(&mut vni, keys), expected, "vni keys={keys:?}");
    }

    let mut viqr = UkEngine::new();
    viqr.set_input_method(InputMethodId::Viqr);
    for (keys, expected) in [
        ("tie^'ng", "tiếng"),
        ("vie^.t", "việt"),
        ("ddi", "đi"),
        ("a\\.", "a."),
    ] {
        viqr.reset();
        assert_eq!(type_seq(&mut viqr, keys), expected, "viqr keys={keys:?}");
    }

    let mut msvi = UkEngine::new();
    msvi.set_input_method(InputMethodId::MicrosoftVi);
    // Smoke-check digit 1=ă, 2=â, 3=ê, 4=ô, 5=`, 6=?, 7=~, 8=', 9=., 0=đ
    assert_eq!(type_seq(&mut msvi, "0"), "đ");
}

#[test]
fn user_defined_nonstandard_keymap() {
    let weird_map = "\
; Non-standard keymap for testing (intentionally unrelated to Telex/VNI)
Q = Tone0
! = Tone1
@ = Tone2
# = Tone3
$ = Tone4
% = Tone5
7 = Hook-Bowl
8 = Roof-A
9 = Roof-E
0 = Roof-O
~ = D-Mark
";
    let tmp = std::env::temp_dir().join("neounikey_test_keymap.txt");
    std::fs::write(&tmp, weird_map).expect("write weird keymap");
    let entries = load_keymap_file(&tmp).expect("load weird keymap");
    let _ = std::fs::remove_file(&tmp);
    assert_eq!(entries.len(), 11);
    assert_eq!(entries, parse_keymap_str(weird_map));

    let mut e = UkEngine::new();
    e.set_user_keymap(&entries);

    // Non-standard bindings produce Vietnamese output
    assert_eq!(type_seq(&mut e, "tie9ng!"), "tiếng");
    e.reset();
    assert_eq!(type_seq(&mut e, "d~i"), "đi");
    e.reset();
    assert_eq!(type_seq(&mut e, "du7o7ng"), "dương");
    e.reset();
    assert_eq!(type_seq(&mut e, "a8n#"), "ẩn");
    e.reset();
    assert_eq!(type_seq(&mut e, "go0%"), "gộ");
    e.reset();
    assert_eq!(type_seq(&mut e, "ta@q"), "ta");
    e.reset();
    assert_eq!(type_seq(&mut e, "ma$"), "mã");

    // Standard Telex sequences are not transformed
    e.reset();
    assert_eq!(type_seq(&mut e, "tieengs"), "tieengs");
    e.reset();
    assert_eq!(type_seq(&mut e, "ddi"), "ddi");
    e.reset();
    assert_eq!(type_seq(&mut e, "duowng"), "duowng");

    // Round-trip save/load
    save_keymap_file(&tmp, &entries).expect("save keymap");
    let reloaded = load_keymap_file(&tmp).expect("reload keymap");
    let _ = std::fs::remove_file(&tmp);
    assert_eq!(entries, reloaded);
}

#[test]
fn macro_table_utf8_and_engine_expansion() {
    let tmp_dir = std::env::temp_dir();
    let tmp_bom = tmp_dir.join("neounikey_test_macro_bom.txt");
    let tmp_v1 = tmp_dir.join("neounikey_test_macro_v1.txt");
    let mut bom_bytes = vec![0xEF, 0xBB, 0xBF];
    bom_bytes.extend_from_slice(
        ";DO NOT DELETE THIS LINE*** version=1 ***\nvn:Việt Nam\nchx:chào\n".as_bytes(),
    );
    std::fs::write(&tmp_bom, bom_bytes).unwrap();

    let mut mt = MacroTable::new();
    assert!(mt.load_from_file(&tmp_bom).is_ok());
    let _ = std::fs::remove_file(&tmp_bom);

    // Lookup case-insensitive + auto-upcase
    let lookup = |k: &str, auto_up: bool| {
        let ki = decode_to_internal(CharsetId::Utf8, k.as_bytes());
        let vi = mt.lookup_with_case(&ki, auto_up).expect("macro found");
        String::from_utf8(encode_internal_slice(CharsetId::Utf8, &vi)).unwrap()
    };
    assert_eq!(lookup("vn", true), "Việt Nam");
    assert_eq!(lookup("VN", true), "VIỆT NAM");
    assert_eq!(lookup("chx", true), "chào");
    assert_eq!(lookup("Chx", true), "Chào");
    assert_eq!(lookup("CHX", true), "CHÀO");
    assert_eq!(lookup("CHX", false), "chào");

    // Save UTF-8 with version=1 header and reload
    mt.save_to_file(&tmp_v1).unwrap();
    let saved = std::fs::read_to_string(&tmp_v1).unwrap();
    assert!(saved.starts_with(";DO NOT DELETE THIS LINE*** version=1 ***\n"));
    let mut mt2 = MacroTable::new();
    assert!(mt2.load_from_file(&tmp_v1).is_ok());
    let _ = std::fs::remove_file(&tmp_v1);
    let ki = decode_to_internal(CharsetId::Utf8, b"chx");
    let vi = mt2.lookup_with_case(&ki, false).unwrap();
    assert_eq!(String::from_utf8(encode_internal_slice(CharsetId::Utf8, &vi)).unwrap(), "chào");

    // Engine expansion on space
    let mut e = new_telex();
    e.options.macro_enabled = true;
    e.options.auto_upcase_macro = true;
    e.macros = mt2;
    assert_eq!(type_seq(&mut e, "vn "), "Việt Nam ");
    assert_eq!(type_seq(&mut e, "CHX "), "CHÀO ");
}

#[test]
fn macro_unicode_entries_truncation_and_headerless_utf8() {
    let tmp_dir = std::env::temp_dir();
    let tmp_utf8 = tmp_dir.join("neounikey_test_macro_headerless_utf8.txt");
    let tmp_ascii = tmp_dir.join("neounikey_test_macro_headerless_ascii.txt");
    let tmp_invalid = tmp_dir.join("neounikey_test_macro_invalid_utf8.txt");
    let tmp_roundtrip = tmp_dir.join("neounikey_test_macro_unicode_rt.txt");

    // Headerless pure-ASCII files are parsed strictly as UTF-8, never VIQR.
    std::fs::write(&tmp_ascii, "url:https://example.com/a+b?don't=1\ndd:literal dd\n").unwrap();
    let mut mt_ascii = MacroTable::new();
    mt_ascii.load_from_file(&tmp_ascii).unwrap();
    let _ = std::fs::remove_file(&tmp_ascii);
    let mut ascii_items: Vec<_> = mt_ascii.items().iter().map(MacroTable::item_as_utf8).collect();
    ascii_items.sort();
    assert_eq!(
        ascii_items,
        vec![
            ("dd".to_string(), "literal dd".to_string()),
            ("url".to_string(), "https://example.com/a+b?don't=1".to_string()),
        ]
    );

    // Headerless valid UTF-8 file loads cleanly without being decoded as VIQR or rewritten.
    let raw_utf8 = "link:https://ví-dụ.vn/a+b?don't=1\npath:C:\\đường\\dẫn\n";
    std::fs::write(&tmp_utf8, raw_utf8).unwrap();
    let mut mt = MacroTable::new();
    mt.load_from_file(&tmp_utf8).unwrap();
    assert_eq!(std::fs::read_to_string(&tmp_utf8).unwrap(), raw_utf8);
    let _ = std::fs::remove_file(&tmp_utf8);

    // Invalid UTF-8 file returns Err without clobbering existing entries.
    std::fs::write(&tmp_invalid, [0xFFu8, 0xFEu8, 0x00u8]).unwrap();
    assert!(mt.load_from_file(&tmp_invalid).is_err());
    let _ = std::fs::remove_file(&tmp_invalid);
    assert_eq!(mt.items().len(), 2);

    // Adding Unicode entries directly (including VIQR-sensitive chars, non-BMP emoji, and
    // a multi-byte UTF-8 key whose byte length crosses 15) must preserve everything verbatim.
    mt.add_from_strings("emo", "don't C:\\a+b^c 😊");
    mt.add_from_strings("dd", "literal dd");
    mt.add_line("áááááááá:long key value");
    assert_eq!(mt.items().len(), 5);

    let (long_k, long_v) = mt
        .items()
        .iter()
        .map(MacroTable::item_as_utf8)
        .find(|(_, v)| v == "long key value")
        .expect("long utf8 key found");
    assert_eq!(long_k, "áááááááá");
    assert_eq!(long_v, "long key value");

    mt.save_to_file(&tmp_roundtrip).unwrap();
    let mut mt_reload = MacroTable::new();
    mt_reload.load_from_file(&tmp_roundtrip).unwrap();
    let _ = std::fs::remove_file(&tmp_roundtrip);

    // Expanding non-BMP emoji + VIQR-sensitive text under Unicode and Composite Unicode (UTF-16LE).
    for charset in [CharsetId::Unicode, CharsetId::UnicodeComp] {
        let mut e = new_telex();
        e.set_charset(charset);
        e.options.macro_enabled = true;
        e.options.auto_upcase_macro = false;
        e.macros = mt_reload.clone();
        assert_eq!(type_seq(&mut e, "emo "), "don't C:\\a+b^c 😊 ");
        let expected_link = if charset == CharsetId::Unicode {
            "https://ví-dụ.vn/a+b?don't=1 "
        } else {
            "https://vi\u{0301}-du\u{0323}.vn/a+b?don't=1 "
        };
        assert_eq!(type_seq(&mut e, "link "), expected_link);
        if charset == CharsetId::Unicode {
            assert_eq!(type_seq(&mut e, "path "), "C:\\đường\\dẫn ");
        }
    }

    // Literal "dd" macro expands cleanly in English mode with macro_enabled set.
    let mut e_off = new_telex();
    e_off.options.viet_mode = false;
    e_off.options.macro_enabled = true;
    e_off.macros = mt_reload;
    assert_eq!(type_seq(&mut e_off, "dd "), "literal dd ");

    // Keys longer than 15 characters truncate by symbol count, not UTF-8 bytes.
    let mut mt_cap = MacroTable::new();
    mt_cap.add_line("đđđđđđđđđđđđđđđđđ:cap");
    let (cap_k, _) = MacroTable::item_as_utf8(&mt_cap.items()[0]);
    assert_eq!(cap_k.chars().count(), 15);
}

#[test]
fn charsets_round_trip_and_options() {
    let sample = "Tôi yêu Tiếng Việt! Đặng Thị Mỹ Hạnh. ẮẰẲẴẶẤẦẨẪẬẾỀỂỄỆỐỒỔỖỘỚỜỞỠỢỨỪỬỮỰĐđ";
    let utf16_in: Vec<u8> = sample.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    let opts = ConvertOptions::default();

    let round_trip_charsets = [
        CharsetId::Unicode,
        CharsetId::UnicodeComp,
        CharsetId::Utf8,
        CharsetId::XUtf8,
        CharsetId::NcrDec,
        CharsetId::NcrHex,
        CharsetId::UnicodeCString,
        CharsetId::WinCp1258,
        CharsetId::Viqr,
        CharsetId::Tcvn3,
        CharsetId::VniWin,
        CharsetId::Viscii,
        CharsetId::Vps,
        CharsetId::BkHcm1,
        CharsetId::BkHcm2,
        CharsetId::VietwareF,
        CharsetId::VietwareX,
    ];

    for cs in round_trip_charsets {
        let encoded = convert_bytes(CharsetId::Unicode, cs, &utf16_in, opts);
        let decoded = convert_bytes(cs, CharsetId::Unicode, &encoded, opts);
        let out_u16: Vec<u16> = decoded
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let out_str = String::from_utf16(&out_u16).unwrap();
        // TCVN3/VietwareF/BKHCM1/VISCII/VPS have shared/missing uppercase slots in UniKeyNT's tables
        if matches!(
            cs,
            CharsetId::Tcvn3
                | CharsetId::VietwareF
                | CharsetId::BkHcm1
                | CharsetId::Viscii
                | CharsetId::Vps
        ) {
            if matches!(cs, CharsetId::Viscii | CharsetId::Vps | CharsetId::BkHcm1) {
                // Verify lowercase Vietnamese text round-trips bit-exact in VISCII, VPS, and BKHCM1
                let low = "tôi yêu tiếng việt! đặng thị mỹ hạnh. ắằẳẵặấầẩẫậếềểễệốồổỗộớờởỡợứừửữựđ";
                let low_u16: Vec<u8> = low.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
                let enc = convert_bytes(CharsetId::Unicode, cs, &low_u16, opts);
                let dec = convert_bytes(cs, CharsetId::Unicode, &enc, opts);
                let got = String::from_utf16(
                    &dec.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>(),
                )
                .unwrap();
                assert_eq!(got, low, "{cs:?} lowercase round-trip failed");
            } else {
                assert_eq!(
                    out_str.to_lowercase(),
                    sample.to_lowercase(),
                    "case-folded round-trip failed for {cs:?}"
                );
            }
        } else {
            assert_eq!(out_str, sample, "round-trip failed for {cs:?}");
        }
    }

    // Transform options: upper, lower, remove_tone
    let mut upper_opts = opts;
    upper_opts.to_upper = true;
    let upper_utf8 = convert_bytes(CharsetId::Utf8, CharsetId::Utf8, "tiếng việt đặng".as_bytes(), upper_opts);
    assert_eq!(String::from_utf8(upper_utf8).unwrap(), "TIẾNG VIỆT ĐẶNG");

    let mut lower_opts = opts;
    lower_opts.to_lower = true;
    let lower_utf8 = convert_bytes(CharsetId::Utf8, CharsetId::Utf8, "TIẾNG VIỆT ĐẶNG".as_bytes(), lower_opts);
    assert_eq!(String::from_utf8(lower_utf8).unwrap(), "tiếng việt đặng");

    let mut strip_opts = opts;
    strip_opts.remove_tone = true;
    let stripped = convert_bytes(CharsetId::Utf8, CharsetId::Utf8, "Tiếng Việt Đặng".as_bytes(), strip_opts);
    assert_eq!(String::from_utf8(stripped).unwrap(), "Tieng Viet Dang");

    // Atomic convert_file test (UTF-8 -> Unicode UTF-16LE with BOM)
    let tmp_in = std::env::temp_dir().join("neounikey_conv_in.txt");
    let tmp_out = std::env::temp_dir().join("neounikey_conv_out.txt");
    std::fs::write(&tmp_in, "Xin chào Việt Nam").unwrap();
    convert_file(CharsetId::Utf8, CharsetId::Unicode, &tmp_in, &tmp_out, opts).unwrap();
    let out_bytes = std::fs::read(&tmp_out).unwrap();
    let _ = std::fs::remove_file(&tmp_in);
    let _ = std::fs::remove_file(&tmp_out);
    assert_eq!(&out_bytes[..2], &[0xFF, 0xFE]);
    let u16s: Vec<u16> = out_bytes[2..]
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    assert_eq!(String::from_utf16(&u16s).unwrap(), "Xin chào Việt Nam");
}

#[test]
fn rtf_font_table_and_text_conversion() {
    let rtf_in = concat!(
        r"{\rtf1\ansi\ansicpg1252",
        r"{\fonttbl{\f0\fcharset0 Times New Roman;}}",
        r"{\*\generator TestGen;}",
        r"Ti\u7871?ng Vi\u7879?t}"
    );
    let opts = ConvertOptions::default();

    // Unicode -> TCVN3
    let rtf_tcvn = convert_rtf(CharsetId::Unicode, CharsetId::Tcvn3, rtf_in.as_bytes(), opts);
    let s_tcvn = String::from_utf8_lossy(&rtf_tcvn);
    assert!(s_tcvn.contains(".VnTime"), "expected .VnTime in {s_tcvn}");
    assert!(s_tcvn.contains(r"{\*\generator TestGen;}"), "metadata should remain intact");

    // TCVN3 -> Unicode round-trip
    let rtf_back = convert_rtf(CharsetId::Tcvn3, CharsetId::Unicode, &rtf_tcvn, opts);
    let s_back = String::from_utf8_lossy(&rtf_back);
    assert!(s_back.contains("Times New Roman"), "expected Times New Roman in {s_back}");
    assert!(s_back.contains(r"\u7871?"), "expected \\u7871? in {s_back}");
    assert!(s_back.contains(r"\u7879?"), "expected \\u7879? in {s_back}");
}

#[test]
fn process_state_and_user_pref_validation() {
    let tmp = std::env::temp_dir().join("neounikey_proc_state.txt");
    let mut store = ProcessStateStore::new();
    store.set_for_pid(100, "notepad.exe", true);
    store.set_for_pid(200, "code.exe", false);
    store.save(&tmp).unwrap();

    let mut loaded = ProcessStateStore::new();
    loaded.load(&tmp);
    let _ = std::fs::remove_file(&tmp);
    assert_eq!(loaded.get_for_pid(999, "NOTEPAD.EXE"), Some(true));
    assert_eq!(loaded.get_for_pid(999, "CODE.EXE"), Some(false));
    assert_eq!(loaded.get_for_pid(999, "UNKNOWN.EXE"), None);

    let mut pref = UserPref {
        code_table: 9999,
        switch_hotkey: SwitchHotkey {
            ctrl: true,
            shift: false,
            alt: true,
            win: false,
            key_vk: 0x10, // modifier VK must be cleared
        },
        input_method: -5,
        ..UserPref::default()
    };
    pref.validate();
    assert_eq!(pref.code_table, CharsetId::Unicode as i32);
    assert_eq!(pref.switch_hotkey.key_vk, 0);
    assert!(pref.switch_hotkey.ctrl && pref.switch_hotkey.alt);
    assert_eq!(pref.input_method, InputMethodId::Telex as i32);
}

#[test]
fn config_ini_roundtrip_and_parsing() {
    let pref = UserPref {
        show_dlg: false,
        vietnamese: false,
        code_table: CharsetId::VniWin as i32,
        switch_hotkey: SwitchHotkey {
            ctrl: false,
            shift: false,
            alt: true,
            win: true,
            key_vk: 0x20, // Alt+Win+Space
        },
        input_method: InputMethodId::Vni as i32,
        free_marking: false,
        modern_style: true,
        viet_gui: false,
        in_conv_charset: 3,
        out_conv_charset: 7,
        clipboard_convert: false,
        macro_enabled: true,
        use_unicode_clipboard: true,
        always_macro: true,
        spell_check_enabled: false,
        auto_non_vn_restore: false,
        notification: true,
        notification_on_convert: true,
        auto_upcase_macro: false,
        sound_on_switch: false,
        sound_on_convert: false,
        sound_on_startup: false,
        per_app_mode: true,
        auto_start: true,
        run_as_admin: false,
        dialog_expanded: true,
        quirk_processes: vec!["CHROME.EXE".into(), "CUSTOMAPP.EXE".into()],
    };

    assert_eq!(
        default_config_path().file_name().and_then(|n| n.to_str()),
        Some("config.ini")
    );

    let tmp = std::env::temp_dir().join(format!("neounikey_config_{}.ini", std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    assert!(load_config_from_file(&tmp).is_err());

    save_config_to_file(&tmp, &pref).expect("save config.ini");
    let reloaded = load_config_from_file(&tmp).expect("load config.ini");
    assert_eq!(reloaded, pref);

    // Overwriting existing file replaces cleanly via atomic rename
    let def = UserPref::default();
    assert!(def.run_as_admin);
    assert!(!def.dialog_expanded);
    save_config_to_file(&tmp, &def).expect("overwrite config.ini");
    assert_eq!(load_config_from_file(&tmp).expect("reload default"), def);
    let _ = std::fs::remove_file(&tmp);

    // Tolerates BOM, comments, case differences, boolean aliases, hex hotkey, unknown keys/sections
    let raw = "\u{FEFF}; header comment\n\
               # hash comment\n\
               [Other]\n\
               ShowDlg = 0\n\
               DialogExpanded = 1\n\
               CodeTable = 99\n\
               [neounikey]\n\
               vietnamese = false\n\
               modernstyle = yes\n\
               perappmode = ON\n\
               notification = true\n\
               notificationonconvert = yes\n\
               soundonswitch = off\n\
               soundonconvert = 0\n\
               soundonstartup = false\n\
               switchhotkey = 0x2008\n\
               codetable = 9999\n\
               inputmethod = -1\n\
               unknownkey = 123\n\
               malformed line without equals\n";
    let parsed = UserPref::from_ini(raw);
    assert!(parsed.show_dlg); // [Other] ignored, keeps default
    assert!(parsed.run_as_admin); // omitted, keeps default
    assert!(!parsed.dialog_expanded); // [Other] ignored, defaults to contracted
    assert!(!parsed.vietnamese);
    assert!(parsed.modern_style);
    assert!(parsed.per_app_mode);
    assert!(parsed.notification);
    assert!(parsed.notification_on_convert);
    assert!(!parsed.sound_on_switch);
    assert!(!parsed.sound_on_convert);
    assert!(!parsed.sound_on_startup);
    assert_eq!(
        parsed.switch_hotkey,
        SwitchHotkey {
            ctrl: false,
            shift: false,
            alt: false,
            win: true,
            key_vk: 0x20,
        }
    );
    assert_eq!(parsed.code_table, CharsetId::Unicode as i32); // validated
    assert_eq!(parsed.input_method, InputMethodId::Telex as i32); // validated
    assert_eq!(parsed.quirk_processes, default_quirk_processes()); // omitted keeps default

    // Explicit empty QuirkProcesses= overrides defaults; custom entries normalize and deduplicate.
    let empty_quirks = UserPref::from_ini("[NeoUnikey]\nQuirkProcesses=\n");
    assert!(empty_quirks.quirk_processes.is_empty());

    let custom_quirks = UserPref::from_ini(
        "[NeoUnikey]\nQuirkProcesses= chrome.exe , C:\\Apps\\MyApp.exe, CHROME.EXE, , \"D:/Tools/tool.exe\" \n",
    );
    assert_eq!(
        custom_quirks.quirk_processes,
        vec!["CHROME.EXE", "MYAPP.EXE", "TOOL.EXE"]
    );
    assert_eq!(
        normalize_quirk_process("\"D:/Dir,1/tool.exe\""),
        Some("TOOL.EXE".into())
    );
    assert_eq!(normalize_quirk_process("bad,name.exe"), None);
    assert_eq!(normalize_quirk_process("   "), None);
    assert_eq!(normalize_quirk_process("C:\\Folder\\"), None);
    assert_eq!(
        normalize_quirk_processes(["  edge.exe", "bad,name.exe", "EDGE.EXE"]),
        vec!["EDGE.EXE"]
    );
}

#[test]
fn configurable_switch_hotkey_roundtrip_and_matching() {
    // Default is Ctrl+Shift
    let def = SwitchHotkey::default();
    assert_eq!(def.format(), "Ctrl+Shift");
    assert_eq!(SwitchHotkey::from_dword(def.to_dword()), def);

    // Modifier-only Ctrl+Shift triggers on release, not when interrupted by F1 or Alt
    let mut tr = HotkeyTracker::new();
    let cs = Modifiers { ctrl: true, shift: true, ..Default::default() };
    let c_only = Modifiers { ctrl: true, ..Default::default() };
    assert!(!tr.on_key(def, 0xA2, false, c_only).trigger); // LCtrl down
    assert!(!tr.on_key(def, 0xA0, false, cs).trigger); // LShift down
    let rel = tr.on_key(def, 0xA0, true, c_only); // LShift up
    assert!(rel.trigger && !rel.swallow);
    assert!(!tr.on_key(def, 0xA2, true, Modifiers::default()).trigger); // LCtrl up doesn't re-trigger

    // Interrupted by another key (Ctrl+Shift+F1) must NOT toggle
    assert!(!tr.on_key(def, 0xA2, false, c_only).trigger);
    assert!(!tr.on_key(def, 0xA0, false, cs).trigger);
    assert!(!tr.on_key(def, 0x70, false, cs).trigger); // F1 down
    assert!(!tr.on_key(def, 0x70, true, cs).trigger); // F1 up
    assert!(!tr.on_key(def, 0xA0, true, c_only).trigger);
    assert!(!tr.on_key(def, 0xA2, true, Modifiers::default()).trigger);

    // Interrupted by extra modifier (Ctrl+Shift+Alt) must NOT toggle
    let csa = Modifiers { ctrl: true, shift: true, alt: true, win: false };
    assert!(!tr.on_key(def, 0xA2, false, c_only).trigger);
    assert!(!tr.on_key(def, 0xA0, false, cs).trigger);
    assert!(!tr.on_key(def, 0xA4, false, csa).trigger); // Alt down
    assert!(!tr.on_key(def, 0xA4, true, cs).trigger); // Alt up
    assert!(!tr.on_key(def, 0xA0, true, c_only).trigger);

    // Modifier + key (Win+Space) triggers on down, swallows key down/repeat/up
    let win_space = SwitchHotkey { ctrl: false, shift: false, alt: false, win: true, key_vk: 0x20 };
    assert_eq!(win_space.format(), "Win+Space");
    assert_eq!(SwitchHotkey::from_dword(win_space.to_dword()), win_space);
    let w_only = Modifiers { win: true, ..Default::default() };
    let a1 = tr.on_key(win_space, 0x20, false, w_only);
    assert!(a1.trigger && a1.swallow);
    let rep = tr.on_key(win_space, 0x20, false, w_only);
    assert!(!rep.trigger && rep.swallow);
    let up = tr.on_key(win_space, 0x20, true, Modifiers::default());
    assert!(!up.trigger && up.swallow);

    // Extra modifier prevents trigger for modifier+key hotkey
    let cw = Modifiers { ctrl: true, win: true, ..Default::default() };
    let miss = tr.on_key(win_space, 0x20, false, cw);
    assert!(!miss.trigger && !miss.swallow);

    // Disabled hotkey (no modifiers selected) never triggers
    let off = SwitchHotkey { ctrl: false, shift: false, alt: false, win: false, key_vk: b'Z' as u32 };
    let a_off = tr.on_key(off, b'Z' as i32, false, Modifiers::default());
    assert!(!a_off.trigger && !a_off.swallow);
}

#[test]
fn toolkit_swap_charset_handles_unicode_and_composite() {
    let in_idx = |cs| INPUT_CHARSETS.iter().position(|&(c, _)| c == cs).unwrap();
    let out_idx = |cs| OUTPUT_CHARSETS.iter().position(|&(c, _)| c == cs).unwrap();

    let in_bkhcm2 = in_idx(CharsetId::BkHcm2);
    let out_bkhcm2 = out_idx(CharsetId::BkHcm2);
    let in_uni = in_idx(CharsetId::UnicodeComp);
    let out_uni = out_idx(CharsetId::Unicode);
    let out_uni_comp = out_idx(CharsetId::UnicodeComp);

    // BK HCM 2 -> Unicode <-> Unicode -> BK HCM 2
    assert_eq!(swap_charset_indices(in_bkhcm2, out_uni, false), Some((in_uni, out_bkhcm2, false)));
    assert_eq!(swap_charset_indices(in_uni, out_bkhcm2, false), Some((in_bkhcm2, out_uni, false)));

    // BK HCM 2 -> Unicode (Composite - To hop) <-> Unicode -> BK HCM 2
    assert_eq!(swap_charset_indices(in_bkhcm2, out_uni_comp, false), Some((in_uni, out_bkhcm2, true)));
    assert_eq!(swap_charset_indices(in_uni, out_bkhcm2, true), Some((in_bkhcm2, out_uni_comp, false)));

    // Unicode -> Unicode (Composite - To hop) toggles back and forth with Unicode -> Unicode
    assert_eq!(swap_charset_indices(in_uni, out_uni_comp, false), Some((in_uni, out_uni, true)));
    assert_eq!(swap_charset_indices(in_uni, out_uni, true), Some((in_uni, out_uni_comp, false)));

    // Every input charset swaps cleanly with every output charset
    for s in 0..INPUT_CHARSETS.len() {
        for d in 0..OUTPUT_CHARSETS.len() {
            for prefer in [false, true] {
                let (ns, nd, _) = swap_charset_indices(s, d, prefer).expect("valid swap pair");
                assert!(ns < INPUT_CHARSETS.len() && nd < OUTPUT_CHARSETS.len());
            }
        }
    }

    // Out-of-bounds indices return None without panicking
    assert_eq!(swap_charset_indices(INPUT_CHARSETS.len(), 0, false), None);
    assert_eq!(swap_charset_indices(0, OUTPUT_CHARSETS.len(), true), None);
}

#[test]
fn engine_handles_edge_case_backspaces_non_vn_consonants_and_map_char_without_panicking() {
    // Regression: <separator><vowel><Backspace> used to panic at VOWEL_SEQS[usize::MAX]
    // in get_tone_pos via process_backspace.
    for im in [InputMethodId::SimpleTelex, InputMethodId::Telex, InputMethodId::Vni] {
        for sep in [" ", ",", ".", "/", "'"] {
            for v in ["a", "e", "i", "o", "u", "y"] {
                let mut e = UkEngine::new();
                e.set_input_method(im);
                let seq = format!("{sep}{v}\x08");
                assert_eq!(type_seq(&mut e, &seq), sep, "im={im:?} seq={seq:?}");
            }
        }
    }

    // Regression: z/f/j/w followed by another consonant used to panic at CON_SEQS[usize::MAX].
    for im in [
        InputMethodId::SimpleTelex,
        InputMethodId::Telex,
        InputMethodId::Vni,
        InputMethodId::Viqr,
        InputMethodId::MicrosoftVi,
    ] {
        for spell in [true, false] {
            for extra in [false, true] {
                for seq in ["zp", "ZS", "zc", "IzK", "fp", "jp", "wp", "ddz", "zzp"] {
                    let mut e = UkEngine::new();
                    e.set_input_method(im);
                    e.options.spell_check_enabled = spell;
                    e.options.extra_consonant_shortcuts = extra;
                    let _ = type_seq(&mut e, seq);
                }
            }
        }
    }

    // Regression: map_char undo after non-VN entry used to compute v_idx = pos - (-1).
    let mut msvi = UkEngine::new();
    msvi.set_input_method(InputMethodId::MicrosoftVi);
    msvi.options.extra_consonant_shortcuts = true;
    for seq in ["đ0c", "đ0", "a11", "00"] {
        msvi.reset();
        let _ = type_seq(&mut msvi, seq);
    }
    let mut msvi2 = UkEngine::new();
    msvi2.set_input_method(InputMethodId::MicrosoftVi);
    msvi2.process(0x0111); // đ
    msvi2.process(b'0' as i32);
    msvi2.process(b'c' as i32);

    // Fuzz smoke test across input methods, options, and long buffers (>128 chars).
    let alpha = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789[]{}'`;.,?~^+*()\\/- \r\n\t\x08";
    let mut seed: u64 = 0x51e7_cafe_1234_5678;
    let mut next_u64 = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for trial in 0..2000 {
        let im = match trial % 5 {
            0 => InputMethodId::SimpleTelex,
            1 => InputMethodId::Telex,
            2 => InputMethodId::Vni,
            3 => InputMethodId::Viqr,
            _ => InputMethodId::MicrosoftVi,
        };
        let mut e = UkEngine::new();
        e.set_input_method(im);
        e.options.free_marking = (trial & 1) == 0;
        e.options.modern_style = (trial & 2) != 0;
        e.options.spell_check_enabled = (trial & 4) == 0;
        e.options.auto_non_vn_restore = (trial & 8) == 0;
        e.options.extra_consonant_shortcuts = (trial & 16) != 0;
        e.options.full_replace_mode = (trial & 31) == 0;
        let len = if trial % 25 == 0 { 160 } else { 32 };
        for _ in 0..len {
            let r = next_u64();
            if r % 64 == 0 {
                let _ = e.restore_key_strokes();
            } else {
                let ch = alpha[(r as usize) % alpha.len()];
                if ch == 0x08 {
                    let _ = e.process_backspace();
                } else {
                    let _ = e.process(ch as i32);
                }
            }
        }
    }
}

#[test]
fn engine_out_buf_and_macro_index_parity() {
    use neounikey::engine::EngineOutBuf;

    let mut mt = MacroTable::new();
    mt.add_from_strings("vn", "Việt Nam");
    mt.add_from_strings("a.b", "alpha dot beta");
    assert!(mt.has_sep_key());
    let mut e_alloc = new_telex();
    let mut e_buf = new_telex();
    e_alloc.options.macro_enabled = true;
    e_buf.options.macro_enabled = true;
    e_alloc.macros = mt.clone();
    e_buf.macros = mt.clone();

    let mut buf = EngineOutBuf::with_capacity(64);
    for seq in ["tieengs vieetj ", "hoaf\x08 ", "VN ", "a.b ", "asdg "] {
        for b in seq.bytes() {
            let a = if b == 0x08 {
                e_alloc.process_backspace()
            } else {
                e_alloc.process(b as i32)
            };
            if b == 0x08 {
                e_buf.process_backspace_into(&mut buf);
            } else {
                e_buf.process_into(b as i32, &mut buf);
            }
            assert_eq!(a.modified, buf.modified, "seq={seq:?} b={b}");
            assert_eq!(a.backspaces, buf.backspaces, "seq={seq:?} b={b}");
            assert_eq!(a.bytes, buf.bytes, "seq={seq:?} b={b}");
            assert_eq!(a.raw_output, buf.raw_output, "seq={seq:?} b={b}");
        }
    }

    // Manual restore parity
    for b in "tieengs".bytes() {
        e_alloc.process(b as i32);
        e_buf.process_into(b as i32, &mut buf);
    }
    let ra = e_alloc.restore_key_strokes();
    e_buf.restore_key_strokes_into(&mut buf);
    assert_eq!(ra.modified, buf.modified);
    assert_eq!(ra.backspaces, buf.backspaces);
    assert_eq!(ra.bytes, buf.bytes);
    assert_eq!(ra.raw_output, buf.raw_output);

    // E-mode early return
    e_buf.options.viet_mode = false;
    e_buf.options.macro_enabled = false;
    e_buf.options.full_replace_mode = false;
    e_buf.reset();
    e_buf.process_into(b'a' as i32, &mut buf);
    assert!(!buf.modified && buf.backspaces == 0 && buf.bytes.is_empty() && !buf.raw_output);

    // Removing the only separator-key macro clears has_sep_key and updates lookup.
    let sep_idx = mt
        .items()
        .iter()
        .position(|it| MacroTable::item_as_utf8(it).0 == "a.b")
        .unwrap();
    mt.remove_index(sep_idx);
    assert!(!mt.has_sep_key());
    assert!(mt.lookup(&decode_to_internal(CharsetId::Utf8, b"a.b")).is_none());
    assert!(mt.lookup(&decode_to_internal(CharsetId::Utf8, b"VN")).is_some());
}

#[test]
fn always_macro_map_char_respects_caps_lock_with_viet_off() {
    let mut e = new_telex();
    e.options.viet_mode = false;
    e.options.macro_enabled = true;
    e.options.auto_upcase_macro = true;
    e.macros.add_from_strings("ơ", "horn");
    e.set_modifiers(false, true);

    e.process(b'[' as i32);
    let out = e.process(b' ' as i32);
    assert!(out.modified);
    let utf16: Vec<u16> = out
        .bytes
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    assert_eq!(String::from_utf16_lossy(&utf16), "HORN ");
}

#[test]
fn unicode_comp_emoji_backspace_reports_two_units() {
    use neounikey::engine::EngineOutBuf;

    let mut e = new_telex();
    e.set_charset(CharsetId::UnicodeComp);
    let mut buf = EngineOutBuf::with_capacity(16);
    e.process_into(0x1F600, &mut buf);
    e.process_backspace_into(&mut buf);
    assert_eq!(buf.backspaces, 2);
}
