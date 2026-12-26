use crate::core::config_io::sha256_file;
use crate::core::paths::{
    LauncherPaths, canonical_or_normalized, normalize_path, path_starts_with_ci,
};
use crate::services::runners::store::{
    BUILTIN_HUSTLER_ID, CustomRunnerEntry, RunnerOverride, discovered_runner_id,
};
use crate::services::runners::{DataDirMode, RunnerKind, RunnerSource};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use std::io::Read;
use std::path::{Component, Path, PathBuf};

const ERROR_ACCESS_DENIED: i32 = 5;
const ERROR_SHARING_VIOLATION: i32 = 32;
const ERROR_LOCK_VIOLATION: i32 = 33;

/// Fixed system/non-runner top-level directory names skipped during shallow sibling scan.
const SKIP_SIBLING_NAMES: &[&str] = &[
    "$recycle.bin",
    "system volume information",
    "windows",
    "program files",
    "program files (x86)",
    "programdata",
    "recovery",
    "perflogs",
    "msocache",
    "backups",
    ".disabled",
    "disabled-staging",
    "node_modules",
    "target",
    ".git",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunnerStatus {
    Ready,
    MissingExecutable,
    MissingGameDir,
    BusyOrUnreadable,
    NeedsSetup,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BinaryFingerprint {
    pub file_name: String,
    pub path: String,
    pub exists: bool,
    pub size_bytes: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub modified_utc: Option<String>,
    /// Populated strictly on-demand inside `runners:inspect` (always `None` during `list`/`scan`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RunnerCapabilities {
    pub has_d3d12: bool,
    pub has_dlss: bool,
    pub has_dlssd: bool,
    pub has_streamline: bool,
    pub has_dlssnr: bool,
    pub has_fsr: bool,
    pub has_xess: bool,
    pub has_mfg_unlocker: bool,
    pub has_vise: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vise_version: Option<String>,
    pub has_vicehook: bool,
    pub has_truekeys: bool,
    pub has_render_pack: bool,
    pub has_shader_replace: bool,
    pub has_shadermaker: bool,
    pub has_hustler_game_dll: bool,
    pub mods_count: usize,
    pub plugins_count: usize,
    pub scripts_count: usize,
    pub has_local_data: bool,
    pub has_local_saves: bool,
    pub has_local_cache: bool,
    pub supports_series_s: bool,
    pub supports_no_native_mods: bool,
    pub supports_full_vanilla_swap: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunnerRecord {
    pub id: String,
    pub name: String,
    pub kind: RunnerKind,
    pub source: RunnerSource,
    pub status: RunnerStatus,
    pub is_builtin: bool,
    pub active: bool,
    pub ready: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version_label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release_number: Option<u32>,
    pub root_dir: String,
    pub exe_path: String,
    pub working_dir: String,
    pub args: Vec<String>,
    pub env_overrides: BTreeMap<String, String>,
    pub auto_env: BTreeMap<String, String>,
    pub data_dir_mode: DataDirMode,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    pub tags: Vec<String>,
    pub capabilities: RunnerCapabilities,
    pub exe_fingerprint: BinaryFingerprint,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub companion_dll: Option<BinaryFingerprint>,
    pub interactive_console: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scope_notice: Option<String>,
    pub compatibility_notes: Vec<String>,
    pub warnings: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_at_utc: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_at_utc: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SuggestedCustomRunner {
    pub name: String,
    pub kind: RunnerKind,
    pub root_dir: String,
    pub exe_path: String,
    pub working_dir: String,
    pub args: Vec<String>,
    pub env_overrides: BTreeMap<String, String>,
    pub data_dir_mode: DataDirMode,
    pub notes: Option<String>,
    pub tags: Vec<String>,
    pub interactive_console: bool,
}

#[derive(Debug, Clone)]
pub struct DiscoveryOptions {
    pub include_local_appdata: bool,
    pub extra_dirs: Vec<PathBuf>,
    pub compute_sha256: bool,
}

impl DiscoveryOptions {
    pub fn default_for_paths(paths: &LauncherPaths) -> Self {
        Self {
            include_local_appdata: !is_under_temp_dir(paths.root()),
            extra_dirs: Vec::new(),
            compute_sha256: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct DiscoveryOutput {
    pub builtin: RunnerRecord,
    pub discovered: Vec<RunnerRecord>,
    pub scan_roots: Vec<String>,
    pub scanned_at_utc: String,
}

/// Returns `true` when `path` is inside the OS temporary directory (`%TEMP%`),
/// ensuring automated tests and `--screenshot-view` runs stay isolated from host
/// `%LOCALAPPDATA%` installs unless explicitly requested.
pub fn is_under_temp_dir(path: &Path) -> bool {
    let temp = canonical_or_normalized(&std::env::temp_dir());
    let cand = canonical_or_normalized(path);
    path_starts_with_ci(&cand, &temp)
}

/// Build the built-in Hustler runner record + shallowly scan sibling directories
/// and well-known `%LOCALAPPDATA%` runner directories. Strictly READ-ONLY.
pub fn discover_runners(
    paths: &LauncherPaths,
    overrides: &BTreeMap<String, RunnerOverride>,
    active_id: &str,
    opts: &DiscoveryOptions,
) -> DiscoveryOutput {
    let game_dir = paths.read_game_dir();
    let builtin_root_norm = canonical_or_normalized(paths.root());
    let builtin = build_builtin_hustler_record(
        paths,
        game_dir.as_deref(),
        overrides.get(BUILTIN_HUSTLER_ID),
        active_id == BUILTIN_HUSTLER_ID,
        opts.compute_sha256,
    );

    let mut seen_roots: HashSet<String> = HashSet::new();
    seen_roots.insert(norm_key(&builtin_root_norm));
    if let Some(ref gd) = game_dir {
        seen_roots.insert(norm_key(&canonical_or_normalized(gd)));
    }

    let mut scan_roots: Vec<String> = Vec::new();
    let mut candidate_dirs: Vec<(PathBuf, bool /* allow_target_release */)> = Vec::new();

    // 1. Shallow parent sibling scan (depth 1 ONLY — never recursive!)
    if let Some(parent) = paths.root().parent() {
        let parent_norm = canonical_or_normalized(parent);
        let temp_norm = canonical_or_normalized(&std::env::temp_dir());
        // Skip scanning OS %TEMP% itself if root is directly inside %TEMP%
        if !path_eq_ci(&parent_norm, &temp_norm) && parent.is_dir() {
            scan_roots.push(parent.display().to_string());
            if let Ok(entries) = std::fs::read_dir(parent) {
                for entry in entries.flatten() {
                    let Ok(ft) = entry.file_type() else { continue };
                    if !ft.is_dir() {
                        continue;
                    }
                    let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                    if SKIP_SIBLING_NAMES.iter().any(|s| *s == name) {
                        continue;
                    }
                    candidate_dirs.push((entry.path(), false));
                }
            }
        }
    }

    // 2. Well-known %LOCALAPPDATA% (Windows) or XDG data (Linux) runner folders
    // (fixed sentinels only; never crawls all of LocalAppData / home)
    if opts.include_local_appdata {
        let mut app_data_roots: Vec<PathBuf> = Vec::new();
        if let Some(local_app) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
            app_data_roots.push(local_app);
        }
        #[cfg(not(windows))]
        {
            if let Some(xdg) = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from) {
                if !xdg.as_os_str().is_empty() {
                    app_data_roots.push(xdg);
                }
            } else if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
                app_data_roots.push(home.join(".local/share"));
            }
        }
        for local_app in app_data_roots {
            for rel in ["vodka", "vodka-rdna", "CNF-Larp-Community", "LarpCity", "Hustler"] {
                let d = local_app.join(rel);
                if d.is_dir() {
                    scan_roots.push(d.display().to_string());
                    candidate_dirs.push((d, false));
                }
            }
            for sub in ["sources", "runners"] {
                let container = local_app.join("AmericasLauncher").join(sub);
                if container.is_dir() {
                    scan_roots.push(container.display().to_string());
                    if let Ok(entries) = std::fs::read_dir(&container) {
                        for entry in entries.flatten() {
                            if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                                candidate_dirs.push((entry.path(), true));
                            }
                        }
                    }
                }
            }
        }
    }

    // 3. Optional caller-supplied extra scan directories
    for extra in &opts.extra_dirs {
        if extra.is_dir() {
            scan_roots.push(extra.display().to_string());
            candidate_dirs.push((extra.clone(), true));
        }
    }

    let mut discovered = Vec::new();
    for (dir, allow_target_release) in candidate_dirs {
        let key = norm_key(&canonical_or_normalized(&dir));
        if !seen_roots.insert(key) {
            continue;
        }
        // Skip if candidate is an ancestor of game_dir without a runner sentinel (handled by sentinel check too)
        if let Some(rec) = probe_discovered_dir(
            paths,
            &dir,
            allow_target_release,
            game_dir.as_deref(),
            overrides,
            active_id,
            opts.compute_sha256,
        ) {
            discovered.push(rec);
        }
    }

    discovered.sort_by(|a, b| {
        a.name
            .to_ascii_lowercase()
            .cmp(&b.name.to_ascii_lowercase())
            .then_with(|| a.id.cmp(&b.id))
    });

    DiscoveryOutput {
        builtin,
        discovered,
        scan_roots,
        scanned_at_utc: Utc::now().to_rfc3339(),
    }
}

/// Build the record for the built-in Hustler install at `paths.root()`.
pub fn build_builtin_hustler_record(
    paths: &LauncherPaths,
    game_dir: Option<&Path>,
    ov: Option<&RunnerOverride>,
    is_active: bool,
    compute_sha256: bool,
) -> RunnerRecord {
    let root = paths.root();
    let bin = paths.bin_dir();
    let exe = paths.bin_larp_exe();
    let release = paths.parse_play_cmd_release();
    let made = read_trimmed_u32(&paths.bin_made_txt());
    let version_label = release
        .or(made)
        .map(|r| format!("Release {r}"))
        .or_else(|| Some("Current Install".to_string()));

    let name = "Hustler — Current Install".to_string();

    let (exe_fp, exe_busy) = probe_binary(&exe, compute_sha256);
    let companion_dll = if paths.bin_hustler_game_dll().exists() {
        Some(probe_binary(&paths.bin_hustler_game_dll(), compute_sha256).0)
    } else {
        None
    };

    let caps = probe_capabilities(root, &bin, RunnerKind::HustlerParity, true);
    let game_ok = game_dir
        .map(|g| g.join("game_scarlett_master.exe").is_file())
        .unwrap_or(false);

    let mut warnings = Vec::new();
    let status = if exe_busy {
        warnings.push("Executable is temporarily busy or unreadable (another tool may be building it).".to_string());
        RunnerStatus::BusyOrUnreadable
    } else if !exe_fp.exists {
        warnings.push("bin\\larp.exe not built yet — run first-time setup from Launch Hub or PLAY.cmd.".to_string());
        RunnerStatus::NeedsSetup
    } else if !game_ok {
        warnings.push("game-dir.txt is missing or does not contain game_scarlett_master.exe.".to_string());
        RunnerStatus::MissingGameDir
    } else if let (Some(rel), Some(m)) = (release, made) {
        if rel != m {
            warnings.push(format!(
                "PLAY.cmd expects Release {rel}, but bin\\made.txt is Release {m} — setup rebuild recommended."
            ));
            RunnerStatus::NeedsSetup
        } else {
            RunnerStatus::Ready
        }
    } else {
        RunnerStatus::Ready
    };

    if !caps.has_render_pack {
        warnings.push("bin\\render.pack is missing — shader pack build required before launch.".to_string());
    }

    let args = ov
        .and_then(|o| o.args.clone())
        .unwrap_or_else(|| vec!["-skipToIIS".to_string()]);
    let env_overrides = ov.map(|o| o.env_overrides.clone()).unwrap_or_default();
    let data_dir_mode = ov
        .and_then(|o| o.data_dir_mode)
        .unwrap_or(DataDirMode::Shared);
    let notes = ov.and_then(|o| o.notes.clone()).or_else(|| {
        Some("Built-in Hustler (CoinTosser) port with full PLAY.cmd parity, F10 Graphics Studio, Controls Lab, and VISE Mod Manager integration.".to_string())
    });
    let tags = ov
        .and_then(|o| o.tags.clone())
        .unwrap_or_else(|| vec!["builtin".to_string(), "hustler".to_string(), "parity".to_string()]);

    let mut compat = vec![
        "Full PLAY.cmd parity: Series X/S playing cross-lock, atomic save sync, and canonical LARP_* baseline.".to_string(),
        "Direct integration with Graphics Studio, Controls Lab, Mod Manager, and Full Vanilla Bypass.".to_string(),
    ];
    if paths.is_larp_root_mode() {
        compat.push(format!(
            ".larp-root active: saves, cache, and logs are stored in {}.",
            paths.keep().display()
        ));
    }

    let ready = status == RunnerStatus::Ready && exe_fp.exists;

    RunnerRecord {
        id: BUILTIN_HUSTLER_ID.to_string(),
        name,
        kind: RunnerKind::HustlerParity,
        source: RunnerSource::Builtin,
        status,
        is_builtin: true,
        active: is_active,
        ready,
        version: version_label.clone(),
        version_label,
        release_number: release.or(made),
        root_dir: root.display().to_string(),
        exe_path: exe.display().to_string(),
        working_dir: root.display().to_string(),
        args,
        env_overrides,
        auto_env: BTreeMap::new(),
        data_dir_mode,
        notes,
        tags,
        capabilities: caps,
        exe_fingerprint: exe_fp,
        companion_dll,
        interactive_console: false,
        scope_notice: None,
        compatibility_notes: compat,
        warnings,
        created_at_utc: None,
        updated_at_utc: None,
    }
}

/// Build a `RunnerRecord` for a user-registered custom runner.
pub fn build_custom_runner_record(
    paths: &LauncherPaths,
    entry: &CustomRunnerEntry,
    is_active: bool,
    compute_sha256: bool,
) -> RunnerRecord {
    let root = PathBuf::from(&entry.root_dir);
    let exe = PathBuf::from(&entry.exe_path);
    let bin = detect_bin_dir(&root, &exe);
    let game_dir = paths.read_game_dir();
    let game_ok = game_dir
        .as_deref()
        .map(|g| g.join("game_scarlett_master.exe").is_file())
        .unwrap_or(false);

    let (exe_fp, exe_busy) = probe_binary(&exe, compute_sha256);
    let companion_dll = probe_companion_dll(&root, &bin, entry.kind, compute_sha256);
    let caps = probe_capabilities(&root, &bin, entry.kind, false);
    let auto_env = build_auto_env(&root, &bin, entry.kind, entry.data_dir_mode);
    let interactive_console = entry.kind == RunnerKind::CustomCmd && detect_interactive_script(&exe);
    let (version_label, release_number) = detect_version_label(&root, &bin, entry.kind);

    let mut warnings = Vec::new();
    let status = if exe_busy {
        warnings.push("Runner executable is busy or unreadable.".to_string());
        RunnerStatus::BusyOrUnreadable
    } else if !exe_fp.exists {
        warnings.push(format!("Executable not found: {}", exe.display()));
        RunnerStatus::MissingExecutable
    } else if !game_ok && args_reference_game(&entry.args) {
        warnings.push("game-dir.txt is missing or invalid, but this runner's CLI args reference {game_exe}/{game_dir}.".to_string());
        RunnerStatus::MissingGameDir
    } else {
        RunnerStatus::Ready
    };

    if interactive_console {
        warnings.push("Interactive .cmd/.bat script detected (set /p, pause, or choice) — will open in a visible console window so it does not hang piped stdio.".to_string());
    }
    if entry.data_dir_mode == DataDirMode::Shared && entry.kind != RunnerKind::HustlerParity {
        warnings.push("Shared Data enabled on a non-Hustler runner: settings.ini keys and shader caches may differ between runners.".to_string());
    }

    let compat = build_compat_notes(entry.kind, entry.data_dir_mode, &caps, version_label.as_deref());
    let scope_notice = Some(external_scope_notice(&entry.name, paths.root()));
    let ready = status == RunnerStatus::Ready && exe_fp.exists;

    RunnerRecord {
        id: entry.id.clone(),
        name: entry.name.clone(),
        kind: entry.kind,
        source: RunnerSource::Custom,
        status,
        is_builtin: false,
        active: is_active,
        ready,
        version: version_label.clone(),
        version_label,
        release_number,
        root_dir: entry.root_dir.clone(),
        exe_path: entry.exe_path.clone(),
        working_dir: entry.working_dir.clone(),
        args: entry.args.clone(),
        env_overrides: entry.env_overrides.clone(),
        auto_env,
        data_dir_mode: entry.data_dir_mode,
        notes: entry.notes.clone(),
        tags: entry.tags.clone(),
        capabilities: caps,
        exe_fingerprint: exe_fp,
        companion_dll,
        interactive_console,
        scope_notice,
        compatibility_notes: compat,
        warnings,
        created_at_utc: Some(entry.created_at_utc.clone()),
        updated_at_utc: Some(entry.updated_at_utc.clone()),
    }
}

/// Inspect an arbitrary folder or executable path read-only and build both a preview
/// `RunnerRecord` and an auto-filled `SuggestedCustomRunner` draft for the Add modal.
pub fn inspect_unregistered_path(
    paths: &LauncherPaths,
    raw_path: &Path,
) -> Option<(RunnerRecord, SuggestedCustomRunner)> {
    let target = normalize_path(raw_path);
    if !target.exists() {
        return None;
    }

    let (root_dir, exe_path, kind) = if target.is_dir() {
        let detected = detect_runner_in_dir(&target, true)?;
        (target, detected.0, detected.1)
    } else {
        let kind = classify_single_file(&target);
        let root = infer_root_for_file(&target, kind);
        (root, target, kind)
    };

    let bin = detect_bin_dir(&root_dir, &exe_path);
    let (version_label, release_number) = detect_version_label(&root_dir, &bin, kind);
    let name = suggest_display_name(&root_dir, &exe_path, kind, version_label.as_deref());
    let args = default_args_for_kind(kind, &root_dir, &bin);
    let data_dir_mode = DataDirMode::RunnerLocal;
    let auto_env = build_auto_env(&root_dir, &bin, kind, data_dir_mode);
    let interactive_console = kind == RunnerKind::CustomCmd && detect_interactive_script(&exe_path);
    let caps = probe_capabilities(&root_dir, &bin, kind, false);
    let (exe_fp, exe_busy) = probe_binary(&exe_path, true);
    let companion_dll = probe_companion_dll(&root_dir, &bin, kind, true);

    let mut warnings = Vec::new();
    let status = if exe_busy {
        warnings.push("Executable is busy or unreadable.".to_string());
        RunnerStatus::BusyOrUnreadable
    } else if !exe_fp.exists {
        warnings.push("Executable not found.".to_string());
        RunnerStatus::MissingExecutable
    } else {
        RunnerStatus::Ready
    };
    if interactive_console {
        warnings.push("Interactive batch script detected (set /p, pause, or choice) — will spawn in a visible console window.".to_string());
    }

    let tags = default_tags_for_kind(kind, &caps);
    let compat = build_compat_notes(kind, data_dir_mode, &caps, version_label.as_deref());
    let notes = compat.first().cloned();

    let suggested = SuggestedCustomRunner {
        name: name.clone(),
        kind,
        root_dir: root_dir.display().to_string(),
        exe_path: exe_path.display().to_string(),
        working_dir: root_dir.display().to_string(),
        args: args.clone(),
        env_overrides: BTreeMap::new(),
        data_dir_mode,
        notes: notes.clone(),
        tags: tags.clone(),
        interactive_console,
    };

    let record = RunnerRecord {
        id: "preview".to_string(),
        name: name.clone(),
        kind,
        source: RunnerSource::Custom,
        status,
        is_builtin: false,
        active: false,
        ready: status == RunnerStatus::Ready,
        version: version_label.clone(),
        version_label,
        release_number,
        root_dir: root_dir.display().to_string(),
        exe_path: exe_path.display().to_string(),
        working_dir: root_dir.display().to_string(),
        args,
        env_overrides: BTreeMap::new(),
        auto_env,
        data_dir_mode,
        notes,
        tags,
        capabilities: caps,
        exe_fingerprint: exe_fp,
        companion_dll,
        interactive_console,
        scope_notice: Some(external_scope_notice(&name, paths.root())),
        compatibility_notes: compat,
        warnings,
        created_at_utc: None,
        updated_at_utc: None,
    };

    Some((record, suggested))
}

/// Strictly shallow fixed-sentinel probe of a candidate directory (depth 0/1 ONLY).
fn probe_discovered_dir(
    paths: &LauncherPaths,
    dir: &Path,
    allow_target_release: bool,
    game_dir: Option<&Path>,
    overrides: &BTreeMap<String, RunnerOverride>,
    active_id: &str,
    compute_sha256: bool,
) -> Option<RunnerRecord> {
    let (exe_path, kind) = detect_runner_in_dir(dir, allow_target_release)?;
    let canon_root = canonical_or_normalized(dir);
    let id = discovered_runner_id(kind, &canon_root);
    let ov = overrides.get(&id);
    let bin = detect_bin_dir(dir, &exe_path);

    let (version_label, release_number) = detect_version_label(dir, &bin, kind);
    let name = suggest_display_name(dir, &exe_path, kind, version_label.as_deref());
    let data_dir_mode = ov
        .and_then(|o| o.data_dir_mode)
        .unwrap_or(DataDirMode::RunnerLocal);
    let args = ov
        .and_then(|o| o.args.clone())
        .unwrap_or_else(|| default_args_for_kind(kind, dir, &bin));
    let env_overrides = ov.map(|o| o.env_overrides.clone()).unwrap_or_default();
    let auto_env = build_auto_env(dir, &bin, kind, data_dir_mode);

    let (exe_fp, exe_busy) = probe_binary(&exe_path, compute_sha256);
    let companion_dll = probe_companion_dll(dir, &bin, kind, compute_sha256);
    let caps = probe_capabilities(dir, &bin, kind, false);
    let game_ok = game_dir
        .map(|g| g.join("game_scarlett_master.exe").is_file())
        .unwrap_or(false);

    let mut warnings = Vec::new();
    let status = if exe_busy {
        warnings.push("Executable is currently busy or unreadable.".to_string());
        RunnerStatus::BusyOrUnreadable
    } else if !exe_fp.exists {
        warnings.push(format!("Expected executable missing: {}", exe_path.display()));
        RunnerStatus::MissingExecutable
    } else if !game_ok && (args_reference_game(&args) || kind == RunnerKind::HustlerParity) {
        warnings.push("game-dir.txt is missing or invalid — set your game folder on Launch Hub first.".to_string());
        RunnerStatus::MissingGameDir
    } else {
        RunnerStatus::Ready
    };

    if data_dir_mode == DataDirMode::Shared && kind != RunnerKind::HustlerParity {
        warnings.push("Shared Data enabled on an external runner: VODKA/LarpCity settings.ini and pipelines.bin may conflict with Hustler.".to_string());
    }

    let compat = build_compat_notes(kind, data_dir_mode, &caps, version_label.as_deref());
    let notes = ov
        .and_then(|o| o.notes.clone())
        .or_else(|| compat.first().cloned());
    let tags = ov
        .and_then(|o| o.tags.clone())
        .unwrap_or_else(|| default_tags_for_kind(kind, &caps));
    let scope_notice = Some(external_scope_notice(&name, paths.root()));
    let ready = status == RunnerStatus::Ready && exe_fp.exists;

    Some(RunnerRecord {
        id: id.clone(),
        name,
        kind,
        source: RunnerSource::Discovered,
        status,
        is_builtin: false,
        active: active_id == id,
        ready,
        version: version_label.clone(),
        version_label,
        release_number,
        root_dir: dir.display().to_string(),
        exe_path: exe_path.display().to_string(),
        working_dir: dir.display().to_string(),
        args,
        env_overrides,
        auto_env,
        data_dir_mode,
        notes,
        tags,
        capabilities: caps,
        exe_fingerprint: exe_fp,
        companion_dll,
        interactive_console: false,
        scope_notice,
        compatibility_notes: compat,
        warnings,
        created_at_utc: None,
        updated_at_utc: None,
    })
}

/// Fixed-sentinel directory detector — NEVER recursively walks the filesystem!
fn detect_runner_in_dir(dir: &Path, allow_target_release: bool) -> Option<(PathBuf, RunnerKind)> {
    // 1. Hustler / CoinTosser parity layout: PLAY.cmd + bin/{larp.exe, hustler.exe, hustler_game.dll}
    let play_cmd = dir.join("PLAY.cmd");
    let bin_larp = dir.join("bin").join("larp.exe");
    let bin_hustler = dir.join("bin").join("hustler.exe");
    let bin_hustler_dll = dir.join("bin").join("hustler_game.dll");
    if play_cmd.is_file() && (bin_larp.is_file() || bin_hustler.is_file() || bin_hustler_dll.is_file()) {
        return Some((bin_larp, RunnerKind::HustlerParity));
    }

    // 2. VODKA layout: vodka.exe in root, bin/, or target/release/
    for cand in [dir.join("vodka.exe"), dir.join("bin").join("vodka.exe")] {
        if cand.is_file() {
            return Some((cand, RunnerKind::Vodka));
        }
    }
    if allow_target_release {
        let target_vodka = dir.join("target").join("release").join("vodka.exe");
        if target_vodka.is_file() {
            return Some((target_vodka, RunnerKind::Vodka));
        }
    }

    // 3. LarpCity / CNF-Larp-Community / larp more-better / VIctory direct layout
    for cand in [
        bin_larp,
        dir.join("larp.exe"),
        dir.join("bin").join("victory.exe"),
        dir.join("victory.exe"),
    ] {
        if cand.is_file() {
            return Some((cand, RunnerKind::LarpDirect));
        }
    }
    if allow_target_release {
        for name in ["larp.exe", "victory.exe"] {
            let cand = dir.join("target").join("release").join(name);
            if cand.is_file() {
                return Some((cand, RunnerKind::LarpDirect));
            }
        }
    }

    None
}

fn classify_single_file(file: &Path) -> RunnerKind {
    let name = file
        .file_name()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let ext = file
        .extension()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();

    if matches!(ext.as_str(), "cmd" | "bat" | "ps1") {
        return RunnerKind::CustomCmd;
    }
    if name.contains("vodka") {
        return RunnerKind::Vodka;
    }
    if name == "larp.exe" {
        if let Some(parent) = file.parent() {
            if parent.join("hustler_game.dll").is_file()
                || parent
                    .parent()
                    .map(|p| p.join("PLAY.cmd").is_file())
                    .unwrap_or(false)
            {
                return RunnerKind::HustlerParity;
            }
        }
        return RunnerKind::LarpDirect;
    }
    if name == "victory.exe" {
        return RunnerKind::LarpDirect;
    }
    RunnerKind::CustomExe
}

fn infer_root_for_file(file: &Path, kind: RunnerKind) -> PathBuf {
    let Some(parent) = file.parent() else {
        return PathBuf::from(".");
    };
    let parent_name = parent
        .file_name()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();

    if parent_name == "bin" {
        if let Some(grand) = parent.parent() {
            return grand.to_path_buf();
        }
    }
    if parent_name == "release" || parent_name == "debug" {
        if let Some(target) = parent.parent() {
            if target
                .file_name()
                .map(|s| s.to_string_lossy().eq_ignore_ascii_case("target"))
                .unwrap_or(false)
            {
                if let Some(repo_root) = target.parent() {
                    return repo_root.to_path_buf();
                }
            }
        }
    }
    if kind == RunnerKind::HustlerParity && parent.join("PLAY.cmd").is_file() {
        return parent.to_path_buf();
    }
    parent.to_path_buf()
}

pub fn detect_bin_dir(root: &Path, exe: &Path) -> PathBuf {
    let bin = root.join("bin");
    if bin.is_dir() {
        return bin;
    }
    exe.parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| root.to_path_buf())
}

pub fn default_args_for_kind(kind: RunnerKind, root: &Path, bin: &Path) -> Vec<String> {
    match kind {
        RunnerKind::HustlerParity => vec!["-skipToIIS".to_string()],
        RunnerKind::Vodka => vec![
            "run".to_string(),
            "{game_exe}".to_string(),
            "--execute".to_string(),
            "--".to_string(),
            "-skipToIIS".to_string(),
        ],
        RunnerKind::LarpDirect => {
            // Precompiled Hustler-style larp.exe with render.pack beside it takes -skipToIIS directly;
            // LarpCity / VODKA / VIctory dynamic runners take `run {game_exe} --execute -- -skipToIIS`.
            if bin.join("render.pack").is_file() && !root.join("options.ini").is_file() {
                vec!["-skipToIIS".to_string()]
            } else {
                vec![
                    "run".to_string(),
                    "{game_exe}".to_string(),
                    "--execute".to_string(),
                    "--".to_string(),
                    "-skipToIIS".to_string(),
                ]
            }
        }
        RunnerKind::CustomExe => vec!["-skipToIIS".to_string()],
        RunnerKind::CustomCmd => Vec::new(),
    }
}

pub fn build_auto_env(
    root: &Path,
    bin: &Path,
    kind: RunnerKind,
    data_dir_mode: DataDirMode,
) -> BTreeMap<String, String> {
    let mut env = BTreeMap::new();
    if matches!(kind, RunnerKind::HustlerParity | RunnerKind::CustomCmd) {
        return env;
    }

    // Check runner's own runtime folders (preferring bin/ then root/)
    let dlss_dir = first_existing_file_parent(&[
        bin.join("dlss").join("nvngx_dlss.dll"),
        root.join("dlss").join("nvngx_dlss.dll"),
    ]);
    if let Some(d) = dlss_dir {
        env.insert("LARP_DLSS_PATH".to_string(), d.display().to_string());
    }

    let sl_dir = first_existing_file_parent(&[
        bin.join("streamline").join("sl.interposer.dll"),
        root.join("streamline").join("sl.interposer.dll"),
    ]);
    if let Some(d) = sl_dir {
        env.insert("LARP_STREAMLINE_DIR".to_string(), d.display().to_string());
    }

    for (key, sub) in [("LARP_FSR_PATH", "fsr"), ("LARP_XESS_PATH", "xess")] {
        let cand = [bin.join(sub), root.join(sub)]
            .into_iter()
            .find(|p| p.is_dir());
        if let Some(d) = cand {
            env.insert(key.to_string(), d.display().to_string());
        }
    }

    // LarpCity / CNF-Larp-Community uses LARP_DATA_DIR & LARP_CACHE_DIR inside its own folder
    if kind == RunnerKind::LarpDirect
        && data_dir_mode == DataDirMode::RunnerLocal
        && (root.join("options.ini").is_file() || root.join("BUILD.txt").is_file())
    {
        env.insert(
            "LARP_DATA_DIR".to_string(),
            root.join("data").display().to_string(),
        );
        env.insert(
            "LARP_CACHE_DIR".to_string(),
            root.join("cache").display().to_string(),
        );
    }

    env
}

fn first_existing_file_parent(paths: &[PathBuf]) -> Option<PathBuf> {
    for p in paths {
        if p.is_file() {
            return p.parent().map(|d| d.to_path_buf());
        }
    }
    None
}

fn probe_capabilities(
    root: &Path,
    bin: &Path,
    kind: RunnerKind,
    is_builtin: bool,
) -> RunnerCapabilities {
    let has_any = |rels: &[&str]| {
        rels.iter()
            .any(|r| bin.join(r).exists() || root.join(r).exists())
    };

    let vise_version = read_vise_bundle_version(&bin.join("vise-bundle.json"))
        .or_else(|| read_vise_bundle_version(&root.join("vise-bundle.json")));

    let mods_count = count_files_shallow(&bin.join("mods"), &["dll", "asi"])
        + if bin != root {
            count_files_shallow(&root.join("mods"), &["dll", "asi"])
        } else {
            0
        };
    let plugins_count = count_files_shallow(&bin.join("plugins"), &["asi", "dll"])
        + if bin != root {
            count_files_shallow(&root.join("plugins"), &["asi", "dll"])
        } else {
            0
        };
    let scripts_count = count_files_shallow(&bin.join("scripts"), &["luau", "lua"])
        + if bin != root {
            count_files_shallow(&root.join("scripts"), &["luau", "lua"])
        } else {
            0
        };

    let has_local_data = root.join("data").is_dir() || root.join("data-series-s").is_dir();
    let has_local_saves = root.join("data").join("7952987A").join("saves").is_dir()
        || root.join("data-series-s").join("7952987A").join("saves").is_dir();
    let has_local_cache = root.join("cache").is_dir();

    RunnerCapabilities {
        has_d3d12: has_any(&["D3D12\\D3D12Core.dll", "D3D12"]),
        has_dlss: has_any(&["dlss\\nvngx_dlss.dll"]),
        has_dlssd: has_any(&["dlss\\nvngx_dlssd.dll"]),
        has_streamline: has_any(&["streamline\\sl.interposer.dll"]),
        has_dlssnr: has_any(&["dlss\\nvngx_dlssnr.dll", "dlss-nr-compat\\nvngx_dlssnr.dll"]),
        has_fsr: has_any(&["fsr"]),
        has_xess: has_any(&["xess"]),
        has_mfg_unlocker: has_any(&["mfg\\MFGUnlocker.dll", "mfg"]),
        has_vise: has_any(&["vise_core.dll", "xinput1_4.dll", "vise.ini"]),
        vise_version,
        has_vicehook: has_any(&["ViceHook.dll"]),
        has_truekeys: has_any(&["truekeys.ini", "truekeys.dll", "mods\\truekeys.dll"]),
        has_render_pack: has_any(&["render.pack"]),
        has_shader_replace: has_any(&["shader-replace"]),
        has_shadermaker: has_any(&["shadermaker.exe"]),
        has_hustler_game_dll: has_any(&["hustler_game.dll"]),
        mods_count,
        plugins_count,
        scripts_count,
        has_local_data,
        has_local_saves,
        has_local_cache,
        supports_series_s: matches!(
            kind,
            RunnerKind::HustlerParity | RunnerKind::Vodka | RunnerKind::LarpDirect
        ),
        supports_no_native_mods: matches!(
            kind,
            RunnerKind::HustlerParity | RunnerKind::Vodka | RunnerKind::LarpDirect
        ),
        supports_full_vanilla_swap: is_builtin,
    }
}

fn count_files_shallow(dir: &Path, exts: &[&str]) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut count = 0usize;
    for entry in entries.flatten() {
        if !entry.file_type().map(|t| t.is_file()).unwrap_or(false) {
            continue;
        }
        if let Some(ext) = entry.path().extension().and_then(|e| e.to_str()) {
            if exts.iter().any(|wanted| ext.eq_ignore_ascii_case(wanted)) {
                count += 1;
            }
        }
    }
    count
}

fn probe_companion_dll(
    root: &Path,
    bin: &Path,
    kind: RunnerKind,
    compute_sha256: bool,
) -> Option<BinaryFingerprint> {
    let candidates = match kind {
        RunnerKind::HustlerParity => vec![bin.join("hustler_game.dll"), bin.join("vise_core.dll")],
        _ => vec![
            bin.join("vise_core.dll"),
            root.join("vise_core.dll"),
            bin.join("hustler_game.dll"),
        ],
    };
    for c in candidates {
        if c.is_file() {
            return Some(probe_binary(&c, compute_sha256).0);
        }
    }
    None
}

/// Probe executable/DLL metadata strictly read-only.
/// Never hashes unless `compute_sha256 == true`; handles sharing/permission errors cleanly.
pub fn probe_binary(path: &Path, compute_sha256: bool) -> (BinaryFingerprint, bool) {
    let file_name = path
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| path.display().to_string());

    let meta = match std::fs::metadata(path) {
        Ok(m) => m,
        Err(e) => {
            let busy = is_busy_io_error(&e);
            return (
                BinaryFingerprint {
                    file_name,
                    path: path.display().to_string(),
                    exists: false,
                    size_bytes: 0,
                    modified_utc: None,
                    sha256: None,
                },
                busy,
            );
        }
    };

    if !meta.is_file() {
        return (
            BinaryFingerprint {
                file_name,
                path: path.display().to_string(),
                exists: false,
                size_bytes: 0,
                modified_utc: None,
                sha256: None,
            },
            false,
        );
    }

    let modified_utc = meta
        .modified()
        .ok()
        .map(|st| DateTime::<Utc>::from(st).to_rfc3339());

    // Quick non-mutating readability check when hashing is requested, or surface sharing violation
    let mut busy = false;
    let sha256 = if compute_sha256 {
        match sha256_file(path) {
            Ok(hash) => Some(hash),
            Err(e) => {
                if is_busy_io_error(&e) {
                    busy = true;
                }
                None
            }
        }
    } else {
        // Lightweight open-read probe (0 bytes read) to detect active exclusive locks
        if let Err(e) = std::fs::File::open(path) {
            if is_busy_io_error(&e) {
                busy = true;
            }
        }
        None
    };

    (
        BinaryFingerprint {
            file_name,
            path: path.display().to_string(),
            exists: true,
            size_bytes: meta.len(),
            modified_utc,
            sha256,
        },
        busy,
    )
}

