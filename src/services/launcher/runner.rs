use crate::core::config_io::{
    WritePolicy, atomic_write_bytes, sanitize_text_bytes, write_root_txt,
};
use crate::core::locks::{
    CrashRecoveryRecord, GameLockGuard, GameRunState, SelfManagedRun, clear_crash_recovery,
    probe_playing_lock, save_crash_recovery,
};
use crate::core::paths::{ConsoleTier, LauncherPaths, TITLE_ID};
use crate::core::prefs::{self, LauncherPrefs};
use crate::ipc::dispatch::AppContext;
use crate::ipc::protocol::{ApiError, ApiResult, EventEmitter};
use crate::services::graphics::schema::SERIES_S_BOOTSTRAP_INI;
use crate::services::graphics::{
    read_effective_ray_reconstruction, read_root_txt_clean, sync_rays_txt_from_console,
};
use crate::services::launcher::preflight::{check_direct3d_agility, check_vc_runtime};
use crate::services::runners::{
    DataDirMode, EnvPolicy, ResolvedRunnerSpec, resolve_active_runner_for_tier,
};
use chrono::Utc;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
#[cfg(windows)]
use std::os::windows::io::AsRawHandle;
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};
use walkdir::WalkDir;
#[cfg(windows)]
use windows::Win32::Foundation::{CloseHandle, HANDLE};
#[cfg(windows)]
use windows::Win32::System::JobObjects::{AssignProcessToJobObject, CreateJobObjectW};

#[cfg(windows)]
const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Minimal verified Hustler built-in KBM config written ONLY to `.launcher/safe-bindings.ini`
/// when launching Safe/Vanilla Mode with `temp_enable_builtin_kbm = true` (#19.3, #21.6).
/// Never mutates `H:\GTA6HUST\bindings.ini`.
const SAFE_BINDINGS_INI: &str = "\
# Temporary Hustler Built-In KBM bindings for Safe / Vanilla Mode.\r\n\
# Loaded exclusively via LARP_MNK_BINDINGS — H:\\GTA6HUST\\bindings.ini stays untouched.\r\n\
Enabled = 1\r\n\
NativeAim = 1\r\n\
MenuMouse = 1\r\n";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchMode {
    Normal,
    NoNativeMods,
    FullVanilla,
}

impl LaunchMode {
    pub fn parse(raw: Option<&str>) -> ApiResult<Self> {
        match raw.unwrap_or("normal").trim().to_ascii_lowercase().as_str() {
            "normal" | "" => Ok(LaunchMode::Normal),
            "no_native_mods" => Ok(LaunchMode::NoNativeMods),
            "full_vanilla" => Ok(LaunchMode::FullVanilla),
            other => Err(ApiError::validation(format!(
                "Invalid launch mode `{other}` (expected normal, no_native_mods, or full_vanilla)"
            ))),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            LaunchMode::Normal => "normal",
            LaunchMode::NoNativeMods => "no_native_mods",
            LaunchMode::FullVanilla => "full_vanilla",
        }
    }
}

