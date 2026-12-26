use crate::native_ui::theme;
use egui::{
    Align2, Color32, CornerRadius, Frame, Margin, Mesh, Painter, Pos2, Rect, Response, RichText,
    Sense, Shape, Stroke, StrokeKind, TextureHandle, Ui, Vec2, epaint::Vertex,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadgeTone {
    Pink,
    Coral,
    Gold,
    Violet,
    Teal,
    Mint,
    Crimson,
    Muted,
    Neutral,
}

impl BadgeTone {
    pub fn accent(self) -> Color32 {
        match self {
            BadgeTone::Pink => theme::accent_pink(),
            BadgeTone::Coral => theme::accent_coral(),
            BadgeTone::Gold => theme::accent_gold(),
            BadgeTone::Violet => theme::accent_violet(),
            BadgeTone::Teal => theme::accent_teal(),
            BadgeTone::Mint => theme::accent_mint(),
            BadgeTone::Crimson => theme::accent_crimson(),
            BadgeTone::Muted => theme::text_muted(),
            BadgeTone::Neutral => theme::text_secondary(),
        }
    }

    pub fn fill(self) -> Color32 {
        match self {
            BadgeTone::Muted => theme::with_alpha(theme::bg_surface_3(), 180),
            BadgeTone::Neutral => theme::bg_surface_2(),
            other => theme::with_alpha(other.accent(), 36),
        }
    }

    pub fn border(self) -> Color32 {
        match self {
            BadgeTone::Muted | BadgeTone::Neutral => theme::border_subtle(),
            other => theme::with_alpha(other.accent(), 110),
        }
    }
}

/// Custom GPU vertex-colored **GTA VI Sunset Gradient** CTA button
/// (`#F24998 -> #FF6B5B -> #FFAD42`).
pub fn gradient_cta_button(
    ui: &mut Ui,
    label: &str,
    sublabel: Option<&str>,
    min_size: Vec2,
    enabled: bool,
) -> Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(min_size, sense);

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let hovered = enabled && resp.hovered();
        let pressed = enabled && resp.is_pointer_button_down_on();

        let base_left = theme::cta_left();
        let base_mid = theme::cta_mid();
        let base_right = theme::cta_right();

        let (c_left, c_mid, c_right) = if !enabled {
            let s3 = theme::bg_surface_3();
            let s2 = theme::bg_surface_2();
            (
                lerp_color32(s3, s2, 0.2),
                lerp_color32(s3, s2, 0.55),
                s2,
            )
        } else if pressed {
            (
                darken_color(base_left, 0.14),
                darken_color(base_mid, 0.14),
                darken_color(base_right, 0.14),
            )
        } else if hovered {
            (
                lighten_color(base_left, 0.14),
                lighten_color(base_mid, 0.14),
                lighten_color(base_right, 0.14),
            )
        } else {
            (base_left, base_mid, base_right)
        };

        // Subtle outer glow on hover
        if hovered {
            painter.rect_filled(
                rect.expand(2.0),
                CornerRadius::same(12),
                theme::with_alpha(base_left, 45),
            );
        }

        // True rounded-corner 3-stop horizontal gradient mesh (zero square corner bleed)
        paint_rounded_horizontal_3stop_gradient(painter, rect, 10.0, c_left, c_mid, c_right);

        // Crisp rounded border overlay
        painter.rect_stroke(
            rect,
            CornerRadius::same(10),
            Stroke::new(
                if hovered { 1.4 } else { 1.0 },
                if enabled {
                    Color32::from_rgba_unmultiplied(255, 255, 255, if hovered { 110 } else { 55 })
                } else {
                    theme::border_subtle()
                },
            ),
            StrokeKind::Inside,
        );

        let text_color = if enabled {
            contrast_text_on(c_mid)
        } else {
            theme::text_muted()
        };

        if let Some(sub) = sublabel {
            painter.text(
                Pos2::new(rect.center().x, rect.center().y - 7.5),
                Align2::CENTER_CENTER,
                label,
                theme::font_semibold(14.5),
                text_color,
            );
            painter.text(
                Pos2::new(rect.center().x, rect.center().y + 9.5),
                Align2::CENTER_CENTER,
                sub,
                theme::font_body(11.0),
                theme::with_alpha(text_color, 210),
            );
        } else {
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                label,
                theme::font_semibold(14.0),
                text_color,
            );
        }
    }

    if enabled && resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

