use crate::core::backup;
use crate::core::config_io::PathLocks;
use crate::core::locks::LockMonitor;
use crate::core::paths::{ConsoleTier, LauncherPaths};
use crate::core::prefs;
use crate::ipc::protocol::{ApiError, ApiResult, EventEmitter};
use crate::services;
use crate::services::portwatch::scheduler::PortWatchScheduler;
use crate::services::settings::discord_rpc::DiscordRpcManager;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

/// Shared backend context passed into every service `handle(op, params, ctx)`.
#[derive(Clone)]
pub struct AppContext {
    pub paths: Arc<LauncherPaths>,
    pub locks: Arc<LockMonitor>,
    pub path_locks: Arc<PathLocks>,
    pub emitter: EventEmitter,
    pub dirty: Arc<AtomicBool>,
    pub hwnd_raw: Arc<AtomicIsize>,
    pub dev_ui: bool,
    pub crash_recovery_note: Arc<std::sync::Mutex<Option<String>>>,
    pub portwatch_scheduler: Arc<PortWatchScheduler>,
    pub discord_rpc: Arc<DiscordRpcManager>,
}

impl AppContext {
    pub fn new(paths: LauncherPaths, emitter: EventEmitter, dev_ui: bool) -> Self {
        let paths = Arc::new(paths);
        let locks = Arc::new(LockMonitor::new(Arc::clone(&paths)));
        Self {
            paths,
            locks,
            path_locks: Arc::new(PathLocks::default()),
            emitter,
            dirty: Arc::new(AtomicBool::new(false)),
            hwnd_raw: Arc::new(AtomicIsize::new(0)),
            dev_ui,
            crash_recovery_note: Arc::new(std::sync::Mutex::new(None)),
            portwatch_scheduler: Arc::new(PortWatchScheduler::new()),
            discord_rpc: Arc::new(DiscordRpcManager::new()),
        }
    }

    #[cfg(test)]
    pub fn new_for_test(root: PathBuf) -> Self {
        Self::new(LauncherPaths::new(root, None), EventEmitter::noop(), false)
    }
}

/// Top-level prefix router. Every Wave 2B backend service plugs into its own
/// namespace without ever editing this file.
pub fn dispatch(cmd: &str, params: Value, ctx: &AppContext) -> ApiResult<Value> {
    let (ns, op) = cmd
        .split_once(':')
        .ok_or_else(|| ApiError::validation(format!("Invalid command `{cmd}` (expected ns:op)")))?;

    match ns {
        "app" => handle_app(op, params, ctx),
        "backups" => backup::handle(op, params, ctx),
        "launch" => services::launcher::handle(op, params, ctx),
        "shaders" => services::shaders::handle(op, params, ctx),
        "graphics" => services::graphics::handle(op, params, ctx),
        "controls" => services::controls::handle(op, params, ctx),
        "mods" => services::mods::handle(op, params, ctx),
        "logs" => services::logs::handle(op, params, ctx),
        "monitors" => services::monitors::handle(op, params, ctx),
        "portwatch" => services::portwatch::handle(op, params, ctx),
        "runners" => services::runners::handle(op, params, ctx),
        "accessibility" => services::accessibility::handle(op, params, ctx),
        "saves" => services::saves::handle(op, params, ctx),
        "settings" => services::settings::handle(op, params, ctx),
        _ => Err(ApiError::not_found(format!("Unknown IPC namespace: {ns}"))),
    }
}

