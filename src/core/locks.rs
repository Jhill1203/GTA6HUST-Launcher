use crate::core::paths::{ConsoleTier, LauncherPaths};
use crate::ipc::protocol::{ApiError, ApiResult, EventEmitter};
use serde::{Deserialize, Serialize};
use std::fs::{File, OpenOptions};
#[cfg(windows)]
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;
#[cfg(windows)]
use windows::Win32::Foundation::CloseHandle;
#[cfg(windows)]
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};

#[cfg(windows)]
const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;
#[cfg(windows)]
const ERROR_ACCESS_DENIED: i32 = 5;
#[cfg(windows)]
const ERROR_SHARING_VIOLATION: i32 = 32;

#[cfg(windows)]
const WATCHED_PROCESS_NAMES: &[&str] = &[
    "larp.exe",
    "phone-kit-host.exe",
    "shadermaker.exe",
    "hustler.exe",
    "vodka.exe",
    "victory.exe",
];

#[cfg(any(not(windows), test))]
const WATCHED_POSIX_PROCESS_NAMES: &[&str] = &[
    "larp",
    "larp.exe",
    "phone-kit-host",
    "phone-kit-host.exe",
    "shadermaker",
    "shadermaker.exe",
    "hustler",
    "hustler.exe",
    "vodka",
    "vodka.exe",
    "victory",
    "victory.exe",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GameRunState {
    Idle,
    Preflight,
    BuildingShaders,
    Running,
    Exited,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LockHolder {
    #[serde(rename = "self")]
    SelfLauncher,
    #[serde(rename = "external_play_cmd")]
    ExternalPlayCmd,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunningProcess {
    pub name: String,
    pub pid: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameStateSnapshot {
    pub state: GameRunState,
    pub pid: Option<u32>,
    pub console_tier: Option<ConsoleTier>,
    pub lock_holder: Option<LockHolder>,
    pub active_processes: Vec<RunningProcess>,
    pub playing_locked_x: bool,
    pub playing_locked_s: bool,
    pub last_exit_code: Option<i32>,
    pub truekeys_loaded_at_boot: bool,
    pub bindings_active_at_boot: bool,
}

impl Default for GameStateSnapshot {
    fn default() -> Self {
        Self {
            state: GameRunState::Idle,
            pid: None,
            console_tier: None,
            lock_holder: None,
            active_processes: Vec::new(),
            playing_locked_x: false,
            playing_locked_s: false,
            last_exit_code: None,
            truekeys_loaded_at_boot: false,
            bindings_active_at_boot: false,
        }
    }
}

impl GameStateSnapshot {
    pub fn is_locked(&self) -> bool {
        matches!(
            self.state,
            GameRunState::Preflight | GameRunState::BuildingShaders | GameRunState::Running
        ) || self.playing_locked_x
            || self.playing_locked_s
            || !self.active_processes.is_empty()
    }
}

#[derive(Debug, Clone)]
pub struct SelfManagedRun {
    pub state: GameRunState,
    pub pid: Option<u32>,
    pub console_tier: Option<ConsoleTier>,
    pub truekeys_loaded_at_boot: bool,
    pub bindings_active_at_boot: bool,
    /// Optional custom runner executable name (e.g. `vodka.exe`, custom `.exe`) tracked
    /// alongside `WATCHED_PROCESS_NAMES` (#35.3).
    pub watched_process_name: Option<String>,
}

/// Race-free lock probe (#21.3):
/// Checks `path.exists()` first, then probes exclusive lock ownership WITHOUT
/// `create(true)` or `truncate(true)`. Never creates or races `alone.rs:51`.
/// - Windows: `share_mode(0)` -> `ERROR_SHARING_VIOLATION` / `ERROR_ACCESS_DENIED` => live lock
/// - Linux: `flock(LOCK_EX | LOCK_NB)` -> `EWOULDBLOCK` / `EAGAIN` => live lock
/// - Stale 0-byte file left by a killed `PLAY.cmd` / crashed process => `false` (NOT running)
#[cfg(windows)]
pub fn probe_playing_lock(path: &Path) -> bool {
    if !path.exists() {
        return false;
    }
    match OpenOptions::new().write(true).share_mode(0).open(path) {
        Ok(_file) => false,
        Err(err) => matches!(
            err.raw_os_error(),
            Some(ERROR_SHARING_VIOLATION) | Some(ERROR_ACCESS_DENIED)
        ),
    }
}

#[cfg(not(windows))]
pub fn probe_playing_lock(path: &Path) -> bool {
    if !path.exists() {
        return false;
    }
    let Ok(file) = OpenOptions::new().read(true).write(true).open(path) else {
        return false;
    };
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::io::AsRawFd;
        let fd = file.as_raw_fd();
        let rc = unsafe { libc::flock(fd, libc::LOCK_EX | libc::LOCK_NB) };
        if rc != 0 {
            let err = std::io::Error::last_os_error();
            let raw = err.raw_os_error();
            return err.kind() == std::io::ErrorKind::WouldBlock
                || raw == Some(libc::EWOULDBLOCK)
                || raw == Some(libc::EAGAIN);
        }
        unsafe {
            let _ = libc::flock(fd, libc::LOCK_UN);
        }
        false
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = file;
        false
    }
}

/// Holds `THEIRS\playing` exclusively so concurrent launches are blocked and the lock file
/// is cleaned up automatically on drop / exit:
/// - Windows: `FILE_SHARE_NONE | FILE_FLAG_DELETE_ON_CLOSE` (exact `alone.rs:51` + `PLAY.cmd:310` parity)
/// - Linux: POSIX `flock(LOCK_EX | LOCK_NB)` + unlink on `Drop` (kernel auto-releases `flock` on crash)
pub struct GameLockGuard {
    _file: File,
    pub path: PathBuf,
}

#[cfg(not(windows))]
impl Drop for GameLockGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

impl GameLockGuard {
    #[cfg(windows)]
    pub fn acquire(path: PathBuf) -> ApiResult<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let file = OpenOptions::new()
            .create(true)
            .write(true)
            .share_mode(0)
            .custom_flags(FILE_FLAG_DELETE_ON_CLOSE)
            .open(&path)
            .map_err(|e| {
                if matches!(
                    e.raw_os_error(),
                    Some(ERROR_SHARING_VIOLATION) | Some(ERROR_ACCESS_DENIED)
                ) {
                    ApiError::locked(format!(
                        "Game already holds playing lock: {}",
                        path.display()
                    ))
                } else {
                    ApiError::io(format!("Failed to acquire playing lock {}: {e}", path.display()))
                }
            })?;
        Ok(Self { _file: file, path })
    }

    #[cfg(not(windows))]
    pub fn acquire(path: PathBuf) -> ApiResult<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .open(&path)
            .map_err(|e| {
                ApiError::io(format!(
                    "Failed to open playing lock {}: {e}",
                    path.display()
                ))
            })?;
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::io::AsRawFd;
            let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
            if rc != 0 {
                let err = std::io::Error::last_os_error();
                let raw = err.raw_os_error();
                if err.kind() == std::io::ErrorKind::WouldBlock
                    || raw == Some(libc::EWOULDBLOCK)
                    || raw == Some(libc::EAGAIN)
                {
                    return Err(ApiError::locked(format!(
                        "Game already holds playing lock: {}",
                        path.display()
                    )));
                }
                return Err(ApiError::io(format!(
                    "Failed to acquire POSIX flock on {}: {err}",
                    path.display()
                )));
            }
        }
        Ok(Self { _file: file, path })
    }
}

