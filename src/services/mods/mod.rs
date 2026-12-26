pub mod discovery;
pub mod health;
pub mod installer;
pub mod mod_configs;
pub mod pe_inspect;
pub mod registry;
pub mod toggle;
pub mod updates;
pub mod usage_guides;
pub mod vmod;

use crate::core::http_client::open_https_url_in_browser;
use crate::core::ini_patch::parse_ini;
use crate::core::prefs::load_prefs;
use crate::ipc::dispatch::AppContext;
use crate::ipc::protocol::{ApiError, ApiResult};
use crate::services::mods::discovery::discover_and_reconcile;
use crate::services::mods::health::{
    LogCorpus, RuntimeStatusKind, check_vise_integrity, count_active_top_level_luau,
    evaluate_mod_health, inspect_owned_file_status,
};
use crate::services::mods::installer::{CommitResolutions, cancel_install, commit_install, rollback_tx, stage_install};
use crate::services::mods::mod_configs::{SaveModConfigParams, get_mod_config, save_mod_config};
use crate::services::mods::registry::{
    LoaderKind, ModOrigin, ModUpdateSource, ModsRegistry, save_registry,
};
use crate::services::mods::toggle::{toggle_mod, uninstall_mod};
use crate::services::mods::updates::{
    UpdateCheckStatus, cancel_mod_download, check_mod_updates, download_mod_update,
    load_updates_cache, resolve_effective_source, set_mod_update_source,
    set_online_updates_enabled,
};
use crate::services::mods::usage_guides::{
    build_general_usage_guide, build_mod_usage_guide, has_curated_guide,
};
use serde_json::{Value, json};