fn lighten_color(c: Color32, amount: f32) -> Color32 {
    lerp_color32(c, Color32::WHITE, amount.clamp(0.0, 1.0))
}

fn darken_color(c: Color32, amount: f32) -> Color32 {
    lerp_color32(c, Color32::BLACK, amount.clamp(0.0, 1.0))
}

fn contrast_text_on(bg: Color32) -> Color32 {
    let luma = 0.2126 * (bg.r() as f32) + 0.7152 * (bg.g() as f32) + 0.0722 * (bg.b() as f32);
    if luma >= 120.0 {
        Color32::from_rgb(0x11, 0x08, 0x1A)
    } else {
        Color32::from_rgb(0xFC, 0xFA, 0xFF)
    }
}

fn lerp_color32(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| -> u8 { ((x as f32) + ((y as f32) - (x as f32)) * t).round() as u8 };
    Color32::from_rgba_unmultiplied(
        mix(a.r(), b.r()),
        mix(a.g(), b.g()),
        mix(a.b(), b.b()),
        mix(a.a(), b.a()),
    )
}

fn sample_3stop(left: Color32, mid: Color32, right: Color32, t: f32) -> Color32 {
    if t <= 0.5 {
        lerp_color32(left, mid, t * 2.0)
    } else {
        lerp_color32(mid, right, (t - 0.5) * 2.0)
    }
}

fn paint_rounded_horizontal_3stop_gradient(
    painter: &Painter,
    rect: Rect,
    radius: f32,
    left: Color32,
    mid: Color32,
    right: Color32,
) {
    let r = radius.min(rect.width() * 0.5).min(rect.height() * 0.5);
    let segs_per_corner = 6usize;
    let mut ring: Vec<Pos2> = Vec::with_capacity(segs_per_corner * 4 + 4);
    let corners = [
        (Pos2::new(rect.right() - r, rect.top() + r), -std::f32::consts::FRAC_PI_2, 0.0_f32),
        (Pos2::new(rect.right() - r, rect.bottom() - r), 0.0_f32, std::f32::consts::FRAC_PI_2),
        (Pos2::new(rect.left() + r, rect.bottom() - r), std::f32::consts::FRAC_PI_2, std::f32::consts::PI),
        (Pos2::new(rect.left() + r, rect.top() + r), std::f32::consts::PI, std::f32::consts::PI * 1.5),
    ];
    for (center, a0, a1) in corners {
        for s in 0..=segs_per_corner {
            let a = a0 + (a1 - a0) * (s as f32 / segs_per_corner as f32);
            ring.push(Pos2::new(center.x + r * a.cos(), center.y + r * a.sin()));
        }
    }

    let w = rect.width().max(1.0);
    let mut mesh = Mesh::default();
    let uv = Pos2::ZERO;
    mesh.vertices.push(Vertex {
        pos: rect.center(),
        uv,
        color: mid,
    });
    for p in &ring {
        let t = ((p.x - rect.left()) / w).clamp(0.0, 1.0);
        mesh.vertices.push(Vertex {
            pos: *p,
            uv,
            color: sample_3stop(left, mid, right, t),
        });
    }
    let n = ring.len() as u32;
    for i in 0..n {
        let next = if i + 1 == n { 0 } else { i + 1 };
        mesh.indices.push(0);
        mesh.indices.push(1 + i);
        mesh.indices.push(1 + next);
    }
    painter.add(Shape::mesh(mesh));
}

