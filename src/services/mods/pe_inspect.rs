use pelite::pe32::Pe as Pe32Trait;
use pelite::pe64::Pe as Pe64Trait;
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Core binaries that the mod installer MUST refuse to overwrite via loose/archive mod drop.
const FORBIDDEN_CORE_BINARIES: &[&str] = &[
    "xinput1_4.dll",
    "vise_core.dll",
    "vicehook.dll",
    "hustler_game.dll",
    "hustler.exe",
    "larp.exe",
    "shadermaker.exe",
    "d3d12core.dll",
    "d3d12sdklayers.dll",
    "nvngx_dlss.dll",
    "nvngx_dlssd.dll",
    "nvngx_dlssnr.dll",
    "nvngx_latewarp.dll",
    "sl.interposer.dll",
    "amd_fidelityfx_loader_xbox_original.dll",
];

/// Little-endian `"RSC8"` (`0x38435352`) magic for RAGE9 streaming overrides (`mods/stream/`).
pub const RSC8_MAGIC: [u8; 4] = *b"RSC8";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PeClassification {
    /// Exports `vise_plugin_init` -> VISE native plugin (`bin/plugins/`).
    VisePlugin,
    /// Exports `shvi_plugin_load` -> ScriptHookVI compat plugin (`bin/plugins/`).
    ShviCompat,
    /// Imports `ViceHook.dll` -> ViceHook compat plugin (`bin/plugins/`).
    ViceHookCompat,
    /// Valid PE64 binary without VISE/SHVI/ViceHook symbols (`bin/mods/` for `.dll`, prompt for `.asi`).
    NativeDll,
    /// Not a valid PE file (or malformed header).
    NotPe,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeInspectResult {
    pub valid_pe: bool,
    pub is_pe64: bool,
    pub classification: PeClassification,
    pub exports_vise_plugin_init: bool,
    pub exports_shvi_plugin_load: bool,
    pub imports_vicehook_dll: bool,
    pub imports_uikit_dll: bool,
    /// `"plugins"` | `"mods"` | `"prompt"`
    pub recommended_target_dir: String,
    pub exported_sample: Vec<String>,
    pub imported_dlls: Vec<String>,
}

impl PeInspectResult {
    fn invalid() -> Self {
        Self {
            valid_pe: false,
            is_pe64: false,
            classification: PeClassification::NotPe,
            exports_vise_plugin_init: false,
            exports_shvi_plugin_load: false,
            imports_vicehook_dll: false,
            imports_uikit_dll: false,
            recommended_target_dir: "prompt".to_string(),
            exported_sample: Vec::new(),
            imported_dlls: Vec::new(),
        }
    }
}

pub fn is_forbidden_core_binary(filename: &str) -> bool {
    let base = Path::new(filename)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(filename);
    FORBIDDEN_CORE_BINARIES
        .iter()
        .any(|f| base.eq_ignore_ascii_case(f))
}

pub fn is_rsc8_stream_bytes(bytes: &[u8]) -> bool {
    bytes.len() >= 4 && bytes[..4] == RSC8_MAGIC
}

pub fn is_known_stream_extension(ext: &str) -> bool {
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "zft" | "zdr" | "ztd" | "zcd" | "zdd" | "zbn" | "zmap" | "ztyp" | "zmt" | "zpt" | "znd"
    )
}

