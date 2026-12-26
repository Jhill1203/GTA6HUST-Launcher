use crate::core::http_client::{
    https_download_to_file, https_get_bytes, is_newer_semver, open_https_url_in_browser,
    validate_https_url,
};
use crate::core::prefs;
use crate::ipc::dispatch::AppContext;
use crate::ipc::protocol::{ApiError, ApiResult};
use chrono::Utc;
use pelite::pe64::Pe;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::{Mutex, OnceLock};

pub const LAUNCHER_GITHUB_REPO: &str = "Jhill1203/GTA6HUST-Launcher";
pub const LAUNCHER_LATEST_RELEASE_API: &str =
    "https://api.github.com/repos/Jhill1203/GTA6HUST-Launcher/releases/latest";
pub const LAUNCHER_RELEASES_WEB_URL: &str =
    "https://github.com/Jhill1203/GTA6HUST-Launcher/releases";
pub const MAX_LAUNCHER_EXE_BYTES: usize = 128 * 1024 * 1024;
pub const MIN_LAUNCHER_EXE_BYTES: u64 = 64 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BuildInfo {
    pub version: String,
    pub git_sha: String,
    pub build_date_utc: String,
    pub target_triple: String,
    pub repo: String,
    pub releases_url: String,
}

pub fn build_info() -> BuildInfo {
    BuildInfo {
        version: env!("CARGO_PKG_VERSION").to_string(),
        git_sha: env!("BUILD_GIT_SHA").to_string(),
        build_date_utc: env!("BUILD_DATE_UTC").to_string(),
        target_triple: env!("LAUNCHER_TARGET_TRIPLE").to_string(),
        repo: LAUNCHER_GITHUB_REPO.to_string(),
        releases_url: LAUNCHER_RELEASES_WEB_URL.to_string(),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LauncherUpdateCheck {
    pub skipped: bool,
    pub auto_update_enabled: bool,
    pub checked_at_utc: String,
    pub current_version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latest_tag: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub published_at: Option<String>,
    pub update_available: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub html_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub changelog: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asset_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub download_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asset_size: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_sha256: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

static LAST_UPDATE_CHECK: OnceLock<Mutex<Option<LauncherUpdateCheck>>> = OnceLock::new();

pub fn last_cached_check() -> Option<LauncherUpdateCheck> {
    LAST_UPDATE_CHECK
        .get_or_init(|| Mutex::new(None))
        .lock()
        .unwrap()
        .clone()
}

fn cache_check(result: &LauncherUpdateCheck) {
    *LAST_UPDATE_CHECK
        .get_or_init(|| Mutex::new(None))
        .lock()
        .unwrap() = Some(result.clone());
}

/// Strictly offline-gated GitHub Releases check.
/// Makes **ZERO** outbound network calls when `manual == false && !prefs.auto_update_enabled`.
pub fn check_launcher_update(ctx: &AppContext, manual: bool) -> ApiResult<LauncherUpdateCheck> {
    let p = prefs::load_prefs(&ctx.paths);
    let current = env!("CARGO_PKG_VERSION").to_string();

    if !manual && !p.auto_update_enabled {
        return Ok(LauncherUpdateCheck {
            skipped: true,
            auto_update_enabled: false,
            checked_at_utc: Utc::now().to_rfc3339(),
            current_version: current,
            latest_tag: None,
            release_name: None,
            published_at: None,
            update_available: false,
            html_url: Some(LAUNCHER_RELEASES_WEB_URL.to_string()),
            changelog: None,
            asset_name: None,
            download_url: None,
            asset_size: None,
            expected_sha256: None,
            error: None,
        });
    }

    let headers = [
        ("Accept", "application/vnd.github+json"),
        ("X-GitHub-Api-Version", "2022-11-28"),
    ];
    let resp = match https_get_bytes(LAUNCHER_LATEST_RELEASE_API, &headers, 1024 * 1024, 8_000) {
        Ok(r) => r,
        Err(e) => {
            let res = LauncherUpdateCheck {
                skipped: false,
                auto_update_enabled: p.auto_update_enabled,
                checked_at_utc: Utc::now().to_rfc3339(),
                current_version: current,
                latest_tag: None,
                release_name: None,
                published_at: None,
                update_available: false,
                html_url: Some(LAUNCHER_RELEASES_WEB_URL.to_string()),
                changelog: None,
                asset_name: None,
                download_url: None,
                asset_size: None,
                expected_sha256: None,
                error: Some(e.message),
            };
            cache_check(&res);
            return Ok(res);
        }
    };

    if resp.status == 404 {
        let res = LauncherUpdateCheck {
            skipped: false,
            auto_update_enabled: p.auto_update_enabled,
            checked_at_utc: Utc::now().to_rfc3339(),
            current_version: current,
            latest_tag: None,
            release_name: None,
            published_at: None,
            update_available: false,
            html_url: Some(LAUNCHER_RELEASES_WEB_URL.to_string()),
            changelog: None,
            asset_name: None,
            download_url: None,
            asset_size: None,
            expected_sha256: None,
            error: Some("No published GitHub releases found yet.".to_string()),
        };
        cache_check(&res);
        return Ok(res);
    }

    if !(200..300).contains(&resp.status) {
        let res = LauncherUpdateCheck {
            skipped: false,
            auto_update_enabled: p.auto_update_enabled,
            checked_at_utc: Utc::now().to_rfc3339(),
            current_version: current,
            latest_tag: None,
            release_name: None,
            published_at: None,
            update_available: false,
            html_url: Some(LAUNCHER_RELEASES_WEB_URL.to_string()),
            changelog: None,
            asset_name: None,
            download_url: None,
            asset_size: None,
            expected_sha256: None,
            error: Some(format!("GitHub API returned HTTP {}", resp.status)),
        };
        cache_check(&res);
        return Ok(res);
    }

    let parsed = parse_github_release_json(&resp.body, &current, p.auto_update_enabled)?;
    cache_check(&parsed);
    Ok(parsed)
}

pub fn parse_github_release_json(
    body: &[u8],
    current_version: &str,
    auto_update_enabled: bool,
) -> ApiResult<LauncherUpdateCheck> {
    let val: Value = serde_json::from_slice(body)
        .map_err(|e| ApiError::io(format!("Invalid GitHub release JSON: {e}")))?;

    let tag_name = val
        .get("tag_name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string());
    let release_name = val
        .get("name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string());
    let published_at = val
        .get("published_at")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let html_url = val
        .get("html_url")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .or_else(|| Some(LAUNCHER_RELEASES_WEB_URL.to_string()));
    let changelog = val
        .get("body")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let update_available = tag_name
        .as_deref()
        .is_some_and(|tag| is_newer_semver(current_version, tag));

    let (asset_name, download_url, asset_size, asset_digest) = select_exe_asset(&val);
    let expected_sha256 = asset_digest.or_else(|| {
        changelog
            .as_deref()
            .and_then(extract_sha256_from_release_notes)
    });

    Ok(LauncherUpdateCheck {
        skipped: false,
        auto_update_enabled,
        checked_at_utc: Utc::now().to_rfc3339(),
        current_version: current_version.to_string(),
        latest_tag: tag_name,
        release_name,
        published_at,
        update_available,
        html_url,
        changelog,
        asset_name,
        download_url,
        asset_size,
        expected_sha256,
        error: None,
    })
}

fn select_exe_asset(val: &Value) -> (Option<String>, Option<String>, Option<u64>, Option<String>) {
    let Some(assets) = val.get("assets").and_then(|v| v.as_array()) else {
        return (None, None, None, None);
    };

    // Prefer exact `GTA6HUST-Launcher.exe`, fallback to any portable `.exe` (skipping Setup installers).
    let chosen = assets
        .iter()
        .find(|a| {
            a.get("name")
                .and_then(|v| v.as_str())
                .is_some_and(|n| n.eq_ignore_ascii_case("GTA6HUST-Launcher.exe"))
        })
        .or_else(|| {
            assets.iter().find(|a| {
                a.get("name").and_then(|v| v.as_str()).is_some_and(|n| {
                    let low = n.to_ascii_lowercase();
                    low.ends_with(".exe") && !low.contains("setup") && !low.contains("installer")
                })
            })
        });

    let Some(asset) = chosen else {
        return (None, None, None, None);
    };

    let name = asset
        .get("name")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let url = asset
        .get("browser_download_url")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let size = asset.get("size").and_then(|v| v.as_u64());
    let digest = asset
        .get("digest")
        .and_then(|v| v.as_str())
        .and_then(|d| {
            let clean = d.trim().strip_prefix("sha256:").unwrap_or(d.trim());
            if is_valid_sha256_hex(clean) {
                Some(clean.to_ascii_lowercase())
            } else {
                None
            }
        });

    (name, url, size, digest)
}

pub fn is_valid_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn extract_sha256_from_release_notes(notes: &str) -> Option<String> {
    let re = Regex::new(r"(?i)\b([0-9a-f]{64})\b").ok()?;
    for line in notes.lines() {
        let low = line.to_ascii_lowercase();
        if low.contains("sha-256")
            || low.contains("sha256")
            || low.contains("gta6hust-launcher.exe")
        {
            if let Some(cap) = re.captures(line) {
                return Some(cap[1].to_ascii_lowercase());
            }
        }
    }
    None
}

/// Enforces strict HTTPS allowlist of official GitHub release hosts before downloading any binary.
pub fn validate_update_download_url(url: &str) -> ApiResult<()> {
    let parsed = validate_https_url(url)?;
    let host = parsed.host.to_ascii_lowercase();
    let allowed = host == "github.com"
        || host == "objects.githubusercontent.com"
        || host == "release-assets.githubusercontent.com"
        || host == "github-releases.githubusercontent.com";
    if !allowed {
        return Err(ApiError::validation(format!(
            "Refusing launcher binary download from untrusted host `{host}`"
        )));
    }
    if host == "github.com"
        && !parsed
            .path_and_query
            .to_ascii_lowercase()
            .starts_with("/jhill1203/gta6hust-launcher/releases/")
    {
        return Err(ApiError::validation(
            "GitHub download URL must point to Jhill1203/GTA6HUST-Launcher releases.",
        ));
    }
    Ok(())
}

/// Validates that `bytes` represent a valid 64-bit Windows PE executable (`MZ` + `PE\0\0` + `AMD64`).
pub fn validate_pe64_executable(bytes: &[u8]) -> ApiResult<()> {
    if bytes.len() < 256 || bytes[0] != b'M' || bytes[1] != b'Z' {
        return Err(ApiError::validation(
            "Downloaded update failed PE verification: missing MZ DOS header.",
        ));
    }
    let pe = pelite::pe64::PeFile::from_bytes(bytes).map_err(|e| {
        ApiError::validation(format!(
            "Downloaded update failed PE64 executable validation: {e}"
        ))
    })?;
    let machine = pe.file_header().Machine;
    if machine != 0x8664 {
        return Err(ApiError::validation(format!(
            "Downloaded update is not an x86_64 Windows binary (machine 0x{machine:04X})."
        )));
    }
    Ok(())
}

pub fn open_release_page(url_opt: Option<&str>) -> ApiResult<Value> {
    let target = url_opt
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(LAUNCHER_RELEASES_WEB_URL);
    let parsed = validate_https_url(target)?;
    if !parsed.host.eq_ignore_ascii_case("github.com") {
        return Err(ApiError::validation(
            "Release page URL must be on https://github.com/...",
        ));
    }
    open_https_url_in_browser(target)?;
    Ok(json!({ "opened": true, "url": target }))
}

/// Downloads, PE64-verifies, SHA-256-verifies, stages a clean self-replace helper,
/// and initiates clean launcher shutdown + relaunch.
pub fn apply_launcher_update(params: Value, ctx: &AppContext) -> ApiResult<Value> {
    if ctx.locks.is_game_running() {
        return Err(ApiError::locked(
            "Cannot apply a launcher update while Grand Theft Auto VI is running.",
        ));
    }

    let download_url = params
        .get("download_url")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ApiError::validation("Missing `download_url`"))?;
    validate_update_download_url(download_url)?;

    let raw_tag = params
        .get("tag")
        .and_then(|v| v.as_str())
        .unwrap_or("latest");
    let safe_tag: String = raw_tag
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        .take(32)
        .collect();
    let tag = if safe_tag.is_empty() {
        "latest".to_string()
    } else {
        safe_tag
    };

    let expected_sha256 = params
        .get("expected_sha256")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_ascii_lowercase());
    if let Some(ref exp) = expected_sha256 {
        if !is_valid_sha256_hex(exp) {
            return Err(ApiError::validation("Invalid `expected_sha256` format"));
        }
    }
    let expected_size = params.get("expected_size").and_then(|v| v.as_u64());

    let updates_dir = ctx.paths.updates_dir();
    ctx.paths.assert_writable_launcher_target(&updates_dir)?;
    std::fs::create_dir_all(&updates_dir)?;

    let staged_exe = updates_dir.join(format!("GTA6HUST-Launcher-{tag}.exe"));
    let (bytes_len, actual_sha) =
        https_download_to_file(download_url, &staged_exe, MAX_LAUNCHER_EXE_BYTES, 60_000)?;

    if bytes_len < MIN_LAUNCHER_EXE_BYTES {
        let _ = std::fs::remove_file(&staged_exe);
        return Err(ApiError::validation(format!(
            "Downloaded binary too small ({bytes_len} bytes); aborting update."
        )));
    }
    if let Some(exp_sz) = expected_size {
        if exp_sz > 0 && bytes_len != exp_sz {
            let _ = std::fs::remove_file(&staged_exe);
            return Err(ApiError::validation(format!(
                "Downloaded file size mismatch (expected {exp_sz}, got {bytes_len})."
            )));
        }
    }

    if let Some(ref exp_sha) = expected_sha256 {
        if !actual_sha.eq_ignore_ascii_case(exp_sha) {
            let _ = std::fs::remove_file(&staged_exe);
            return Err(ApiError::validation(format!(
                "SHA-256 verification failed! Expected {exp_sha}, got {actual_sha}. Staged binary deleted."
            )));
        }
    }

    let raw_bytes = std::fs::read(&staged_exe)?;
    #[cfg(windows)]
    if let Err(e) = validate_pe64_executable(&raw_bytes) {
        let _ = std::fs::remove_file(&staged_exe);
        return Err(e);
    }
    #[cfg(not(windows))]
    if raw_bytes.len() < 4 || &raw_bytes[..4] != b"\x7fELF" {
        let _ = std::fs::remove_file(&staged_exe);
        return Err(ApiError::validation(
            "Downloaded Linux update artifact is not a valid ELF binary.",
        ));
    }

    let current_exe = std::env::current_exe()
        .map_err(|e| ApiError::io(format!("Unable to resolve current executable path: {e}")))?;

    spawn_self_replace_and_relaunch(&updates_dir, &staged_exe, &current_exe, ctx.paths.root())?;

    // Request clean graceful shutdown so the helper can atomically swap and relaunch.
    ctx.emitter.request_force_close();

    Ok(json!({
        "applying": true,
        "staged_path": staged_exe.display().to_string(),
        "sha256": actual_sha,
        "sha256_verified": expected_sha256.is_some(),
        "bytes": bytes_len,
    }))
}

#[cfg(windows)]
pub fn spawn_self_replace_and_relaunch(
    updates_dir: &Path,
    staged_exe: &Path,
    current_exe: &Path,
    launcher_root: &Path,
) -> ApiResult<()> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let pid = std::process::id();
    let helper_cmd = updates_dir.join("apply-update.cmd");
    let backup_exe = current_exe.with_extension("exe.bak");

    let script = format!(
        "@echo off\r\n\
         setlocal\r\n\
         set \"TARGET_PID={pid}\"\r\n\
         set \"STAGED={staged}\"\r\n\
         set \"CURRENT={current}\"\r\n\
         set \"BACKUP={backup}\"\r\n\
         set \"ROOT_DIR={root}\"\r\n\
         for /L %%i in (1,1,40) do (\r\n\
           tasklist /FI \"PID eq %TARGET_PID%\" 2>nul | find \"%TARGET_PID%\" >nul\r\n\
           if errorlevel 1 goto :swap\r\n\
           ping -n 1 -w 500 127.0.0.1 >nul\r\n\
         )\r\n\
         :swap\r\n\
         for /L %%r in (1,1,6) do (\r\n\
           copy /Y \"%CURRENT%\" \"%BACKUP%\" >nul 2>&1\r\n\
           move /Y \"%STAGED%\" \"%CURRENT%\" >nul 2>&1\r\n\
           if not errorlevel 1 goto :launch\r\n\
           ping -n 1 -w 500 127.0.0.1 >nul\r\n\
         )\r\n\
         goto :cleanup\r\n\
         :launch\r\n\
         start \"\" \"%CURRENT%\" --root \"%ROOT_DIR%\"\r\n\
         :cleanup\r\n\
         (goto) 2>nul & del \"%~f0\"\r\n",
        staged = staged_exe.display(),
        current = current_exe.display(),
        backup = backup_exe.display(),
        root = launcher_root.display(),
    );

    std::fs::write(&helper_cmd, script.as_bytes())?;
    std::process::Command::new("cmd.exe")
        .args(["/c", &helper_cmd.display().to_string()])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| ApiError::io(format!("Failed to start self-update helper: {e}")))?;
    Ok(())
}

#[cfg(unix)]
pub fn spawn_self_replace_and_relaunch(
    _updates_dir: &Path,
    staged_exe: &Path,
    current_exe: &Path,
    launcher_root: &Path,
) -> ApiResult<()> {
    crate::core::linux_compat::linux_atomic_self_replace(staged_exe, current_exe)?;
    std::process::Command::new(current_exe)
        .arg("--root")
        .arg(launcher_root)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| ApiError::io(format!("Replaced binary but failed to relaunch: {e}")))?;
    Ok(())
}