fn handle_app(op: &str, params: Value, ctx: &AppContext) -> ApiResult<Value> {
    match op {
        "get_bootstrap" => {
            let game_dir = ctx.paths.read_game_dir();
            let console = ctx.paths.read_console_tier();
            let release = ctx.paths.parse_play_cmd_release();
            let made = std::fs::read_to_string(ctx.paths.bin_made_txt())
                .ok()
                .and_then(|s| s.trim().parse::<u32>().ok());
            let vise_version = read_vise_bundle_version(&ctx.paths);
            let game_state = ctx.locks.snapshot();
            let prefs_data = prefs::load_prefs(&ctx.paths);
            let recovery_note = ctx.crash_recovery_note.lock().unwrap().clone();

            let dlssnr_marker = ctx.paths.ngx_dlssnr_marker().is_file();
            let framewarp_marker = ctx.paths.ngx_framewarp_marker().is_file();
            let lost_with_x = read_trimmed_opt(&ctx.paths.lost_with_txt(ConsoleTier::SeriesX));
            let lost_with_s = read_trimmed_opt(&ctx.paths.lost_with_txt(ConsoleTier::SeriesS));

            let has_splash = ctx.paths.game_art_file("splash.png").is_some();
            let has_logo = ctx.paths.game_art_file("logo.png").is_some();

            Ok(json!({
                "launcher_version": env!("CARGO_PKG_VERSION"),
                "root": ctx.paths.root().display().to_string(),
                "keep": ctx.paths.keep().display().to_string(),
                "game_dir": game_dir.as_ref().map(|p| p.display().to_string()),
                "console_tier": console.as_str(),
                "release_version": release,
                "made_version": made,
                "vise_version": vise_version,
                "game_state": game_state,
                "prefs": prefs_data,
                "dev_ui": ctx.dev_ui,
                "crash_recovery_note": recovery_note,
                "game_art": {
                    "splash": if has_splash { Some("/game-art/splash.png") } else { None },
                    "logo": if has_logo { Some("/game-art/logo.png") } else { None },
                    "logo_small": if ctx.paths.game_art_file("logo-small.png").is_some() { Some("/game-art/logo-small.png") } else { None },
                },
                "alerts": {
                    "ngx_dlssnr_marker": dlssnr_marker,
                    "ngx_framewarp_marker": framewarp_marker,
                    "lost_with_x": lost_with_x,
                    "lost_with_s": lost_with_s,
                }
            }))
        }
        "set_dirty" => {
            let dirty = params
                .get("dirty")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            ctx.dirty.store(dirty, Ordering::Relaxed);
            Ok(json!({ "dirty": dirty }))
        }
        "confirm_close" => {
            let force = params
                .get("force")
                .or_else(|| params.get("allow"))
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            if force {
                ctx.dirty.store(false, Ordering::Relaxed);
                ctx.emitter.request_force_close();
            }
            Ok(json!({ "closing": force }))
        }
        "screenshot_ready" => {
            ctx.emitter.signal_screenshot_ready();
            Ok(json!({ "ok": true }))
        }
        "pick_file" => {
            let title = params
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("Select File");
            let multiple = params
                .get("multiple")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let mut dialog = rfd::FileDialog::new().set_title(title);
            if let Some(dir) = params.get("directory").and_then(|v| v.as_str()) {
                if Path::new(dir).is_dir() {
                    dialog = dialog.set_directory(dir);
                }
            }
            if let Some(filters) = params.get("filters").and_then(|v| v.as_array()) {
                for f in filters {
                    if let (Some(name), Some(exts)) = (
                        f.get("name").and_then(|v| v.as_str()),
                        f.get("extensions").and_then(|v| v.as_array()),
                    ) {
                        let ext_strs: Vec<&str> =
                            exts.iter().filter_map(|e| e.as_str()).collect();
                        if !ext_strs.is_empty() {
                            dialog = dialog.add_filter(name, &ext_strs);
                        }
                    }
                }
            }
            if multiple {
                let paths: Vec<String> = dialog
                    .pick_files()
                    .unwrap_or_default()
                    .into_iter()
                    .map(|p| p.display().to_string())
                    .collect();
                Ok(json!({ "paths": paths }))
            } else {
                let path = dialog.pick_file().map(|p| p.display().to_string());
                Ok(json!({ "path": path, "paths": path.clone().into_iter().collect::<Vec<_>>() }))
            }
        }
        "pick_folder" => {
            let title = params
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("Select Folder");
            let mut dialog = rfd::FileDialog::new().set_title(title);
            if let Some(dir) = params.get("directory").and_then(|v| v.as_str()) {
                if Path::new(dir).is_dir() {
                    dialog = dialog.set_directory(dir);
                }
            }
            let path = dialog.pick_folder().map(|p| p.display().to_string());
            Ok(json!({ "path": path }))
        }
        "reveal_in_explorer" => {
            let raw_path = params
                .get("path")
                .and_then(|v| v.as_str())
                .ok_or_else(|| ApiError::validation("Missing `path`"))?;
            let resolved = resolve_safe_open_path(&ctx.paths, raw_path)?;
            reveal_path_in_file_manager(&resolved, ctx.paths.root())?;
            Ok(json!({ "opened": true }))
        }
        "open_path" => {
            let raw_path = params
                .get("path")
                .and_then(|v| v.as_str())
                .ok_or_else(|| ApiError::validation("Missing `path`"))?;
            let resolved = resolve_safe_open_path(&ctx.paths, raw_path)?;
            // Never allow open_path to execute binaries/scripts; only folders/text/logs/docs.
            if resolved.is_file() {
                if let Some(ext) = resolved.extension().and_then(|e| e.to_str()) {
                    let blocked = [
                        "exe", "cmd", "bat", "ps1", "vbs", "msi", "dll", "asi", "com", "sh",
                        "bash", "zsh", "fish", "appimage", "desktop", "run", "so", "py", "pl",
                        "rb",
                    ];
                    if blocked.iter().any(|b| ext.eq_ignore_ascii_case(b)) {
                        return Err(ApiError::validation(format!(
                            "Refusing to shell-execute `{}` via open_path (use reveal_in_explorer)",
                            resolved.display()
                        )));
                    }
                }
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let safe_doc_ext = resolved
                        .extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|ext| {
                            ["txt", "log", "ini", "json", "md", "cfg", "toml", "yaml", "yml", "png", "jpg", "jpeg"]
                                .iter()
                                .any(|ok| ext.eq_ignore_ascii_case(ok))
                        });
                    if !safe_doc_ext {
                        if let Ok(meta) = std::fs::metadata(&resolved) {
                            if (meta.permissions().mode() & 0o111) != 0 {
                                return Err(ApiError::validation(format!(
                                    "Refusing to execute binary `{}` via open_path (use reveal_in_explorer)",
                                    resolved.display()
                                )));
                            }
                        }
                    }
                }
            }
            shell_open_path(&resolved)?;
            Ok(json!({ "opened": true }))
        }
        "get_prefs" => {
            let p = prefs::load_prefs(&ctx.paths);
            Ok(serde_json::to_value(p).map_err(|e| ApiError::internal(e.to_string()))?)
        }
        "save_prefs" => {
            let new_prefs: prefs::LauncherPrefs = serde_json::from_value(params)
                .map_err(|e| ApiError::validation(format!("Invalid prefs payload: {e}")))?;
            prefs::save_prefs(ctx, &new_prefs)?;
            Ok(serde_json::to_value(new_prefs).map_err(|e| ApiError::internal(e.to_string()))?)
        }
        other => Err(ApiError::not_found(format!(
            "Unknown app command: app:{other}"
        ))),
    }
}

