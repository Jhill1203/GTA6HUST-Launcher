use crate::core::config_io::{WritePolicy, sanitize_text_bytes, write_root_txt};
use crate::core::locks::{GameRunState, SelfManagedRun};
use crate::ipc::dispatch::AppContext;
use crate::ipc::protocol::{ApiError, ApiResult, EventEmitter};
use crate::services::launcher::runner::configure_background_command;
use serde_json::{Value, json};
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const MAX_SETUP_CARRY_BYTES: usize = 256 * 1024;

pub fn run_setup(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    if ctx.locks.is_game_running() {
        return Err(ApiError::locked(
            "Cannot run Setup / Repair while the game or shader compiler is running.",
        ));
    }

    let fetch_direct3d = params
        .get("fetch_direct3d")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let fetch_nvidia = params
        .get("fetch_nvidia")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let rebuild_larp = params
        .get("rebuild_larp")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let rebuild_shaders = params
        .get("rebuild_shaders")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let licenses_accepted = params
        .get("licenses_accepted")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let shader_threads = params
        .get("shader_threads")
        .and_then(|v| v.as_u64())
        .map(|n| n.clamp(1, 256) as u32);

    if (fetch_direct3d || fetch_nvidia) && !licenses_accepted {
        return Err(ApiError::validation(
            "Third-party Microsoft / NVIDIA publisher licenses must be accepted before fetching runtimes.",
        ));
    }
    if !fetch_direct3d && !fetch_nvidia && !rebuild_larp && !rebuild_shaders {
        return Err(ApiError::validation("No setup steps were selected."));
    }

    let game_dir_str = params
        .get("game_dir")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().trim_matches('"').trim_end_matches(['\\', '/']).to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| ctx.paths.read_game_dir().map(|p| p.display().to_string()))
        .unwrap_or_default();

    if rebuild_larp || rebuild_shaders {
        let gd = Path::new(&game_dir_str);
        if game_dir_str.is_empty()
            || !gd.join("game_scarlett_master.exe").is_file()
            || !gd.join("shaders.rpf").is_file()
        {
            return Err(ApiError::validation(format!(
                "Valid GTA VI game folder (with game_scarlett_master.exe and shaders.rpf) is required; got `{game_dir_str}`"
            )));
        }
    }

    let maker = ctx.paths.bin_shadermaker_exe();
    let hustler = ctx.paths.bin_hustler_exe();
    if (fetch_direct3d || fetch_nvidia || rebuild_shaders) && !maker.is_file() {
        return Err(ApiError::preflight(
            "bin\\shadermaker.exe is missing — unpack the Hustler port files again.",
        ));
    }
    if rebuild_larp && !hustler.is_file() {
        return Err(ApiError::preflight(
            "bin\\hustler.exe is missing — unpack the Hustler port files again.",
        ));
    }

    ctx.locks.set_self_run(
        SelfManagedRun {
            state: GameRunState::BuildingShaders,
            pid: None,
            console_tier: Some(ctx.paths.read_console_tier()),
            truekeys_loaded_at_boot: false,
            bindings_active_at_boot: false,
            watched_process_name: Some("shadermaker.exe".to_string()),
        },
        &ctx.emitter,
    );

    let result = (|| -> ApiResult<Value> {
        let mut completed_steps = Vec::new();
        let total_steps = usize::from(fetch_direct3d || fetch_nvidia)
            + usize::from(rebuild_larp)
            + usize::from(rebuild_shaders);
        let mut step_idx = 0usize;

        // 1. Fetch Microsoft D3D12 / NVIDIA runtimes
        if fetch_direct3d || fetch_nvidia {
            let mut pkgs = Vec::new();
            if fetch_direct3d {
                pkgs.push("direct3d");
            }
            if fetch_nvidia {
                pkgs.push("nvidia");
            }
            emit_progress(
                &ctx.emitter,
                "fetch",
                &format!("Fetching runtimes: {}", pkgs.join(", ")),
                pct(step_idx, total_steps),
                None,
            );
            let mut args: Vec<String> = vec![
                "fetch".to_string(),
                ctx.paths.bin_dir().display().to_string(),
            ];
            for p in &pkgs {
                args.push((*p).to_string());
            }
            run_tool_streaming(
                &maker,
                &args,
                ctx.paths.root(),
                &ctx.emitter,
                "fetch",
                pct(step_idx, total_steps),
            )?;
            completed_steps.push(format!("fetch:{}", pkgs.join("+")));
            step_idx += 1;
        }

        // 2. Build bin/larp.exe via hustler.exe pc-program
        if rebuild_larp {
            emit_progress(
                &ctx.emitter,
                "pc-program",
                "Building bin\\larp.exe from game_scarlett_master.exe...",
                pct(step_idx, total_steps),
                None,
            );
            let game_exe = Path::new(&game_dir_str).join("game_scarlett_master.exe");
            let args = vec![
                "pc-program".to_string(),
                game_exe.display().to_string(),
                ctx.paths.bin_larp_exe().display().to_string(),
                "d137".to_string(),
            ];
            run_tool_streaming(
                &hustler,
                &args,
                ctx.paths.root(),
                &ctx.emitter,
                "pc-program",
                pct(step_idx, total_steps),
            )?;
            completed_steps.push("pc-program".to_string());
            step_idx += 1;
        }

        // 3. Compile bin/render.pack via shadermaker make
        if rebuild_shaders {
            emit_progress(
                &ctx.emitter,
                "shaders",
                "Compiling graphics shaders into bin\\render.pack...",
                pct(step_idx, total_steps),
                None,
            );
            std::fs::create_dir_all(ctx.paths.cache_dir())?;
            let mut args = vec![
                "make".to_string(),
                game_dir_str.clone(),
                ctx.paths.bin_render_pack().display().to_string(),
                "--cache".to_string(),
                ctx.paths.cache_dir().display().to_string(),
            ];
            if let Some(t) = shader_threads {
                args.push("--threads".to_string());
                args.push(t.to_string());
            }
            run_tool_streaming(
                &maker,
                &args,
                ctx.paths.root(),
                &ctx.emitter,
                "shaders",
                pct(step_idx, total_steps),
            )?;
            completed_steps.push("render.pack".to_string());
        }

        // Persist game-dir.txt & bin/made.txt when game artifacts were built
        if !game_dir_str.is_empty() && (rebuild_larp || rebuild_shaders) {
            // Note: clear BuildingShaders lock transiently? WritePolicy::internal_state is allowed
            // because setup itself owns the lock exclusively.
            let _ = write_root_txt(
                ctx,
                &ctx.paths.game_dir_txt(),
                &game_dir_str,
                &WritePolicy::internal_state("setup", "write_game_dir_txt"),
            )?;
            if rebuild_larp && rebuild_shaders {
                let release = ctx.paths.parse_play_cmd_release().unwrap_or(6);
                let _ = write_root_txt(
                    ctx,
                    &ctx.paths.bin_made_txt(),
                    &release.to_string(),
                    &WritePolicy::internal_state("setup", "write_made_txt"),
                )?;
            }
        }

        emit_progress(&ctx.emitter, "done", "Setup completed successfully.", 100, None);
        Ok(json!({
            "completed": true,
            "steps": completed_steps,
        }))
    })();

    ctx.locks.clear_self_run(
        Some(if result.is_ok() { 0 } else { 1 }),
        &ctx.emitter,
    );
    result
}