/// Inspect raw bytes of a `.asi` or `.dll` using pure-Rust `pelite` PE64/PE32 parsing.
/// Never panics on truncated or non-PE data.
pub fn inspect_pe_bytes(bytes: &[u8], ext_hint: &str) -> PeInspectResult {
    let Ok(pe_file) = pelite::PeFile::from_bytes(bytes) else {
        return PeInspectResult::invalid();
    };

    let mut is_pe64 = false;
    let mut exports_vise_plugin_init = false;
    let mut exports_shvi_plugin_load = false;
    let mut imports_vicehook_dll = false;
    let mut imports_uikit_dll = false;
    let mut exported_sample = Vec::new();
    let mut imported_dlls = Vec::new();

    match pe_file {
        pelite::Wrap::T64(pe) => {
            is_pe64 = true;
            if let Ok(exports) = pe.exports() {
                if let Ok(by) = exports.by() {
                    for (name_res, _) in by.iter_names() {
                        if let Ok(name_c) = name_res {
                            let name = name_c.to_str().unwrap_or("");
                            if name == "vise_plugin_init" {
                                exports_vise_plugin_init = true;
                            } else if name == "shvi_plugin_load" {
                                exports_shvi_plugin_load = true;
                            }
                            if exported_sample.len() < 16 && !name.is_empty() {
                                exported_sample.push(name.to_string());
                            }
                        }
                    }
                }
            }
            if let Ok(imports) = pe.imports() {
                for desc in imports {
                    if let Ok(dll_c) = desc.dll_name() {
                        let dll = dll_c.to_str().unwrap_or("");
                        if dll.eq_ignore_ascii_case("ViceHook.dll") {
                            imports_vicehook_dll = true;
                        } else if dll.eq_ignore_ascii_case("UiKit.dll") {
                            imports_uikit_dll = true;
                        }
                        if !dll.is_empty()
                            && !imported_dlls.iter().any(|d: &String| d.eq_ignore_ascii_case(dll))
                        {
                            imported_dlls.push(dll.to_string());
                        }
                    }
                }
            }
        }
        pelite::Wrap::T32(pe) => {
            if let Ok(exports) = pe.exports() {
                if let Ok(by) = exports.by() {
                    for (name_res, _) in by.iter_names() {
                        if let Ok(name_c) = name_res {
                            let name = name_c.to_str().unwrap_or("");
                            if name == "vise_plugin_init" {
                                exports_vise_plugin_init = true;
                            } else if name == "shvi_plugin_load" {
                                exports_shvi_plugin_load = true;
                            }
                            if exported_sample.len() < 16 && !name.is_empty() {
                                exported_sample.push(name.to_string());
                            }
                        }
                    }
                }
            }
            if let Ok(imports) = pe.imports() {
                for desc in imports {
                    if let Ok(dll_c) = desc.dll_name() {
                        let dll = dll_c.to_str().unwrap_or("");
                        if dll.eq_ignore_ascii_case("ViceHook.dll") {
                            imports_vicehook_dll = true;
                        } else if dll.eq_ignore_ascii_case("UiKit.dll") {
                            imports_uikit_dll = true;
                        }
                        if !dll.is_empty()
                            && !imported_dlls.iter().any(|d: &String| d.eq_ignore_ascii_case(dll))
                        {
                            imported_dlls.push(dll.to_string());
                        }
                    }
                }
            }
        }
    }

    let classification = if exports_vise_plugin_init {
        PeClassification::VisePlugin
    } else if exports_shvi_plugin_load {
        PeClassification::ShviCompat
    } else if imports_vicehook_dll {
        PeClassification::ViceHookCompat
    } else {
        PeClassification::NativeDll
    };

    let recommended_target_dir = match classification {
        PeClassification::VisePlugin
        | PeClassification::ShviCompat
        | PeClassification::ViceHookCompat => "plugins",
        PeClassification::NativeDll => {
            if ext_hint.eq_ignore_ascii_case("dll") {
                "mods"
            } else {
                // Loose `.asi` without VISE/SHVI/ViceHook symbols could belong in `bin/mods/`
                // (like `mandy-voice.asi`) or `bin/plugins/` — prompt user to confirm!
                "prompt"
            }
        }
        PeClassification::NotPe => "prompt",
    }
    .to_string();

    PeInspectResult {
        valid_pe: true,
        is_pe64,
        classification,
        exports_vise_plugin_init,
        exports_shvi_plugin_load,
        imports_vicehook_dll,
        imports_uikit_dll,
        recommended_target_dir,
        exported_sample,
        imported_dlls,
    }
}

pub fn inspect_pe_file(path: &Path) -> PeInspectResult {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    match std::fs::read(path) {
        Ok(bytes) => inspect_pe_bytes(&bytes, ext),
        Err(_) => PeInspectResult::invalid(),
    }
}

