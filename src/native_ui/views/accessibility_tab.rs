use crate::core::prefs::{AccessibilityPrefs, ColorblindMode, UI_SCALE_PRESETS};
use crate::native_ui::bridge::RpcResponseMsg;
use crate::native_ui::state::SharedAppState;
use crate::native_ui::theme::ThemePalette;
use crate::native_ui::widgets::BadgeTone;
use crate::native_ui::{accessibility, theme, widgets};
use egui::{
    Align2, Color32, CornerRadius, Frame, Margin, RichText, ScrollArea, Stroke, StrokeKind, Ui,
    Vec2,
};
use serde_json::json;

/// Applies updated `AccessibilityPrefs` live on the UI context and persists them asynchronously
/// via `settings:set_accessibility` (works even while the game is running).
pub fn commit_accessibility_change(
    ctx: &egui::Context,
    state: &mut SharedAppState,
    next: AccessibilityPrefs,
) {
    let norm = next.normalized();
    state.prefs.accessibility = norm.clone();
    theme::apply_accessibility_prefs(ctx, &norm);
    state.rpc.call(
        "a11y:set",
        "settings:set_accessibility",
        json!({ "accessibility": norm }),
    );
    ctx.request_repaint();
}

/// Restores all accessibility preferences to defaults live and persists via `settings:reset_accessibility`.
pub fn reset_accessibility(ctx: &egui::Context, state: &mut SharedAppState) {
    let defaults = AccessibilityPrefs::default();
    state.prefs.accessibility = defaults.clone();
    theme::apply_accessibility_prefs(ctx, &defaults);
    state
        .rpc
        .call("a11y:reset", "settings:reset_accessibility", json!({}));
    ctx.request_repaint();
}

/// Handles async responses for `a11y:set` and `a11y:reset` RPC calls.
pub fn handle_accessibility_rpc(
    ctx: &egui::Context,
    msg: &RpcResponseMsg,
    state: &mut SharedAppState,
) -> bool {
    match msg.tag.as_str() {
        "a11y:set" => {
            match &msg.result {
                Ok(val) => {
                    if let Some(a_val) = val.get("accessibility") {
                        if let Ok(a11y) =
                            serde_json::from_value::<AccessibilityPrefs>(a_val.clone())
                        {
                            let norm = a11y.normalized();
                            state.prefs.accessibility = norm.clone();
                            theme::apply_accessibility_prefs(ctx, &norm);
                        }
                    }
                }
                Err(err) => {
                    state.push_toast(
                        BadgeTone::Crimson,
                        "Could Not Save Accessibility Setting",
                        &err.message,
                    );
                }
            }
            true
        }
        "a11y:reset" => {
            match &msg.result {
                Ok(val) => {
                    let a11y = val
                        .get("accessibility")
                        .and_then(|v| serde_json::from_value::<AccessibilityPrefs>(v.clone()).ok())
                        .unwrap_or_default()
                        .normalized();
                    state.prefs.accessibility = a11y.clone();
                    theme::apply_accessibility_prefs(ctx, &a11y);
                    state.push_toast(
                        BadgeTone::Mint,
                        "Accessibility Reset",
                        "Restored default color palette, zoom (100%), contrast, and motion settings.",
                    );
                }
                Err(err) => {
                    state.push_toast(
                        BadgeTone::Crimson,
                        "Accessibility Reset Failed",
                        &err.message,
                    );
                }
            }
            true
        }
        _ => false,
    }
}

