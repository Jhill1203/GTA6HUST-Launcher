use crate::core::backup;
use crate::core::config_io::{atomic_replace_raw, sha256_bytes, sha256_file};
use crate::core::paths::LauncherPaths;
use crate::ipc::dispatch::AppContext;
use crate::ipc::protocol::{ApiError, ApiResult};
use crate::services::mods::discovery::{
    check_inactive_loaders_for_bin_paths, classify_bin_rel_role_and_toggle, discover_and_reconcile,
    infer_loader_kind,
};
use crate::services::mods::pe_inspect::{
    PeInspectResult, inspect_pe_bytes, is_forbidden_core_binary, is_known_stream_extension,
    is_rsc8_stream_bytes,
};
use crate::services::mods::registry::{
    FileRoot, LoaderKind, ModOrigin, ModRecord, ModSource, ModTransactionSummary, OwnedFile,
    ToggleMode, sanitize_mod_id, save_registry,
};
use crate::services::mods::toggle::{ensure_file_unlocked, toggle_mod};
use crate::services::mods::vmod::{
    self, MAX_VMOD_ENTRY_BYTES, MAX_VMOD_FILES, MAX_VMOD_TOTAL_BYTES, VmodManifestRecord,
    VmodMetadata, normalize_archive_relpath,
};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use walkdir::WalkDir;

static STAGE_SEQ: AtomicU64 = AtomicU64::new(1);