/// Pure, unit-testable environment builder implementing full `PLAY.cmd` parity
/// (`EnvPolicy::HustlerBaseline`) AND safe isolated external runner environments
/// (`EnvPolicy::MinimalPlusOverrides`, #35.2 / #36.2).
///
/// Key invariants verified in unit tests:
/// - Caller strips ALL inherited `LARP_*` before applying this map.
/// - NEVER emits `LARP_DLSS_PRESET=a` or `LARP_DLSS_RR_PRESET=a` (#20.2, #21.6).
/// - Omits `LARP_RR` by default unless `prefs.lock_larp_rr_env == true` (#20.1, #21.6).
/// - External runners (`MinimalPlusOverrides`) NEVER receive Hustler's `LARP_CACHE_DIR`,
///   `LARP_TILE_HEAP_MB`, or `LARP_PC_DLSS`.
pub fn build_launch_env(
    paths: &LauncherPaths,
    spec: &ResolvedRunnerSpec,
    prefs: &LauncherPrefs,
    mode: LaunchMode,
    safe_bindings_path: Option<&Path>,
    request_env_overrides: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    let mut env = BTreeMap::new();

    if let Some(game_dir) = paths.read_game_dir() {
        env.insert(
            "LARP_GAME_DIR".to_string(),
            game_dir.display().to_string(),
        );
    }

    match spec.env_policy {
        EnvPolicy::HustlerBaseline => {
            // Exact PLAY.cmd baseline (`PLAY.cmd:216-226`)
            if spec.console_tier == ConsoleTier::SeriesS {
                env.insert("LARP_CONSOLE".to_string(), "series-s".to_string());
            }
            env.insert(
                "LARP_DATA_DIR".to_string(),
                spec.data_dir.display().to_string(),
            );
            env.insert(
                "LARP_CACHE_DIR".to_string(),
                spec.cache_dir.display().to_string(),
            );
            env.insert("LARP_DSTORAGE_CACHE_GB".to_string(), "200".to_string());
            if let Some(owned) = prefs.entitlements.resolved_larp_owned() {
                env.insert("LARP_OWNED".to_string(), owned);
            }
            env.insert("LARP_WEATHER_FIX".to_string(), "1".to_string());
            env.insert("LARP_RAIN_FIX".to_string(), "1".to_string());
            env.insert("LARP_PARACHUTE_GUARD".to_string(), "1".to_string());
            env.insert("LARP_TILE_HEAP_MB".to_string(), "12288".to_string());
            env.insert("LARP_SMOOTH_LAMP_SHADOWS".to_string(), "1".to_string());

            // Conditional NVIDIA DLL detection (`PLAY.cmd:298-302`)
            let dlss_dir = spec.bin_dir.join("dlss");
            let sl_dir = spec.bin_dir.join("streamline");
            if dlss_dir.join("nvngx_dlss.dll").is_file() {
                env.insert("LARP_PC_DLSS".to_string(), "1".to_string());
            }
            if sl_dir.join("sl.interposer.dll").is_file() {
                env.insert("LARP_PC_STREAMLINE".to_string(), "1".to_string());
            }

            // Omit LARP_RR by default so `settings.ini` stays unlocked in F10 (#20.1, #21.6).
            // Only emit LARP_RR if user explicitly enabled `prefs.lock_larp_rr_env`.
            if prefs.lock_larp_rr_env && dlss_dir.join("nvngx_dlssd.dll").is_file() {
                let rr_on = read_effective_ray_reconstruction(paths, spec.console_tier);
                env.insert(
                    "LARP_RR".to_string(),
                    if rr_on { "on" } else { "off" }.to_string(),
                );
            }

            // CRITICAL (#20.2): NEVER emit `LARP_DLSS_PRESET=a` or `LARP_DLSS_RR_PRESET=a`!
            // `dlss.rs:119` parses `"a"` as Preset A (1) rather than Auto F/K-M-L.
            let sr = read_root_txt_clean(&paths.dlss_preset_txt(), "a");
            if sr != "a" && !sr.is_empty() {
                env.insert("LARP_DLSS_PRESET".to_string(), sr);
            }
            let rr = read_root_txt_clean(&paths.rr_preset_txt(), "a");
            if rr != "a" && !rr.is_empty() {
                env.insert("LARP_DLSS_RR_PRESET".to_string(), rr);
            }

            // Apply launcher prefs overrides, runner overrides, then per-launch request overrides.
            for (k, v) in &prefs.env_overrides {
                apply_env_override(&mut env, k, v);
            }
            for (k, v) in &spec.env_overrides {
                apply_env_override(&mut env, k, v);
            }
            for (k, v) in request_env_overrides {
                apply_env_override(&mut env, k, v);
            }
        }
        EnvPolicy::MinimalPlusOverrides => {
            // External runner (#35.2 / #36.2): NEVER inject Hustler's cache/heap/DLSS vars!
            if spec.data_dir_mode == DataDirMode::Shared {
                env.insert(
                    "LARP_DATA_DIR".to_string(),
                    spec.data_dir.display().to_string(),
                );
            }
            if spec.console_tier == ConsoleTier::SeriesS {
                env.insert("LARP_CONSOLE".to_string(), "series-s".to_string());
            }
            for (k, v) in &spec.env_overrides {
                apply_env_override(&mut env, k, v);
            }
            for (k, v) in request_env_overrides {
                apply_env_override(&mut env, k, v);
            }
        }
    }

    if mode != LaunchMode::Normal && spec.supports_no_native_mods {
        env.insert("LARP_NO_MODS".to_string(), "1".to_string());
    }
    if let Some(safe_path) = safe_bindings_path {
        env.insert(
            "LARP_MNK_BINDINGS".to_string(),
            safe_path.display().to_string(),
        );
    }

    env
}

