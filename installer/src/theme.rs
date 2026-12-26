use egui::{Color32, CornerRadius, FontFamily, FontId, Rect, Response, Sense, Stroke, Ui, Vec2, Visuals};
use std::sync::Arc;

// === GTA VI Official Cover Palette ("Vice Noir") ===
pub const BG_CANVAS: Color32 = Color32::from_rgb(0x0D, 0x08, 0x16);
pub const BG_RAIL: Color32 = Color32::from_rgb(0x13, 0x0D, 0x21);
pub const BG_SURFACE_1: Color32 = Color32::from_rgb(0x1A, 0x12, 0x2B);
pub const BG_SURFACE_2: Color32 = Color32::from_rgb(0x24, 0x19, 0x3B);
pub const BG_SURFACE_3: Color32 = Color32::from_rgb(0x2F, 0x21, 0x4C);
pub const BG_INPUT: Color32 = Color32::from_rgb(0x14, 0x0D, 0x23);

pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(0x2E, 0x21, 0x45);
pub const BORDER_STRONG: Color32 = Color32::from_rgb(0x46, 0x34, 0x66);
pub const BORDER_PINK_GLOW: Color32 = Color32::from_rgb(0xB8, 0x3B, 0x7A);

pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(0xF8, 0xF2, 0xFF);
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(0xBC, 0xAE, 0xD1);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(0x82, 0x72, 0x9B);

pub const ACCENT_PINK: Color32 = Color32::from_rgb(0xF2, 0x49, 0x98);
pub const ACCENT_CORAL: Color32 = Color32::from_rgb(0xFF, 0x6B, 0x5B);
pub const ACCENT_GOLD: Color32 = Color32::from_rgb(0xFF, 0xAD, 0x42);
pub const ACCENT_TEAL: Color32 = Color32::from_rgb(0x22, 0xD3, 0xC5);
pub const ACCENT_MINT: Color32 = Color32::from_rgb(0x3D, 0xDC, 0x97);
pub const ACCENT_CRIMSON: Color32 = Color32::from_rgb(0xFF, 0x4D, 0x6D);

pub const RADIUS_SM: u8 = 6;
pub const RADIUS_MD: u8 = 10;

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

pub fn apply_vice_noir_theme(ctx: &egui::Context) {
    let mut visuals = Visuals::dark();
    visuals.dark_mode = true;
    visuals.override_text_color = Some(TEXT_PRIMARY);
    visuals.panel_fill = BG_CANVAS;
    visuals.window_fill = BG_SURFACE_1;
    visuals.extreme_bg_color = BG_INPUT;
    visuals.faint_bg_color = BG_SURFACE_1;
    visuals.hyperlink_color = ACCENT_TEAL;
    visuals.warn_fg_color = ACCENT_GOLD;
    visuals.error_fg_color = ACCENT_CRIMSON;

    visuals.selection.bg_fill = with_alpha(ACCENT_PINK, 70);
    visuals.selection.stroke = Stroke::new(1.0, ACCENT_PINK);

    visuals.widgets.noninteractive.bg_fill = BG_SURFACE_1;
    visuals.widgets.noninteractive.weak_bg_fill = BG_SURFACE_1;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER_SUBTLE);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT_SECONDARY);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(RADIUS_SM);

    visuals.widgets.inactive.bg_fill = BG_SURFACE_2;
    visuals.widgets.inactive.weak_bg_fill = BG_SURFACE_2;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER_SUBTLE);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT_PRIMARY);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(RADIUS_SM);

    visuals.widgets.hovered.bg_fill = BG_SURFACE_3;
    visuals.widgets.hovered.weak_bg_fill = BG_SURFACE_3;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, BORDER_PINK_GLOW);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.2, TEXT_PRIMARY);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(RADIUS_SM);

    visuals.widgets.active.bg_fill = with_alpha(ACCENT_PINK, 55);
    visuals.widgets.active.weak_bg_fill = with_alpha(ACCENT_PINK, 55);
    visuals.widgets.active.bg_stroke = Stroke::new(1.2, ACCENT_PINK);
    visuals.widgets.active.fg_stroke = Stroke::new(1.5, TEXT_PRIMARY);
    visuals.widgets.active.corner_radius = CornerRadius::same(RADIUS_SM);

    ctx.set_theme(egui::Theme::Dark);
    let mut style = (*ctx.style_of(egui::Theme::Dark)).clone();
    style.visuals = visuals;
    style.spacing.item_spacing = Vec2::new(8.0, 8.0);
    style.spacing.button_padding = Vec2::new(12.0, 6.0);
    style.spacing.scroll.bar_width = 7.0;
    style.spacing.scroll.floating = false;

    style
        .text_styles
        .insert(egui::TextStyle::Heading, font_semibold(18.0));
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
        .insert(egui::TextStyle::Monospace, font_mono(11.5));

    ctx.set_style_of(egui::Theme::Dark, style);
}

