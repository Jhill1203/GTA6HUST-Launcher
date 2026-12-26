use crate::core::http_client::{
    DEFAULT_MAX_BYTES, DEFAULT_TIMEOUT_MS, DOWNLOAD_TIMEOUT_MS, MAX_ARCHIVE_DOWNLOAD_BYTES,
    https_get_bytes, https_probe_download, https_stream_range, is_newer_semver, validate_https_url,
};
use crate::ipc::protocol::{ApiError, ApiResult, EventEmitter};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
#[cfg(unix)]
use std::os::unix::fs::FileExt as UnixFileExt;
#[cfg(windows)]
use std::os::windows::ffi::OsStrExt;
#[cfg(windows)]
use std::os::windows::fs::FileExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};
#[cfg(windows)]
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
#[cfg(windows)]
use windows_sys::Win32::Storage::FileSystem::{
    MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
};

/// Files smaller than 4 MiB stream cleanly on 1 thread to avoid extra TLS handshakes.
pub const PARALLEL_RANGE_MIN_BYTES: u64 = 4 * 1024 * 1024;
/// Minimum byte slice per parallel range worker (2 MiB).
pub const MIN_RANGE_CHUNK_BYTES: u64 = 2 * 1024 * 1024;
/// Hard ceiling on concurrent download/probe threads to respect remote hosts & OS sockets.
pub const MAX_NET_THREADS: usize = 8;
/// Throttled UI progress event cadence (only active while a download is running — 0% idle CPU).
pub const PROGRESS_TICK_MS: u64 = 75;
/// Hard cap for sidecar `SHA256SUMS.txt` / `.sha256` downloads.
const MAX_CHECKSUM_FILE_BYTES: usize = 256 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemNetProfile {
    pub logical_cpus: usize,
    pub total_ram_mb: u64,
    pub avail_ram_mb: u64,
    pub recommended_range_threads: usize,
    pub recommended_batch_threads: usize,
    pub reason: String,
}

impl SystemNetProfile {
    /// Inspects live host logical CPUs (`available_parallelism`) and physical memory
    /// (`GlobalMemoryStatusEx`) to choose safe multi-threaded download & batch concurrency.
    pub fn detect() -> Self {
        let logical_cpus = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            .max(1);
        let (total_ram_mb, avail_ram_mb) = query_windows_memory_mb();
        Self::from_hardware(logical_cpus, total_ram_mb, avail_ram_mb)
    }

    pub fn from_hardware(logical_cpus: usize, total_ram_mb: u64, avail_ram_mb: u64) -> Self {
        let cpus = logical_cpus.max(1);
        let recommended_range_threads = compute_optimal_threads(cpus, avail_ram_mb, None);
        let recommended_batch_threads = compute_batch_threads(cpus, avail_ram_mb, MAX_NET_THREADS);
        let avail_gb = (avail_ram_mb as f64) / 1024.0;
        let reason = format!(
            "{cpus} CPUs, {avail_gb:.1} GB free RAM -> {recommended_range_threads} range / {recommended_batch_threads} batch threads"
        );
        Self {
            logical_cpus: cpus,
            total_ram_mb,
            avail_ram_mb,
            recommended_range_threads,
            recommended_batch_threads,
            reason,
        }
    }
}

#[cfg(windows)]
fn query_windows_memory_mb() -> (u64, u64) {
    let mut status = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    let ok = unsafe { GlobalMemoryStatusEx(&mut status).is_ok() };
    if ok && status.ullTotalPhys > 0 {
        let total_mb = status.ullTotalPhys / (1024 * 1024);
        let avail_mb = status.ullAvailPhys / (1024 * 1024);
        (total_mb, avail_mb)
    } else {
        // Conservative fallback if Win32 memory query fails
        (8192, 4096)
    }
}

#[cfg(not(windows))]
fn query_windows_memory_mb() -> (u64, u64) {
    if let Ok(text) = std::fs::read_to_string("/proc/meminfo") {
        let mut total_kb = 0u64;
        let mut avail_kb = 0u64;
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix("MemTotal:") {
                total_kb = rest
                    .split_whitespace()
                    .next()
                    .and_then(|s| s.parse::<u64>().ok())
                    .unwrap_or(0);
            } else if let Some(rest) = line.strip_prefix("MemAvailable:") {
                avail_kb = rest
                    .split_whitespace()
                    .next()
                    .and_then(|s| s.parse::<u64>().ok())
                    .unwrap_or(0);
            }
        }
        if total_kb > 0 {
            return (total_kb / 1024, (avail_kb / 1024).max(512));
        }
    }
    (8192, 4096)
}

/// Dynamically computes the optimal worker thread count from host logical CPUs, available RAM,
/// and optional target file size:
/// - `<= 4` CPUs or `< 2 GB` free RAM -> `2` threads
/// - `5..=8` CPUs or `< 4 GB` free RAM -> `4` threads
/// - `9..=16` CPUs or `< 8 GB` free RAM -> `6` threads
/// - `17+` CPUs with `>= 8 GB` free RAM -> `8` threads
/// - Tiny files (`< 4 MiB`) always cap to `1` thread; larger files cap by `file_bytes / 2 MiB`.
pub fn compute_optimal_threads(
    cpus: usize,
    avail_ram_mb: u64,
    file_bytes: Option<u64>,
) -> usize {
    let cpu_tier = if cpus <= 4 {
        2
    } else if cpus <= 8 {
        4
    } else if cpus <= 16 {
        6
    } else {
        MAX_NET_THREADS
    };

    let ram_tier = if avail_ram_mb < 2048 {
        2
    } else if avail_ram_mb < 4096 {
        4
    } else if avail_ram_mb < 8192 {
        6
    } else {
        MAX_NET_THREADS
    };

    let hw = cpu_tier.min(ram_tier).clamp(1, MAX_NET_THREADS);

    match file_bytes {
        Some(bytes) if bytes < PARALLEL_RANGE_MIN_BYTES => 1,
        Some(bytes) => {
            let by_size = (bytes / MIN_RANGE_CHUNK_BYTES) as usize;
            hw.min(by_size).clamp(1, MAX_NET_THREADS)
        }
        None => hw,
    }
}

/// Computes bounded worker count for concurrent API batch checks (`mods:check_updates`,
/// `runners:fetch_releases`), honoring system hardware and capping at `job_count`.
pub fn compute_batch_threads(cpus: usize, avail_ram_mb: u64, job_count: usize) -> usize {
    if job_count <= 1 {
        return 1;
    }
    let hw = compute_optimal_threads(cpus, avail_ram_mb, None);
    hw.min(job_count).clamp(1, MAX_NET_THREADS)
}

