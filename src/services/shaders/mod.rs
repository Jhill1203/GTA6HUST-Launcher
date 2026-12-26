use crate::core::config_io::sanitize_text_bytes;
use crate::core::locks::{GameRunState, LockHolder, SelfManagedRun};
use crate::core::paths::{LauncherPaths, canonical_or_normalized};
use crate::ipc::dispatch::AppContext;
use crate::ipc::protocol::{ApiError, ApiResult, EventEmitter};
use crate::services::launcher::runner::configure_background_command;
use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::Read;
#[cfg(windows)]
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};
use walkdir::WalkDir;
#[cfg(windows)]
use windows::Win32::Foundation::{CloseHandle, HANDLE};
#[cfg(windows)]
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject,
};

const MAX_SHADER_CARRY_BYTES: usize = 256 * 1024;
const FLUSH_INTERVAL: Duration = Duration::from_millis(75);
const MAX_BATCH_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RebuildMode {
    Incremental,
    CleanFull,
}

impl RebuildMode {
    pub fn parse(raw: Option<&str>) -> ApiResult<Self> {
        match raw.unwrap_or("incremental").trim().to_ascii_lowercase().as_str() {
            "incremental" | "resume" | "" => Ok(RebuildMode::Incremental),
            "clean_full" | "clean" | "full" => Ok(RebuildMode::CleanFull),
            other => Err(ApiError::validation(format!(
                "Invalid shader rebuild mode `{other}` (expected `incremental` or `clean_full`)"
            ))),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            RebuildMode::Incremental => "incremental",
            RebuildMode::CleanFull => "clean_full",
        }
    }
}

#[cfg(windows)]
struct ShaderJobHandle(HANDLE);
#[cfg(windows)]
unsafe impl Send for ShaderJobHandle {}
#[cfg(windows)]
unsafe impl Sync for ShaderJobHandle {}

#[cfg(windows)]
impl ShaderJobHandle {
    fn terminate(&self) {
        unsafe {
            let _ = TerminateJobObject(self.0, 1);
        }
    }
}

#[cfg(windows)]
impl Drop for ShaderJobHandle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

#[cfg(not(windows))]
struct ShaderJobHandle {
    #[cfg(target_os = "linux")]
    pgid: libc::pid_t,
}

#[cfg(not(windows))]
impl ShaderJobHandle {
    fn terminate(&self) {
        #[cfg(target_os = "linux")]
        if self.pgid > 0 {
            unsafe {
                // Terminate the entire shader compiler POSIX process group cleanly.
                let _ = libc::kill(-self.pgid, libc::SIGTERM);
                let _ = libc::kill(-self.pgid, libc::SIGKILL);
            }
        }
    }
}

#[derive(Debug, Default)]
struct BackupRestoreState {
    pack_backed_up: bool,
    txt_backed_up: bool,
    restored: bool,
    cleaned_up: bool,
}

struct ActiveShaderBuild {
    cancelled: AtomicBool,
    child: Mutex<Option<Child>>,
    job: Mutex<Option<ShaderJobHandle>>,
    restore_state: Mutex<BackupRestoreState>,
    done: Mutex<bool>,
    done_cv: Condvar,
}

impl ActiveShaderBuild {
    fn new() -> Self {
        Self {
            cancelled: AtomicBool::new(false),
            child: Mutex::new(None),
            job: Mutex::new(None),
            restore_state: Mutex::new(BackupRestoreState::default()),
            done: Mutex::new(false),
            done_cv: Condvar::new(),
        }
    }

    fn kill_process_tree(&self) {
        if let Some(ref job) = *self.job.lock().unwrap() {
            job.terminate();
        }
        if let Some(ref mut child) = *self.child.lock().unwrap() {
            let _ = child.kill();
        }
    }

    fn mark_done(&self) {
        let mut done = self.done.lock().unwrap();
        *done = true;
        self.done_cv.notify_all();
    }

    fn wait_done(&self, timeout: Duration) -> bool {
        let mut done = self.done.lock().unwrap();
        if *done {
            return true;
        }
        let res = self.done_cv.wait_timeout(done, timeout).unwrap();
        done = res.0;
        *done
    }
}

static ACTIVE_BUILDS: OnceLock<Mutex<HashMap<String, Arc<ActiveShaderBuild>>>> = OnceLock::new();

fn active_builds_map() -> &'static Mutex<HashMap<String, Arc<ActiveShaderBuild>>> {
    ACTIVE_BUILDS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn root_build_key(paths: &LauncherPaths) -> String {
    canonical_or_normalized(paths.root())
        .to_string_lossy()
        .to_ascii_lowercase()
}

/// RAII guard guaranteeing `LockMonitor` returns to `Idle`, the active build entry
/// is removed, and waiting `shaders:cancel` callers are notified on exit/cancel/error.
struct ShaderBuildGuard<'a> {
    root_key: String,
    active: Arc<ActiveShaderBuild>,
    ctx: &'a AppContext,
}

impl Drop for ShaderBuildGuard<'_> {
    fn drop(&mut self) {
        // Ensure any still-attached Job Object handle is closed before lock release.
        self.active.job.lock().unwrap().take();
        self.active.child.lock().unwrap().take();
        active_builds_map().lock().unwrap().remove(&self.root_key);
        self.ctx.locks.clear_self_run(None, &self.ctx.emitter);
        self.active.mark_done();
    }
}

/// Top-level IPC router for the `shaders:*` namespace.
pub fn handle(op: &str, params: Value, ctx: &AppContext) -> ApiResult<Value> {
    match op {
        "get_status" => handle_get_status(ctx),
        "rebuild" => handle_rebuild(params, ctx),
        "cancel" => handle_cancel(ctx),
        "clear_pso_cache" => handle_clear_pso_cache(params, ctx),
        other => Err(ApiError::not_found(format!(
            "Unknown shaders command: shaders:{other}"
        ))),
    }
}

pub fn logical_cpu_count() -> u32 {
    std::thread::available_parallelism()
        .map(|n| n.get() as u32)
        .unwrap_or(4)
        .max(1)
}

/// Half logical CPUs clamped `1..=256`, matching `PLAY.cmd` / `shadermaker`.
pub fn recommended_shader_threads(logical_cpus: u32) -> u32 {
    ((logical_cpus as usize).div_ceil(2)).clamp(1, 256) as u32
}

/// Pure CLI command-argument builder matching `PLAY.cmd`:
/// `bin\shadermaker.exe make "<GAME>" "bin\render.pack" --cache "<KEEP>cache" --threads <N>`
pub fn build_shadermaker_args(
    game_dir: &Path,
    render_pack: &Path,
    cache_dir: &Path,
    threads: u32,
) -> Vec<String> {
    vec![
        "make".to_string(),
        game_dir.display().to_string(),
        render_pack.display().to_string(),
        "--cache".to_string(),
        cache_dir.display().to_string(),
        "--threads".to_string(),
        threads.clamp(1, 256).to_string(),
    ]
}

fn render_pack_bak(paths: &LauncherPaths) -> PathBuf {
    paths.bin_dir().join("render.pack.bak")
}

fn render_pack_txt_bak(paths: &LauncherPaths) -> PathBuf {
    paths.bin_dir().join("render.pack.txt.bak")
}

fn render_making_dir(paths: &LauncherPaths) -> PathBuf {
    paths.bin_dir().join("render.making")
}

fn pso_pc_dir(paths: &LauncherPaths) -> PathBuf {
    paths.cache_dir().join("pipelines").join("pc")
}

