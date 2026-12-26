pub mod presets;
pub mod schema;

use crate::core::config_io::{
    WritePolicy, atomic_write_bytes, patch_ini_file, write_root_txt,
};
use crate::core::ini_patch::{Eol, IniOp, IniPatchMode, parse_ini};
use crate::core::paths::{ConsoleTier, LauncherPaths};
use crate::core::prefs;
use crate::ipc::dispatch::AppContext;
use crate::ipc::protocol::{ApiError, ApiResult};
use crate::services::graphics::schema::{
    DLSS_PRESET_CHOICES, NATIVE_16_9_RESOLUTIONS, RR_PRESET_CHOICES, SERIES_S_BOOTSTRAP_INI,
    SettingMeta, SettingPage, build_advanced_env_schema, build_settings_schema, find_setting,
    normalize_setting_value,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;

pub fn handle(op: &str, params: Value, ctx: &AppContext) -> ApiResult<Value> {
    match op {
        "get_schema" => handle_get_schema(),
        "get_state" => handle_get_state(params, ctx),
        "apply_changes" => handle_apply_changes(params, ctx),
        "list_presets" => presets::list_presets(params, ctx),
        "save_preset" => presets::save_preset(params, ctx),
        "apply_preset" => presets::apply_preset(params, ctx),
        "delete_preset" => presets::delete_preset(params, ctx),
        "reset_defaults" => handle_reset_defaults(params, ctx),
        other => Err(ApiError::not_found(format!(
            "Unknown graphics command: graphics:{other}"
        ))),
    }
}

fn handle_get_schema() -> ApiResult<Value> {
    let settings = build_settings_schema();
    let total_count = settings.len();
    let picture_count = settings
        .iter()
        .filter(|s| s.page == SettingPage::Picture)
        .count();
    let untested_count = settings
        .iter()
        .filter(|s| s.page == SettingPage::Untested)
        .count();
    let idle_count = settings.iter().filter(|s| s.idle).count();
    let dualsense_count = settings.iter().filter(|s| s.dualsense).count();
    let graphics_count = settings.iter().filter(|s| !s.idle && !s.dualsense).count();
    let advanced_env = build_advanced_env_schema();

    Ok(json!({
        "total_count": total_count,
        "picture_count": picture_count,
        "untested_count": untested_count,
        "active_count": total_count - idle_count,
        "graphics_count": graphics_count,
        "dualsense_count": dualsense_count,
        "idle_count": idle_count,
        "native_16_9_resolutions": NATIVE_16_9_RESOLUTIONS,
        "root_presets": {
            "dlss_preset": DLSS_PRESET_CHOICES,
            "rr_preset": RR_PRESET_CHOICES,
            "rays": ["y", "n"],
        },
        "settings": settings,
        "advanced_env": advanced_env,
    }))
}

fn handle_get_state(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    let tier = params
        .get("console")
        .and_then(|v| v.as_str())
        .and_then(ConsoleTier::from_str_opt)
        .unwrap_or_else(|| ctx.paths.read_console_tier());

    let schema = build_settings_schema();
    let ini_path = ctx.paths.settings_ini(tier);
    let exists = ini_path.is_file();
    let (values, raw_values) = read_console_settings_normalized(&ctx.paths, tier, &schema);

    let modified_count = schema
        .iter()
        .filter(|s| !s.idle && !s.dualsense)
        .filter(|s| {
            values
                .get(s.key)
                .map(|v| !v.eq_ignore_ascii_case("default"))
                .unwrap_or(false)
        })
        .count();

    let dlss_dir = ctx.paths.bin_dlss_dir();
    let sl_dir = ctx.paths.bin_streamline_dir();
    let dlss_dlls = json!({
        "dlss": dlss_dir.join("nvngx_dlss.dll").is_file(),
        "dlssd": dlss_dir.join("nvngx_dlssd.dll").is_file(),
        "streamline": sl_dir.join("sl.interposer.dll").is_file(),
        "dlssnr": dlss_dir.join("nvngx_dlssnr.dll").is_file(),
        "latewarp": dlss_dir.join("nvngx_latewarp.dll").is_file(),
    });

    let vise_fg_compat = read_vise_frame_gen_compat(&ctx.paths);
    let fg_active = values
        .get("frame_generation")
        .map(|v| !v.eq_ignore_ascii_case("off") && !v.eq_ignore_ascii_case("default"))
        .unwrap_or(false);
    let vise_fg_conflict =
        fg_active && vise_fg_compat.as_deref().is_some_and(|v| v.eq_ignore_ascii_case("off"));
    let ultrawide_conflicts =
        crate::services::mods::mod_configs::detect_hustler_ultrawide_conflicts(&ctx.paths);

    let lost_with = std::fs::read_to_string(ctx.paths.lost_with_txt(tier))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let mut crash_markers = Vec::new();
    let dlssnr_marker = ctx.paths.ngx_dlssnr_marker();
    if dlssnr_marker.is_file() {
        crash_markers.push(json!({
            "id": "dlssnr",
            "name": "hustler_dlssnr_ngxf18.marker",
            "path": dlssnr_marker.display().to_string(),
            "detail": "Auto-disables DLSS 5 Neural Rendering on next launch until cleared.",
        }));
    }
    let fw_marker = ctx.paths.ngx_framewarp_marker();
    if fw_marker.is_file() {
        crash_markers.push(json!({
            "id": "framewarp",
            "name": "hustler_framewarp_ngxf15.marker",
            "path": fw_marker.display().to_string(),
            "detail": "Auto-disables Reflex 2 Frame Warp on next launch until cleared.",
        }));
    }

    let launcher_prefs = prefs::load_prefs(&ctx.paths);
    let active_preset_id = presets::detect_active_preset_id(
        &values,
        &schema,
        &launcher_prefs.graphics_presets,
        tier,
        exists,
    );
    let dlss_preset = read_root_txt_clean(&ctx.paths.dlss_preset_txt(), "a");
    let rr_preset = read_root_txt_clean(&ctx.paths.rr_preset_txt(), "a");
    let rays = read_root_txt_clean(&ctx.paths.rays_txt(), "n");

    let mut env_locked = BTreeMap::new();
    for s in &schema {
        if let Some(env_var) = s.env_var {
            let locked_by_prefs = launcher_prefs
                .env_overrides
                .get(env_var)
                .is_some_and(|v| !v.trim().is_empty());
            let locked_by_process = std::env::var(env_var)
                .ok()
                .is_some_and(|v| !v.trim().is_empty());
            if locked_by_prefs || locked_by_process {
                env_locked.insert(s.key.to_string(), env_var.to_string());
            }
        }
    }

    Ok(json!({
        "console": tier.as_str(),
        "active_console": ctx.paths.read_console_tier().as_str(),
        "active_preset_id": active_preset_id,
        "settings_ini_path": ini_path.display().to_string(),
        "settings_ini_exists": exists,
        "values": values,
        "raw_values": raw_values,
        "modified_count": modified_count,
        "root_txt": {
            "console": ctx.paths.read_console_tier().as_str(),
            "rays": rays,
            "dlss_preset": dlss_preset,
            "rr_preset": rr_preset,
        },
        "dlss_dlls": dlss_dlls,
        "vise_frame_gen_compat": vise_fg_compat,
        "vise_fg_conflict": vise_fg_conflict,
        "ultrawide_conflicts": ultrawide_conflicts,
        "crash_markers": crash_markers,
        "lost_with": lost_with,
        "env_locked": env_locked,
        "env_overrides": launcher_prefs.env_overrides,
        "lock_larp_rr_env": launcher_prefs.lock_larp_rr_env,
        "game_running": ctx.locks.is_game_running(),
    }))
}

fn handle_apply_changes(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    let tier = params
        .get("console")
        .and_then(|v| v.as_str())
        .and_then(ConsoleTier::from_str_opt)
        .unwrap_or_else(|| ctx.paths.read_console_tier());

    let sync_rays_txt = params
        .get("sync_rays_txt")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);

    let mut patch_map = BTreeMap::new();
    let mut dlss_preset_opt: Option<String> = params
        .get("dlss_preset")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_ascii_lowercase());
    let mut rr_preset_opt: Option<String> = params
        .get("rr_preset")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_ascii_lowercase());

    if let Some(obj) = params.get("patch").and_then(|v| v.as_object()) {
        for (k, v) in obj {
            let val_str = match v {
                Value::String(s) => s.clone(),
                Value::Bool(b) => {
                    if *b {
                        "on".to_string()
                    } else {
                        "off".to_string()
                    }
                }
                Value::Number(n) => n.to_string(),
                _ => {
                    return Err(ApiError::validation(format!(
                        "Invalid value type for setting `{k}`"
                    )));
                }
            };
            if k.eq_ignore_ascii_case("dlss_preset") {
                dlss_preset_opt = Some(val_str.trim().to_ascii_lowercase());
            } else if k.eq_ignore_ascii_case("rr_preset") {
                rr_preset_opt = Some(val_str.trim().to_ascii_lowercase());
            } else if k.eq_ignore_ascii_case("rays") {
                let rr_val = match val_str.trim().to_ascii_lowercase().as_str() {
                    "y" | "yes" | "on" | "1" | "true" => "on",
                    "n" | "no" | "off" | "0" | "false" => "off",
                    other => {
                        return Err(ApiError::validation(format!(
                            "Invalid rays value `{other}` (expected y/n or on/off)"
                        )));
                    }
                };
                patch_map.insert("ray_reconstruction".to_string(), rr_val.to_string());
            } else {
                patch_map.insert(k.clone(), val_str);
            }
        }
    }

    if !patch_map.contains_key("ray_reconstruction") {
        if let Some(top_rays) = params.get("rays").and_then(|v| v.as_str()) {
            let rr_val = match top_rays.trim().to_ascii_lowercase().as_str() {
                "y" | "yes" | "on" | "1" | "true" => "on",
                "n" | "no" | "off" | "0" | "false" => "off",
                other => {
                    return Err(ApiError::validation(format!(
                        "Invalid rays value `{other}` (expected y/n or on/off)"
                    )));
                }
            };
            patch_map.insert("ray_reconstruction".to_string(), rr_val.to_string());
        }
    }

    let env_overrides_opt = params
        .get("env_overrides")
        .and_then(|v| v.as_object())
        .map(|obj| {
            let mut m = BTreeMap::new();
            for (k, v) in obj {
                if let Some(s) = v.as_str() {
                    let trimmed = s.trim();
                    if !trimmed.is_empty() {
                        m.insert(k.clone(), trimmed.to_string());
                    }
                }
            }
            m
        });

    let lock_larp_rr_opt = params.get("lock_larp_rr_env").and_then(|v| v.as_bool());

    apply_graphics_patch(
        ctx,
        tier,
        &patch_map,
        dlss_preset_opt.as_deref(),
        rr_preset_opt.as_deref(),
        sync_rays_txt,
        env_overrides_opt,
        lock_larp_rr_opt,
    )
}

