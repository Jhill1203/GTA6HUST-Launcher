use crate::core::config_io::{WritePolicy, atomic_write_bytes, sha256_bytes};
use crate::core::paths::LauncherPaths;
use crate::ipc::dispatch::AppContext;
use crate::ipc::protocol::{ApiError, ApiResult};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Read;
use std::path::Path;
use std::sync::OnceLock;

pub const VMOD_SCHEMA: &str = "vise.vmod.v1";
pub const VMOD_MANIFEST_SCHEMA: &str = "vise.mods-manifest.v1";
pub const VFS_MAX_LOCAL_PATH_BYTES: usize = 250;
pub const MAX_VMOD_JSON_BYTES: usize = 1024 * 1024;
pub const MAX_VMOD_FILES: usize = 512;
pub const MAX_VMOD_ENTRY_BYTES: u64 = 128 * 1024 * 1024;
pub const MAX_VMOD_TOTAL_BYTES: u64 = 256 * 1024 * 1024;

const VMOD_FORBIDDEN_BASENAMES: &[&str] = &["xinput1_4.dll", "vicehook.dll", "vise_core.dll"];
const WINDOWS_ILLEGAL_CHARS: &[char] = &['?', '*', '"', '<', '>', '|'];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VmodMetadata {
    pub schema: String,
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub min_vise_version: String,
    #[serde(default)]
    pub depends: Vec<String>,
    pub files: BTreeMap<String, String>,
}

/// Exact per-mod record format stored inside `bin/.vise-mods-manifest.json`
/// (matching `bin/tools/vise-manage.py:9734`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VmodManifestRecord {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub min_vise_version: String,
    #[serde(default)]
    pub depends: Vec<String>,
    pub files: BTreeMap<String, String>,
}

impl From<&VmodMetadata> for VmodManifestRecord {
    fn from(m: &VmodMetadata) -> Self {
        Self {
            id: m.id.clone(),
            name: m.name.clone(),
            version: m.version.clone(),
            author: m.author.clone(),
            min_vise_version: m.min_vise_version.clone(),
            depends: m.depends.clone(),
            files: m.files.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VmodManifestFile {
    pub schema: String,
    pub mods: Vec<VmodManifestRecord>,
}

fn id_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[a-z0-9]+(?:-[a-z0-9]+)*$").unwrap())
}

fn version_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[0-9]{1,8}(?:\.[0-9]{1,8}){1,3}$").unwrap())
}

fn sha256_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[a-fA-F0-9]{64}$").unwrap())
}

pub fn is_windows_reserved_name(part: &str) -> bool {
    if part.ends_with('.') || part.ends_with(' ') {
        return true;
    }
    let stem = part
        .split('.')
        .next()
        .unwrap_or(part)
        .trim_end_matches(' ')
        .to_ascii_lowercase();
    matches!(
        stem.as_str(),
        "con"
            | "prn"
            | "aux"
            | "nul"
            | "com1"
            | "com2"
            | "com3"
            | "com4"
            | "com5"
            | "com6"
            | "com7"
            | "com8"
            | "com9"
            | "lpt1"
            | "lpt2"
            | "lpt3"
            | "lpt4"
            | "lpt5"
            | "lpt6"
            | "lpt7"
            | "lpt8"
            | "lpt9"
    )
}

/// Validates and normalizes an archive relative path (prevents Zip-Slip, drive letters,
/// NUL/control bytes, Windows illegal chars, and reserved device names).
pub fn normalize_archive_relpath(raw: &str) -> Option<String> {
    if raw.is_empty() || raw.contains('\0') {
        return None;
    }
    let slashed = raw.replace('\\', "/");
    if slashed.starts_with('/') {
        return None;
    }
    let bytes = slashed.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return None;
    }

    let mut parts = Vec::new();
    for part in slashed.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." || part.contains(':') {
            return None;
        }
        if part.chars().any(|c| (c as u32) < 0x20 || (c as u32) == 0x7F) {
            return None;
        }
        if part.chars().any(|c| WINDOWS_ILLEGAL_CHARS.contains(&c)) {
            return None;
        }
        if is_windows_reserved_name(part) {
            return None;
        }
        parts.push(part);
    }

    if parts.is_empty() {
        None
    } else {
        Some(parts.join("/"))
    }
}

