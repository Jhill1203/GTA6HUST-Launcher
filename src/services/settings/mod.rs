pub mod discord_rpc;
pub mod finder;
pub mod updater;

use crate::core::config_io::{WritePolicy, atomic_write_bytes};
use crate::core::paths::normalize_path;
use crate::core::prefs::{self, normalize_portwatch_interval, normalize_ultrawide_layout_mode};
use crate::ipc::dispatch::AppContext;
use crate::ipc::protocol::{ApiError, ApiResult};
use crate::native_ui::theme;
use crate::services::launcher::preflight;
use crate::services::runners::resolve_active_runner;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// Top-level IPC router for the `settings:*` namespace.
pub fn handle(op: &str, params: Value, ctx: &AppContext) -> ApiResult<Value> {
    match op {
        "get_state" => handle_get_state(ctx),
        "list_themes" => handle_list_themes(ctx),
        "apply_theme" => handle_apply_theme(params, ctx),
        "import_theme_file" => handle_import_theme_file(params, ctx),
        "export_theme_template" => handle_export_theme_template(params, ctx),
        "delete_custom_theme" => handle_delete_custom_theme(params, ctx),
        "set_controller_nav" => handle_set_controller_nav(params, ctx),
        "set_discord_rpc" => handle_set_discord_rpc(params, ctx),
        "get_discord_status" => handle_get_discord_status(ctx),
        "check_launcher_update" => handle_check_launcher_update(params, ctx),
        "set_auto_update" => handle_set_auto_update(params, ctx),
        "apply_launcher_update" => updater::apply_launcher_update(params, ctx),
        "open_release_page" => updater::open_release_page(
            params.get("url").and_then(|v| v.as_str()),
        ),
        "set_game_paths" => handle_set_game_paths(params, ctx),
        "scan_for_game" => handle_scan_for_game(params, ctx),
        "set_portwatch_schedule" => handle_set_portwatch_schedule(params, ctx),
        "set_ultrawide_layout" => handle_set_ultrawide_layout(params, ctx),
        "get_accessibility" => crate::services::accessibility::handle_get_accessibility(ctx),
        "set_accessibility" => crate::services::accessibility::handle_set_accessibility(params, ctx),
        "reset_accessibility" => crate::services::accessibility::handle_reset_accessibility(ctx),
        other => Err(ApiError::not_found(format!(
            "Unknown settings command: settings:{other}"
        ))),
    }
}

fn handle_get_state(ctx: &AppContext) -> ApiResult<Value> {
    let p = prefs::load_prefs(&ctx.paths);
    let themes: Vec<theme::ThemeSummary> = theme::list_all_themes(&ctx.paths)
        .into_iter()
        .map(|t| t.summary)
        .collect();
    let active_theme_id = themes
        .iter()
        .find(|t| t.id.eq_ignore_ascii_case(&p.active_theme))
        .map(|t| t.id.clone())
        .unwrap_or_else(|| theme::DEFAULT_THEME_ID.to_string());

    let game_dir_opt = ctx.paths.read_game_dir();
    let (game_dir_str, has_game_exe, has_shaders_rpf, has_cover_art) = match &game_dir_opt {
        Some(dir) => (
            dir.display().to_string(),
            dir.join("game_scarlett_master.exe").is_file(),
            dir.join("shaders.rpf").is_file(),
            dir.join("xbs_splash.png").is_file() || dir.join("xbs_logo_480.png").is_file(),
        ),
        None => (String::new(), false, false, false),
    };

    let active_spec = resolve_active_runner(ctx).ok();
    let active_runner_name = active_spec
        .as_ref()
        .map(|s| s.runner_name.clone())
        .unwrap_or_else(|| "Hustler — Current Install".to_string());
    let active_executable = active_spec
        .as_ref()
        .map(|s| s.raw_executable.display().to_string())
        .unwrap_or_else(|| ctx.paths.bin_larp_exe().display().to_string());

    let scan_roots = finder::enumerate_local_scan_roots(ctx.paths.root());
    let discord_status = ctx.discord_rpc.status();
    let build = updater::build_info();
    let last_update = updater::last_cached_check();

    Ok(json!({
        "build_info": build,
        "prefs": {
            "active_theme": active_theme_id,
            "controller_nav_enabled": p.controller_nav_enabled,
            "discord_rpc_enabled": p.discord_rpc_enabled,
            "discord_client_id": p.discord_client_id,
            "auto_update_enabled": p.auto_update_enabled,
            "mod_online_update_checks": p.mod_online_update_checks,
            "custom_executable_override": p.custom_executable_override,
            "portwatch_enabled": p.portwatch_enabled,
            "portwatch_update_interval": p.portwatch_update_interval,
            "ultrawide_layout_mode": p.ultrawide_layout_mode,
        },
        "themes": themes,
        "themes_dir": ctx.paths.themes_dir().display().to_string(),
        "discord_status": discord_status,
        "last_update_check": last_update,
        "game_paths": {
            "game_dir": game_dir_str,
            "game_dir_ok": has_game_exe && has_shaders_rpf,
            "has_game_exe": has_game_exe,
            "has_shaders_rpf": has_shaders_rpf,
            "has_cover_art": has_cover_art,
            "active_runner_name": active_runner_name,
            "active_executable": active_executable,
            "custom_executable_override": p.custom_executable_override,
            "executable_override_exists": p
                .custom_executable_override
                .as_deref()
                .is_some_and(|s| Path::new(s).is_file()),
        },
        "scan_preview": {
            "roots": scan_roots,
            "max_depth": finder::MAX_SCAN_DEPTH,
            "skipped_dirs": finder::SKIPPED_SYSTEM_DIRS,
        },
        "game_running": ctx.locks.is_game_running(),
    }))
}

