use crate::core::paths::{ConsoleTier, LauncherPaths};
use crate::core::prefs::{self, SavedGraphicsPreset};
use crate::ipc::dispatch::AppContext;
use crate::ipc::protocol::{ApiError, ApiResult};
use crate::services::graphics::schema::{
    SettingMeta, build_settings_schema, find_setting, normalize_setting_value,
};
use crate::services::graphics::{
    apply_graphics_patch, read_console_settings_normalized, read_root_txt_clean,
};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub const BUILTIN_SERIES_S_ID: &str = "builtin:series_s";
pub const BUILTIN_SERIES_X_ID: &str = "builtin:series_x";
pub const BUILTIN_PS5_ID: &str = "builtin:ps5";
pub const BUILTIN_PS5_PRO_ID: &str = "builtin:ps5_pro";
pub const CUSTOM_PRESET_ID: &str = "custom";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BuiltinPresetSpec {
    pub id: String,
    pub name: String,
    pub tagline: String,
    pub builtin: bool,
    pub console: ConsoleTier,
    pub settings: BTreeMap<String, String>,
    pub rays_txt: String,
    pub env_overrides: BTreeMap<String, String>,
}

fn ps5_dualsense_settings() -> [(&'static str, &'static str); 4] {
    [
        ("ds_speed_limiter", "on"),
        ("ds_haptics_gain", "0 dB"),
        ("ds_speaker", "pad"),
        ("ds_police_radio", "on"),
    ]
}

fn ps5_env_overrides() -> BTreeMap<String, String> {
    BTreeMap::from([
        ("LARP_PROMPTS".to_string(), "playstation".to_string()),
        ("LARP_DUALSENSE".to_string(), "1".to_string()),
        ("LARP_DS_TRIGGERS".to_string(), "auto".to_string()),
        ("LARP_DS_HAPTICS".to_string(), "1".to_string()),
        ("LARP_DS_TOUCHPAD".to_string(), "on".to_string()),
    ])
}

