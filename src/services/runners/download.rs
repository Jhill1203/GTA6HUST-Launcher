use crate::core::downloader::{
    DownloadKind, DownloadManager, DownloadProgressEvent, DownloadRequest, MAX_NET_THREADS,
    ReleaseAsset, ReleaseFeedSpec, ResolvedRelease, SystemNetProfile, check_many_concurrent,
    compute_batch_threads, download_file_streaming, emit_download_event, normalize_sha256_token,
    resolve_latest_release,
};
use crate::core::http_client::{MAX_ARCHIVE_DOWNLOAD_BYTES, validate_https_url};
use crate::core::paths::{LauncherPaths, canonical_or_normalized, normalize_path, path_starts_with_ci};
use crate::core::prefs::{load_prefs, save_prefs};
use crate::ipc::dispatch::AppContext;
use crate::ipc::protocol::{ApiError, ApiResult};
use crate::services::mods::vmod::normalize_archive_relpath;
use crate::services::runners::discovery::{
    DiscoveryOptions, RunnerRecord, build_custom_runner_record, default_args_for_kind,
    detect_bin_dir, discover_runners, has_forbidden_runner_segment, inspect_unregistered_path,
};
use crate::services::runners::store::{
    CustomRunnerEntry, generate_custom_runner_id, load_store, save_store,
};
use crate::services::runners::{
    DataDirMode, RunnerKind, build_resolved_spec, current_active_record, emit_runners_changed,
    invalidate_cache_for_root,
};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;

pub const MAX_RUNNER_ARCHIVE_FILES: usize = 4096;
pub const MAX_RUNNER_EXTRACTED_BYTES: u64 = 1024 * 1024 * 1024; // 1 GiB hard cap
const MAX_RUNNER_SINGLE_ENTRY_BYTES: u64 = 512 * 1024 * 1024; // 512 MiB per file

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunnerCatalogEntry {
    pub id: String,
    pub slug: String,
    pub name: String,
    pub kind: RunnerKind,
    pub source_label: String,
    pub homepage_url: String,
    pub feed: ReleaseFeedSpec,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback_feed: Option<ReleaseFeedSpec>,
    pub description: String,
    pub preferred_asset_hints: Vec<String>,
    pub dev_verified: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub portwatch_score: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub portwatch_testers: Option<u64>,
    pub installed_locally: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installed_runner_id: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunnerReleaseLookupResult {
    pub catalog_id: String,
    pub name: String,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default)]
    pub assets: Vec<ReleaseAsset>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recommended_asset: Option<ReleaseAsset>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Curated catalog of live-verified open-source GTA VI runners with Windows portable archives
/// and cryptographic `SHA256SUMS.txt` / `<asset>.sha256` verification sidecars.
pub fn builtin_runner_catalog() -> Vec<RunnerCatalogEntry> {
    vec![
        RunnerCatalogEntry {
            id: "larp-more-better".to_string(),
            slug: "larp-more-better".to_string(),
            name: "larp-more-better".to_string(),
            kind: RunnerKind::LarpDirect,
            source_label: "GitHub: larp-more-better/larp-more-better".to_string(),
            homepage_url: "https://github.com/larp-more-better/larp-more-better/releases".to_string(),
            feed: ReleaseFeedSpec::Github {
                repo: "larp-more-better/larp-more-better".to_string(),
                include_prereleases: false,
            },
            fallback_feed: None,
            description: "High-scoring community larp fork (PortWatch Lab leader) with SHA256SUMS-verified Windows portable ZIPs.".to_string(),
            preferred_asset_hints: vec!["larpmorebetter".to_string(), "win".to_string(), ".zip".to_string()],
            dev_verified: false,
            portwatch_score: Some(94.7),
            portwatch_testers: Some(222),
            installed_locally: false,
            installed_runner_id: None,
            tags: vec!["larp".to_string(), "sha256".to_string(), "portwatch-top".to_string()],
        },
        RunnerCatalogEntry {
            id: "vodka".to_string(),
            slug: "vodka".to_string(),
            name: "VODKA (skuza — gtahub.st mirror)".to_string(),
            kind: RunnerKind::Vodka,
            source_label: "Forgejo: git.gtahub.st (official VODKA mirror)".to_string(),
            homepage_url: "https://vodka.build/".to_string(),
            feed: ReleaseFeedSpec::Forgejo {
                api_base: "https://git.gtahub.st".to_string(),
                repo: "github/git.vodka.build--skuza--vodka".to_string(),
                include_prereleases: false,
            },
            fallback_feed: Some(ReleaseFeedSpec::Forgejo {
                api_base: "https://git.gtahub.st".to_string(),
                repo: "whwin/vodka".to_string(),
                include_prereleases: false,
            }),
            description: "Standalone high-FPS Windows x64 VODKA fork with SHA256SUMS.txt verification via official Forgejo mirror.".to_string(),
            preferred_asset_hints: vec!["vodka-win64.zip".to_string(), "win64".to_string(), ".zip".to_string()],
            dev_verified: true,
            portwatch_score: Some(93.7),
            portwatch_testers: Some(570),
            installed_locally: false,
            installed_runner_id: None,
            tags: vec!["vodka".to_string(), "sha256".to_string(), "forgejo".to_string()],
        },
        RunnerCatalogEntry {
            id: "suspect".to_string(),
            slug: "suspect".to_string(),
            name: "VIctory-Suspect".to_string(),
            kind: RunnerKind::LarpDirect,
            source_label: "GitHub: DKSus17/Suspect".to_string(),
            homepage_url: "https://github.com/DKSus17/Suspect/releases".to_string(),
            feed: ReleaseFeedSpec::Github {
                repo: "DKSus17/Suspect".to_string(),
                include_prereleases: false,
            },
            fallback_feed: None,
            description: "Dev-verified VIctory-Suspect Engine portable Windows release with SHA256SUMS.txt.".to_string(),
            preferred_asset_hints: vec!["engine".to_string(), "win".to_string(), ".zip".to_string()],
            dev_verified: true,
            portwatch_score: Some(93.7),
            portwatch_testers: Some(44),
            installed_locally: false,
            installed_runner_id: None,
            tags: vec!["victory".to_string(), "sha256".to_string(), "dev-verified".to_string()],
        },
        RunnerCatalogEntry {
            id: "tequila".to_string(),
            slug: "tequila".to_string(),
            name: "Tequila (recompdev)".to_string(),
            kind: RunnerKind::LarpDirect,
            source_label: "GitHub: recompdev/tequila".to_string(),
            homepage_url: "https://github.com/recompdev/tequila/releases".to_string(),
            feed: ReleaseFeedSpec::Github {
                repo: "recompdev/tequila".to_string(),
                include_prereleases: false,
            },
            fallback_feed: None,
            description: "Dev-verified standalone recompdev Tequila Windows x64 build with SHA256SUMS.txt.".to_string(),
            preferred_asset_hints: vec!["tequila-win64.zip".to_string(), "win64".to_string(), ".zip".to_string()],
            dev_verified: true,
            portwatch_score: Some(92.6),
            portwatch_testers: Some(39),
            installed_locally: false,
            installed_runner_id: None,
            tags: vec!["tequila".to_string(), "sha256".to_string(), "dev-verified".to_string()],
        },
        RunnerCatalogEntry {
            id: "vcrr".to_string(),
            slug: "vcrr".to_string(),
            name: "VCRR (sh4rron)".to_string(),
            kind: RunnerKind::LarpDirect,
            source_label: "GitHub: sh4rron/vcrr".to_string(),
            homepage_url: "https://github.com/sh4rron/vcrr/releases".to_string(),
            feed: ReleaseFeedSpec::Github {
                repo: "sh4rron/vcrr".to_string(),
                include_prereleases: false,
            },
            fallback_feed: None,
            description: "Dev-verified VCRR Windows NVIDIA full portable archive with per-asset .sha256 verification.".to_string(),
            preferred_asset_hints: vec!["windows-nvidia".to_string(), "windows".to_string(), ".zip".to_string()],
            dev_verified: true,
            portwatch_score: Some(89.0),
            portwatch_testers: Some(22),
            installed_locally: false,
            installed_runner_id: None,
            tags: vec!["vcrr".to_string(), "sha256".to_string(), "dev-verified".to_string()],
        },
        RunnerCatalogEntry {
            id: "yotikz".to_string(),
            slug: "yotikz".to_string(),
            name: "Yotikz".to_string(),
            kind: RunnerKind::LarpDirect,
            source_label: "GitHub: Kosko4578/yotikz".to_string(),
            homepage_url: "https://github.com/Kosko4578/yotikz/releases".to_string(),
            feed: ReleaseFeedSpec::Github {
                repo: "Kosko4578/yotikz".to_string(),
                include_prereleases: false,
            },
            fallback_feed: None,
            description: "Dev-verified Yotikz Windows x64 runner with .sha256 integrity sidecar.".to_string(),
            preferred_asset_hints: vec!["windows-x64".to_string(), "win".to_string(), ".zip".to_string()],
            dev_verified: true,
            portwatch_score: Some(30.0),
            portwatch_testers: Some(60),
            installed_locally: false,
            installed_runner_id: None,
            tags: vec!["yotikz".to_string(), "sha256".to_string(), "dev-verified".to_string()],
        },
        RunnerCatalogEntry {
            id: "clancy-larp".to_string(),
            slug: "clancy-larp".to_string(),
            name: "Clancy-Larp".to_string(),
            kind: RunnerKind::LarpDirect,
            source_label: "GitHub: ka1qux/clancy-larp".to_string(),
            homepage_url: "https://github.com/ka1qux/clancy-larp/releases".to_string(),
            feed: ReleaseFeedSpec::Github {
                repo: "ka1qux/clancy-larp".to_string(),
                include_prereleases: false,
            },
            fallback_feed: None,
            description: "Dev-verified Clancy-Larp community build with .sha256 checksum sidecar.".to_string(),
            preferred_asset_hints: vec!["clancy".to_string(), ".zip".to_string()],
            dev_verified: true,
            portwatch_score: Some(30.0),
            portwatch_testers: Some(57),
            installed_locally: false,
            installed_runner_id: None,
            tags: vec!["clancy".to_string(), "sha256".to_string(), "dev-verified".to_string()],
        },
        RunnerCatalogEntry {
            id: "kelvaroq".to_string(),
            slug: "kelvaroq".to_string(),
            name: "Kelvaroq".to_string(),
            kind: RunnerKind::LarpDirect,
            source_label: "GitHub: fablinoo/kelvaroq".to_string(),
            homepage_url: "https://github.com/fablinoo/kelvaroq/releases".to_string(),
            feed: ReleaseFeedSpec::Github {
                repo: "fablinoo/kelvaroq".to_string(),
                include_prereleases: true,
            },
            fallback_feed: None,
            description: "Experimental Kelvaroq Windows x64 test builds (pre-releases enabled).".to_string(),
            preferred_asset_hints: vec!["windows-x64".to_string(), "win".to_string(), ".zip".to_string()],
            dev_verified: false,
            portwatch_score: Some(27.0),
            portwatch_testers: Some(64),
            installed_locally: false,
            installed_runner_id: None,
            tags: vec!["kelvaroq".to_string(), "experimental".to_string()],
        },
    ]
}