fn pct(step_idx: usize, total: usize) -> u32 {
    if total == 0 {
        100
    } else {
        ((step_idx * 100) / total).min(95) as u32
    }
}

fn emit_progress(
    emitter: &EventEmitter,
    stage: &str,
    message: &str,
    percent: u32,
    line: Option<String>,
) {
    emitter.emit(
        "setup_progress",
        json!({
            "stage": stage,
            "message": message,
            "percent": percent,
            "line": line,
        }),
    );
}

fn run_tool_streaming(
    exe: &Path,
    args: &[String],
    cwd: &Path,
    emitter: &EventEmitter,
    stage: &str,
    base_pct: u32,
) -> ApiResult<()> {
    let mut cmd = build_setup_tool_command(exe, args, cwd)?;
    cmd.current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    configure_background_command(&mut cmd);
    let mut child = cmd
        .spawn()
        .map_err(|e| ApiError::io(format!("Failed to start {}: {e}", exe.display())))?;

    let (tx, rx) = crossbeam_channel::bounded::<String>(4096);
    if let Some(out) = child.stdout.take() {
        let tx_out = tx.clone();
        std::thread::Builder::new()
            .name("setup-stdout-reader".to_string())
            .spawn(move || pump_progress_lines(out, tx_out))
            .ok();
    }
    if let Some(err) = child.stderr.take() {
        let tx_err = tx.clone();
        std::thread::Builder::new()
            .name("setup-stderr-reader".to_string())
            .spawn(move || pump_progress_lines(err, tx_err))
            .ok();
    }
    drop(tx);

    const FLUSH_INTERVAL: Duration = Duration::from_millis(75);
    const MAX_BATCH_BYTES: usize = 64 * 1024;
    let mut batch: Vec<String> = Vec::new();
    let mut batch_bytes = 0usize;
    let mut last_flush = Instant::now();
    let mut last_line = String::new();
    let mut latest_pct = base_pct;
    let mut progress_dirty = false;

    let flush_batch = |emitter: &EventEmitter,
                       stage: &str,
                       batch: &mut Vec<String>,
                       batch_bytes: &mut usize,
                       last_line: &str,
                       latest_pct: u32,
                       progress_dirty: &mut bool| {
        if !batch.is_empty() {
            let lines = std::mem::take(batch);
            *batch_bytes = 0;
            emitter.emit(
                "log_chunk",
                json!({
                    "source": "setup",
                    "lines": lines,
                }),
            );
        }
        if *progress_dirty {
            *progress_dirty = false;
            // Emit progress bar/stage update with `line: None` so raw lines are never
            // duplicated across both `setup_progress` and `log_chunk`.
            emit_progress(emitter, stage, last_line, latest_pct, None);
        }
    };

    loop {
        match rx.recv_timeout(Duration::from_millis(40)) {
            Ok(line) => {
                if !line.trim().is_empty() {
                    last_line = line.clone();
                    progress_dirty = true;
                }
                if let Some(parsed) = extract_percent(&line) {
                    latest_pct = parsed;
                    progress_dirty = true;
                }
                batch_bytes += line.len() + 1;
                batch.push(line);
                if batch_bytes >= MAX_BATCH_BYTES || last_flush.elapsed() >= FLUSH_INTERVAL {
                    flush_batch(
                        emitter,
                        stage,
                        &mut batch,
                        &mut batch_bytes,
                        &last_line,
                        latest_pct,
                        &mut progress_dirty,
                    );
                    last_flush = Instant::now();
                }
            }
            Err(crossbeam_channel::RecvTimeoutError::Timeout) => {
                if (!batch.is_empty() || progress_dirty) && last_flush.elapsed() >= FLUSH_INTERVAL {
                    flush_batch(
                        emitter,
                        stage,
                        &mut batch,
                        &mut batch_bytes,
                        &last_line,
                        latest_pct,
                        &mut progress_dirty,
                    );
                    last_flush = Instant::now();
                }
            }
            Err(crossbeam_channel::RecvTimeoutError::Disconnected) => {
                flush_batch(
                    emitter,
                    stage,
                    &mut batch,
                    &mut batch_bytes,
                    &last_line,
                    latest_pct,
                    &mut progress_dirty,
                );
                break;
            }
        }
    }

    let status = child.wait()?;
    if !status.success() {
        return Err(ApiError::io(format!(
            "{} failed with exit code {:?}: {}",
            exe.file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("tool"),
            status.code(),
            last_line
        )));
    }
    Ok(())
}

