use crate::core::config_io::{WritePolicy, patch_ini_file, sha256_file, write_root_txt};
use crate::core::ini_patch::{Eol, IniOp, IniPatchMode, parse_ini};
use crate::core::paths::{ConsoleTier, LauncherPaths};
use crate::core::prefs;
use crate::ipc::dispatch::AppContext;
use crate::ipc::protocol::{ApiError, ApiResult};
use crate::services::graphics::presets::detect_active_preset_for_console;
use crate::services::graphics::{
    read_effective_ray_reconstruction, read_root_txt_clean, read_vise_frame_gen_compat,
    sync_rays_txt_from_console,
};
use serde_json::{Value, json};
use std::path::Path;
use walkdir::WalkDir;

/// Exact SHA-256 of Microsoft Direct3D 12 Agility SDK 1.621.0 `D3D12Core.dll`
/// (verified from `source/apps/shadermaker/src/fetch.rs:34`).
pub const D3D12_CORE_1_621_0_SHA256: &str =
    "156098a8827828f378fc62d1a148b44cd062429e7dec14f109540f7b5b2048df";

const NVIDIA_CORE_DLLS: &[&str] = &[
    "dlss/nvngx_dlss.dll",
    "dlss/nvngx_dlssd.dll",
    "streamline/nvngx_dlss.dll",
    "streamline/nvngx_dlssg.dll",
    "streamline/sl.common.dll",
    "streamline/sl.dlss.dll",
    "streamline/sl.dlss_g.dll",
    "streamline/sl.interposer.dll",
    "streamline/sl.pcl.dll",
    "streamline/sl.reflex.dll",
];

#[cfg(windows)]
const VC_RUNTIME_DLLS: &[&str] = &[
    "vcruntime140.dll",
    "vcruntime140_1.dll",
    "msvcp140.dll",
];