/// Enforces `vise-manage.py:9191` `_vmod_payload_block_reason`.
pub fn vmod_payload_block_reason(rel: &str) -> Option<String> {
    if !rel.is_ascii() {
        return Some("path must be ASCII".to_string());
    }
    if rel.chars().any(|c| WINDOWS_ILLEGAL_CHARS.contains(&c)) {
        return Some("path contains characters Windows cannot store".to_string());
    }
    let parts: Vec<&str> = rel.split('/').collect();
    if parts.iter().any(|p| p.starts_with('.')) {
        return Some("hidden path segments are not mod payloads".to_string());
    }
    let low_base = parts.last().copied().unwrap_or("").to_ascii_lowercase();
    if VMOD_FORBIDDEN_BASENAMES.iter().any(|&b| b == low_base) {
        return Some(format!(
            "core file '{}' is not a valid mod payload",
            parts.last().copied().unwrap_or("")
        ));
    }
    if low_base.ends_with(".data")
        || parts.iter().any(|p| p.eq_ignore_ascii_case(".data"))
    {
        return Some("'.data' files are not mod payloads".to_string());
    }
    if rel.len() > VFS_MAX_LOCAL_PATH_BYTES {
        return Some(format!("path exceeds {VFS_MAX_LOCAL_PATH_BYTES} bytes"));
    }
    if parts[0] == "scripts" && parts.len() >= 2 {
        return None;
    }
    if parts[0] == "plugins" && parts.len() == 2 {
        return None;
    }
    if parts.len() >= 3 && parts[0] == "plugins" && parts[1] == "locales" {
        return None;
    }
    if parts.len() >= 3 && parts[0] == "mods" && parts[1] == "stream" {
        return None;
    }
    Some("path must stay under scripts/, plugins/, mods/stream/, or plugins/locales/".to_string())
}

pub fn parse_version_tuple(text: &str) -> Option<Vec<u64>> {
    if !version_regex().is_match(text) {
        return None;
    }
    text.split('.').map(|p| p.parse::<u64>().ok()).collect()
}

pub fn version_is_older(have: &str, need: &str) -> bool {
    let (Some(mut h), Some(mut n)) = (parse_version_tuple(have), parse_version_tuple(need)) else {
        return false;
    };
    let width = h.len().max(n.len());
    h.resize(width, 0);
    n.resize(width, 0);
    h < n
}

