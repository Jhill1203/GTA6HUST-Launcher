use crate::core::config_io::{WritePolicy, atomic_write_bytes};
use crate::core::paths::{ConsoleTier, LauncherPaths};
use crate::ipc::dispatch::AppContext;
use crate::ipc::protocol::{ApiError, ApiResult};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub const ENTITLEMENT_ID_9PN4LLBR8RCH: &str = "9PN4LLBR8RCH";
pub const ENTITLEMENT_ID_9PLVSSH8849X: &str = "9PLVSSH8849X";
pub const ULTRAWIDE_LAYOUT_COMPACT_CENTERED: &str = "compact_centered";
pub const ULTRAWIDE_LAYOUT_FULL_WIDTH: &str = "full_width";

fn default_true() -> bool {
    true
}

fn default_active_theme() -> String {
    "vice-noir".to_string()
}

pub fn default_portwatch_interval() -> String {
    "daily".to_string()
}

fn default_ultrawide_layout() -> String {
    ULTRAWIDE_LAYOUT_COMPACT_CENTERED.to_string()
}

pub fn normalize_ultrawide_layout_mode(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "full_width" | "full-width" | "full" | "wide" => ULTRAWIDE_LAYOUT_FULL_WIDTH,
        _ => ULTRAWIDE_LAYOUT_COMPACT_CENTERED,
    }
}

pub const PORTWATCH_INTERVALS: &[&str] = &["manual", "1h", "6h", "12h", "daily", "weekly"];

/// Validates and canonicalizes a PortWatch auto-refresh cadence string.
pub fn normalize_portwatch_interval(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "manual" | "off" | "never" => Some("manual"),
        "1h" | "hourly" | "1hour" => Some("1h"),
        "6h" | "6hours" => Some("6h"),
        "12h" | "12hours" => Some("12h"),
        "daily" | "24h" | "1d" => Some("daily"),
        "weekly" | "7d" | "168h" => Some("weekly"),
        _ => None,
    }
}

/// Returns the polling interval for a PortWatch cadence, or `None` when `"manual"`.
pub fn portwatch_interval_duration(interval: &str) -> Option<std::time::Duration> {
    use std::time::Duration;
    match normalize_portwatch_interval(interval).unwrap_or("daily") {
        "manual" => None,
        "1h" => Some(Duration::from_secs(60 * 60)),
        "6h" => Some(Duration::from_secs(6 * 60 * 60)),
        "12h" => Some(Duration::from_secs(12 * 60 * 60)),
        "daily" => Some(Duration::from_secs(24 * 60 * 60)),
        "weekly" => Some(Duration::from_secs(7 * 24 * 60 * 60)),
        _ => Some(Duration::from_secs(24 * 60 * 60)),
    }
}

pub fn portwatch_interval_label(interval: &str) -> &'static str {
    match normalize_portwatch_interval(interval).unwrap_or("daily") {
        "manual" => "Manual Only",
        "1h" => "Every 1 Hour",
        "6h" => "Every 6 Hours",
        "12h" => "Every 12 Hours",
        "daily" => "Daily",
        "weekly" => "Weekly",
        _ => "Daily",
    }
}

fn default_ui_scale() -> f32 {
    1.0
}

pub const UI_SCALE_MIN: f32 = 0.85;
pub const UI_SCALE_MAX: f32 = 1.60;
pub const UI_SCALE_PRESETS: &[f32] = &[0.90, 1.00, 1.10, 1.25, 1.40, 1.50];

/// Color Vision Deficiency (colorblind) adaptation mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColorblindMode {
    #[default]
    None,
    /// Red-blind (L-cone deficiency) — Okabe-Ito sky/yellow/vermilion separation.
    Protanopia,
    /// Green-blind (M-cone deficiency) — Okabe-Ito azure/yellow/vermilion separation.
    Deuteranopia,
    /// Blue-yellow blind (S-cone deficiency) — red/crimson vs cyan/coral separation.
    Tritanopia,
    /// Total monochromacy — pure BT.709 grayscale with stepped luminance contrast.
    Achromatopsia,
}