/// Read-only `runners:list_catalog`: returns curated catalog enriched with local PortWatch cache
/// (if present on disk) and cross-referenced against currently installed runners. Zero network I/O.
pub fn handle_list_catalog(ctx: &AppContext) -> ApiResult<Value> {
    let profile = SystemNetProfile::detect();
    let prefs = load_prefs(&ctx.paths);
    let store = load_store(&ctx.paths);
    let opts = DiscoveryOptions::default_for_paths(&ctx.paths);
    let disc = discover_runners(
        &ctx.paths,
        &store.runner_overrides,
        &store.active_runner_id,
        &opts,
    );

    let mut installed_records: Vec<RunnerRecord> = Vec::new();
    installed_records.push(disc.builtin);
    installed_records.extend(disc.discovered);
    for custom in &store.custom_runners {
        installed_records.push(build_custom_runner_record(
            &ctx.paths,
            custom,
            store.active_runner_id == custom.id,
            false,
        ));
    }

    let mut entries = builtin_runner_catalog();
    enrich_catalog_from_portwatch_cache(&ctx.paths, &mut entries);

    // Cross-reference against installed runners on disk
    for entry in &mut entries {
        let slug_low = entry.slug.to_ascii_lowercase();
        if let Some(found) = installed_records.iter().find(|r| {
            let name_low = r.name.to_ascii_lowercase();
            let root_low = r.root_dir.to_ascii_lowercase();
            let id_low = r.id.to_ascii_lowercase();
            (entry.id == "vodka" && r.kind == RunnerKind::Vodka)
                || id_low.contains(&slug_low)
                || name_low.contains(&slug_low)
                || root_low.contains(&format!("\\{slug_low}"))
                || root_low.contains(&format!("/{slug_low}"))
        }) {
            entry.installed_locally = true;
            entry.installed_runner_id = Some(found.id.clone());
        }
    }

    Ok(json!({
        "system_profile": profile,
        "threads_override": prefs.download_threads_override,
        "default_install_root": ctx.paths.downloaded_runners_dir().display().to_string(),
        "entries": entries,
    }))
}

fn enrich_catalog_from_portwatch_cache(
    paths: &LauncherPaths,
    entries: &mut [RunnerCatalogEntry],
) {
    let cache_path = paths.portwatch_cache_json();
    let Ok(text) = std::fs::read_to_string(&cache_path) else {
        return;
    };
    let Ok(val) = serde_json::from_str::<Value>(&text) else {
        return;
    };
    let Some(builds) = val
        .get("community")
        .and_then(|c| c.get("builds"))
        .or_else(|| val.get("builds"))
        .and_then(|v| v.as_object())
    else {
        return;
    };
    for entry in entries {
        let keys = match entry.id.as_str() {
            "tequila" => vec!["recompdev-tequila", "tequila"],
            other => vec![other],
        };
        for k in keys {
            if let Some(b) = builds.get(k) {
                if let Some(sc) = b
                    .get("lab")
                    .and_then(|l| l.get("score"))
                    .and_then(|v| v.as_f64())
                {
                    entry.portwatch_score = Some(sc);
                }
                if let Some(t) = b.get("testers").and_then(|v| v.as_u64()) {
                    entry.portwatch_testers = Some(t);
                }
                break;
            }
        }
    }
}