fn apply_env_override(env: &mut BTreeMap<String, String>, key: &str, val: &str) {
    let trimmed = val.trim();
    if trimmed.is_empty() {
        return;
    }
    // Never let an accidental `"a"` override slip into DLSS/RR preset env vars (#20.2).
    if (key.eq_ignore_ascii_case("LARP_DLSS_PRESET")
        || key.eq_ignore_ascii_case("LARP_DLSS_RR_PRESET"))
        && trimmed.eq_ignore_ascii_case("a")
    {
        env.remove(key);
        return;
    }
    env.insert(key.to_string(), trimmed.to_string());
}

/// Writes `.launcher/safe-bindings.ini` (`Enabled = 1`) for zero-mutation Safe/Vanilla KBM.
pub fn prepare_safe_bindings_ini(ctx: &AppContext) -> ApiResult<PathBuf> {
    let path = ctx.paths.safe_bindings_ini();
    atomic_write_bytes(
        ctx,
        &path,
        SAFE_BINDINGS_INI.as_bytes(),
        &WritePolicy::internal_state("launch", "prepare_safe_bindings"),
    )?;
    Ok(path)
}

/// First-run atomic save bootstrap (`PLAY.cmd:147-155`):
/// If `mine_title/saves` has 0 files and `theirs_title/saves` has >= 1 file, copy into
/// `mine_title/saves.new` and atomically rename to `saves`.
/// Safely resolves top-level NTFS directory junctions so custom active save folders are
/// preserved intact and never rejected or overwritten.
pub fn copy_saves_if_needed(
    paths: &LauncherPaths,
    mine_title: &Path,
    theirs_title: &Path,
) -> ApiResult<bool> {
    let mine_saves = mine_title.join("saves");
    let theirs_saves = theirs_title.join("saves");
    paths.assert_writable_launcher_target(mine_title)?;

    let mine_is_junction = crate::services::saves::junction::is_directory_junction(&mine_saves);
    let mine_effective = crate::services::saves::junction::resolve_effective_dir(&mine_saves);
    let theirs_effective = crate::services::saves::junction::resolve_effective_dir(&theirs_saves);

    paths.assert_not_inside_game_dir(&mine_effective)?;
    if !mine_is_junction {
        paths.assert_writable_launcher_target(&mine_saves)?;
    }

    if has_any_file(&mine_effective) || !has_any_file(&theirs_effective) {
        return Ok(false);
    }

    if mine_is_junction {
        // Custom active saves folder is linked via NTFS junction: copy into the resolved
        // target directory without deleting or replacing the junction reparse point.
        if !mine_effective.is_dir() {
            return Ok(false);
        }
        let staging = mine_effective.join(".__bootstrap_new");
        if staging.exists() {
            let _ = std::fs::remove_dir_all(&staging);
        }
        copy_dir_recursive(&theirs_effective, &staging)?;
        for item in std::fs::read_dir(&staging)? {
            let item = item?;
            std::fs::rename(item.path(), mine_effective.join(item.file_name()))?;
        }
        let _ = std::fs::remove_dir_all(&staging);
        return Ok(true);
    }

    let staging = mine_title.join("saves.new");
    if staging.exists() {
        std::fs::remove_dir_all(&staging)?;
    }
    copy_dir_recursive(&theirs_effective, &staging)?;
    if mine_saves.exists() {
        std::fs::remove_dir_all(&mine_saves)?;
    }
    std::fs::rename(&staging, &mine_saves)?;
    Ok(true)
}