pub fn validate_vmod_metadata(meta: &VmodMetadata) -> ApiResult<()> {
    if meta.schema != VMOD_SCHEMA {
        return Err(ApiError::validation(format!(
            "vmod.json schema must be '{VMOD_SCHEMA}' (got '{}')",
            meta.schema
        )));
    }
    if meta.id.is_empty() || meta.id.len() > 64 || !id_regex().is_match(&meta.id) {
        return Err(ApiError::validation(
            "vmod.json 'id' must be 1..64 lowercase letters, digits, and single hyphens",
        ));
    }
    if meta.name.is_empty() || meta.name.trim() != meta.name || meta.name.len() > 120 {
        return Err(ApiError::validation(
            "vmod.json 'name' must be 1..120 chars without surrounding whitespace",
        ));
    }
    if meta.author.is_empty() || meta.author.trim() != meta.author || meta.author.len() > 120 {
        return Err(ApiError::validation(
            "vmod.json 'author' must be 1..120 chars without surrounding whitespace",
        ));
    }
    if !version_regex().is_match(&meta.version) {
        return Err(ApiError::validation(format!(
            "vmod.json 'version' must be dotted numeric (got '{}')",
            meta.version
        )));
    }
    if !version_regex().is_match(&meta.min_vise_version) {
        return Err(ApiError::validation(format!(
            "vmod.json 'min_vise_version' must be dotted numeric (got '{}')",
            meta.min_vise_version
        )));
    }
    if meta.depends.len() > 32 {
        return Err(ApiError::validation("vmod.json 'depends' exceeds 32 entries"));
    }
    let mut dep_seen = HashSet::new();
    for dep in &meta.depends {
        if dep == &meta.id {
            return Err(ApiError::validation(format!(
                "vmod.json mod '{}' cannot depend on itself",
                meta.id
            )));
        }
        if !id_regex().is_match(dep) || !dep_seen.insert(dep.as_str()) {
            return Err(ApiError::validation(format!(
                "Invalid or duplicate dependency '{dep}' in vmod.json"
            )));
        }
    }
    if meta.files.is_empty() {
        return Err(ApiError::validation("vmod.json 'files' must list at least one payload"));
    }

    let mut seen_lower = HashMap::new();
    let mut ordered_paths = Vec::with_capacity(meta.files.len());
    for (rel, digest) in &meta.files {
        let Some(norm) = normalize_archive_relpath(rel) else {
            return Err(ApiError::validation(format!("Unsafe payload path '{rel}' in vmod.json")));
        };
        if norm != *rel {
            return Err(ApiError::validation(format!(
                "Non-canonical payload path '{rel}' in vmod.json"
            )));
        }
        if let Some(reason) = vmod_payload_block_reason(rel) {
            return Err(ApiError::validation(format!("Refusing payload '{rel}': {reason}")));
        }
        if !sha256_regex().is_match(digest) {
            return Err(ApiError::validation(format!("Invalid SHA-256 for '{rel}' in vmod.json")));
        }
        let low = rel.to_ascii_lowercase();
        if let Some(prev) = seen_lower.insert(low, rel.clone()) {
            return Err(ApiError::validation(format!(
                "Case-colliding payload paths '{rel}' and '{prev}'"
            )));
        }
        ordered_paths.push(rel.as_str());
    }
    ordered_paths.sort();
    for (idx, rel) in ordered_paths.iter().enumerate() {
        let prefix = format!("{rel}/");
        for other in &ordered_paths[idx + 1..] {
            if !other.starts_with(&prefix) {
                break;
            }
            return Err(ApiError::validation(format!(
                "Payload path '{rel}' conflicts with nested '{other}'"
            )));
        }
    }
    Ok(())
}