/// Parses a user-supplied custom runner source (GitHub `owner/repo` or URL, Forgejo/Codefloe
/// repo URL, or direct `.zip`/`.7z` HTTPS archive URL).
pub fn parse_custom_runner_source(
    raw_input: &str,
    include_prereleases: bool,
) -> ApiResult<CustomParsedSource> {
    let trimmed = raw_input.trim();
    if trimmed.is_empty() {
        return Err(ApiError::validation(
            "Enter a GitHub owner/repo, Forgejo repo URL, or direct HTTPS archive URL",
        ));
    }

    // 1. Direct HTTPS archive URL (`.zip` or `.7z`)
    let low = trimmed.to_ascii_lowercase();
    let without_query = low.split('?').next().unwrap_or(&low);
    if (low.starts_with("https://") || low.starts_with("http://"))
        && (without_query.ends_with(".zip") || without_query.ends_with(".7z"))
    {
        validate_https_url(trimmed)?;
        let asset_name = trimmed
            .split('?')
            .next()
            .unwrap_or(trimmed)
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or("runner.zip")
            .to_string();
        return Ok(CustomParsedSource::DirectArchive {
            url: trimmed.to_string(),
            asset_name,
        });
    }

    // 2. GitHub shorthand `owner/repo` or `https://github.com/owner/repo...`
    if !trimmed.contains("://") {
        let clean = trimmed
            .trim_start_matches("github.com/")
            .trim_matches('/')
            .trim_end_matches(".git");
        let slug = validate_repo_slug(clean)?;
        return Ok(CustomParsedSource::Feed {
            label: format!("GitHub: {slug}"),
            feed: ReleaseFeedSpec::Github {
                repo: slug,
                include_prereleases,
            },
        });
    }

    // 3. Full HTTPS URL -> distinguish github.com vs Forgejo/Gitea/Codefloe
    let parsed = validate_https_url(trimmed)?;
    let host_low = parsed.host.to_ascii_lowercase();
    let path_clean = parsed
        .path_and_query
        .split('?')
        .next()
        .unwrap_or("/")
        .trim_matches('/');
    let segments: Vec<&str> = path_clean
        .split('/')
        .filter(|s| !s.is_empty())
        .collect();
    if segments.len() < 2 {
        return Err(ApiError::validation(
            "Repository URL must include `owner/repo` (or end in `.zip` / `.7z` for direct download)",
        ));
    }
    let owner = segments[0];
    let repo = segments[1].trim_end_matches(".git");
    let slug = validate_repo_slug(&format!("{owner}/{repo}"))?;

    if host_low == "github.com" || host_low == "www.github.com" {
        Ok(CustomParsedSource::Feed {
            label: format!("GitHub: {slug}"),
            feed: ReleaseFeedSpec::Github {
                repo: slug,
                include_prereleases,
            },
        })
    } else {
        let api_base = format!("https://{}", parsed.host);
        Ok(CustomParsedSource::Feed {
            label: format!("{}: {slug}", parsed.host),
            feed: ReleaseFeedSpec::Forgejo {
                api_base,
                repo: slug,
                include_prereleases,
            },
        })
    }
}

#[derive(Debug, Clone)]
pub enum CustomParsedSource {
    Feed { label: String, feed: ReleaseFeedSpec },
    DirectArchive { url: String, asset_name: String },
}

fn validate_repo_slug(raw: &str) -> ApiResult<String> {
    let parts: Vec<&str> = raw.split('/').collect();
    if parts.len() < 2 {
        return Err(ApiError::validation(
            "Repository must be `owner/repo` (e.g. `recompdev/tequila`)",
        ));
    }
    let owner = parts[0].trim();
    let repo = parts[1].trim();
    let ok_seg = |s: &str| {
        !s.is_empty()
            && s.len() <= 100
            && s != "."
            && s != ".."
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
    };
    if !ok_seg(owner) || !ok_seg(repo) {
        return Err(ApiError::validation(format!(
            "Invalid repository slug `{owner}/{repo}`"
        )));
    }
    Ok(format!("{owner}/{repo}"))
}

/// Ranks Windows portable `.zip`/`.7z` release assets (excluding linux/macos/source/checksums/installers).
pub fn filter_and_rank_runner_assets(
    assets: &[ReleaseAsset],
    preferred_hints: &[String],
) -> Vec<ReleaseAsset> {
    let mut ranked: Vec<(i32, ReleaseAsset)> = assets
        .iter()
        .filter(|a| {
            let low = a.name.to_ascii_lowercase();
            (low.ends_with(".zip") || low.ends_with(".7z"))
                && !low.contains("linux")
                && !low.contains("darwin")
                && !low.contains("macos")
                && !low.contains("source")
                && !low.contains("licenses")
                && !low.contains("symbols")
                && !low.contains("pdb")
        })
        .map(|a| {
            let low = a.name.to_ascii_lowercase();
            let mut score = 0i32;
            for (idx, hint) in preferred_hints.iter().enumerate() {
                if low.contains(&hint.to_ascii_lowercase()) {
                    score += 40 - (idx as i32 * 5).min(25);
                }
            }
            if low.contains("win64") || low.contains("windows-x64") || low.contains("windows") {
                score += 20;
            }
            if low.contains("engine") || low.contains("full") {
                score += 12;
            }
            if a.sha256.is_some() {
                score += 10;
            }
            (score, a.clone())
        })
        .collect();

    ranked.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
    ranked.into_iter().map(|(_, a)| a).collect()
}

