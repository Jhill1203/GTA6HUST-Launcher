pub mod discovery;
pub mod download;
pub mod store;

use crate::core::paths::{ConsoleTier, canonical_or_normalized, normalize_path};
use crate::ipc::dispatch::AppContext;
use crate::ipc::protocol::{ApiError, ApiResult};
use crate::services::runners::discovery::{
    BinaryFingerprint, DiscoveryOptions, DiscoveryOutput, RunnerCapabilities, RunnerRecord,
    RunnerStatus, build_custom_runner_record, detect_bin_dir, detect_interactive_script,
    discover_runners, external_scope_notice, has_forbidden_runner_segment,
    inspect_unregistered_path, probe_binary,
};
use crate::services::runners::store::{
    BUILTIN_HUSTLER_ID, CustomRunnerEntry, RunnerOverride, RunnersStore,
    generate_custom_runner_id, load_store, save_store,
};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunnerKind {
    HustlerParity,
    Vodka,
    LarpDirect,
    CustomExe,
    CustomCmd,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunnerSource {
    Builtin,
    Discovered,
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DataDirMode {
    Shared,
    RunnerLocal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EnvPolicy {
    /// Full Hustler `PLAY.cmd` parity baseline + overrides (`uses_hustler_parity == true`).
    HustlerBaseline,
    /// Strip stale `LARP_*`, pass only `LARP_GAME_DIR` + `env_overrides` (+ `LARP_DATA_DIR`
    /// only if user opted into `DataDirMode::Shared`) (#35.2 / #36.2).
    MinimalPlusOverrides,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolvedRunnerSpec {
    pub runner_id: String,
    pub runner_name: String,
    pub kind: RunnerKind,
    pub source: RunnerSource,
    pub is_builtin: bool,
    pub uses_hustler_parity: bool,
    pub env_policy: EnvPolicy,
    pub acquire_hustler_playing_lock: bool,
    pub interactive_console: bool,
    pub scope_notice: Option<String>,
    pub executable: PathBuf,
    pub raw_executable: PathBuf,
    pub working_dir: PathBuf,
    pub args: Vec<String>,
    pub root_dir: PathBuf,
    pub bin_dir: PathBuf,
    pub data_dir: PathBuf,
    pub other_data_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub logs_dir: PathBuf,
    pub env_overrides: BTreeMap<String, String>,
    pub data_dir_mode: DataDirMode,
    pub console_tier: ConsoleTier,
    pub watched_process_name: String,
    pub supports_no_native_mods: bool,
    pub supports_full_vanilla_swap: bool,
    pub warnings: Vec<String>,
}

// Re-export key public inspection types for callers & UI contracts.
pub use discovery::{RunnerCapabilities as Capabilities, RunnerRecord as Record};

static SCAN_CACHE: OnceLock<Mutex<HashMap<String, DiscoveryOutput>>> = OnceLock::new();

fn scan_cache() -> &'static Mutex<HashMap<String, DiscoveryOutput>> {
    SCAN_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn cache_key(ctx: &AppContext, include_local_appdata: bool) -> String {
    let root = canonical_or_normalized(ctx.paths.root())
        .to_string_lossy()
        .to_ascii_lowercase();
    format!("{root}|local={include_local_appdata}")
}

fn get_or_scan_discovery(
    ctx: &AppContext,
    store: &RunnersStore,
    rescan: bool,
    opts: DiscoveryOptions,
) -> DiscoveryOutput {
    let key = cache_key(ctx, opts.include_local_appdata);
    if !rescan && opts.extra_dirs.is_empty() && !opts.compute_sha256 {
        if let Ok(guard) = scan_cache().lock() {
            if let Some(cached) = guard.get(&key) {
                return cached.clone();
            }
        }
    }

    let output = discover_runners(
        &ctx.paths,
        &store.runner_overrides,
        &store.active_runner_id,
        &opts,
    );

    if opts.extra_dirs.is_empty() && !opts.compute_sha256 {
        if let Ok(mut guard) = scan_cache().lock() {
            guard.insert(key, output.clone());
        }
    }

    output
}

pub(crate) fn invalidate_cache_for_root(ctx: &AppContext) {
    let prefix = format!(
        "{}|",
        canonical_or_normalized(ctx.paths.root())
            .to_string_lossy()
            .to_ascii_lowercase()
    );
    if let Ok(mut guard) = scan_cache().lock() {
        guard.retain(|k, _| !k.starts_with(&prefix));
    }
}

fn assemble_runner_list(
    ctx: &AppContext,
    store: &RunnersStore,
    disc: &DiscoveryOutput,
    compute_custom_sha256: bool,
) -> (String, Vec<RunnerRecord>) {
    let mut runners = Vec::with_capacity(1 + disc.discovered.len() + store.custom_runners.len());
    runners.push(disc.builtin.clone());
    runners.extend(disc.discovered.iter().cloned());
    for entry in &store.custom_runners {
        runners.push(build_custom_runner_record(
            &ctx.paths,
            entry,
            store.active_runner_id == entry.id,
            compute_custom_sha256,
        ));
    }

    // Ensure exactly one runner is marked active; fall back to builtin-hustler if stored ID disappeared.
    let active_exists = runners.iter().any(|r| r.id == store.active_runner_id);
    let effective_active_id = if active_exists {
        store.active_runner_id.clone()
    } else {
        BUILTIN_HUSTLER_ID.to_string()
    };
    for r in &mut runners {
        r.active = r.id == effective_active_id;
    }

    (effective_active_id, runners)
}

/// Resolve the currently active runner using `console.txt` tier.
pub fn resolve_active_runner(ctx: &AppContext) -> ApiResult<ResolvedRunnerSpec> {
    let tier = ctx.paths.read_console_tier();
    resolve_active_runner_for_tier(ctx, tier)
}

/// Resolve the currently active runner for an explicit console tier (`SeriesX` or `SeriesS`).
pub fn resolve_active_runner_for_tier(
    ctx: &AppContext,
    tier: ConsoleTier,
) -> ApiResult<ResolvedRunnerSpec> {
    let store = load_store(&ctx.paths);
    let opts = DiscoveryOptions::default_for_paths(&ctx.paths);
    let disc = get_or_scan_discovery(ctx, &store, false, opts);
    let (active_id, runners) = assemble_runner_list(ctx, &store, &disc, false);

    let record = runners
        .into_iter()
        .find(|r| r.id == active_id)
        .unwrap_or(disc.builtin);

    Ok(build_resolved_spec(ctx, &record, tier))
}

pub(crate) fn build_resolved_spec(
    ctx: &AppContext,
    record: &RunnerRecord,
    tier: ConsoleTier,
) -> ResolvedRunnerSpec {
    let root_dir = PathBuf::from(&record.root_dir);
    let mut raw_executable = PathBuf::from(&record.exe_path);
    let working_dir = PathBuf::from(&record.working_dir);
    let mut warnings = record.warnings.clone();

    // Honor optional validated user executable override from Settings -> Game Paths
    if let Some(ref custom_exe_str) = crate::core::prefs::load_prefs(&ctx.paths).custom_executable_override {
        if let Ok(validated) =
            crate::services::settings::finder::validate_custom_executable_override(ctx, custom_exe_str)
        {
            raw_executable = validated;
        } else {
            warnings.push(format!(
                "Custom executable override `{custom_exe_str}` is missing or invalid; using default runner executable."
            ));
        }
    }

    let bin_dir = detect_bin_dir(&root_dir, &raw_executable);

    let uses_hustler_parity = record.kind == RunnerKind::HustlerParity;
    let env_policy = if uses_hustler_parity {
        EnvPolicy::HustlerBaseline
    } else {
        EnvPolicy::MinimalPlusOverrides
    };
    let acquire_hustler_playing_lock = record.is_builtin && uses_hustler_parity;

    let (data_dir, other_data_dir, cache_dir) = if record.is_builtin {
        (
            ctx.paths.data_dir(tier),
            ctx.paths.data_dir(tier.other()),
            ctx.paths.cache_dir(),
        )
    } else {
        match record.data_dir_mode {
            DataDirMode::Shared => (
                ctx.paths.data_dir(tier),
                ctx.paths.data_dir(tier.other()),
                ctx.paths.cache_dir(),
            ),
            DataDirMode::RunnerLocal => (
                root_dir.join(tier.data_folder_name()),
                root_dir.join(tier.other().data_folder_name()),
                root_dir.join("cache"),
            ),
        }
    };

    // Always route launcher-captured stdout/stderr logs to launcher's own logs_dir so Live Console works
    // for every runner without ever mutating external runner folders.
    let logs_dir = ctx.paths.logs_dir();

    let game_dir = ctx.paths.read_game_dir();
    let game_dir_str = game_dir
        .as_ref()
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    let game_exe_str = game_dir
        .as_ref()
        .map(|p| p.join("game_scarlett_master.exe").display().to_string())
        .unwrap_or_default();
    let console_arg = match tier {
        ConsoleTier::SeriesX => "series-x",
        ConsoleTier::SeriesS => "series-s",
    };

    let mut expanded_args: Vec<String> = record
        .args
        .iter()
        .map(|arg| {
            arg.replace("{game_exe}", &game_exe_str)
                .replace("{game_dir}", &game_dir_str)
                .replace("{data_dir}", &data_dir.display().to_string())
                .replace("{cache_dir}", &cache_dir.display().to_string())
                .replace("{console}", console_arg)
                .replace("{runner_root}", &root_dir.display().to_string())
        })
        .collect();

    // LarpCity / larp direct CLI: append `--console series-s` before `--` when Series S is chosen.
    if record.kind == RunnerKind::LarpDirect
        && tier == ConsoleTier::SeriesS
        && expanded_args.iter().any(|a| a == "--execute")
        && !expanded_args.iter().any(|a| a == "--console")
    {
        if let Some(pos) = expanded_args.iter().position(|a| a == "--") {
            expanded_args.insert(pos, "series-s".to_string());
            expanded_args.insert(pos, "--console".to_string());
        } else {
            expanded_args.push("--console".to_string());
            expanded_args.push("series-s".to_string());
        }
    }

    // Build discrete OS executable + args (never powershell -Command; safe quoting for spaces!)
    let ext_is_script = raw_executable
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "cmd" | "bat" | "ps1"));
    let (executable, final_args, interactive_console) = if record.kind == RunnerKind::CustomCmd || ext_is_script {
        wrap_script_command(&raw_executable, expanded_args, &mut warnings)
    } else {
        (raw_executable.clone(), expanded_args, false)
    };

    // Compose env_overrides honoring EnvPolicy (#35.2 / #36.2)
    let mut env_overrides = BTreeMap::new();
    if env_policy == EnvPolicy::MinimalPlusOverrides {
        // Auto-detected runner-local runtime paths (DLSS/Streamline/FSR/XeSS/LarpCity local data)
        for (k, v) in &record.auto_env {
            env_overrides.insert(k.clone(), v.clone());
        }
        // Only pass LARP_DATA_DIR pointing to Hustler's shared data if user explicitly opted into Shared
        if !record.is_builtin && record.data_dir_mode == DataDirMode::Shared {
            env_overrides.insert(
                "LARP_DATA_DIR".to_string(),
                data_dir.display().to_string(),
            );
        } else if record.kind == RunnerKind::LarpDirect
            && record.data_dir_mode == DataDirMode::RunnerLocal
            && env_overrides.contains_key("LARP_DATA_DIR")
        {
            // Keep LarpCity local data tier-aware (data vs data-series-s)
            env_overrides.insert(
                "LARP_DATA_DIR".to_string(),
                data_dir.display().to_string(),
            );
        }
        if tier == ConsoleTier::SeriesS
            && matches!(record.kind, RunnerKind::Vodka | RunnerKind::LarpDirect)
        {
            env_overrides
                .entry("LARP_CONSOLE".to_string())
                .or_insert_with(|| "series-s".to_string());
        }
    }
    // User's explicit per-runner env_overrides win over auto_env
    for (k, v) in &record.env_overrides {
        env_overrides.insert(k.clone(), v.clone());
    }

    let watched_process_name = raw_executable
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "larp.exe".to_string());

    let scope_notice = if record.is_builtin {
        None
    } else {
        Some(external_scope_notice(&record.name, ctx.paths.root()))
    };

    ResolvedRunnerSpec {
        runner_id: record.id.clone(),
        runner_name: record.name.clone(),
        kind: record.kind,
        source: record.source,
        is_builtin: record.is_builtin,
        uses_hustler_parity,
        env_policy,
        acquire_hustler_playing_lock,
        interactive_console,
        scope_notice,
        executable,
        raw_executable,
        working_dir,
        args: final_args,
        root_dir,
        bin_dir,
        data_dir,
        other_data_dir,
        cache_dir,
        logs_dir,
        env_overrides,
        data_dir_mode: record.data_dir_mode,
        console_tier: tier,
        watched_process_name,
        supports_no_native_mods: record.capabilities.supports_no_native_mods,
        supports_full_vanilla_swap: record.is_builtin,
        warnings,
    }
}

fn wrap_script_command(
    script_path: &Path,
    mut extra_args: Vec<String>,
    warnings: &mut Vec<String>,
) -> (PathBuf, Vec<String>, bool) {
    let ext = script_path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();

    if ext == "sh" {
        let mut args = vec![script_path.display().to_string()];
        args.append(&mut extra_args);
        (PathBuf::from("/bin/sh"), args, false)
    } else if ext == "ps1" {
        let ps = resolve_powershell_exe();
        let mut args = vec![
            "-NoProfile".to_string(),
            "-ExecutionPolicy".to_string(),
            "Bypass".to_string(),
            "-File".to_string(),
            script_path.display().to_string(),
        ];
        args.append(&mut extra_args);
        (ps, args, false)
    } else {
        let cmd = resolve_cmd_exe();
        let interactive = detect_interactive_script(script_path);
        if interactive
            && !warnings
                .iter()
                .any(|w| w.to_ascii_lowercase().contains("interactive"))
        {
            warnings.push("Interactive .cmd/.bat script detected (set /p, pause, or choice) — launcher will open a visible console window.".to_string());
        }
        let mut args = vec!["/C".to_string(), script_path.display().to_string()];
        args.append(&mut extra_args);
        (cmd, args, interactive)
    }
}

fn resolve_powershell_exe() -> PathBuf {
    if let Some(sys_root) = std::env::var_os("SystemRoot") {
        let p = PathBuf::from(sys_root)
            .join("System32")
            .join("WindowsPowerShell")
            .join("v1.0")
            .join("powershell.exe");
        if p.is_file() {
            return p;
        }
    }
    PathBuf::from("powershell.exe")
}

fn resolve_cmd_exe() -> PathBuf {
    if let Some(comspec) = std::env::var_os("ComSpec") {
        let p = PathBuf::from(comspec);
        if p.is_file() {
            return p;
        }
    }
    if let Some(sys_root) = std::env::var_os("SystemRoot") {
        let p = PathBuf::from(sys_root).join("System32").join("cmd.exe");
        if p.is_file() {
            return p;
        }
    }
    PathBuf::from("cmd.exe")
}

/// Top-level IPC handler for the `runners:*` namespace.
pub fn handle(op: &str, params: Value, ctx: &AppContext) -> ApiResult<Value> {
    match op {
        "list" => handle_list(params, ctx),
        "scan" => handle_scan(params, ctx),
        "set_active" => handle_set_active(params, ctx),
        "add_custom" => handle_add_custom(params, ctx),
        "update_custom" => handle_update_custom(params, ctx),
        "remove_custom" => handle_remove_custom(params, ctx),
        "inspect" => handle_inspect(params, ctx),
        "get_active_spec" => handle_get_active_spec(params, ctx),
        "list_catalog" => download::handle_list_catalog(ctx),
        "fetch_releases" => download::handle_fetch_releases(params, ctx),
        "download_runner" => download::handle_download_runner(params, ctx),
        "cancel_download" => download::handle_cancel_download(params),
        "set_download_threads" => download::handle_set_download_threads(params, ctx),
        other => Err(ApiError::not_found(format!(
            "Unknown runners command: runners:{other}"
        ))),
    }
}

fn handle_list(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    let rescan = params
        .get("rescan")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let mut opts = DiscoveryOptions::default_for_paths(&ctx.paths);
    if let Some(inc) = params.get("include_local_appdata").and_then(|v| v.as_bool()) {
        opts.include_local_appdata = inc;
    }

    let store = load_store(&ctx.paths);
    let disc = get_or_scan_discovery(ctx, &store, rescan, opts);
    let (active_id, runners) = assemble_runner_list(ctx, &store, &disc, false);
    let active_runner = runners.iter().find(|r| r.id == active_id).cloned();

    Ok(json!({
        "active_runner_id": active_id,
        "active_runner": active_runner,
        "runners": runners,
        "last_scan_utc": disc.scanned_at_utc,
        "scan_roots": disc.scan_roots,
        "game_dir": ctx.paths.read_game_dir().map(|p| p.display().to_string()),
    }))
}

fn handle_scan(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    let mut opts = DiscoveryOptions::default_for_paths(&ctx.paths);
    if let Some(inc) = params.get("include_local_appdata").and_then(|v| v.as_bool()) {
        opts.include_local_appdata = inc;
    }
    if let Some(arr) = params.get("extra_dirs").and_then(|v| v.as_array()) {
        for item in arr {
            if let Some(s) = item.as_str() {
                let p = PathBuf::from(s.trim());
                if !s.trim().is_empty() && p.is_dir() {
                    opts.extra_dirs.push(p);
                }
            }
        }
    }

    let store = load_store(&ctx.paths);
    let disc = get_or_scan_discovery(ctx, &store, true, opts);
    let discovered_count = disc.discovered.len();
    let (active_id, runners) = assemble_runner_list(ctx, &store, &disc, false);
    let healthy_count = runners.iter().filter(|r| r.ready).count();
    let active_runner = runners.iter().find(|r| r.id == active_id).cloned();

    Ok(json!({
        "active_runner_id": active_id,
        "active_runner": active_runner,
        "runners": runners,
        "last_scan_utc": disc.scanned_at_utc,
        "scan_roots": disc.scan_roots,
        "game_dir": ctx.paths.read_game_dir().map(|p| p.display().to_string()),
        "discovered_count": discovered_count,
        "healthy_count": healthy_count,
    }))
}

fn handle_set_active(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    if ctx.locks.is_game_running() {
        return Err(ApiError::locked(
            "Cannot switch active runner while the game is running.",
        ));
    }

    let runner_id = params
        .get("runner_id")
        .or_else(|| params.get("id"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ApiError::validation("Missing `runner_id`"))?
        .to_string();

    let mut store = load_store(&ctx.paths);
    let opts = DiscoveryOptions::default_for_paths(&ctx.paths);
    let disc = get_or_scan_discovery(ctx, &store, false, opts);
    let (_, runners) = assemble_runner_list(ctx, &store, &disc, false);

    let mut target = runners
        .into_iter()
        .find(|r| r.id == runner_id)
        .ok_or_else(|| ApiError::not_found(format!("Runner not found: {runner_id}")))?;

    store.active_runner_id = runner_id.clone();
    store.last_scan_utc = Some(disc.scanned_at_utc);
    save_store(ctx, &store, "set_active_runner")?;
    invalidate_cache_for_root(ctx);

    target.active = true;
    let tier = ctx.paths.read_console_tier();
    let spec = build_resolved_spec(ctx, &target, tier);

    emit_runners_changed(ctx, &runner_id, &target, Some(&spec));

    Ok(json!({
        "active_runner_id": runner_id,
        "active_runner": target,
        "resolved_spec": spec,
    }))
}

fn handle_add_custom(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    let name = validate_runner_name(
        params
            .get("name")
            .and_then(|v| v.as_str())
            .ok_or_else(|| ApiError::validation("Missing runner `name`"))?,
    )?;
    let kind: RunnerKind = params
        .get("kind")
        .cloned()
        .map(serde_json::from_value)
        .transpose()
        .map_err(|e| ApiError::validation(format!("Invalid runner `kind`: {e}")))?
        .unwrap_or(RunnerKind::CustomExe);

    let raw_exe = params
        .get("exe_path")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ApiError::validation("Missing `exe_path`"))?;

    let raw_root = params
        .get("root_dir")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let (root_dir, exe_path) = resolve_and_validate_custom_paths(ctx, raw_root, raw_exe)?;

    let working_dir = match params
        .get("working_dir")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(w) => {
            let wp = normalize_path(&PathBuf::from(w));
            ctx.paths.assert_not_inside_game_dir(&wp)?;
            if has_forbidden_runner_segment(&wp) {
                return Err(ApiError::validation(format!(
                    "Refusing working directory inside backups/.disabled: {}",
                    wp.display()
                )));
            }
            wp
        }
        None => root_dir.clone(),
    };

    let bin = detect_bin_dir(&root_dir, &exe_path);
    let args = parse_optional_string_vec(params.get("args"))?
        .unwrap_or_else(|| discovery::default_args_for_kind(kind, &root_dir, &bin));
    let env_overrides = parse_env_map(params.get("env_overrides"))?;
    let data_dir_mode: DataDirMode = params
        .get("data_dir_mode")
        .cloned()
        .map(serde_json::from_value)
        .transpose()
        .map_err(|e| ApiError::validation(format!("Invalid `data_dir_mode`: {e}")))?
        .unwrap_or(DataDirMode::RunnerLocal);
    let notes = parse_optional_note(params.get("notes"));
    let tags = parse_optional_string_vec(params.get("tags"))?.unwrap_or_default();
    let set_active = params
        .get("set_active")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    if set_active && ctx.locks.is_game_running() {
        return Err(ApiError::locked(
            "Cannot activate new runner while the game is running.",
        ));
    }

    let mut store = load_store(&ctx.paths);
    let now = Utc::now().to_rfc3339();
    let id = generate_custom_runner_id(&name, &exe_path, &store.custom_runners);

    let entry = CustomRunnerEntry {
        id: id.clone(),
        name,
        kind,
        root_dir: root_dir.display().to_string(),
        exe_path: exe_path.display().to_string(),
        working_dir: working_dir.display().to_string(),
        args,
        env_overrides,
        data_dir_mode,
        notes,
        tags,
        created_at_utc: now.clone(),
        updated_at_utc: now,
    };

    store.custom_runners.push(entry.clone());
    if set_active {
        store.active_runner_id = id.clone();
    }
    save_store(ctx, &store, "add_custom_runner")?;
    invalidate_cache_for_root(ctx);

    let record = build_custom_runner_record(&ctx.paths, &entry, store.active_runner_id == id, false);
    let tier = ctx.paths.read_console_tier();
    if set_active {
        let spec = build_resolved_spec(ctx, &record, tier);
        emit_runners_changed(ctx, &store.active_runner_id, &record, Some(&spec));
    } else {
        let active_rec = current_active_record(ctx, &store);
        let spec = build_resolved_spec(ctx, &active_rec, tier);
        emit_runners_changed(ctx, &store.active_runner_id, &active_rec, Some(&spec));
    }

    Ok(json!({
        "runner": record,
        "active_runner_id": store.active_runner_id,
    }))
}

