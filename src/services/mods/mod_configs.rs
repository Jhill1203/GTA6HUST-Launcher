use crate::core::config_io::{
    WritePolicy, atomic_write_bytes, patch_ini_file, patch_luau_settings_file, read_text_sanitized,
};
use crate::core::ini_patch::{Eol, IniOp, IniPatchMode, parse_ini};
use crate::core::paths::LauncherPaths;
use crate::ipc::dispatch::AppContext;
use crate::ipc::protocol::{ApiError, ApiResult};
use crate::services::mods::registry::ModConfigFormat;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConfigFieldSchema {
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
    pub label: String,
    pub description: String,
    /// `"bool" | "int" | "float" | "enum" | "string"`
    pub kind: String,
    pub value: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_value: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<Vec<String>>,
    pub hot_reload: bool,
}

struct KnownConfigMeta {
    rel_path: &'static str,
    title: &'static str,
    format: ModConfigFormat,
    patch_mode: IniPatchMode,
    default_eol: Eol,
    hot_reload: bool,
    game_closed_only: bool,
    has_hotkeys: bool,
    /// Keys that CANNOT be hot-reloaded even if the file generally supports hot reload.
    restart_only_keys: &'static [&'static str],
}

const KNOWN_CONFIGS: &[KnownConfigMeta] = &[
    KnownConfigMeta {
        rel_path: "bin/vise.ini",
        title: "VISE Core Settings",
        format: ModConfigFormat::Ini,
        patch_mode: IniPatchMode::SectionScoped,
        default_eol: Eol::Lf,
        hot_reload: false,
        game_closed_only: false,
        has_hotkeys: false,
        restart_only_keys: &[],
    },
    KnownConfigMeta {
        rel_path: "bin/ViceHook.ini",
        title: "ViceHook Keys",
        format: ModConfigFormat::Ini,
        patch_mode: IniPatchMode::SectionScoped,
        default_eol: Eol::Crlf,
        hot_reload: false,
        game_closed_only: false,
        has_hotkeys: true,
        restart_only_keys: &[],
    },
    KnownConfigMeta {
        rel_path: "bin/mods/mandy-voice.ini",
        title: "Mandy Voice Redirect",
        format: ModConfigFormat::Ini,
        patch_mode: IniPatchMode::SectionScoped,
        default_eol: Eol::Crlf,
        hot_reload: true,
        game_closed_only: false,
        has_hotkeys: false,
        restart_only_keys: &["hook_files", "kernel_hook", "probe"],
    },
    KnownConfigMeta {
        rel_path: "bin/mods/Motels.ini",
        title: "Motels",
        format: ModConfigFormat::Ini,
        patch_mode: IniPatchMode::SectionScoped,
        default_eol: Eol::Crlf,
        hot_reload: true,
        game_closed_only: false,
        has_hotkeys: false,
        restart_only_keys: &[],
    },
    KnownConfigMeta {
        rel_path: "bin/mods/rvcamp.ini",
        title: "Sleeping Around — RV Camper",
        format: ModConfigFormat::Ini,
        patch_mode: IniPatchMode::SectionScoped,
        default_eol: Eol::Crlf,
        hot_reload: true,
        game_closed_only: false,
        has_hotkeys: false,
        restart_only_keys: &[],
    },
    KnownConfigMeta {
        rel_path: "bin/plugins/DrivingOverhaul.ini",
        title: "Driving Overhaul",
        format: ModConfigFormat::Ini,
        patch_mode: IniPatchMode::Flat,
        default_eol: Eol::Crlf,
        hot_reload: false,
        game_closed_only: false,
        has_hotkeys: true,
        restart_only_keys: &[],
    },
    KnownConfigMeta {
        rel_path: "bin/plugins/GunEcho.ini",
        title: "GunEcho Acoustics",
        format: ModConfigFormat::Ini,
        patch_mode: IniPatchMode::SectionScoped,
        default_eol: Eol::Crlf,
        hot_reload: true,
        game_closed_only: false,
        has_hotkeys: false,
        restart_only_keys: &[],
    },
    KnownConfigMeta {
        rel_path: "bin/plugins/IncreasedStashBag.ini",
        title: "Increased Stash Bag",
        format: ModConfigFormat::Ini,
        patch_mode: IniPatchMode::SectionScoped,
        default_eol: Eol::Crlf,
        hot_reload: false,
        game_closed_only: false,
        has_hotkeys: false,
        restart_only_keys: &[],
    },
    KnownConfigMeta {
        rel_path: "bin/plugins/karma.ini",
        title: "Karma Control",
        format: ModConfigFormat::Ini,
        patch_mode: IniPatchMode::SectionScoped,
        default_eol: Eol::Crlf,
        hot_reload: true,
        game_closed_only: false,
        has_hotkeys: false,
        restart_only_keys: &[],
    },
    KnownConfigMeta {
        rel_path: "bin/plugins/NativeQuit.ini",
        title: "NativeQuit",
        format: ModConfigFormat::Ini,
        patch_mode: IniPatchMode::Flat,
        default_eol: Eol::Crlf,
        hot_reload: false,
        game_closed_only: false,
        has_hotkeys: false,
        restart_only_keys: &[],
    },
    KnownConfigMeta {
        rel_path: "bin/plugins/protagonist-swap.ini",
        title: "Mandy's ReLove (Protagonist Swap)",
        format: ModConfigFormat::Ini,
        patch_mode: IniPatchMode::Flat,
        default_eol: Eol::Crlf,
        hot_reload: true,
        game_closed_only: false,
        has_hotkeys: false,
        restart_only_keys: &[],
    },
    KnownConfigMeta {
        rel_path: "bin/plugins/WardrobeStudio.ini",
        title: "Wardrobe Studio",
        format: ModConfigFormat::Ini,
        patch_mode: IniPatchMode::SectionScoped,
        default_eol: Eol::Crlf,
        hot_reload: false,
        game_closed_only: false,
        has_hotkeys: true,
        restart_only_keys: &[],
    },
    KnownConfigMeta {
        rel_path: "bin/plugins/AutoIndicators/AutoIndicators.ini",
        title: "AutoIndicators",
        format: ModConfigFormat::Ini,
        patch_mode: IniPatchMode::SectionScoped,
        default_eol: Eol::Crlf,
        hot_reload: true,
        game_closed_only: false,
        has_hotkeys: false,
        restart_only_keys: &[],
    },
    KnownConfigMeta {
        rel_path: "bin/plugins/ImmersiveLights/ImmersiveLights.ini",
        title: "ImmersiveLights",
        format: ModConfigFormat::Ini,
        patch_mode: IniPatchMode::SectionScoped,
        default_eol: Eol::Crlf,
        hot_reload: true,
        game_closed_only: false,
        has_hotkeys: false,
        restart_only_keys: &[],
    },
    KnownConfigMeta {
        rel_path: "bin/plugins/Kerosene/settings.ini",
        title: "Kerosene Settings",
        format: ModConfigFormat::Ini,
        patch_mode: IniPatchMode::Flat,
        default_eol: Eol::Lf,
        hot_reload: false,
        game_closed_only: true,
        has_hotkeys: true,
        restart_only_keys: &[],
    },
    KnownConfigMeta {
        rel_path: "bin/plugins/trunk_outfits.txt",
        title: "Extended Trunk Outfits",
        format: ModConfigFormat::KvTxt,
        patch_mode: IniPatchMode::Flat,
        default_eol: Eol::Crlf,
        hot_reload: false,
        game_closed_only: false,
        has_hotkeys: false,
        restart_only_keys: &[],
    },
    KnownConfigMeta {
        rel_path: "bin/scripts/nofilter.luau",
        title: "No Filter (Inline Luau Settings)",
        format: ModConfigFormat::LuauSettings,
        patch_mode: IniPatchMode::Flat,
        default_eol: Eol::Lf,
        hot_reload: true,
        game_closed_only: false,
        has_hotkeys: true,
        restart_only_keys: &[],
    },
];