pub fn register_windows_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let fonts_dir = std::env::var_os("SystemRoot")
        .map(|s| std::path::PathBuf::from(s).join("Fonts"))
        .unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows\Fonts"));

    let load_font = |names: &[&str]| -> Option<Vec<u8>> {
        for name in names {
            let p = fonts_dir.join(name);
            if let Ok(bytes) = std::fs::read(&p) {
                return Some(bytes);
            }
        }
        None
    };

    if let Some(regular) = load_font(&["segoeui.ttf", "SegUIVar.ttf", "arial.ttf"]) {
        fonts.font_data.insert(
            "win_segoe_ui".to_owned(),
            Arc::new(egui::FontData::from_owned(regular)),
        );
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "win_segoe_ui".to_owned());
    }

    if let Some(semibold) = load_font(&["seguisb.ttf", "segoeuib.ttf", "segoeui.ttf"]) {
        fonts.font_data.insert(
            "win_segoe_semibold".to_owned(),
            Arc::new(egui::FontData::from_owned(semibold)),
        );
        let mut chain = vec!["win_segoe_semibold".to_owned()];
        if let Some(prop) = fonts.families.get(&FontFamily::Proportional) {
            for f in prop {
                if f != "win_segoe_semibold" {
                    chain.push(f.clone());
                }
            }
        }
        fonts
            .families
            .insert(FontFamily::Name("semibold".into()), chain);
    } else {
        let fallback = fonts
            .families
            .get(&FontFamily::Proportional)
            .cloned()
            .unwrap_or_default();
        fonts
            .families
            .insert(FontFamily::Name("semibold".into()), fallback);
    }

    if let Some(mono) = load_font(&["CascadiaMono.ttf", "consola.ttf", "cour.ttf"]) {
        fonts.font_data.insert(
            "win_mono".to_owned(),
            Arc::new(egui::FontData::from_owned(mono)),
        );
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .insert(0, "win_mono".to_owned());
    }

    ctx.set_fonts(fonts);
}

/// Extract a PNG frame (preferring 64x64 or 48x48) from embedded `assets/icon.ico`.
pub fn extract_window_icon_from_ico(ico_bytes: &[u8]) -> Option<egui::IconData> {
    let (rgba, width, height) = decode_best_png_from_ico(ico_bytes, 64)?;
    Some(egui::IconData {
        rgba,
        width,
        height,
    })
}

/// Extract a crisp color image (preferring 256x256 or 64x64) for the Setup sidebar badge.
pub fn extract_badge_image_from_ico(ico_bytes: &[u8]) -> Option<egui::ColorImage> {
    let (rgba, width, height) = decode_best_png_from_ico(ico_bytes, 256)?;
    Some(egui::ColorImage::from_rgba_unmultiplied(
        [width as usize, height as usize],
        &rgba,
    ))
}

fn decode_best_png_from_ico(ico_bytes: &[u8], prefer_dim: u32) -> Option<(Vec<u8>, u32, u32)> {
    if ico_bytes.len() < 6 {
        return None;
    }
    let count = u16::from_le_bytes([ico_bytes[4], ico_bytes[5]]) as usize;
    if ico_bytes.len() < 6 + count * 16 {
        return None;
    }

    let mut best: Option<(i32, &[u8])> = None;
    for i in 0..count {
        let base = 6 + i * 16;
        let raw_w = ico_bytes[base];
        let dim = if raw_w == 0 { 256u32 } else { raw_w as u32 };
        let size = u32::from_le_bytes([
            ico_bytes[base + 8],
            ico_bytes[base + 9],
            ico_bytes[base + 10],
            ico_bytes[base + 11],
        ]) as usize;
        let offset = u32::from_le_bytes([
            ico_bytes[base + 12],
            ico_bytes[base + 13],
            ico_bytes[base + 14],
            ico_bytes[base + 15],
        ]) as usize;

        if offset + size <= ico_bytes.len() && size >= 8 {
            let slice = &ico_bytes[offset..offset + size];
            if &slice[..4] == b"\x89PNG" {
                let score = -(dim as i32 - prefer_dim as i32).abs();
                if best.map(|(s, _)| score > s).unwrap_or(true) {
                    best = Some((score, slice));
                }
            }
        }
    }

    let (_, png_bytes) = best?;
    let dyn_img = image::load_from_memory_with_format(png_bytes, image::ImageFormat::Png).ok()?;
    let rgba = dyn_img.to_rgba8();
    let (w, h) = rgba.dimensions();
    Some((rgba.into_raw(), w, h))
}