const MAX_ARCHIVE_FILES: usize = 2048;
const MAX_ARCHIVE_TOTAL_BYTES: u64 = 1024 * 1024 * 1024; // 1 GiB (supports large RPF mods safely)

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StagedFileEntry {
    pub staged_rel: String,
    pub target_bin_rel: String,
    /// Root-relative display path (`bin/...`) for UI preview tables.
    #[serde(default)]
    pub rel_path: String,
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub status: String,
    pub size_bytes: u64,
    pub sha256: String,
    pub requires_target_choice: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pe_info: Option<PeInspectResult>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CollisionEntry {
    pub target_bin_rel: String,
    #[serde(default)]
    pub rel_path: String,
    /// `"vise_core_conflict" | "mod_conflict" | "same_mod_update" | "disk_conflict"`
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_mod_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_mod_name: Option<String>,
    #[serde(default)]
    pub owner: String,
    pub blocked: bool,
    pub existing_sha256: Option<String>,
    pub incoming_sha256: String,
    pub identical: bool,
    pub user_modified_since_install: bool,
    #[serde(default)]
    pub user_modified: bool,
    #[serde(default)]
    pub recommended: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StagePlan {
    pub tx_id: String,
    pub created_at_utc: String,
    pub source_kind: String,
    pub source_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archive_sha256: Option<String>,
    pub mod_id: String,
    pub display_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    pub origin: ModOrigin,
    pub loader_kind: LoaderKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vmod_meta: Option<VmodMetadata>,
    pub files: Vec<StagedFileEntry>,
    pub collisions: Vec<CollisionEntry>,
    #[serde(default)]
    pub hard_blocks: Vec<Value>,
    #[serde(default)]
    pub pe_classifications: Vec<Value>,
    pub warnings: Vec<String>,
    pub inactive_loader_warnings: Vec<Value>,
    #[serde(default)]
    pub inactive_loaders: Vec<Value>,
    pub has_blocked_collisions: bool,
    pub game_running_warning: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct RollbackRecord {
    pub tx_id: String,
    pub created_at_utc: String,
    pub mod_id: String,
    pub mod_name: String,
    pub snapshot_id: Option<String>,
    pub created_bin_files: Vec<(String, String)>, // (bin_rel, sha256)
    pub overwritten_bin_files: Vec<String>,
    pub previous_mod_record: Option<ModRecord>,
    pub previous_vmod_manifest: Option<Vec<VmodManifestRecord>>,
    pub was_vmod: bool,
}

/// Stage `.vmod`, `.zip`, `.7z`, loose files, or a folder into `.launcher/staging/<tx_id>/`,
/// inspect PE/vmod/packages, run collision pre-checks and inactive-loader checks, and return a
/// full preview plan without touching `bin/`.
pub fn stage_install(ctx: &AppContext, raw_paths: &[String]) -> ApiResult<StagePlan> {
    if raw_paths.is_empty() {
        return Err(ApiError::validation("No files or archives provided to stage"));
    }

    let input_paths: Vec<PathBuf> = raw_paths.iter().map(PathBuf::from).collect();
    for p in &input_paths {
        if !p.exists() {
            return Err(ApiError::not_found(format!(
                "Source path does not exist: {}",
                p.display()
            )));
        }
    }

    let tx_id = format!(
        "tx_{}_{:02}",
        Utc::now().format("%Y%m%d-%H%M%SZ"),
        STAGE_SEQ.fetch_add(1, Ordering::Relaxed)
    );
    let stage_root = ctx.paths.staging_dir().join(&tx_id);
    let payload_dir = stage_root.join("payload");
    ctx.paths.assert_writable_launcher_target(&stage_root)?;
    std::fs::create_dir_all(&payload_dir)?;

    let res = build_stage_plan(ctx, &tx_id, &payload_dir, &input_paths);
    match res {
        Ok(plan) => {
            let plan_bytes = serde_json::to_vec_pretty(&plan)
                .map_err(|e| ApiError::internal(e.to_string()))?;
            std::fs::write(stage_root.join("stage-plan.json"), plan_bytes)?;
            Ok(plan)
        }
        Err(err) => {
            let _ = std::fs::remove_dir_all(&stage_root);
            Err(err)
        }
    }
}

fn build_stage_plan(
    ctx: &AppContext,
    tx_id: &str,
    payload_dir: &Path,
    inputs: &[PathBuf],
) -> ApiResult<StagePlan> {
    let mut warnings = Vec::new();
    let mut vmod_meta: Option<VmodMetadata> = None;
    let mut origin = ModOrigin::LauncherInstalled;
    let mut source_kind = "loose".to_string();
    let mut source_name = inputs[0]
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("mod")
        .to_string();
    let mut archive_sha256: Option<String> = None;
    let mut raw_entries: BTreeMap<String, Vec<u8>> = BTreeMap::new();

    if inputs.len() == 1 && inputs[0].is_file() {
        let src = &inputs[0];
        let ext = src
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();

        if ext == "vmod" || (ext == "zip" && zip_contains_vmod_json(src)) {
            source_kind = "vmod".to_string();
            archive_sha256 = sha256_file(src).ok();
            let (meta, payloads) = vmod::parse_vmod_zip(src)?;
            vmod::enforce_min_vise_version(&ctx.paths, &meta)?;
            // Check declared vmod dependencies against installed mods
            let reg = discover_and_reconcile(&ctx.paths);
            for dep in &meta.depends {
                if !reg.mods.iter().any(|m| m.id.eq_ignore_ascii_case(dep)) {
                    warnings.push(format!(
                        "Dependency `{dep}` declared by .vmod is not currently installed."
                    ));
                }
            }
            origin = ModOrigin::Vmod;
            vmod_meta = Some(meta);
            raw_entries = payloads;
        } else if ext == "zip" {
            source_kind = "zip".to_string();
            archive_sha256 = sha256_file(src).ok();
            raw_entries = extract_generic_zip(src)?;
        } else if ext == "7z" {
            source_kind = "7z".to_string();
            archive_sha256 = sha256_file(src).ok();
            raw_entries = extract_generic_7z(src)?;
        } else {
            let bytes = std::fs::read(src)?;
            raw_entries.insert(source_name.clone(), bytes);
        }
    } else if inputs.len() == 1 && inputs[0].is_dir() {
        source_kind = "folder".to_string();
        raw_entries = collect_folder_entries(&inputs[0])?;
    } else {
        source_kind = "loose".to_string();
        source_name = format!("{} loose files", inputs.len());
        for p in inputs {
            if p.is_file() {
                let name = p
                    .file_name()
                    .and_then(|n| n.to_str())
                    .ok_or_else(|| ApiError::validation("Invalid loose filename"))?;
                let norm = normalize_archive_relpath(name)
                    .ok_or_else(|| ApiError::validation(format!("Unsafe filename `{name}`")))?;
                raw_entries.insert(norm, std::fs::read(p)?);
            }
        }
    }

    if raw_entries.is_empty() {
        return Err(ApiError::validation("Archive or selection contains no installable files"));
    }

    // For non-vmod archives, strip single outer wrapper folder and/or leading `bin/` prefix
    let normalized_entries = if vmod_meta.is_some() {
        raw_entries
    } else {
        strip_wrapper_and_bin_prefix(raw_entries)
    };

    // Detect `vise.mod.json` VISE package inside generic zip/7z/folder
    let vise_pkg_info = if vmod_meta.is_none() {
        detect_vise_package_manifest(&normalized_entries)?
    } else {
        None
    };

    if vise_pkg_info.is_some() {
        origin = ModOrigin::VisePackage;
    }

    let mut staged_files: Vec<StagedFileEntry> = Vec::new();
    for (rel, bytes) in &normalized_entries {
        let low = rel.to_ascii_lowercase();
        let file_name = Path::new(rel)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(rel);

        // Hard-block core binaries!
        if is_forbidden_core_binary(file_name) {
            return Err(ApiError::validation(format!(
                "Refusing to install protected core binary `{file_name}`. Core port/VISE binaries cannot be overwritten via Mod Manager."
            )));
        }

        let ext = Path::new(rel)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();

        let pe_info = if ext == "asi" || ext == "dll" {
            Some(inspect_pe_bytes(bytes, &ext))
        } else {
            None
        };

        let (target_bin_rel, requires_target_choice) = if vmod_meta.is_some() {
            (rel.clone(), false)
        } else if let Some((ref pkg_id, _, _, ref pkg_prefix)) = vise_pkg_info {
            let sub = if pkg_prefix.is_empty() {
                rel.as_str()
            } else {
                rel.strip_prefix(pkg_prefix).unwrap_or(rel.as_str())
            };
            (format!("packages/{pkg_id}/{sub}"), false)
        } else {
            classify_target_destination(rel, &low, &ext, bytes, pe_info.as_ref(), &mut warnings)
        };

        // Ensure target path stays strictly inside bin/ and never escapes or enters <game>
        let dest_abs = ctx.paths.bin_dir().join(target_bin_rel.replace('/', std::path::MAIN_SEPARATOR_STR));
        ctx.paths.assert_writable_launcher_target(&dest_abs)?;

        // Check Luau 256 KiB warning
        if ext == "luau" && bytes.len() > 256 * 1024 {
            warnings.push(format!(
                "`{file_name}` is {} KiB (exceeds VISE's default 256 KiB max_source_bytes limit).",
                bytes.len() / 1024
            ));
        }

        // Write staged payload copy to `.launcher/staging/<tx_id>/payload/<rel>`
        let staged_abs = payload_dir.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
        if let Some(parent) = staged_abs.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&staged_abs, bytes)?;

        let (role_enum, _) =
            classify_bin_rel_role_and_toggle(&target_bin_rel.to_ascii_lowercase());
        let role_str = serde_json::to_value(role_enum)
            .ok()
            .and_then(|v| v.as_str().map(|s| s.to_string()))
            .unwrap_or_else(|| "asset".to_string());

        staged_files.push(StagedFileEntry {
            staged_rel: rel.clone(),
            rel_path: format!("bin/{target_bin_rel}"),
            target_bin_rel,
            role: role_str,
            status: "new".to_string(),
            size_bytes: bytes.len() as u64,
            sha256: sha256_bytes(bytes),
            requires_target_choice,
            pe_info,
        });
    }

    // Derive mod identity
    let (mod_id, display_name, version, author) = if let Some(ref vm) = vmod_meta {
        (
            vm.id.clone(),
            vm.name.clone(),
            Some(vm.version.clone()),
            Some(vm.author.clone()),
        )
    } else if let Some((pkg_id, pkg_name, pkg_ver, _)) = vise_pkg_info {
        (pkg_id, pkg_name, pkg_ver, None)
    } else {
        let stem = Path::new(&source_name)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(&source_name);
        (sanitize_mod_id(stem), stem.to_string(), None, None)
    };

    // Check max_scripts cap if installing new `.luau` scripts
    let incoming_luau = staged_files
        .iter()
        .filter(|f| {
            let l = f.target_bin_rel.to_ascii_lowercase();
            l.starts_with("scripts/") && !l.starts_with("scripts/lib/") && l.ends_with(".luau")
        })
        .count();
    if incoming_luau > 0 {
        let current = crate::services::mods::health::count_active_top_level_luau(&ctx.paths);
        if current + incoming_luau > 64 {
            warnings.push(format!(
                "Installing {incoming_luau} script(s) brings total to {} (exceeds default max_scripts = 64 in vise.ini).",
                current + incoming_luau
            ));
        }
    }

    // Build collision report against `.vise-install-manifest.json`, registered mods, and unmanaged disk files
    let reg = discover_and_reconcile(&ctx.paths);
    let collisions = detect_collisions(&ctx.paths, &reg.mods, &mod_id, &staged_files);
    let has_blocked_collisions = collisions.iter().any(|c| c.blocked);

    for f in &mut staged_files {
        if let Some(c) = collisions
            .iter()
            .find(|c| c.target_bin_rel.eq_ignore_ascii_case(&f.target_bin_rel))
        {
            f.status = if c.blocked {
                "blocked".to_string()
            } else {
                "collision".to_string()
            };
        }
    }

    let hard_blocks: Vec<Value> = collisions
        .iter()
        .filter(|c| c.blocked)
        .map(|c| {
            json!({
                "rel_path": c.rel_path,
                "reason": "Blocked by VISE Core manifest protection.",
            })
        })
        .collect();

    let pe_classifications: Vec<Value> = staged_files
        .iter()
        .filter_map(|f| {
            let pe = f.pe_info.as_ref()?;
            let fname = Path::new(&f.staged_rel)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(&f.staged_rel);
            Some(json!({
                "file": fname,
                "staged_rel": f.staged_rel,
                "recommended_target_dir": pe.recommended_target_dir,
                "classification": pe.classification,
                "exports_vise_plugin_init": pe.exports_vise_plugin_init,
                "exports_shvi_plugin_load": pe.exports_shvi_plugin_load,
                "imports_vicehook_dll": pe.imports_vicehook_dll,
                "imports_uikit_dll": pe.imports_uikit_dll,
                "ambiguous": f.requires_target_choice,
            }))
        })
        .collect();

    let bin_paths: Vec<String> = staged_files
        .iter()
        .map(|f| f.target_bin_rel.clone())
        .collect();
    let inactive_loader_warnings = check_inactive_loaders_for_bin_paths(&ctx.paths, &bin_paths);

    let preview_owned: Vec<OwnedFile> = staged_files
        .iter()
        .map(|f| {
            let (role, toggle_mode) =
                classify_bin_rel_role_and_toggle(&f.target_bin_rel.to_ascii_lowercase());
            OwnedFile {
                rel_path: f.target_bin_rel.clone(),
                root: FileRoot::Bin,
                role,
                sha256_installed: Some(f.sha256.clone()),
                size_bytes: f.size_bytes,
                toggle_mode,
                preserve_on_uninstall: false,
                disabled_rel_path: None,
            }
        })
        .collect();
    let loader_kind = if origin == ModOrigin::VisePackage {
        LoaderKind::VisePackage
    } else {
        infer_loader_kind(&preview_owned)
    };

    Ok(StagePlan {
        tx_id: tx_id.to_string(),
        created_at_utc: Utc::now().to_rfc3339(),
        source_kind,
        source_name,
        archive_sha256,
        mod_id,
        display_name,
        version,
        author,
        origin,
        loader_kind,
        vmod_meta,
        files: staged_files,
        collisions,
        hard_blocks,
        pe_classifications,
        warnings,
        inactive_loaders: inactive_loader_warnings.clone(),
        inactive_loader_warnings,
        has_blocked_collisions,
        game_running_warning: ctx.locks.is_game_running(),
    })
}

#[derive(Debug, Default, Deserialize)]
pub struct CommitResolutions {
    /// `"abort" | "backup_and_overwrite" | "update"`
    #[serde(default = "default_conflict_policy")]
    pub on_conflict: String,
    /// Optional overrides `staged_rel -> target_bin_rel` (e.g. choosing `plugins/foo.asi` vs `mods/foo.asi`)
    #[serde(default)]
    pub target_overrides: HashMap<String, String>,
    /// Optional loader IDs (e.g. `["vise-vfs"]`) to auto-enable right after install.
    #[serde(default)]
    pub enable_inactive_loaders: Vec<String>,
    #[serde(default)]
    pub mod_id: Option<String>,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
}

fn default_conflict_policy() -> String {
    "abort".to_string()
}

/// Atomically commits a staged installation transaction, snapshotting any overwritten files to
/// `.launcher/snapshots/<tx_id>/` and unwinding completely on any error.
pub fn commit_install(
    ctx: &AppContext,
    tx_id: &str,
    resolutions: CommitResolutions,
) -> ApiResult<Value> {
    if ctx.locks.is_game_running() {
        return Err(ApiError::locked(
            "Cannot install mods while the game is running",
        ));
    }

    let stage_root = ctx.paths.staging_dir().join(tx_id);
    let plan_path = stage_root.join("stage-plan.json");
    if !plan_path.is_file() {
        return Err(ApiError::not_found(format!(
            "Staged transaction `{tx_id}` not found"
        )));
    }
    let mut plan: StagePlan = serde_json::from_slice(&std::fs::read(&plan_path)?)
        .map_err(|e| ApiError::io(format!("Corrupt stage plan: {e}")))?;

    if let Some(id) = resolutions.mod_id {
        if !id.trim().is_empty() && plan.origin != ModOrigin::Vmod {
            plan.mod_id = sanitize_mod_id(&id);
        }
    }
    if let Some(name) = resolutions.display_name {
        if !name.trim().is_empty() {
            plan.display_name = name.trim().to_string();
        }
    }
    if let Some(ver) = resolutions.version {
        if !ver.trim().is_empty() {
            plan.version = Some(ver.trim().to_string());
        }
    }

    // Apply user target overrides (supports both full `staged_rel -> bin_rel` AND UI `filename -> "bin/plugins/" | "bin/mods/"`)
    for f in &mut plan.files {
        let fname = Path::new(&f.staged_rel)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&f.staged_rel)
            .to_string();
        if let Some(ov) = resolutions
            .target_overrides
            .get(&f.staged_rel)
            .or_else(|| resolutions.target_overrides.get(&fname))
        {
            let trimmed = ov.replace('\\', "/");
            let stripped = trimmed
                .strip_prefix("bin/")
                .unwrap_or(&trimmed)
                .to_string();
            let candidate = if stripped.ends_with('/') {
                format!("{stripped}{fname}")
            } else {
                stripped
            };
            let norm = normalize_archive_relpath(&candidate)
                .ok_or_else(|| ApiError::validation(format!("Unsafe target override `{ov}`")))?;
            let out_name = Path::new(&norm)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(&norm);
            if is_forbidden_core_binary(out_name) {
                return Err(ApiError::validation(format!(
                    "Refusing core binary target `{norm}`"
                )));
            }
            f.target_bin_rel = norm.clone();
            f.rel_path = format!("bin/{norm}");
        }
    }

    let mut reg = discover_and_reconcile(&ctx.paths);
    let collisions = detect_collisions(&ctx.paths, &reg.mods, &plan.mod_id, &plan.files);

    if collisions.iter().any(|c| c.blocked) {
        return Err(ApiError::conflict(
            "Installation blocked: one or more files collide with protected VISE Core binaries.",
        )
        .with_details(json!({ "collisions": collisions })));
    }

    let allow_overwrite = matches!(
        resolutions.on_conflict.as_str(),
        "backup_and_overwrite" | "backup_overwrite" | "update" | "update_snapshot"
    );
    if !collisions.is_empty() && !allow_overwrite {
        return Err(ApiError::conflict(format!(
            "Installation aborted due to {} file collision(s). Choose `backup_and_overwrite` or `update` to proceed.",
            collisions.len()
        ))
        .with_details(json!({ "collisions": collisions })));
    }

    // Verify all targets are writable, not inside <game>, and unlocked before writing a single byte!
    let mut existing_targets: Vec<PathBuf> = Vec::new();
    let mut write_plan: Vec<(PathBuf, PathBuf, &StagedFileEntry)> = Vec::new();
    let payload_dir = stage_root.join("payload");

    for f in &plan.files {
        let src_staged = payload_dir.join(f.staged_rel.replace('/', std::path::MAIN_SEPARATOR_STR));
        if !src_staged.is_file() {
            return Err(ApiError::io(format!(
                "Staged payload missing: {}",
                f.staged_rel
            )));
        }
        let dest = ctx.paths.bin_dir().join(f.target_bin_rel.replace('/', std::path::MAIN_SEPARATOR_STR));
        ctx.paths.assert_writable_launcher_target(&dest)?;
        if dest.is_file() {
            ensure_file_unlocked(&dest)?;
            existing_targets.push(dest.clone());
        }
        write_plan.push((src_staged, dest, f));
    }

    // Snapshot any existing files that will be overwritten
    let snapshot_id = if !existing_targets.is_empty() {
        Some(backup::create_backup_bundle(
            &ctx.paths,
            &existing_targets,
            "mods",
            &format!("install_{}", plan.mod_id),
            "mod_snapshot",
            false,
        )?)
    } else {
        None
    };

    let previous_mod_record = reg
        .mods
        .iter()
        .find(|m| m.id.eq_ignore_ascii_case(&plan.mod_id))
        .cloned();
    let previous_vmod_manifest = if plan.origin == ModOrigin::Vmod {
        Some(vmod::read_vmod_manifest(&ctx.paths)?)
    } else {
        None
    };

    // Execute writes atomically with full unwind on error
    let mut created_files: Vec<(String, String)> = Vec::new();
    let mut overwritten_files: Vec<(String, PathBuf, Vec<u8>)> = Vec::new();

    for (src_staged, dest, entry) in &write_plan {
        let bytes = std::fs::read(src_staged)?;
        let existed = dest.is_file();
        let old_bytes = if existed {
            Some(std::fs::read(dest)?)
        } else {
            None
        };

        if let Err(err) = atomic_replace_raw(dest, &bytes) {
            // Unwind everything written so far
            for (rel, _) in &created_files {
                let p = ctx.paths.bin_dir().join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
                let _ = std::fs::remove_file(p);
            }
            for (_, path, orig) in &overwritten_files {
                let _ = atomic_replace_raw(path, orig);
            }
            return Err(err);
        }

        if let Some(orig) = old_bytes {
            overwritten_files.push((entry.target_bin_rel.clone(), dest.clone(), orig));
        } else {
            created_files.push((entry.target_bin_rel.clone(), entry.sha256.clone()));
        }
    }

    // Persist rollback metadata in `.launcher/snapshots/<tx_id>/rollback.json`
    let rollback_dir = ctx.paths.snapshots_dir().join(tx_id);
    std::fs::create_dir_all(&rollback_dir)?;
    let rollback_rec = RollbackRecord {
        tx_id: tx_id.to_string(),
        created_at_utc: Utc::now().to_rfc3339(),
        mod_id: plan.mod_id.clone(),
        mod_name: plan.display_name.clone(),
        snapshot_id: snapshot_id.clone(),
        created_bin_files: created_files.clone(),
        overwritten_bin_files: overwritten_files.iter().map(|(r, _, _)| r.clone()).collect(),
        previous_mod_record: previous_mod_record.clone(),
        previous_vmod_manifest: previous_vmod_manifest.clone(),
        was_vmod: plan.origin == ModOrigin::Vmod,
    };
    std::fs::write(
        rollback_dir.join("rollback.json"),
        serde_json::to_vec_pretty(&rollback_rec).map_err(|e| ApiError::internal(e.to_string()))?,
    )?;

    // Update `.vise-mods-manifest.json` if `.vmod`
    if let Some(ref vm) = plan.vmod_meta {
        let mut vmods = previous_vmod_manifest.unwrap_or_default();
        vmods.retain(|m| !m.id.eq_ignore_ascii_case(&vm.id));
        vmods.push(VmodManifestRecord::from(vm));
        vmod::write_vmod_manifest(ctx, &vmods)?;
    }

    // Update Launcher Mod Registry
    let now = Utc::now().to_rfc3339();
    let owned_files: Vec<OwnedFile> = plan
        .files
        .iter()
        .map(|f| {
            let (role, toggle_mode) =
                classify_bin_rel_role_and_toggle(&f.target_bin_rel.to_ascii_lowercase());
            OwnedFile {
                rel_path: f.target_bin_rel.clone(),
                root: FileRoot::Bin,
                role,
                sha256_installed: Some(f.sha256.clone()),
                size_bytes: f.size_bytes,
                toggle_mode,
                preserve_on_uninstall: role == crate::services::mods::registry::FileRole::Config
                    || role == crate::services::mods::registry::FileRole::Data,
                disabled_rel_path: None,
            }
        })
        .collect();
    let entry_points: Vec<String> = owned_files
        .iter()
        .filter(|f| f.toggle_mode != ToggleMode::Stay)
        .map(|f| f.rel_path.clone())
        .collect();
    let deps = plan
        .vmod_meta
        .as_ref()
        .map(|v| v.depends.clone())
        .unwrap_or_default();

    let new_record = ModRecord {
        id: plan.mod_id.clone(),
        display_name: plan.display_name.clone(),
        version: plan.version.clone(),
        author: plan.author.clone(),
        description: None,
        origin: plan.origin,
        loader_kind: plan.loader_kind,
        enabled: true,
        protected: false,
        has_external_game_files: false,
        entry_points,
        owned_files,
        config_files: Vec::new(),
        log_sources: vec!["bin/vise.log".to_string()],
        dependencies: deps,
        conflicts: Vec::new(),
        installed_at_utc: previous_mod_record
            .as_ref()
            .map(|p| p.installed_at_utc.clone())
            .unwrap_or_else(|| now.clone()),
        updated_at_utc: now.clone(),
        source: ModSource {
            kind: plan.source_kind.clone(),
            original_name: Some(plan.source_name.clone()),
            archive_sha256: plan.archive_sha256.clone(),
            snapshot_id: snapshot_id.clone(),
            ..Default::default()
        },
        update_source: previous_mod_record
            .as_ref()
            .and_then(|p| p.update_source.clone()),
        notes: Vec::new(),
    };

    reg.mods.retain(|m| !m.id.eq_ignore_ascii_case(&plan.mod_id));
    reg.mods.push(new_record.clone());
    reg.transactions.insert(
        0,
        ModTransactionSummary {
            tx_id: tx_id.to_string(),
            created_at_utc: now,
            kind: if previous_mod_record.is_some() {
                "update".to_string()
            } else {
                "install".to_string()
            },
            mod_id: plan.mod_id.clone(),
            mod_name: plan.display_name.clone(),
            snapshot_id: snapshot_id.clone(),
            created_files: created_files.iter().map(|(r, _)| format!("bin/{r}")).collect(),
            overwritten_files: overwritten_files
                .iter()
                .map(|(r, _, _)| format!("bin/{r}"))
                .collect(),
            removed_files: Vec::new(),
            rolled_back: false,
        },
    );
    save_registry(ctx, &reg)?;

    // Clean up staging folder
    let _ = std::fs::remove_dir_all(&stage_root);

    // Optionally enable requested inactive loaders (1-click UX)
    let mut enabled_loaders = Vec::new();
    for loader_id in &resolutions.enable_inactive_loaders {
        if let Ok(res) = toggle_mod(ctx, loader_id, true, true, &[]) {
            if res.get("applied").and_then(|v| v.as_bool()) == Some(true) {
                enabled_loaders.push(loader_id.clone());
            }
        }
    }

    Ok(json!({
        "installed": true,
        "tx_id": tx_id,
        "mod": new_record,
        "snapshot_id": snapshot_id,
        "created_count": created_files.len(),
        "overwritten_count": overwritten_files.len(),
        "enabled_loaders": enabled_loaders,
        "loaders_enabled": !enabled_loaders.is_empty(),
    }))
}

pub fn cancel_install(ctx: &AppContext, tx_id: &str) -> ApiResult<Value> {
    if tx_id.contains("..") || tx_id.contains('/') || tx_id.contains('\\') {
        return Err(ApiError::validation("Invalid tx_id"));
    }
    let stage_root = ctx.paths.staging_dir().join(tx_id);
    if stage_root.is_dir() {
        ctx.paths.assert_writable_launcher_target(&stage_root)?;
        std::fs::remove_dir_all(&stage_root)?;
    }
    Ok(json!({ "cancelled": tx_id }))
}

/// Rolls back a prior `commit_install` transaction using `.launcher/snapshots/<tx_id>/rollback.json`
/// and its accompanying backup bundle!
pub fn rollback_tx(ctx: &AppContext, tx_id: &str) -> ApiResult<Value> {
    if ctx.locks.is_game_running() {
        return Err(ApiError::locked(
            "Cannot roll back mod transactions while the game is running",
        ));
    }
    if tx_id.contains("..") || tx_id.contains('/') || tx_id.contains('\\') {
        return Err(ApiError::validation("Invalid tx_id"));
    }
    let rb_path = ctx.paths.snapshots_dir().join(tx_id).join("rollback.json");
    if !rb_path.is_file() {
        return Err(ApiError::not_found(format!(
            "Rollback record for `{tx_id}` not found"
        )));
    }
    let rec: RollbackRecord = serde_json::from_slice(&std::fs::read(&rb_path)?)
        .map_err(|e| ApiError::io(format!("Invalid rollback record: {e}")))?;

    let mut removed = Vec::new();
    let mut restored = Vec::new();

    // 1. Delete files newly created by this transaction (checking both active & disabled locations)
    for (bin_rel, _) in &rec.created_bin_files {
        let abs = ctx.paths.bin_dir().join(bin_rel.replace('/', std::path::MAIN_SEPARATOR_STR));
        if abs.is_file() {
            ctx.paths.assert_writable_launcher_target(&abs)?;
            ensure_file_unlocked(&abs)?;
            std::fs::remove_file(&abs)?;
            removed.push(format!("bin/{bin_rel}"));
        }
    }

    // 2. Restore overwritten files from snapshot bundle
    if let Some(ref snap_id) = rec.snapshot_id {
        let snap_dir = ctx.paths.snapshots_dir().join(snap_id);
        let mpath = snap_dir.join("manifest.json");
        if mpath.is_file() {
            let manifest: backup::BackupManifest =
                serde_json::from_slice(&std::fs::read(&mpath)?)
                    .map_err(|e| ApiError::io(e.to_string()))?;
            for entry in &manifest.files {
                let target = ctx.paths.root().join(entry.rel_path.replace('/', std::path::MAIN_SEPARATOR_STR));
                ctx.paths.assert_writable_launcher_target(&target)?;
                let bytes = std::fs::read(snap_dir.join(&entry.backup_name))?;
                atomic_replace_raw(&target, &bytes)?;
                restored.push(entry.rel_path.clone());
            }
        }
    }

    // 3. Restore `.vise-mods-manifest.json` if transaction was a `.vmod`
    if rec.was_vmod {
        let prev = rec.previous_vmod_manifest.unwrap_or_default();
        vmod::write_vmod_manifest(ctx, &prev)?;
    }

    // 4. Restore previous registry state & mark transaction rolled back
    let mut reg = discover_and_reconcile(&ctx.paths);
    reg.mods.retain(|m| !m.id.eq_ignore_ascii_case(&rec.mod_id));
    if let Some(prev_mod) = rec.previous_mod_record {
        reg.mods.push(prev_mod);
    }
    for tx in &mut reg.transactions {
        if tx.tx_id == tx_id {
            tx.rolled_back = true;
        }
    }
    save_registry(ctx, &reg)?;

    Ok(json!({
        "rolled_back": tx_id,
        "mod_id": rec.mod_id,
        "removed": removed,
        "restored": restored,
    }))
}

fn zip_contains_vmod_json(path: &Path) -> bool {
    let Ok(f) = std::fs::File::open(path) else {
        return false;
    };
    let Ok(mut arc) = zip::ZipArchive::new(f) else {
        return false;
    };
    let present = arc.by_name("vmod.json").is_ok();
    present
}

fn extract_generic_zip(path: &Path) -> ApiResult<BTreeMap<String, Vec<u8>>> {
    let file = std::fs::File::open(path)?;
    let mut arc = zip::ZipArchive::new(file)
        .map_err(|e| ApiError::validation(format!("Invalid ZIP archive: {e}")))?;

    if arc.len() > MAX_ARCHIVE_FILES {
        return Err(ApiError::validation(format!(
            "ZIP archive exceeds maximum entry count ({MAX_ARCHIVE_FILES})"
        )));
    }

    let mut out: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut seen_lower: HashSet<String> = HashSet::new();
    let mut total: u64 = 0;

    for i in 0..arc.len() {
        let mut entry = arc
            .by_index(i)
            .map_err(|e| ApiError::validation(format!("ZIP read error: {e}")))?;
        let raw_name = entry
            .name()
            .map_err(|e| ApiError::validation(format!("Invalid ZIP entry name: {e}")))?
            .into_owned();
        if let Some(mode) = entry.unix_mode() {
            if (mode & 0o170000) == 0o120000 {
                return Err(ApiError::validation(format!(
                    "Refusing symlink inside ZIP: `{raw_name}`"
                )));
            }
        }
        if entry.encrypted() {
            return Err(ApiError::validation(format!(
                "Encrypted ZIP entry not supported: `{raw_name}`"
            )));
        }
        if entry.is_dir() || raw_name.ends_with('/') || raw_name.ends_with('\\') {
            continue;
        }
        let Some(norm) = normalize_archive_relpath(&raw_name) else {
            return Err(ApiError::validation(format!(
                "Unsafe path inside ZIP archive (Zip-Slip / reserved name): `{raw_name}`"
            )));
        };
        if !seen_lower.insert(norm.to_ascii_lowercase()) {
            return Err(ApiError::validation(format!(
                "Duplicate/case-colliding entry in ZIP: `{norm}`"
            )));
        }

        let remaining = MAX_ARCHIVE_TOTAL_BYTES.saturating_sub(total);
        let limit = MAX_VMOD_ENTRY_BYTES.max(512 * 1024 * 1024).min(remaining);
        let mut data = Vec::new();
        (&mut entry)
            .take(limit + 1)
            .read_to_end(&mut data)
            .map_err(|e| ApiError::io(format!("Failed reading ZIP entry `{norm}`: {e}")))?;
        if (data.len() as u64) > limit {
            return Err(ApiError::validation(
                "ZIP archive exceeds maximum extracted size limit",
            ));
        }
        total += data.len() as u64;
        out.insert(norm, data);
    }

    Ok(out)
}

fn extract_generic_7z(path: &Path) -> ApiResult<BTreeMap<String, Vec<u8>>> {
    let mut out: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut seen_lower: HashSet<String> = HashSet::new();
    let mut total: u64 = 0;
    let mut count: usize = 0;
    let mut validation_err: Option<ApiError> = None;

    let dummy_dest = PathBuf::from(".");
    let res = sevenz_rust2::decompress_file_with_extract_fn(
        path,
        &dummy_dest,
        |entry, reader, _| {
            if validation_err.is_some() {
                return Ok(false);
            }
            if entry.is_directory() {
                return Ok(true);
            }
            count += 1;
            if count > MAX_ARCHIVE_FILES {
                validation_err = Some(ApiError::validation(format!(
                    ".7z archive exceeds maximum file count ({MAX_ARCHIVE_FILES})"
                )));
                return Ok(false);
            }
            let raw_name = entry.name();
            let Some(norm) = normalize_archive_relpath(raw_name) else {
                validation_err = Some(ApiError::validation(format!(
                    "Unsafe path inside .7z archive: `{raw_name}`"
                )));
                return Ok(false);
            };
            if !seen_lower.insert(norm.to_ascii_lowercase()) {
                validation_err = Some(ApiError::validation(format!(
                    "Duplicate/case-colliding entry in .7z: `{norm}`"
                )));
                return Ok(false);
            }
            let remaining = MAX_ARCHIVE_TOTAL_BYTES.saturating_sub(total);
            let mut data = Vec::new();
            if let Err(e) = reader.take(remaining + 1).read_to_end(&mut data) {
                validation_err = Some(ApiError::io(format!("Failed reading .7z `{norm}`: {e}")));
                return Ok(false);
            }
            if (data.len() as u64) > remaining {
                validation_err = Some(ApiError::validation(
                    ".7z archive exceeds maximum extracted size limit",
                ));
                return Ok(false);
            }
            total += data.len() as u64;
            out.insert(norm, data);
            Ok(true)
        },
    );

    if let Some(err) = validation_err {
        return Err(err);
    }
    res.map_err(|e| ApiError::validation(format!("Failed extracting .7z archive: {e}")))?;
    Ok(out)
}

fn collect_folder_entries(folder: &Path) -> ApiResult<BTreeMap<String, Vec<u8>>> {
    let mut out = BTreeMap::new();
    let mut total = 0u64;
    for e in WalkDir::new(folder).follow_links(false).into_iter().flatten() {
        if e.path_is_symlink() {
            return Err(ApiError::validation(format!(
                "Refusing symlink inside dropped folder: {}",
                e.path().display()
            )));
        }
        if !e.file_type().is_file() {
            continue;
        }
        if out.len() >= MAX_VMOD_FILES {
            return Err(ApiError::validation("Dropped folder exceeds max file count"));
        }
        let rel = e
            .path()
            .strip_prefix(folder)
            .map_err(|err| ApiError::io(err.to_string()))?;
        let rel_str = rel.to_string_lossy().replace('\\', "/");
        let Some(norm) = normalize_archive_relpath(&rel_str) else {
            return Err(ApiError::validation(format!("Unsafe file path `{rel_str}`")));
        };
        let bytes = std::fs::read(e.path())?;
        total += bytes.len() as u64;
        if total > MAX_VMOD_TOTAL_BYTES {
            return Err(ApiError::validation("Dropped folder exceeds max size limit"));
        }
        out.insert(norm, bytes);
    }
    Ok(out)
}

fn strip_wrapper_and_bin_prefix(
    entries: BTreeMap<String, Vec<u8>>,
) -> BTreeMap<String, Vec<u8>> {
    let known_roots = ["mods", "plugins", "scripts", "packages", "bin"];
    let mut current = entries;

    // Strip a single outer wrapper folder if ALL entries live under it AND it is NOT a known root
    for _ in 0..2 {
        let first_segments: HashSet<String> = current
            .keys()
            .filter_map(|k| {
                let (seg, rest) = k.split_once('/')?;
                if rest.is_empty() {
                    None
                } else {
                    Some(seg.to_string())
                }
            })
            .collect();
        let all_nested = current.keys().all(|k| k.contains('/'));
        if all_nested && first_segments.len() == 1 {
            let seg = first_segments.into_iter().next().unwrap();
            let seg_low = seg.to_ascii_lowercase();
            let is_known_non_bin = known_roots
                .iter()
                .any(|&r| r != "bin" && r == seg_low);
            if !is_known_non_bin {
                let prefix = format!("{seg}/");
                current = current
                    .into_iter()
                    .map(|(k, v)| (k.strip_prefix(&prefix).unwrap_or(&k).to_string(), v))
                    .collect();
                continue;
            }
        }
        break;
    }

    current
}

fn detect_vise_package_manifest(
    entries: &BTreeMap<String, Vec<u8>>,
) -> ApiResult<Option<(String, String, Option<String>, String)>> {
    let found = entries
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("vise.mod.json") || k.to_ascii_lowercase().ends_with("/vise.mod.json"));
    let Some((rel, bytes)) = found else {
        return Ok(None);
    };
    let val: Value = serde_json::from_slice(bytes)
        .map_err(|e| ApiError::validation(format!("Invalid vise.mod.json: {e}")))?;
    let id = val
        .get("id")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ApiError::validation("vise.mod.json missing `id`"))?;
    let name = val
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or(&id)
        .to_string();
    let version = val
        .get("version")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let prefix = rel
        .rsplit_once('/')
        .map(|(p, _)| format!("{p}/"))
        .unwrap_or_default();
    Ok(Some((id, name, version, prefix)))
}