/// Computes the effective thread count applying an optional manual override (`1..=8`)
/// while still respecting file size caps so tiny files are never over-split.
pub fn resolve_effective_range_threads(
    profile: &SystemNetProfile,
    override_threads: Option<usize>,
    file_bytes: Option<u64>,
) -> usize {
    let auto = compute_optimal_threads(profile.logical_cpus, profile.avail_ram_mb, file_bytes);
    match override_threads {
        Some(req) => {
            let clamped = req.clamp(1, MAX_NET_THREADS);
            match file_bytes {
                Some(bytes) if bytes < PARALLEL_RANGE_MIN_BYTES => 1,
                Some(bytes) => {
                    let by_size = (bytes / MIN_RANGE_CHUNK_BYTES) as usize;
                    clamped.min(by_size).clamp(1, MAX_NET_THREADS)
                }
                None => clamped,
            }
        }
        None => auto,
    }
}

/// Bounded multi-threaded batch executor preserving exact input order.
/// Uses `std::thread::scope` + lock-free atomic work claiming so zero threads leak
/// and concurrency never exceeds `max_threads.clamp(1, MAX_NET_THREADS)`.
pub fn check_many_concurrent<T, R, F>(items: Vec<T>, max_threads: usize, worker: F) -> Vec<R>
where
    T: Send + Sync,
    R: Send,
    F: Fn(&T) -> R + Send + Sync,
{
    let total = items.len();
    if total == 0 {
        return Vec::new();
    }
    let threads = max_threads.clamp(1, MAX_NET_THREADS).min(total);
    if threads == 1 {
        return items.iter().map(&worker).collect();
    }

    let next_idx = AtomicUsize::new(0);
    let slots: Vec<Mutex<Option<R>>> = (0..total).map(|_| Mutex::new(None)).collect();

    std::thread::scope(|scope| {
        for _ in 0..threads {
            let items_ref = &items;
            let next_ref = &next_idx;
            let slots_ref = &slots;
            let worker_ref = &worker;
            scope.spawn(move || loop {
                let idx = next_ref.fetch_add(1, Ordering::Relaxed);
                if idx >= total {
                    break;
                }
                let result = worker_ref(&items_ref[idx]);
                if let Ok(mut guard) = slots_ref[idx].lock() {
                    *guard = Some(result);
                }
            });
        }
    });

    slots
        .into_iter()
        .filter_map(|m| m.into_inner().ok().flatten())
        .collect()
}

// ── Unified Release & Checksum Resolver ─────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReleaseAsset {
    pub name: String,
    pub download_url: String,
    pub size_bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    #[serde(default)]
    pub is_checksum_file: bool,
    #[serde(default)]
    pub is_archive: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolvedRelease {
    pub version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default)]
    pub prerelease: bool,
    #[serde(default)]
    pub assets: Vec<ReleaseAsset>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReleaseFeedSpec {
    Github {
        repo: String,
        #[serde(default)]
        include_prereleases: bool,
    },
    Forgejo {
        api_base: String,
        repo: String,
        #[serde(default)]
        include_prereleases: bool,
    },
    JsonManifest {
        url: String,
    },
}

/// Fetches the latest release (including parsed downloadable assets and optional
/// sidecar `SHA256SUMS.txt` / `<asset>.sha256` digests) from GitHub, Forgejo/Gitea/Codefloe,
/// or a custom HTTPS JSON manifest.
pub fn resolve_latest_release(
    spec: &ReleaseFeedSpec,
    resolve_sidecar_checksums: bool,
) -> ApiResult<ResolvedRelease> {
    let mut release = match spec {
        ReleaseFeedSpec::Github {
            repo,
            include_prereleases,
        } => {
            let headers = [
                ("Accept", "application/vnd.github+json"),
                ("X-GitHub-Api-Version", "2022-11-28"),
            ];
            let url = if *include_prereleases {
                format!("https://api.github.com/repos/{repo}/releases?per_page=15")
            } else {
                format!("https://api.github.com/repos/{repo}/releases/latest")
            };
            let resp = https_get_bytes(&url, &headers, DEFAULT_MAX_BYTES, DEFAULT_TIMEOUT_MS)?;
            if resp.status == 404 && !*include_prereleases {
                let list_url = format!("https://api.github.com/repos/{repo}/releases?per_page=10");
                let resp2 =
                    https_get_bytes(&list_url, &headers, DEFAULT_MAX_BYTES, DEFAULT_TIMEOUT_MS)?;
                ensure_status_ok(resp2.status, &list_url)?;
                parse_release_json(&resp2.body, true)?
            } else {
                ensure_status_ok(resp.status, &url)?;
                parse_release_json(&resp.body, *include_prereleases)?
            }
        }
        ReleaseFeedSpec::Forgejo {
            api_base,
            repo,
            include_prereleases,
        } => {
            let base = api_base.trim().trim_end_matches('/');
            validate_https_url(base)?;
            let url = format!("{base}/api/v1/repos/{repo}/releases?limit=15");
            let resp = https_get_bytes(
                &url,
                &[("Accept", "application/json")],
                DEFAULT_MAX_BYTES,
                DEFAULT_TIMEOUT_MS,
            )?;
            ensure_status_ok(resp.status, &url)?;
            parse_release_json(&resp.body, *include_prereleases)?
        }
        ReleaseFeedSpec::JsonManifest { url } => {
            validate_https_url(url)?;
            let resp = https_get_bytes(
                url,
                &[("Accept", "application/json")],
                DEFAULT_MAX_BYTES,
                DEFAULT_TIMEOUT_MS,
            )?;
            ensure_status_ok(resp.status, url)?;
            parse_release_json(&resp.body, true)?
        }
    };

    if resolve_sidecar_checksums {
        populate_sidecar_sha256(&mut release);
    }

    Ok(release)
}

fn ensure_status_ok(status: u16, url: &str) -> ApiResult<()> {
    if (200..300).contains(&status) {
        return Ok(());
    }
    if status == 403 {
        return Err(ApiError::io(format!(
            "HTTP 403 (rate-limited or forbidden) from {url}"
        )));
    }
    if status == 451 {
        return Err(ApiError::io(format!(
            "HTTP 451 (unavailable for legal reasons) from {url}"
        )));
    }
    Err(ApiError::io(format!("HTTP {status} from {url}")))
}