fn find_known_meta(rel_path: &str) -> Option<&'static KnownConfigMeta> {
    let norm = rel_path.replace('\\', "/");
    KNOWN_CONFIGS
        .iter()
        .find(|m| m.rel_path.eq_ignore_ascii_case(&norm))
}

fn resolve_config_target(paths: &LauncherPaths, rel_path: &str) -> ApiResult<(String, PathBuf)> {
    let norm = rel_path.replace('\\', "/").trim_start_matches('/').to_string();
    if norm.is_empty() || norm.contains("..") || norm.contains(':') {
        return Err(ApiError::validation(format!("Invalid config path `{rel_path}`")));
    }
    let abs = paths.root().join(norm.replace('/', "\\"));
    paths.assert_writable_launcher_target(&abs)?;
    Ok((norm, abs))
}

pub fn get_mod_config(ctx: &AppContext, rel_path: &str) -> ApiResult<Value> {
    let (norm, abs) = resolve_config_target(&ctx.paths, rel_path)?;
    let meta = find_known_meta(&norm);
    let exists = abs.is_file();
    let raw_bytes = if exists { std::fs::read(&abs)? } else { Vec::new() };
    let raw_text = if exists {
        read_text_sanitized(&abs).unwrap_or_default()
    } else {
        String::new()
    };

    let format = meta.map(|m| m.format).unwrap_or_else(|| {
        if norm.to_ascii_lowercase().ends_with(".luau") {
            ModConfigFormat::LuauSettings
        } else if norm.to_ascii_lowercase().ends_with(".json") {
            ModConfigFormat::Json
        } else if norm.to_ascii_lowercase().ends_with(".txt") {
            ModConfigFormat::KvTxt
        } else {
            ModConfigFormat::Ini
        }
    });

    let fields = match format {
        ModConfigFormat::LuauSettings => parse_nofilter_fields(&raw_text),
        ModConfigFormat::Ini | ModConfigFormat::KvTxt => {
            build_ini_fields(&norm, &raw_bytes, meta)
        }
        ModConfigFormat::Json => Vec::new(),
    };

    // Cross-domain DLSS Frame Gen <-> `vise.ini` `frame_gen_compat` check (#14/#15)
    let fg_compat_warning = if norm.eq_ignore_ascii_case("bin/vise.ini") {
        check_vise_fg_compat_warning(&ctx.paths, &raw_bytes)
    } else {
        None
    };

    Ok(json!({
        "path": norm,
        "title": meta.map(|m| m.title).unwrap_or_else(|| Path::new(&norm).file_name().and_then(|n| n.to_str()).unwrap_or("Config")),
        "exists": exists,
        "format": format,
        "hot_reload": meta.map(|m| m.hot_reload).unwrap_or(false),
        "game_closed_only": meta.map(|m| m.game_closed_only).unwrap_or(false),
        "has_hotkeys": meta.map(|m| m.has_hotkeys).unwrap_or(false),
        "restart_only_keys": meta.map(|m| m.restart_only_keys).unwrap_or(&[]),
        "fg_compat_warning": fg_compat_warning,
        "fields": fields,
        "entries": fields,
        "raw": raw_text,
        "raw_text": raw_text,
    }))
}