/// Parses and validates a `.vmod` ZIP archive (matches `vise-manage.py:9516`).
pub fn parse_vmod_zip(path: &Path) -> ApiResult<(VmodMetadata, BTreeMap<String, Vec<u8>>)> {
    let file = std::fs::File::open(path)
        .map_err(|e| ApiError::io(format!("Cannot open .vmod archive {}: {e}", path.display())))?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|e| ApiError::validation(format!("Invalid .vmod ZIP archive: {e}")))?;

    if archive.len() > MAX_VMOD_FILES {
        return Err(ApiError::validation(format!(
            ".vmod exceeds maximum allowed file count ({MAX_VMOD_FILES})"
        )));
    }

    let mut payloads: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut seen_lower: HashMap<String, String> = HashMap::new();
    let mut metadata_bytes: Option<Vec<u8>> = None;
    let mut total_bytes: u64 = 0;

    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| ApiError::validation(format!("Failed reading .vmod entry: {e}")))?;
        let raw_name = entry
            .name()
            .map_err(|e| ApiError::validation(format!("Invalid .vmod entry name: {e}")))?
            .into_owned();
        if raw_name.contains('\0') {
            return Err(ApiError::validation("Unsafe .vmod entry containing NUL byte"));
        }
        if let Some(mode) = entry.unix_mode() {
            let file_type = mode & 0o170000;
            if file_type == 0o120000 {
                return Err(ApiError::validation(format!(
                    "Unsafe symlink entry in .vmod archive: '{raw_name}'"
                )));
            }
            if matches!(file_type, 0o010000 | 0o020000 | 0o060000 | 0o140000) {
                return Err(ApiError::validation(format!(
                    "Unsafe special file entry in .vmod archive: '{raw_name}'"
                )));
            }
        }
        if entry.encrypted() {
            return Err(ApiError::validation(format!(
                "Encrypted .vmod entry not supported: '{raw_name}'"
            )));
        }

        let slashed = raw_name.replace('\\', "/");
        if entry.is_dir() || slashed.ends_with('/') {
            let trimmed = slashed.trim_end_matches('/');
            if !trimmed.is_empty() && normalize_archive_relpath(trimmed).is_none() {
                return Err(ApiError::validation(format!(
                    "Unsafe directory entry in .vmod archive: '{raw_name}'"
                )));
            }
            continue;
        }

        let Some(rel) = normalize_archive_relpath(&raw_name) else {
            return Err(ApiError::validation(format!(
                "Unsafe path in .vmod archive: '{raw_name}'"
            )));
        };
        if rel != slashed {
            return Err(ApiError::validation(format!(
                "Non-canonical path in .vmod archive: '{raw_name}'"
            )));
        }
        let low = rel.to_ascii_lowercase();
        if let Some(prev) = seen_lower.insert(low, rel.clone()) {
            return Err(ApiError::validation(format!(
                "Duplicate or case-colliding .vmod entry '{rel}' vs '{prev}'"
            )));
        }

        if entry.size() > MAX_VMOD_ENTRY_BYTES {
            return Err(ApiError::validation(format!(
                ".vmod entry '{rel}' exceeds max entry size ({MAX_VMOD_ENTRY_BYTES} bytes)"
            )));
        }

        let remaining = MAX_VMOD_TOTAL_BYTES.saturating_sub(total_bytes);
        let limit = MAX_VMOD_ENTRY_BYTES.min(remaining);
        let mut data = Vec::new();
        let mut limited = (&mut entry).take(limit + 1);
        limited
            .read_to_end(&mut data)
            .map_err(|e| ApiError::io(format!("Failed decompressing '{rel}': {e}")))?;
        if (data.len() as u64) > limit {
            return Err(ApiError::validation(format!(
                ".vmod archive exceeds maximum uncompressed size ({MAX_VMOD_TOTAL_BYTES} bytes)"
            )));
        }
        total_bytes += data.len() as u64;

        if rel == "vmod.json" {
            if data.len() > MAX_VMOD_JSON_BYTES {
                return Err(ApiError::validation("vmod.json exceeds maximum size"));
            }
            metadata_bytes = Some(data);
        } else {
            if let Some(reason) = vmod_payload_block_reason(&rel) {
                return Err(ApiError::validation(format!(
                    "Refusing .vmod payload '{rel}': {reason}"
                )));
            }
            payloads.insert(rel, data);
        }
    }

    let raw_meta = metadata_bytes
        .ok_or_else(|| ApiError::validation(".vmod archive is missing top-level vmod.json"))?;
    if raw_meta.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return Err(ApiError::validation("vmod.json must be UTF-8 without a BOM"));
    }
    if payloads.is_empty() {
        return Err(ApiError::validation(".vmod archive contains no payload files"));
    }

    let mut meta: VmodMetadata = serde_json::from_slice(&raw_meta)
        .map_err(|e| ApiError::validation(format!("Invalid vmod.json: {e}")))?;
    // Normalize recorded digests to lowercase before checking agreement.
    meta.files = meta
        .files
        .into_iter()
        .map(|(k, v)| (k, v.to_ascii_lowercase()))
        .collect();
    validate_vmod_metadata(&meta)?;

    // Verify exact file-set and SHA-256 agreement between vmod.json and payloads.
    if meta.files.len() != payloads.len()
        || !meta.files.keys().all(|k| payloads.contains_key(k))
    {
        return Err(ApiError::validation(
            "vmod.json file list does not match archive payload entries",
        ));
    }
    for (rel, expected) in &meta.files {
        let actual = sha256_bytes(&payloads[rel]);
        if actual != *expected {
            return Err(ApiError::validation(format!(
                "SHA-256 mismatch in .vmod for '{rel}': expected {expected}, got {actual}"
            )));
        }
    }

    Ok((meta, payloads))
}