pub fn get_preflight(ctx: &AppContext) -> ApiResult<Value> {
    let paths = &ctx.paths;
    let tier = paths.read_console_tier();

    let game_dir_opt = paths.read_game_dir();
    let (game_dir_str, game_dir_ok) = match &game_dir_opt {
        Some(dir) => (
            dir.display().to_string(),
            dir.join("game_scarlett_master.exe").is_file() && dir.join("shaders.rpf").is_file(),
        ),
        None => (String::new(), false),
    };

    let expected_release = paths.parse_play_cmd_release().unwrap_or(6);
    let made_version = std::fs::read_to_string(paths.bin_made_txt())
        .ok()
        .and_then(|s| s.trim().parse::<u32>().ok());
    let made_ok = made_version == Some(expected_release);

    let larp_exists = paths.bin_larp_exe().is_file();
    let hustler_exists = paths.bin_hustler_exe().is_file();
    let hustler_game_dll_exists = paths.bin_hustler_game_dll().is_file();
    let shadermaker_exists = paths.bin_shadermaker_exe().is_file();
    let render_pack_exists = paths.bin_render_pack().is_file();
    let render_pack_summary = build_render_pack_summary(paths);

    let vc_runtime_ok = check_vc_runtime();
    let direct3d_ok = check_direct3d_agility(paths);
    let nvidia_ok = check_nvidia_core_dlls(paths);

    let dlss_dir = paths.bin_dlss_dir();
    let sl_dir = paths.bin_streamline_dir();
    let dlss_dlls = json!({
        "dlss": dlss_dir.join("nvngx_dlss.dll").is_file(),
        "dlssd": dlss_dir.join("nvngx_dlssd.dll").is_file(),
        "streamline": sl_dir.join("sl.interposer.dll").is_file(),
        "dlssnr": dlss_dir.join("nvngx_dlssnr.dll").is_file(),
        "latewarp": dlss_dir.join("nvngx_latewarp.dll").is_file(),
    });

    let pipelines_cache_bytes = dir_size_bytes(&paths.cache_dir().join("pipelines"));
    let dstorage_cache_bytes = dir_size_bytes(&paths.cache_dir().join("dstorage"));

    let x_saves_default = paths.saves_dir(ConsoleTier::SeriesX);
    let x_saves_eff = crate::services::saves::junction::resolve_effective_dir(&x_saves_default);
    let x_saves_custom = crate::services::saves::junction::is_directory_junction(&x_saves_default);
    let s_saves_default = paths.saves_dir(ConsoleTier::SeriesS);
    let s_saves_eff = crate::services::saves::junction::resolve_effective_dir(&s_saves_default);
    let s_saves_custom = crate::services::saves::junction::is_directory_junction(&s_saves_default);

    let series_x_saves = json!({
        "count": count_files_recursive(&x_saves_default),
        "has_settings": paths.settings_ini(ConsoleTier::SeriesX).is_file(),
        "path": if x_saves_custom { x_saves_eff.display().to_string() } else { paths.title_dir(ConsoleTier::SeriesX).display().to_string() },
        "effective_saves_path": x_saves_eff.display().to_string(),
        "custom": x_saves_custom,
    });
    let series_s_saves = json!({
        "count": count_files_recursive(&s_saves_default),
        "has_settings": paths.settings_ini(ConsoleTier::SeriesS).is_file(),
        "path": if s_saves_custom { s_saves_eff.display().to_string() } else { paths.title_dir(ConsoleTier::SeriesS).display().to_string() },
        "effective_saves_path": s_saves_eff.display().to_string(),
        "custom": s_saves_custom,
    });

    let active_mods = count_active_mods_shallow(paths);

    let crash_markers = collect_crash_markers(paths);
    let lost_with_x = read_trimmed_opt(&paths.lost_with_txt(ConsoleTier::SeriesX));
    let lost_with_s = read_trimmed_opt(&paths.lost_with_txt(ConsoleTier::SeriesS));
    let lost_with = match tier {
        ConsoleTier::SeriesX => lost_with_x.clone(),
        ConsoleTier::SeriesS => lost_with_s.clone(),
    };

    let vise_fg_compat = read_vise_frame_gen_compat(paths);
    let fg_enabled = is_frame_gen_enabled(paths, tier);
    let vise_fg_conflict =
        fg_enabled && vise_fg_compat.as_deref().is_some_and(|v| v.eq_ignore_ascii_case("off"));

    let (kbm_engine, kbm_version, bindings_enabled) = detect_kbm_status(paths);

    let ray_reconstruction = read_effective_ray_reconstruction(paths, tier);
    let dlss_preset = read_root_txt_clean(&paths.dlss_preset_txt(), "a");
    let rr_preset = read_root_txt_clean(&paths.rr_preset_txt(), "a");
    let active_preset_id = detect_active_preset_for_console(paths, tier);
    let launcher_prefs = prefs::load_prefs(paths);
    let resolved_larp_owned = launcher_prefs.entitlements.resolved_larp_owned();

    let game_snap = ctx.locks.snapshot();
    let last_run_summary = summarize_last_play_log(paths);

    let ready = game_dir_ok
        && made_ok
        && larp_exists
        && hustler_exists
        && hustler_game_dll_exists
        && shadermaker_exists
        && render_pack_exists
        && vc_runtime_ok
        && direct3d_ok;

    let quick_launch = json!({
        "ray_reconstruction": ray_reconstruction,
        "dlss_preset": dlss_preset,
        "rr_preset": rr_preset,
        "active_preset_id": active_preset_id,
    });
    let mut payload = json!({
        "ready": ready,
        "console": tier.as_str(),
        "console_tier": tier.as_str(),
        "game_dir": game_dir_str,
        "game_dir_ok": game_dir_ok,
        "made_version": made_version,
        "expected_release": expected_release,
        "made_ok": made_ok,
        "vc_runtime_ok": vc_runtime_ok,
        "larp_exists": larp_exists,
        "hustler_exists": hustler_exists,
        "hustler_game_dll_exists": hustler_game_dll_exists,
        "shadermaker_exists": shadermaker_exists,
        "render_pack_exists": render_pack_exists,
        "render_pack_summary": render_pack_summary,
        "pipelines_cache_bytes": pipelines_cache_bytes,
        "dstorage_cache_bytes": dstorage_cache_bytes,
        "direct3d_ok": direct3d_ok,
        "nvidia_ok": nvidia_ok,
        "dlss_dlls": dlss_dlls,
        "active_mods": active_mods,
        "series_x_saves": series_x_saves,
        "series_s_saves": series_s_saves,
        "last_exit_code": game_snap.last_exit_code,
        "last_run_summary": last_run_summary,
        "crash_markers": crash_markers,
        "lost_with": lost_with,
        "lost_with_x": lost_with_x,
        "lost_with_s": lost_with_s,
        "vise_frame_gen_compat": vise_fg_compat,
        "vise_fg_conflict": vise_fg_conflict,
        "kbm_engine": kbm_engine,
        "kbm_version": kbm_version,
        "bindings_enabled": bindings_enabled,
        "ray_reconstruction": ray_reconstruction,
        "dlss_preset": dlss_preset,
        "rr_preset": rr_preset,
    });
    if let Some(obj) = payload.as_object_mut() {
        obj.insert("active_preset_id".to_string(), json!(active_preset_id));
        obj.insert("entitlements".to_string(), json!(launcher_prefs.entitlements));
        obj.insert("resolved_larp_owned".to_string(), json!(resolved_larp_owned));
        obj.insert("quick_launch".to_string(), quick_launch);
    }
    Ok(payload)
}