#[derive(Debug, Deserialize)]
pub struct SaveModConfigParams {
    pub path: String,
    #[serde(default)]
    pub updates: Option<Vec<ConfigUpdateOp>>,
    /// Alias sent by `ui/js/views/mods.js`: `{ "<key>": { "section": "...", "value": "..." } }` or `{ "<key>": "<value>" }`
    #[serde(default)]
    pub patch: Option<BTreeMap<String, Value>>,
    #[serde(default, alias = "raw")]
    pub raw_text: Option<String>,
    #[serde(default)]
    pub allow_live_reload: bool,
}

#[derive(Debug, Deserialize)]
pub struct ConfigUpdateOp {
    #[serde(default)]
    pub section: Option<String>,
    pub key: String,
    pub value: String,
}

pub fn save_mod_config(ctx: &AppContext, mut params: SaveModConfigParams) -> ApiResult<Value> {
    if params.updates.is_none() {
        if let Some(patch_map) = params.patch.take() {
            let mut converted = Vec::with_capacity(patch_map.len());
            for (key, val) in patch_map {
                if let Some(obj) = val.as_object() {
                    let section = obj
                        .get("section")
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.is_empty())
                        .map(|s| s.to_string());
                    let value = obj
                        .get("value")
                        .map(|v| match v {
                            Value::String(s) => s.clone(),
                            other => other.to_string(),
                        })
                        .unwrap_or_default();
                    converted.push(ConfigUpdateOp { section, key, value });
                } else {
                    let value = match val {
                        Value::String(s) => s,
                        other => other.to_string(),
                    };
                    converted.push(ConfigUpdateOp {
                        section: None,
                        key,
                        value,
                    });
                }
            }
            params.updates = Some(converted);
        }
    }

    let (norm, abs) = resolve_config_target(&ctx.paths, &params.path)?;
    let meta = find_known_meta(&norm);

    let is_hot_reloadable_file = meta.is_some_and(|m| m.hot_reload && !m.game_closed_only);

    // Strict live-reload enforcement (#21.6 & #23.4):
    // While game runs, reject with 423 LOCKED unless allow_live_reload == true AND target is
    // on our verified hot-reload allowlist AND no restart-only key is touched!
    let allow_live = is_hot_reloadable_file && params.allow_live_reload;
    if ctx.locks.is_game_running() {
        if !allow_live {
            return Err(ApiError::locked(format!(
                "Cannot edit `{norm}` while the game is running{}",
                if is_hot_reloadable_file {
                    " (enable Live Reload Opt-In to apply hot-reloadable changes)"
                } else {
                    " (restart-only / game-closed config)"
                }
            )));
        }
        if let Some(m) = meta {
            if !m.restart_only_keys.is_empty() {
                if params.raw_text.is_some() {
                    return Err(ApiError::locked(format!(
                        "Raw edits to `{norm}` are locked while running because it contains restart-only keys ({})",
                        m.restart_only_keys.join(", ")
                    )));
                }
                if let Some(ref ups) = params.updates {
                    for u in ups {
                        if m.restart_only_keys
                            .iter()
                            .any(|rk| rk.eq_ignore_ascii_case(&u.key))
                        {
                            return Err(ApiError::locked(format!(
                                "Key `{}` in `{norm}` requires a game restart and cannot be edited while running",
                                u.key
                            )));
                        }
                    }
                }
            }
        }
    }

    let policy = if is_hot_reloadable_file {
        WritePolicy::live_reloadable("mods_config", format!("edit_{norm}"), allow_live)
    } else {
        WritePolicy::strict("mods_config", format!("edit_{norm}"))
    };

    // Raw text mode
    if let Some(raw) = params.raw_text {
        if raw.contains('\0') {
            return Err(ApiError::validation("Config text must not contain NUL bytes"));
        }
        if norm.eq_ignore_ascii_case("bin/vise.ini") {
            validate_vise_ini_raw(&raw)?;
        }
        let outcome = atomic_write_bytes(ctx, &abs, raw.as_bytes(), &policy)?;
        return Ok(json!({
            "path": norm,
            "changed": outcome.changed,
            "backup_id": outcome.backup_id,
            "sha256": outcome.sha256,
        }));
    }

    let updates = params
        .updates
        .ok_or_else(|| ApiError::validation("Provide either `updates` or `raw_text`"))?;
    if updates.is_empty() {
        return Ok(json!({ "path": norm, "changed": false }));
    }

    // Domain-specific validation before write
    if norm.eq_ignore_ascii_case("bin/vise.ini") {
        validate_vise_ini_updates(&updates)?;
    } else if norm.eq_ignore_ascii_case("bin/ViceHook.ini") {
        validate_vicehook_updates(&updates)?;
    } else if norm.eq_ignore_ascii_case("bin/plugins/trunk_outfits.txt") {
        validate_trunk_outfits_updates(&updates)?;
    }

    let format = meta.map(|m| m.format).unwrap_or(ModConfigFormat::Ini);
    let outcome = match format {
        ModConfigFormat::LuauSettings => {
            let luau_updates: Vec<(String, String)> = updates
                .iter()
                .map(|u| {
                    let lit = format_nofilter_lua_value(&u.key, &u.value)?;
                    Ok((u.key.clone(), lit))
                })
                .collect::<ApiResult<Vec<_>>>()?;
            patch_luau_settings_file(ctx, &abs, &luau_updates, &policy)?
        }
        ModConfigFormat::Ini | ModConfigFormat::KvTxt => {
            let mode = meta.map(|m| m.patch_mode).unwrap_or(IniPatchMode::SectionScoped);
            let eol = meta.map(|m| m.default_eol).unwrap_or(Eol::Crlf);
            let ops: Vec<IniOp> = updates
                .iter()
                .map(|u| IniOp::set(u.section.as_deref(), u.key.clone(), u.value.clone()))
                .collect();
            patch_ini_file(ctx, &abs, mode, &ops, eol, &policy)?
        }
        ModConfigFormat::Json => {
            return Err(ApiError::validation("Use `raw_text` to save JSON config files"));
        }
    };

    Ok(json!({
        "path": norm,
        "changed": outcome.changed,
        "backup_id": outcome.backup_id,
        "sha256": outcome.sha256,
    }))
}