/// Returns the 4 immutable built-in hardware presets:
/// `builtin:series_s`, `builtin:series_x`, `builtin:ps5`, and `builtin:ps5_pro`.
pub fn builtin_presets() -> Vec<BuiltinPresetSpec> {
    let series_s_settings =
        BTreeMap::from([("resolution".to_string(), "1920x1080".to_string())]);

    let series_x_settings = BTreeMap::new();

    let mut ps5_settings = BTreeMap::from([
        ("upscaler".to_string(), "dlss".to_string()),
        ("upscaler_mode".to_string(), "quality".to_string()),
        ("frame_rate".to_string(), "60".to_string()),
        ("ray_reconstruction".to_string(), "off".to_string()),
        ("depth_of_field".to_string(), "off".to_string()),
        ("reflection_quality".to_string(), "high".to_string()),
        ("global_illumination_quality".to_string(), "high".to_string()),
        ("bvh_quality".to_string(), "high".to_string()),
        ("directional_shadow_quality".to_string(), "high".to_string()),
        ("local_shadow_quality".to_string(), "high".to_string()),
        ("volumetrics_quality".to_string(), "high".to_string()),
        (
            "volumetrics_lighting_quality".to_string(),
            "high".to_string(),
        ),
        ("water_quality".to_string(), "high".to_string()),
        ("hair_simulation_quality".to_string(), "high".to_string()),
        ("tree_quality".to_string(), "high".to_string()),
        ("lighting_quality".to_string(), "high".to_string()),
        ("draw_scale".to_string(), "100%".to_string()),
        ("crowd_density".to_string(), "100%".to_string()),
        ("traffic_density".to_string(), "100%".to_string()),
    ]);
    for (k, v) in ps5_dualsense_settings() {
        ps5_settings.insert(k.to_string(), v.to_string());
    }

    let mut ps5_pro_settings = BTreeMap::from([
        ("upscaler".to_string(), "dlss".to_string()),
        ("upscaler_mode".to_string(), "ultra quality".to_string()),
        ("ray_reconstruction".to_string(), "on".to_string()),
        ("frame_rate".to_string(), "60".to_string()),
        ("depth_of_field".to_string(), "off".to_string()),
        ("reflection_quality".to_string(), "ultra".to_string()),
        ("global_illumination_quality".to_string(), "ultra".to_string()),
        ("bvh_quality".to_string(), "ultra".to_string()),
        ("directional_shadow_quality".to_string(), "ultra".to_string()),
        ("local_shadow_quality".to_string(), "ultra".to_string()),
        ("volumetrics_quality".to_string(), "ultra".to_string()),
        (
            "volumetrics_lighting_quality".to_string(),
            "ultra".to_string(),
        ),
        ("water_quality".to_string(), "ultra".to_string()),
        ("hair_simulation_quality".to_string(), "ultra".to_string()),
        ("tree_quality".to_string(), "ultra".to_string()),
        ("lighting_quality".to_string(), "ultra".to_string()),
        ("draw_scale".to_string(), "125%".to_string()),
        ("crowd_density".to_string(), "125%".to_string()),
        ("traffic_density".to_string(), "125%".to_string()),
    ]);
    for (k, v) in ps5_dualsense_settings() {
        ps5_pro_settings.insert(k.to_string(), v.to_string());
    }

    vec![
        BuiltinPresetSpec {
            id: BUILTIN_SERIES_S_ID.to_string(),
            name: "Xbox Series S".to_string(),
            tagline: "Lighter 1080p console defaults (1920x1080, engine baseline)".to_string(),
            builtin: true,
            console: ConsoleTier::SeriesS,
            settings: series_s_settings,
            rays_txt: "n".to_string(),
            env_overrides: BTreeMap::new(),
        },
        BuiltinPresetSpec {
            id: BUILTIN_SERIES_X_ID.to_string(),
            name: "Xbox Series X".to_string(),
            tagline: "Full native Series X defaults across all graphics settings".to_string(),
            builtin: true,
            console: ConsoleTier::SeriesX,
            settings: series_x_settings,
            rays_txt: "n".to_string(),
            env_overrides: BTreeMap::new(),
        },
        BuiltinPresetSpec {
            id: BUILTIN_PS5_ID.to_string(),
            name: "PS5".to_string(),
            tagline: "PlayStation 5 balanced 60 FPS High target + DualSense & PS prompts"
                .to_string(),
            builtin: true,
            console: ConsoleTier::SeriesX,
            settings: ps5_settings,
            rays_txt: "n".to_string(),
            env_overrides: ps5_env_overrides(),
        },
        BuiltinPresetSpec {
            id: BUILTIN_PS5_PRO_ID.to_string(),
            name: "PS5 Pro".to_string(),
            tagline: "PlayStation 5 Pro Ultra RT + Ray Reconstruction + 125% world & DualSense"
                .to_string(),
            builtin: true,
            console: ConsoleTier::SeriesX,
            settings: ps5_pro_settings,
            rays_txt: "y".to_string(),
            env_overrides: ps5_env_overrides(),
        },
    ]
}

pub fn find_builtin_preset(raw_id: &str) -> Option<BuiltinPresetSpec> {
    let low = raw_id.trim().to_ascii_lowercase();
    let canonical = match low.as_str() {
        "builtin:series_s" | "series_s" | "series-s" | "xbox series s" => BUILTIN_SERIES_S_ID,
        "builtin:series_x" | "series_x" | "series-x" | "xbox series x" => BUILTIN_SERIES_X_ID,
        "builtin:ps5" | "ps5" | "playstation 5" => BUILTIN_PS5_ID,
        "builtin:ps5_pro" | "ps5_pro" | "ps5-pro" | "ps5 pro" | "playstation 5 pro" => {
            BUILTIN_PS5_PRO_ID
        }
        _ => return None,
    };
    builtin_presets().into_iter().find(|b| b.id == canonical)
}

pub fn is_builtin_preset_id(raw_id: &str) -> bool {
    let low = raw_id.trim().to_ascii_lowercase();
    low.starts_with("builtin:") || find_builtin_preset(&low).is_some()
}