#[cfg(windows)]
fn build_setup_tool_command(exe: &Path, args: &[String], _cwd: &Path) -> ApiResult<Command> {
    let mut cmd = Command::new(exe);
    cmd.args(args);
    Ok(cmd)
}

#[cfg(not(windows))]
fn build_setup_tool_command(exe: &Path, args: &[String], cwd: &Path) -> ApiResult<Command> {
    if !crate::core::linux_compat::is_windows_executable_path(exe) {
        let mut cmd = Command::new(exe);
        cmd.args(args);
        return Ok(cmd);
    }
    let runtime = crate::core::linux_compat::detect_windows_compat_runtime(None).ok_or_else(|| {
        ApiError::preflight(format!(
            "Cannot run Windows setup tool {} on Linux without Proton (Steam / umu-run) or Wine.",
            exe.display()
        ))
    })?;
    let wineprefix = cwd.join(".launcher").join("wineprefix");
    let _ = std::fs::create_dir_all(&wineprefix);
    let (host_exe, host_args, extra_env) =
        crate::core::linux_compat::build_compat_command(&runtime, exe, args, &wineprefix);
    let mut cmd = Command::new(host_exe);
    cmd.args(host_args);
    for (k, v) in extra_env {
        if std::env::var_os(&k).is_none() {
            cmd.env(k, v);
        }
    }
    Ok(cmd)
}