impl ColorblindMode {
    pub const ALL: &'static [ColorblindMode] = &[
        ColorblindMode::None,
        ColorblindMode::Protanopia,
        ColorblindMode::Deuteranopia,
        ColorblindMode::Tritanopia,
        ColorblindMode::Achromatopsia,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            ColorblindMode::None => "none",
            ColorblindMode::Protanopia => "protanopia",
            ColorblindMode::Deuteranopia => "deuteranopia",
            ColorblindMode::Tritanopia => "tritanopia",
            ColorblindMode::Achromatopsia => "achromatopsia",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ColorblindMode::None => "None (Default)",
            ColorblindMode::Protanopia => "Protanopia (Red-Blind)",
            ColorblindMode::Deuteranopia => "Deuteranopia (Green-Blind)",
            ColorblindMode::Tritanopia => "Tritanopia (Blue-Yellow)",
            ColorblindMode::Achromatopsia => "Achromatopsia (Monochrome)",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            ColorblindMode::None => "Off",
            ColorblindMode::Protanopia => "Protanopia",
            ColorblindMode::Deuteranopia => "Deuteranopia",
            ColorblindMode::Tritanopia => "Tritanopia",
            ColorblindMode::Achromatopsia => "Monochrome",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            ColorblindMode::None => "Standard theme palette without color-vision remapping.",
            ColorblindMode::Protanopia => {
                "Remaps status, CTA, and ANSI log accents to Okabe-Ito sky blue, vivid yellow, and high-luminance vermilion so red/green states never merge."
            }
            ColorblindMode::Deuteranopia => {
                "Remaps red/green semantic accents to high-contrast Okabe-Ito azure, lemon yellow, and vermilion for green-cone deficiency."
            }
            ColorblindMode::Tritanopia => {
                "Avoids blue/yellow ambiguity by separating statuses across saturated crimson, cyan-teal, rose, and warm peach-coral."
            }
            ColorblindMode::Achromatopsia => {
                "Converts UI and logs to perceptual grayscale with distinct stepped luminance tiers and crisp borders (pair with Semantic Indicators)."
            }
        }
    }

    pub fn from_str_opt(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "none" | "off" | "default" => Some(ColorblindMode::None),
            "protanopia" | "protan" | "red" => Some(ColorblindMode::Protanopia),
            "deuteranopia" | "deutan" | "green" => Some(ColorblindMode::Deuteranopia),
            "tritanopia" | "tritan" | "blue" | "blue_yellow" => Some(ColorblindMode::Tritanopia),
            "achromatopsia" | "monochrome" | "grayscale" | "mono" => {
                Some(ColorblindMode::Achromatopsia)
            }
            _ => None,
        }
    }

    pub fn to_u8(self) -> u8 {
        match self {
            ColorblindMode::None => 0,
            ColorblindMode::Protanopia => 1,
            ColorblindMode::Deuteranopia => 2,
            ColorblindMode::Tritanopia => 3,
            ColorblindMode::Achromatopsia => 4,
        }
    }

    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => ColorblindMode::Protanopia,
            2 => ColorblindMode::Deuteranopia,
            3 => ColorblindMode::Tritanopia,
            4 => ColorblindMode::Achromatopsia,
            _ => ColorblindMode::None,
        }
    }
}

/// Persisted Accessibility Suite preferences (stored in `.launcher/launcher-prefs.json`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AccessibilityPrefs {
    /// Colorblind palette & ANSI log adaptation mode.
    pub colorblind_mode: ColorblindMode,
    /// Prefix status pills, callouts, and alerts with `[OK]`, `[WARN]`, `[ERR]`, `[LOCK]`, `[LIVE]`.
    pub semantic_symbols: bool,
    /// Global UI zoom factor (`0.85..=1.60`, default `1.00`, UI presets `90%..150%`).
    #[serde(default = "default_ui_scale")]
    pub ui_scale: f32,
    /// Boosts borders, surface separation, modal scrims, and raises all text tiers to WCAG AAA (`>= 7:1`).
    pub high_contrast: bool,
    /// Paints bold `2.5px` high-contrast dual-stroke focus rings around keyboard/controller-focused controls.
    pub strong_focus_rings: bool,
    /// Disables UI transitions/scroll animations and replaces GPU spinners with static `Loading...` text.
    pub reduced_motion: bool,
    /// Increases item spacing, button padding, control height, and scrollbar thickness for easier targeting.
    pub relaxed_spacing: bool,
}

impl Default for AccessibilityPrefs {
    fn default() -> Self {
        Self {
            colorblind_mode: ColorblindMode::None,
            semantic_symbols: false,
            ui_scale: 1.0,
            high_contrast: false,
            strong_focus_rings: false,
            reduced_motion: false,
            relaxed_spacing: false,
        }
    }
}

