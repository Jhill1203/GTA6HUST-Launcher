use crate::core::config_io::{read_text_sanitized, sanitize_text_bytes, sha256_file};
use crate::core::ini_patch::parse_ini;
use crate::core::paths::LauncherPaths;
use crate::ipc::protocol::{ApiError, ApiResult};
use crate::services::mods::registry::{FileRoot, ModRecord};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// Hard memory ceiling per log file read by `LogCorpus::load` (2 MiB total:
/// preserves 256 KiB head for boot/mod-load headers + 1,792 KiB tail for recent errors/hitches).
const LOG_CORPUS_MAX_BYTES: u64 = 2 * 1024 * 1024;
const LOG_CORPUS_HEAD_BYTES: u64 = 256 * 1024;
const LOG_CORPUS_MAX_VISE_LINES: usize = 4_000;

/// Reads a log file with a strict byte ceiling (`max_bytes`) so multi-hour 50+ MiB session
/// logs never spike heap RAM during `mods:list` / `mods:get_details`.
/// For oversized logs, preserves both the boot header (`head_bytes`) and recent tail.
pub(crate) fn read_bounded_log_text(path: &Path, max_bytes: u64, head_bytes: u64) -> std::io::Result<String> {
    let mut file = File::open(path)?;
    let total_len = file.metadata()?.len();
    if total_len <= max_bytes {
        let mut raw = Vec::with_capacity(total_len as usize);
        file.read_to_end(&mut raw)?;
        return Ok(sanitize_text_bytes(&raw));
    }

    let head_len = head_bytes.min(max_bytes / 2) as usize;
    let tail_len = (max_bytes as usize).saturating_sub(head_len);
    let mut combined = Vec::with_capacity(head_len + tail_len + 1);

    let mut head_buf = vec![0u8; head_len];
    let n_head = file.read(&mut head_buf)?;
    combined.extend_from_slice(&head_buf[..n_head]);
    combined.push(b'\n');

    if tail_len > 0 {
        let seek_pos = total_len.saturating_sub(tail_len as u64);
        file.seek(SeekFrom::Start(seek_pos))?;
        let mut tail_buf = vec![0u8; tail_len];
        let n_tail = file.read(&mut tail_buf)?;
        // Drop potentially partial first line from tail seek
        let slice = &tail_buf[..n_tail];
        let start = slice
            .iter()
            .position(|&b| b == b'\n')
            .map(|i| i + 1)
            .unwrap_or(0);
        combined.extend_from_slice(&slice[start..]);
    }

    Ok(sanitize_text_bytes(&combined))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeStatusKind {
    Loaded,
    Disabled,
    Standby,
    Warning,
    Failed,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuntimeHealth {
    pub status: RuntimeStatusKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detected_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update_available: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log_source: Option<String>,
    #[serde(default)]
    pub last_log_lines: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub perf_hitch_us: Option<u64>,
}

impl Default for RuntimeHealth {
    fn default() -> Self {
        Self {
            status: RuntimeStatusKind::Unknown,
            summary: None,
            detected_version: None,
            update_available: None,
            log_source: None,
            last_log_lines: Vec::new(),
            perf_hitch_us: None,
        }
    }
}

/// Pre-parsed shared log corpus so evaluating health across 40+ mods reads `play.log` and
/// `vise.log` only ONCE per request.
pub struct LogCorpus {
    pub play_loaded_mods: HashSet<String>,
    pub play_failed_mods: HashMap<String, String>,
    pub play_no_mods_env: bool,
    pub vise_lines: Vec<String>,
    pub vise_version: Option<String>,
    pub vise_update_available: Option<String>,
    pub perf_hitches: HashMap<String, u64>,
}

impl LogCorpus {
    pub fn load(paths: &LauncherPaths) -> Self {
        let mut play_loaded_mods = HashSet::new();
        let mut play_failed_mods = HashMap::new();
        let mut play_no_mods_env = false;

        if let Ok(text) =
            read_bounded_log_text(&paths.play_log(), LOG_CORPUS_MAX_BYTES, LOG_CORPUS_HEAD_BYTES)
        {
            for line in text.lines() {
                if line.contains("mods: off (LARP_NO_MODS=1)") {
                    play_no_mods_env = true;
                }
                if line.contains("hustler_pc::mods:") {
                    if let Some(name) = extract_kv_token(line, "mod_name=") {
                        let key = name.to_ascii_lowercase();
                        if line.contains("mod loaded") {
                            play_loaded_mods.insert(key);
                        } else if line.contains("mod failed to load") {
                            play_failed_mods.insert(key, line.trim().to_string());
                        }
                    }
                }
            }
        }

        let mut vise_lines = Vec::new();
        let mut vise_version = None;
        let mut vise_update_available = None;
        let mut perf_hitches: HashMap<String, u64> = HashMap::new();

        if let Ok(text) = read_bounded_log_text(
            &paths.bin_vise_log(),
            LOG_CORPUS_MAX_BYTES,
            LOG_CORPUS_HEAD_BYTES,
        ) {
            for line in text.lines() {
                let t = line.trim();
                if t.is_empty() {
                    continue;
                }
                if let Some(idx) = t.find("vise_core bootstrap started; version=") {
                    let rest = &t[idx + "vise_core bootstrap started; version=".len()..];
                    let ver = rest.split(';').next().unwrap_or("").trim();
                    if !ver.is_empty() {
                        vise_version = Some(ver.to_string());
                    }
                }
                if let Some(idx) = t.find("update reminder: newer release ") {
                    let ver = t[idx + "update reminder: newer release ".len()..].trim();
                    if !ver.is_empty() {
                        vise_update_available = Some(ver.to_string());
                    }
                }
                if let Some(idx) = t.find("perf hitch: severe ") {
                    let rest = &t[idx + "perf hitch: severe ".len()..];
                    if let Some(top_idx) = rest.find(" top ") {
                        let after_top = &rest[top_idx + 5..];
                        let mut parts = after_top.split_whitespace();
                        if let (Some(mod_key), Some(us_str)) = (parts.next(), parts.next()) {
                            if let Some(us) =
                                us_str.strip_suffix("us").and_then(|s| s.parse::<u64>().ok())
                            {
                                let k = mod_key.to_ascii_lowercase();
                                perf_hitches
                                    .entry(k)
                                    .and_modify(|cur| *cur = (*cur).max(us))
                                    .or_insert(us);
                            }
                        }
                    }
                }
                if vise_lines.len() >= LOG_CORPUS_MAX_VISE_LINES {
                    // Keep first 32 boot lines intact while sliding recent lines
                    vise_lines.remove(32);
                }
                vise_lines.push(t.to_string());
            }
        }

        Self {
            play_loaded_mods,
            play_failed_mods,
            play_no_mods_env,
            vise_lines,
            vise_version,
            vise_update_available,
            perf_hitches,
        }
    }
}

fn extract_kv_token<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let idx = line.find(key)?;
    let rest = &line[idx + key.len()..];
    Some(rest.split_whitespace().next()?.trim_matches('"'))
}

pub fn evaluate_mod_health(
    mod_rec: &ModRecord,
    paths: &LauncherPaths,
    corpus: &LogCorpus,
    truekeys_active: bool,
) -> RuntimeHealth {
    if !mod_rec.enabled {
        return RuntimeHealth {
            status: RuntimeStatusKind::Disabled,
            summary: Some("Disabled".to_string()),
            ..Default::default()
        };
    }

    let mut health = RuntimeHealth::default();
    let id = mod_rec.id.as_str();

    // 1. VISE Core
    if id == "vise-core" {
        if let Some(ref ver) = corpus.vise_version {
            health.status = RuntimeStatusKind::Loaded;
            health.detected_version = Some(ver.clone());
            health.update_available = corpus.vise_update_available.clone();
            health.log_source = Some("bin/vise.log".to_string());
            health.summary = Some(match &health.update_available {
                Some(new_v) => format!("VISE {ver} active (update {new_v} available)"),
                None => format!("VISE {ver} active"),
            });
            health.last_log_lines = corpus.vise_lines.iter().take(6).cloned().collect();
        }
        return health;
    }

    // 2. Special TrueKeys status file
    if id == "truekeys" {
        if let Ok(text) = read_text_sanitized(&paths.bin_truekeys_status()) {
            let mut ver = None;
            let mut problems = 0u32;
            let mut lines = Vec::new();
            for l in text.lines() {
                let t = l.trim();
                if t.is_empty() || t.starts_with('#') {
                    continue;
                }
                lines.push(t.to_string());
                if let Some(v) = t.strip_prefix("version ") {
                    ver = Some(v.trim().to_string());
                } else if let Some(p) = t.strip_prefix("problems ") {
                    problems = p.trim().parse::<u32>().unwrap_or(0);
                }
            }
            health.detected_version = ver.clone();
            health.log_source = Some("bin/truekeys-status.txt".to_string());
            health.last_log_lines = lines;
            if problems > 0 {
                health.status = RuntimeStatusKind::Warning;
                health.summary = Some(format!("TrueKeys reported {problems} parse problem(s)"));
            } else if corpus.play_loaded_mods.contains("truekeys") || ver.is_some() {
                health.status = RuntimeStatusKind::Loaded;
                health.summary = Some(format!(
                    "TrueKeys {} active (0 problems)",
                    ver.as_deref().unwrap_or("")
                ));
            }
            return health;
        }
    }

    // 3. Special vise-mnk standby when TrueKeys is active
    if id == "vise-mnk" && truekeys_active {
        let mnk_ini = paths.bin_plugins_dir().join("vise-mnk.ini");
        if !mnk_ini.is_file() {
            health.status = RuntimeStatusKind::Standby;
            health.summary = Some("Standby (TrueKeys active)".to_string());
            return health;
        }
    }

    // 4. Hustler native `logs/play.log` check for any `bin/mods/*.{dll,asi}` entry points
    for ep in &mod_rec.entry_points {
        let low = ep.to_ascii_lowercase();
        if low.starts_with("mods/") {
            if let Some(stem) = Path::new(&low).file_stem().and_then(|s| s.to_str()) {
                if let Some(err_line) = corpus.play_failed_mods.get(stem) {
                    health.status = RuntimeStatusKind::Failed;
                    health.summary = Some("Failed to load in Hustler native loader".to_string());
                    health.log_source = Some("logs/play.log".to_string());
                    health.last_log_lines.push(err_line.clone());
                } else if corpus.play_loaded_mods.contains(stem) {
                    health.status = RuntimeStatusKind::Loaded;
                    health.summary = Some(format!("Loaded by Hustler ({stem})"));
                    health.log_source = Some("logs/play.log".to_string());
                } else if corpus.play_no_mods_env {
                    health.status = RuntimeStatusKind::Standby;
                    health.summary = Some("Skipped in last run (LARP_NO_MODS=1)".to_string());
                    health.log_source = Some("logs/play.log".to_string());
                }
            }
        }
    }

    // 5. Inspect per-mod dedicated log files
    for log_rel in &mod_rec.log_sources {
        let log_path = paths.root().join(log_rel.replace('/', std::path::MAIN_SEPARATOR_STR));
        let Ok(text) = read_text_sanitized(&log_path) else {
            continue;
        };
        let lines: Vec<String> = text
            .lines()
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
            .collect();
        if lines.is_empty() {
            continue;
        }

        if health.log_source.is_none() {
            health.log_source = Some(log_rel.clone());
        }
        let tail_start = lines.len().saturating_sub(6);
        health.last_log_lines = lines[tail_start..].to_vec();

        // Dedicated real-world parsers for known per-mod log patterns
        if id == "native-quit" {
            for line in lines.iter().rev() {
                if let Some(idx) = line.find("update available:") {
                    let rest = line[idx + "update available:".len()..].trim();
                    let new_ver = rest.split_whitespace().next().unwrap_or(rest);
                    health.update_available = Some(new_ver.to_string());
                    if let Some(inst_idx) = rest.find("installed:") {
                        let inst = rest[inst_idx + "installed:".len()..]
                            .trim()
                            .trim_end_matches(')')
                            .trim();
                        health.detected_version = Some(inst.to_string());
                    }
                    break;
                }
            }
            if lines.iter().any(|l| l.contains("init OK") || l.contains("registered Pause Menu")) {
                health.status = RuntimeStatusKind::Loaded;
                health.summary = Some(match &health.update_available {
                    Some(u) => format!("Active (update {u} available)"),
                    None => "Active in Pause Menu".to_string(),
                });
            }
        } else if id == "mandy-voice" {
            if let Some(first) = lines.iter().rev().find(|l| l.contains("mandy-voice ")) {
                if let Some(idx) = first.find("mandy-voice ") {
                    let ver = first[idx + "mandy-voice ".len()..]
                        .split_whitespace()
                        .next()
                        .unwrap_or("");
                    if !ver.is_empty() {
                        health.detected_version = Some(ver.to_string());
                    }
                }
            }
            if lines.iter().rev().take(15).any(|l| l.contains("redirect off") && l.contains("hook_files off")) {
                health.status = RuntimeStatusKind::Standby;
                health.summary = Some("Standby (redirect=off, hook_files=0 in mandy-voice.ini)".to_string());
            } else if health.status == RuntimeStatusKind::Unknown {
                health.status = RuntimeStatusKind::Loaded;
                health.summary = Some("Active".to_string());
            }
        } else if id == "bank-heist-mod" {
            if lines.iter().rev().take(10).any(|l| l.contains("hook active")) {
                health.status = RuntimeStatusKind::Loaded;
                health.summary = Some("Vault alarm hook active".to_string());
            } else if lines.iter().rev().take(5).any(|l| l.contains("could not hook")) {
                health.status = RuntimeStatusKind::Warning;
                health.summary = Some("Alarm guard hook failed in last run".to_string());
            }
        } else if health.status == RuntimeStatusKind::Unknown {
            health.status = RuntimeStatusKind::Loaded;
            health.summary = Some("Active (logged on last run)".to_string());
        }
    }

    // 6. Inspect `bin/vise.log` patterns for VISE plugins, scripts, and packages
    apply_vise_log_signals(mod_rec, corpus, &mut health);

    // 7. Attach perf hitch info if recorded in `vise.log`
    for key in perf_hitch_keys(mod_rec) {
        if let Some(&us) = corpus.perf_hitches.get(&key) {
            health.perf_hitch_us = Some(health.perf_hitch_us.unwrap_or(0).max(us));
        }
    }

    health
}

fn perf_hitch_keys(mod_rec: &ModRecord) -> Vec<String> {
    let mut keys = vec![mod_rec.id.to_ascii_lowercase()];
    if mod_rec.id == "mandys-relove" {
        keys.push("mandy-love".to_string());
    }
    for ep in &mod_rec.entry_points {
        if let Some(stem) = Path::new(ep).file_stem().and_then(|s| s.to_str()) {
            keys.push(stem.to_ascii_lowercase());
        }
    }
    keys
}

fn apply_vise_log_signals(mod_rec: &ModRecord, corpus: &LogCorpus, health: &mut RuntimeHealth) {
    if corpus.vise_lines.is_empty() {
        return;
    }

    let patterns: Vec<&str> = match mod_rec.id.as_str() {
        "auto-indicators" => vec!["AutoIndicators:"],
        "vise-textures" => vec!["[vise-textures]"],
        "vise-menu" => vec!["[vise-menu]"],
        "vise-luau" => vec!["vise-luau"],
        "kerosene" => vec!["[Kerosene]"],
        "driving-overhaul" => vec!["Driving Overhaul:"],
        "wardrobe-studio" => vec!["WardrobeStudio:"],
        "more-photos" => vec!["[MorePhotos]"],
        "vi-copblips" => vec!["VI-CopBlips:"],
        "native-quit" => vec!["NativeQuit:"],
        "immersive-lights" => vec!["ImmersiveLights:"],
        "bank-heist-mod" => vec!["[bhm]"],
        "vice-hustling" => vec!["drug_inv:", "drug_dealer:"],
        "helpme" => vec!["helpme:"],
        "karma-control" => vec!["[karma-adjust]"],
        "leonida-estates" => vec!["[leonida]"],
        "love-lock" => vec!["Love Lock |"],
        "phone-kit" => vec!["[phone-kit]"],
        "real-gun-names" => vec!["real gun names:"],
        "tallaloko-resort-membership" => vec!["[tallaloko-membership]"],
        "atm_mod" | "atm-mod" => vec!["ATM:", "atm-mod:"],
        "nofilter" => vec!["nofilter:"],
        _ => Vec::new(),
    };

    let matched: Vec<&String> = if !patterns.is_empty() {
        corpus
            .vise_lines
            .iter()
            .filter(|line| patterns.iter().any(|p| line.contains(p)))
            .collect()
    } else {
        // Generic match against entry-point stems in `vise.log`
        let stems: Vec<String> = mod_rec
            .entry_points
            .iter()
            .filter_map(|ep| Path::new(ep).file_stem().and_then(|s| s.to_str()))
            .filter(|s| s.len() >= 4)
            .map(|s| s.to_ascii_lowercase())
            .collect();
        if stems.is_empty() {
            Vec::new()
        } else {
            corpus
                .vise_lines
                .iter()
                .filter(|line| {
                    let low = line.to_ascii_lowercase();
                    stems.iter().any(|s| low.contains(s))
                })
                .collect()
        }
    };

    if matched.is_empty() {
        return;
    }

    if health.log_source.is_none() {
        health.log_source = Some("bin/vise.log".to_string());
    }
    if health.last_log_lines.is_empty() {
        let take_from = matched.len().saturating_sub(5);
        health.last_log_lines = matched[take_from..].iter().map(|s| (*s).clone()).collect();
    }

    // Specific known warning/standby signals verified in real `bin/vise.log`
    if mod_rec.id == "auto-indicators"
        && matched
            .iter()
            .any(|l| l.contains("turned off:") || l.contains("GPS manager unreadable"))
    {
        health.status = RuntimeStatusKind::Warning;
        health.summary = Some(
            "Turned off at runtime: GPS manager unreadable (different game build?)".to_string(),
        );
        return;
    }

    if mod_rec.id == "vise-textures"
        && matched
            .iter()
            .any(|l| l.contains("standby: no .dgtex texture files"))
    {
        health.status = RuntimeStatusKind::Standby;
        health.summary = Some("Standby (0 .dgtex files in mods/textures)".to_string());
        return;
    }

    // Version extraction helpers
    for line in &matched {
        if health.detected_version.is_none() {
            if let Some(v) = extract_inline_version(line) {
                health.detected_version = Some(v);
            }
        }
    }

    let has_error = matched.iter().any(|l| l.contains("[ERROR]"));
    let has_warn = matched
        .iter()
        .any(|l| l.contains("[WARN]") && !l.contains("game ui "));

    if has_error {
        health.status = RuntimeStatusKind::Failed;
        health.summary = Some("Reported [ERROR] in bin/vise.log".to_string());
    } else if has_warn && health.status != RuntimeStatusKind::Loaded {
        health.status = RuntimeStatusKind::Warning;
        health.summary = Some("Reported [WARN] in bin/vise.log".to_string());
    } else if health.status == RuntimeStatusKind::Unknown {
        health.status = RuntimeStatusKind::Loaded;
        health.summary = Some("Loaded in VISE runtime".to_string());
    }
}

fn extract_inline_version(line: &str) -> Option<String> {
    for marker in [
        "Bank Heist Mod v",
        "[Kerosene] v",
        "Wardrobe Studio ",
        "helpme: loaded, version ",
        "Love Lock | ",
        "[phone-kit] ",
        "[tallaloko-membership] v",
        "vise-textures ",
    ] {
        if let Some(idx) = line.find(marker) {
            let rest = &line[idx + marker.len()..];
            let tok = rest.split_whitespace().next()?;
            if tok.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                return Some(tok.trim_end_matches([',', ')']).to_string());
            }
        }
    }
    None
}