fn handle_update_custom(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    let id = params
        .get("id")
        .or_else(|| params.get("runner_id"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ApiError::validation("Missing runner `id`"))?
        .to_string();

    let mut store = load_store(&ctx.paths);
    if store.active_runner_id == id && ctx.locks.is_game_running() {
        return Err(ApiError::locked(
            "Cannot edit the active runner while the game is running.",
        ));
    }

    if let Some(pos) = store.custom_runners.iter().position(|r| r.id == id) {
        let mut entry = store.custom_runners[pos].clone();

        if let Some(n) = params.get("name").and_then(|v| v.as_str()) {
            entry.name = validate_runner_name(n)?;
        }
        if let Some(kv) = params.get("kind") {
            if !kv.is_null() {
                entry.kind = serde_json::from_value(kv.clone())
                    .map_err(|e| ApiError::validation(format!("Invalid `kind`: {e}")))?;
            }
        }

        let new_exe = params
            .get("exe_path")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let new_root = params
            .get("root_dir")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if new_exe.is_some() || new_root.is_some() {
            let exe_str = new_exe.unwrap_or(&entry.exe_path);
            let root_opt = new_root.or(Some(entry.root_dir.as_str()));
            let (root_dir, exe_path) = resolve_and_validate_custom_paths(ctx, root_opt, exe_str)?;
            entry.root_dir = root_dir.display().to_string();
            entry.exe_path = exe_path.display().to_string();
        }

        if let Some(w) = params
            .get("working_dir")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let wp = normalize_path(&PathBuf::from(w));
            ctx.paths.assert_not_inside_game_dir(&wp)?;
            if has_forbidden_runner_segment(&wp) {
                return Err(ApiError::validation(format!(
                    "Refusing working directory inside backups/.disabled: {}",
                    wp.display()
                )));
            }
            entry.working_dir = wp.display().to_string();
        }

        if let Some(args) = parse_optional_string_vec(params.get("args"))? {
            entry.args = args;
        }
        if params.get("env_overrides").is_some() {
            entry.env_overrides = parse_env_map(params.get("env_overrides"))?;
        }
        if let Some(dm) = params.get("data_dir_mode") {
            if !dm.is_null() {
                entry.data_dir_mode = serde_json::from_value(dm.clone())
                    .map_err(|e| ApiError::validation(format!("Invalid `data_dir_mode`: {e}")))?;
            }
        }
        if params.get("notes").is_some() {
            entry.notes = parse_optional_note(params.get("notes"));
        }
        if let Some(tags) = parse_optional_string_vec(params.get("tags"))? {
            entry.tags = tags;
        }
        entry.updated_at_utc = Utc::now().to_rfc3339();

        store.custom_runners[pos] = entry.clone();
        save_store(ctx, &store, "update_custom_runner")?;
        invalidate_cache_for_root(ctx);

        let record =
            build_custom_runner_record(&ctx.paths, &entry, store.active_runner_id == id, false);
        let active_rec = current_active_record(ctx, &store);
        let spec = build_resolved_spec(ctx, &active_rec, ctx.paths.read_console_tier());
        emit_runners_changed(ctx, &store.active_runner_id, &active_rec, Some(&spec));

        return Ok(json!({
            "runner": record,
            "active_runner_id": store.active_runner_id,
        }));
    }

    // Also allow saving per-runner overrides (data_dir_mode, args, env_overrides, notes, tags)
    // on builtin or discovered runners so users can customize any runner cleanly!
    let opts = DiscoveryOptions::default_for_paths(&ctx.paths);
    let disc = get_or_scan_discovery(ctx, &store, false, opts.clone());
    let (_, existing) = assemble_runner_list(ctx, &store, &disc, false);
    if !existing.iter().any(|r| r.id == id) {
        return Err(ApiError::not_found(format!("Runner not found: {id}")));
    }

    let mut ov = store.runner_overrides.remove(&id).unwrap_or_default();
    if let Some(dm) = params.get("data_dir_mode") {
        if !dm.is_null() {
            ov.data_dir_mode = Some(
                serde_json::from_value(dm.clone())
                    .map_err(|e| ApiError::validation(format!("Invalid `data_dir_mode`: {e}")))?,
            );
        }
    }
    if let Some(args_val) = params.get("args") {
        if args_val.is_null() {
            ov.args = None;
        } else {
            ov.args = parse_optional_string_vec(Some(args_val))?;
        }
    }
    if params.get("env_overrides").is_some() {
        ov.env_overrides = parse_env_map(params.get("env_overrides"))?;
    }
    if params.get("notes").is_some() {
        ov.notes = parse_optional_note(params.get("notes"));
    }
    if let Some(tags_val) = params.get("tags") {
        if tags_val.is_null() {
            ov.tags = None;
        } else {
            ov.tags = parse_optional_string_vec(Some(tags_val))?;
        }
    }

    store.runner_overrides.insert(id.clone(), ov);
    save_store(ctx, &store, "update_runner_override")?;
    invalidate_cache_for_root(ctx);

    let refreshed = get_or_scan_discovery(ctx, &store, true, opts);
    let (active_id, runners) = assemble_runner_list(ctx, &store, &refreshed, false);
    let updated = runners
        .iter()
        .find(|r| r.id == id)
        .cloned()
        .ok_or_else(|| ApiError::not_found(format!("Runner not found after update: {id}")))?;
    if let Some(active_rec) = runners.iter().find(|r| r.id == active_id) {
        let spec = build_resolved_spec(ctx, active_rec, ctx.paths.read_console_tier());
        emit_runners_changed(ctx, &active_id, active_rec, Some(&spec));
    }

    Ok(json!({
        "runner": updated,
        "active_runner_id": active_id,
    }))
}