fn is_busy_io_error(e: &std::io::Error) -> bool {
    e.kind() == std::io::ErrorKind::PermissionDenied
        || matches!(
            e.raw_os_error(),
            Some(ERROR_ACCESS_DENIED) | Some(ERROR_SHARING_VIOLATION) | Some(ERROR_LOCK_VIOLATION)
        )
}

/// Read-only probe for interactive prompts (`set /p`, `pause`, `choice`) in `.cmd`/`.bat` scripts.
pub fn detect_interactive_script(path: &Path) -> bool {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if ext != "cmd" && ext != "bat" {
        return false;
    }
    let Ok(mut f) = std::fs::File::open(path) else {
        return false;
    };
    let mut buf = Vec::new();
    if f.by_ref().take(65_536).read_to_end(&mut buf).is_err() {
        return false;
    }
    let text = String::from_utf8_lossy(&buf);
    for line in text.lines() {
        let trimmed = line.trim().trim_start_matches('@').trim();
        if trimmed.is_empty() || trimmed.starts_with("::") {
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();
        if lower == "rem" || lower.starts_with("rem ") || lower.starts_with("rem\t") {
            continue;
        }
        if lower == "pause"
            || lower.starts_with("pause ")
            || lower.starts_with("pause\t")
            || lower.contains(" pause")
            || lower.starts_with("choice ")
            || lower == "choice"
            || lower.contains("set /p")
            || lower.contains("set/p")
        {
            return true;
        }
    }
    false
}

fn detect_version_label(root: &Path, bin: &Path, kind: RunnerKind) -> (Option<String>, Option<u32>) {
    match kind {
        RunnerKind::HustlerParity => {
            let rel = parse_play_cmd_release_at(&root.join("PLAY.cmd"));
            let made = read_trimmed_u32(&bin.join("made.txt"));
            let num = rel.or(made);
            (num.map(|n| format!("Release {n}")), num)
        }
        RunnerKind::Vodka => {
            if let Some(tag) = read_key_value_file(&root.join(".al-release.txt"), "tag") {
                return (Some(tag), None);
            }
            if let Some(ver) = read_changelog_first_version(&root.join("CHANGELOG.md")) {
                return (Some(format!("v{ver}")), None);
            }
            if root.join("Cargo.toml").is_file() {
                return (Some("Source Build".to_string()), None);
            }
            (None, None)
        }
        RunnerKind::LarpDirect => {
            if let Some(first) = read_first_nonempty_line(&root.join("BUILD.txt")) {
                return (Some(first), None);
            }
            if let Some(tag) = read_key_value_file(&root.join(".al-release.txt"), "tag") {
                return (Some(tag), None);
            }
            if let Some(heading) = read_readme_heading(&root.join("README.md"))
                .or_else(|| read_first_nonempty_line(&root.join("README.txt")))
            {
                return (Some(heading), None);
            }
            (None, None)
        }
        RunnerKind::CustomExe | RunnerKind::CustomCmd => {
            if let Some(first) = read_first_nonempty_line(&root.join("BUILD.txt")) {
                return (Some(first), None);
            }
            (None, None)
        }
    }
}

fn suggest_display_name(
    root: &Path,
    exe: &Path,
    kind: RunnerKind,
    version_label: Option<&str>,
) -> String {
    let folder = root
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "Runner".to_string());

    match kind {
        RunnerKind::HustlerParity => match version_label {
            Some(v) => format!("Hustler ({folder} · {v})"),
            None => format!("Hustler ({folder})"),
        },
        RunnerKind::Vodka => {
            if exe
                .to_string_lossy()
                .to_ascii_lowercase()
                .contains("\\target\\release\\")
            {
                format!("VODKA — Source Build ({folder})")
            } else if let Some(v) = version_label {
                if folder.eq_ignore_ascii_case("vodka") {
                    format!("VODKA {v}")
                } else {
                    format!("VODKA ({folder} · {v})")
                }
            } else {
                format!("VODKA ({folder})")
            }
        }
        RunnerKind::LarpDirect => {
            if let Some(v) = version_label {
                if v.len() <= 48 {
                    return v.to_string();
                }
            }
            let exe_stem = exe
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| "larp".to_string());
            format!("{folder} ({exe_stem})")
        }
        RunnerKind::CustomExe | RunnerKind::CustomCmd => {
            let stem = exe
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or(folder);
            stem
        }
    }
}