#[cfg(test)]
pub(crate) mod test_pe_builder {
    /// Builds a minimal valid PE64 DLL image with optional export symbol name and/or import DLL name
    /// purely in memory so unit tests never read live binaries from `H:\GTA6HUST\bin`.
    pub fn build_minimal_pe64(export_name: Option<&str>, import_dll: Option<&str>) -> Vec<u8> {
        let mut buf = vec![0u8; 0x1000];
        // DOS header
        buf[0..2].copy_from_slice(b"MZ");
        buf[0x3C..0x40].copy_from_slice(&0x80u32.to_le_bytes());

        // PE signature at 0x80
        let pe = 0x80usize;
        buf[pe..pe + 4].copy_from_slice(b"PE\0\0");
        // COFF FileHeader (20 bytes at pe+4)
        buf[pe + 4..pe + 6].copy_from_slice(&0x8664u16.to_le_bytes()); // AMD64
        buf[pe + 6..pe + 8].copy_from_slice(&1u16.to_le_bytes()); // NumberOfSections = 1
        let opt_size: u16 = 240; // PE32+ standard optional header size (16 data dirs)
        buf[pe + 20..pe + 22].copy_from_slice(&opt_size.to_le_bytes());
        buf[pe + 22..pe + 24].copy_from_slice(&0x2022u16.to_le_bytes()); // DLL | EXECUTABLE

        // OptionalHeader64 at pe+24
        let opt = pe + 24;
        buf[opt..opt + 2].copy_from_slice(&0x020Bu16.to_le_bytes()); // PE32+
        buf[opt + 32..opt + 36].copy_from_slice(&0x1000u32.to_le_bytes()); // SectionAlignment
        buf[opt + 36..opt + 40].copy_from_slice(&0x200u32.to_le_bytes()); // FileAlignment
        buf[opt + 56..opt + 60].copy_from_slice(&0x2000u32.to_le_bytes()); // SizeOfImage
        buf[opt + 60..opt + 64].copy_from_slice(&0x400u32.to_le_bytes()); // SizeOfHeaders
        buf[opt + 108..opt + 112].copy_from_slice(&16u32.to_le_bytes()); // NumberOfRvaAndSizes

        // Data directories start at opt + 112
        let dd = opt + 112;

        // Single section `.rdata` mapped at RVA 0x1000, file offset 0x400, size 0xC00
        let sec = opt + opt_size as usize;
        buf[sec..sec + 6].copy_from_slice(b".rdata");
        buf[sec + 8..sec + 12].copy_from_slice(&0xC00u32.to_le_bytes()); // VirtualSize
        buf[sec + 12..sec + 16].copy_from_slice(&0x1000u32.to_le_bytes()); // VirtualAddress
        buf[sec + 16..sec + 20].copy_from_slice(&0xC00u32.to_le_bytes()); // SizeOfRawData
        buf[sec + 20..sec + 24].copy_from_slice(&0x400u32.to_le_bytes()); // PointerToRawData
        buf[sec + 36..sec + 40].copy_from_slice(&0x40000040u32.to_le_bytes()); // CNT_INITIALIZED | MEM_READ

        // Helper: RVA -> file offset (rva - 0x1000 + 0x400)
        let rva_to_off = |rva: u32| -> usize { (rva - 0x1000 + 0x400) as usize };

        if let Some(exp_sym) = export_name {
            // Export directory at RVA 0x1000 (file 0x400)
            let exp_rva = 0x1000u32;
            let exp_off = rva_to_off(exp_rva);
            buf[dd..dd + 4].copy_from_slice(&exp_rva.to_le_bytes());
            buf[dd + 4..dd + 8].copy_from_slice(&0x200u32.to_le_bytes());

            let dll_name_rva = 0x1080u32;
            let func_table_rva = 0x10A0u32;
            let name_table_rva = 0x10B0u32;
            let ord_table_rva = 0x10C0u32;
            let sym_str_rva = 0x10D0u32;

            buf[exp_off + 12..exp_off + 16].copy_from_slice(&dll_name_rva.to_le_bytes());
            buf[exp_off + 16..exp_off + 20].copy_from_slice(&1u32.to_le_bytes()); // Base = 1
            buf[exp_off + 20..exp_off + 24].copy_from_slice(&1u32.to_le_bytes()); // NumberOfFunctions
            buf[exp_off + 24..exp_off + 28].copy_from_slice(&1u32.to_le_bytes()); // NumberOfNames
            buf[exp_off + 28..exp_off + 32].copy_from_slice(&func_table_rva.to_le_bytes());
            buf[exp_off + 32..exp_off + 36].copy_from_slice(&name_table_rva.to_le_bytes());
            buf[exp_off + 36..exp_off + 40].copy_from_slice(&ord_table_rva.to_le_bytes());

            let dll_bytes = b"test_plugin.asi\0";
            let d_off = rva_to_off(dll_name_rva);
            buf[d_off..d_off + dll_bytes.len()].copy_from_slice(dll_bytes);

            let f_off = rva_to_off(func_table_rva);
            buf[f_off..f_off + 4].copy_from_slice(&0x10F0u32.to_le_bytes());

            let n_off = rva_to_off(name_table_rva);
            buf[n_off..n_off + 4].copy_from_slice(&sym_str_rva.to_le_bytes());

            let o_off = rva_to_off(ord_table_rva);
            buf[o_off..o_off + 2].copy_from_slice(&0u16.to_le_bytes());

            let s_off = rva_to_off(sym_str_rva);
            let sb = exp_sym.as_bytes();
            buf[s_off..s_off + sb.len()].copy_from_slice(sb);
            buf[s_off + sb.len()] = 0;
        }

        if let Some(imp_dll) = import_dll {
            // Import directory at RVA 0x1200 (file 0x600), 2 descriptors (1 valid + 1 null)
            let imp_rva = 0x1200u32;
            let imp_off = rva_to_off(imp_rva);
            buf[dd + 8..dd + 12].copy_from_slice(&imp_rva.to_le_bytes());
            buf[dd + 12..dd + 16].copy_from_slice(&40u32.to_le_bytes());

            let int_rva = 0x1240u32;
            let iat_rva = 0x1260u32;
            let dll_str_rva = 0x1280u32;
            let hint_name_rva = 0x12B0u32;

            buf[imp_off..imp_off + 4].copy_from_slice(&int_rva.to_le_bytes()); // OriginalFirstThunk
            buf[imp_off + 12..imp_off + 16].copy_from_slice(&dll_str_rva.to_le_bytes()); // Name
            buf[imp_off + 16..imp_off + 20].copy_from_slice(&iat_rva.to_le_bytes()); // FirstThunk

            let int_off = rva_to_off(int_rva);
            buf[int_off..int_off + 8].copy_from_slice(&(hint_name_rva as u64).to_le_bytes());
            let iat_off = rva_to_off(iat_rva);
            buf[iat_off..iat_off + 8].copy_from_slice(&(hint_name_rva as u64).to_le_bytes());

            let ds_off = rva_to_off(dll_str_rva);
            let db = imp_dll.as_bytes();
            buf[ds_off..ds_off + db.len()].copy_from_slice(db);
            buf[ds_off + db.len()] = 0;

            let hn_off = rva_to_off(hint_name_rva);
            buf[hn_off + 2..hn_off + 16].copy_from_slice(b"getHookVersion");
            buf[hn_off + 16] = 0;
        }

        buf
    }
}

