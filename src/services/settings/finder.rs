use crate::core::paths::{canonical_or_normalized, normalize_path, path_starts_with_ci};
use crate::ipc::dispatch::AppContext;
use crate::ipc::protocol::{ApiError, ApiResult};
use crate::services::runners::discovery::has_forbidden_runner_segment;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub const MAX_SCAN_DEPTH: usize = 3;
pub const MAX_DIRS_VISITED: usize = 25_000;
pub const MAX_SCAN_DURATION_SECS: u64 = 8;

/// System & noisy directories always skipped during read-only local auto-discovery.
pub const SKIPPED_SYSTEM_DIRS: &[&str] = &[
    "windows",
    "$recycle.bin",
    "system volume information",
    "programdata",
    "perflogs",
    "recovery",
    "winsxs",
    "msocache",
    "node_modules",
    ".git",
    "temp",
    "tmp",
    "appdata",
    "backups",
    ".backup",
    ".disabled",
    "disabled-staging",
    "source",
    "target",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScanRootInfo {
    pub path: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drive: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameFolderCandidate {
    pub path: String,
    pub has_game_exe: bool,
    pub has_shaders_rpf: bool,
    pub has_cover_art: bool,
    pub valid: bool,
    pub is_current: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecutableCandidate {
    pub path: String,
    pub file_name: String,
    pub runner_hint: String,
    pub parent_dir: String,
    pub is_current_active: bool,
    pub is_current_override: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScanResult {
    pub scanned_roots: Vec<String>,
    pub game_candidates: Vec<GameFolderCandidate>,
    pub executable_candidates: Vec<ExecutableCandidate>,
    pub dirs_visited: usize,
    pub elapsed_ms: u64,
    pub truncated: bool,
}

/// Enumerates exact local fixed/removable drive roots & common game folders that the
/// permission-gated Auto-Finder will inspect read-only (`depth <= 3`).
/// Does NOT perform any deep scan — strictly builds the transparency list shown in the
/// User Permission Dialog BEFORE the user clicks "Allow Read-Only Scan".
#[cfg(windows)]
pub fn enumerate_local_scan_roots(launcher_root: &Path) -> Vec<ScanRootInfo> {
    use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
    use windows_core::PCWSTR;

    const DRIVE_REMOVABLE: u32 = 2;
    const DRIVE_FIXED: u32 = 3;

    let mut roots: Vec<ScanRootInfo> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    let mut push_root = |p: PathBuf, label: String, drive: Option<String>| {
        if !p.is_dir() {
            return;
        }
        let key = canonical_or_normalized(&p)
            .to_string_lossy()
            .to_ascii_lowercase();
        if seen.insert(key) {
            roots.push(ScanRootInfo {
                path: p.display().to_string(),
                label,
                drive,
            });
        }
    };

    // Always include launcher root & its immediate parent (e.g. sibling port/game folders)
    push_root(
        launcher_root.to_path_buf(),
        "Launcher Root".to_string(),
        None,
    );
    if let Some(parent) = launcher_root.parent() {
        push_root(
            parent.to_path_buf(),
            "Launcher Parent Folder".to_string(),
            None,
        );
    }

    let mask = unsafe { GetLogicalDrives() };
    for idx in 0..26u32 {
        if (mask & (1u32 << idx)) == 0 {
            continue;
        }
        let letter = (b'A' + idx as u8) as char;
        let drive_str = format!("{letter}:\\");
        let wide: Vec<u16> = drive_str.encode_utf16().chain(std::iter::once(0)).collect();
        let dtype = unsafe { GetDriveTypeW(PCWSTR(wide.as_ptr())) };
        if dtype != DRIVE_FIXED && dtype != DRIVE_REMOVABLE {
            continue;
        }

        let base = PathBuf::from(&drive_str);
        let drive_tag = Some(format!("{letter}:"));
        push_root(
            base.clone(),
            format!("Drive {letter}:\\ (top-level & common roots)"),
            drive_tag.clone(),
        );
        for sub in [
            "Games",
            "XboxGames",
            "Program Files",
            "Program Files (x86)",
            r"SteamLibrary\steamapps\common",
            r"Program Files (x86)\Steam\steamapps\common",
        ] {
            let sub_path = base.join(sub);
            if sub_path.is_dir() {
                push_root(
                    sub_path,
                    format!("{letter}:\\{sub}"),
                    drive_tag.clone(),
                );
            }
        }
    }

    roots
}

#[cfg(not(windows))]
pub fn enumerate_local_scan_roots(launcher_root: &Path) -> Vec<ScanRootInfo> {
    let mut roots = Vec::new();
    let mut seen = HashSet::new();
    let mut push = |p: PathBuf, label: String| {
        if p.is_dir() {
            let key = canonical_or_normalized(&p)
                .to_string_lossy()
                .to_ascii_lowercase();
            if seen.insert(key) {
                roots.push(ScanRootInfo {
                    path: p.display().to_string(),
                    label,
                    drive: None,
                });
            }
        }
    };
    push(launcher_root.to_path_buf(), "Launcher Root".to_string());
    for candidate in crate::core::linux_compat::enumerate_linux_game_scan_roots(launcher_root) {
        let label = candidate
            .file_name()
            .and_then(|n| n.to_str())
            .map(|n| format!("{n} ({})", candidate.display()))
            .unwrap_or_else(|| candidate.display().to_string());
        push(candidate, label);
    }
    roots
}

/// Performs a bounded, strictly read-only shallow scan (`depth <= 3`) across the approved roots.
/// Caller MUST enforce `permission_granted == true` before calling this function!
pub fn scan_roots_read_only(
    roots: &[PathBuf],
    current_game_dir: Option<&Path>,
    active_exe: Option<&Path>,
    current_override: Option<&Path>,
) -> ScanResult {
    let started = Instant::now();
    let max_dur = Duration::from_secs(MAX_SCAN_DURATION_SECS);
    let mut dirs_visited = 0usize;
    let mut truncated = false;

    let mut visited_dirs: HashSet<String> = HashSet::new();
    let mut seen_game_dirs: HashSet<String> = HashSet::new();
    let mut seen_exes: HashSet<String> = HashSet::new();

    let mut game_candidates: Vec<GameFolderCandidate> = Vec::new();
    let mut executable_candidates: Vec<ExecutableCandidate> = Vec::new();
    let mut scanned_roots: Vec<String> = Vec::new();

    let cur_game_norm = current_game_dir.map(canonical_or_normalized);
    let active_exe_norm = active_exe.map(canonical_or_normalized);
    let override_exe_norm = current_override.map(canonical_or_normalized);

    for root in roots {
        if !root.is_dir() {
            continue;
        }
        scanned_roots.push(root.display().to_string());

        // BFS queue `(dir_path, depth)`
        let mut queue: std::collections::VecDeque<(PathBuf, usize)> =
            std::collections::VecDeque::new();
        queue.push_back((root.clone(), 0));

        while let Some((dir, depth)) = queue.pop_front() {
            if dirs_visited >= MAX_DIRS_VISITED || started.elapsed() >= max_dur {
                truncated = true;
                break;
            }
            let dir_key = canonical_or_normalized(&dir)
                .to_string_lossy()
                .to_ascii_lowercase();
            if !visited_dirs.insert(dir_key) {
                continue;
            }
            dirs_visited += 1;

            // Check if `dir` itself is a GTA VI Game Folder
            let game_exe = dir.join("game_scarlett_master.exe");
            if game_exe.is_file() {
                let norm = canonical_or_normalized(&dir);
                let gkey = norm.to_string_lossy().to_ascii_lowercase();
                if seen_game_dirs.insert(gkey) {
                    let has_shaders = dir.join("shaders.rpf").is_file();
                    let has_cover = dir.join("xbs_splash.png").is_file()
                        || dir.join("xbs_logo_480.png").is_file();
                    let is_current = cur_game_norm
                        .as_ref()
                        .is_some_and(|c| c.to_string_lossy().eq_ignore_ascii_case(&norm.to_string_lossy()));
                    game_candidates.push(GameFolderCandidate {
                        path: dir.display().to_string(),
                        has_game_exe: true,
                        has_shaders_rpf: has_shaders,
                        has_cover_art: has_cover,
                        valid: has_shaders,
                        is_current,
                    });
                }
                // Don't descend inside a game data folder looking for PC runners
                continue;
            }

            // Check for known PC runner executables in `dir`
            for (exe_name, hint) in [
                ("larp.exe", "Hustler / LarpCity Runner"),
                ("vodka.exe", "VODKA Runner"),
                ("hustler.exe", "Hustler Core Executable"),
            ] {
                let candidate = dir.join(exe_name);
                if candidate.is_file() {
                    let norm = canonical_or_normalized(&candidate);
                    let ekey = norm.to_string_lossy().to_ascii_lowercase();
                    if seen_exes.insert(ekey) {
                        let is_current_active = active_exe_norm.as_ref().is_some_and(|a| {
                            a.to_string_lossy()
                                .eq_ignore_ascii_case(&norm.to_string_lossy())
                        });
                        let is_current_override = override_exe_norm.as_ref().is_some_and(|o| {
                            o.to_string_lossy()
                                .eq_ignore_ascii_case(&norm.to_string_lossy())
                        });
                        executable_candidates.push(ExecutableCandidate {
                            path: candidate.display().to_string(),
                            file_name: exe_name.to_string(),
                            runner_hint: hint.to_string(),
                            parent_dir: dir.display().to_string(),
                            is_current_active,
                            is_current_override,
                        });
                    }
                }
            }

            if depth >= MAX_SCAN_DEPTH {
                continue;
            }

            let Ok(rd) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in rd.flatten() {
                let path = entry.path();
                let Ok(meta) = std::fs::symlink_metadata(&path) else {
                    continue;
                };
                if !meta.file_type().is_dir() || is_reparse_or_symlink(&meta) {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                if should_skip_dir_name(&name) {
                    continue;
                }
                queue.push_back((path, depth + 1));
            }
        }

        if truncated {
            break;
        }
    }

    // Sort valid game folders & current match first
    game_candidates.sort_by(|a, b| {
        b.valid
            .cmp(&a.valid)
            .then_with(|| b.is_current.cmp(&a.is_current))
            .then_with(|| a.path.to_ascii_lowercase().cmp(&b.path.to_ascii_lowercase()))
    });

    // Sort larp.exe / vodka.exe ahead of hustler.exe
    executable_candidates.sort_by(|a, b| {
        runner_priority(&a.file_name)
            .cmp(&runner_priority(&b.file_name))
            .then_with(|| b.is_current_active.cmp(&a.is_current_active))
            .then_with(|| a.path.to_ascii_lowercase().cmp(&b.path.to_ascii_lowercase()))
    });

    ScanResult {
        scanned_roots,
        game_candidates,
        executable_candidates,
        dirs_visited,
        elapsed_ms: started.elapsed().as_millis() as u64,
        truncated,
    }
}

fn runner_priority(name: &str) -> u8 {
    match name.to_ascii_lowercase().as_str() {
        "larp.exe" => 0,
        "vodka.exe" => 1,
        "hustler.exe" => 2,
        _ => 3,
    }
}

fn should_skip_dir_name(lower_name: &str) -> bool {
    lower_name.starts_with('$')
        || SKIPPED_SYSTEM_DIRS.contains(&lower_name)
        || (lower_name.starts_with('.') && lower_name != ".launcher")
}

fn is_reparse_or_symlink(meta: &std::fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
            return true;
        }
    }
    false
}

/// Validates a user-selected custom PC runner executable override.
/// Rejects `game_scarlett_master.exe` (console binary, not a Windows PC runner),
/// paths inside `<game-dir>`, and forbidden backup/disabled directories.
pub fn validate_custom_executable_override(ctx: &AppContext, raw: &str) -> ApiResult<PathBuf> {
    let cleaned = raw.trim().trim_matches('"');
    if cleaned.is_empty() {
        return Err(ApiError::validation("Executable path cannot be empty."));
    }
    let path = normalize_path(&PathBuf::from(cleaned));
    if !path.is_file() {
        return Err(ApiError::validation(format!(
            "Executable file not found: {}",
            path.display()
        )));
    }

    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if file_name == "game_scarlett_master.exe" {
        return Err(ApiError::validation(
            "`game_scarlett_master.exe` is the Xbox console game binary, not a PC runner executable. Set its folder as Game Folder above and pick a PC runner (e.g. bin\\larp.exe or vodka.exe).",
        ));
    }

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if !matches!(ext.as_str(), "exe" | "cmd" | "bat" | "ps1") {
        return Err(ApiError::validation(format!(
            "Unsupported executable extension `.{ext}` (expected .exe, .cmd, .bat, or .ps1)."
        )));
    }

    ctx.paths.assert_not_inside_game_dir(&path)?;
    if let Some(game_dir) = ctx.paths.read_game_dir() {
        let gnorm = canonical_or_normalized(&game_dir);
        let pnorm = canonical_or_normalized(&path);
        if path_starts_with_ci(&pnorm, &gnorm) {
            return Err(ApiError::external_game_files(
                "Refusing executable override inside read-only game directory.",
            ));
        }
    }

    if has_forbidden_runner_segment(&path) {
        return Err(ApiError::validation(format!(
            "Refusing executable inside backups/.disabled directory: {}",
            path.display()
        )));
    }

    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn bounded_read_only_scan_finds_game_and_runners_and_skips_system_dirs() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path();

        // Valid game folder at depth 2
        let game = root.join("Games").join("Grand Theft Auto VI").join("game");
        std::fs::create_dir_all(&game).unwrap();
        std::fs::write(game.join("game_scarlett_master.exe"), b"xbox-xex").unwrap();
        std::fs::write(game.join("shaders.rpf"), b"rpf").unwrap();
        std::fs::write(game.join("xbs_splash.png"), b"png").unwrap();

        // Valid runners at depth 2
        let hustler_bin = root.join("GTA6HUST").join("bin");
        std::fs::create_dir_all(&hustler_bin).unwrap();
        std::fs::write(hustler_bin.join("larp.exe"), b"MZ").unwrap();

        let vodka = root.join("VODKA");
        std::fs::create_dir_all(&vodka).unwrap();
        std::fs::write(vodka.join("vodka.exe"), b"MZ").unwrap();

        // Skipped system/backup directories MUST NOT be scanned
        let fake_win = root.join("Windows").join("GTA6");
        std::fs::create_dir_all(&fake_win).unwrap();
        std::fs::write(fake_win.join("game_scarlett_master.exe"), b"skip").unwrap();

        let fake_bak = root.join("backups").join("old");
        std::fs::create_dir_all(&fake_bak).unwrap();
        std::fs::write(fake_bak.join("larp.exe"), b"skip").unwrap();

        // Too deep (depth 5 > MAX_SCAN_DEPTH=3) MUST NOT be reached
        let too_deep = root.join("a").join("b").join("c").join("d").join("e");
        std::fs::create_dir_all(&too_deep).unwrap();
        std::fs::write(too_deep.join("vodka.exe"), b"deep").unwrap();

        let res = scan_roots_read_only(&[root.to_path_buf()], Some(&game), None, None);
        assert_eq!(res.game_candidates.len(), 1);
        assert!(res.game_candidates[0].valid);
        assert!(res.game_candidates[0].has_cover_art);
        assert!(res.game_candidates[0].is_current);

        assert_eq!(res.executable_candidates.len(), 2);
        assert!(res
            .executable_candidates
            .iter()
            .any(|e| e.file_name == "larp.exe"));
        assert!(res
            .executable_candidates
            .iter()
            .any(|e| e.file_name == "vodka.exe"));
        assert!(!res
            .executable_candidates
            .iter()
            .any(|e| e.path.to_ascii_lowercase().contains("backups")));
    }

    #[test]
    fn custom_executable_override_rejects_console_binary_and_game_dir() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("port");
        let game = tmp.path().join("game");
        std::fs::create_dir_all(root.join("bin")).unwrap();
        std::fs::create_dir_all(&game).unwrap();
        std::fs::write(root.join("game-dir.txt"), format!("{}\r\n", game.display())).unwrap();
        std::fs::write(game.join("game_scarlett_master.exe"), b"xex").unwrap();
        std::fs::write(root.join("bin").join("larp.exe"), b"MZ").unwrap();

        let ctx = AppContext::new_for_test(root.clone());

        // Must reject console binary with helpful message
        let err = validate_custom_executable_override(
            &ctx,
            &game.join("game_scarlett_master.exe").display().to_string(),
        )
        .unwrap_err();
        assert_eq!(err.code, crate::ipc::protocol::ErrorCode::Validation);
        assert!(err.message.contains("Xbox console game binary"));

        // Must accept valid PC runner exe
        let ok = validate_custom_executable_override(
            &ctx,
            &root.join("bin").join("larp.exe").display().to_string(),
        )
        .unwrap();
        assert!(ok.ends_with("larp.exe"));
    }
}
