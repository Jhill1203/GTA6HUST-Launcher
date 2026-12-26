use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    emit_git_rerun_hints();

    let git_sha = read_git_short_sha().unwrap_or_else(|| "unknown".to_string());
    let build_date = format_utc_date_now();
    let target = std::env::var("TARGET").unwrap_or_else(|_| "x86_64-pc-windows-msvc".to_string());

    println!("cargo:rustc-env=BUILD_GIT_SHA={git_sha}");
    println!("cargo:rustc-env=LAUNCHER_GIT_SHA={git_sha}");
    println!("cargo:rustc-env=BUILD_DATE_UTC={build_date}");
    println!("cargo:rustc-env=LAUNCHER_BUILD_DATE={build_date}");
    println!("cargo:rustc-env=LAUNCHER_TARGET_TRIPLE={target}");

    #[cfg(target_os = "windows")]
    {
        // Only compile Win32 COFF resources when the TARGET platform is also Windows
        // (prevents injecting Windows .res objects during Windows -> Linux cross-checks).
        if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
            let mut res = winresource::WindowsResource::new();
            if Path::new("assets/icon.ico").exists() {
                res.set_icon("assets/icon.ico");
            }
            res.set("ProductName", "Grand Theft Auto VI — Hustler Launcher");
            res.set(
                "FileDescription",
                "Grand Theft Auto VI Native PC Launcher, Config Studio & Mod Manager",
            );
            res.set("OriginalFilename", "GTA6HUST-Launcher.exe");
            res.set("LegalCopyright", "GTA6HUST Launcher");
            if let Err(err) = res.compile() {
                println!("cargo:warning=winresource compile skipped: {err}");
            }
        }
    }
}

fn emit_git_rerun_hints() {
    let git_path = Path::new(".git");
    let git_dir: Option<PathBuf> = if git_path.is_dir() {
        Some(git_path.to_path_buf())
    } else if git_path.is_file() {
        std::fs::read_to_string(git_path)
            .ok()
            .and_then(|s| s.trim().strip_prefix("gitdir:").map(|p| PathBuf::from(p.trim())))
    } else {
        None
    };

    if let Some(dir) = git_dir {
        let head = dir.join("HEAD");
        if head.is_file() {
            println!("cargo:rerun-if-changed={}", head.display());
            if let Ok(content) = std::fs::read_to_string(&head) {
                if let Some(ref_rel) = content.trim().strip_prefix("ref:") {
                    let ref_path = dir.join(ref_rel.trim());
                    if ref_path.is_file() {
                        println!("cargo:rerun-if-changed={}", ref_path.display());
                    }
                }
            }
        }
    }
}

fn read_git_short_sha() -> Option<String> {
    let out = Command::new("git")
        .args(["rev-parse", "--short=7", "HEAD"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let sha = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if sha.is_empty() { None } else { Some(sha) }
}

/// Converts `SystemTime::now()` to `YYYY-MM-DD` (UTC) via Howard Hinnant's civil-from-days algorithm.
fn format_utc_date_now() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let days = secs.div_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}")
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if m <= 2 { 1 } else { 0 };
    (year, m as u32, d as u32)
}