/// Checks `min_vise_version` against `bin/vise-bundle.json` if present.
pub fn enforce_min_vise_version(paths: &LauncherPaths, meta: &VmodMetadata) -> ApiResult<()> {
    let Ok(text) = std::fs::read_to_string(paths.bin_vise_bundle()) else {
        return Ok(());
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&text) else {
        return Ok(());
    };
    let Some(have) = val.get("version").and_then(|v| v.as_str()) else {
        return Ok(());
    };
    if version_is_older(have, &meta.min_vise_version) {
        return Err(ApiError::preflight(format!(
            "Mod '{}' requires VISE {} or newer (installed VISE is {have})",
            meta.id, meta.min_vise_version
        )));
    }
    Ok(())
}

/// Reads `bin/.vise-mods-manifest.json` (`vise.mods-manifest.v1`). Returns empty vec if absent.
pub fn read_vmod_manifest(paths: &LauncherPaths) -> ApiResult<Vec<VmodManifestRecord>> {
    let path = paths.bin_vise_mods_manifest();
    if !path.exists() {
        return Ok(Vec::new());
    }
    let bytes = std::fs::read(&path)?;
    let parsed: VmodManifestFile = serde_json::from_slice(&bytes)
        .map_err(|e| ApiError::io(format!("Invalid .vise-mods-manifest.json: {e}")))?;
    if parsed.schema != VMOD_MANIFEST_SCHEMA {
        return Err(ApiError::validation(format!(
            "Unexpected .vise-mods-manifest.json schema: {}",
            parsed.schema
        )));
    }
    Ok(parsed.mods)
}

/// Atomically writes `bin/.vise-mods-manifest.json`, or deletes it cleanly when empty
/// (matching `vise-manage.py:10063`).
pub fn write_vmod_manifest(
    ctx: &AppContext,
    records: &[VmodManifestRecord],
) -> ApiResult<()> {
    let path = ctx.paths.bin_vise_mods_manifest();
    ctx.paths.assert_writable_launcher_target(&path)?;
    if records.is_empty() {
        if path.is_file() {
            std::fs::remove_file(&path)?;
        }
        return Ok(());
    }
    let mut sorted = records.to_vec();
    sorted.sort_by(|a, b| a.id.cmp(&b.id));
    let file = VmodManifestFile {
        schema: VMOD_MANIFEST_SCHEMA.to_string(),
        mods: sorted,
    };
    let mut bytes =
        serde_json::to_vec_pretty(&file).map_err(|e| ApiError::internal(e.to_string()))?;
    bytes.push(b'\n');
    let policy = WritePolicy::strict("mods", "update_vise_mods_manifest");
    atomic_write_bytes(ctx, &path, &bytes, &policy)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_zip_slip_reserved_and_core_vmod_payloads() {
        assert_eq!(normalize_archive_relpath("../evil.dll"), None);
        assert_eq!(normalize_archive_relpath("C:/Windows/a.dll"), None);
        assert_eq!(normalize_archive_relpath("scripts/CON.luau"), None);
        assert_eq!(normalize_archive_relpath("scripts/ok.luau"), Some("scripts/ok.luau".into()));

        assert!(vmod_payload_block_reason("plugins/xinput1_4.dll").is_some());
        assert!(vmod_payload_block_reason("plugins/ViceHook.dll").is_some());
        assert!(vmod_payload_block_reason("scripts/.data/save.json").is_some());
        assert!(vmod_payload_block_reason("mods/custom.dll").is_some());
        assert!(vmod_payload_block_reason("mods/stream/adder.zdr").is_none());
        assert!(vmod_payload_block_reason("scripts/demo.luau").is_none());
        assert!(vmod_payload_block_reason("plugins/demo.asi").is_none());

        assert!(version_is_older("0.9.10", "1.0.0"));
        assert!(!version_is_older("0.9.10", "0.9.10"));
        assert!(!version_is_older("1.0.1", "0.9.10"));
    }
}
