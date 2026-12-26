use crate::core::config_io::sanitize_text_bytes;
use crate::core::paths::{ConsoleTier, LauncherPaths};
use crate::ipc::dispatch::AppContext;
use crate::ipc::protocol::{ApiError, ApiResult, EventEmitter};
use crate::services::launcher::preflight;
use chrono::Utc;
use regex::Regex;
use serde_json::{Value, json};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use zip::write::SimpleFileOptions;

struct Subscription {
    source: String,
    stop: Arc<AtomicBool>,
}

static LIVE_SUB: OnceLock<Mutex<Option<Subscription>>> = OnceLock::new();

fn sub_slot() -> &'static Mutex<Option<Subscription>> {
    LIVE_SUB.get_or_init(|| Mutex::new(None))
}

fn ansi_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\x1b\[[0-9;?]*[ -/]*[@-~]").unwrap())
}

pub fn handle(op: &str, params: Value, ctx: &AppContext) -> ApiResult<Value> {
    match op {
        "list_sources" => handle_list_sources(ctx),
        "read_tail" => handle_read_tail(params, ctx),
        "subscribe_live" => handle_subscribe_live(params, ctx),
        "unsubscribe_live" => handle_unsubscribe_live(params),
        "export_diag_bundle" => handle_export_diag_bundle(ctx),
        other => Err(ApiError::not_found(format!(
            "Unknown logs command: logs:{other}"
        ))),
    }
}

#[derive(Debug, Clone)]
struct LogSourceDef {
    id: String,
    label: String,
    path: PathBuf,
    kind: &'static str,
}

fn discover_log_sources(paths: &LauncherPaths) -> Vec<LogSourceDef> {
    let mut sources = vec![
        LogSourceDef {
            id: "play.log".into(),
            label: "play.log (Current Run)".into(),
            path: paths.play_log(),
            kind: "game",
        },
        LogSourceDef {
            id: "play-before.log".into(),
            label: "play-before.log (Previous Run)".into(),
            path: paths.play_before_log(),
            kind: "game",
        },
        LogSourceDef {
            id: "vise.log".into(),
            label: "vise.log (VISE Core)".into(),
            path: paths.bin_vise_log(),
            kind: "vise",
        },
        LogSourceDef {
            id: "crashes.log".into(),
            label: "crashes.log (Series X)".into(),
            path: paths.crashes_log(ConsoleTier::SeriesX),
            kind: "crash",
        },
        LogSourceDef {
            id: "render.pack.log".into(),
            label: "render.pack.log (Shader Compiler)".into(),
            path: paths.bin_render_pack_log(),
            kind: "shader",
        },
        LogSourceDef {
            id: "truekeys-status.txt".into(),
            label: "truekeys-status.txt (TrueKeys Health)".into(),
            path: paths.bin_truekeys_status(),
            kind: "controls",
        },
    ];

    let s_crash = paths.crashes_log(ConsoleTier::SeriesS);
    if s_crash.is_file() {
        sources.push(LogSourceDef {
            id: "crashes-series-s.log".into(),
            label: "crashes.log (Series S)".into(),
            path: s_crash,
            kind: "crash",
        });
    }

    // Shallow discovery of per-mod `.log` files in `bin/`, `bin/mods/`, and `bin/plugins/`.
    let scan_dirs = [
        (paths.bin_dir(), "bin"),
        (paths.bin_mods_dir(), "mods"),
        (paths.bin_plugins_dir(), "plugins"),
    ];
    for (dir, prefix) in scan_dirs {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut extra: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.is_file()
                    && p.extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("log"))
            })
            .collect();
        extra.sort();
        for p in extra {
            let fname = p
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("mod.log")
                .to_string();
            if sources
                .iter()
                .any(|s| s.path.eq(&p) || s.id.eq_ignore_ascii_case(&fname))
            {
                continue;
            }
            let id = if prefix == "bin" {
                fname.clone()
            } else {
                format!("{prefix}/{fname}")
            };
            sources.push(LogSourceDef {
                label: format!("{id} (Mod Log)"),
                id,
                path: p,
                kind: "mod",
            });
        }
    }

    sources
}

fn resolve_source(paths: &LauncherPaths, source_id: &str) -> ApiResult<LogSourceDef> {
    let sources = discover_log_sources(paths);
    sources
        .into_iter()
        .find(|s| {
            s.id.eq_ignore_ascii_case(source_id)
                || s.path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.eq_ignore_ascii_case(source_id))
        })
        .ok_or_else(|| ApiError::not_found(format!("Unknown log source `{source_id}`")))
}