fn handle_list_themes(ctx: &AppContext) -> ApiResult<Value> {
    let p = prefs::load_prefs(&ctx.paths);
    let themes: Vec<theme::ThemeSummary> = theme::list_all_themes(&ctx.paths)
        .into_iter()
        .map(|t| t.summary)
        .collect();
    Ok(json!({
        "active_theme": p.active_theme,
        "themes_dir": ctx.paths.themes_dir().display().to_string(),
        "themes": themes,
    }))
}

fn handle_apply_theme(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    let theme_id = params
        .get("theme_id")
        .or_else(|| params.get("id"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ApiError::validation("Missing `theme_id`"))?;

    let loaded = theme::find_theme(&ctx.paths, theme_id)
        .ok_or_else(|| ApiError::not_found(format!("Theme not found: `{theme_id}`")))?;

    let mut p = prefs::load_prefs(&ctx.paths);
    p.active_theme = loaded.summary.id.clone();
    prefs::save_prefs(ctx, &p)?;

    // Update lock-free theme palette immediately so UI & DWM titlebar re-skin on next frame
    let applied = theme::activate_theme_by_id(&ctx.paths, &loaded.summary.id);
    ctx.emitter.emit(
        "theme_changed",
        json!({
            "theme_id": applied.summary.id,
            "theme": applied.summary,
        }),
    );

    Ok(json!({
        "active_theme": applied.summary.id,
        "theme": applied.summary,
    }))
}

fn handle_import_theme_file(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    let raw_path = params
        .get("path")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ApiError::validation("Missing theme file `path`"))?;
    let apply_now = params
        .get("apply")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);

    let src = PathBuf::from(raw_path);
    if !src.is_file() {
        return Err(ApiError::not_found(format!(
            "Theme JSON file not found: {}",
            src.display()
        )));
    }

    let loaded = theme::load_custom_theme_file(&src)?;
    let dest = ctx.paths.themes_dir().join(format!("{}.json", loaded.summary.id));

    let normalized_json = serde_json::to_vec_pretty(&theme::ThemeFileJson {
        schema: theme::THEME_SCHEMA_V1.to_string(),
        id: Some(loaded.summary.id.clone()),
        name: loaded.summary.name.clone(),
        author: loaded.summary.author.clone(),
        description: loaded.summary.description.clone(),
        dark_mode: loaded.palette.dark_mode,
        colors: loaded.palette.to_color_hex_map(),
    })
    .map_err(|e| ApiError::internal(e.to_string()))?;

    atomic_write_bytes(
        ctx,
        &dest,
        &normalized_json,
        &WritePolicy::internal_state("settings", "import_custom_theme"),
    )?;

    if apply_now {
        let mut p = prefs::load_prefs(&ctx.paths);
        p.active_theme = loaded.summary.id.clone();
        prefs::save_prefs(ctx, &p)?;
        let applied = theme::activate_theme_by_id(&ctx.paths, &loaded.summary.id);
        ctx.emitter.emit(
            "theme_changed",
            json!({
                "theme_id": applied.summary.id,
                "theme": applied.summary,
            }),
        );
    }

    let themes: Vec<theme::ThemeSummary> = theme::list_all_themes(&ctx.paths)
        .into_iter()
        .map(|t| t.summary)
        .collect();
    Ok(json!({
        "imported": loaded.summary,
        "saved_path": dest.display().to_string(),
        "applied": apply_now,
        "themes": themes,
    }))
}