/// Process snapshot checking for active `larp.exe`, `phone-kit-host.exe`,
/// `shadermaker.exe`, `hustler.exe`, `vodka.exe`, `victory.exe` (and native Linux equivalents),
/// plus an optional custom runner executable name (#35.3).
pub fn detect_running_game_processes() -> Vec<RunningProcess> {
    detect_running_game_processes_with_extra(None)
}

#[cfg(windows)]
fn utf16_eq_ascii_ignore_case(wide: &[u16], target: &str) -> bool {
    if target.is_ascii() {
        let bytes = target.as_bytes();
        if wide.len() != bytes.len() {
            return false;
        }
        for (&w, &b) in wide.iter().zip(bytes.iter()) {
            if w > 0x7F || !(w as u8).eq_ignore_ascii_case(&b) {
                return false;
            }
        }
        true
    } else {
        String::from_utf16_lossy(wide).eq_ignore_ascii_case(target)
    }
}

#[cfg(windows)]
pub fn detect_running_game_processes_with_extra(extra_name: Option<&str>) -> Vec<RunningProcess> {
    let mut found = Vec::new();
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return found;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snapshot, &mut entry).is_ok() {
            loop {
                let len = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let wide = &entry.szExeFile[..len];
                let matched_default = WATCHED_PROCESS_NAMES
                    .iter()
                    .any(|w| utf16_eq_ascii_ignore_case(wide, w));
                let matched_extra = extra_name
                    .map(|e| utf16_eq_ascii_ignore_case(wide, e))
                    .unwrap_or(false);
                if matched_default || matched_extra {
                    found.push(RunningProcess {
                        name: String::from_utf16_lossy(wide),
                        pid: entry.th32ProcessID,
                    });
                }
                if Process32NextW(snapshot, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snapshot);
    }
    found
}