fn handle_get_status(ctx: &AppContext) -> ApiResult<Value> {
    let paths = &ctx.paths;
    let shadermaker_exists = paths.bin_shadermaker_exe().is_file();
    let game_dir_opt = paths.read_game_dir();
    let game_dir_str = game_dir_opt
        .as_ref()
        .map(|p| p.display().to_string());

    let (shaders_rpf_exists, shaders_rpf_bytes) = match &game_dir_opt {
        Some(dir) => {
            let rpf = dir.join("shaders.rpf");
            if rpf.is_file() {
                let sz = std::fs::metadata(&rpf).map(|m| m.len()).unwrap_or(0);
                (true, sz)
            } else {
                (false, 0)
            }
        }
        None => (false, 0),
    };

    let pack_path = paths.bin_render_pack();
    let render_pack_exists = pack_path.is_file();
    let (render_pack_bytes, render_pack_modified_utc) = if render_pack_exists {
        match std::fs::metadata(&pack_path) {
            Ok(meta) => {
                let utc = meta
                    .modified()
                    .ok()
                    .map(|st| DateTime::<Utc>::from(st).to_rfc3339());
                (meta.len(), utc)
            }
            Err(_) => (0, None),
        }
    } else {
        (0, None)
    };
    let render_pack_backup_exists = render_pack_bak(paths).is_file();

    let pack_txt_path = paths.bin_render_pack_txt();
    let render_pack_txt_exists = pack_txt_path.is_file();
    let (manifest_header, manifest_program_count, manifest_gpu_vendor) =
        if render_pack_txt_exists {
            match std::fs::read_to_string(&pack_txt_path) {
                Ok(text) => parse_render_pack_manifest(&text),
                Err(_) => (None, 0, None),
            }
        } else {
            (None, 0, None)
        };

    let pso_cache = scan_pso_cache(&pso_pc_dir(paths));
    let shader_parts_cache = scan_shader_parts_cache(paths);
    let dstorage_cache_bytes = dir_size_bytes(&paths.cache_dir().join("dstorage"));

    let logical_cpus = logical_cpu_count();
    let recommended_threads = recommended_shader_threads(logical_cpus);
    let root_key = root_build_key(paths);
    let snap = ctx.locks.snapshot();
    let is_building = active_builds_map().lock().unwrap().contains_key(&root_key)
        || snap.state == GameRunState::BuildingShaders;
    let game_running = ctx.locks.is_game_running();

    Ok(json!({
        "shadermaker_exists": shadermaker_exists,
        "game_dir": game_dir_str,
        "shaders_rpf_exists": shaders_rpf_exists,
        "shaders_rpf_bytes": shaders_rpf_bytes,
        "render_pack_exists": render_pack_exists,
        "render_pack_bytes": render_pack_bytes,
        "render_pack_modified_utc": render_pack_modified_utc,
        "render_pack_backup_exists": render_pack_backup_exists,
        "render_pack_txt_exists": render_pack_txt_exists,
        "manifest_header": manifest_header,
        "manifest_program_count": manifest_program_count,
        "manifest_gpu_vendor": manifest_gpu_vendor,
        "pso_cache": pso_cache,
        "shader_parts_cache": shader_parts_cache,
        "dstorage_cache_bytes": dstorage_cache_bytes,
        "logical_cpus": logical_cpus,
        "recommended_threads": recommended_threads,
        "is_building": is_building,
        "game_running": game_running,
    }))
}

/// Parses `bin\render.pack.txt` header, program-pair line count, and GPU vendor tag.
pub fn parse_render_pack_manifest(text: &str) -> (Option<String>, usize, Option<String>) {
    let mut lines = text.lines();
    let Some(first) = lines.next().map(str::trim).filter(|s| !s.is_empty()) else {
        return (None, 0, None);
    };
    let header = first.to_string();
    let program_count = lines.filter(|l| !l.trim().is_empty()).count();
    let low = header.to_ascii_lowercase();
    let gpu_vendor = if low.contains("nvidia true") {
        Some("NVIDIA".to_string())
    } else if low.contains("amd true") {
        Some("AMD".to_string())
    } else if low.contains("intel true") {
        Some("Intel".to_string())
    } else if low.contains("amd false") && low.contains("nvidia false") {
        Some("Generic / Intel".to_string())
    } else {
        None
    };
    (Some(header), program_count, gpu_vendor)
}

fn is_pso_clearable_filename(file_name: &str, include_collected: bool) -> bool {
    let low = file_name.to_ascii_lowercase();
    if low == "pipelines.bin" {
        return true;
    }
    if low.starts_with("ready-") && low.ends_with(".bin") {
        return true;
    }
    if include_collected && low.starts_with("collected") && low.ends_with(".txt") {
        return true;
    }
    false
}

fn scan_pso_cache(pc_dir: &Path) -> Value {
    let exists = pc_dir.is_dir();
    let mut total_files: usize = 0;
    let mut total_bytes: u64 = 0;
    let mut pipelines_bin_exists = false;
    let mut pipelines_bin_bytes: u64 = 0;
    let mut ready_bin_count: usize = 0;
    let mut ready_bin_bytes: u64 = 0;
    let mut collected_txt_count: usize = 0;
    let mut collected_txt_bytes: u64 = 0;

    if exists {
        for entry in WalkDir::new(pc_dir).into_iter().flatten() {
            if !entry.file_type().is_file() {
                continue;
            }
            let sz = entry.metadata().map(|m| m.len()).unwrap_or(0);
            total_files += 1;
            total_bytes += sz;

            // Only top-level files directly inside `cache\pipelines\pc\` are classified
            // for safe PSO clearing (never touching nested subdirectories like `fidelity\`).
            if entry.depth() == 1 {
                let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                if name == "pipelines.bin" {
                    pipelines_bin_exists = true;
                    pipelines_bin_bytes += sz;
                } else if name.starts_with("ready-") && name.ends_with(".bin") {
                    ready_bin_count += 1;
                    ready_bin_bytes += sz;
                } else if name.starts_with("collected") && name.ends_with(".txt") {
                    collected_txt_count += 1;
                    collected_txt_bytes += sz;
                }
            }
        }
    }

    let clearable_files = usize::from(pipelines_bin_exists) + ready_bin_count;
    let clearable_bytes = pipelines_bin_bytes + ready_bin_bytes;
    let clearable_with_collected_files = clearable_files + collected_txt_count;
    let clearable_with_collected_bytes = clearable_bytes + collected_txt_bytes;

    json!({
        "dir": pc_dir.display().to_string(),
        "exists": exists,
        "total_files": total_files,
        "total_bytes": total_bytes,
        "pipelines_bin_exists": pipelines_bin_exists,
        "pipelines_bin_bytes": pipelines_bin_bytes,
        "ready_bin_count": ready_bin_count,
        "ready_bin_bytes": ready_bin_bytes,
        "collected_txt_count": collected_txt_count,
        "collected_txt_bytes": collected_txt_bytes,
        "clearable_files": clearable_files,
        "clearable_bytes": clearable_bytes,
        "clearable_with_collected_files": clearable_with_collected_files,
        "clearable_with_collected_bytes": clearable_with_collected_bytes,
    })
}

fn is_cache_shader_part_file(file_name: &str) -> bool {
    let low = file_name.to_ascii_lowercase();
    low.ends_with(".pack")
        || low.ends_with(".part")
        || low.ends_with(".trying")
        || low.ends_with(".careful")
        || low.starts_with("halves.")
        || low == "parts"
        || low == "pairs"
        || low == "without"
}

fn is_cache_shader_part_dir(dir_name: &str) -> bool {
    let low = dir_name.to_ascii_lowercase();
    // Strictly never match `dstorage`, `pipelines`, or `images`.
    if matches!(low.as_str(), "dstorage" | "pipelines" | "images") {
        return false;
    }
    low.ends_with(".making") || low == "making" || low == "shader-parts" || low == "shader_parts"
}

fn scan_shader_parts_cache(paths: &LauncherPaths) -> Value {
    let work_dir = render_making_dir(paths);
    let cache_dir = paths.cache_dir();

    let mut part_files: usize = 0;
    let mut total_files: usize = 0;
    let mut total_bytes: u64 = 0;

    // 1. Default `shadermaker.exe` resumable work dir (`bin\render.making\`)
    if work_dir.is_dir() {
        for entry in WalkDir::new(&work_dir).into_iter().flatten() {
            if !entry.file_type().is_file() {
                continue;
            }
            let sz = entry.metadata().map(|m| m.len()).unwrap_or(0);
            total_files += 1;
            total_bytes += sz;
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if name.ends_with(".pack") || name.ends_with(".part") {
                part_files += 1;
            }
        }
    }

    // 2. Any resumable part files or `.making` folders under `<KEEP>\cache\`
    //    (NEVER scanning `dstorage\`, `pipelines\`, or `images\`).
    if let Ok(rd) = std::fs::read_dir(&cache_dir) {
        for entry in rd.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if path.is_file() && is_cache_shader_part_file(&name) {
                let sz = entry.metadata().map(|m| m.len()).unwrap_or(0);
                total_files += 1;
                total_bytes += sz;
                let low = name.to_ascii_lowercase();
                if low.ends_with(".pack") || low.ends_with(".part") {
                    part_files += 1;
                }
            } else if path.is_dir() && is_cache_shader_part_dir(&name) {
                for sub in WalkDir::new(&path).into_iter().flatten() {
                    if !sub.file_type().is_file() {
                        continue;
                    }
                    let sz = sub.metadata().map(|m| m.len()).unwrap_or(0);
                    total_files += 1;
                    total_bytes += sz;
                    let low = sub.file_name().to_string_lossy().to_ascii_lowercase();
                    if low.ends_with(".pack") || low.ends_with(".part") {
                        part_files += 1;
                    }
                }
            }
        }
    }

    json!({
        "has_resumable_parts": total_files > 0,
        "part_files": part_files,
        "total_files": total_files,
        "total_bytes": total_bytes,
        "work_dir": work_dir.display().to_string(),
        "cache_dir": cache_dir.display().to_string(),
    })
}