/// `runners:fetch_releases`: concurrently queries GitHub/Forgejo release feeds using the
/// system-aware `check_many_concurrent` thread pool (resolving `SHA256SUMS.txt` / `.sha256` sidecars).
pub fn handle_fetch_releases(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    let profile = SystemNetProfile::detect();
    let prefs = load_prefs(&ctx.paths);
    let override_threads = params
        .get("max_threads")
        .and_then(|v| v.as_u64())
        .map(|n| n as usize)
        .or_else(|| prefs.download_threads_override.map(|n| n as usize));

    // Mode 1: Custom source URL / repo slug
    if let Some(raw_custom) = params
        .get("custom_url")
        .or_else(|| params.get("custom_source"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let include_pre = params
            .get("include_prereleases")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let parsed = parse_custom_runner_source(raw_custom, include_pre)?;
        let res = match parsed {
            CustomParsedSource::DirectArchive { url, asset_name } => {
                let asset = ReleaseAsset {
                    name: asset_name.clone(),
                    download_url: url.clone(),
                    size_bytes: 0,
                    sha256: None,
                    is_checksum_file: false,
                    is_archive: true,
                };
                RunnerReleaseLookupResult {
                    catalog_id: "custom".to_string(),
                    name: asset_name,
                    ok: true,
                    version: Some("Direct Archive".to_string()),
                    release_url: Some(url),
                    release_name: Some("Direct HTTPS Archive URL".to_string()),
                    published_at: None,
                    summary: Some("Validated HTTPS direct archive URL ready to download.".to_string()),
                    assets: vec![asset.clone()],
                    recommended_asset: Some(asset),
                    error: None,
                }
            }
            CustomParsedSource::Feed { label, feed } => {
                fetch_single_catalog_release("custom", &label, &feed, None, &[])
            }
        };
        return Ok(json!({
            "system_profile": profile,
            "threads_used": 1,
            "results": [res],
        }));
    }

    // Mode 2: Specific catalog_id or entire curated catalog concurrently
    let catalog = builtin_runner_catalog();
    let target_id = params
        .get("catalog_id")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let jobs: Vec<RunnerCatalogEntry> = if let Some(cid) = target_id {
        let found = catalog
            .into_iter()
            .find(|c| c.id.eq_ignore_ascii_case(cid))
            .ok_or_else(|| ApiError::not_found(format!("Unknown runner catalog id `{cid}`")))?;
        vec![found]
    } else {
        catalog
    };

    let threads = override_threads
        .map(|n| n.clamp(1, MAX_NET_THREADS).min(jobs.len().max(1)))
        .unwrap_or_else(|| {
            compute_batch_threads(profile.logical_cpus, profile.avail_ram_mb, jobs.len())
        });

    let results = check_many_concurrent(jobs, threads, |entry| {
        fetch_single_catalog_release(
            &entry.id,
            &entry.name,
            &entry.feed,
            entry.fallback_feed.as_ref(),
            &entry.preferred_asset_hints,
        )
    });

    Ok(json!({
        "system_profile": profile,
        "threads_used": threads,
        "results": results,
    }))
}

fn fetch_single_catalog_release(
    catalog_id: &str,
    name: &str,
    primary: &ReleaseFeedSpec,
    fallback: Option<&ReleaseFeedSpec>,
    hints: &[String],
) -> RunnerReleaseLookupResult {
    let fetched = resolve_latest_release(primary, true).or_else(|primary_err| {
        if let Some(fb) = fallback {
            resolve_latest_release(fb, true).map_err(|_| primary_err)
        } else {
            Err(primary_err)
        }
    });

    match fetched {
        Ok(rel) => build_lookup_ok(catalog_id, name, rel, hints),
        Err(err) => RunnerReleaseLookupResult {
            catalog_id: catalog_id.to_string(),
            name: name.to_string(),
            ok: false,
            version: None,
            release_url: None,
            release_name: None,
            published_at: None,
            summary: None,
            assets: Vec::new(),
            recommended_asset: None,
            error: Some(err.message),
        },
    }
}

fn build_lookup_ok(
    catalog_id: &str,
    name: &str,
    rel: ResolvedRelease,
    hints: &[String],
) -> RunnerReleaseLookupResult {
    let ranked = filter_and_rank_runner_assets(&rel.assets, hints);
    let recommended = ranked.first().cloned();
    RunnerReleaseLookupResult {
        catalog_id: catalog_id.to_string(),
        name: name.to_string(),
        ok: true,
        version: Some(rel.version),
        release_url: rel.release_url,
        release_name: rel.release_name,
        published_at: rel.published_at,
        summary: rel.summary,
        assets: ranked,
        recommended_asset: recommended,
        error: None,
    }
}

/// Validates that a runner installation target folder NEVER touches `<game-dir>`,
/// `H:\GTA6HUST\bin\`, root protected directories, or `.disabled/`/`backups/`.
pub fn validate_runner_install_dest(paths: &LauncherPaths, dest: &Path) -> ApiResult<PathBuf> {
    let norm = normalize_path(dest);
    if norm.as_os_str().is_empty() {
        return Err(ApiError::validation("Runner install destination cannot be empty"));
    }
    paths.assert_not_inside_game_dir(&norm)?;
    if has_forbidden_runner_segment(&norm) {
        return Err(ApiError::validation(format!(
            "Refusing runner install inside protected backups/.disabled path: {}",
            norm.display()
        )));
    }

    let norm_canon = canonical_or_normalized(&norm);
    let root_canon = canonical_or_normalized(paths.root());
    // Must not overwrite Hustler's root directory itself or its protected core directories
    if norm_canon
        .to_string_lossy()
        .eq_ignore_ascii_case(&root_canon.to_string_lossy())
    {
        return Err(ApiError::validation(
            "Refusing to extract external runner directly into Hustler root directory; choose a dedicated subfolder.",
        ));
    }

    let forbidden_roots = [
        paths.bin_dir(),
        paths.root().join("source"),
        paths.legacy_backups_dir(),
        paths.root().join("data"),
        paths.root().join("data-series-s"),
    ];
    for forb in &forbidden_roots {
        let f_canon = canonical_or_normalized(forb);
        if path_starts_with_ci(&norm_canon, &f_canon) {
            return Err(ApiError::validation(format!(
                "Refusing to install external runner inside protected launcher folder: {}",
                forb.display()
            )));
        }
    }

    Ok(norm)
}

fn sanitize_slug(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
        if out.len() >= 36 {
            break;
        }
    }
    let trimmed = out.trim_matches('-');
    if trimmed.is_empty() {
        "runner".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Safely extracts a `.zip` or `.7z` runner archive into `dest_dir` via a sibling temp staging
/// folder: enforces zip-slip / symlink / reserved-name / duplicate / count / byte caps, unwraps
/// a single outer wrapper folder (unless named `bin`), and never touches `<game-dir>` or `bin/`.
pub fn extract_runner_archive_safe(
    paths: &LauncherPaths,
    archive_path: &Path,
    dest_dir: &Path,
    staging_nonce: &str,
) -> ApiResult<(usize, u64)> {
    let dest = validate_runner_install_dest(paths, dest_dir)?;
    let parent = dest.parent().ok_or_else(|| {
        ApiError::validation(format!("Invalid runner destination {}", dest.display()))
    })?;
    std::fs::create_dir_all(parent)?;

    let ext = archive_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    let temp_extract = parent.join(format!(".runner-extract-{staging_nonce}"));
    if temp_extract.exists() {
        let _ = std::fs::remove_dir_all(&temp_extract);
    }
    std::fs::create_dir_all(&temp_extract)?;

    let extract_res = match ext.as_str() {
        "zip" => extract_zip_to_dir_safe(archive_path, &temp_extract),
        "7z" => extract_7z_to_dir_safe(archive_path, &temp_extract),
        other => Err(ApiError::validation(format!(
            "Unsupported runner archive format `.{other}` (only .zip and .7z are supported)"
        ))),
    };

    let (file_count, total_bytes) = match extract_res {
        Ok(stats) => stats,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&temp_extract);
            return Err(e);
        }
    };

    if file_count == 0 {
        let _ = std::fs::remove_dir_all(&temp_extract);
        return Err(ApiError::validation(
            "Runner archive extracted 0 files",
        ));
    }

    // If archive unpacked into a single outer wrapper folder (not named `bin`), unwrap it!
    let publish_src = unwrap_single_outer_dir(&temp_extract);

    if dest.exists() {
        // Backup-safe overwrite of an existing isolated runner target (never game-dir / bin)
        let old_backup = parent.join(format!(".runner-prev-{staging_nonce}"));
        if old_backup.exists() {
            let _ = std::fs::remove_dir_all(&old_backup);
        }
        std::fs::rename(&dest, &old_backup).map_err(|e| {
            let _ = std::fs::remove_dir_all(&temp_extract);
            ApiError::io(format!(
                "Target folder {} is locked or in use: {e}",
                dest.display()
            ))
        })?;
        if let Err(e) = move_dir_into(&publish_src, &dest) {
            // Roll back previous runner folder cleanly on move failure!
            let _ = std::fs::rename(&old_backup, &dest);
            let _ = std::fs::remove_dir_all(&temp_extract);
            return Err(ApiError::io(format!(
                "Failed moving extracted runner into {}: {e}",
                dest.display()
            )));
        }
        let _ = std::fs::remove_dir_all(&old_backup);
    } else if let Err(e) = move_dir_into(&publish_src, &dest) {
        let _ = std::fs::remove_dir_all(&temp_extract);
        return Err(ApiError::io(format!(
            "Failed moving extracted runner into {}: {e}",
            dest.display()
        )));
    }

    let _ = std::fs::remove_dir_all(&temp_extract);
    Ok((file_count, total_bytes))
}