/// Crisp GPU-painted vector icon for Left Rail navigation (zero font-glyph tofu).
pub fn paint_nav_icon(
    painter: &Painter,
    center: Pos2,
    route: crate::native_ui::state::Route,
    color: Color32,
) {
    use crate::native_ui::state::Route;
    let stroke = Stroke::new(1.5, color);
    match route {
        Route::Home => {
            // Play triangle
            let pts = vec![
                Pos2::new(center.x - 4.0, center.y - 5.5),
                Pos2::new(center.x + 5.5, center.y),
                Pos2::new(center.x - 4.0, center.y + 5.5),
            ];
            painter.add(Shape::convex_polygon(pts, color, Stroke::NONE));
        }
        Route::Runners => {
            // Stacked layers / runner chevron
            let top = [
                Pos2::new(center.x, center.y - 5.5),
                Pos2::new(center.x + 6.0, center.y - 2.0),
                Pos2::new(center.x, center.y + 1.5),
                Pos2::new(center.x - 6.0, center.y - 2.0),
                Pos2::new(center.x, center.y - 5.5),
            ];
            painter.add(Shape::line(top.to_vec(), stroke));
            let bot = [
                Pos2::new(center.x - 5.5, center.y + 2.0),
                Pos2::new(center.x, center.y + 5.5),
                Pos2::new(center.x + 5.5, center.y + 2.0),
            ];
            painter.add(Shape::line(bot.to_vec(), stroke));
        }
        Route::Graphics => {
            // 3 horizontal sliders with knobs
            for (dy, kx) in [(-4.0_f32, -2.0_f32), (0.0, 2.5), (4.0, -1.0)] {
                painter.line_segment(
                    [
                        Pos2::new(center.x - 6.0, center.y + dy),
                        Pos2::new(center.x + 6.0, center.y + dy),
                    ],
                    Stroke::new(1.3, color),
                );
                painter.circle_filled(Pos2::new(center.x + kx, center.y + dy), 2.1, color);
            }
        }
        Route::Controls => {
            // Tactile keycap / controller outline
            let r = Rect::from_center_size(center, Vec2::new(12.5, 9.5));
            painter.rect_stroke(r, CornerRadius::same(3), stroke, StrokeKind::Inside);
            painter.circle_filled(Pos2::new(center.x - 3.0, center.y), 1.3, color);
            painter.circle_filled(Pos2::new(center.x + 3.0, center.y - 1.5), 1.2, color);
            painter.circle_filled(Pos2::new(center.x + 3.0, center.y + 1.5), 1.2, color);
        }
        Route::Mods => {
            // 2x2 modular package grid
            for dx in [-3.4_f32, 3.4] {
                for dy in [-3.4_f32, 3.4] {
                    let r = Rect::from_center_size(
                        Pos2::new(center.x + dx, center.y + dy),
                        Vec2::splat(4.6),
                    );
                    painter.rect_stroke(
                        r,
                        CornerRadius::same(1),
                        Stroke::new(1.3, color),
                        StrokeKind::Inside,
                    );
                }
            }
        }
        Route::Saves => {
            // Crisp save disk / vault outline (outer body + top shutter + bottom label)
            let outer = Rect::from_center_size(center, Vec2::new(12.0, 12.0));
            painter.rect_stroke(outer, CornerRadius::same(2), stroke, StrokeKind::Inside);
            let shutter = Rect::from_min_max(
                Pos2::new(center.x - 3.2, center.y - 6.0),
                Pos2::new(center.x + 2.4, center.y - 1.5),
            );
            painter.rect_stroke(
                shutter,
                CornerRadius::same(1),
                Stroke::new(1.2, color),
                StrokeKind::Inside,
            );
            let label = Rect::from_min_max(
                Pos2::new(center.x - 3.6, center.y + 1.0),
                Pos2::new(center.x + 3.6, center.y + 5.8),
            );
            painter.rect_stroke(
                label,
                CornerRadius::same(1),
                Stroke::new(1.2, color),
                StrokeKind::Inside,
            );
        }
        Route::PortWatch => {
            // PortWatch VI circular progress ring + telemetry sweep arc + center dot
            painter.circle_stroke(center, 6.2, Stroke::new(1.3, theme::with_alpha(color, 110)));
            let segs = 12usize;
            let mut arc_pts = Vec::with_capacity(segs + 1);
            for i in 0..=segs {
                let a = -std::f32::consts::FRAC_PI_2
                    + (std::f32::consts::PI * 1.45) * (i as f32 / segs as f32);
                arc_pts.push(Pos2::new(center.x + 6.2 * a.cos(), center.y + 6.2 * a.sin()));
            }
            painter.add(Shape::line(arc_pts, Stroke::new(2.0, color)));
            painter.circle_filled(center, 2.0, color);
        }
        Route::Diagnostics => {
            // Heartbeat / pulse line inside frame
            let pts = vec![
                Pos2::new(center.x - 6.5, center.y + 1.0),
                Pos2::new(center.x - 3.0, center.y + 1.0),
                Pos2::new(center.x - 1.2, center.y - 4.5),
                Pos2::new(center.x + 1.4, center.y + 4.5),
                Pos2::new(center.x + 3.2, center.y - 0.5),
                Pos2::new(center.x + 6.5, center.y - 0.5),
            ];
            painter.add(Shape::line(pts, stroke));
        }
        Route::Settings => {
            // Crisp GPU vector gear icon (inner hub + 6 radial teeth)
            painter.circle_stroke(center, 3.2, Stroke::new(1.5, color));
            for i in 0..6 {
                let angle = (i as f32) * std::f32::consts::FRAC_PI_3;
                let cos = angle.cos();
                let sin = angle.sin();
                painter.line_segment(
                    [
                        Pos2::new(center.x + cos * 4.4, center.y + sin * 4.4),
                        Pos2::new(center.x + cos * 6.5, center.y + sin * 6.5),
                    ],
                    Stroke::new(1.7, color),
                );
            }
        }
    }
}

