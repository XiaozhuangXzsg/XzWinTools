use std::{
    env, fs,
    path::{Path, PathBuf},
};

fn main() {
    println!("cargo:rerun-if-changed=../../assets/icons/icon.ico");
    println!("cargo:rerun-if-changed=../../assets/icons/settings.ico");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let main_ico = manifest_dir.join("../../assets/icons/icon.ico");
    let settings_ico = manifest_dir.join("../../assets/icons/settings.ico");

    let mut groups: Vec<(u16, &Path)> = Vec::new();
    if main_ico.is_file() {
        groups.push((1, &main_ico));
    }
    if settings_ico.is_file() {
        groups.push((2, &settings_ico));
    }
    if groups.is_empty() {
        return;
    }

    let Some(res_bytes) = build_win32_icon_res(&groups) else {
        println!("cargo:warning=Failed to parse icon.ico for Win32 .res generation");
        return;
    };

    let res_path = out_dir.join("xz_island_icons.res");
    if fs::write(&res_path, res_bytes).is_ok() {
        println!("cargo:rustc-link-arg-bin=xz-island={}", res_path.display());
    }
}

/// 纯 Rust 生成标准 32-bit Win32 `.res` 二进制资源文件（零外部 `rc.exe` 依赖），
/// 由 MSVC `link.exe` 原生识别并写入 PE `.rsrc` 节。
fn build_win32_icon_res(groups: &[(u16, &Path)]) -> Option<Vec<u8>> {
    const RT_ICON: u16 = 3;
    const RT_GROUP_ICON: u16 = 14;

    let mut out = Vec::with_capacity(128 * 1024);
    // 1. 32-bit RES 文件前置空头（32 字节）
    append_res_entry(&mut out, 0, 0, &[], 0, 0);

    let mut next_icon_id: u16 = 1;
    let mut added_any = false;

    for &(group_id, path) in groups {
        let Ok(ico) = fs::read(path) else {
            continue;
        };
        if ico.len() < 6 {
            continue;
        }
        let reserved = u16::from_le_bytes([ico[0], ico[1]]);
        let kind = u16::from_le_bytes([ico[2], ico[3]]);
        let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
        if reserved != 0 || kind != 1 || count == 0 || ico.len() < 6 + count * 16 {
            continue;
        }

        let mut grp_data = Vec::with_capacity(6 + count * 14);
        let mut valid_entries: Vec<([u8; 12], u16, usize, usize)> = Vec::with_capacity(count);

        for i in 0..count {
            let base = 6 + i * 16;
            let bytes_in_res =
                u32::from_le_bytes([ico[base + 8], ico[base + 9], ico[base + 10], ico[base + 11]])
                    as usize;
            let offset = u32::from_le_bytes([
                ico[base + 12],
                ico[base + 13],
                ico[base + 14],
                ico[base + 15],
            ]) as usize;
            if bytes_in_res == 0 || offset + bytes_in_res > ico.len() {
                continue;
            }
            let mut prefix = [0u8; 12];
            prefix.copy_from_slice(&ico[base..base + 12]);
            let icon_id = next_icon_id;
            next_icon_id = next_icon_id.checked_add(1)?;
            valid_entries.push((prefix, icon_id, offset, bytes_in_res));
        }

        if valid_entries.is_empty() {
            continue;
        }

        grp_data.extend_from_slice(&0u16.to_le_bytes());
        grp_data.extend_from_slice(&1u16.to_le_bytes());
        grp_data.extend_from_slice(&(valid_entries.len() as u16).to_le_bytes());

        for (prefix, icon_id, offset, bytes_in_res) in valid_entries {
            grp_data.extend_from_slice(&prefix);
            grp_data.extend_from_slice(&icon_id.to_le_bytes());
            append_res_entry(
                &mut out,
                RT_ICON,
                icon_id,
                &ico[offset..offset + bytes_in_res],
                0x1010,
                0x0409,
            );
        }

        append_res_entry(&mut out, RT_GROUP_ICON, group_id, &grp_data, 0x1030, 0x0409);
        added_any = true;
    }

    added_any.then_some(out)
}

fn append_res_entry(
    out: &mut Vec<u8>,
    type_id: u16,
    name_id: u16,
    data: &[u8],
    memory_flags: u16,
    language_id: u16,
) {
    out.extend_from_slice(&(data.len() as u32).to_le_bytes()); // DataSize
    out.extend_from_slice(&32u32.to_le_bytes()); // HeaderSize
    out.extend_from_slice(&0xFFFFu16.to_le_bytes()); // Ordinal Type marker
    out.extend_from_slice(&type_id.to_le_bytes());
    out.extend_from_slice(&0xFFFFu16.to_le_bytes()); // Ordinal Name marker
    out.extend_from_slice(&name_id.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // DataVersion
    out.extend_from_slice(&memory_flags.to_le_bytes());
    out.extend_from_slice(&language_id.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // Version
    out.extend_from_slice(&0u32.to_le_bytes()); // Characteristics
    out.extend_from_slice(data);
    while !out.len().is_multiple_of(4) {
        out.push(0);
    }
}