fn unwrap_single_outer_dir(temp_root: &Path) -> PathBuf {
    let Ok(rd) = std::fs::read_dir(temp_root) else {
        return temp_root.to_path_buf();
    };
    let entries: Vec<_> = rd.flatten().collect();
    if entries.len() == 1 {
        let only = &entries[0];
        if only.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            let name = only.file_name().to_string_lossy().to_ascii_lowercase();
            if name != "bin" {
                return only.path();
            }
        }
    }
    temp_root.to_path_buf()
}

fn move_dir_into(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::rename(src, dst)
}

fn extract_zip_to_dir_safe(archive_path: &Path, dest_dir: &Path) -> ApiResult<(usize, u64)> {
    let file = std::fs::File::open(archive_path)?;
    let mut arc = zip::ZipArchive::new(file)
        .map_err(|e| ApiError::validation(format!("Invalid ZIP archive: {e}")))?;

    if arc.len() > MAX_RUNNER_ARCHIVE_FILES {
        return Err(ApiError::validation(format!(
            "Runner ZIP exceeds maximum entry count ({MAX_RUNNER_ARCHIVE_FILES})"
        )));
    }

    let mut seen_lower: HashSet<String> = HashSet::new();
    let mut file_count = 0usize;
    let mut total_bytes = 0u64;
    let mut buf = vec![0u8; 64 * 1024];

    for i in 0..arc.len() {
        let mut entry = arc
            .by_index(i)
            .map_err(|e| ApiError::validation(format!("ZIP entry error: {e}")))?;
        let raw_name = entry
            .name()
            .map_err(|e| ApiError::validation(format!("Invalid ZIP entry name: {e}")))?
            .into_owned();

        if entry.is_symlink()
            || entry
                .unix_mode()
                .is_some_and(|mode| (mode & 0o170000) == 0o120000)
        {
            return Err(ApiError::validation(format!(
                "Refusing symlink inside runner ZIP: `{raw_name}`"
            )));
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
                "Blocked unsafe path inside runner ZIP (Zip-Slip / reserved name): `{raw_name}`"
            )));
        };
        if !seen_lower.insert(norm.to_ascii_lowercase()) {
            return Err(ApiError::validation(format!(
                "Duplicate/case-colliding entry in runner ZIP: `{norm}`"
            )));
        }

        let out_path = dest_dir.join(norm.replace('/', std::path::MAIN_SEPARATOR_STR));
        if let Some(parent) = out_path.parent() {
            std::fs::create_dir_all(parent)?;
        }

        let remaining = MAX_RUNNER_EXTRACTED_BYTES.saturating_sub(total_bytes);
        let entry_cap = MAX_RUNNER_SINGLE_ENTRY_BYTES.min(remaining);
        let mut out_file = std::fs::File::create(&out_path)?;
        let mut entry_bytes = 0u64;

        loop {
            let n = entry
                .read(&mut buf)
                .map_err(|e| ApiError::io(format!("Failed decompressing `{norm}`: {e}")))?;
            if n == 0 {
                break;
            }
            entry_bytes = entry_bytes.saturating_add(n as u64);
            if entry_bytes > entry_cap {
                return Err(ApiError::validation(
                    "Runner ZIP exceeded maximum extracted byte safety cap (1 GiB)",
                ));
            }
            std::io::Write::write_all(&mut out_file, &buf[..n])?;
        }

        total_bytes = total_bytes.saturating_add(entry_bytes);
        file_count += 1;
    }

    Ok((file_count, total_bytes))
}

fn extract_7z_to_dir_safe(archive_path: &Path, dest_dir: &Path) -> ApiResult<(usize, u64)> {
    let mut seen_lower: HashSet<String> = HashSet::new();
    let mut file_count = 0usize;
    let mut total_bytes = 0u64;
    let mut validation_err: Option<ApiError> = None;

    let res = sevenz_rust2::decompress_file_with_extract_fn(
        archive_path,
        dest_dir,
        |entry, reader, _| {
            if validation_err.is_some() {
                return Ok(false);
            }
            if entry.is_directory() {
                return Ok(true);
            }
            file_count += 1;
            if file_count > MAX_RUNNER_ARCHIVE_FILES {
                validation_err = Some(ApiError::validation(format!(
                    "Runner .7z exceeds maximum file count ({MAX_RUNNER_ARCHIVE_FILES})"
                )));
                return Ok(false);
            }
            let raw_name = entry.name();
            let Some(norm) = normalize_archive_relpath(raw_name) else {
                validation_err = Some(ApiError::validation(format!(
                    "Blocked unsafe path inside runner .7z (Zip-Slip / reserved name): `{raw_name}`"
                )));
                return Ok(false);
            };
            if !seen_lower.insert(norm.to_ascii_lowercase()) {
                validation_err = Some(ApiError::validation(format!(
                    "Duplicate/case-colliding entry in runner .7z: `{norm}`"
                )));
                return Ok(false);
            }

            let out_path = dest_dir.join(norm.replace('/', std::path::MAIN_SEPARATOR_STR));
            if let Some(parent) = out_path.parent() {
                if let Err(e) = std::fs::create_dir_all(parent) {
                    validation_err = Some(ApiError::io(e.to_string()));
                    return Ok(false);
                }
            }

            let remaining = MAX_RUNNER_EXTRACTED_BYTES.saturating_sub(total_bytes);
            let entry_cap = MAX_RUNNER_SINGLE_ENTRY_BYTES.min(remaining);
            let mut out_file = match std::fs::File::create(&out_path) {
                Ok(f) => f,
                Err(e) => {
                    validation_err = Some(ApiError::io(e.to_string()));
                    return Ok(false);
                }
            };
            let mut buf = [0u8; 64 * 1024];
            let mut entry_bytes = 0u64;
            loop {
                let n = match reader.read(&mut buf) {
                    Ok(n) => n,
                    Err(e) => {
                        validation_err = Some(ApiError::io(format!(
                            "Failed reading .7z entry `{norm}`: {e}"
                        )));
                        return Ok(false);
                    }
                };
                if n == 0 {
                    break;
                }
                entry_bytes = entry_bytes.saturating_add(n as u64);
                if entry_bytes > entry_cap {
                    validation_err = Some(ApiError::validation(
                        "Runner .7z exceeded maximum extracted byte safety cap (1 GiB)",
                    ));
                    return Ok(false);
                }
                if let Err(e) = std::io::Write::write_all(&mut out_file, &buf[..n]) {
                    validation_err = Some(ApiError::io(e.to_string()));
                    return Ok(false);
                }
            }
            total_bytes = total_bytes.saturating_add(entry_bytes);
            Ok(true)
        },
    );

    if let Some(err) = validation_err {
        return Err(err);
    }
    res.map_err(|e| ApiError::validation(format!("Failed extracting runner .7z: {e}")))?;
    Ok((file_count, total_bytes))
}