fn handle_export_theme_template(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    let base_id = params
        .get("theme_id")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(theme::DEFAULT_THEME_ID);
    let base = theme::find_theme(&ctx.paths, base_id)
        .unwrap_or_else(|| theme::builtin_themes().remove(0));
    let json_text = theme::build_theme_template_json(&base)?;

    let use_dialog = params
        .get("pick_destination")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    let dest_path = if let Some(explicit) = params
        .get("dest_path")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let p = normalize_path(&PathBuf::from(explicit));
        ctx.paths.assert_not_inside_game_dir(&p)?;
        p
    } else if use_dialog {
        let default_name = format!("{}-template.json", theme::sanitize_theme_slug(&base.summary.id));
        let mut dlg = rfd::FileDialog::new()
            .set_title("Export Theme Template (.json)")
            .set_file_name(&default_name)
            .add_filter("GTA6HUST Theme JSON", &["json"]);
        if ctx.paths.themes_dir().is_dir() {
            dlg = dlg.set_directory(ctx.paths.themes_dir());
        }
        let Some(chosen) = dlg.save_file() else {
            return Ok(json!({ "cancelled": true }));
        };
        ctx.paths.assert_not_inside_game_dir(&chosen)?;
        chosen
    } else {
        let dir = ctx.paths.themes_dir();
        dir.join(format!(
            "{}-template.json",
            theme::sanitize_theme_slug(&base.summary.id)
        ))
    };

    if let Some(parent) = dest_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&dest_path, json_text.as_bytes())?;

    Ok(json!({
        "cancelled": false,
        "path": dest_path.display().to_string(),
        "base_theme_id": base.summary.id,
    }))
}

