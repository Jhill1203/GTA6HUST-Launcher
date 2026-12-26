use crate::core::config_io::{WritePolicy, atomic_write_bytes};
use crate::core::http_client::{
    DEFAULT_MAX_BYTES, DEFAULT_TIMEOUT_MS, HttpResponse, https_get_bytes, is_newer_semver,
    parse_semver, validate_https_url,
};
use crate::core::paths::LauncherPaths;
use crate::core::prefs::{load_prefs, save_prefs};
use crate::ipc::dispatch::AppContext;
use crate::ipc::protocol::{ApiError, ApiResult};
use crate::services::mods::discovery::discover_and_reconcile;
use crate::services::mods::health::{LogCorpus, evaluate_mod_health};
use crate::services::mods::registry::{ModRecord, ModUpdateSource, save_registry};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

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

    // Save `.launcher/mods-registry.json` (internal launcher state — safe even while game runs)
    save_registry(ctx, &reg)?;

    // Invalidate stale cached result for this mod so next check reflects the new source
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

/// Checks online updates for all configured mods (or a single `mod_id`).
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
    let mut results_map: BTreeMap<String, ModUpdateCheckEntry> = BTreeMap::new();

    // Execute up to 4 WinHTTP checks concurrently in bounded batches so all 6 verified mods
    // finish in ~1–2s without overwhelming GitHub's API or leaking threads.
    for chunk in jobs.chunks(4) {
        let batch_entries: Vec<ModUpdateCheckEntry> = std::thread::scope(|scope| {
            let handles: Vec<_> = chunk
                .iter()
                .map(|job| {
                    let now_ref = &now;
                    scope.spawn(move || {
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
                            now_ref,
                        )
                    })
                })
                .collect();
            handles
                .into_iter()
                .filter_map(|h| h.join().ok())
                .collect()
        });

        for entry in batch_entries {
            cache.entries.insert(entry.mod_id.clone(), entry.clone());
            results_map.insert(entry.mod_id.clone(), entry);
        }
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
        "results": results_map,
    }))
}

fn fetch_remote_release(source: &ModUpdateSource) -> ApiResult<ParsedRemoteRelease> {
    match source {
        ModUpdateSource::GithubRelease {
            repo,
            include_prereleases,
        } => {
            let url = if *include_prereleases {
                format!("https://api.github.com/repos/{repo}/releases?per_page=15")
            } else {
                format!("https://api.github.com/repos/{repo}/releases/latest")
            };
            let resp = https_get_bytes(
                &url,
                &[
                    ("Accept", "application/vnd.github+json"),
                    ("X-GitHub-Api-Version", "2022-11-28"),
                ],
                DEFAULT_MAX_BYTES,
                DEFAULT_TIMEOUT_MS,
            )?;
            if resp.status == 404 && !*include_prereleases {
                // Fallback to releases list if repo only published pre-releases
                let list_url = format!("https://api.github.com/repos/{repo}/releases?per_page=10");
                let resp2 = https_get_bytes(
                    &list_url,
                    &[
                        ("Accept", "application/vnd.github+json"),
                        ("X-GitHub-Api-Version", "2022-11-28"),
                    ],
                    DEFAULT_MAX_BYTES,
                    DEFAULT_TIMEOUT_MS,
                )?;
                ensure_http_ok(&resp2, &list_url)?;
                return parse_github_release_json(&resp2.body, true);
            }
            ensure_http_ok(&resp, &url)?;
            parse_github_release_json(&resp.body, *include_prereleases)
        }
        ModUpdateSource::GiteaRelease {
            api_base,
            repo,
            include_prereleases,
        } => {
            let base = api_base.trim_end_matches('/');
            let url = format!("{base}/api/v1/repos/{repo}/releases?limit=15");
            let resp = https_get_bytes(
                &url,
                &[("Accept", "application/json")],
                DEFAULT_MAX_BYTES,
                DEFAULT_TIMEOUT_MS,
            )?;
            ensure_http_ok(&resp, &url)?;
            parse_gitea_release_json(&resp.body, *include_prereleases)
        }
        ModUpdateSource::JsonManifest { url } => {
            let resp = https_get_bytes(
                url,
                &[("Accept", "application/json")],
                DEFAULT_MAX_BYTES,
                DEFAULT_TIMEOUT_MS,
            )?;
            ensure_http_ok(&resp, url)?;
            parse_custom_manifest_json(&resp.body)
        }
        ModUpdateSource::Disabled => Err(ApiError::validation("Update source is disabled")),
    }
}

fn ensure_http_ok(resp: &HttpResponse, url: &str) -> ApiResult<()> {
    if (200..300).contains(&resp.status) {
        return Ok(());
    }
    if resp.status == 403 {
        return Err(ApiError::io(format!(
            "HTTP 403 (rate-limited or forbidden) from {url}"
        )));
    }
    Err(ApiError::io(format!("HTTP {} from {url}", resp.status)))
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
    let val: Value = serde_json::from_slice(body)
        .map_err(|e| ApiError::validation(format!("Invalid GitHub JSON response: {e}")))?;
    select_release_from_value(&val, include_prereleases)
}