fn resolve_safe_open_path(paths: &LauncherPaths, raw: &str) -> ApiResult<PathBuf> {
    let p = PathBuf::from(raw);
    let candidate = if p.is_absolute() {
        p
    } else {
        paths.root().join(p)
    };
    if !candidate.exists() {
        // Allow revealing parent dir if file not created yet (e.g. Series S saves dir).
        if let Some(parent) = candidate.parent() {
            if parent.exists() {
                return Ok(parent.to_path_buf());
            }
        }
        return Err(ApiError::not_found(format!(
            "Path does not exist: {}",
            candidate.display()
        )));
    }
    Ok(candidate)
}

fn read_trimmed_opt(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    let t = text.trim();
    if t.is_empty() {
        None
    } else {
        Some(t.to_string())
    }
}

fn read_vise_bundle_version(paths: &LauncherPaths) -> Option<String> {
    let text = std::fs::read_to_string(paths.bin_vise_bundle()).ok()?;
    let val: Value = serde_json::from_str(&text).ok()?;
    val.get("version")
        .or_else(|| val.get("vise_version"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
}

#[cfg(windows)]
fn reveal_path_in_file_manager(resolved: &Path, fallback_root: &Path) -> ApiResult<()> {
    if resolved.is_file() {
        let arg = format!("/select,{}", resolved.display());
        std::process::Command::new("explorer.exe")
            .arg(arg)
            .spawn()
            .map_err(|e| ApiError::io(format!("Failed to open Explorer: {e}")))?;
    } else {
        let target = if resolved.is_dir() {
            resolved.to_path_buf()
        } else {
            resolved
                .parent()
                .map(|p| p.to_path_buf())
                .unwrap_or_else(|| fallback_root.to_path_buf())
        };
        std::process::Command::new("explorer.exe")
            .arg(target)
            .spawn()
            .map_err(|e| ApiError::io(format!("Failed to open Explorer: {e}")))?;
    }
    Ok(())
}

#[cfg(not(windows))]
fn reveal_path_in_file_manager(resolved: &Path, fallback_root: &Path) -> ApiResult<()> {
    let dir_target = if resolved.is_dir() {
        resolved.to_path_buf()
    } else {
        resolved
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| fallback_root.to_path_buf())
    };
    std::process::Command::new("xdg-open")
        .arg(&dir_target)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| {
            ApiError::io(format!(
                "Failed to open folder {} via xdg-open: {e}",
                dir_target.display()
            ))
        })?;
    Ok(())
}