fn handle_remove_custom(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    let id = params
        .get("id")
        .or_else(|| params.get("runner_id"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ApiError::validation("Missing runner `id`"))?
        .to_string();

    if id == BUILTIN_HUSTLER_ID {
        return Err(ApiError::validation(
            "Cannot remove the built-in Hustler runner.",
        ));
    }

    let mut store = load_store(&ctx.paths);
    let pos = store
        .custom_runners
        .iter()
        .position(|r| r.id == id)
        .ok_or_else(|| {
            ApiError::validation(format!(
                "Only user-registered custom runners can be removed (not `{id}`)."
            ))
        })?;

    if store.active_runner_id == id && ctx.locks.is_game_running() {
        return Err(ApiError::locked(
            "Cannot remove the active runner while the game is running.",
        ));
    }

    store.custom_runners.remove(pos);
    if store.active_runner_id == id {
        store.active_runner_id = BUILTIN_HUSTLER_ID.to_string();
    }
    save_store(ctx, &store, "remove_custom_runner")?;
    invalidate_cache_for_root(ctx);

    let active_rec = current_active_record(ctx, &store);
    let spec = build_resolved_spec(ctx, &active_rec, ctx.paths.read_console_tier());
    emit_runners_changed(ctx, &store.active_runner_id, &active_rec, Some(&spec));

    Ok(json!({
        "removed_id": id,
        "active_runner_id": store.active_runner_id,
        "active_runner": active_rec,
    }))
}

fn handle_inspect(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    // Mode A: Inspect an unregistered path (folder or exe/script) for smart auto-fill
    if let Some(raw_path) = params
        .get("path")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let p = normalize_path(&PathBuf::from(raw_path));
        if !p.exists() {
            return Err(ApiError::not_found(format!(
                "Path does not exist: {}",
                p.display()
            )));
        }
        ctx.paths.assert_not_inside_game_dir(&p)?;
        if has_forbidden_runner_segment(&p) {
            return Err(ApiError::validation(format!(
                "Refusing runner path inside backups/.disabled: {}",
                p.display()
            )));
        }
        if is_xbox_title_binary(&p) {
            return Err(ApiError::validation(
                "game_scarlett_master.exe is an Xbox Series binary and cannot be launched directly without a runner (Hustler/VODKA/larp).",
            ));
        }

        let (record, suggested) = inspect_unregistered_path(&ctx.paths, &p).ok_or_else(|| {
            ApiError::validation(format!(
                "No recognized GTA VI runner executable found in {}. Pick an .exe, .cmd, .bat, or .ps1 file directly.",
                p.display()
            ))
        })?;
        let tier = ctx.paths.read_console_tier();
        let spec = build_resolved_spec(ctx, &record, tier);
        return Ok(json!({
            "runner": record,
            "spec": spec,
            "suggested_custom": suggested,
        }));
    }

    // Mode B: Deep inspect an existing runner by ID (computes on-demand SHA-256!)
    let id = params
        .get("id")
        .or_else(|| params.get("runner_id"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ApiError::validation("Provide either `id` or `path` to runners:inspect"))?;

    let store = load_store(&ctx.paths);
    let opts = DiscoveryOptions::default_for_paths(&ctx.paths);
    let disc = get_or_scan_discovery(ctx, &store, false, opts);
    let (_, runners) = assemble_runner_list(ctx, &store, &disc, false);

    let mut record = runners
        .into_iter()
        .find(|r| r.id == id)
        .ok_or_else(|| ApiError::not_found(format!("Runner not found: {id}")))?;

    // Compute on-demand SHA-256 for executable & companion DLL strictly here (never in list/scan)
    let (exe_fp, exe_busy) = probe_binary(Path::new(&record.exe_path), true);
    record.exe_fingerprint = exe_fp;
    if exe_busy {
        record.status = RunnerStatus::BusyOrUnreadable;
        record.ready = false;
    }
    if let Some(ref mut dll) = record.companion_dll {
        let (dll_fp, _) = probe_binary(Path::new(&dll.path), true);
        *dll = dll_fp;
    }

    let tier = ctx.paths.read_console_tier();
    let spec = build_resolved_spec(ctx, &record, tier);

    Ok(json!({
        "runner": record,
        "spec": spec,
    }))
}

fn handle_get_active_spec(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    let tier = params
        .get("console")
        .and_then(|v| v.as_str())
        .and_then(ConsoleTier::from_str_opt)
        .unwrap_or_else(|| ctx.paths.read_console_tier());

    let store = load_store(&ctx.paths);
    let opts = DiscoveryOptions::default_for_paths(&ctx.paths);
    let disc = get_or_scan_discovery(ctx, &store, false, opts);
    let (active_id, runners) = assemble_runner_list(ctx, &store, &disc, false);
    let runner = runners
        .into_iter()
        .find(|r| r.id == active_id)
        .unwrap_or(disc.builtin);
    let spec = build_resolved_spec(ctx, &runner, tier);

    Ok(json!({
        "runner": runner,
        "spec": spec,
    }))
}

pub(crate) fn current_active_record(ctx: &AppContext, store: &RunnersStore) -> RunnerRecord {
    let opts = DiscoveryOptions::default_for_paths(&ctx.paths);
    let disc = get_or_scan_discovery(ctx, store, false, opts);
    let (active_id, runners) = assemble_runner_list(ctx, store, &disc, false);
    runners
        .into_iter()
        .find(|r| r.id == active_id)
        .unwrap_or(disc.builtin)
}

pub(crate) fn emit_runners_changed(
    ctx: &AppContext,
    active_id: &str,
    active_runner: &RunnerRecord,
    resolved_spec: Option<&ResolvedRunnerSpec>,
) {
    ctx.emitter.emit(
        "runners_changed",
        json!({
            "active_runner_id": active_id,
            "active_runner": active_runner,
            "resolved_spec": resolved_spec,
        }),
    );
}

fn validate_runner_name(raw: &str) -> ApiResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ApiError::validation("Runner name cannot be empty."));
    }
    if trimmed.chars().count() > 80 {
        return Err(ApiError::validation(
            "Runner name must be 80 characters or fewer.",
        ));
    }
    Ok(trimmed.to_string())
}