/// IPC entry point for `mods:*`:
/// - `mods:list`
/// - `mods:rescan`
/// - `mods:get_details`
/// - `mods:stage_install`
/// - `mods:commit_install`
/// - `mods:cancel_install`
/// - `mods:toggle`
/// - `mods:uninstall`
/// - `mods:rollback_tx`
/// - `mods:get_mod_config`
/// - `mods:save_mod_config`
/// - `mods:get_vise_integrity`
/// - `mods:set_online_updates_enabled`
/// - `mods:check_updates`
/// - `mods:download_update`
/// - `mods:cancel_download`
/// - `mods:set_update_source`
/// - `mods:get_usage_guide`
/// - `mods:open_release_url`
pub fn handle(op: &str, params: Value, ctx: &AppContext) -> ApiResult<Value> {
    match op {
        "list" => {
            let reg = discover_and_reconcile(&ctx.paths);
            Ok(build_list_response(&reg, ctx))
        }
        "rescan" => {
            let reg = discover_and_reconcile(&ctx.paths);
            if !ctx.locks.is_game_running() {
                save_registry(ctx, &reg)?;
            }
            Ok(build_list_response(&reg, ctx))
        }
        "get_details" => {
            let mod_id = params
                .get("mod_id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| ApiError::validation("Missing `mod_id`"))?;
            let reg = discover_and_reconcile(&ctx.paths);
            let target = reg
                .mods
                .iter()
                .find(|m| m.id.eq_ignore_ascii_case(mod_id))
                .ok_or_else(|| ApiError::not_found(format!("Mod `{mod_id}` not found")))?;
            let corpus = LogCorpus::load(&ctx.paths);
            let truekeys_active = reg
                .mods
                .iter()
                .any(|m| m.id == "truekeys" && m.enabled);
            let rt = evaluate_mod_health(target, &ctx.paths, &corpus, truekeys_active);
            let files_detail: Vec<Value> = target
                .owned_files
                .iter()
                .map(|f| inspect_owned_file_status(&target.id, f, &ctx.paths))
                .collect();
            let dependents = toggle::find_enabled_dependents(&reg.mods, target);
            let usage_guide = build_mod_usage_guide(target, &ctx.paths);
            let effective_update_source = resolve_effective_source(target);
            let prefs = load_prefs(&ctx.paths);
            let online_update = if prefs.mod_online_update_checks {
                load_updates_cache(&ctx.paths)
                    .entries
                    .get(&target.id)
                    .cloned()
            } else {
                None
            };
            Ok(json!({
                "mod": target,
                "runtime_health": rt,
                "files": files_detail,
                "enabled_dependents": dependents,
                "usage_guide": usage_guide,
                "effective_update_source": effective_update_source,
                "online_update": online_update,
            }))
        }
        "stage_install" => {
            let paths: Vec<String> = params
                .get("paths")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str().map(|s| s.to_string()))
                        .collect()
                })
                .unwrap_or_default();
            let plan = stage_install(ctx, &paths)?;
            serde_json::to_value(plan).map_err(|e| ApiError::internal(e.to_string()))
        }
        "commit_install" => {
            let tx_id = params
                .get("tx_id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| ApiError::validation("Missing `tx_id`"))?;
            let resolutions = parse_commit_resolutions(&params)?;
            commit_install(ctx, tx_id, resolutions)
        }
        "cancel_install" => {
            let tx_id = params
                .get("tx_id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| ApiError::validation("Missing `tx_id`"))?;
            cancel_install(ctx, tx_id)
        }
        "toggle" => {
            let mod_id = params
                .get("mod_id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| ApiError::validation("Missing `mod_id`"))?;
            let enabled = params
                .get("enabled")
                .and_then(|v| v.as_bool())
                .ok_or_else(|| ApiError::validation("Missing boolean `enabled`"))?;
            let force_deps = params
                .get("force_deps")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let also_enable_loaders: Vec<String> = params
                .get("also_enable_loaders")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str().map(|s| s.to_string()))
                        .collect()
                })
                .unwrap_or_default();
            toggle_mod(ctx, mod_id, enabled, force_deps, &also_enable_loaders)
        }
        "uninstall" => {
            let mod_id = params
                .get("mod_id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| ApiError::validation("Missing `mod_id`"))?;
            let remove_user_data = params
                .get("remove_user_data")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let force_deps = params
                .get("force_deps")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            uninstall_mod(ctx, mod_id, remove_user_data, force_deps)
        }
        "rollback_tx" => {
            let tx_id = params
                .get("tx_id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| ApiError::validation("Missing `tx_id`"))?;
            rollback_tx(ctx, tx_id)
        }
        "get_mod_config" => {
            let path = if let Some(p) = params.get("path").and_then(|v| v.as_str()) {
                p.to_string()
            } else if let Some(mid) = params.get("mod_id").and_then(|v| v.as_str()) {
                let reg = discover_and_reconcile(&ctx.paths);
                let found = reg
                    .mods
                    .iter()
                    .find(|m| m.id.eq_ignore_ascii_case(mid))
                    .ok_or_else(|| ApiError::not_found(format!("Mod `{mid}` not found")))?;
                found
                    .config_files
                    .first()
                    .map(|c| c.path.clone())
                    .ok_or_else(|| {
                        ApiError::not_found(format!("Mod `{mid}` has no editable config files"))
                    })?
            } else {
                return Err(ApiError::validation("Missing `path` or `mod_id`"));
            };
            get_mod_config(ctx, &path)
        }
        "save_mod_config" => {
            let parsed: SaveModConfigParams = serde_json::from_value(params)
                .map_err(|e| ApiError::validation(format!("Invalid save_mod_config payload: {e}")))?;
            save_mod_config(ctx, parsed)
        }
        "get_vise_integrity" => {
            let report = check_vise_integrity(&ctx.paths)?;
            serde_json::to_value(report).map_err(|e| ApiError::internal(e.to_string()))
        }
        "set_online_updates_enabled" => {
            let enabled = params
                .get("enabled")
                .and_then(|v| v.as_bool())
                .ok_or_else(|| ApiError::validation("Missing boolean `enabled`"))?;
            set_online_updates_enabled(ctx, enabled)
        }
        "check_updates" => {
            let mod_id = params.get("mod_id").and_then(|v| v.as_str());
            check_mod_updates(ctx, mod_id)
        }
        "download_update" => download_mod_update(ctx, params),
        "cancel_download" => cancel_mod_download(params),
        "set_update_source" => {
            let mod_id = params
                .get("mod_id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| ApiError::validation("Missing `mod_id`"))?;
            let source: Option<ModUpdateSource> = match params.get("source") {
                None | Some(Value::Null) => None,
                Some(v) => Some(serde_json::from_value(v.clone()).map_err(|e| {
                    ApiError::validation(format!("Invalid `source` update configuration: {e}"))
                })?),
            };
            set_mod_update_source(ctx, mod_id, source)
        }
        "get_usage_guide" => {
            let reg = discover_and_reconcile(&ctx.paths);
            if let Some(mod_id) = params.get("mod_id").and_then(|v| v.as_str()) {
                let target = reg
                    .mods
                    .iter()
                    .find(|m| m.id.eq_ignore_ascii_case(mod_id))
                    .ok_or_else(|| ApiError::not_found(format!("Mod `{mod_id}` not found")))?;
                let guide = build_mod_usage_guide(target, &ctx.paths);
                serde_json::to_value(guide).map_err(|e| ApiError::internal(e.to_string()))
            } else {
                let general = build_general_usage_guide(&reg.mods, &ctx.paths);
                serde_json::to_value(general).map_err(|e| ApiError::internal(e.to_string()))
            }
        }
        "open_release_url" => {
            let url = params
                .get("url")
                .and_then(|v| v.as_str())
                .ok_or_else(|| ApiError::validation("Missing `url`"))?;
            open_https_url_in_browser(url)?;
            Ok(json!({ "opened": true, "url": url }))
        }
        other => Err(ApiError::not_found(format!(
            "Unknown mods command: mods:{other}"
        ))),
    }
}

fn parse_commit_resolutions(params: &Value) -> ApiResult<CommitResolutions> {
    let mut out = CommitResolutions::default();

    if let Some(res_val) = params.get("resolutions") {
        if let Some(obj) = res_val.as_object() {
            // Check whether this is our structured CommitResolutions object or ui-mods' per-file map (`{ "bin/scripts/a.luau": "update_snapshot" }`)
            let is_structured = obj.contains_key("on_conflict")
                || obj.contains_key("target_overrides")
                || obj.contains_key("enable_inactive_loaders")
                || obj.contains_key("mod_id")
                || obj.contains_key("display_name")
                || obj.contains_key("version");
            if is_structured {
                out = serde_json::from_value(res_val.clone())
                    .map_err(|e| ApiError::validation(format!("Invalid resolutions: {e}")))?;
            } else if !obj.is_empty() {
                // Per-file map from `mod_install.js`: if any entry is `"abort"`, abort; otherwise allow overwrite!
                let any_abort = obj
                    .values()
                    .any(|v| v.as_str().is_some_and(|s| s == "abort"));
                if any_abort {
                    out.on_conflict = "abort".to_string();
                } else {
                    out.on_conflict = "backup_and_overwrite".to_string();
                }
            }
        }
    }

    // Merge top-level `target_overrides` (sent by `mod_install.js`)
    if let Some(ov_obj) = params.get("target_overrides").and_then(|v| v.as_object()) {
        for (k, v) in ov_obj {
            if let Some(s) = v.as_str() {
                out.target_overrides.insert(k.clone(), s.to_string());
            }
        }
    }

    // Merge top-level `enable_loaders` / `enable_inactive_loaders`
    for key in ["enable_loaders", "enable_inactive_loaders"] {
        if let Some(arr) = params.get(key).and_then(|v| v.as_array()) {
            for item in arr {
                if let Some(s) = item.as_str() {
                    if !out.enable_inactive_loaders.iter().any(|x| x == s) {
                        out.enable_inactive_loaders.push(s.to_string());
                    }
                }
            }
        }
    }

    Ok(out)
}

fn build_list_response(reg: &ModsRegistry, ctx: &AppContext) -> Value {
    let corpus = LogCorpus::load(&ctx.paths);
    let truekeys_active = reg.mods.iter().any(|m| m.id == "truekeys" && m.enabled);
    let prefs = load_prefs(&ctx.paths);
    let online_updates_enabled = prefs.mod_online_update_checks;
    let updates_cache = load_updates_cache(&ctx.paths);

    let mut native_active = 0usize;
    let mut plugins_active = 0usize;
    let mut scripts_active = 0usize;
    let mut packages_active = 0usize;
    let mut bundles_active = 0usize;
    let mut disabled_count = 0usize;
    let mut warning_count = 0usize;
    let mut failed_count = 0usize;
    let mut update_count = 0usize;

    let mut enriched = Vec::with_capacity(reg.mods.len());
    for m in &reg.mods {
        let rt = evaluate_mod_health(m, &ctx.paths, &corpus, truekeys_active);
        let eff_source = resolve_effective_source(m);
        let online_upd = if online_updates_enabled {
            updates_cache.entries.get(&m.id).cloned()
        } else {
            None
        };
        let has_online_update = online_upd
            .as_ref()
            .is_some_and(|e| e.status == UpdateCheckStatus::UpdateAvailable);

        if !m.enabled {
            disabled_count += 1;
        } else {
            match m.loader_kind {
                LoaderKind::HustlerNative => native_active += 1,
                LoaderKind::VisePlugin => plugins_active += 1,
                LoaderKind::ViseLuau => scripts_active += 1,
                LoaderKind::VisePackage => packages_active += 1,
                LoaderKind::MultiLayerBundle if m.origin != ModOrigin::ViseCore => {
                    bundles_active += 1
                }
                _ => {}
            }
        }
        if rt.status == RuntimeStatusKind::Warning {
            warning_count += 1;
        }
        if rt.status == RuntimeStatusKind::Failed {
            failed_count += 1;
        }
        if rt.update_available.is_some() || has_online_update {
            update_count += 1;
        }

        let mut val = serde_json::to_value(m).unwrap_or(json!({}));
        if let Some(obj) = val.as_object_mut() {
            obj.insert(
                "runtime_health".to_string(),
                serde_json::to_value(&rt).unwrap_or(json!({})),
            );
            obj.insert(
                "effective_update_source".to_string(),
                serde_json::to_value(&eff_source).unwrap_or(json!({})),
            );
            obj.insert(
                "online_update".to_string(),
                online_upd
                    .as_ref()
                    .and_then(|e| serde_json::to_value(e).ok())
                    .unwrap_or(Value::Null),
            );
            obj.insert(
                "has_curated_guide".to_string(),
                json!(has_curated_guide(&m.id)),
            );
            obj.insert("file_count".to_string(), json!(m.owned_files.len()));
            obj.insert(
                "total_bytes".to_string(),
                json!(m.owned_files.iter().map(|f| f.size_bytes).sum::<u64>()),
            );
        }
        enriched.push(val);
    }

    let max_scripts = std::fs::read(ctx.paths.bin_vise_ini())
        .ok()
        .and_then(|b| {
            let parsed = parse_ini(&b);
            parsed
                .get_sectioned("luau", "max_scripts")
                .or_else(|| parsed.get_flat("max_scripts"))
                .and_then(|s| s.parse::<u32>().ok())
        })
        .unwrap_or(64);
    let active_luau = count_active_top_level_luau(&ctx.paths);

    json!({
        "schema": reg.schema,
        "last_scanned_utc": reg.last_scanned_utc,
        "online_updates_enabled": online_updates_enabled,
        "last_update_check_utc": updates_cache.last_checked_utc,
        "mods": enriched,
        "transactions": reg.transactions,
        "summary": {
            "total": reg.mods.len(),
            "enabled": reg.mods.len().saturating_sub(disabled_count),
            "disabled": disabled_count,
            "native_active": native_active,
            "plugins_active": plugins_active,
            "scripts_active": scripts_active,
            "packages_active": packages_active,
            "bundles_active": bundles_active,
            "warnings": warning_count,
            "failed": failed_count,
            "updates": update_count,
            "active_luau_scripts": active_luau,
            "luau_max_scripts": max_scripts,
            "vise_version": corpus.vise_version,
            "vise_update_available": corpus.vise_update_available,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::config_io::sha256_bytes;
    use crate::ipc::protocol::ErrorCode;
    use crate::services::mods::pe_inspect::test_pe_builder::build_minimal_pe64;
    use std::io::Write;
    use tempfile::TempDir;

    fn setup_fixture() -> (TempDir, AppContext) {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("port");
        let game = tmp.path().join("game");
        std::fs::create_dir_all(root.join("bin/mods/.disabled")).unwrap();
        std::fs::create_dir_all(root.join("bin/plugins/.disabled")).unwrap();
        std::fs::create_dir_all(root.join("bin/scripts/.data")).unwrap();
        std::fs::create_dir_all(root.join("bin/scripts/lib")).unwrap();
        std::fs::create_dir_all(root.join("bin/packages")).unwrap();
        std::fs::create_dir_all(root.join("logs")).unwrap();
        std::fs::create_dir_all(game.join("pack/wardrobe000")).unwrap();

        std::fs::write(root.join("game-dir.txt"), format!("{}\r\n", game.display())).unwrap();
        std::fs::write(root.join("console.txt"), "x\r\n").unwrap();
        std::fs::write(root.join("bindings.ini"), "Enabled = 0  # truekeys\r\n").unwrap();

        let vise_ini = b"[vise]\nenable_overlay = true\nframe_gen_compat = safe\ntick_hz = 60\ngame_tick = frame\nlog_level = info\nenable_luau_watch = true\n\n[luau]\nmax_scripts = 64\n";
        let xinput = b"vise-proxy-stub";
        let vise_core = b"vise-core-stub";
        let vise_luau = b"vise-luau-stub";
        let vise_vfs = b"vise-vfs-stub";

        std::fs::write(root.join("bin/vise.ini"), vise_ini).unwrap();
        std::fs::write(root.join("bin/ViceHook.ini"), b"[keys]\r\nreload_key=145\r\n").unwrap();
        std::fs::write(root.join("bin/xinput1_4.dll"), xinput).unwrap();
        std::fs::write(root.join("bin/vise_core.dll"), vise_core).unwrap();
        std::fs::write(root.join("bin/plugins/vise-luau.asi"), vise_luau).unwrap();
        // Put vise-vfs.asi in .disabled/ just like the real install!
        std::fs::write(root.join("bin/plugins/.disabled/vise-vfs.asi"), vise_vfs).unwrap();

        std::fs::write(
            root.join("bin/vise-bundle.json"),
            json!({
                "schema": "vise.bundle_manifest.v1",
                "version": "0.9.10",
                "preserved_user_files": ["vise.ini"]
            })
            .to_string(),
        )
        .unwrap();

        std::fs::write(
            root.join("bin/.vise-install-manifest.json"),
            json!({
                "schema": "vise.installer_manifest.v1",
                "installed_at_utc": "2026-12-25T04:41:12Z",
                "bundle_name": "VISE-Runner-Bundle-0.9.10-windows-x64",
                "installed_files": [
                    "xinput1_4.dll",
                    "vise_core.dll",
                    "vise.ini",
                    "plugins/vise-luau.asi",
                    "plugins/vise-vfs.asi"
                ],
                "file_hashes": {
                    "xinput1_4.dll": sha256_bytes(xinput),
                    "vise_core.dll": sha256_bytes(vise_core),
                    "vise.ini": "0000000000000000000000000000000000000000000000000000000000000000",
                    "plugins/vise-luau.asi": sha256_bytes(vise_luau),
                    "plugins/vise-vfs.asi": sha256_bytes(vise_vfs)
                }
            })
            .to_string(),
        )
        .unwrap();

        let ctx = AppContext::new_for_test(root);
        (tmp, ctx)
    }

    fn make_vmod_zip(path: &std::path::Path, id: &str, script_name: &str, body: &[u8]) {
        let rel = format!("scripts/{script_name}");
        let meta = json!({
            "schema": "vise.vmod.v1",
            "id": id,
            "name": "Demo Vmod",
            "version": "1.2.0",
            "author": "Tester",
            "min_vise_version": "0.9.8",
            "depends": [],
            "files": {
                rel.clone(): sha256_bytes(body)
            }
        });
        let f = std::fs::File::create(path).unwrap();
        let mut zw = zip::ZipWriter::new(f);
        let opts = zip::write::SimpleFileOptions::default();
        zw.start_file("vmod.json", opts).unwrap();
        zw.write_all(meta.to_string().as_bytes()).unwrap();
        zw.start_file(&rel, opts).unwrap();
        zw.write_all(body).unwrap();
        zw.finish().unwrap();
    }

    #[test]
    fn vmod_install_toggle_preserves_manifest_and_clean_uninstall() {
        let (tmp, ctx) = setup_fixture();
        let vmod_path = tmp.path().join("demo.vmod");
        make_vmod_zip(&vmod_path, "demo-vmod", "demo_vmod.luau", b"print('hi vmod')\n");

        // Stage & commit
        let staged = handle(
            "stage_install",
            json!({ "paths": [vmod_path.display().to_string()] }),
            &ctx,
        )
        .unwrap();
        assert_eq!(staged["origin"], "vmod");
        assert_eq!(staged["mod_id"], "demo-vmod");
        let tx_id = staged["tx_id"].as_str().unwrap().to_string();

        let committed = handle("commit_install", json!({ "tx_id": tx_id }), &ctx).unwrap();
        assert_eq!(committed["installed"], true);
        assert!(ctx.paths.bin_scripts_dir().join("demo_vmod.luau").is_file());
        assert!(ctx.paths.bin_vise_mods_manifest().is_file());

        // Toggle OFF -> moves to scripts/.disabled/ AND preserves .vise-mods-manifest.json (#21.5)!
        let toggled_off = handle(
            "toggle",
            json!({ "mod_id": "demo-vmod", "enabled": false }),
            &ctx,
        )
        .unwrap();
        assert_eq!(toggled_off["applied"], true);
        assert!(!ctx.paths.bin_scripts_dir().join("demo_vmod.luau").exists());
        assert!(ctx.paths.bin_scripts_dir().join(".disabled/demo_vmod.luau").is_file());
        let manifest_after_disable = vmod::read_vmod_manifest(&ctx.paths).unwrap();
        assert_eq!(manifest_after_disable.len(), 1);
        assert_eq!(manifest_after_disable[0].id, "demo-vmod");

        // Uninstall while disabled -> deletes file from .disabled/ AND removes manifest cleanly
        let uninst = handle(
            "uninstall",
            json!({ "mod_id": "demo-vmod", "remove_user_data": false }),
            &ctx,
        )
        .unwrap();
        assert_eq!(uninst["uninstalled"], true);
        assert!(!ctx.paths.bin_scripts_dir().join(".disabled/demo_vmod.luau").exists());
        assert!(!ctx.paths.bin_vise_mods_manifest().exists());
    }

    #[test]
    fn zip_collision_overwrite_and_rollback_tx() {
        let (tmp, ctx) = setup_fixture();
        // Existing script on disk
        let existing_script = ctx.paths.bin_scripts_dir().join("cool.luau");
        std::fs::write(&existing_script, b"-- original v1\n").unwrap();

        let zip_path = tmp.path().join("cool_v2.zip");
        {
            let f = std::fs::File::create(&zip_path).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file("wrapper/scripts/cool.luau", opts).unwrap();
            zw.write_all(b"-- updated v2\n").unwrap();
            zw.start_file("wrapper/scripts/cool_extra.luau", opts).unwrap();
            zw.write_all(b"-- brand new\n").unwrap();
            zw.finish().unwrap();
        }

        let stage = handle(
            "stage_install",
            json!({ "paths": [zip_path.display().to_string()] }),
            &ctx,
        )
        .unwrap();
        let tx_id = stage["tx_id"].as_str().unwrap().to_string();
        assert_eq!(stage["collisions"].as_array().unwrap().len(), 1);

        // Default `abort` rejects due to collision
        let err = handle("commit_install", json!({ "tx_id": tx_id }), &ctx).unwrap_err();
        assert_eq!(err.code, ErrorCode::Conflict);

        // `backup_and_overwrite` commits cleanly
        let ok = handle(
            "commit_install",
            json!({ "tx_id": tx_id, "resolutions": { "on_conflict": "backup_and_overwrite" } }),
            &ctx,
        )
        .unwrap();
        assert_eq!(ok["installed"], true);
        assert_eq!(std::fs::read_to_string(&existing_script).unwrap(), "-- updated v2\n");
        assert!(ctx.paths.bin_scripts_dir().join("cool_extra.luau").is_file());

        // Rollback restores original v1 and deletes cool_extra.luau!
        let rb = handle("rollback_tx", json!({ "tx_id": tx_id }), &ctx).unwrap();
        assert_eq!(rb["rolled_back"], tx_id);
        assert_eq!(std::fs::read_to_string(&existing_script).unwrap(), "-- original v1\n");
        assert!(!ctx.paths.bin_scripts_dir().join("cool_extra.luau").exists());
    }

    #[test]
    fn sevenz_archive_install_and_stream_quarantine_and_inactive_loader_warning() {
        let (tmp, ctx) = setup_fixture();
        // Build a real .7z archive containing a streaming file `mods/stream/adder.zdr`
        let src_dir = tmp.path().join("sevenz_src");
        std::fs::create_dir_all(src_dir.join("mods/stream")).unwrap();
        std::fs::write(src_dir.join("mods/stream/adder.zdr"), b"RSC8stream-data").unwrap();
        let archive_7z = tmp.path().join("adder_pack.7z");
        sevenz_rust2::compress_to_path(&src_dir, &archive_7z).unwrap();

        let staged = handle(
            "stage_install",
            json!({ "paths": [archive_7z.display().to_string()] }),
            &ctx,
        )
        .unwrap();
        assert_eq!(staged["source_kind"], "7z");
        // Since vise-vfs.asi is in plugins/.disabled/, MUST warn about inactive vise-vfs loader!
        let loader_warns = staged["inactive_loader_warnings"].as_array().unwrap();
        assert!(loader_warns.iter().any(|w| w["loader_id"] == "vise-vfs"));

        let tx_id = staged["tx_id"].as_str().unwrap().to_string();
        let commit = handle(
            "commit_install",
            json!({
                "tx_id": tx_id,
                "resolutions": { "enable_inactive_loaders": ["vise-vfs"] }
            }),
            &ctx,
        )
        .unwrap();
        assert_eq!(commit["installed"], true);
        assert!(ctx.paths.bin_mods_dir().join("stream/adder.zdr").is_file());
        // 1-click auto-enable moved vise-vfs.asi out of .disabled/!
        assert!(ctx.paths.bin_plugins_dir().join("vise-vfs.asi").is_file());

        // Toggling OFF a mods/stream/ mod MUST move to .launcher/disabled-staging/ (NOT mods/stream/.disabled/!)
        let mod_id = commit["mod"]["id"].as_str().unwrap().to_string();
        let off = handle("toggle", json!({ "mod_id": mod_id, "enabled": false }), &ctx).unwrap();
        assert_eq!(off["applied"], true);
        assert!(!ctx.paths.bin_mods_dir().join("stream/adder.zdr").exists());
        assert!(!ctx.paths.bin_mods_dir().join("stream/.disabled").exists());
        assert!(
            ctx.paths
                .disabled_staging_dir()
                .join(&mod_id)
                .join("mods/stream/adder.zdr")
                .is_file()
        );
    }

    #[test]
    fn pe_classification_and_core_binary_rejection() {
        let (tmp, ctx) = setup_fixture();

        // Loose .asi exporting vise_plugin_init -> auto-routes to plugins/
        let vise_asi = tmp.path().join("my_vise.asi");
        std::fs::write(&vise_asi, build_minimal_pe64(Some("vise_plugin_init"), None)).unwrap();
        let st1 = handle(
            "stage_install",
            json!({ "paths": [vise_asi.display().to_string()] }),
            &ctx,
        )
        .unwrap();
        assert_eq!(st1["files"][0]["target_bin_rel"], "plugins/my_vise.asi");
        assert_eq!(st1["files"][0]["requires_target_choice"], false);
        assert_eq!(st1["files"][0]["pe_info"]["classification"], "vise_plugin");

        // Loose .asi without VISE/ViceHook symbols -> prompts user (plugins/ vs mods/)
        let native_asi = tmp.path().join("mandy_test.asi");
        std::fs::write(&native_asi, build_minimal_pe64(None, Some("KERNEL32.dll"))).unwrap();
        let st2 = handle(
            "stage_install",
            json!({ "paths": [native_asi.display().to_string()] }),
            &ctx,
        )
        .unwrap();
        assert_eq!(st2["files"][0]["requires_target_choice"], true);

        // Forbidden core DLL rejected!
        let bad_core = tmp.path().join("xinput1_4.dll");
        std::fs::write(&bad_core, b"evil").unwrap();
        let err = handle(
            "stage_install",
            json!({ "paths": [bad_core.display().to_string()] }),
            &ctx,
        )
        .unwrap_err();
        assert_eq!(err.code, ErrorCode::Validation);
    }

    #[test]
    fn read_only_game_dir_wardrobe_studio_guard_and_truekeys_prompt() {
        let (tmp, ctx) = setup_fixture();
        let game_file = tmp.path().join("game/pack/wardrobe000/content.xml");
        std::fs::write(&game_file, b"<xml/>").unwrap();
        std::fs::write(ctx.paths.bin_mods_dir().join("WardrobeStudioArchives.dll"), b"dll").unwrap();
        std::fs::write(ctx.paths.bin_plugins_dir().join("WardrobeStudio.asi"), b"asi").unwrap();
        std::fs::write(
            ctx.paths.bin_mods_dir().join("WardrobeStudio-setup-state.json"),
            json!({
                "setup": "ws-setup 12.0",
                "edition": "immersive-menu",
                "backup": "C:\\backup",
                "installed": {
                    "<game>/pack/wardrobe000/content.xml": "aaaa"
                },
                "plugin": {
                    "WardrobeStudioArchives.dll": "bbbb",
                    "../plugins/WardrobeStudio.asi": "cccc"
                }
            })
            .to_string(),
        )
        .unwrap();

        // Uninstall MUST be hard-blocked with EXTERNAL_GAME_FILES
        let err = handle(
            "uninstall",
            json!({ "mod_id": "wardrobe-studio", "remove_user_data": true }),
            &ctx,
        )
        .unwrap_err();
        assert_eq!(err.code, ErrorCode::ExternalGameFiles);
        assert!(game_file.is_file());

        // Toggle OFF disables ONLY bin/ entry points and leaves <game> file untouched!
        let tog = handle(
            "toggle",
            json!({ "mod_id": "wardrobe-studio", "enabled": false }),
            &ctx,
        )
        .unwrap();
        assert_eq!(tog["applied"], true);
        assert!(ctx.paths.bin_mods_dir().join(".disabled/WardrobeStudioArchives.dll").is_file());
        assert!(ctx.paths.bin_plugins_dir().join(".disabled/WardrobeStudio.asi").is_file());
        assert!(game_file.is_file());

        // TrueKeys disable prompts to re-enable bindings.ini!
        std::fs::write(ctx.paths.bin_mods_dir().join("truekeys.dll"), b"tk").unwrap();
        let tk_off = handle("toggle", json!({ "mod_id": "truekeys", "enabled": false }), &ctx).unwrap();
        assert_eq!(tk_off["prompt_enable_bindings"], true);
    }

    #[test]
    fn nul_sanitized_vise_log_health_and_vise_integrity_and_live_reload_configs() {
        let (_tmp, ctx) = setup_fixture();
        std::fs::write(ctx.paths.bin_plugins_dir().join("AutoIndicators.asi"), b"ai").unwrap();
        std::fs::write(ctx.paths.bin_plugins_dir().join("vise-textures.asi"), b"vt").unwrap();
        std::fs::write(ctx.paths.bin_plugins_dir().join("NativeQuit.asi"), b"nq").unwrap();
        std::fs::write(
            ctx.paths.bin_plugins_dir().join("NativeQuit.log"),
            "NativeQuit: init OK\nNativeQuit: update available: v0.4.5 (installed: v0.4.4)\n",
        )
        .unwrap();

        // Write vise.log packed with thousands of embedded NUL bytes just like the real file!
        let mut raw_vise_log = Vec::new();
        raw_vise_log.extend_from_slice(b"[INFO] vise_core bootstrap started; version=0.9.10; root=H:\\GTA6HUST\\bin\n");
        raw_vise_log.extend_from_slice(b"[INFO] update reminder: newer release 1.0.1\n");
        raw_vise_log.extend_from_slice(&vec![0u8; 4096]);
        raw_vise_log.extend_from_slice(b"\n[INFO] [vise-textures] standby: no .dgtex texture files in mods/textures (nothing hooked)\n");
        raw_vise_log.extend_from_slice(b"[WARN] AutoIndicators: turned off: GPS manager unreadable (different game build?)\n");
        raw_vise_log.extend_from_slice(b"[WARN] perf hitch: severe 317908us top vise-luau 168216us\n");
        std::fs::write(ctx.paths.bin_vise_log(), raw_vise_log).unwrap();

        let list = handle("list", json!({}), &ctx).unwrap();
        let mods_arr = list["mods"].as_array().unwrap();
        let ai = mods_arr.iter().find(|m| m["id"] == "auto-indicators").unwrap();
        assert_eq!(ai["runtime_health"]["status"], "warning");
        let nq = mods_arr.iter().find(|m| m["id"] == "native-quit").unwrap();
        assert_eq!(nq["runtime_health"]["update_available"], "v0.4.5");
        let vc = mods_arr.iter().find(|m| m["id"] == "vise-core").unwrap();
        assert_eq!(vc["runtime_health"]["update_available"], "1.0.1");

        // VISE Core Integrity Doctor checks all 5 fixture entries accurately
        let integ = handle("get_vise_integrity", json!({}), &ctx).unwrap();
        assert_eq!(integ["ok_count"], 3);
        assert_eq!(integ["disabled_count"], 1);
        assert_eq!(integ["modified_preserved_count"], 1);
        assert_eq!(integ["missing_count"], 0);

        // Config live-reload allowlist & locking
        std::fs::write(ctx.paths.bin_mods_dir().join("Motels.ini"), b"[Price]\r\nStarlet=95\r\n").unwrap();
        std::fs::write(ctx.paths.bin_mods_dir().join("mandy-voice.ini"), b"[mandy-voice]\r\nenabled = 1\r\nhook_files = 0\r\n").unwrap();
        std::fs::write(
            ctx.paths.bin_scripts_dir().join("nofilter.luau"),
            b"local SETTINGS = {\n\tvignette = true,\n\tcompare_key = \"F12\",\n}\n",
        )
        .unwrap();

        ctx.locks.set_test_locked(true, true, false);
        // Without opt-in -> LOCKED
        let locked_err = handle(
            "save_mod_config",
            json!({
                "path": "bin/mods/Motels.ini",
                "updates": [{ "section": "Price", "key": "Starlet", "value": "120" }],
                "allow_live_reload": false
            }),
            &ctx,
        )
        .unwrap_err();
        assert_eq!(locked_err.code, ErrorCode::Locked);

        // With opt-in on hot-reloadable Motels.ini -> SUCCEEDS
        let hot_ok = handle(
            "save_mod_config",
            json!({
                "path": "bin/mods/Motels.ini",
                "updates": [{ "section": "Price", "key": "Starlet", "value": "120" }],
                "allow_live_reload": true
            }),
            &ctx,
        )
        .unwrap();
        assert_eq!(hot_ok["changed"], true);

        // Restart-only key `hook_files` in `mandy-voice.ini` STILL LOCKED even with opt-in!
        let mv_err = handle(
            "save_mod_config",
            json!({
                "path": "bin/mods/mandy-voice.ini",
                "updates": [{ "section": "mandy-voice", "key": "hook_files", "value": "1" }],
                "allow_live_reload": true
            }),
            &ctx,
        )
        .unwrap_err();
        assert_eq!(mv_err.code, ErrorCode::Locked);

        // Hot-reloadable `nofilter.luau` succeeds with opt-in
        let nf_ok = handle(
            "save_mod_config",
            json!({
                "path": "bin/scripts/nofilter.luau",
                "updates": [{ "key": "compare_key", "value": "F6" }],
                "allow_live_reload": true
            }),
            &ctx,
        )
        .unwrap();
        assert_eq!(nf_ok["changed"], true);
        assert!(
            std::fs::read_to_string(ctx.paths.bin_scripts_dir().join("nofilter.luau"))
                .unwrap()
                .contains("compare_key = \"F6\"")
        );

        // Restart-only ViceHook.ini rejects non-decimal VK even when idle!
        ctx.locks.set_test_locked(false, false, false);
        let vh_err = handle(
            "save_mod_config",
            json!({
                "path": "bin/ViceHook.ini",
                "updates": [{ "section": "keys", "key": "reload_key", "value": "Insert" }]
            }),
            &ctx,
        )
        .unwrap_err();
        assert_eq!(vh_err.code, ErrorCode::Validation);
    }

    #[test]
    fn vise_package_toggle_and_reverse_dependency_guard_and_details() {
        let (_tmp, ctx) = setup_fixture();

        // Install a VISE package `bin/packages/atm_mod`
        let pkg = ctx.paths.bin_packages_dir().join("atm_mod");
        std::fs::create_dir_all(pkg.join("plugins")).unwrap();
        std::fs::create_dir_all(pkg.join("scripts")).unwrap();
        std::fs::write(
            pkg.join("vise.mod.json"),
            json!({
                "schema": "vise.mod.v1",
                "id": "atm_mod",
                "name": "Better ATMs",
                "version": "1.0.2",
                "entry": "scripts/main.luau",
                "plugins": ["plugins/atm-mod.asi"]
            })
            .to_string(),
        )
        .unwrap();
        std::fs::write(pkg.join("plugins/atm-mod.asi"), b"atm-asi").unwrap();
        std::fs::write(pkg.join("scripts/main.luau"), b"print('atm')\n").unwrap();

        // Install PhoneKit + Leonida Estates to test cross-bundle reverse dependency guard
        std::fs::write(ctx.paths.bin_plugins_dir().join("phone-kit.asi"), b"pk").unwrap();
        std::fs::write(ctx.paths.bin_scripts_dir().join("phone_kit_runtime.luau"), b"print('pk')\n").unwrap();
        std::fs::write(ctx.paths.bin_plugins_dir().join("leonida-coffre.asi"), b"lc").unwrap();
        std::fs::write(ctx.paths.bin_scripts_dir().join("leonida_estates.luau"), b"print('le')\n").unwrap();

        // Disabling phone-kit without force_deps requires confirmation because leonida-estates depends on it!
        let pk_guard = handle(
            "toggle",
            json!({ "mod_id": "phone-kit", "enabled": false }),
            &ctx,
        )
        .unwrap();
        assert_eq!(pk_guard["applied"], false);
        assert_eq!(pk_guard["requires_confirmation"], true);
        assert!(
            pk_guard["dependent_mods"]
                .as_array()
                .unwrap()
                .iter()
                .any(|d| d["id"] == "leonida-estates")
        );

        // Toggle atm_mod OFF moves whole folder to packages/.disabled/atm_mod
        let atm_off = handle(
            "toggle",
            json!({ "mod_id": "atm_mod", "enabled": false }),
            &ctx,
        )
        .unwrap();
        assert_eq!(atm_off["applied"], true);
        assert!(!pkg.exists());
        assert!(ctx.paths.bin_packages_dir().join(".disabled/atm_mod/vise.mod.json").is_file());

        // Toggle atm_mod back ON restores whole folder cleanly
        let atm_on = handle(
            "toggle",
            json!({ "mod_id": "atm_mod", "enabled": true }),
            &ctx,
        )
        .unwrap();
        assert_eq!(atm_on["applied"], true);
        assert!(pkg.join("vise.mod.json").is_file());

        // get_details returns owned files + health + dependents
        let details = handle("get_details", json!({ "mod_id": "phone-kit" }), &ctx).unwrap();
        assert_eq!(details["mod"]["id"], "phone-kit");
        assert!(!details["files"].as_array().unwrap().is_empty());
        assert!(!details["enabled_dependents"].as_array().unwrap().is_empty());

        // Verify ui-mods `patch`/`raw`/`entries` config aliases & mod_install.js top-level `target_overrides`/`enable_loaders`
        std::fs::write(ctx.paths.bin_mods_dir().join("Motels.ini"), b"[Price]\r\nStarlet=95\r\n").unwrap();
        let cfg = handle("get_mod_config", json!({ "path": "bin/mods/Motels.ini" }), &ctx).unwrap();
        assert!(cfg["raw"].as_str().unwrap().contains("Starlet=95"));
        assert!(!cfg["entries"].as_array().unwrap().is_empty());

        let saved = handle(
            "save_mod_config",
            json!({
                "path": "bin/mods/Motels.ini",
                "patch": { "Starlet": { "section": "Price", "value": "150" } }
            }),
            &ctx,
        )
        .unwrap();
        assert_eq!(saved["changed"], true);
        assert!(std::fs::read_to_string(ctx.paths.bin_mods_dir().join("Motels.ini")).unwrap().contains("Starlet=150"));
    }

    #[test]
    fn online_updates_toggle_custom_source_preservation_and_usage_guides_work() {
        let (_tmp, ctx) = setup_fixture();
        // Seed Kerosene.asi with embedded KEROSENE-VERSION marker & Homestead MANIFEST.txt + README.md
        std::fs::write(
            ctx.paths.bin_plugins_dir().join("Kerosene.asi"),
            b"stubKEROSENE-VERSION:0.15.0-alpha:stub",
        )
        .unwrap();
        let hs_dir = ctx.paths.bin_mods_dir().join("Homestead");
        std::fs::create_dir_all(&hs_dir).unwrap();
        std::fs::write(ctx.paths.bin_mods_dir().join("homestead.dll"), b"dll").unwrap();
        std::fs::write(hs_dir.join("MANIFEST.txt"), "Homestead 0.3.1 | abcdef\n").unwrap();
        std::fs::write(
            hs_dir.join("README.md"),
            "# Homestead\nPress H on foot to browse homes and garages.\n",
        )
        .unwrap();
        std::fs::write(
            ctx.paths.bin_scripts_dir().join("custom_radar.luau"),
            "-- Custom Radar Enhancer v2.1.0\n-- Press Ctrl+Alt+R to toggle radar zoom mode.\nlocal x = 1\n",
        )
        .unwrap();

        // 1. Default prefs have online updates ON, local versions detected cleanly
        let list = handle("list", json!({}), &ctx).unwrap();
        assert_eq!(list["online_updates_enabled"], true);
        let mods_arr = list["mods"].as_array().unwrap();
        let ker = mods_arr.iter().find(|m| m["id"] == "kerosene").unwrap();
        assert_eq!(ker["version"], "0.15.0-alpha");
        assert_eq!(ker["effective_update_source"]["is_builtin"], true);
        let hs = mods_arr.iter().find(|m| m["id"] == "homestead").unwrap();
        assert_eq!(hs["version"], "0.3.1");
        let cr = mods_arr.iter().find(|m| m["id"] == "custom-radar").unwrap();
        assert_eq!(cr["version"], "2.1.0");

        // 2. Toggle Online Updates OFF -> mods:check_updates hard-skips with zero network calls!
        let off = handle("set_online_updates_enabled", json!({ "enabled": false }), &ctx).unwrap();
        assert_eq!(off["enabled"], false);
        let chk = handle("check_updates", json!({}), &ctx).unwrap();
        assert_eq!(chk["enabled"], false);
        assert_eq!(chk["skipped"], true);
        assert_eq!(chk["checked_count"], 0);

        // 3. Configure custom update source on custom-radar & verify preservation across rescan!
        let set_src = handle(
            "set_update_source",
            json!({
                "mod_id": "custom-radar",
                "source": {
                    "kind": "github_release",
                    "repo": "https://github.com/example-user/custom-radar",
                    "include_prereleases": true
                }
            }),
            &ctx,
        )
        .unwrap();
        assert_eq!(set_src["effective_update_source"]["is_custom"], true);
        assert_eq!(
            set_src["update_source"]["repo"],
            "example-user/custom-radar"
        );

        let rescanned = handle("rescan", json!({}), &ctx).unwrap();
        let cr_after = rescanned["mods"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["id"] == "custom-radar")
            .unwrap();
        assert_eq!(cr_after["update_source"]["repo"], "example-user/custom-radar");
        assert_eq!(cr_after["effective_update_source"]["is_custom"], true);

        // Clearing custom update source resets cleanly
        let cleared = handle(
            "set_update_source",
            json!({ "mod_id": "custom-radar", "source": null }),
            &ctx,
        )
        .unwrap();
        assert!(cleared["update_source"].is_null());

        // 4. Usage Guides: general Mod Manager guide + curated Homestead + dynamic custom-radar
        let general = handle("get_usage_guide", json!({}), &ctx).unwrap();
        assert!(general["sections"].as_array().unwrap().len() >= 5);
        assert!(!general["quick_hotkeys"].as_array().unwrap().is_empty());

        let hs_guide = handle("get_usage_guide", json!({ "mod_id": "homestead" }), &ctx).unwrap();
        assert_eq!(hs_guide["curated"], true);
        assert!(hs_guide["doc_files"].as_array().unwrap().iter().any(|d| d["rel_path"] == "bin/mods/Homestead/README.md"));

        let cr_guide = handle("get_usage_guide", json!({ "mod_id": "custom-radar" }), &ctx).unwrap();
        assert_eq!(cr_guide["curated"], false);
        assert!(cr_guide["hotkeys"].as_array().unwrap().iter().any(|h| h["keys"] == json!(["Ctrl", "Alt", "R"])));

        // 5. open_release_url rejects non-HTTPS URLs cleanly
        let bad_url = handle("open_release_url", json!({ "url": "http://example.com/bad" }), &ctx).unwrap_err();
        assert_eq!(bad_url.code, ErrorCode::Validation);
    }
}