/// First-run Series S `settings.ini` bootstrap (`PLAY.cmd:157-161`).
pub fn bootstrap_series_s_if_needed(ctx: &AppContext, tier: ConsoleTier) -> ApiResult<bool> {
    if tier != ConsoleTier::SeriesS {
        return Ok(false);
    }
    let ini = ctx.paths.settings_ini(ConsoleTier::SeriesS);
    if ini.is_file() {
        return Ok(false);
    }
    atomic_write_bytes(
        ctx,
        &ini,
        SERIES_S_BOOTSTRAP_INI.as_bytes(),
        &WritePolicy::strict("launch", "bootstrap_series_s_settings"),
    )?;
    Ok(true)
}

/// Rotates `<logs_dir>\play.log` -> `<logs_dir>\play-before.log` (`PLAY.cmd:306`).
pub fn rotate_play_log(logs_dir: &Path) -> ApiResult<()> {
    std::fs::create_dir_all(logs_dir)?;
    let current = logs_dir.join("play.log");
    let before = logs_dir.join("play-before.log");
    if current.is_file() {
        let _ = std::fs::remove_file(&before);
        std::fs::rename(&current, &before)?;
    }
    Ok(())
}

pub fn play(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    if ctx.locks.is_game_running() {
        return Err(ApiError::locked(
            "Grand Theft Auto VI (or a shader/setup tool) is already running.",
        ));
    }

    let mode = LaunchMode::parse(params.get("mode").and_then(|v| v.as_str()))?;
    let tier = params
        .get("console")
        .and_then(|v| v.as_str())
        .and_then(ConsoleTier::from_str_opt)
        .unwrap_or_else(|| ctx.paths.read_console_tier());

    let temp_enable_builtin_kbm = params
        .get("temp_enable_builtin_kbm")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    let mut req_env = BTreeMap::new();
    if let Some(obj) = params.get("env_overrides").and_then(|v| v.as_object()) {
        for (k, v) in obj {
            if let Some(s) = v.as_str() {
                req_env.insert(k.clone(), s.to_string());
            }
        }
    }

    let spec = resolve_active_runner_for_tier(ctx, tier)?;

    if mode == LaunchMode::FullVanilla && !spec.supports_full_vanilla_swap {
        return Err(ApiError::validation(
            "Full Vanilla Bypass is only supported for the built-in Hustler install (external runner folders are never modified).",
        ));
    }
    if mode != LaunchMode::Normal && !spec.supports_no_native_mods {
        return Err(ApiError::validation(
            "Selected runner does not support LARP_NO_MODS safe launch mode.",
        ));
    }

    // Preflight verification before touching any locks or spawning.
    if spec.uses_hustler_parity {
        let Some(game_dir) = ctx.paths.read_game_dir() else {
            return Err(ApiError::preflight(
                "game-dir.txt is missing — configure your GTA VI game folder in Setup first.",
            ));
        };
        if !game_dir.join("game_scarlett_master.exe").is_file()
            || !game_dir.join("shaders.rpf").is_file()
        {
            return Err(ApiError::preflight(format!(
                "Game files missing in {} — check game-dir.txt in Setup.",
                game_dir.display()
            )));
        }
        if !spec.executable.is_file() {
            return Err(ApiError::preflight(format!(
                "Executable {} is missing — run Setup / Repair to build bin\\larp.exe.",
                spec.executable.display()
            )));
        }
        if !spec.bin_dir.join("render.pack").is_file() {
            return Err(ApiError::preflight(
                "bin\\render.pack is missing — run Setup / Repair to compile shaders.",
            ));
        }
        if !check_vc_runtime() {
            return Err(ApiError::preflight(
                "Microsoft Visual C++ 2015-2022 x64 runtime is missing in System32.",
            ));
        }
        if !check_direct3d_agility(&ctx.paths) {
            return Err(ApiError::preflight(
                "Direct3D 12 Agility SDK 1.621.0 (bin\\D3D12\\D3D12Core.dll) is missing or hash mismatch — run Setup / Repair.",
            ));
        }
    } else if !spec.executable.is_file() && !spec.raw_executable.is_file() {
        return Err(ApiError::preflight(format!(
            "Runner executable not found: {}",
            spec.raw_executable.display()
        )));
    }

    // Hustler parity filesystem prep (only for built-in / Hustler parity runs)
    if spec.is_builtin && spec.uses_hustler_parity {
        let mine_title = spec.data_dir.join(TITLE_ID);
        let theirs_title = spec.other_data_dir.join(TITLE_ID);
        if probe_playing_lock(&mine_title.join("playing"))
            || probe_playing_lock(&theirs_title.join("playing"))
        {
            return Err(ApiError::locked(
                "Another instance already holds a Hustler playing lock.",
            ));
        }
        std::fs::create_dir_all(&mine_title)?;
        std::fs::create_dir_all(&theirs_title)?;
        std::fs::create_dir_all(&spec.cache_dir)?;

        copy_saves_if_needed(&ctx.paths, &mine_title, &theirs_title)?;
        bootstrap_series_s_if_needed(ctx, tier)?;
        write_root_txt(
            ctx,
            &ctx.paths.console_txt(),
            tier.as_str(),
            &WritePolicy::strict("launch", "sync_console_on_play"),
        )?;
        sync_rays_txt_from_console(ctx, tier)?;
    }

    // Acquire cross-console `THEIRS\playing` lock ONLY for built-in Hustler parity (#35.3 / #36.3).
    let lock_guard = if spec.acquire_hustler_playing_lock {
        let theirs_playing = spec.other_data_dir.join(TITLE_ID).join("playing");
        Some(GameLockGuard::acquire(theirs_playing)?)
    } else {
        None
    };

    // Zero-mutation Safe Mode KBM via `.launcher/safe-bindings.ini` (#19.3 / #21.6)
    let safe_bindings = if mode != LaunchMode::Normal && temp_enable_builtin_kbm {
        Some(prepare_safe_bindings_ini(ctx)?)
    } else {
        None
    };

    // Full Vanilla VISE proxy swap (strictly built-in only, crash-safe recovery recorded FIRST)
    let mut swapped_xinput = false;
    if mode == LaunchMode::FullVanilla && spec.supports_full_vanilla_swap {
        let active_xinput = ctx.paths.bin_xinput_dll();
        let off_xinput = ctx.paths.bin_xinput_dll_off();
        if active_xinput.is_file() {
            save_crash_recovery(
                &ctx.paths,
                &CrashRecoveryRecord {
                    created_at_utc: Utc::now().to_rfc3339(),
                    xinput_swapped: true,
                    mode: mode.as_str().to_string(),
                },
            )?;
            std::fs::rename(&active_xinput, &off_xinput)?;
            swapped_xinput = true;
        }
    }

    let launcher_prefs = prefs::load_prefs(&ctx.paths);
    let child_env = build_launch_env(
        &ctx.paths,
        &spec,
        &launcher_prefs,
        mode,
        safe_bindings.as_deref(),
        &req_env,
    );

    rotate_play_log(&spec.logs_dir)?;
    let play_log_path = spec.logs_dir.join("play.log");

    let mut cmd = build_os_launch_command(&spec.executable, &spec.args, &child_env, &ctx.paths)?;
    cmd.current_dir(&spec.working_dir);
    // Strip ALL inherited `LARP_*` vars before setting exact parity env
    for (k, _) in std::env::vars_os() {
        if k.to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("LARP_")
        {
            cmd.env_remove(k);
        }
    }
    for (k, v) in &child_env {
        cmd.env(k, v);
    }

    let spawn_res = if spec.interactive_console {
        // Interactive `.cmd`/`.bat` scripts launch in a visible console so `set /p` never hangs (#35.4).
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NEW_CONSOLE);
        cmd.spawn()
    } else {
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        cmd.spawn()
    };

    let mut child = match spawn_res {
        Ok(c) => c,
        Err(e) => {
            if swapped_xinput {
                restore_xinput_clean(&ctx.paths);
            }
            drop(lock_guard);
            return Err(ApiError::io(format!(
                "Failed to spawn {}: {e}",
                spec.executable.display()
            )));
        }
    };

    let pid = child.id();
    let job_handle = attach_to_job_object(&child);

    let truekeys_loaded = mode == LaunchMode::Normal
        && spec.is_builtin
        && ctx.paths.bin_mods_dir().join("truekeys.dll").is_file();
    let bindings_active = safe_bindings.is_some()
        || (!truekeys_loaded && spec.is_builtin && is_bindings_enabled(&ctx.paths));

    ctx.locks.set_self_run(
        SelfManagedRun {
            state: GameRunState::Running,
            pid: Some(pid),
            console_tier: Some(tier),
            truekeys_loaded_at_boot: truekeys_loaded,
            bindings_active_at_boot: bindings_active,
            watched_process_name: Some(spec.watched_process_name.clone()),
        },
        &ctx.emitter,
    );

    // Pipe stdout + stderr to `logs/play.log` and 75ms batched `log_chunk` push events.
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    if stdout.is_some() || stderr.is_some() {
        spawn_log_tee_threads(stdout, stderr, play_log_path.clone(), ctx.emitter.clone());
    }

    // Launch-time target monitor enforcement: Hustler creates its initial window on
    // MONITOR_DEFAULTTOPRIMARY (no LARP_MONITOR env var), and natively adapts bounds & refresh Hz
    // on WM_WINDOWPOSCHANGED. If the user targeted a non-primary (or explicitly chosen) display,
    // spawn a bounded 30s background watcher that snaps the game HWND as soon as it appears.
    let effective_target_monitor = params
        .get("target_monitor")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| launcher_prefs.target_game_monitor.clone());

    if let Some(ref target_dev) = effective_target_monitor {
        let attached = crate::services::monitors::enumerate_monitors(0);
        if let Some(target) = attached
            .iter()
            .find(|m| m.device_name.eq_ignore_ascii_case(target_dev))
        {
            if !target.is_primary || !spec.is_builtin {
                crate::services::monitors::spawn_launch_monitor_watcher(
                    pid,
                    spec.watched_process_name.clone(),
                    target.device_name.clone(),
                    Arc::clone(&ctx.locks),
                    ctx.emitter.clone(),
                );
            }
        }
    }

    // Background process monitor: keeps lock_guard + Job Object alive until child exits,
    // restores `xinput1_4.dll` if Full Vanilla, and clears self_run state.
    let locks = Arc::clone(&ctx.locks);
    let paths = Arc::clone(&ctx.paths);
    let emitter = ctx.emitter.clone();
    std::thread::Builder::new()
        .name("game-process-waiter".to_string())
        .spawn(move || {
            let exit_code = match child.wait() {
                Ok(status) => status.code(),
                Err(_) => None,
            };
            drop(job_handle);
            drop(lock_guard);
            if swapped_xinput {
                restore_xinput_clean(&paths);
            }
            locks.clear_self_run(exit_code, &emitter);
        })
        .ok();

    Ok(json!({
        "launched": true,
        "pid": pid,
        "runner_id": spec.runner_id,
        "runner_name": spec.runner_name,
        "console": tier.as_str(),
        "mode": mode.as_str(),
        "interactive_console": spec.interactive_console,
        "play_log": play_log_path.display().to_string(),
        "target_game_monitor": effective_target_monitor,
    }))
}

