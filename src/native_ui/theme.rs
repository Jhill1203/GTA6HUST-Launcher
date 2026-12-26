use crate::core::paths::LauncherPaths;
use crate::core::prefs::AccessibilityPrefs;
use crate::ipc::protocol::{ApiError, ApiResult};
use crate::native_ui::accessibility;
use egui::{Color32, CornerRadius, FontFamily, FontId, Shadow, Stroke, Visuals};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{OnceLock, RwLock};

pub const THEME_SCHEMA_V1: &str = "gta6hust.theme.v1";
pub const MAX_THEME_FILE_BYTES: usize = 128 * 1024;
pub const DEFAULT_THEME_ID: &str = "vice-noir";

pub const RAIL_WIDTH: f32 = 236.0;
pub const RADIUS_SM: u8 = 6;
pub const RADIUS_MD: u8 = 10;
pub const RADIUS_LG: u8 = 14;

/// Complete runtime color palette for GTA6HUST Launcher.
/// Stored separately in `BASE_PALETTE` (raw active theme) and lock-free `ACTIVE_SLOTS`
/// (effective palette after any accessibility/CVD transform).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThemePalette {
    pub bg_canvas: Color32,
    pub bg_rail: Color32,
    pub bg_surface_1: Color32,
    pub bg_surface_2: Color32,
    pub bg_surface_3: Color32,
    pub bg_input: Color32,
    pub border_subtle: Color32,
    pub border_strong: Color32,
    pub border_pink_glow: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
    pub accent_pink: Color32,
    pub accent_coral: Color32,
    pub accent_gold: Color32,
    pub accent_violet: Color32,
    pub accent_teal: Color32,
    pub accent_mint: Color32,
    pub accent_crimson: Color32,
    pub cta_left: Color32,
    pub cta_mid: Color32,
    pub cta_right: Color32,
    pub titlebar_bg: Color32,
    pub titlebar_text: Color32,
    pub dark_mode: bool,
}

impl ThemePalette {
    /// Canonical default palette: **GTA VI Vice-Noir**.
    pub const fn vice_noir() -> Self {
        let bg_rail = Color32::from_rgb(0x13, 0x0D, 0x21);
        let text_primary = Color32::from_rgb(0xF8, 0xF2, 0xFF);
        let accent_pink = Color32::from_rgb(0xF2, 0x49, 0x98);
        let accent_coral = Color32::from_rgb(0xFF, 0x6B, 0x5B);
        let accent_gold = Color32::from_rgb(0xFF, 0xAD, 0x42);
        Self {
            bg_canvas: Color32::from_rgb(0x0D, 0x08, 0x16),
            bg_rail,
            bg_surface_1: Color32::from_rgb(0x1A, 0x12, 0x2B),
            bg_surface_2: Color32::from_rgb(0x24, 0x19, 0x3B),
            bg_surface_3: Color32::from_rgb(0x2F, 0x21, 0x4C),
            bg_input: Color32::from_rgb(0x14, 0x0D, 0x23),
            border_subtle: Color32::from_rgb(0x2E, 0x21, 0x45),
            border_strong: Color32::from_rgb(0x46, 0x34, 0x66),
            border_pink_glow: Color32::from_rgb(0xB8, 0x3B, 0x7A),
            text_primary,
            text_secondary: Color32::from_rgb(0xBC, 0xAE, 0xD1),
            text_muted: Color32::from_rgb(0x82, 0x72, 0x9B),
            accent_pink,
            accent_coral,
            accent_gold,
            accent_violet: Color32::from_rgb(0x6C, 0x5C, 0xE7),
            accent_teal: Color32::from_rgb(0x22, 0xD3, 0xC5),
            accent_mint: Color32::from_rgb(0x3D, 0xDC, 0x97),
            accent_crimson: Color32::from_rgb(0xFF, 0x4D, 0x6D),
            cta_left: accent_pink,
            cta_mid: accent_coral,
            cta_right: accent_gold,
            titlebar_bg: bg_rail,
            titlebar_text: text_primary,
            dark_mode: true,
        }
    }

    /// **Leonida Sunset Gold** — warm twilight espresso-burgundy with amber-gold & coral highlights.
    pub const fn leonida_sunset() -> Self {
        let bg_rail = Color32::from_rgb(0x1C, 0x0F, 0x17);
        let text_primary = Color32::from_rgb(0xFF, 0xF5, 0xEB);
        let accent_pink = Color32::from_rgb(0xFF, 0x9F, 0x1C);
        let accent_coral = Color32::from_rgb(0xFF, 0x5E, 0x5B);
        let accent_gold = Color32::from_rgb(0xFF, 0xD1, 0x66);
        Self {
            bg_canvas: Color32::from_rgb(0x14, 0x0A, 0x10),
            bg_rail,
            bg_surface_1: Color32::from_rgb(0x24, 0x14, 0x1E),
            bg_surface_2: Color32::from_rgb(0x31, 0x1C, 0x28),
            bg_surface_3: Color32::from_rgb(0x41, 0x25, 0x34),
            bg_input: Color32::from_rgb(0x1A, 0x0E, 0x16),
            border_subtle: Color32::from_rgb(0x47, 0x2B, 0x35),
            border_strong: Color32::from_rgb(0x69, 0x3E, 0x49),
            border_pink_glow: Color32::from_rgb(0xD9, 0x7A, 0x2B),
            text_primary,
            text_secondary: Color32::from_rgb(0xDA, 0xBE, 0xB5),
            text_muted: Color32::from_rgb(0x9E, 0x7F, 0x79),
            accent_pink,
            accent_coral,
            accent_gold,
            accent_violet: Color32::from_rgb(0xC7, 0x6B, 0xD4),
            accent_teal: Color32::from_rgb(0x2E, 0xC4, 0xB6),
            accent_mint: Color32::from_rgb(0x4A, 0xDE, 0x80),
            accent_crimson: Color32::from_rgb(0xFF, 0x4D, 0x6D),
            cta_left: accent_coral,
            cta_mid: accent_pink,
            cta_right: accent_gold,
            titlebar_bg: bg_rail,
            titlebar_text: text_primary,
            dark_mode: true,
        }
    }

