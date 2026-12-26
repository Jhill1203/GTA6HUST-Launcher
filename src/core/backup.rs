use crate::core::config_io::{WritePolicy, atomic_write_bytes, sha256_bytes};
use crate::core::paths::{ConsoleTier, LauncherPaths};
use crate::ipc::dispatch::AppContext;
use crate::ipc::protocol::{ApiError, ApiResult};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const MAX_AUTO_BACKUPS: usize = 50;
static BACKUP_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupFileEntry {
    pub rel_path: String,
    pub backup_name: String,
    pub sha256: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupManifest {
    pub id: String,
    pub created_at_utc: String,
    pub domain: String,
    pub reason: String,
    /// `"auto" | "manual" | "baseline" | "mod_snapshot" | "legacy"`
    pub kind: String,
    pub pinned: bool,
    pub read_only: bool,
    pub files: Vec<BackupFileEntry>,
}

/// Snapshot a single file into `.launcher/backups/<ts>_<domain>_<reason>/` before editing.
pub fn snapshot_file(
    paths: &LauncherPaths,
    target: &Path,
    domain: &str,
    reason: &str,
) -> ApiResult<Option<String>> {
    if !target.is_file() {
        return Ok(None);
    }
    let id = create_backup_bundle(paths, &[target.to_path_buf()], domain, reason, "auto", false)?;
    prune_old_auto_backups(paths);
    Ok(Some(id))
}

/// Capture an immutable first-launch baseline copy inside `.launcher/baselines/<label>/`
/// if not already captured. Never overwrites an existing baseline.
pub fn ensure_baseline(paths: &LauncherPaths, target: &Path, label: &str) -> ApiResult<bool> {
    if !target.is_file() {
        return Ok(false);
    }
    let dir = paths.baselines_dir().join(sanitize_slug(label));
    if dir.join("manifest.json").is_file() {
        return Ok(false);
    }
    std::fs::create_dir_all(&dir)?;
    let bytes = std::fs::read(target)?;
    let backup_name = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file.bak")
        .to_string();
    std::fs::write(dir.join(&backup_name), &bytes)?;
    let manifest = BackupManifest {
        id: format!("baseline:{}", sanitize_slug(label)),
        created_at_utc: Utc::now().to_rfc3339(),
        domain: "baseline".to_string(),
        reason: format!("Initial user baseline ({label})"),
        kind: "baseline".to_string(),
        pinned: true,
        read_only: true,
        files: vec![BackupFileEntry {
            rel_path: paths.rel_to_root(target),
            backup_name,
            sha256: sha256_bytes(&bytes),
            size_bytes: bytes.len() as u64,
        }],
    };
    let json = serde_json::to_vec_pretty(&manifest).map_err(|e| ApiError::internal(e.to_string()))?;
    std::fs::write(dir.join("manifest.json"), json)?;
    Ok(true)
}

pub fn create_backup_bundle(
    paths: &LauncherPaths,
    targets: &[PathBuf],
    domain: &str,
    reason: &str,
    kind: &str,
    pinned: bool,
) -> ApiResult<String> {
    let ts = Utc::now().format("%Y%m%d-%H%M%SZ");
    let seq = BACKUP_SEQ.fetch_add(1, Ordering::Relaxed);
    let id = format!(
        "{ts}_{}_{}_{seq:02}",
        sanitize_slug(domain),
        sanitize_slug(reason)
    );
    let base_dir = match kind {
        "mod_snapshot" => paths.snapshots_dir().join(&id),
        _ => paths.backups_dir().join(&id),
    };
    std::fs::create_dir_all(&base_dir)?;

    let mut entries = Vec::new();
    for (idx, target) in targets.iter().enumerate() {
        if !target.is_file() {
            continue;
        }
        let bytes = std::fs::read(target)?;
        let fname = target
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("file");
        let backup_name = format!("{idx:02}_{fname}");
        std::fs::write(base_dir.join(&backup_name), &bytes)?;
        entries.push(BackupFileEntry {
            rel_path: paths.rel_to_root(target),
            backup_name,
            sha256: sha256_bytes(&bytes),
            size_bytes: bytes.len() as u64,
        });
    }

    let manifest = BackupManifest {
        id: id.clone(),
        created_at_utc: Utc::now().to_rfc3339(),
        domain: domain.to_string(),
        reason: reason.to_string(),
        kind: kind.to_string(),
        pinned,
        read_only: false,
        files: entries,
    };
    let manifest_bytes =
        serde_json::to_vec_pretty(&manifest).map_err(|e| ApiError::internal(e.to_string()))?;
    std::fs::write(base_dir.join("manifest.json"), manifest_bytes)?;
    Ok(id)
}

pub fn list_all_backups(paths: &LauncherPaths) -> Vec<BackupManifest> {
    let mut list = Vec::new();
    collect_manifests_in_dir(&paths.backups_dir(), &mut list);
    collect_manifests_in_dir(&paths.snapshots_dir(), &mut list);
    collect_manifests_in_dir(&paths.baselines_dir(), &mut list);

    // Expose read-only legacy `backups/truekeys.ini.before-w4.bak` without ever modifying it!
    let legacy_tk = paths.legacy_truekeys_before_w4();
    if legacy_tk.is_file() {
        if let Ok(bytes) = std::fs::read(&legacy_tk) {
            let mtime = std::fs::metadata(&legacy_tk)
                .and_then(|m| m.modified())
                .map(chrono::DateTime::<Utc>::from)
                .map(|dt| dt.to_rfc3339())
                .unwrap_or_else(|_| "2026-12-25T00:00:00Z".to_string());
            list.push(BackupManifest {
                id: "legacy:truekeys-before-w4".to_string(),
                created_at_utc: mtime,
                domain: "controls".to_string(),
                reason: "Legacy pre-Wave4 backup (backups/truekeys.ini.before-w4.bak)".to_string(),
                kind: "legacy".to_string(),
                pinned: true,
                read_only: true,
                files: vec![BackupFileEntry {
                    rel_path: "bin/truekeys.ini".to_string(),
                    backup_name: "truekeys.ini.before-w4.bak".to_string(),
                    sha256: sha256_bytes(&bytes),
                    size_bytes: bytes.len() as u64,
                }],
            });
        }
    }

    list.sort_by(|a, b| b.created_at_utc.cmp(&a.created_at_utc));
    list
}

fn collect_manifests_in_dir(dir: &Path, out: &mut Vec<BackupManifest>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let mpath = entry.path().join("manifest.json");
        if mpath.is_file() {
            if let Ok(text) = std::fs::read_to_string(&mpath) {
                if let Ok(manifest) = serde_json::from_str::<BackupManifest>(&text) {
                    out.push(manifest);
                }
            }
        }
    }
}

