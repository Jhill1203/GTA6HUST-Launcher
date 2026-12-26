pub mod junction;

use crate::core::paths::{
    ConsoleTier, LauncherPaths, canonical_or_normalized, normalize_path, path_starts_with_ci,
};
use crate::core::prefs;
use crate::ipc::dispatch::AppContext;
use crate::ipc::protocol::{ApiError, ApiResult};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;
use walkdir::WalkDir;
use zip::write::SimpleFileOptions;

const META_FILENAME: &str = "save-backup-meta.json";
const BACKUP_SCHEMA: &str = "gta6hust.save_backup.v1";
const MAX_ARCHIVE_UNCOMPRESSED_BYTES: u64 = 512 * 1024 * 1024; // 512 MiB zip-bomb cap
const MAX_ARCHIVE_FILES: usize = 10_000;

static OP_NONCE: AtomicU64 = AtomicU64::new(1);

fn next_nonce() -> u64 {
    OP_NONCE.fetch_add(1, Ordering::Relaxed)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SaveSlotInfo {
    pub name: String,
    pub shown_name: String,
    /// `"autosave" | "story" | "player" | "profile" | "other"`
    pub kind: String,
    pub display_label: String,
    pub latest_version: u64,
    pub version_count: usize,
    pub part_count: usize,
    pub latest_bytes: u64,
    pub total_bytes: u64,
    pub last_modified_utc: Option<String>,
    pub healthy: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SaveBackupMeta {
    pub schema: String,
    pub id: String,
    pub console: String,
    pub label: String,
    /// `"manual" | "pre_restore" | "pre_import" | "pre_copy" | "pre_move"`
    pub kind: String,
    pub created_at_utc: String,
    pub source_path: String,
    pub slot_count: usize,
    pub story_slot_count: usize,
    pub file_count: usize,
    pub total_uncompressed_bytes: u64,
    pub content_sha256: String,
    #[serde(default)]
    pub slots: Vec<SaveSlotInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SaveBackupRecord {
    pub id: String,
    pub path: String,
    pub filename: String,
    /// `"launcher_zip" | "legacy_dir" | "legacy_zip"`
    pub source: String,
    pub read_only: bool,
    pub console: Option<String>,
    pub label: String,
    pub kind: String,
    pub created_at_utc: String,
    pub file_count: usize,
    pub slot_count: usize,
    pub story_slot_count: usize,
    pub archive_bytes: u64,
    pub uncompressed_bytes: u64,
    pub sha256: Option<String>,
    pub has_manifest: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConsoleSaveState {
    pub console: String,
    pub display_name: String,
    pub default_path: String,
    pub active_path: String,
    pub is_custom: bool,
    pub configured_custom_path: Option<String>,
    pub junction_active: bool,
    pub junction_target: Option<String>,
    pub target_missing: bool,
    pub exists: bool,
    pub file_count: usize,
    pub total_bytes: u64,
    pub slot_count: usize,
    pub story_slot_count: usize,
    pub last_modified_utc: Option<String>,
    pub free_bytes: Option<u64>,
    pub slots: Vec<SaveSlotInfo>,
}

#[derive(Debug, Clone, Default)]
struct DirInventory {
    file_count: usize,
    total_bytes: u64,
    last_modified: Option<SystemTime>,
    slots: Vec<SaveSlotInfo>,
}

/// Top-level IPC router for the `saves:*` namespace.
pub fn handle(op: &str, params: Value, ctx: &AppContext) -> ApiResult<Value> {
    match op {
        "get_state" => handle_get_state(ctx),
        "create_backup" => handle_create_backup(params, ctx),
        "restore_backup" => handle_restore_backup(params, ctx),
        "import_zip" => handle_import_zip(params, ctx),
        "copy_between_consoles" => handle_copy_between_consoles(params, ctx),
        "set_backup_dir" => handle_set_backup_dir(params, ctx),
        "set_active_saves_dir" => handle_set_active_saves_dir(params, ctx),
        "delete_backup" => handle_delete_backup(params, ctx),
        other => Err(ApiError::not_found(format!(
            "Unknown saves command: saves:{other}"
        ))),
    }
}

// ============================================================================
// IPC Handlers
// ============================================================================

fn handle_get_state(ctx: &AppContext) -> ApiResult<Value> {
    let lp = prefs::load_prefs(&ctx.paths);
    let active_console = ctx.paths.read_console_tier();

    let series_x = inspect_console_state(&ctx.paths, &lp, ConsoleTier::SeriesX);
    let series_s = inspect_console_state(&ctx.paths, &lp, ConsoleTier::SeriesS);

    let default_backup_dir = ctx.paths.default_save_backups_dir();
    let (backup_dir_path, backup_is_custom) = resolve_backup_dir(&ctx.paths, &lp);
    let backup_exists = backup_dir_path.is_dir();
    let backup_free = junction::disk_free_bytes(&backup_dir_path);

    let backups = list_launcher_backups(&backup_dir_path);
    let legacy_archives = list_legacy_archives(&ctx.paths);

    Ok(json!({
        "game_running": ctx.locks.is_game_running(),
        "active_console": active_console.as_str(),
        "backup_dir": {
            "path": backup_dir_path.display().to_string(),
            "default_path": default_backup_dir.display().to_string(),
            "is_custom": backup_is_custom,
            "exists": backup_exists,
            "free_bytes": backup_free,
        },
        "series_x": series_x,
        "series_s": series_s,
        "backups": backups,
        "legacy_archives": legacy_archives,
    }))
}

fn handle_create_backup(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    let tier = parse_console_param(&params, "console")?;
    let raw_label = params
        .get("label")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let record = create_save_backup_internal(ctx, tier, raw_label, "manual")?;
    Ok(json!({
        "created": true,
        "backup": record,
    }))
}

fn handle_restore_backup(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    if ctx.locks.is_game_running() {
        return Err(ApiError::locked(
            "Cannot restore saves while Grand Theft Auto VI is running.",
        ));
    }

    let tier = parse_console_param(&params, "target_console")
        .or_else(|_| parse_console_param(&params, "console"))?;
    let id_or_path = params
        .get("backup_id_or_path")
        .or_else(|| params.get("backup_id"))
        .or_else(|| params.get("backup_path"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            ApiError::validation("Missing `backup_id_or_path` (or `backup_id` / `backup_path`)")
        })?;

    let resolved = resolve_backup_source(ctx, id_or_path)?;

    // Validate & collect source payload BEFORE creating safety backup or modifying disk.
    let extracted_files = match &resolved {
        BackupSource::Zip(zip_path) => read_and_validate_save_zip(zip_path)?,
        BackupSource::Dir(dir_path) => read_and_validate_save_dir(dir_path)?,
    };

    let safety_backup = maybe_create_safety_backup(
        ctx,
        tier,
        &format!("Pre-Restore ({})", tier.display_name()),
        "pre_restore",
    )?;

    let (target_path, restored_files, restored_slots) =
        atomic_apply_save_entries(ctx, tier, &extracted_files)?;

    Ok(json!({
        "restored": true,
        "target_console": tier.as_str(),
        "target_path": target_path.display().to_string(),
        "safety_backup": safety_backup,
        "restored_files": restored_files,
        "restored_slots": restored_slots,
    }))
}

fn handle_import_zip(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    if ctx.locks.is_game_running() {
        return Err(ApiError::locked(
            "Cannot import save archives while Grand Theft Auto VI is running.",
        ));
    }

    let tier = parse_console_param(&params, "target_console")
        .or_else(|_| parse_console_param(&params, "console"))?;
    let raw_zip = params
        .get("zip_path")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ApiError::validation("Missing `zip_path`"))?;

    let zip_path = PathBuf::from(raw_zip.trim_matches('"'));
    if !zip_path.is_file() {
        return Err(ApiError::not_found(format!(
            "Save archive not found: {}",
            zip_path.display()
        )));
    }
    if !zip_path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("zip"))
    {
        return Err(ApiError::validation(
            "Only `.zip` save archives are supported for import.",
        ));
    }

    // Strict zip-slip + Hustler save layout validation BEFORE any mutations.
    let extracted_files = read_and_validate_save_zip(&zip_path)?;

    let safety_backup = maybe_create_safety_backup(
        ctx,
        tier,
        &format!("Pre-Import ({})", tier.display_name()),
        "pre_import",
    )?;

    let (target_path, restored_files, restored_slots) =
        atomic_apply_save_entries(ctx, tier, &extracted_files)?;

    Ok(json!({
        "imported": true,
        "source_zip": zip_path.display().to_string(),
        "target_console": tier.as_str(),
        "target_path": target_path.display().to_string(),
        "safety_backup": safety_backup,
        "restored_files": restored_files,
        "restored_slots": restored_slots,
    }))
}

fn handle_copy_between_consoles(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    if ctx.locks.is_game_running() {
        return Err(ApiError::locked(
            "Cannot copy saves between consoles while Grand Theft Auto VI is running.",
        ));
    }

    let from = parse_console_param(&params, "from")?;
    let to = parse_console_param(&params, "to")?;
    if from == to {
        return Err(ApiError::validation(
            "Source and destination console tiers must be different (`x` vs `s`).",
        ));
    }

    let src_effective = effective_saves_path(&ctx.paths, from);
    let dst_effective = effective_saves_path(&ctx.paths, to);
    if canonical_or_normalized(&src_effective)
        .to_string_lossy()
        .eq_ignore_ascii_case(&canonical_or_normalized(&dst_effective).to_string_lossy())
    {
        return Err(ApiError::validation(
            "Source and destination resolve to the exact same saves folder.",
        ));
    }

    let entries = read_and_validate_save_dir(&src_effective)?;
    if entries.is_empty() {
        return Err(ApiError::validation(format!(
            "No save files found in {} to copy.",
            from.display_name()
        )));
    }

    let safety_backup = maybe_create_safety_backup(
        ctx,
        to,
        &format!("Pre-Copy ({} -> {})", from.display_name(), to.display_name()),
        "pre_copy",
    )?;

    let (target_path, copied_files, copied_slots) =
        atomic_apply_save_entries(ctx, to, &entries)?;

    Ok(json!({
        "copied": true,
        "from": from.as_str(),
        "to": to.as_str(),
        "target_path": target_path.display().to_string(),
        "safety_backup": safety_backup,
        "copied_files": copied_files,
        "copied_slots": copied_slots,
    }))
}

fn handle_set_backup_dir(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    let raw_opt = params
        .get("path")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().trim_matches('"').trim_end_matches(['\\', '/']))
        .filter(|s| !s.is_empty());

    let mut lp = prefs::load_prefs(&ctx.paths);
    let default_dir = ctx.paths.default_save_backups_dir();

    if let Some(raw) = raw_opt {
        let candidate = normalize_path(&PathBuf::from(raw));
        validate_backup_dir_candidate(&ctx.paths, &candidate)?;
        fs::create_dir_all(&candidate).map_err(|e| {
            ApiError::io(format!(
                "Cannot create save backup folder {}: {e}",
                candidate.display()
            ))
        })?;
        probe_dir_writable(&candidate)?;

        let canon = canonical_or_normalized(&candidate);
        let default_norm = canonical_or_normalized(&default_dir);
        if path_eq_ci(&canon, &default_norm) {
            lp.save_backup_dir = None;
        } else {
            lp.save_backup_dir = Some(canon.display().to_string());
        }
    } else {
        lp.save_backup_dir = None;
    }

    prefs::save_prefs(ctx, &lp)?;
    let (effective, is_custom) = resolve_backup_dir(&ctx.paths, &lp);

    Ok(json!({
        "path": effective.display().to_string(),
        "default_path": default_dir.display().to_string(),
        "is_custom": is_custom,
    }))
}

fn handle_set_active_saves_dir(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    if ctx.locks.is_game_running() {
        return Err(ApiError::locked(
            "Cannot change active save folder while Grand Theft Auto VI is running.",
        ));
    }

    let tier = parse_console_param(&params, "console")?;
    let migrate_existing = params
        .get("migrate_existing")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let overwrite_target = params
        .get("overwrite_target")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    let raw_opt = params
        .get("path")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().trim_matches('"').trim_end_matches(['\\', '/']))
        .filter(|s| !s.is_empty());

    let default_saves = ctx.paths.saves_dir(tier);
    let path_lock = ctx.path_locks.lock_for(&default_saves);
    let _guard = path_lock.lock().unwrap();

    // ---- Case 1: Reset to default `<keep>\<data|data-series-s>\7952987A\saves` ----
    let Some(raw_target) = raw_opt else {
        let was_junction = junction::is_directory_junction(&default_saves);
        let prev_target = junction::read_junction_target(&default_saves);

        let safety_backup = maybe_create_safety_backup(
            ctx,
            tier,
            &format!("Pre-Reset Folder ({})", tier.display_name()),
            "pre_move",
        )?;

        let mut migrated_files = 0usize;
        if was_junction {
            // Collect files from custom folder before unlinking if migration requested.
            let files_to_copy = if migrate_existing {
                if let Some(ref prev) = prev_target {
                    if prev.is_dir() {
                        collect_regular_files_relative(prev)?
                    } else {
                        Vec::new()
                    }
                } else {
                    Vec::new()
                }
            } else {
                Vec::new()
            };

            // Remove ONLY the NTFS reparse point — NEVER deletes target folder contents!
            junction::remove_junction_only(&default_saves)?;

            if !files_to_copy.is_empty() {
                let title_dir = ctx.paths.title_dir(tier);
                let staging = title_dir.join(format!("saves.new.{}", next_nonce()));
                let copy_res = (|| -> ApiResult<()> {
                    write_collected_files(&files_to_copy, &staging)?;
                    verify_written_files(&files_to_copy, &staging)?;
                    fs::rename(&staging, &default_saves)?;
                    Ok(())
                })();
                if let Err(err) = copy_res {
                    let _ = fs::remove_dir_all(&staging);
                    // Restore previous junction so nothing is left half-configured.
                    if let Some(ref prev) = prev_target {
                        let _ = junction::create_directory_junction(&default_saves, prev);
                    }
                    return Err(err);
                }
                migrated_files = files_to_copy.len();
            } else {
                fs::create_dir_all(&default_saves)?;
            }
        } else {
            fs::create_dir_all(&default_saves)?;
        }

        let mut lp = prefs::load_prefs(&ctx.paths);
        set_pref_custom_saves(&mut lp, tier, None);
        prefs::save_prefs(ctx, &lp)?;

        return Ok(json!({
            "console": tier.as_str(),
            "is_custom": false,
            "active_path": default_saves.display().to_string(),
            "default_path": default_saves.display().to_string(),
            "migrated_files": migrated_files,
            "safety_backup": safety_backup,
        }));
    };

    // ---- Case 2: Configure Custom Active Saves Folder via NTFS Directory Junction ----
    let candidate = normalize_path(&PathBuf::from(raw_target));
    let lp_before = prefs::load_prefs(&ctx.paths);
    validate_active_saves_candidate(&ctx.paths, &lp_before, tier, &candidate)?;

    fs::create_dir_all(&candidate).map_err(|e| {
        ApiError::io(format!(
            "Cannot create custom save folder {}: {e}",
            candidate.display()
        ))
    })?;
    probe_dir_writable(&candidate)?;
    let target = canonical_or_normalized(&candidate);

    // If already linked to this exact target, just ensure prefs match and return cleanly.
    if junction::is_directory_junction(&default_saves) {
        if let Some(existing_target) = junction::read_junction_target(&default_saves) {
            if path_eq_ci(&canonical_or_normalized(&existing_target), &target) {
                let mut lp = lp_before;
                set_pref_custom_saves(&mut lp, tier, Some(target.display().to_string()));
                prefs::save_prefs(ctx, &lp)?;
                return Ok(json!({
                    "console": tier.as_str(),
                    "is_custom": true,
                    "active_path": target.display().to_string(),
                    "default_path": default_saves.display().to_string(),
                    "migrated_files": 0,
                    "safety_backup": Value::Null,
                }));
            }
        }
    }

    let current_effective = effective_saves_path(&ctx.paths, tier);
    let current_files = if current_effective.is_dir() {
        collect_regular_files_relative(&current_effective)?
    } else {
        Vec::new()
    };
    let target_existing = inspect_saves_dir_contents(&target);

    if migrate_existing && !current_files.is_empty() && target_existing.file_count > 0 && !overwrite_target {
        return Err(ApiError::conflict(format!(
            "Target folder already contains {} file(s) ({} save slot(s)). Choose 'Use Existing Saves' (without migrating) or confirm overwrite to replace them after a safety backup.",
            target_existing.file_count,
            target_existing.slots.len()
        ))
        .with_details(json!({
            "target_path": target.display().to_string(),
            "target_file_count": target_existing.file_count,
            "target_slot_count": target_existing.slots.len(),
        })));
    }

    // Safety backup of current saves FIRST (never lose existing progress).
    let safety_backup = maybe_create_safety_backup(
        ctx,
        tier,
        &format!("Pre-Move Folder ({})", tier.display_name()),
        "pre_move",
    )?;

    // Also back up existing saves in target if we're overwriting them!
    if migrate_existing && !current_files.is_empty() && target_existing.file_count > 0 && overwrite_target {
        let _ = create_backup_from_dir(
            ctx,
            &target,
            tier,
            &format!("Pre-Overwrite Target ({})", tier.display_name()),
            "pre_move",
        )?;
    }

    // Step 1: Migrate existing files into target (verified byte-length match) before swapping link.
    let mut migrated_files = 0usize;
    if migrate_existing && !current_files.is_empty() {
        if target_existing.file_count > 0 {
            // Atomic in-place swap inside `target`
            swap_entries_inside_dir(&target, &current_files)?;
        } else {
            write_collected_files(&current_files, &target)?;
            verify_written_files(&current_files, &target)?;
        }
        migrated_files = current_files.len();
    }

    // Step 2: Move existing `default_saves` aside (or unlink old junction) and create NTFS junction.
    let title_dir = ctx.paths.title_dir(tier);
    fs::create_dir_all(&title_dir)?;

    let prev_was_junction = junction::is_directory_junction(&default_saves);
    let prev_junction_target = junction::read_junction_target(&default_saves);
    let moved_aside = title_dir.join(format!("saves.pre-junction.{}", next_nonce()));
    let mut had_real_dir = false;

    if prev_was_junction {
        junction::remove_junction_only(&default_saves)?;
    } else if default_saves.exists() {
        fs::rename(&default_saves, &moved_aside).map_err(|e| {
            ApiError::io(format!(
                "Could not prepare {} for custom folder link (is another app or Explorer holding it open?): {e}",
                default_saves.display()
            ))
        })?;
        had_real_dir = true;
    }

    if let Err(err) = junction::create_directory_junction(&default_saves, &target) {
        // Atomic rollback so saves are NEVER stranded!
        if had_real_dir && moved_aside.exists() {
            let _ = fs::rename(&moved_aside, &default_saves);
        } else if let Some(ref prev) = prev_junction_target {
            let _ = junction::create_directory_junction(&default_saves, prev);
        }
        return Err(err);
    }

    // Verify junction actually resolves to `target`.
    let verified = junction::read_junction_target(&default_saves)
        .is_some_and(|t| path_eq_ci(&canonical_or_normalized(&t), &target));
    if !verified {
        let _ = junction::remove_junction_only(&default_saves);
        if had_real_dir && moved_aside.exists() {
            let _ = fs::rename(&moved_aside, &default_saves);
        } else if let Some(ref prev) = prev_junction_target {
            let _ = junction::create_directory_junction(&default_saves, prev);
        }
        return Err(ApiError::io(
            "NTFS junction verification failed — rolled back to previous saves folder.",
        ));
    }

    // Clean up moved-aside old directory now that junction is live (and safety zip backup is saved).
    if had_real_dir && moved_aside.exists() {
        let _ = fs::remove_dir_all(&moved_aside);
    }

    let mut lp = prefs::load_prefs(&ctx.paths);
    set_pref_custom_saves(&mut lp, tier, Some(target.display().to_string()));
    prefs::save_prefs(ctx, &lp)?;

    Ok(json!({
        "console": tier.as_str(),
        "is_custom": true,
        "active_path": target.display().to_string(),
        "default_path": default_saves.display().to_string(),
        "migrated_files": migrated_files,
        "safety_backup": safety_backup,
    }))
}