    /// **Vice Ocean Cyan** — deep Biscayne midnight navy with electric teal & sapphire accents.
    pub const fn vice_ocean() -> Self {
        let bg_rail = Color32::from_rgb(0x0B, 0x17, 0x26);
        let text_primary = Color32::from_rgb(0xED, 0xFA, 0xFF);
        let accent_pink = Color32::from_rgb(0x18, 0xE0, 0xD8);
        let accent_coral = Color32::from_rgb(0x38, 0xBD, 0xF8);
        let accent_gold = Color32::from_rgb(0xFB, 0xBF, 0x24);
        Self {
            bg_canvas: Color32::from_rgb(0x07, 0x10, 0x1B),
            bg_rail,
            bg_surface_1: Color32::from_rgb(0x10, 0x20, 0x33),
            bg_surface_2: Color32::from_rgb(0x17, 0x2C, 0x44),
            bg_surface_3: Color32::from_rgb(0x20, 0x3B, 0x59),
            bg_input: Color32::from_rgb(0x0C, 0x19, 0x29),
            border_subtle: Color32::from_rgb(0x1E, 0x3A, 0x57),
            border_strong: Color32::from_rgb(0x2D, 0x56, 0x7D),
            border_pink_glow: Color32::from_rgb(0x19, 0xB5, 0xC2),
            text_primary,
            text_secondary: Color32::from_rgb(0xA8, 0xC7, 0xDF),
            text_muted: Color32::from_rgb(0x6D, 0x8F, 0xAD),
            accent_pink,
            accent_coral,
            accent_gold,
            accent_violet: Color32::from_rgb(0x81, 0x8C, 0xF8),
            accent_teal: Color32::from_rgb(0x2D, 0xD4, 0xBF),
            accent_mint: Color32::from_rgb(0x34, 0xD3, 0x99),
            accent_crimson: Color32::from_rgb(0xFB, 0x71, 0x85),
            cta_left: Color32::from_rgb(0x06, 0xB6, 0xD4),
            cta_mid: Color32::from_rgb(0x22, 0xD3, 0xEE),
            cta_right: Color32::from_rgb(0x34, 0xD3, 0x99),
            titlebar_bg: bg_rail,
            titlebar_text: text_primary,
            dark_mode: true,
        }
    }

    /// **Midnight Obsidian** — pure neutral carbon-slate with cool indigo & glacier accents.
    pub const fn midnight_obsidian() -> Self {
        let bg_rail = Color32::from_rgb(0x11, 0x13, 0x1A);
        let text_primary = Color32::from_rgb(0xF4, 0xF6, 0xFA);
        let accent_pink = Color32::from_rgb(0x7C, 0x8C, 0xFF);
        let accent_coral = Color32::from_rgb(0x60, 0xA5, 0xFA);
        let accent_gold = Color32::from_rgb(0xF5, 0x9E, 0x0B);
        Self {
            bg_canvas: Color32::from_rgb(0x0A, 0x0B, 0x0F),
            bg_rail,
            bg_surface_1: Color32::from_rgb(0x16, 0x19, 0x22),
            bg_surface_2: Color32::from_rgb(0x1F, 0x24, 0x30),
            bg_surface_3: Color32::from_rgb(0x2A, 0x30, 0x40),
            bg_input: Color32::from_rgb(0x11, 0x14, 0x1C),
            border_subtle: Color32::from_rgb(0x28, 0x2E, 0x3D),
            border_strong: Color32::from_rgb(0x3E, 0x47, 0x5C),
            border_pink_glow: Color32::from_rgb(0x68, 0x76, 0xD9),
            text_primary,
            text_secondary: Color32::from_rgb(0xB8, 0xC1, 0xD4),
            text_muted: Color32::from_rgb(0x7C, 0x86, 0x9B),
            accent_pink,
            accent_coral,
            accent_gold,
            accent_violet: Color32::from_rgb(0xA7, 0x8B, 0xFA),
            accent_teal: Color32::from_rgb(0x38, 0xBD, 0xF8),
            accent_mint: Color32::from_rgb(0x34, 0xD3, 0x99),
            accent_crimson: Color32::from_rgb(0xF8, 0x71, 0x71),
            cta_left: Color32::from_rgb(0x63, 0x66, 0xF1),
            cta_mid: Color32::from_rgb(0x7C, 0x8C, 0xFF),
            cta_right: Color32::from_rgb(0x38, 0xBD, 0xF8),
            titlebar_bg: bg_rail,
            titlebar_text: text_primary,
            dark_mode: true,
        }
    }

    /// **High-Contrast Tactical** — pitch-black canvas, stark white text, vivid amber & cyan borders.
    pub const fn high_contrast_tactical() -> Self {
        let bg_rail = Color32::from_rgb(0x0B, 0x0C, 0x10);
        let text_primary = Color32::from_rgb(0xFF, 0xFF, 0xFF);
        let accent_pink = Color32::from_rgb(0xFF, 0xD6, 0x0A);
        let accent_coral = Color32::from_rgb(0xFF, 0x9E, 0x00);
        let accent_gold = Color32::from_rgb(0xFF, 0xEA, 0x00);
        Self {
            bg_canvas: Color32::from_rgb(0x04, 0x05, 0x07),
            bg_rail,
            bg_surface_1: Color32::from_rgb(0x10, 0x12, 0x17),
            bg_surface_2: Color32::from_rgb(0x19, 0x1D, 0x26),
            bg_surface_3: Color32::from_rgb(0x25, 0x2B, 0x38),
            bg_input: Color32::from_rgb(0x08, 0x0A, 0x0E),
            border_subtle: Color32::from_rgb(0x4E, 0x5A, 0x70),
            border_strong: Color32::from_rgb(0x88, 0x99, 0xB4),
            border_pink_glow: Color32::from_rgb(0xFF, 0xD6, 0x0A),
            text_primary,
            text_secondary: Color32::from_rgb(0xE2, 0xE8, 0xF0),
            text_muted: Color32::from_rgb(0xB4, 0xC0, 0xD2),
            accent_pink,
            accent_coral,
            accent_gold,
            accent_violet: Color32::from_rgb(0xC0, 0x84, 0xFC),
            accent_teal: Color32::from_rgb(0x00, 0xF5, 0xD4),
            accent_mint: Color32::from_rgb(0x22, 0xF0, 0x7E),
            accent_crimson: Color32::from_rgb(0xFF, 0x4D, 0x4F),
            cta_left: Color32::from_rgb(0xFF, 0xD6, 0x0A),
            cta_mid: Color32::from_rgb(0xFF, 0xB7, 0x03),
            cta_right: Color32::from_rgb(0x00, 0xF5, 0xD4),
            titlebar_bg: bg_rail,
            titlebar_text: text_primary,
            dark_mode: true,
        }
    }