/// Pure `/proc/<pid>` matcher checking both `comm` and `cmdline` `argv[0]` basename
/// (handling Linux native binaries AND Wine/Proton Windows `.exe` paths like `Z:\...\larp.exe`).
#[cfg(any(not(windows), test))]
pub(crate) fn match_proc_entry(
    comm: &str,
    cmdline_bytes: &[u8],
    extra_name: Option<&str>,
) -> Option<String> {
    let mut candidates: Vec<&str> = Vec::new();
    let comm_trim = comm.trim();
    if !comm_trim.is_empty() {
        candidates.push(comm_trim);
    }
    let cmd_str = std::str::from_utf8(cmdline_bytes).unwrap_or("");
    for arg in cmd_str.split('\0').take(3) {
        let trimmed = arg.trim();
        if trimmed.is_empty() {
            continue;
        }
        let base = trimmed
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(trimmed)
            .trim();
        if !base.is_empty() {
            candidates.push(base);
        }
    }

    for cand in candidates {
        if let Some(matched) = WATCHED_POSIX_PROCESS_NAMES
            .iter()
            .find(|w| cand.eq_ignore_ascii_case(w))
        {
            return Some((*matched).to_string());
        }
        if let Some(extra) = extra_name.map(str::trim).filter(|s| !s.is_empty()) {
            let extra_no_ext = extra.strip_suffix(".exe").unwrap_or(extra);
            if cand.eq_ignore_ascii_case(extra) || cand.eq_ignore_ascii_case(extra_no_ext) {
                return Some(cand.to_string());
            }
        }
    }
    None
}

#[cfg(not(windows))]
pub fn detect_running_game_processes_with_extra(extra_name: Option<&str>) -> Vec<RunningProcess> {
    let mut found = Vec::new();
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return found;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(pid_str) = name.to_str() else {
            continue;
        };
        if !pid_str.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let Ok(pid) = pid_str.parse::<u32>() else {
            continue;
        };
        let proc_dir = entry.path();
        let comm = std::fs::read_to_string(proc_dir.join("comm")).unwrap_or_default();
        let cmdline = std::fs::read(proc_dir.join("cmdline")).unwrap_or_default();
        if let Some(matched_name) = match_proc_entry(&comm, &cmdline, extra_name) {
            found.push(RunningProcess {
                name: matched_name,
                pid,
            });
        }
    }
    found
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CrashRecoveryRecord {
    pub created_at_utc: String,
    pub xinput_swapped: bool,
    pub mode: String,
}

