use std::fs;
use std::path::Path;

fn push_res_record(buf: &mut Vec<u8>, res_type: u16, res_id: u16, mem_flags: u16, data: &[u8]) {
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
    buf.extend_from_slice(&0u16.to_le_bytes()); // LanguageId (neutral)
    buf.extend_from_slice(&0u32.to_le_bytes()); // Version
    buf.extend_from_slice(&0u32.to_le_bytes()); // Characteristics
    buf.extend_from_slice(data);
    while !buf.len().is_multiple_of(4) {
        buf.push(0);
    }
}

fn build_icon_res(ico_bytes: &[u8]) -> Vec<u8> {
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
    const MEM_ICON: u16 = 0x1010; // MOVEABLE | DISCARDABLE
    const MEM_GROUP: u16 = 0x1030; // MOVEABLE | PURE | DISCARDABLE
    const IDI_APP_ICON: u16 = 1;

    // 32-byte empty resource header required at the start of every Win32 .res file.
    let mut res = Vec::new();
    push_res_record(&mut res, 0, 0, 0, &[]);

    let mut group = Vec::with_capacity(6 + usize::from(count) * 14);
    group.extend_from_slice(&ico_bytes[0..6]);

    for idx in 0..usize::from(count) {
        let entry = &ico_bytes[6 + idx * 16..6 + (idx + 1) * 16];
        let size = u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]) as usize;
        let offset = u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]) as usize;
        let end = offset.checked_add(size).expect("neounikey.ico entry offset overflow");
        assert!(size > 0 && end <= ico_bytes.len(), "neounikey.ico entry {idx} is out of bounds");

        let icon_id = u16::try_from(idx + 1).expect("too many icons in neounikey.ico");
        push_res_record(&mut res, RT_ICON, icon_id, MEM_ICON, &ico_bytes[offset..end]);

        // GRPICONDIRENTRY mirrors the first 12 bytes of ICONDIRENTRY, followed by the u16 resource ID.
        group.extend_from_slice(&entry[0..12]);
        group.extend_from_slice(&icon_id.to_le_bytes());
    }

    push_res_record(&mut res, RT_GROUP_ICON, IDI_APP_ICON, MEM_GROUP, &group);
    res
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=neounikey.exe.manifest");
    println!("cargo:rerun-if-changed=neounikey.ico");

    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target_os == "windows" && target_env == "msvc" {
        let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR unset");
        let manifest_path = Path::new(&manifest_dir).join("neounikey.exe.manifest");
        println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}",
            manifest_path.display()
        );
        println!("cargo:rustc-link-arg-bins=/MANIFESTUAC:NO");

        let ico_path = Path::new(&manifest_dir).join("neounikey.ico");
        let ico_bytes = fs::read(&ico_path).expect("failed to read neounikey.ico");
        let res_bytes = build_icon_res(&ico_bytes);
        let out_dir = std::env::var("OUT_DIR").expect("OUT_DIR unset");
        let res_path = Path::new(&out_dir).join("neounikey.res");
        fs::write(&res_path, res_bytes).expect("failed to write neounikey.res");
        println!("cargo:rustc-link-arg-bins={}", res_path.display());
    }
}