fn handle_clear_pso_cache(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    if ctx.locks.is_game_running() {
        return Err(ApiError::locked(
            "Cannot clear PSO pipeline cache while Grand Theft Auto VI or shader compiler is running.",
        ));
    }
    let include_collected = params
        .get("include_collected")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    let (files_removed, bytes_freed, removed_names) =
        clear_pso_cache_inner(&ctx.paths, include_collected)?;

    Ok(json!({
        "files_removed": files_removed,
        "bytes_freed": bytes_freed,
        "include_collected": include_collected,
        "removed_names": removed_names,
    }))
}

fn clear_pso_cache_inner(
    paths: &LauncherPaths,
    include_collected: bool,
) -> ApiResult<(usize, u64, Vec<String>)> {
    let pc_dir = pso_pc_dir(paths);
    paths.assert_not_inside_game_dir(&pc_dir)?;
    paths.assert_writable_launcher_target(&pc_dir)?;

    if !pc_dir.is_dir() {
        return Ok((0, 0, Vec::new()));
    }

    let mut files_removed = 0usize;
    let mut bytes_freed = 0u64;
    let mut removed_names = Vec::new();

    for entry in std::fs::read_dir(&pc_dir)?.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if !is_pso_clearable_filename(&name, include_collected) {
            continue;
        }
        paths.assert_not_inside_game_dir(&path)?;
        paths.assert_writable_launcher_target(&path)?;
        let sz = entry.metadata().map(|m| m.len()).unwrap_or(0);
        std::fs::remove_file(&path)?;
        files_removed += 1;
        bytes_freed += sz;
        removed_names.push(name);
    }

    Ok((files_removed, bytes_freed, removed_names))
}

fn remove_stale_shader_parts(paths: &LauncherPaths) -> ApiResult<(usize, u64)> {
    let mut removed = 0usize;
    let mut bytes = 0u64;

    // 1. `bin\render.making\`
    let work_dir = render_making_dir(paths);
    if work_dir.is_dir() {
        paths.assert_not_inside_game_dir(&work_dir)?;
        paths.assert_writable_launcher_target(&work_dir)?;
        for entry in WalkDir::new(&work_dir).into_iter().flatten() {
            if entry.file_type().is_file() {
                removed += 1;
                bytes += entry.metadata().map(|m| m.len()).unwrap_or(0);
            }
        }
        std::fs::remove_dir_all(&work_dir)?;
    }

    // 2. Stale part files/dirs under `<KEEP>\cache\` — NEVER touching `dstorage\`,
    //    `pipelines\`, or `images\`.
    let cache_dir = paths.cache_dir();
    if cache_dir.is_dir() {
        for entry in std::fs::read_dir(&cache_dir)?.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if path.is_file() && is_cache_shader_part_file(&name) {
                paths.assert_not_inside_game_dir(&path)?;
                paths.assert_writable_launcher_target(&path)?;
                bytes += entry.metadata().map(|m| m.len()).unwrap_or(0);
                std::fs::remove_file(&path)?;
                removed += 1;
            } else if path.is_dir() && is_cache_shader_part_dir(&name) {
                paths.assert_not_inside_game_dir(&path)?;
                paths.assert_writable_launcher_target(&path)?;
                for sub in WalkDir::new(&path).into_iter().flatten() {
                    if sub.file_type().is_file() {
                        removed += 1;
                        bytes += sub.metadata().map(|m| m.len()).unwrap_or(0);
                    }
                }
                std::fs::remove_dir_all(&path)?;
            }
        }
    }

    Ok((removed, bytes))
}

fn handle_rebuild(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    rebuild_impl(params, ctx, None)
}

#[cfg(test)]
fn rebuild_with_mock_command(
    params: Value,
    ctx: &AppContext,
    exe: PathBuf,
    prefix_args: Vec<String>,
) -> ApiResult<Value> {
    rebuild_impl(params, ctx, Some((exe, prefix_args)))
}