// ---------------------------------------------------------------------------
// VISE Core Integrity Doctor (read-only `.vise-install-manifest.json` checker)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IntegrityFileStatus {
    Ok,
    Disabled,
    ModifiedPreserved,
    ModifiedUnexpected,
    Missing,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ViseIntegrityEntry {
    pub rel_path: String,
    pub status: IntegrityFileStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actual_path: Option<String>,
    pub expected_sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actual_sha256: Option<String>,
    pub preserved_user_file: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ViseIntegrityReport {
    pub manifest_found: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bundle_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installed_at_utc: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vise_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update_available: Option<String>,
    pub total_files: usize,
    pub ok_count: usize,
    pub disabled_count: usize,
    pub modified_preserved_count: usize,
    pub modified_unexpected_count: usize,
    pub missing_count: usize,
    pub vise_ini_frame_gen_compat: String,
    pub vise_ini_max_scripts: u32,
    pub active_luau_scripts: usize,
    pub entries: Vec<ViseIntegrityEntry>,
}

/// Read-only verification of `bin/.vise-install-manifest.json` (156 files) + `bin/vise-bundle.json`
/// + `bin/vise.ini`. Never mutates disk.
pub fn check_vise_integrity(paths: &LauncherPaths) -> ApiResult<ViseIntegrityReport> {
    let manifest_path = paths.bin_vise_manifest();
    let corpus = LogCorpus::load(paths);

    // Read vise.ini values
    let (fg_compat, max_scripts) = if let Ok(bytes) = std::fs::read(paths.bin_vise_ini()) {
        let parsed = parse_ini(&bytes);
        let fg = parsed
            .get_sectioned("vise", "frame_gen_compat")
            .or_else(|| parsed.get_flat("frame_gen_compat"))
            .unwrap_or("auto")
            .to_string();
        let max_s = parsed
            .get_sectioned("luau", "max_scripts")
            .or_else(|| parsed.get_flat("max_scripts"))
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(64);
        (fg, max_s)
    } else {
        ("auto".to_string(), 64)
    };

    let active_luau_scripts = count_active_top_level_luau(paths);

    // Read vise-bundle.json preserved user files & version
    let mut vise_version = corpus.vise_version.clone();
    let mut preserved_patterns: Vec<String> = vec![
        "vise.ini".to_string(),
        "plugins/vise-menu-settings.json".to_string(),
        "plugins/vise-mnk.ini".to_string(),
        "plugins/locales/".to_string(),
    ];
    if let Ok(bundle_text) = std::fs::read_to_string(paths.bin_vise_bundle()) {
        if let Ok(bundle_val) = serde_json::from_str::<serde_json::Value>(&bundle_text) {
            if let Some(v) = bundle_val.get("version").and_then(|v| v.as_str()) {
                vise_version = Some(v.to_string());
            }
            if let Some(arr) = bundle_val
                .get("preserved_user_files")
                .and_then(|v| v.as_array())
            {
                preserved_patterns = arr
                    .iter()
                    .filter_map(|v| v.as_str().map(|s| s.to_string()))
                    .collect();
            }
        }
    }

    if !manifest_path.is_file() {
        return Ok(ViseIntegrityReport {
            manifest_found: false,
            bundle_name: None,
            installed_at_utc: None,
            vise_version,
            update_available: corpus.vise_update_available,
            total_files: 0,
            ok_count: 0,
            disabled_count: 0,
            modified_preserved_count: 0,
            modified_unexpected_count: 0,
            missing_count: 0,
            vise_ini_frame_gen_compat: fg_compat,
            vise_ini_max_scripts: max_scripts,
            active_luau_scripts,
            entries: Vec::new(),
        });
    }

    let raw = std::fs::read_to_string(&manifest_path)?;
    let trimmed = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
    let val: serde_json::Value = serde_json::from_str(trimmed)
        .map_err(|e| ApiError::io(format!("Invalid .vise-install-manifest.json: {e}")))?;

    let bundle_name = val
        .get("bundle_name")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let installed_at_utc = val
        .get("installed_at_utc")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let hashes = val
        .get("file_hashes")
        .and_then(|v| v.as_object())
        .ok_or_else(|| ApiError::validation(".vise-install-manifest.json missing file_hashes"))?;

    let mut entries = Vec::with_capacity(hashes.len());
    let mut ok_count = 0usize;
    let mut disabled_count = 0usize;
    let mut modified_preserved_count = 0usize;
    let mut modified_unexpected_count = 0usize;
    let mut missing_count = 0usize;

    let mut sorted_keys: Vec<&String> = hashes.keys().collect();
    sorted_keys.sort();

    for rel in sorted_keys {
        let expected = hashes[rel]
            .as_str()
            .unwrap_or("")
            .to_ascii_lowercase();
        let is_preserved = preserved_patterns.iter().any(|pat| {
            if pat.ends_with('/') {
                rel.to_ascii_lowercase().starts_with(&pat.to_ascii_lowercase())
            } else {
                rel.eq_ignore_ascii_case(pat)
            }
        });

        let active_path = paths.bin_dir().join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
        let relocated = resolve_vise_install_rel(paths, rel);

        if active_path.is_file() {
            let actual = sha256_file(&active_path).unwrap_or_default();
            let status = if actual == expected {
                ok_count += 1;
                IntegrityFileStatus::Ok
            } else if is_preserved {
                modified_preserved_count += 1;
                IntegrityFileStatus::ModifiedPreserved
            } else {
                modified_unexpected_count += 1;
                IntegrityFileStatus::ModifiedUnexpected
            };
            entries.push(ViseIntegrityEntry {
                rel_path: rel.clone(),
                status,
                actual_path: Some(format!("bin/{rel}")),
                expected_sha256: expected,
                actual_sha256: Some(actual),
                preserved_user_file: is_preserved,
            });
        } else if let Some((dis_rel, dis_abs)) = relocated {
            let actual = sha256_file(&dis_abs).unwrap_or_default();
            let status = if actual == expected {
                disabled_count += 1;
                IntegrityFileStatus::Disabled
            } else {
                modified_unexpected_count += 1;
                IntegrityFileStatus::ModifiedUnexpected
            };
            entries.push(ViseIntegrityEntry {
                rel_path: rel.clone(),
                status,
                actual_path: Some(format!("bin/{dis_rel}")),
                expected_sha256: expected,
                actual_sha256: Some(actual),
                preserved_user_file: is_preserved,
            });
        } else {
            missing_count += 1;
            entries.push(ViseIntegrityEntry {
                rel_path: rel.clone(),
                status: IntegrityFileStatus::Missing,
                actual_path: None,
                expected_sha256: expected,
                actual_sha256: None,
                preserved_user_file: is_preserved,
            });
        }
    }

    Ok(ViseIntegrityReport {
        manifest_found: true,
        bundle_name,
        installed_at_utc,
        vise_version,
        update_available: corpus.vise_update_available,
        total_files: entries.len(),
        ok_count,
        disabled_count,
        modified_preserved_count,
        modified_unexpected_count,
        missing_count,
        vise_ini_frame_gen_compat: fg_compat,
        vise_ini_max_scripts: max_scripts,
        active_luau_scripts,
        entries,
    })
}

/// Mirrors `bin/tools/vise-manage.py:2346` `_install_rel`: recognizes `xinput1_4.dll.off`
/// and `plugins/.disabled/<name>` / `scripts/.disabled/<name>`.
fn resolve_vise_install_rel(paths: &LauncherPaths, rel: &str) -> Option<(String, std::path::PathBuf)> {
    if rel.eq_ignore_ascii_case("xinput1_4.dll") && paths.bin_xinput_dll_off().is_file() {
        return Some(("xinput1_4.dll.off".to_string(), paths.bin_xinput_dll_off()));
    }
    let parts: Vec<&str> = rel.split('/').collect();
    if parts.len() == 2
        && matches!(parts[0].to_ascii_lowercase().as_str(), "plugins" | "scripts")
    {
        let dis_rel = format!("{}/.disabled/{}", parts[0], parts[1]);
        let dis_abs = paths.bin_dir().join(dis_rel.replace('/', std::path::MAIN_SEPARATOR_STR));
        if dis_abs.is_file() {
            return Some((dis_rel, dis_abs));
        }
    }
    None
}

pub fn count_active_top_level_luau(paths: &LauncherPaths) -> usize {
    let Ok(rd) = std::fs::read_dir(paths.bin_scripts_dir()) else {
        return 0;
    };
    rd.flatten()
        .filter(|e| {
            let p = e.path();
            p.is_file()
                && p.extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("luau"))
        })
        .count()
}