    pub fn to_color_hex_map(&self) -> ThemeColorsJson {
        ThemeColorsJson {
            bg_canvas: Some(format_hex(self.bg_canvas)),
            bg_rail: Some(format_hex(self.bg_rail)),
            bg_surface_1: Some(format_hex(self.bg_surface_1)),
            bg_surface_2: Some(format_hex(self.bg_surface_2)),
            bg_surface_3: Some(format_hex(self.bg_surface_3)),
            bg_input: Some(format_hex(self.bg_input)),
            border_subtle: Some(format_hex(self.border_subtle)),
            border_strong: Some(format_hex(self.border_strong)),
            border_pink_glow: Some(format_hex(self.border_pink_glow)),
            text_primary: Some(format_hex(self.text_primary)),
            text_secondary: Some(format_hex(self.text_secondary)),
            text_muted: Some(format_hex(self.text_muted)),
            accent_pink: Some(format_hex(self.accent_pink)),
            accent_coral: Some(format_hex(self.accent_coral)),
            accent_gold: Some(format_hex(self.accent_gold)),
            accent_violet: Some(format_hex(self.accent_violet)),
            accent_teal: Some(format_hex(self.accent_teal)),
            accent_mint: Some(format_hex(self.accent_mint)),
            accent_crimson: Some(format_hex(self.accent_crimson)),
            cta_left: Some(format_hex(self.cta_left)),
            cta_mid: Some(format_hex(self.cta_mid)),
            cta_right: Some(format_hex(self.cta_right)),
            titlebar_bg: Some(format_hex(self.titlebar_bg)),
            titlebar_text: Some(format_hex(self.titlebar_text)),
        }
    }
}