fn handle_delete_backup(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    let raw = params
        .get("backup_path")
        .or_else(|| params.get("backup_id"))
        .or_else(|| params.get("backup_id_or_path"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ApiError::validation("Missing `backup_path` (or `backup_id`)"))?;

    if raw.starts_with("legacy_dir:") || raw.starts_with("legacy_zip:") {
        return Err(ApiError::validation(
            "Legacy backups and root archives are read-only and cannot be deleted.",
        ));
    }

    let lp = prefs::load_prefs(&ctx.paths);
    let (backup_dir, _) = resolve_backup_dir(&ctx.paths, &lp);
    let backup_dir_norm = canonical_or_normalized(&backup_dir);

    let candidate = if Path::new(raw).is_absolute() {
        PathBuf::from(raw)
    } else if raw.to_ascii_lowercase().ends_with(".zip") {
        backup_dir.join(raw)
    } else {
        backup_dir.join(format!("{raw}.zip"))
    };

    if !candidate.is_file() {
        return Err(ApiError::not_found(format!(
            "Launcher save backup not found: {}",
            candidate.display()
        )));
    }

    let cand_norm = canonical_or_normalized(&candidate);
    let legacy_norm = canonical_or_normalized(&ctx.paths.legacy_backups_dir());

    // Strict guard: ONLY allow deleting `.zip` files directly inside the configured Save Backup Folder,
    // NEVER inside legacy `backups\`, `<game-dir>`, or arbitrary paths.
    ctx.paths.assert_not_inside_game_dir(&cand_norm)?;
    if path_starts_with_ci(&cand_norm, &legacy_norm) {
        return Err(ApiError::validation(
            "Refusing to delete read-only legacy backup under backups\\.",
        ));
    }
    let Some(parent_norm) = cand_norm.parent().map(canonical_or_normalized) else {
        return Err(ApiError::validation("Invalid backup path"));
    };
    if !path_eq_ci(&parent_norm, &backup_dir_norm) {
        return Err(ApiError::validation(format!(
            "Only launcher save backups directly inside {} may be deleted.",
            backup_dir.display()
        )));
    }
    if !cand_norm
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("zip"))
    {
        return Err(ApiError::validation(
            "Only `.zip` save backup archives may be deleted.",
        ));
    }

    fs::remove_file(&cand_norm)?;
    Ok(json!({
        "deleted": true,
        "path": cand_norm.display().to_string(),
    }))
}