fn default_tags_for_kind(kind: RunnerKind, caps: &RunnerCapabilities) -> Vec<String> {
    let mut tags = Vec::new();
    match kind {
        RunnerKind::HustlerParity => tags.push("hustler".to_string()),
        RunnerKind::Vodka => tags.push("vodka".to_string()),
        RunnerKind::LarpDirect => tags.push("larp".to_string()),
        RunnerKind::CustomExe => tags.push("custom".to_string()),
        RunnerKind::CustomCmd => tags.push("script".to_string()),
    }
    if caps.has_dlss {
        tags.push("dlss".to_string());
    }
    if caps.has_vise {
        tags.push("vise".to_string());
    }
    if caps.has_fsr {
        tags.push("fsr".to_string());
    }
    tags
}

fn build_compat_notes(
    kind: RunnerKind,
    data_dir_mode: DataDirMode,
    caps: &RunnerCapabilities,
    version_label: Option<&str>,
) -> Vec<String> {
    let mut notes = Vec::new();
    match kind {
        RunnerKind::HustlerParity => {
            notes.push("Hustler/CoinTosser parity runner: launches bin\\larp.exe with canonical LARP_* baseline.".to_string());
        }
        RunnerKind::Vodka => {
            let ver = version_label.unwrap_or("VODKA");
            notes.push(format!(
                "{ver}: launches with MinimalPlusOverrides env policy (strips stale Hustler LARP_* vars to avoid cache/settings conflicts)."
            ));
        }
        RunnerKind::LarpDirect => {
            let ver = version_label.unwrap_or("larp");
            notes.push(format!(
                "{ver}: direct larp/VIctory runner using MinimalPlusOverrides env policy."
            ));
        }
        RunnerKind::CustomExe => {
            notes.push("Custom native executable launched with MinimalPlusOverrides env policy.".to_string());
        }
        RunnerKind::CustomCmd => {
            notes.push("Custom batch/PowerShell runner script (uses discrete OS args; never invokes powershell -Command).".to_string());
        }
    }
    match data_dir_mode {
        DataDirMode::RunnerLocal => {
            notes.push("Data Mode: Runner-Local (isolates saves, settings.ini, and shader cache from H:\\GTA6HUST).".to_string());
        }
        DataDirMode::Shared => {
            notes.push("Data Mode: Shared (passes launcher's primary data/ folder via LARP_DATA_DIR).".to_string());
        }
    }
    if caps.has_vise {
        let ver = caps.vise_version.as_deref().unwrap_or("installed");
        notes.push(format!(
            "Runner-local VISE detected ({ver}) with {} native mod(s), {} plugin(s), {} script(s).",
            caps.mods_count, caps.plugins_count, caps.scripts_count
        ));
    }
    notes
}