fn resolve_backup_entry(
    paths: &LauncherPaths,
    backup_id: &str,
) -> ApiResult<(BackupManifest, PathBuf)> {
    if backup_id == "legacy:truekeys-before-w4" {
        let legacy_tk = paths.legacy_truekeys_before_w4();
        if !legacy_tk.is_file() {
            return Err(ApiError::not_found("Legacy backup file no longer exists"));
        }
        let manifest = list_all_backups(paths)
            .into_iter()
            .find(|m| m.id == backup_id)
            .ok_or_else(|| ApiError::not_found("Legacy backup not found"))?;
        return Ok((manifest, paths.legacy_backups_dir()));
    }

    let search_dirs = [paths.backups_dir(), paths.snapshots_dir(), paths.baselines_dir()];
    for root in &search_dirs {
        let folder_name = backup_id.strip_prefix("baseline:").unwrap_or(backup_id);
        let dir = root.join(folder_name);
        let mpath = dir.join("manifest.json");
        if mpath.is_file() {
            let text = std::fs::read_to_string(&mpath)?;
            let manifest: BackupManifest =
                serde_json::from_str(&text).map_err(|e| ApiError::io(e.to_string()))?;
            if manifest.id == backup_id {
                return Ok((manifest, dir));
            }
        }
    }
    Err(ApiError::not_found(format!("Backup `{backup_id}` not found")))
}