/// Primary Vice-Noir sunset CTA button (disabled-aware).
pub fn primary_cta_button(ui: &mut Ui, label: &str, enabled: bool, min_width: f32) -> Response {
    let desired = Vec2::new(min_width.max(120.0), 34.0);
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(desired, sense);
    let painter = ui.painter();

    let (fill, border, text_color) = if !enabled {
        (BG_SURFACE_2, BORDER_SUBTLE, TEXT_MUTED)
    } else if response.is_pointer_button_down_on() {
        (ACCENT_CORAL, ACCENT_GOLD, Color32::WHITE)
    } else if response.hovered() {
        (Color32::from_rgb(0xFF, 0x5B, 0xA8), ACCENT_GOLD, Color32::WHITE)
    } else {
        (ACCENT_PINK, with_alpha(ACCENT_GOLD, 160), Color32::WHITE)
    };

    painter.rect(
        rect,
        CornerRadius::same(RADIUS_SM),
        fill,
        Stroke::new(1.0, border),
        egui::StrokeKind::Inside,
    );

    if enabled {
        let sheen = Rect::from_min_max(
            rect.min,
            egui::pos2(rect.max.x, rect.min.y + rect.height() * 0.45),
        );
        painter.rect_filled(sheen, CornerRadius::same(RADIUS_SM), with_alpha(ACCENT_CORAL, 45));
    }

    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        font_semibold(13.5),
        text_color,
    );

    response
}

pub fn danger_cta_button(ui: &mut Ui, label: &str, enabled: bool, min_width: f32) -> Response {
    let desired = Vec2::new(min_width.max(120.0), 34.0);
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(desired, sense);
    let painter = ui.painter();

    let (fill, border, text_color) = if !enabled {
        (BG_SURFACE_2, BORDER_SUBTLE, TEXT_MUTED)
    } else if response.hovered() {
        (Color32::from_rgb(0xFF, 0x62, 0x7E), ACCENT_GOLD, Color32::WHITE)
    } else {
        (ACCENT_CRIMSON, with_alpha(Color32::WHITE, 70), Color32::WHITE)
    };

    painter.rect(
        rect,
        CornerRadius::same(RADIUS_SM),
        fill,
        Stroke::new(1.0, border),
        egui::StrokeKind::Inside,
    );
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        font_semibold(13.5),
        text_color,
    );
    response
}

#[cfg(windows)]
pub fn apply_dark_vice_titlebar(frame: &eframe::Frame) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use std::ffi::c_void;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{DWMWINDOWATTRIBUTE, DwmSetWindowAttribute};
    use windows_core::BOOL;

    const DWMWA_USE_IMMERSIVE_DARK_MODE: DWMWINDOWATTRIBUTE = DWMWINDOWATTRIBUTE(20);
    const DWMWA_CAPTION_COLOR: DWMWINDOWATTRIBUTE = DWMWINDOWATTRIBUTE(35);
    const DWMWA_TEXT_COLOR: DWMWINDOWATTRIBUTE = DWMWINDOWATTRIBUTE(36);
    const CAPTION_COLOR_VICE_NOIR: u32 = 0x0021_0D13;
    const CAPTION_TEXT_COLOR: u32 = 0x00FF_F2F8;

    let Ok(handle) = frame.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(h) = handle.as_raw() else {
        return;
    };
    let hwnd = HWND(h.hwnd.get() as *mut c_void);
    unsafe {
        let dark = BOOL(1);
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&dark as *const BOOL).cast(),
            std::mem::size_of::<BOOL>() as u32,
        );
        let caption = CAPTION_COLOR_VICE_NOIR;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_CAPTION_COLOR,
            (&caption as *const u32).cast(),
            std::mem::size_of::<u32>() as u32,
        );
        let text = CAPTION_TEXT_COLOR;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_TEXT_COLOR,
            (&text as *const u32).cast(),
            std::mem::size_of::<u32>() as u32,
        );
    }
}

#[cfg(not(windows))]
pub fn apply_dark_vice_titlebar(_frame: &eframe::Frame) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_ico_decodes_window_icon_and_badge() {
        let icon = extract_window_icon_from_ico(crate::payload::ICON_ICO_BYTES)
            .expect("window icon must decode");
        assert!(icon.width >= 32 && icon.height >= 32);

        let badge = extract_badge_image_from_ico(crate::payload::ICON_ICO_BYTES)
            .expect("badge image must decode");
        assert!(badge.resolution()[0] >= 32 && badge.resolution()[1] >= 32);
    }
}
