use crate::core::backup;
use crate::core::ini_patch::parse_ini;
use crate::core::paths::LauncherPaths;
use crate::ipc::dispatch::AppContext;
use crate::ipc::protocol::{ApiError, ApiResult};
use crate::services::mods::discovery::{
    check_inactive_loaders_for_bin_paths, discover_and_reconcile,
};
use crate::services::mods::registry::{
    FileRoot, ModOrigin, ModRecord, ModTransactionSummary, ToggleMode, save_registry,
};
use crate::services::mods::vmod;
use chrono::Utc;
use serde_json::{Value, json};
use std::fs::OpenOptions;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static UNINSTALL_TX_SEQ: AtomicU64 = AtomicU64::new(1);

/// Non-destructively enables or disables a mod across `mods/.disabled/`, `plugins/.disabled/`,
/// `scripts/.disabled/`, `packages/.disabled/<id>/`, or `.launcher/disabled-staging/<mod_id>/`
/// (for recursive-scan folders like `mods/stream/` and `mods/textures/`).
///
/// Key safety guarantees (#21.5, #23):
/// - `423 LOCKED` while `larp.exe` / `playing` lock is active.
/// - Read-only `<game>` invariant: NEVER touches `FileRoot::Game` files!
/// - Preserves `bin/.vise-mods-manifest.json` record on disable (removed only on uninstall).
/// - Pre-checks file unlock + basename collisions before moving; unwinds all moves on partial failure.
/// - Returns `prompt_enable_bindings: true` when disabling `truekeys` while `bindings.ini` has `Enabled = 0`.
/// - Returns bidirectional dependency & inactive-loader prompts!
pub fn toggle_mod(
    ctx: &AppContext,
    mod_id: &str,
    enable: bool,
    force_deps: bool,
    also_enable_loaders: &[String],
) -> ApiResult<Value> {
    if ctx.locks.is_game_running() {
        return Err(ApiError::locked(
            "Cannot enable or disable mods while the game is running",
        ));
    }

    let mut reg = discover_and_reconcile(&ctx.paths);
    let idx = reg
        .mods
        .iter()
        .position(|m| m.id.eq_ignore_ascii_case(mod_id))
        .ok_or_else(|| ApiError::not_found(format!("Mod `{mod_id}` not found")))?;

    if reg.mods[idx].id == "vise-core" {
        return Err(ApiError::validation(
            "VISE Core runtime cannot be toggled from Mod Manager (use Launch Hub Full Vanilla mode to temporarily pause xinput1_4.dll).",
        ));
    }

    // Reverse-dependency check when disabling
    if !enable && !force_deps {
        let dependents = find_enabled_dependents(&reg.mods, &reg.mods[idx]);
        if !dependents.is_empty() {
            return Ok(json!({
                "applied": false,
                "requires_confirmation": true,
                "mod_id": reg.mods[idx].id,
                "dependent_mods": dependents,
                "message": format!(
                    "{} enabled mod(s) depend on `{}`. Confirm to disable anyway.",
                    dependents.len(),
                    reg.mods[idx].display_name
                ),
            }));
        }
    }

    // If already in target state, still check inactive loaders when enabling
    if reg.mods[idx].enabled == enable {
        let inactive = if enable {
            let bin_paths: Vec<String> = reg.mods[idx]
                .owned_files
                .iter()
                .filter(|f| f.root == FileRoot::Bin)
                .map(|f| f.rel_path.clone())
                .collect();
            check_inactive_loaders_for_bin_paths(&ctx.paths, &bin_paths)
        } else {
            Vec::new()
        };
        return Ok(json!({
            "applied": true,
            "changed": false,
            "mod_id": reg.mods[idx].id,
            "enabled": enable,
            "inactive_loader_warnings": inactive,
            "inactive_loaders": inactive,
        }));
    }

    // Special whole-directory toggle for VISE Packages (`bin/packages/<id>` <-> `bin/packages/.disabled/<id>`)
    if reg.mods[idx].origin == ModOrigin::VisePackage {
        toggle_vise_package_dir(&ctx.paths, &mut reg.mods[idx], enable)?;
    } else {
        toggle_individual_files(&ctx.paths, &mut reg.mods[idx], enable)?;
    }

    reg.mods[idx].enabled = enable;
    reg.mods[idx].updated_at_utc = Utc::now().to_rfc3339();
    save_registry(ctx, &reg)?;

    // Optionally auto-enable requested inactive loaders (e.g. user clicked 1-click "Enable vise-vfs.asi")
    let mut enabled_loaders = Vec::new();
    if enable && !also_enable_loaders.is_empty() {
        for loader_id in also_enable_loaders {
            if !loader_id.eq_ignore_ascii_case(mod_id) {
                if let Ok(res) = toggle_mod(ctx, loader_id, true, true, &[]) {
                    if res.get("applied").and_then(|v| v.as_bool()) == Some(true) {
                        enabled_loaders.push(loader_id.clone());
                    }
                }
            }
        }
    }

    let inactive_loader_warnings = if enable {
        let bin_paths: Vec<String> = reg.mods[idx]
            .owned_files
            .iter()
            .filter(|f| f.root == FileRoot::Bin)
            .map(|f| f.rel_path.clone())
            .collect();
        check_inactive_loaders_for_bin_paths(&ctx.paths, &bin_paths)
    } else {
        Vec::new()
    };

    // TrueKeys <-> bindings.ini dead-KBM guardrail (#11/#13/#14)
    let prompt_enable_bindings =
        !enable && reg.mods[idx].id == "truekeys" && is_bindings_disabled(&ctx.paths);
    let truekeys_bindings_notice = enable && reg.mods[idx].id == "truekeys";

    let mut notes = Vec::new();
    if !enable && reg.mods[idx].id == "wardrobe-studio" {
        if is_mandy_voice_redirect_on(&ctx.paths) {
            notes.push(
                "Note: bin/mods/mandy-voice.ini has redirect=on and may still redirect rebuilt archives in bin/mods/rpf/."
                    .to_string(),
            );
        }
    }

    Ok(json!({
        "applied": true,
        "changed": true,
        "mod_id": reg.mods[idx].id,
        "enabled": enable,
        "prompt_enable_bindings": prompt_enable_bindings,
        "truekeys_bindings_notice": truekeys_bindings_notice,
        "inactive_loader_warnings": inactive_loader_warnings,
        "inactive_loaders": inactive_loader_warnings,
        "enabled_loaders": enabled_loaders,
        "notes": notes,
    }))
}