/// Parses GitHub, Forgejo/Gitea/Codefloe, or custom JSON release payload into `ResolvedRelease`.
pub fn parse_release_json(body: &[u8], include_prereleases: bool) -> ApiResult<ResolvedRelease> {
    let val: Value = serde_json::from_slice(body)
        .map_err(|e| ApiError::validation(format!("Invalid release JSON payload: {e}")))?;
    if let Some(arr) = val.as_array() {
        let mut best: Option<ResolvedRelease> = None;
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
        return parse_release_object(&val).ok_or_else(|| {
            ApiError::validation("Release JSON object missing `tag_name` or `version`")
        });
    }
    Err(ApiError::validation("Unexpected release JSON structure"))
}

fn parse_release_object(obj: &Value) -> Option<ResolvedRelease> {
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
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| validate_https_url(s).is_ok());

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

    let prerelease = obj
        .get("prerelease")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    let mut assets = Vec::new();
    if let Some(arr) = obj.get("assets").and_then(|v| v.as_array()) {
        for a in arr {
            let Some(name) = a.get("name").and_then(|v| v.as_str()).map(str::trim) else {
                continue;
            };
            let Some(dl) = a
                .get("browser_download_url")
                .or_else(|| a.get("download_url"))
                .or_else(|| a.get("url"))
                .and_then(|v| v.as_str())
                .map(str::trim)
            else {
                continue;
            };
            if name.is_empty() || validate_https_url(dl).is_err() {
                continue;
            }
            let size_bytes = a.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
            // GitHub's native release asset digest field (`"sha256:<64hex>"`) or explicit `sha256`
            let sha256 = a
                .get("digest")
                .or_else(|| a.get("sha256"))
                .and_then(|v| v.as_str())
                .and_then(normalize_sha256_token);
            let low = name.to_ascii_lowercase();
            let is_checksum_file = is_checksum_filename(&low);
            let is_archive = is_supported_archive_filename(&low);
            assets.push(ReleaseAsset {
                name: name.to_string(),
                download_url: dl.to_string(),
                size_bytes,
                sha256,
                is_checksum_file,
                is_archive,
            });
        }
    }

    // Custom JSON manifests may provide a top-level `download_url` + optional `sha256`
    if assets.is_empty() {
        if let Some(dl) = obj
            .get("download_url")
            .or_else(|| obj.get("asset_url"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| validate_https_url(s).is_ok())
        {
            let name = obj
                .get("asset_name")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string())
                .unwrap_or_else(|| {
                    dl.rsplit('/')
                        .next()
                        .unwrap_or("download.zip")
                        .split('?')
                        .next()
                        .unwrap_or("download.zip")
                        .to_string()
                });
            let low = name.to_ascii_lowercase();
            let sha256 = obj
                .get("sha256")
                .and_then(|v| v.as_str())
                .and_then(normalize_sha256_token);
            let size_bytes = obj.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
            assets.push(ReleaseAsset {
                name,
                download_url: dl.to_string(),
                size_bytes,
                sha256,
                is_checksum_file: false,
                is_archive: is_supported_archive_filename(&low),
            });
        }
    }

    Some(ResolvedRelease {
        version: tag,
        release_url,
        release_name,
        published_at,
        summary,
        prerelease,
        assets,
    })
}

fn is_checksum_filename(low: &str) -> bool {
    low == "sha256sums.txt"
        || low == "sha256sums"
        || low == "checksums.txt"
        || low.ends_with(".sha256")
        || low.ends_with(".sha256.txt")
        || low.ends_with(".sha256sum")
}

fn is_supported_archive_filename(low: &str) -> bool {
    low.ends_with(".zip") || low.ends_with(".7z") || low.ends_with(".vmod")
}

/// Normalizes an optional SHA-256 string (accepting `"sha256:<64hex>"` or raw 64 hex chars).
pub fn normalize_sha256_token(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let hex_part = trimmed
        .strip_prefix("sha256:")
        .or_else(|| trimmed.strip_prefix("SHA256:"))
        .unwrap_or(trimmed)
        .trim();
    if hex_part.len() == 64 && hex_part.chars().all(|c| c.is_ascii_hexdigit()) {
        Some(hex_part.to_ascii_lowercase())
    } else {
        None
    }
}

/// Parses a `SHA256SUMS.txt` or `<asset>.sha256` file and looks up the expected SHA-256 hex digest
/// for `target_asset_name`. Supports GNU coreutils (`<hash>  <file>`, `<hash> *<file>`),
/// BSD (`SHA256 (<file>) = <hash>`), PowerShell/single-hash `.sha256` files, and `file: hash`.
pub fn parse_sha256sums_for_asset(text: &str, target_asset_name: &str) -> Option<String> {
    let target_low = target_asset_name.trim().to_ascii_lowercase();
    let mut single_line_hashes: Vec<String> = Vec::new();

    for raw_line in text.lines() {
        let line = raw_line.trim().trim_start_matches('\u{feff}');
        if line.is_empty() || line.starts_with('#') {
            continue;
        }

        // Format 1: BSD style `SHA256 (filename.zip) = <64hex>`
        if let Some(rest) = line
            .strip_prefix("SHA256 (")
            .or_else(|| line.strip_prefix("sha256 ("))
        {
            if let Some((fname, right)) = rest.split_once(") =") {
                if let Some(hash) = normalize_sha256_token(right) {
                    let clean_name = fname
                        .trim()
                        .rsplit(['/', '\\'])
                        .next()
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    if clean_name == target_low {
                        return Some(hash);
                    }
                }
            }
            continue;
        }

        // Format 2: GNU coreutils `<64hex>  [*|./]filename.zip` or bare `<64hex>`
        let mut parts = line.split_whitespace();
        let Some(first) = parts.next() else {
            continue;
        };
        if let Some(hash) = normalize_sha256_token(first) {
            if let Some(rest_name) = parts.next() {
                let clean = rest_name
                    .trim_start_matches('*')
                    .trim_start_matches("./")
                    .trim_start_matches(".\\")
                    .rsplit(['/', '\\'])
                    .next()
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if clean == target_low {
                    return Some(hash);
                }
            } else {
                single_line_hashes.push(hash);
            }
            continue;
        }

        // Format 3: `filename.zip: <64hex>` or `filename.zip <64hex>`
        if let Some(second) = parts.next() {
            if let Some(hash) = normalize_sha256_token(second) {
                let clean = first
                    .trim_end_matches(':')
                    .rsplit(['/', '\\'])
                    .next()
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if clean == target_low {
                    return Some(hash);
                }
            }
        }
    }

    // If the sidecar file contained ONLY a single bare 64-hex hash (common for `<asset>.sha256`)
    if single_line_hashes.len() == 1 {
        return single_line_hashes.into_iter().next();
    }
    None
}

