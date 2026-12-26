use crate::core::backup;
use crate::core::config_io::{
    WriteOutcome, WritePolicy, patch_ini_file, patch_luau_settings_file,
};
use crate::core::ini_patch::{Eol, IniOp, IniPatchMode, parse_ini};
use crate::core::paths::LauncherPaths;
use crate::ipc::dispatch::AppContext;
use crate::ipc::protocol::{ApiError, ApiResult};
use crate::services::controls::vk_map;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub const KEROSENE_HOTKEY_KEYS: &[&str] = &[
    "menu_key",
    "clean_key",
    "ghost_key",
    "noclip_key",
    "first_person_key",
    "waypoint_key",
    "undo_teleport_key",
    "auto_drive_key",
    "vehicle_jump_key",
    "restore_character_key",
    "spooner_key",
    "search_key",
    "favorites_key",
    "favorite_row_key",
];

pub const KEROSENE_PAD_KEYS: &[&str] = &[
    "menu_pad",
    "clean_pad",
    "ghost_pad",
    "noclip_pad",
    "first_person_pad",
    "waypoint_pad",
    "undo_teleport_pad",
    "auto_drive_pad",
    "vehicle_jump_pad",
    "restore_character_pad",
    "spooner_pad",
    "reload_plugins_pad",
    "search_pad",
    "favorites_pad",
    "favorite_row_pad",
];

pub const DRIVING_OVERHAUL_VK_KEYS: &[(&str, &str, u16)] = &[
    ("upshift_key", "Manual Upshift", 36),       // Home
    ("downshift_key", "Manual Downshift", 35),   // End
    ("hood_cam_key", "Hood Camera", 113),        // F2
    ("hud_key", "Toggle Driving HUD", 116),      // F5
];

