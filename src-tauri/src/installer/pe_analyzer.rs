use std::collections::{BTreeSet, HashMap};
use std::fs::{self, File};
use std::io::Cursor;
use std::path::Path;

use goblin::pe::section_table::SectionTable;
use goblin::pe::PE;
use ico::IconDir;
use serde::{Deserialize, Serialize};

const RT_ICON: u32 = 3;
const RT_GROUP_ICON: u32 = 14;
const RT_VERSION: u32 = 16;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeAnalysis {
    pub arch: String,
    pub product_name: Option<String>,
    pub file_description: Option<String>,
    pub imported_dlls: Vec<String>,
    pub recommended_verbs: Vec<String>,
    pub has_icon: bool,
}

/// Inspects a Windows PE executable (`.exe`) for architecture, DLL imports,
/// recommended winetricks verbs, ProductName metadata, and presence of icon resources.
pub fn analyze_pe(exe_path: &Path) -> Result<PeAnalysis, String> {
    let bytes =
        fs::read(exe_path).map_err(|e| format!("Gagal membaca file '{}': {}", exe_path.display(), e))?;
    analyze_pe_bytes(&bytes)
}

pub fn analyze_pe_bytes(bytes: &[u8]) -> Result<PeAnalysis, String> {
    let pe = PE::parse(bytes).map_err(|e| format!("Gagal mem-parse header PE: {}", e))?;
    let arch = if pe.is_64 { "x64" } else { "x86" }.to_string();
    let imported_dlls: Vec<String> = pe.libraries.iter().map(|s| s.to_string()).collect();
    let recommended_verbs = map_dlls_to_winetricks(&imported_dlls);

    let rsrc = parse_resources(bytes, &pe.sections);
    let (product_name, file_description) = rsrc
        .as_ref()
        .and_then(|r| r.version_bytes.as_deref())
        .map(extract_version_strings)
        .unwrap_or((None, None));

    let has_icon = rsrc
        .as_ref()
        .is_some_and(|r| r.group_icon_bytes.is_some() && !r.icons.is_empty());

    Ok(PeAnalysis {
        arch,
        product_name,
        file_description,
        imported_dlls,
        recommended_verbs,
        has_icon,
    })
}

/// Extracts the highest-resolution embedded icon from a Windows `.exe` and writes it as PNG.
/// Returns `Ok(true)` if an icon was extracted, `Ok(false)` if the executable has no icon resource.
pub fn extract_best_icon_png(exe_path: &Path, out_png_path: &Path) -> Result<bool, String> {
    let bytes =
        fs::read(exe_path).map_err(|e| format!("Gagal membaca '{}': {}", exe_path.display(), e))?;
    let pe = PE::parse(&bytes).map_err(|e| format!("PE tidak valid: {}", e))?;

    let Some(rsrc) = parse_resources(&bytes, &pe.sections) else {
        return Ok(false);
    };
    let Some(group_bytes) = rsrc.group_icon_bytes.as_deref() else {
        return Ok(false);
    };
    let Some(ico_bytes) = build_ico_from_group(group_bytes, &rsrc.icons) else {
        return Ok(false);
    };

    let icon_dir = IconDir::read(Cursor::new(&ico_bytes))
        .map_err(|e| format!("Gagal mem-parse ICO resource: {}", e))?;

    let best_entry = icon_dir
        .entries()
        .iter()
        .max_by_key(|entry| (entry.width() * entry.height(), entry.bits_per_pixel()));

    let Some(entry) = best_entry else {
        return Ok(false);
    };

    let decoded = entry
        .decode()
        .map_err(|e| format!("Gagal mendecode ikon: {}", e))?;

    if let Some(parent) = out_png_path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let out_file =
        File::create(out_png_path).map_err(|e| format!("Gagal membuat file ikon PNG: {}", e))?;
    decoded
        .write_png(out_file)
        .map_err(|e| format!("Gagal menyimpan ikon PNG: {}", e))?;

    Ok(true)
}