fn toggle_vise_package_dir(
    paths: &LauncherPaths,
    mod_rec: &mut ModRecord,
    enable: bool,
) -> ApiResult<()> {
    let folder_name = mod_rec
        .owned_files
        .first()
        .and_then(|f| f.rel_path.strip_prefix("packages/"))
        .and_then(|r| r.split('/').next())
        .unwrap_or(&mod_rec.id)
        .to_string();

    let active_dir = paths.bin_packages_dir().join(&folder_name);
    let disabled_parent = paths.bin_packages_dir().join(".disabled");
    let disabled_dir = disabled_parent.join(&folder_name);

    paths.assert_writable_launcher_target(&active_dir)?;
    paths.assert_writable_launcher_target(&disabled_dir)?;

    let (src, dst) = if enable {
        (&disabled_dir, &active_dir)
    } else {
        (&active_dir, &disabled_dir)
    };

    if !src.is_dir() {
        return Err(ApiError::not_found(format!(
            "Package folder not found at {}",
            src.display()
        )));
    }
    if dst.exists() {
        return Err(ApiError::conflict(format!(
            "Collision: destination package folder already exists at {}",
            dst.display()
        )));
    }
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent)?;
    }

    std::fs::rename(src, dst).map_err(|e| {
        ApiError::io(format!(
            "Failed moving package {} -> {}: {e}",
            src.display(),
            dst.display()
        ))
    })?;

    for f in &mut mod_rec.owned_files {
        if enable {
            f.disabled_rel_path = None;
        } else if let Some(rest) = f.rel_path.strip_prefix("packages/") {
            f.disabled_rel_path = Some(format!("packages/.disabled/{rest}"));
        }
    }
    Ok(())
}