fn prune_old_auto_backups(paths: &LauncherPaths) {
    let mut autos: Vec<(String, PathBuf)> = Vec::new();
    let Ok(rd) = std::fs::read_dir(paths.backups_dir()) else {
        return;
    };
    for entry in rd.flatten() {
        let dir = entry.path();
        let mpath = dir.join("manifest.json");
        if let Ok(text) = std::fs::read_to_string(&mpath) {
            if let Ok(m) = serde_json::from_str::<BackupManifest>(&text) {
                if m.kind == "auto" && !m.pinned {
                    autos.push((m.created_at_utc, dir));
                }
            }
        }
    }
    autos.sort_by(|a, b| b.0.cmp(&a.0));
    for (_, old_dir) in autos.into_iter().skip(MAX_AUTO_BACKUPS) {
        let _ = std::fs::remove_dir_all(old_dir);
    }
}

/// Produce a clean line-oriented unified diff between `old_text` (backup) and `new_text` (current).
pub fn simple_unified_diff(old_text: &str, new_text: &str, max_lines: usize) -> Vec<String> {
    let old_lines: Vec<&str> = old_text.lines().collect();
    let new_lines: Vec<&str> = new_text.lines().collect();
    let mut out = Vec::new();

    let max_len = old_lines.len().max(new_lines.len());
    for i in 0..max_len {
        let a = old_lines.get(i).copied();
        let b = new_lines.get(i).copied();
        if a != b {
            if let Some(la) = a {
                out.push(format!("- L{:>4}: {la}", i + 1));
            }
            if let Some(lb) = b {
                out.push(format!("+ L{:>4}: {lb}", i + 1));
            }
            if out.len() >= max_lines {
                out.push("... (diff truncated)".to_string());
                break;
            }
        }
    }
    out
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
        "snap".to_string()
    } else {
        trimmed.to_string()
    }
}