/// Dedicated **Settings -> Accessibility** tab entry point (designed for 1-line integration inside `SettingsView`).
pub fn render_accessibility_tab(ui: &mut Ui, state: &mut SharedAppState) {
    let ctx = ui.ctx().clone();
    let mut draft = state.prefs.accessibility.normalized();
    let mut changed_persist = false;
    let mut want_reset_all = false;

    let base_pal = theme::base_palette();
    let effective_pal = accessibility::resolve_effective_palette(&base_pal, &draft);
    let active_count = draft.active_feature_count();

    ScrollArea::vertical()
        .id_salt("a11y_settings_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());

            // ── Header Bar ───────────────────────────────────────────────────────
            let hdr_avail = ui.available_width();
            ui.horizontal(|ui| {
                let left_w = (hdr_avail - 310.0).max(280.0);
                ui.allocate_ui_with_layout(
                    Vec2::new(left_w, 0.0),
                    egui::Layout::top_down(egui::Align::LEFT),
                    |ui| {
                        widgets::section_header(
                            ui,
                            "Accessibility Suite",
                            Some("Color-vision adaptation, semantic labels, UI zoom, WCAG AAA contrast, focus rings, motion, and AccessKit."),
                        );
                    },
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let reset_enabled = !draft.is_default();
                    if ui
                        .add_enabled(
                            reset_enabled,
                            egui::Button::new(
                                RichText::new("Reset Defaults")
                                    .font(theme::font_semibold(12.0))
                                    .color(if reset_enabled {
                                        theme::text_primary()
                                    } else {
                                        theme::text_muted()
                                    }),
                            )
                            .fill(theme::bg_surface_2())
                            .stroke(Stroke::new(
                                accessibility::border_stroke_width(),
                                theme::border_strong(),
                            ))
                            .corner_radius(CornerRadius::same(8)),
                        )
                        .clicked()
                    {
                        want_reset_all = true;
                    }

                    if active_count == 0 {
                        widgets::pill_badge(ui, "Defaults Active", BadgeTone::Neutral);
                    } else {
                        widgets::pill_badge(
                            ui,
                            &format!("{active_count} Enhancement{} Active", if active_count == 1 { "" } else { "s" }),
                            BadgeTone::Mint,
                        );
                    }
                });
            });

            ui.add_space(10.0);

            // ── 1. Color Vision Deficiency (Colorblind Modes) + Live Preview ────
            widgets::accent_card(ui, theme::accent_teal(), |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Color Vision Deficiency (Colorblind Mode)")
                            .font(theme::font_display(14.5))
                            .color(theme::text_primary()),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let mode_tone = if draft.colorblind_mode == ColorblindMode::None {
                            BadgeTone::Neutral
                        } else {
                            BadgeTone::Teal
                        };
                        widgets::pill_badge(ui, draft.colorblind_mode.label(), mode_tone);
                    });
                });
                ui.add_space(4.0);
                ui.label(
                    RichText::new(draft.colorblind_mode.description())
                        .font(theme::font_body(12.0))
                        .color(theme::text_secondary()),
                );
                ui.add_space(8.0);

                let mode_opts: [(ColorblindMode, &str); 5] = [
                    (ColorblindMode::None, "None (Default)"),
                    (ColorblindMode::Protanopia, "Protanopia"),
                    (ColorblindMode::Deuteranopia, "Deuteranopia"),
                    (ColorblindMode::Tritanopia, "Tritanopia"),
                    (ColorblindMode::Achromatopsia, "Achromatopsia"),
                ];
                if widgets::segmented_control(ui, &mut draft.colorblind_mode, &mode_opts, true) {
                    changed_persist = true;
                }

                if draft.colorblind_mode == ColorblindMode::Achromatopsia && !draft.semantic_symbols {
                    ui.add_space(8.0);
                    if widgets::callout_banner(
                        ui,
                        BadgeTone::Gold,
                        "Tip: Pair Monochrome with Semantic Status Labels",
                        "Adding explicit [OK], [WARN], [ERR], [LOCK], and [LIVE] tags ensures critical states stay unmistakable in grayscale.",
                        Some("Enable Semantic Labels"),
                    ) {
                        draft.semantic_symbols = true;
                        changed_persist = true;
                    }
                }

                ui.add_space(10.0);

                // Side-by-side Original vs Adapted Live Swatch Comparison Strip
                ui.label(
                    RichText::new("LIVE PALETTE & ANSI LOG COMPARISON")
                        .font(theme::font_semibold(10.5))
                        .color(theme::text_muted()),
                );
                ui.add_space(4.0);

                let preview_w = ui.available_width();
                let stacked = preview_w < 680.0;
                let show_symbols_adapted = draft.semantic_symbols;
                let hc_adapted = draft.high_contrast;
                let cb_mode = draft.colorblind_mode;
                let adapted_heading = format!(
                    "Adapted Active ({}{})",
                    cb_mode.short_label(),
                    if hc_adapted { " + High Contrast" } else { "" }
                );

                if stacked {
                    render_palette_preview_panel(
                        ui,
                        "Original Theme Palette",
                        &base_pal,
                        false,
                        false,
                        ColorblindMode::None,
                    );
                    ui.add_space(6.0);
                    render_palette_preview_panel(
                        ui,
                        &adapted_heading,
                        &effective_pal,
                        show_symbols_adapted,
                        hc_adapted,
                        cb_mode,
                    );
                } else {
                    ui.columns(2, |cols| {
                        render_palette_preview_panel(
                            &mut cols[0],
                            "Original Theme Palette",
                            &base_pal,
                            false,
                            false,
                            ColorblindMode::None,
                        );
                        render_palette_preview_panel(
                            &mut cols[1],
                            &adapted_heading,
                            &effective_pal,
                            show_symbols_adapted,
                            hc_adapted,
                            cb_mode,
                        );
                    });
                }
            });

            ui.add_space(10.0);

            // ── 2. UI Zoom / Text Scaling ───────────────────────────────────────
            widgets::surface_card(ui, |ui| {
                ui.set_min_width(ui.available_width());
                let pct = (draft.ui_scale * 100.0).round() as u32;
                let content_rect = ctx.content_rect();
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("UI Zoom & Text Scaling")
                            .font(theme::font_display(14.5))
                            .color(theme::text_primary()),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        widgets::pill_badge(
                            ui,
                            &format!(
                                "{pct}% · {}×{} logical",
                                content_rect.width().round() as u32,
                                content_rect.height().round() as u32
                            ),
                            if pct == 100 {
                                BadgeTone::Neutral
                            } else {
                                BadgeTone::Teal
                            },
                        );
                    });
                });
                ui.add_space(3.0);
                ui.label(
                    RichText::new("Scales all fonts, controls, and icons live via egui native DPI zoom (safely clamped 85%–160% so 1280×800 layouts stay clean).")
                        .font(theme::font_body(12.0))
                        .color(theme::text_secondary()),
                );
                ui.add_space(8.0);

                // Quick Preset Chips: 90%, 100%, 110%, 125%, 140%, 150%
                ui.horizontal_wrapped(|ui| {
                    for &preset in UI_SCALE_PRESETS {
                        let p_pct = (preset * 100.0).round() as u32;
                        let selected = (draft.ui_scale - preset).abs() < 0.015;
                        let btn = egui::Button::new(
                            RichText::new(format!("{p_pct}%"))
                                .font(theme::font_semibold(12.0))
                                .color(if selected {
                                    theme::text_primary()
                                } else {
                                    theme::text_secondary()
                                }),
                        )
                        .selected(selected)
                        .fill(if selected {
                            theme::with_alpha(theme::accent_pink(), 70)
                        } else {
                            theme::bg_surface_2()
                        })
                        .stroke(Stroke::new(
                            accessibility::border_stroke_width(),
                            if selected {
                                theme::accent_pink()
                            } else {
                                theme::border_strong()
                            },
                        ))
                        .corner_radius(CornerRadius::same(7));

                        if ui.add(btn).clicked() && !selected {
                            draft.ui_scale = preset;
                            changed_persist = true;
                        }
                    }

                    ui.add_space(8.0);

                    let mut slider_val = draft.ui_scale.clamp(0.90, 1.50);
                    let slider = egui::Slider::new(&mut slider_val, 0.90..=1.50)
                        .step_by(0.05)
                        .fixed_decimals(2)
                        .custom_formatter(|v, _| format!("{}%", (v * 100.0).round() as u32))
                        .text("Fine Zoom");
                    let resp = ui.add(slider);
                    if resp.changed() {
                        draft.ui_scale = (slider_val * 100.0).round() / 100.0;
                        // Preview zoom immediately without disk-write spam while dragging
                        state.prefs.accessibility.ui_scale = draft.ui_scale;
                        theme::apply_accessibility_prefs(&ctx, &draft);
                    }
                    if resp.drag_stopped() || resp.lost_focus() {
                        changed_persist = true;
                    }

                    if pct != 100 && widgets::ghost_button(ui, "Reset 100%").clicked() {
                        draft.ui_scale = 1.0;
                        changed_persist = true;
                    }
                });
            });

            ui.add_space(10.0);

            // ── 3. Semantic Labels, Contrast, Focus, Motion & Spacing Toggles ───
            widgets::surface_card(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.label(
                    RichText::new("Visual, Focus, Motion & Motor Ergonomics")
                        .font(theme::font_display(14.5))
                        .color(theme::text_primary()),
                );
                ui.add_space(6.0);

                // Toggle 1: Semantic Non-Color Status Labels
                let sem_on = draft.semantic_symbols;
                if render_a11y_toggle_row(
                    ui,
                    "Colorblind-Safe Semantic Labels",
                    "Prefixes status pills, alerts, and callouts with crisp [OK], [WARN], [ERR], [LOCK], and [LIVE] text markers so critical states never rely on color alone.",
                    &mut draft.semantic_symbols,
                    Some(if sem_on { "[OK] Enabled" } else { "Color Only" }),
                    if sem_on { BadgeTone::Mint } else { BadgeTone::Neutral },
                ) {
                    changed_persist = true;
                }

                ui.separator();

                // Toggle 2: High-Contrast Boost
                let muted_cr = accessibility::contrast_ratio(
                    effective_pal.text_muted,
                    effective_pal.bg_surface_1,
                );
                let cr_badge = format!(
                    "Muted {muted_cr:.1}:1 ({})",
                    if muted_cr >= 7.0 { "WCAG AAA" } else if muted_cr >= 4.5 { "WCAG AA" } else { "Std" }
                );
                if render_a11y_toggle_row(
                    ui,
                    "High-Contrast Boost (WCAG AAA)",
                    "Deepens canvas/surface separation, thickens borders to 1.5px, darkens modal scrims, and lifts every text & accent tier to >= 7.0:1 contrast.",
                    &mut draft.high_contrast,
                    Some(&cr_badge),
                    if muted_cr >= 7.0 { BadgeTone::Mint } else { BadgeTone::Neutral },
                ) {
                    changed_persist = true;
                }

                ui.separator();

                // Toggle 3: Enhanced Focus Outlines
                let focus_on = draft.strong_focus_rings;
                if render_a11y_toggle_row(
                    ui,
                    "Enhanced Focus Outlines (2.5px)",
                    "Paints bold high-contrast dual-stroke focus rings around keyboard (Tab / Shift+Tab) and controller-focused controls across every view and modal.",
                    &mut draft.strong_focus_rings,
                    Some(if focus_on { "2.5px Dual-Stroke" } else { "Standard" }),
                    if focus_on { BadgeTone::Teal } else { BadgeTone::Neutral },
                ) {
                    changed_persist = true;
                }

                ui.separator();

                // Toggle 4: Reduced Motion
                let motion_on = draft.reduced_motion;
                if render_a11y_toggle_row(
                    ui,
                    "Reduced Motion",
                    "Sets animation_time = 0.0, disables smooth scroll/switch transitions, and replaces GPU loading spinners with static \"Loading...\" labels (zero animation repaints).",
                    &mut draft.reduced_motion,
                    Some(if motion_on { "Static · 0 Repaints" } else { "Animated" }),
                    if motion_on { BadgeTone::Teal } else { BadgeTone::Neutral },
                ) {
                    changed_persist = true;
                }

                ui.separator();

                // Toggle 5: Relaxed Spacing & Larger Click Targets
                let spacing_on = draft.relaxed_spacing;
                if render_a11y_toggle_row(
                    ui,
                    "Relaxed Spacing & Larger Click Targets",
                    "Expands spacing between controls, button padding, toggle switches, Left Rail navigation rows, and scrollbars for comfortable reading and motor targeting.",
                    &mut draft.relaxed_spacing,
                    Some(if spacing_on { "Generous Targets" } else { "Compact" }),
                    if spacing_on { BadgeTone::Teal } else { BadgeTone::Neutral },
                ) {
                    changed_persist = true;
                }
            });

            ui.add_space(10.0);

            // ── 4. Screen Reader & Assistive Technology Status ───────────────────
            widgets::surface_card(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Screen Reader & Assistive Technology")
                                    .font(theme::font_display(14.0))
                                    .color(theme::text_primary()),
                            );
                            widgets::pill_badge(
                                ui,
                                "AccessKit UIA Active",
                                BadgeTone::Mint,
                            );
                        });
                        ui.label(
                            RichText::new("Native Windows UI Automation tree is active via AccessKit. Custom GPU buttons, toggle switches, navigation tabs, disclosure chevrons, and status badges expose semantic roles & live states for Windows Narrator, NVDA, and JAWS.")
                                .font(theme::font_body(12.0))
                                .color(theme::text_secondary()),
                        );
                    });
                });
            });

            ui.add_space(10.0);
        });

    if want_reset_all {
        reset_accessibility(&ctx, state);
    } else if changed_persist {
        commit_accessibility_change(&ctx, state, draft);
    }
}