pub fn external_scope_notice(runner_name: &str, root: &Path) -> String {
    format!(
        "External runner selected ({runner_name}) — Graphics Studio, Controls Lab, and Mod Manager edit {} (Hustler); external runners use their own local configs/mods unless Shared Data is enabled.",
        root.display()
    )
}

fn parse_play_cmd_release_at(path: &Path) -> Option<u32> {
    let text = std::fs::read_to_string(path).ok()?;
    for line in text.lines() {
        let trimmed = line.trim().to_ascii_lowercase();
        if let Some(rest) = trimmed.strip_prefix("set ") {
            let rest = rest.trim().trim_matches('"');
            if let Some(val) = rest.strip_prefix("release=") {
                if let Ok(n) = val.trim().trim_matches('"').parse::<u32>() {
                    return Some(n);
                }
            }
        }
    }
    None
}

fn read_trimmed_u32(path: &Path) -> Option<u32> {
    std::fs::read_to_string(path)
        .ok()?
        .trim()
        .parse::<u32>()
        .ok()
}

fn read_key_value_file(path: &Path, key: &str) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some((k, v)) = trimmed.split_once('=') {
            if k.trim().eq_ignore_ascii_case(key) {
                let val = v.trim();
                if !val.is_empty() {
                    return Some(val.to_string());
                }
            }
        }
    }
    None
}