fn handle_reset_defaults(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    let tier = params
        .get("console")
        .and_then(|v| v.as_str())
        .and_then(ConsoleTier::from_str_opt)
        .unwrap_or_else(|| ctx.paths.read_console_tier());

    let include_dualsense = params
        .get("include_dualsense")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    let key_filter: Option<Vec<String>> = params.get("keys").and_then(|v| v.as_array()).map(|arr| {
        arr.iter()
            .filter_map(|x| x.as_str().map(|s| s.to_ascii_lowercase()))
            .collect()
    });

    let schema = build_settings_schema();
    let mut patch = BTreeMap::new();
    for s in &schema {
        if s.idle {
            continue;
        }
        if s.dualsense && !include_dualsense {
            continue;
        }
        if let Some(ref only) = key_filter {
            if !only.iter().any(|k| k == s.key) {
                continue;
            }
        }
        let default_val = if tier == ConsoleTier::SeriesS && s.key == "resolution" {
            "1920x1080"
        } else {
            "default"
        };
        patch.insert(s.key.to_string(), default_val.to_string());
    }

    let reset_root = params
        .get("reset_root_presets")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    apply_graphics_patch(
        ctx,
        tier,
        &patch,
        if reset_root { Some("a") } else { None },
        if reset_root { Some("a") } else { None },
        true,
        None,
        None,
    )
}