fn classify_target_destination(
    rel: &str,
    low: &str,
    ext: &str,
    bytes: &[u8],
    pe_info: Option<&PeInspectResult>,
    warnings: &mut Vec<String>,
) -> (String, bool) {
    // Already targets a recognized bin/ subdirectory
    if low.starts_with("mods/")
        || low.starts_with("plugins/")
        || low.starts_with("scripts/")
        || low.starts_with("packages/")
    {
        return (rel.to_string(), false);
    }

    let file_name = Path::new(rel)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(rel);

    match ext {
        "luau" => (format!("scripts/{rel}"), false),
        "dgtex" => (format!("mods/textures/{rel}"), false),
        "asi" => {
            if let Some(pe) = pe_info {
                if pe.recommended_target_dir == "plugins" {
                    (format!("plugins/{file_name}"), false)
                } else {
                    warnings.push(format!(
                        "`{file_name}` has no VISE/SHVI/ViceHook exports or imports; confirm whether it belongs in bin/plugins/ or bin/mods/."
                    ));
                    (format!("plugins/{file_name}"), true)
                }
            } else {
                (format!("plugins/{file_name}"), true)
            }
        }
        "dll" => (format!("mods/{file_name}"), false),
        "gfx" => (file_name.to_string(), false),
        _ => {
            if is_rsc8_stream_bytes(bytes) || is_known_stream_extension(ext) {
                (format!("mods/stream/{rel}"), false)
            } else {
                // Loose `.ini` or companion asset without folder prefix -> default under `plugins/`
                // with choice flag so user can confirm target path in preview modal.
                (format!("plugins/{rel}"), true)
            }
        }
    }
}