fn read_first_nonempty_line(path: &Path) -> Option<String> {
    let mut f = std::fs::File::open(path).ok()?;
    let mut buf = Vec::new();
    f.by_ref().take(4096).read_to_end(&mut buf).ok()?;
    let text = String::from_utf8_lossy(&buf);
    text.lines()
        .map(|l| l.trim())
        .find(|l| !l.is_empty())
        .map(|s| s.to_string())
}

fn read_readme_heading(path: &Path) -> Option<String> {
    let mut f = std::fs::File::open(path).ok()?;
    let mut buf = Vec::new();
    f.by_ref().take(4096).read_to_end(&mut buf).ok()?;
    let text = String::from_utf8_lossy(&buf);
    text.lines()
        .map(|l| l.trim())
        .find(|l| l.starts_with('#'))
        .map(|l| l.trim_start_matches('#').trim().to_string())
        .filter(|s| !s.is_empty())
}

fn read_changelog_first_version(path: &Path) -> Option<String> {
    let mut f = std::fs::File::open(path).ok()?;
    let mut buf = Vec::new();
    f.by_ref().take(8192).read_to_end(&mut buf).ok()?;
    let text = String::from_utf8_lossy(&buf);
    for line in text.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("## ") {
            let token = rest.split_whitespace().next().unwrap_or("").trim_start_matches('v');
            if token
                .chars()
                .next()
                .map(|c| c.is_ascii_digit())
                .unwrap_or(false)
                && token.contains('.')
            {
                return Some(token.to_string());
            }
        }
    }
    None
}

fn read_vise_bundle_version(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    let val: Value = serde_json::from_str(&text).ok()?;
    val.get("version")
        .or_else(|| val.get("vise_version"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
}

fn args_reference_game(args: &[String]) -> bool {
    args.iter()
        .any(|a| a.contains("{game_exe}") || a.contains("{game_dir}"))
}

fn norm_key(p: &Path) -> String {
    p.to_string_lossy().to_ascii_lowercase()
}

fn path_eq_ci(a: &Path, b: &Path) -> bool {
    a.to_string_lossy()
        .eq_ignore_ascii_case(&b.to_string_lossy())
}

/// Checks whether any path component is a protected backup/disabled directory.
pub fn has_forbidden_runner_segment(path: &Path) -> bool {
    for comp in path.components() {
        if let Component::Normal(os) = comp {
            let s = os.to_string_lossy().to_ascii_lowercase();
            if matches!(s.as_str(), "backups" | ".backup" | ".disabled" | "disabled-staging") {
                return true;
            }
        }
    }
    false
}
