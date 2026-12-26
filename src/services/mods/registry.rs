use crate::core::config_io::{WritePolicy, atomic_write_bytes};
use crate::core::paths::LauncherPaths;
use crate::ipc::dispatch::AppContext;
use crate::ipc::protocol::{ApiError, ApiResult};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const REGISTRY_SCHEMA: &str = "gta6hust.mods_registry.v1";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModOrigin {
    ViseCore,
    VisePackage,
    Vmod,
    ExternalManifest,
    LauncherInstalled,
    Discovered,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LoaderKind {
    HustlerNative,
    VisePlugin,
    ViseLuau,
    VisePackage,
    ViseVfs,
    ViseTexture,
    MultiLayerBundle,
    ConfigOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileRoot {
    Bin,
    Root,
    Game,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileRole {
    Binary,
    Script,
    Lib,
    Config,
    Asset,
    Data,
    Log,
    Rpf,
    Gfx,
    Manifest,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToggleMode {
    /// Uses native `.disabled/` directory (`mods/.disabled`, `plugins/.disabled`,
    /// `scripts/.disabled`, or `packages/.disabled/<id>`).
    DotDisabled,
    /// Uses `.launcher/disabled-staging/<mod_id>/<rel_path>` (mandatory for
    /// recursive-scan directories like `mods/stream/` and `mods/textures/`).
    Quarantine,
    /// Stays in place when mod is toggled off (configs, `.data/`, asset folders, `<game>` files).
    Stay,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OwnedFile {
    /// Forward-slash path relative to `root` (`bin/`, port root, or `<game>`).
    pub rel_path: String,
    pub root: FileRoot,
    pub role: FileRole,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256_installed: Option<String>,
    #[serde(default)]
    pub size_bytes: u64,
    pub toggle_mode: ToggleMode,
    #[serde(default)]
    pub preserve_on_uninstall: bool,
    /// When currently disabled, stores the active location of the moved file:
    /// - For `DotDisabled`: bin-relative e.g. `plugins/.disabled/foo.asi` or `packages/.disabled/atm_mod/vise.mod.json`
    /// - For `Quarantine`: root-relative e.g. `.launcher/disabled-staging/<mod_id>/mods/stream/a.zdr`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disabled_rel_path: Option<String>,
}

impl OwnedFile {
    /// Resolves the canonical active path on disk (returns `None` for `Game` if `game-dir.txt` is unset).
    pub fn active_path(&self, paths: &LauncherPaths) -> Option<PathBuf> {
        let native_rel = self.rel_path.replace('/', std::path::MAIN_SEPARATOR_STR);
        match self.root {
            FileRoot::Bin => Some(paths.bin_dir().join(native_rel)),
            FileRoot::Root => Some(paths.root().join(native_rel)),
            FileRoot::Game => paths.read_game_dir().map(|g| g.join(native_rel)),
        }
    }

    /// Computes the canonical root-relative path string for display & manifest references.
    pub fn display_rel_path(&self) -> String {
        match self.root {
            FileRoot::Bin => format!("bin/{}", self.rel_path),
            FileRoot::Root => self.rel_path.clone(),
            FileRoot::Game => format!("<game>/{}", self.rel_path),
        }
    }

    /// Computes the standard disabled target path on disk for this file under `mod_id`.
    /// Returns `(absolute_path, stored_disabled_rel_path)`.
    pub fn compute_disabled_target(
        &self,
        mod_id: &str,
        paths: &LauncherPaths,
    ) -> Option<(PathBuf, String)> {
        if self.root != FileRoot::Bin {
            return None;
        }
        match self.toggle_mode {
            ToggleMode::Stay => None,
            ToggleMode::DotDisabled => {
                let parts: Vec<&str> = self.rel_path.split('/').collect();
                if parts.len() == 2
                    && matches!(
                        parts[0].to_ascii_lowercase().as_str(),
                        "mods" | "plugins" | "scripts"
                    )
                {
                    let rel = format!("{}/.disabled/{}", parts[0], parts[1]);
                    let abs = paths.bin_dir().join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
                    Some((abs, rel))
                } else if parts.len() >= 2 && parts[0].eq_ignore_ascii_case("packages") {
                    let rest = parts[1..].join("/");
                    let rel = format!("packages/.disabled/{rest}");
                    let abs = paths.bin_dir().join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
                    Some((abs, rel))
                } else {
                    // Fallback to quarantine if path is nested deeper than top-level dir.
                    let rel = format!(
                        ".launcher/disabled-staging/{}/{}",
                        sanitize_mod_id(mod_id),
                        self.rel_path
                    );
                    let abs = paths.root().join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
                    Some((abs, rel))
                }
            }
            ToggleMode::Quarantine => {
                let rel = format!(
                    ".launcher/disabled-staging/{}/{}",
                    sanitize_mod_id(mod_id),
                    self.rel_path
                );
                let abs = paths.root().join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
                Some((abs, rel))
            }
        }
    }

    /// Resolves where the file currently lives on disk (active OR disabled path).
    pub fn resolve_current_path(&self, mod_id: &str, paths: &LauncherPaths) -> Option<PathBuf> {
        if let Some(ref dis_rel) = self.disabled_rel_path {
            let p = if dis_rel.starts_with(".launcher/") {
                paths.root().join(dis_rel.replace('/', std::path::MAIN_SEPARATOR_STR))
            } else {
                paths.bin_dir().join(dis_rel.replace('/', std::path::MAIN_SEPARATOR_STR))
            };
            if p.exists() {
                return Some(p);
            }
        }
        if let Some(active) = self.active_path(paths) {
            if active.exists() {
                return Some(active);
            }
        }
        if let Some((dis, _)) = self.compute_disabled_target(mod_id, paths) {
            if dis.exists() {
                return Some(dis);
            }
        }
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModConfigFormat {
    Ini,
    KvTxt,
    LuauSettings,
    Json,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModConfigRef {
    /// Root-relative forward-slash path (e.g. `bin/plugins/DrivingOverhaul.ini`).
    pub path: String,
    pub label: String,
    pub format: ModConfigFormat,
    pub hot_reload: bool,
    pub has_hotkeys: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ModUpdateSource {
    /// GitHub Releases API (`owner/repo`).
    GithubRelease {
        repo: String,
        #[serde(default)]
        include_prereleases: bool,
    },
    /// Forgejo / Gitea Releases API (`api_base` e.g. `https://git.gtahub.st`, `repo` e.g. `seven/homestead`).
    GiteaRelease {
        api_base: String,
        repo: String,
        #[serde(default)]
        include_prereleases: bool,
    },
    /// Custom HTTPS JSON manifest endpoint returning `{ "version": "...", "url": "...", "notes": "..." }`.
    JsonManifest { url: String },
    /// Explicitly disable online update checks for this single mod even when global checks are ON.
    Disabled,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ModSource {
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archive_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_manifest_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_backup_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModRecord {
    pub id: String,
    pub display_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub origin: ModOrigin,
    pub loader_kind: LoaderKind,
    pub enabled: bool,
    pub protected: bool,
    #[serde(default)]
    pub has_external_game_files: bool,
    #[serde(default)]
    pub entry_points: Vec<String>,
    #[serde(default)]
    pub owned_files: Vec<OwnedFile>,
    #[serde(default)]
    pub config_files: Vec<ModConfigRef>,
    #[serde(default)]
    pub log_sources: Vec<String>,
    #[serde(default)]
    pub dependencies: Vec<String>,
    #[serde(default)]
    pub conflicts: Vec<String>,
    pub installed_at_utc: String,
    pub updated_at_utc: String,
    pub source: ModSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update_source: Option<ModUpdateSource>,
    #[serde(default)]
    pub notes: Vec<String>,
}

impl ModRecord {
    pub fn has_stream_files(&self) -> bool {
        self.owned_files.iter().any(|f| {
            f.root == FileRoot::Bin
                && f.rel_path.to_ascii_lowercase().starts_with("mods/stream/")
        })
    }

    pub fn has_texture_files(&self) -> bool {
        self.owned_files.iter().any(|f| {
            f.root == FileRoot::Bin
                && f.rel_path.to_ascii_lowercase().starts_with("mods/textures/")
                && f.rel_path.to_ascii_lowercase().ends_with(".dgtex")
        })
    }

    pub fn has_luau_scripts(&self) -> bool {
        self.owned_files.iter().any(|f| {
            f.root == FileRoot::Bin
                && (f.role == FileRole::Script
                    || (f.rel_path.to_ascii_lowercase().starts_with("scripts/")
                        && f.rel_path.to_ascii_lowercase().ends_with(".luau")
                        && !f.rel_path.to_ascii_lowercase().starts_with("scripts/lib/")
                        && !f.rel_path.to_ascii_lowercase().starts_with("scripts/examples/")))
        })
    }

    pub fn requires_vise_runtime(&self) -> bool {
        matches!(
            self.loader_kind,
            LoaderKind::VisePlugin
                | LoaderKind::ViseLuau
                | LoaderKind::VisePackage
                | LoaderKind::ViseVfs
                | LoaderKind::ViseTexture
        ) || self.owned_files.iter().any(|f| {
            f.root == FileRoot::Bin && {
                let low = f.rel_path.to_ascii_lowercase();
                low.starts_with("plugins/")
                    || low.starts_with("scripts/")
                    || low.starts_with("packages/")
            }
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModTransactionSummary {
    pub tx_id: String,
    pub created_at_utc: String,
    pub kind: String,
    pub mod_id: String,
    pub mod_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot_id: Option<String>,
    #[serde(default)]
    pub created_files: Vec<String>,
    #[serde(default)]
    pub overwritten_files: Vec<String>,
    #[serde(default)]
    pub removed_files: Vec<String>,
    #[serde(default)]
    pub rolled_back: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModsRegistry {
    pub schema: String,
    pub last_scanned_utc: String,
    #[serde(default)]
    pub mods: Vec<ModRecord>,
    #[serde(default)]
    pub transactions: Vec<ModTransactionSummary>,
}

impl Default for ModsRegistry {
    fn default() -> Self {
        Self {
            schema: REGISTRY_SCHEMA.to_string(),
            last_scanned_utc: Utc::now().to_rfc3339(),
            mods: Vec::new(),
            transactions: Vec::new(),
        }
    }
}

pub fn load_registry(paths: &LauncherPaths) -> Option<ModsRegistry> {
    let path = paths.mods_registry_json();
    let text = std::fs::read_to_string(path).ok()?;
    let reg: ModsRegistry = serde_json::from_str(&text).ok()?;
    if reg.schema == REGISTRY_SCHEMA {
        Some(reg)
    } else {
        None
    }
}

pub fn save_registry(ctx: &AppContext, reg: &ModsRegistry) -> ApiResult<()> {
    let path = ctx.paths.mods_registry_json();
    let bytes =
        serde_json::to_vec_pretty(reg).map_err(|e| ApiError::internal(e.to_string()))?;
    let policy = WritePolicy::internal_state("mods", "save_registry");
    atomic_write_bytes(ctx, &path, &bytes, &policy)?;
    Ok(())
}

pub fn sanitize_mod_id(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(64));
    let mut prev_dash = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if matches!(ch, '-' | '_' | ' ' | '.') && !out.is_empty() && !prev_dash {
            out.push('-');
            prev_dash = true;
        }
        if out.len() >= 64 {
            break;
        }
    }
    let trimmed = out.trim_matches('-');
    if trimmed.is_empty() {
        "custom-mod".to_string()
    } else {
        trimmed.to_string()
    }
}