/// Compares normalized on-disk graphics values against all 4 built-in presets and user presets.
/// Returns `"builtin:series_s" | "builtin:series_x" | "builtin:ps5" | "builtin:ps5_pro" | "<user_preset_id>" | "custom"`.
pub fn detect_active_preset_id(
    values: &BTreeMap<String, String>,
    schema: &[SettingMeta],
    user_presets: &[SavedGraphicsPreset],
    tier: ConsoleTier,
    ini_exists: bool,
) -> String {
    // Uninitialized Series S profile boots with 1080p Series S baseline until written.
    if tier == ConsoleTier::SeriesS && !ini_exists {
        return BUILTIN_SERIES_S_ID.to_string();
    }

    let matches_graphics_map = |preset_settings: &BTreeMap<String, String>| -> bool {
        for meta in schema {
            if meta.idle || meta.dualsense {
                continue;
            }
            let actual = values
                .get(meta.key)
                .map(String::as_str)
                .unwrap_or("default");
            let expected = preset_settings
                .get(meta.key)
                .map(String::as_str)
                .unwrap_or("default");
            if !actual.eq_ignore_ascii_case(expected) {
                return false;
            }
        }
        true
    };

    for b in builtin_presets() {
        if matches_graphics_map(&b.settings) {
            return b.id;
        }
    }

    for up in user_presets {
        if matches_graphics_map(&up.settings) {
            return up.id.clone();
        }
    }

    CUSTOM_PRESET_ID.to_string()
}

/// Convenience helper for preflight / handlers to detect the active preset for a console tier.
pub fn detect_active_preset_for_console(paths: &LauncherPaths, tier: ConsoleTier) -> String {
    let schema = build_settings_schema();
    let ini_exists = paths.settings_ini(tier).is_file();
    let (values, _) = read_console_settings_normalized(paths, tier, &schema);
    let lp = prefs::load_prefs(paths);
    detect_active_preset_id(&values, &schema, &lp.graphics_presets, tier, ini_exists)
}

pub fn list_presets(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    let tier = params
        .get("console")
        .and_then(|v| v.as_str())
        .and_then(ConsoleTier::from_str_opt)
        .unwrap_or_else(|| ctx.paths.read_console_tier());

    let p = prefs::load_prefs(&ctx.paths);
    let active_preset_id = detect_active_preset_for_console(&ctx.paths, tier);

    let mut all_presets: Vec<Value> = Vec::new();
    for b in builtin_presets() {
        all_presets.push(json!({
            "id": b.id,
            "name": b.name,
            "tagline": b.tagline,
            "builtin": true,
            "console": b.console.as_str(),
            "settings": b.settings,
            "rays_txt": b.rays_txt,
            "rays": b.rays_txt,
            "dlss_preset": Value::Null,
            "rr_preset": Value::Null,
            "env_overrides": b.env_overrides,
            "created_at_utc": Value::Null,
        }));
    }

    for up in &p.graphics_presets {
        let rays_txt = up
            .rays
            .clone()
            .unwrap_or_else(|| {
                if up
                    .settings
                    .get("ray_reconstruction")
                    .is_some_and(|v| v.eq_ignore_ascii_case("on"))
                {
                    "y".to_string()
                } else {
                    "n".to_string()
                }
            });
        all_presets.push(json!({
            "id": up.id,
            "name": up.name,
            "tagline": format!(
                "Custom {} snapshot ({} overrides)",
                up.console.display_name(),
                up.settings.len()
            ),
            "builtin": false,
            "console": up.console.as_str(),
            "settings": up.settings,
            "rays_txt": rays_txt,
            "rays": up.rays,
            "dlss_preset": up.dlss_preset,
            "rr_preset": up.rr_preset,
            "env_overrides": {},
            "created_at_utc": up.created_at_utc,
        }));
    }

    Ok(json!({
        "console": tier.as_str(),
        "active_preset_id": active_preset_id,
        "presets": all_presets,
    }))
}