pub fn save_crash_recovery(paths: &LauncherPaths, rec: &CrashRecoveryRecord) -> ApiResult<()> {
    let path = paths.crash_recovery_json();
    paths.assert_writable_launcher_target(&path)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let bytes = serde_json::to_vec_pretty(rec).map_err(|e| ApiError::internal(e.to_string()))?;
    std::fs::write(&path, bytes)?;
    Ok(())
}

pub fn clear_crash_recovery(paths: &LauncherPaths) -> ApiResult<()> {
    let path = paths.crash_recovery_json();
    if path.exists() {
        std::fs::remove_file(&path)?;
    }
    Ok(())
}

/// On launcher startup, checks `.launcher/crash-recovery.json`: if a prior `full_vanilla`
/// launch crashed before restoring `bin/xinput1_4.dll.off -> bin/xinput1_4.dll`, restores it
/// automatically (only when no game process is running).
pub fn reconcile_crash_recovery(paths: &LauncherPaths) -> ApiResult<Option<String>> {
    let rec_path = paths.crash_recovery_json();
    if !rec_path.exists() {
        return Ok(None);
    }
    if !detect_running_game_processes().is_empty() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(&rec_path)?;
    let rec: CrashRecoveryRecord =
        serde_json::from_str(&text).map_err(|e| ApiError::io(format!("Invalid crash recovery file: {e}")))?;

    let mut message = None;
    if rec.xinput_swapped {
        let off = paths.bin_xinput_dll_off();
        let active = paths.bin_xinput_dll();
        if off.exists() && !active.exists() {
            std::fs::rename(&off, &active)?;
            message = Some(
                "Recovered VISE proxy bin/xinput1_4.dll after an interrupted Full Vanilla launch."
                    .to_string(),
            );
        }
    }
    let _ = std::fs::remove_file(&rec_path);
    Ok(message)
}

pub struct LockMonitor {
    paths: Arc<LauncherPaths>,
    state: Arc<RwLock<GameStateSnapshot>>,
    self_run: Arc<Mutex<Option<SelfManagedRun>>>,
    last_exit_code: Arc<Mutex<Option<i32>>>,
    stop_flag: Arc<AtomicBool>,
    simulated_lock_for_tests: Arc<AtomicBool>,
}