fn rebuild_impl(
    params: Value,
    ctx: &AppContext,
    test_cmd_override: Option<(PathBuf, Vec<String>)>,
) -> ApiResult<Value> {
    let mode = RebuildMode::parse(params.get("mode").and_then(|v| v.as_str()))?;
    let default_threads = recommended_shader_threads(logical_cpu_count());
    let threads = params
        .get("threads")
        .and_then(|v| v.as_u64())
        .map(|n| (n.clamp(1, 256)) as u32)
        .unwrap_or(default_threads);
    let also_clear_pso_cache = params
        .get("also_clear_pso_cache")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let backup_existing_pack = params
        .get("backup_existing_pack")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);

    if ctx.locks.is_game_running() {
        return Err(ApiError::locked(
            "Cannot rebuild shaders while Grand Theft Auto VI or a shader build is running.",
        ));
    }

    let paths = &ctx.paths;
    let render_pack = paths.bin_render_pack();
    let render_pack_txt = paths.bin_render_pack_txt();
    let cache_dir = paths.cache_dir();

    // Hard read-only game-dir and sandbox write guards
    paths.assert_not_inside_game_dir(&render_pack)?;
    paths.assert_writable_launcher_target(&render_pack)?;
    paths.assert_not_inside_game_dir(&cache_dir)?;
    paths.assert_writable_launcher_target(&cache_dir)?;

    let maker_exe = paths.bin_shadermaker_exe();
    if test_cmd_override.is_none() && !maker_exe.is_file() {
        return Err(ApiError::preflight(
            "bin\\shadermaker.exe is missing — unpack the Hustler port files again.",
        ));
    }

    let game_dir_path = params
        .get("game_dir")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().trim_matches('"').trim_end_matches(['\\', '/']))
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| paths.read_game_dir())
        .ok_or_else(|| {
            ApiError::preflight(
                "game-dir.txt is missing — configure your GTA VI game folder in Diagnostics -> Setup first.",
            )
        })?;

    if !game_dir_path.join("shaders.rpf").is_file() {
        return Err(ApiError::preflight(format!(
            "No shaders.rpf found in `{}` — verify your GTA VI game folder.",
            game_dir_path.display()
        )));
    }

    // Acquire per-root active build slot atomically
    let root_key = root_build_key(paths);
    let active = Arc::new(ActiveShaderBuild::new());
    {
        let mut map = active_builds_map().lock().unwrap();
        if map.contains_key(&root_key) {
            return Err(ApiError::locked(
                "A shader rebuild is already in progress for this installation.",
            ));
        }
        map.insert(root_key.clone(), Arc::clone(&active));
    }

    // Enter `BuildingShaders` lock state with RAII guard restoring to `Idle` on every exit path.
    ctx.locks.set_self_run(
        SelfManagedRun {
            state: GameRunState::BuildingShaders,
            pid: None,
            console_tier: Some(paths.read_console_tier()),
            truekeys_loaded_at_boot: false,
            bindings_active_at_boot: false,
            watched_process_name: Some("shadermaker.exe".to_string()),
        },
        &ctx.emitter,
    );
    let _guard = ShaderBuildGuard {
        root_key,
        active: Arc::clone(&active),
        ctx,
    };

    let started = Instant::now();
    emit_shader_progress(
        &ctx.emitter,
        "preparing",
        match mode {
            RebuildMode::CleanFull => "Preparing Clean Full shader rebuild...",
            RebuildMode::Incremental => "Preparing Incremental / Resume shader rebuild...",
        },
        0,
        0,
        0,
        0.0,
        true,
        false,
        false,
    );

    let mut pso_cleared_files = 0usize;
    let mut pso_cleared_bytes = 0u64;
    let mut parts_removed = 0usize;

    let run_result: ApiResult<Value> = (|| {
        // Backup / clean-full preparation
        if mode == RebuildMode::CleanFull {
            if backup_existing_pack {
                backup_existing_render_pack(paths, &active)?;
            } else {
                if render_pack.is_file() {
                    paths.assert_writable_launcher_target(&render_pack)?;
                    std::fs::remove_file(&render_pack)?;
                }
                if render_pack_txt.is_file() {
                    paths.assert_writable_launcher_target(&render_pack_txt)?;
                    std::fs::remove_file(&render_pack_txt)?;
                }
            }
            let (rem_cnt, _rem_bytes) = remove_stale_shader_parts(paths)?;
            parts_removed = rem_cnt;
        }

        if also_clear_pso_cache {
            let (cnt, bytes, _) = clear_pso_cache_inner(paths, false)?;
            pso_cleared_files = cnt;
            pso_cleared_bytes = bytes;
        }

        if active.cancelled.load(Ordering::SeqCst) {
            let restored = restore_backup_if_needed(paths, &active);
            emit_shader_progress(
                &ctx.emitter,
                "cancelled",
                if restored {
                    "Shader rebuild cancelled. Restored previous bin\\render.pack."
                } else {
                    "Shader rebuild cancelled."
                },
                0,
                0,
                0,
                started.elapsed().as_secs_f64(),
                false,
                false,
                true,
            );
            return Ok(json!({
                "ok": false,
                "cancelled": true,
                "mode": mode.as_str(),
                "threads": threads,
                "backup_restored": restored,
                "pso_cleared_files": pso_cleared_files,
                "pso_cleared_bytes": pso_cleared_bytes,
                "elapsed_secs": started.elapsed().as_secs_f64(),
            }));
        }

        std::fs::create_dir_all(&cache_dir)?;

        let maker_args = build_shadermaker_args(&game_dir_path, &render_pack, &cache_dir, threads);
        let mut cmd = if let Some((override_exe, prefix_args)) = test_cmd_override {
            let mut c = Command::new(override_exe);
            c.args(prefix_args);
            c.args(&maker_args);
            c
        } else {
            build_shader_command(&maker_exe, &maker_args, paths)?
        };

        cmd.current_dir(paths.root())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        configure_background_command(&mut cmd);
        configure_shader_process_group(&mut cmd);

        let mut child = cmd.spawn().map_err(|e| {
            ApiError::io(format!(
                "Failed to start {}: {e}",
                maker_exe.display()
            ))
        })?;

        let child_pid = child.id();
        let job_handle = attach_kill_on_close_job(&child);
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();

        {
            *active.job.lock().unwrap() = job_handle;
            *active.child.lock().unwrap() = Some(child);
        }

        ctx.locks.set_self_run(
            SelfManagedRun {
                state: GameRunState::BuildingShaders,
                pid: Some(child_pid),
                console_tier: Some(paths.read_console_tier()),
                truekeys_loaded_at_boot: false,
                bindings_active_at_boot: false,
                watched_process_name: Some("shadermaker.exe".to_string()),
            },
            &ctx.emitter,
        );

        // If `shaders:cancel` raced just before `child` was stored, terminate immediately.
        if active.cancelled.load(Ordering::SeqCst) {
            active.kill_process_tree();
        }

        let (tx, rx) = crossbeam_channel::bounded::<String>(4096);
        let out_handle = stdout.and_then(|out| {
            let tx_out = tx.clone();
            std::thread::Builder::new()
                .name("shaders-stdout-reader".to_string())
                .spawn(move || pump_shader_lines(out, tx_out))
                .ok()
        });
        let err_handle = stderr.and_then(|err| {
            let tx_err = tx.clone();
            std::thread::Builder::new()
                .name("shaders-stderr-reader".to_string())
                .spawn(move || pump_shader_lines(err, tx_err))
                .ok()
        });
        drop(tx);

        let mut batch: Vec<String> = Vec::new();
        let mut batch_bytes = 0usize;
        let mut last_flush = Instant::now();
        let mut parser = ShaderProgressParser::default();
        let mut progress_dirty = false;

        let flush = |emitter: &EventEmitter,
                     batch: &mut Vec<String>,
                     batch_bytes: &mut usize,
                     parser: &ShaderProgressParser,
                     progress_dirty: &mut bool,
                     elapsed: f64| {
            if !batch.is_empty() {
                let lines = std::mem::take(batch);
                *batch_bytes = 0;
                emitter.emit(
                    "log_chunk",
                    json!({
                        "source": "shaders",
                        "lines": lines,
                    }),
                );
            }
            if *progress_dirty {
                *progress_dirty = false;
                emit_shader_progress(
                    emitter,
                    &parser.stage,
                    &parser.message,
                    parser.percent,
                    parser.completed_parts,
                    parser.total_parts,
                    elapsed,
                    true,
                    false,
                    false,
                );
            }
        };

        loop {
            if active.cancelled.load(Ordering::SeqCst) {
                active.kill_process_tree();
            }
            match rx.recv_timeout(Duration::from_millis(40)) {
                Ok(line) => {
                    if parser.feed(&line) {
                        progress_dirty = true;
                    }
                    batch_bytes += line.len() + 1;
                    batch.push(line);
                    if batch_bytes >= MAX_BATCH_BYTES || last_flush.elapsed() >= FLUSH_INTERVAL {
                        flush(
                            &ctx.emitter,
                            &mut batch,
                            &mut batch_bytes,
                            &parser,
                            &mut progress_dirty,
                            started.elapsed().as_secs_f64(),
                        );
                        last_flush = Instant::now();
                    }
                }
                Err(crossbeam_channel::RecvTimeoutError::Timeout) => {
                    if (!batch.is_empty() || progress_dirty)
                        && last_flush.elapsed() >= FLUSH_INTERVAL
                    {
                        flush(
                            &ctx.emitter,
                            &mut batch,
                            &mut batch_bytes,
                            &parser,
                            &mut progress_dirty,
                            started.elapsed().as_secs_f64(),
                        );
                        last_flush = Instant::now();
                    }
                }
                Err(crossbeam_channel::RecvTimeoutError::Disconnected) => {
                    flush(
                        &ctx.emitter,
                        &mut batch,
                        &mut batch_bytes,
                        &parser,
                        &mut progress_dirty,
                        started.elapsed().as_secs_f64(),
                    );
                    break;
                }
            }
        }

        if let Some(h) = out_handle {
            let _ = h.join();
        }
        if let Some(h) = err_handle {
            let _ = h.join();
        }

        // Reap child process so all OS file locks on `bin\render.pack` are released.
        let status = {
            let mut child_opt = active.child.lock().unwrap().take();
            match child_opt.as_mut() {
                Some(c) => Some(c.wait()?),
                None => None,
            }
        };
        // Release Job Object handle now that the process tree has exited.
        active.job.lock().unwrap().take();

        let elapsed = started.elapsed().as_secs_f64();
        let was_cancelled = active.cancelled.load(Ordering::SeqCst);
        let exit_ok = status.is_some_and(|s| s.success());

        if was_cancelled {
            let restored = restore_backup_if_needed(paths, &active);
            let msg = if restored {
                "Shader rebuild cancelled. Previous bin\\render.pack restored."
            } else {
                "Shader rebuild cancelled. Resumable parts kept for next build."
            };
            emit_shader_progress(
                &ctx.emitter,
                "cancelled",
                msg,
                parser.percent,
                parser.completed_parts,
                parser.total_parts,
                elapsed,
                false,
                false,
                true,
            );
            return Ok(json!({
                "ok": false,
                "cancelled": true,
                "mode": mode.as_str(),
                "threads": threads,
                "backup_restored": restored,
                "backup_removed": false,
                "parts_removed": parts_removed,
                "pso_cleared_files": pso_cleared_files,
                "pso_cleared_bytes": pso_cleared_bytes,
                "elapsed_secs": elapsed,
            }));
        }

        if !exit_ok || !render_pack.is_file() {
            let restored = restore_backup_if_needed(paths, &active);
            let code_str = status
                .and_then(|s| s.code())
                .map(|c| c.to_string())
                .unwrap_or_else(|| "unknown".to_string());
            let detail = if !exit_ok {
                format!(
                    "shadermaker.exe failed (exit code {code_str}): {}",
                    if parser.message.is_empty() {
                        "see shader build log".to_string()
                    } else {
                        parser.message.clone()
                    }
                )
            } else {
                "shadermaker.exe exited without producing bin\\render.pack".to_string()
            };
            let full_msg = if restored {
                format!("{detail} — previous bin\\render.pack was automatically restored.")
            } else {
                detail
            };
            emit_shader_progress(
                &ctx.emitter,
                "error",
                &full_msg,
                parser.percent,
                parser.completed_parts,
                parser.total_parts,
                elapsed,
                false,
                false,
                false,
            );
            return Err(ApiError::io(full_msg));
        }

        // Verified success: remove temporary `.bak` files created before this rebuild.
        let backup_removed = cleanup_backup_on_success(paths, &active);
        let final_pack_bytes = std::fs::metadata(&render_pack).map(|m| m.len()).unwrap_or(0);
        let done_msg = if parser.stage == "up_to_date" {
            "bin\\render.pack is already up to date — nothing new to compile.".to_string()
        } else {
            format!(
                "Shader rebuild completed in {:.1}s ({} bytes).",
                elapsed, final_pack_bytes
            )
        };
        emit_shader_progress(
            &ctx.emitter,
            "done",
            &done_msg,
            100,
            parser.total_parts.max(parser.completed_parts),
            parser.total_parts.max(parser.completed_parts),
            elapsed,
            false,
            true,
            false,
        );

        Ok(json!({
            "ok": true,
            "cancelled": false,
            "mode": mode.as_str(),
            "threads": threads,
            "backup_restored": false,
            "backup_removed": backup_removed,
            "parts_removed": parts_removed,
            "pso_cleared_files": pso_cleared_files,
            "pso_cleared_bytes": pso_cleared_bytes,
            "render_pack_bytes": final_pack_bytes,
            "elapsed_secs": elapsed,
        }))
    })();

    // If any setup/spawn step returned `Err` after `.bak` was created, restore automatically!
    if let Err(ref err) = run_result {
        let restored = restore_backup_if_needed(paths, &active);
        if restored {
            emit_shader_progress(
                &ctx.emitter,
                "error",
                &format!(
                    "{} — previous bin\\render.pack restored.",
                    err.message
                ),
                0,
                0,
                0,
                started.elapsed().as_secs_f64(),
                false,
                false,
                false,
            );
        }
    }

    run_result
}