fn toggle_individual_files(
    paths: &LauncherPaths,
    mod_rec: &mut ModRecord,
    enable: bool,
) -> ApiResult<()> {
    let mut plan: Vec<(usize, PathBuf, PathBuf, Option<String>)> = Vec::new();

    for (i, f) in mod_rec.owned_files.iter().enumerate() {
        // Hard invariant: NEVER move `<game>` files or `Stay` files!
        if f.root != FileRoot::Bin || f.toggle_mode == ToggleMode::Stay {
            continue;
        }
        let Some(active_abs) = f.active_path(paths) else {
            continue;
        };
        let Some((dis_abs, dis_rel)) = f.compute_disabled_target(&mod_rec.id, paths) else {
            continue;
        };
        paths.assert_writable_launcher_target(&active_abs)?;
        paths.assert_writable_launcher_target(&dis_abs)?;

        let (src, dst, next_dis) = if enable {
            let cur_dis = f
                .disabled_rel_path
                .as_ref()
                .map(|r| {
                    if r.starts_with(".launcher/") {
                        paths.root().join(r.replace('/', std::path::MAIN_SEPARATOR_STR))
                    } else {
                        paths.bin_dir().join(r.replace('/', std::path::MAIN_SEPARATOR_STR))
                    }
                })
                .unwrap_or_else(|| dis_abs.clone());
            (cur_dis, active_abs, None)
        } else {
            (active_abs, dis_abs, Some(dis_rel))
        };

        if !src.is_file() {
            // Skip files already in target location
            if dst.is_file() {
                continue;
            }
            continue;
        }
        if dst.exists() {
            return Err(ApiError::conflict(format!(
                "Cannot toggle `{}`: destination already exists at {}",
                mod_rec.id,
                paths.rel_to_root(&dst)
            )));
        }
        ensure_file_unlocked(&src)?;
        plan.push((i, src, dst, next_dis));
    }

    if plan.is_empty() {
        return Err(ApiError::not_found(format!(
            "No toggleable entry files found on disk for `{}`",
            mod_rec.id
        )));
    }

    // Execute moves transactionally; unwind all prior moves on any error
    let mut completed: Vec<(usize, PathBuf, PathBuf, Option<String>)> = Vec::new();
    for (idx, src, dst, next_dis) in plan {
        if let Some(parent) = dst.parent() {
            if let Err(e) = std::fs::create_dir_all(parent) {
                unwind_moves(&completed);
                return Err(ApiError::io(e.to_string()));
            }
        }
        if let Err(e) = std::fs::rename(&src, &dst) {
            unwind_moves(&completed);
            return Err(ApiError::io(format!(
                "Failed moving {} -> {}: {e}",
                src.display(),
                dst.display()
            )));
        }
        completed.push((idx, src, dst, next_dis));
    }

    // Update registry metadata and prune empty disabled-staging directories
    for (idx, src, _dst, next_dis) in &completed {
        mod_rec.owned_files[*idx].disabled_rel_path = next_dis.clone();
        if enable {
            prune_empty_parents(src, &paths.disabled_staging_dir());
        }
    }

    Ok(())
}

fn unwind_moves(completed: &[(usize, PathBuf, PathBuf, Option<String>)]) {
    for (_, orig_src, moved_dst, _) in completed.iter().rev() {
        let _ = std::fs::rename(moved_dst, orig_src);
    }
}