fn resolve_and_validate_custom_paths(
    ctx: &AppContext,
    raw_root: Option<&str>,
    raw_exe: &str,
) -> ApiResult<(PathBuf, PathBuf)> {
    let exe_in = PathBuf::from(raw_exe);
    let exe_path = if exe_in.is_absolute() {
        normalize_path(&exe_in)
    } else if let Some(r) = raw_root {
        normalize_path(&PathBuf::from(r).join(&exe_in))
    } else {
        return Err(ApiError::validation(
            "Relative `exe_path` requires a valid `root_dir`.",
        ));
    };

    let root_dir = match raw_root {
        Some(r) => normalize_path(&PathBuf::from(r)),
        None => exe_path
            .parent()
            .map(|p| p.to_path_buf())
            .ok_or_else(|| ApiError::validation("Unable to determine runner `root_dir`."))?,
    };

    // Hard safety guards (#35.4): never register paths inside <game-dir>, backups/, or .disabled/
    ctx.paths.assert_not_inside_game_dir(&exe_path)?;
    ctx.paths.assert_not_inside_game_dir(&root_dir)?;

    if has_forbidden_runner_segment(&exe_path) || has_forbidden_runner_segment(&root_dir) {
        return Err(ApiError::validation(format!(
            "Refusing runner inside backups/ or .disabled/ directory: {}",
            exe_path.display()
        )));
    }

    if is_xbox_title_binary(&exe_path) {
        return Err(ApiError::validation(
            "game_scarlett_master.exe is an Xbox Series binary and cannot be launched directly without a runner (Hustler/VODKA/larp).",
        ));
    }

    if !exe_path.is_file() {
        return Err(ApiError::validation(format!(
            "Runner executable does not exist or is not a file: {}",
            exe_path.display()
        )));
    }
    if !root_dir.is_dir() {
        return Err(ApiError::validation(format!(
            "Runner root directory does not exist: {}",
            root_dir.display()
        )));
    }

    Ok((root_dir, exe_path))
}