pub const DRIVING_OVERHAUL_PAD_KEYS: &[(&str, &str, u8)] = &[
    ("mode_button", "Cycle Drive Mode", 0),
    ("tc_button", "Traction Control", 9),
    ("sc_button", "Stability Control", 8),
    ("upshift_pad", "Pad Upshift", 5),
    ("downshift_pad", "Pad Downshift", 6),
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KeroseneKeybindMacro {
    pub index: u32,
    pub key_chord: String,
    pub pad_combo: String,
    /// `0` always, `1` on foot, `2` in vehicle
    pub when: u8,
    /// `0` or `1`
    pub keep_from_game: u8,
    pub page: String,
    pub row: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ViceHookHotkeys {
    pub exists: bool,
    pub path: String,
    pub reload_key: u16,
    pub reload_key_label: String,
    pub console_key: Option<u16>,
    pub console_key_label: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DrivingOverhaulHotkeys {
    pub exists: bool,
    pub path: String,
    pub keys: BTreeMap<String, u16>,
    pub key_labels: BTreeMap<String, String>,
    pub pad_buttons: BTreeMap<String, u8>,
}

#[derive(Debug, Clone, Serialize)]
pub struct KeroseneHotkeys {
    pub exists: bool,
    pub path: String,
    pub hotkeys: BTreeMap<String, String>,
    pub pad_combos: BTreeMap<String, String>,
    pub pad_combo_window: u32,
    pub keybinds: Vec<KeroseneKeybindMacro>,
}

#[derive(Debug, Clone, Serialize)]
pub struct WardrobeStudioInput {
    pub exists: bool,
    pub path: String,
    pub mouse_zoom: u8,
    pub turn_keys_block: u8,
    pub turn_keys_guard: u8,
    pub truekeys_arrows: u8,
}

#[derive(Debug, Clone, Serialize)]
pub struct NoFilterHotkey {
    pub exists: bool,
    pub path: String,
    pub compare_key: String,
    pub hot_reload_enabled: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ViseInputOptions {
    pub exists: bool,
    pub path: String,
    pub hide_cursor: bool,
    pub enable_luau_watch: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ReadOnlyHotkeyInfo {
    pub source: String,
    pub file: String,
    pub key: String,
    pub description: String,
    pub active: bool,
    pub category: String, // "engine" | "truekeys" | "hustler_mnk" | "mod_hardcoded"
}

#[derive(Debug, Clone, Serialize)]
pub struct ModHotkeysState {
    pub vicehook: ViceHookHotkeys,
    pub driving_overhaul: DrivingOverhaulHotkeys,
    pub kerosene: KeroseneHotkeys,
    pub wardrobe_studio: WardrobeStudioInput,
    pub nofilter: NoFilterHotkey,
    pub vise: ViseInputOptions,
    pub read_only_hotkeys: Vec<ReadOnlyHotkeyInfo>,
}

pub fn read_mod_hotkeys(
    paths: &LauncherPaths,
    truekeys_active: bool,
    bindings_enabled: bool,
) -> ModHotkeysState {
    let vise = read_vise_input(paths);
    let vicehook = read_vicehook(paths);
    let driving_overhaul = read_driving_overhaul(paths);
    let kerosene = read_kerosene(paths);
    let wardrobe_studio = read_wardrobe_studio(paths);
    let nofilter = read_nofilter(paths, vise.enable_luau_watch);
    let read_only_hotkeys = collect_read_only_hotkeys(paths, truekeys_active, bindings_enabled);

    ModHotkeysState {
        vicehook,
        driving_overhaul,
        kerosene,
        wardrobe_studio,
        nofilter,
        vise,
        read_only_hotkeys,
    }
}

fn read_vicehook(paths: &LauncherPaths) -> ViceHookHotkeys {
    let path = paths.bin_vicehook_ini();
    let exists = path.is_file();
    let parsed = std::fs::read(&path)
        .map(|b| parse_ini(&b))
        .unwrap_or_default();
    let reload_key = parsed
        .get_sectioned("keys", "reload_key")
        .and_then(parse_win32_ini_int)
        .unwrap_or(145);
    let console_key = parsed
        .get_sectioned("keys", "console_key")
        .and_then(parse_win32_ini_int);
    ViceHookHotkeys {
        exists,
        path: paths.rel_to_root(&path),
        reload_key,
        reload_key_label: vk_map::vk_decimal_label(reload_key),
        console_key,
        console_key_label: console_key.map(vk_map::vk_decimal_label),
    }
}

fn read_driving_overhaul(paths: &LauncherPaths) -> DrivingOverhaulHotkeys {
    let path = paths.bin_plugins_dir().join("DrivingOverhaul.ini");
    let exists = path.is_file();
    let parsed = std::fs::read(&path)
        .map(|b| parse_ini(&b))
        .unwrap_or_default();
    let mut keys = BTreeMap::new();
    let mut key_labels = BTreeMap::new();
    for &(k, _, def_vk) in DRIVING_OVERHAUL_VK_KEYS {
        let vk = parsed
            .get_flat(k)
            .and_then(parse_win32_ini_int)
            .unwrap_or(def_vk);
        keys.insert(k.to_string(), vk);
        key_labels.insert(k.to_string(), vk_map::vk_decimal_label(vk));
    }
    let mut pad_buttons = BTreeMap::new();
    for &(k, _, def_btn) in DRIVING_OVERHAUL_PAD_KEYS {
        let btn = parsed
            .get_flat(k)
            .and_then(|s| s.trim().parse::<u8>().ok())
            .unwrap_or(def_btn);
        pad_buttons.insert(k.to_string(), btn);
    }
    DrivingOverhaulHotkeys {
        exists,
        path: paths.rel_to_root(&path),
        keys,
        key_labels,
        pad_buttons,
    }
}

fn read_kerosene(paths: &LauncherPaths) -> KeroseneHotkeys {
    let path = paths
        .bin_plugins_dir()
        .join("Kerosene")
        .join("settings.ini");
    let exists = path.is_file();
    let parsed = std::fs::read(&path)
        .map(|b| parse_ini(&b))
        .unwrap_or_default();

    let mut hotkeys = BTreeMap::new();
    for &k in KEROSENE_HOTKEY_KEYS {
        let def = if matches!(
            k,
            "menu_key" | "search_key" | "favorites_key" | "favorite_row_key"
        ) {
            "auto"
        } else {
            "none"
        };
        let val = parsed.get_flat(k).unwrap_or(def).to_string();
        hotkeys.insert(k.to_string(), val);
    }

    let mut pad_combos = BTreeMap::new();
    for &k in KEROSENE_PAD_KEYS {
        let def = if k == "menu_pad" { "auto" } else { "none" };
        let val = parsed.get_flat(k).unwrap_or(def).to_string();
        pad_combos.insert(k.to_string(), val);
    }

    let pad_combo_window = parsed
        .get_flat("pad_combo_window")
        .and_then(|s| s.trim().parse::<u32>().ok())
        .unwrap_or(150);

    let mut keybinds = Vec::new();
    for (k, v) in &parsed.flat {
        if let Some(idx_str) = k.strip_prefix("keybind.") {
            if let Ok(index) = idx_str.parse::<u32>() {
                let parts: Vec<&str> = v.split('|').collect();
                if parts.len() >= 6 {
                    keybinds.push(KeroseneKeybindMacro {
                        index,
                        key_chord: parts[0].trim().to_string(),
                        pad_combo: parts[1].trim().to_string(),
                        when: parts[2].trim().parse::<u8>().unwrap_or(0),
                        keep_from_game: parts[3].trim().parse::<u8>().unwrap_or(0),
                        page: parts[4].trim().to_string(),
                        row: parts[5..].join("|").trim().to_string(),
                    });
                }
            }
        }
    }
    keybinds.sort_by_key(|m| m.index);

    KeroseneHotkeys {
        exists,
        path: paths.rel_to_root(&path),
        hotkeys,
        pad_combos,
        pad_combo_window,
        keybinds,
    }
}

fn read_wardrobe_studio(paths: &LauncherPaths) -> WardrobeStudioInput {
    let path = paths.bin_plugins_dir().join("WardrobeStudio.ini");
    let exists = path.is_file();
    let parsed = std::fs::read(&path)
        .map(|b| parse_ini(&b))
        .unwrap_or_default();
    let read_u8 = |key: &str, def: u8| -> u8 {
        parsed
            .get_sectioned("Shop", key)
            .and_then(|s| s.trim().parse::<u8>().ok())
            .unwrap_or(def)
    };
    WardrobeStudioInput {
        exists,
        path: paths.rel_to_root(&path),
        mouse_zoom: read_u8("mouse_zoom", 1),
        turn_keys_block: read_u8("turn_keys_block", 1),
        turn_keys_guard: read_u8("turn_keys_guard", 1),
        truekeys_arrows: read_u8("truekeys_arrows", 1),
    }
}

fn read_nofilter(paths: &LauncherPaths, enable_luau_watch: bool) -> NoFilterHotkey {
    let path = paths.bin_scripts_dir().join("nofilter.luau");
    let exists = path.is_file();
    let compare_key = if exists {
        std::fs::read_to_string(&path)
            .ok()
            .and_then(|text| extract_luau_string_field(&text, "compare_key"))
            .unwrap_or_else(|| "F12".to_string())
    } else {
        String::new()
    };
    NoFilterHotkey {
        exists,
        path: paths.rel_to_root(&path),
        compare_key,
        hot_reload_enabled: enable_luau_watch,
    }
}

fn read_vise_input(paths: &LauncherPaths) -> ViseInputOptions {
    let path = paths.bin_vise_ini();
    let exists = path.is_file();
    let parsed = std::fs::read(&path)
        .map(|b| parse_ini(&b))
        .unwrap_or_default();
    let hide_cursor = parsed
        .get_sectioned("vise", "hide_cursor")
        .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "true" | "1" | "on"));
    let enable_luau_watch = parsed
        .get_sectioned("vise", "enable_luau_watch")
        .map(|v| !matches!(v.trim().to_ascii_lowercase().as_str(), "false" | "0" | "off"))
        .unwrap_or(true);
    ViseInputOptions {
        exists,
        path: paths.rel_to_root(&path),
        hide_cursor,
        enable_luau_watch,
    }
}

fn collect_read_only_hotkeys(
    paths: &LauncherPaths,
    truekeys_active: bool,
    bindings_enabled: bool,
) -> Vec<ReadOnlyHotkeyInfo> {
    let mut list = vec![
        ReadOnlyHotkeyInfo {
            source: "Hustler Engine".into(),
            file: "source/crates/hustler-pc/src/system/window.rs".into(),
            key: "F7".into(),
            description: "Toggle First-Person View".into(),
            active: true,
            category: "engine".into(),
        },
        ReadOnlyHotkeyInfo {
            source: "Hustler Engine".into(),
            file: "source/crates/hustler-pc/src/panels/mod.rs".into(),
            key: "F9".into(),
            description: "Cycle Performance Overlay (Off / Mini / Full)".into(),
            active: true,
            category: "engine".into(),
        },
        ReadOnlyHotkeyInfo {
            source: "Hustler Engine".into(),
            file: "source/crates/hustler-pc/src/panels/mod.rs".into(),
            key: "F10".into(),
            description: "Open In-Game Settings Overlay".into(),
            active: true,
            category: "engine".into(),
        },
        ReadOnlyHotkeyInfo {
            source: "Hustler Engine".into(),
            file: "source/crates/hustler-pc/src/system/window.rs".into(),
            key: "Alt+Enter".into(),
            description: "Toggle Borderless Fullscreen / Windowed".into(),
            active: true,
            category: "engine".into(),
        },
    ];

    if truekeys_active {
        list.push(ReadOnlyHotkeyInfo {
            source: "TrueKeys Diagnostic".into(),
            file: "bin/mods/truekeys.dll".into(),
            key: "F8".into(),
            description: "Start/Stop TrueKeys Timeline Recording (truekeys-timeline-N.txt)".into(),
            active: true,
            category: "truekeys".into(),
        });
        list.push(ReadOnlyHotkeyInfo {
            source: "TrueKeys Diagnostic".into(),
            file: "bin/mods/truekeys.dll".into(),
            key: "F11".into(),
            description: "Dump Input Contexts & Action Names (truekeys-dump-N.txt)".into(),
            active: true,
            category: "truekeys".into(),
        });
    }

    if bindings_enabled {
        for (key, desc) in [
            ("F5", "Toggle Force On-Foot Mode (disables vehicle/aircraft overrides)"),
            ("F6", "Toggle Cursor Lock / Unlock"),
            ("F8", "Cycle Vehicle Camera Auto-Center (auto / off / on)"),
            ("LBracket", "Decrease AimSensitivity (-15%)"),
            ("RBracket", "Increase AimSensitivity (+15%)"),
        ] {
            list.push(ReadOnlyHotkeyInfo {
                source: "Hustler Built-In KBM".into(),
                file: "bindings.ini".into(),
                key: key.into(),
                description: desc.into(),
                active: true,
                category: "hustler_mnk".into(),
            });
        }
    }

    let auto_ind = paths.bin_plugins_dir().join("AutoIndicators.asi").is_file();
    list.push(ReadOnlyHotkeyInfo {
        source: "AutoIndicators".into(),
        file: "bin/plugins/AutoIndicators/AutoIndicators.ini".into(),
        key: "Ctrl+Shift+I".into(),
        description: "Toggle automatic GPS turn signals".into(),
        active: auto_ind,
        category: "mod_hardcoded".into(),
    });

    let imm_lights = paths.bin_plugins_dir().join("ImmersiveLights.asi").is_file();
    list.push(ReadOnlyHotkeyInfo {
        source: "ImmersiveLights".into(),
        file: "bin/plugins/ImmersiveLights/ImmersiveLights.ini".into(),
        key: "Ctrl+Shift+L".into(),
        description: "Toggle brake lights held while stopped".into(),
        active: imm_lights,
        category: "mod_hardcoded".into(),
    });

    let atm_active = paths
        .bin_packages_dir()
        .join("atm_mod")
        .join("scripts")
        .join("main.luau")
        .is_file();
    list.push(ReadOnlyHotkeyInfo {
        source: "Better ATMs".into(),
        file: "bin/packages/atm_mod/scripts/main.luau".into(),
        key: "Ctrl+PageDown".into(),
        description: "Toggle between custom ATM screen and stock ATM".into(),
        active: atm_active,
        category: "mod_hardcoded".into(),
    });

    let homestead_active = paths.bin_mods_dir().join("homestead.dll").is_file();
    list.push(ReadOnlyHotkeyInfo {
        source: "Homestead".into(),
        file: "bin/mods/homestead.dll".into(),
        key: "H".into(),
        description: "Open Homestead property menu / home editor (configurable inside Homestead UI)".into(),
        active: homestead_active,
        category: "mod_hardcoded".into(),
    });

    let bhm_path = paths.bin_scripts_dir().join("bhm.luau");
    let bhm_mapping_on = std::fs::read_to_string(&bhm_path)
        .ok()
        .is_some_and(|t| t.contains("mapping_menu = true"));
    if bhm_path.is_file() {
        list.push(ReadOnlyHotkeyInfo {
            source: "Bank Heist Mod (Dev)".into(),
            file: "bin/scripts/bhm.luau".into(),
            key: "F9".into(),
            description: "Open vault mapping menu (active only when mapping_menu = true in bhm.luau)".into(),
            active: bhm_mapping_on,
            category: "mod_hardcoded".into(),
        });
    }

    list
}

/// Apply validated updates across any subset of mod hotkey config files.
pub fn save_mod_hotkeys(
    ctx: &AppContext,
    params: &Value,
    allow_live_reload: bool,
) -> ApiResult<Value> {
    let mut results: BTreeMap<String, WriteOutcome> = BTreeMap::new();

    // 1. ViceHook.ini — STRICT decimal Win32 VK (`GetPrivateProfileIntW`)
    if let Some(vh) = params.get("vicehook").and_then(|v| v.as_object()) {
        let mut ops = Vec::new();
        if let Some(val) = vh.get("reload_key") {
            let vk = parse_strict_vk_input(val, "ViceHook reload_key", true)?;
            ops.push(IniOp::set(Some("keys"), "reload_key", vk.to_string()));
        }
        if let Some(val) = vh.get("console_key") {
            if val.is_null() {
                ops.push(IniOp::remove(Some("keys"), "console_key"));
            } else {
                let vk = parse_strict_vk_input(val, "ViceHook console_key", true)?;
                ops.push(IniOp::set(Some("keys"), "console_key", vk.to_string()));
            }
        }
        if !ops.is_empty() {
            let target = ctx.paths.bin_vicehook_ini();
            let _ = backup::ensure_baseline(&ctx.paths, &target, "vicehook_ini");
            let policy = WritePolicy::strict("controls", "update_vicehook_ini");
            let out = patch_ini_file(
                ctx,
                &target,
                IniPatchMode::SectionScoped,
                &ops,
                Eol::Crlf,
                &policy,
            )?;
            results.insert("vicehook".into(), out);
        }
    }

    // 2. DrivingOverhaul.ini — 4 decimal VKs + 5 pad indices (0..=10)
    if let Some(dr) = params.get("driving_overhaul").and_then(|v| v.as_object()) {
        let mut ops = Vec::new();
        if let Some(keys_obj) = dr.get("keys").and_then(|v| v.as_object()) {
            for (k, val) in keys_obj {
                if !DRIVING_OVERHAUL_VK_KEYS.iter().any(|(name, _, _)| name == k) {
                    return Err(ApiError::validation(format!(
                        "Unknown DrivingOverhaul key field `{k}`"
                    )));
                }
                let vk = parse_strict_vk_input(val, k, true)?;
                ops.push(IniOp::set(None, k.as_str(), vk.to_string()));
            }
        }
        if let Some(pad_obj) = dr.get("pad_buttons").and_then(|v| v.as_object()) {
            for (k, val) in pad_obj {
                if !DRIVING_OVERHAUL_PAD_KEYS.iter().any(|(name, _, _)| name == k) {
                    return Err(ApiError::validation(format!(
                        "Unknown DrivingOverhaul pad field `{k}`"
                    )));
                }
                let idx = val
                    .as_u64()
                    .or_else(|| val.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
                    .ok_or_else(|| {
                        ApiError::validation(format!(
                            "DrivingOverhaul `{k}` expects pad button index 0..=10"
                        ))
                    })?;
                if idx > 10 {
                    return Err(ApiError::validation(format!(
                        "DrivingOverhaul `{k}` index {idx} out of range (0..=10)"
                    )));
                }
                ops.push(IniOp::set(None, k.as_str(), idx.to_string()));
            }
        }
        if !ops.is_empty() {
            let target = ctx.paths.bin_plugins_dir().join("DrivingOverhaul.ini");
            let _ = backup::ensure_baseline(&ctx.paths, &target, "driving_overhaul_ini");
            let policy = WritePolicy::strict("controls", "update_driving_overhaul_ini");
            let out = patch_ini_file(ctx, &target, IniPatchMode::Flat, &ops, Eol::Crlf, &policy)?;
            results.insert("driving_overhaul".into(), out);
        }
    }

    // 3. Kerosene/settings.ini — strictly game-closed (`WritePolicy::strict`)
    if let Some(ks) = params.get("kerosene").and_then(|v| v.as_object()) {
        let mut ops = Vec::new();
        if let Some(hk_obj) = ks.get("hotkeys").and_then(|v| v.as_object()) {
            for (k, val) in hk_obj {
                if !KEROSENE_HOTKEY_KEYS.contains(&k.as_str()) {
                    return Err(ApiError::validation(format!("Unknown Kerosene hotkey `{k}`")));
                }
                let raw = val
                    .as_str()
                    .ok_or_else(|| ApiError::validation(format!("Kerosene `{k}` must be a string")))?;
                let allow_none = k != "menu_key";
                let canon = vk_map::canonicalize_kerosene_hotkey(raw, allow_none)
                    .map_err(ApiError::validation)?;
                ops.push(IniOp::set(None, k.as_str(), canon));
            }
        }
        if let Some(pad_obj) = ks.get("pad_combos").and_then(|v| v.as_object()) {
            for (k, val) in pad_obj {
                if !KEROSENE_PAD_KEYS.contains(&k.as_str()) {
                    return Err(ApiError::validation(format!(
                        "Unknown Kerosene pad combo `{k}`"
                    )));
                }
                let raw = val
                    .as_str()
                    .ok_or_else(|| ApiError::validation(format!("Kerosene `{k}` must be a string")))?;
                let canon = vk_map::canonicalize_kerosene_pad_combo(raw, k == "menu_pad")
                    .map_err(ApiError::validation)?;
                ops.push(IniOp::set(None, k.as_str(), canon));
            }
        }
        if let Some(win) = ks.get("pad_combo_window") {
            let ms = win
                .as_u64()
                .or_else(|| win.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
                .ok_or_else(|| {
                    ApiError::validation("Kerosene `pad_combo_window` must be an integer (ms)")
                })?;
            if !(30..=1500).contains(&ms) {
                return Err(ApiError::validation(format!(
                    "Kerosene `pad_combo_window` must be between 30 and 1500 ms (got {ms})"
                )));
            }
            ops.push(IniOp::set(None, "pad_combo_window", ms.to_string()));
        }
        if let Some(kb_arr) = ks.get("keybinds").and_then(|v| v.as_array()) {
            // Remove existing keybind.N lines present on disk, then write updated list
            let target = ctx
                .paths
                .bin_plugins_dir()
                .join("Kerosene")
                .join("settings.ini");
            let existing = std::fs::read(&target)
                .map(|b| parse_ini(&b))
                .unwrap_or_default();
            for old_key in existing.flat.keys() {
                if old_key.starts_with("keybind.") {
                    ops.push(IniOp::remove(None, old_key.as_str()));
                }
            }
            for (idx, item) in kb_arr.iter().enumerate() {
                let mac: KeroseneKeybindMacro = serde_json::from_value(item.clone())
                    .map_err(|e| ApiError::validation(format!("Invalid Kerosene keybind.{idx}: {e}")))?;
                let chord = vk_map::canonicalize_kerosene_chord(&mac.key_chord)
                    .map_err(ApiError::validation)?;
                let pad = vk_map::canonicalize_kerosene_pad_combo(&mac.pad_combo, false)
                    .map_err(ApiError::validation)?;
                if mac.when > 2 {
                    return Err(ApiError::validation(format!(
                        "Kerosene keybind.{} `when` must be 0, 1, or 2",
                        mac.index
                    )));
                }
                let keep = if mac.keep_from_game != 0 { 1 } else { 0 };
                let line_val = format!(
                    "{chord}|{pad}|{}|{keep}|{}|{}",
                    mac.when,
                    mac.page.trim(),
                    mac.row.trim()
                );
                ops.push(IniOp::set(None, format!("keybind.{}", mac.index), line_val));
            }
        }
        if !ops.is_empty() {
            let target = ctx
                .paths
                .bin_plugins_dir()
                .join("Kerosene")
                .join("settings.ini");
            let _ = backup::ensure_baseline(&ctx.paths, &target, "kerosene_settings_ini");
            let policy = WritePolicy::strict("controls", "update_kerosene_settings_ini");
            let out = patch_ini_file(ctx, &target, IniPatchMode::Flat, &ops, Eol::Lf, &policy)?;
            results.insert("kerosene".into(), out);
        }
    }

    // 4. WardrobeStudio.ini `[Shop]` input options
    if let Some(ws) = params.get("wardrobe_studio").and_then(|v| v.as_object()) {
        let mut ops = Vec::new();
        for (k, max_val) in [
            ("mouse_zoom", 1u64),
            ("turn_keys_block", 1),
            ("turn_keys_guard", 1),
            ("truekeys_arrows", 2),
        ] {
            if let Some(v) = ws.get(k) {
                let num = v
                    .as_u64()
                    .or_else(|| v.as_bool().map(u64::from))
                    .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
                    .ok_or_else(|| {
                        ApiError::validation(format!("WardrobeStudio `{k}` must be 0..={max_val}"))
                    })?;
                if num > max_val {
                    return Err(ApiError::validation(format!(
                        "WardrobeStudio `{k}` out of range (0..={max_val}, got {num})"
                    )));
                }
                ops.push(IniOp::set(Some("Shop"), k, num.to_string()));
            }
        }
        if !ops.is_empty() {
            let target = ctx.paths.bin_plugins_dir().join("WardrobeStudio.ini");
            let _ = backup::ensure_baseline(&ctx.paths, &target, "wardrobe_studio_ini");
            let policy = WritePolicy::strict("controls", "update_wardrobe_studio_ini");
            let out = patch_ini_file(
                ctx,
                &target,
                IniPatchMode::SectionScoped,
                &ops,
                Eol::Crlf,
                &policy,
            )?;
            results.insert("wardrobe_studio".into(), out);
        }
    }

    // 5. bin/scripts/nofilter.luau (`compare_key`) — hot-reloadable when `enable_luau_watch = true`!
    if let Some(nf) = params.get("nofilter").and_then(|v| v.as_object()) {
        if let Some(raw_val) = nf.get("compare_key").and_then(|v| v.as_str()) {
            let trimmed = raw_val.trim();
            let canonical_key = if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("none") {
                String::new()
            } else {
                let def = vk_map::lookup_by_any_name(trimmed).ok_or_else(|| {
                    ApiError::validation(format!("Unknown nofilter compare_key `{trimmed}`"))
                })?;
                if def.is_synthetic_truekeys || !def.is_real_vk {
                    return Err(ApiError::validation(format!(
                        "Key `{}` cannot be used as nofilter compare_key",
                        def.display_label
                    )));
                }
                def.truekeys_name.to_string()
            };
            let target = ctx.paths.bin_scripts_dir().join("nofilter.luau");
            if !target.is_file() {
                return Err(ApiError::not_found("bin/scripts/nofilter.luau does not exist"));
            }
            let vise = read_vise_input(&ctx.paths);
            let policy = if vise.enable_luau_watch {
                WritePolicy::live_reloadable("controls", "update_nofilter_compare_key", allow_live_reload)
            } else {
                WritePolicy::strict("controls", "update_nofilter_compare_key")
            };
            let _ = backup::ensure_baseline(&ctx.paths, &target, "nofilter_luau");
            let literal = format!("\"{canonical_key}\"");
            let out = patch_luau_settings_file(
                ctx,
                &target,
                &[("compare_key".to_string(), literal)],
                &policy,
            )?;
            results.insert("nofilter".into(), out);
        }
    }

    // 6. bin/vise.ini (`hide_cursor`) — restart-only
    if let Some(vs) = params.get("vise").and_then(|v| v.as_object()) {
        if let Some(hc) = vs.get("hide_cursor") {
            let on = hc
                .as_bool()
                .or_else(|| {
                    hc.as_str().and_then(|s| match s.trim().to_ascii_lowercase().as_str() {
                        "true" | "1" | "on" => Some(true),
                        "false" | "0" | "off" => Some(false),
                        _ => None,
                    })
                })
                .ok_or_else(|| ApiError::validation("vise `hide_cursor` must be boolean"))?;
            let target = ctx.paths.bin_vise_ini();
            let _ = backup::ensure_baseline(&ctx.paths, &target, "vise_ini");
            let policy = WritePolicy::strict("controls", "update_vise_hide_cursor");
            let out = patch_ini_file(
                ctx,
                &target,
                IniPatchMode::SectionScoped,
                &[IniOp::set(
                    Some("vise"),
                    "hide_cursor",
                    if on { "true" } else { "false" },
                )],
                Eol::Lf,
                &policy,
            )?;
            results.insert("vise".into(), out);
        }
    }

    Ok(json!({ "updated": results }))
}

/// Parses either a decimal VK integer OR a key name string and strictly converts it to
/// a Win32 decimal VK code (rejecting WheelUp/WheelDown and synthetic F13..F23).
fn parse_strict_vk_input(val: &Value, field: &str, allow_zero_disable: bool) -> ApiResult<u16> {
    if let Some(num) = val.as_u64() {
        let vk = u16::try_from(num).map_err(|_| {
            ApiError::validation(format!("{field}: VK code {num} out of range (0..=254)"))
        })?;
        return validate_real_vk(vk, field, allow_zero_disable);
    }
    if let Some(s) = val.as_str() {
        let t = s.trim();
        if t.is_empty() || t.eq_ignore_ascii_case("none") || t == "0" {
            return validate_real_vk(0, field, allow_zero_disable);
        }
        if let Some(vk) = parse_win32_ini_int(t) {
            return validate_real_vk(vk, field, allow_zero_disable);
        }
        let def = vk_map::lookup_by_any_name(t).ok_or_else(|| {
            ApiError::validation(format!("{field}: unrecognized key `{t}`"))
        })?;
        let dec = def.vk_decimal.ok_or_else(|| {
            ApiError::validation(format!(
                "{field}: `{}` is not a valid Win32 VK integer (mouse wheel and F13–F23 are not supported)",
                def.display_label
            ))
        })?;
        return validate_real_vk(dec, field, allow_zero_disable);
    }
    Err(ApiError::validation(format!(
        "{field}: expected decimal VK integer or key name"
    )))
}

fn validate_real_vk(vk: u16, field: &str, allow_zero_disable: bool) -> ApiResult<u16> {
    if vk == 0 {
        return if allow_zero_disable {
            Ok(0)
        } else {
            Err(ApiError::validation(format!("{field} cannot be disabled (0)")))
        };
    }
    if vk >= 255 || vk == vk_map::VK_WHEEL_UP || vk == vk_map::VK_WHEEL_DOWN || vk_map::is_truekeys_synthetic_vk(vk) {
        return Err(ApiError::validation(format!(
            "{field}: VK {vk} is not a valid physical Win32 virtual key"
        )));
    }
    Ok(vk)
}

/// Mimics Win32 `GetPrivateProfileIntW` integer parsing (decimal or `0x` hex).
fn parse_win32_ini_int(s: &str) -> Option<u16> {
    let t = s.trim();
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        u16::from_str_radix(hex, 16).ok()
    } else {
        t.parse::<u16>().ok()
    }
}

fn extract_luau_string_field(source: &str, field: &str) -> Option<String> {
    let mut in_table = false;
    let mut depth = 0i32;
    for line in source.lines() {
        let code = line.split("--").next().unwrap_or(line);
        if !in_table {
            if code.contains("local SETTINGS") && code.contains('{') {
                in_table = true;
                depth += code.matches('{').count() as i32;
                depth -= code.matches('}').count() as i32;
            }
            continue;
        }
        if let Some((lhs, rhs)) = code.split_once('=') {
            if lhs.trim() == field {
                let val = rhs.trim().trim_end_matches(',').trim();
                if val.len() >= 2
                    && ((val.starts_with('"') && val.ends_with('"'))
                        || (val.starts_with('\'') && val.ends_with('\'')))
                {
                    return Some(val[1..val.len() - 1].to_string());
                }
            }
        }
        depth += code.matches('{').count() as i32;
        depth -= code.matches('}').count() as i32;
        if depth <= 0 {
            break;
        }
    }
    None
}