/// Fetches any `SHA256SUMS.txt` or per-asset `<name>.sha256` sidecars in a release (strictly
/// capped at 256 KiB, HTTPS-only) to attach verified SHA-256 digests to archive assets.
pub fn populate_sidecar_sha256(release: &mut ResolvedRelease) {
    let checksum_assets: Vec<(String, String)> = release
        .assets
        .iter()
        .filter(|a| a.is_checksum_file)
        .map(|a| (a.name.clone(), a.download_url.clone()))
        .collect();

    if checksum_assets.is_empty() {
        return;
    }

    // First fetch multi-file checksum manifests (`SHA256SUMS.txt` / `checksums.txt`)
    let mut multi_texts: Vec<String> = Vec::new();
    for (cname, url) in &checksum_assets {
        let low = cname.to_ascii_lowercase();
        if low.contains("sha256sums") || low.contains("checksums") {
            if let Ok(resp) = https_get_bytes(
                url,
                &[("Accept", "text/plain")],
                MAX_CHECKSUM_FILE_BYTES,
                DEFAULT_TIMEOUT_MS,
            ) {
                if (200..300).contains(&resp.status) {
                    multi_texts.push(String::from_utf8_lossy(&resp.body).into_owned());
                }
            }
        }
    }

    for asset in &mut release.assets {
        if asset.is_checksum_file || asset.sha256.is_some() {
            continue;
        }
        // Check multi-file SHA256SUMS first
        for text in &multi_texts {
            if let Some(hash) = parse_sha256sums_for_asset(text, &asset.name) {
                asset.sha256 = Some(hash);
                break;
            }
        }
        if asset.sha256.is_some() {
            continue;
        }
        // Check matching per-asset `<asset.name>.sha256` sidecar
        let want1 = format!("{}.sha256", asset.name).to_ascii_lowercase();
        let want2 = format!("{}.sha256.txt", asset.name).to_ascii_lowercase();
        if let Some((_, url)) = checksum_assets.iter().find(|(n, _)| {
            let l = n.to_ascii_lowercase();
            l == want1 || l == want2
        }) {
            if let Ok(resp) = https_get_bytes(
                url,
                &[("Accept", "text/plain")],
                MAX_CHECKSUM_FILE_BYTES,
                DEFAULT_TIMEOUT_MS,
            ) {
                if (200..300).contains(&resp.status) {
                    let text = String::from_utf8_lossy(&resp.body);
                    if let Some(hash) = parse_sha256sums_for_asset(&text, &asset.name) {
                        asset.sha256 = Some(hash);
                    }
                }
            }
        }
    }
}