#[cfg(windows)]
fn shell_open_path(path: &Path) -> ApiResult<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows_core::PCWSTR;

    let verb: Vec<u16> = "open\0".encode_utf16().collect();
    let file: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let res = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(file.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if (res.0 as isize) <= 32 {
        Err(ApiError::io(format!(
            "ShellExecuteW failed opening {} (code {})",
            path.display(),
            res.0 as isize
        )))
    } else {
        Ok(())
    }
}

#[cfg(not(windows))]
fn shell_open_path(path: &Path) -> ApiResult<()> {
    std::process::Command::new("xdg-open")
        .arg(path)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| ApiError::io(format!("xdg-open failed opening {}: {e}", path.display())))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn bootstrap_and_dirty_flag_work_in_isolated_temp_root() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("port");
        std::fs::create_dir_all(root.join("bin")).unwrap();
        std::fs::write(root.join("PLAY.cmd"), "set \"RELEASE=6\"\r\n").unwrap();
        std::fs::write(root.join("bin").join("made.txt"), "6\r\n").unwrap();
        std::fs::write(root.join("console.txt"), "x\r\n").unwrap();

        let ctx = AppContext::new_for_test(root);
        let boot = dispatch("app:get_bootstrap", json!({}), &ctx).unwrap();
        assert_eq!(boot["release_version"], 6);
        assert_eq!(boot["made_version"], 6);
        assert_eq!(boot["console_tier"], "x");

        dispatch("app:set_dirty", json!({ "dirty": true }), &ctx).unwrap();
        assert!(ctx.dirty.load(Ordering::Relaxed));

        // Ensure router reaches every Wave 2B stub namespace without panicking
        for ns in ["launch", "shaders", "graphics", "controls", "mods", "logs", "monitors", "portwatch", "runners", "saves", "settings"] {
            let err = dispatch(&format!("{ns}:__ping_stub__"), json!({}), &ctx).unwrap_err();
            assert_eq!(err.code, crate::ipc::protocol::ErrorCode::NotFound);
        }
    }
}