fn handle_list_sources(ctx: &AppContext) -> ApiResult<Value> {
    let sources = discover_log_sources(&ctx.paths);
    let items: Vec<Value> = sources
        .into_iter()
        .map(|s| {
            let meta = std::fs::metadata(&s.path).ok();
            let exists = s.path.is_file();
            let size_bytes = meta.map(|m| m.len()).unwrap_or(0);
            json!({
                "id": s.id,
                "label": s.label,
                "path": s.path.display().to_string(),
                "rel_path": ctx.paths.rel_to_root(&s.path),
                "kind": s.kind,
                "exists": exists,
                "size_bytes": size_bytes,
            })
        })
        .collect();
    Ok(Value::Array(items))
}

fn handle_read_tail(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    let source_id = params
        .get("source")
        .and_then(|v| v.as_str())
        .unwrap_or("play.log");
    let offset = params
        .get("offset")
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as usize;
    let limit = params
        .get("limit")
        .and_then(|v| v.as_u64())
        .unwrap_or(2000)
        .clamp(1, 10_000) as usize;
    let strip_ansi_flag = params
        .get("strip_ansi")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    let def = resolve_source(&ctx.paths, source_id)?;
    if !def.path.is_file() {
        return Ok(json!({
            "source": def.id,
            "path": def.path.display().to_string(),
            "exists": false,
            "lines": [],
            "total_lines": 0,
            "total_bytes": 0,
            "nul_bytes_stripped": 0,
            "truncated": false,
        }));
    }

    let (lines, total_lines, total_bytes, nul_count) =
        read_sanitized_tail_lines(&def.path, offset, limit, strip_ansi_flag)?;

    Ok(json!({
        "source": def.id,
        "path": def.path.display().to_string(),
        "exists": true,
        "lines": lines,
        "total_lines": total_lines,
        "total_bytes": total_bytes,
        "nul_bytes_stripped": nul_count,
        "truncated": total_lines > lines.len(),
    }))
}

/// Reads a log file (capping tail read to 4 MiB for massive logs), strips embedded `\x00`
/// NUL bytes (handling `bin/vise.log`'s 9,117+ NUL bytes), and returns tail lines cleanly.
pub fn read_sanitized_tail_lines(
    path: &Path,
    offset_from_end: usize,
    limit: usize,
    strip_ansi_flag: bool,
) -> std::io::Result<(Vec<String>, usize, u64, usize)> {
    const MAX_READ_BYTES: u64 = 4 * 1024 * 1024;
    let mut file = File::open(path)?;
    let total_bytes = file.metadata()?.len();
    let mut raw = Vec::new();
    let mut partial_head = false;

    if total_bytes > MAX_READ_BYTES {
        file.seek(SeekFrom::End(-(MAX_READ_BYTES as i64)))?;
        partial_head = true;
    }
    file.read_to_end(&mut raw)?;

    let nul_count = raw.iter().filter(|&&b| b == 0).count();
    let sanitized = sanitize_text_bytes(&raw);
    let mut all_lines: Vec<&str> = sanitized.lines().collect();
    if partial_head && !all_lines.is_empty() {
        all_lines.remove(0);
    }

    let total_lines = all_lines.len();
    let end = total_lines.saturating_sub(offset_from_end);
    let start = end.saturating_sub(limit);
    let slice = &all_lines[start..end];

    let lines: Vec<String> = if strip_ansi_flag {
        let re = ansi_regex();
        slice
            .iter()
            .map(|l| re.replace_all(l, "").into_owned())
            .collect()
    } else {
        slice.iter().map(|l| (*l).to_string()).collect()
    };

    Ok((lines, total_lines, total_bytes, nul_count))
}

fn handle_subscribe_live(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    let source_id = params
        .get("source")
        .and_then(|v| v.as_str())
        .unwrap_or("play.log")
        .to_string();
    let def = resolve_source(&ctx.paths, &source_id)?;

    stop_current_subscription();

    let stop = Arc::new(AtomicBool::new(false));
    let stop_bg = Arc::clone(&stop);
    let watch_path = def.path.clone();
    let emit_source = def.id.clone();
    let emitter = ctx.emitter.clone();

    *sub_slot().lock().unwrap() = Some(Subscription {
        source: def.id.clone(),
        stop,
    });

    std::thread::Builder::new()
        .name(format!("log-tail-{}", def.id))
        .spawn(move || {
            live_tail_loop(&watch_path, &emit_source, &stop_bg, &emitter);
        })
        .ok();

    Ok(json!({ "subscribed": def.id }))
}