// ============================================================================
// Inspection & Hustler Save Slot Parser (`source/crates/hustler-pc/src/system/saves.rs`)
// ============================================================================

pub fn effective_saves_path(paths: &LauncherPaths, tier: ConsoleTier) -> PathBuf {
    let default_saves = paths.saves_dir(tier);
    junction::resolve_effective_dir(&default_saves)
}

fn inspect_console_state(
    paths: &LauncherPaths,
    lp: &prefs::LauncherPrefs,
    tier: ConsoleTier,
) -> ConsoleSaveState {
    let default_saves = paths.saves_dir(tier);
    let configured_custom = match tier {
        ConsoleTier::SeriesX => lp.custom_saves_dir_x.clone(),
        ConsoleTier::SeriesS => lp.custom_saves_dir_s.clone(),
    };

    let junction_active = junction::is_directory_junction(&default_saves);
    let junction_target = if junction_active {
        junction::read_junction_target(&default_saves)
    } else {
        None
    };

    let active_path = junction_target
        .clone()
        .unwrap_or_else(|| default_saves.clone());
    let target_missing = junction_active && !active_path.is_dir();
    let exists = active_path.is_dir();
    let is_custom = junction_active || configured_custom.is_some();

    let inv = if exists {
        inspect_saves_dir_contents(&active_path)
    } else {
        DirInventory::default()
    };

    let story_slot_count = inv
        .slots
        .iter()
        .filter(|s| s.kind == "story" || s.kind == "autosave")
        .count();

    let free_bytes = if exists {
        junction::disk_free_bytes(&active_path)
    } else {
        junction::disk_free_bytes(&paths.title_dir(tier))
    };

    ConsoleSaveState {
        console: tier.as_str().to_string(),
        display_name: tier.display_name().to_string(),
        default_path: default_saves.display().to_string(),
        active_path: active_path.display().to_string(),
        is_custom,
        configured_custom_path: configured_custom,
        junction_active,
        junction_target: junction_target.map(|p| p.display().to_string()),
        target_missing,
        exists,
        file_count: inv.file_count,
        total_bytes: inv.total_bytes,
        slot_count: inv.slots.len(),
        story_slot_count,
        last_modified_utc: inv.last_modified.map(format_system_time),
        free_bytes,
        slots: inv.slots,
    }
}

fn inspect_saves_dir_contents(root: &Path) -> DirInventory {
    if !root.is_dir() {
        return DirInventory::default();
    }

    let mut inv = DirInventory::default();
    let mut slot_dirs: Vec<PathBuf> = Vec::new();

    // Walk without following internal symlinks (matching `hustler-pc/src/system/saves.rs:152`).
    for entry in WalkDir::new(root).follow_links(false).into_iter().flatten() {
        let p = entry.path();
        if p == root {
            continue;
        }
        if let Ok(rel) = p.strip_prefix(root) {
            if is_transient_save_rel(rel) {
                continue;
            }
        }
        let ft = entry.file_type();
        if ft.is_symlink() {
            continue;
        }
        if ft.is_dir() {
            if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                if is_slot_folder(name) {
                    slot_dirs.push(p.to_path_buf());
                }
            }
        } else if ft.is_file() {
            inv.file_count += 1;
            if let Ok(meta) = entry.metadata() {
                inv.total_bytes = inv.total_bytes.saturating_add(meta.len());
                if let Ok(mtime) = meta.modified() {
                    inv.last_modified = inv.last_modified.max(Some(mtime));
                }
            }
        }
    }

    let mut slots = Vec::new();
    for slot_dir in slot_dirs {
        if let Some(info) = parse_slot_dir(&slot_dir) {
            slots.push(info);
        }
    }
    slots.sort_by(|a, b| {
        slot_sort_rank(&a.kind)
            .cmp(&slot_sort_rank(&b.kind))
            .then_with(|| a.name.cmp(&b.name))
    });
    inv.slots = slots;
    inv
}

fn slot_sort_rank(kind: &str) -> u8 {
    match kind {
        "autosave" => 0,
        "story" => 1,
        "player" => 2,
        "profile" => 3,
        _ => 4,
    }
}

/// Parses a single `<slot>~<16hex>` folder using Hustler's exact `saves.rs` binary manifest format.
fn parse_slot_dir(slot_dir: &Path) -> Option<SaveSlotInfo> {
    let rd = fs::read_dir(slot_dir).ok()?;
    let mut versions: Vec<(u64, PathBuf)> = Vec::new();
    let mut total_bytes = 0u64;

    for entry in rd.flatten() {
        let p = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if let Some(v) = parse_version_folder(&name) {
            if p.is_dir() {
                versions.push((v, p));
            }
        }
    }
    if versions.is_empty() {
        return None;
    }
    versions.sort_by(|a, b| b.0.cmp(&a.0));

    for (_, vdir) in &versions {
        for e in WalkDir::new(vdir).follow_links(false).into_iter().flatten() {
            if e.file_type().is_file() {
                if let Ok(m) = e.metadata() {
                    total_bytes = total_bytes.saturating_add(m.len());
                }
            }
        }
    }

    let version_count = versions.len();
    for (v_num, vdir) in &versions {
        if let Some((name, shown, part_count, latest_bytes, mtime)) = parse_whole_version(vdir) {
            let (kind, display_label) = classify_slot(&name);
            return Some(SaveSlotInfo {
                name,
                shown_name: shown,
                kind: kind.to_string(),
                display_label,
                latest_version: *v_num,
                version_count,
                part_count,
                latest_bytes,
                total_bytes,
                last_modified_utc: mtime.map(format_system_time),
                healthy: true,
            });
        }
    }

    // Versions exist but none parsed whole -> surface transparently as damaged.
    let fallback_name = slot_dir
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(|s| s.rsplit_once('~').map(|(a, _)| a.to_string()))
        .unwrap_or_else(|| "Unknown".to_string());
    let (kind, display_label) = classify_slot(&fallback_name);
    Some(SaveSlotInfo {
        name: fallback_name.clone(),
        shown_name: fallback_name,
        kind: kind.to_string(),
        display_label,
        latest_version: versions[0].0,
        version_count,
        part_count: 0,
        latest_bytes: 0,
        total_bytes,
        last_modified_utc: None,
        healthy: false,
    })
}

fn parse_whole_version(vdir: &Path) -> Option<(String, String, usize, u64, Option<SystemTime>)> {
    let manifest_path = vdir.join("manifest");
    let manifest_bytes = fs::read(&manifest_path).ok()?;
    let names = parse_hustler_manifest(&manifest_bytes)?;
    let name = names[0].clone();
    let shown = names[1].clone();
    let parts_count = names.len() - 2;

    // Older archives (e.g. `save-7952987A-20261130.zip`) omit `blobs`, which `saves.rs:173` allows.
    let blobs_path = vdir.join("blobs");
    if blobs_path.is_file() {
        let count_bytes = fs::read(&blobs_path).ok()?;
        if count_bytes.len() != 4
            || u32::from_le_bytes(count_bytes[..4].try_into().ok()?) as usize != parts_count
        {
            return None;
        }
    }

    let mut latest_bytes = 0u64;
    for idx in 0..parts_count {
        let part_path = vdir.join(idx.to_string());
        let meta = fs::symlink_metadata(&part_path).ok()?;
        if !meta.is_file() {
            return None;
        }
        latest_bytes = latest_bytes.saturating_add(meta.len());
    }

    let mtime = fs::metadata(&manifest_path).and_then(|m| m.modified()).ok();
    Some((name, shown, parts_count, latest_bytes, mtime))
}

/// Parses Hustler's binary `manifest` (`[u32 LE len][utf8]...`: name, shown, part names...).
fn parse_hustler_manifest(mut bytes: &[u8]) -> Option<Vec<String>> {
    let mut names = Vec::new();
    while !bytes.is_empty() {
        if bytes.len() < 4 {
            return None;
        }
        let len = u32::from_le_bytes(bytes[..4].try_into().ok()?) as usize;
        bytes = &bytes[4..];
        if bytes.len() < len {
            return None;
        }
        let s = String::from_utf8(bytes[..len].to_vec()).ok()?;
        names.push(s);
        bytes = &bytes[len..];
    }
    (names.len() >= 2).then_some(names)
}

fn classify_slot(name: &str) -> (&'static str, String) {
    if name.eq_ignore_ascii_case("SARC0015") {
        ("autosave", "Autosave (SARC0015)".to_string())
    } else if let Some(rest) = name.strip_prefix("SARC") {
        if let Ok(num) = rest.parse::<u32>() {
            ("story", format!("Story Slot {} ({name})", num + 1))
        } else {
            ("story", format!("Story Save ({name})"))
        }
    } else if name.eq_ignore_ascii_case("Player") {
        ("player", "Player State".to_string())
    } else if name.eq_ignore_ascii_case("SettingsProfileSettings") {
        ("profile", "Game Profile Settings".to_string())
    } else {
        ("other", name.to_string())
    }
}

fn is_slot_folder(name: &str) -> bool {
    name.rsplit_once('~')
        .is_some_and(|(prefix, hash)| {
            !prefix.is_empty()
                && hash.len() == 16
                && hash.bytes().all(|b| b.is_ascii_hexdigit())
        })
}

fn parse_version_folder(name: &str) -> Option<u64> {
    let digits = name.strip_prefix('v')?;
    if digits.is_empty()
        || digits.starts_with('0')
        || !digits.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    digits.parse().ok()
}

fn is_transient_save_rel(rel: &Path) -> bool {
    for comp in rel.components() {
        if let Component::Normal(seg) = comp {
            let s = seg.to_string_lossy();
            let low = s.to_ascii_lowercase();
            if low.starts_with(".__restore_")
                || low.starts_with(".__bootstrap_")
                || low.ends_with(".new")
                || low.ends_with(".gone")
                || low.ends_with(".broken")
                || low.contains(".launcher.tmp.")
            {
                return true;
            }
        }
    }
    false
}

// ============================================================================
// Backup Creation & Discovery
// ============================================================================