#[cfg(windows)]
fn build_os_launch_command(
    executable: &Path,
    args: &[String],
    _child_env: &BTreeMap<String, String>,
    _paths: &LauncherPaths,
) -> ApiResult<Command> {
    let mut cmd = Command::new(executable);
    cmd.args(args);
    Ok(cmd)
}

#[cfg(not(windows))]
fn build_os_launch_command(
    executable: &Path,
    args: &[String],
    child_env: &BTreeMap<String, String>,
    paths: &LauncherPaths,
) -> ApiResult<Command> {
    if !crate::core::linux_compat::is_windows_executable_path(executable) {
        let mut cmd = Command::new(executable);
        cmd.args(args);
        return Ok(cmd);
    }
    let runtime = crate::core::linux_compat::detect_windows_compat_runtime(Some(child_env))
        .ok_or_else(|| {
            ApiError::preflight(format!(
                "Cannot launch Windows executable {} on Linux without Proton (Steam / umu-run) or Wine. Install Steam Proton, umu-run, or Wine, or set GTA6HUST_PROTON / WINE.",
                executable.display()
            ))
        })?;
    let wineprefix = paths.wineprefix_dir();
    let _ = std::fs::create_dir_all(&wineprefix);
    let (host_exe, host_args, extra_env) =
        crate::core::linux_compat::build_compat_command(&runtime, executable, args, &wineprefix);
    let mut cmd = Command::new(host_exe);
    cmd.args(host_args);
    for (k, v) in extra_env {
        if !child_env.contains_key(&k) && std::env::var_os(&k).is_none() {
            cmd.env(k, v);
        }
    }
    Ok(cmd)
}