/// Maps imported Windows DLLs to recommended `winetricks` verbs.
pub fn map_dlls_to_winetricks(dlls: &[String]) -> Vec<String> {
    let mut verbs = BTreeSet::new();

    for dll in dlls {
        let lower = dll.to_lowercase();
        if lower.contains("vcruntime140")
            || lower.contains("msvcp140")
            || lower.contains("concrt140")
            || lower.starts_with("api-ms-win-crt-")
        {
            verbs.insert("vcrun2022".to_string());
        } else if lower.contains("msvcr120") || lower.contains("msvcp120") {
            verbs.insert("vcrun2013".to_string());
        } else if lower.contains("msvcr110") || lower.contains("msvcp110") {
            verbs.insert("vcrun2012".to_string());
        } else if lower.contains("msvcr100") || lower.contains("msvcp100") {
            verbs.insert("vcrun2010".to_string());
        } else if lower.contains("d3dcompiler_47") {
            verbs.insert("d3dcompiler_47".to_string());
        } else if lower.contains("d3dcompiler_43")
            || lower.contains("d3dx9_")
            || lower.contains("xinput1_3")
        {
            verbs.insert("d3dx9".to_string());
            verbs.insert("d3dcompiler_43".to_string());
        } else if lower == "mscoree.dll" {
            verbs.insert("dotnet48".to_string());
        } else if lower == "mfplat.dll" || lower == "mf.dll" || lower == "mfreadwrite.dll" {
            verbs.insert("mf".to_string());
        } else if lower.starts_with("xactengine") {
            verbs.insert("xact".to_string());
        } else if lower.starts_with("physx") {
            verbs.insert("physx".to_string());
        }
    }

    verbs.into_iter().collect()
}

struct ExtractedResources<'a> {
    icons: HashMap<u16, &'a [u8]>,
    group_icon_bytes: Option<&'a [u8]>,
    version_bytes: Option<&'a [u8]>,
}

fn read_u16_le(bytes: &[u8], off: usize) -> Option<u16> {
    let slice = bytes.get(off..off + 2)?;
    Some(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32_le(bytes: &[u8], off: usize) -> Option<u32> {
    let slice = bytes.get(off..off + 4)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn rva_to_offset(rva: u32, sections: &[SectionTable]) -> Option<usize> {
    for sec in sections {
        let va = sec.virtual_address;
        let span = sec.virtual_size.max(sec.size_of_raw_data);
        if rva >= va && rva < va.saturating_add(span) {
            let delta = (rva - va) as usize;
            return Some(sec.pointer_to_raw_data as usize + delta);
        }
    }
    None
}

fn resource_table_rva(bytes: &[u8]) -> Option<u32> {
    if bytes.get(0..2) != Some(b"MZ") {
        return None;
    }
    let e_lfanew = read_u32_le(bytes, 0x3C)? as usize;
    if bytes.get(e_lfanew..e_lfanew + 4) != Some(b"PE\0\0") {
        return None;
    }
    let opt = e_lfanew + 24;
    let magic = read_u16_le(bytes, opt)?;
    let (num_rva_off, data_dir_off) = match magic {
        0x10B => (opt + 92, opt + 96),  // PE32
        0x20B => (opt + 108, opt + 112), // PE32+
        _ => return None,
    };
    let num_rvas = read_u32_le(bytes, num_rva_off)?;
    if num_rvas <= 2 {
        return None;
    }
    // DataDirectory index 2 = IMAGE_DIRECTORY_ENTRY_RESOURCE
    let rva = read_u32_le(bytes, data_dir_off + 2 * 8)?;
    let size = read_u32_le(bytes, data_dir_off + 2 * 8 + 4)?;
    if rva == 0 || size == 0 {
        None
    } else {
        Some(rva)
    }
}

fn dir_entries(bytes: &[u8], rsrc_base: usize, dir_rel: usize) -> Vec<(u32, u32)> {
    let dir_off = rsrc_base + dir_rel;
    let Some(named) = read_u16_le(bytes, dir_off + 12) else {
        return Vec::new();
    };
    let Some(ids) = read_u16_le(bytes, dir_off + 14) else {
        return Vec::new();
    };
    let count = (named as usize + ids as usize).min(2048);
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let entry_off = dir_off + 16 + i * 8;
        let Some(name_or_id) = read_u32_le(bytes, entry_off) else {
            break;
        };
        let Some(offset_to_data) = read_u32_le(bytes, entry_off + 4) else {
            break;
        };
        out.push((name_or_id, offset_to_data));
    }
    out
}

fn first_leaf_bytes<'a>(
    bytes: &'a [u8],
    sections: &[SectionTable],
    rsrc_base: usize,
    offset_or_dir: u32,
) -> Option<&'a [u8]> {
    if offset_or_dir & 0x8000_0000 != 0 {
        // Language subdirectory
        let lang_dir_rel = (offset_or_dir & 0x7FFF_FFFF) as usize;
        for (_, leaf_off) in dir_entries(bytes, rsrc_base, lang_dir_rel) {
            if leaf_off & 0x8000_0000 == 0 {
                if let Some(slice) = read_data_entry(bytes, sections, rsrc_base, leaf_off as usize) {
                    return Some(slice);
                }
            }
        }
        None
    } else {
        read_data_entry(bytes, sections, rsrc_base, offset_or_dir as usize)
    }
}