/// Core validated writer shared by `apply_changes`, `apply_preset`, and `reset_defaults`.
/// - Enforces strict `423 LOCKED` when game is running.
/// - Validates every key against the 138-key schema and normalizes legacy `shadow_soft_shadows`.
/// - Bootstraps missing `data-series-s\7952987A\settings.ini` with `resolution = 1920x1080` (#18.4, #20.3).
/// - Patches `settings.ini` using `IniPatchMode::FlatWithSectionHints` (#21.1).
/// - Syncs `rays.txt` strictly from the active console's `ray_reconstruction` state (#20.1, #21.6).
#[allow(clippy::too_many_arguments)]
pub fn apply_graphics_patch(
    ctx: &AppContext,
    tier: ConsoleTier,
    patch: &BTreeMap<String, String>,
    dlss_preset: Option<&str>,
    rr_preset: Option<&str>,
    sync_rays_txt: bool,
    env_overrides: Option<BTreeMap<String, String>>,
    lock_larp_rr_env: Option<bool>,
) -> ApiResult<Value> {
    if ctx.locks.is_game_running() {
        return Err(ApiError::locked(
            "Cannot modify graphics settings while the game is running",
        ));
    }

    let schema = build_settings_schema();
    let mut ini_ops: Vec<IniOp> = Vec::new();
    let mut normalized_applied: BTreeMap<String, String> = BTreeMap::new();

    for (raw_key, raw_val) in patch {
        let meta = find_setting(&schema, raw_key).ok_or_else(|| {
            ApiError::validation(format!("Unknown settings.ini key: `{raw_key}`"))
        })?;
        if meta.idle {
            return Err(ApiError::validation(format!(
                "Setting `{}` is not active in this Hustler build and is preserved read-only",
                meta.key
            )));
        }
        let norm = normalize_setting_value(meta, raw_val).ok_or_else(|| {
            ApiError::validation(format!(
                "Invalid value `{raw_val}` for `{}` (valid: default, {})",
                meta.key,
                meta.choices.join(", ")
            ))
        })?;
        ini_ops.push(IniOp::set(Some(meta.section), meta.key, norm.clone()));
        normalized_applied.insert(meta.key.to_string(), norm);
    }

    if let Some(p) = dlss_preset {
        let low = p.trim().to_ascii_lowercase();
        if !DLSS_PRESET_CHOICES.contains(&low.as_str()) {
            return Err(ApiError::validation(format!(
                "Invalid dlss_preset `{p}` (expected one of: {})",
                DLSS_PRESET_CHOICES.join(", ")
            )));
        }
    }
    if let Some(p) = rr_preset {
        let low = p.trim().to_ascii_lowercase();
        if !RR_PRESET_CHOICES.contains(&low.as_str()) {
            return Err(ApiError::validation(format!(
                "Invalid rr_preset `{p}` (expected one of: {})",
                RR_PRESET_CHOICES.join(", ")
            )));
        }
    }

    let mut backups = Vec::new();
    let mut ini_changed = false;

    if !ini_ops.is_empty() {
        let ini_path = ctx.paths.settings_ini(tier);
        // Series S bootstrap (#18.4, #20.3): if editing Series S before first launch, seed
        // `resolution = 1920x1080` matching `PLAY.cmd:157-161` unless patch overrides resolution.
        if tier == ConsoleTier::SeriesS && !ini_path.is_file() {
            let boot_policy = WritePolicy::strict("graphics", "bootstrap_series_s_settings_ini");
            atomic_write_bytes(
                ctx,
                &ini_path,
                SERIES_S_BOOTSTRAP_INI.as_bytes(),
                &boot_policy,
            )?;
        }

        let policy = WritePolicy::strict(
            "graphics",
            format!("update_settings_{}", tier.as_str()),
        );
        let outcome = patch_ini_file(
            ctx,
            &ini_path,
            IniPatchMode::FlatWithSectionHints,
            &ini_ops,
            Eol::Lf,
            &policy,
        )?;
        ini_changed = outcome.changed;
        if let Some(bid) = outcome.backup_id {
            backups.push(bid);
        }
    }

    if let Some(p) = dlss_preset {
        let low = p.trim().to_ascii_lowercase();
        let out = write_root_txt(
            ctx,
            &ctx.paths.dlss_preset_txt(),
            &low,
            &WritePolicy::strict("graphics", "update_dlss_preset"),
        )?;
        if let Some(bid) = out.backup_id {
            backups.push(bid);
        }
    }

    if let Some(p) = rr_preset {
        let low = p.trim().to_ascii_lowercase();
        let out = write_root_txt(
            ctx,
            &ctx.paths.rr_preset_txt(),
            &low,
            &WritePolicy::strict("graphics", "update_rr_preset"),
        )?;
        if let Some(bid) = out.backup_id {
            backups.push(bid);
        }
    }

    // Sync global `rays.txt` strictly from the currently active launch console (#20.1, #21.6).
    let active_console = ctx.paths.read_console_tier();
    let mut rays_synced: Option<String> = None;
    if sync_rays_txt && tier == active_console {
        let synced = sync_rays_txt_from_console(ctx, tier)?;
        rays_synced = Some(synced);
    }

    if env_overrides.is_some() || lock_larp_rr_env.is_some() {
        let mut lp = prefs::load_prefs(&ctx.paths);
        if let Some(env_map) = env_overrides {
            // Validate every override key is a `LARP_*` or `SHADER_THREADS` identifier.
            for k in env_map.keys() {
                if !is_valid_env_key(k) {
                    return Err(ApiError::validation(format!(
                        "Invalid environment override key `{k}` (expected LARP_* or SHADER_THREADS)"
                    )));
                }
            }
            lp.env_overrides = env_map;
        }
        if let Some(lock_rr) = lock_larp_rr_env {
            lp.lock_larp_rr_env = lock_rr;
        }
        prefs::save_prefs(ctx, &lp)?;
    }

    Ok(json!({
        "console": tier.as_str(),
        "ini_changed": ini_changed,
        "applied": normalized_applied,
        "rays_synced": rays_synced,
        "backup_ids": backups,
    }))
}