#[cfg(windows)]
pub fn open_play_cmd_setup(ctx: &AppContext) -> ApiResult<Value> {
    if ctx.locks.is_game_running() {
        return Err(ApiError::locked(
            "Cannot open PLAY.cmd setup while the game is running.",
        ));
    }
    let play_cmd = ctx.paths.play_cmd();
    if !play_cmd.is_file() {
        return Err(ApiError::not_found(format!(
            "PLAY.cmd not found at {}",
            play_cmd.display()
        )));
    }
    Command::new("cmd.exe")
        .args(["/k", "PLAY.cmd", "setup"])
        .current_dir(ctx.paths.root())
        .creation_flags(CREATE_NEW_CONSOLE)
        .spawn()
        .map_err(|e| ApiError::io(format!("Failed to launch PLAY.cmd setup terminal: {e}")))?;
    Ok(json!({ "opened": true }))
}

#[cfg(not(windows))]
pub fn open_play_cmd_setup(ctx: &AppContext) -> ApiResult<Value> {
    if ctx.locks.is_game_running() {
        return Err(ApiError::locked(
            "Cannot open setup terminal while the game is running.",
        ));
    }
    let play_sh = ctx.paths.root().join("PLAY.sh");
    if !play_sh.is_file() {
        return Err(ApiError::validation(
            "PLAY.cmd is a Windows batch script. Use the built-in Setup / Repair wizard natively on Linux, or provide PLAY.sh.",
        ));
    }
    for (term, flag) in [
        ("x-terminal-emulator", "-e"),
        ("konsole", "-e"),
        ("gnome-terminal", "--"),
        ("xfce4-terminal", "-x"),
        ("kitty", "--"),
        ("alacritty", "-e"),
    ] {
        if Command::new(term)
            .args([flag, "/bin/sh", &play_sh.display().to_string(), "setup"])
            .current_dir(ctx.paths.root())
            .spawn()
            .is_ok()
        {
            return Ok(json!({ "opened": true }));
        }
    }
    Err(ApiError::io(
        "No Linux terminal emulator found in PATH to open PLAY.sh setup.",
    ))
}