fn read_data_entry<'a>(
    bytes: &'a [u8],
    sections: &[SectionTable],
    rsrc_base: usize,
    data_entry_rel: usize,
) -> Option<&'a [u8]> {
    let entry_off = rsrc_base + data_entry_rel;
    let data_rva = read_u32_le(bytes, entry_off)?;
    let size = read_u32_le(bytes, entry_off + 4)? as usize;
    let file_off = rva_to_offset(data_rva, sections)?;
    bytes.get(file_off..file_off.saturating_add(size))
}

fn parse_resources<'a>(bytes: &'a [u8], sections: &[SectionTable]) -> Option<ExtractedResources<'a>> {
    let rsrc_rva = resource_table_rva(bytes)?;
    let rsrc_base = rva_to_offset(rsrc_rva, sections)?;

    let mut icons = HashMap::new();
    let mut group_icon_bytes = None;
    let mut version_bytes = None;

    for (type_id, type_off) in dir_entries(bytes, rsrc_base, 0) {
        if type_off & 0x8000_0000 == 0 {
            continue;
        }
        let type_dir_rel = (type_off & 0x7FFF_FFFF) as usize;
        match type_id {
            RT_ICON => {
                for (icon_id, icon_off) in dir_entries(bytes, rsrc_base, type_dir_rel) {
                    if icon_id & 0x8000_0000 == 0 {
                        if let Some(data) = first_leaf_bytes(bytes, sections, rsrc_base, icon_off) {
                            icons.insert(icon_id as u16, data);
                        }
                    }
                }
            }
            RT_GROUP_ICON => {
                if group_icon_bytes.is_none() {
                    for (_, grp_off) in dir_entries(bytes, rsrc_base, type_dir_rel) {
                        if let Some(data) = first_leaf_bytes(bytes, sections, rsrc_base, grp_off) {
                            group_icon_bytes = Some(data);
                            break;
                        }
                    }
                }
            }
            RT_VERSION => {
                if version_bytes.is_none() {
                    for (_, ver_off) in dir_entries(bytes, rsrc_base, type_dir_rel) {
                        if let Some(data) = first_leaf_bytes(bytes, sections, rsrc_base, ver_off) {
                            version_bytes = Some(data);
                            break;
                        }
                    }
                }
            }
            _ => {}
        }
    }

    Some(ExtractedResources {
        icons,
        group_icon_bytes,
        version_bytes,
    })
}