fn detect_collisions(
    paths: &LauncherPaths,
    mods: &[ModRecord],
    incoming_mod_id: &str,
    staged: &[StagedFileEntry],
) -> Vec<CollisionEntry> {
    // Index VISE core manifest files
    let mut vise_core_files: HashSet<String> = HashSet::new();
    if let Ok(raw) = std::fs::read_to_string(paths.bin_vise_manifest()) {
        let trimmed = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
        if let Ok(val) = serde_json::from_str::<Value>(trimmed) {
            if let Some(arr) = val.get("installed_files").and_then(|v| v.as_array()) {
                for item in arr {
                    if let Some(s) = item.as_str() {
                        vise_core_files.insert(s.replace('\\', "/").to_ascii_lowercase());
                    }
                }
            }
        }
    }

    // Index registered mod file ownership
    let mut owner_map: HashMap<String, (&ModRecord, Option<String>)> = HashMap::new();
    for m in mods {
        for f in &m.owned_files {
            if f.root == FileRoot::Bin {
                owner_map.insert(
                    f.rel_path.to_ascii_lowercase(),
                    (m, f.sha256_installed.clone()),
                );
            }
        }
    }

    let mut collisions = Vec::new();
    for entry in staged {
        let low = entry.target_bin_rel.to_ascii_lowercase();
        let dest_abs = paths.bin_dir().join(entry.target_bin_rel.replace('/', std::path::MAIN_SEPARATOR_STR));
        let disk_exists = dest_abs.is_file();
        let disk_sha = if disk_exists {
            sha256_file(&dest_abs).ok()
        } else {
            None
        };
        let identical = disk_sha
            .as_deref()
            .is_some_and(|s| s.eq_ignore_ascii_case(&entry.sha256));

        if vise_core_files.contains(&low) {
            collisions.push(CollisionEntry {
                rel_path: format!("bin/{}", entry.target_bin_rel),
                target_bin_rel: entry.target_bin_rel.clone(),
                kind: "vise_core_conflict".to_string(),
                owner_mod_id: Some("vise-core".to_string()),
                owner_mod_name: Some("VISE Core Runtime".to_string()),
                owner: "VISE Core Runtime".to_string(),
                blocked: true,
                existing_sha256: disk_sha,
                incoming_sha256: entry.sha256.clone(),
                identical,
                user_modified_since_install: false,
                user_modified: false,
                recommended: "abort".to_string(),
            });
            continue;
        }

        if let Some((owner, installed_sha)) = owner_map.get(&low) {
            let same_mod = owner.id.eq_ignore_ascii_case(incoming_mod_id);
            let user_modified = match (installed_sha.as_deref(), disk_sha.as_deref()) {
                (Some(exp), Some(act)) => !exp.eq_ignore_ascii_case(act),
                _ => false,
            };
            collisions.push(CollisionEntry {
                rel_path: format!("bin/{}", entry.target_bin_rel),
                target_bin_rel: entry.target_bin_rel.clone(),
                kind: if same_mod {
                    "same_mod_update".to_string()
                } else {
                    "mod_conflict".to_string()
                },
                owner_mod_id: Some(owner.id.clone()),
                owner_mod_name: Some(owner.display_name.clone()),
                owner: owner.display_name.clone(),
                blocked: false,
                existing_sha256: disk_sha,
                incoming_sha256: entry.sha256.clone(),
                identical,
                user_modified_since_install: user_modified,
                user_modified,
                recommended: if same_mod {
                    "update_snapshot".to_string()
                } else {
                    "backup_overwrite".to_string()
                },
            });
            continue;
        }

        if disk_exists {
            collisions.push(CollisionEntry {
                rel_path: format!("bin/{}", entry.target_bin_rel),
                target_bin_rel: entry.target_bin_rel.clone(),
                kind: "disk_conflict".to_string(),
                owner_mod_id: None,
                owner_mod_name: None,
                owner: "Unmanaged disk file".to_string(),
                blocked: false,
                existing_sha256: disk_sha,
                incoming_sha256: entry.sha256.clone(),
                identical,
                user_modified_since_install: true,
                user_modified: true,
                recommended: "backup_overwrite".to_string(),
            });
        }
    }

    collisions
}
