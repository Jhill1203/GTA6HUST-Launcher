use crate::native_ui::state::SharedAppState;
use crate::native_ui::theme;
use crate::native_ui::widgets::{self, BadgeTone};
use crate::services::monitors::MonitorInfo;
use egui::{
    Align2, Color32, CornerRadius, Frame, Margin, Pos2, Rect, RichText, Sense, Stroke, StrokeKind,
    Ui, Vec2,
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProjectedMonitorBox {
    pub index: usize,
    pub rect: Rect,
}

/// Projects all monitors' real Win32 virtual-desktop `(x, y, width, height)` rectangles into
/// `canvas_rect` preserving aspect ratios and exact relative multi-monitor topology (including
/// negative coordinates such as left-of-primary `x = -1920`).
pub fn project_monitors_to_canvas(monitors: &[MonitorInfo], canvas_rect: Rect) -> Vec<ProjectedMonitorBox> {
    if monitors.is_empty() || canvas_rect.width() <= 16.0 || canvas_rect.height() <= 16.0 {
        return Vec::new();
    }

    let mut min_x = i64::MAX;
    let mut min_y = i64::MAX;
    let mut max_x = i64::MIN;
    let mut max_y = i64::MIN;

    for m in monitors {
        let x0 = i64::from(m.x);
        let y0 = i64::from(m.y);
        let x1 = x0 + i64::from(m.width.max(1));
        let y1 = y0 + i64::from(m.height.max(1));
        min_x = min_x.min(x0);
        min_y = min_y.min(y0);
        max_x = max_x.max(x1);
        max_y = max_y.max(y1);
    }

    let total_w = (max_x - min_x).max(1) as f32;
    let total_h = (max_y - min_y).max(1) as f32;

    let pad_x = 26.0_f32.min(canvas_rect.width() * 0.12);
    let pad_top = 18.0_f32.min(canvas_rect.height() * 0.12);
    let pad_bottom = 24.0_f32.min(canvas_rect.height() * 0.16);
    let avail_w = (canvas_rect.width() - pad_x * 2.0).max(40.0);
    let avail_h = (canvas_rect.height() - pad_top - pad_bottom).max(40.0);

    let scale = (avail_w / total_w).min(avail_h / total_h);
    let used_w = total_w * scale;
    let used_h = total_h * scale;

    let origin_x = canvas_rect.left() + pad_x + (avail_w - used_w) * 0.5;
    let origin_y = canvas_rect.top() + pad_top + (avail_h - used_h) * 0.5;

    let gap = if monitors.len() > 1 { 3.0 } else { 0.0 };

    monitors
        .iter()
        .map(|m| {
            let x0 = origin_x + ((i64::from(m.x) - min_x) as f32) * scale;
            let y0 = origin_y + ((i64::from(m.y) - min_y) as f32) * scale;
            let w = (m.width.max(1) as f32 * scale).max(68.0);
            let h = (m.height.max(1) as f32 * scale).max(44.0);
            let raw = Rect::from_min_size(Pos2::new(x0, y0), Vec2::new(w, h));
            let inset = if raw.width() > 90.0 && raw.height() > 54.0 {
                raw.shrink(gap)
            } else {
                raw
            };
            ProjectedMonitorBox {
                index: m.index,
                rect: inset,
            }
        })
        .collect()
}

/// Renders the GTA VI Vice-Noir **"Display & Monitor Target"** card in Graphics Studio ->
/// Display & HDR, featuring the interactive GPU-painted Monitor Topology Map and 1-click swap tools.
pub fn render_monitor_topology_card(ui: &mut Ui, state: &mut SharedAppState) {
    let monitors = state.monitors.monitors.clone();
    let multi = monitors.len() > 1;
    let effective_dev = state.monitors.effective_target_device.clone();
    let target_explicit = state.monitors.target_game_monitor.clone();
    let live_game_dev = state.monitors.live_game_monitor.clone();
    let has_live_hwnd = state.monitors.live_game_hwnd.is_some();

    let mut action_set_monitor: Option<Option<String>> = None;
    let mut action_swap_game = false;
    let mut action_move_live = false;
    let mut action_move_launcher = false;
    let mut action_refresh = false;

    let accent = if target_explicit.is_some() {
        theme::accent_pink()
    } else {
        theme::accent_teal()
    };

    widgets::accent_card(ui, accent, |ui| {
        ui.set_min_width(ui.available_width());

        // 1. Card Header + Live Status Pills
        ui.horizontal_wrapped(|ui| {
            widgets::section_header(
                ui,
                "Display & Monitor Target",
                Some("Click any display below to pick where Grand Theft Auto VI launches or snaps live."),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(ref live_dev) = live_game_dev {
                    let live_idx = monitors
                        .iter()
                        .find(|m| m.device_name.eq_ignore_ascii_case(live_dev))
                        .map(|m| m.index + 1);
                    let lbl = match live_idx {
                        Some(n) => format!("Game Live on #{n}"),
                        None => "Game Window Live".to_string(),
                    };
                    widgets::pill_badge(ui, &lbl, BadgeTone::Pink);
                }

                let target_lbl = if let Some(m) = state.monitors.effective_target() {
                    if target_explicit.is_none() {
                        format!("Target: #{} Primary (Auto)", m.index + 1)
                    } else {
                        format!("Target: #{} ({}x{})", m.index + 1, m.width, m.height)
                    }
                } else {
                    "Target: Primary".to_string()
                };
                widgets::pill_badge(
                    ui,
                    &target_lbl,
                    if target_explicit.is_some() {
                        BadgeTone::Pink
                    } else {
                        BadgeTone::Teal
                    },
                );

                let count_lbl = if multi {
                    format!("{} Displays Connected", monitors.len())
                } else if monitors.len() == 1 {
                    "1 Display Connected".to_string()
                } else {
                    "Detecting Displays...".to_string()
                };
                widgets::pill_badge(
                    ui,
                    &count_lbl,
                    if multi {
                        BadgeTone::Mint
                    } else {
                        BadgeTone::Neutral
                    },
                );
            });
        });

        ui.add_space(10.0);

        // 2. Interactive GPU-Painted Monitor Topology Canvas
        let canvas_w = ui.available_width().max(320.0);
        let canvas_h = if multi { 206.0 } else { 164.0 };

        let (canvas_rect, _) =
            ui.allocate_exact_size(Vec2::new(canvas_w, canvas_h), Sense::hover());

        if ui.is_rect_visible(canvas_rect) {
            let painter = ui.painter();

            // Recessed dark studio surface
            painter.rect_filled(canvas_rect, CornerRadius::same(10), theme::bg_input());
            painter.rect_stroke(
                canvas_rect,
                CornerRadius::same(10),
                Stroke::new(1.0, theme::border_subtle()),
                StrokeKind::Inside,
            );

            // Subtle blueprint dot grid across the recessed topology canvas
            let dot_col = theme::with_alpha(theme::border_strong(), 85);
            let step = 22.0;
            let mut gx = canvas_rect.left() + 14.0;
            while gx < canvas_rect.right() - 10.0 {
                let mut gy = canvas_rect.top() + 14.0;
                while gy < canvas_rect.bottom() - 10.0 {
                    painter.circle_filled(Pos2::new(gx, gy), 1.0, dot_col);
                    gy += step;
                }
                gx += step;
            }

            if monitors.is_empty() {
                painter.text(
                    canvas_rect.center(),
                    Align2::CENTER_CENTER,
                    "Enumerating Windows displays...",
                    theme::font_body(13.0),
                    theme::text_muted(),
                );
            } else {
                let projected = project_monitors_to_canvas(&monitors, canvas_rect);

                for proj in &projected {
                    let Some(mon) = monitors.get(proj.index) else {
                        continue;
                    };
                    let rect = proj.rect;

                    let is_target = effective_dev
                        .as_deref()
                        .is_some_and(|d| d.eq_ignore_ascii_case(&mon.device_name));
                    let is_live_game = live_game_dev
                        .as_deref()
                        .is_some_and(|d| d.eq_ignore_ascii_case(&mon.device_name));

                    let resp = ui.interact(
                        rect,
                        ui.scope_id().with(("monitor_card", &mon.device_name)),
                        Sense::click(),
                    );
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if resp.clicked() {
                        if mon.is_primary {
                            action_set_monitor = Some(None);
                        } else {
                            action_set_monitor = Some(Some(mon.device_name.clone()));
                        }
                    }

                    // Monitor stand foot painted below the bezel
                    let stand_w = (rect.width() * 0.24).clamp(22.0, 56.0);
                    let neck_w = (stand_w * 0.34).clamp(8.0, 18.0);
                    let neck_rect = Rect::from_min_size(
                        Pos2::new(rect.center().x - neck_w * 0.5, rect.bottom()),
                        Vec2::new(neck_w, 6.0),
                    );
                    let base_rect = Rect::from_min_size(
                        Pos2::new(rect.center().x - stand_w * 0.5, rect.bottom() + 5.0),
                        Vec2::new(stand_w, 3.5),
                    );
                    let stand_col = if is_target {
                        theme::with_alpha(theme::accent_teal(), 140)
                    } else {
                        theme::border_strong()
                    };
                    painter.rect_filled(neck_rect, CornerRadius::same(1), stand_col);
                    painter.rect_filled(base_rect, CornerRadius::same(2), stand_col);

                    // Monitor bezel card fill & glow stroke
                    let (fill_col, border_col, border_w) = if is_target && target_explicit.is_some()
                    {
                        (
                            theme::with_alpha(theme::accent_pink(), if resp.hovered() { 48 } else { 34 }),
                            theme::accent_pink(),
                            2.0,
                        )
                    } else if is_target {
                        (
                            theme::with_alpha(theme::accent_teal(), if resp.hovered() { 46 } else { 30 }),
                            theme::accent_teal(),
                            2.0,
                        )
                    } else if resp.hovered() {
                        (theme::bg_surface_3(), theme::border_pink_glow(), 1.5)
                    } else {
                        (theme::bg_surface_1(), theme::border_strong(), 1.1)
                    };

                    if is_target {
                        let glow = if target_explicit.is_some() {
                            theme::accent_pink()
                        } else {
                            theme::accent_teal()
                        };
                        painter.rect_filled(
                            rect.expand(2.0),
                            CornerRadius::same(10),
                            theme::with_alpha(glow, 28),
                        );
                    }

                    painter.rect_filled(rect, CornerRadius::same(8), fill_col);
                    painter.rect_stroke(
                        rect,
                        CornerRadius::same(8),
                        Stroke::new(border_w, border_col),
                        StrokeKind::Inside,
                    );

                    // Top tag row inside bezel (TARGET / PRIMARY / LAUNCHER / LIVE)
                    let mut tag_x = rect.left() + 7.0;
                    let tag_y = rect.top() + 7.0;
                    let max_tag_right = rect.right() - 6.0;

                    if is_target {
                        let tag_col = if target_explicit.is_some() {
                            theme::accent_pink()
                        } else {
                            theme::accent_teal()
                        };
                        let w = paint_mini_tag(
                            painter,
                            Pos2::new(tag_x, tag_y),
                            "TARGET",
                            tag_col,
                            max_tag_right - tag_x,
                        );
                        if w > 0.0 {
                            tag_x += w + 4.0;
                        }
                    }
                    if mon.is_primary {
                        let w = paint_mini_tag(
                            painter,
                            Pos2::new(tag_x, tag_y),
                            "PRIMARY",
                            theme::accent_gold(),
                            max_tag_right - tag_x,
                        );
                        if w > 0.0 {
                            tag_x += w + 4.0;
                        }
                    }
                    if mon.is_launcher_current {
                        let w = paint_mini_tag(
                            painter,
                            Pos2::new(tag_x, tag_y),
                            "LAUNCHER",
                            theme::accent_violet(),
                            max_tag_right - tag_x,
                        );
                        if w > 0.0 {
                            tag_x += w + 4.0;
                        } else {
                            // If top row is full on a smaller monitor, paint LAUNCHER cleanly in bottom-right
                            let _ = paint_mini_tag_right_aligned(
                                painter,
                                Pos2::new(rect.right() - 7.0, rect.bottom() - 21.0),
                                "LAUNCHER",
                                theme::accent_violet(),
                                rect.width() - 14.0,
                            );
                        }
                    }
                    if is_live_game {
                        let w = paint_mini_tag(
                            painter,
                            Pos2::new(tag_x, tag_y),
                            "LIVE",
                            theme::accent_mint(),
                            max_tag_right - tag_x,
                        );
                        if w == 0.0 {
                            let _ = paint_mini_tag(
                                painter,
                                Pos2::new(rect.left() + 7.0, rect.bottom() - 21.0),
                                "LIVE",
                                theme::accent_mint(),
                                rect.width() - 14.0,
                            );
                        }
                    }

                    // Center label: Monitor # & Resolution / Hz
                    let num_title = format!(
                        "#{} · {}",
                        mon.index + 1,
                        clip_for_width(&mon.friendly_name, rect.width() - 20.0)
                    );
                    let specs = if mon.refresh_hz > 1 {
                        format!("{} x {} · {} Hz", mon.width, mon.height, mon.refresh_hz)
                    } else {
                        format!("{} x {}", mon.width, mon.height)
                    };
                    let origin_str = format!(
                        "{} · ({}, {})",
                        mon.device_name.trim_start_matches(r"\\.\"),
                        mon.x,
                        mon.y
                    );

                    let cy = rect.center().y + 2.0;
                    painter.text(
                        Pos2::new(rect.center().x, cy - 10.0),
                        Align2::CENTER_CENTER,
                        num_title,
                        theme::font_semibold(if rect.width() >= 180.0 { 12.5 } else { 11.2 }),
                        theme::text_primary(),
                    );
                    painter.text(
                        Pos2::new(rect.center().x, cy + 6.0),
                        Align2::CENTER_CENTER,
                        specs,
                        theme::font_mono(if rect.width() >= 180.0 { 11.5 } else { 10.5 }),
                        if is_target {
                            border_col
                        } else {
                            theme::text_secondary()
                        },
                    );
                    if rect.height() >= 86.0 {
                        painter.text(
                            Pos2::new(rect.center().x, rect.bottom() - 11.0),
                            Align2::CENTER_CENTER,
                            origin_str,
                            theme::font_mono(9.8),
                            theme::text_muted(),
                        );
                    }

                    // Rich hover tooltip
                    let mut tip = format!(
                        "Display #{} — {}\nDevice: {}\nResolution: {}x{} @ {} Hz ({}-bit)\nVirtual Origin: ({}, {})  |  Work Area: {}x{}",
                        mon.index + 1,
                        mon.friendly_name,
                        mon.device_name,
                        mon.width,
                        mon.height,
                        mon.refresh_hz,
                        mon.bits_per_pel,
                        mon.x,
                        mon.y,
                        mon.work_width,
                        mon.work_height,
                    );
                    if !mon.adapter_name.is_empty() {
                        tip.push_str(&format!("\nGPU Adapter: {}", mon.adapter_name));
                    }
                    tip.push_str("\nClick to target this display for Grand Theft Auto VI.");
                    resp.on_hover_text(tip);
                }
            }
        }

        ui.add_space(10.0);

        // 3. One-Click Monitor Swap & Window Placement Toolbar
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);

            let swap_btn = ui.add_enabled(
                multi,
                egui::Button::new(
                    RichText::new("Swap Game Monitor")
                        .font(theme::font_semibold(12.5))
                        .color(if multi {
                            BadgeTone::Teal.accent()
                        } else {
                            theme::text_muted()
                        }),
                )
                .fill(if multi {
                    BadgeTone::Teal.fill()
                } else {
                    theme::bg_surface_2()
                })
                .stroke(Stroke::new(
                    1.0,
                    if multi {
                        BadgeTone::Teal.border()
                    } else {
                        theme::border_subtle()
                    },
                ))
                .corner_radius(CornerRadius::same(8)),
            );
            let swap_btn = swap_btn.on_hover_text(if multi {
                "Cycle target display to the next connected monitor (and move the live game window immediately if GTA VI is running)"
            } else {
                "Connect a 2nd display to cycle between monitors"
            });
            if swap_btn.clicked() {
                action_swap_game = true;
            }

            let move_live_btn = ui.add_enabled(
                has_live_hwnd,
                egui::Button::new(
                    RichText::new("Move Live Game Window Now")
                        .font(theme::font_semibold(12.5))
                        .color(if has_live_hwnd {
                            BadgeTone::Pink.accent()
                        } else {
                            theme::text_muted()
                        }),
                )
                .fill(if has_live_hwnd {
                    BadgeTone::Pink.fill()
                } else {
                    theme::bg_surface_2()
                })
                .stroke(Stroke::new(
                    1.0,
                    if has_live_hwnd {
                        BadgeTone::Pink.border()
                    } else {
                        theme::border_subtle()
                    },
                ))
                .corner_radius(CornerRadius::same(8)),
            );
            let move_live_btn = move_live_btn.on_hover_text(if has_live_hwnd {
                "Immediately snap the running Grand Theft Auto VI window onto the selected target display"
            } else {
                "Available while Grand Theft Auto VI is running"
            });
            if move_live_btn.clicked() {
                action_move_live = true;
            }

            let launcher_btn_lbl = if multi {
                "Move Launcher to Next Monitor"
            } else {
                "Re-Center Launcher Window"
            };
            if widgets::secondary_button(ui, launcher_btn_lbl)
                .on_hover_text("Move this Launcher window cleanly onto the next display centered in its work area")
                .clicked()
            {
                action_move_launcher = true;
            }

            if ui
                .add_enabled(
                    target_explicit.is_some(),
                    egui::Button::new(
                        RichText::new("Reset to Primary")
                            .font(theme::font_body(12.0))
                            .color(if target_explicit.is_some() {
                                theme::text_primary()
                            } else {
                                theme::text_muted()
                            }),
                    )
                    .fill(theme::bg_surface_2())
                    .stroke(Stroke::new(1.0, theme::border_subtle()))
                    .corner_radius(CornerRadius::same(8)),
                )
                .clicked()
            {
                action_set_monitor = Some(None);
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if widgets::ghost_button(ui, "Refresh Displays").clicked() {
                    action_refresh = true;
                }
            });
        });

        ui.add_space(6.0);

        // 4. Clean Single-Monitor / Multi-Monitor Strategy Note
        if !multi {
            let single_desc = if let Some(m) = monitors.first() {
                let hz = if m.refresh_hz > 1 {
                    format!(" · {} Hz", m.refresh_hz)
                } else {
                    String::new()
                };
                format!(
                    "Active display: #1 {} ({}x{}{hz}, Primary). Multi-monitor swap activates automatically when a 2nd display is connected — click Refresh Displays after plugging in.",
                    m.friendly_name, m.width, m.height
                )
            } else {
                "Detecting connected Windows displays...".to_string()
            };
            Frame::new()
                .fill(theme::bg_surface_2())
                .stroke(Stroke::new(1.0, theme::border_subtle()))
                .corner_radius(CornerRadius::same(7))
                .inner_margin(Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(
                        RichText::new(single_desc)
                            .font(theme::font_body(11.5))
                            .color(theme::text_secondary()),
                    );
                });
        } else {
            ui.label(
                RichText::new(
                    "Launch enforcement: Hustler starts on Primary and natively handles Win32 window moves (WM_WINDOWPOSCHANGED) — the launcher automatically snaps GTA VI onto your selected display on boot and updates Auto Frame Rate Hz.",
                )
                .font(theme::font_body(11.2))
                .color(theme::text_muted()),
            );
        }
    });

    if let Some(dev_opt) = action_set_monitor {
        state.set_game_monitor(dev_opt.as_deref());
    }
    if action_swap_game {
        state.swap_game_monitor(true);
    }
    if action_move_live {
        state.move_live_game_monitor(None, false);
    }
    if action_move_launcher {
        state.move_launcher_window_monitor(None, true);
    }
    if action_refresh {
        state.refresh_monitors();
    }
}