fn validate_vise_ini_updates(updates: &[ConfigUpdateOp]) -> ApiResult<()> {
    for u in updates {
        let key = u.key.to_ascii_lowercase();
        let val = u.value.trim();
        match key.as_str() {
            "tick_hz" => check_int_range(&key, val, 1, 240)?,
            "poll_interval_ms" => check_int_range(&key, val, 5, 1000)?,
            "overlay_init_delay_ms" => check_int_range(&key, val, 0, 120_000)?,
            "text_label_max_overrides" => check_int_range(&key, val, 1, 1024)?,
            "text_label_store_kib" => check_int_range(&key, val, 64, 1024)?,
            "max_scripts" => check_int_range(&key, val, 1, 256)?,
            "max_source_bytes" => check_int_range(&key, val, 4096, 1_048_576)?,
            "max_storage_bytes" => check_int_range(&key, val, 4096, 1_048_576)?,
            "max_memory_bytes" => check_int_range(&key, val, 8_388_608, 33_554_432)?,
            "game_tick" => {
                if !matches!(val.to_ascii_lowercase().as_str(), "frame" | "fixed") {
                    return Err(ApiError::validation("vise.ini `game_tick` must be `frame` or `fixed`"));
                }
            }
            "log_level" => {
                if !matches!(
                    val.to_ascii_lowercase().as_str(),
                    "trace" | "debug" | "info" | "warn" | "error"
                ) {
                    return Err(ApiError::validation(
                        "vise.ini `log_level` must be trace, debug, info, warn, or error",
                    ));
                }
            }
            "frame_gen_compat" => {
                if !matches!(
                    val.to_ascii_lowercase().as_str(),
                    "auto" | "automatic" | "safe" | "off"
                ) {
                    return Err(ApiError::validation(
                        "vise.ini `frame_gen_compat` must be auto, safe, or off",
                    ));
                }
            }
            "enable_overlay"
            | "enable_luau_watch"
            | "enable_plugin_watch"
            | "overlay_defer_until_ready"
            | "enable_save_blob"
            | "stop_game_watchdog"
            | "hide_cursor"
            | "auto_skip_intro"
            | "game_ui_phone"
            | "game_ui_text" => {
                if !matches!(val.to_ascii_lowercase().as_str(), "true" | "false" | "1" | "0") {
                    return Err(ApiError::validation(format!(
                        "vise.ini `{key}` must be true, false, 1, or 0"
                    )));
                }
            }
            "profiles_dir" | "plugins_dir" | "scripts_dir" => {
                if val.is_empty()
                    || val.starts_with('/')
                    || val.starts_with('\\')
                    || val.contains("..")
                    || val.contains(':')
                {
                    return Err(ApiError::validation(format!(
                        "vise.ini `{key}` must be a safe relative subdirectory"
                    )));
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn validate_vise_ini_raw(raw: &str) -> ApiResult<()> {
    let parsed = parse_ini(raw.as_bytes());
    let mut ops = Vec::new();
    for ((sec, k), v) in &parsed.sectioned {
        if sec == "tracer" || sec == "dev_bridge" {
            continue;
        }
        ops.push(ConfigUpdateOp {
            section: if sec.is_empty() { None } else { Some(sec.clone()) },
            key: k.clone(),
            value: v.clone(),
        });
    }
    validate_vise_ini_updates(&ops)
}

fn validate_vicehook_updates(updates: &[ConfigUpdateOp]) -> ApiResult<()> {
    for u in updates {
        let k = u.key.to_ascii_lowercase();
        if k == "reload_key" || k == "console_key" {
            let v = u.value.trim();
            let num: u32 = v.parse().map_err(|_| {
                ApiError::validation(format!(
                    "ViceHook.ini `{k}` MUST be a decimal Win32 VK integer (e.g. 145 for ScrollLock, 45 for Insert, 0 for off); got `{v}`"
                ))
            })?;
            if num > 255 {
                return Err(ApiError::validation(format!(
                    "ViceHook.ini `{k}` must be in 0..=255"
                )));
            }
        }
    }
    Ok(())
}

fn validate_trunk_outfits_updates(updates: &[ConfigUpdateOp]) -> ApiResult<()> {
    for u in updates {
        match u.key.to_ascii_lowercase().as_str() {
            "trunk_outfits" => check_int_range("trunk_outfits", u.value.trim(), 5, 200)?,
            "trunk_accessories" => check_int_range("trunk_accessories", u.value.trim(), 3, 30)?,
            _ => {}
        }
    }
    Ok(())
}

fn check_int_range(key: &str, val: &str, min: i64, max: i64) -> ApiResult<()> {
    let parsed: i64 = val.parse().map_err(|_| {
        ApiError::validation(format!("`{key}` expects an integer in [{min}, {max}] (got `{val}`)"))
    })?;
    if parsed < min || parsed > max {
        return Err(ApiError::validation(format!(
            "`{key}`={parsed} is out of range [{min}, {max}]"
        )));
    }
    Ok(())
}

fn format_nofilter_lua_value(key: &str, raw: &str) -> ApiResult<String> {
    let v = raw.trim();
    if key == "compare_key" {
        let unquoted = v.trim_matches('"').trim_matches('\'');
        if unquoted.contains('"') || unquoted.contains('\\') || unquoted.contains('\n') {
            return Err(ApiError::validation("Invalid compare_key string"));
        }
        return Ok(format!("\"{unquoted}\""));
    }
    if v.eq_ignore_ascii_case("true") {
        return Ok("true".to_string());
    }
    if v.eq_ignore_ascii_case("false") {
        return Ok("false".to_string());
    }
    let num: f64 = v.parse().map_err(|_| {
        ApiError::validation(format!(
            "nofilter `{key}` must be true, false, or a number in 0.0..=1.0 (got `{v}`)"
        ))
    })?;
    if !(0.0..=1.0).contains(&num) {
        return Err(ApiError::validation(format!(
            "nofilter `{key}` numeric strength must be in 0.0..=1.0"
        )));
    }
    Ok(v.to_string())
}

fn parse_nofilter_fields(raw_text: &str) -> Vec<ConfigFieldSchema> {
    let mut found: BTreeMap<String, String> = BTreeMap::new();
    let mut in_table = false;
    for line in raw_text.lines() {
        let code = line.split("--").next().unwrap_or(line).trim();
        if !in_table {
            if code.contains("local SETTINGS") && code.contains('{') {
                in_table = true;
            }
            continue;
        }
        if code.starts_with('}') {
            break;
        }
        if let Some((k, v)) = code.split_once('=') {
            let key = k.trim().to_string();
            let val = v.trim().trim_end_matches(',').trim().trim_matches('"').to_string();
            found.insert(key, val);
        }
    }

    let specs = [
        ("vignette", "Disable Vignette", "true = off, false = game default, or 0..1 strength", "string", "true"),
        ("colour_filter", "Disable Colour Filter", "Removes warm yellow/green tint (true/false/0..1)", "string", "true"),
        ("film_grain", "Disable Film Grain", "Removes film grain (true/false/0..1)", "string", "false"),
        ("lens_effects", "Disable Lens Effects", "Removes chromatic aberration & lens distortion (true/false/0..1)", "string", "false"),
        ("heat_haze", "Disable Heat Haze", "Removes hot road shimmer (true/false/0..1)", "string", "false"),
        ("compare_key", "Compare Hotkey", "Toggle key to preview stock game filters (empty = none)", "string", "F12"),
    ];

    specs
        .into_iter()
        .map(|(k, label, desc, kind, def)| ConfigFieldSchema {
            key: k.to_string(),
            section: None,
            label: label.to_string(),
            description: desc.to_string(),
            kind: kind.to_string(),
            value: found.get(k).cloned().unwrap_or_else(|| def.to_string()),
            default_value: Some(def.to_string()),
            min: None,
            max: None,
            options: None,
            hot_reload: true,
        })
        .collect()
}

fn build_ini_fields(
    norm: &str,
    raw_bytes: &[u8],
    meta: Option<&KnownConfigMeta>,
) -> Vec<ConfigFieldSchema> {
    let parsed = parse_ini(raw_bytes);

    if norm.eq_ignore_ascii_case("bin/vise.ini") {
        let get = |sec: &str, k: &str, def: &str| -> String {
            parsed
                .get_sectioned(sec, k)
                .or_else(|| parsed.get_flat(k))
                .unwrap_or(def)
                .to_string()
        };
        return vec![
            ConfigFieldSchema {
                key: "frame_gen_compat".into(),
                section: Some("vise".into()),
                label: "Frame Gen Compatibility".into(),
                description: "Keep `safe` when using DLSS/FSR Frame Generation (`off` disables FG).".into(),
                kind: "enum".into(),
                value: get("vise", "frame_gen_compat", "auto"),
                default_value: Some("safe".into()),
                min: None,
                max: None,
                options: Some(vec!["safe".into(), "auto".into(), "off".into()]),
                hot_reload: false,
            },
            ConfigFieldSchema {
                key: "enable_overlay".into(),
                section: Some("vise".into()),
                label: "Enable VISE Overlay".into(),
                description: "Enables VISE menu & ViceHook overlay rendering.".into(),
                kind: "bool".into(),
                value: get("vise", "enable_overlay", "true"),
                default_value: Some("true".into()),
                min: None,
                max: None,
                options: None,
                hot_reload: false,
            },
            ConfigFieldSchema {
                key: "enable_luau_watch".into(),
                section: Some("vise".into()),
                label: "Luau Live Watch".into(),
                description: "Automatically reloads modified .luau scripts while playing.".into(),
                kind: "bool".into(),
                value: get("vise", "enable_luau_watch", "true"),
                default_value: Some("true".into()),
                min: None,
                max: None,
                options: None,
                hot_reload: false,
            },
            ConfigFieldSchema {
                key: "tick_hz".into(),
                section: Some("vise".into()),
                label: "Tick Rate (Hz)".into(),
                description: "Script tick frequency when game_tick = fixed (1..240).".into(),
                kind: "int".into(),
                value: get("vise", "tick_hz", "60"),
                default_value: Some("60".into()),
                min: Some(1.0),
                max: Some(240.0),
                options: None,
                hot_reload: false,
            },
            ConfigFieldSchema {
                key: "game_tick".into(),
                section: Some("vise".into()),
                label: "Game Tick Mode".into(),
                description: "Run ticks once per frame or at fixed tick_hz.".into(),
                kind: "enum".into(),
                value: get("vise", "game_tick", "frame"),
                default_value: Some("frame".into()),
                min: None,
                max: None,
                options: Some(vec!["frame".into(), "fixed".into()]),
                hot_reload: false,
            },
            ConfigFieldSchema {
                key: "log_level".into(),
                section: Some("vise".into()),
                label: "Log Level".into(),
                description: "Verbosity of bin/vise.log.".into(),
                kind: "enum".into(),
                value: get("vise", "log_level", "info"),
                default_value: Some("info".into()),
                min: None,
                max: None,
                options: Some(vec!["trace".into(), "debug".into(), "info".into(), "warn".into(), "error".into()]),
                hot_reload: false,
            },
            ConfigFieldSchema {
                key: "hide_cursor".into(),
                section: Some("vise".into()),
                label: "Hide Cursor".into(),
                description: "Optional QoL: hide mouse cursor in-game.".into(),
                kind: "bool".into(),
                value: get("vise", "hide_cursor", "false"),
                default_value: Some("false".into()),
                min: None,
                max: None,
                options: None,
                hot_reload: false,
            },
            ConfigFieldSchema {
                key: "auto_skip_intro".into(),
                section: Some("vise".into()),
                label: "Auto-Skip Intro".into(),
                description: "Optional QoL: automatically skip intro logos.".into(),
                kind: "bool".into(),
                value: get("vise", "auto_skip_intro", "false"),
                default_value: Some("false".into()),
                min: None,
                max: None,
                options: None,
                hot_reload: false,
            },
            ConfigFieldSchema {
                key: "max_scripts".into(),
                section: Some("luau".into()),
                label: "Max Luau Scripts".into(),
                description: "Maximum simultaneous .luau scripts loaded from bin/scripts/ (1..256).".into(),
                kind: "int".into(),
                value: get("luau", "max_scripts", "64"),
                default_value: Some("64".into()),
                min: Some(1.0),
                max: Some(256.0),
                options: None,
                hot_reload: false,
            },
        ];
    }

    // Generic structured extraction from parsed INI preserving original section/key ordering
    let is_hot = meta.is_some_and(|m| m.hot_reload && !m.game_closed_only);
    let restart_only = meta.map(|m| m.restart_only_keys).unwrap_or(&[]);
    let mut fields = Vec::new();
    let text = String::from_utf8_lossy(raw_bytes);
    let mut cur_sec: Option<String> = None;

    for raw_line in text.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            let name = trimmed[1..trimmed.len() - 1].trim();
            if !name.is_empty() {
                cur_sec = Some(name.to_string());
            }
            continue;
        }
        let Some((lhs, rhs)) = raw_line.split_once('=') else {
            continue;
        };
        let key = lhs.trim();
        if key.is_empty() {
            continue;
        }
        let val = rhs
            .split(" ;")
            .next()
            .unwrap_or(rhs)
            .split(" #")
            .next()
            .unwrap_or(rhs)
            .trim();

        let key_hot = is_hot
            && !restart_only
                .iter()
                .any(|rk| rk.eq_ignore_ascii_case(key));

        let kind = if matches!(
            val.to_ascii_lowercase().as_str(),
            "true" | "false" | "on" | "off"
        ) {
            "enum"
        } else if val.parse::<i64>().is_ok() {
            "int"
        } else if val.parse::<f64>().is_ok() {
            "float"
        } else {
            "string"
        };
        let options = match val.to_ascii_lowercase().as_str() {
            "true" | "false" => Some(vec!["true".into(), "false".into()]),
            "on" | "off" => Some(vec!["on".into(), "off".into()]),
            _ => None,
        };

        fields.push(ConfigFieldSchema {
            key: key.to_string(),
            section: cur_sec.clone(),
            label: key.replace('_', " "),
            description: match &cur_sec {
                Some(s) => format!("[{s}] {key}"),
                None => key.to_string(),
            },
            kind: kind.to_string(),
            value: val.to_string(),
            default_value: None,
            min: None,
            max: None,
            options,
            hot_reload: key_hot,
        });
    }

    fields
}

fn check_vise_fg_compat_warning(paths: &LauncherPaths, vise_bytes: &[u8]) -> Option<String> {
    let parsed_vise = parse_ini(vise_bytes);
    let fg_compat = parsed_vise
        .get_sectioned("vise", "frame_gen_compat")
        .or_else(|| parsed_vise.get_flat("frame_gen_compat"))
        .unwrap_or("auto");
    if !fg_compat.eq_ignore_ascii_case("off") {
        return None;
    }
    let tier = paths.read_console_tier();
    let settings_bytes = std::fs::read(paths.settings_ini(tier)).ok()?;
    let parsed_settings = parse_ini(&settings_bytes);
    let fg = parsed_settings
        .get_flat("frame_generation")
        .unwrap_or("off");
    if !fg.eq_ignore_ascii_case("off") && !fg.eq_ignore_ascii_case("default") {
        return Some(format!(
            "DLSS Frame Generation is set to `{fg}` in settings.ini, but `frame_gen_compat = off` in vise.ini forces VISE's DX12 hook and turns Frame Generation OFF. Switch to `safe`."
        ));
    }
    None
}