impl Default for ThemePalette {
    fn default() -> Self {
        Self::vice_noir()
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ThemeColorsJson {
    #[serde(default)]
    pub bg_canvas: Option<String>,
    #[serde(default)]
    pub bg_rail: Option<String>,
    #[serde(default)]
    pub bg_surface_1: Option<String>,
    #[serde(default)]
    pub bg_surface_2: Option<String>,
    #[serde(default)]
    pub bg_surface_3: Option<String>,
    #[serde(default)]
    pub bg_input: Option<String>,
    #[serde(default)]
    pub border_subtle: Option<String>,
    #[serde(default)]
    pub border_strong: Option<String>,
    #[serde(default)]
    pub border_pink_glow: Option<String>,
    #[serde(default)]
    pub text_primary: Option<String>,
    #[serde(default)]
    pub text_secondary: Option<String>,
    #[serde(default)]
    pub text_muted: Option<String>,
    #[serde(default)]
    pub accent_pink: Option<String>,
    #[serde(default)]
    pub accent_coral: Option<String>,
    #[serde(default)]
    pub accent_gold: Option<String>,
    #[serde(default)]
    pub accent_violet: Option<String>,
    #[serde(default)]
    pub accent_teal: Option<String>,
    #[serde(default)]
    pub accent_mint: Option<String>,
    #[serde(default)]
    pub accent_crimson: Option<String>,
    #[serde(default)]
    pub cta_left: Option<String>,
    #[serde(default)]
    pub cta_mid: Option<String>,
    #[serde(default)]
    pub cta_right: Option<String>,
    #[serde(default)]
    pub titlebar_bg: Option<String>,
    #[serde(default)]
    pub titlebar_text: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThemeFileJson {
    #[serde(default = "default_theme_schema")]
    pub schema: String,
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_true_bool")]
    pub dark_mode: bool,
    #[serde(default)]
    pub colors: ThemeColorsJson,
}

fn default_theme_schema() -> String {
    THEME_SCHEMA_V1.to_string()
}

fn default_true_bool() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThemeSummary {
    pub id: String,
    pub name: String,
    pub author: String,
    pub description: String,
    pub builtin: bool,
    pub dark_mode: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_path: Option<String>,
    pub colors: ThemeColorsJson,
}

#[derive(Debug, Clone)]
pub struct LoadedTheme {
    pub summary: ThemeSummary,
    pub palette: ThemePalette,
}

// =========================================================================
// Lock-free atomic palette storage (24 slots = 1 atomic load per color)
// =========================================================================
const SLOT_BG_CANVAS: usize = 0;
const SLOT_BG_RAIL: usize = 1;
const SLOT_BG_SURFACE_1: usize = 2;
const SLOT_BG_SURFACE_2: usize = 3;
const SLOT_BG_SURFACE_3: usize = 4;
const SLOT_BG_INPUT: usize = 5;
const SLOT_BORDER_SUBTLE: usize = 6;
const SLOT_BORDER_STRONG: usize = 7;
const SLOT_BORDER_PINK_GLOW: usize = 8;
const SLOT_TEXT_PRIMARY: usize = 9;
const SLOT_TEXT_SECONDARY: usize = 10;
const SLOT_TEXT_MUTED: usize = 11;
const SLOT_ACCENT_PINK: usize = 12;
const SLOT_ACCENT_CORAL: usize = 13;
const SLOT_ACCENT_GOLD: usize = 14;
const SLOT_ACCENT_VIOLET: usize = 15;
const SLOT_ACCENT_TEAL: usize = 16;
const SLOT_ACCENT_MINT: usize = 17;
const SLOT_ACCENT_CRIMSON: usize = 18;
const SLOT_CTA_LEFT: usize = 19;
const SLOT_CTA_MID: usize = 20;
const SLOT_CTA_RIGHT: usize = 21;
const SLOT_TITLEBAR_BG: usize = 22;
const SLOT_TITLEBAR_TEXT: usize = 23;

const fn pack_color(c: Color32) -> u32 {
    let [r, g, b, a] = c.to_array();
    u32::from_le_bytes([r, g, b, a])
}

#[inline]
fn unpack_color(v: u32) -> Color32 {
    let [r, g, b, a] = v.to_le_bytes();
    Color32::from_rgba_premultiplied(r, g, b, a)
}

const DEFAULT_P: ThemePalette = ThemePalette::vice_noir();

static ACTIVE_SLOTS: [AtomicU32; 24] = [
    AtomicU32::new(pack_color(DEFAULT_P.bg_canvas)),
    AtomicU32::new(pack_color(DEFAULT_P.bg_rail)),
    AtomicU32::new(pack_color(DEFAULT_P.bg_surface_1)),
    AtomicU32::new(pack_color(DEFAULT_P.bg_surface_2)),
    AtomicU32::new(pack_color(DEFAULT_P.bg_surface_3)),
    AtomicU32::new(pack_color(DEFAULT_P.bg_input)),
    AtomicU32::new(pack_color(DEFAULT_P.border_subtle)),
    AtomicU32::new(pack_color(DEFAULT_P.border_strong)),
    AtomicU32::new(pack_color(DEFAULT_P.border_pink_glow)),
    AtomicU32::new(pack_color(DEFAULT_P.text_primary)),
    AtomicU32::new(pack_color(DEFAULT_P.text_secondary)),
    AtomicU32::new(pack_color(DEFAULT_P.text_muted)),
    AtomicU32::new(pack_color(DEFAULT_P.accent_pink)),
    AtomicU32::new(pack_color(DEFAULT_P.accent_coral)),
    AtomicU32::new(pack_color(DEFAULT_P.accent_gold)),
    AtomicU32::new(pack_color(DEFAULT_P.accent_violet)),
    AtomicU32::new(pack_color(DEFAULT_P.accent_teal)),
    AtomicU32::new(pack_color(DEFAULT_P.accent_mint)),
    AtomicU32::new(pack_color(DEFAULT_P.accent_crimson)),
    AtomicU32::new(pack_color(DEFAULT_P.cta_left)),
    AtomicU32::new(pack_color(DEFAULT_P.cta_mid)),
    AtomicU32::new(pack_color(DEFAULT_P.cta_right)),
    AtomicU32::new(pack_color(DEFAULT_P.titlebar_bg)),
    AtomicU32::new(pack_color(DEFAULT_P.titlebar_text)),
];

static ACTIVE_DARK_MODE: AtomicBool = AtomicBool::new(true);
static BASE_PALETTE: OnceLock<RwLock<ThemePalette>> = OnceLock::new();
static ACTIVE_THEME_ID: OnceLock<RwLock<String>> = OnceLock::new();

fn base_palette_lock() -> &'static RwLock<ThemePalette> {
    BASE_PALETTE.get_or_init(|| RwLock::new(ThemePalette::vice_noir()))
}

fn active_theme_id_lock() -> &'static RwLock<String> {
    ACTIVE_THEME_ID.get_or_init(|| RwLock::new(DEFAULT_THEME_ID.to_string()))
}

#[inline]
fn slot(idx: usize) -> Color32 {
    unpack_color(ACTIVE_SLOTS[idx].load(Ordering::Relaxed))
}

#[inline]
pub fn bg_canvas() -> Color32 {
    slot(SLOT_BG_CANVAS)
}
#[inline]
pub fn bg_rail() -> Color32 {
    slot(SLOT_BG_RAIL)
}
#[inline]
pub fn bg_surface_1() -> Color32 {
    slot(SLOT_BG_SURFACE_1)
}
#[inline]
pub fn bg_surface_2() -> Color32 {
    slot(SLOT_BG_SURFACE_2)
}
#[inline]
pub fn bg_surface_3() -> Color32 {
    slot(SLOT_BG_SURFACE_3)
}
#[inline]
pub fn bg_input() -> Color32 {
    slot(SLOT_BG_INPUT)
}
#[inline]
pub fn border_subtle() -> Color32 {
    slot(SLOT_BORDER_SUBTLE)
}
#[inline]
pub fn border_strong() -> Color32 {
    slot(SLOT_BORDER_STRONG)
}
#[inline]
pub fn border_pink_glow() -> Color32 {
    slot(SLOT_BORDER_PINK_GLOW)
}
#[inline]
pub fn text_primary() -> Color32 {
    slot(SLOT_TEXT_PRIMARY)
}
#[inline]
pub fn text_secondary() -> Color32 {
    slot(SLOT_TEXT_SECONDARY)
}
#[inline]
pub fn text_muted() -> Color32 {
    slot(SLOT_TEXT_MUTED)
}
#[inline]
pub fn accent_pink() -> Color32 {
    slot(SLOT_ACCENT_PINK)
}
#[inline]
pub fn accent_coral() -> Color32 {
    slot(SLOT_ACCENT_CORAL)
}
#[inline]
pub fn accent_gold() -> Color32 {
    slot(SLOT_ACCENT_GOLD)
}
#[inline]
pub fn accent_violet() -> Color32 {
    slot(SLOT_ACCENT_VIOLET)
}
#[inline]
pub fn accent_teal() -> Color32 {
    slot(SLOT_ACCENT_TEAL)
}
#[inline]
pub fn accent_mint() -> Color32 {
    slot(SLOT_ACCENT_MINT)
}
#[inline]
pub fn accent_crimson() -> Color32 {
    slot(SLOT_ACCENT_CRIMSON)
}
#[inline]
pub fn cta_left() -> Color32 {
    slot(SLOT_CTA_LEFT)
}
#[inline]
pub fn cta_mid() -> Color32 {
    slot(SLOT_CTA_MID)
}
#[inline]
pub fn cta_right() -> Color32 {
    slot(SLOT_CTA_RIGHT)
}
#[inline]
pub fn titlebar_bg() -> Color32 {
    slot(SLOT_TITLEBAR_BG)
}
#[inline]
pub fn titlebar_text() -> Color32 {
    slot(SLOT_TITLEBAR_TEXT)
}
#[inline]
pub fn is_dark_mode() -> bool {
    ACTIVE_DARK_MODE.load(Ordering::Relaxed)
}

/// Returns a clone of the unmodified base theme palette (prior to any accessibility remap).
pub fn base_palette() -> ThemePalette {
    base_palette_lock().read().unwrap().clone()
}

/// Returns the currently active effective palette read directly from lock-free atomic slots.
pub fn active_palette() -> ThemePalette {
    ThemePalette {
        bg_canvas: bg_canvas(),
        bg_rail: bg_rail(),
        bg_surface_1: bg_surface_1(),
        bg_surface_2: bg_surface_2(),
        bg_surface_3: bg_surface_3(),
        bg_input: bg_input(),
        border_subtle: border_subtle(),
        border_strong: border_strong(),
        border_pink_glow: border_pink_glow(),
        text_primary: text_primary(),
        text_secondary: text_secondary(),
        text_muted: text_muted(),
        accent_pink: accent_pink(),
        accent_coral: accent_coral(),
        accent_gold: accent_gold(),
        accent_violet: accent_violet(),
        accent_teal: accent_teal(),
        accent_mint: accent_mint(),
        accent_crimson: accent_crimson(),
        cta_left: cta_left(),
        cta_mid: cta_mid(),
        cta_right: cta_right(),
        titlebar_bg: titlebar_bg(),
        titlebar_text: titlebar_text(),
        dark_mode: is_dark_mode(),
    }
}

pub fn active_theme_id() -> String {
    active_theme_id_lock().read().unwrap().clone()
}

/// Writes the effective palette into all 24 lock-free `AtomicU32` slots.
pub fn set_effective_palette(p: &ThemePalette) {
    let vals = [
        p.bg_canvas,
        p.bg_rail,
        p.bg_surface_1,
        p.bg_surface_2,
        p.bg_surface_3,
        p.bg_input,
        p.border_subtle,
        p.border_strong,
        p.border_pink_glow,
        p.text_primary,
        p.text_secondary,
        p.text_muted,
        p.accent_pink,
        p.accent_coral,
        p.accent_gold,
        p.accent_violet,
        p.accent_teal,
        p.accent_mint,
        p.accent_crimson,
        p.cta_left,
        p.cta_mid,
        p.cta_right,
        p.titlebar_bg,
        p.titlebar_text,
    ];
    for (i, c) in vals.into_iter().enumerate() {
        ACTIVE_SLOTS[i].store(pack_color(c), Ordering::Relaxed);
    }
    ACTIVE_DARK_MODE.store(p.dark_mode, Ordering::Relaxed);
}

/// Updates `BASE_PALETTE` and commits the accessibility-adapted effective palette atomically.
pub fn set_base_palette(base: ThemePalette) {
    *base_palette_lock().write().unwrap() = base;
    let a11y = accessibility::current_prefs();
    let effective = accessibility::resolve_effective_palette(&base, &a11y);
    set_effective_palette(&effective);
    accessibility::publish_prefs(&a11y, &effective);
}

/// Applies updated `AccessibilityPrefs` live on top of `BASE_PALETTE`, updating lock-free slots,
/// `egui::Style`/`Visuals`, zoom factor, focus strokes, reduced motion, and relaxed spacing.
pub fn apply_accessibility_prefs(ctx: &egui::Context, prefs: &AccessibilityPrefs) {
    let norm = prefs.normalized();
    let base = base_palette();
    let effective = accessibility::resolve_effective_palette(&base, &norm);
    set_effective_palette(&effective);
    accessibility::publish_prefs(&norm, &effective);
    apply_active_theme(ctx);
}

/// Loads `theme_id` from built-ins or `.launcher/themes/*.json`, updates `BASE_PALETTE`
/// and effective slots, and returns the loaded theme (falling back to Vice-Noir if missing).
pub fn activate_theme_by_id(paths: &LauncherPaths, theme_id: &str) -> LoadedTheme {
    let loaded = find_theme(paths, theme_id).unwrap_or_else(|| builtin_themes().remove(0));
    *active_theme_id_lock().write().unwrap() = loaded.summary.id.clone();
    set_base_palette(loaded.palette);
    loaded
}

/// Applies the active palette + accessibility overrides to `egui::Context` style (zero idle repaint cost).
pub fn apply_active_theme(ctx: &egui::Context) {
    let base = base_palette();
    let a11y = accessibility::current_prefs();
    let p = accessibility::resolve_effective_palette(&base, &a11y);
    set_effective_palette(&p);
    accessibility::publish_prefs(&a11y, &p);
    let mut visuals = if p.dark_mode {
        Visuals::dark()
    } else {
        Visuals::light()
    };
    visuals.dark_mode = p.dark_mode;
    visuals.override_text_color = Some(p.text_primary);
    visuals.panel_fill = p.bg_canvas;
    visuals.window_fill = p.bg_surface_1;
    visuals.extreme_bg_color = p.bg_input;
    visuals.faint_bg_color = p.bg_surface_1;
    visuals.hyperlink_color = p.accent_teal;
    visuals.warn_fg_color = p.accent_gold;
    visuals.error_fg_color = p.accent_crimson;

    visuals.window_corner_radius = CornerRadius::same(RADIUS_LG);
    visuals.window_stroke = Stroke::new(1.0, p.border_strong);
    visuals.window_shadow = Shadow {
        offset: [0, 12],
        blur: 28,
        spread: 0,
        color: Color32::from_black_alpha(150),
    };
    visuals.menu_corner_radius = CornerRadius::same(RADIUS_MD);
    visuals.popup_shadow = Shadow {
        offset: [0, 8],
        blur: 18,
        spread: 0,
        color: Color32::from_black_alpha(130),
    };

    visuals.selection.bg_fill = with_alpha(p.accent_pink, 70);
    visuals.selection.stroke = Stroke::new(1.2, p.accent_pink);

    visuals.widgets.noninteractive.bg_fill = p.bg_surface_1;
    visuals.widgets.noninteractive.weak_bg_fill = p.bg_surface_1;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.border_subtle);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.text_secondary);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(RADIUS_SM);

    visuals.widgets.inactive.bg_fill = p.bg_surface_2;
    visuals.widgets.inactive.weak_bg_fill = p.bg_surface_2;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, p.border_subtle);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, p.text_primary);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(RADIUS_SM);

    visuals.widgets.hovered.bg_fill = p.bg_surface_3;
    visuals.widgets.hovered.weak_bg_fill = p.bg_surface_3;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, p.border_pink_glow);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.2, p.text_primary);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(RADIUS_SM);

    visuals.widgets.active.bg_fill = with_alpha(p.accent_pink, 55);
    visuals.widgets.active.weak_bg_fill = with_alpha(p.accent_pink, 55);
    visuals.widgets.active.bg_stroke = Stroke::new(1.2, p.accent_pink);
    visuals.widgets.active.fg_stroke = Stroke::new(1.5, p.text_primary);
    visuals.widgets.active.corner_radius = CornerRadius::same(RADIUS_SM);

    visuals.widgets.open.bg_fill = p.bg_surface_3;
    visuals.widgets.open.weak_bg_fill = p.bg_surface_3;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0, p.accent_teal);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0, p.text_primary);
    visuals.widgets.open.corner_radius = CornerRadius::same(RADIUS_SM);

    let egui_theme = if p.dark_mode {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    };
    ctx.set_theme(egui_theme);
    let mut style = (*ctx.style_of(egui_theme)).clone();
    style.visuals = visuals;
    style.spacing.item_spacing = egui::vec2(8.0, 8.0);
    style.spacing.button_padding = egui::vec2(12.0, 6.0);
    style.spacing.window_margin = egui::Margin::same(16);
    style.spacing.scroll.bar_width = 7.0;
    style.spacing.scroll.floating = false;
    style.spacing.combo_width = 190.0;
    style.interaction.tooltip_delay = 0.25;

    style
        .text_styles
        .insert(egui::TextStyle::Heading, font_display(18.0));
    style
        .text_styles
        .insert(egui::TextStyle::Body, font_body(13.5));
    style
        .text_styles
        .insert(egui::TextStyle::Button, font_semibold(13.0));
    style
        .text_styles
        .insert(egui::TextStyle::Small, font_body(11.5));
    style
        .text_styles
        .insert(egui::TextStyle::Monospace, font_mono(12.5));

    accessibility::apply_accessibility_to_style(ctx, &mut style, &p, &a11y);
    ctx.set_style_of(egui_theme, style);
    ctx.request_repaint();
}