fn resolve_backup_dir(paths: &LauncherPaths, lp: &prefs::LauncherPrefs) -> (PathBuf, bool) {
    if let Some(ref custom) = lp.save_backup_dir {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            return (PathBuf::from(trimmed), true);
        }
    }
    (paths.default_save_backups_dir(), false)
}

fn maybe_create_safety_backup(
    ctx: &AppContext,
    tier: ConsoleTier,
    label: &str,
    kind: &str,
) -> ApiResult<Option<SaveBackupRecord>> {
    let effective = effective_saves_path(&ctx.paths, tier);
    if !effective.is_dir() {
        return Ok(None);
    }
    let files = collect_regular_files_relative(&effective)?;
    if files.is_empty() {
        return Ok(None);
    }
    let rec = create_backup_from_dir(ctx, &effective, tier, label, kind)?;
    Ok(Some(rec))
}

fn create_save_backup_internal(
    ctx: &AppContext,
    tier: ConsoleTier,
    label_opt: Option<&str>,
    kind: &str,
) -> ApiResult<SaveBackupRecord> {
    let effective = effective_saves_path(&ctx.paths, tier);
    if !effective.is_dir() {
        return Err(ApiError::validation(format!(
            "No saves directory exists yet for {} ({}).",
            tier.display_name(),
            effective.display()
        )));
    }
    let label = label_opt
        .map(|s| s.to_string())
        .unwrap_or_else(|| format!("{} Snapshot", tier.display_name()));
    create_backup_from_dir(ctx, &effective, tier, &label, kind)
}

fn create_backup_from_dir(
    ctx: &AppContext,
    source_dir: &Path,
    tier: ConsoleTier,
    label: &str,
    kind: &str,
) -> ApiResult<SaveBackupRecord> {
    let files = collect_regular_files_relative(source_dir)?;
    if files.is_empty() {
        return Err(ApiError::validation(format!(
            "No save files found in {} to back up.",
            source_dir.display()
        )));
    }

    let lp = prefs::load_prefs(&ctx.paths);
    let (backup_dir, _) = resolve_backup_dir(&ctx.paths, &lp);
    ctx.paths.assert_not_inside_game_dir(&backup_dir)?;
    fs::create_dir_all(&backup_dir).map_err(|e| {
        ApiError::io(format!(
            "Failed creating save backup directory {}: {e}",
            backup_dir.display()
        ))
    })?;

    let inv = inspect_saves_dir_contents(source_dir);
    let story_slot_count = inv
        .slots
        .iter()
        .filter(|s| s.kind == "story" || s.kind == "autosave")
        .count();

    // Deterministic SHA-256 over sorted relative paths + bytes.
    let mut hasher = Sha256::new();
    let mut total_uncompressed = 0u64;
    for (rel, bytes) in &files {
        hasher.update(rel.as_bytes());
        hasher.update([0u8]);
        hasher.update(&(bytes.len() as u64).to_le_bytes());
        hasher.update(bytes);
        total_uncompressed = total_uncompressed.saturating_add(bytes.len() as u64);
    }
    let content_sha256 = hex::encode(hasher.finalize());

    let now = Utc::now();
    let ts = now.format("%Y%m%d-%H%M%SZ");
    let slug = sanitize_slug(label);
    let seq = next_nonce();
    let id = format!("gta6-save-{}-{ts}-{slug}-{seq:02}", tier.as_str());
    let final_path = backup_dir.join(format!("{id}.zip"));
    let tmp_path = backup_dir.join(format!("{id}.zip.tmp.{}.{seq}", std::process::id()));

    let meta = SaveBackupMeta {
        schema: BACKUP_SCHEMA.to_string(),
        id: id.clone(),
        console: tier.as_str().to_string(),
        label: label.to_string(),
        kind: kind.to_string(),
        created_at_utc: now.to_rfc3339(),
        source_path: source_dir.display().to_string(),
        slot_count: inv.slots.len(),
        story_slot_count,
        file_count: files.len(),
        total_uncompressed_bytes: total_uncompressed,
        content_sha256: content_sha256.clone(),
        slots: inv.slots,
    };

    let write_res = (|| -> ApiResult<()> {
        let file = File::create(&tmp_path)?;
        let mut zip = zip::ZipWriter::new(file);
        let opts = SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);

        let meta_bytes =
            serde_json::to_vec_pretty(&meta).map_err(|e| ApiError::internal(e.to_string()))?;
        zip.start_file(META_FILENAME, opts)
            .map_err(|e| ApiError::io(e.to_string()))?;
        zip.write_all(&meta_bytes)?;

        for (rel, bytes) in &files {
            let entry_name = format!("saves/{rel}");
            zip.start_file(entry_name, opts)
                .map_err(|e| ApiError::io(e.to_string()))?;
            zip.write_all(bytes)?;
        }

        let inner_file = zip.finish().map_err(|e| ApiError::io(e.to_string()))?;
        inner_file.sync_all()?;
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    if let Err(err) = fs::rename(&tmp_path, &final_path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(ApiError::io(format!(
            "Atomic rename of save backup failed {} -> {}: {err}",
            tmp_path.display(),
            final_path.display()
        )));
    }

    let archive_bytes = fs::metadata(&final_path).map(|m| m.len()).unwrap_or(0);
    Ok(SaveBackupRecord {
        id: meta.id,
        path: final_path.display().to_string(),
        filename: final_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_string(),
        source: "launcher_zip".to_string(),
        read_only: false,
        console: Some(meta.console),
        label: meta.label,
        kind: meta.kind,
        created_at_utc: meta.created_at_utc,
        file_count: meta.file_count,
        slot_count: meta.slot_count,
        story_slot_count: meta.story_slot_count,
        archive_bytes,
        uncompressed_bytes: meta.total_uncompressed_bytes,
        sha256: Some(meta.content_sha256),
        has_manifest: true,
    })
}

fn list_launcher_backups(backup_dir: &Path) -> Vec<SaveBackupRecord> {
    let Ok(rd) = fs::read_dir(backup_dir) else {
        return Vec::new();
    };
    let mut records = Vec::new();
    for entry in rd.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        if !ext.eq_ignore_ascii_case("zip") {
            continue;
        }
        if let Some(rec) = inspect_zip_backup_record(&path, "launcher_zip", false) {
            records.push(rec);
        }
    }
    records.sort_by(|a, b| b.created_at_utc.cmp(&a.created_at_utc));
    records
}

fn list_legacy_archives(paths: &LauncherPaths) -> Vec<SaveBackupRecord> {
    let mut records = Vec::new();

    // 1. Read-only legacy directories `H:\GTA6HUST\backups\saves-*`
    if let Ok(rd) = fs::read_dir(paths.legacy_backups_dir()) {
        for entry in rd.flatten() {
            let p = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if p.is_dir() && name.to_ascii_lowercase().starts_with("saves-") {
                let inv = inspect_saves_dir_contents(&p);
                let story_slots = inv
                    .slots
                    .iter()
                    .filter(|s| s.kind == "story" || s.kind == "autosave")
                    .count();
                let mtime = inv
                    .last_modified
                    .or_else(|| fs::metadata(&p).and_then(|m| m.modified()).ok())
                    .map(format_system_time)
                    .unwrap_or_else(|| "Unknown".to_string());
                records.push(SaveBackupRecord {
                    id: format!("legacy_dir:{name}"),
                    path: p.display().to_string(),
                    filename: name.clone(),
                    source: "legacy_dir".to_string(),
                    read_only: true,
                    console: None,
                    label: format!("Legacy Folder: {name}"),
                    kind: "legacy".to_string(),
                    created_at_utc: mtime,
                    file_count: inv.file_count,
                    slot_count: inv.slots.len(),
                    story_slot_count: story_slots,
                    archive_bytes: inv.total_bytes,
                    uncompressed_bytes: inv.total_bytes,
                    sha256: None,
                    has_manifest: false,
                });
            }
        }
    }

    // 2. Read-only root save zips `H:\GTA6HUST\save-*.zip` (e.g. `save-7952987A-20261130.zip`)
    if let Ok(rd) = fs::read_dir(paths.root()) {
        for entry in rd.flatten() {
            let p = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            let low = name.to_ascii_lowercase();
            if p.is_file() && low.starts_with("save-") && low.ends_with(".zip") {
                if let Some(mut rec) = inspect_zip_backup_record(&p, "legacy_zip", true) {
                    rec.id = format!("legacy_zip:{name}");
                    rec.label = format!("Root Archive: {name}");
                    rec.kind = "legacy".to_string();
                    records.push(rec);
                }
            }
        }
    }

    records.sort_by(|a, b| b.created_at_utc.cmp(&a.created_at_utc));
    records
}

fn inspect_zip_backup_record(
    path: &Path,
    source: &str,
    read_only: bool,
) -> Option<SaveBackupRecord> {
    let file = File::open(path).ok()?;
    let archive_bytes = file.metadata().map(|m| m.len()).unwrap_or(0);
    let mtime = file
        .metadata()
        .and_then(|m| m.modified())
        .ok()
        .map(format_system_time)
        .unwrap_or_else(|| "Unknown".to_string());
    let filename = path.file_name()?.to_string_lossy().into_owned();
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| filename.clone());

    let mut zip = zip::ZipArchive::new(file).ok()?;

    // Fast path: launcher backup with `save-backup-meta.json`.
    if let Ok(mut meta_entry) = zip.by_name(META_FILENAME) {
        let mut buf = String::new();
        if meta_entry.read_to_string(&mut buf).is_ok() {
            if let Ok(meta) = serde_json::from_str::<SaveBackupMeta>(&buf) {
                return Some(SaveBackupRecord {
                    id: meta.id,
                    path: path.display().to_string(),
                    filename,
                    source: source.to_string(),
                    read_only,
                    console: Some(meta.console),
                    label: meta.label,
                    kind: meta.kind,
                    created_at_utc: meta.created_at_utc,
                    file_count: meta.file_count,
                    slot_count: meta.slot_count,
                    story_slot_count: meta.story_slot_count,
                    archive_bytes,
                    uncompressed_bytes: meta.total_uncompressed_bytes,
                    sha256: Some(meta.content_sha256),
                    has_manifest: true,
                });
            }
        }
    }

    // Fallback: inspect plain save archive entries (e.g., `save-7952987A-20261130.zip`).
    let mut file_count = 0usize;
    let mut uncompressed = 0u64;
    let mut slots_seen: BTreeSet<String> = BTreeSet::new();
    let mut story_seen: BTreeSet<String> = BTreeSet::new();

    for i in 0..zip.len() {
        let Ok(entry) = zip.by_index(i) else {
            continue;
        };
        if entry.is_dir() {
            continue;
        }
        let Ok(raw_name) = entry.name() else {
            continue;
        };
        let name = raw_name.replace('\\', "/");
        if is_ignored_archive_entry(&name) {
            continue;
        }
        file_count += 1;
        uncompressed = uncompressed.saturating_add(entry.size());
        for seg in name.split('/') {
            if is_slot_folder(seg) {
                if let Some((slot_base, _)) = seg.rsplit_once('~') {
                    slots_seen.insert(slot_base.to_string());
                    if slot_base.starts_with("SARC") {
                        story_seen.insert(slot_base.to_string());
                    }
                }
            }
        }
    }

    Some(SaveBackupRecord {
        id: stem.clone(),
        path: path.display().to_string(),
        filename,
        source: source.to_string(),
        read_only,
        console: None,
        label: stem,
        kind: "external".to_string(),
        created_at_utc: mtime,
        file_count,
        slot_count: slots_seen.len(),
        story_slot_count: story_seen.len(),
        archive_bytes,
        uncompressed_bytes: uncompressed,
        sha256: None,
        has_manifest: false,
    })
}