fn is_xbox_title_binary(path: &Path) -> bool {
    path.file_name()
        .map(|n| n.to_string_lossy().eq_ignore_ascii_case("game_scarlett_master.exe"))
        .unwrap_or(false)
}

fn parse_optional_string_vec(val: Option<&Value>) -> ApiResult<Option<Vec<String>>> {
    let Some(v) = val else { return Ok(None) };
    if v.is_null() {
        return Ok(None);
    }
    if let Some(arr) = v.as_array() {
        let mut out = Vec::with_capacity(arr.len());
        for item in arr {
            let s = item
                .as_str()
                .ok_or_else(|| ApiError::validation("Expected string items in array."))?;
            out.push(s.to_string());
        }
        return Ok(Some(out));
    }
    Err(ApiError::validation("Expected array of strings."))
}

fn parse_env_map(val: Option<&Value>) -> ApiResult<BTreeMap<String, String>> {
    let Some(v) = val else {
        return Ok(BTreeMap::new());
    };
    if v.is_null() {
        return Ok(BTreeMap::new());
    }
    let obj = v
        .as_object()
        .ok_or_else(|| ApiError::validation("`env_overrides` must be an object map."))?;
    let mut out = BTreeMap::new();
    for (k, val) in obj {
        let key = k.trim();
        if key.is_empty()
            || !key
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_')
            || key.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(true)
        {
            return Err(ApiError::validation(format!(
                "Invalid environment variable name: `{k}`"
            )));
        }
        let s = val
            .as_str()
            .ok_or_else(|| ApiError::validation(format!("Env value for `{k}` must be a string.")))?;
        if s.contains('\0') {
            return Err(ApiError::validation(format!(
                "Env value for `{k}` cannot contain NUL bytes."
            )));
        }
        out.insert(key.to_string(), s.to_string());
    }
    Ok(out)
}