/// Backwards-compatible alias delegating to `apply_active_theme`.
pub fn apply_vice_noir_theme(ctx: &egui::Context) {
    apply_active_theme(ctx);
}

pub fn font_display(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}

pub fn font_semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}

pub fn font_body(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

pub fn font_mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

pub fn with_alpha(c: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), alpha)
}

// =========================================================================
// Built-in Themes & Custom `.launcher/themes/*.json` Loader / Validator
// =========================================================================

pub fn builtin_themes() -> Vec<LoadedTheme> {
    let specs: &[(&str, &str, &str, ThemePalette)] = &[
        (
            "vice-noir",
            "GTA VI Vice-Noir",
            "Official deep plum-obsidian canvas with Vice neon pink, sunset coral, gold, and Biscayne teal.",
            ThemePalette::vice_noir(),
        ),
        (
            "leonida-sunset",
            "Leonida Sunset Gold",
            "Warm twilight espresso-burgundy surfaces paired with blazing sunset amber, flamingo coral, and palm emerald.",
            ThemePalette::leonida_sunset(),
        ),
        (
            "vice-ocean",
            "Vice Ocean Cyan",
            "Deep Biscayne midnight navy with electric ocean cyan, sapphire blue, and neon seafoam highlights.",
            ThemePalette::vice_ocean(),
        ),
        (
            "midnight-obsidian",
            "Midnight Obsidian",
            "Stealth neutral carbon-slate palette with crisp silver typography and refined indigo-glacier accents.",
            ThemePalette::midnight_obsidian(),
        ),
        (
            "high-contrast-tactical",
            "High-Contrast Tactical",
            "Pitch-black background, stark pure-white text, crisp borders, and vivid amber/cyan status indicators.",
            ThemePalette::high_contrast_tactical(),
        ),
    ];

    specs
        .iter()
        .map(|(id, name, desc, pal)| LoadedTheme {
            summary: ThemeSummary {
                id: (*id).to_string(),
                name: (*name).to_string(),
                author: "GTA6HUST Built-In".to_string(),
                description: (*desc).to_string(),
                builtin: true,
                dark_mode: pal.dark_mode,
                source_path: None,
                colors: pal.to_color_hex_map(),
            },
            palette: pal.clone(),
        })
        .collect()
}