fn render_a11y_toggle_row(
    ui: &mut Ui,
    title: &str,
    description: &str,
    value: &mut bool,
    badge: Option<&str>,
    badge_tone: BadgeTone,
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        let right_reserve = 175.0;
        let text_w = (ui.available_width() - right_reserve).max(220.0);
        ui.allocate_ui_with_layout(
            Vec2::new(text_w, 0.0),
            egui::Layout::top_down(egui::Align::LEFT),
            |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(
                    RichText::new(title)
                        .font(theme::font_semibold(13.0))
                        .color(theme::text_primary()),
                );
                ui.label(
                    RichText::new(description)
                        .font(theme::font_body(11.5))
                        .color(theme::text_muted()),
                );
            },
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if widgets::toggle_switch_labeled(ui, title, value, true).changed() {
                changed = true;
            }
            if let Some(b) = badge {
                ui.add_space(6.0);
                widgets::pill_badge(ui, b, badge_tone);
            }
        });
    });
    changed
}

fn render_palette_preview_panel(
    ui: &mut Ui,
    heading: &str,
    pal: &ThemePalette,
    with_symbols: bool,
    high_contrast: bool,
    cb_mode: ColorblindMode,
) {
    let stroke_w = if high_contrast { 1.5 } else { 1.0 };
    let text_cr = accessibility::contrast_ratio(pal.text_primary, pal.bg_surface_1);
    let muted_cr = accessibility::contrast_ratio(pal.text_muted, pal.bg_surface_1);

    Frame::new()
        .fill(pal.bg_canvas)
        .stroke(Stroke::new(stroke_w, pal.border_strong))
        .corner_radius(CornerRadius::same(9))
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(heading)
                            .font(theme::font_semibold(12.0))
                            .color(pal.text_primary),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("Text {text_cr:.1}:1 · Muted {muted_cr:.1}:1"))
                                .font(theme::font_mono(10.0))
                                .color(pal.text_muted),
                        );
                    });
                });

                // Status pills comparison row
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(5.0, 4.0);
                    let pills: [(&str, &str, Color32); 5] = [
                        ("Ready", "[OK]", pal.accent_mint),
                        ("Caution", "[WARN]", pal.accent_gold),
                        ("Blocked", "[ERR]", pal.accent_crimson),
                        ("Series X", "[LIVE]", pal.accent_teal),
                        ("Active", "", pal.accent_pink),
                    ];
                    let fill_alpha = if high_contrast { 64 } else { 36 };
                    let border_alpha = if high_contrast { 215 } else { 120 };
                    for (lbl, sym, col) in pills {
                        let txt = if with_symbols && !sym.is_empty() {
                            format!("{sym} {lbl}")
                        } else {
                            lbl.to_string()
                        };
                        Frame::new()
                            .fill(theme::with_alpha(col, fill_alpha))
                            .stroke(Stroke::new(stroke_w, theme::with_alpha(col, border_alpha)))
                            .corner_radius(CornerRadius::same(11))
                            .inner_margin(Margin::symmetric(7, 2))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(txt)
                                        .font(theme::font_semibold(10.5))
                                        .color(col),
                                );
                            });
                    }
                });

                // Mini CTA gradient bar + ANSI log sample
                ui.horizontal_wrapped(|ui| {
                    let cta_size = Vec2::new(108.0, 24.0);
                    let (rect, _) = ui.allocate_exact_size(cta_size, egui::Sense::hover());
                    widgets::paint_rounded_horizontal_3stop_gradient(
                        ui.painter(),
                        rect,
                        6.0,
                        pal.cta_left,
                        pal.cta_mid,
                        pal.cta_right,
                    );
                    let cta_txt = accessibility::auto_contrast_text(pal.cta_mid);
                    ui.painter().text(
                        rect.center(),
                        Align2::CENTER_CENTER,
                        "PLAY GTA VI",
                        theme::font_semibold(10.5),
                        cta_txt,
                    );
                    ui.painter().rect_stroke(
                        rect,
                        CornerRadius::same(6),
                        Stroke::new(stroke_w, theme::with_alpha(Color32::WHITE, 90)),
                        StrokeKind::Inside,
                    );

                    // Compact ANSI log swatch strip showing adapted log colors
                    Frame::new()
                        .fill(pal.bg_rail)
                        .stroke(Stroke::new(stroke_w, pal.border_subtle))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(Margin::symmetric(7, 4))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                let blue = accessibility::daltonize_color(
                                    Color32::from_rgb(0x74, 0xB9, 0xFF),
                                    cb_mode,
                                );
                                let blue = if high_contrast {
                                    accessibility::ensure_contrast(blue, pal.bg_rail, 7.0)
                                } else {
                                    blue
                                };
                                ui.label(
                                    RichText::new("OK")
                                        .font(theme::font_mono(10.0))
                                        .color(pal.accent_mint),
                                );
                                ui.label(
                                    RichText::new("WARN")
                                        .font(theme::font_mono(10.0))
                                        .color(pal.accent_gold),
                                );
                                ui.label(
                                    RichText::new("ERR")
                                        .font(theme::font_mono(10.0))
                                        .color(pal.accent_crimson),
                                );
                                ui.label(
                                    RichText::new("LOG")
                                        .font(theme::font_mono(10.0))
                                        .color(blue),
                                );
                            });
                        });
                });
            });
        });
}