/// IPC handler for `backups:*` commands:
/// - `backups:list`
/// - `backups:create_manual` (`{ reason?: string }`)
/// - `backups:diff_backup` (`{ backup_id, rel_path? }`)
/// - `backups:restore_backup` (`{ backup_id, rel_path? }`)
/// - `backups:delete_backup` (`{ backup_id }`)
pub fn handle(op: &str, params: Value, ctx: &AppContext) -> ApiResult<Value> {
    match op {
        "list" => {
            let items = list_all_backups(&ctx.paths);
            Ok(json!({ "backups": items }))
        }
        "create_manual" => {
            let reason = params
                .get("reason")
                .and_then(|v| v.as_str())
                .unwrap_or("manual_snapshot");
            let candidates = vec![
                ctx.paths.console_txt(),
                ctx.paths.rays_txt(),
                ctx.paths.dlss_preset_txt(),
                ctx.paths.rr_preset_txt(),
                ctx.paths.bindings_ini(),
                ctx.paths.settings_ini(ConsoleTier::SeriesX),
                ctx.paths.settings_ini(ConsoleTier::SeriesS),
                ctx.paths.bin_truekeys_ini(),
                ctx.paths.bin_vise_ini(),
                ctx.paths.bin_vicehook_ini(),
                ctx.paths.bin_plugins_dir().join("DrivingOverhaul.ini"),
                ctx.paths
                    .bin_plugins_dir()
                    .join("Kerosene")
                    .join("settings.ini"),
                ctx.paths.bin_plugins_dir().join("WardrobeStudio.ini"),
            ];
            let id = create_backup_bundle(&ctx.paths, &candidates, "manual", reason, "manual", true)?;
            let (manifest, _) = resolve_backup_entry(&ctx.paths, &id)?;
            Ok(json!({ "backup": manifest }))
        }
        "diff_backup" => {
            let backup_id = params
                .get("backup_id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| ApiError::validation("Missing `backup_id`"))?;
            let rel_filter = params.get("rel_path").and_then(|v| v.as_str());
            let (manifest, dir) = resolve_backup_entry(&ctx.paths, backup_id)?;

            let mut diffs = Vec::new();
            for entry in &manifest.files {
                if let Some(want) = rel_filter {
                    if !entry.rel_path.eq_ignore_ascii_case(want) {
                        continue;
                    }
                }
                let backup_bytes = std::fs::read(dir.join(&entry.backup_name))?;
                let live_path = ctx.paths.root().join(&entry.rel_path);
                let live_bytes = std::fs::read(&live_path).unwrap_or_default();
                let identical = backup_bytes == live_bytes;
                let backup_text = String::from_utf8_lossy(&backup_bytes);
                let live_text = String::from_utf8_lossy(&live_bytes);
                let lines = if identical {
                    Vec::new()
                } else {
                    simple_unified_diff(&live_text, &backup_text, 400)
                };
                diffs.push(json!({
                    "rel_path": entry.rel_path,
                    "identical": identical,
                    "backup_sha256": entry.sha256,
                    "live_sha256": sha256_bytes(&live_bytes),
                    "lines": lines,
                }));
            }
            Ok(json!({ "backup_id": backup_id, "diffs": diffs }))
        }
        "restore_backup" => {
            let backup_id = params
                .get("backup_id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| ApiError::validation("Missing `backup_id`"))?;
            let rel_filter = params.get("rel_path").and_then(|v| v.as_str());
            let (manifest, dir) = resolve_backup_entry(&ctx.paths, backup_id)?;

            let mut restored = Vec::new();
            for entry in &manifest.files {
                if let Some(want) = rel_filter {
                    if !entry.rel_path.eq_ignore_ascii_case(want) {
                        continue;
                    }
                }
                let src = dir.join(&entry.backup_name);
                let bytes = std::fs::read(&src)?;
                let target = ctx.paths.root().join(&entry.rel_path);
                let policy = WritePolicy::strict("restore", format!("pre_restore_{backup_id}"));
                let outcome = atomic_write_bytes(ctx, &target, &bytes, &policy)?;
                restored.push(json!({
                    "rel_path": entry.rel_path,
                    "changed": outcome.changed,
                    "pre_restore_backup_id": outcome.backup_id,
                }));
            }
            Ok(json!({ "backup_id": backup_id, "restored": restored }))
        }
        "delete_backup" => {
            let backup_id = params
                .get("backup_id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| ApiError::validation("Missing `backup_id`"))?;
            let (manifest, dir) = resolve_backup_entry(&ctx.paths, backup_id)?;
            if manifest.read_only || manifest.kind == "baseline" || manifest.kind == "legacy" {
                return Err(ApiError::validation(format!(
                    "Backup `{backup_id}` is read-only and cannot be deleted"
                )));
            }
            std::fs::remove_dir_all(&dir)?;
            Ok(json!({ "deleted": backup_id }))
        }
        other => Err(ApiError::not_found(format!(
            "Unknown backups command: backups:{other}"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn backup_diff_and_restore_roundtrip() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("port");
        let ctx = AppContext::new_for_test(root.clone());
        let cfg = ctx.paths.bin_vise_ini();
        std::fs::create_dir_all(cfg.parent().unwrap()).unwrap();
        std::fs::write(&cfg, b"[vise]\nframe_gen_compat = safe\n").unwrap();

        let created = handle("create_manual", json!({ "reason": "test_snap" }), &ctx).unwrap();
        let id = created["backup"]["id"].as_str().unwrap().to_string();

        // Mutate live file
        std::fs::write(&cfg, b"[vise]\nframe_gen_compat = off\n").unwrap();

        let diff = handle("diff_backup", json!({ "backup_id": id }), &ctx).unwrap();
        assert_eq!(diff["diffs"][0]["identical"], false);
        assert!(!diff["diffs"][0]["lines"].as_array().unwrap().is_empty());

        // Restore must bring back `safe` and create a pre-restore backup
        let res = handle("restore_backup", json!({ "backup_id": id }), &ctx).unwrap();
        assert_eq!(res["restored"][0]["changed"], true);
        assert_eq!(
            std::fs::read_to_string(&cfg).unwrap(),
            "[vise]\nframe_gen_compat = safe\n"
        );
    }
}
