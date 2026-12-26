use egui::{Color32, CornerRadius, FontFamily, FontId, Shadow, Stroke, Visuals};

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

// Official "VI" Sunset & Ocean Accents
pub const ACCENT_PINK: Color32 = Color32::from_rgb(0xF2, 0x49, 0x98);
pub const ACCENT_CORAL: Color32 = Color32::from_rgb(0xFF, 0x6B, 0x5B);
pub const ACCENT_GOLD: Color32 = Color32::from_rgb(0xFF, 0xAD, 0x42);
pub const ACCENT_VIOLET: Color32 = Color32::from_rgb(0x6C, 0x5C, 0xE7);
pub const ACCENT_TEAL: Color32 = Color32::from_rgb(0x22, 0xD3, 0xC5);
pub const ACCENT_MINT: Color32 = Color32::from_rgb(0x3D, 0xDC, 0x97);
pub const ACCENT_CRIMSON: Color32 = Color32::from_rgb(0xFF, 0x4D, 0x6D);

pub const RAIL_WIDTH: f32 = 236.0;
pub const RADIUS_SM: u8 = 6;
pub const RADIUS_MD: u8 = 10;
pub const RADIUS_LG: u8 = 14;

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

    visuals.window_corner_radius = CornerRadius::same(RADIUS_LG);
    visuals.window_stroke = Stroke::new(1.0, BORDER_STRONG);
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

    visuals.widgets.open.bg_fill = BG_SURFACE_3;
    visuals.widgets.open.weak_bg_fill = BG_SURFACE_3;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0, ACCENT_TEAL);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0, TEXT_PRIMARY);
    visuals.widgets.open.corner_radius = CornerRadius::same(RADIUS_SM);

    ctx.set_theme(egui::Theme::Dark);
    let mut style = (*ctx.style_of(egui::Theme::Dark)).clone();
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

    ctx.set_style_of(egui::Theme::Dark, style);
}