fn handle_unsubscribe_live(params: Value) -> ApiResult<Value> {
    let requested = params.get("source").and_then(|v| v.as_str());
    let mut guard = sub_slot().lock().unwrap();
    if let Some(sub) = guard.as_ref() {
        if requested.is_none() || requested == Some(sub.source.as_str()) {
            sub.stop.store(true, Ordering::Relaxed);
            *guard = None;
        }
    }
    Ok(json!({ "unsubscribed": true }))
}

fn stop_current_subscription() {
    let mut guard = sub_slot().lock().unwrap();
    if let Some(sub) = guard.take() {
        sub.stop.store(true, Ordering::Relaxed);
    }
}

const MAX_LIVE_CARRY_BYTES: usize = 256 * 1024;

fn drain_carry_lines(carry: &mut String, max_bytes: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let cap = max_bytes.max(4);
    loop {
        if let Some(nl) = carry.find('\n') {
            if nl <= cap {
                let line = carry[..nl].trim_end_matches('\r').to_string();
                lines.push(line);
                carry.drain(..=nl);
                continue;
            }
        }
        if carry.len() > cap {
            let mut split_at = cap.min(carry.len());
            while split_at > 0 && !carry.is_char_boundary(split_at) {
                split_at -= 1;
            }
            if split_at == 0 {
                carry.clear();
                break;
            }
            let flushed = carry[..split_at].trim_end_matches('\r').to_string();
            carry.drain(..split_at);
            if !flushed.is_empty() {
                lines.push(flushed);
            }
            continue;
        }
        break;
    }
    if carry.is_empty() && carry.capacity() > cap {
        carry.shrink_to(64 * 1024);
    }
    lines
}

fn live_tail_loop(path: &Path, source: &str, stop: &AtomicBool, emitter: &EventEmitter) {
    let mut pos = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let mut carry = String::new();

    while !stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(75));
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let Ok(meta) = std::fs::metadata(path) else {
            pos = 0;
            carry.clear();
            continue;
        };
        let len = meta.len();
        if len < pos {
            // File rotated or truncated
            pos = 0;
            carry.clear();
        }
        if len == pos {
            continue;
        }
        let Ok(mut f) = File::open(path) else {
            continue;
        };
        if f.seek(SeekFrom::Start(pos)).is_err() {
            continue;
        }
        let to_read = (len - pos).min(64 * 1024) as usize;
        let mut buf = vec![0u8; to_read];
        let Ok(n) = f.read(&mut buf) else {
            continue;
        };
        if n == 0 {
            continue;
        }
        pos += n as u64;
        buf.truncate(n);

        let chunk = sanitize_text_bytes(&buf);
        carry.push_str(&chunk);

        let lines = drain_carry_lines(&mut carry, MAX_LIVE_CARRY_BYTES);
        if !lines.is_empty() {
            emitter.emit(
                "log_chunk",
                json!({
                    "source": source,
                    "lines": lines,
                }),
            );
        }
    }
}