fn parse_optional_note(val: Option<&Value>) -> Option<String> {
    val.and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
}

// Keep unused-import lint quiet for re-exported public structs
#[allow(dead_code)]
fn _assert_public_types_exist(_: Option<(BinaryFingerprint, RunnerCapabilities, RunnerOverride)>) {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::protocol::ErrorCode;
    use tempfile::TempDir;

    fn make_mock_workspace() -> (TempDir, PathBuf, PathBuf, PathBuf, PathBuf) {
        let tmp = TempDir::new().unwrap();
        let ws = tmp.path().join("drive_h");
        let game = ws.join("Grand Theft Auto VI").join("game");
        let hustler = ws.join("GTA6HUST");
        let vodka = ws.join("VODKA-Build");
        let larp = ws.join("LarpCity-1.3.1");

        // Mock game dir
        std::fs::create_dir_all(&game).unwrap();
        std::fs::write(game.join("game_scarlett_master.exe"), b"xbox-binary").unwrap();

        // Mock Hustler root
        std::fs::create_dir_all(hustler.join("bin").join("dlss")).unwrap();
        std::fs::create_dir_all(hustler.join("bin").join("streamline")).unwrap();
        std::fs::create_dir_all(hustler.join("bin").join("mods")).unwrap();
        std::fs::create_dir_all(hustler.join("backups").join("hustler_game-before-w4")).unwrap();
        std::fs::write(hustler.join("PLAY.cmd"), "@echo off\r\nset \"RELEASE=6\"\r\n").unwrap();
        std::fs::write(
            hustler.join("game-dir.txt"),
            format!("{}\r\n", game.display()),
        )
        .unwrap();
        std::fs::write(hustler.join("bin").join("made.txt"), "6\r\n").unwrap();
        std::fs::write(hustler.join("bin").join("larp.exe"), b"mock-hustler-larp").unwrap();
        std::fs::write(hustler.join("bin").join("hustler.exe"), b"mock-hustler").unwrap();
        std::fs::write(hustler.join("bin").join("hustler_game.dll"), b"mock-dll").unwrap();
        std::fs::write(hustler.join("bin").join("render.pack"), b"mock-pack").unwrap();
        std::fs::write(hustler.join("bin").join("dlss").join("nvngx_dlss.dll"), b"dlss").unwrap();
        std::fs::write(hustler.join("bin").join("streamline").join("sl.interposer.dll"), b"sl")
            .unwrap();
        std::fs::write(hustler.join("bin").join("mods").join("truekeys.dll"), b"tk").unwrap();
        std::fs::write(
            hustler
                .join("backups")
                .join("hustler_game-before-w4")
                .join("hustler_game.dll"),
            b"old-dll",
        )
        .unwrap();

        // Mock sibling VODKA install
        std::fs::create_dir_all(vodka.join("dlss")).unwrap();
        std::fs::create_dir_all(vodka.join("streamline")).unwrap();
        std::fs::create_dir_all(vodka.join("fsr")).unwrap();
        std::fs::write(vodka.join("vodka.exe"), b"mock-vodka-exe-bytes").unwrap();
        std::fs::write(vodka.join(".al-release.txt"), "tag=v0.9.2\nexe=vodka.exe\n").unwrap();
        std::fs::write(vodka.join("vise_core.dll"), b"mock-vise").unwrap();
        std::fs::write(vodka.join("vise-bundle.json"), r#"{"version":"0.9.10"}"#).unwrap();
        std::fs::write(vodka.join("dlss").join("nvngx_dlss.dll"), b"dlss").unwrap();
        std::fs::write(vodka.join("streamline").join("sl.interposer.dll"), b"sl").unwrap();

        // Mock sibling LarpCity install
        std::fs::create_dir_all(larp.join("bin").join("dlss")).unwrap();
        std::fs::create_dir_all(larp.join("bin").join("fsr")).unwrap();
        std::fs::write(
            larp.join("BUILD.txt"),
            "LarpCity v1.3.1 - Windows NVIDIA (FULL)\r\nBranch: release/v1.3.1\r\n",
        )
        .unwrap();
        std::fs::write(larp.join("options.ini"), "frame_rate = 60\r\n").unwrap();
        std::fs::write(larp.join("bin").join("larp.exe"), b"mock-larpcity-exe").unwrap();
        std::fs::write(larp.join("bin").join("dlss").join("nvngx_dlss.dll"), b"dlss").unwrap();

        // Non-runner sibling folder (should be ignored cleanly, never recursed!)
        let unrelated = ws.join("SteamLibrary").join("steamapps").join("common");
        std::fs::create_dir_all(&unrelated).unwrap();
        std::fs::write(unrelated.join("vodka.exe"), b"deep-decoy").unwrap();

        (tmp, hustler, vodka, larp, game)
    }

    #[test]
    fn discovery_finds_builtin_and_shallow_siblings_without_hashing_or_creating_launcher_dir() {
        let (_tmp, hustler, _vodka, _larp, _game) = make_mock_workspace();
        let ctx = AppContext::new_for_test(hustler.clone());

        let res = handle("list", json!({}), &ctx).unwrap();
        assert_eq!(res["active_runner_id"], BUILTIN_HUSTLER_ID);
        // Read-only list MUST NOT create .launcher/
        assert!(!hustler.join(".launcher").exists());

        let runners = res["runners"].as_array().unwrap();
        // Should find builtin Hustler + sibling VODKA + sibling LarpCity, and NOT deep SteamLibrary decoy
        assert_eq!(runners.len(), 3, "expected 3 runners, got: {runners:#?}");

        let builtin = runners.iter().find(|r| r["id"] == BUILTIN_HUSTLER_ID).unwrap();
        assert_eq!(builtin["kind"], "hustler_parity");
        assert_eq!(builtin["release_number"], 6);
        assert_eq!(builtin["ready"], true);
        assert!(builtin["exe_fingerprint"]["sha256"].is_null());

        let vodka = runners.iter().find(|r| r["kind"] == "vodka").unwrap();
        assert_eq!(vodka["version_label"], "v0.9.2");
        assert_eq!(vodka["data_dir_mode"], "runner_local");
        assert_eq!(vodka["capabilities"]["has_vise"], true);
        assert_eq!(vodka["capabilities"]["vise_version"], "0.9.10");
        assert!(vodka["exe_fingerprint"]["sha256"].is_null());

        let larp = runners.iter().find(|r| r["kind"] == "larp_direct").unwrap();
        assert_eq!(larp["version_label"], "LarpCity v1.3.1 - Windows NVIDIA (FULL)");
        assert_eq!(larp["data_dir_mode"], "runner_local");
        assert!(larp["scope_notice"].as_str().unwrap().contains("External runner"));

        // On-demand inspect DOES compute SHA-256
        let inspected = handle("inspect", json!({ "id": vodka["id"] }), &ctx).unwrap();
        let hash = inspected["runner"]["exe_fingerprint"]["sha256"]
            .as_str()
            .expect("sha256 populated on inspect");
        assert_eq!(hash.len(), 64);
    }

    #[test]
    fn switching_to_vodka_and_larp_enforces_minimal_env_policy_and_zero_external_lock() {
        let (_tmp, hustler, vodka_dir, larp_dir, game) = make_mock_workspace();
        let ctx = AppContext::new_for_test(hustler);

        let list = handle("list", json!({}), &ctx).unwrap();
        let runners = list["runners"].as_array().unwrap();
        let vodka_id = runners
            .iter()
            .find(|r| r["kind"] == "vodka")
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();
        let larp_id = runners
            .iter()
            .find(|r| r["kind"] == "larp_direct")
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();

        // Activate VODKA
        handle("set_active", json!({ "runner_id": vodka_id }), &ctx).unwrap();
        let spec = resolve_active_runner_for_tier(&ctx, ConsoleTier::SeriesX).unwrap();
        assert_eq!(spec.kind, RunnerKind::Vodka);
        assert!(!spec.is_builtin);
        assert!(!spec.uses_hustler_parity);
        assert_eq!(spec.env_policy, EnvPolicy::MinimalPlusOverrides);
        assert!(!spec.acquire_hustler_playing_lock);
        assert!(!spec.supports_full_vanilla_swap);
        assert!(spec.supports_no_native_mods);
        assert!(spec.scope_notice.is_some());
        assert_eq!(spec.data_dir_mode, DataDirMode::RunnerLocal);
        assert!(!spec.env_overrides.contains_key("LARP_DATA_DIR"));
        assert_eq!(
            spec.env_overrides.get("LARP_DLSS_PATH").map(String::as_str),
            Some(vodka_dir.join("dlss").display().to_string().as_str())
        );
        // Discrete OS args preserve spaces in game path
        assert_eq!(
            spec.args,
            vec![
                "run".to_string(),
                game.join("game_scarlett_master.exe").display().to_string(),
                "--execute".to_string(),
                "--".to_string(),
                "-skipToIIS".to_string(),
            ]
        );

        // Activate LarpCity on Series S -> appends --console series-s cleanly before --
        handle("set_active", json!({ "runner_id": larp_id }), &ctx).unwrap();
        let larp_spec = resolve_active_runner_for_tier(&ctx, ConsoleTier::SeriesS).unwrap();
        assert_eq!(larp_spec.kind, RunnerKind::LarpDirect);
        assert_eq!(larp_spec.env_policy, EnvPolicy::MinimalPlusOverrides);
        assert!(!larp_spec.acquire_hustler_playing_lock);
        assert_eq!(
            larp_spec.args,
            vec![
                "run".to_string(),
                game.join("game_scarlett_master.exe").display().to_string(),
                "--execute".to_string(),
                "--console".to_string(),
                "series-s".to_string(),
                "--".to_string(),
                "-skipToIIS".to_string(),
            ]
        );
        assert_eq!(
            larp_spec.env_overrides.get("LARP_DATA_DIR").map(String::as_str),
            Some(larp_dir.join("data-series-s").display().to_string().as_str())
        );

        // Lock enforcement while game is running
        ctx.locks.set_test_locked(true, true, false);
        let err = handle("set_active", json!({ "runner_id": BUILTIN_HUSTLER_ID }), &ctx)
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::Locked);
        ctx.locks.set_test_locked(false, false, false);
    }

    #[test]
    fn custom_ps1_and_interactive_cmd_and_forbidden_paths_are_handled_safely() {
        let (_tmp, hustler, _vodka, _larp, game) = make_mock_workspace();
        let ctx = AppContext::new_for_test(hustler.clone());

        // 1. Reject <game-dir> directly
        let err = handle(
            "add_custom",
            json!({
                "name": "Bad Game Exe",
                "kind": "custom_exe",
                "root_dir": game.display().to_string(),
                "exe_path": game.join("game_scarlett_master.exe").display().to_string(),
            }),
            &ctx,
        )
        .unwrap_err();
        assert_eq!(err.code, ErrorCode::ExternalGameFiles);

        // 2. Reject backups/ & .disabled/ paths
        let backup_exe = hustler.join("backups").join("fake.exe");
        std::fs::write(&backup_exe, b"nope").unwrap();
        let err_bak = handle(
            "add_custom",
            json!({
                "name": "Backup Runner",
                "kind": "custom_exe",
                "root_dir": hustler.join("backups").display().to_string(),
                "exe_path": backup_exe.display().to_string(),
            }),
            &ctx,
        )
        .unwrap_err();
        assert_eq!(err_bak.code, ErrorCode::Validation);

        // 3. Register .ps1 script -> discrete -NoProfile -ExecutionPolicy Bypass -File args (never -Command)
        let script_dir = hustler.parent().unwrap().join("CustomScripts");
        std::fs::create_dir_all(&script_dir).unwrap();
        let ps1 = script_dir.join("launch.ps1");
        std::fs::write(&ps1, "Write-Host 'hi'\r\n").unwrap();

        let added_ps1 = handle(
            "add_custom",
            json!({
                "name": "PS1 Runner",
                "kind": "custom_cmd",
                "root_dir": script_dir.display().to_string(),
                "exe_path": ps1.display().to_string(),
                "args": ["-SeriesS"],
                "set_active": true,
            }),
            &ctx,
        )
        .unwrap();
        let ps1_id = added_ps1["runner"]["id"].as_str().unwrap().to_string();
        let ps1_spec = resolve_active_runner(&ctx).unwrap();
        assert!(!ps1_spec.interactive_console);
        assert!(ps1_spec
            .executable
            .to_string_lossy()
            .to_ascii_lowercase()
            .ends_with("powershell.exe"));
        assert!(!ps1_spec.args.iter().any(|a| a.eq_ignore_ascii_case("-Command")));
        assert_eq!(
            ps1_spec.args,
            vec![
                "-NoProfile".to_string(),
                "-ExecutionPolicy".to_string(),
                "Bypass".to_string(),
                "-File".to_string(),
                ps1.display().to_string(),
                "-SeriesS".to_string(),
            ]
        );

        // 4. Register interactive .cmd script -> interactive_console = true
        let cmd_script = script_dir.join("interactive.cmd");
        std::fs::write(
            &cmd_script,
            "@echo off\r\nset /p ANS=Choose:\r\npause\r\n",
        )
        .unwrap();
        let added_cmd = handle(
            "add_custom",
            json!({
                "name": "Interactive Batch",
                "kind": "custom_cmd",
                "root_dir": script_dir.display().to_string(),
                "exe_path": cmd_script.display().to_string(),
                "set_active": true,
            }),
            &ctx,
        )
        .unwrap();
        assert_eq!(added_cmd["runner"]["interactive_console"], true);
        let cmd_spec = resolve_active_runner(&ctx).unwrap();
        assert!(cmd_spec.interactive_console);
        assert_eq!(cmd_spec.args[0], "/C");
        assert_eq!(cmd_spec.args[1], cmd_script.display().to_string());

        // 5. Removing active custom runner falls back to builtin-hustler
        let cmd_id = added_cmd["runner"]["id"].as_str().unwrap();
        let removed = handle("remove_custom", json!({ "id": cmd_id }), &ctx).unwrap();
        assert_eq!(removed["active_runner_id"], BUILTIN_HUSTLER_ID);
        handle("remove_custom", json!({ "id": ps1_id }), &ctx).unwrap();
    }

    #[test]
    fn overrides_inspect_by_path_and_scan_extra_dirs_work_cleanly() {
        let (_tmp, hustler, vodka_dir, _larp, _game) = make_mock_workspace();
        let ctx = AppContext::new_for_test(hustler.clone());

        // Inspect unregistered path -> returns auto-filled suggested_custom + SHA-256
        let inspected = handle(
            "inspect",
            json!({ "path": vodka_dir.display().to_string() }),
            &ctx,
        )
        .unwrap();
        assert_eq!(inspected["suggested_custom"]["kind"], "vodka");
        assert_eq!(inspected["suggested_custom"]["data_dir_mode"], "runner_local");
        assert_eq!(
            inspected["runner"]["exe_fingerprint"]["sha256"]
                .as_str()
                .unwrap()
                .len(),
            64
        );

        // Update override on discovered VODKA -> switch to Shared data mode + custom env
        let list = handle("list", json!({}), &ctx).unwrap();
        let vodka_id = list["runners"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["kind"] == "vodka")
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();

        handle("set_active", json!({ "runner_id": vodka_id }), &ctx).unwrap();
        let updated = handle(
            "update_custom",
            json!({
                "id": vodka_id,
                "data_dir_mode": "shared",
                "env_overrides": { "LARP_WEATHER_FIX": "1" },
                "notes": "Shared save test"
            }),
            &ctx,
        )
        .unwrap();
        assert_eq!(updated["runner"]["data_dir_mode"], "shared");
        assert!(updated["runner"]["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w.as_str().unwrap_or("").contains("Shared Data")));

        let spec = resolve_active_runner(&ctx).unwrap();
        assert_eq!(spec.data_dir_mode, DataDirMode::Shared);
        assert_eq!(
            spec.env_overrides.get("LARP_DATA_DIR").map(String::as_str),
            Some(ctx.paths.data_dir(ConsoleTier::SeriesX).display().to_string().as_str())
        );
        assert_eq!(
            spec.env_overrides.get("LARP_WEATHER_FIX").map(String::as_str),
            Some("1")
        );

        // Editing active runner while game is running returns 423 LOCKED
        ctx.locks.set_test_locked(true, true, false);
        let locked_err = handle(
            "update_custom",
            json!({ "id": vodka_id, "notes": "Blocked" }),
            &ctx,
        )
        .unwrap_err();
        assert_eq!(locked_err.code, ErrorCode::Locked);
        ctx.locks.set_test_locked(false, false, false);

        // Scan with extra_dirs finds isolated custom runner directory
        let extra = hustler.parent().unwrap().join("NestedParent").join("CustomLarp");
        std::fs::create_dir_all(extra.join("bin")).unwrap();
        std::fs::write(extra.join("bin").join("larp.exe"), b"extra-larp").unwrap();
        let scanned = handle(
            "scan",
            json!({ "extra_dirs": [extra.display().to_string()] }),
            &ctx,
        )
        .unwrap();
        assert!(scanned["discovered_count"].as_u64().unwrap() >= 3);
    }
}