/// Safe, rollbackable uninstall.
/// - Hard-blocks `ModOrigin::ViseCore` (`Validation`).
/// - Hard-blocks `has_external_game_files == true` (`403 EXTERNAL_GAME_FILES`, #21.5).
/// - Preserves `preserve_on_uninstall` files (configs, `.data/`) and SHA-256-modified files
///   unless `remove_user_data == true`.
/// - Removes `.vmod` entry from `bin/.vise-mods-manifest.json` (deleting manifest if empty).
pub fn uninstall_mod(
    ctx: &AppContext,
    mod_id: &str,
    remove_user_data: bool,
    force_deps: bool,
) -> ApiResult<Value> {
    if ctx.locks.is_game_running() {
        return Err(ApiError::locked(
            "Cannot uninstall mods while the game is running",
        ));
    }

    let mut reg = discover_and_reconcile(&ctx.paths);
    let idx = reg
        .mods
        .iter()
        .position(|m| m.id.eq_ignore_ascii_case(mod_id))
        .ok_or_else(|| ApiError::not_found(format!("Mod `{mod_id}` not found")))?;

    let target = reg.mods[idx].clone();

    if target.origin == ModOrigin::ViseCore {
        return Err(ApiError::validation(format!(
            "`{}` is part of VISE Core and cannot be uninstalled via Mod Manager (use Disable instead).",
            target.display_name
        )));
    }

    // Hard Read-Only `<game>` Invariant (#21.5 / #23.1)
    if target.has_external_game_files
        || target.owned_files.iter().any(|f| f.root == FileRoot::Game)
    {
        let game_count = target
            .owned_files
            .iter()
            .filter(|f| f.root == FileRoot::Game)
            .count();
        return Err(ApiError::external_game_files(format!(
            "`{}` owns {game_count} file(s) inside read-only <game> directory. Uninstall via its official installer (`ws-setup`) to avoid leaving <game> half-uninstalled; you can still disable its bin/ plugins safely here.",
            target.display_name
        ))
        .with_details(json!({
            "mod_id": target.id,
            "game_files_count": game_count,
            "external_manifest_path": target.source.external_manifest_path,
            "external_backup_path": target.source.external_backup_path,
        })));
    }

    if !force_deps {
        let dependents = find_enabled_dependents(&reg.mods, &target);
        if !dependents.is_empty() {
            return Ok(json!({
                "uninstalled": false,
                "requires_confirmation": true,
                "mod_id": target.id,
                "dependent_mods": dependents,
            }));
        }
    }

    // Plan deletions & snapshot files first so uninstall can be rolled back
    let mut to_delete: Vec<(String, PathBuf)> = Vec::new();
    let mut preserved: Vec<Value> = Vec::new();
    let mut missing: Vec<String> = Vec::new();

    for f in &target.owned_files {
        if f.root == FileRoot::Game {
            continue;
        }
        let Some(current_path) = f.resolve_current_path(&target.id, &ctx.paths) else {
            missing.push(f.display_rel_path());
            continue;
        };
        ctx.paths.assert_writable_launcher_target(&current_path)?;

        if f.preserve_on_uninstall && !remove_user_data {
            preserved.push(json!({
                "path": f.display_rel_path(),
                "reason": "user config or save data preserved",
            }));
            continue;
        }
        if let Some(ref exp_sha) = f.sha256_installed {
            if !remove_user_data {
                if let Ok(actual_sha) = crate::core::config_io::sha256_file(&current_path) {
                    if !actual_sha.eq_ignore_ascii_case(exp_sha) {
                        preserved.push(json!({
                            "path": f.display_rel_path(),
                            "reason": "modified since install",
                        }));
                        continue;
                    }
                }
            }
        }
        ensure_file_unlocked(&current_path)?;
        to_delete.push((f.display_rel_path(), current_path));
    }

    let snapshot_paths: Vec<PathBuf> = to_delete.iter().map(|(_, p)| p.clone()).collect();
    let snapshot_id = if !snapshot_paths.is_empty() {
        Some(backup::create_backup_bundle(
            &ctx.paths,
            &snapshot_paths,
            "mods",
            &format!("uninstall_{}", target.id),
            "mod_snapshot",
            false,
        )?)
    } else {
        None
    };

    let mut removed = Vec::new();
    for (display, abs) in &to_delete {
        if abs.is_file() {
            std::fs::remove_file(abs)?;
            removed.push(display.clone());
            prune_empty_mod_parents(abs, &ctx.paths);
        }
    }

    // If `.vmod`, remove entry from `bin/.vise-mods-manifest.json` (deleting file when empty)
    if target.origin == ModOrigin::Vmod {
        let mut vmods = vmod::read_vmod_manifest(&ctx.paths)?;
        vmods.retain(|m| !m.id.eq_ignore_ascii_case(&target.id));
        vmod::write_vmod_manifest(ctx, &vmods)?;
    }

    let tx_id = format!(
        "uninst_{}_{:02}",
        Utc::now().format("%Y%m%d-%H%M%SZ"),
        UNINSTALL_TX_SEQ.fetch_add(1, Ordering::Relaxed)
    );
    reg.mods.remove(idx);
    reg.transactions.insert(
        0,
        ModTransactionSummary {
            tx_id: tx_id.clone(),
            created_at_utc: Utc::now().to_rfc3339(),
            kind: "uninstall".to_string(),
            mod_id: target.id.clone(),
            mod_name: target.display_name.clone(),
            snapshot_id: snapshot_id.clone(),
            created_files: Vec::new(),
            overwritten_files: Vec::new(),
            removed_files: removed.clone(),
            rolled_back: false,
        },
    );
    save_registry(ctx, &reg)?;

    let prompt_enable_bindings = target.id == "truekeys" && is_bindings_disabled(&ctx.paths);

    Ok(json!({
        "uninstalled": true,
        "tx_id": tx_id,
        "mod_id": target.id,
        "snapshot_id": snapshot_id,
        "removed": removed,
        "preserved": preserved,
        "missing": missing,
        "prompt_enable_bindings": prompt_enable_bindings,
    }))
}

