use std::fs;
use std::path::Path;

fn push_res_record(
    buf: &mut Vec<u8>,
    res_type: u16,
    res_id: u16,
    mem_flags: u16,
    lang_id: u16,
    data: &[u8],
) {
    let data_size = u32::try_from(data.len()).expect("resource data exceeds u32");
    let header_size: u32 = 32; // fixed header with numeric TYPE and NAME ordinals
    buf.extend_from_slice(&data_size.to_le_bytes());
    buf.extend_from_slice(&header_size.to_le_bytes());
    buf.extend_from_slice(&0xFFFFu16.to_le_bytes());
    buf.extend_from_slice(&res_type.to_le_bytes());
    buf.extend_from_slice(&0xFFFFu16.to_le_bytes());
    buf.extend_from_slice(&res_id.to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes()); // DataVersion
    buf.extend_from_slice(&mem_flags.to_le_bytes()); // MemoryFlags
    buf.extend_from_slice(&lang_id.to_le_bytes()); // LanguageId
    buf.extend_from_slice(&0u32.to_le_bytes()); // Version
    buf.extend_from_slice(&0u32.to_le_bytes()); // Characteristics
    buf.extend_from_slice(data);
    pad_to_4(buf);
}

fn pad_to_4(buf: &mut Vec<u8>) {
    while !buf.len().is_multiple_of(4) {
        buf.push(0);
    }
}

fn push_utf16_nul(buf: &mut Vec<u8>, value: &str) {
    for unit in value.encode_utf16().chain(std::iter::once(0)) {
        buf.extend_from_slice(&unit.to_le_bytes());
    }
}

fn write_version_node<F>(
    parent: &mut Vec<u8>,
    key: &str,
    value_len: u16,
    value_type: u16,
    write_body: F,
) where
    F: FnOnce(&mut Vec<u8>),
{
    pad_to_4(parent);
    let start = parent.len();
    parent.extend_from_slice(&0u16.to_le_bytes()); // wLength placeholder
    parent.extend_from_slice(&value_len.to_le_bytes()); // wValueLength
    parent.extend_from_slice(&value_type.to_le_bytes()); // wType
    push_utf16_nul(parent, key);
    pad_to_4(parent);
    write_body(parent);
    let len = u16::try_from(parent.len() - start).expect("version node exceeds u16");
    parent[start..start + 2].copy_from_slice(&len.to_le_bytes());
}

fn push_version_string(buf: &mut Vec<u8>, key: &str, value: &str) {
    // Text String nodes store wValueLength in UTF-16 code units, including the trailing NUL.
    let value_words =
        u16::try_from(value.encode_utf16().count() + 1).expect("version string exceeds u16");
    write_version_node(buf, key, value_words, 1, |out| {
        push_utf16_nul(out, value);
    });
}

fn parse_env_u16(name: &str) -> u16 {
    let raw = std::env::var(name).unwrap_or_else(|_| panic!("{name} unset"));
    raw.parse::<u16>()
        .unwrap_or_else(|_| panic!("invalid u16 in {name}: {raw}"))
}

fn package_version_parts() -> (u16, u16, u16, u16) {
    let major = parse_env_u16("CARGO_PKG_VERSION_MAJOR");
    let minor = parse_env_u16("CARGO_PKG_VERSION_MINOR");
    let patch = parse_env_u16("CARGO_PKG_VERSION_PATCH");
    (major, minor, patch, 0)
}

fn render_manifest(template: &str, file_version: &str) -> String {
    const PLACEHOLDER: &str = "version=\"@VERSION@\"";
    assert_eq!(
        template.matches(PLACEHOLDER).count(),
        1,
        "neounikey.exe.manifest must contain exactly one {PLACEHOLDER}"
    );
    template.replace(PLACEHOLDER, &format!("version=\"{file_version}\""))
}