pub fn save_preset(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    let name = params
        .get("name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ApiError::validation("Preset `name` is required"))?;

    if is_builtin_preset_id(name) {
        return Err(ApiError::validation(format!(
            "`{name}` is reserved for a built-in hardware preset — choose a different custom name"
        )));
    }

    let tier = params
        .get("console")
        .and_then(|v| v.as_str())
        .and_then(ConsoleTier::from_str_opt)
        .unwrap_or_else(|| ctx.paths.read_console_tier());

    let include_root = params
        .get("include_root_presets")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);

    let schema = build_settings_schema();
    let (norm_map, _) = read_console_settings_normalized(&ctx.paths, tier, &schema);

    // Keep only non-idle, non-dualsense graphics keys that are explicitly set (non-default)
    // OR allow caller to supply an explicit `settings` snapshot map.
    let mut settings_map = BTreeMap::new();
    if let Some(obj) = params.get("settings").and_then(|v| v.as_object()) {
        for (k, v) in obj {
            let Some(s_val) = v.as_str() else { continue };
            if let Some(meta) = find_setting(&schema, k) {
                if !meta.idle && !meta.dualsense {
                    if let Some(norm) = normalize_setting_value(meta, s_val) {
                        if !norm.eq_ignore_ascii_case("default") {
                            settings_map.insert(meta.key.to_string(), norm);
                        }
                    }
                }
            }
        }
    } else {
        for s in &schema {
            if s.idle || s.dualsense {
                continue;
            }
            if let Some(val) = norm_map.get(s.key) {
                if !val.eq_ignore_ascii_case("default") {
                    settings_map.insert(s.key.to_string(), val.clone());
                }
            }
        }
    }

    let mut p = prefs::load_prefs(&ctx.paths);
    let existing_id = params
        .get("preset_id")
        .or_else(|| params.get("id"))
        .and_then(|v| v.as_str())
        .filter(|id| !is_builtin_preset_id(id))
        .and_then(|id| {
            p.graphics_presets
                .iter()
                .find(|pr| pr.id == id)
                .map(|pr| pr.id.clone())
        })
        .or_else(|| {
            p.graphics_presets
                .iter()
                .find(|existing| existing.name.eq_ignore_ascii_case(name))
                .map(|pr| pr.id.clone())
        });

    let id = existing_id.unwrap_or_else(|| {
        let slug = sanitize_id(name);
        let ts_suffix = Utc::now().format("%Y%m%d%H%M%S");
        format!("preset-{slug}-{ts_suffix}")
    });

    let preset = SavedGraphicsPreset {
        id: id.clone(),
        name: name.to_string(),
        console: tier,
        created_at_utc: Utc::now().to_rfc3339(),
        settings: settings_map,
        rays: if include_root {
            Some(read_root_txt_clean(&ctx.paths.rays_txt(), "n"))
        } else {
            None
        },
        dlss_preset: if include_root {
            Some(read_root_txt_clean(&ctx.paths.dlss_preset_txt(), "a"))
        } else {
            None
        },
        rr_preset: if include_root {
            Some(read_root_txt_clean(&ctx.paths.rr_preset_txt(), "a"))
        } else {
            None
        },
    };

    // Replace existing preset with same id or case-insensitive name cleanly.
    p.graphics_presets
        .retain(|existing| existing.id != preset.id && !existing.name.eq_ignore_ascii_case(name));
    p.graphics_presets.push(preset.clone());
    prefs::save_prefs(ctx, &p)?;

    let mut val = serde_json::to_value(preset).map_err(|e| ApiError::internal(e.to_string()))?;
    if let Some(obj) = val.as_object_mut() {
        obj.insert("builtin".to_string(), json!(false));
    }
    Ok(val)
}