/// Parses Forgejo / Gitea `/api/v1/repos/<owner>/<repo>/releases` JSON.
pub fn parse_gitea_release_json(
    body: &[u8],
    include_prereleases: bool,
) -> ApiResult<ParsedRemoteRelease> {
    let val: Value = serde_json::from_slice(body)
        .map_err(|e| ApiError::validation(format!("Invalid Forgejo/Gitea JSON response: {e}")))?;
    select_release_from_value(&val, include_prereleases)
}

fn select_release_from_value(
    val: &Value,
    include_prereleases: bool,
) -> ApiResult<ParsedRemoteRelease> {
    if let Some(arr) = val.as_array() {
        let mut best: Option<ParsedRemoteRelease> = None;
        for item in arr {
            if item.get("draft").and_then(|v| v.as_bool()) == Some(true) {
                continue;
            }
            if !include_prereleases
                && item.get("prerelease").and_then(|v| v.as_bool()) == Some(true)
            {
                continue;
            }
            let Some(parsed) = parse_release_object(item) else {
                continue;
            };
            match &best {
                None => best = Some(parsed),
                Some(cur) => {
                    if is_newer_semver(&cur.version, &parsed.version) {
                        best = Some(parsed);
                    }
                }
            }
        }
        return best.ok_or_else(|| {
            ApiError::not_found("No published releases found matching filter")
        });
    }
    if val.is_object() {
        return parse_release_object(val).ok_or_else(|| {
            ApiError::validation("Release JSON object missing `tag_name` or `version`")
        });
    }
    Err(ApiError::validation("Unexpected release JSON structure"))
}

fn parse_release_object(obj: &Value) -> Option<ParsedRemoteRelease> {
    let tag = obj
        .get("tag_name")
        .or_else(|| obj.get("version"))
        .or_else(|| obj.get("latest_version"))
        .and_then(|v| v.as_str())?
        .trim()
        .to_string();
    if tag.is_empty() {
        return None;
    }
    let release_url = obj
        .get("html_url")
        .or_else(|| obj.get("release_url"))
        .or_else(|| obj.get("url"))
        .or_else(|| obj.get("download_url"))
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| s.starts_with("https://"));
    let release_name = obj
        .get("name")
        .or_else(|| obj.get("title"))
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let published_at = obj
        .get("published_at")
        .or_else(|| obj.get("created_at"))
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let summary = obj
        .get("notes")
        .or_else(|| obj.get("changelog"))
        .or_else(|| obj.get("summary"))
        .or_else(|| obj.get("body"))
        .and_then(|v| v.as_str())
        .and_then(first_meaningful_line);

    Some(ParsedRemoteRelease {
        version: tag,
        release_url,
        release_name,
        published_at,
        summary,
    })
}

/// Parses a custom HTTPS JSON manifest (`{ "version": "1.2.3", "url": "https://...", "notes": "..." }`
/// OR GitHub/Forgejo release-shaped JSON).
pub fn parse_custom_manifest_json(body: &[u8]) -> ApiResult<ParsedRemoteRelease> {
    let val: Value = serde_json::from_slice(body)
        .map_err(|e| ApiError::validation(format!("Invalid JSON manifest: {e}")))?;
    select_release_from_value(&val, true)
}

fn first_meaningful_line(raw: &str) -> Option<String> {
    for line in raw.lines() {
        let clean = line
            .trim()
            .trim_start_matches(['#', '*', '-', '>', ' '])
            .trim();
        if clean.len() >= 8 && !clean.starts_with("http") && !clean.starts_with("![") {
            let truncated = if clean.len() > 140 {
                format!("{}...", &clean[..137])
            } else {
                clean.to_string()
            };
            return Some(truncated);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn github_forgejo_and_custom_manifest_parsers_select_newest_release() {
        let gh_list = json!([
            {"tag_name": "v0.14.5-alpha", "prerelease": true, "draft": false, "html_url": "https://github.com/ACDevkit/Kerosene/releases/tag/v0.14.5-alpha"},
            {"tag_name": "v0.16.0-alpha", "prerelease": true, "draft": true, "html_url": "https://github.com/ACDevkit/Kerosene/releases/tag/v0.16.0-alpha"},
            {"tag_name": "v0.15.2-alpha", "prerelease": true, "draft": false, "name": "Kerosene 0.15.2-alpha", "html_url": "https://github.com/ACDevkit/Kerosene/releases/tag/v0.15.2-alpha", "body": "## Changes\n- Added smoother camera transitions"}
        ])
        .to_string();
        let parsed = parse_github_release_json(gh_list.as_bytes(), true).unwrap();
        assert_eq!(parsed.version, "v0.15.2-alpha");
        assert_eq!(
            parsed.release_url.as_deref(),
            Some("https://github.com/ACDevkit/Kerosene/releases/tag/v0.15.2-alpha")
        );
        assert!(parsed.summary.unwrap().contains("smoother camera"));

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
        let custom = br#"{"version": "2.1.0", "url": "https://example.com/mods/gunecho", "notes": "Improved indoor slapback reverb."}"#;
        let c = parse_custom_manifest_json(custom).unwrap();
        assert_eq!(c.version, "2.1.0");
        assert_eq!(c.release_url.as_deref(), Some("https://example.com/mods/gunecho"));
        assert!(c.summary.unwrap().contains("Improved indoor"));
    }

    #[test]
    fn offline_toggle_hard_gates_check_updates_with_zero_network_io() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("port");
        std::fs::create_dir_all(root.join("bin")).unwrap();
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