fn build_version_info() -> Vec<u8> {
    const VS_FFI_SIGNATURE: u32 = 0xFEEF_04BD;
    const VS_FFI_STRUCVERSION: u32 = 0x0001_0000;
    const VS_FFI_FILEFLAGSMASK: u32 = 0x0000_003F;
    const VS_FF_PRERELEASE: u32 = 0x0000_0002;
    const VOS_NT_WINDOWS32: u32 = 0x0004_0004;
    const VFT_APP: u32 = 0x0000_0001;
    const LANG_EN_US: u16 = 0x0409;
    const CP_UNICODE: u16 = 0x04B0;

    let (major, minor, patch, build) = package_version_parts();
    let pre = std::env::var("CARGO_PKG_VERSION_PRE").unwrap_or_default();
    let product_version =
        std::env::var("CARGO_PKG_VERSION").expect("CARGO_PKG_VERSION unset");
    let file_version = format!("{major}.{minor}.{patch}.{build}");

    let ver_ms = (u32::from(major) << 16) | u32::from(minor);
    let ver_ls = (u32::from(patch) << 16) | u32::from(build);
    let file_flags = if pre.is_empty() { 0 } else { VS_FF_PRERELEASE };

    let mut version = Vec::new();
    write_version_node(&mut version, "VS_VERSION_INFO", 52, 0, |root| {
        // VS_FIXEDFILEINFO (52 bytes)
        root.extend_from_slice(&VS_FFI_SIGNATURE.to_le_bytes());
        root.extend_from_slice(&VS_FFI_STRUCVERSION.to_le_bytes());
        root.extend_from_slice(&ver_ms.to_le_bytes()); // dwFileVersionMS
        root.extend_from_slice(&ver_ls.to_le_bytes()); // dwFileVersionLS
        root.extend_from_slice(&ver_ms.to_le_bytes()); // dwProductVersionMS
        root.extend_from_slice(&ver_ls.to_le_bytes()); // dwProductVersionLS
        root.extend_from_slice(&VS_FFI_FILEFLAGSMASK.to_le_bytes());
        root.extend_from_slice(&file_flags.to_le_bytes());
        root.extend_from_slice(&VOS_NT_WINDOWS32.to_le_bytes());
        root.extend_from_slice(&VFT_APP.to_le_bytes());
        root.extend_from_slice(&0u32.to_le_bytes()); // dwFileSubtype
        root.extend_from_slice(&0u32.to_le_bytes()); // dwFileDateMS
        root.extend_from_slice(&0u32.to_le_bytes()); // dwFileDateLS

        write_version_node(root, "StringFileInfo", 0, 1, |sfi| {
            let table_key = format!("{LANG_EN_US:04X}{CP_UNICODE:04X}");
            write_version_node(sfi, &table_key, 0, 1, |table| {
                push_version_string(table, "CompanyName", "Josh Matthew");
                push_version_string(
                    table,
                    "FileDescription",
                    "NeoUnikey Vietnamese Input Method",
                );
                push_version_string(table, "FileVersion", &file_version);
                push_version_string(table, "InternalName", "neounikey");
                push_version_string(table, "LegalCopyright", "© 2026 Josh Matthew");
                push_version_string(table, "OriginalFilename", "neounikey.exe");
                push_version_string(table, "ProductName", "NeoUnikey");
                push_version_string(table, "ProductVersion", &product_version);
            });
        });

        write_version_node(root, "VarFileInfo", 0, 1, |vfi| {
            // Binary Var node stores wValueLength in bytes (two u16 values).
            write_version_node(vfi, "Translation", 4, 0, |var| {
                var.extend_from_slice(&LANG_EN_US.to_le_bytes());
                var.extend_from_slice(&CP_UNICODE.to_le_bytes());
            });
        });
    });
    version
}

