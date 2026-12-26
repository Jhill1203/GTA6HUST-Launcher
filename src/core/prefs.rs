use crate::core::config_io::{WritePolicy, atomic_write_bytes};
use crate::core::paths::{ConsoleTier, LauncherPaths};
use crate::ipc::dispatch::AppContext;
use crate::ipc::protocol::{ApiError, ApiResult};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedGraphicsPreset {
    pub id: String,
    pub name: String,
    pub console: ConsoleTier,
    pub created_at_utc: String,
    pub settings: BTreeMap<String, String>,
    #[serde(default)]
    pub rays: Option<String>,
    #[serde(default)]
    pub dlss_preset: Option<String>,
    #[serde(default)]
    pub rr_preset: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LauncherPrefs {
    #[serde(default = "default_schema")]
    pub schema: String,
    /// Power-user `LARP_*` environment overrides applied after `PLAY.cmd` baseline.
    #[serde(default)]
    pub env_overrides: BTreeMap<String, String>,
    /// Default `false`: omit `LARP_RR` on launch so `settings.ini` stays unlocked in F10 (#20/#21).
    #[serde(default)]
    pub lock_larp_rr_env: bool,
    /// User-saved graphics presets.
    #[serde(default)]
    pub graphics_presets: Vec<SavedGraphicsPreset>,
    /// Target Windows display device name (e.g. `\\.\DISPLAY2`) for launching & snapping the game.
    /// `None` defaults to Primary / Auto display.
    #[serde(default)]
    pub target_game_monitor: Option<String>,
    /// UI preferences (last view, console drawer height, expert mode toggle, etc.).
    #[serde(default = "default_ui_prefs")]
    pub ui: Value,
}

fn default_schema() -> String {
    "gta6hust.launcher_prefs.v1".to_string()
}

fn default_ui_prefs() -> Value {
    json!({})
}

impl Default for LauncherPrefs {
    fn default() -> Self {
        Self {
            schema: default_schema(),
            env_overrides: BTreeMap::new(),
            lock_larp_rr_env: false,
            graphics_presets: Vec::new(),
            target_game_monitor: None,
            ui: default_ui_prefs(),
        }
    }
}

/// Read-only load: returns default prefs without creating `.launcher/` if absent.
pub fn load_prefs(paths: &LauncherPaths) -> LauncherPrefs {
    let path = paths.launcher_prefs_json();
    let Ok(text) = std::fs::read_to_string(&path) else {
        return LauncherPrefs::default();
    };
    serde_json::from_str(&text).unwrap_or_default()
}

pub fn save_prefs(ctx: &AppContext, prefs: &LauncherPrefs) -> ApiResult<()> {
    let bytes = serde_json::to_vec_pretty(prefs).map_err(|e| ApiError::internal(e.to_string()))?;
    let policy = WritePolicy::internal_state("prefs", "save_launcher_prefs");
    atomic_write_bytes(ctx, &ctx.paths.launcher_prefs_json(), &bytes, &policy)?;
    Ok(())
}