pub fn secondary_button(ui: &mut Ui, label: &str) -> Response {
    let btn = egui::Button::new(
        RichText::new(label)
            .font(theme::font_semibold(12.5))
            .color(theme::text_primary()),
    )
    .fill(theme::bg_surface_2())
    .stroke(Stroke::new(1.0, theme::border_strong()))
    .corner_radius(CornerRadius::same(8));
    ui.add(btn)
}

pub fn accent_button(ui: &mut Ui, label: &str, tone: BadgeTone) -> Response {
    let btn = egui::Button::new(
        RichText::new(label)
            .font(theme::font_semibold(12.5))
            .color(tone.accent()),
    )
    .fill(tone.fill())
    .stroke(Stroke::new(1.0, tone.border()))
    .corner_radius(CornerRadius::same(8));
    ui.add(btn)
}

pub fn danger_button(ui: &mut Ui, label: &str) -> Response {
    accent_button(ui, label, BadgeTone::Crimson)
}

pub fn ghost_button(ui: &mut Ui, label: &str) -> Response {
    let btn = egui::Button::new(
        RichText::new(label)
            .font(theme::font_body(12.5))
            .color(theme::text_secondary()),
    )
    .fill(Color32::TRANSPARENT)
    .stroke(Stroke::NONE)
    .corner_radius(CornerRadius::same(6));
    ui.add(btn)
}

pub fn pill_badge(ui: &mut Ui, text: &str, tone: BadgeTone) {
    Frame::new()
        .fill(tone.fill())
        .stroke(Stroke::new(1.0, tone.border()))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(8, 2))
        .show(ui, |ui| {
            ui.label(
                RichText::new(text)
                    .font(theme::font_semibold(11.0))
                    .color(tone.accent()),
            );
        });
}

pub fn card_frame() -> Frame {
    Frame::new()
        .fill(theme::bg_surface_1())
        .stroke(Stroke::new(1.0, theme::border_subtle()))
        .corner_radius(CornerRadius::same(theme::RADIUS_MD))
        .inner_margin(Margin::same(14))
}

pub fn surface_card<R>(ui: &mut Ui, add_contents: impl FnOnce(&mut Ui) -> R) -> egui::InnerResponse<R> {
    card_frame().show(ui, add_contents)
}

/// Card with Hustler F10-style 3px vertical left accent bar.
pub fn accent_card<R>(
    ui: &mut Ui,
    accent: Color32,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> egui::InnerResponse<R> {
    let resp = card_frame().show(ui, add_contents);
    let r = resp.response.rect;
    let bar = Rect::from_min_max(
        Pos2::new(r.left() + 1.0, r.top() + 8.0),
        Pos2::new(r.left() + 4.0, r.bottom() - 8.0),
    );
    ui.painter()
        .rect_filled(bar, CornerRadius::same(2), accent);
    resp
}

pub fn section_header(ui: &mut Ui, title: &str, subtitle: Option<&str>) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.label(
            RichText::new(title)
                .font(theme::font_display(16.0))
                .color(theme::text_primary()),
        );
        if let Some(sub) = subtitle {
            ui.label(
                RichText::new(sub)
                    .font(theme::font_body(12.0))
                    .color(theme::text_muted()),
            );
        }
    });
}