pub fn is_builtin_theme_id(id: &str) -> bool {
    matches!(
        id.trim().to_ascii_lowercase().as_str(),
        "vice-noir"
            | "leonida-sunset"
            | "vice-ocean"
            | "midnight-obsidian"
            | "high-contrast-tactical"
    )
}

/// Lists all 5 built-in themes followed by valid custom `.launcher/themes/*.json` themes.
pub fn list_all_themes(paths: &LauncherPaths) -> Vec<LoadedTheme> {
    let mut out = builtin_themes();
    let dir = paths.themes_dir();
    let Ok(rd) = std::fs::read_dir(&dir) else {
        return out;
    };

    let mut files: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("json"))
        })
        .collect();
    files.sort();

    for path in files {
        if let Ok(loaded) = load_custom_theme_file(&path) {
            if !out
                .iter()
                .any(|t| t.summary.id.eq_ignore_ascii_case(&loaded.summary.id))
            {
                out.push(loaded);
            }
        }
    }
    out
}

pub fn find_theme(paths: &LauncherPaths, theme_id: &str) -> Option<LoadedTheme> {
    let want = theme_id.trim();
    if want.is_empty() {
        return None;
    }
    list_all_themes(paths)
        .into_iter()
        .find(|t| t.summary.id.eq_ignore_ascii_case(want))
}

