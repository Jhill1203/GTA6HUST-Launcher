use crate::core::prefs::{AccessibilityPrefs, ColorblindMode};
use crate::native_ui::theme::{self, ThemePalette};
use egui::{Color32, CornerRadius, Response, Stroke, StrokeKind, Ui};
use std::sync::RwLock;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};

// Lock-free hot-path runtime flags queried during render (zero mutex contention, zero idle CPU).
static A11Y_COLORBLIND_MODE: AtomicU8 = AtomicU8::new(0);
static A11Y_SEMANTIC_SYMBOLS: AtomicBool = AtomicBool::new(false);
static A11Y_HIGH_CONTRAST: AtomicBool = AtomicBool::new(false);
static A11Y_STRONG_FOCUS_RINGS: AtomicBool = AtomicBool::new(false);
static A11Y_REDUCED_MOTION: AtomicBool = AtomicBool::new(false);
static A11Y_RELAXED_SPACING: AtomicBool = AtomicBool::new(false);
static A11Y_UI_SCALE_BITS: AtomicU32 = AtomicU32::new(1.0_f32.to_bits());
static A11Y_FOCUS_COLOR_PACKED: AtomicU32 = AtomicU32::new(pack_rgba(Color32::from_rgb(0xFF, 0xE6, 0x4D)));

static ACTIVE_PREFS: RwLock<Option<AccessibilityPrefs>> = RwLock::new(None);

const fn pack_rgba(c: Color32) -> u32 {
    let [r, g, b, a] = c.to_array();
    ((r as u32) << 24) | ((g as u32) << 16) | ((b as u32) << 8) | (a as u32)
}

const fn unpack_rgba(v: u32) -> Color32 {
    Color32::from_rgba_premultiplied(
        ((v >> 24) & 0xFF) as u8,
        ((v >> 16) & 0xFF) as u8,
        ((v >> 8) & 0xFF) as u8,
        (v & 0xFF) as u8,
    )
}

pub fn current_prefs() -> AccessibilityPrefs {
    ACTIVE_PREFS
        .read()
        .ok()
        .and_then(|g| g.clone())
        .unwrap_or_default()
}

pub fn publish_prefs(prefs: &AccessibilityPrefs, effective: &ThemePalette) {
    let norm = prefs.normalized();
    A11Y_COLORBLIND_MODE.store(norm.colorblind_mode.to_u8(), Ordering::Relaxed);
    A11Y_SEMANTIC_SYMBOLS.store(norm.semantic_symbols, Ordering::Relaxed);
    A11Y_HIGH_CONTRAST.store(norm.high_contrast, Ordering::Relaxed);
    A11Y_STRONG_FOCUS_RINGS.store(norm.strong_focus_rings, Ordering::Relaxed);
    A11Y_REDUCED_MOTION.store(norm.reduced_motion, Ordering::Relaxed);
    A11Y_RELAXED_SPACING.store(norm.relaxed_spacing, Ordering::Relaxed);
    A11Y_UI_SCALE_BITS.store(norm.ui_scale.to_bits(), Ordering::Relaxed);

    let focus_col = compute_focus_ring_color(effective, norm.colorblind_mode);
    A11Y_FOCUS_COLOR_PACKED.store(pack_rgba(focus_col), Ordering::Relaxed);

    if let Ok(mut guard) = ACTIVE_PREFS.write() {
        *guard = Some(norm);
    }
}

#[inline]
pub fn active_colorblind_mode() -> ColorblindMode {
    ColorblindMode::from_u8(A11Y_COLORBLIND_MODE.load(Ordering::Relaxed))
}

#[inline]
pub fn is_semantic_symbols_enabled() -> bool {
    A11Y_SEMANTIC_SYMBOLS.load(Ordering::Relaxed)
}

#[inline]
pub fn is_high_contrast_enabled() -> bool {
    A11Y_HIGH_CONTRAST.load(Ordering::Relaxed)
}

#[inline]
pub fn is_strong_focus_rings_enabled() -> bool {
    A11Y_STRONG_FOCUS_RINGS.load(Ordering::Relaxed)
}

#[inline]
pub fn is_reduced_motion_enabled() -> bool {
    A11Y_REDUCED_MOTION.load(Ordering::Relaxed)
}

#[inline]
pub fn is_relaxed_spacing_enabled() -> bool {
    A11Y_RELAXED_SPACING.load(Ordering::Relaxed)
}

#[inline]
pub fn active_ui_scale() -> f32 {
    let f = f32::from_bits(A11Y_UI_SCALE_BITS.load(Ordering::Relaxed));
    if f.is_finite() {
        f.clamp(crate::core::prefs::UI_SCALE_MIN, crate::core::prefs::UI_SCALE_MAX)
    } else {
        1.0
    }
}

/// Modal backdrop alpha — deepens from `190` to `228` in High-Contrast mode.
#[inline]
pub fn modal_scrim_alpha() -> u8 {
    if is_high_contrast_enabled() { 228 } else { 190 }
}

/// Standard stroke width for cards/borders (`1.0px` normal, `1.5px` in High-Contrast mode).
#[inline]
pub fn border_stroke_width() -> f32 {
    if is_high_contrast_enabled() { 1.5 } else { 1.0 }
}

/// High-contrast focus ring color adapted for active theme and colorblind mode.
#[inline]
pub fn focus_ring_color() -> Color32 {
    unpack_rgba(A11Y_FOCUS_COLOR_PACKED.load(Ordering::Relaxed))
}

