use crate::core::config_io::{WritePolicy, atomic_write_bytes, sha256_bytes};
use crate::core::paths::LauncherPaths;
use crate::ipc::dispatch::AppContext;
use crate::ipc::protocol::{ApiError, ApiResult};
use crate::services::runners::{DataDirMode, RunnerKind};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

pub const RUNNERS_SCHEMA: &str = "gta6hust.runners.v1";
pub const BUILTIN_HUSTLER_ID: &str = "builtin-hustler";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomRunnerEntry {
    pub id: String,
    pub name: String,
    pub kind: RunnerKind,
    pub root_dir: String,
    pub exe_path: String,
    pub working_dir: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env_overrides: BTreeMap<String, String>,
    #[serde(default = "default_runner_local")]
    pub data_dir_mode: DataDirMode,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    pub created_at_utc: String,
    pub updated_at_utc: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RunnerOverride {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data_dir_mode: Option<DataDirMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub args: Option<Vec<String>>,
    #[serde(default)]
    pub env_overrides: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunnersStore {
    #[serde(default = "default_schema")]
    pub schema: String,
    #[serde(default = "default_active_id")]
    pub active_runner_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_scan_utc: Option<String>,
    #[serde(default)]
    pub custom_runners: Vec<CustomRunnerEntry>,
    #[serde(default)]
    pub runner_overrides: BTreeMap<String, RunnerOverride>,
}

fn default_schema() -> String {
    RUNNERS_SCHEMA.to_string()
}

fn default_active_id() -> String {
    BUILTIN_HUSTLER_ID.to_string()
}

fn default_runner_local() -> DataDirMode {
    DataDirMode::RunnerLocal
}

impl Default for RunnersStore {
    fn default() -> Self {
        Self {
            schema: default_schema(),
            active_runner_id: default_active_id(),
            last_scan_utc: None,
            custom_runners: Vec::new(),
            runner_overrides: BTreeMap::new(),
        }
    }
}

/// Strictly read-only load: returns default state (`active_runner_id: "builtin-hustler"`)
/// without creating `.launcher/` or `runners.json` until a mutation occurs.
pub fn load_store(paths: &LauncherPaths) -> RunnersStore {
    let path = paths.runners_json();
    let Ok(text) = std::fs::read_to_string(&path) else {
        return RunnersStore::default();
    };
    let mut store: RunnersStore = serde_json::from_str(&text).unwrap_or_default();
    if store.schema.trim().is_empty() {
        store.schema = default_schema();
    }
    if store.active_runner_id.trim().is_empty() {
        store.active_runner_id = default_active_id();
    }
    store
}

/// Atomically persist `.launcher/runners.json` using the shared config writer.
pub fn save_store(ctx: &AppContext, store: &RunnersStore, reason: &str) -> ApiResult<()> {
    let bytes =
        serde_json::to_vec_pretty(store).map_err(|e| ApiError::internal(e.to_string()))?;
    let policy = WritePolicy::internal_state("runners", reason);
    atomic_write_bytes(ctx, &ctx.paths.runners_json(), &bytes, &policy)?;
    Ok(())
}

/// Stable deterministic ID for a discovered runner directory.
pub fn discovered_runner_id(kind: RunnerKind, canonical_root: &Path) -> String {
    let kind_slug = match kind {
        RunnerKind::HustlerParity => "hustler",
        RunnerKind::Vodka => "vodka",
        RunnerKind::LarpDirect => "larp",
        RunnerKind::CustomExe => "exe",
        RunnerKind::CustomCmd => "cmd",
    };
    let norm = canonical_root.to_string_lossy().to_ascii_lowercase();
    let digest = sha256_bytes(norm.as_bytes());
    format!("discovered-{kind_slug}-{}", &digest[..8])
}

/// Generate a unique slug-based ID for a newly added custom runner.
pub fn generate_custom_runner_id(
    name: &str,
    exe_path: &Path,
    existing: &[CustomRunnerEntry],
) -> String {
    let mut slug = String::new();
    let mut prev_dash = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !slug.is_empty() {
            slug.push('-');
            prev_dash = true;
        }
        if slug.len() >= 24 {
            break;
        }
    }
    let slug = slug.trim_matches('-');
    let slug = if slug.is_empty() { "runner" } else { slug };

    let seed = format!(
        "{}|{}|{}",
        name.to_ascii_lowercase(),
        exe_path.to_string_lossy().to_ascii_lowercase(),
        chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
    );
    let hash = sha256_bytes(seed.as_bytes());
    let base = format!("custom-{slug}-{}", &hash[..6]);
    if !existing.iter().any(|r| r.id == base) {
        return base;
    }
    for n in 2..=999 {
        let candidate = format!("{base}-{n}");
        if !existing.iter().any(|r| r.id == candidate) {
            return candidate;
        }
    }
    format!("custom-{}", &hash[..12])
}