fn paint_mini_tag(
    painter: &egui::Painter,
    pos: Pos2,
    text: &str,
    accent: Color32,
    max_width: f32,
) -> f32 {
    let galley = painter.layout_no_wrap(text.to_string(), theme::font_semibold(8.8), accent);
    let w = galley.size().x + 8.0;
    if w > max_width {
        return 0.0;
    }
    let rect = Rect::from_min_size(pos, Vec2::new(w, 14.5));
    painter.rect_filled(rect, CornerRadius::same(4), theme::with_alpha(accent, 38));
    painter.rect_stroke(
        rect,
        CornerRadius::same(4),
        Stroke::new(0.8, theme::with_alpha(accent, 140)),
        StrokeKind::Inside,
    );
    painter.galley(
        Pos2::new(rect.left() + 4.0, rect.center().y - galley.size().y * 0.5),
        galley,
        accent,
    );
    w
}

fn paint_mini_tag_right_aligned(
    painter: &egui::Painter,
    right_top: Pos2,
    text: &str,
    accent: Color32,
    max_width: f32,
) -> f32 {
    let galley = painter.layout_no_wrap(text.to_string(), theme::font_semibold(8.8), accent);
    let w = galley.size().x + 8.0;
    if w > max_width {
        return 0.0;
    }
    paint_mini_tag(
        painter,
        Pos2::new(right_top.x - w, right_top.y),
        text,
        accent,
        max_width,
    )
}