fn build_app_res(ico_bytes: &[u8]) -> Vec<u8> {
    assert!(ico_bytes.len() >= 6, "neounikey.ico is truncated");
    let reserved = u16::from_le_bytes([ico_bytes[0], ico_bytes[1]]);
    let icon_type = u16::from_le_bytes([ico_bytes[2], ico_bytes[3]]);
    let count = u16::from_le_bytes([ico_bytes[4], ico_bytes[5]]);
    assert_eq!(reserved, 0, "neounikey.ico reserved header must be 0");
    assert_eq!(icon_type, 1, "neounikey.ico must be an icon file (type 1)");
    assert!(count > 0, "neounikey.ico contains no images");

    let dir_end = 6usize + usize::from(count) * 16;
    assert!(ico_bytes.len() >= dir_end, "neounikey.ico directory is truncated");

    const RT_ICON: u16 = 3;
    const RT_GROUP_ICON: u16 = 14;
    const RT_VERSION: u16 = 16;
    const MEM_ICON: u16 = 0x1010; // MOVEABLE | DISCARDABLE
    const MEM_GROUP: u16 = 0x1030; // MOVEABLE | PURE | DISCARDABLE
    const MEM_VERSION: u16 = 0x0030; // MOVEABLE | PURE
    const IDI_APP_ICON: u16 = 1;
    const VS_VERSION_INFO_ID: u16 = 1;
    const LANG_NEUTRAL: u16 = 0;
    const LANG_EN_US: u16 = 0x0409;

    // 32-byte empty resource header required at the start of every Win32 .res file.
    let mut res = Vec::new();
    push_res_record(&mut res, 0, 0, 0, LANG_NEUTRAL, &[]);

    let mut group = Vec::with_capacity(6 + usize::from(count) * 14);
    group.extend_from_slice(&ico_bytes[0..6]);

    for idx in 0..usize::from(count) {
        let entry = &ico_bytes[6 + idx * 16..6 + (idx + 1) * 16];
        let size = u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]) as usize;
        let offset = u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]) as usize;
        let end = offset.checked_add(size).expect("neounikey.ico entry offset overflow");
        assert!(size > 0 && end <= ico_bytes.len(), "neounikey.ico entry {idx} is out of bounds");

        let icon_id = u16::try_from(idx + 1).expect("too many icons in neounikey.ico");
        push_res_record(
            &mut res,
            RT_ICON,
            icon_id,
            MEM_ICON,
            LANG_NEUTRAL,
            &ico_bytes[offset..end],
        );

        // GRPICONDIRENTRY mirrors the first 12 bytes of ICONDIRENTRY, followed by the u16 resource ID.
        group.extend_from_slice(&entry[0..12]);
        group.extend_from_slice(&icon_id.to_le_bytes());
    }

    push_res_record(&mut res, RT_GROUP_ICON, IDI_APP_ICON, MEM_GROUP, LANG_NEUTRAL, &group);

    let version_info = build_version_info();
    push_res_record(
        &mut res,
        RT_VERSION,
        VS_VERSION_INFO_ID,
        MEM_VERSION,
        LANG_EN_US,
        &version_info,
    );
    res
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=Cargo.toml");
    println!("cargo:rerun-if-changed=neounikey.exe.manifest");
    println!("cargo:rerun-if-changed=neounikey.ico");

    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target_os == "windows" && target_env == "msvc" {
        let (major, minor, patch, build) = package_version_parts();
        let file_version = format!("{major}.{minor}.{patch}.{build}");
        let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR unset");
        let out_dir = std::env::var("OUT_DIR").expect("OUT_DIR unset");

        let manifest_template_path = Path::new(&manifest_dir).join("neounikey.exe.manifest");
        let manifest_template = fs::read_to_string(&manifest_template_path)
            .expect("failed to read neounikey.exe.manifest");
        let manifest_path = Path::new(&out_dir).join("neounikey.exe.manifest");
        fs::write(&manifest_path, render_manifest(&manifest_template, &file_version))
            .expect("failed to write neounikey.exe.manifest");
        println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}",
            manifest_path.display()
        );
        println!("cargo:rustc-link-arg-bins=/MANIFESTUAC:NO");

        let ico_path = Path::new(&manifest_dir).join("neounikey.ico");
        let ico_bytes = fs::read(&ico_path).expect("failed to read neounikey.ico");
        let res_bytes = build_app_res(&ico_bytes);
        let res_path = Path::new(&out_dir).join("neounikey.res");
        fs::write(&res_path, res_bytes).expect("failed to write neounikey.res");
        println!("cargo:rustc-link-arg-bins={}", res_path.display());
    }
}
