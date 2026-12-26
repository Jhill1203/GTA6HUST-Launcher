use crate::native_ui::state::{DiffConfirmContext, SharedAppState};
use crate::native_ui::widgets::BadgeTone;
use crate::native_ui::{theme, widgets};
use egui::{Align2, Area, Color32, CornerRadius, Id, Order, RichText, ScrollArea, Stroke, Vec2, Window};
use serde_json::json;

/// Global Unsaved Diff / Dirty-Close / Launch-with-Dirty confirmation modal.
pub fn show(ctx: &egui::Context, state: &mut SharedAppState) {
    let Some(req) = state.diff_confirm.clone() else {
        return;
    };

    // Subtle full-window modal dim backdrop
    let screen = ctx.content_rect();
    Area::new(Id::unique("diff_confirm_backdrop"))
        .fixed_pos(screen.min)
        .order(Order::Middle)
        .fade_in(false)
        .show(ctx, |ui| {
            ui.painter().rect_filled(
                screen,
                CornerRadius::ZERO,
                Color32::from_black_alpha(crate::native_ui::accessibility::modal_scrim_alpha()),
            );
        });

    let total = state.total_dirty_count();
    let (title, subtitle, primary_label, discard_label) = match req.context {
        DiffConfirmContext::WindowClose => (
            "Unsaved Changes Before Closing",
            "You have pending edits across studio views. Save them before exiting?",
            "Save All & Exit",
            "Discard & Exit",
        ),
        DiffConfirmContext::LaunchGame { .. } => (
            "Unsaved Changes Before Launching",
            "Save pending edits now so they apply to this launch?",
            "Save All & Launch",
            "Launch Without Saving",
        ),
        DiffConfirmContext::ViewChanges => (
            "Review Pending Changes",
            "Inspect staged changes before writing to disk.",
            "Save All Changes",
            "Discard All",
        ),
    };

    let mut close_modal = false;
    let modal_frame = egui::Frame::window(&ctx.style_of(egui::Theme::Dark))
        .fill(theme::bg_surface_1())
        .stroke(Stroke::new(1.2, theme::border_pink_glow()))
        .corner_radius(CornerRadius::same(theme::RADIUS_LG));

    Window::new(format!("{title} ({total})"))
        .id(Id::unique("diff_confirm_modal_win"))
        .frame(modal_frame)
        .collapsible(false)
        .resizable(false)
        .fade_in(false)
        .order(Order::Foreground)
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .fixed_size(Vec2::new(620.0, 420.0))
        .show(ctx, |ui| {
            ui.label(
                RichText::new(subtitle)
                    .font(theme::font_body(13.0))
                    .color(theme::text_secondary()),
            );
            ui.add_space(8.0);

            widgets::callout_banner(
                ui,
                BadgeTone::Teal,
                "Atomic Backup Protection",
                "Every save writes via temp file + sync + atomic rename and snapshots previous files into .launcher\\backups\\.",
                None,
            );
            ui.add_space(10.0);

            ScrollArea::vertical()
                .id_salt("diff_confirm_scroll")
                .max_height(215.0)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if state.dirty_drafts.is_empty() {
                        ui.label(
                            RichText::new("No pending changes.")
                                .font(theme::font_body(12.5))
                                .color(theme::text_muted()),
                        );
                    }
                    for draft in state.dirty_drafts.values() {
                        widgets::surface_card(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(&draft.label)
                                        .font(theme::font_semibold(13.0))
                                        .color(theme::text_primary()),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        widgets::pill_badge(
                                            ui,
                                            &format!("{} pending", draft.count),
                                            BadgeTone::Gold,
                                        );
                                    },
                                );
                            });
                            if !draft.summary_lines.is_empty() {
                                ui.add_space(4.0);
                                for line in draft.summary_lines.iter().take(24) {
                                    let col = if line.starts_with('+') {
                                        theme::accent_mint()
                                    } else if line.starts_with('-') {
                                        theme::accent_crimson()
                                    } else if line.contains("->") {
                                        theme::accent_teal()
                                    } else {
                                        theme::text_secondary()
                                    };
                                    ui.label(
                                        RichText::new(line)
                                            .font(theme::font_mono(11.4))
                                            .color(col),
                                    );
                                }
                                if draft.summary_lines.len() > 24 {
                                    ui.label(
                                        RichText::new(format!(
                                            "... and {} more change(s)",
                                            draft.summary_lines.len() - 24
                                        ))
                                        .font(theme::font_mono(11.0))
                                        .color(theme::text_muted()),
                                    );
                                }
                            }
                        });
                        ui.add_space(6.0);
                    }
                });

            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if widgets::danger_button(ui, discard_label).clicked() {
                    match req.context {
                        DiffConfirmContext::WindowClose => {
                            state.dirty_drafts.clear();
                            state
                                .app_ctx
                                .dirty
                                .store(false, std::sync::atomic::Ordering::Relaxed);
                            state.rpc.call(
                                "global:confirm_close",
                                "app:confirm_close",
                                json!({ "force": true }),
                            );
                        }
                        DiffConfirmContext::LaunchGame { mode } => {
                            state.pending_discard_all = true;
                            state.dirty_drafts.clear();
                            state
                                .app_ctx
                                .dirty
                                .store(false, std::sync::atomic::Ordering::Relaxed);
                            state.request_launch(mode);
                        }
                        DiffConfirmContext::ViewChanges => {
                            state.pending_discard_all = true;
                        }
                    }
                    close_modal = true;
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if widgets::gradient_cta_button(
                        ui,
                        primary_label,
                        None,
                        Vec2::new(168.0, 34.0),
                        true,
                    )
                    .clicked()
                    {
                        state.pending_save_all_then_action = Some(req.context);
                        close_modal = true;
                    }
                    if widgets::ghost_button(ui, "Cancel").clicked() {
                        if req.context == DiffConfirmContext::WindowClose {
                            state.rpc.call(
                                "global:confirm_close",
                                "app:confirm_close",
                                json!({ "force": false }),
                            );
                        }
                        close_modal = true;
                    }
                });
            });
        });

    if close_modal {
        state.diff_confirm = None;
    }
}