enum BackupSource {
    Zip(PathBuf),
    Dir(PathBuf),
}

fn resolve_backup_source(ctx: &AppContext, id_or_path: &str) -> ApiResult<BackupSource> {
    if let Some(dir_name) = id_or_path.strip_prefix("legacy_dir:") {
        validate_single_filename(dir_name)?;
        let dir = ctx.paths.legacy_backups_dir().join(dir_name);
        if !dir.is_dir() {
            return Err(ApiError::not_found(format!(
                "Legacy save folder not found: {}",
                dir.display()
            )));
        }
        return Ok(BackupSource::Dir(dir));
    }
    if let Some(zip_name) = id_or_path.strip_prefix("legacy_zip:") {
        validate_single_filename(zip_name)?;
        let file = ctx.paths.root().join(zip_name);
        if !file.is_file() {
            return Err(ApiError::not_found(format!(
                "Root save archive not found: {}",
                file.display()
            )));
        }
        return Ok(BackupSource::Zip(file));
    }

    let direct = PathBuf::from(id_or_path.trim_matches('"'));
    if direct.is_absolute() {
        if direct.is_file() {
            return Ok(BackupSource::Zip(direct));
        }
        if direct.is_dir() {
            return Ok(BackupSource::Dir(direct));
        }
        return Err(ApiError::not_found(format!(
            "Backup path not found: {}",
            direct.display()
        )));
    }

    // Lookup by backup ID or filename inside configured Save Backup Folder.
    let lp = prefs::load_prefs(&ctx.paths);
    let (backup_dir, _) = resolve_backup_dir(&ctx.paths, &lp);
    let direct_zip = if id_or_path.to_ascii_lowercase().ends_with(".zip") {
        backup_dir.join(id_or_path)
    } else {
        backup_dir.join(format!("{id_or_path}.zip"))
    };
    if direct_zip.is_file() {
        return Ok(BackupSource::Zip(direct_zip));
    }

    for rec in list_launcher_backups(&backup_dir) {
        if rec.id == id_or_path || rec.filename.eq_ignore_ascii_case(id_or_path) {
            return Ok(BackupSource::Zip(PathBuf::from(rec.path)));
        }
    }

    Err(ApiError::not_found(format!(
        "Save backup `{id_or_path}` not found."
    )))
}

// ============================================================================
// Zip-Slip Protection, Layout Normalization & Atomic Swap
// ============================================================================

/// Reads and validates a `.zip` save archive, enforcing strict zip-slip protection,
/// uncompressed size cap, and Hustler save layout verification (`saves/...`,
/// `7952987A/saves/...`, `data/7952987A/saves/...`, or bare `<16hex>/...`).
fn read_and_validate_save_zip(zip_path: &Path) -> ApiResult<Vec<(String, Vec<u8>)>> {
    let file = File::open(zip_path).map_err(|e| {
        ApiError::io(format!("Cannot open save archive {}: {e}", zip_path.display()))
    })?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| {
        ApiError::validation(format!(
            "Invalid or corrupted .zip archive {}: {e}",
            zip_path.display()
        ))
    })?;

    if zip.len() > MAX_ARCHIVE_FILES {
        return Err(ApiError::validation(format!(
            "Archive exceeds maximum entry limit ({MAX_ARCHIVE_FILES} entries)."
        )));
    }

    let mut raw_entries: Vec<(String, Vec<u8>)> = Vec::new();
    let mut total_bytes = 0u64;

    for i in 0..zip.len() {
        let entry = zip
            .by_index(i)
            .map_err(|e| ApiError::validation(format!("Failed reading zip entry #{i}: {e}")))?;
        let raw_name = entry
            .name()
            .map_err(|e| ApiError::validation(format!("Invalid zip entry name at #{i}: {e}")))?
            .into_owned();

        // Reject symlinks inside zip archives!
        if entry.is_symlink() {
            return Err(ApiError::validation(format!(
                "Archive contains forbidden symlink entry: `{raw_name}`"
            )));
        }

        // Validate EVERY entry path (including dirs) for zip-slip before skipping anything!
        let clean_name = sanitize_archive_rel_path(&raw_name)?;
        if entry.is_dir() || clean_name.is_empty() || is_ignored_archive_entry(&clean_name) {
            continue;
        }
        if clean_name.eq_ignore_ascii_case(META_FILENAME) {
            continue;
        }

        let remaining = MAX_ARCHIVE_UNCOMPRESSED_BYTES.saturating_sub(total_bytes);
        let mut buf = Vec::new();
        let mut limited = entry.take(remaining.saturating_add(1));
        limited.read_to_end(&mut buf)?;
        if buf.len() as u64 > remaining {
            return Err(ApiError::validation(
                "Archive exceeds 512 MiB uncompressed safety cap.",
            ));
        }
        total_bytes = total_bytes.saturating_add(buf.len() as u64);
        raw_entries.push((clean_name, buf));
    }

    normalize_and_verify_save_entries(raw_entries)
}

fn read_and_validate_save_dir(dir: &Path) -> ApiResult<Vec<(String, Vec<u8>)>> {
    if !dir.is_dir() {
        return Err(ApiError::not_found(format!(
            "Save source folder does not exist: {}",
            dir.display()
        )));
    }
    let collected = collect_regular_files_relative(dir)?;
    normalize_and_verify_save_entries(collected)
}

fn normalize_and_verify_save_entries(
    raw_entries: Vec<(String, Vec<u8>)>,
) -> ApiResult<Vec<(String, Vec<u8>)>> {
    if raw_entries.is_empty() {
        return Err(ApiError::validation(
            "Archive or folder contains no save files.",
        ));
    }

    let mut normalized: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut valid_manifest_count = 0usize;

    for (raw_rel, bytes) in raw_entries {
        let Some(stripped) = strip_save_root_prefix(&raw_rel) else {
            continue;
        };
        let rel_path = Path::new(&stripped);
        if is_transient_save_rel(rel_path) {
            continue;
        }
        if is_valid_save_manifest_path(&stripped, &bytes) {
            valid_manifest_count += 1;
        }
        normalized.insert(stripped, bytes);
    }

    if normalized.is_empty() || valid_manifest_count == 0 {
        return Err(ApiError::validation(
            "Archive does not contain a valid GTA VI Hustler save layout (expected `<slot>~<hash>/v<n>/manifest` under `saves/`, `7952987A/saves/`, or `<user_id>/...`).",
        ));
    }

    Ok(normalized.into_iter().collect())
}

/// Strips wrapper prefixes so all Hustler archive formats normalize to `<user_hex>/<config>/<slot>~<hash>/v<n>/<file>`:
/// 1. `saves/...` (launcher backups)
/// 2. `7952987A/saves/...` (root `save-7952987A-20261130.zip`)
/// 3. `data/7952987A/saves/...` or `<any>/saves/...`
/// 4. Bare `0009000000000001/...` (`backups/saves-20261225-prologue-bak`)
fn strip_save_root_prefix(clean_rel: &str) -> Option<String> {
    let segs: Vec<&str> = clean_rel.split('/').filter(|s| !s.is_empty()).collect();
    if segs.is_empty() {
        return None;
    }
    // Look for a `saves` directory segment followed by save content.
    if let Some(pos) = segs.iter().position(|s| s.eq_ignore_ascii_case("saves")) {
        if pos + 1 < segs.len() {
            return Some(segs[pos + 1..].join("/"));
        }
        return None;
    }
    // Bare `<16-hex-user>/<config>/<slot>~<16hex>/...`
    if segs.len() >= 4
        && segs[0].len() == 16
        && segs[0].bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Some(segs.join("/"));
    }
    // Check if there's a wrapper folder directly above `<16-hex-user>/...`
    if let Some(pos) = segs.iter().enumerate().find_map(|(i, s)| {
        (s.len() == 16
            && s.bytes().all(|b| b.is_ascii_hexdigit())
            && i + 3 < segs.len()
            && is_slot_folder(segs[i + 2]))
        .then_some(i)
    }) {
        return Some(segs[pos..].join("/"));
    }
    None
}

fn is_valid_save_manifest_path(rel: &str, bytes: &[u8]) -> bool {
    let segs: Vec<&str> = rel.split('/').collect();
    if segs.len() < 3 {
        return false;
    }
    let file_name = segs[segs.len() - 1];
    let ver_name = segs[segs.len() - 2];
    let slot_name = segs[segs.len() - 3];
    file_name == "manifest"
        && parse_version_folder(ver_name).is_some()
        && is_slot_folder(slot_name)
        && parse_hustler_manifest(bytes).is_some()
}

fn sanitize_archive_rel_path(raw: &str) -> ApiResult<String> {
    if raw.contains('\0') {
        return Err(ApiError::validation(
            "Zip-slip guard rejected archive entry containing NUL byte.",
        ));
    }
    let replaced = raw.replace('\\', "/");
    if replaced.starts_with('/') || replaced.contains(':') {
        return Err(ApiError::validation(format!(
            "Zip-slip guard rejected absolute or drive-qualified archive entry: `{raw}`"
        )));
    }
    let mut parts = Vec::new();
    for seg in replaced.split('/') {
        if seg.is_empty() {
            continue;
        }
        if seg == "." || seg == ".." {
            return Err(ApiError::validation(format!(
                "Zip-slip guard rejected path traversal entry: `{raw}`"
            )));
        }
        if is_windows_reserved_name(seg) {
            return Err(ApiError::validation(format!(
                "Zip-slip guard rejected reserved Windows filename in archive: `{raw}`"
            )));
        }
        parts.push(seg);
    }
    Ok(parts.join("/"))
}