/// Smooth tactile toggle switch (Vice Teal when ON, Obsidian when OFF).
pub fn toggle_switch(ui: &mut Ui, value: &mut bool, enabled: bool) -> Response {
    let desired = Vec2::new(38.0, 20.0);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, mut resp) = ui.allocate_exact_size(desired, sense);
    if enabled && resp.clicked() {
        *value = !*value;
        resp.mark_changed();
    }

    if ui.is_rect_visible(rect) {
        let how_on = ui.ctx().animate_bool_responsive(resp.id, *value);
        let painter = ui.painter();
        let radius = rect.height() * 0.5;
        let bg = if !enabled {
            theme::bg_surface_2()
        } else if *value {
            theme::with_alpha(theme::accent_teal(), 195)
        } else {
            theme::bg_surface_3()
        };
        let border = if enabled && resp.hovered() {
            theme::border_pink_glow()
        } else if *value && enabled {
            theme::accent_teal()
        } else {
            theme::border_strong()
        };
        painter.rect_filled(rect, CornerRadius::same(radius as u8), bg);
        painter.rect_stroke(
            rect,
            CornerRadius::same(radius as u8),
            Stroke::new(1.0, border),
            StrokeKind::Inside,
        );
        let cx = egui::lerp((rect.left() + radius)..=(rect.right() - radius), how_on);
        let thumb_color = if enabled {
            theme::text_primary()
        } else {
            theme::text_muted()
        };
        painter.circle_filled(Pos2::new(cx, rect.center().y), radius - 3.0, thumb_color);
    }

    if enabled && resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

/// Crisp segmented pill control. Returns `true` if `current` changed.
pub fn segmented_control<T: PartialEq + Copy>(
    ui: &mut Ui,
    current: &mut T,
    options: &[(T, &str)],
    enabled: bool,
) -> bool {
    let mut changed = false;
    Frame::new()
        .fill(theme::bg_input())
        .stroke(Stroke::new(1.0, theme::border_subtle()))
        .corner_radius(CornerRadius::same(9))
        .inner_margin(Margin::same(3))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                for &(val, label) in options {
                    let selected = *current == val;
                    let fill = if selected {
                        theme::with_alpha(theme::accent_pink(), 52)
                    } else {
                        Color32::TRANSPARENT
                    };
                    let stroke = if selected {
                        Stroke::new(1.0, theme::with_alpha(theme::accent_pink(), 165))
                    } else {
                        Stroke::NONE
                    };
                    let txt_col = if !enabled {
                        theme::text_muted()
                    } else if selected {
                        theme::text_primary()
                    } else {
                        theme::text_secondary()
                    };
                    let btn = egui::Button::new(
                        RichText::new(label)
                            .font(theme::font_semibold(12.0))
                            .color(txt_col),
                    )
                    .fill(fill)
                    .stroke(stroke)
                    .corner_radius(CornerRadius::same(7));
                    let resp = ui.add_enabled(enabled, btn);
                    if resp.clicked() && !selected {
                        *current = val;
                        changed = true;
                    }
                }
            });
        });
    changed
}

/// Informational / warning / error callout banner with optional right-aligned CTA button.
/// Returns `true` if the action button was clicked.
pub fn callout_banner(
    ui: &mut Ui,
    tone: BadgeTone,
    title: &str,
    body: &str,
    action_label: Option<&str>,
) -> bool {
    let mut clicked = false;
    Frame::new()
        .fill(tone.fill())
        .stroke(Stroke::new(1.0, tone.border()))
        .corner_radius(CornerRadius::same(9))
        .inner_margin(Margin::symmetric(12, 9))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(
                        RichText::new(title)
                            .font(theme::font_semibold(12.5))
                            .color(tone.accent()),
                    );
                    if !body.is_empty() {
                        ui.label(
                            RichText::new(body)
                                .font(theme::font_body(12.0))
                                .color(theme::text_secondary()),
                        );
                    }
                });
                if let Some(act) = action_label {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if accent_button(ui, act, tone).clicked() {
                            clicked = true;
                        }
                    });
                }
            });
        });
    clicked
}