pub fn apply_preset(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    let preset_id = params
        .get("id")
        .or_else(|| params.get("preset_id"))
        .and_then(|v| v.as_str())
        .ok_or_else(|| ApiError::validation("Missing `id` / `preset_id`"))?;

    let tier = params
        .get("console")
        .and_then(|v| v.as_str())
        .and_then(ConsoleTier::from_str_opt)
        .unwrap_or_else(|| ctx.paths.read_console_tier());

    let schema = build_settings_schema();

    // 1. Built-in hardware presets (`builtin:series_s`, `builtin:series_x`, `builtin:ps5`, `builtin:ps5_pro`)
    if let Some(builtin) = find_builtin_preset(preset_id) {
        let apply_ps5_env = params
            .get("apply_ps5_env")
            .and_then(|v| v.as_bool())
            .unwrap_or(!builtin.env_overrides.is_empty());

        let mut patch = BTreeMap::new();
        for meta in &schema {
            if meta.idle {
                continue;
            }
            if meta.dualsense {
                if apply_ps5_env {
                    if let Some(v) = builtin.settings.get(meta.key) {
                        patch.insert(meta.key.to_string(), v.clone());
                    }
                }
                continue;
            }
            let target_val = builtin
                .settings
                .get(meta.key)
                .cloned()
                .unwrap_or_else(|| "default".to_string());
            patch.insert(meta.key.to_string(), target_val);
        }

        // Merge PlayStation env flags non-destructively into existing user env_overrides when enabled.
        let env_overrides_opt = if apply_ps5_env && !builtin.env_overrides.is_empty() {
            let mut merged = prefs::load_prefs(&ctx.paths).env_overrides;
            for (k, v) in &builtin.env_overrides {
                merged.insert(k.clone(), v.clone());
            }
            Some(merged)
        } else {
            None
        };

        let apply_res = apply_graphics_patch(
            ctx,
            tier,
            &patch,
            None,
            None,
            true,
            env_overrides_opt,
            None,
        )?;

        let active_after = detect_active_preset_for_console(&ctx.paths, tier);

        return Ok(json!({
            "applied_preset_id": builtin.id,
            "applied_preset_name": builtin.name,
            "builtin": true,
            "console": tier.as_str(),
            "applied_ps5_env": apply_ps5_env && !builtin.env_overrides.is_empty(),
            "active_preset_id": active_after,
            "result": apply_res,
        }));
    }

    // 2. User-saved custom presets
    let p = prefs::load_prefs(&ctx.paths);
    let preset = p
        .graphics_presets
        .iter()
        .find(|pr| pr.id == preset_id || pr.name.eq_ignore_ascii_case(preset_id))
        .cloned()
        .ok_or_else(|| ApiError::not_found(format!("Graphics preset `{preset_id}` not found")))?;

    let mut patch = BTreeMap::new();
    for meta in &schema {
        if meta.idle || meta.dualsense {
            continue;
        }
        let target_val = preset
            .settings
            .get(meta.key)
            .cloned()
            .unwrap_or_else(|| "default".to_string());
        patch.insert(meta.key.to_string(), target_val);
    }

    let apply_res = apply_graphics_patch(
        ctx,
        tier,
        &patch,
        preset.dlss_preset.as_deref(),
        preset.rr_preset.as_deref(),
        true,
        None,
        None,
    )?;

    let active_after = detect_active_preset_for_console(&ctx.paths, tier);

    Ok(json!({
        "applied_preset_id": preset.id,
        "applied_preset_name": preset.name,
        "builtin": false,
        "console": tier.as_str(),
        "applied_ps5_env": false,
        "active_preset_id": active_after,
        "result": apply_res,
    }))
}

pub fn delete_preset(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    let preset_id = params
        .get("id")
        .or_else(|| params.get("preset_id"))
        .and_then(|v| v.as_str())
        .ok_or_else(|| ApiError::validation("Missing `id` / `preset_id`"))?;

    if is_builtin_preset_id(preset_id) {
        return Err(ApiError::validation(format!(
            "Built-in hardware preset `{preset_id}` is immutable and cannot be deleted"
        )));
    }

    let mut p = prefs::load_prefs(&ctx.paths);
    let before = p.graphics_presets.len();
    p.graphics_presets.retain(|pr| pr.id != preset_id);
    if p.graphics_presets.len() == before {
        return Err(ApiError::not_found(format!(
            "Graphics preset `{preset_id}` not found"
        )));
    }
    prefs::save_prefs(ctx, &p)?;
    Ok(json!({ "deleted": preset_id }))
}

fn sanitize_id(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if (ch.is_whitespace() || ch == '-' || ch == '_') && !out.ends_with('-') {
            out.push('-');
        }
        if out.len() >= 24 {
            break;
        }
    }
    let trimmed = out.trim_matches('-');
    if trimmed.is_empty() {
        "custom".to_string()
    } else {
        trimmed.to_string()
    }
}