#[cfg(windows)]
struct JobGuard(HANDLE);
#[cfg(windows)]
unsafe impl Send for JobGuard {}
#[cfg(windows)]
impl Drop for JobGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

#[cfg(not(windows))]
struct JobGuard;

/// Assigns child process to a Win32 Job Object (without KILL_ON_JOB_CLOSE so the game
/// stays alive if the launcher is closed) to track lifetime cleanly.
#[cfg(windows)]
fn attach_to_job_object(child: &std::process::Child) -> Option<JobGuard> {
    unsafe {
        let job = CreateJobObjectW(None, None).ok()?;
        let proc_handle = HANDLE(child.as_raw_handle());
        if AssignProcessToJobObject(job, proc_handle).is_err() {
            let _ = CloseHandle(job);
            return None;
        }
        Some(JobGuard(job))
    }
}

#[cfg(not(windows))]
fn attach_to_job_object(_child: &std::process::Child) -> Option<JobGuard> {
    Some(JobGuard)
}

fn spawn_log_tee_threads(
    stdout: Option<std::process::ChildStdout>,
    stderr: Option<std::process::ChildStderr>,
    log_path: PathBuf,
    emitter: EventEmitter,
) {
    let (tx, rx) = crossbeam_channel::bounded::<String>(4096);

    if let Some(out) = stdout {
        let tx_out = tx.clone();
        std::thread::Builder::new()
            .name("game-stdout-reader".to_string())
            .spawn(move || read_stream_lines(out, tx_out))
            .ok();
    }
    if let Some(err) = stderr {
        let tx_err = tx.clone();
        std::thread::Builder::new()
            .name("game-stderr-reader".to_string())
            .spawn(move || read_stream_lines(err, tx_err))
            .ok();
    }
    drop(tx);

    std::thread::Builder::new()
        .name("game-log-tee".to_string())
        .spawn(move || {
            let mut log_file = OpenOptions::new()
                .create(true)
                .append(true)
                .open(&log_path)
                .ok();
            let mut batch: Vec<String> = Vec::new();
            let mut batch_bytes = 0usize;
            let mut last_flush = Instant::now();
            const FLUSH_INTERVAL: Duration = Duration::from_millis(75);
            const MAX_BATCH_BYTES: usize = 64 * 1024;

            loop {
                match rx.recv_timeout(Duration::from_millis(40)) {
                    Ok(line) => {
                        if let Some(ref mut f) = log_file {
                            let _ = writeln!(f, "{line}");
                        }
                        batch_bytes += line.len() + 1;
                        batch.push(line);
                        if batch_bytes >= MAX_BATCH_BYTES || last_flush.elapsed() >= FLUSH_INTERVAL {
                            flush_log_batch(&emitter, "play.log", &mut batch, &mut batch_bytes, &mut log_file);
                            last_flush = Instant::now();
                        }
                    }
                    Err(crossbeam_channel::RecvTimeoutError::Timeout) => {
                        if !batch.is_empty() && last_flush.elapsed() >= FLUSH_INTERVAL {
                            flush_log_batch(&emitter, "play.log", &mut batch, &mut batch_bytes, &mut log_file);
                            last_flush = Instant::now();
                        }
                    }
                    Err(crossbeam_channel::RecvTimeoutError::Disconnected) => {
                        if !batch.is_empty() {
                            flush_log_batch(&emitter, "play.log", &mut batch, &mut batch_bytes, &mut log_file);
                        }
                        break;
                    }
                }
            }
        })
        .ok();
}