fn handle_cancel(ctx: &AppContext) -> ApiResult<Value> {
    let paths = &ctx.paths;
    let root_key = root_build_key(paths);
    let active_opt = active_builds_map().lock().unwrap().get(&root_key).cloned();

    if let Some(active) = active_opt {
        active.cancelled.store(true, Ordering::SeqCst);
        active.kill_process_tree();
        // Wait briefly for `handle_rebuild` to reap the child, restore `.bak`, and drop RAII lock.
        let finished = active.wait_done(Duration::from_secs(3));
        let restored = if finished {
            active.restore_state.lock().unwrap().restored
        } else {
            // Fallback safety net if thread is still unwinding
            let r = restore_backup_if_needed(paths, &active);
            ctx.locks.clear_self_run(None, &ctx.emitter);
            r
        };
        return Ok(json!({
            "cancelled": true,
            "was_running": true,
            "backup_restored": restored,
        }));
    }

    // No active in-process build; still reconcile lock if self somehow stuck in BuildingShaders.
    let snap = ctx.locks.snapshot();
    if snap.state == GameRunState::BuildingShaders
        && snap.lock_holder == Some(LockHolder::SelfLauncher)
    {
        ctx.locks.clear_self_run(None, &ctx.emitter);
    }

    Ok(json!({
        "cancelled": false,
        "was_running": false,
        "backup_restored": false,
    }))
}

fn backup_existing_render_pack(
    paths: &LauncherPaths,
    active: &ActiveShaderBuild,
) -> ApiResult<()> {
    let pack = paths.bin_render_pack();
    let pack_bak = render_pack_bak(paths);
    let txt = paths.bin_render_pack_txt();
    let txt_bak = render_pack_txt_bak(paths);

    let mut st = active.restore_state.lock().unwrap();
    if pack.is_file() {
        paths.assert_writable_launcher_target(&pack)?;
        paths.assert_writable_launcher_target(&pack_bak)?;
        if pack_bak.exists() {
            let _ = std::fs::remove_file(&pack_bak);
        }
        std::fs::rename(&pack, &pack_bak)?;
        st.pack_backed_up = true;
    }
    if txt.is_file() {
        paths.assert_writable_launcher_target(&txt)?;
        paths.assert_writable_launcher_target(&txt_bak)?;
        if txt_bak.exists() {
            let _ = std::fs::remove_file(&txt_bak);
        }
        std::fs::rename(&txt, &txt_bak)?;
        st.txt_backed_up = true;
    }
    Ok(())
}

fn restore_backup_if_needed(paths: &LauncherPaths, active: &ActiveShaderBuild) -> bool {
    let mut st = active.restore_state.lock().unwrap();
    if st.restored || st.cleaned_up || (!st.pack_backed_up && !st.txt_backed_up) {
        return st.restored;
    }

    let pack = paths.bin_render_pack();
    let pack_bak = render_pack_bak(paths);
    let pack_new = paths.bin_dir().join("render.new");
    let txt = paths.bin_render_pack_txt();
    let txt_bak = render_pack_txt_bak(paths);

    let _ = std::fs::remove_file(&pack_new);
    let mut any_restored = false;

    if st.pack_backed_up && pack_bak.is_file() {
        if pack.is_file() {
            let _ = std::fs::remove_file(&pack);
        }
        if std::fs::rename(&pack_bak, &pack).is_ok() {
            any_restored = true;
        }
    }
    if st.txt_backed_up && txt_bak.is_file() {
        if txt.is_file() {
            let _ = std::fs::remove_file(&txt);
        }
        if std::fs::rename(&txt_bak, &txt).is_ok() {
            any_restored = true;
        }
    }

    st.restored = any_restored;
    any_restored
}

fn cleanup_backup_on_success(paths: &LauncherPaths, active: &ActiveShaderBuild) -> bool {
    let mut st = active.restore_state.lock().unwrap();
    if st.cleaned_up || st.restored {
        return false;
    }
    let mut removed = false;
    if st.pack_backed_up {
        let pack_bak = render_pack_bak(paths);
        if pack_bak.is_file() && std::fs::remove_file(&pack_bak).is_ok() {
            removed = true;
        }
    }
    if st.txt_backed_up {
        let txt_bak = render_pack_txt_bak(paths);
        if txt_bak.is_file() && std::fs::remove_file(&txt_bak).is_ok() {
            removed = true;
        }
    }
    st.cleaned_up = true;
    removed
}

#[cfg(windows)]
fn build_shader_command(
    maker_exe: &Path,
    maker_args: &[String],
    _paths: &LauncherPaths,
) -> ApiResult<Command> {
    let mut c = Command::new(maker_exe);
    c.args(maker_args);
    Ok(c)
}

#[cfg(not(windows))]
fn build_shader_command(
    maker_exe: &Path,
    maker_args: &[String],
    paths: &LauncherPaths,
) -> ApiResult<Command> {
    if !crate::core::linux_compat::is_windows_executable_path(maker_exe) {
        let mut c = Command::new(maker_exe);
        c.args(maker_args);
        return Ok(c);
    }
    let runtime = crate::core::linux_compat::detect_windows_compat_runtime(None).ok_or_else(|| {
        ApiError::preflight(format!(
            "Cannot execute {} on Linux without Proton (Steam / umu-run) or Wine.",
            maker_exe.display()
        ))
    })?;
    let wineprefix = paths.wineprefix_dir();
    let _ = std::fs::create_dir_all(&wineprefix);
    let (host_exe, host_args, extra_env) =
        crate::core::linux_compat::build_compat_command(&runtime, maker_exe, maker_args, &wineprefix);
    let mut c = Command::new(host_exe);
    c.args(host_args);
    for (k, v) in extra_env {
        if std::env::var_os(&k).is_none() {
            c.env(k, v);
        }
    }
    Ok(c)
}