impl LockMonitor {
    pub fn new(paths: Arc<LauncherPaths>) -> Self {
        Self {
            paths,
            state: Arc::new(RwLock::new(GameStateSnapshot::default())),
            self_run: Arc::new(Mutex::new(None)),
            last_exit_code: Arc::new(Mutex::new(None)),
            stop_flag: Arc::new(AtomicBool::new(false)),
            simulated_lock_for_tests: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn snapshot(&self) -> GameStateSnapshot {
        self.state.read().unwrap().clone()
    }

    pub fn is_game_running(&self) -> bool {
        if self.simulated_lock_for_tests.load(Ordering::Relaxed) {
            return true;
        }
        self.state.read().unwrap().is_locked()
    }

    /// Used by unit tests to exercise `423 LOCKED` enforcement without spawning `larp.exe`.
    pub fn set_test_locked(&self, locked: bool, truekeys_loaded: bool, bindings_active: bool) {
        self.simulated_lock_for_tests
            .store(locked, Ordering::Relaxed);
        let mut guard = self.state.write().unwrap();
        if locked {
            guard.state = GameRunState::Running;
            guard.truekeys_loaded_at_boot = truekeys_loaded;
            guard.bindings_active_at_boot = bindings_active;
        } else {
            *guard = GameStateSnapshot::default();
        }
    }

    pub fn set_self_run(&self, run: SelfManagedRun, emitter: &EventEmitter) {
        *self.self_run.lock().unwrap() = Some(run);
        self.refresh_and_emit(emitter);
    }

    pub fn clear_self_run(&self, exit_code: Option<i32>, emitter: &EventEmitter) {
        *self.self_run.lock().unwrap() = None;
        *self.last_exit_code.lock().unwrap() = exit_code;
        self.refresh_and_emit(emitter);
    }

    pub fn refresh_now(&self) -> GameStateSnapshot {
        let next = self.compute_snapshot();
        *self.state.write().unwrap() = next.clone();
        next
    }

    pub fn refresh_and_emit(&self, emitter: &EventEmitter) -> GameStateSnapshot {
        let next = self.compute_snapshot();
        let mut guard = self.state.write().unwrap();
        let changed = *guard != next;
        *guard = next.clone();
        drop(guard);
        if changed {
            if let Ok(val) = serde_json::to_value(&next) {
                emitter.emit("game_state_changed", val);
            }
        }
        next
    }

    pub fn start_background_poll(self: &Arc<Self>, emitter: EventEmitter) {
        let monitor = Arc::clone(self);
        std::thread::Builder::new()
            .name("game-lock-monitor".to_string())
            .spawn(move || {
                while !monitor.stop_flag.load(Ordering::Relaxed) {
                    let snap = monitor.refresh_and_emit(&emitter);
                    // Adaptive interval (#60): 2000ms idle (<0.3% 1-core CPU), 500ms active;
                    // sleep in 100ms chunks so shutdown is instantaneous.
                    let ticks = if snap.is_locked() { 5 } else { 20 };
                    for _ in 0..ticks {
                        if monitor.stop_flag.load(Ordering::Relaxed) {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(100));
                    }
                }
            })
            .ok();
    }

    pub fn stop(&self) {
        self.stop_flag.store(true, Ordering::Relaxed);
    }

    fn compute_snapshot(&self) -> GameStateSnapshot {
        let locked_x = probe_playing_lock(&self.paths.playing_lock(ConsoleTier::SeriesX));
        let locked_s = probe_playing_lock(&self.paths.playing_lock(ConsoleTier::SeriesS));
        let self_run = self.self_run.lock().unwrap().clone();
        let extra_watch = self_run
            .as_ref()
            .and_then(|r| r.watched_process_name.as_deref());
        let procs = detect_running_game_processes_with_extra(extra_watch);
        let last_exit_code = *self.last_exit_code.lock().unwrap();

        if let Some(run) = self_run {
            let watched_name = run
                .watched_process_name
                .as_deref()
                .unwrap_or("larp.exe");
            return GameStateSnapshot {
                state: run.state,
                pid: run.pid.or_else(|| {
                    procs
                        .iter()
                        .find(|p| p.name.eq_ignore_ascii_case(watched_name))
                        .map(|p| p.pid)
                }),
                console_tier: run.console_tier,
                lock_holder: Some(LockHolder::SelfLauncher),
                active_processes: procs,
                playing_locked_x: locked_x,
                playing_locked_s: locked_s,
                last_exit_code,
                truekeys_loaded_at_boot: run.truekeys_loaded_at_boot,
                bindings_active_at_boot: run.bindings_active_at_boot,
            };
        }

        let has_shader = procs.iter().any(|p| {
            p.name.eq_ignore_ascii_case("shadermaker.exe")
                || p.name.eq_ignore_ascii_case("shadermaker")
        });
        let larp_pid = procs
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case("larp.exe") || p.name.eq_ignore_ascii_case("larp"))
            .map(|p| p.pid);

        if locked_x || locked_s || !procs.is_empty() {
            let state = if has_shader && larp_pid.is_none() {
                GameRunState::BuildingShaders
            } else {
                GameRunState::Running
            };
            // Infer external console tier if only one lock is held, else default to console.txt.
            let tier = match (locked_x, locked_s) {
                (true, false) => Some(ConsoleTier::SeriesX),
                (false, true) => Some(ConsoleTier::SeriesS),
                _ => Some(self.paths.read_console_tier()),
            };
            let tk_active = self.paths.bin_mods_dir().join("truekeys.dll").is_file();
            return GameStateSnapshot {
                state,
                pid: larp_pid.or_else(|| procs.first().map(|p| p.pid)),
                console_tier: tier,
                lock_holder: Some(LockHolder::ExternalPlayCmd),
                active_processes: procs,
                playing_locked_x: locked_x,
                playing_locked_s: locked_s,
                last_exit_code,
                truekeys_loaded_at_boot: tk_active,
                bindings_active_at_boot: !tk_active,
            };
        }

        let state = if last_exit_code.is_some() {
            GameRunState::Exited
        } else {
            GameRunState::Idle
        };

        GameStateSnapshot {
            state,
            pid: None,
            console_tier: None,
            lock_holder: None,
            active_processes: Vec::new(),
            playing_locked_x: false,
            playing_locked_s: false,
            last_exit_code,
            truekeys_loaded_at_boot: false,
            bindings_active_at_boot: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn stale_vs_live_playing_lock_and_delete_on_close() {
        let tmp = TempDir::new().unwrap();
        let lock_path = tmp.path().join("playing");

        // Absent -> not locked, must NOT create file!
        assert!(!probe_playing_lock(&lock_path));
        assert!(!lock_path.exists());

        // Stale 0-byte file left by killed PLAY.cmd -> NOT locked
        std::fs::write(&lock_path, b"").unwrap();
        assert!(!probe_playing_lock(&lock_path));
        assert!(lock_path.exists());
        std::fs::remove_file(&lock_path).unwrap();

        // Live GameLockGuard -> locked while held, kernel-deleted on drop!
        {
            let _guard = GameLockGuard::acquire(lock_path.clone()).unwrap();
            assert!(probe_playing_lock(&lock_path));
        }
        assert!(!lock_path.exists());
        assert!(!probe_playing_lock(&lock_path));
    }

    #[test]
    fn crash_recovery_restores_xinput_dll() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("port");
        let bin = root.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join("xinput1_4.dll.off"), b"vise-proxy").unwrap();

        let paths = LauncherPaths::new(root, None);
        save_crash_recovery(
            &paths,
            &CrashRecoveryRecord {
                created_at_utc: "2026-12-26T00:00:00Z".into(),
                xinput_swapped: true,
                mode: "full_vanilla".into(),
            },
        )
        .unwrap();

        let recovered = reconcile_crash_recovery(&paths).unwrap();
        assert!(recovered.is_some());
        assert!(paths.bin_xinput_dll().exists());
        assert!(!paths.bin_xinput_dll_off().exists());
        assert!(!paths.crash_recovery_json().exists());
    }

    #[test]
    fn linux_proc_matcher_handles_native_and_wine_proton_processes() {
        assert_eq!(
            match_proc_entry("larp\n", b"/opt/gta6hust/bin/larp\0", None).as_deref(),
            Some("larp")
        );
        assert_eq!(
            match_proc_entry(
                "wine64-preloade\n",
                b"Z:\\games\\GTA6HUST\\bin\\larp.exe\0--console\0series-s\0",
                None
            )
            .as_deref(),
            Some("larp.exe")
        );
        assert_eq!(
            match_proc_entry(
                "phone-kit-host.\n",
                b"C:\\GTA6HUST\\bin\\phone-kit-host.exe\0",
                None
            )
            .as_deref(),
            Some("phone-kit-host.exe")
        );
        assert_eq!(
            match_proc_entry(
                "custom-runner\n",
                b"/home/user/runners/myrunner.exe\0",
                Some("myrunner.exe")
            )
            .as_deref(),
            Some("myrunner.exe")
        );
        assert_eq!(match_proc_entry("firefox\n", b"/usr/bin/firefox\0", None), None);
    }
}