/// Auto-detects an extracted runner directory via `discovery::inspect_unregistered_path` (with
/// fallback to largest non-setup `.exe` at depth 0/1) and registers it into `.launcher/runners.json`
/// with `DataDirMode::RunnerLocal` and `EnvPolicy::MinimalPlusOverrides`.
pub fn register_downloaded_runner(
    ctx: &AppContext,
    dest_dir: &Path,
    display_name_hint: Option<&str>,
    version_hint: Option<&str>,
    source_url: &str,
    set_active: bool,
) -> ApiResult<RunnerRecord> {
    let dest = validate_runner_install_dest(&ctx.paths, dest_dir)?;

    let (kind, exe_path, detected_name, args, mut tags) =
        if let Some((_rec, suggested)) = inspect_unregistered_path(&ctx.paths, &dest) {
            (
                suggested.kind,
                PathBuf::from(suggested.exe_path),
                suggested.name,
                suggested.args,
                suggested.tags,
            )
        } else if let Some(fallback_exe) = find_fallback_runner_exe(&dest) {
            let bin = detect_bin_dir(&dest, &fallback_exe);
            let args = default_args_for_kind(RunnerKind::CustomExe, &dest, &bin);
            let name = dest
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| "Downloaded Runner".to_string());
            (
                RunnerKind::CustomExe,
                fallback_exe,
                name,
                args,
                vec!["custom".to_string()],
            )
        } else {
            return Err(ApiError::validation(format!(
                "Archive extracted into {}, but no runnable .exe was found inside.",
                dest.display()
            )));
        };

    let final_name = match (display_name_hint, version_hint) {
        (Some(n), Some(v)) if !n.trim().is_empty() && !v.trim().is_empty() && !n.contains(v) => {
            format!("{} ({})", n.trim(), v.trim())
        }
        (Some(n), _) if !n.trim().is_empty() => n.trim().to_string(),
        _ => detected_name,
    };

    if !tags.iter().any(|t| t == "downloaded") {
        tags.push("downloaded".to_string());
    }

    let now = Utc::now().to_rfc3339();
    let note = format!(
        "Downloaded & isolated via GTA6HUST Launcher from {source_url} (DataDirMode::RunnerLocal, MinimalPlusOverrides)."
    );

    let mut store = load_store(&ctx.paths);
    let dest_norm_low = canonical_or_normalized(&dest)
        .to_string_lossy()
        .to_ascii_lowercase();

    // Update existing custom entry if re-downloading into the same isolated directory
    let entry = if let Some(existing) = store.custom_runners.iter_mut().find(|r| {
        canonical_or_normalized(Path::new(&r.root_dir))
            .to_string_lossy()
            .to_ascii_lowercase()
            == dest_norm_low
    }) {
        existing.name = final_name;
        existing.kind = kind;
        existing.exe_path = exe_path.display().to_string();
        existing.working_dir = dest.display().to_string();
        existing.args = args;
        existing.data_dir_mode = DataDirMode::RunnerLocal;
        existing.notes = Some(note);
        existing.tags = tags;
        existing.updated_at_utc = now;
        existing.clone()
    } else {
        let id = generate_custom_runner_id(&final_name, &exe_path, &store.custom_runners);
        let new_entry = CustomRunnerEntry {
            id,
            name: final_name,
            kind,
            root_dir: dest.display().to_string(),
            exe_path: exe_path.display().to_string(),
            working_dir: dest.display().to_string(),
            args,
            env_overrides: BTreeMap::new(),
            data_dir_mode: DataDirMode::RunnerLocal,
            notes: Some(note),
            tags,
            created_at_utc: now.clone(),
            updated_at_utc: now,
        };
        store.custom_runners.push(new_entry.clone());
        new_entry
    };

    if set_active && !ctx.locks.is_game_running() {
        store.active_runner_id = entry.id.clone();
    }

    save_store(ctx, &store, "register_downloaded_runner")?;
    invalidate_cache_for_root(ctx);

    let record =
        build_custom_runner_record(&ctx.paths, &entry, store.active_runner_id == entry.id, false);
    let active_rec = current_active_record(ctx, &store);
    let spec = build_resolved_spec(ctx, &active_rec, ctx.paths.read_console_tier());
    emit_runners_changed(ctx, &store.active_runner_id, &active_rec, Some(&spec));

    Ok(record)
}