pub fn find_enabled_dependents(all_mods: &[ModRecord], target: &ModRecord) -> Vec<Value> {
    let mut deps = Vec::new();
    for m in all_mods {
        if !m.enabled || m.id.eq_ignore_ascii_case(&target.id) {
            continue;
        }
        let explicit = m
            .dependencies
            .iter()
            .any(|d| d.eq_ignore_ascii_case(&target.id));
        let implicit = match target.id.as_str() {
            "vise-luau" => m.has_luau_scripts(),
            "vise-vfs" => m.has_stream_files(),
            "vise-textures" => m.has_texture_files(),
            _ => false,
        };
        if explicit || implicit {
            deps.push(json!({
                "id": m.id,
                "display_name": m.display_name,
            }));
        }
    }
    deps
}

pub fn ensure_file_unlocked(path: &Path) -> ApiResult<()> {
    if !path.is_file() {
        return Ok(());
    }
    OpenOptions::new().read(true).write(true).open(path).map_err(|e| {
        ApiError::locked(format!(
            "File `{}` is currently locked by another process ({e}). Close the game and retry.",
            path.display()
        ))
    })?;
    Ok(())
}

fn is_bindings_disabled(paths: &LauncherPaths) -> bool {
    let Ok(bytes) = std::fs::read(paths.bindings_ini()) else {
        return false;
    };
    let parsed = parse_ini(&bytes);
    parsed
        .get_flat("enabled")
        .is_some_and(|v| v == "0" || v.eq_ignore_ascii_case("false") || v.eq_ignore_ascii_case("off"))
}

fn is_mandy_voice_redirect_on(paths: &LauncherPaths) -> bool {
    let p = paths.bin_mods_dir().join("mandy-voice.ini");
    let Ok(bytes) = std::fs::read(p) else {
        return false;
    };
    let parsed = parse_ini(&bytes);
    parsed
        .get_flat("redirect")
        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("on") || v.eq_ignore_ascii_case("true"))
}

fn prune_empty_parents(removed_file: &Path, stop_at: &Path) {
    let mut cur = removed_file.parent();
    while let Some(dir) = cur {
        if dir == stop_at || !dir.starts_with(stop_at) {
            break;
        }
        if std::fs::remove_dir(dir).is_err() {
            break;
        }
        cur = dir.parent();
    }
}

fn prune_empty_mod_parents(removed_file: &Path, paths: &LauncherPaths) {
    let protected_dirs = [
        paths.bin_dir(),
        paths.bin_mods_dir(),
        paths.bin_mods_dir().join(".disabled"),
        paths.bin_mods_dir().join("stream"),
        paths.bin_plugins_dir(),
        paths.bin_plugins_dir().join(".disabled"),
        paths.bin_scripts_dir(),
        paths.bin_scripts_dir().join(".disabled"),
        paths.bin_scripts_dir().join("lib"),
        paths.bin_packages_dir(),
        paths.bin_packages_dir().join(".disabled"),
        paths.disabled_staging_dir(),
    ];
    let mut cur = removed_file.parent();
    while let Some(dir) = cur {
        if protected_dirs.iter().any(|p| p == dir) {
            break;
        }
        if std::fs::remove_dir(dir).is_err() {
            break;
        }
        cur = dir.parent();
    }
}