/// Reassembles a standard `.ico` file buffer from PE `RT_GROUP_ICON` + `RT_ICON` entries.
fn build_ico_from_group(group_bytes: &[u8], icons: &HashMap<u16, &[u8]>) -> Option<Vec<u8>> {
    if group_bytes.len() < 6 {
        return None;
    }
    let res_type = read_u16_le(group_bytes, 2)?;
    if res_type != 1 {
        return None;
    }
    let count = read_u16_le(group_bytes, 4)? as usize;

    let mut valid_entries: Vec<([u8; 12], &[u8])> = Vec::new();
    for i in 0..count {
        let off = 6 + i * 14;
        let Some(entry) = group_bytes.get(off..off + 14) else {
            break;
        };
        let n_id = u16::from_le_bytes([entry[12], entry[13]]);
        if let Some(&payload) = icons.get(&n_id) {
            let mut prefix = [0u8; 12];
            prefix.copy_from_slice(&entry[0..12]);
            // Update dwBytesInRes to exact slice length
            let len_bytes = (payload.len() as u32).to_le_bytes();
            prefix[8..12].copy_from_slice(&len_bytes);
            valid_entries.push((prefix, payload));
        }
    }

    if valid_entries.is_empty() {
        return None;
    }

    let valid_count = valid_entries.len() as u16;
    let total_payload: usize = valid_entries.iter().map(|(_, p)| p.len()).sum();
    let mut out = Vec::with_capacity(6 + valid_entries.len() * 16 + total_payload);

    // ICONDIR header
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&valid_count.to_le_bytes());

    let mut data_offset = (6 + valid_entries.len() * 16) as u32;
    for (prefix, payload) in &valid_entries {
        out.extend_from_slice(prefix);
        out.extend_from_slice(&data_offset.to_le_bytes());
        data_offset = data_offset.saturating_add(payload.len() as u32);
    }

    for (_, payload) in &valid_entries {
        out.extend_from_slice(payload);
    }

    Some(out)
}

fn extract_version_strings(data: &[u8]) -> (Option<String>, Option<String>) {
    (
        find_utf16_string_entry(data, "ProductName"),
        find_utf16_string_entry(data, "FileDescription"),
    )
}

fn find_utf16_string_entry(data: &[u8], key: &str) -> Option<String> {
    let mut needle: Vec<u8> = key
        .encode_utf16()
        .flat_map(|u| u.to_le_bytes())
        .collect();
    needle.extend_from_slice(&[0, 0]);

    let key_pos = data
        .windows(needle.len())
        .position(|window| window == needle.as_slice())?;

    if key_pos < 6 {
        return None;
    }

    let w_value_len = read_u16_le(data, key_pos - 4)? as usize;
    let w_type = read_u16_le(data, key_pos - 2)?;
    if w_type != 1 || w_value_len == 0 || w_value_len > 512 {
        return None;
    }

    let struct_start = key_pos - 6;
    let after_key_rel = (key_pos + needle.len()) - struct_start;
    let aligned_rel = (after_key_rel + 3) & !3;
    let val_start = struct_start + aligned_rel;
    let val_byte_len = w_value_len * 2;
    let raw_val = data.get(val_start..val_start + val_byte_len)?;

    let u16s: Vec<u16> = raw_val
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .take_while(|&c| c != 0)
        .collect();

    let s = String::from_utf16(&u16s).ok()?.trim().to_string();
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_map_dlls_to_winetricks() {
        let dlls = vec![
            "KERNEL32.dll".to_string(),
            "VCRUNTIME140.dll".to_string(),
            "MSVCP140.dll".to_string(),
            "d3dcompiler_47.dll".to_string(),
            "mscoree.dll".to_string(),
        ];
        let verbs = map_dlls_to_winetricks(&dlls);
        assert_eq!(
            verbs,
            vec![
                "d3dcompiler_47".to_string(),
                "dotnet48".to_string(),
                "vcrun2022".to_string()
            ]
        );
    }

    #[test]
    fn test_extract_version_string_entry() {
        // Construct a synthetic Win32 String struct for ProductName = "Hollow Knight"
        let key: Vec<u8> = "ProductName\0"
            .encode_utf16()
            .flat_map(|u| u.to_le_bytes())
            .collect();
        let val: Vec<u8> = "Hollow Knight\0"
            .encode_utf16()
            .flat_map(|u| u.to_le_bytes())
            .collect();

        let w_value_len = ("Hollow Knight\0".encode_utf16().count()) as u16;
        let mut buf = Vec::new();
        buf.extend_from_slice(&0u16.to_le_bytes()); // wLength placeholder
        buf.extend_from_slice(&w_value_len.to_le_bytes());
        buf.extend_from_slice(&1u16.to_le_bytes()); // wType = 1 (text)
        buf.extend_from_slice(&key);
        while buf.len() % 4 != 0 {
            buf.push(0);
        }
        buf.extend_from_slice(&val);

        let (product, desc) = extract_version_strings(&buf);
        assert_eq!(product.as_deref(), Some("Hollow Knight"));
        assert_eq!(desc, None);
    }
}