/// Tactile beveled keycap chip for Controls Lab & Mod Hotkeys.
pub fn keycap_chip(ui: &mut Ui, text: &str, highlight: Option<Color32>) -> Response {
    let stroke_col = highlight.unwrap_or(theme::border_strong());
    let fill_col = highlight
        .map(|c| theme::with_alpha(c, 35))
        .unwrap_or(theme::bg_surface_3());
    let btn = egui::Button::new(
        RichText::new(text)
            .font(theme::font_mono(12.0))
            .color(highlight.unwrap_or(theme::text_primary())),
    )
    .fill(fill_col)
    .stroke(Stroke::new(1.0, stroke_col))
    .corner_radius(CornerRadius::same(6));
    ui.add(btn)
}

pub fn empty_state(
    ui: &mut Ui,
    title: &str,
    description: &str,
    action_label: Option<&str>,
) -> bool {
    let mut clicked = false;
    surface_card(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.vertical_centered(|ui| {
            ui.add_space(16.0);
            ui.label(
                RichText::new(title)
                    .font(theme::font_display(15.5))
                    .color(theme::text_primary()),
            );
            ui.add_space(4.0);
            ui.label(
                RichText::new(description)
                    .font(theme::font_body(12.5))
                    .color(theme::text_muted()),
            );
            if let Some(lbl) = action_label {
                ui.add_space(12.0);
                if secondary_button(ui, lbl).clicked() {
                    clicked = true;
                }
            }
            ui.add_space(16.0);
        });
    });
    clicked
}

pub fn loading_spinner_row(ui: &mut Ui, label: &str) {
    ui.horizontal(|ui| {
        ui.spinner();
        ui.label(
            RichText::new(label)
                .font(theme::font_body(13.0))
                .color(theme::text_secondary()),
        );
    });
}

/// Paints a GPU texture with CSS `object-fit: cover` UV cropping so cover artwork never
/// stretches or squashes at any aspect ratio (`focal_y` in `0.0..=1.0`, e.g. `0.42` for splash).
pub fn paint_cover_image_cropped(
    painter: &Painter,
    rect: Rect,
    tex: &TextureHandle,
    focal_y: f32,
    rounding: CornerRadius,
) {
    let img_sz = tex.resolution_vec2();
    if img_sz.x <= 0.0 || img_sz.y <= 0.0 || rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    let img_aspect = img_sz.x / img_sz.y;
    let rect_aspect = rect.width() / rect.height();

    let uv = if img_aspect > rect_aspect {
        // Image is wider than box -> crop horizontally (centered)
        let frac_w = (rect_aspect / img_aspect).clamp(0.05, 1.0);
        let pad_x = (1.0 - frac_w) * 0.5;
        Rect::from_min_max(Pos2::new(pad_x, 0.0), Pos2::new(1.0 - pad_x, 1.0))
    } else {
        // Image is taller than box -> crop vertically around `focal_y`
        let frac_h = (img_aspect / rect_aspect).clamp(0.05, 1.0);
        let slack = 1.0 - frac_h;
        let top = (slack * focal_y.clamp(0.0, 1.0)).clamp(0.0, slack);
        Rect::from_min_max(Pos2::new(0.0, top), Pos2::new(1.0, top + frac_h))
    };

    painter.image(tex.id(), rect, uv, Color32::WHITE);
    // Crisp border to round off visual silhouette cleanly
    painter.rect_stroke(
        rect,
        rounding,
        Stroke::new(1.0, theme::border_subtle()),
        StrokeKind::Inside,
    );
}

/// Smooth vertical gradient scrim (e.g. bottom edge dark fade behind Launch Hero CTA).
pub fn paint_vertical_scrim(
    painter: &Painter,
    rect: Rect,
    top_alpha: u8,
    bottom_alpha: u8,
    base_rgb: Color32,
) {
    let top_col = theme::with_alpha(base_rgb, top_alpha);
    let bot_col = theme::with_alpha(base_rgb, bottom_alpha);
    let mut mesh = Mesh::default();
    let uv = Pos2::ZERO;
    mesh.vertices = vec![
        Vertex { pos: rect.left_top(), uv, color: top_col },
        Vertex { pos: rect.right_top(), uv, color: top_col },
        Vertex { pos: rect.left_bottom(), uv, color: bot_col },
        Vertex { pos: rect.right_bottom(), uv, color: bot_col },
    ];
    mesh.indices = vec![0, 1, 2, 1, 3, 2];
    painter.add(Shape::mesh(mesh));
}