fn configure_shader_process_group(cmd: &mut Command) {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::process::CommandExt;
        unsafe {
            cmd.pre_exec(|| {
                if libc::setpgid(0, 0) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = cmd;
}

#[cfg(windows)]
fn attach_kill_on_close_job(child: &Child) -> Option<ShaderJobHandle> {
    unsafe {
        let job = CreateJobObjectW(None, None).ok()?;
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let _ = SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
        let proc_handle = HANDLE(child.as_raw_handle());
        if AssignProcessToJobObject(job, proc_handle).is_err() {
            let _ = CloseHandle(job);
            return None;
        }
        Some(ShaderJobHandle(job))
    }
}

#[cfg(not(windows))]
fn attach_kill_on_close_job(child: &Child) -> Option<ShaderJobHandle> {
    #[cfg(target_os = "linux")]
    {
        Some(ShaderJobHandle {
            pgid: child.id() as libc::pid_t,
        })
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = child;
        Some(ShaderJobHandle {})
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_shader_progress(
    emitter: &EventEmitter,
    stage: &str,
    message: &str,
    percent: u32,
    completed_parts: u32,
    total_parts: u32,
    elapsed_secs: f64,
    running: bool,
    ok: bool,
    cancelled: bool,
) {
    emitter.emit(
        "shader_progress",
        json!({
            "stage": stage,
            "message": message,
            "percent": percent.min(100),
            "completed_parts": completed_parts,
            "total_parts": total_parts,
            "elapsed_secs": elapsed_secs,
            "running": running,
            "ok": ok,
            "cancelled": cancelled,
        }),
    );
}

/// Bounded 4 KiB `\r`/`\n` chunk reader with 256 KiB carry cap (zero unbounded memory).
fn pump_shader_lines<R: Read>(mut reader: R, tx: crossbeam_channel::Sender<String>) {
    let mut chunk = [0u8; 4096];
    let mut carry = String::new();
    loop {
        match reader.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                let text = sanitize_text_bytes(&chunk[..n]);
                carry.push_str(&text);

                loop {
                    if let Some(pos) = carry.find(['\n', '\r']) {
                        if pos <= MAX_SHADER_CARRY_BYTES {
                            let seg = carry[..pos].trim().to_string();
                            carry.drain(..=pos);
                            if !seg.is_empty() && tx.send(seg).is_err() {
                                return;
                            }
                            continue;
                        }
                    }
                    if carry.len() > MAX_SHADER_CARRY_BYTES {
                        let mut split_at = MAX_SHADER_CARRY_BYTES.min(carry.len());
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

/// Stateful parser for `shadermaker.exe` stdout/stderr progress lines.
#[derive(Debug, Clone)]
pub struct ShaderProgressParser {
    pub stage: String,
    pub message: String,
    pub percent: u32,
    pub completed_parts: u32,
    pub total_parts: u32,
    pub resumed_parts: u32,
}

impl Default for ShaderProgressParser {
    fn default() -> Self {
        Self {
            stage: "preparing".to_string(),
            message: String::new(),
            percent: 0,
            completed_parts: 0,
            total_parts: 0,
            resumed_parts: 0,
        }
    }
}

impl ShaderProgressParser {
    pub fn feed(&mut self, raw_line: &str) -> bool {
        let line = raw_line.trim();
        if line.is_empty() {
            return false;
        }
        self.message = line.to_string();
        let low = line.to_ascii_lowercase();

        // 1. "Looking for the graphics programs..."
        if low.contains("looking for the graphics programs") {
            self.stage = "scanning".to_string();
            return true;
        }

        // 2. "12345 programs found."
        if low.ends_with("programs found.") {
            if let Some(total_progs) = parse_leading_u32(&low) {
                self.stage = "scanning".to_string();
                self.total_parts = total_progs.div_ceil(256);
                self.percent = self.percent.max(2);
                return true;
            }
        }

        // 3. "The pack is there already and nothing is new."
        if low.contains("pack is there already") {
            self.stage = "up_to_date".to_string();
            self.percent = 100;
            return true;
        }

        // 4. "12 of 48 parts are there from before."
        if let Some((done, total)) = parse_x_of_y(&low, "parts") {
            self.stage = "resuming".to_string();
            self.resumed_parts = done;
            self.completed_parts = done;
            self.total_parts = total;
            if total > 0 {
                self.percent = ((done as u64 * 100) / total as u64).min(97) as u32;
            }
            return true;
        }

        // 5. "1024 of 12345 programs (8%), about 4 minutes left"
        if let Some((done_progs, total_progs)) = parse_x_of_y(&low, "programs") {
            self.stage = "compiling".to_string();
            let pct = extract_percent(&low).unwrap_or_else(|| {
                if total_progs > 0 {
                    ((done_progs as u64 * 100) / total_progs as u64).min(99) as u32
                } else {
                    self.percent
                }
            });
            self.percent = pct.min(99);
            let remaining_parts = total_progs.div_ceil(256);
            if self.total_parts == 0 {
                self.total_parts = self.resumed_parts + remaining_parts;
            }
            let done_parts_in_run = done_progs / 256;
            self.completed_parts = (self.resumed_parts + done_parts_in_run).min(self.total_parts);
            return true;
        }

        // 6. "part 003: 256 programs, ..."
        if low.starts_with("part ") && low.contains(':') {
            self.stage = "compiling".to_string();
            self.completed_parts = self.completed_parts.saturating_add(1);
            if self.total_parts > 0 {
                self.completed_parts = self.completed_parts.min(self.total_parts);
                let p = ((self.completed_parts as u64 * 100) / self.total_parts as u64).min(97) as u32;
                self.percent = self.percent.max(p);
            }
            return true;
        }

        // 7. "Putting the pack together..."
        if low.contains("putting the pack together") {
            self.stage = "linking".to_string();
            self.percent = self.percent.max(98);
            return true;
        }

        // 8. "Done: 12345 PC programs in ..."
        if low.starts_with("done:") {
            self.stage = "done".to_string();
            self.percent = 100;
            if self.total_parts > 0 {
                self.completed_parts = self.total_parts;
            }
            return true;
        }

        // 9. Generic percent fallback (e.g. "Compiling 55%")
        if let Some(pct) = extract_percent(&low) {
            if self.stage == "preparing" || self.stage == "scanning" {
                self.stage = "compiling".to_string();
            }
            self.percent = pct.min(100);
            return true;
        }

        true
    }
}

fn parse_leading_u32(s: &str) -> Option<u32> {
    s.split_whitespace().next()?.parse::<u32>().ok()
}

fn parse_x_of_y(low: &str, noun: &str) -> Option<(u32, u32)> {
    let tokens: Vec<&str> = low.split_whitespace().collect();
    for win in tokens.windows(4) {
        if win[1] == "of" && win[3].starts_with(noun) {
            if let (Ok(a), Ok(b)) = (win[0].parse::<u32>(), win[2].parse::<u32>()) {
                return Some((a, b));
            }
        }
    }
    None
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::dispatch::dispatch;
    use crate::ipc::protocol::{ErrorCode, HostEvent};
    use crossbeam_channel::unbounded;
    use std::io::Cursor;
    use tempfile::TempDir;

    fn make_test_layout() -> (TempDir, PathBuf, PathBuf) {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("port");
        let game = tmp.path().join("game");
        std::fs::create_dir_all(root.join("bin")).unwrap();
        std::fs::create_dir_all(root.join("cache").join("pipelines").join("pc")).unwrap();
        std::fs::create_dir_all(root.join("cache").join("dstorage")).unwrap();
        std::fs::create_dir_all(&game).unwrap();

        std::fs::write(
            root.join("game-dir.txt"),
            format!("{}\r\n", game.display()),
        )
        .unwrap();
        std::fs::write(game.join("shaders.rpf"), vec![0u8; 4096]).unwrap();
        std::fs::write(root.join("bin").join("shadermaker.exe"), b"mock").unwrap();
        std::fs::write(root.join("bin").join("render.pack"), b"PACK_V1_DATA").unwrap();
        std::fs::write(
            root.join("bin").join("render.pack.txt"),
            "programs 7b10152d14164987 sources 043babd9 amd false nvidia true fp16 false\n\
             00016378f245f610 bea237f1691371df\n\
             000552a880a1d7ca 5cbb932b7f181a2a\n",
        )
        .unwrap();

        let pc = root.join("cache").join("pipelines").join("pc");
        std::fs::write(pc.join("pipelines.bin"), vec![1u8; 1024]).unwrap();
        std::fs::write(pc.join("ready-abc123.bin"), vec![2u8; 64]).unwrap();
        std::fs::write(pc.join("collected.txt"), b"hash1\nhash2\n").unwrap();
        std::fs::write(pc.join("created.bin"), b"keep-me").unwrap();
        std::fs::write(
            root.join("cache").join("dstorage").join("chunk0.bin"),
            vec![3u8; 2048],
        )
        .unwrap();

        (tmp, root, game)
    }

    #[test]
    fn get_status_reports_accurate_telemetry_and_manifest_vendor() {
        let (_tmp, root, _game) = make_test_layout();
        std::fs::create_dir_all(root.join("bin").join("render.making").join("abcd")).unwrap();
        std::fs::write(
            root.join("bin").join("render.making").join("abcd").join("000.pack"),
            vec![9u8; 512],
        )
        .unwrap();

        let ctx = AppContext::new_for_test(root);
        let status = dispatch("shaders:get_status", json!({}), &ctx).unwrap();

        assert_eq!(status["shadermaker_exists"], true);
        assert_eq!(status["shaders_rpf_exists"], true);
        assert_eq!(status["shaders_rpf_bytes"], 4096);
        assert_eq!(status["render_pack_exists"], true);
        assert_eq!(status["render_pack_bytes"], 12);
        assert!(status["render_pack_modified_utc"].as_str().is_some());
        assert_eq!(status["render_pack_txt_exists"], true);
        assert_eq!(status["manifest_program_count"], 2);
        assert_eq!(status["manifest_gpu_vendor"], "NVIDIA");
        assert_eq!(status["pso_cache"]["pipelines_bin_exists"], true);
        assert_eq!(status["pso_cache"]["pipelines_bin_bytes"], 1024);
        assert_eq!(status["pso_cache"]["ready_bin_count"], 1);
        assert_eq!(status["pso_cache"]["collected_txt_count"], 1);
        assert_eq!(status["pso_cache"]["clearable_files"], 2);
        assert_eq!(status["pso_cache"]["clearable_bytes"], 1088);
        assert_eq!(status["shader_parts_cache"]["has_resumable_parts"], true);
        assert_eq!(status["shader_parts_cache"]["part_files"], 1);
        assert_eq!(status["dstorage_cache_bytes"], 2048);
        assert!(status["logical_cpus"].as_u64().unwrap() >= 1);
        assert!(status["recommended_threads"].as_u64().unwrap() >= 1);
        assert_eq!(status["is_building"], false);
        assert_eq!(status["game_running"], false);
    }

    #[test]
    fn clear_pso_cache_enforces_lock_and_preserves_dstorage_and_render_pack() {
        let (_tmp, root, _game) = make_test_layout();
        let ctx = AppContext::new_for_test(root.clone());

        // 423 LOCKED while game is running
        ctx.locks.set_test_locked(true, false, false);
        let err = dispatch(
            "shaders:clear_pso_cache",
            json!({ "include_collected": false }),
            &ctx,
        )
        .unwrap_err();
        assert_eq!(err.code, ErrorCode::Locked);

        // Idle: remove pipelines.bin + ready-*.bin ONLY (keep collected.txt, created.bin, dstorage, render.pack)
        ctx.locks.set_test_locked(false, false, false);
        let res = dispatch(
            "shaders:clear_pso_cache",
            json!({ "include_collected": false }),
            &ctx,
        )
        .unwrap();
        assert_eq!(res["files_removed"], 2);
        assert_eq!(res["bytes_freed"], 1088);

        let pc = root.join("cache").join("pipelines").join("pc");
        assert!(!pc.join("pipelines.bin").exists());
        assert!(!pc.join("ready-abc123.bin").exists());
        assert!(pc.join("collected.txt").exists());
        assert!(pc.join("created.bin").exists());
        assert!(root.join("cache").join("dstorage").join("chunk0.bin").exists());
        assert!(root.join("bin").join("render.pack").exists());

        // Now clear with include_collected: true
        let res2 = dispatch(
            "shaders:clear_pso_cache",
            json!({ "include_collected": true }),
            &ctx,
        )
        .unwrap();
        assert_eq!(res2["files_removed"], 1);
        assert!(!pc.join("collected.txt").exists());
        assert!(pc.join("created.bin").exists());
        assert!(root.join("cache").join("dstorage").join("chunk0.bin").exists());
        assert!(root.join("bin").join("render.pack").exists());
    }

    #[test]
    fn rebuild_validation_rejects_locked_missing_files_and_bad_mode() {
        let (_tmp, root, game) = make_test_layout();
        let ctx = AppContext::new_for_test(root.clone());

        // Invalid mode -> Validation error
        let err = dispatch("shaders:rebuild", json!({ "mode": "bogus" }), &ctx).unwrap_err();
        assert_eq!(err.code, ErrorCode::Validation);

        // Locked -> 423 LOCKED
        ctx.locks.set_test_locked(true, false, false);
        let err = dispatch("shaders:rebuild", json!({ "mode": "incremental" }), &ctx).unwrap_err();
        assert_eq!(err.code, ErrorCode::Locked);
        ctx.locks.set_test_locked(false, false, false);

        // Missing shaders.rpf -> Preflight error
        std::fs::remove_file(game.join("shaders.rpf")).unwrap();
        let err = dispatch("shaders:rebuild", json!({ "mode": "incremental" }), &ctx).unwrap_err();
        assert_eq!(err.code, ErrorCode::Preflight);

        // Restore shaders.rpf, remove shadermaker.exe -> Preflight error
        std::fs::write(game.join("shaders.rpf"), b"rpf").unwrap();
        std::fs::remove_file(root.join("bin").join("shadermaker.exe")).unwrap();
        let err = dispatch("shaders:rebuild", json!({ "mode": "incremental" }), &ctx).unwrap_err();
        assert_eq!(err.code, ErrorCode::Preflight);

        // If game-dir.txt points to port root itself, assert_not_inside_game_dir blocks writes!
        std::fs::write(root.join("bin").join("shadermaker.exe"), b"mock").unwrap();
        std::fs::write(root.join("shaders.rpf"), b"rpf").unwrap();
        std::fs::write(
            root.join("game-dir.txt"),
            format!("{}\r\n", root.display()),
        )
        .unwrap();
        let err_rebuild =
            dispatch("shaders:rebuild", json!({ "mode": "incremental" }), &ctx).unwrap_err();
        assert_eq!(err_rebuild.code, ErrorCode::ExternalGameFiles);
        let err_pso = dispatch(
            "shaders:clear_pso_cache",
            json!({ "include_collected": false }),
            &ctx,
        )
        .unwrap_err();
        assert_eq!(err_pso.code, ErrorCode::ExternalGameFiles);
    }

    #[test]
    fn rebuild_clean_full_restores_backup_on_failure_and_cleans_backup_on_success() {
        let (tmp, root, _game) = make_test_layout();
        // Put stale part file in cache\ (must be removed) alongside dstorage\ (must be preserved)
        std::fs::write(root.join("cache").join("001.pack"), b"stale-part").unwrap();

        let (tx, rx) = unbounded::<HostEvent>();
        let ctx = AppContext::new(
            LauncherPaths::new(root.clone(), None),
            EventEmitter::new(tx),
            false,
        );

        // 1. Mock script that fails mid-build -> must restore render.pack & render.pack.txt!
        #[cfg(windows)]
        let (fail_exe, fail_args) = {
            let fail_script = tmp.path().join("mock_fail.cmd");
            std::fs::write(
                &fail_script,
                "@echo off\r\n\
                 echo Looking for the graphics programs in your copy of the game...\r\n\
                 echo   512 programs found.\r\n\
                 echo   256 of 512 programs (50%%), about 1 minute left\r\n\
                 exit /b 1\r\n",
            )
            .unwrap();
            (
                PathBuf::from("cmd.exe"),
                vec!["/c".into(), fail_script.display().to_string()],
            )
        };
        #[cfg(not(windows))]
        let (fail_exe, fail_args) = {
            let fail_script = tmp.path().join("mock_fail.sh");
            std::fs::write(
                &fail_script,
                "#!/bin/sh\n\
                 echo 'Looking for the graphics programs in your copy of the game...'\n\
                 echo '  512 programs found.'\n\
                 echo '  256 of 512 programs (50%), about 1 minute left'\n\
                 exit 1\n",
            )
            .unwrap();
            (PathBuf::from("/bin/sh"), vec![fail_script.display().to_string()])
        };

        let err = rebuild_with_mock_command(
            json!({
                "mode": "clean_full",
                "threads": 4,
                "also_clear_pso_cache": true,
                "backup_existing_pack": true,
            }),
            &ctx,
            fail_exe,
            fail_args,
        )
        .unwrap_err();
        assert_eq!(err.code, ErrorCode::Io);

        // Original pack & manifest MUST be restored, lock MUST be Idle, dstorage MUST survive!
        assert_eq!(
            std::fs::read(root.join("bin").join("render.pack")).unwrap(),
            b"PACK_V1_DATA"
        );
        assert!(root.join("bin").join("render.pack.txt").is_file());
        assert!(!root.join("bin").join("render.pack.bak").exists());
        assert!(!root.join("cache").join("001.pack").exists());
        assert!(root.join("cache").join("dstorage").join("chunk0.bin").is_file());
        assert!(!root.join("cache").join("pipelines").join("pc").join("pipelines.bin").exists());
        assert_eq!(ctx.locks.snapshot().state, GameRunState::Idle);

        // 2. Mock script that writes a new render.pack and succeeds -> removes .bak!
        let pack_out = root.join("bin").join("render.pack");
        let txt_out = root.join("bin").join("render.pack.txt");
        #[cfg(windows)]
        let (ok_exe, ok_args) = {
            let ok_script = tmp.path().join("mock_ok.cmd");
            std::fs::write(
                &ok_script,
                format!(
                    "@echo off\r\n\
                     echo Looking for the graphics programs in your copy of the game...\r\n\
                     echo   512 programs found.\r\n\
                     echo   256 of 512 programs (50%%), about 1 minute left\r\n\
                     echo Putting the pack together...\r\n\
                     echo NEW_PACK_V2>\"{}\"\r\n\
                     echo programs deadbeef amd false nvidia true>\"{}\"\r\n\
                     echo Done: 512 PC programs in bin\\render.pack\r\n\
                     exit /b 0\r\n",
                    pack_out.display(),
                    txt_out.display()
                ),
            )
            .unwrap();
            (
                PathBuf::from("cmd.exe"),
                vec!["/c".into(), ok_script.display().to_string()],
            )
        };
        #[cfg(not(windows))]
        let (ok_exe, ok_args) = {
            let ok_script = tmp.path().join("mock_ok.sh");
            std::fs::write(
                &ok_script,
                format!(
                    "#!/bin/sh\n\
                     echo 'Looking for the graphics programs in your copy of the game...'\n\
                     echo '  512 programs found.'\n\
                     echo '  256 of 512 programs (50%), about 1 minute left'\n\
                     echo 'Putting the pack together...'\n\
                     echo NEW_PACK_V2 > \"{}\"\n\
                     echo 'programs deadbeef amd false nvidia true' > \"{}\"\n\
                     echo 'Done: 512 PC programs in bin/render.pack'\n\
                     exit 0\n",
                    pack_out.display(),
                    txt_out.display()
                ),
            )
            .unwrap();
            (PathBuf::from("/bin/sh"), vec![ok_script.display().to_string()])
        };

        let res = rebuild_with_mock_command(
            json!({
                "mode": "clean_full",
                "threads": 4,
                "also_clear_pso_cache": false,
                "backup_existing_pack": true,
            }),
            &ctx,
            ok_exe,
            ok_args,
        )
        .unwrap();
        assert_eq!(res["ok"], true);
        assert_eq!(res["cancelled"], false);
        assert_eq!(res["backup_removed"], true);
        assert!(!root.join("bin").join("render.pack.bak").exists());
        assert!(
            std::fs::read_to_string(&pack_out)
                .unwrap()
                .contains("NEW_PACK_V2")
        );
        assert_eq!(ctx.locks.snapshot().state, GameRunState::Idle);

        // Verify both `log_chunk` (source: "shaders") and `shader_progress` events were emitted.
        let mut saw_log = false;
        let mut saw_progress_done = false;
        while let Ok(ev) = rx.try_recv() {
            if let HostEvent::UiEvent { event, payload } = ev {
                if event == "log_chunk" && payload["source"] == "shaders" {
                    saw_log = true;
                }
                if event == "shader_progress" && payload["ok"] == true && payload["running"] == false
                {
                    saw_progress_done = true;
                }
            }
        }
        assert!(saw_log);
        assert!(saw_progress_done);
    }

    #[test]
    fn rebuild_cancel_terminates_child_restores_backup_and_clears_lock() {
        let (tmp, root, _game) = make_test_layout();
        let ctx = Arc::new(AppContext::new_for_test(root.clone()));

        // Mock long-running script so we can cancel mid-flight cleanly
        #[cfg(windows)]
        let (slow_exe, slow_args) = {
            let slow_script = tmp.path().join("mock_slow.cmd");
            std::fs::write(
                &slow_script,
                "@echo off\r\n\
                 echo Looking for the graphics programs in your copy of the game...\r\n\
                 echo   1024 programs found.\r\n\
                 ping -n 15 127.0.0.1 >nul\r\n\
                 exit /b 0\r\n",
            )
            .unwrap();
            (
                PathBuf::from("cmd.exe"),
                vec!["/c".into(), slow_script.display().to_string()],
            )
        };
        #[cfg(not(windows))]
        let (slow_exe, slow_args) = {
            let slow_script = tmp.path().join("mock_slow.sh");
            std::fs::write(
                &slow_script,
                "#!/bin/sh\n\
                 echo 'Looking for the graphics programs in your copy of the game...'\n\
                 echo '  1024 programs found.'\n\
                 sleep 15\n\
                 exit 0\n",
            )
            .unwrap();
            (PathBuf::from("/bin/sh"), vec![slow_script.display().to_string()])
        };

        let ctx_bg = Arc::clone(&ctx);
        let handle = std::thread::spawn(move || {
            rebuild_with_mock_command(
                json!({
                    "mode": "clean_full",
                    "threads": 2,
                    "also_clear_pso_cache": false,
                    "backup_existing_pack": true,
                }),
                &ctx_bg,
                slow_exe,
                slow_args,
            )
        });

        // Wait until the build enters `BuildingShaders`
        let deadline = Instant::now() + Duration::from_secs(5);
        while ctx.locks.snapshot().state != GameRunState::BuildingShaders
            && Instant::now() < deadline
        {
            std::thread::sleep(Duration::from_millis(25));
        }
        assert_eq!(ctx.locks.snapshot().state, GameRunState::BuildingShaders);

        // Cancel via public IPC command
        let cancel_res = dispatch("shaders:cancel", json!({}), &ctx).unwrap();
        assert_eq!(cancel_res["cancelled"], true);
        assert_eq!(cancel_res["was_running"], true);

        let rebuild_res = handle.join().unwrap().unwrap();
        assert_eq!(rebuild_res["cancelled"], true);
        assert_eq!(rebuild_res["backup_restored"], true);
        assert_eq!(
            std::fs::read(root.join("bin").join("render.pack")).unwrap(),
            b"PACK_V1_DATA"
        );
        assert!(!root.join("bin").join("render.pack.bak").exists());
        assert_eq!(ctx.locks.snapshot().state, GameRunState::Idle);
    }

    #[test]
    fn progress_parser_and_bounded_chunk_reader_handle_shadermaker_output() {
        let mut p = ShaderProgressParser::default();
        assert!(p.feed("Looking for the graphics programs in your copy of the game..."));
        assert_eq!(p.stage, "scanning");

        assert!(p.feed("  10240 programs found."));
        assert_eq!(p.total_parts, 40);

        assert!(p.feed("  10 of 40 parts are there from before."));
        assert_eq!(p.stage, "resuming");
        assert_eq!(p.completed_parts, 10);
        assert_eq!(p.total_parts, 40);
        assert_eq!(p.percent, 25);

        assert!(p.feed("  2560 of 7680 programs (33%), about 3 minutes left"));
        assert_eq!(p.stage, "compiling");
        assert_eq!(p.percent, 33);
        assert_eq!(p.completed_parts, 20);

        assert!(p.feed("Putting the pack together..."));
        assert_eq!(p.stage, "linking");
        assert!(p.percent >= 98);

        assert!(p.feed("Done: 10240 PC programs in bin\\render.pack"));
        assert_eq!(p.stage, "done");
        assert_eq!(p.percent, 100);
        assert_eq!(p.completed_parts, 40);

        // Bounded CR/LF chunk reader test with carry cap
        let (tx, rx) = crossbeam_channel::bounded::<String>(64);
        let input = format!(
            "  16 of 64 programs (25%)\r  32 of 64 programs (50%)\r\n{}\rDone: 64 PC programs",
            "z".repeat(MAX_SHADER_CARRY_BYTES + 64)
        );
        pump_shader_lines(Cursor::new(input.into_bytes()), tx);
        let lines: Vec<String> = rx.iter().collect();
        assert_eq!(lines[0], "16 of 64 programs (25%)");
        assert_eq!(lines[1], "32 of 64 programs (50%)");
        assert_eq!(lines[2].len(), MAX_SHADER_CARRY_BYTES);
        assert_eq!(lines[3].len(), 64);
        assert_eq!(lines[4], "Done: 64 PC programs");

        // CLI args builder parity
        let args = build_shadermaker_args(
            Path::new(r"H:\Game"),
            Path::new(r"H:\Port\bin\render.pack"),
            Path::new(r"H:\Port\cache"),
            8,
        );
        assert_eq!(
            args,
            vec![
                "make",
                r"H:\Game",
                r"H:\Port\bin\render.pack",
                "--cache",
                r"H:\Port\cache",
                "--threads",
                "8",
            ]
        );
    }
}