#[cfg(all(not(windows), not(unix)))]
pub fn spawn_self_replace_and_relaunch(
    _updates_dir: &Path,
    _staged_exe: &Path,
    _current_exe: &Path,
    _launcher_root: &Path,
) -> ApiResult<()> {
    Err(ApiError::validation(
        "Automatic binary self-replace is unsupported on this OS; please open the GitHub Release page.",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn offline_gate_skips_auto_check_with_zero_network_when_disabled() {
        let tmp = TempDir::new().unwrap();
        let ctx = AppContext::new_for_test(tmp.path().to_path_buf());
        let res = check_launcher_update(&ctx, false).unwrap();
        assert!(res.skipped);
        assert!(!res.auto_update_enabled);
        assert!(!res.update_available);
    }

    #[test]
    fn github_release_parser_extracts_semver_asset_and_sha256() {
        let body = br####"{
            "tag_name": "v1.3.0",
            "name": "GTA6HUST Launcher v1.3.0",
            "published_at": "2026-12-27T00:00:00Z",
            "html_url": "https://github.com/Jhill1203/GTA6HUST-Launcher/releases/tag/v1.3.0",
            "body": "### Changes\n- New features\nSHA-256: 5914da76efe00bd7d363adb13e98de424e9bce75254310a2ea4c9bca9f3743fb",
            "assets": [
                {
                    "name": "GTA6HUST-Launcher-1.3.0-Setup.exe",
                    "browser_download_url": "https://github.com/Jhill1203/GTA6HUST-Launcher/releases/download/v1.3.0/GTA6HUST-Launcher-1.3.0-Setup.exe",
                    "size": 19000000
                },
                {
                    "name": "GTA6HUST-Launcher.exe",
                    "browser_download_url": "https://github.com/Jhill1203/GTA6HUST-Launcher/releases/download/v1.3.0/GTA6HUST-Launcher.exe",
                    "size": 17835008,
                    "digest": "sha256:5914da76efe00bd7d363adb13e98de424e9bce75254310a2ea4c9bca9f3743fb"
                }
            ]
        }"####;

        let parsed = parse_github_release_json(body, "1.2.0", true).unwrap();
        assert!(parsed.update_available);
        assert_eq!(parsed.latest_tag.as_deref(), Some("v1.3.0"));
        assert_eq!(parsed.asset_name.as_deref(), Some("GTA6HUST-Launcher.exe"));
        assert_eq!(
            parsed.expected_sha256.as_deref(),
            Some("5914da76efe00bd7d363adb13e98de424e9bce75254310a2ea4c9bca9f3743fb")
        );

        let same = parse_github_release_json(body, "1.3.0", true).unwrap();
        assert!(!same.update_available);
    }

    #[test]
    fn pe64_validation_and_download_url_allowlist_enforce_safety() {
        assert!(validate_pe64_executable(b"<html>not an exe</html>").is_err());
        assert!(validate_pe64_executable(b"MZshort").is_err());

        // Current test binary matches the host executable format (PE64 on Windows, ELF on Linux)
        let exe_bytes = std::fs::read(std::env::current_exe().unwrap()).unwrap();
        #[cfg(windows)]
        assert!(validate_pe64_executable(&exe_bytes).is_ok());
        #[cfg(not(windows))]
        assert!(exe_bytes.len() >= 4 && &exe_bytes[..4] == b"\x7fELF");

        assert!(validate_update_download_url(
            "https://github.com/Jhill1203/GTA6HUST-Launcher/releases/download/v1.3.0/GTA6HUST-Launcher.exe"
        )
        .is_ok());
        assert!(validate_update_download_url(
            "https://objects.githubusercontent.com/github-production-release-asset/foo"
        )
        .is_ok());
        assert!(validate_update_download_url("http://github.com/a/b").is_err());
        assert!(validate_update_download_url("https://evil.example.com/GTA6HUST-Launcher.exe").is_err());
    }

    #[test]
    fn apply_update_returns_locked_when_game_running() {
        let tmp = TempDir::new().unwrap();
        let ctx = AppContext::new_for_test(tmp.path().to_path_buf());
        ctx.locks.set_test_locked(true, true, false);
        let err = apply_launcher_update(
            json!({
                "download_url": "https://github.com/Jhill1203/GTA6HUST-Launcher/releases/download/v1.3.0/GTA6HUST-Launcher.exe",
                "tag": "v1.3.0"
            }),
            &ctx,
        )
        .unwrap_err();
        assert_eq!(err.code, crate::ipc::protocol::ErrorCode::Locked);
    }
}