fn handle_delete_custom_theme(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    let theme_id = params
        .get("theme_id")
        .or_else(|| params.get("id"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ApiError::validation("Missing `theme_id`"))?;

    if theme::is_builtin_theme_id(theme_id) {
        return Err(ApiError::validation(
            "Built-in themes cannot be deleted.",
        ));
    }

    let found = theme::find_theme(&ctx.paths, theme_id)
        .ok_or_else(|| ApiError::not_found(format!("Custom theme not found: `{theme_id}`")))?;
    let Some(ref src) = found.summary.source_path else {
        return Err(ApiError::validation("Theme has no deletable file path."));
    };
    let target = PathBuf::from(src);
    ctx.paths.assert_writable_launcher_target(&target)?;
    if target.is_file() {
        std::fs::remove_file(&target)?;
    }

    let mut p = prefs::load_prefs(&ctx.paths);
    let mut reset_to_default = false;
    if p.active_theme.eq_ignore_ascii_case(theme_id) {
        p.active_theme = theme::DEFAULT_THEME_ID.to_string();
        prefs::save_prefs(ctx, &p)?;
        let applied = theme::activate_theme_by_id(&ctx.paths, theme::DEFAULT_THEME_ID);
        ctx.emitter.emit(
            "theme_changed",
            json!({
                "theme_id": applied.summary.id,
                "theme": applied.summary,
            }),
        );
        reset_to_default = true;
    }

    let themes: Vec<theme::ThemeSummary> = theme::list_all_themes(&ctx.paths)
        .into_iter()
        .map(|t| t.summary)
        .collect();
    Ok(json!({
        "deleted_id": theme_id,
        "reset_to_default": reset_to_default,
        "active_theme": p.active_theme,
        "themes": themes,
    }))
}

fn handle_set_controller_nav(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    let enabled = params
        .get("enabled")
        .and_then(|v| v.as_bool())
        .ok_or_else(|| ApiError::validation("Missing boolean `enabled`"))?;

    let mut p = prefs::load_prefs(&ctx.paths);
    p.controller_nav_enabled = enabled;
    prefs::save_prefs(ctx, &p)?;

    Ok(json!({ "controller_nav_enabled": enabled }))
}

fn handle_set_discord_rpc(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    let mut p = prefs::load_prefs(&ctx.paths);
    let enabled = params
        .get("enabled")
        .and_then(|v| v.as_bool())
        .unwrap_or(p.discord_rpc_enabled);
    if let Some(cid) = params.get("client_id").and_then(|v| v.as_str()) {
        // Validate non-empty client IDs immediately before saving
        let trimmed = cid.trim();
        if !trimmed.is_empty() {
            discord_rpc::validate_client_id(trimmed)?;
        }
        p.discord_client_id = trimmed.to_string();
    }
    p.discord_rpc_enabled = enabled;
    prefs::save_prefs(ctx, &p)?;

    let status = ctx
        .discord_rpc
        .configure(p.discord_rpc_enabled, &p.discord_client_id, &ctx.emitter)?;

    Ok(json!({
        "discord_rpc_enabled": p.discord_rpc_enabled,
        "discord_client_id": p.discord_client_id,
        "status": status,
    }))
}

fn handle_get_discord_status(ctx: &AppContext) -> ApiResult<Value> {
    let status = ctx.discord_rpc.status();
    Ok(serde_json::to_value(status).map_err(|e| ApiError::internal(e.to_string()))?)
}

fn handle_check_launcher_update(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    let manual = params
        .get("manual")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let check = updater::check_launcher_update(ctx, manual)?;
    Ok(serde_json::to_value(check).map_err(|e| ApiError::internal(e.to_string()))?)
}

fn handle_set_auto_update(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    let enabled = params
        .get("enabled")
        .and_then(|v| v.as_bool())
        .ok_or_else(|| ApiError::validation("Missing boolean `enabled`"))?;

    let mut p = prefs::load_prefs(&ctx.paths);
    p.auto_update_enabled = enabled;
    prefs::save_prefs(ctx, &p)?;

    Ok(json!({ "auto_update_enabled": enabled }))
}

fn handle_set_game_paths(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    if ctx.locks.is_game_running() {
        return Err(ApiError::locked(
            "Cannot modify game folder or executable override while the game is running.",
        ));
    }

    let mut game_dir_updated = false;
    if let Some(raw_gd) = params.get("game_dir").and_then(|v| v.as_str()) {
        let trimmed = raw_gd.trim();
        if !trimmed.is_empty() {
            preflight::set_game_dir(json!({ "path": trimmed }), ctx)?;
            game_dir_updated = true;
        }
    }

    let mut p = prefs::load_prefs(&ctx.paths);
    let mut exe_updated = false;
    if params
        .get("reset_executable_override")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
    {
        p.custom_executable_override = None;
        prefs::save_prefs(ctx, &p)?;
        exe_updated = true;
    } else if let Some(ov_val) = params.get("executable_override") {
        if ov_val.is_null() {
            p.custom_executable_override = None;
            prefs::save_prefs(ctx, &p)?;
            exe_updated = true;
        } else if let Some(raw_exe) = ov_val.as_str() {
            let trimmed = raw_exe.trim();
            if trimmed.is_empty() {
                p.custom_executable_override = None;
            } else {
                let validated = finder::validate_custom_executable_override(ctx, trimmed)?;
                p.custom_executable_override = Some(validated.display().to_string());
            }
            prefs::save_prefs(ctx, &p)?;
            exe_updated = true;
        }
    }

    let state = handle_get_state(ctx)?;
    Ok(json!({
        "game_dir_updated": game_dir_updated,
        "executable_override_updated": exe_updated,
        "game_paths": state["game_paths"],
    }))
}

fn handle_scan_for_game(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    // HARD PERMISSION GATE: ZERO disk I/O occurs unless `permission_granted` is explicitly `true`.
    let granted = params
        .get("permission_granted")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if !granted {
        return Err(ApiError::validation(
            "Explicit user permission (`permission_granted: true`) is required before scanning local drives.",
        ));
    }

    let roots: Vec<PathBuf> = if let Some(arr) = params.get("roots").and_then(|v| v.as_array()) {
        arr.iter()
            .filter_map(|v| v.as_str().map(PathBuf::from))
            .collect()
    } else {
        finder::enumerate_local_scan_roots(ctx.paths.root())
            .into_iter()
            .map(|r| PathBuf::from(r.path))
            .collect()
    };

    let current_game_dir = ctx.paths.read_game_dir();
    let active_exe = resolve_active_runner(ctx).ok().map(|s| s.raw_executable);
    let p = prefs::load_prefs(&ctx.paths);
    let current_override = p.custom_executable_override.as_deref().map(PathBuf::from);

    let result = finder::scan_roots_read_only(
        &roots,
        current_game_dir.as_deref(),
        active_exe.as_deref(),
        current_override.as_deref(),
    );
    serde_json::to_value(result).map_err(|e| ApiError::internal(e.to_string()))
}

fn handle_set_portwatch_schedule(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    let mut p = prefs::load_prefs(&ctx.paths);
    if let Some(enabled) = params.get("enabled").and_then(|v| v.as_bool()) {
        p.portwatch_enabled = enabled;
    }
    if let Some(raw_int) = params.get("interval").and_then(|v| v.as_str()) {
        let norm = normalize_portwatch_interval(raw_int).ok_or_else(|| {
            ApiError::validation(format!(
                "Invalid PortWatch interval `{raw_int}` (expected manual, 1h, 6h, 12h, daily, or weekly)"
            ))
        })?;
        p.portwatch_update_interval = norm.to_string();
    }
    prefs::save_prefs(ctx, &p)?;

    ctx.emitter.emit(
        "portwatch_schedule_changed",
        json!({
            "enabled": p.portwatch_enabled,
            "interval": p.portwatch_update_interval,
        }),
    );

    Ok(json!({
        "portwatch_enabled": p.portwatch_enabled,
        "portwatch_update_interval": p.portwatch_update_interval,
    }))
}

fn handle_set_ultrawide_layout(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    let raw = params
        .get("mode")
        .and_then(|v| v.as_str())
        .ok_or_else(|| ApiError::validation("Missing `mode`"))?;
    let norm = normalize_ultrawide_layout_mode(raw);

    let mut p = prefs::load_prefs(&ctx.paths);
    p.ultrawide_layout_mode = norm.to_string();
    prefs::save_prefs(ctx, &p)?;

    Ok(json!({ "ultrawide_layout_mode": norm }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::dispatch::dispatch;
    use tempfile::TempDir;

    #[test]
    fn settings_scan_requires_explicit_permission_granted_true() {
        let tmp = TempDir::new().unwrap();
        let ctx = AppContext::new_for_test(tmp.path().to_path_buf());

        let err1 = dispatch("settings:scan_for_game", json!({}), &ctx).unwrap_err();
        assert_eq!(err1.code, crate::ipc::protocol::ErrorCode::Validation);

        let err2 = dispatch(
            "settings:scan_for_game",
            json!({ "permission_granted": false }),
            &ctx,
        )
        .unwrap_err();
        assert_eq!(err2.code, crate::ipc::protocol::ErrorCode::Validation);

        // Explicit permission_granted: true on temp root succeeds read-only
        let ok = dispatch(
            "settings:scan_for_game",
            json!({
                "permission_granted": true,
                "roots": [tmp.path().display().to_string()]
            }),
            &ctx,
        )
        .unwrap();
        assert!(ok["game_candidates"].is_array());
        assert!(ok["executable_candidates"].is_array());
    }

    #[test]
    fn settings_theme_import_apply_delete_and_prefs_toggles_roundtrip() {
        let _guard = theme::PALETTE_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("port");
        std::fs::create_dir_all(&root).unwrap();
        let ctx = AppContext::new_for_test(root.clone());

        // Export template to temp file, modify, import, apply, delete
        let template_path = tmp.path().join("sunset-custom.json");
        let exp = dispatch(
            "settings:export_theme_template",
            json!({
                "theme_id": "leonida-sunset",
                "dest_path": template_path.display().to_string()
            }),
            &ctx,
        )
        .unwrap();
        assert_eq!(exp["cancelled"], false);
        assert!(template_path.is_file());

        let imp = dispatch(
            "settings:import_theme_file",
            json!({ "path": template_path.display().to_string(), "apply": true }),
            &ctx,
        )
        .unwrap();
        let imported_id = imp["imported"]["id"].as_str().unwrap().to_string();
        assert_eq!(prefs::load_prefs(&ctx.paths).active_theme, imported_id);

        // Built-in theme cannot be deleted
        assert!(
            dispatch(
                "settings:delete_custom_theme",
                json!({ "theme_id": "vice-noir" }),
                &ctx,
            )
            .is_err()
        );

        // Deleting active custom theme cleanly falls back to vice-noir
        let del = dispatch(
            "settings:delete_custom_theme",
            json!({ "theme_id": imported_id }),
            &ctx,
        )
        .unwrap();
        assert_eq!(del["reset_to_default"], true);
        assert_eq!(prefs::load_prefs(&ctx.paths).active_theme, "vice-noir");

        // Toggles & PortWatch schedule
        dispatch("settings:set_controller_nav", json!({ "enabled": true }), &ctx).unwrap();
        dispatch("settings:set_auto_update", json!({ "enabled": true }), &ctx).unwrap();
        dispatch(
            "settings:set_portwatch_schedule",
            json!({ "enabled": false, "interval": "6h" }),
            &ctx,
        )
        .unwrap();
        let p = prefs::load_prefs(&ctx.paths);
        assert!(p.controller_nav_enabled);
        assert!(p.auto_update_enabled);
        assert!(!p.portwatch_enabled);
        assert_eq!(p.portwatch_update_interval, "6h");

        // Invalid interval rejected
        assert!(
            dispatch(
                "settings:set_portwatch_schedule",
                json!({ "interval": "every-3s" }),
                &ctx,
            )
            .is_err()
        );
    }

    #[test]
    fn settings_game_paths_and_custom_executable_override_wire_into_active_runner() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("port");
        let game = tmp.path().join("GTA6");
        let alt = tmp.path().join("alt_runner");
        std::fs::create_dir_all(root.join("bin")).unwrap();
        std::fs::create_dir_all(&game).unwrap();
        std::fs::create_dir_all(&alt).unwrap();
        std::fs::write(game.join("game_scarlett_master.exe"), b"xex").unwrap();
        std::fs::write(game.join("shaders.rpf"), b"rpf").unwrap();
        std::fs::write(root.join("bin").join("larp.exe"), b"MZ").unwrap();
        let custom_exe = alt.join("my_larp.exe");
        std::fs::write(&custom_exe, b"MZ").unwrap();

        let ctx = AppContext::new_for_test(root.clone());

        dispatch(
            "settings:set_game_paths",
            json!({
                "game_dir": game.display().to_string(),
                "executable_override": custom_exe.display().to_string()
            }),
            &ctx,
        )
        .unwrap();

        let spec = resolve_active_runner(&ctx).unwrap();
        assert_eq!(spec.raw_executable, custom_exe);
        assert_eq!(spec.watched_process_name, "my_larp.exe");

        // Reset back to default runner executable
        dispatch(
            "settings:set_game_paths",
            json!({ "reset_executable_override": true }),
            &ctx,
        )
        .unwrap();
        let spec2 = resolve_active_runner(&ctx).unwrap();
        assert_eq!(spec2.raw_executable, root.join("bin").join("larp.exe"));
    }
}