#[cfg(test)]
mod tests {
    use super::test_pe_builder::build_minimal_pe64;
    use super::*;

    #[test]
    fn classifies_vise_shvi_vicehook_and_native_pe64() {
        let vise = inspect_pe_bytes(&build_minimal_pe64(Some("vise_plugin_init"), None), "asi");
        assert!(vise.valid_pe && vise.is_pe64);
        assert_eq!(vise.classification, PeClassification::VisePlugin);
        assert!(vise.exports_vise_plugin_init);
        assert_eq!(vise.recommended_target_dir, "plugins");

        let shvi = inspect_pe_bytes(&build_minimal_pe64(Some("shvi_plugin_load"), None), "asi");
        assert_eq!(shvi.classification, PeClassification::ShviCompat);
        assert!(shvi.exports_shvi_plugin_load);
        assert_eq!(shvi.recommended_target_dir, "plugins");

        let vh = inspect_pe_bytes(&build_minimal_pe64(None, Some("ViceHook.dll")), "asi");
        assert_eq!(vh.classification, PeClassification::ViceHookCompat);
        assert!(vh.imports_vicehook_dll);
        assert_eq!(vh.recommended_target_dir, "plugins");

        let native_dll = inspect_pe_bytes(&build_minimal_pe64(None, Some("KERNEL32.dll")), "dll");
        assert_eq!(native_dll.classification, PeClassification::NativeDll);
        assert_eq!(native_dll.recommended_target_dir, "mods");

        let native_asi = inspect_pe_bytes(&build_minimal_pe64(None, Some("KERNEL32.dll")), "asi");
        assert_eq!(native_asi.classification, PeClassification::NativeDll);
        assert_eq!(native_asi.recommended_target_dir, "prompt");

        let garbage = inspect_pe_bytes(b"not a pe binary", "asi");
        assert!(!garbage.valid_pe);
        assert_eq!(garbage.classification, PeClassification::NotPe);
    }
}