fn pump_progress_lines<R: Read>(mut reader: R, tx: crossbeam_channel::Sender<String>) {
    let mut chunk = [0u8; 4096];
    let mut carry = String::new();
    loop {
        match reader.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                let text = sanitize_text_bytes(&chunk[..n]);
                carry.push_str(&text);

                // Split immediately on BOTH `\n` and `\r` (for live shadermaker progress bars),
                // capping any emitted segment or unterminated partial line at 256 KiB.
                loop {
                    if let Some(pos) = carry.find(['\n', '\r']) {
                        if pos <= MAX_SETUP_CARRY_BYTES {
                            let seg = carry[..pos].trim().to_string();
                            carry.drain(..=pos);
                            if !seg.is_empty() && tx.send(seg).is_err() {
                                return;
                            }
                            continue;
                        }
                    }
                    if carry.len() > MAX_SETUP_CARRY_BYTES {
                        let mut split_at = MAX_SETUP_CARRY_BYTES.min(carry.len());
                        while split_at > 0 && !carry.is_char_boundary(split_at) {
                            split_at -= 1;
                        }
                        if split_at == 0 {
                            carry.clear();
                            break;
                        }
                        let seg = carry[..split_at].trim().to_string();
                        carry.drain(..split_at);
                        if !seg.is_empty() && tx.send(seg).is_err() {
                            return;
                        }
                        continue;
                    }
                    break;
                }
            }
        }
    }
    let tail = carry.trim();
    if !tail.is_empty() {
        let _ = tx.send(tail.to_string());
    }
}

fn extract_percent(line: &str) -> Option<u32> {
    let pct_idx = line.find('%')?;
    let before = &line[..pct_idx];
    let digits: String = before
        .chars()
        .rev()
        .take_while(|c| c.is_ascii_digit())
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    digits.parse::<u32>().ok().map(|n| n.min(100))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn pump_progress_lines_handles_cr_progress_and_caps_unterminated_lines() {
        let (tx, rx) = crossbeam_channel::bounded::<String>(64);
        let input = format!(
            "Compiling 25%\rCompiling 50%\r\n{}\rDone 100%",
            "x".repeat(MAX_SETUP_CARRY_BYTES + 128)
        );
        pump_progress_lines(Cursor::new(input.into_bytes()), tx);
        let lines: Vec<String> = rx.iter().collect();
        assert_eq!(lines[0], "Compiling 25%");
        assert_eq!(lines[1], "Compiling 50%");
        assert_eq!(lines[2].len(), MAX_SETUP_CARRY_BYTES);
        assert_eq!(lines[3].len(), 128);
        assert_eq!(lines[4], "Done 100%");
        assert_eq!(extract_percent(&lines[1]), Some(50));
    }
}