fn is_windows_reserved_name(seg: &str) -> bool {
    let stem = seg.split('.').next().unwrap_or(seg).to_ascii_uppercase();
    matches!(
        stem.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

fn is_ignored_archive_entry(clean_rel: &str) -> bool {
    let low = clean_rel.to_ascii_lowercase();
    low.starts_with("__macosx/")
        || low.ends_with("/.ds_store")
        || low == ".ds_store"
        || low.ends_with("/thumbs.db")
        || low == "thumbs.db"
}

/// Atomically applies validated save files to `tier`'s active saves directory:
/// - Default mode: stages in sibling `saves.new.<nonce>` and swaps `saves` with rollback.
/// - Custom NTFS Junction mode: swaps contents directly inside target folder while
///   keeping the NTFS junction at `<data>\7952987A\saves` 100% intact!
fn atomic_apply_save_entries(
    ctx: &AppContext,
    tier: ConsoleTier,
    entries: &[(String, Vec<u8>)],
) -> ApiResult<(PathBuf, usize, usize)> {
    let default_saves = ctx.paths.saves_dir(tier);
    let title_dir = ctx.paths.title_dir(tier);
    let path_lock = ctx.path_locks.lock_for(&default_saves);
    let _guard = path_lock.lock().unwrap();

    if junction::is_directory_junction(&default_saves) {
        let Some(target) = junction::read_junction_target(&default_saves) else {
            return Err(ApiError::io(
                "Active saves folder junction target could not be read.",
            ));
        };
        ctx.paths.assert_not_inside_game_dir(&target)?;
        if !target.is_dir() {
            return Err(ApiError::io(format!(
                "Custom active saves folder is missing or disconnected: {}. Reconnect the drive or Reset to Default.",
                target.display()
            )));
        }
        swap_entries_inside_dir(&target, entries)?;
        let inv = inspect_saves_dir_contents(&target);
        return Ok((target, entries.len(), inv.slots.len()));
    }

    ctx.paths.assert_writable_launcher_target(&title_dir)?;
    fs::create_dir_all(&title_dir)?;

    let nonce = next_nonce();
    let staging = title_dir.join(format!("saves.new.{nonce}"));
    let backup_prev = title_dir.join(format!("saves.prev.{nonce}"));

    if staging.exists() {
        let _ = fs::remove_dir_all(&staging);
    }

    if let Err(err) = (|| -> ApiResult<()> {
        write_collected_files(entries, &staging)?;
        verify_written_files(entries, &staging)?;
        Ok(())
    })() {
        let _ = fs::remove_dir_all(&staging);
        return Err(err);
    }

    let had_existing = default_saves.exists();
    if had_existing {
        if let Err(err) = fs::rename(&default_saves, &backup_prev) {
            let _ = fs::remove_dir_all(&staging);
            return Err(ApiError::io(format!(
                "Could not swap existing saves directory {}: {err}",
                default_saves.display()
            )));
        }
    }

    if let Err(err) = fs::rename(&staging, &default_saves) {
        // Immediate rollback so saves are NEVER lost!
        if had_existing && backup_prev.exists() {
            let _ = fs::rename(&backup_prev, &default_saves);
        }
        let _ = fs::remove_dir_all(&staging);
        return Err(ApiError::io(format!(
            "Atomic swap saves.new -> saves failed (rolled back cleanly): {err}"
        )));
    }

    if had_existing && backup_prev.exists() {
        let _ = fs::remove_dir_all(&backup_prev);
    }

    let inv = inspect_saves_dir_contents(&default_saves);
    Ok((default_saves, entries.len(), inv.slots.len()))
}

/// Same-volume rollback-safe replacement of top-level entries inside a custom saves directory `dir`
/// without renaming `dir` itself (preserves NTFS junction + survives Explorer open on `dir`!).
fn swap_entries_inside_dir(dir: &Path, entries: &[(String, Vec<u8>)]) -> ApiResult<()> {
    let nonce = next_nonce();
    let stage_new = dir.join(format!(".__restore_new_{nonce}"));
    let stage_old = dir.join(format!(".__restore_old_{nonce}"));

    if let Err(err) = (|| -> ApiResult<()> {
        write_collected_files(entries, &stage_new)?;
        verify_written_files(entries, &stage_new)?;
        Ok(())
    })() {
        let _ = fs::remove_dir_all(&stage_new);
        return Err(err);
    }

    fs::create_dir_all(&stage_old)?;
    let mut moved_old: Vec<std::ffi::OsString> = Vec::new();
    let mut moved_new: Vec<std::ffi::OsString> = Vec::new();

    let swap_res = (|| -> ApiResult<()> {
        // 1. Move existing entries aside into `.__restore_old_<nonce>`.
        for item in fs::read_dir(dir)? {
            let item = item?;
            let fname = item.file_name();
            let lossy = fname.to_string_lossy();
            if lossy.starts_with(".__restore_") {
                continue;
            }
            fs::rename(item.path(), stage_old.join(&fname))?;
            moved_old.push(fname);
        }

        // 2. Move staged entries from `.__restore_new_<nonce>` into `dir`.
        for item in fs::read_dir(&stage_new)? {
            let item = item?;
            let fname = item.file_name();
            fs::rename(item.path(), dir.join(&fname))?;
            moved_new.push(fname);
        }
        Ok(())
    })();

    if let Err(err) = swap_res {
        // Full rollback!
        for fname in moved_new {
            let p = dir.join(&fname);
            let _ = if p.is_dir() {
                fs::remove_dir_all(&p)
            } else {
                fs::remove_file(&p)
            };
        }
        for fname in moved_old {
            let _ = fs::rename(stage_old.join(&fname), dir.join(&fname));
        }
        let _ = fs::remove_dir_all(&stage_new);
        let _ = fs::remove_dir_all(&stage_old);
        return Err(err);
    }

    let _ = fs::remove_dir_all(&stage_new);
    let _ = fs::remove_dir_all(&stage_old);
    Ok(())
}

// ============================================================================
// Validation & File Helpers
// ============================================================================

fn validate_backup_dir_candidate(paths: &LauncherPaths, candidate: &Path) -> ApiResult<()> {
    if !candidate.is_absolute() {
        return Err(ApiError::validation(
            "Save backup folder must be an absolute path.",
        ));
    }
    if is_drive_root(candidate) {
        return Err(ApiError::validation(
            "Save backup folder cannot be a bare drive root (create a subfolder, e.g. D:\\GTA6-SaveBackups).",
        ));
    }
    paths.assert_not_inside_game_dir(candidate)?;

    let cand_norm = canonical_or_normalized(candidate);
    let forbidden = [
        paths.bin_dir(),
        paths.root().join("source"),
        paths.legacy_backups_dir(),
        paths.saves_dir(ConsoleTier::SeriesX),
        paths.saves_dir(ConsoleTier::SeriesS),
        effective_saves_path(paths, ConsoleTier::SeriesX),
        effective_saves_path(paths, ConsoleTier::SeriesS),
    ];
    for f in &forbidden {
        let fn_norm = canonical_or_normalized(f);
        if path_starts_with_ci(&cand_norm, &fn_norm) {
            return Err(ApiError::validation(format!(
                "Refusing save backup folder inside protected or active saves directory: {}",
                f.display()
            )));
        }
    }
    Ok(())
}

fn validate_active_saves_candidate(
    paths: &LauncherPaths,
    lp: &prefs::LauncherPrefs,
    tier: ConsoleTier,
    candidate: &Path,
) -> ApiResult<()> {
    if !candidate.is_absolute() {
        return Err(ApiError::validation(
            "Custom active saves folder must be an absolute local path.",
        ));
    }
    let raw_s = candidate.to_string_lossy();
    if raw_s.starts_with(r"\\") {
        return Err(ApiError::validation(
            "Active game saves folder must be on a local drive (NTFS directory junctions do not support network UNC shares). Use Custom Save Backup Folder for network storage.",
        ));
    }
    if is_drive_root(candidate) {
        return Err(ApiError::validation(
            "Custom active saves folder cannot be a bare drive root (pick a dedicated subfolder, e.g. D:\\GTA6-Saves\\SeriesX).",
        ));
    }

    paths.assert_not_inside_game_dir(candidate)?;

    let cand_norm = canonical_or_normalized(candidate);

    // Reject Windows system folders.
    for env_key in ["SystemRoot", "ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(sys_dir) = std::env::var_os(env_key) {
            let sys_norm = canonical_or_normalized(Path::new(&sys_dir));
            if path_starts_with_ci(&cand_norm, &sys_norm) {
                return Err(ApiError::validation(format!(
                    "Refusing custom saves folder inside Windows system directory: {}",
                    sys_norm.display()
                )));
            }
        }
    }

    // Enforce Hustler's own `larp-core/src/policy.rs` `.larp-root` guard!
    for anc in cand_norm.ancestors() {
        if anc.join(".larp-root").is_file() {
            return Err(ApiError::validation(format!(
                "Refusing custom saves folder inside a Hustler/larp source repository ({}).",
                anc.display()
            )));
        }
    }

    // Reject protected launcher/port subdirectories.
    let protected = [
        paths.bin_dir(),
        paths.root().join("source"),
        paths.legacy_backups_dir(),
        paths.launcher_data_dir(),
        paths.title_dir(tier),
        paths.title_dir(tier.other()),
    ];
    for p in &protected {
        let p_norm = canonical_or_normalized(p);
        if path_starts_with_ci(&cand_norm, &p_norm) || path_starts_with_ci(&p_norm, &cand_norm) {
            return Err(ApiError::validation(format!(
                "Custom active saves folder cannot overlap protected launcher directory: {}",
                p.display()
            )));
        }
    }

    // Prevent Series X and Series S from colliding on the exact same/overlapping folder.
    let other_effective = canonical_or_normalized(&effective_saves_path(paths, tier.other()));
    if path_starts_with_ci(&cand_norm, &other_effective)
        || path_starts_with_ci(&other_effective, &cand_norm)
    {
        return Err(ApiError::validation(format!(
            "Custom saves folder for {} cannot overlap {}'s active saves folder ({}). Use a separate subfolder per console tier.",
            tier.display_name(),
            tier.other().display_name(),
            other_effective.display()
        )));
    }

    // Prevent overlapping the configured Save Backup Folder.
    let (backup_dir, _) = resolve_backup_dir(paths, lp);
    let backup_norm = canonical_or_normalized(&backup_dir);
    if path_starts_with_ci(&cand_norm, &backup_norm)
        || path_starts_with_ci(&backup_norm, &cand_norm)
    {
        return Err(ApiError::validation(
            "Custom active saves folder cannot overlap the Save Backup Folder (use separate folders).",
        ));
    }

    Ok(())
}

fn is_drive_root(path: &Path) -> bool {
    let mut non_prefix_count = 0usize;
    for comp in path.components() {
        match comp {
            Component::Prefix(_) | Component::RootDir => {}
            _ => non_prefix_count += 1,
        }
    }
    non_prefix_count == 0
}

fn probe_dir_writable(dir: &Path) -> ApiResult<()> {
    let probe = dir.join(format!(
        ".gta6hust_write_probe_{}_{}",
        std::process::id(),
        next_nonce()
    ));
    fs::write(&probe, b"ok").map_err(|e| {
        ApiError::validation(format!(
            "Folder is not writable ({}): {e}",
            dir.display()
        ))
    })?;
    let _ = fs::remove_file(&probe);
    Ok(())
}

fn collect_regular_files_relative(root: &Path) -> ApiResult<Vec<(String, Vec<u8>)>> {
    let mut out = Vec::new();
    if !root.is_dir() {
        return Ok(out);
    }
    for entry in WalkDir::new(root).follow_links(false) {
        let entry = entry.map_err(|e| ApiError::io(e.to_string()))?;
        let p = entry.path();
        if p == root {
            continue;
        }
        let rel = p
            .strip_prefix(root)
            .map_err(|e| ApiError::internal(e.to_string()))?;
        if is_transient_save_rel(rel) {
            continue;
        }
        let ft = entry.file_type();
        if ft.is_symlink() || !ft.is_file() {
            continue;
        }
        let rel_str = rel.to_string_lossy().replace('\\', "/");
        let bytes = fs::read(p)?;
        out.push((rel_str, bytes));
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

fn write_collected_files(files: &[(String, Vec<u8>)], dest_root: &Path) -> ApiResult<()> {
    fs::create_dir_all(dest_root)?;
    for (rel, bytes) in files {
        let target = dest_root.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut f = File::create(&target)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    Ok(())
}

fn verify_written_files(files: &[(String, Vec<u8>)], dest_root: &Path) -> ApiResult<()> {
    for (rel, bytes) in files {
        let target = dest_root.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
        let meta = fs::metadata(&target).map_err(|e| {
            ApiError::io(format!(
                "Verification failed — missing written file {}: {e}",
                target.display()
            ))
        })?;
        if meta.len() != bytes.len() as u64 {
            return Err(ApiError::io(format!(
                "Verification failed — size mismatch on {} (expected {} bytes, got {})",
                target.display(),
                bytes.len(),
                meta.len()
            )));
        }
    }
    Ok(())
}

fn set_pref_custom_saves(lp: &mut prefs::LauncherPrefs, tier: ConsoleTier, val: Option<String>) {
    match tier {
        ConsoleTier::SeriesX => lp.custom_saves_dir_x = val,
        ConsoleTier::SeriesS => lp.custom_saves_dir_s = val,
    }
}

fn parse_console_param(params: &Value, key: &str) -> ApiResult<ConsoleTier> {
    let raw = params
        .get(key)
        .and_then(|v| v.as_str())
        .ok_or_else(|| ApiError::validation(format!("Missing `{key}` (`x` or `s`)")))?;
    ConsoleTier::from_str_opt(raw)
        .ok_or_else(|| ApiError::validation(format!("Invalid console tier `{raw}` (expected `x` or `s`)")))
}

fn validate_single_filename(name: &str) -> ApiResult<()> {
    if name.is_empty()
        || name.contains('/')
        || name.contains('\\')
        || name.contains("..")
        || name.contains(':')
    {
        return Err(ApiError::validation(format!(
            "Invalid archive identifier: `{name}`"
        )));
    }
    Ok(())
}

fn path_eq_ci(a: &Path, b: &Path) -> bool {
    path_starts_with_ci(a, b) && path_starts_with_ci(b, a)
}

fn sanitize_slug(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(32));
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            out.push(ch.to_ascii_lowercase());
        } else if ch.is_whitespace() || ch == '.' || ch == '/' || ch == '\\' {
            if !out.ends_with('_') {
                out.push('_');
            }
        }
        if out.len() >= 32 {
            break;
        }
    }
    let trimmed = out.trim_matches('_');
    if trimmed.is_empty() {
        "snapshot".to_string()
    } else {
        trimmed.to_string()
    }
}

fn format_system_time(st: SystemTime) -> String {
    DateTime::<Utc>::from(st).to_rfc3339()
}

// ============================================================================
// Isolated `%TEMP%` Unit Tests (ZERO writes to `H:\GTA6HUST\`)
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::protocol::ErrorCode;
    use crate::services::launcher::preflight;
    use crate::services::launcher::runner::copy_saves_if_needed;
    use tempfile::TempDir;

    fn build_hustler_manifest(name: &str, shown: &str, parts: &[&str]) -> Vec<u8> {
        let mut out = Vec::new();
        for s in [name, shown].into_iter().chain(parts.iter().copied()) {
            out.extend_from_slice(&(s.len() as u32).to_le_bytes());
            out.extend_from_slice(s.as_bytes());
        }
        out
    }

    fn write_sample_slot(
        saves_root: &Path,
        slot_folder: &str,
        slot_name: &str,
        version: u64,
        payload: &[u8],
        include_blobs: bool,
    ) {
        let vdir = saves_root
            .join("0009000000000001")
            .join("00000000-0000-0000-0000-00007952987a")
            .join(slot_folder)
            .join(format!("v{version}"));
        fs::create_dir_all(&vdir).unwrap();
        let manifest = build_hustler_manifest(
            slot_name,
            slot_name,
            &["Save Game Data", "Save Game Header"],
        );
        fs::write(vdir.join("manifest"), manifest).unwrap();
        if include_blobs {
            fs::write(vdir.join("blobs"), 2u32.to_le_bytes()).unwrap();
        }
        fs::write(vdir.join("0"), payload).unwrap();
        fs::write(vdir.join("1"), b"HDR-296").unwrap();
    }

    fn make_zip(path: &Path, files: &[(&str, &[u8])]) {
        let f = File::create(path).unwrap();
        let mut zip = zip::ZipWriter::new(f);
        let opts = SimpleFileOptions::default();
        for (name, bytes) in files {
            zip.start_file(*name, opts).unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap();
    }

    #[test]
    fn backup_and_restore_roundtrip_with_manifest_and_safety_snapshot() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("port");
        let ctx = AppContext::new_for_test(root.clone());

        let x_saves = ctx.paths.saves_dir(ConsoleTier::SeriesX);
        write_sample_slot(
            &x_saves,
            "SARC0015~f3ad35e1a05a7da0",
            "SARC0015",
            57,
            b"chapter-5-autosave",
            true,
        );
        write_sample_slot(
            &x_saves,
            "SARC0000~f3a9b4e1a0576c96",
            "SARC0000",
            1,
            b"manual-slot-1",
            true,
        );
        write_sample_slot(
            &x_saves,
            "Player~333dc56ddffd8ea0",
            "Player",
            51,
            b"player-state",
            true,
        );

        let st = handle("get_state", json!({}), &ctx).unwrap();
        assert_eq!(st["series_x"]["slot_count"], 3);
        assert_eq!(st["series_x"]["story_slot_count"], 2);
        assert_eq!(st["series_x"]["file_count"], 12);

        // Create labeled backup
        let created = handle(
            "create_backup",
            json!({ "console": "x", "label": "Before Bank Heist" }),
            &ctx,
        )
        .unwrap();
        let backup_id = created["backup"]["id"].as_str().unwrap().to_string();
        assert_eq!(created["backup"]["slot_count"], 3);
        assert_eq!(created["backup"]["file_count"], 12);
        assert_eq!(created["backup"]["has_manifest"], true);

        // Mutate live save
        write_sample_slot(
            &x_saves,
            "SARC0015~f3ad35e1a05a7da0",
            "SARC0015",
            58,
            b"mutated-after-heist",
            true,
        );

        // Restore original backup -> must create automatic pre_restore safety backup AND restore exact bytes!
        let restored = handle(
            "restore_backup",
            json!({ "backup_id_or_path": backup_id, "target_console": "x" }),
            &ctx,
        )
        .unwrap();
        assert_eq!(restored["restored"], true);
        assert!(restored["safety_backup"].is_object());
        assert_eq!(restored["safety_backup"]["kind"], "pre_restore");

        let v57 = x_saves
            .join("0009000000000001")
            .join("00000000-0000-0000-0000-00007952987a")
            .join("SARC0015~f3ad35e1a05a7da0")
            .join("v57")
            .join("0");
        assert_eq!(fs::read(&v57).unwrap(), b"chapter-5-autosave");
        // v58 must be gone after clean atomic swap!
        assert!(!v57.parent().unwrap().parent().unwrap().join("v58").exists());

        // Now 2 backups should exist (manual + pre_restore)
        let st2 = handle("get_state", json!({}), &ctx).unwrap();
        assert_eq!(st2["backups"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn import_zip_handles_all_hustler_layouts_and_blocks_zip_slip_and_junk() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("port");
        let ctx = AppContext::new_for_test(root.clone());

        // 1. Exact `save-7952987A-20261130.zip` layout (`7952987A/saves/...`, no `blobs` file)
        let root_zip = tmp.path().join("save-7952987A-20261130.zip");
        let man = build_hustler_manifest("SARC0015", "SARC0015", &["Save Game Data", "Save Game Header"]);
        make_zip(
            &root_zip,
            &[
                ("7952987A/saves/0009000000000001/00000000-0000-0000-0000-00007952987a/SARC0015~f3ad35e1a05a7da0/v5/manifest", &man),
                ("7952987A/saves/0009000000000001/00000000-0000-0000-0000-00007952987a/SARC0015~f3ad35e1a05a7da0/v5/0", b"nov30-save"),
                ("7952987A/saves/0009000000000001/00000000-0000-0000-0000-00007952987a/SARC0015~f3ad35e1a05a7da0/v5/1", b"hdr"),
            ],
        );

        let imp = handle(
            "import_zip",
            json!({ "zip_path": root_zip.display().to_string(), "target_console": "x" }),
            &ctx,
        )
        .unwrap();
        assert_eq!(imp["imported"], true);
        assert_eq!(imp["restored_slots"], 1);
        let restored_blob = ctx
            .paths
            .saves_dir(ConsoleTier::SeriesX)
            .join("0009000000000001/00000000-0000-0000-0000-00007952987a/SARC0015~f3ad35e1a05a7da0/v5/0");
        assert_eq!(fs::read(&restored_blob).unwrap(), b"nov30-save");

        // 2. Zip-slip attack MUST be rejected with Validation error (existing saves untouched!)
        let evil_zip = tmp.path().join("evil.zip");
        make_zip(
            &evil_zip,
            &[
                ("saves/../../pwned.txt", b"evil"),
                ("saves/0009000000000001/00000000-0000-0000-0000-00007952987a/SARC0015~f3ad35e1a05a7da0/v5/manifest", &man),
            ],
        );
        let err = handle(
            "import_zip",
            json!({ "zip_path": evil_zip.display().to_string(), "target_console": "x" }),
            &ctx,
        )
        .unwrap_err();
        assert_eq!(err.code, ErrorCode::Validation);
        assert!(err.message.to_lowercase().contains("zip-slip"));
        assert_eq!(fs::read(&restored_blob).unwrap(), b"nov30-save");

        // 3. Random unrelated non-save zip MUST be rejected!
        let mod_zip = tmp.path().join("random-mod.zip");
        make_zip(&mod_zip, &[("plugins/cool.asi", b"MZ")]);
        let err_mod = handle(
            "import_zip",
            json!({ "zip_path": mod_zip.display().to_string(), "target_console": "x" }),
            &ctx,
        )
        .unwrap_err();
        assert_eq!(err_mod.code, ErrorCode::Validation);
    }

    #[test]
    fn custom_active_saves_dir_ntfs_junction_migrate_restore_and_reset() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("port");
        let custom_x = tmp.path().join("My Custom & Spaced Saves").join("SeriesX");
        let ctx = AppContext::new_for_test(root.clone());

        let default_x = ctx.paths.saves_dir(ConsoleTier::SeriesX);
        write_sample_slot(
            &default_x,
            "SARC0015~f3ad35e1a05a7da0",
            "SARC0015",
            10,
            b"initial-x-save",
            true,
        );

        // Create a backup first so we can test restore through junction later!
        let bak = handle(
            "create_backup",
            json!({ "console": "x", "label": "Pre Junction" }),
            &ctx,
        )
        .unwrap();
        let bak_id = bak["backup"]["id"].as_str().unwrap().to_string();

        // Point Series X saves to custom folder with migration enabled (uses pure Win32 NTFS junction!)
        let set_res = handle(
            "set_active_saves_dir",
            json!({
                "console": "x",
                "path": custom_x.display().to_string(),
                "migrate_existing": true
            }),
            &ctx,
        )
        .unwrap();
        assert_eq!(set_res["is_custom"], true);
        assert_eq!(set_res["migrated_files"], 4);
        assert!(junction::is_directory_junction(&default_x));
        let linked = junction::read_junction_target(&default_x).unwrap();
        assert!(path_eq_ci(&canonical_or_normalized(&linked), &canonical_or_normalized(&custom_x)));

        // Verify preflight counts files accurately through the junction!
        let pf = preflight::get_preflight(&ctx).unwrap();
        assert_eq!(pf["series_x_saves"]["count"], 4);
        assert_eq!(pf["series_x_saves"]["custom"], true);

        // Verify runner `copy_saves_if_needed` reads through Series X junction into Series S cleanly!
        let x_title = ctx.paths.title_dir(ConsoleTier::SeriesX);
        let s_title = ctx.paths.title_dir(ConsoleTier::SeriesS);
        fs::create_dir_all(&s_title).unwrap();
        assert!(copy_saves_if_needed(&ctx.paths, &s_title, &x_title).unwrap());
        assert_eq!(preflight::get_preflight(&ctx).unwrap()["series_s_saves"]["count"], 4);

        // Mutate save inside custom folder, then restore backup -> MUST preserve junction intact!
        let custom_blob = custom_x
            .join("0009000000000001/00000000-0000-0000-0000-00007952987a/SARC0015~f3ad35e1a05a7da0/v10/0");
        fs::write(&custom_blob, b"mutated-in-custom").unwrap();
        handle(
            "restore_backup",
            json!({ "backup_id_or_path": bak_id, "target_console": "x" }),
            &ctx,
        )
        .unwrap();
        assert!(junction::is_directory_junction(&default_x));
        assert_eq!(fs::read(&custom_blob).unwrap(), b"initial-x-save");

        // Reset to default with migrate_existing=true -> removes ONLY junction, preserves custom folder files, copies back!
        let reset_res = handle(
            "set_active_saves_dir",
            json!({ "console": "x", "path": Value::Null, "migrate_existing": true }),
            &ctx,
        )
        .unwrap();
        assert_eq!(reset_res["is_custom"], false);
        assert!(!junction::is_directory_junction(&default_x));
        // Custom folder's files MUST STILL BE UNTOUCHED!
        assert_eq!(fs::read(&custom_blob).unwrap(), b"initial-x-save");
        // Default folder now has the migrated real copy!
        let default_blob = default_x
            .join("0009000000000001/00000000-0000-0000-0000-00007952987a/SARC0015~f3ad35e1a05a7da0/v10/0");
        assert_eq!(fs::read(&default_blob).unwrap(), b"initial-x-save");
    }

    #[test]
    fn copy_between_consoles_and_423_locked_and_guardrails() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("port");
        let game = tmp.path().join("GTA6Game");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&game).unwrap();
        fs::write(root.join("game-dir.txt"), format!("{}\r\n", game.display())).unwrap();

        let ctx = AppContext::new_for_test(root.clone());

        let x_saves = ctx.paths.saves_dir(ConsoleTier::SeriesX);
        let s_saves = ctx.paths.saves_dir(ConsoleTier::SeriesS);
        write_sample_slot(&x_saves, "SARC0015~f3ad35e1a05a7da0", "SARC0015", 20, b"x-progress", true);
        write_sample_slot(&s_saves, "SARC0015~f3ad35e1a05a7da0", "SARC0015", 3, b"s-old", true);

        // Copy X -> S must safety-backup S first and copy X's v20 cleanly.
        let cp = handle("copy_between_consoles", json!({ "from": "x", "to": "s" }), &ctx).unwrap();
        assert_eq!(cp["copied"], true);
        assert_eq!(cp["safety_backup"]["kind"], "pre_copy");
        assert_eq!(
            fs::read(s_saves.join("0009000000000001/00000000-0000-0000-0000-00007952987a/SARC0015~f3ad35e1a05a7da0/v20/0")).unwrap(),
            b"x-progress"
        );

        // Reject custom backup dir / active saves dir inside `<game-dir>`, `bin/`, `source/`, `.larp-root`
        assert_eq!(
            handle("set_backup_dir", json!({ "path": game.join("bak").display().to_string() }), &ctx)
                .unwrap_err()
                .code,
            ErrorCode::ExternalGameFiles
        );
        assert_eq!(
            handle(
                "set_active_saves_dir",
                json!({ "console": "x", "path": root.join("bin").join("saves").display().to_string() }),
                &ctx
            )
            .unwrap_err()
            .code,
            ErrorCode::Validation
        );

        // Legacy read-only archive discovery & delete protection
        let legacy_dir = ctx.paths.legacy_backups_dir().join("saves-20261225-prologue-bak");
        write_sample_slot(&legacy_dir, "SARC0015~f3ad35e1a05a7da0", "SARC0015", 2, b"prologue", true);
        let st = handle("get_state", json!({}), &ctx).unwrap();
        assert_eq!(st["legacy_archives"].as_array().unwrap().len(), 1);
        assert_eq!(st["legacy_archives"][0]["read_only"], true);
        assert_eq!(
            handle("delete_backup", json!({ "backup_id": "legacy_dir:saves-20261225-prologue-bak" }), &ctx)
                .unwrap_err()
                .code,
            ErrorCode::Validation
        );
        // Restoring from read-only legacy folder works cleanly!
        let rest_leg = handle(
            "restore_backup",
            json!({ "backup_id_or_path": "legacy_dir:saves-20261225-prologue-bak", "target_console": "s" }),
            &ctx,
        )
        .unwrap();
        assert_eq!(rest_leg["restored"], true);
        assert_eq!(
            fs::read(s_saves.join("0009000000000001/00000000-0000-0000-0000-00007952987a/SARC0015~f3ad35e1a05a7da0/v2/0")).unwrap(),
            b"prologue"
        );

        // Hard 423 LOCKED while game is running!
        ctx.locks.set_test_locked(true, false, false);
        for (op, payload) in [
            ("restore_backup", json!({ "backup_id_or_path": "legacy_dir:saves-20261225-prologue-bak", "target_console": "x" })),
            ("import_zip", json!({ "zip_path": "C:\\nope.zip", "target_console": "x" })),
            ("copy_between_consoles", json!({ "from": "x", "to": "s" })),
            ("set_active_saves_dir", json!({ "console": "x", "path": Value::Null })),
        ] {
            let err = handle(op, payload, &ctx).unwrap_err();
            assert_eq!(err.code, ErrorCode::Locked, "op `{op}` must enforce 423 LOCKED");
        }
    }

    #[test]
    fn custom_backup_dir_delete_guards_conflict_check_and_repo_guard() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("port");
        let custom_bak_dir = tmp.path().join("MyBackups");
        let existing_target = tmp.path().join("ExistingSaves");
        let fake_repo = tmp.path().join("FakeLarpRepo");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&fake_repo).unwrap();
        fs::write(fake_repo.join(".larp-root"), b"").unwrap();

        let ctx = AppContext::new_for_test(root.clone());
        let x_saves = ctx.paths.saves_dir(ConsoleTier::SeriesX);
        write_sample_slot(&x_saves, "SARC0015~f3ad35e1a05a7da0", "SARC0015", 1, b"live-x", true);
        write_sample_slot(&existing_target, "SARC0015~f3ad35e1a05a7da0", "SARC0015", 9, b"target-existing", true);

        // Reject custom active saves dir inside a `.larp-root` source repo
        assert_eq!(
            handle(
                "set_active_saves_dir",
                json!({ "console": "x", "path": fake_repo.join("saves").display().to_string() }),
                &ctx
            )
            .unwrap_err()
            .code,
            ErrorCode::Validation
        );

        // Configure custom backup dir -> create backup -> delete works ONLY inside configured backup dir
        let set_bak = handle(
            "set_backup_dir",
            json!({ "path": custom_bak_dir.display().to_string() }),
            &ctx,
        )
        .unwrap();
        assert_eq!(set_bak["is_custom"], true);

        let created = handle("create_backup", json!({ "console": "x", "label": "Custom Dir Test" }), &ctx).unwrap();
        let created_path = PathBuf::from(created["backup"]["path"].as_str().unwrap());
        assert!(path_starts_with_ci(
            &canonical_or_normalized(&created_path),
            &canonical_or_normalized(&custom_bak_dir),
        ));
        assert!(created_path.is_file());

        // Attempting to delete an unrelated zip outside configured backup dir MUST fail
        let outside_zip = tmp.path().join("outside.zip");
        fs::write(&outside_zip, b"not-mine").unwrap();
        assert_eq!(
            handle("delete_backup", json!({ "backup_path": outside_zip.display().to_string() }), &ctx)
                .unwrap_err()
                .code,
            ErrorCode::Validation
        );
        assert!(outside_zip.is_file());

        // Deleting launcher-created backup inside configured backup dir succeeds
        handle("delete_backup", json!({ "backup_path": created_path.display().to_string() }), &ctx).unwrap();
        assert!(!created_path.exists());

        // Target already has saves + migrate_existing=true + overwrite_target=false -> Conflict!
        let conflict = handle(
            "set_active_saves_dir",
            json!({
                "console": "x",
                "path": existing_target.display().to_string(),
                "migrate_existing": true,
                "overwrite_target": false
            }),
            &ctx,
        )
        .unwrap_err();
        assert_eq!(conflict.code, ErrorCode::Conflict);

        // Using existing target saves (`migrate_existing=false`) links cleanly without overwriting target!
        let linked = handle(
            "set_active_saves_dir",
            json!({
                "console": "x",
                "path": existing_target.display().to_string(),
                "migrate_existing": false
            }),
            &ctx,
        )
        .unwrap();
        assert_eq!(linked["is_custom"], true);
        assert_eq!(
            fs::read(existing_target.join("0009000000000001/00000000-0000-0000-0000-00007952987a/SARC0015~f3ad35e1a05a7da0/v9/0")).unwrap(),
            b"target-existing"
        );

        // Reject Series S attempting to point at the exact same custom folder as Series X
        assert_eq!(
            handle(
                "set_active_saves_dir",
                json!({
                    "console": "s",
                    "path": existing_target.display().to_string(),
                    "migrate_existing": false
                }),
                &ctx
            )
            .unwrap_err()
            .code,
            ErrorCode::Validation
        );
    }
}