pub fn clear_crash_marker(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    if ctx.locks.is_game_running() {
        return Err(ApiError::locked(
            "Cannot clear NGX crash markers while the game is running",
        ));
    }
    let id = params
        .get("id")
        .or_else(|| params.get("marker"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let raw_path = params
        .get("path")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();

    let target = if id == "dlssnr"
        || id == "hustler_dlssnr_ngxf18.marker"
        || raw_path.ends_with("\\hustler_dlssnr_ngxf18.marker")
        || raw_path == "hustler_dlssnr_ngxf18.marker"
    {
        ctx.paths.ngx_dlssnr_marker()
    } else if id == "framewarp"
        || id == "hustler_framewarp_ngxf15.marker"
        || raw_path.ends_with("\\hustler_framewarp_ngxf15.marker")
        || raw_path == "hustler_framewarp_ngxf15.marker"
    {
        ctx.paths.ngx_framewarp_marker()
    } else {
        return Err(ApiError::validation(
            "Only known %TEMP% NGX crash markers (`dlssnr`, `framewarp`) may be cleared",
        ));
    };

    let removed = if target.is_file() {
        std::fs::remove_file(&target)?;
        true
    } else {
        false
    };
    Ok(json!({
        "removed": removed,
        "path": target.display().to_string(),
    }))
}

pub fn set_game_dir(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    if ctx.locks.is_game_running() {
        return Err(ApiError::locked(
            "Cannot change game-dir.txt while the game is running",
        ));
    }
    let raw = params
        .get("path")
        .and_then(|v| v.as_str())
        .ok_or_else(|| ApiError::validation("Missing `path`"))?;
    let cleaned = raw
        .trim()
        .trim_matches('"')
        .trim_end_matches(['\\', '/']);
    if cleaned.is_empty() {
        return Err(ApiError::validation("Game directory path cannot be empty"));
    }
    let dir = Path::new(cleaned);
    if !dir.join("game_scarlett_master.exe").is_file() {
        return Err(ApiError::validation(format!(
            "No game_scarlett_master.exe found in `{cleaned}`"
        )));
    }
    if !dir.join("shaders.rpf").is_file() {
        return Err(ApiError::validation(format!(
            "No shaders.rpf found in `{cleaned}` — game copy appears incomplete"
        )));
    }

    let out = write_root_txt(
        ctx,
        &ctx.paths.game_dir_txt(),
        cleaned,
        &WritePolicy::strict("launch", "set_game_dir"),
    )?;
    Ok(json!({
        "path": cleaned,
        "changed": out.changed,
        "backup_id": out.backup_id,
    }))
}

pub fn set_console_tier(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    if ctx.locks.is_game_running() {
        return Err(ApiError::locked(
            "Cannot switch console profile while the game is running",
        ));
    }
    let raw = params
        .get("console")
        .or_else(|| params.get("tier"))
        .and_then(|v| v.as_str())
        .ok_or_else(|| ApiError::validation("Missing `console` (`x` or `s`)"))?;
    let tier = ConsoleTier::from_str_opt(raw)
        .ok_or_else(|| ApiError::validation(format!("Invalid console tier `{raw}` (expected `x` or `s`)")))?;

    let out = write_root_txt(
        ctx,
        &ctx.paths.console_txt(),
        tier.as_str(),
        &WritePolicy::strict("launch", "set_console_tier"),
    )?;
    // Sync global rays.txt strictly from the newly selected console's settings.ini
    // without touching the other console's settings.ini (#20.1, #21.6).
    let rays = sync_rays_txt_from_console(ctx, tier)?;

    Ok(json!({
        "console": tier.as_str(),
        "changed": out.changed,
        "rays_synced": rays,
    }))
}

pub fn fix_vise_fg_compat(ctx: &AppContext) -> ApiResult<Value> {
    let vise_ini = ctx.paths.bin_vise_ini();
    let ops = vec![IniOp::set(Some("vise"), "frame_gen_compat", "safe")];
    let out = patch_ini_file(
        ctx,
        &vise_ini,
        IniPatchMode::SectionScoped,
        &ops,
        Eol::Lf,
        &WritePolicy::strict("launch", "fix_vise_fg_compat"),
    )?;
    Ok(json!({
        "path": vise_ini.display().to_string(),
        "frame_gen_compat": "safe",
        "changed": out.changed,
        "backup_id": out.backup_id,
    }))
}

#[cfg(windows)]
pub fn check_vc_runtime() -> bool {
    let sys_root = std::env::var_os("SystemRoot")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows"));
    let sys32 = sys_root.join("System32");
    VC_RUNTIME_DLLS
        .iter()
        .all(|dll| sys32.join(dll).is_file())
}

#[cfg(not(windows))]
pub fn check_vc_runtime() -> bool {
    // On Linux there is no Windows System32 VC++ runtime; consider runtime ready when a
    // Proton/Wine compatibility layer is available (or native Linux binary is used).
    crate::core::linux_compat::detect_windows_compat_runtime(None).is_some()
}

pub fn check_direct3d_agility(paths: &LauncherPaths) -> bool {
    let core = paths.bin_d3d12_dir().join("D3D12Core.dll");
    if !core.is_file() {
        return false;
    }
    sha256_file(&core)
        .map(|h| h.eq_ignore_ascii_case(D3D12_CORE_1_621_0_SHA256))
        .unwrap_or(false)
}

pub fn check_nvidia_core_dlls(paths: &LauncherPaths) -> bool {
    let bin = paths.bin_dir();
    NVIDIA_CORE_DLLS.iter().all(|rel| bin.join(rel).is_file())
}

fn is_frame_gen_enabled(paths: &LauncherPaths, tier: ConsoleTier) -> bool {
    let Ok(bytes) = std::fs::read(paths.settings_ini(tier)) else {
        return false;
    };
    let parsed = parse_ini(&bytes);
    parsed
        .get_flat("frame_generation")
        .map(|v| !v.eq_ignore_ascii_case("off") && !v.eq_ignore_ascii_case("default"))
        .unwrap_or(false)
}

fn collect_crash_markers(paths: &LauncherPaths) -> Vec<Value> {
    let mut out = Vec::new();
    let dlssnr = paths.ngx_dlssnr_marker();
    if dlssnr.is_file() {
        out.push(json!({
            "id": "dlssnr",
            "name": "hustler_dlssnr_ngxf18.marker",
            "path": dlssnr.display().to_string(),
            "detail": "Detected in %TEMP% — auto-disables DLSS 5 Neural Rendering on next launch until cleared.",
        }));
    }
    let fw = paths.ngx_framewarp_marker();
    if fw.is_file() {
        out.push(json!({
            "id": "framewarp",
            "name": "hustler_framewarp_ngxf15.marker",
            "path": fw.display().to_string(),
            "detail": "Detected in %TEMP% — auto-disables Reflex 2 Frame Warp on next launch until cleared.",
        }));
    }
    out
}

fn detect_kbm_status(paths: &LauncherPaths) -> (String, String, bool) {
    let tk_active = paths.bin_mods_dir().join("truekeys.dll").is_file();
    let tk_version = std::fs::read_to_string(paths.bin_truekeys_status())
        .ok()
        .and_then(|txt| {
            txt.lines().find_map(|l| {
                let t = l.trim();
                t.strip_prefix("version ")
                    .or_else(|| t.strip_prefix("version="))
                    .map(|v| v.trim().to_string())
            })
        })
        .unwrap_or_default();

    let bindings_enabled = std::fs::read(paths.bindings_ini())
        .ok()
        .map(|b| {
            let p = parse_ini(&b);
            p.get_flat("enabled")
                .map(|v| v == "1" || v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("on"))
                .unwrap_or(false)
        })
        .unwrap_or(false);

    let engine = if tk_active {
        "TrueKeys".to_string()
    } else if bindings_enabled {
        "Hustler Built-In".to_string()
    } else {
        "Controller Only".to_string()
    };
    (engine, tk_version, bindings_enabled)
}

fn build_render_pack_summary(paths: &LauncherPaths) -> String {
    let pack = paths.bin_render_pack();
    if !pack.is_file() {
        return "render.pack not built".to_string();
    }
    let size_mb = std::fs::metadata(&pack)
        .map(|m| m.len() as f64 / (1024.0 * 1024.0))
        .unwrap_or(0.0);
    let pairs = std::fs::read_to_string(paths.bin_render_pack_txt())
        .ok()
        .map(|txt| txt.lines().count().saturating_sub(1))
        .unwrap_or(0);
    if pairs > 0 {
        format!("{:.0} MB · {} shader pairs", size_mb, pairs)
    } else {
        format!("{:.0} MB", size_mb)
    }
}

fn summarize_last_play_log(paths: &LauncherPaths) -> String {
    let play_log = paths.play_log();
    if !play_log.is_file() {
        return "No play.log recorded yet".to_string();
    }
    let meta = std::fs::metadata(&play_log).ok();
    let kb = meta.map(|m| m.len() / 1024).unwrap_or(0);
    format!("logs\\play.log ({kb} KB)")
}

fn count_active_mods_shallow(paths: &LauncherPaths) -> Value {
    let count_ext = |dir: &Path, exts: &[&str]| -> usize {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return 0;
        };
        rd.flatten()
            .filter(|e| e.path().is_file())
            .filter(|e| {
                e.path()
                    .extension()
                    .and_then(|x| x.to_str())
                    .map(|x| exts.iter().any(|want| x.eq_ignore_ascii_case(want)))
                    .unwrap_or(false)
            })
            .count()
    };

    let native = count_ext(&paths.bin_mods_dir(), &["dll", "asi"]);
    let plugins = count_ext(&paths.bin_plugins_dir(), &["asi"]);
    let scripts = count_ext(&paths.bin_scripts_dir(), &["luau"]);
    let packages = std::fs::read_dir(paths.bin_packages_dir())
        .ok()
        .map(|rd| {
            rd.flatten()
                .filter(|e| {
                    let name = e.file_name();
                    !name.to_string_lossy().starts_with('.')
                        && e.path().is_dir()
                        && e.path().join("vise.mod.json").is_file()
                })
                .count()
        })
        .unwrap_or(0);

    json!({
        "native": native,
        "plugins": plugins,
        "scripts": scripts,
        "packages": packages,
        "warnings": 0,
        "updates": 0,
    })
}

fn count_files_recursive(dir: &Path) -> usize {
    let resolved = crate::services::saves::junction::resolve_effective_dir(dir);
    if !resolved.is_dir() {
        return 0;
    }
    WalkDir::new(&resolved)
        .follow_links(false)
        .into_iter()
        .flatten()
        .filter(|e| e.file_type().is_file())
        .count()
}

fn dir_size_bytes(dir: &Path) -> u64 {
    if !dir.is_dir() {
        return 0;
    }
    WalkDir::new(dir)
        .into_iter()
        .flatten()
        .filter(|e| e.file_type().is_file())
        .filter_map(|e| e.metadata().ok().map(|m| m.len()))
        .sum()
}

fn read_trimmed_opt(path: &Path) -> Option<String> {
    std::fs::read_to_string(path)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}