fn read_stream_lines<R: std::io::Read>(reader: R, tx: crossbeam_channel::Sender<String>) {
    let mut buf_reader = BufReader::new(reader);
    let mut raw = Vec::new();
    loop {
        raw.clear();
        match buf_reader.read_until(b'\n', &mut raw) {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                let text = sanitize_text_bytes(&raw);
                let line = text.trim_end_matches(['\r', '\n']).to_string();
                if tx.send(line).is_err() {
                    break;
                }
            }
        }
    }
}

fn flush_log_batch(
    emitter: &EventEmitter,
    source: &str,
    batch: &mut Vec<String>,
    batch_bytes: &mut usize,
    file: &mut Option<File>,
) {
    if let Some(f) = file.as_mut() {
        let _ = f.flush();
    }
    let lines = std::mem::take(batch);
    *batch_bytes = 0;
    emitter.emit(
        "log_chunk",
        json!({
            "source": source,
            "lines": lines,
        }),
    );
}

fn restore_xinput_clean(paths: &LauncherPaths) {
    let off = paths.bin_xinput_dll_off();
    let active = paths.bin_xinput_dll();
    if off.is_file() && !active.exists() {
        let _ = std::fs::rename(&off, &active);
    }
    let _ = clear_crash_recovery(paths);
}

fn is_bindings_enabled(paths: &LauncherPaths) -> bool {
    std::fs::read(paths.bindings_ini())
        .ok()
        .map(|b| {
            crate::core::ini_patch::parse_ini(&b)
                .get_flat("enabled")
                .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
                .unwrap_or(false)
        })
        .unwrap_or(false)
}

fn has_any_file(dir: &Path) -> bool {
    let resolved = crate::services::saves::junction::resolve_effective_dir(dir);
    if !resolved.is_dir() {
        return false;
    }
    WalkDir::new(&resolved)
        .follow_links(false)
        .into_iter()
        .flatten()
        .any(|e| e.file_type().is_file())
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in WalkDir::new(src) {
        let entry = entry?;
        let rel = entry
            .path()
            .strip_prefix(src)
            .map_err(std::io::Error::other)?;
        let target = dst.join(rel);
        if entry.file_type().is_dir() {
            std::fs::create_dir_all(&target)?;
        } else if entry.file_type().is_file() {
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

/// Applies hidden-console creation flags on Windows (no-op on Linux/POSIX).
pub fn configure_background_command(cmd: &mut Command) {
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    #[cfg(not(windows))]
    let _ = cmd;
}

/// Helper used by Windows callers for non-game utility processes.
#[cfg(windows)]
pub fn no_window_flag() -> u32 {
    CREATE_NO_WINDOW
}