pub fn parse_hex_color(raw: &str) -> ApiResult<Color32> {
    let s = raw.trim().strip_prefix('#').unwrap_or(raw.trim());
    match s.len() {
        6 => {
            let r = u8::from_str_radix(&s[0..2], 16)
                .map_err(|_| ApiError::validation(format!("Invalid hex color `{raw}`")))?;
            let g = u8::from_str_radix(&s[2..4], 16)
                .map_err(|_| ApiError::validation(format!("Invalid hex color `{raw}`")))?;
            let b = u8::from_str_radix(&s[4..6], 16)
                .map_err(|_| ApiError::validation(format!("Invalid hex color `{raw}`")))?;
            Ok(Color32::from_rgb(r, g, b))
        }
        8 => {
            let r = u8::from_str_radix(&s[0..2], 16)
                .map_err(|_| ApiError::validation(format!("Invalid hex color `{raw}`")))?;
            let g = u8::from_str_radix(&s[2..4], 16)
                .map_err(|_| ApiError::validation(format!("Invalid hex color `{raw}`")))?;
            let b = u8::from_str_radix(&s[4..6], 16)
                .map_err(|_| ApiError::validation(format!("Invalid hex color `{raw}`")))?;
            let a = u8::from_str_radix(&s[6..8], 16)
                .map_err(|_| ApiError::validation(format!("Invalid hex color `{raw}`")))?;
            Ok(Color32::from_rgba_unmultiplied(r, g, b, a))
        }
        _ => Err(ApiError::validation(format!(
            "Invalid hex color `{raw}` (expected #RRGGBB or #RRGGBBAA)"
        ))),
    }
}

pub fn format_hex(c: Color32) -> String {
    format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b())
}

pub fn sanitize_theme_slug(raw: &str) -> String {
    let mut slug = String::with_capacity(raw.len());
    let mut last_dash = false;
    for ch in raw.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if matches!(ch, '-' | '_' | ' ') && !last_dash && !slug.is_empty() {
            slug.push('-');
            last_dash = true;
        }
    }
    let trimmed = slug.trim_matches('-').to_string();
    let capped: String = trimmed.chars().take(48).collect();
    if capped.is_empty() {
        "custom-theme".to_string()
    } else {
        capped
    }
}

/// Parses and validates a custom theme JSON file, filling any omitted palette keys from Vice-Noir.
pub fn parse_custom_theme_json(
    bytes: &[u8],
    fallback_stem: &str,
    source_path: Option<&Path>,
) -> ApiResult<LoadedTheme> {
    if bytes.len() > MAX_THEME_FILE_BYTES {
        return Err(ApiError::validation(format!(
            "Theme JSON exceeds maximum size of {} KiB",
            MAX_THEME_FILE_BYTES / 1024
        )));
    }
    let text = std::str::from_utf8(bytes)
        .map_err(|_| ApiError::validation("Theme JSON must be valid UTF-8"))?;
    let parsed: ThemeFileJson = serde_json::from_str(text)
        .map_err(|e| ApiError::validation(format!("Invalid theme JSON: {e}")))?;

    let name = parsed.name.trim().to_string();
    if name.is_empty() {
        return Err(ApiError::validation("Theme JSON requires a non-empty `name`"));
    }

    let raw_id = parsed
        .id
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(fallback_stem);
    let mut id = sanitize_theme_slug(raw_id);
    if is_builtin_theme_id(&id) {
        id = format!("{id}-custom");
    }

    let mut pal = ThemePalette::vice_noir();
    pal.dark_mode = parsed.dark_mode;

    let c = &parsed.colors;
    let apply_opt = |opt: &Option<String>, dst: &mut Color32| -> ApiResult<()> {
        if let Some(hex_s) = opt.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            *dst = parse_hex_color(hex_s)?;
        }
        Ok(())
    };

    apply_opt(&c.bg_canvas, &mut pal.bg_canvas)?;
    apply_opt(&c.bg_rail, &mut pal.bg_rail)?;
    apply_opt(&c.bg_surface_1, &mut pal.bg_surface_1)?;
    apply_opt(&c.bg_surface_2, &mut pal.bg_surface_2)?;
    apply_opt(&c.bg_surface_3, &mut pal.bg_surface_3)?;
    apply_opt(&c.bg_input, &mut pal.bg_input)?;
    apply_opt(&c.border_subtle, &mut pal.border_subtle)?;
    apply_opt(&c.border_strong, &mut pal.border_strong)?;
    apply_opt(&c.border_pink_glow, &mut pal.border_pink_glow)?;
    apply_opt(&c.text_primary, &mut pal.text_primary)?;
    apply_opt(&c.text_secondary, &mut pal.text_secondary)?;
    apply_opt(&c.text_muted, &mut pal.text_muted)?;
    apply_opt(&c.accent_pink, &mut pal.accent_pink)?;
    apply_opt(&c.accent_coral, &mut pal.accent_coral)?;
    apply_opt(&c.accent_gold, &mut pal.accent_gold)?;
    apply_opt(&c.accent_violet, &mut pal.accent_violet)?;
    apply_opt(&c.accent_teal, &mut pal.accent_teal)?;
    apply_opt(&c.accent_mint, &mut pal.accent_mint)?;
    apply_opt(&c.accent_crimson, &mut pal.accent_crimson)?;

    // CTA gradient & titlebar smartly inherit primary accents/rail when omitted in partial JSON
    pal.cta_left = pal.accent_pink;
    pal.cta_mid = pal.accent_coral;
    pal.cta_right = pal.accent_gold;
    pal.titlebar_bg = pal.bg_rail;
    pal.titlebar_text = pal.text_primary;

    apply_opt(&c.cta_left, &mut pal.cta_left)?;
    apply_opt(&c.cta_mid, &mut pal.cta_mid)?;
    apply_opt(&c.cta_right, &mut pal.cta_right)?;
    apply_opt(&c.titlebar_bg, &mut pal.titlebar_bg)?;
    apply_opt(&c.titlebar_text, &mut pal.titlebar_text)?;

    let summary = ThemeSummary {
        id,
        name,
        author: if parsed.author.trim().is_empty() {
            "Custom Theme".to_string()
        } else {
            parsed.author.trim().to_string()
        },
        description: parsed.description.trim().to_string(),
        builtin: false,
        dark_mode: pal.dark_mode,
        source_path: source_path.map(|p| p.display().to_string()),
        colors: pal.to_color_hex_map(),
    };

    Ok(LoadedTheme {
        summary,
        palette: pal,
    })
}