impl AccessibilityPrefs {
    /// Returns a sanitized copy with finite `ui_scale` clamped safely within `0.85..=1.60`
    /// (rounded to 2 decimal places to prevent floating-point jitter).
    pub fn normalized(&self) -> Self {
        let raw_scale = if self.ui_scale.is_finite() {
            self.ui_scale
        } else {
            1.0
        };
        let clamped = raw_scale.clamp(UI_SCALE_MIN, UI_SCALE_MAX);
        let rounded = (clamped * 100.0).round() / 100.0;
        Self {
            colorblind_mode: self.colorblind_mode,
            semantic_symbols: self.semantic_symbols,
            ui_scale: rounded.clamp(UI_SCALE_MIN, UI_SCALE_MAX),
            high_contrast: self.high_contrast,
            strong_focus_rings: self.strong_focus_rings,
            reduced_motion: self.reduced_motion,
            relaxed_spacing: self.relaxed_spacing,
        }
    }

    pub fn is_default(&self) -> bool {
        let n = self.normalized();
        n.colorblind_mode == ColorblindMode::None
            && !n.semantic_symbols
            && (n.ui_scale - 1.0).abs() < 0.005
            && !n.high_contrast
            && !n.strong_focus_rings
            && !n.reduced_motion
            && !n.relaxed_spacing
    }

    /// Number of non-default accessibility enhancements currently active (for quick summary badges).
    pub fn active_feature_count(&self) -> usize {
        let n = self.normalized();
        let mut count = 0;
        if n.colorblind_mode != ColorblindMode::None {
            count += 1;
        }
        if n.semantic_symbols {
            count += 1;
        }
        if (n.ui_scale - 1.0).abs() >= 0.005 {
            count += 1;
        }
        if n.high_contrast {
            count += 1;
        }
        if n.strong_focus_rings {
            count += 1;
        }
        if n.reduced_motion {
            count += 1;
        }
        if n.relaxed_spacing {
            count += 1;
        }
        count
    }
}

/// Store/DLC entitlement toggles controlling `LARP_OWNED` on launch (`PLAY.cmd:213`).
/// Defaults match `PLAY.cmd` parity verbatim (`9PN4LLBR8RCH,9PLVSSH8849X`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntitlementPrefs {
    /// Master switch for the Ultimate Edition entitlement bundle (`9PN4LLBR8RCH` + `9PLVSSH8849X`).
    /// When `false` (and `extra_owned_ids` is empty), `LARP_OWNED` is omitted (Standard Edition).
    #[serde(default = "default_true")]
    pub ultimate_edition_enabled: bool,
    /// Ultimate Edition Pack 1 (`9PN4LLBR8RCH`).
    #[serde(default = "default_true")]
    pub pack_9pn4llbr8rch: bool,
    /// Ultimate Edition Pack 2 (`9PLVSSH8849X`).
    #[serde(default = "default_true")]
    pub pack_9plvssh8849x: bool,
    /// Optional additional Microsoft Store entitlement IDs appended to `LARP_OWNED`.
    #[serde(default)]
    pub extra_owned_ids: Vec<String>,
}

impl Default for EntitlementPrefs {
    fn default() -> Self {
        Self {
            ultimate_edition_enabled: true,
            pack_9pn4llbr8rch: true,
            pack_9plvssh8849x: true,
            extra_owned_ids: Vec::new(),
        }
    }
}