fn find_fallback_runner_exe(dir: &Path) -> Option<PathBuf> {
    let mut candidates: Vec<(u64, PathBuf)> = Vec::new();
    for search_dir in [dir.to_path_buf(), dir.join("bin")] {
        let Ok(rd) = std::fs::read_dir(&search_dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let p = entry.path();
            if !p.is_file() {
                continue;
            }
            let ext = p
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if ext != "exe" {
                continue;
            }
            let name_low = p
                .file_name()
                .map(|n| n.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            if name_low.contains("unins")
                || name_low.contains("setup")
                || name_low.contains("crash")
                || name_low == "game_scarlett_master.exe"
            {
                continue;
            }
            let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
            candidates.push((size, p));
        }
    }
    candidates.sort_by(|a, b| b.0.cmp(&a.0));
    candidates.into_iter().next().map(|(_, p)| p)
}

/// `runners:download_runner`: validates HTTPS URL & destination synchronously, then launches
/// background streaming parallel download -> SHA-256 verification -> safe extraction -> auto-registration.
pub fn handle_download_runner(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    let asset_url = params
        .get("asset_url")
        .or_else(|| params.get("url"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ApiError::validation("Missing `asset_url`"))?
        .to_string();
    validate_https_url(&asset_url)?;

    let expected_sha256 = match params
        .get("expected_sha256")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => Some(normalize_sha256_token(raw).ok_or_else(|| {
            ApiError::validation(format!(
                "Invalid expected SHA-256 `{raw}` (must be 64 hex characters)"
            ))
        })?),
        None => None,
    };

    let catalog_id = params
        .get("catalog_id")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("custom")
        .to_string();

    let display_name = params
        .get("name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string());

    let version_hint = params
        .get("version")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string());

    let asset_name = params
        .get("asset_name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| {
            asset_url
                .split('?')
                .next()
                .unwrap_or(&asset_url)
                .rsplit('/')
                .next()
                .filter(|s| !s.is_empty())
                .unwrap_or("runner.zip")
                .to_string()
        });

    let ext = Path::new(&asset_name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("zip")
        .to_ascii_lowercase();
    if ext != "zip" && ext != "7z" {
        return Err(ApiError::validation(format!(
            "Runner download asset must be a `.zip` or `.7z` archive (got `{asset_name}`)"
        )));
    }

    let slug = params
        .get("slug")
        .and_then(|v| v.as_str())
        .map(sanitize_slug)
        .unwrap_or_else(|| {
            sanitize_slug(
                display_name
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .unwrap_or(&catalog_id),
            )
        });

    let raw_dest = match params
        .get("install_dir")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(custom_dir) => PathBuf::from(custom_dir),
        None => ctx.paths.downloaded_runners_dir().join(&slug),
    };
    let dest_dir = validate_runner_install_dest(&ctx.paths, &raw_dest)?;

    let set_active = params
        .get("set_active")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    let prefs = load_prefs(&ctx.paths);
    let max_threads_override = params
        .get("max_threads")
        .and_then(|v| v.as_u64())
        .map(|n| (n as usize).clamp(1, MAX_NET_THREADS))
        .or_else(|| prefs.download_threads_override.map(|n| n as usize));

    let profile = SystemNetProfile::detect();
    let mgr = DownloadManager::global();
    let download_id = mgr.next_download_id("runner");
    let cancel_flag = mgr.register(&download_id);
    let archive_dest = ctx
        .paths
        .downloads_cache_dir()
        .join(format!("{download_id}.{ext}"));

    let label = display_name
        .clone()
        .unwrap_or_else(|| format!("Runner: {slug}"));

    let bg_ctx = ctx.clone();
    let dl_id_bg = download_id.clone();
    let target_id_bg = catalog_id.clone();
    let label_bg = label.clone();
    let dest_dir_bg = dest_dir.clone();
    let url_bg = asset_url.clone();

    std::thread::Builder::new()
        .name(format!("runner-dl-{slug}"))
        .spawn(move || {
            run_runner_download_job(
                bg_ctx,
                dl_id_bg,
                target_id_bg,
                label_bg,
                url_bg,
                archive_dest,
                dest_dir_bg,
                expected_sha256,
                display_name,
                version_hint,
                set_active,
                max_threads_override,
                cancel_flag,
            );
        })
        .map_err(|e| {
            mgr.unregister(&download_id);
            ApiError::io(format!("Failed spawning runner download thread: {e}"))
        })?;

    Ok(json!({
        "download_id": download_id,
        "catalog_id": catalog_id,
        "label": label,
        "dest_dir": dest_dir.display().to_string(),
        "system_profile": profile,
    }))
}

#[allow(clippy::too_many_arguments)]
fn run_runner_download_job(
    ctx: AppContext,
    download_id: String,
    target_id: String,
    label: String,
    asset_url: String,
    archive_dest: PathBuf,
    dest_dir: PathBuf,
    expected_sha256: Option<String>,
    display_name: Option<String>,
    version_hint: Option<String>,
    set_active: bool,
    max_threads_override: Option<usize>,
    cancel_flag: Arc<std::sync::atomic::AtomicBool>,
) {
    let req = DownloadRequest {
        download_id: download_id.clone(),
        kind: DownloadKind::Runner,
        target_id: target_id.clone(),
        label: label.clone(),
        url: asset_url.clone(),
        dest_path: archive_dest.clone(),
        expected_sha256,
        max_bytes: MAX_ARCHIVE_DOWNLOAD_BYTES,
        max_threads_override,
        emit_terminal_event: false,
    };

    let outcome = match download_file_streaming(&req, Arc::clone(&cancel_flag), &ctx.emitter) {
        Ok(o) => o,
        Err(_) => {
            // `download_file_streaming` already emitted terminal cancelled/error event & deleted .part
            let _ = std::fs::remove_file(&archive_dest);
            DownloadManager::global().unregister(&download_id);
            return;
        }
    };

    if cancel_flag.load(Ordering::Relaxed) {
        let _ = std::fs::remove_file(&archive_dest);
        emit_runner_terminal_err(&ctx, &download_id, &target_id, &label, true, None);
        DownloadManager::global().unregister(&download_id);
        return;
    }

    emit_download_event(
        &ctx.emitter,
        &DownloadProgressEvent {
            download_id: download_id.clone(),
            kind: DownloadKind::Runner,
            target_id: target_id.clone(),
            label: label.clone(),
            stage: "extracting".to_string(),
            bytes_downloaded: outcome.bytes_downloaded,
            total_bytes: outcome.bytes_downloaded,
            speed_bps: 0,
            active_threads: 0,
            percent: 99.2,
            done: false,
            ok: false,
            cancelled: false,
            error: None,
            result: None,
        },
    );

    let extract_res =
        extract_runner_archive_safe(&ctx.paths, &archive_dest, &dest_dir, &download_id);
    // Clean up cached archive after extraction attempt
    let _ = std::fs::remove_file(&archive_dest);

    let (files_extracted, extracted_bytes) = match extract_res {
        Ok(stats) => stats,
        Err(err) => {
            emit_runner_terminal_err(
                &ctx,
                &download_id,
                &target_id,
                &label,
                false,
                Some(err.message),
            );
            DownloadManager::global().unregister(&download_id);
            return;
        }
    };

    emit_download_event(
        &ctx.emitter,
        &DownloadProgressEvent {
            download_id: download_id.clone(),
            kind: DownloadKind::Runner,
            target_id: target_id.clone(),
            label: label.clone(),
            stage: "registering".to_string(),
            bytes_downloaded: outcome.bytes_downloaded,
            total_bytes: outcome.bytes_downloaded,
            speed_bps: 0,
            active_threads: 0,
            percent: 99.6,
            done: false,
            ok: false,
            cancelled: false,
            error: None,
            result: None,
        },
    );

    match register_downloaded_runner(
        &ctx,
        &dest_dir,
        display_name.as_deref(),
        version_hint.as_deref(),
        &asset_url,
        set_active,
    ) {
        Ok(record) => {
            emit_download_event(
                &ctx.emitter,
                &DownloadProgressEvent {
                    download_id: download_id.clone(),
                    kind: DownloadKind::Runner,
                    target_id: target_id.clone(),
                    label: label.clone(),
                    stage: "done".to_string(),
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
                        "runner": record,
                        "dest_dir": dest_dir.display().to_string(),
                        "sha256": outcome.sha256,
                        "verified_expected_sha256": outcome.verified_expected_sha256,
                        "files_extracted": files_extracted,
                        "extracted_bytes": extracted_bytes,
                        "threads_used": outcome.threads_used,
                        "used_parallel_ranges": outcome.used_parallel_ranges,
                    })),
                },
            );
        }
        Err(err) => {
            emit_runner_terminal_err(
                &ctx,
                &download_id,
                &target_id,
                &label,
                false,
                Some(err.message),
            );
        }
    }

    DownloadManager::global().unregister(&download_id);
}

fn emit_runner_terminal_err(
    ctx: &AppContext,
    download_id: &str,
    target_id: &str,
    label: &str,
    cancelled: bool,
    error: Option<String>,
) {
    emit_download_event(
        &ctx.emitter,
        &DownloadProgressEvent {
            download_id: download_id.to_string(),
            kind: DownloadKind::Runner,
            target_id: target_id.to_string(),
            label: label.to_string(),
            stage: if cancelled { "cancelled" } else { "error" }.to_string(),
            bytes_downloaded: 0,
            total_bytes: 0,
            speed_bps: 0,
            active_threads: 0,
            percent: 0.0,
            done: true,
            ok: false,
            cancelled,
            error,
            result: None,
        },
    );
}