pub fn load_custom_theme_file(path: &Path) -> ApiResult<LoadedTheme> {
    let meta = std::fs::metadata(path)?;
    if meta.len() as usize > MAX_THEME_FILE_BYTES {
        return Err(ApiError::validation("Theme file exceeds 128 KiB limit"));
    }
    let bytes = std::fs::read(path)?;
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("custom-theme");
    parse_custom_theme_json(&bytes, stem, Some(path))
}

pub fn build_theme_template_json(base: &LoadedTheme) -> ApiResult<String> {
    let template = ThemeFileJson {
        schema: THEME_SCHEMA_V1.to_string(),
        id: Some(format!("{}-custom", sanitize_theme_slug(&base.summary.id))),
        name: format!("{} (Custom)", base.summary.name),
        author: "Your Name".to_string(),
        description: format!(
            "Custom GTA6HUST Launcher theme based on {}. Edit any #RRGGBB hex values and import via Settings -> Themes.",
            base.summary.name
        ),
        dark_mode: base.palette.dark_mode,
        colors: base.palette.to_color_hex_map(),
    };
    serde_json::to_string_pretty(&template).map_err(|e| ApiError::internal(e.to_string()))
}

#[cfg(test)]
pub(crate) static PALETTE_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn custom_theme_partial_json_falls_back_to_vice_noir_and_inherits_titlebar() {
        let json_bytes = br##"{
            "schema": "gta6hust.theme.v1",
            "id": "neon-palm",
            "name": "Neon Palm",
            "author": "Tester",
            "colors": {
                "bg_canvas": "#051412",
                "bg_rail": "#09211D",
                "accent_pink": "#00F5D4",
                "accent_coral": "#00BBF9",
                "accent_gold": "#FEE440"
            }
        }"##;
        let loaded = parse_custom_theme_json(json_bytes, "neon-palm", None).unwrap();
        assert_eq!(loaded.summary.id, "neon-palm");
        assert!(!loaded.summary.builtin);
        assert_eq!(loaded.palette.bg_canvas, Color32::from_rgb(0x05, 0x14, 0x12));
        assert_eq!(loaded.palette.titlebar_bg, Color32::from_rgb(0x09, 0x21, 0x1D));
        assert_eq!(loaded.palette.cta_left, Color32::from_rgb(0x00, 0xF5, 0xD4));
        // Omitted surface falls back to Vice-Noir
        assert_eq!(loaded.palette.bg_surface_1, ThemePalette::vice_noir().bg_surface_1);
    }

    #[test]
    fn custom_theme_rejects_invalid_hex_and_cannot_collide_with_builtin_id() {
        let bad = br##"{ "name": "Broken", "colors": { "bg_canvas": "#ZZZZZZ" } }"##;
        assert!(parse_custom_theme_json(bad, "bad", None).is_err());

        let collide = br##"{ "id": "vice-noir", "name": "My Vice", "colors": {} }"##;
        let loaded = parse_custom_theme_json(collide, "vice-noir", None).unwrap();
        assert_eq!(loaded.summary.id, "vice-noir-custom");
    }

    #[test]
    fn list_all_themes_includes_5_builtins_and_custom_json_files() {
        let tmp = TempDir::new().unwrap();
        let paths = LauncherPaths::new(tmp.path().to_path_buf(), None);
        std::fs::create_dir_all(paths.themes_dir()).unwrap();
        let template = build_theme_template_json(&builtin_themes()[1]).unwrap();
        std::fs::write(paths.themes_dir().join("my-sunset.json"), template).unwrap();

        let all = list_all_themes(&paths);
        assert_eq!(all.len(), 6);
        assert_eq!(all.iter().filter(|t| t.summary.builtin).count(), 5);
        assert!(all.iter().any(|t| t.summary.id == "leonida-sunset-custom"));
    }

    #[test]
    fn atomic_palette_switch_updates_accessors_live() {
        let _guard = PALETTE_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let default_a11y = AccessibilityPrefs::default();
        accessibility::publish_prefs(&default_a11y, &ThemePalette::vice_noir());
        let ocean = ThemePalette::vice_ocean();
        set_base_palette(ocean);
        assert_eq!(bg_canvas(), ocean.bg_canvas);
        assert_eq!(accent_pink(), ocean.accent_pink);
        assert_eq!(titlebar_bg(), ocean.titlebar_bg);
        assert_eq!(base_palette(), ocean);
        // Restore default so other tests see canonical Vice-Noir
        set_base_palette(ThemePalette::vice_noir());
        assert_eq!(bg_canvas(), ThemePalette::vice_noir().bg_canvas);
    }
}
