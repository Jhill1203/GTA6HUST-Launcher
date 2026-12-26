use crate::core::config_io::{WritePolicy, atomic_write_bytes};
use crate::core::downloader::{
    DownloadKind, DownloadManager, DownloadProgressEvent, DownloadRequest, MAX_NET_THREADS,
    ReleaseAsset, ReleaseFeedSpec, ResolvedRelease, SystemNetProfile, check_many_concurrent,
    compute_batch_threads, download_file_streaming, emit_download_event, normalize_sha256_token,
    parse_release_json, resolve_latest_release,
};
use crate::core::http_client::{
    MAX_ARCHIVE_DOWNLOAD_BYTES, is_newer_semver, parse_semver, validate_https_url,
};
use crate::core::paths::LauncherPaths;
use crate::core::prefs::{load_prefs, save_prefs};
use crate::ipc::dispatch::AppContext;
use crate::ipc::protocol::{ApiError, ApiResult};
use crate::services::mods::discovery::discover_and_reconcile;
use crate::services::mods::health::{LogCorpus, evaluate_mod_health};
use crate::services::mods::registry::{ModRecord, ModUpdateSource, save_registry};
use crate::services::mods::vmod::normalize_archive_relpath;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

pub const UPDATES_CACHE_SCHEMA: &str = "gta6hust.mod_updates_cache.v1";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateCheckStatus {
    UpToDate,
    UpdateAvailable,
    UnknownInstalledVersion,
    NoSource,
    Disabled,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModUpdateCheckEntry {
    pub mod_id: String,
    pub status: UpdateCheckStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installed_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub download_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset_size: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_sha256: Option<String>,
    pub checked_at_utc: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModUpdatesCache {
    pub schema: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_checked_utc: Option<String>,
    #[serde(default)]
    pub entries: BTreeMap<String, ModUpdateCheckEntry>,
}

impl Default for ModUpdatesCache {
    fn default() -> Self {
        Self {
            schema: UPDATES_CACHE_SCHEMA.to_string(),
            last_checked_utc: None,
            entries: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EffectiveUpdateSource {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<ModUpdateSource>,
    pub is_custom: bool,
    pub is_builtin: bool,
    pub display_label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub web_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedRemoteRelease {
    pub version: String,
    pub release_url: Option<String>,
    pub release_name: Option<String>,
    pub published_at: Option<String>,
    pub summary: Option<String>,
    pub download_url: Option<String>,
    pub asset_name: Option<String>,
    pub asset_size: Option<u64>,
    pub expected_sha256: Option<String>,
}

/// Verified upstream release endpoints discovered directly from installed binaries/scripts/docs.
pub fn builtin_update_source(mod_id: &str) -> Option<ModUpdateSource> {
    match mod_id.to_ascii_lowercase().as_str() {
        "vise-core" => Some(ModUpdateSource::GithubRelease {
            repo: "letilav0/VISE".to_string(),
            include_prereleases: false,
        }),
        "kerosene" => Some(ModUpdateSource::GithubRelease {
            repo: "ACDevkit/Kerosene".to_string(),
            include_prereleases: true,
        }),
        "native-quit" => Some(ModUpdateSource::GithubRelease {
            repo: "0xAuro/NativeQuit".to_string(),
            include_prereleases: false,
        }),
        "homestead" => Some(ModUpdateSource::GiteaRelease {
            api_base: "https://git.gtahub.st".to_string(),
            repo: "seven/homestead".to_string(),
            include_prereleases: false,
        }),
        "wardrobe-studio" => Some(ModUpdateSource::GithubRelease {
            repo: "SirReborn/wardrobe-studio".to_string(),
            include_prereleases: false,
        }),
        "achievements" => Some(ModUpdateSource::GithubRelease {
            repo: "iamdopamine/Meritline".to_string(),
            include_prereleases: false,
        }),
        _ => None,
    }
}

/// Optional mirror fallback for verified built-in sources (e.g., Kerosene's official Forgejo mirror).
fn builtin_fallback_source(mod_id: &str) -> Option<ModUpdateSource> {
    if mod_id.eq_ignore_ascii_case("kerosene") {
        Some(ModUpdateSource::GiteaRelease {
            api_base: "https://git.kerosene.gg".to_string(),
            repo: "ACDevKit/Kerosene".to_string(),
            include_prereleases: true,
        })
    } else {
        None
    }
}

pub fn resolve_effective_source(mod_rec: &ModRecord) -> EffectiveUpdateSource {
    if let Some(ref custom) = mod_rec.update_source {
        let (label, web) = describe_update_source(custom);
        return EffectiveUpdateSource {
            source: Some(custom.clone()),
            is_custom: true,
            is_builtin: false,
            display_label: label,
            web_url: web,
        };
    }
    if let Some(builtin) = builtin_update_source(&mod_rec.id) {
        let (label, web) = describe_update_source(&builtin);
        return EffectiveUpdateSource {
            source: Some(builtin),
            is_custom: false,
            is_builtin: true,
            display_label: label,
            web_url: web,
        };
    }
    EffectiveUpdateSource {
        source: None,
        is_custom: false,
        is_builtin: false,
        display_label: "Not configured".to_string(),
        web_url: None,
    }
}

pub fn describe_update_source(src: &ModUpdateSource) -> (String, Option<String>) {
    match src {
        ModUpdateSource::GithubRelease {
            repo,
            include_prereleases,
        } => {
            let suffix = if *include_prereleases {
                " (incl. pre-releases)"
            } else {
                ""
            };
            (
                format!("GitHub: {repo}{suffix}"),
                Some(format!("https://github.com/{repo}/releases")),
            )
        }
        ModUpdateSource::GiteaRelease {
            api_base,
            repo,
            include_prereleases,
        } => {
            let base = api_base.trim_end_matches('/');
            let host = base
                .strip_prefix("https://")
                .unwrap_or(base)
                .split('/')
                .next()
                .unwrap_or(base);
            let suffix = if *include_prereleases {
                " (incl. pre-releases)"
            } else {
                ""
            };
            (
                format!("{host}: {repo}{suffix}"),
                Some(format!("{base}/{repo}/releases")),
            )
        }
        ModUpdateSource::JsonManifest { url } => {
            let short = url.strip_prefix("https://").unwrap_or(url);
            (format!("JSON Manifest: {short}"), Some(url.clone()))
        }
        ModUpdateSource::Disabled => ("Disabled for this mod".to_string(), None),
    }
}

fn normalize_repo_slug(raw: &str) -> ApiResult<String> {
    let mut s = raw.trim();
    for prefix in [
        "https://github.com/",
        "http://github.com/",
        "github.com/",
        "https://api.github.com/repos/",
    ] {
        if s.len() > prefix.len() && s[..prefix.len()].eq_ignore_ascii_case(prefix) {
            s = &s[prefix.len()..];
            break;
        }
    }
    let s = s.trim_matches('/').trim_end_matches(".git");
    let parts: Vec<&str> = s.split('/').collect();
    if parts.len() < 2 {
        return Err(ApiError::validation(
            "Repository must be formatted as `owner/repo` (e.g. `letilav0/VISE`)",
        ));
    }
    let owner = parts[0].trim();
    let repo = parts[1].trim();
    let valid_seg = |seg: &str| {
        !seg.is_empty()
            && seg.len() <= 100
            && seg
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
            && seg != "."
            && seg != ".."
    };
    if !valid_seg(owner) || !valid_seg(repo) {
        return Err(ApiError::validation(format!(
            "Invalid repository slug `{owner}/{repo}`"
        )));
    }
    Ok(format!("{owner}/{repo}"))
}

pub fn validate_update_source(src: ModUpdateSource) -> ApiResult<ModUpdateSource> {
    match src {
        ModUpdateSource::GithubRelease {
            repo,
            include_prereleases,
        } => {
            let norm = normalize_repo_slug(&repo)?;
            Ok(ModUpdateSource::GithubRelease {
                repo: norm,
                include_prereleases,
            })
        }
        ModUpdateSource::GiteaRelease {
            api_base,
            repo,
            include_prereleases,
        } => {
            let clean_base = api_base.trim().trim_end_matches('/').to_string();
            validate_https_url(&clean_base)?;
            let norm_repo = normalize_repo_slug(&repo)?;
            Ok(ModUpdateSource::GiteaRelease {
                api_base: clean_base,
                repo: norm_repo,
                include_prereleases,
            })
        }
        ModUpdateSource::JsonManifest { url } => {
            let clean = url.trim().to_string();
            validate_https_url(&clean)?;
            Ok(ModUpdateSource::JsonManifest { url: clean })
        }
        ModUpdateSource::Disabled => Ok(ModUpdateSource::Disabled),
    }
}

/// Read-only load of `.launcher/mod-updates-cache.json` (returns empty cache if absent).
pub fn load_updates_cache(paths: &LauncherPaths) -> ModUpdatesCache {
    let path = paths.mod_updates_cache_json();
    let Ok(text) = std::fs::read_to_string(&path) else {
        return ModUpdatesCache::default();
    };
    serde_json::from_str(&text).unwrap_or_default()
}

pub fn save_updates_cache(ctx: &AppContext, cache: &ModUpdatesCache) -> ApiResult<()> {
    let bytes =
        serde_json::to_vec_pretty(cache).map_err(|e| ApiError::internal(e.to_string()))?;
    let policy = WritePolicy::internal_state("mods_updates", "save_mod_updates_cache");
    atomic_write_bytes(ctx, &ctx.paths.mod_updates_cache_json(), &bytes, &policy)?;
    Ok(())
}

/// Toggles `prefs.mod_online_update_checks` in `.launcher/launcher-prefs.json`.
pub fn set_online_updates_enabled(ctx: &AppContext, enabled: bool) -> ApiResult<Value> {
    let mut prefs = load_prefs(&ctx.paths);
    prefs.mod_online_update_checks = enabled;
    save_prefs(ctx, &prefs)?;
    let cache = load_updates_cache(&ctx.paths);
    Ok(json!({
        "enabled": enabled,
        "last_checked_utc": cache.last_checked_utc,
    }))
}

/// Sets or clears (`source: None`) a user-configured update source for a single mod in `.launcher/mods-registry.json`.
pub fn set_mod_update_source(
    ctx: &AppContext,
    mod_id: &str,
    raw_source: Option<ModUpdateSource>,
) -> ApiResult<Value> {
    let validated = match raw_source {
        Some(s) => Some(validate_update_source(s)?),
        None => None,
    };

    let mut reg = discover_and_reconcile(&ctx.paths);
    let target = reg
        .mods
        .iter_mut()
        .find(|m| m.id.eq_ignore_ascii_case(mod_id))
        .ok_or_else(|| ApiError::not_found(format!("Mod `{mod_id}` not found")))?;

    target.update_source = validated.clone();
    let canonical_id = target.id.clone();
    let effective = resolve_effective_source(target);

    save_registry(ctx, &reg)?;

    let mut cache = load_updates_cache(&ctx.paths);
    if cache.entries.remove(&canonical_id).is_some() {
        let _ = save_updates_cache(ctx, &cache);
    }

    Ok(json!({
        "mod_id": canonical_id,
        "update_source": validated,
        "effective_update_source": effective,
    }))
}

/// Checks online updates for all configured mods (or a single `mod_id`) using the shared
/// system-aware concurrent worker pool (`core::downloader::check_many_concurrent`).
/// **HARD OFFLINE GATE**: When `prefs.mod_online_update_checks == false`, returns immediately
/// with `{ enabled: false, skipped: true, results: {} }` BEFORE calling any WinHTTP function!
pub fn check_mod_updates(ctx: &AppContext, mod_id_filter: Option<&str>) -> ApiResult<Value> {
    let prefs = load_prefs(&ctx.paths);
    let mut cache = load_updates_cache(&ctx.paths);

    if !prefs.mod_online_update_checks {
        return Ok(json!({
            "enabled": false,
            "skipped": true,
            "reason": "Online mod update checks are turned OFF. Zero outbound network requests were made.",
            "checked_at_utc": cache.last_checked_utc,
            "checked_count": 0,
            "updates_found": 0,
            "errors_count": 0,
            "results": {},
        }));
    }

    let reg = discover_and_reconcile(&ctx.paths);
    let corpus = LogCorpus::load(&ctx.paths);
    let truekeys_active = reg.mods.iter().any(|m| m.id == "truekeys" && m.enabled);

    struct CheckJob {
        mod_id: String,
        installed_version: Option<String>,
        effective: EffectiveUpdateSource,
        fallback: Option<ModUpdateSource>,
    }

    let mut jobs: Vec<CheckJob> = Vec::new();
    for m in &reg.mods {
        if let Some(filter) = mod_id_filter {
            if !m.id.eq_ignore_ascii_case(filter) {
                continue;
            }
        }
        let eff = resolve_effective_source(m);
        match eff.source {
            None => {
                if mod_id_filter.is_some() {
                    let now = Utc::now().to_rfc3339();
                    let entry = ModUpdateCheckEntry {
                        mod_id: m.id.clone(),
                        status: UpdateCheckStatus::NoSource,
                        installed_version: m.version.clone(),
                        latest_version: None,
                        release_url: None,
                        release_name: None,
                        published_at: None,
                        summary: Some("No update source configured for this mod.".to_string()),
                        source_label: None,
                        download_url: None,
                        asset_name: None,
                        asset_size: None,
                        expected_sha256: None,
                        checked_at_utc: now.clone(),
                        error: None,
                    };
                    cache.entries.insert(m.id.clone(), entry.clone());
                    let _ = save_updates_cache(ctx, &cache);
                    return Ok(json!({
                        "enabled": true,
                        "skipped": false,
                        "checked_at_utc": now,
                        "checked_count": 0,
                        "updates_found": 0,
                        "errors_count": 0,
                        "results": { m.id.clone(): entry },
                    }));
                }
            }
            Some(ModUpdateSource::Disabled) => {
                if mod_id_filter.is_some() {
                    let now = Utc::now().to_rfc3339();
                    let entry = ModUpdateCheckEntry {
                        mod_id: m.id.clone(),
                        status: UpdateCheckStatus::Disabled,
                        installed_version: m.version.clone(),
                        latest_version: None,
                        release_url: None,
                        release_name: None,
                        published_at: None,
                        summary: Some("Online update checks are disabled for this mod.".to_string()),
                        source_label: Some(eff.display_label),
                        download_url: None,
                        asset_name: None,
                        asset_size: None,
                        expected_sha256: None,
                        checked_at_utc: now.clone(),
                        error: None,
                    };
                    cache.entries.insert(m.id.clone(), entry.clone());
                    let _ = save_updates_cache(ctx, &cache);
                    return Ok(json!({
                        "enabled": true,
                        "skipped": false,
                        "checked_at_utc": now,
                        "checked_count": 0,
                        "updates_found": 0,
                        "errors_count": 0,
                        "results": { m.id.clone(): entry },
                    }));
                }
            }
            Some(_) => {
                let rt = evaluate_mod_health(m, &ctx.paths, &corpus, truekeys_active);
                let installed_version = m.version.clone().or(rt.detected_version);
                let fallback = if eff.is_builtin {
                    builtin_fallback_source(&m.id)
                } else {
                    None
                };
                jobs.push(CheckJob {
                    mod_id: m.id.clone(),
                    installed_version,
                    effective: eff,
                    fallback,
                });
            }
        }
    }

    if mod_id_filter.is_some() && jobs.is_empty() {
        return Err(ApiError::not_found(format!(
            "Mod `{}` not found",
            mod_id_filter.unwrap_or("")
        )));
    }

    let now = Utc::now().to_rfc3339();
    let profile = SystemNetProfile::detect();
    let batch_threads = prefs
        .download_threads_override
        .map(|n| (n as usize).clamp(1, MAX_NET_THREADS).min(jobs.len().max(1)))
        .unwrap_or_else(|| {
            compute_batch_threads(profile.logical_cpus, profile.avail_ram_mb, jobs.len())
        });

    let batch_entries = check_many_concurrent(jobs, batch_threads, |job| {
        let primary = job.effective.source.as_ref().unwrap();
        let fetched = fetch_remote_release(primary).or_else(|primary_err| {
            if let Some(ref fb) = job.fallback {
                fetch_remote_release(fb).map_err(|_| primary_err)
            } else {
                Err(primary_err)
            }
        });
        build_check_entry(
            &job.mod_id,
            job.installed_version.as_deref(),
            &job.effective,
            fetched,
            &now,
        )
    });

    let mut results_map: BTreeMap<String, ModUpdateCheckEntry> = BTreeMap::new();
    for entry in batch_entries {
        cache.entries.insert(entry.mod_id.clone(), entry.clone());
        results_map.insert(entry.mod_id.clone(), entry);
    }

    cache.last_checked_utc = Some(now.clone());
    save_updates_cache(ctx, &cache)?;

    let updates_found = results_map
        .values()
        .filter(|e| e.status == UpdateCheckStatus::UpdateAvailable)
        .count();
    let errors_count = results_map
        .values()
        .filter(|e| e.status == UpdateCheckStatus::Error)
        .count();

    Ok(json!({
        "enabled": true,
        "skipped": false,
        "checked_at_utc": now,
        "checked_count": results_map.len(),
        "updates_found": updates_found,
        "errors_count": errors_count,
        "threads_used": batch_threads,
        "system_profile": profile,
        "results": results_map,
    }))
}

/// `mods:download_update`: securely downloads a verified mod release asset into
/// `.launcher/downloads/mods/<download_id>/<asset_name>` using the shared multi-threaded
/// `core::downloader` engine (75ms `download_progress` push events) so `ModsView` hands it
/// directly into `ModInstallModal` (`mods:stage_install`) for PE64 inspection, collision
/// preview, and rollback!
///
/// **HARD GATES**:
/// 1. Offline Gate: fails immediately if `prefs.mod_online_update_checks == false` (0 sockets/DNS!).
/// 2. Running-Game Lock: returns `423 LOCKED` when the game is running!
pub fn download_mod_update(ctx: &AppContext, params: Value) -> ApiResult<Value> {
    let prefs = load_prefs(&ctx.paths);
    if !prefs.mod_online_update_checks {
        return Err(ApiError::validation(
            "Online mod update checks are turned OFF. Enable Online Mod Updates before downloading.",
        ));
    }
    if ctx.locks.is_game_running() {
        return Err(ApiError::locked(
            "Cannot download or stage mod updates while the game is running.",
        ));
    }

    let mod_id = params
        .get("mod_id")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ApiError::validation("Missing `mod_id`"))?
        .to_string();

    let reg = discover_and_reconcile(&ctx.paths);
    let target = reg
        .mods
        .iter()
        .find(|m| m.id.eq_ignore_ascii_case(&mod_id))
        .ok_or_else(|| ApiError::not_found(format!("Mod `{mod_id}` not found")))?;

    let canonical_id = target.id.clone();
    let display_name = target.display_name.clone();
    let cache = load_updates_cache(&ctx.paths);
    let cached_entry = cache.entries.get(&canonical_id);

    let explicit_url = params
        .get("asset_url")
        .or_else(|| params.get("url"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string());

    let explicit_sha = match params
        .get("expected_sha256")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => Some(normalize_sha256_token(raw).ok_or_else(|| {
            ApiError::validation(format!(
                "Invalid `expected_sha256` `{raw}` (must be 64 hex characters)"
            ))
        })?),
        None => None,
    };

    let (asset_url, asset_name, expected_sha256) = if let Some(url) = explicit_url {
        validate_https_url(&url)?;
        let name = params
            .get("asset_name")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .unwrap_or_else(|| derive_filename_from_url(&url, &canonical_id));
        (url, name, explicit_sha)
    } else if let Some(entry) = cached_entry.filter(|e| e.download_url.is_some()) {
        let url = entry.download_url.clone().unwrap();
        validate_https_url(&url)?;
        let name = entry
            .asset_name
            .clone()
            .unwrap_or_else(|| derive_filename_from_url(&url, &canonical_id));
        let sha = explicit_sha.or_else(|| entry.expected_sha256.clone());
        (url, name, sha)
    } else {
        // Resolve live release asset from the mod's effective update source
        let eff = resolve_effective_source(target);
        let primary = eff.source.ok_or_else(|| {
            ApiError::validation(format!(
                "No update source configured for `{display_name}` — configure one first."
            ))
        })?;
        if matches!(primary, ModUpdateSource::Disabled) {
            return Err(ApiError::validation(format!(
                "Online updates are disabled for `{display_name}`."
            )));
        }
        let fallback = if eff.is_builtin {
            builtin_fallback_source(&canonical_id)
        } else {
            None
        };
        let rel = fetch_remote_release(&primary).or_else(|err| {
            if let Some(ref fb) = fallback {
                fetch_remote_release(fb).map_err(|_| err)
            } else {
                Err(err)
            }
        })?;
        let url = rel.download_url.ok_or_else(|| {
            ApiError::not_found(format!(
                "Latest release ({}) for `{display_name}` has no downloadable mod archive/binary asset; use Open Releases instead.",
                rel.version
            ))
        })?;
        validate_https_url(&url)?;
        let name = rel
            .asset_name
            .unwrap_or_else(|| derive_filename_from_url(&url, &canonical_id));
        let sha = explicit_sha.or(rel.expected_sha256);
        (url, name, sha)
    };

    let safe_asset_name = normalize_archive_relpath(&asset_name)
        .and_then(|n| {
            Path::new(&n)
                .file_name()
                .map(|f| f.to_string_lossy().to_string())
        })
        .unwrap_or_else(|| format!("{canonical_id}.zip"));

    let max_threads_override = params
        .get("max_threads")
        .and_then(|v| v.as_u64())
        .map(|n| (n as usize).clamp(1, MAX_NET_THREADS))
        .or_else(|| prefs.download_threads_override.map(|n| n as usize));

    let profile = SystemNetProfile::detect();
    let mgr = DownloadManager::global();
    let download_id = mgr.next_download_id("mod");
    let cancel_flag = mgr.register(&download_id);
    let dest_path = ctx
        .paths
        .downloads_cache_dir()
        .join("mods")
        .join(&download_id)
        .join(&safe_asset_name);
    let label = format!("{display_name} ({safe_asset_name})");

    let bg_ctx = ctx.clone();
    let dl_id_bg = download_id.clone();
    let mod_id_bg = canonical_id.clone();
    let label_bg = label.clone();
    let asset_name_bg = safe_asset_name.clone();
    let dest_bg = dest_path.clone();

    std::thread::Builder::new()
        .name(format!("mod-dl-{canonical_id}"))
        .spawn(move || {
            let req = DownloadRequest {
                download_id: dl_id_bg.clone(),
                kind: DownloadKind::Mod,
                target_id: mod_id_bg.clone(),
                label: label_bg.clone(),
                url: asset_url,
                dest_path: dest_bg.clone(),
                expected_sha256,
                max_bytes: MAX_ARCHIVE_DOWNLOAD_BYTES,
                max_threads_override,
                emit_terminal_event: false,
            };

            if let Ok(outcome) = download_file_streaming(&req, Arc::clone(&cancel_flag), &bg_ctx.emitter) {
                emit_download_event(
                    &bg_ctx.emitter,
                    &DownloadProgressEvent {
                        download_id: dl_id_bg.clone(),
                        kind: DownloadKind::Mod,
                        target_id: mod_id_bg.clone(),
                        label: label_bg.clone(),
                        stage: "ready_to_stage".to_string(),
                        bytes_downloaded: outcome.bytes_downloaded,
                        total_bytes: outcome.bytes_downloaded,
                        speed_bps: 0,
                        active_threads: 0,
                        percent: 100.0,
                        done: true,
                        ok: true,
                        cancelled: false,
                        error: None,
                        result: Some(json!({
                            "mod_id": mod_id_bg,
                            "staged_file_path": outcome.path.display().to_string(),
                            "asset_name": asset_name_bg,
                            "sha256": outcome.sha256,
                            "verified_expected_sha256": outcome.verified_expected_sha256,
                            "threads_used": outcome.threads_used,
                            "used_parallel_ranges": outcome.used_parallel_ranges,
                        })),
                    },
                );
            }

            DownloadManager::global().unregister(&dl_id_bg);
        })
        .map_err(|e| {
            mgr.unregister(&download_id);
            ApiError::io(format!("Failed spawning mod download thread: {e}"))
        })?;

    Ok(json!({
        "download_id": download_id,
        "mod_id": canonical_id,
        "asset_name": safe_asset_name,
        "label": label,
        "dest_path": dest_path.display().to_string(),
        "system_profile": profile,
    }))
}

/// `mods:cancel_download`: cancels an active mod update download immediately.
pub fn cancel_mod_download(params: Value) -> ApiResult<Value> {
    let download_id = params
        .get("download_id")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ApiError::validation("Missing `download_id`"))?;
    let cancelled = DownloadManager::global().cancel(download_id);
    Ok(json!({
        "download_id": download_id,
        "cancelled": cancelled,
    }))
}

fn derive_filename_from_url(url: &str, mod_id: &str) -> String {
    url.split('?')
        .next()
        .unwrap_or(url)
        .rsplit('/')
        .next()
        .filter(|s| !s.is_empty() && s.contains('.'))
        .map(|s| s.to_string())
        .unwrap_or_else(|| format!("{mod_id}.zip"))
}

fn to_release_feed_spec(source: &ModUpdateSource) -> ApiResult<ReleaseFeedSpec> {
    match source {
        ModUpdateSource::GithubRelease {
            repo,
            include_prereleases,
        } => Ok(ReleaseFeedSpec::Github {
            repo: repo.clone(),
            include_prereleases: *include_prereleases,
        }),
        ModUpdateSource::GiteaRelease {
            api_base,
            repo,
            include_prereleases,
        } => Ok(ReleaseFeedSpec::Forgejo {
            api_base: api_base.clone(),
            repo: repo.clone(),
            include_prereleases: *include_prereleases,
        }),
        ModUpdateSource::JsonManifest { url } => Ok(ReleaseFeedSpec::JsonManifest {
            url: url.clone(),
        }),
        ModUpdateSource::Disabled => Err(ApiError::validation("Update source is disabled")),
    }
}

fn fetch_remote_release(source: &ModUpdateSource) -> ApiResult<ParsedRemoteRelease> {
    let spec = to_release_feed_spec(source)?;
    let resolved = resolve_latest_release(&spec, true)?;
    Ok(parsed_from_resolved(resolved))
}

/// Ranks downloadable mod release assets (`.vmod` > `.zip` > `.7z` > `.asi` > `.dll` > `.luau`),
/// skipping checksums, source tarballs, linux/macos archives, and raw `.exe` installers.
pub fn select_preferred_mod_asset(assets: &[ReleaseAsset]) -> Option<ReleaseAsset> {
    let mut ranked: Vec<(i32, &ReleaseAsset)> = assets
        .iter()
        .filter(|a| !a.is_checksum_file)
        .filter_map(|a| {
            let low = a.name.to_ascii_lowercase();
            if low.contains("source")
                || low.contains("linux")
                || low.contains("darwin")
                || low.contains("macos")
                || low.ends_with(".pdb")
                || low.ends_with(".sig")
                || low.ends_with(".asc")
                || low.ends_with(".txt")
                || low.ends_with(".md")
                || low.ends_with(".exe")
            {
                return None;
            }
            let mut score = if low.ends_with(".vmod") {
                100
            } else if low.ends_with(".zip") {
                80
            } else if low.ends_with(".7z") {
                75
            } else if low.ends_with(".asi") {
                60
            } else if low.ends_with(".dll") {
                55
            } else if low.ends_with(".luau") {
                50
            } else {
                return None;
            };
            if a.sha256.is_some() {
                score += 10;
            }
            Some((score, a))
        })
        .collect();
    ranked.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
    ranked.into_iter().next().map(|(_, a)| a.clone())
}

fn parsed_from_resolved(rel: ResolvedRelease) -> ParsedRemoteRelease {
    let best_asset = select_preferred_mod_asset(&rel.assets);
    ParsedRemoteRelease {
        version: rel.version,
        release_url: rel.release_url,
        release_name: rel.release_name,
        published_at: rel.published_at,
        summary: rel.summary,
        download_url: best_asset.as_ref().map(|a| a.download_url.clone()),
        asset_name: best_asset.as_ref().map(|a| a.name.clone()),
        asset_size: best_asset.as_ref().and_then(|a| {
            if a.size_bytes > 0 {
                Some(a.size_bytes)
            } else {
                None
            }
        }),
        expected_sha256: best_asset.and_then(|a| a.sha256),
    }
}

fn build_check_entry(
    mod_id: &str,
    installed_version: Option<&str>,
    eff: &EffectiveUpdateSource,
    fetched: ApiResult<ParsedRemoteRelease>,
    checked_at_utc: &str,
) -> ModUpdateCheckEntry {
    match fetched {
        Ok(rel) => {
            let release_url = rel
                .release_url
                .filter(|u| validate_https_url(u).is_ok())
                .or_else(|| eff.web_url.clone());

            let (status, summary) = match installed_version {
                Some(inst) if !inst.trim().is_empty() => {
                    if is_newer_semver(inst, &rel.version) {
                        (
                            UpdateCheckStatus::UpdateAvailable,
                            Some(format!(
                                "Update available: {} -> {}",
                                format_ver(inst),
                                format_ver(&rel.version)
                            )),
                        )
                    } else if parse_semver(inst).is_some() && parse_semver(&rel.version).is_some() {
                        (
                            UpdateCheckStatus::UpToDate,
                            Some(format!("Up to date ({})", format_ver(inst))),
                        )
                    } else if inst
                        .trim()
                        .trim_start_matches(['v', 'V'])
                        .eq_ignore_ascii_case(rel.version.trim().trim_start_matches(['v', 'V']))
                    {
                        (
                            UpdateCheckStatus::UpToDate,
                            Some(format!("Up to date ({})", format_ver(inst))),
                        )
                    } else {
                        (
                            UpdateCheckStatus::UnknownInstalledVersion,
                            Some(format!(
                                "Latest release is {} (installed: {})",
                                format_ver(&rel.version),
                                inst
                            )),
                        )
                    }
                }
                _ => (
                    UpdateCheckStatus::UnknownInstalledVersion,
                    Some(format!(
                        "Latest release: {} (local version not detected)",
                        format_ver(&rel.version)
                    )),
                ),
            };

            ModUpdateCheckEntry {
                mod_id: mod_id.to_string(),
                status,
                installed_version: installed_version.map(|s| s.to_string()),
                latest_version: Some(rel.version),
                release_url,
                release_name: rel.release_name,
                published_at: rel.published_at,
                summary: rel.summary.or(summary),
                source_label: Some(eff.display_label.clone()),
                download_url: rel.download_url,
                asset_name: rel.asset_name,
                asset_size: rel.asset_size,
                expected_sha256: rel.expected_sha256,
                checked_at_utc: checked_at_utc.to_string(),
                error: None,
            }
        }
        Err(err) => ModUpdateCheckEntry {
            mod_id: mod_id.to_string(),
            status: UpdateCheckStatus::Error,
            installed_version: installed_version.map(|s| s.to_string()),
            latest_version: None,
            release_url: eff.web_url.clone(),
            release_name: None,
            published_at: None,
            summary: Some(format!("Update check failed: {}", err.message)),
            source_label: Some(eff.display_label.clone()),
            download_url: None,
            asset_name: None,
            asset_size: None,
            expected_sha256: None,
            checked_at_utc: checked_at_utc.to_string(),
            error: Some(err.message),
        },
    }
}

fn format_ver(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.starts_with(['v', 'V']) {
        trimmed.to_string()
    } else if trimmed.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        format!("v{trimmed}")
    } else {
        trimmed.to_string()
    }
}

/// Parses GitHub `/releases/latest` (single object) or `/releases` (array of release objects).
pub fn parse_github_release_json(
    body: &[u8],
    include_prereleases: bool,
) -> ApiResult<ParsedRemoteRelease> {
    parse_release_json(body, include_prereleases).map(parsed_from_resolved)
}

/// Parses Forgejo / Gitea `/api/v1/repos/<owner>/<repo>/releases` JSON.
pub fn parse_gitea_release_json(
    body: &[u8],
    include_prereleases: bool,
) -> ApiResult<ParsedRemoteRelease> {
    parse_release_json(body, include_prereleases).map(parsed_from_resolved)
}

/// Parses a custom HTTPS JSON manifest (`{ "version": "1.2.3", "url": "https://...", "notes": "..." }`
/// OR GitHub/Forgejo release-shaped JSON).
pub fn parse_custom_manifest_json(body: &[u8]) -> ApiResult<ParsedRemoteRelease> {
    parse_release_json(body, true).map(parsed_from_resolved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::locks::{GameRunState, SelfManagedRun};
    use crate::ipc::protocol::ErrorCode;
    use tempfile::TempDir;

    #[test]
    fn github_forgejo_and_custom_manifest_parsers_select_newest_release_and_best_asset() {
        let gh_list = json!([
            {"tag_name": "v0.14.5-alpha", "prerelease": true, "draft": false, "html_url": "https://github.com/ACDevkit/Kerosene/releases/tag/v0.14.5-alpha"},
            {"tag_name": "v0.16.0-alpha", "prerelease": true, "draft": true, "html_url": "https://github.com/ACDevkit/Kerosene/releases/tag/v0.16.0-alpha"},
            {
                "tag_name": "v0.15.2-alpha",
                "prerelease": true,
                "draft": false,
                "name": "Kerosene 0.15.2-alpha",
                "html_url": "https://github.com/ACDevkit/Kerosene/releases/tag/v0.15.2-alpha",
                "body": "## Changes\n- Added smoother camera transitions",
                "assets": [
                    {"name": "source.zip", "browser_download_url": "https://github.com/ACDevkit/Kerosene/releases/download/v0.15.2-alpha/source.zip", "size": 1024},
                    {"name": "Kerosene-v0.15.2-alpha.zip", "browser_download_url": "https://github.com/ACDevkit/Kerosene/releases/download/v0.15.2-alpha/Kerosene-v0.15.2-alpha.zip", "size": 250000, "digest": "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"}
                ]
            }
        ])
        .to_string();
        let parsed = parse_github_release_json(gh_list.as_bytes(), true).unwrap();
        assert_eq!(parsed.version, "v0.15.2-alpha");
        assert_eq!(
            parsed.release_url.as_deref(),
            Some("https://github.com/ACDevkit/Kerosene/releases/tag/v0.15.2-alpha")
        );
        assert_eq!(parsed.asset_name.as_deref(), Some("Kerosene-v0.15.2-alpha.zip"));
        assert_eq!(
            parsed.expected_sha256.as_deref(),
            Some("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef")
        );
        assert!(parsed.summary.unwrap().contains("Changes"));

        // Excluding prereleases should ignore alpha releases
        assert!(parse_github_release_json(gh_list.as_bytes(), false).is_err());

        // Forgejo / Gitea payload (Homestead style)
        let gitea_list = br#"[
            {"tag_name": "0.3.2", "prerelease": false, "draft": false, "html_url": "https://git.gtahub.st/seven/homestead/releases/tag/0.3.2", "published_at": "2026-12-26T00:00:00Z"}
        ]"#;
        let h = parse_gitea_release_json(gitea_list, false).unwrap();
        assert_eq!(h.version, "0.3.2");
        assert!(is_newer_semver("0.3.1", &h.version));

        // Custom JSON manifest
        let custom = br#"{"version": "2.1.0", "url": "https://example.com/mods/gunecho", "download_url": "https://example.com/mods/gunecho.vmod", "notes": "Improved indoor slapback reverb."}"#;
        let c = parse_custom_manifest_json(custom).unwrap();
        assert_eq!(c.version, "2.1.0");
        assert_eq!(c.release_url.as_deref(), Some("https://example.com/mods/gunecho"));
        assert_eq!(c.download_url.as_deref(), Some("https://example.com/mods/gunecho.vmod"));
        assert!(c.summary.unwrap().contains("Improved indoor"));
    }

    #[test]
    fn offline_toggle_and_running_lock_hard_gate_check_and_download_update() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("port");
        std::fs::create_dir_all(root.join("bin").join("plugins")).unwrap();
        std::fs::write(root.join("bin").join("plugins").join("NativeQuit.asi"), b"mock").unwrap();
        let ctx = AppContext::new_for_test(root);

        // Turn OFF online update checks
        let toggled = set_online_updates_enabled(&ctx, false).unwrap();
        assert_eq!(toggled["enabled"], false);
        assert!(!load_prefs(&ctx.paths).mod_online_update_checks);

        // Calling check_mod_updates MUST return skipped=true immediately with zero WinHTTP I/O
        let res = check_mod_updates(&ctx, None).unwrap();
        assert_eq!(res["enabled"], false);
        assert_eq!(res["skipped"], true);
        assert_eq!(res["checked_count"], 0);
        assert_eq!(res["updates_found"], 0);
        assert!(res["results"].as_object().unwrap().is_empty());

        // Calling download_mod_update MUST fail offline gate immediately with zero WinHTTP I/O
        let dl_offline = download_mod_update(
            &ctx,
            json!({
                "mod_id": "native-quit",
                "asset_url": "https://github.com/0xAuro/NativeQuit/releases/download/v0.4.5/NativeQuit.zip"
            }),
        )
        .unwrap_err();
        assert_eq!(dl_offline.code, ErrorCode::Validation);

        // Turn ON online updates, simulate running game -> MUST return 423 LOCKED
        set_online_updates_enabled(&ctx, true).unwrap();
        ctx.locks.set_self_run(
            SelfManagedRun {
                state: GameRunState::Running,
                pid: Some(4242),
                console_tier: None,
                truekeys_loaded_at_boot: false,
                bindings_active_at_boot: false,
                watched_process_name: Some("larp.exe".to_string()),
            },
            &ctx.emitter,
        );
        let dl_locked = download_mod_update(
            &ctx,
            json!({
                "mod_id": "native-quit",
                "asset_url": "https://github.com/0xAuro/NativeQuit/releases/download/v0.4.5/NativeQuit.zip"
            }),
        )
        .unwrap_err();
        assert_eq!(dl_locked.code, ErrorCode::Locked);

        // Clear running lock -> SSRF URL must still be rejected synchronously
        ctx.locks.clear_self_run(Some(0), &ctx.emitter);
        let dl_ssrf = download_mod_update(
            &ctx,
            json!({
                "mod_id": "native-quit",
                "asset_url": "https://127.0.0.1/evil.zip"
            }),
        )
        .unwrap_err();
        assert_eq!(dl_ssrf.code, ErrorCode::Validation);
    }

    #[test]
    fn update_source_validation_normalizes_github_urls_and_rejects_http() {
        let norm = validate_update_source(ModUpdateSource::GithubRelease {
            repo: "https://github.com/letilav0/VISE.git".to_string(),
            include_prereleases: false,
        })
        .unwrap();
        assert_eq!(
            norm,
            ModUpdateSource::GithubRelease {
                repo: "letilav0/VISE".to_string(),
                include_prereleases: false,
            }
        );

        assert!(
            validate_update_source(ModUpdateSource::JsonManifest {
                url: "http://insecure.example.com/manifest.json".to_string()
            })
            .is_err()
        );
    }
}
