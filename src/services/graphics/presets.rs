use crate::core::paths::ConsoleTier;
use crate::core::prefs::{self, SavedGraphicsPreset};
use crate::ipc::dispatch::AppContext;
use crate::ipc::protocol::{ApiError, ApiResult};
use crate::services::graphics::schema::{build_settings_schema, find_setting, normalize_setting_value};
use crate::services::graphics::{apply_graphics_patch, read_console_settings_normalized, read_root_txt_clean};
use chrono::Utc;
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub fn list_presets(ctx: &AppContext) -> ApiResult<Value> {
    let p = prefs::load_prefs(&ctx.paths);
    serde_json::to_value(&p.graphics_presets).map_err(|e| ApiError::internal(e.to_string()))
}

pub fn save_preset(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    let name = params
        .get("name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ApiError::validation("Preset `name` is required"))?;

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
                        settings_map.insert(meta.key.to_string(), norm);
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

    let slug = sanitize_id(name);
    let ts_suffix = Utc::now().format("%Y%m%d%H%M%S");
    let id = format!("preset-{slug}-{ts_suffix}");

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

    let mut p = prefs::load_prefs(&ctx.paths);
    // Replace any preset with the exact same name (case-insensitive) to avoid clutter.
    p.graphics_presets
        .retain(|existing| !existing.name.eq_ignore_ascii_case(name));
    p.graphics_presets.push(preset.clone());
    prefs::save_prefs(ctx, &p)?;

    serde_json::to_value(preset).map_err(|e| ApiError::internal(e.to_string()))
}

pub fn apply_preset(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    let preset_id = params
        .get("preset_id")
        .or_else(|| params.get("id"))
        .and_then(|v| v.as_str())
        .ok_or_else(|| ApiError::validation("Missing `preset_id`"))?;

    let p = prefs::load_prefs(&ctx.paths);
    let preset = p
        .graphics_presets
        .iter()
        .find(|pr| pr.id == preset_id || pr.name.eq_ignore_ascii_case(preset_id))
        .cloned()
        .ok_or_else(|| ApiError::not_found(format!("Graphics preset `{preset_id}` not found")))?;

    let tier = params
        .get("console")
        .and_then(|v| v.as_str())
        .and_then(ConsoleTier::from_str_opt)
        .unwrap_or_else(|| ctx.paths.read_console_tier());

    let schema = build_settings_schema();
    // Reset all non-idle, non-dualsense keys to default unless specified in preset so presets are deterministic.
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

    Ok(json!({
        "applied_preset_id": preset.id,
        "applied_preset_name": preset.name,
        "console": tier.as_str(),
        "result": apply_res,
    }))
}

pub fn delete_preset(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    let preset_id = params
        .get("preset_id")
        .or_else(|| params.get("id"))
        .and_then(|v| v.as_str())
        .ok_or_else(|| ApiError::validation("Missing `preset_id`"))?;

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