impl EntitlementPrefs {
    /// Computes the comma-joined `LARP_OWNED` value from active toggles, or `None` when
    /// Ultimate Edition (and all packs/extra IDs) are disabled so `LARP_OWNED` is omitted.
    pub fn resolved_larp_owned(&self) -> Option<String> {
        let mut ids: Vec<String> = Vec::new();
        if self.ultimate_edition_enabled {
            if self.pack_9pn4llbr8rch {
                ids.push(ENTITLEMENT_ID_9PN4LLBR8RCH.to_string());
            }
            if self.pack_9plvssh8849x {
                ids.push(ENTITLEMENT_ID_9PLVSSH8849X.to_string());
            }
        }
        for raw in &self.extra_owned_ids {
            let clean = raw.trim().to_ascii_uppercase();
            if clean.is_empty()
                || !clean
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            {
                continue;
            }
            if !ids.iter().any(|x| x.eq_ignore_ascii_case(&clean)) {
                ids.push(clean);
            }
        }
        if ids.is_empty() {
            None
        } else {
            Some(ids.join(","))
        }
    }
}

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
    /// Ultimate Edition & store entitlement flags controlling `LARP_OWNED`.
    #[serde(default)]
    pub entitlements: EntitlementPrefs,
    /// User-saved graphics presets.
    #[serde(default)]
    pub graphics_presets: Vec<SavedGraphicsPreset>,
    /// Target Windows display device name (e.g. `\\.\DISPLAY2`) for launching & snapping the game.
    /// `None` defaults to Primary / Auto display.
    #[serde(default)]
    pub target_game_monitor: Option<String>,
    /// Explicit ON / OFF switch for online mod update checks (default `true`).
    /// When `false`, ZERO outbound mod update HTTP requests are ever made.
    #[serde(default = "default_true")]
    pub mod_online_update_checks: bool,
    /// Optional user override for parallel download & batch check threads (`1..=8`).
    /// `None` = automatic system-aware sizing from logical CPUs and available RAM.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub download_threads_override: Option<u32>,
    /// Custom folder where launcher save `.zip` backups are stored (`None` => `.launcher/save-backups`).
    #[serde(default)]
    pub save_backup_dir: Option<String>,
    /// Custom active saves folder for Series X (linked via NTFS junction from `data\7952987A\saves`).
    #[serde(default)]
    pub custom_saves_dir_x: Option<String>,
    /// Custom active saves folder for Series S (linked via NTFS junction from `data-series-s\7952987A\saves`).
    #[serde(default)]
    pub custom_saves_dir_s: Option<String>,
    /// Active UI theme ID (built-in slug or custom `.launcher/themes/<slug>.json` ID).
    #[serde(default = "default_active_theme")]
    pub active_theme: String,
    /// Foreground-only XInput controller UI navigation (default `false`; 0% idle CPU when OFF).
    #[serde(default)]
    pub controller_nav_enabled: bool,
    /// Native Win32 named-pipe / Linux Unix-socket Discord Rich Presence (default `false`; 0 threads when OFF).
    #[serde(default)]
    pub discord_rpc_enabled: bool,
    /// Optional custom Discord Application Client ID (blank uses built-in default GTA6HUST ID).
    #[serde(default)]
    pub discord_client_id: String,
    /// Automatic launcher update check on startup via GitHub Releases HTTPS (default `false`).
    /// When `false`, ZERO outbound launcher update requests occur unless manually triggered.
    #[serde(default)]
    pub auto_update_enabled: bool,
    /// Optional custom PC runner executable override (None = use active runner's default executable).
    #[serde(default)]
    pub custom_executable_override: Option<String>,
    /// Explicit ON / OFF switch for PortWatch VI live feed tracking (default `true`).
    /// When `false`, ZERO background PortWatch HTTP requests are made.
    #[serde(default = "default_true")]
    pub portwatch_enabled: bool,
    /// Auto-refresh cadence for PortWatch VI while launcher is open (`"manual"`, `"1h"`,
    /// `"6h"`, `"12h"`, `"daily"` [default], `"weekly"`).
    #[serde(default = "default_portwatch_interval")]
    pub portwatch_update_interval: String,
    /// Launcher viewport layout ergonomics on ultrawide monitors (`compact_centered` | `full_width`).
    #[serde(default = "default_ultrawide_layout")]
    pub ultrawide_layout_mode: String,
    /// Accessibility Suite preferences (colorblind modes, semantic labels, zoom, contrast, focus, motion, spacing).
    #[serde(default)]
    pub accessibility: AccessibilityPrefs,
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
            entitlements: EntitlementPrefs::default(),
            graphics_presets: Vec::new(),
            target_game_monitor: None,
            mod_online_update_checks: true,
            download_threads_override: None,
            save_backup_dir: None,
            custom_saves_dir_x: None,
            custom_saves_dir_s: None,
            active_theme: default_active_theme(),
            controller_nav_enabled: false,
            discord_rpc_enabled: false,
            discord_client_id: String::new(),
            auto_update_enabled: false,
            custom_executable_override: None,
            portwatch_enabled: true,
            portwatch_update_interval: default_portwatch_interval(),
            ultrawide_layout_mode: default_ultrawide_layout(),
            accessibility: AccessibilityPrefs::default(),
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
    let mut prefs: LauncherPrefs = serde_json::from_str(&text).unwrap_or_default();
    prefs.accessibility = prefs.accessibility.normalized();
    prefs
}

pub fn save_prefs(ctx: &AppContext, prefs: &LauncherPrefs) -> ApiResult<()> {
    let bytes = serde_json::to_vec_pretty(prefs).map_err(|e| ApiError::internal(e.to_string()))?;
    let policy = WritePolicy::internal_state("prefs", "save_launcher_prefs");
    atomic_write_bytes(ctx, &ctx.paths.launcher_prefs_json(), &bytes, &policy)?;
    Ok(())
}
