pub mod scheduler;

use crate::core::config_io::{WritePolicy, atomic_write_bytes};
use crate::core::http_client::{
    DEFAULT_MAX_BYTES, HttpResponse, https_get_bytes, open_https_url_in_browser,
    validate_https_url,
};
use crate::core::paths::LauncherPaths;
use crate::core::prefs::{
    load_prefs, normalize_portwatch_interval, portwatch_interval_duration,
    portwatch_interval_label, save_prefs,
};
use crate::ipc::dispatch::AppContext;
use crate::ipc::protocol::{ApiError, ApiResult};
use crate::services::runners::RunnerKind;
use crate::services::runners::discovery::RunnerRecord;
use chrono::{DateTime, Duration as ChronoDuration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

pub const PORTWATCH_CACHE_SCHEMA: &str = "gta6hust.portwatch_cache.v1";
pub const PORTWATCH_BASE_URL: &str = "https://portwatch-vi.xyz/";
pub const PORTWATCH_COMMUNITY_URL: &str = "https://portwatch-vi.xyz/data/community.json";
pub const PORTWATCH_TRACKER_URL: &str = "https://portwatch-vi.xyz/data/tracker.json";
pub const PORTWATCH_PINNED_URL: &str = "https://portwatch-vi.xyz/data/pinned.json";
pub const PORTWATCH_GITHUB_URL: &str = "https://github.com/4lwayz/portwatch-vi";

const PORTWATCH_FETCH_TIMEOUT_MS: u32 = 8_000;
const LAB_MIN_TESTERS: u64 = 25;
const MAX_DIFF_HISTORY: usize = 100;
const MAX_UPSTREAM_CHANGES: usize = 25;
const MAX_NEWS_ITEMS: usize = 18;
const MAX_HEADLINES: usize = 15;

/// Process-wide guard preventing concurrent manual + background refreshes from racing.
static REFRESH_IN_FLIGHT: AtomicBool = AtomicBool::new(false);

struct InFlightGuard;
impl InFlightGuard {
    fn try_acquire() -> Option<Self> {
        if REFRESH_IN_FLIGHT
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
        {
            Some(Self)
        } else {
            None
        }
    }
}
impl Drop for InFlightGuard {
    fn drop(&mut self) {
        REFRESH_IN_FLIGHT.store(false, Ordering::SeqCst);
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PortWatchEtags {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub community: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tracker: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PinnedAnnouncement {
    #[serde(default)]
    pub show: bool,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PortWatchBuild {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo_host_label: Option<String>,
    pub portwatch_url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rank: Option<u32>,
    #[serde(default)]
    pub counts_in_race: bool,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub dev_verified: bool,
    #[serde(default)]
    pub burst: bool,
    #[serde(default)]
    pub score: f64,
    #[serde(default)]
    pub reached: String,
    #[serde(default)]
    pub reached_label: String,
    #[serde(default)]
    pub playable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fps: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fps_range: Option<[f64; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub render_pct: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vram_gb: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ram_gb: Option<f64>,
    #[serde(default)]
    pub perf_track: f64,
    #[serde(default)]
    pub render_track: f64,
    #[serde(default)]
    pub memory_track: f64,
    /// `[loads, boots, menu, world, playable]` confirmation flags.
    #[serde(default)]
    pub ladder_steps: [bool; 5],
    #[serde(default)]
    pub testers: u64,
    #[serde(default)]
    pub reports: u64,
    #[serde(default)]
    pub with_evidence: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub works_share: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crashes_per_hour: Option<f64>,
    #[serde(default)]
    pub gpus: Vec<String>,
    #[serde(default)]
    pub oses: Vec<String>,
    #[serde(default)]
    pub features: BTreeMap<String, f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default)]
    pub highlights: Vec<String>,
    #[serde(default)]
    pub blockers: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approach: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub github_stars: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dmca_url: Option<String>,

    // Per-build snapshot diff decorations
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delta_score: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delta_fps: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delta_rank: Option<i32>,
    #[serde(default)]
    pub is_new: bool,
    #[serde(default)]
    pub recently_updated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change_note: Option<String>,

    // Runtime cross-reference with local `runners:list`
    #[serde(default)]
    pub installed_locally: bool,
    #[serde(default)]
    pub is_active_runner: bool,
    #[serde(default)]
    pub matched_runner_ids: Vec<String>,
    #[serde(default)]
    pub matched_runner_names: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpstreamChange {
    pub date: String,
    pub kind: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewsSource {
    pub outlet: String,
    pub title: String,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PortWatchNewsItem {
    pub id: String,
    pub date: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published_at: Option<String>,
    pub category: String,
    pub title: String,
    pub dek: String,
    #[serde(default)]
    pub body: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub article_url: Option<String>,
    #[serde(default)]
    pub sources: Vec<NewsSource>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PortWatchHeadline {
    pub title: String,
    pub outlet: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PortWatchSnapshot {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub community_updated: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tracker_updated: Option<String>,
    #[serde(default)]
    pub overall_score: f64,
    #[serde(default)]
    pub overall_answer: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leader_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leader_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leader_stage: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub furthest_stage: Option<String>,
    #[serde(default)]
    pub total_testers: u64,
    #[serde(default)]
    pub total_reports: u64,
    #[serde(default)]
    pub ranked_count: usize,
    #[serde(default)]
    pub testing_count: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned: Option<PinnedAnnouncement>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scout_summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scout_last_run: Option<String>,
    #[serde(default)]
    pub builds: Vec<PortWatchBuild>,
    #[serde(default)]
    pub upstream_changes: Vec<UpstreamChange>,
    #[serde(default)]
    pub news: Vec<PortWatchNewsItem>,
    #[serde(default)]
    pub headlines: Vec<PortWatchHeadline>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TrackedDiffEntry {
    pub id: String,
    pub detected_at_utc: String,
    /// `"new_project"` | `"score_up"` | `"score_down"` | `"rank_change"` | `"milestone"` |
    /// `"fps_change"` | `"status_change"` | `"new_pinned"` | `"new_news"`
    pub kind: String,
    pub target_id: String,
    pub target_name: String,
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delta_score: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delta_fps: Option<f64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PortWatchDiff {
    #[serde(default)]
    pub new_projects: Vec<String>,
    #[serde(default)]
    pub updated_projects: Vec<String>,
    #[serde(default)]
    pub new_pinned: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generated_at_utc: Option<String>,
    #[serde(default)]
    pub changes: Vec<TrackedDiffEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PortWatchCache {
    #[serde(default = "default_cache_schema")]
    pub schema: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_checked_utc: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_success_utc: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    #[serde(default)]
    pub etags: PortWatchEtags,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot: Option<PortWatchSnapshot>,
    #[serde(default)]
    pub diff: PortWatchDiff,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_seen_change_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_seen_pinned_updated: Option<String>,
}

fn default_cache_schema() -> String {
    PORTWATCH_CACHE_SCHEMA.to_string()
}

impl Default for PortWatchCache {
    fn default() -> Self {
        Self {
            schema: default_cache_schema(),
            last_checked_utc: None,
            last_success_utc: None,
            last_error: None,
            etags: PortWatchEtags::default(),
            snapshot: None,
            diff: PortWatchDiff::default(),
            last_seen_change_id: None,
            last_seen_pinned_updated: None,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LocalRunnerMatchInfo {
    pub runner_id: String,
    pub runner_name: String,
    pub is_active: bool,
    pub is_builtin: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matched_build_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matched_build_name: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LocalRunnersSummary {
    pub total_local_runners: usize,
    pub matched_portwatch_count: usize,
    pub active_runner_name: String,
    pub items: Vec<LocalRunnerMatchInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PortWatchStatePayload {
    pub enabled: bool,
    pub update_interval: String,
    pub update_interval_label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_check_utc: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_checked_utc: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_success_utc: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    /// `"fresh"` | `"stale"` | `"empty"` | `"offline_error"` | `"demo"`
    pub cache_status: String,
    pub syncing: bool,
    pub unread_count: usize,
    pub unseen_pinned: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot: Option<PortWatchSnapshot>,
    pub diff: PortWatchDiff,
    pub local_runners: LocalRunnersSummary,
    pub source_name: String,
    pub source_url: String,
    pub source_repo_url: String,
}

/// Top-level IPC router for the `portwatch:*` namespace.
pub fn handle(op: &str, params: Value, ctx: &AppContext) -> ApiResult<Value> {
    match op {
        "get_state" => handle_get_state(params, ctx),
        "refresh" => handle_refresh(params, ctx),
        "mark_seen" | "mark_changes_read" => handle_mark_seen(ctx),
        "set_schedule" => handle_set_schedule(params, ctx),
        "set_enabled" => handle_set_enabled(params, ctx),
        "open_url" | "open_external" => handle_open_url(params),
        other => Err(ApiError::not_found(format!(
            "Unknown portwatch command: portwatch:{other}"
        ))),
    }
}

/// Read-only cache loader (never creates `.launcher/` if absent).
pub fn load_cache(paths: &LauncherPaths) -> PortWatchCache {
    let path = paths.portwatch_cache_json();
    let Ok(text) = std::fs::read_to_string(&path) else {
        return PortWatchCache::default();
    };
    serde_json::from_str(&text).unwrap_or_default()
}

pub fn save_cache(ctx: &AppContext, cache: &PortWatchCache) -> ApiResult<()> {
    let bytes = serde_json::to_vec_pretty(cache).map_err(|e| ApiError::internal(e.to_string()))?;
    let policy = WritePolicy::internal_state("portwatch", "save_portwatch_cache");
    atomic_write_bytes(ctx, &ctx.paths.portwatch_cache_json(), &bytes, &policy)?;
    Ok(())
}

/// Computes `last_checked_utc + interval` as RFC3339 UTC, or `None` when `interval` is `None`
/// (manual/disabled) or `last_checked_utc` is missing/unparseable.
pub fn compute_next_check_utc(
    last_checked_utc: Option<&str>,
    interval: Option<Duration>,
) -> Option<String> {
    let dur = interval?;
    let raw = last_checked_utc?;
    let parsed = DateTime::parse_from_rfc3339(raw).ok()?.with_timezone(&Utc);
    let secs = dur.as_secs().min(i64::MAX as u64) as i64;
    let next = parsed + ChronoDuration::seconds(secs);
    Some(next.to_rfc3339())
}

fn compute_unread_count(cache: &PortWatchCache) -> (usize, bool) {
    let mut change_unread = 0usize;
    for ch in &cache.diff.changes {
        if cache
            .last_seen_change_id
            .as_deref()
            .is_some_and(|seen| seen == ch.id)
        {
            break;
        }
        change_unread += 1;
    }

    let unseen_pinned = cache
        .snapshot
        .as_ref()
        .and_then(|s| s.pinned.as_ref())
        .filter(|p| p.show && !p.text.trim().is_empty())
        .is_some_and(|p| {
            let key = p.updated.as_deref().unwrap_or(p.text.as_str());
            cache.last_seen_pinned_updated.as_deref() != Some(key)
        });

    let total = if unseen_pinned && change_unread == 0 && cache.diff.new_pinned {
        1
    } else {
        change_unread
    };
    (total, unseen_pinned)
}

fn build_state_payload(
    ctx: &AppContext,
    mut cache: PortWatchCache,
    demo_if_empty: bool,
) -> PortWatchStatePayload {
    let prefs = load_prefs(&ctx.paths);
    let interval_str = normalize_portwatch_interval(&prefs.portwatch_update_interval)
        .unwrap_or("daily")
        .to_string();
    let interval_dur = if prefs.portwatch_enabled {
        portwatch_interval_duration(&interval_str)
    } else {
        None
    };

    let mut is_demo = false;
    if demo_if_empty && cache.snapshot.is_none() {
        let (snap, diff) = build_screenshot_demo_snapshot();
        cache.snapshot = Some(snap);
        cache.diff = diff;
        cache.last_checked_utc = Some("2026-12-26T18:55:00Z".to_string());
        cache.last_success_utc = Some("2026-12-26T18:55:00Z".to_string());
        is_demo = true;
    }

    let next_check_utc = compute_next_check_utc(cache.last_checked_utc.as_deref(), interval_dur);
    let (unread_count, unseen_pinned) = compute_unread_count(&cache);

    let local_runners_vec = load_local_runners_best_effort(ctx);
    let local_runners = if let Some(ref mut snap) = cache.snapshot {
        cross_reference_local_runners(&mut snap.builds, &local_runners_vec)
    } else {
        summarize_unmatched_runners(&local_runners_vec)
    };

    let cache_status = if is_demo {
        "demo".to_string()
    } else if cache.last_error.is_some() {
        if cache.snapshot.is_some() {
            "offline_error".to_string()
        } else {
            "offline_error".to_string()
        }
    } else if cache.snapshot.is_none() {
        "empty".to_string()
    } else if let Some(dur) = interval_dur {
        let rem = scheduler::duration_until_next_check(
            cache.last_checked_utc.as_deref(),
            dur,
            Utc::now(),
        );
        if rem.is_zero() {
            "stale".to_string()
        } else {
            "fresh".to_string()
        }
    } else {
        "fresh".to_string()
    };

    PortWatchStatePayload {
        enabled: prefs.portwatch_enabled,
        update_interval: interval_str.clone(),
        update_interval_label: portwatch_interval_label(&interval_str).to_string(),
        next_check_utc,
        last_checked_utc: cache.last_checked_utc,
        last_success_utc: cache.last_success_utc,
        last_error: cache.last_error,
        cache_status,
        syncing: REFRESH_IN_FLIGHT.load(Ordering::Relaxed),
        unread_count,
        unseen_pinned,
        snapshot: cache.snapshot,
        diff: cache.diff,
        local_runners,
        source_name: "PortWatch VI".to_string(),
        source_url: PORTWATCH_BASE_URL.to_string(),
        source_repo_url: PORTWATCH_GITHUB_URL.to_string(),
    }
}

fn handle_get_state(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    let demo_if_empty = params
        .get("demo_if_empty")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let cache = load_cache(&ctx.paths);
    let payload = build_state_payload(ctx, cache, demo_if_empty);
    serde_json::to_value(payload).map_err(|e| ApiError::internal(e.to_string()))
}

fn handle_refresh(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    let force = params
        .get("force")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let prefs = load_prefs(&ctx.paths);
    if !force && !prefs.portwatch_enabled {
        let cache = load_cache(&ctx.paths);
        let payload = build_state_payload(ctx, cache, false);
        return serde_json::to_value(payload).map_err(|e| ApiError::internal(e.to_string()));
    }

    let (payload, _has_new_updates) = perform_live_refresh(ctx, false)?;
    serde_json::to_value(payload).map_err(|e| ApiError::internal(e.to_string()))
}

/// Called by the background `PortWatchScheduler` thread.
/// Returns `Ok(true)` on HTTP success (200 or 304), `Ok(false)` on network error (preserving cache).
pub fn refresh_live_background(ctx: &AppContext) -> ApiResult<bool> {
    let prefs = load_prefs(&ctx.paths);
    if !prefs.portwatch_enabled {
        return Ok(true);
    }
    let (payload, _has_updates) = perform_live_refresh(ctx, true)?;
    Ok(payload.last_error.is_none())
}

fn perform_live_refresh(
    ctx: &AppContext,
    from_background: bool,
) -> ApiResult<(PortWatchStatePayload, bool)> {
    let Some(_guard) = InFlightGuard::try_acquire() else {
        let cache = load_cache(&ctx.paths);
        return Ok((build_state_payload(ctx, cache, false), false));
    };

    let now_utc = Utc::now().to_rfc3339();
    let mut cache = load_cache(&ctx.paths);
    let has_snapshot = cache.snapshot.is_some();

    let comm_etag = if has_snapshot {
        cache.etags.community.as_deref()
    } else {
        None
    };
    let trk_etag = if has_snapshot {
        cache.etags.tracker.as_deref()
    } else {
        None
    };
    let pin_etag = if has_snapshot {
        cache.etags.pinned.as_deref()
    } else {
        None
    };

    let comm_res = fetch_portwatch_json(PORTWATCH_COMMUNITY_URL, comm_etag);
    let comm_http = match comm_res {
        Ok(resp) => resp,
        Err(err) => {
            cache.last_checked_utc = Some(now_utc);
            cache.last_error = Some(err.message.clone());
            let _ = save_cache(ctx, &cache);
            let payload = build_state_payload(ctx, cache, false);
            emit_portwatch_updated(ctx, &payload, from_background, false);
            return Ok((payload, false));
        }
    };

    let trk_res = fetch_portwatch_json(PORTWATCH_TRACKER_URL, trk_etag);
    let pin_res = fetch_portwatch_json(PORTWATCH_PINNED_URL, pin_etag);

    // Fast path: all cached feeds returned HTTP 304 Not Modified!
    if has_snapshot
        && comm_http.status == 304
        && trk_res.as_ref().is_ok_and(|r| r.status == 304)
        && pin_res.as_ref().is_ok_and(|r| r.status == 304)
    {
        cache.last_checked_utc = Some(now_utc.clone());
        cache.last_success_utc = Some(now_utc);
        cache.last_error = None;
        let _ = save_cache(ctx, &cache);
        let payload = build_state_payload(ctx, cache, false);
        emit_portwatch_updated(ctx, &payload, from_background, false);
        return Ok((payload, false));
    }

    // Ensure any 304 feed is fetched cleanly without If-None-Match so we assemble one coherent snapshot.
    let comm_body = if comm_http.status == 304 {
        match fetch_portwatch_json(PORTWATCH_COMMUNITY_URL, None) {
            Ok(r) if r.status == 200 => {
                if let Some(et) = r.etag {
                    cache.etags.community = Some(et);
                }
                r.body
            }
            Ok(r) => {
                cache.last_checked_utc = Some(now_utc);
                cache.last_error = Some(format!(
                    "PortWatch community feed returned HTTP {}",
                    r.status
                ));
                let _ = save_cache(ctx, &cache);
                let payload = build_state_payload(ctx, cache, false);
                emit_portwatch_updated(ctx, &payload, from_background, false);
                return Ok((payload, false));
            }
            Err(err) => {
                cache.last_checked_utc = Some(now_utc);
                cache.last_error = Some(err.message);
                let _ = save_cache(ctx, &cache);
                let payload = build_state_payload(ctx, cache, false);
                emit_portwatch_updated(ctx, &payload, from_background, false);
                return Ok((payload, false));
            }
        }
    } else if comm_http.status == 200 {
        if let Some(et) = comm_http.etag {
            cache.etags.community = Some(et);
        }
        comm_http.body
    } else {
        cache.last_checked_utc = Some(now_utc);
        cache.last_error = Some(format!(
            "PortWatch community feed returned HTTP {}",
            comm_http.status
        ));
        let _ = save_cache(ctx, &cache);
        let payload = build_state_payload(ctx, cache, false);
        emit_portwatch_updated(ctx, &payload, from_background, false);
        return Ok((payload, false));
    };

    let trk_body: Option<Vec<u8>> = match trk_res {
        Ok(r) if r.status == 200 => {
            if let Some(et) = r.etag {
                cache.etags.tracker = Some(et);
            }
            Some(r.body)
        }
        Ok(r) if r.status == 304 => match fetch_portwatch_json(PORTWATCH_TRACKER_URL, None) {
            Ok(r2) if r2.status == 200 => {
                if let Some(et) = r2.etag {
                    cache.etags.tracker = Some(et);
                }
                Some(r2.body)
            }
            _ => None,
        },
        _ => None,
    };

    let pin_body: Option<Vec<u8>> = match pin_res {
        Ok(r) if r.status == 200 => {
            if let Some(et) = r.etag {
                cache.etags.pinned = Some(et);
            }
            Some(r.body)
        }
        Ok(r) if r.status == 304 => match fetch_portwatch_json(PORTWATCH_PINNED_URL, None) {
            Ok(r2) if r2.status == 200 => {
                if let Some(et) = r2.etag {
                    cache.etags.pinned = Some(et);
                }
                Some(r2.body)
            }
            _ => None,
        },
        _ => None,
    };

    let mut next_snapshot = match parse_portwatch_feeds(
        &comm_body,
        trk_body.as_deref(),
        pin_body.as_deref(),
    ) {
        Ok(snap) => snap,
        Err(err) => {
            cache.last_checked_utc = Some(now_utc);
            cache.last_error = Some(format!("Failed parsing PortWatch feed: {}", err.message));
            let _ = save_cache(ctx, &cache);
            let payload = build_state_payload(ctx, cache, false);
            emit_portwatch_updated(ctx, &payload, from_background, false);
            return Ok((payload, false));
        }
    };

    let prev_changes_len = cache.diff.changes.len();
    let prev_top_id = cache.diff.changes.first().map(|c| c.id.clone());

    let new_diff = compute_snapshot_diff(
        cache.snapshot.as_ref(),
        &mut next_snapshot,
        &cache.diff.changes,
        &now_utc,
    );

    let has_new_changes = !new_diff.new_projects.is_empty()
        || !new_diff.updated_projects.is_empty()
        || new_diff.new_pinned
        || new_diff.changes.len() != prev_changes_len
        || new_diff.changes.first().map(|c| c.id.as_str()) != prev_top_id.as_deref();

    // First-ever baseline sync shouldn't flood unread badges with synthetic diffs,
    // only flag pinned announcement if present.
    cache.snapshot = Some(next_snapshot);
    cache.diff = new_diff;
    cache.last_checked_utc = Some(now_utc.clone());
    cache.last_success_utc = Some(now_utc);
    cache.last_error = None;
    save_cache(ctx, &cache)?;

    let payload = build_state_payload(ctx, cache, false);
    emit_portwatch_updated(ctx, &payload, from_background, has_new_changes);
    Ok((payload, has_new_changes))
}

fn emit_portwatch_updated(
    ctx: &AppContext,
    payload: &PortWatchStatePayload,
    from_background: bool,
    has_new_changes: bool,
) {
    let val = json!({
        "state": payload,
        "unread_count": payload.unread_count,
        "from_background": from_background,
        "has_new_changes": has_new_changes,
    });
    ctx.emitter.emit("portwatch_updated", val);
}

fn fetch_portwatch_json(url: &str, etag: Option<&str>) -> ApiResult<HttpResponse> {
    let parsed = validate_https_url(url)?;
    if !parsed.host.eq_ignore_ascii_case("portwatch-vi.xyz") {
        return Err(ApiError::validation(format!(
            "Refusing PortWatch feed fetch from non-allowlisted host `{}`",
            parsed.host
        )));
    }
    let mut headers: Vec<(&str, &str)> = vec![("Accept", "application/json")];
    if let Some(et) = etag {
        if !et.trim().is_empty() {
            headers.push(("If-None-Match", et.trim()));
        }
    }
    https_get_bytes(url, &headers, DEFAULT_MAX_BYTES, PORTWATCH_FETCH_TIMEOUT_MS)
}

fn handle_mark_seen(ctx: &AppContext) -> ApiResult<Value> {
    let mut cache = load_cache(&ctx.paths);
    if let Some(first) = cache.diff.changes.first() {
        cache.last_seen_change_id = Some(first.id.clone());
    }
    if let Some(pin) = cache
        .snapshot
        .as_ref()
        .and_then(|s| s.pinned.as_ref())
        .filter(|p| p.show && !p.text.trim().is_empty())
    {
        let key = pin.updated.as_deref().unwrap_or(pin.text.as_str());
        cache.last_seen_pinned_updated = Some(key.to_string());
    }
    cache.diff.new_pinned = false;
    save_cache(ctx, &cache)?;

    let payload = build_state_payload(ctx, cache, false);
    emit_portwatch_updated(ctx, &payload, false, false);
    serde_json::to_value(payload).map_err(|e| ApiError::internal(e.to_string()))
}

fn handle_set_schedule(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    let mut prefs = load_prefs(&ctx.paths);
    if let Some(enabled) = params.get("enabled").and_then(|v| v.as_bool()) {
        prefs.portwatch_enabled = enabled;
    }
    if let Some(raw_interval) = params
        .get("interval")
        .or_else(|| params.get("portwatch_update_interval"))
        .and_then(|v| v.as_str())
    {
        let norm = normalize_portwatch_interval(raw_interval).ok_or_else(|| {
            ApiError::validation(format!(
                "Invalid PortWatch update interval `{raw_interval}` (expected manual, 1h, 6h, 12h, daily, or weekly)"
            ))
        })?;
        prefs.portwatch_update_interval = norm.to_string();
    }
    save_prefs(ctx, &prefs)?;
    ctx.portwatch_scheduler.notify_schedule_changed();

    let cache = load_cache(&ctx.paths);
    let interval_dur = if prefs.portwatch_enabled {
        portwatch_interval_duration(&prefs.portwatch_update_interval)
    } else {
        None
    };
    let next_check_utc = compute_next_check_utc(cache.last_checked_utc.as_deref(), interval_dur);

    let resp = json!({
        "enabled": prefs.portwatch_enabled,
        "interval": prefs.portwatch_update_interval,
        "update_interval": prefs.portwatch_update_interval,
        "update_interval_label": portwatch_interval_label(&prefs.portwatch_update_interval),
        "next_check_utc": next_check_utc,
    });
    ctx.emitter
        .emit("portwatch_schedule_changed", resp.clone());
    Ok(resp)
}

fn handle_set_enabled(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    let enabled = params
        .get("enabled")
        .and_then(|v| v.as_bool())
        .ok_or_else(|| ApiError::validation("Missing boolean `enabled` parameter"))?;
    handle_set_schedule(json!({ "enabled": enabled }), ctx)
}

/// Safely opens a validated `https://` web link in the default browser.
/// Strictly refuses non-HTTPS schemes and direct binary/archive download extensions.
pub fn validate_portwatch_external_url(url: &str) -> ApiResult<String> {
    let trimmed = url.trim();
    let parsed = validate_https_url(trimmed)?;
    let path_low = parsed
        .path_and_query
        .split('?')
        .next()
        .unwrap_or(&parsed.path_and_query)
        .to_ascii_lowercase();
    let blocked_exts = [
        ".exe", ".msi", ".bat", ".cmd", ".ps1", ".vbs", ".dll", ".asi", ".com", ".scr", ".zip",
        ".7z", ".rar", ".tar", ".gz",
    ];
    if blocked_exts.iter().any(|ext| path_low.ends_with(ext)) {
        return Err(ApiError::validation(
            "Refusing to open direct binary/archive download URL from PortWatch tracker",
        ));
    }
    Ok(trimmed.to_string())
}

fn handle_open_url(params: Value) -> ApiResult<Value> {
    let url = params
        .get("url")
        .and_then(|v| v.as_str())
        .ok_or_else(|| ApiError::validation("Missing `url`"))?;
    let safe_url = validate_portwatch_external_url(url)?;
    open_https_url_in_browser(&safe_url)?;
    Ok(json!({ "opened": true, "url": safe_url }))
}

// =============================================================================
// Pure JSON Parsing (mirrors portwatch-vi.xyz `app.js` + `lab-engine.js`)
// =============================================================================

/// Parses `community.json`, optional `tracker.json`, and optional `pinned.json`
/// into a clean, ranked `PortWatchSnapshot`. Strictly pure (zero network/disk I/O).
pub fn parse_portwatch_feeds(
    community_bytes: &[u8],
    tracker_bytes: Option<&[u8]>,
    pinned_bytes: Option<&[u8]>,
) -> ApiResult<PortWatchSnapshot> {
    let comm: Value = serde_json::from_slice(community_bytes)
        .map_err(|e| ApiError::validation(format!("Invalid community.json: {e}")))?;
    let tracker: Option<Value> = tracker_bytes.and_then(|b| serde_json::from_slice(b).ok());
    let pinned: Option<PinnedAnnouncement> = pinned_bytes
        .and_then(|b| serde_json::from_slice::<PinnedAnnouncement>(b).ok())
        .filter(|p| p.show && !p.text.trim().is_empty());

    let community_updated = comm
        .get("updated")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let tracker_updated = tracker
        .as_ref()
        .and_then(|t| t.get("updated"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());

    let total_testers = comm
        .pointer("/totals/testers")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    let total_reports = comm
        .pointer("/totals/reports")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);

    // Index `nukedBuilds` and `efforts` from `tracker.json`.
    let mut nuked_lab_ids: HashSet<String> = HashSet::new();
    let mut effort_by_id: HashMap<String, &Value> = HashMap::new();
    if let Some(ref trk) = tracker {
        if let Some(arr) = trk.get("nukedBuilds").and_then(|v| v.as_array()) {
            for item in arr {
                if let Some(lab_id) = item.get("lab").and_then(|v| v.as_str()) {
                    nuked_lab_ids.insert(lab_id.to_string());
                }
            }
        }
        if let Some(arr) = trk.get("efforts").and_then(|v| v.as_array()) {
            for eff in arr {
                if let Some(id) = eff.get("id").and_then(|v| v.as_str()) {
                    effort_by_id.insert(id.to_string(), eff);
                }
            }
        }
    }

    let mut builds: Vec<PortWatchBuild> = Vec::new();
    if let Some(map) = comm.get("builds").and_then(|v| v.as_object()) {
        for (id, b) in map {
            let status = b
                .get("status")
                .and_then(|v| v.as_str())
                .unwrap_or("testing")
                .to_string();
            let is_nuked = nuked_lab_ids.contains(id);

            // Include all active `testing` builds (not nuked), PLUS notable retired builds
            // that players commonly have installed locally (e.g., `vodka` with 700+ testers).
            let testers_raw = b
                .pointer("/modes/on/testers")
                .and_then(|v| v.as_u64())
                .or_else(|| b.get("testers").and_then(|v| v.as_u64()))
                .unwrap_or(0);
            let keep_retired = status == "retired"
                && !is_nuked
                && (testers_raw >= 100
                    || id.eq_ignore_ascii_case("vodka")
                    || id.eq_ignore_ascii_case("larp-amd"));
            if (status != "testing" || is_nuked) && !keep_retired {
                continue;
            }

            let Some(mut build) = parse_community_build(id, b, &status, &effort_by_id) else {
                continue;
            };
            if is_nuked || status != "testing" {
                build.counts_in_race = false;
            }
            builds.push(build);
        }
    }

    // Separate and rank using exact `portwatch-vi.xyz` `byLabScore` rules:
    // score desc, then testers desc, then name asc.
    builds.sort_by(|a, b| {
        b.counts_in_race
            .cmp(&a.counts_in_race)
            .then_with(|| (a.status != "testing").cmp(&(b.status != "testing")))
            .then_with(|| {
                if a.counts_in_race && b.counts_in_race {
                    b.score
                        .partial_cmp(&a.score)
                        .unwrap_or(std::cmp::Ordering::Equal)
                        .then_with(|| b.testers.cmp(&a.testers))
                } else {
                    b.testers.cmp(&a.testers).then_with(|| {
                        b.score
                            .partial_cmp(&a.score)
                            .unwrap_or(std::cmp::Ordering::Equal)
                    })
                }
            })
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
    });

    let mut ranked_count = 0usize;
    let mut testing_count = 0usize;
    let mut furthest_rank_idx: usize = 0;

    for b in &mut builds {
        if b.status == "testing" {
            testing_count += 1;
        }
        if b.counts_in_race {
            ranked_count += 1;
            b.rank = Some(ranked_count as u32);
            let idx = milestone_order(&b.reached);
            if idx > furthest_rank_idx {
                furthest_rank_idx = idx;
            }
        } else {
            b.rank = None;
        }
    }

    let leader = builds.iter().find(|b| b.counts_in_race);
    let overall_score = leader.map(|b| b.score).unwrap_or(0.0);
    let furthest_stage = if ranked_count > 0 {
        Some(milestone_label_by_order(furthest_rank_idx).to_string())
    } else {
        None
    };

    let overall_answer = if ranked_count == 0 {
        "Not yet".to_string()
    } else if furthest_rank_idx >= 6 {
        "Yes".to_string()
    } else if overall_score >= 75.0 {
        "Mostly".to_string()
    } else if furthest_rank_idx >= 5 {
        "Sort of".to_string()
    } else {
        "Not yet".to_string()
    };

    // Parse tracker.json extras: scout, changes, news, headlines
    let scout_summary = tracker
        .as_ref()
        .and_then(|t| t.pointer("/scout/lastSummary"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let scout_last_run = tracker
        .as_ref()
        .and_then(|t| t.pointer("/scout/lastRun"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());

    let upstream_changes: Vec<UpstreamChange> = tracker
        .as_ref()
        .and_then(|t| t.get("changes"))
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .rev()
                .take(MAX_UPSTREAM_CHANGES)
                .filter_map(|c| {
                    Some(UpstreamChange {
                        date: c.get("date")?.as_str()?.to_string(),
                        kind: c
                            .get("kind")
                            .and_then(|v| v.as_str())
                            .unwrap_or("info")
                            .to_string(),
                        text: c.get("text")?.as_str()?.to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    let mut news: Vec<PortWatchNewsItem> = tracker
        .as_ref()
        .and_then(|t| t.get("news"))
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(parse_news_item)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    news.sort_by(|a, b| {
        let ka = a
            .published_at
            .as_deref()
            .unwrap_or(a.date.as_str());
        let kb = b
            .published_at
            .as_deref()
            .unwrap_or(b.date.as_str());
        kb.cmp(ka)
    });
    news.truncate(MAX_NEWS_ITEMS);

    let headlines: Vec<PortWatchHeadline> = tracker
        .as_ref()
        .and_then(|t| t.get("headlines"))
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .take(MAX_HEADLINES)
                .filter_map(|h| {
                    let link = h.get("link").and_then(|v| v.as_str())?;
                    validate_https_url(link).ok()?;
                    Some(PortWatchHeadline {
                        title: h.get("title")?.as_str()?.to_string(),
                        outlet: h
                            .get("outlet")
                            .and_then(|v| v.as_str())
                            .unwrap_or("News")
                            .to_string(),
                        url: link.to_string(),
                        date: h.get("date").and_then(|v| v.as_str()).map(|s| s.to_string()),
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    Ok(PortWatchSnapshot {
        community_updated,
        tracker_updated,
        overall_score,
        overall_answer,
        leader_id: leader.map(|b| b.id.clone()),
        leader_name: leader.map(|b| b.name.clone()),
        leader_stage: leader.map(|b| b.reached_label.clone()),
        furthest_stage,
        total_testers,
        total_reports,
        ranked_count,
        testing_count,
        pinned,
        scout_summary,
        scout_last_run,
        builds,
        upstream_changes,
        news,
        headlines,
    })
}

fn parse_community_build(
    id: &str,
    b: &Value,
    status: &str,
    effort_by_id: &HashMap<String, &Value>,
) -> Option<PortWatchBuild> {
    // Prefer `modes.on` if full lab metrics live there, else top-level entry.
    let mode_on = b.pointer("/modes/on");
    let view = if mode_on.and_then(|m| m.get("lab")).is_some() {
        mode_on.unwrap()
    } else {
        b
    };

    let lab = view.get("lab").or_else(|| b.get("lab"));
    let score = lab
        .and_then(|l| l.get("score"))
        .and_then(|v| v.as_f64())
        .or_else(|| mode_on.and_then(|m| m.get("score")).and_then(|v| v.as_f64()))
        .unwrap_or(0.0);

    let playable = lab
        .and_then(|l| l.get("playable"))
        .and_then(|v| v.as_bool())
        .unwrap_or(score >= 30.0);

    let reached = lab
        .and_then(|l| l.get("reached"))
        .and_then(|v| v.as_str())
        .unwrap_or(if playable { "playable" } else { "groundwork" })
        .to_string();

    let gta = view.get("gta").or_else(|| b.get("gta"));
    let fps = gta
        .and_then(|g| g.get("fps"))
        .and_then(|v| v.as_f64())
        .or_else(|| mode_on.and_then(|m| m.get("fps")).and_then(|v| v.as_f64()));
    let render_pct = gta
        .and_then(|g| g.get("render"))
        .and_then(|v| v.as_f64())
        .or_else(|| mode_on.and_then(|m| m.get("render")).and_then(|v| v.as_f64()))
        .map(|r| (r * 100.0).clamp(0.0, 100.0));
    let vram_gb = gta.and_then(|g| g.get("vramGb")).and_then(|v| v.as_f64());
    let ram_gb = gta.and_then(|g| g.get("ramGb")).and_then(|v| v.as_f64());

    let tracks = lab.and_then(|l| l.get("tracks"));
    let perf_track = tracks
        .and_then(|t| t.get("perf"))
        .and_then(|v| v.as_f64())
        .unwrap_or_else(|| fps.map(|f| (f / 30.0).clamp(0.0, 1.0)).unwrap_or(0.0));
    let render_track = tracks
        .and_then(|t| t.get("renderCounted").or_else(|| t.get("render")))
        .and_then(|v| v.as_f64())
        .unwrap_or_else(|| render_pct.map(|p| (p / 100.0).clamp(0.0, 1.0)).unwrap_or(0.0));
    let memory_track = tracks
        .and_then(|t| t.get("memory"))
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);

    let step_ok = |key: &str| {
        gta.and_then(|g| g.get(key))
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0)
            >= 1.0
    };
    let ladder_steps = [
        step_ok("loads"),
        step_ok("boots"),
        step_ok("menu"),
        step_ok("world"),
        step_ok("playable") || playable,
    ];

    let testers = mode_on
        .and_then(|m| m.get("testers"))
        .and_then(|v| v.as_u64())
        .or_else(|| b.get("testers").and_then(|v| v.as_u64()))
        .unwrap_or(0);
    let reports = b.get("reports").and_then(|v| v.as_u64()).unwrap_or(0);
    let with_evidence = b.get("withEvidence").and_then(|v| v.as_u64()).unwrap_or(0);
    let works_share = view
        .get("worksShare")
        .or_else(|| b.get("worksShare"))
        .and_then(|v| v.as_f64());
    let crashes_per_hour = view
        .get("crashesPerHour")
        .or_else(|| b.get("crashesPerHour"))
        .and_then(|v| v.as_f64());
    let burst = mode_on
        .and_then(|m| m.get("burst"))
        .and_then(|v| v.as_bool())
        .or_else(|| b.get("burst").and_then(|v| v.as_bool()))
        .unwrap_or(false);

    // Exact `modeCounts` rule from `lab-engine.js`:
    // needs >= 25 testers, not burst, and if playable all 3 tracks measured (`need.* == 0` or field present).
    let need = view.get("need").or_else(|| b.get("need"));
    let need_zero = |k: &str| {
        need.and_then(|n| n.get(k))
            .and_then(|v| v.as_u64())
            .is_some_and(|n| n == 0)
    };
    let missing_parts = playable
        && (!(fps.is_some() || need_zero("perf"))
            || !(render_pct.is_some() || need_zero("render"))
            || !(vram_gb.is_some() || ram_gb.is_some() || need_zero("memory")));

    let counts_in_race = status == "testing"
        && testers >= LAB_MIN_TESTERS
        && !burst
        && !missing_parts
        && lab.and_then(|l| l.get("score")).and_then(|v| v.as_f64()).is_some();

    let fps_range = view
        .get("fpsRange")
        .or_else(|| b.get("fpsRange"))
        .and_then(|v| v.as_array())
        .and_then(|a| {
            if a.len() >= 2 {
                Some([a[0].as_f64()?, a[1].as_f64()?])
            } else {
                None
            }
        });

    let mut gpus: Vec<String> = Vec::new();
    if let Some(obj) = b.get("byVendor").and_then(|v| v.as_object()) {
        for (vendor, info) in obj {
            if info.get("reports").and_then(|v| v.as_u64()).unwrap_or(0) > 0 {
                gpus.push(vendor.clone());
            }
        }
        gpus.sort();
    }

    let mut oses: Vec<String> = Vec::new();
    if let Some(obj) = b.get("byOs").and_then(|v| v.as_object()) {
        for (os, info) in obj {
            if info.get("reports").and_then(|v| v.as_u64()).unwrap_or(0) > 0 {
                oses.push(os.clone());
            }
        }
        oses.sort();
    }

    let mut features = BTreeMap::new();
    if let Some(obj) = b.get("features").and_then(|v| v.as_object()) {
        for (k, v) in obj {
            if let Some(f) = v.as_f64() {
                features.insert(k.clone(), f.clamp(0.0, 1.0));
            }
        }
    }

    let name = b
        .get("name")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(id)
        .to_string();
    let repo = b
        .get("repo")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let (repo_url, repo_host_label) = resolve_repo_url(repo.as_deref());

    let effort = b
        .get("effortId")
        .and_then(|v| v.as_str())
        .and_then(|eid| effort_by_id.get(eid).copied());
    let summary = effort
        .and_then(|e| e.get("summary"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let highlights = effort
        .and_then(|e| e.get("highlights"))
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    let blockers = effort
        .and_then(|e| e.get("blockers"))
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    let approach = effort
        .and_then(|e| e.get("approach"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let github_stars = effort
        .and_then(|e| e.pointer("/stats/stars"))
        .and_then(|v| v.as_u64());
    let dmca_url = effort
        .and_then(|e| e.pointer("/stats/dmca/url"))
        .and_then(|v| v.as_str())
        .filter(|u| validate_https_url(u).is_ok())
        .map(|s| s.to_string());

    if gpus.is_empty() {
        if let Some(arr) = effort.and_then(|e| e.get("gpu")).and_then(|v| v.as_array()) {
            for g in arr {
                if let Some(s) = g.as_str() {
                    gpus.push(s.to_string());
                }
            }
        }
    }

    let portwatch_url = format!("{PORTWATCH_BASE_URL}#lab-{id}");

    Some(PortWatchBuild {
        id: id.to_string(),
        name,
        repo,
        repo_url,
        repo_host_label,
        portwatch_url,
        rank: None,
        counts_in_race,
        status: status.to_string(),
        dev_verified: b
            .get("devVerified")
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
        burst,
        score: (score * 10.0).round() / 10.0,
        reached_label: milestone_label(&reached).to_string(),
        reached,
        playable,
        fps,
        fps_range,
        render_pct,
        vram_gb,
        ram_gb,
        perf_track,
        render_track,
        memory_track,
        ladder_steps,
        testers,
        reports,
        with_evidence,
        works_share,
        crashes_per_hour,
        gpus,
        oses,
        features,
        summary,
        highlights,
        blockers,
        approach,
        github_stars,
        dmca_url,
        delta_score: None,
        delta_fps: None,
        delta_rank: None,
        is_new: false,
        recently_updated: false,
        change_note: None,
        installed_locally: false,
        is_active_runner: false,
        matched_runner_ids: Vec::new(),
        matched_runner_names: Vec::new(),
    })
}

fn parse_news_item(n: &Value) -> Option<PortWatchNewsItem> {
    let id = n.get("id")?.as_str()?.to_string();
    let title = n.get("title")?.as_str()?.to_string();
    let date = n
        .get("date")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let published_at = n
        .get("publishedAt")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let category = n
        .get("category")
        .and_then(|v| v.as_str())
        .unwrap_or("Update")
        .to_string();
    let dek = n
        .get("dek")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let body = n
        .get("body")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|p| p.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    let sources = n
        .get("sources")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|s| {
                    let url = s.get("url")?.as_str()?;
                    validate_https_url(url).ok()?;
                    Some(NewsSource {
                        outlet: s
                            .get("outlet")
                            .and_then(|v| v.as_str())
                            .unwrap_or("Source")
                            .to_string(),
                        title: s
                            .get("title")
                            .and_then(|v| v.as_str())
                            .unwrap_or(url)
                            .to_string(),
                        url: url.to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    let valid_slug = !id.is_empty()
        && id.len() <= 80
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    let article_url = if valid_slug {
        Some(format!("{PORTWATCH_BASE_URL}news/{id}.html"))
    } else {
        None
    };

    Some(PortWatchNewsItem {
        id,
        date,
        published_at,
        category,
        title,
        dek,
        body,
        article_url,
        sources,
        by: n.get("by").and_then(|v| v.as_str()).map(|s| s.to_string()),
    })
}

/// Converts a PortWatch `repo` token (`owner/repo`, `host/owner/repo`, or `rad:<rid>@<node>`)
/// into a strictly validated HTTPS URL + clean host label.
pub fn resolve_repo_url(repo: Option<&str>) -> (Option<String>, Option<String>) {
    let Some(raw) = repo.map(str::trim).filter(|s| !s.is_empty()) else {
        return (None, None);
    };

    // Radicle: `rad:z...@node.example` or `rad:z...`
    if let Some(rest) = raw.strip_prefix("rad:") {
        let (rid, node) = match rest.split_once('@') {
            Some((r, n)) => (r, Some(n.to_ascii_lowercase())),
            None => (rest, None),
        };
        if rid.starts_with('z')
            && rid.len() >= 10
            && rid.chars().all(|c| c.is_ascii_alphanumeric())
        {
            let url = match node {
                Some(n)
                    if n.chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-')) =>
                {
                    format!("https://radicle.network/nodes/{n}/rad:{rid}")
                }
                _ => format!("https://radicle.network/rad:{rid}"),
            };
            if validate_https_url(&url).is_ok() {
                return (Some(url), Some("Radicle".to_string()));
            }
        }
        return (None, None);
    }

    let parts: Vec<&str> = raw.split('/').collect();
    if parts.len() == 2
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-')))
    {
        let url = format!("https://github.com/{}/{}", parts[0], parts[1]);
        if validate_https_url(&url).is_ok() {
            return (Some(url), Some("GitHub".to_string()));
        }
    } else if parts.len() == 3
        && parts[0].contains('.')
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-')))
    {
        let host_low = parts[0].to_ascii_lowercase();
        let url = format!("https://{host_low}/{}/{}", parts[1], parts[2]);
        if validate_https_url(&url).is_ok() {
            let clean_label = host_low
                .strip_prefix("git.")
                .unwrap_or(&host_low)
                .split('.')
                .next()
                .unwrap_or(&host_low);
            let mut chars = clean_label.chars();
            let title = match chars.next() {
                Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
                None => "Source".to_string(),
            };
            return (Some(url), Some(title));
        }
    }

    (None, None)
}

fn milestone_order(key: &str) -> usize {
    match key {
        "loads" => 1,
        "boots" => 2,
        "menu" => 3,
        "world" => 4,
        "playable" => 5,
        "complete" => 6,
        _ => 0,
    }
}

fn milestone_label_by_order(order: usize) -> &'static str {
    match order {
        1 => "Exe Runs",
        2 => "First Frame",
        3 => "Main Menu",
        4 => "In the World",
        5 => "Playable",
        6 => "Complete",
        _ => "Groundwork",
    }
}

pub fn milestone_label(key: &str) -> &'static str {
    match key {
        "loads" => "Exe Runs",
        "boots" => "First Frame",
        "menu" => "Main Menu",
        "world" => "In the World",
        "playable" => "Playable",
        "complete" => "Complete",
        _ => "Groundwork",
    }
}

// =============================================================================
// Snapshot Diff Computation (What Changed Tracker)
// =============================================================================

/// Diffs a newly parsed `next` snapshot against `prev`, mutating per-build delta badges
/// onto `next.builds` and prepending structured `TrackedDiffEntry` records onto history.
pub fn compute_snapshot_diff(
    prev: Option<&PortWatchSnapshot>,
    next: &mut PortWatchSnapshot,
    existing_history: &[TrackedDiffEntry],
    now_utc: &str,
) -> PortWatchDiff {
    let mut new_projects: Vec<String> = Vec::new();
    let mut updated_projects: Vec<String> = Vec::new();
    let mut new_entries: Vec<TrackedDiffEntry> = Vec::new();
    let mut new_pinned = false;

    if let Some(prev_snap) = prev {
        let prev_map: HashMap<&str, &PortWatchBuild> = prev_snap
            .builds
            .iter()
            .map(|b| (b.id.as_str(), b))
            .collect();

        for b in &mut next.builds {
            match prev_map.get(b.id.as_str()) {
                None => {
                    if b.status == "testing" {
                        b.is_new = true;
                        b.recently_updated = true;
                        let note = if let Some(rank) = b.rank {
                            format!("New ranked build (#{rank}, {:.1}%)", b.score)
                        } else {
                            format!("Added to PortWatch testing ({:.1}%)", b.score)
                        };
                        b.change_note = Some(note.clone());
                        new_projects.push(b.id.clone());
                        new_entries.push(TrackedDiffEntry {
                            id: format!("{now_utc}:new_project:{}", b.id),
                            detected_at_utc: now_utc.to_string(),
                            kind: "new_project".to_string(),
                            target_id: b.id.clone(),
                            target_name: b.name.clone(),
                            summary: note,
                            delta_score: Some(b.score),
                            delta_fps: b.fps,
                        });
                    }
                }
                Some(old) => {
                    let mut notes: Vec<String> = Vec::new();
                    let d_score = ((b.score - old.score) * 10.0).round() / 10.0;
                    let d_fps = match (b.fps, old.fps) {
                        (Some(nf), Some(of)) => {
                            let d = ((nf - of) * 10.0).round() / 10.0;
                            if d.abs() >= 0.5 { Some(d) } else { None }
                        }
                        (Some(nf), None) if nf > 0.0 => Some(nf),
                        _ => None,
                    };
                    let d_rank = match (old.rank, b.rank) {
                        (Some(or), Some(nr)) if or != nr => Some((or as i32) - (nr as i32)),
                        _ => None,
                    };

                    if d_score.abs() >= 0.1 {
                        b.delta_score = Some(d_score);
                        notes.push(format!(
                            "Score {:+.1}% ({:.1}% -> {:.1}%)",
                            d_score, old.score, b.score
                        ));
                    }
                    if let Some(df) = d_fps {
                        b.delta_fps = Some(df);
                        notes.push(format!("FPS {:+.1}", df));
                    }
                    if let Some(dr) = d_rank {
                        b.delta_rank = Some(dr);
                        if let (Some(or), Some(nr)) = (old.rank, b.rank) {
                            notes.push(format!("Rank #{or} -> #{nr}"));
                        }
                    } else if old.rank.is_none() && b.rank.is_some() {
                        notes.push(format!("Entered Ranked Ladder at #{}", b.rank.unwrap()));
                    }
                    if milestone_order(&b.reached) > milestone_order(&old.reached) {
                        notes.push(format!(
                            "Milestone: {} -> {}",
                            old.reached_label, b.reached_label
                        ));
                    }
                    if b.status != old.status {
                        notes.push(format!("Status: {} -> {}", old.status, b.status));
                    }

                    if !notes.is_empty() {
                        b.recently_updated = true;
                        let joined = notes.join(" · ");
                        b.change_note = Some(joined.clone());
                        updated_projects.push(b.id.clone());

                        let kind = if milestone_order(&b.reached) > milestone_order(&old.reached) {
                            "milestone"
                        } else if b.status != old.status {
                            "status_change"
                        } else if d_score >= 0.1 {
                            "score_up"
                        } else if d_score <= -0.1 {
                            "score_down"
                        } else if d_rank.is_some() || (old.rank.is_none() && b.rank.is_some()) {
                            "rank_change"
                        } else {
                            "fps_change"
                        };

                        new_entries.push(TrackedDiffEntry {
                            id: format!("{now_utc}:{kind}:{}", b.id),
                            detected_at_utc: now_utc.to_string(),
                            kind: kind.to_string(),
                            target_id: b.id.clone(),
                            target_name: b.name.clone(),
                            summary: joined,
                            delta_score: b.delta_score,
                            delta_fps: b.delta_fps,
                        });
                    }
                }
            }
        }

        // Check for updated pinned announcement
        if let Some(ref next_pin) = next.pinned {
            let changed = match prev_snap.pinned.as_ref() {
                None => true,
                Some(old_pin) => {
                    old_pin.text != next_pin.text || old_pin.updated != next_pin.updated
                }
            };
            if changed {
                new_pinned = true;
                new_entries.push(TrackedDiffEntry {
                    id: format!(
                        "{now_utc}:new_pinned:{}",
                        next_pin.updated.as_deref().unwrap_or("pinned")
                    ),
                    detected_at_utc: now_utc.to_string(),
                    kind: "new_pinned".to_string(),
                    target_id: "pinned".to_string(),
                    target_name: format!("Pinned by {}", next_pin.name),
                    summary: truncate_str(&next_pin.text, 120),
                    delta_score: None,
                    delta_fps: None,
                });
            }
        }

        // Check for newly published PortWatch news articles
        let prev_news_ids: HashSet<&str> =
            prev_snap.news.iter().map(|n| n.id.as_str()).collect();
        for item in next.news.iter().take(5) {
            if !prev_news_ids.contains(item.id.as_str()) {
                new_entries.push(TrackedDiffEntry {
                    id: format!("{now_utc}:new_news:{}", item.id),
                    detected_at_utc: now_utc.to_string(),
                    kind: "new_news".to_string(),
                    target_id: item.id.clone(),
                    target_name: format!("News ({})", item.category),
                    summary: item.title.clone(),
                    delta_score: None,
                    delta_fps: None,
                });
            }
        }
    } else if next.pinned.is_some() {
        new_pinned = true;
    }

    let mut combined = new_entries;
    combined.extend(existing_history.iter().cloned());
    combined.truncate(MAX_DIFF_HISTORY);

    PortWatchDiff {
        new_projects,
        updated_projects,
        new_pinned,
        generated_at_utc: Some(now_utc.to_string()),
        changes: combined,
    }
}

fn truncate_str(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{head}...")
    } else {
        head
    }
}

// =============================================================================
// Local Runner Cross-Referencing (`runners:list`)
// =============================================================================

fn load_local_runners_best_effort(ctx: &AppContext) -> Vec<RunnerRecord> {
    let Ok(val) = crate::services::runners::handle("list", json!({ "rescan": false }), ctx) else {
        return Vec::new();
    };
    val.get("runners")
        .and_then(|v| serde_json::from_value::<Vec<RunnerRecord>>(v.clone()).ok())
        .unwrap_or_default()
}

fn summarize_unmatched_runners(local_runners: &[RunnerRecord]) -> LocalRunnersSummary {
    let active_runner_name = local_runners
        .iter()
        .find(|r| r.active)
        .map(|r| r.name.clone())
        .unwrap_or_else(|| "Hustler — Current Install".to_string());
    let items = local_runners
        .iter()
        .map(|r| LocalRunnerMatchInfo {
            runner_id: r.id.clone(),
            runner_name: r.name.clone(),
            is_active: r.active,
            is_builtin: r.is_builtin,
            matched_build_id: None,
            matched_build_name: None,
        })
        .collect();
    LocalRunnersSummary {
        total_local_runners: local_runners.len(),
        matched_portwatch_count: 0,
        active_runner_name,
        items,
    }
}

/// Cross-references locally installed runners against parsed PortWatch builds,
/// tagging matching builds with `installed_locally` / `is_active_runner`.
pub fn cross_reference_local_runners(
    builds: &mut [PortWatchBuild],
    local_runners: &[RunnerRecord],
) -> LocalRunnersSummary {
    for b in builds.iter_mut() {
        b.installed_locally = false;
        b.is_active_runner = false;
        b.matched_runner_ids.clear();
        b.matched_runner_names.clear();
    }

    let active_runner_name = local_runners
        .iter()
        .find(|r| r.active)
        .map(|r| r.name.clone())
        .unwrap_or_else(|| "Hustler — Current Install".to_string());

    let mut matched_build_ids: HashSet<String> = HashSet::new();
    let mut items: Vec<LocalRunnerMatchInfo> = Vec::with_capacity(local_runners.len());

    for runner in local_runners {
        let mut best_idx: Option<(usize, u32)> = None;
        for (idx, build) in builds.iter().enumerate() {
            let score = runner_match_score(runner, build);
            if score > 0 && best_idx.is_none_or(|(_, best)| score > best) {
                best_idx = Some((idx, score));
            }
        }

        if let Some((idx, _)) = best_idx {
            let b = &mut builds[idx];
            b.installed_locally = true;
            if runner.active {
                b.is_active_runner = true;
            }
            if !b.matched_runner_ids.iter().any(|x| x == &runner.id) {
                b.matched_runner_ids.push(runner.id.clone());
                b.matched_runner_names.push(runner.name.clone());
            }
            matched_build_ids.insert(b.id.clone());
            items.push(LocalRunnerMatchInfo {
                runner_id: runner.id.clone(),
                runner_name: runner.name.clone(),
                is_active: runner.active,
                is_builtin: runner.is_builtin,
                matched_build_id: Some(b.id.clone()),
                matched_build_name: Some(b.name.clone()),
            });
        } else {
            items.push(LocalRunnerMatchInfo {
                runner_id: runner.id.clone(),
                runner_name: runner.name.clone(),
                is_active: runner.active,
                is_builtin: runner.is_builtin,
                matched_build_id: None,
                matched_build_name: None,
            });
        }
    }

    LocalRunnersSummary {
        total_local_runners: local_runners.len(),
        matched_portwatch_count: matched_build_ids.len(),
        active_runner_name,
        items,
    }
}

fn norm_slug(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

fn runner_match_score(runner: &RunnerRecord, build: &PortWatchBuild) -> u32 {
    let bid = norm_slug(&build.id);
    let bname = norm_slug(&build.name);
    if bid.is_empty() && bname.is_empty() {
        return 0;
    }

    let rname = norm_slug(&runner.name);
    let rid = norm_slug(&runner.id);
    let root_stem = std::path::Path::new(&runner.root_dir)
        .file_name()
        .and_then(|n| n.to_str())
        .map(norm_slug)
        .unwrap_or_default();
    let exe_stem = std::path::Path::new(&runner.exe_path)
        .file_stem()
        .and_then(|n| n.to_str())
        .map(norm_slug)
        .unwrap_or_default();

    // Direct exact slug match (highest confidence)
    for token in [&rname, &rid, &root_stem, &exe_stem] {
        if token.len() < 3 {
            continue;
        }
        if *token == bid || *token == bname {
            return if build.counts_in_race { 120 } else { 100 };
        }
    }

    // Substring match for multi-char unique build names (e.g. "vodka-rdna", "larp-more-better",
    // "pengvin", "darner", "kelvaroq", "tequila", "suspect", "coroq")
    for token in [&rname, &root_stem, &exe_stem] {
        if token.len() < 4 {
            continue;
        }
        if (bid.len() >= 5 && token.contains(&bid)) || (bname.len() >= 5 && token.contains(&bname)) {
            return if build.counts_in_race { 90 } else { 75 };
        }
    }

    // RunnerKind semantic family fallback (VODKA & LarpCity)
    match runner.kind {
        RunnerKind::Vodka => {
            let wants_rdna = rname.contains("rdna") || root_stem.contains("rdna");
            if wants_rdna && bid == "vodkardna" {
                return 115;
            }
            if !wants_rdna && bid == "vodka" {
                return 85;
            }
            if bid == "vodkardna" {
                return 70;
            }
        }
        RunnerKind::LarpDirect => {
            if (rname.contains("morebetter") || root_stem.contains("morebetter") || rname.contains("lmb"))
                && bid == "larpmorebetter"
            {
                return 115;
            }
            if (rname.contains("larpcity") || rname.contains("cnf") || root_stem.contains("larpcity") || root_stem.contains("cnflarp"))
                && (bid == "cnf" || bid == "larpcity")
            {
                return if build.counts_in_race { 110 } else { 80 };
            }
        }
        RunnerKind::HustlerParity => {
            if bid.contains("hustler") || bname.contains("hustler") {
                return 120;
            }
        }
        RunnerKind::CustomExe | RunnerKind::CustomCmd => {}
    }

    0
}

// =============================================================================
// Deterministic Offline Demo Snapshot (ONLY used in `--screenshot-view=portwatch`
// when `.launcher/portwatch-cache.json` is absent — ZERO outbound network!)
// =============================================================================

pub fn build_screenshot_demo_snapshot() -> (PortWatchSnapshot, PortWatchDiff) {
    let mut feats_top = BTreeMap::new();
    feats_top.insert("lighting".to_string(), 0.98);
    feats_top.insert("shadows".to_string(), 0.96);
    feats_top.insert("textures".to_string(), 0.97);
    feats_top.insert("characters".to_string(), 0.99);
    feats_top.insert("vegetation".to_string(), 0.98);
    feats_top.insert("water".to_string(), 0.99);
    feats_top.insert("sky".to_string(), 0.99);
    feats_top.insert("reflections".to_string(), 0.96);
    feats_top.insert("raytracing".to_string(), 0.95);
    feats_top.insert("vehicles".to_string(), 1.0);
    feats_top.insert("hud".to_string(), 0.99);

    let builds = vec![
        PortWatchBuild {
            id: "pengvin".to_string(),
            name: "PengVIn".to_string(),
            repo: Some("rad:z2K8fticzSEZb5PF9YDFk2GHY3V3b@iris.radicle.network".to_string()),
            repo_url: Some("https://radicle.network/nodes/iris.radicle.network/rad:z2K8fticzSEZb5PF9YDFk2GHY3V3b".to_string()),
            repo_host_label: Some("Radicle".to_string()),
            portwatch_url: "https://portwatch-vi.xyz/#lab-pengvin".to_string(),
            rank: Some(1),
            counts_in_race: true,
            status: "testing".to_string(),
            dev_verified: true,
            burst: false,
            score: 97.2,
            reached: "playable".to_string(),
            reached_label: "Playable".to_string(),
            playable: true,
            fps: Some(36.3),
            fps_range: Some([35.3, 37.4]),
            render_pct: Some(99.0),
            vram_gb: Some(11.0),
            ram_gb: Some(10.0),
            perf_track: 1.0,
            render_track: 0.99,
            memory_track: 0.82,
            ladder_steps: [true, true, true, true, true],
            testers: 248,
            reports: 274,
            with_evidence: 54,
            works_share: Some(0.95),
            crashes_per_hour: Some(0.11),
            gpus: vec!["AMD".to_string(), "NVIDIA".to_string()],
            oses: vec!["Linux".to_string(), "Windows".to_string()],
            features: feats_top.clone(),
            summary: Some("Leading community compatibility build with verified 1440p->4K RT-ON performance above 36 FPS.".to_string()),
            highlights: vec![
                "99% visual fidelity parity on RTX 4070 / Ryzen 7 7700X reference baseline".to_string(),
                "0.11 crashes/hr across 248 verified PortWatch Lab testers".to_string(),
            ],
            blockers: vec!["VRAM usage averages 11.0 GB at 1440p->4K RT ON".to_string()],
            approach: Some("Compatibility layer".to_string()),
            github_stars: None,
            dmca_url: None,
            delta_score: Some(1.4),
            delta_fps: Some(2.1),
            delta_rank: None,
            is_new: false,
            recently_updated: true,
            change_note: Some("Score +1.4% (95.8% -> 97.2%) · FPS +2.1".to_string()),
            installed_locally: false,
            is_active_runner: false,
            matched_runner_ids: Vec::new(),
            matched_runner_names: Vec::new(),
        },
        PortWatchBuild {
            id: "larp-more-better".to_string(),
            name: "larp-more-better".to_string(),
            repo: Some("larp-more-better/larp-more-better".to_string()),
            repo_url: Some("https://github.com/larp-more-better/larp-more-better".to_string()),
            repo_host_label: Some("GitHub".to_string()),
            portwatch_url: "https://portwatch-vi.xyz/#lab-larp-more-better".to_string(),
            rank: Some(2),
            counts_in_race: true,
            status: "testing".to_string(),
            dev_verified: true,
            burst: false,
            score: 94.6,
            reached: "playable".to_string(),
            reached_label: "Playable".to_string(),
            playable: true,
            fps: Some(28.2),
            fps_range: Some([26.4, 30.1]),
            render_pct: Some(92.0),
            vram_gb: Some(9.8),
            ram_gb: Some(13.0),
            perf_track: 0.94,
            render_track: 0.92,
            memory_track: 0.86,
            ladder_steps: [true, true, true, true, true],
            testers: 221,
            reports: 256,
            with_evidence: 48,
            works_share: Some(0.93),
            crashes_per_hour: Some(0.15),
            gpus: vec!["AMD".to_string(), "NVIDIA".to_string()],
            oses: vec!["Windows".to_string()],
            features: feats_top.clone(),
            summary: Some("Larp-derived Windows port with sub-10 GB VRAM footprint and strong NVIDIA + AMD stability.".to_string()),
            highlights: vec!["9.8 GB VRAM average at 1440p->4K RT ON".to_string()],
            blockers: Vec::new(),
            approach: Some("Compatibility layer".to_string()),
            github_stars: Some(412),
            dmca_url: None,
            delta_score: Some(0.8),
            delta_fps: Some(1.3),
            delta_rank: Some(1),
            is_new: false,
            recently_updated: true,
            change_note: Some("Score +0.8% · Rank #3 -> #2".to_string()),
            installed_locally: false,
            is_active_runner: false,
            matched_runner_ids: Vec::new(),
            matched_runner_names: Vec::new(),
        },
        PortWatchBuild {
            id: "vodka-rdna".to_string(),
            name: "vodka-rdna".to_string(),
            repo: None,
            repo_url: None,
            repo_host_label: None,
            portwatch_url: "https://portwatch-vi.xyz/#lab-vodka-rdna".to_string(),
            rank: Some(3),
            counts_in_race: true,
            status: "testing".to_string(),
            dev_verified: false,
            burst: false,
            score: 90.6,
            reached: "playable".to_string(),
            reached_label: "Playable".to_string(),
            playable: true,
            fps: Some(32.5),
            fps_range: Some([30.2, 34.8]),
            render_pct: Some(81.0),
            vram_gb: Some(13.2),
            ram_gb: Some(11.0),
            perf_track: 1.0,
            render_track: 0.81,
            memory_track: 0.68,
            ladder_steps: [true, true, true, true, true],
            testers: 119,
            reports: 141,
            with_evidence: 29,
            works_share: Some(0.91),
            crashes_per_hour: Some(0.08),
            gpus: vec!["AMD".to_string()],
            oses: vec!["Linux".to_string(), "Windows".to_string()],
            features: feats_top,
            summary: Some("RDNA-tuned VODKA branch with 32.5 FPS average and 0.08 crashes/hr.".to_string()),
            highlights: vec!["Lowest crash rate among top-tier AMD builds (0.08/hr)".to_string()],
            blockers: Vec::new(),
            approach: Some("Compatibility layer".to_string()),
            github_stars: None,
            dmca_url: None,
            delta_score: None,
            delta_fps: None,
            delta_rank: None,
            is_new: false,
            recently_updated: false,
            change_note: None,
            installed_locally: false,
            is_active_runner: false,
            matched_runner_ids: Vec::new(),
            matched_runner_names: Vec::new(),
        },
        PortWatchBuild {
            id: "cnf".to_string(),
            name: "LarpCity".to_string(),
            repo: None,
            repo_url: None,
            repo_host_label: None,
            portwatch_url: "https://portwatch-vi.xyz/#lab-cnf".to_string(),
            rank: Some(4),
            counts_in_race: true,
            status: "testing".to_string(),
            dev_verified: false,
            burst: false,
            score: 27.0,
            reached: "world".to_string(),
            reached_label: "In the World".to_string(),
            playable: false,
            fps: None,
            fps_range: None,
            render_pct: None,
            vram_gb: None,
            ram_gb: None,
            perf_track: 0.0,
            render_track: 0.0,
            memory_track: 0.0,
            ladder_steps: [true, true, true, true, false],
            testers: 78,
            reports: 92,
            with_evidence: 14,
            works_share: Some(0.76),
            crashes_per_hour: Some(0.63),
            gpus: vec!["AMD".to_string(), "NVIDIA".to_string()],
            oses: vec!["Windows".to_string()],
            features: BTreeMap::new(),
            summary: Some("Community LarpCity runtime reaching open world rendering across Windows GPUs.".to_string()),
            highlights: Vec::new(),
            blockers: Vec::new(),
            approach: Some("Compatibility layer".to_string()),
            github_stars: None,
            dmca_url: None,
            delta_score: None,
            delta_fps: None,
            delta_rank: None,
            is_new: true,
            recently_updated: true,
            change_note: Some("New ranked build (#4, 27.0%)".to_string()),
            installed_locally: false,
            is_active_runner: false,
            matched_runner_ids: Vec::new(),
            matched_runner_names: Vec::new(),
        },
    ];

    let snap = PortWatchSnapshot {
        community_updated: Some("2026-12-26T18:52:28Z".to_string()),
        tracker_updated: Some("2026-12-26T18:17:29Z".to_string()),
        overall_score: 97.2,
        overall_answer: "Mostly".to_string(),
        leader_id: Some("pengvin".to_string()),
        leader_name: Some("PengVIn".to_string()),
        leader_stage: Some("Playable".to_string()),
        furthest_stage: Some("Playable".to_string()),
        total_testers: 1831,
        total_reports: 2933,
        ranked_count: 4,
        testing_count: 4,
        pinned: Some(PinnedAnnouncement {
            show: true,
            name: "PortWatch VI".to_string(),
            text: "PortWatch Lab evaluates all builds at 1440p upscaled to 4K, Ray Tracing ON, No Frame Generation. Live tracking updates automatically once daily.".to_string(),
            updated: Some("2026-12-26T18:30:00Z".to_string()),
        }),
        scout_summary: Some("48 refreshed, 3 READMEs changed, 9 reviewed.".to_string()),
        scout_last_run: Some("2026-12-26T18:17:29Z".to_string()),
        builds,
        upstream_changes: vec![
            UpstreamChange {
                date: "2026-12-26".to_string(),
                kind: "up".to_string(),
                text: "PengVIn reached 97.2% (36.3 fps average at 1440p->4K RT ON).".to_string(),
            },
            UpstreamChange {
                date: "2026-12-25".to_string(),
                kind: "new".to_string(),
                text: "larp-more-better climbed to #2 overall with 221 verified testers.".to_string(),
            },
        ],
        news: vec![PortWatchNewsItem {
            id: "2026-12-08-mods-catalogue".to_string(),
            date: "2026-12-08".to_string(),
            published_at: Some("2026-12-08T12:12:00Z".to_string()),
            category: "Mods".to_string(),
            title: "New on PortWatch: a catalogue of GTA VI mods, tested on the ports".to_string(),
            dek: "Launchers, mod menus, multiplayer and more in one place, with testers reporting build compatibility.".to_string(),
            body: vec![
                "PortWatch tracks community tools, script hooks, and launchers alongside every PC compatibility build.".to_string(),
            ],
            article_url: Some("https://portwatch-vi.xyz/news/2026-12-08-mods-catalogue.html".to_string()),
            sources: Vec::new(),
            by: Some("announcement".to_string()),
        }],
        headlines: vec![PortWatchHeadline {
            title: "GTA 6 PC mod slashes load times by 67% across community launchers".to_string(),
            outlet: "Tom's Hardware".to_string(),
            url: "https://portwatch-vi.xyz/".to_string(),
            date: Some("2026-12-26T11:25:00Z".to_string()),
        }],
    };

    let diff = PortWatchDiff {
        new_projects: vec!["cnf".to_string()],
        updated_projects: vec!["pengvin".to_string(), "larp-more-better".to_string()],
        new_pinned: true,
        generated_at_utc: Some("2026-12-26T18:55:00Z".to_string()),
        changes: vec![
            TrackedDiffEntry {
                id: "demo:score_up:pengvin".to_string(),
                detected_at_utc: "2026-12-26T18:55:00Z".to_string(),
                kind: "score_up".to_string(),
                target_id: "pengvin".to_string(),
                target_name: "PengVIn".to_string(),
                summary: "Score +1.4% (95.8% -> 97.2%) · FPS +2.1".to_string(),
                delta_score: Some(1.4),
                delta_fps: Some(2.1),
            },
            TrackedDiffEntry {
                id: "demo:rank_change:larp-more-better".to_string(),
                detected_at_utc: "2026-12-26T18:55:00Z".to_string(),
                kind: "rank_change".to_string(),
                target_id: "larp-more-better".to_string(),
                target_name: "larp-more-better".to_string(),
                summary: "Score +0.8% · Rank #3 -> #2".to_string(),
                delta_score: Some(0.8),
                delta_fps: Some(1.3),
            },
            TrackedDiffEntry {
                id: "demo:new_project:cnf".to_string(),
                detected_at_utc: "2026-12-26T18:55:00Z".to_string(),
                kind: "new_project".to_string(),
                target_id: "cnf".to_string(),
                target_name: "LarpCity".to_string(),
                summary: "New ranked build (#4, 27.0%)".to_string(),
                delta_score: Some(27.0),
                delta_fps: None,
            },
        ],
    };

    (snap, diff)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::runners::discovery::{BinaryFingerprint, RunnerCapabilities, RunnerStatus};
    use crate::services::runners::{DataDirMode, RunnerSource};
    use std::sync::Arc;
    use tempfile::TempDir;

    fn sample_community_json() -> &'static [u8] {
        br#"{
          "updated": "2026-12-26T18:52:28Z",
          "totals": { "testers": 1831, "reports": 2933 },
          "builds": {
            "pengvin": {
              "name": "PengVIn",
              "repo": "rad:z2K8fticzSEZb5PF9YDFk2GHY3V3b@iris.radicle.network",
              "devVerified": true,
              "status": "testing",
              "testers": 248,
              "reports": 274,
              "withEvidence": 54,
              "worksShare": 0.95,
              "crashesPerHour": 0.11,
              "gta": { "loads": 1, "boots": 1, "menu": 1, "world": 1, "playable": 1, "fps": 36.3, "render": 0.99, "vramGb": 11, "ramGb": 10 },
              "lab": { "score": 97.2, "reached": "playable", "playable": true, "tracks": { "perf": 1, "render": 0.99, "renderCounted": 0.99, "memory": 0.82 } },
              "need": { "perf": 0, "cards": 0, "render": 0, "memory": 0 },
              "byVendor": { "AMD": { "reports": 232, "fps": 36.7 }, "NVIDIA": { "reports": 18, "fps": 25 } },
              "byOs": { "Windows": { "reports": 67, "fps": 36.7 }, "Linux": { "reports": 184, "fps": 36.2 } },
              "features": { "lighting": 0.98, "raytracing": 0.95 },
              "burst": false
            },
            "vodka-rdna": {
              "name": "vodka-rdna",
              "repo": null,
              "status": "testing",
              "testers": 119,
              "reports": 141,
              "gta": { "loads": 1, "boots": 1, "menu": 1, "world": 1, "playable": 1, "fps": 32.5, "render": 0.81, "vramGb": 13.2, "ramGb": 11 },
              "lab": { "score": 90.6, "reached": "playable", "playable": true, "tracks": { "perf": 1, "render": 0.81, "renderCounted": 0.81, "memory": 0.68 } },
              "need": { "perf": 0, "cards": 0, "render": 0, "memory": 0 },
              "byVendor": { "AMD": { "reports": 119, "fps": 32.5 } },
              "byOs": { "Windows": { "reports": 80, "fps": 32.5 } },
              "burst": false
            },
            "small-test": {
              "name": "SmallTest",
              "repo": "owner/small-test",
              "status": "testing",
              "testers": 12,
              "reports": 14,
              "gta": { "loads": 1, "boots": 1, "menu": 1, "world": 0, "playable": 0 },
              "lab": { "score": 18.0, "reached": "menu", "playable": false },
              "burst": false
            },
            "nuked-one": {
              "name": "NukedOne",
              "repo": "bad/nuked",
              "status": "testing",
              "testers": 99,
              "lab": { "score": 80.0, "reached": "playable", "playable": true },
              "gta": { "fps": 25.0, "render": 0.8, "vramGb": 10, "ramGb": 12 }
            }
          }
        }"#
    }

    fn sample_tracker_json() -> &'static [u8] {
        br#"{
          "updated": "2026-12-26T18:17:29Z",
          "scout": { "lastRun": "2026-12-26T18:17:29Z", "lastSummary": "48 refreshed" },
          "nukedBuilds": [{ "lab": "nuked-one", "name": "NukedOne", "cause": "dmca" }],
          "efforts": [],
          "changes": [{ "date": "2026-12-26", "kind": "up", "text": "PengVIn rose to 97.2%" }],
          "news": [{
            "id": "2026-12-26-update",
            "date": "2026-12-26",
            "publishedAt": "2026-12-26T10:00:00Z",
            "category": "Lab",
            "title": "Lab Milestone Reached",
            "dek": "Top builds pass 36 fps.",
            "body": ["Paragraph one."],
            "sources": [{ "outlet": "PortWatch", "title": "Details", "url": "https://portwatch-vi.xyz/" }]
          }],
          "headlines": [{ "title": "PC Port Progress", "outlet": "Tech", "link": "https://example.com/news", "date": "2026-12-26T08:00:00Z" }]
        }"#
    }

    fn sample_pinned_json() -> &'static [u8] {
        br#"{"show":true,"name":"nullish","text":"Holiday update live!","updated":"2026-12-24T18:30:00Z"}"#
    }

    fn make_mock_runner(id: &str, name: &str, kind: RunnerKind, active: bool) -> RunnerRecord {
        RunnerRecord {
            id: id.to_string(),
            name: name.to_string(),
            kind,
            source: RunnerSource::Discovered,
            status: RunnerStatus::Ready,
            is_builtin: kind == RunnerKind::HustlerParity,
            active,
            ready: true,
            version: None,
            version_label: None,
            release_number: None,
            root_dir: format!("C:\\Runners\\{id}"),
            exe_path: format!("C:\\Runners\\{id}\\runner.exe"),
            working_dir: format!("C:\\Runners\\{id}"),
            args: Vec::new(),
            env_overrides: BTreeMap::new(),
            auto_env: BTreeMap::new(),
            data_dir_mode: DataDirMode::RunnerLocal,
            notes: None,
            tags: Vec::new(),
            capabilities: RunnerCapabilities::default(),
            exe_fingerprint: BinaryFingerprint {
                file_name: "runner.exe".to_string(),
                path: format!("C:\\Runners\\{id}\\runner.exe"),
                exists: true,
                size_bytes: 1024,
                modified_utc: None,
                sha256: None,
            },
            companion_dll: None,
            interactive_console: false,
            scope_notice: None,
            compatibility_notes: Vec::new(),
            warnings: Vec::new(),
            created_at_utc: None,
            updated_at_utc: None,
        }
    }

    #[test]
    fn parses_real_portwatch_schema_ranks_correctly_and_excludes_nuked() {
        let snap = parse_portwatch_feeds(
            sample_community_json(),
            Some(sample_tracker_json()),
            Some(sample_pinned_json()),
        )
        .unwrap();

        assert_eq!(snap.ranked_count, 2);
        assert_eq!(snap.testing_count, 3);
        assert_eq!(snap.overall_score, 97.2);
        assert_eq!(snap.overall_answer, "Mostly");
        assert_eq!(snap.leader_name.as_deref(), Some("PengVIn"));
        assert_eq!(snap.total_testers, 1831);
        assert_eq!(snap.total_reports, 2933);
        assert!(snap.pinned.as_ref().is_some_and(|p| p.text == "Holiday update live!"));
        // Nuked build excluded completely
        assert!(!snap.builds.iter().any(|b| b.id == "nuked-one"));
        // Ranked order: #1 PengVIn, #2 vodka-rdna, unranked SmallTest (12 testers < 25)
        assert_eq!(snap.builds[0].id, "pengvin");
        assert_eq!(snap.builds[0].rank, Some(1));
        assert_eq!(snap.builds[0].repo_host_label.as_deref(), Some("Radicle"));
        assert_eq!(
            snap.builds[0].repo_url.as_deref(),
            Some("https://radicle.network/nodes/iris.radicle.network/rad:z2K8fticzSEZb5PF9YDFk2GHY3V3b")
        );
        assert_eq!(snap.builds[1].id, "vodka-rdna");
        assert_eq!(snap.builds[1].rank, Some(2));
        assert_eq!(snap.builds[2].id, "small-test");
        assert_eq!(snap.builds[2].rank, None);
        assert!(!snap.builds[2].counts_in_race);
    }

    #[test]
    fn snapshot_diff_detects_new_projects_score_deltas_and_pinned_changes() {
        let prev = parse_portwatch_feeds(
            sample_community_json(),
            Some(sample_tracker_json()),
            Some(sample_pinned_json()),
        )
        .unwrap();

        let mut next = prev.clone();
        // Mutate PengVIn score & FPS upward
        next.builds[0].score = 98.5;
        next.builds[0].fps = Some(38.1);
        // Add brand new build
        let mut added = next.builds[2].clone();
        added.id = "fresh-port".to_string();
        added.name = "FreshPort".to_string();
        added.score = 44.0;
        added.counts_in_race = true;
        added.rank = Some(3);
        next.builds.push(added);
        // Update pinned announcement
        next.pinned = Some(PinnedAnnouncement {
            show: true,
            name: "nullish".to_string(),
            text: "New year release!".to_string(),
            updated: Some("2026-12-31T00:00:00Z".to_string()),
        });

        let diff = compute_snapshot_diff(Some(&prev), &mut next, &[], "2026-12-27T00:00:00Z");
        assert_eq!(diff.new_projects, vec!["fresh-port".to_string()]);
        assert_eq!(diff.updated_projects, vec!["pengvin".to_string()]);
        assert!(diff.new_pinned);
        assert!(diff.changes.len() >= 3);

        let pengvin = next.builds.iter().find(|b| b.id == "pengvin").unwrap();
        assert!(pengvin.recently_updated);
        assert_eq!(pengvin.delta_score, Some(1.3));
        assert_eq!(pengvin.delta_fps, Some(1.8));
    }

    #[test]
    fn cross_references_local_runners_cleanly() {
        let mut snap = parse_portwatch_feeds(sample_community_json(), None, None).unwrap();
        let runners = vec![
            make_mock_runner("builtin-hustler", "Hustler — Current Install", RunnerKind::HustlerParity, true),
            make_mock_runner("vodka-rdna", "VODKA RDNA", RunnerKind::Vodka, false),
            make_mock_runner("custom-pengvin", "PengVIn Local", RunnerKind::CustomExe, false),
        ];

        let summary = cross_reference_local_runners(&mut snap.builds, &runners);
        assert_eq!(summary.total_local_runners, 3);
        assert_eq!(summary.matched_portwatch_count, 2);
        assert!(snap.builds.iter().find(|b| b.id == "vodka-rdna").unwrap().installed_locally);
        assert!(snap.builds.iter().find(|b| b.id == "pengvin").unwrap().installed_locally);
        assert!(!snap.builds.iter().find(|b| b.id == "small-test").unwrap().installed_locally);
    }

    #[test]
    fn schedule_intervals_next_check_math_and_url_safety() {
        assert_eq!(normalize_portwatch_interval("DAILY"), Some("daily"));
        assert_eq!(normalize_portwatch_interval("1h"), Some("1h"));
        assert_eq!(normalize_portwatch_interval("manual"), Some("manual"));
        assert_eq!(normalize_portwatch_interval("invalid"), None);

        assert_eq!(portwatch_interval_duration("manual"), None);
        assert_eq!(portwatch_interval_duration("1h"), Some(Duration::from_secs(3600)));
        assert_eq!(portwatch_interval_duration("6h"), Some(Duration::from_secs(21600)));
        assert_eq!(portwatch_interval_duration("12h"), Some(Duration::from_secs(43200)));
        assert_eq!(portwatch_interval_duration("daily"), Some(Duration::from_secs(86400)));
        assert_eq!(portwatch_interval_duration("weekly"), Some(Duration::from_secs(604800)));

        let next = compute_next_check_utc(
            Some("2026-12-26T12:00:00Z"),
            portwatch_interval_duration("daily"),
        )
        .unwrap();
        assert!(next.starts_with("2026-12-27T12:00:00"));

        let now = DateTime::parse_from_rfc3339("2026-12-26T18:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let rem = scheduler::duration_until_next_check(
            Some("2026-12-26T12:00:00Z"),
            Duration::from_secs(86400),
            now,
        );
        assert_eq!(rem, Duration::from_secs(18 * 3600));

        // URL validator allows HTTPS web pages and rejects http/file/binary downloads
        assert!(validate_portwatch_external_url("https://portwatch-vi.xyz/").is_ok());
        assert!(validate_portwatch_external_url("https://github.com/4lwayz/portwatch-vi").is_ok());
        assert!(validate_portwatch_external_url("http://portwatch-vi.xyz/").is_err());
        assert!(validate_portwatch_external_url("https://evil.example/payload.exe").is_err());
        assert!(validate_portwatch_external_url("https://evil.example/archive.zip").is_err());
    }

    #[test]
    fn cache_roundtrip_ipc_schedule_mark_seen_and_scheduler_clean_shutdown() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("port");
        std::fs::create_dir_all(&root).unwrap();

        let ctx = Arc::new(AppContext::new_for_test(root));

        // Seed cache directly and verify get_state + unread count + mark_seen
        let (snap, diff) = build_screenshot_demo_snapshot();
        let seeded = PortWatchCache {
            schema: PORTWATCH_CACHE_SCHEMA.to_string(),
            last_checked_utc: Some("2026-12-26T18:55:00Z".to_string()),
            last_success_utc: Some("2026-12-26T18:55:00Z".to_string()),
            last_error: None,
            etags: PortWatchEtags {
                community: Some("\"etag-c\"".to_string()),
                tracker: Some("\"etag-t\"".to_string()),
                pinned: None,
            },
            snapshot: Some(snap),
            diff,
            last_seen_change_id: None,
            last_seen_pinned_updated: None,
        };
        save_cache(&ctx, &seeded).unwrap();
        let reloaded = load_cache(&ctx.paths);
        assert_eq!(reloaded.etags.community.as_deref(), Some("\"etag-c\""));
        assert_eq!(reloaded.diff.changes.len(), 3);

        let st = handle("get_state", json!({}), &ctx).unwrap();
        assert_eq!(st["enabled"], true);
        assert_eq!(st["update_interval"], "daily");
        assert_eq!(st["unread_count"], 3);
        assert_eq!(st["unseen_pinned"], true);

        let after_seen = handle("mark_seen", json!({}), &ctx).unwrap();
        assert_eq!(after_seen["unread_count"], 0);
        assert_eq!(after_seen["unseen_pinned"], false);

        // Update schedule to manual & disabled so scheduler stays strictly offline during test
        let sched = handle(
            "set_schedule",
            json!({ "enabled": false, "interval": "manual" }),
            &ctx,
        )
        .unwrap();
        assert_eq!(sched["enabled"], false);
        assert_eq!(sched["interval"], "manual");
        assert!(sched["next_check_utc"].is_null());

        let prefs = load_prefs(&ctx.paths);
        assert!(!prefs.portwatch_enabled);
        assert_eq!(prefs.portwatch_update_interval, "manual");

        // Start & stop Condvar scheduler cleanly (must join promptly with zero leaks)
        ctx.portwatch_scheduler.start(Arc::clone(&ctx));
        assert!(ctx.portwatch_scheduler.is_running());
        ctx.portwatch_scheduler.notify_schedule_changed();
        ctx.portwatch_scheduler.stop_and_join();
        assert!(!ctx.portwatch_scheduler.is_running());
    }
}