/// Keeps Left Rail cleanly proportioned at high UI zoom (`130%..150%`) on `1280x800` screens.
pub fn effective_rail_width(ui_scale: f32) -> f32 {
    if ui_scale >= 1.40 {
        204.0
    } else if ui_scale >= 1.25 {
        218.0
    } else {
        theme::RAIL_WIDTH
    }
}

// ============================================================================
// WCAG 2.1 Luminance & Contrast Math
// ============================================================================

#[inline]
fn srgb_to_linear(channel: u8) -> f32 {
    let c = (channel as f32) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

#[inline]
fn linear_to_srgb_u8(lin: f32) -> u8 {
    let clamped = lin.clamp(0.0, 1.0);
    let s = if clamped <= 0.0031308 {
        clamped * 12.92
    } else {
        1.055 * clamped.powf(1.0 / 2.4) - 0.055
    };
    (s.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// WCAG 2.1 relative luminance (`0.0` black .. `1.0` white).
pub fn relative_luminance(c: Color32) -> f32 {
    0.2126 * srgb_to_linear(c.r())
        + 0.7152 * srgb_to_linear(c.g())
        + 0.0722 * srgb_to_linear(c.b())
}

/// WCAG 2.1 contrast ratio (`1.0` .. `21.0`).
pub fn contrast_ratio(a: Color32, b: Color32) -> f32 {
    let la = relative_luminance(a);
    let lb = relative_luminance(b);
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// Linearly interpolates RGB channels while keeping alpha opaque.
fn lerp_rgb(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| -> u8 {
        ((x as f32) + ((y as f32) - (x as f32)) * t)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    Color32::from_rgb(mix(a.r(), b.r()), mix(a.g(), b.g()), mix(a.b(), b.b()))
}

/// Adjusts `fg` towards pure white or black (whichever yields higher contrast against `bg`)
/// by the minimum factor required to reach `min_ratio` (preserving hue as much as possible).
pub fn ensure_contrast(fg: Color32, bg: Color32, min_ratio: f32) -> Color32 {
    if contrast_ratio(fg, bg) >= min_ratio {
        return fg;
    }
    let white_cr = contrast_ratio(Color32::WHITE, bg);
    let black_cr = contrast_ratio(Color32::BLACK, bg);
    let target = if white_cr >= black_cr {
        Color32::WHITE
    } else {
        Color32::BLACK
    };
    if contrast_ratio(target, bg) < min_ratio {
        return target;
    }

    let mut lo = 0.0_f32;
    let mut hi = 1.0_f32;
    for _ in 0..16 {
        let mid = (lo + hi) * 0.5;
        let cand = lerp_rgb(fg, target, mid);
        if contrast_ratio(cand, bg) >= min_ratio {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    lerp_rgb(fg, target, hi)
}

/// Picks crisp high-contrast foreground text (near-black or near-white) on top of a button/CTA fill.
pub fn auto_contrast_text(bg: Color32) -> Color32 {
    let dark = Color32::from_rgb(0x0B, 0x07, 0x12);
    let light = Color32::from_rgb(0xFF, 0xFF, 0xFF);
    if contrast_ratio(dark, bg) >= contrast_ratio(light, bg) {
        dark
    } else {
        light
    }
}

/// Converts any color to ITU-R BT.709 perceptual grayscale.
pub fn to_grayscale(c: Color32) -> Color32 {
    let y_lin = relative_luminance(c);
    let y = linear_to_srgb_u8(y_lin);
    Color32::from_rgba_unmultiplied(y, y, y, c.a())
}

fn darken_surface(c: Color32, factor: f32) -> Color32 {
    let scale = |v: u8| -> u8 { ((v as f32) * factor).round().clamp(0.0, 255.0) as u8 };
    Color32::from_rgb(scale(c.r()), scale(c.g()), scale(c.b()))
}

fn compute_focus_ring_color(p: &ThemePalette, mode: ColorblindMode) -> Color32 {
    let base_choice = match mode {
        ColorblindMode::Achromatopsia => {
            if p.dark_mode {
                Color32::WHITE
            } else {
                Color32::BLACK
            }
        }
        ColorblindMode::Tritanopia => {
            if p.dark_mode {
                Color32::from_rgb(0x80, 0xFF, 0xEA)
            } else {
                Color32::from_rgb(0xC8, 0x10, 0x2E)
            }
        }
        ColorblindMode::Protanopia | ColorblindMode::Deuteranopia => {
            if p.dark_mode {
                Color32::from_rgb(0xF5, 0xE6, 0x42)
            } else {
                Color32::from_rgb(0x00, 0x5A, 0x8D)
            }
        }
        ColorblindMode::None => {
            if p.dark_mode {
                Color32::from_rgb(0xFF, 0xE1, 0x4D)
            } else {
                Color32::from_rgb(0x00, 0x5A, 0xC8)
            }
        }
    };
    ensure_contrast(base_choice, p.bg_surface_1, 7.5)
}

// ============================================================================
// Pure Deterministic Palette Pipeline (CVD Remapping + WCAG AAA High-Contrast)
// ============================================================================

/// Resolves the active render palette from a base theme (`ThemePalette`) and `AccessibilityPrefs`.
///
/// Layering order:
/// 1. Color Vision Deficiency (CVD) semantic remapping (`Protanopia`, `Deuteranopia`, `Tritanopia`, `Achromatopsia`)
/// 2. High-Contrast Boost (`high_contrast == true`): deeper surface separation, crisp borders, and
///    WCAG AAA (`>= 7.0:1`) contrast ratio guaranteed across `text_primary`, `text_secondary`, `text_muted`,
///    and all semantic accents against `bg_surface_1`.
pub fn resolve_effective_palette(base: &ThemePalette, a11y: &AccessibilityPrefs) -> ThemePalette {
    let mut p = *base;

    // Step 1: CVD semantic palette remapping
    match a11y.colorblind_mode {
        ColorblindMode::None => {}
        ColorblindMode::Protanopia => {
            if p.dark_mode {
                // Okabe-Ito dark palette tuned for L-cone absence (luminous vermilion, sky blue, vivid yellow, ice cyan)
                p.accent_mint = Color32::from_rgb(0x56, 0xB4, 0xE9); // OK: Sky Blue
                p.accent_gold = Color32::from_rgb(0xF0, 0xE4, 0x42); // Warn: Vivid Yellow
                p.accent_crimson = Color32::from_rgb(0xFF, 0x7A, 0x1A); // Err: High-Luma Vermilion
                p.accent_teal = Color32::from_rgb(0x8C, 0xEE, 0xFF); // Live / Series X: Ice Cyan
                p.accent_pink = Color32::from_rgb(0x4D, 0x94, 0xFF); // Primary / Active: Royal Azure
                p.accent_coral = Color32::from_rgb(0xE6, 0x9F, 0x00); // Orange-Amber
                p.accent_violet = Color32::from_rgb(0xB5, 0xA6, 0xFF); // Periwinkle
                p.border_pink_glow = Color32::from_rgb(0x56, 0xB4, 0xE9);
                p.cta_left = Color32::from_rgb(0x56, 0xB4, 0xE9);
                p.cta_mid = Color32::from_rgb(0xA8, 0xD8, 0xF0);
                p.cta_right = Color32::from_rgb(0xF0, 0xE4, 0x42);
            } else {
                p.accent_mint = Color32::from_rgb(0x00, 0x72, 0xB2);
                p.accent_gold = Color32::from_rgb(0x8F, 0x6A, 0x00);
                p.accent_crimson = Color32::from_rgb(0xC4, 0x4D, 0x00);
                p.accent_teal = Color32::from_rgb(0x00, 0x5A, 0x8D);
                p.accent_pink = Color32::from_rgb(0x1D, 0x4E, 0xD8);
                p.accent_coral = Color32::from_rgb(0xB4, 0x53, 0x09);
                p.accent_violet = Color32::from_rgb(0x4F, 0x46, 0xE5);
                p.border_pink_glow = Color32::from_rgb(0x00, 0x72, 0xB2);
                p.cta_left = Color32::from_rgb(0x00, 0x72, 0xB2);
                p.cta_mid = Color32::from_rgb(0x2B, 0x8C, 0xBE);
                p.cta_right = Color32::from_rgb(0xD9, 0x8B, 0x00);
            }
        }
        ColorblindMode::Deuteranopia => {
            if p.dark_mode {
                // Okabe-Ito dark palette tuned for M-cone absence
                p.accent_mint = Color32::from_rgb(0x4E, 0xA8, 0xDE); // OK: Clear Azure
                p.accent_gold = Color32::from_rgb(0xF5, 0xE6, 0x42); // Warn: Vivid Lemon
                p.accent_crimson = Color32::from_rgb(0xFF, 0x6A, 0x1A); // Err: Okabe-Ito Vermilion
                p.accent_teal = Color32::from_rgb(0x90, 0xE0, 0xEF); // Live / Series X: Pale Ice Cyan
                p.accent_pink = Color32::from_rgb(0x5C, 0x8D, 0xFF); // Primary / Active: Cobalt
                p.accent_coral = Color32::from_rgb(0xF0, 0xA2, 0x02); // Amber-Gold
                p.accent_violet = Color32::from_rgb(0xA2, 0x9B, 0xFE); // Soft Indigo
                p.border_pink_glow = Color32::from_rgb(0x4E, 0xA8, 0xDE);
                p.cta_left = Color32::from_rgb(0x4E, 0xA8, 0xDE);
                p.cta_mid = Color32::from_rgb(0x8E, 0xCA, 0xE6);
                p.cta_right = Color32::from_rgb(0xF5, 0xE6, 0x42);
            } else {
                p.accent_mint = Color32::from_rgb(0x00, 0x6B, 0xA4);
                p.accent_gold = Color32::from_rgb(0x8A, 0x67, 0x00);
                p.accent_crimson = Color32::from_rgb(0xC8, 0x4B, 0x00);
                p.accent_teal = Color32::from_rgb(0x00, 0x56, 0x82);
                p.accent_pink = Color32::from_rgb(0x1E, 0x40, 0xAF);
                p.accent_coral = Color32::from_rgb(0xB4, 0x53, 0x09);
                p.accent_violet = Color32::from_rgb(0x43, 0x38, 0xCA);
                p.border_pink_glow = Color32::from_rgb(0x00, 0x6B, 0xA4);
                p.cta_left = Color32::from_rgb(0x00, 0x6B, 0xA4);
                p.cta_mid = Color32::from_rgb(0x2B, 0x82, 0xB8);
                p.cta_right = Color32::from_rgb(0xD4, 0x88, 0x06);
            }
        }
        ColorblindMode::Tritanopia => {
            if p.dark_mode {
                // Red/Crimson vs Cyan-Teal vs Peach-Coral vs Rose (zero blue-yellow reliance)
                p.accent_mint = Color32::from_rgb(0x33, 0xE6, 0xC4); // OK: Vivid Cyan-Teal
                p.accent_gold = Color32::from_rgb(0xFF, 0x9E, 0x7D); // Warn: Warm Peach-Coral
                p.accent_crimson = Color32::from_rgb(0xFF, 0x33, 0x55); // Err: Saturated Red-Crimson
                p.accent_teal = Color32::from_rgb(0x8A, 0xFF, 0xEC); // Live / Series X: Luminous Aqua
                p.accent_pink = Color32::from_rgb(0xFF, 0x5C, 0x8A); // Primary: Rose-Magenta
                p.accent_coral = Color32::from_rgb(0xFF, 0x6B, 0x4A); // Red-Orange
                p.accent_violet = Color32::from_rgb(0xE0, 0xB0, 0xC4); // Pale Rose-Silver
                p.border_pink_glow = Color32::from_rgb(0xFF, 0x5C, 0x8A);
                p.cta_left = Color32::from_rgb(0xFF, 0x4D, 0x79);
                p.cta_mid = Color32::from_rgb(0xFF, 0x75, 0x66);
                p.cta_right = Color32::from_rgb(0xFF, 0xB0, 0x94);
            } else {
                p.accent_mint = Color32::from_rgb(0x00, 0x7A, 0x6E);
                p.accent_gold = Color32::from_rgb(0xB8, 0x4A, 0x27);
                p.accent_crimson = Color32::from_rgb(0xC8, 0x10, 0x2E);
                p.accent_teal = Color32::from_rgb(0x00, 0x63, 0x5E);
                p.accent_pink = Color32::from_rgb(0xB8, 0x1D, 0x5B);
                p.accent_coral = Color32::from_rgb(0xC2, 0x41, 0x0C);
                p.accent_violet = Color32::from_rgb(0x7A, 0x3E, 0x54);
                p.border_pink_glow = Color32::from_rgb(0xB8, 0x1D, 0x5B);
                p.cta_left = Color32::from_rgb(0xC8, 0x10, 0x2E);
                p.cta_mid = Color32::from_rgb(0xD9, 0x38, 0x5A);
                p.cta_right = Color32::from_rgb(0xE0, 0x63, 0x46);
            }
        }
        ColorblindMode::Achromatopsia => {
            if p.dark_mode {
                // Pure BT.709 monochrome with clear stepped luminance hierarchy
                p.bg_canvas = Color32::from_rgb(0x05, 0x05, 0x05);
                p.bg_rail = Color32::from_rgb(0x0C, 0x0C, 0x0C);
                p.bg_surface_1 = Color32::from_rgb(0x14, 0x14, 0x14);
                p.bg_surface_2 = Color32::from_rgb(0x20, 0x20, 0x20);
                p.bg_surface_3 = Color32::from_rgb(0x2E, 0x2E, 0x2E);
                p.bg_input = Color32::from_rgb(0x0A, 0x0A, 0x0A);

                p.border_subtle = Color32::from_rgb(0x4E, 0x4E, 0x4E);
                p.border_strong = Color32::from_rgb(0x82, 0x82, 0x82);
                p.border_pink_glow = Color32::from_rgb(0xDC, 0xDC, 0xDC);

                p.text_primary = Color32::from_rgb(0xFF, 0xFF, 0xFF);
                p.text_secondary = Color32::from_rgb(0xDC, 0xDC, 0xDC);
                p.text_muted = Color32::from_rgb(0xB2, 0xB2, 0xB2);

                p.accent_crimson = Color32::from_rgb(0xFF, 0xFF, 0xFF);
                p.accent_teal = Color32::from_rgb(0xF0, 0xF0, 0xF0);
                p.accent_pink = Color32::from_rgb(0xE4, 0xE4, 0xE4);
                p.accent_mint = Color32::from_rgb(0xD6, 0xD6, 0xD6);
                p.accent_coral = Color32::from_rgb(0xC8, 0xC8, 0xC8);
                p.accent_gold = Color32::from_rgb(0xBC, 0xBC, 0xBC);
                p.accent_violet = Color32::from_rgb(0xAE, 0xAE, 0xAE);

                p.cta_left = Color32::from_rgb(0xF0, 0xF0, 0xF0);
                p.cta_mid = Color32::from_rgb(0xDC, 0xDC, 0xDC);
                p.cta_right = Color32::from_rgb(0xC4, 0xC4, 0xC4);

                p.titlebar_bg = p.bg_rail;
                p.titlebar_text = p.text_primary;
            } else {
                p.bg_canvas = Color32::from_rgb(0xFF, 0xFF, 0xFF);
                p.bg_rail = Color32::from_rgb(0xF3, 0xF3, 0xF3);
                p.bg_surface_1 = Color32::from_rgb(0xEA, 0xEA, 0xEA);
                p.bg_surface_2 = Color32::from_rgb(0xDC, 0xDC, 0xDC);
                p.bg_surface_3 = Color32::from_rgb(0xCC, 0xCC, 0xCC);
                p.bg_input = Color32::from_rgb(0xFF, 0xFF, 0xFF);

                p.border_subtle = Color32::from_rgb(0x78, 0x78, 0x78);
                p.border_strong = Color32::from_rgb(0x40, 0x40, 0x40);
                p.border_pink_glow = Color32::from_rgb(0x18, 0x18, 0x18);

                p.text_primary = Color32::from_rgb(0x00, 0x00, 0x00);
                p.text_secondary = Color32::from_rgb(0x22, 0x22, 0x22);
                p.text_muted = Color32::from_rgb(0x42, 0x42, 0x42);

                p.accent_crimson = Color32::from_rgb(0x00, 0x00, 0x00);
                p.accent_teal = Color32::from_rgb(0x14, 0x14, 0x14);
                p.accent_pink = Color32::from_rgb(0x1E, 0x1E, 0x1E);
                p.accent_mint = Color32::from_rgb(0x2A, 0x2A, 0x2A);
                p.accent_coral = Color32::from_rgb(0x34, 0x34, 0x34);
                p.accent_gold = Color32::from_rgb(0x3E, 0x3E, 0x3E);
                p.accent_violet = Color32::from_rgb(0x48, 0x48, 0x48);

                p.cta_left = Color32::from_rgb(0x16, 0x16, 0x16);
                p.cta_mid = Color32::from_rgb(0x26, 0x26, 0x26);
                p.cta_right = Color32::from_rgb(0x38, 0x38, 0x38);

                p.titlebar_bg = p.bg_rail;
                p.titlebar_text = p.text_primary;
            }
        }
    }

    // Step 2: High-Contrast Boost (WCAG AAA >= 7.0:1 across all text tiers + crisp borders)
    if a11y.high_contrast {
        if p.dark_mode {
            p.bg_canvas = darken_surface(p.bg_canvas, 0.40);
            p.bg_rail = darken_surface(p.bg_rail, 0.50);
            p.bg_surface_1 = darken_surface(p.bg_surface_1, 0.62);
            p.bg_surface_2 = darken_surface(p.bg_surface_2, 0.78);
            p.bg_surface_3 = darken_surface(p.bg_surface_3, 0.90);
            p.bg_input = darken_surface(p.bg_input, 0.45);
        } else {
            p.bg_canvas = Color32::from_rgb(0xFF, 0xFF, 0xFF);
            p.bg_rail = Color32::from_rgb(0xF6, 0xF6, 0xFA);
            p.bg_surface_1 = Color32::from_rgb(0xF0, 0xF0, 0xF6);
            p.bg_surface_2 = Color32::from_rgb(0xE2, 0xE2, 0xEC);
            p.bg_surface_3 = Color32::from_rgb(0xD4, 0xD4, 0xE2);
            p.bg_input = Color32::from_rgb(0xFF, 0xFF, 0xFF);
        }

        // Choose worst-case background between bg_surface_1 & bg_surface_2 for guaranteed WCAG AAA
        let worst_bg = if p.dark_mode {
            if relative_luminance(p.bg_surface_2) >= relative_luminance(p.bg_surface_1) {
                p.bg_surface_2
            } else {
                p.bg_surface_1
            }
        } else if relative_luminance(p.bg_surface_2) <= relative_luminance(p.bg_surface_1) {
            p.bg_surface_2
        } else {
            p.bg_surface_1
        };

        // Boost structural borders cleanly
        p.border_subtle = ensure_contrast(p.border_subtle, p.bg_surface_1, 3.5);
        p.border_strong = ensure_contrast(p.border_strong, p.bg_surface_1, 5.8);
        p.border_pink_glow = ensure_contrast(p.border_pink_glow, p.bg_surface_1, 7.2);

        // Enforce WCAG AAA >= 7.0:1 for ALL text tiers (including muted text!)
        p.text_primary = ensure_contrast(p.text_primary, worst_bg, 12.5);
        p.text_secondary = ensure_contrast(p.text_secondary, worst_bg, 9.0);
        p.text_muted = ensure_contrast(p.text_muted, worst_bg, 7.2);

        // Enforce WCAG AAA >= 7.0:1 for every semantic accent against surface cards
        p.accent_pink = ensure_contrast(p.accent_pink, p.bg_surface_1, 7.1);
        p.accent_coral = ensure_contrast(p.accent_coral, p.bg_surface_1, 7.1);
        p.accent_gold = ensure_contrast(p.accent_gold, p.bg_surface_1, 7.1);
        p.accent_violet = ensure_contrast(p.accent_violet, p.bg_surface_1, 7.1);
        p.accent_teal = ensure_contrast(p.accent_teal, p.bg_surface_1, 7.1);
        p.accent_mint = ensure_contrast(p.accent_mint, p.bg_surface_1, 7.1);
        p.accent_crimson = ensure_contrast(p.accent_crimson, p.bg_surface_1, 7.1);

        p.titlebar_bg = p.bg_rail;
        p.titlebar_text = ensure_contrast(p.titlebar_text, p.titlebar_bg, 10.0);

        // If Achromatopsia is also active, guarantee strict monochrome even after contrast lifting
        if a11y.colorblind_mode == ColorblindMode::Achromatopsia {
            p = force_monochrome_palette(p);
        }
    }

    p
}

fn force_monochrome_palette(mut p: ThemePalette) -> ThemePalette {
    p.bg_canvas = to_grayscale(p.bg_canvas);
    p.bg_rail = to_grayscale(p.bg_rail);
    p.bg_surface_1 = to_grayscale(p.bg_surface_1);
    p.bg_surface_2 = to_grayscale(p.bg_surface_2);
    p.bg_surface_3 = to_grayscale(p.bg_surface_3);
    p.bg_input = to_grayscale(p.bg_input);
    p.border_subtle = to_grayscale(p.border_subtle);
    p.border_strong = to_grayscale(p.border_strong);
    p.border_pink_glow = to_grayscale(p.border_pink_glow);
    p.text_primary = to_grayscale(p.text_primary);
    p.text_secondary = to_grayscale(p.text_secondary);
    p.text_muted = to_grayscale(p.text_muted);
    p.accent_pink = to_grayscale(p.accent_pink);
    p.accent_coral = to_grayscale(p.accent_coral);
    p.accent_gold = to_grayscale(p.accent_gold);
    p.accent_violet = to_grayscale(p.accent_violet);
    p.accent_teal = to_grayscale(p.accent_teal);
    p.accent_mint = to_grayscale(p.accent_mint);
    p.accent_crimson = to_grayscale(p.accent_crimson);
    p.cta_left = to_grayscale(p.cta_left);
    p.cta_mid = to_grayscale(p.cta_mid);
    p.cta_right = to_grayscale(p.cta_right);
    p.titlebar_bg = to_grayscale(p.titlebar_bg);
    p.titlebar_text = to_grayscale(p.titlebar_text);
    p
}

// ============================================================================
// ANSI / Arbitrary Color Daltonization (LMS Viénot-style Error Compensation)
// ============================================================================

/// Daltonizes an arbitrary RGB color (such as ANSI 256-color or 24-bit TrueColor log spans)
/// for the given `ColorblindMode` so red/green or blue/yellow cues shift into distinguishable
/// channels while maintaining legibility.
pub fn daltonize_color(c: Color32, mode: ColorblindMode) -> Color32 {
    match mode {
        ColorblindMode::None => c,
        ColorblindMode::Achromatopsia => to_grayscale(c),
        ColorblindMode::Protanopia | ColorblindMode::Deuteranopia | ColorblindMode::Tritanopia => {
            let r = srgb_to_linear(c.r());
            let g = srgb_to_linear(c.g());
            let b = srgb_to_linear(c.b());

            // Simulate loss in linear RGB via Viénot 1999 / Machado 2009 approximations
            let (sr, sg, sb) = match mode {
                ColorblindMode::Protanopia => (
                    0.152286 * r + 1.052583 * g - 0.204868 * b,
                    0.114503 * r + 0.786281 * g + 0.099216 * b,
                    -0.003882 * r - 0.048116 * g + 1.051998 * b,
                ),
                ColorblindMode::Deuteranopia => (
                    0.367322 * r + 0.860646 * g - 0.227968 * b,
                    0.280085 * r + 0.672501 * g + 0.047413 * b,
                    -0.011820 * r + 0.042940 * g + 0.968881 * b,
                ),
                ColorblindMode::Tritanopia => (
                    1.255528 * r - 0.076749 * g - 0.178779 * b,
                    -0.078411 * r + 0.930809 * g + 0.147602 * b,
                    0.004733 * r + 0.691367 * g + 0.303900 * b,
                ),
                _ => (r, g, b),
            };

            // Error = original - simulated
            let er = r - sr;
            let eg = g - sg;
            let eb = b - sb;

            // Shift invisible error into the intact perceptual channels (daltonization)
            let (dr, dg, db) = match mode {
                ColorblindMode::Protanopia | ColorblindMode::Deuteranopia => (
                    r + 0.0 * er,
                    g + 0.70 * er + 0.35 * eg,
                    b + 0.70 * er - 0.35 * eg + eb,
                ),
                ColorblindMode::Tritanopia => (
                    r + 0.70 * eb + er,
                    g + 0.35 * eb + eg,
                    b,
                ),
                _ => (r, g, b),
            };

            Color32::from_rgba_unmultiplied(
                linear_to_srgb_u8(dr),
                linear_to_srgb_u8(dg),
                linear_to_srgb_u8(db),
                c.a(),
            )
        }
    }
}

/// Adapts an arbitrary ANSI log span color against the active background (`bg_rail` / `bg_surface_1`)
/// for the current colorblind and high-contrast modes.
pub fn adapt_log_color(c: Color32, bg: Color32) -> Color32 {
    let mode = active_colorblind_mode();
    let high_contrast = is_high_contrast_enabled();
    let mut out = daltonize_color(c, mode);
    if high_contrast {
        out = ensure_contrast(out, bg, 7.0);
        if mode == ColorblindMode::Achromatopsia {
            out = to_grayscale(out);
        }
    } else if mode != ColorblindMode::None {
        out = ensure_contrast(out, bg, 4.5);
        if mode == ColorblindMode::Achromatopsia {
            out = to_grayscale(out);
        }
    }
    out
}

// ============================================================================
// Live egui::Style & Focus Ring Integration
// ============================================================================

/// Applies UI zoom, reduced motion, relaxed spacing, high-contrast strokes, and strong focus rings
/// directly onto the active `egui::Style` and `egui::Context`. Zero idle repaints.
pub fn apply_accessibility_to_style(
    ctx: &egui::Context,
    style: &mut egui::Style,
    effective: &ThemePalette,
    a11y: &AccessibilityPrefs,
) {
    let norm = a11y.normalized();

    // 1. UI Zoom / Text Scaling (egui internally checks `if zoom_factor != new`, so 0 idle repaints!)
    ctx.set_zoom_factor(norm.ui_scale);

    // 2. Reduced Motion (zero animation repaints)
    if norm.reduced_motion {
        style.animation_time = 0.0;
        style.scroll_animation = egui::style::ScrollAnimation::none();
        style.visuals.image_loading_spinners = false;
    } else {
        style.animation_time = 1.0 / 12.0;
        style.scroll_animation = egui::style::ScrollAnimation::default();
        style.visuals.image_loading_spinners = true;
    }

    // 3. Relaxed Spacing / Larger Click Targets
    if norm.relaxed_spacing {
        style.spacing.item_spacing = egui::vec2(12.0, 12.0);
        style.spacing.button_padding = egui::vec2(16.0, 9.0);
        style.spacing.interact_size.y = 30.0;
        style.spacing.scroll.bar_width = 11.0;
    } else {
        style.spacing.item_spacing = egui::vec2(8.0, 8.0);
        style.spacing.button_padding = egui::vec2(12.0, 6.0);
        style.spacing.interact_size.y = 20.0;
        style.spacing.scroll.bar_width = 7.0;
    }

    // 4. High-Contrast structural border thickening
    if norm.high_contrast {
        style.visuals.window_stroke = Stroke::new(1.5, effective.border_strong);
        style.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.5, effective.border_subtle);
        style.visuals.widgets.inactive.bg_stroke = Stroke::new(1.5, effective.border_strong);
        style.visuals.widgets.hovered.bg_stroke = Stroke::new(1.8, effective.border_pink_glow);
        style.visuals.widgets.open.bg_stroke = Stroke::new(1.8, effective.accent_teal);
    }

    // 5. Enhanced Focus Outlines (2.5px high-contrast selection & active widget strokes)
    if norm.strong_focus_rings {
        let focus_col = compute_focus_ring_color(effective, norm.colorblind_mode);
        style.visuals.selection.stroke = Stroke::new(2.5, focus_col);
        style.visuals.widgets.active.bg_stroke = Stroke::new(2.5, focus_col);
        style.visuals.widgets.hovered.bg_stroke = Stroke::new(1.6, effective.border_pink_glow);
    }
}

/// Paints a crisp dual-stroke high-contrast focus ring around any custom Painter control when focused.
pub fn paint_focus_ring_if_focused(ui: &Ui, resp: &Response, radius: CornerRadius) {
    if !resp.has_focus() {
        return;
    }
    let strong = is_strong_focus_rings_enabled();
    let focus_col = if strong {
        focus_ring_color()
    } else {
        theme::accent_teal()
    };
    let width = if strong { 2.5 } else { 1.5 };
    let painter = ui.painter();
    if strong {
        // Inner dark/canvas halo guarantees contrast against bright CTA gradients or light themes
        painter.rect_stroke(
            resp.rect.expand(1.0),
            radius,
            Stroke::new(1.2, theme::bg_canvas()),
            StrokeKind::Outside,
        );
    }
    painter.rect_stroke(
        resp.rect.expand(if strong { 2.0 } else { 1.0 }),
        radius,
        Stroke::new(width, focus_col),
        StrokeKind::Outside,
    );
}

/// Universal end-of-frame focus ring overlay for keyboard & controller navigation.
/// Draws a crisp `2.5px` high-contrast dual-stroke outline around whichever egui widget currently
/// holds focus (standard buttons, sliders, combos, checkboxes, or custom controls), clipped to its
/// own layer so modals never bleed through. Zero idle CPU.
pub fn paint_global_focus_ring(ctx: &egui::Context) {
    if !is_strong_focus_rings_enabled() {
        return;
    }
    let Some(focused_id) = ctx.memory(|m| m.focused()) else {
        return;
    };
    let Some(resp) = ctx.read_response(focused_id) else {
        return;
    };
    let rect = resp.interact_rect;
    if !rect.is_positive() || rect.width() < 4.0 || rect.height() < 4.0 {
        return;
    }

    let painter = ctx.layer_painter(resp.layer_id);
    let focus_col = focus_ring_color();
    let inner_col = theme::bg_canvas();
    let rounding = CornerRadius::same(8);

    painter.rect_stroke(
        rect.expand(0.5),
        rounding,
        Stroke::new(1.2, inner_col),
        StrokeKind::Outside,
    );
    painter.rect_stroke(
        rect.expand(1.75),
        rounding,
        Stroke::new(2.5, focus_col),
        StrokeKind::Outside,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_palettes() -> Vec<(&'static str, ThemePalette)> {
        let vice = ThemePalette::vice_noir();
        let mut sunset = vice;
        sunset.bg_canvas = Color32::from_rgb(0x14, 0x0B, 0x09);
        sunset.bg_surface_1 = Color32::from_rgb(0x22, 0x13, 0x10);
        sunset.bg_surface_2 = Color32::from_rgb(0x2F, 0x1B, 0x16);

        let mut ocean = vice;
        ocean.bg_canvas = Color32::from_rgb(0x07, 0x12, 0x1A);
        ocean.bg_surface_1 = Color32::from_rgb(0x0E, 0x1E, 0x2B);
        ocean.bg_surface_2 = Color32::from_rgb(0x16, 0x2C, 0x3D);

        let mut obsidian = vice;
        obsidian.bg_canvas = Color32::from_rgb(0x08, 0x09, 0x0D);
        obsidian.bg_surface_1 = Color32::from_rgb(0x12, 0x14, 0x1B);
        obsidian.bg_surface_2 = Color32::from_rgb(0x1B, 0x1F, 0x29);

        let mut light = vice;
        light.dark_mode = false;
        light.bg_canvas = Color32::from_rgb(0xF8, 0xF8, 0xFC);
        light.bg_rail = Color32::from_rgb(0xEF, 0xF0, 0xF7);
        light.bg_surface_1 = Color32::from_rgb(0xE8, 0xE9, 0xF2);
        light.bg_surface_2 = Color32::from_rgb(0xDC, 0xDD, 0xEA);
        light.text_primary = Color32::from_rgb(0x12, 0x12, 0x1C);
        light.text_secondary = Color32::from_rgb(0x3A, 0x3A, 0x4E);
        light.text_muted = Color32::from_rgb(0x66, 0x66, 0x7A);

        vec![
            ("vice-noir", vice),
            ("leonida-sunset", sunset),
            ("vice-ocean", ocean),
            ("midnight-obsidian", obsidian),
            ("light-theme", light),
        ]
    }

    #[test]
    fn high_contrast_enforces_wcag_aaa_across_all_palettes_and_cvd_modes() {
        for (name, base) in sample_palettes() {
            for &mode in ColorblindMode::ALL {
                let prefs = AccessibilityPrefs {
                    colorblind_mode: mode,
                    high_contrast: true,
                    ..Default::default()
                };
                let eff = resolve_effective_palette(&base, &prefs);
                for (tier, col) in [
                    ("text_primary", eff.text_primary),
                    ("text_secondary", eff.text_secondary),
                    ("text_muted", eff.text_muted),
                    ("accent_mint", eff.accent_mint),
                    ("accent_gold", eff.accent_gold),
                    ("accent_crimson", eff.accent_crimson),
                    ("accent_teal", eff.accent_teal),
                    ("accent_pink", eff.accent_pink),
                ] {
                    let cr = contrast_ratio(col, eff.bg_surface_1);
                    assert!(
                        cr >= 7.0,
                        "WCAG AAA failed for {name}/{mode:?}/{tier}: contrast={cr:.2} (< 7.0)"
                    );
                }
            }
        }
    }

    #[test]
    fn achromatopsia_outputs_strict_monochrome_with_stepped_luminance() {
        let base = ThemePalette::vice_noir();
        for hc in [false, true] {
            let prefs = AccessibilityPrefs {
                colorblind_mode: ColorblindMode::Achromatopsia,
                high_contrast: hc,
                ..Default::default()
            };
            let eff = resolve_effective_palette(&base, &prefs);
            for col in [
                eff.bg_canvas,
                eff.bg_rail,
                eff.bg_surface_1,
                eff.bg_surface_2,
                eff.border_subtle,
                eff.border_strong,
                eff.text_primary,
                eff.text_secondary,
                eff.text_muted,
                eff.accent_mint,
                eff.accent_gold,
                eff.accent_crimson,
                eff.accent_teal,
                eff.accent_pink,
                eff.cta_left,
                eff.cta_mid,
                eff.cta_right,
            ] {
                assert_eq!(col.r(), col.g(), "Expected grayscale R==G for {col:?}");
                assert_eq!(col.g(), col.b(), "Expected grayscale G==B for {col:?}");
            }
            assert!(relative_luminance(eff.bg_surface_2) > relative_luminance(eff.bg_surface_1));
            assert!(relative_luminance(eff.bg_surface_1) > relative_luminance(eff.bg_canvas));
        }
    }

    #[test]
    fn protanopia_and_deuteranopia_remap_red_green_semantics_distinctly() {
        let base = ThemePalette::vice_noir();
        for mode in [ColorblindMode::Protanopia, ColorblindMode::Deuteranopia] {
            let eff = resolve_effective_palette(
                &base,
                &AccessibilityPrefs {
                    colorblind_mode: mode,
                    ..Default::default()
                },
            );
            // Mint (OK) must shift into blue-dominant sky/azure; Crimson (Err) into red/orange-dominant vermilion
            assert!(eff.accent_mint.b() > eff.accent_mint.r(), "{mode:?} OK should be blue-leaning");
            assert!(eff.accent_crimson.r() > eff.accent_crimson.b(), "{mode:?} Err should be warm-leaning");
            // Gold (Warn) should have strong green+red (yellow) and higher luminance than Err
            assert!(relative_luminance(eff.accent_gold) > relative_luminance(eff.accent_crimson));
            assert_ne!(eff.accent_mint, eff.accent_crimson);
            assert_ne!(eff.accent_mint, eff.accent_gold);
            assert_ne!(eff.accent_gold, eff.accent_crimson);
        }
    }

    #[test]
    fn daltonize_color_transforms_red_green_and_preserves_none() {
        let red = Color32::from_rgb(0xFF, 0x30, 0x30);
        let green = Color32::from_rgb(0x30, 0xE0, 0x40);
        assert_eq!(daltonize_color(red, ColorblindMode::None), red);
        let mono = daltonize_color(red, ColorblindMode::Achromatopsia);
        assert_eq!(mono.r(), mono.g());
        assert_eq!(mono.g(), mono.b());
        let prot_r = daltonize_color(red, ColorblindMode::Protanopia);
        let prot_g = daltonize_color(green, ColorblindMode::Protanopia);
        assert_ne!(prot_r, prot_g);
    }

    #[test]
    fn accessibility_prefs_normalize_clamps_ui_scale_and_handles_legacy_json() {
        // Legacy launcher-prefs.json without an `accessibility` field must deserialize cleanly
        let legacy_json = r#"{"schema":"gta6hust.launcher_prefs.v1","lock_larp_rr_env":false}"#;
        let parsed: crate::core::prefs::LauncherPrefs = serde_json::from_str(legacy_json).unwrap();
        assert!(parsed.accessibility.is_default());
        assert_eq!(parsed.accessibility.ui_scale, 1.0);

        let extreme_low = AccessibilityPrefs {
            ui_scale: 0.10,
            ..Default::default()
        }
        .normalized();
        assert_eq!(extreme_low.ui_scale, crate::core::prefs::UI_SCALE_MIN);

        let extreme_high = AccessibilityPrefs {
            ui_scale: 9.99,
            ..Default::default()
        }
        .normalized();
        assert_eq!(extreme_high.ui_scale, crate::core::prefs::UI_SCALE_MAX);

        let nan_scale = AccessibilityPrefs {
            ui_scale: f32::NAN,
            ..Default::default()
        }
        .normalized();
        assert_eq!(nan_scale.ui_scale, 1.0);
    }
}