/// Syncs `rays.txt` (`y` / `n`) from the specified console's `settings.ini` `ray_reconstruction`.
/// Never modifies the other console's `settings.ini`.
pub fn sync_rays_txt_from_console(ctx: &AppContext, tier: ConsoleTier) -> ApiResult<String> {
    let rr_on = read_effective_ray_reconstruction(&ctx.paths, tier);
    let letter = if rr_on { "y" } else { "n" };
    write_root_txt(
        ctx,
        &ctx.paths.rays_txt(),
        letter,
        &WritePolicy::strict("graphics", "sync_rays_txt"),
    )?;
    Ok(letter.to_string())
}

/// Returns `true` iff the given console's `settings.ini` has `ray_reconstruction = on`.
/// Default / missing / off -> `false` (matches `Target::RayReconstruction::layer_default() == "off"`).
pub fn read_effective_ray_reconstruction(paths: &LauncherPaths, tier: ConsoleTier) -> bool {
    let ini_path = paths.settings_ini(tier);
    let Ok(bytes) = std::fs::read(&ini_path) else {
        return false;
    };
    let parsed = parse_ini(&bytes);
    parsed
        .get_flat("ray_reconstruction")
        .map(|v| v.eq_ignore_ascii_case("on") || v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false)
}

/// Reads a console's `settings.ini` returning `(normalized_map, raw_map)` across all 138 keys.
/// Missing keys report `"default"` in `normalized_map`.
pub fn read_console_settings_normalized(
    paths: &LauncherPaths,
    tier: ConsoleTier,
    schema: &[SettingMeta],
) -> (BTreeMap<String, String>, BTreeMap<String, String>) {
    let mut normalized = BTreeMap::new();
    let mut raw = BTreeMap::new();
    let ini_path = paths.settings_ini(tier);

    let parsed = std::fs::read(&ini_path)
        .map(|b| parse_ini(&b))
        .unwrap_or_default();

    for meta in schema {
        if let Some(raw_val) = parsed.get_flat(meta.key) {
            raw.insert(meta.key.to_string(), raw_val.to_string());
            let norm = normalize_setting_value(meta, raw_val)
                .unwrap_or_else(|| raw_val.to_string());
            normalized.insert(meta.key.to_string(), norm);
        } else {
            normalized.insert(meta.key.to_string(), "default".to_string());
        }
    }

    (normalized, raw)
}