fn first_meaningful_line(raw: &str) -> Option<String> {
    for line in raw.lines() {
        let clean = line
            .trim()
            .trim_start_matches(['#', '*', '-', '>', ' '])
            .trim();
        if clean.len() >= 6 && !clean.starts_with("http") && !clean.starts_with("![") {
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

// ── Streaming Parallel Multi-Range Download Engine & DownloadManager ────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DownloadKind {
    Runner,
    Mod,
    Launcher,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadProgressEvent {
    pub download_id: String,
    pub kind: DownloadKind,
    pub target_id: String,
    pub label: String,
    pub stage: String,
    pub bytes_downloaded: u64,
    pub total_bytes: u64,
    pub speed_bps: u64,
    pub active_threads: usize,
    pub percent: f32,
    pub done: bool,
    pub ok: bool,
    pub cancelled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
}

#[derive(Debug, Clone)]
pub struct DownloadRequest {
    pub download_id: String,
    pub kind: DownloadKind,
    pub target_id: String,
    pub label: String,
    pub url: String,
    pub dest_path: PathBuf,
    pub expected_sha256: Option<String>,
    pub max_bytes: u64,
    pub max_threads_override: Option<usize>,
    /// If `false`, caller handles final `done: true` event (e.g. after extraction/registration).
    pub emit_terminal_event: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadOutcome {
    pub path: PathBuf,
    pub bytes_downloaded: u64,
    pub sha256: String,
    pub verified_expected_sha256: bool,
    pub used_parallel_ranges: bool,
    pub threads_used: usize,
}

/// Global process-wide manager tracking active streaming downloads for instant cancellation.
pub struct DownloadManager {
    active: Mutex<HashMap<String, Arc<AtomicBool>>>,
    seq: AtomicU64,
}

impl DownloadManager {
    pub fn global() -> &'static Self {
        static INSTANCE: OnceLock<DownloadManager> = OnceLock::new();
        INSTANCE.get_or_init(|| DownloadManager {
            active: Mutex::new(HashMap::new()),
            seq: AtomicU64::new(1),
        })
    }

    pub fn next_download_id(&self, prefix: &str) -> String {
        let id = self.seq.fetch_add(1, Ordering::Relaxed);
        let ts = chrono::Utc::now().format("%Y%m%d%H%M%S");
        format!("dl_{prefix}_{ts}_{id:03}")
    }

    pub fn register(&self, download_id: &str) -> Arc<AtomicBool> {
        let flag = Arc::new(AtomicBool::new(false));
        if let Ok(mut guard) = self.active.lock() {
            guard.insert(download_id.to_string(), Arc::clone(&flag));
        }
        flag
    }

    pub fn cancel(&self, download_id: &str) -> bool {
        if let Ok(guard) = self.active.lock() {
            if let Some(flag) = guard.get(download_id) {
                flag.store(true, Ordering::Relaxed);
                return true;
            }
        }
        false
    }

    pub fn unregister(&self, download_id: &str) {
        if let Ok(mut guard) = self.active.lock() {
            guard.remove(download_id);
        }
    }

    pub fn active_ids(&self) -> Vec<String> {
        self.active
            .lock()
            .map(|g| g.keys().cloned().collect())
            .unwrap_or_default()
    }
}

/// Emits a structured `download_progress` event on the shared `EventEmitter`.
pub fn emit_download_event(emitter: &EventEmitter, ev: &DownloadProgressEvent) {
    if let Ok(val) = serde_json::to_value(ev) {
        emitter.emit("download_progress", val);
    }
}

/// Executes a hardened, system-aware, parallel multi-range (with single-stream fallback)
/// streaming download to `<dest_path>.part`, verifies SHA-256 (deleting `.part` immediately
/// on mismatch or cancellation), and atomically publishes `dest_path`.
pub fn download_file_streaming(
    req: &DownloadRequest,
    cancel: Arc<AtomicBool>,
    emitter: &EventEmitter,
) -> ApiResult<DownloadOutcome> {
    validate_https_url(&req.url)?;

    let expected_norm = match req.expected_sha256.as_deref() {
        Some(raw) if !raw.trim().is_empty() => Some(
            normalize_sha256_token(raw).ok_or_else(|| {
                ApiError::validation(format!(
                    "Invalid expected SHA-256 checksum `{raw}` (must be 64 hex characters)"
                ))
            })?,
        ),
        _ => None,
    };

    let max_bytes = req.max_bytes.clamp(1024, MAX_ARCHIVE_DOWNLOAD_BYTES);
    let profile = SystemNetProfile::detect();

    // Emit initial probing event
    emit_download_event(
        emitter,
        &DownloadProgressEvent {
            download_id: req.download_id.clone(),
            kind: req.kind,
            target_id: req.target_id.clone(),
            label: req.label.clone(),
            stage: "probing".to_string(),
            bytes_downloaded: 0,
            total_bytes: 0,
            speed_bps: 0,
            active_threads: 1,
            percent: 0.0,
            done: false,
            ok: false,
            cancelled: false,
            error: None,
            result: None,
        },
    );

    if cancel.load(Ordering::Relaxed) {
        return handle_download_abort(req, emitter, None, true, "Download cancelled");
    }

    let probe = match https_probe_download(&req.url, DOWNLOAD_TIMEOUT_MS, Some(&cancel)) {
        Ok(p) => p,
        Err(e) => {
            let was_cancel = cancel.load(Ordering::Relaxed);
            return handle_download_abort(req, emitter, None, was_cancel, &e.message);
        }
    };

    if let Some(len) = probe.content_length {
        if len > max_bytes {
            return handle_download_abort(
                req,
                emitter,
                None,
                false,
                &format!(
                    "Remote file size ({len} bytes) exceeds hard safety cap ({max_bytes} bytes)"
                ),
            );
        }
    }

    if let Some(parent) = req.dest_path.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let part_path = part_path_for(&req.dest_path);
    let total_bytes = probe.content_length.unwrap_or(0);
    let target_threads =
        resolve_effective_range_threads(&profile, req.max_threads_override, probe.content_length);
    let try_parallel = probe.accept_ranges && total_bytes >= PARALLEL_RANGE_MIN_BYTES && target_threads >= 2;

    let bytes_counter = Arc::new(AtomicU64::new(0));
    let active_threads_atomic = Arc::new(AtomicUsize::new(if try_parallel {
        target_threads
    } else {
        1
    }));

    // Start throttled 75ms progress reporter ONLY during active transfer (0% idle CPU!)
    let reporter_stop = Arc::new((Mutex::new(false), Condvar::new()));
    let reporter_handle = spawn_progress_reporter(
        req,
        emitter.clone(),
        Arc::clone(&bytes_counter),
        total_bytes,
        Arc::clone(&active_threads_atomic),
        Arc::clone(&reporter_stop),
    );

    let transfer_res: ApiResult<(u64, bool, usize)> = (|| {
        if try_parallel {
            match download_parallel_ranges(
                &probe.final_url,
                &part_path,
                total_bytes,
                target_threads,
                Arc::clone(&bytes_counter),
                Arc::clone(&cancel),
            ) {
                Ok(written) => return Ok((written, true, target_threads)),
                Err(ParallelErr::RangeUnsupported) => {
                    // Server ignored Range header; reset `.part` and seamlessly fall back to 1 stream.
                    let _ = std::fs::remove_file(&part_path);
                    bytes_counter.store(0, Ordering::Relaxed);
                    active_threads_atomic.store(1, Ordering::Relaxed);
                }
                Err(ParallelErr::Fatal(e)) => return Err(e),
            }
        }

        let written = download_single_stream(
            &probe.final_url,
            &part_path,
            max_bytes,
            Arc::clone(&bytes_counter),
            Arc::clone(&cancel),
        )?;
        Ok((written, false, 1))
    })();

    // Stop 75ms progress ticker immediately
    stop_progress_reporter(reporter_stop, reporter_handle);

    let (written_bytes, used_parallel_ranges, threads_used) = match transfer_res {
        Ok(ok) => ok,
        Err(e) => {
            let _ = std::fs::remove_file(&part_path);
            let was_cancel = cancel.load(Ordering::Relaxed);
            return handle_download_abort(req, emitter, Some(&part_path), was_cancel, &e.message);
        }
    };

    if cancel.load(Ordering::Relaxed) {
        return handle_download_abort(req, emitter, Some(&part_path), true, "Download cancelled");
    }

    // Emit verifying stage before streaming SHA-256 verification
    emit_download_event(
        emitter,
        &DownloadProgressEvent {
            download_id: req.download_id.clone(),
            kind: req.kind,
            target_id: req.target_id.clone(),
            label: req.label.clone(),
            stage: "verifying".to_string(),
            bytes_downloaded: written_bytes,
            total_bytes: total_bytes.max(written_bytes),
            speed_bps: 0,
            active_threads: 0,
            percent: 99.0,
            done: false,
            ok: false,
            cancelled: false,
            error: None,
            result: None,
        },
    );

    let (actual_sha256, verified_expected_sha256) =
        match verify_and_publish_part(&part_path, &req.dest_path, expected_norm.as_deref()) {
            Ok(v) => v,
            Err(e) => {
                return handle_download_abort(req, emitter, Some(&part_path), false, &e.message);
            }
        };

    if req.emit_terminal_event {
        emit_download_event(
            emitter,
            &DownloadProgressEvent {
                download_id: req.download_id.clone(),
                kind: req.kind,
                target_id: req.target_id.clone(),
                label: req.label.clone(),
                stage: "done".to_string(),
                bytes_downloaded: written_bytes,
                total_bytes: total_bytes.max(written_bytes),
                speed_bps: 0,
                active_threads: 0,
                percent: 100.0,
                done: true,
                ok: true,
                cancelled: false,
                error: None,
                result: Some(json!({
                    "path": req.dest_path.display().to_string(),
                    "sha256": actual_sha256,
                    "verified_expected_sha256": verified_expected_sha256,
                    "used_parallel_ranges": used_parallel_ranges,
                    "threads_used": threads_used,
                })),
            },
        );
    }

    Ok(DownloadOutcome {
        path: req.dest_path.clone(),
        bytes_downloaded: written_bytes,
        sha256: actual_sha256,
        verified_expected_sha256,
        used_parallel_ranges,
        threads_used,
    })
}

fn handle_download_abort(
    req: &DownloadRequest,
    emitter: &EventEmitter,
    part_path: Option<&Path>,
    cancelled: bool,
    msg: &str,
) -> ApiResult<DownloadOutcome> {
    if let Some(p) = part_path {
        let _ = std::fs::remove_file(p);
    }
    emit_download_event(
        emitter,
        &DownloadProgressEvent {
            download_id: req.download_id.clone(),
            kind: req.kind,
            target_id: req.target_id.clone(),
            label: req.label.clone(),
            stage: if cancelled { "cancelled" } else { "error" }.to_string(),
            bytes_downloaded: 0,
            total_bytes: 0,
            speed_bps: 0,
            active_threads: 0,
            percent: 0.0,
            done: true,
            ok: false,
            cancelled,
            error: if cancelled {
                None
            } else {
                Some(msg.to_string())
            },
            result: None,
        },
    );
    Err(ApiError::io(msg.to_string()))
}

enum ParallelErr {
    RangeUnsupported,
    Fatal(ApiError),
}

fn download_parallel_ranges(
    url: &str,
    part_path: &Path,
    total_bytes: u64,
    threads: usize,
    bytes_counter: Arc<AtomicU64>,
    cancel: Arc<AtomicBool>,
) -> Result<u64, ParallelErr> {
    // Pre-allocate `.part` file to exact target length so all threads write disjoint slices cleanly
    let prealloc = File::create(part_path).map_err(|e| ParallelErr::Fatal(ApiError::from(e)))?;
    prealloc
        .set_len(total_bytes)
        .map_err(|e| ParallelErr::Fatal(ApiError::from(e)))?;
    drop(prealloc);

    let ranges = partition_byte_ranges(total_bytes, threads);
    let range_rejected = AtomicBool::new(false);
    let batch_abort = AtomicBool::new(false);
    let first_err: Mutex<Option<ApiError>> = Mutex::new(None);

    std::thread::scope(|scope| {
        for (start, end) in ranges {
            let bytes_ref = Arc::clone(&bytes_counter);
            let cancel_ref = Arc::clone(&cancel);
            let rejected_ref = &range_rejected;
            let abort_ref = &batch_abort;
            let err_ref = &first_err;

            scope.spawn(move || {
                let expected_len = end - start + 1;
                let mut attempt = 0u8;
                loop {
                    if cancel_ref.load(Ordering::Relaxed) || abort_ref.load(Ordering::Relaxed) {
                        return;
                    }
                    let file_res = OpenOptions::new().write(true).open(part_path);
                    let mut file = match file_res {
                        Ok(f) => f,
                        Err(e) => {
                            abort_ref.store(true, Ordering::Relaxed);
                            if let Ok(mut g) = err_ref.lock() {
                                if g.is_none() {
                                    *g = Some(ApiError::io(format!(
                                        "Failed opening .part for range write: {e}"
                                    )));
                                }
                            }
                            return;
                        }
                    };

                    let mut offset = start;
                    let mut slice_written: u64 = 0;

                    // Combined cancellation check: user cancel OR peer worker aborted
                    let worker_cancel = AtomicBool::new(false);
                    let res = https_stream_range(
                        url,
                        Some((start, end)),
                        &[("Accept", "application/octet-stream")],
                        expected_len,
                        DOWNLOAD_TIMEOUT_MS,
                        &worker_cancel,
                        &mut |chunk| {
                            if cancel_ref.load(Ordering::Relaxed)
                                || abort_ref.load(Ordering::Relaxed)
                            {
                                worker_cancel.store(true, Ordering::Relaxed);
                                return Err(ApiError::io("Download cancelled"));
                            }
                            write_all_at(&file, offset, chunk)?;
                            offset = offset.saturating_add(chunk.len() as u64);
                            slice_written = slice_written.saturating_add(chunk.len() as u64);
                            bytes_ref.fetch_add(chunk.len() as u64, Ordering::Relaxed);
                            Ok(())
                        },
                    );

                    match res {
                        Ok((206, streamed)) if streamed == expected_len => {
                            let _ = file.flush();
                            return;
                        }
                        Ok((200, _)) => {
                            // Server ignored Range header and sent full 200 -> fall back cleanly
                            rejected_ref.store(true, Ordering::Relaxed);
                            abort_ref.store(true, Ordering::Relaxed);
                            return;
                        }
                        Ok((status, streamed)) => {
                            if attempt == 0 && !cancel_ref.load(Ordering::Relaxed) {
                                attempt += 1;
                                // Roll back partial byte count before retrying this slice once
                                bytes_ref.fetch_sub(slice_written, Ordering::Relaxed);
                                continue;
                            }
                            abort_ref.store(true, Ordering::Relaxed);
                            if let Ok(mut g) = err_ref.lock() {
                                if g.is_none() {
                                    *g = Some(ApiError::io(format!(
                                        "Range chunk {start}-{end} returned HTTP {status} ({streamed}/{expected_len} bytes)"
                                    )));
                                }
                            }
                            return;
                        }
                        Err(e) => {
                            if attempt == 0
                                && !cancel_ref.load(Ordering::Relaxed)
                                && !abort_ref.load(Ordering::Relaxed)
                            {
                                attempt += 1;
                                bytes_ref.fetch_sub(slice_written, Ordering::Relaxed);
                                continue;
                            }
                            abort_ref.store(true, Ordering::Relaxed);
                            if let Ok(mut g) = err_ref.lock() {
                                if g.is_none() {
                                    *g = Some(e);
                                }
                            }
                            return;
                        }
                    }
                }
            });
        }
    });

    if cancel.load(Ordering::Relaxed) {
        return Err(ParallelErr::Fatal(ApiError::io("Download cancelled")));
    }
    if range_rejected.load(Ordering::Relaxed) {
        return Err(ParallelErr::RangeUnsupported);
    }
    if let Ok(mut g) = first_err.lock() {
        if let Some(err) = g.take() {
            return Err(ParallelErr::Fatal(err));
        }
    }

    Ok(total_bytes)
}

fn download_single_stream(
    url: &str,
    part_path: &Path,
    max_bytes: u64,
    bytes_counter: Arc<AtomicU64>,
    cancel: Arc<AtomicBool>,
) -> ApiResult<u64> {
    let mut file = File::create(part_path)?;
    let (status, written) = https_stream_range(
        url,
        None,
        &[("Accept", "application/octet-stream")],
        max_bytes,
        DOWNLOAD_TIMEOUT_MS,
        &cancel,
        &mut |chunk| {
            file.write_all(chunk)?;
            bytes_counter.fetch_add(chunk.len() as u64, Ordering::Relaxed);
            Ok(())
        },
    )?;
    if !(200..300).contains(&status) {
        return Err(ApiError::io(format!(
            "Download request failed with HTTP status {status}"
        )));
    }
    file.flush()?;
    Ok(written)
}

fn write_all_at(file: &File, mut offset: u64, mut buf: &[u8]) -> ApiResult<()> {
    while !buf.is_empty() {
        #[cfg(windows)]
        let written = file
            .seek_write(buf, offset)
            .map_err(|e| ApiError::io(format!("Positioned write failed at {offset}: {e}")))?;
        #[cfg(unix)]
        let written = file
            .write_at(buf, offset)
            .map_err(|e| ApiError::io(format!("Positioned write failed at {offset}: {e}")))?;
        if written == 0 {
            return Err(ApiError::io("Short write (0 bytes) writing download range"));
        }
        offset = offset.saturating_add(written as u64);
        buf = &buf[written..];
    }
    Ok(())
}

/// Splits `[0, total_bytes)` into `parts` contiguous inclusive `(start, end)` ranges.
pub fn partition_byte_ranges(total_bytes: u64, parts: usize) -> Vec<(u64, u64)> {
    if total_bytes == 0 || parts <= 1 {
        return if total_bytes == 0 {
            Vec::new()
        } else {
            vec![(0, total_bytes - 1)]
        };
    }
    let n = (parts as u64).min(total_bytes);
    let base = total_bytes / n;
    let rem = total_bytes % n;
    let mut out = Vec::with_capacity(n as usize);
    let mut cursor = 0u64;
    for i in 0..n {
        let len = base + u64::from(i < rem);
        let end = cursor + len - 1;
        out.push((cursor, end));
        cursor = end + 1;
    }
    out
}

fn spawn_progress_reporter(
    req: &DownloadRequest,
    emitter: EventEmitter,
    bytes_counter: Arc<AtomicU64>,
    total_bytes: u64,
    active_threads: Arc<AtomicUsize>,
    stop_signal: Arc<(Mutex<bool>, Condvar)>,
) -> std::thread::JoinHandle<()> {
    let download_id = req.download_id.clone();
    let kind = req.kind;
    let target_id = req.target_id.clone();
    let label = req.label.clone();

    std::thread::Builder::new()
        .name("dl-progress".to_string())
        .spawn(move || {
            let started = Instant::now();
            let mut last_bytes = 0u64;
            let mut last_tick = Instant::now();
            let mut ema_bps: f64 = 0.0;

            let (lock, cvar) = &*stop_signal;
            let mut guard = lock.lock().unwrap();
            while !*guard {
                let (next_guard, _) = cvar
                    .wait_timeout(guard, Duration::from_millis(PROGRESS_TICK_MS))
                    .unwrap();
                guard = next_guard;
                if *guard {
                    break;
                }

                let now = Instant::now();
                let cur_bytes = bytes_counter.load(Ordering::Relaxed);
                let dt = now.duration_since(last_tick).as_secs_f64().max(0.001);
                let inst_bps = (cur_bytes.saturating_sub(last_bytes) as f64) / dt;
                ema_bps = if ema_bps <= 1.0 {
                    if cur_bytes > 0 {
                        (cur_bytes as f64) / started.elapsed().as_secs_f64().max(0.05)
                    } else {
                        0.0
                    }
                } else {
                    ema_bps * 0.65 + inst_bps * 0.35
                };
                last_bytes = cur_bytes;
                last_tick = now;

                let pct = if total_bytes > 0 {
                    ((cur_bytes as f64 / total_bytes as f64) * 98.0).clamp(0.0, 98.0) as f32
                } else {
                    0.0
                };

                emit_download_event(
                    &emitter,
                    &DownloadProgressEvent {
                        download_id: download_id.clone(),
                        kind,
                        target_id: target_id.clone(),
                        label: label.clone(),
                        stage: "downloading".to_string(),
                        bytes_downloaded: cur_bytes,
                        total_bytes,
                        speed_bps: ema_bps.round() as u64,
                        active_threads: active_threads.load(Ordering::Relaxed),
                        percent: pct,
                        done: false,
                        ok: false,
                        cancelled: false,
                        error: None,
                        result: None,
                    },
                );
            }
        })
        .expect("failed to spawn download progress thread")
}

fn stop_progress_reporter(
    stop_signal: Arc<(Mutex<bool>, Condvar)>,
    handle: std::thread::JoinHandle<()>,
) {
    let (lock, cvar) = &*stop_signal;
    if let Ok(mut guard) = lock.lock() {
        *guard = true;
        cvar.notify_all();
    }
    let _ = handle.join();
}

fn part_path_for(dest_path: &Path) -> PathBuf {
    let ext = dest_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("dl");
    dest_path.with_extension(format!("{ext}.part"))
}

/// Streams a file in 128 KiB chunks to compute its SHA-256 hex digest with constant low RAM.
pub fn sha256_file_streaming(path: &Path) -> std::io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 128 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

/// Computes streaming SHA-256 of `part_path`, enforces `expected_sha256` if present
/// (deleting `part_path` immediately on mismatch!), and atomically renames `part_path` -> `dest_path`.
/// Returns `(actual_sha256_hex, verified_expected_sha256)`.
pub fn verify_and_publish_part(
    part_path: &Path,
    dest_path: &Path,
    expected_sha256: Option<&str>,
) -> ApiResult<(String, bool)> {
    let actual_sha256 = sha256_file_streaming(part_path).map_err(|e| {
        let _ = std::fs::remove_file(part_path);
        ApiError::io(format!("Failed hashing downloaded file: {e}"))
    })?;

    let verified = if let Some(expected_raw) = expected_sha256 {
        let Some(expected) = normalize_sha256_token(expected_raw) else {
            let _ = std::fs::remove_file(part_path);
            return Err(ApiError::validation(format!(
                "Invalid expected SHA-256 `{expected_raw}`"
            )));
        };
        if !actual_sha256.eq_ignore_ascii_case(&expected) {
            let _ = std::fs::remove_file(part_path);
            return Err(ApiError::validation(format!(
                "SHA-256 checksum mismatch! Expected {expected}, got {actual_sha256}. Corrupted .part file deleted."
            )));
        }
        true
    } else {
        false
    };

    if let Err(e) = atomic_publish_part(part_path, dest_path) {
        let _ = std::fs::remove_file(part_path);
        return Err(ApiError::io(format!(
            "Failed finalizing downloaded file {}: {e}",
            dest_path.display()
        )));
    }

    Ok((actual_sha256, verified))
}

#[cfg(windows)]
fn atomic_publish_part(part_path: &Path, dest_path: &Path) -> std::io::Result<()> {
    let src_w: Vec<u16> = part_path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let dst_w: Vec<u16> = dest_path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let ok = unsafe {
        MoveFileExW(
            src_w.as_ptr(),
            dst_w.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if ok == 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(not(windows))]
fn atomic_publish_part(part_path: &Path, dest_path: &Path) -> std::io::Result<()> {
    std::fs::rename(part_path, dest_path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn compute_optimal_threads_scales_across_hardware_and_file_sizes() {
        // Low-end: 2-core / 1 GB free RAM -> 2 threads on large file, 1 on tiny file
        assert_eq!(compute_optimal_threads(2, 1024, Some(50 * 1024 * 1024)), 2);
        assert_eq!(compute_optimal_threads(2, 1024, Some(1024 * 1024)), 1);

        // Mid-range: 8-core / 8 GB free RAM -> 4 threads
        assert_eq!(compute_optimal_threads(8, 8192, Some(64 * 1024 * 1024)), 4);

        // Upper-mid: 16-core / 16 GB free RAM -> 6 threads
        assert_eq!(compute_optimal_threads(16, 16384, Some(64 * 1024 * 1024)), 6);

        // High-end: 32-core / 40 GB free RAM -> 8 threads on large file
        assert_eq!(compute_optimal_threads(32, 40960, Some(128 * 1024 * 1024)), 8);
        // High-end CPU constrained by low RAM (<2 GB) caps safely to 2 threads
        assert_eq!(compute_optimal_threads(32, 1500, Some(128 * 1024 * 1024)), 2);
        // High-end machine downloading tiny (<4 MiB) archive uses 1 thread
        assert_eq!(compute_optimal_threads(32, 40960, Some(3 * 1024 * 1024)), 1);
        // Medium 6 MiB file splits to at most 6/2 = 3 chunks
        assert_eq!(compute_optimal_threads(32, 40960, Some(6 * 1024 * 1024)), 3);

        // Live system profile returns sane positive bounds
        let live = SystemNetProfile::detect();
        assert!(live.logical_cpus >= 1);
        assert!((1..=MAX_NET_THREADS).contains(&live.recommended_range_threads));
        assert!((1..=MAX_NET_THREADS).contains(&live.recommended_batch_threads));
    }

    #[test]
    fn check_many_concurrent_preserves_order_and_bounds_parallelism() {
        let active = AtomicUsize::new(0);
        let peak = AtomicUsize::new(0);
        let inputs: Vec<usize> = (0..12).collect();

        let outputs = check_many_concurrent(inputs, 3, |&n| {
            let cur = active.fetch_add(1, Ordering::SeqCst) + 1;
            peak.fetch_max(cur, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(8));
            active.fetch_sub(1, Ordering::SeqCst);
            n * n
        });

        assert_eq!(outputs, (0..12).map(|n| n * n).collect::<Vec<_>>());
        assert!(peak.load(Ordering::SeqCst) <= 3);
    }

    #[test]
    fn partition_byte_ranges_covers_entire_file_without_gaps_or_overlaps() {
        let ranges = partition_byte_ranges(10_000_003, 6);
        assert_eq!(ranges.len(), 6);
        assert_eq!(ranges.first().unwrap().0, 0);
        assert_eq!(ranges.last().unwrap().1, 10_000_002);
        let mut total = 0u64;
        for w in ranges.windows(2) {
            assert_eq!(w[0].1 + 1, w[1].0);
        }
        for (s, e) in ranges {
            assert!(s <= e);
            total += e - s + 1;
        }
        assert_eq!(total, 10_000_003);
    }

    #[test]
    fn sha256sums_parser_handles_gnu_bsd_and_single_hash_formats() {
        let gnu = "\
0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef  vodka-win64.zip
fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210 *LarpMoreBetter-0.9.1.zip
";
        assert_eq!(
            parse_sha256sums_for_asset(gnu, "vodka-win64.zip").as_deref(),
            Some("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef")
        );
        assert_eq!(
            parse_sha256sums_for_asset(gnu, "LarpMoreBetter-0.9.1.zip").as_deref(),
            Some("fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210")
        );
        assert!(parse_sha256sums_for_asset(gnu, "missing.zip").is_none());

        let bsd = "SHA256 (tequila-win64.zip) = AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA\n";
        assert_eq!(
            parse_sha256sums_for_asset(bsd, "tequila-win64.zip").as_deref(),
            Some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")
        );

        let bare = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\n";
        assert_eq!(
            parse_sha256sums_for_asset(bare, "vcrr-v0.5.1.zip").as_deref(),
            Some("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb")
        );
    }

    #[test]
    fn streaming_sha256_matches_expected_digest_in_temp() {
        let tmp = TempDir::new().unwrap();
        let file = tmp.path().join("payload.bin");
        std::fs::write(&file, b"hello gta6hust downloader").unwrap();
        let hash = sha256_file_streaming(&file).unwrap();
        assert_eq!(hash.len(), 64);
        assert_eq!(
            hash,
            crate::core::config_io::sha256_bytes(b"hello gta6hust downloader")
        );
    }

    #[test]
    fn verify_and_publish_part_deletes_corrupted_part_on_sha256_mismatch() {
        let tmp = TempDir::new().unwrap();
        let part = tmp.path().join("runner.zip.part");
        let dest = tmp.path().join("runner.zip");
        std::fs::write(&part, b"corrupted payload bytes").unwrap();

        let wrong_sha = "0000000000000000000000000000000000000000000000000000000000000000";
        let err = verify_and_publish_part(&part, &dest, Some(wrong_sha)).unwrap_err();
        assert!(err.message.contains("SHA-256 checksum mismatch"));
        assert!(!part.exists(), ".part MUST be deleted on SHA-256 mismatch");
        assert!(!dest.exists(), "dest MUST NOT be created on SHA-256 mismatch");

        // Now verify matching SHA-256 atomically publishes dest and removes .part
        let payload = b"verified runner archive payload";
        let good_sha = crate::core::config_io::sha256_bytes(payload);
        std::fs::write(&part, payload).unwrap();
        let (actual, verified) = verify_and_publish_part(&part, &dest, Some(&good_sha)).unwrap();
        assert!(verified);
        assert_eq!(actual, good_sha);
        assert!(!part.exists());
        assert_eq!(std::fs::read(&dest).unwrap(), payload);
    }
}