fn handle_export_diag_bundle(ctx: &AppContext) -> ApiResult<Value> {
    let dir = ctx.paths.launcher_data_dir();
    ctx.paths.assert_writable_launcher_target(&dir)?;
    std::fs::create_dir_all(&dir)?;

    let ts = Utc::now().format("%Y%m%d-%H%M%SZ");
    let out_path = dir.join(format!("diag-bundle-{ts}.zip"));
    ctx.paths.assert_writable_launcher_target(&out_path)?;

    let file = File::create(&out_path)?;
    let mut zip = zip::ZipWriter::new(file);
    let opts = SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);

    let mut file_count = 0usize;

    // 1. Preflight JSON snapshot
    if let Ok(pf) = preflight::get_preflight(ctx) {
        if let Ok(bytes) = serde_json::to_vec_pretty(&pf) {
            zip.start_file("preflight.json", opts)
                .map_err(|e| ApiError::io(e.to_string()))?;
            zip.write_all(&bytes)?;
            file_count += 1;
        }
    }

    // 2. Sanitized log sources
    for src in discover_log_sources(&ctx.paths) {
        if !src.path.is_file() {
            continue;
        }
        if let Ok((lines, _, _, _)) = read_sanitized_tail_lines(&src.path, 0, 10_000, false) {
            let entry_name = format!("logs/{}", src.id.replace('\\', "/"));
            zip.start_file(entry_name, opts)
                .map_err(|e| ApiError::io(e.to_string()))?;
            let joined = lines.join("\n");
            zip.write_all(joined.as_bytes())?;
            file_count += 1;
        }
    }

    // 3. Key config files (read-only snapshot)
    let configs = [
        ("configs/settings-series-x.ini", ctx.paths.settings_ini(ConsoleTier::SeriesX)),
        ("configs/settings-series-s.ini", ctx.paths.settings_ini(ConsoleTier::SeriesS)),
        ("configs/vise.ini", ctx.paths.bin_vise_ini()),
        ("configs/ViceHook.ini", ctx.paths.bin_vicehook_ini()),
        ("configs/bindings.ini", ctx.paths.bindings_ini()),
        ("configs/console.txt", ctx.paths.console_txt()),
        ("configs/rays.txt", ctx.paths.rays_txt()),
        ("configs/dlss-preset.txt", ctx.paths.dlss_preset_txt()),
        ("configs/rr-preset.txt", ctx.paths.rr_preset_txt()),
    ];
    for (zip_name, path) in configs {
        if let Ok(raw) = std::fs::read(&path) {
            zip.start_file(zip_name, opts)
                .map_err(|e| ApiError::io(e.to_string()))?;
            zip.write_all(&raw)?;
            file_count += 1;
        }
    }

    zip.finish().map_err(|e| ApiError::io(e.to_string()))?;
    let size_bytes = std::fs::metadata(&out_path).map(|m| m.len()).unwrap_or(0);

    Ok(json!({
        "path": out_path.display().to_string(),
        "size_bytes": size_bytes,
        "file_count": file_count,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn vise_log_nul_byte_sanitization_and_ansi_stripping() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("port");
        let ctx = AppContext::new_for_test(root.clone());

        let vise_log = ctx.paths.bin_vise_log();
        std::fs::create_dir_all(vise_log.parent().unwrap()).unwrap();
        std::fs::write(
            &vise_log,
            b"[INFO]\x00\x00 vise booted\x00\r\n\x1b[32mOK\x1b[0m\x00 line 2\n",
        )
        .unwrap();

        let res = handle(
            "read_tail",
            json!({ "source": "vise.log", "limit": 50, "strip_ansi": true }),
            &ctx,
        )
        .unwrap();
        assert_eq!(res["nul_bytes_stripped"], 4);
        assert_eq!(res["lines"][0], "[INFO] vise booted");
        assert_eq!(res["lines"][1], "OK line 2");

        // Export diag bundle writes cleanly inside `.launcher/`
        let exported = handle("export_diag_bundle", json!({}), &ctx).unwrap();
        let bundle_path = PathBuf::from(exported["path"].as_str().unwrap());
        assert!(bundle_path.is_file());
        assert!(bundle_path.starts_with(ctx.paths.launcher_data_dir()));
        assert!(exported["file_count"].as_u64().unwrap() >= 2);
    }

    #[test]
    fn list_sources_includes_core_and_per_mod_logs() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("port");
        let ctx = AppContext::new_for_test(root.clone());
        std::fs::create_dir_all(ctx.paths.bin_dir()).unwrap();
        std::fs::write(ctx.paths.bin_dir().join("bhm_alarm_guard.log"), b"guard ok\n").unwrap();

        let list = handle("list_sources", json!({}), &ctx).unwrap();
        let arr = list.as_array().unwrap();
        assert!(arr.iter().any(|x| x["id"] == "play.log"));
        assert!(arr.iter().any(|x| x["id"] == "vise.log"));
        assert!(arr.iter().any(|x| x["id"] == "bhm_alarm_guard.log"));
    }

    #[test]
    fn live_tail_carry_buffer_is_capped_at_256_kib_on_newline_less_output() {
        // Multi-byte UTF-8 repeating string with zero newlines (> 256 KiB)
        let mut carry = "é".repeat(150_000); // 300,000 bytes
        let lines = drain_carry_lines(&mut carry, MAX_LIVE_CARRY_BYTES);
        assert_eq!(lines.len(), 1);
        assert!(lines[0].len() <= MAX_LIVE_CARRY_BYTES);
        assert!(carry.len() <= MAX_LIVE_CARRY_BYTES);

        // Terminating newline drains remainder cleanly
        carry.push('\n');
        let rest = drain_carry_lines(&mut carry, MAX_LIVE_CARRY_BYTES);
        assert_eq!(rest.len(), 1);
        assert!(carry.is_empty());
    }
}