fn clip_for_width(s: &str, width_px: f32) -> String {
    let max_chars = ((width_px / 7.2).floor() as usize).clamp(8, 28);
    let mut chars = s.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{head}...")
    } else {
        head
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_mon(index: usize, dev: &str, x: i32, y: i32, w: i32, h: i32, primary: bool) -> MonitorInfo {
        MonitorInfo {
            index,
            device_name: dev.to_string(),
            friendly_name: format!("Display {}", index + 1),
            adapter_name: "GPU".to_string(),
            is_primary: primary,
            x,
            y,
            width: w,
            height: h,
            work_x: x,
            work_y: y,
            work_width: w,
            work_height: h - 40,
            refresh_hz: 144,
            bits_per_pel: 32,
            is_launcher_current: primary,
        }
    }

    #[test]
    fn topology_projection_preserves_relative_order_with_negative_coordinates() {
        let mons = vec![
            mk_mon(0, r"\\.\DISPLAY1", 0, 0, 2560, 1440, true),
            mk_mon(1, r"\\.\DISPLAY2", -1920, 180, 1920, 1080, false),
            mk_mon(2, r"\\.\DISPLAY3", 2560, 0, 3840, 2160, false),
        ];
        let canvas = Rect::from_min_size(Pos2::new(0.0, 0.0), Vec2::new(920.0, 184.0));
        let boxes = project_monitors_to_canvas(&mons, canvas);
        assert_eq!(boxes.len(), 3);

        // Left-of-primary (index 1) must project to the left of primary (index 0),
        // and right 4K monitor (index 2) must project to the right of primary!
        assert!(boxes[1].rect.center().x < boxes[0].rect.center().x);
        assert!(boxes[0].rect.center().x < boxes[2].rect.center().x);
        for b in &boxes {
            assert!(b.rect.left() >= canvas.left());
            assert!(b.rect.right() <= canvas.right() + 1.0);
            assert!(b.rect.top() >= canvas.top());
            assert!(b.rect.bottom() <= canvas.bottom() + 1.0);
        }
    }
}