pub fn read_root_txt_clean(path: &Path, fallback: &str) -> String {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| s.lines().next().map(|l| l.trim().to_ascii_lowercase()))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| fallback.to_string())
}

pub fn read_vise_frame_gen_compat(paths: &LauncherPaths) -> Option<String> {
    let bytes = std::fs::read(paths.bin_vise_ini()).ok()?;
    let parsed = parse_ini(&bytes);
    parsed
        .get_sectioned("vise", "frame_gen_compat")
        .or_else(|| parsed.get_flat("frame_gen_compat"))
        .map(|s| s.to_string())
}

fn is_valid_env_key(k: &str) -> bool {
    (k.starts_with("LARP_") || k == "SHADER_THREADS")
        && k.bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn shadow_soft_shadows_flat_patch_avoids_section_shadowing() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("port");
        let ctx = AppContext::new_for_test(root.clone());
        let ini_path = ctx.paths.settings_ini(ConsoleTier::SeriesX);
        std::fs::create_dir_all(ini_path.parent().unwrap()).unwrap();
        std::fs::write(
            &ini_path,
            b"[picture]\nupscaler = dlss\nray_reconstruction = on\n\n[untested]\nshadow_soft_shadows = ultra\nbvh_quality = ultra+\n",
        )
        .unwrap();
        std::fs::write(ctx.paths.console_txt(), b"x\r\n").unwrap();

        // Read state normalizes legacy `ultra` -> `100%`
        let st = handle("get_state", json!({ "console": "x" }), &ctx).unwrap();
        assert_eq!(st["values"]["shadow_soft_shadows"], "100%");
        assert_eq!(st["raw_values"]["shadow_soft_shadows"], "ultra");

        // Update shadow_soft_shadows + insert a missing [picture] key `hdr_max_nits`
        let res = handle(
            "apply_changes",
            json!({
                "console": "x",
                "patch": {
                    "shadow_soft_shadows": "75%",
                    "hdr_max_nits": "1000",
                    "dlss_preset": "k",
                    "rr_preset": "f"
                },
                "sync_rays_txt": true
            }),
            &ctx,
        )
        .unwrap();
        assert_eq!(res["ini_changed"], true);
        assert_eq!(res["rays_synced"], "y");

        let disk = std::fs::read_to_string(&ini_path).unwrap();
        // Exactly ONE shadow_soft_shadows entry (replaced in-place under [untested], zero duplicate!)
        assert_eq!(disk.matches("shadow_soft_shadows").count(), 1);
        assert!(disk.contains("shadow_soft_shadows = 75%"));
        assert!(disk.contains("hdr_max_nits = 1000"));
        assert_eq!(std::fs::read_to_string(ctx.paths.dlss_preset_txt()).unwrap(), "k\r\n");
        assert_eq!(std::fs::read_to_string(ctx.paths.rr_preset_txt()).unwrap(), "f\r\n");
        assert_eq!(std::fs::read_to_string(ctx.paths.rays_txt()).unwrap(), "y\r\n");
    }

    #[test]
    fn series_s_bootstrap_preserves_1080p_and_does_not_overwrite_series_x_rays() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("port");
        let ctx = AppContext::new_for_test(root.clone());
        std::fs::create_dir_all(&root).unwrap();
        // Active console is Series X with RR ON
        std::fs::write(ctx.paths.console_txt(), b"x\r\n").unwrap();
        std::fs::write(ctx.paths.rays_txt(), b"y\r\n").unwrap();

        // Edit Series S BEFORE Series S settings.ini exists
        let s_ini = ctx.paths.settings_ini(ConsoleTier::SeriesS);
        assert!(!s_ini.exists());

        handle(
            "apply_changes",
            json!({
                "console": "s",
                "patch": { "frame_rate": "60", "ray_reconstruction": "off" },
                "sync_rays_txt": true
            }),
            &ctx,
        )
        .unwrap();

        let disk = std::fs::read_to_string(&s_ini).unwrap();
        assert!(disk.contains("resolution = 1920x1080"), "Series S bootstrap must keep 1920x1080: {disk}");
        assert!(disk.contains("frame_rate = 60"));
        // Active console is still X, so global rays.txt stays `y`!
        assert_eq!(std::fs::read_to_string(ctx.paths.rays_txt()).unwrap(), "y\r\n");
    }

    #[test]
    fn preset_save_apply_delete_and_idle_rejection_work() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("port");
        let ctx = AppContext::new_for_test(root.clone());
        let ini_path = ctx.paths.settings_ini(ConsoleTier::SeriesX);
        std::fs::create_dir_all(ini_path.parent().unwrap()).unwrap();
        std::fs::write(&ini_path, b"[picture]\nframe_rate = 120\nupscaler = dlss\n").unwrap();

        // Reject idle key mutation
        let err = handle(
            "apply_changes",
            json!({ "console": "x", "patch": { "frame_generator": "fsr" } }),
            &ctx,
        )
        .unwrap_err();
        assert_eq!(err.code, crate::ipc::protocol::ErrorCode::Validation);

        // Save preset -> mutate -> apply preset -> verify restored
        let saved = handle("save_preset", json!({ "name": "RTX Max", "console": "x" }), &ctx).unwrap();
        let pid = saved["id"].as_str().unwrap().to_string();

        handle(
            "apply_changes",
            json!({ "console": "x", "patch": { "frame_rate": "60" } }),
            &ctx,
        )
        .unwrap();
        assert_eq!(
            handle("get_state", json!({ "console": "x" }), &ctx).unwrap()["values"]["frame_rate"],
            "60"
        );

        handle("apply_preset", json!({ "preset_id": pid, "console": "x" }), &ctx).unwrap();
        assert_eq!(
            handle("get_state", json!({ "console": "x" }), &ctx).unwrap()["values"]["frame_rate"],
            "120"
        );

        handle("delete_preset", json!({ "preset_id": pid }), &ctx).unwrap();
        let listed = handle("list_presets", json!({ "console": "x" }), &ctx).unwrap();
        let arr = listed["presets"].as_array().unwrap();
        // 4 immutable built-in presets remain, 0 user presets
        assert_eq!(arr.len(), 4);
        assert!(arr.iter().all(|p| p["builtin"] == true));
        assert_eq!(listed["active_preset_id"], "custom");
    }

    #[test]
    fn builtin_hardware_presets_apply_detect_and_guard_deletion() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("port");
        let ctx = AppContext::new_for_test(root.clone());
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(ctx.paths.console_txt(), b"x\r\n").unwrap();

        // Initially clean Series X -> auto-detects builtin:series_x
        let st0 = handle("get_state", json!({ "console": "x" }), &ctx).unwrap();
        assert_eq!(st0["active_preset_id"], "builtin:series_x");

        // Uninitialized Series S -> auto-detects builtin:series_s
        let st_s0 = handle("get_state", json!({ "console": "s" }), &ctx).unwrap();
        assert_eq!(st_s0["active_preset_id"], "builtin:series_s");

        // Preserve an unrelated user env override before applying PS5 preset
        let mut lp = prefs::load_prefs(&ctx.paths);
        lp.env_overrides
            .insert("LARP_TILE_HEAP_MB".to_string(), "16384".to_string());
        prefs::save_prefs(&ctx, &lp).unwrap();

        // 1. Apply PS5 preset (with default apply_ps5_env = true)
        let ps5 = handle(
            "apply_preset",
            json!({ "id": "builtin:ps5", "console": "x", "apply_ps5_env": true }),
            &ctx,
        )
        .unwrap();
        assert_eq!(ps5["applied_preset_id"], "builtin:ps5");
        assert_eq!(ps5["applied_ps5_env"], true);
        assert_eq!(ps5["active_preset_id"], "builtin:ps5");
        assert_eq!(std::fs::read_to_string(ctx.paths.rays_txt()).unwrap(), "n\r\n");

        let st_ps5 = handle("get_state", json!({ "console": "x" }), &ctx).unwrap();
        assert_eq!(st_ps5["active_preset_id"], "builtin:ps5");
        assert_eq!(st_ps5["values"]["upscaler_mode"], "quality");
        assert_eq!(st_ps5["values"]["reflection_quality"], "high");
        assert_eq!(st_ps5["values"]["ray_reconstruction"], "off");
        assert_eq!(st_ps5["values"]["ds_speaker"], "pad");

        let lp_after_ps5 = prefs::load_prefs(&ctx.paths);
        assert_eq!(
            lp_after_ps5.env_overrides.get("LARP_PROMPTS").map(String::as_str),
            Some("playstation")
        );
        assert_eq!(
            lp_after_ps5.env_overrides.get("LARP_DUALSENSE").map(String::as_str),
            Some("1")
        );
        // Unrelated user override preserved!
        assert_eq!(
            lp_after_ps5
                .env_overrides
                .get("LARP_TILE_HEAP_MB")
                .map(String::as_str),
            Some("16384")
        );

        // 2. Apply PS5 Pro preset (with apply_ps5_env = false -> graphics applied, rays synced to y)
        let ps5_pro = handle(
            "apply_preset",
            json!({ "id": "builtin:ps5_pro", "console": "x", "apply_ps5_env": false }),
            &ctx,
        )
        .unwrap();
        assert_eq!(ps5_pro["applied_preset_id"], "builtin:ps5_pro");
        assert_eq!(ps5_pro["applied_ps5_env"], false);
        assert_eq!(ps5_pro["active_preset_id"], "builtin:ps5_pro");
        assert_eq!(std::fs::read_to_string(ctx.paths.rays_txt()).unwrap(), "y\r\n");

        let st_pro = handle("get_state", json!({ "console": "x" }), &ctx).unwrap();
        assert_eq!(st_pro["active_preset_id"], "builtin:ps5_pro");
        assert_eq!(st_pro["values"]["upscaler_mode"], "ultra quality");
        assert_eq!(st_pro["values"]["ray_reconstruction"], "on");
        assert_eq!(st_pro["values"]["bvh_quality"], "ultra");
        assert_eq!(st_pro["values"]["draw_scale"], "125%");

        // 3. Diverging even one graphics key auto-detects "custom"
        handle(
            "apply_changes",
            json!({ "console": "x", "patch": { "frame_rate": "120" } }),
            &ctx,
        )
        .unwrap();
        let st_custom = handle("get_state", json!({ "console": "x" }), &ctx).unwrap();
        assert_eq!(st_custom["active_preset_id"], "custom");
        let listed_custom = handle("list_presets", json!({ "console": "x" }), &ctx).unwrap();
        assert_eq!(listed_custom["active_preset_id"], "custom");

        // 4. Apply Series S & Series X built-ins cleanly
        handle(
            "apply_preset",
            json!({ "id": "builtin:series_s", "console": "x" }),
            &ctx,
        )
        .unwrap();
        assert_eq!(
            handle("get_state", json!({ "console": "x" }), &ctx).unwrap()["active_preset_id"],
            "builtin:series_s"
        );
        handle(
            "apply_preset",
            json!({ "id": "builtin:series_x", "console": "x" }),
            &ctx,
        )
        .unwrap();
        assert_eq!(
            handle("get_state", json!({ "console": "x" }), &ctx).unwrap()["active_preset_id"],
            "builtin:series_x"
        );

        // 5. Built-in presets are immutable and cannot be deleted
        for bid in ["builtin:series_s", "builtin:series_x", "builtin:ps5", "builtin:ps5_pro"] {
            let err = handle("delete_preset", json!({ "id": bid }), &ctx).unwrap_err();
            assert_eq!(err.code, crate::ipc::protocol::ErrorCode::Validation);
        }
    }

    #[test]
    fn ultrawide_custom_resolution_hud_scale_safezone_and_fov_roundtrip() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("port");
        let ctx = AppContext::new_for_test(root.clone());
        std::fs::create_dir_all(root.join("bin").join("mods")).unwrap();
        std::fs::write(ctx.paths.console_txt(), b"x\r\n").unwrap();
        // Plant fake conflicting third-party ultrawide DLLs inside temp port dir
        std::fs::write(root.join("bin").join("dxgi.dll"), b"stub").unwrap();
        std::fs::write(root.join("bin").join("mods").join("HUD169.dll"), b"stub").unwrap();

        let applied = handle(
            "apply_changes",
            json!({
                "console": "x",
                "patch": {
                    "resolution": "3840x1200",
                    "hud_scale": "0.85",
                    "safezone_min_x": "0.50",
                    "safezone_min_y": "0.75",
                    "fov_scale": "1.15",
                    "loading_art": "fill"
                },
                "sync_rays_txt": true
            }),
            &ctx,
        )
        .unwrap();
        assert_eq!(applied["ini_changed"], true);

        let st = handle("get_state", json!({ "console": "x" }), &ctx).unwrap();
        assert_eq!(st["values"]["resolution"], "3840x1200");
        assert_eq!(st["values"]["hud_scale"], "0.85");
        assert_eq!(st["values"]["safezone_min_x"], "0.50");
        assert_eq!(st["values"]["safezone_min_y"], "0.75");
        assert_eq!(st["values"]["fov_scale"], "1.15");
        assert_eq!(st["values"]["loading_art"], "fill");
        let conflicts = st["ultrawide_conflicts"].as_array().unwrap();
        assert_eq!(conflicts.len(), 2);

        let disk = std::fs::read_to_string(ctx.paths.settings_ini(ConsoleTier::SeriesX)).unwrap();
        assert!(disk.contains("resolution = 3840x1200"));
        assert!(disk.contains("hud_scale = 0.85"));
        assert!(disk.contains("safezone_min_x = 0.50"));
        assert!(disk.contains("safezone_min_y = 0.75"));
        assert!(disk.contains("fov_scale = 1.15"));
        assert!(disk.contains("loading_art = fill"));

        // Out-of-envelope values are rejected cleanly
        for (k, bad_v) in [
            ("resolution", "7680x2160"),
            ("resolution", "320x200"),
            ("hud_scale", "0.50"),
            ("hud_scale", "2.50"),
            ("safezone_min_x", "0.99"),
            ("safezone_min_y", "0.05"),
            ("fov_scale", "2.50"),
            ("loading_art", "stretch"),
        ] {
            let err = handle(
                "apply_changes",
                json!({ "console": "x", "patch": { k: bad_v } }),
                &ctx,
            )
            .unwrap_err();
            assert_eq!(
                err.code,
                crate::ipc::protocol::ErrorCode::Validation,
                "Expected validation error for {k}={bad_v}"
            );
        }
    }
}