/// `runners:cancel_download`: instantly signals cancellation across all worker threads.
pub fn handle_cancel_download(params: Value) -> ApiResult<Value> {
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

/// `runners:set_download_threads`: saves `None` (Auto system-sized) or `Some(1..=8)` in prefs.
pub fn handle_set_download_threads(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    let override_val = match params.get("threads") {
        None | Some(Value::Null) => None,
        Some(v) => {
            let n = v
                .as_u64()
                .ok_or_else(|| ApiError::validation("`threads` must be null (Auto) or 1..=8"))?;
            if !(1..=(MAX_NET_THREADS as u64)).contains(&n) {
                return Err(ApiError::validation(format!(
                    "`threads` must be between 1 and {MAX_NET_THREADS}"
                )));
            }
            Some(n as u32)
        }
    };
    let mut prefs = load_prefs(&ctx.paths);
    prefs.download_threads_override = override_val;
    save_prefs(ctx, &prefs)?;
    Ok(json!({
        "threads_override": override_val,
        "system_profile": SystemNetProfile::detect(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::TempDir;

    fn make_zip_bytes(entries: &[(&str, &[u8], Option<u32>)]) -> Vec<u8> {
        let mut cursor = std::io::Cursor::new(Vec::new());
        {
            let mut zw = zip::ZipWriter::new(&mut cursor);
            for (name, data, unix_mode) in entries {
                let mut opts = zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Stored);
                if let Some(m) = unix_mode {
                    opts = opts.unix_permissions(*m);
                }
                zw.start_file(*name, opts).unwrap();
                zw.write_all(data).unwrap();
            }
            zw.finish().unwrap();
        }
        cursor.into_inner()
    }

    #[test]
    fn custom_source_parser_handles_github_forgejo_direct_and_rejects_ssrf() {
        match parse_custom_runner_source("recompdev/tequila", false).unwrap() {
            CustomParsedSource::Feed {
                feed: ReleaseFeedSpec::Github { repo, .. },
                ..
            } => assert_eq!(repo, "recompdev/tequila"),
            other => panic!("expected GitHub feed, got {other:?}"),
        }

        match parse_custom_runner_source("https://git.gtahub.st/whwin/vodka", false).unwrap() {
            CustomParsedSource::Feed {
                feed: ReleaseFeedSpec::Forgejo { api_base, repo, .. },
                ..
            } => {
                assert_eq!(api_base, "https://git.gtahub.st");
                assert_eq!(repo, "whwin/vodka");
            }
            other => panic!("expected Forgejo feed, got {other:?}"),
        }

        match parse_custom_runner_source(
            "https://github.com/recompdev/tequila/releases/download/v0.7.1/tequila-win64.zip",
            false,
        )
        .unwrap()
        {
            CustomParsedSource::DirectArchive { asset_name, .. } => {
                assert_eq!(asset_name, "tequila-win64.zip");
            }
            other => panic!("expected DirectArchive, got {other:?}"),
        }

        // Reject HTTP, SSRF localhost/private IP, and non-443 ports
        assert!(parse_custom_runner_source("http://example.com/runner.zip", false).is_err());
        assert!(parse_custom_runner_source("https://127.0.0.1/runner.zip", false).is_err());
        assert!(parse_custom_runner_source("https://localhost/owner/repo", false).is_err());
        assert!(parse_custom_runner_source("https://git.gtahub.st:8443/whwin/vodka", false).is_err());
    }

    #[test]
    fn safe_extractor_blocks_zip_slip_symlinks_reserved_names_and_game_dir() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("GTA6HUST");
        let game = tmp.path().join("GrandTheftAutoVI");
        std::fs::create_dir_all(root.join("bin")).unwrap();
        std::fs::create_dir_all(&game).unwrap();
        std::fs::write(root.join("game-dir.txt"), format!("{}\r\n", game.display())).unwrap();
        let paths = LauncherPaths::new(root.clone(), None);

        // 1. Zip-Slip (`../../evil.exe`) MUST be rejected
        let slip_zip = tmp.path().join("slip.zip");
        std::fs::write(&slip_zip, make_zip_bytes(&[("../../evil.exe", b"bad", None)])).unwrap();
        let dest = paths.downloaded_runners_dir().join("slip-test");
        assert!(extract_runner_archive_safe(&paths, &slip_zip, &dest, "t1").is_err());
        assert!(!dest.exists());

        // 2. Real ZIP symlink MUST be rejected
        let sym_zip = tmp.path().join("sym.zip");
        {
            let mut cursor = std::io::Cursor::new(Vec::new());
            {
                let mut zw = zip::ZipWriter::new(&mut cursor);
                let opts = zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Stored);
                zw.add_symlink("vodka.exe", "/etc/passwd", opts).unwrap();
                zw.finish().unwrap();
            }
            std::fs::write(&sym_zip, cursor.into_inner()).unwrap();
        }
        assert!(extract_runner_archive_safe(&paths, &sym_zip, &dest, "t2").is_err());

        // 3. Windows reserved device name (`CON.txt` / `NUL`) MUST be rejected
        let res_zip = tmp.path().join("reserved.zip");
        std::fs::write(&res_zip, make_zip_bytes(&[("CON.txt", b"bad", None)])).unwrap();
        assert!(extract_runner_archive_safe(&paths, &res_zip, &dest, "t3").is_err());

        // 4. Destination inside `<game-dir>` OR `bin/` MUST be rejected
        let good_zip = tmp.path().join("good.zip");
        std::fs::write(
            &good_zip,
            make_zip_bytes(&[
                ("vodka-v0.9.2/vodka.exe", b"MZ-mock-vodka", None),
                ("vodka-v0.9.2/README.md", b"# VODKA", None),
            ]),
        )
        .unwrap();
        assert!(extract_runner_archive_safe(&paths, &good_zip, &game.join("vodka"), "t4").is_err());
        assert!(extract_runner_archive_safe(&paths, &good_zip, &root.join("bin").join("vodka"), "t5").is_err());

        // 5. Valid isolated destination under `.launcher/runners/vodka/` unwraps outer dir & auto-registers!
        let ctx = AppContext::new_for_test(root.clone());
        let ok_dest = ctx.paths.downloaded_runners_dir().join("vodka");
        let (count, _bytes) =
            extract_runner_archive_safe(&ctx.paths, &good_zip, &ok_dest, "t6").unwrap();
        assert_eq!(count, 2);
        assert!(ok_dest.join("vodka.exe").is_file());

        let reg = register_downloaded_runner(
            &ctx,
            &ok_dest,
            Some("VODKA"),
            Some("v0.9.2"),
            "https://git.gtahub.st/whwin/vodka",
            false,
        )
        .unwrap();
        assert_eq!(reg.kind, RunnerKind::Vodka);
        assert_eq!(reg.data_dir_mode, DataDirMode::RunnerLocal);
        assert!(reg.tags.iter().any(|t| t == "downloaded"));
        assert!(ctx.paths.runners_json().is_file());
    }
}
