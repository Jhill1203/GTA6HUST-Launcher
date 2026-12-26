use crate::core::backup;
use crate::core::ini_patch::{
    Eol, IniOp, IniPatchMode, format_root_txt, patch_ini_bytes, patch_luau_settings_table,
};
use crate::core::paths::canonical_or_normalized;
use crate::ipc::dispatch::AppContext;
use crate::ipc::protocol::{ApiError, ApiResult};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::File;
use std::io::Write;
#[cfg(windows)]
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
#[cfg(windows)]
use windows_sys::Win32::Storage::FileSystem::{
    MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
};

static TMP_NONCE: AtomicU64 = AtomicU64::new(1);

/// Global per-canonical-path mutex table so Graphics Studio, Controls Lab, and
/// Mod Manager NEVER race on shared config files (`settings.ini`, `DrivingOverhaul.ini`,
/// `Kerosene/settings.ini`, `WardrobeStudio.ini`, `ViceHook.ini`, `nofilter.luau`).
#[derive(Default)]
pub struct PathLocks {
    map: Mutex<HashMap<String, Arc<Mutex<()>>>>,
}

impl PathLocks {
    pub fn lock_for(&self, path: &Path) -> Arc<Mutex<()>> {
        let key = {
            let raw = canonical_or_normalized(path).to_string_lossy().into_owned();
            #[cfg(windows)]
            {
                raw.to_ascii_lowercase()
            }
            #[cfg(not(windows))]
            {
                raw
            }
        };
        let mut guard = self.map.lock().unwrap();
        Arc::clone(
            guard
                .entry(key)
                .or_insert_with(|| Arc::new(Mutex::new(()))),
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiveReloadPolicy {
    /// Strictly blocked (`423 LOCKED`) whenever `larp.exe` or `playing` lock is active.
    NeverWhileRunning,
    /// Blocked (`423 LOCKED`) by default while running; allowed ONLY when the caller
    /// explicitly sets `allow_live_reload = true`.
    RequiresOptIn,
}

#[derive(Debug, Clone)]
pub struct WritePolicy {
    pub live_reload: LiveReloadPolicy,
    pub allow_live_reload: bool,
    pub domain: &'static str,
    pub reason: String,
    pub create_backup: bool,
}

impl WritePolicy {
    pub fn strict(domain: &'static str, reason: impl Into<String>) -> Self {
        Self {
            live_reload: LiveReloadPolicy::NeverWhileRunning,
            allow_live_reload: false,
            domain,
            reason: reason.into(),
            create_backup: true,
        }
    }

    pub fn live_reloadable(
        domain: &'static str,
        reason: impl Into<String>,
        allow_live_reload: bool,
    ) -> Self {
        Self {
            live_reload: LiveReloadPolicy::RequiresOptIn,
            allow_live_reload,
            domain,
            reason: reason.into(),
            create_backup: true,
        }
    }

    pub fn internal_state(domain: &'static str, reason: impl Into<String>) -> Self {
        Self {
            live_reload: LiveReloadPolicy::RequiresOptIn,
            allow_live_reload: true,
            domain,
            reason: reason.into(),
            create_backup: false,
        }
    }
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct WriteOutcome {
    pub changed: bool,
    pub backup_id: Option<String>,
    pub sha256: String,
    pub bytes_written: usize,
}

pub fn sha256_bytes(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    let bytes = std::fs::read(path)?;
    Ok(sha256_bytes(&bytes))
}

/// Reads a log/text file stripping embedded `\x00` NUL bytes (verified 9,117 NUL bytes
/// in `bin/vise.log`) before lossy UTF-8 conversion.
pub fn read_text_sanitized(path: &Path) -> std::io::Result<String> {
    let raw = std::fs::read(path)?;
    Ok(sanitize_text_bytes(&raw))
}

pub fn sanitize_text_bytes(raw: &[u8]) -> String {
    if raw.contains(&0) {
        let cleaned: Vec<u8> = raw.iter().copied().filter(|&b| b != 0).collect();
        String::from_utf8_lossy(&cleaned).into_owned()
    } else {
        String::from_utf8_lossy(raw).into_owned()
    }
}

/// Atomic crash-safe write with per-path serialization, sandbox/game-dir validation,
/// `423 LOCKED` enforcement, compare-before-write no-op, automatic timestamped backup,
/// `sync_all`, and Win32 `MoveFileExW(REPLACE_EXISTING | WRITE_THROUGH)`.
pub fn atomic_write_bytes(
    ctx: &AppContext,
    target: &Path,
    new_bytes: &[u8],
    policy: &WritePolicy,
) -> ApiResult<WriteOutcome> {
    ctx.paths.assert_writable_launcher_target(target)?;

    if ctx.locks.is_game_running() {
        let permitted =
            policy.live_reload == LiveReloadPolicy::RequiresOptIn && policy.allow_live_reload;
        if !permitted {
            return Err(ApiError::locked(format!(
                "Cannot modify {} while the game is running",
                ctx.paths.rel_to_root(target)
            )));
        }
    }

    let path_mutex = ctx.path_locks.lock_for(target);
    let _guard = path_mutex.lock().unwrap();

    let new_hash = sha256_bytes(new_bytes);
    if let Ok(existing) = std::fs::read(target) {
        if existing == new_bytes {
            return Ok(WriteOutcome {
                changed: false,
                backup_id: None,
                sha256: new_hash,
                bytes_written: new_bytes.len(),
            });
        }
    }

    let backup_id = if policy.create_backup && target.is_file() {
        backup::snapshot_file(&ctx.paths, target, policy.domain, &policy.reason)?
    } else {
        None
    };

    atomic_replace_raw(target, new_bytes)?;

    Ok(WriteOutcome {
        changed: true,
        backup_id,
        sha256: new_hash,
        bytes_written: new_bytes.len(),
    })
}

/// Low-level atomic file replace using a sibling temp file + `sync_all` + Win32
/// `MoveFileExW(MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)`.
pub fn atomic_replace_raw(target: &Path, new_bytes: &[u8]) -> ApiResult<()> {
    let parent = target
        .parent()
        .ok_or_else(|| ApiError::validation(format!("Target has no parent dir: {}", target.display())))?;
    std::fs::create_dir_all(parent)?;

    let file_name = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file");
    let nonce = TMP_NONCE.fetch_add(1, Ordering::Relaxed);
    let tmp_path = parent.join(format!(
        "{file_name}.launcher.tmp.{}.{nonce}",
        std::process::id()
    ));

    let write_res = (|| -> std::io::Result<()> {
        let mut f = File::create(&tmp_path)?;
        f.write_all(new_bytes)?;
        f.flush()?;
        f.sync_all()?;
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(ApiError::io(format!(
            "Failed writing temp file {}: {err}",
            tmp_path.display()
        )));
    }

    if let Err(err) = move_file_replace_atomic(&tmp_path, target) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(ApiError::io(format!(
            "Atomic replace failed {} -> {}: {err}",
            tmp_path.display(),
            target.display()
        )));
    }

    Ok(())
}

#[cfg(windows)]
fn move_file_replace_atomic(src: &Path, dst: &Path) -> std::io::Result<()> {
    let src_w: Vec<u16> = src
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let dst_w: Vec<u16> = dst
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let ok = unsafe {
        MoveFileExW(
            src_w.as_ptr(),
            dst_w.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if ok == 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(not(windows))]
fn move_file_replace_atomic(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::rename(src, dst)?;
    #[cfg(target_os = "linux")]
    if let Some(parent) = dst.parent() {
        if let Ok(dir) = File::open(parent) {
            use std::os::unix::io::AsRawFd;
            unsafe {
                let _ = libc::fsync(dir.as_raw_fd());
            }
        }
    }
    Ok(())
}

/// Read-patch-write helper for INI files using the per-path mutex + lossless patcher +
/// automatic backup + atomic replace.
pub fn patch_ini_file(
    ctx: &AppContext,
    target: &Path,
    mode: IniPatchMode,
    ops: &[IniOp],
    default_eol: Eol,
    policy: &WritePolicy,
) -> ApiResult<WriteOutcome> {
    ctx.paths.assert_writable_launcher_target(target)?;
    if ctx.locks.is_game_running() {
        let permitted =
            policy.live_reload == LiveReloadPolicy::RequiresOptIn && policy.allow_live_reload;
        if !permitted {
            return Err(ApiError::locked(format!(
                "Cannot modify {} while the game is running",
                ctx.paths.rel_to_root(target)
            )));
        }
    }

    let path_mutex = ctx.path_locks.lock_for(target);
    let _guard = path_mutex.lock().unwrap();

    let original = if target.is_file() {
        std::fs::read(target)?
    } else {
        Vec::new()
    };
    let patched = patch_ini_bytes(&original, mode, ops, default_eol);
    let new_hash = sha256_bytes(&patched);

    if original == patched && target.is_file() {
        return Ok(WriteOutcome {
            changed: false,
            backup_id: None,
            sha256: new_hash,
            bytes_written: patched.len(),
        });
    }

    let backup_id = if policy.create_backup && target.is_file() {
        backup::snapshot_file(&ctx.paths, target, policy.domain, &policy.reason)?
    } else {
        None
    };

    atomic_replace_raw(target, &patched)?;

    Ok(WriteOutcome {
        changed: true,
        backup_id,
        sha256: new_hash,
        bytes_written: patched.len(),
    })
}

/// Surgical patch helper for `bin/scripts/nofilter.luau` `local SETTINGS = { ... }`.
pub fn patch_luau_settings_file(
    ctx: &AppContext,
    target: &Path,
    updates: &[(String, String)],
    policy: &WritePolicy,
) -> ApiResult<WriteOutcome> {
    ctx.paths.assert_writable_launcher_target(target)?;
    if ctx.locks.is_game_running() {
        let permitted =
            policy.live_reload == LiveReloadPolicy::RequiresOptIn && policy.allow_live_reload;
        if !permitted {
            return Err(ApiError::locked(format!(
                "Cannot modify {} while the game is running",
                ctx.paths.rel_to_root(target)
            )));
        }
    }

    let path_mutex = ctx.path_locks.lock_for(target);
    let _guard = path_mutex.lock().unwrap();

    let original = std::fs::read(target)?;
    let patched = patch_luau_settings_table(&original, updates)
        .map_err(ApiError::validation)?;
    let new_hash = sha256_bytes(&patched);

    if original == patched {
        return Ok(WriteOutcome {
            changed: false,
            backup_id: None,
            sha256: new_hash,
            bytes_written: patched.len(),
        });
    }

    let backup_id = if policy.create_backup && target.is_file() {
        backup::snapshot_file(&ctx.paths, target, policy.domain, &policy.reason)?
    } else {
        None
    };

    atomic_replace_raw(target, &patched)?;

    Ok(WriteOutcome {
        changed: true,
        backup_id,
        sha256: new_hash,
        bytes_written: patched.len(),
    })
}

/// Write a root `.txt` file (`game-dir.txt`, `console.txt`, `rays.txt`, `dlss-preset.txt`,
/// `rr-preset.txt`) with strict CRLF formatting.
pub fn write_root_txt(
    ctx: &AppContext,
    target: &Path,
    value: &str,
    policy: &WritePolicy,
) -> ApiResult<WriteOutcome> {
    let bytes = format_root_txt(value);
    atomic_write_bytes(ctx, target, &bytes, policy)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::paths::ConsoleTier;
    use crate::ipc::dispatch::AppContext;
    use tempfile::TempDir;

    #[test]
    fn atomic_write_respects_lock_and_creates_backup() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("port");
        let ctx = AppContext::new_for_test(root.clone());
        let ini_path = ctx.paths.settings_ini(ConsoleTier::SeriesX);
        std::fs::create_dir_all(ini_path.parent().unwrap()).unwrap();
        std::fs::write(&ini_path, b"[picture]\nframe_rate = 60\n").unwrap();

        // While game is running, strict write must return LOCKED
        ctx.locks.set_test_locked(true, true, false);
        let err = patch_ini_file(
            &ctx,
            &ini_path,
            IniPatchMode::FlatWithSectionHints,
            &[IniOp::set(Some("picture"), "frame_rate", "120")],
            Eol::Lf,
            &WritePolicy::strict("graphics", "update_fps"),
        )
        .unwrap_err();
        assert_eq!(err.code, crate::ipc::protocol::ErrorCode::Locked);

        // Once idle, write succeeds, updates in-place, and creates a backup
        ctx.locks.set_test_locked(false, false, false);
        let out = patch_ini_file(
            &ctx,
            &ini_path,
            IniPatchMode::FlatWithSectionHints,
            &[IniOp::set(Some("picture"), "frame_rate", "120")],
            Eol::Lf,
            &WritePolicy::strict("graphics", "update_fps"),
        )
        .unwrap();
        assert!(out.changed);
        assert!(out.backup_id.is_some());
        assert_eq!(
            std::fs::read_to_string(&ini_path).unwrap(),
            "[picture]\nframe_rate = 120\n"
        );

        // Identical write is a no-op with no second backup
        let noop = patch_ini_file(
            &ctx,
            &ini_path,
            IniPatchMode::FlatWithSectionHints,
            &[IniOp::set(Some("picture"), "frame_rate", "120")],
            Eol::Lf,
            &WritePolicy::strict("graphics", "update_fps"),
        )
        .unwrap();
        assert!(!noop.changed);
        assert!(noop.backup_id.is_none());
    }

    #[test]
    fn sanitize_strips_nul_bytes() {
        let raw = b"hello\x00\x00 world\x00\n";
        assert_eq!(sanitize_text_bytes(raw), "hello world\n");
    }
}