/// Helper to check whether `FileRoot::Bin` file is missing/modified on disk for `mods:get_details`.
pub fn inspect_owned_file_status(
    mod_id: &str,
    file: &crate::services::mods::registry::OwnedFile,
    paths: &LauncherPaths,
) -> serde_json::Value {
    let current = file.resolve_current_path(mod_id, paths);
    let exists = current.as_ref().is_some_and(|p| p.exists());
    let actual_size = current
        .as_ref()
        .and_then(|p| std::fs::metadata(p).ok())
        .map(|m| m.len())
        .unwrap_or(0);
    // Avoid hashing huge (>32 MiB) external RPF/DLL files unless an installed hash exists to verify against.
    let should_hash = exists
        && (file.sha256_installed.is_some() || actual_size <= 32 * 1024 * 1024)
        && file.root != FileRoot::Game;
    let actual_sha256 = if should_hash {
        current.as_ref().and_then(|p| sha256_file(p).ok())
    } else {
        None
    };
    let integrity = match (&exists, &file.sha256_installed, &actual_sha256) {
        (false, _, _) => "missing",
        (true, Some(exp), Some(act)) if exp.eq_ignore_ascii_case(act) => "clean",
        (true, Some(_), Some(_)) => "modified",
        (true, _, _) => "unverified",
    };
    serde_json::json!({
        "rel_path": file.rel_path,
        "display_path": file.display_rel_path(),
        "root": file.root,
        "role": file.role,
        "toggle_mode": file.toggle_mode,
        "preserve_on_uninstall": file.preserve_on_uninstall,
        "disabled_rel_path": file.disabled_rel_path,
        "exists": exists,
        "size_bytes": if exists { actual_size } else { file.size_bytes },
        "sha256_installed": file.sha256_installed,
        "sha256_actual": actual_sha256,
        "integrity": integrity,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn bounded_log_corpus_preserves_head_and_tail_on_oversized_logs() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("port");
        let paths = LauncherPaths::new(root, None);
        std::fs::create_dir_all(paths.bin_dir()).unwrap();
        std::fs::create_dir_all(paths.logs_dir()).unwrap();

        // Write a >2.5 MiB vise.log with boot header at the start and a perf hitch at the very end.
        let mut vise_bytes = Vec::with_capacity(2_700_000);
        vise_bytes.extend_from_slice(
            b"[INFO] vise_core bootstrap started; version=0.9.10; ok\r\n",
        );
        let pad_line = b"[DEBUG] filler diagnostic event line 0123456789abcdef0123456789abcdef\r\n";
        while vise_bytes.len() < 2_650_000 {
            vise_bytes.extend_from_slice(pad_line);
        }
        vise_bytes.extend_from_slice(
            b"[WARN] perf hitch: severe 24000us top kerosene 19500us\r\n",
        );
        std::fs::write(paths.bin_vise_log(), &vise_bytes).unwrap();

        let corpus = LogCorpus::load(&paths);
        assert_eq!(corpus.vise_version.as_deref(), Some("0.9.10"));
        assert_eq!(corpus.perf_hitches.get("kerosene").copied(), Some(19_500));
        assert!(corpus.vise_lines.len() <= LOG_CORPUS_MAX_VISE_LINES);
    }
}
