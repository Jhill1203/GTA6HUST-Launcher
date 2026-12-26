use crate::core::paths::ConsoleTier;
use crate::core::prefs::EntitlementPrefs;
use crate::native_ui::bridge::RpcResponseMsg;
use crate::native_ui::state::{
    DiffConfirmContext, DiffConfirmRequest, DirtyDraft, LaunchMode, Route, SharedAppState,
};
use crate::native_ui::views::LauncherView;
use crate::native_ui::widgets::BadgeTone;
use crate::native_ui::{theme, widgets};
use crate::services::graphics::presets::{
    BUILTIN_PS5_ID, BUILTIN_PS5_PRO_ID, BUILTIN_SERIES_S_ID, BUILTIN_SERIES_X_ID,
    CUSTOM_PRESET_ID,
};
use egui::{
    Align2, Color32, CornerRadius, Frame, Margin, Pos2, Rect, RichText, ScrollArea, Sense, Stroke,
    StrokeKind, Ui, Vec2,
};
use serde_json::{Value, json};

const DLSS_PRESET_OPTIONS: &[(&str, &str)] = &[
    ("a", "Auto (K: DLAA-Bal | M: Perf | L: UPerf)"),
    ("j", "Preset J (Transformer v1)"),
    ("k", "Preset K (Transformer v2)"),
    ("l", "Preset L (Ultra Performance)"),
    ("m", "Preset M (Performance)"),
];

const RR_PRESET_OPTIONS: &[(&str, &str)] = &[
    ("a", "Auto (Preset F)"),
    ("d", "Preset D"),
    ("e", "Preset E"),
    ("f", "Preset F (Default)"),
];

#[derive(Debug, Clone)]
struct PresetEntry {
    id: String,
    name: String,
    tagline: String,
    builtin: bool,
}

#[derive(Default)]
pub struct HomeView {
    hydrated: bool,
    presets_loaded: bool,
    screenshot_state_applied: bool,
    launch_mode: Option<LaunchMode>,
    presets: Vec<PresetEntry>,
    active_preset_id: String,
    selected_preset_id: String,
}

impl HomeView {
    fn selected_launch_mode(&self, state: &SharedAppState) -> LaunchMode {
        let mode = self.launch_mode.unwrap_or(LaunchMode::Normal);
        if mode == LaunchMode::FullVanilla && !state.active_runner_supports_full_vanilla() {
            return LaunchMode::Normal;
        }
        if mode == LaunchMode::NoNativeMods && !runner_supports_no_native_mods(state) {
            return LaunchMode::Normal;
        }
        mode
    }

    fn apply_quick_graphics_patch(
        &self,
        state: &mut SharedAppState,
        patch: Value,
        label: &str,
    ) {
        if state.is_game_running() {
            state.push_toast(
                BadgeTone::Gold,
                "Game Running",
                "Close Grand Theft Auto VI before changing launch graphics settings.",
            );
            return;
        }
        state.rpc.call(
            format!("home:quick_patch:{label}"),
            "graphics:apply_changes",
            json!({
                "console": state.console_tier.as_str(),
                "patch": patch,
                "sync_rays_txt": true,
            }),
        );
    }

    fn apply_screenshot_state_once(&mut self, state: &mut SharedAppState) {
        if self.screenshot_state_applied {
            return;
        }
        let Some(mode) = state.screenshot_state.clone() else {
            return;
        };
        self.screenshot_state_applied = true;
        match mode.as_str() {
            "diff_confirm" => {
                if !state.has_any_dirty() {
                    state.set_dirty(
                        Route::Graphics,
                        Some(DirtyDraft {
                            view: Route::Graphics,
                            label: "Graphics Studio (Series X)".to_string(),
                            count: 2,
                            summary_lines: vec![
                                "data\\7952987A\\settings.ini [picture]  upscaler_mode: ultra quality -> quality".to_string(),
                                "data\\7952987A\\settings.ini [untested] shadow_soft_shadows: ultra -> 75%".to_string(),
                            ],
                        }),
                    );
                }
                state.diff_confirm = Some(DiffConfirmRequest {
                    context: DiffConfirmContext::ViewChanges,
                });
            }
            "safe_launch" => {
                state.safe_launch_modal.mode = LaunchMode::FullVanilla;
                state.safe_launch_modal.open = true;
            }
            "setup_wizard" => {
                state.open_setup_wizard();
            }
            "shader_rebuild" => {
                state.open_shader_rebuild();
            }
            "console_open" => {
                state.console_drawer.open = true;
            }
            _ => {}
        }
    }

    fn render_hero_showcase(&mut self, ui: &mut Ui, state: &mut SharedAppState, avail_w: f32) {
        let ready = pf_bool(state.preflight.as_ref(), "ready", false);
        let expected_rel = pf_u64(state.preflight.as_ref(), "expected_release").unwrap_or(6);
        let running = state.is_game_running();
        let is_series_s = state.console_tier == ConsoleTier::SeriesS;

        // Keep Lucia, Jason, and the complete VI / grand theft auto emblem crisp and unclipped
        // at both 1280x800 (~1008px content width -> 312px) and 1920x1080 (~1648px -> 446px).
        let hero_h = (avail_w * 0.305).clamp(288.0, 446.0);

        let hero_card = Frame::new()
            .fill(theme::bg_surface_1())
            .stroke(Stroke::new(
                1.0,
                theme::with_alpha(theme::accent_pink(), 95),
            ))
            .corner_radius(CornerRadius::same(theme::RADIUS_LG))
            .inner_margin(Margin::ZERO);

        hero_card.show(ui, |ui| {
            ui.set_min_width(avail_w);
            ui.spacing_mut().item_spacing.y = 0.0;

            // 1. Official GTA VI Cover Art Stage
            let inner_w = ui.available_width();
            let (hero_rect, _) =
                ui.allocate_exact_size(Vec2::new(inner_w, hero_h), Sense::hover());

            if ui.is_rect_visible(hero_rect) {
                let painter = ui.painter();
                let top_round = CornerRadius {
                    nw: theme::RADIUS_LG,
                    ne: theme::RADIUS_LG,
                    sw: 0,
                    se: 0,
                };
                if let Some(ref tex) = state.splash_texture {
                    widgets::paint_cover_image_cropped(painter, hero_rect, tex, 0.42, top_round);
                } else {
                    painter.rect_filled(hero_rect, top_round, theme::bg_surface_2());
                    painter.text(
                        hero_rect.center() - Vec2::new(0.0, 12.0),
                        Align2::CENTER_CENTER,
                        "VI",
                        theme::font_display(64.0),
                        theme::accent_gold(),
                    );
                    painter.text(
                        hero_rect.center() + Vec2::new(0.0, 30.0),
                        Align2::CENTER_CENTER,
                        "GRAND THEFT AUTO VI",
                        theme::font_semibold(14.0),
                        theme::text_secondary(),
                    );
                }

                // Subtle top edge vignette behind floating status pills
                let top_scrim = Rect::from_min_max(
                    hero_rect.left_top(),
                    Pos2::new(hero_rect.right(), hero_rect.top() + 54.0),
                );
                widgets::paint_vertical_scrim(painter, top_scrim, 145, 0, theme::bg_canvas());

                // Tight bottom rim vignette ONLY (leaves "auto" bright and clear)
                let bot_scrim = Rect::from_min_max(
                    Pos2::new(hero_rect.left(), hero_rect.bottom() - 62.0),
                    hero_rect.right_bottom(),
                );
                widgets::paint_vertical_scrim(painter, bot_scrim, 0, 230, theme::bg_rail());

                // Floating translucent pills along top edge of banner
                let pill_y = hero_rect.top() + 12.0;
                let tier_text = if is_series_s {
                    "Xbox Series S Profile"
                } else {
                    "Xbox Series X Profile"
                };
                let tier_dot = if is_series_s {
                    theme::accent_gold()
                } else {
                    theme::accent_teal()
                };
                let pill1_r = paint_glass_pill(
                    painter,
                    Pos2::new(hero_rect.left() + 14.0, pill_y),
                    tier_dot,
                    tier_text,
                    false,
                );
                let runner_pill_text = format!("Runner: {}", state.active_runner_name());
                let runner_pill_r = paint_glass_pill(
                    painter,
                    Pos2::new(pill1_r.right() + 8.0, pill_y),
                    theme::accent_violet(),
                    &runner_pill_text,
                    false,
                );
                let runner_resp = ui.interact(
                    runner_pill_r,
                    ui.scope_id().with("hero_runner_pill"),
                    Sense::click(),
                );
                if runner_resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if runner_resp.clicked() {
                    state.navigate(Route::Runners);
                }

                // Target Display pill (only painted when horizontal space allows zero overlap)
                let disp_pill_text = state.monitors.hero_pill_label();
                let disp_dot = if state.monitors.target_game_monitor.is_some() {
                    theme::accent_pink()
                } else {
                    theme::accent_teal()
                };
                if runner_pill_r.right() + 260.0 < hero_rect.right() - 190.0 {
                    let disp_pill_r = paint_glass_pill(
                        painter,
                        Pos2::new(runner_pill_r.right() + 8.0, pill_y),
                        disp_dot,
                        &disp_pill_text,
                        false,
                    );
                    let disp_resp = ui.interact(
                        disp_pill_r,
                        ui.scope_id().with("hero_monitor_pill"),
                        Sense::click(),
                    );
                    if disp_resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if disp_resp.clicked() {
                        state.navigate_to_subtab(Route::Graphics, "display");
                    }
                }

                let (status_dot, status_lbl) = if running {
                    let s = match state.game_state.pid {
                        Some(pid) => format!("Running · PID {pid}"),
                        None => "Active Game Session".to_string(),
                    };
                    (theme::accent_pink(), s)
                } else if ready {
                    (theme::accent_mint(), format!("Ready · Hustler v{expected_rel}"))
                } else {
                    (theme::accent_gold(), "Preflight Attention Needed".to_string())
                };
                paint_glass_pill(
                    painter,
                    Pos2::new(hero_rect.right() - 14.0, pill_y),
                    status_dot,
                    &status_lbl,
                    true,
                );
            }

            // 2. Integrated Launch Command Deck
            Frame::new()
                .fill(theme::bg_rail())
                .stroke(Stroke::new(
                    1.0,
                    theme::with_alpha(theme::accent_pink(), 65),
                ))
                .corner_radius(CornerRadius {
                    nw: 0,
                    ne: 0,
                    sw: theme::RADIUS_LG,
                    se: theme::RADIUS_LG,
                })
                .inner_margin(Margin::symmetric(16, 12))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    let mut mode = self.selected_launch_mode(state);
                    let supports_vanilla = state.active_runner_supports_full_vanilla();
                    let supports_no_native = runner_supports_no_native_mods(state);

                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(10.0, 8.0);

                        if running {
                            if widgets::accent_button(
                                ui,
                                "GAME RUNNING - VIEW LIVE CONSOLE",
                                BadgeTone::Pink,
                            )
                            .clicked()
                            {
                                state.console_drawer.open = true;
                            }
                        } else if widgets::gradient_cta_button(
                            ui,
                            "PLAY GRAND THEFT AUTO VI",
                            None,
                            Vec2::new(248.0, 42.0),
                            true,
                        )
                        .clicked()
                        {
                            state.request_launch(mode);
                        }

                        // Launch Mode selector
                        ui.add_enabled_ui(!running, |ui| {
                            egui::ComboBox::from_id_salt("home_launch_mode_combo")
                                .width(242.0)
                                .selected_text(mode.label())
                                .show_ui(ui, |ui| {
                                    if ui
                                        .selectable_label(
                                            mode == LaunchMode::Normal,
                                            LaunchMode::Normal.label(),
                                        )
                                        .clicked()
                                    {
                                        mode = LaunchMode::Normal;
                                        self.launch_mode = Some(mode);
                                    }
                                    ui.add_enabled_ui(supports_no_native, |ui| {
                                        if ui
                                            .selectable_label(
                                                mode == LaunchMode::NoNativeMods,
                                                LaunchMode::NoNativeMods.label(),
                                            )
                                            .clicked()
                                        {
                                            mode = LaunchMode::NoNativeMods;
                                            self.launch_mode = Some(mode);
                                        }
                                    });
                                    ui.add_enabled_ui(supports_vanilla, |ui| {
                                        if ui
                                            .selectable_label(
                                                mode == LaunchMode::FullVanilla,
                                                LaunchMode::FullVanilla.label(),
                                            )
                                            .clicked()
                                        {
                                            mode = LaunchMode::FullVanilla;
                                            self.launch_mode = Some(mode);
                                        }
                                    });
                                });
                        });

                        // Right-side quick links
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add_enabled(
                                    !running,
                                    egui::Button::new(
                                        RichText::new("PLAY.cmd Setup")
                                            .font(theme::font_body(12.0))
                                            .color(theme::text_secondary()),
                                    )
                                    .fill(Color32::TRANSPARENT)
                                    .stroke(Stroke::NONE),
                                )
                                .on_hover_text(
                                    "Escape hatch: launch PLAY.cmd setup in a terminal (file stays untouched)",
                                )
                                .clicked()
                            {
                                state.rpc.call(
                                    "home:open_play_cmd",
                                    "launch:open_play_cmd_setup",
                                    json!({}),
                                );
                            }

                            let console_txt = if state.console_drawer.open {
                                "Hide Console"
                            } else {
                                "Live Console"
                            };
                            if widgets::secondary_button(ui, console_txt).clicked() {
                                state.console_drawer.open = !state.console_drawer.open;
                            }

                            if widgets::secondary_button(ui, "Open Saves").clicked() {
                                let save_path = active_saves_dir(state);
                                state.rpc.call(
                                    "home:open_saves",
                                    "app:reveal_in_explorer",
                                    json!({ "path": save_path }),
                                );
                            }

                            if widgets::secondary_button(ui, "Runners").clicked() {
                                state.navigate(Route::Runners);
                            }
                        });
                    });

                    // Compact Display Target & 1-Click Monitor Swap Strip
                    ui.add_space(8.0);
                    ui.separator();
                    ui.add_space(6.0);

                    let monitors = state.monitors.monitors.clone();
                    let multi_mon = monitors.len() > 1;
                    let target_explicit = state.monitors.target_game_monitor.clone();
                    let has_live_hwnd = state.monitors.live_game_hwnd.is_some();
                    let target_combo_lbl = state.monitors.short_target_label();

                    let mut set_mon: Option<Option<String>> = None;
                    let mut do_swap_game = false;
                    let mut do_move_live = false;
                    let mut do_swap_launcher = false;
                    let mut open_display_layout = false;

                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);

                        ui.label(
                            RichText::new("Target Display")
                                .font(theme::font_semibold(11.5))
                                .color(theme::text_secondary()),
                        );

                        egui::ComboBox::from_id_salt("home_target_monitor_combo")
                            .width(235.0)
                            .selected_text(target_combo_lbl)
                            .show_ui(ui, |ui| {
                                if ui
                                    .selectable_label(
                                        target_explicit.is_none(),
                                        "Primary Display (Auto)",
                                    )
                                    .clicked()
                                {
                                    set_mon = Some(None);
                                }
                                for m in &monitors {
                                    let hz = if m.refresh_hz > 1 {
                                        format!(" · {} Hz", m.refresh_hz)
                                    } else {
                                        String::new()
                                    };
                                    let prim = if m.is_primary { " [Primary]" } else { "" };
                                    let lbl = format!(
                                        "#{} · {} ({}x{}{hz}){prim}",
                                        m.index + 1,
                                        m.friendly_name,
                                        m.width,
                                        m.height
                                    );
                                    let selected = target_explicit
                                        .as_deref()
                                        .is_some_and(|d| d.eq_ignore_ascii_case(&m.device_name));
                                    if ui.selectable_label(selected, lbl).clicked() {
                                        if m.is_primary {
                                            set_mon = Some(None);
                                        } else {
                                            set_mon = Some(Some(m.device_name.clone()));
                                        }
                                    }
                                }
                            });

                        let swap_resp = ui
                            .add_enabled(
                                multi_mon,
                                egui::Button::new(
                                    RichText::new("Swap Monitor")
                                        .font(theme::font_semibold(12.0))
                                        .color(if multi_mon {
                                            BadgeTone::Teal.accent()
                                        } else {
                                            theme::text_muted()
                                        }),
                                )
                                .fill(if multi_mon {
                                    BadgeTone::Teal.fill()
                                } else {
                                    theme::bg_surface_2()
                                })
                                .stroke(Stroke::new(
                                    1.0,
                                    if multi_mon {
                                        BadgeTone::Teal.border()
                                    } else {
                                        theme::border_subtle()
                                    },
                                ))
                                .corner_radius(CornerRadius::same(7)),
                            )
                            .on_hover_text(if multi_mon {
                                "Cycle game target to the next connected monitor (and move the live game window if running)"
                            } else {
                                "Single display detected — connect a 2nd monitor to enable 1-click monitor swapping"
                            });
                        if swap_resp.clicked() {
                            do_swap_game = true;
                        }

                        if has_live_hwnd
                            && widgets::accent_button(ui, "Move Live Game", BadgeTone::Pink)
                                .on_hover_text("Snap the running GTA VI window onto the selected target display")
                                .clicked()
                        {
                            do_move_live = true;
                        }

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if widgets::ghost_button(ui, "Display Map ->")
                                .on_hover_text("Open interactive Monitor Topology Map in Graphics Studio -> Display & HDR")
                                .clicked()
                            {
                                open_display_layout = true;
                            }
                            let win_btn_lbl = if multi_mon {
                                "Swap Window Monitor"
                            } else {
                                "Center Window"
                            };
                            if widgets::secondary_button(ui, win_btn_lbl)
                                .on_hover_text("Move this Launcher window to the next connected monitor")
                                .clicked()
                            {
                                do_swap_launcher = true;
                            }
                        });
                    });

                    if let Some(dev_opt) = set_mon {
                        state.set_game_monitor(dev_opt.as_deref());
                    }
                    if do_swap_game {
                        state.swap_game_monitor(true);
                    }
                    if do_move_live {
                        state.move_live_game_monitor(None, false);
                    }
                    if do_swap_launcher {
                        state.move_launcher_window_monitor(None, true);
                    }
                    if open_display_layout {
                        state.navigate_to_subtab(Route::Graphics, "display");
                    }
                });
        });
    }

    fn render_tier_switcher(&mut self, ui: &mut Ui, state: &mut SharedAppState) {
        let pf = state.preflight.as_ref();
        let running = state.is_game_running();
        let sx_saves = pf
            .and_then(|p| p.pointer("/series_x_saves/count"))
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        let ss_saves = pf
            .and_then(|p| p.pointer("/series_s_saves/count"))
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        let ss_has_ini = pf
            .and_then(|p| p.pointer("/series_s_saves/has_settings"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        let x_active = state.console_tier == ConsoleTier::SeriesX;
        let s_active = state.console_tier == ConsoleTier::SeriesS;
        let s_desc = if ss_has_ini {
            "Lighter GPU target · Saves diverge independently from Series X."
        } else {
            "Lighter GPU target · Bootstraps 1920x1080 & copies Series X saves on first launch."
        };
        let s_pill = if ss_saves > 0 {
            format!("{ss_saves} save file{}", if ss_saves == 1 { "" } else { "s" })
        } else {
            "First-run copy ready".to_string()
        };

        let mut switch_to: Option<&'static str> = None;

        ui.columns(2, |cols| {
            // Left: Xbox Series X card
            let x_resp = render_tier_card(
                &mut cols[0],
                "Xbox Series X Profile",
                "Full fidelity graphics & RT pipeline · Isolated settings and saves.",
                "data\\7952987A\\settings.ini",
                &format!("{sx_saves} save file{}", if sx_saves == 1 { "" } else { "s" }),
                BadgeTone::Teal,
                x_active,
                !running,
            );
            if x_resp.clicked() && !x_active && !running {
                switch_to = Some("x");
            }

            // Right: Xbox Series S card
            let s_resp = render_tier_card(
                &mut cols[1],
                "Xbox Series S Profile",
                s_desc,
                "data-series-s\\7952987A\\settings.ini",
                &s_pill,
                BadgeTone::Gold,
                s_active,
                !running,
            );
            if s_resp.clicked() && !s_active && !running {
                switch_to = Some("s");
            }
        });

        if let Some(target) = switch_to {
            state.rpc.call(
                format!("home:set_tier:{target}"),
                "launch:set_console_tier",
                json!({ "console": target }),
            );
        }
    }

    fn render_preflight_strip(&mut self, ui: &mut Ui, state: &mut SharedAppState) {
        let pf = state.preflight.as_ref();

        let game_dir = pf_str(pf, "game_dir");
        let game_dir_ok = pf_bool(pf, "game_dir_ok", false);
        let made_ok = pf_bool(pf, "made_ok", false);
        let made_ver = pf_u64(pf, "made_version");
        let expected_rel = pf_u64(pf, "expected_release").unwrap_or(6);
        let larp_exists = pf_bool(pf, "larp_exists", false);
        let vc_ok = pf_bool(pf, "vc_runtime_ok", true);
        let render_pack_exists = pf_bool(pf, "render_pack_exists", false);
        let render_pack_summary = pf_str(pf, "render_pack_summary");
        let cache_bytes = pf_u64(pf, "pipelines_cache_bytes").unwrap_or(0)
            + pf_u64(pf, "dstorage_cache_bytes").unwrap_or(0);
        let direct3d_ok = pf_bool(pf, "direct3d_ok", false);
        let nvidia_ok = pf_bool(pf, "nvidia_ok", false);
        let dlssd_ok = pf
            .and_then(|p| p.pointer("/dlss_dlls/dlssd"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let rtx50 = pf
            .and_then(|p| p.pointer("/dlss_dlls/dlssnr"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
            || pf
                .and_then(|p| p.pointer("/dlss_dlls/latewarp"))
                .and_then(|v| v.as_bool())
                .unwrap_or(false);

        let mod_native = pf.and_then(|p| p.pointer("/active_mods/native")).and_then(|v| v.as_u64()).unwrap_or(0);
        let mod_plugins = pf.and_then(|p| p.pointer("/active_mods/plugins")).and_then(|v| v.as_u64()).unwrap_or(0);
        let mod_scripts = pf.and_then(|p| p.pointer("/active_mods/scripts")).and_then(|v| v.as_u64()).unwrap_or(0);
        let mod_pkgs = pf.and_then(|p| p.pointer("/active_mods/packages")).and_then(|v| v.as_u64()).unwrap_or(0);
        let mod_warns = pf.and_then(|p| p.pointer("/active_mods/warnings")).and_then(|v| v.as_u64()).unwrap_or(0);
        let mod_total = mod_native + mod_plugins + mod_scripts + mod_pkgs;

        let markers_count = pf
            .and_then(|p| p.get("crash_markers"))
            .and_then(|v| v.as_array())
            .map(|a| a.len())
            .unwrap_or(0);
        let lost_with = pf
            .and_then(|p| p.get("lost_with"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        let last_exit = pf
            .and_then(|p| p.get("last_exit_code"))
            .and_then(|v| v.as_i64());
        let last_summary = pf_str(pf, "last_run_summary");

        enum ChipAction {
            Navigate(Route, Option<&'static str>),
            OpenShaderRebuild,
        }

        struct ChipSpec {
            kicker: &'static str,
            value: String,
            sub: String,
            tone: BadgeTone,
            action: ChipAction,
        }

        let chips = vec![
            ChipSpec {
                kicker: "GAME DIR",
                value: if game_dir_ok {
                    "Verified (Read-Only)".into()
                } else {
                    "Missing / Invalid".into()
                },
                sub: if game_dir.is_empty() {
                    "Configure game-dir.txt".into()
                } else {
                    game_dir
                },
                tone: if game_dir_ok {
                    BadgeTone::Mint
                } else {
                    BadgeTone::Crimson
                },
                action: ChipAction::Navigate(Route::Diagnostics, Some("setup")),
            },
            ChipSpec {
                kicker: "PORT BUILD",
                value: if made_ok {
                    format!("Release {}", made_ver.unwrap_or(expected_rel))
                } else {
                    "Repair Needed".into()
                },
                sub: format!(
                    "{} · {}",
                    if larp_exists { "larp.exe OK" } else { "larp.exe missing" },
                    if vc_ok { "VC++ OK" } else { "VC++ missing" }
                ),
                tone: if made_ok && larp_exists && vc_ok {
                    BadgeTone::Mint
                } else {
                    BadgeTone::Gold
                },
                action: ChipAction::Navigate(Route::Diagnostics, Some("setup")),
            },
            ChipSpec {
                kicker: "SHADER PACK",
                value: if render_pack_exists {
                    "render.pack Ready".into()
                } else {
                    "Not Compiled".into()
                },
                sub: if cache_bytes > 0 {
                    format!("Cache {} · Click to Rebuild", format_bytes(cache_bytes))
                } else if !render_pack_summary.is_empty() {
                    format!("{render_pack_summary} · Rebuild")
                } else {
                    "Open Shader Rebuild Studio".into()
                },
                tone: if render_pack_exists {
                    BadgeTone::Mint
                } else {
                    BadgeTone::Gold
                },
                action: ChipAction::OpenShaderRebuild,
            },
            ChipSpec {
                kicker: "D3D12 & NVIDIA",
                value: format!(
                    "{} · {}",
                    if direct3d_ok { "D3D12 OK" } else { "D3D12 Missing" },
                    if nvidia_ok { "DLSS/SL" } else { "No RTX" }
                ),
                sub: format!(
                    "{}{}",
                    if dlssd_ok { "RR Ready" } else { "No RR DLL" },
                    if rtx50 { " + RTX 50" } else { "" }
                ),
                tone: if !direct3d_ok {
                    BadgeTone::Crimson
                } else if nvidia_ok {
                    BadgeTone::Mint
                } else {
                    BadgeTone::Gold
                },
                action: ChipAction::Navigate(Route::Graphics, None),
            },
            ChipSpec {
                kicker: "ACTIVE MODS",
                value: format!("{mod_total} Active"),
                sub: format!("{mod_native} Native · {mod_plugins} ASI · {mod_scripts} Luau · {mod_pkgs} Pkg"),
                tone: if mod_warns > 0 {
                    BadgeTone::Gold
                } else {
                    BadgeTone::Mint
                },
                action: ChipAction::Navigate(Route::Mods, None),
            },
            ChipSpec {
                kicker: "LAST RUN & ALERTS",
                value: if markers_count > 0 {
                    format!("{markers_count} Crash Marker{}", if markers_count == 1 { "" } else { "s" })
                } else if let Some(code) = last_exit {
                    format!("Exit Code {code}")
                } else {
                    "No Errors Flagged".into()
                },
                sub: if let Some(lw) = lost_with {
                    format!("lost-with: {lw}")
                } else if !last_summary.is_empty() {
                    last_summary
                } else {
                    "View play.log & vise.log".into()
                },
                tone: if markers_count > 0 || last_exit.is_some_and(|c| c != 0) {
                    BadgeTone::Gold
                } else {
                    BadgeTone::Mint
                },
                action: ChipAction::Navigate(
                    Route::Diagnostics,
                    Some(if markers_count > 0 { "setup" } else { "logs" }),
                ),
            },
        ];

        // Lay out as 2 spacious rows x 3 equal vertical columns using ui.columns(3, ...)
        // so every chip has full horizontal width and zero vertical character-wrapping.
        let mut clicked_action: Option<ChipAction> = None;

        for (row_idx, row) in chips.chunks(3).enumerate() {
            ui.columns(3, |cols| {
                for (col_idx, chip) in row.iter().enumerate() {
                    let clicked = render_preflight_chip(
                        &mut cols[col_idx],
                        chip.kicker,
                        &chip.value,
                        &chip.sub,
                        chip.tone,
                    );
                    if clicked {
                        clicked_action = Some(match chip.action {
                            ChipAction::Navigate(r, s) => ChipAction::Navigate(r, s),
                            ChipAction::OpenShaderRebuild => ChipAction::OpenShaderRebuild,
                        });
                    }
                }
            });
            if row_idx == 0 {
                ui.add_space(8.0);
            }
        }

        if let Some(act) = clicked_action {
            match act {
                ChipAction::Navigate(route, Some(st)) => state.navigate_to_subtab(route, st),
                ChipAction::Navigate(route, None) => state.navigate(route),
                ChipAction::OpenShaderRebuild => state.open_shader_rebuild(),
            }
        }
    }

    fn render_lower_cards(&mut self, ui: &mut Ui, state: &mut SharedAppState, avail_w: f32) {
        let pf = state.preflight.as_ref();
        let running = state.is_game_running();

        let rr_on = pf_bool(pf, "ray_reconstruction", false);
        let dlss_preset = pf_str_or(pf, "dlss_preset", "a");
        let rr_preset = pf_str_or(pf, "rr_preset", "a");
        let pf_active_preset = pf_str_or(pf, "active_preset_id", CUSTOM_PRESET_ID);
        let dlssd_ok = pf
            .and_then(|p| p.pointer("/dlss_dlls/dlssd"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let kbm_engine = pf_str_or(pf, "kbm_engine", "TrueKeys");
        let kbm_version = pf_str(pf, "kbm_version");
        let vise_fg_conflict = pf_bool(pf, "vise_fg_conflict", false);
        let lost_with = pf
            .and_then(|p| p.get("lost_with"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        let markers: Vec<(String, String)> = pf
            .and_then(|p| p.get("crash_markers"))
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|m| {
                        let id = m.get("id").and_then(|v| v.as_str())?.to_string();
                        let name = m
                            .get("name")
                            .and_then(|v| v.as_str())
                            .unwrap_or(&id)
                            .to_string();
                        Some((id, name))
                    })
                    .collect()
            })
            .unwrap_or_default();

        let gap = 12.0;
        let left_w = ((avail_w - gap) * 0.56).max(320.0);
        let right_w = (avail_w - gap - left_w).max(260.0);

        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;

            // Left: Quick Launch Overrides
            ui.allocate_ui_with_layout(
                Vec2::new(left_w, 0.0),
                egui::Layout::top_down(egui::Align::LEFT),
                |ui| {
                    widgets::surface_card(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.horizontal(|ui| {
                            widgets::section_header(
                                ui,
                                "Quick Launch Overrides",
                                Some("Synced with rays.txt, dlss-preset.txt, rr-preset.txt & active settings.ini."),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if widgets::accent_button(
                                        ui,
                                        "All 131 Settings",
                                        BadgeTone::Teal,
                                    )
                                    .clicked()
                                    {
                                        state.navigate(Route::Graphics);
                                    }
                                },
                            );
                        });
                        ui.add_space(10.0);

                        // Compact 5-Way Quick Hardware Preset Bar (Series S | Series X | PS5 | PS5 Pro | Custom)
                        let active_preset = if !self.active_preset_id.is_empty() {
                            self.active_preset_id.as_str()
                        } else {
                            pf_active_preset.as_str()
                        };
                        let is_custom_active = !matches!(
                            active_preset,
                            BUILTIN_SERIES_S_ID
                                | BUILTIN_SERIES_X_ID
                                | BUILTIN_PS5_ID
                                | BUILTIN_PS5_PRO_ID
                        );
                        let matched_custom_name = self
                            .presets
                            .iter()
                            .find(|p| !p.builtin && p.id == active_preset)
                            .map(|p| p.name.as_str());

                        Frame::new()
                            .fill(theme::bg_surface_2())
                            .stroke(Stroke::new(1.0, theme::border_subtle()))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::symmetric(12, 8))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.spacing_mut().item_spacing.y = 5.0;
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new("Quick Graphics Preset")
                                            .font(theme::font_semibold(12.5))
                                            .color(theme::text_primary()),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            let pill_lbl = match active_preset {
                                                BUILTIN_SERIES_S_ID => "Series S",
                                                BUILTIN_SERIES_X_ID => "Series X",
                                                BUILTIN_PS5_ID => "PS5",
                                                BUILTIN_PS5_PRO_ID => "PS5 Pro",
                                                _ => matched_custom_name.unwrap_or("Custom"),
                                            };
                                            let pill_tone = match active_preset {
                                                BUILTIN_SERIES_S_ID => BadgeTone::Gold,
                                                BUILTIN_SERIES_X_ID => BadgeTone::Teal,
                                                BUILTIN_PS5_ID => BadgeTone::Violet,
                                                BUILTIN_PS5_PRO_ID => BadgeTone::Pink,
                                                _ => BadgeTone::Gold,
                                            };
                                            widgets::pill_badge(ui, pill_lbl, pill_tone);
                                        },
                                    );
                                });

                                let mut apply_quick_builtin: Option<&'static str> = None;
                                let mut jump_custom = false;
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 5.0);
                                    let quick_pills: &[(&str, &str, BadgeTone, &str)] = &[
                                        (
                                            BUILTIN_SERIES_S_ID,
                                            "Series S",
                                            BadgeTone::Gold,
                                            "1080p Series S baseline (1920x1080 + engine defaults)",
                                        ),
                                        (
                                            BUILTIN_SERIES_X_ID,
                                            "Series X",
                                            BadgeTone::Teal,
                                            "Native Xbox Series X defaults across all graphics keys",
                                        ),
                                        (
                                            BUILTIN_PS5_ID,
                                            "PS5",
                                            BadgeTone::Violet,
                                            "PS5 balanced 60 FPS High target + DualSense & PlayStation prompts",
                                        ),
                                        (
                                            BUILTIN_PS5_PRO_ID,
                                            "PS5 Pro",
                                            BadgeTone::Pink,
                                            "PS5 Pro Ultra RT + Ray Reconstruction + 125% world & DualSense",
                                        ),
                                    ];

                                    for &(pid, lbl, tone, tip) in quick_pills {
                                        let sel = active_preset == pid;
                                        let btn = egui::Button::new(
                                            RichText::new(lbl)
                                                .font(theme::font_semibold(11.5))
                                                .color(if sel {
                                                    theme::text_primary()
                                                } else {
                                                    theme::text_secondary()
                                                }),
                                        )
                                        .fill(if sel {
                                            theme::with_alpha(tone.accent(), 52)
                                        } else {
                                            theme::bg_surface_1()
                                        })
                                        .stroke(Stroke::new(
                                            if sel { 1.2 } else { 1.0 },
                                            if sel {
                                                tone.accent()
                                            } else {
                                                theme::border_subtle()
                                            },
                                        ))
                                        .corner_radius(CornerRadius::same(12));
                                        if ui.add_enabled(!running, btn).on_hover_text(tip).clicked() {
                                            apply_quick_builtin = Some(pid);
                                        }
                                    }

                                    let custom_btn = egui::Button::new(
                                        RichText::new("Custom")
                                            .font(theme::font_semibold(11.5))
                                            .color(if is_custom_active {
                                                theme::text_primary()
                                            } else {
                                                theme::text_secondary()
                                            }),
                                    )
                                    .fill(if is_custom_active {
                                        theme::with_alpha(theme::accent_coral(), 50)
                                    } else {
                                        theme::bg_surface_1()
                                    })
                                    .stroke(Stroke::new(
                                        if is_custom_active { 1.2 } else { 1.0 },
                                        if is_custom_active {
                                            theme::accent_coral()
                                        } else {
                                            theme::border_subtle()
                                        },
                                    ))
                                    .corner_radius(CornerRadius::same(12));
                                    if ui
                                        .add(custom_btn)
                                        .on_hover_text(
                                            "Open Graphics Studio to customize or manage saved presets",
                                        )
                                        .clicked()
                                    {
                                        jump_custom = true;
                                    }
                                });

                                if let Some(bid) = apply_quick_builtin {
                                    let is_ps5 = bid == BUILTIN_PS5_ID || bid == BUILTIN_PS5_PRO_ID;
                                    state.rpc.call(
                                        "home:apply_preset",
                                        "graphics:apply_preset",
                                        json!({
                                            "id": bid,
                                            "console": state.console_tier.as_str(),
                                            "apply_ps5_env": is_ps5,
                                        }),
                                    );
                                }
                                if jump_custom {
                                    state.navigate(Route::Graphics);
                                }
                            });

                        ui.add_space(8.0);

                        // Ray Reconstruction row
                        Frame::new()
                            .fill(theme::bg_surface_2())
                            .stroke(Stroke::new(1.0, theme::border_subtle()))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::symmetric(12, 9))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            let mut checked = rr_on;
                                            let resp = widgets::toggle_switch(
                                                ui,
                                                &mut checked,
                                                !running && dlssd_ok,
                                            );
                                            if resp.changed() {
                                                self.apply_quick_graphics_patch(
                                                    state,
                                                    json!({
                                                        "ray_reconstruction": if checked { "on" } else { "off" }
                                                    }),
                                                    "Ray Reconstruction",
                                                );
                                            }
                                            ui.with_layout(
                                                egui::Layout::top_down(egui::Align::LEFT),
                                                |ui| {
                                                    ui.set_min_width(ui.available_width());
                                                    ui.horizontal(|ui| {
                                                        ui.label(
                                                            RichText::new("NVIDIA Ray Reconstruction")
                                                                .font(theme::font_semibold(13.0))
                                                                .color(theme::text_primary()),
                                                        );
                                                        widgets::pill_badge(
                                                            ui,
                                                            "Start-to-Enable",
                                                            BadgeTone::Pink,
                                                        );
                                                    });
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(
                                                                "Syncs rays.txt + ray_reconstruction; launcher omits LARP_RR so F10 stays unlocked.",
                                                            )
                                                            .font(theme::font_body(11.5))
                                                            .color(theme::text_muted()),
                                                        )
                                                        .wrap(),
                                                    );
                                                },
                                            );
                                        },
                                    );
                                });
                            });

                        ui.add_space(8.0);

                        // Ultimate Edition (LARP_OWNED) Master Toggle row
                        let ent = state.prefs.entitlements.clone();
                        let resolved_owned = ent.resolved_larp_owned();
                        let ult_active = ent.ultimate_edition_enabled && resolved_owned.is_some();
                        Frame::new()
                            .fill(theme::bg_surface_2())
                            .stroke(Stroke::new(
                                1.0,
                                if ult_active {
                                    BadgeTone::Gold.border()
                                } else {
                                    theme::border_subtle()
                                },
                            ))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::symmetric(12, 9))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            let mut checked = ent.ultimate_edition_enabled;
                                            let resp = widgets::toggle_switch(
                                                ui,
                                                &mut checked,
                                                !running,
                                            );
                                            if resp.changed() {
                                                let mut updated = ent.clone();
                                                updated.ultimate_edition_enabled = checked;
                                                if checked
                                                    && !updated.pack_9pn4llbr8rch
                                                    && !updated.pack_9plvssh8849x
                                                {
                                                    updated.pack_9pn4llbr8rch = true;
                                                    updated.pack_9plvssh8849x = true;
                                                }
                                                state.prefs.entitlements = updated.clone();
                                                state.rpc.call(
                                                    "home:set_entitlements",
                                                    "launch:set_entitlements",
                                                    json!({
                                                        "ultimate_edition_enabled": updated.ultimate_edition_enabled,
                                                        "pack_9pn4llbr8rch": updated.pack_9pn4llbr8rch,
                                                        "pack_9plvssh8849x": updated.pack_9plvssh8849x,
                                                    }),
                                                );
                                            }
                                            ui.with_layout(
                                                egui::Layout::top_down(egui::Align::LEFT),
                                                |ui| {
                                                    ui.set_min_width(ui.available_width());
                                                    ui.horizontal(|ui| {
                                                        ui.label(
                                                            RichText::new("Ultimate Edition (LARP_OWNED)")
                                                                .font(theme::font_semibold(13.0))
                                                                .color(theme::text_primary()),
                                                        );
                                                        widgets::pill_badge(
                                                            ui,
                                                            if ult_active {
                                                                "Ultimate"
                                                            } else {
                                                                "Standard"
                                                            },
                                                            if ult_active {
                                                                BadgeTone::Gold
                                                            } else {
                                                                BadgeTone::Neutral
                                                            },
                                                        );
                                                    });
                                                    let sub = match &resolved_owned {
                                                        Some(ids) => format!(
                                                            "Emits LARP_OWNED={ids}. Individual pack toggles in Graphics -> Launch Env."
                                                        ),
                                                        None => "Standard Edition — LARP_OWNED omitted on launch. Toggle ON for Ultimate packs.".to_string(),
                                                    };
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(sub)
                                                                .font(theme::font_body(11.5))
                                                                .color(theme::text_muted()),
                                                        )
                                                        .wrap(),
                                                    );
                                                },
                                            );
                                        },
                                    );
                                });
                            });

                        ui.add_space(8.0);

                        // DLSS & RR Model Presets side-by-side
                        let combo_w = ((ui.available_width() - 12.0) * 0.5).max(160.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 12.0;

                            ui.vertical(|ui| {
                                ui.label(
                                    RichText::new("DLSS Model (dlss-preset.txt)")
                                        .font(theme::font_semibold(11.5))
                                        .color(theme::text_secondary()),
                                );
                                ui.add_space(2.0);
                                let current_lbl = DLSS_PRESET_OPTIONS
                                    .iter()
                                    .find(|(k, _)| *k == dlss_preset.as_str())
                                    .map(|(_, l)| *l)
                                    .unwrap_or(&dlss_preset);
                                ui.add_enabled_ui(!running, |ui| {
                                    egui::ComboBox::from_id_salt("home_dlss_preset")
                                        .width(combo_w)
                                        .selected_text(current_lbl)
                                        .show_ui(ui, |ui| {
                                            for &(k, lbl) in DLSS_PRESET_OPTIONS {
                                                if ui
                                                    .selectable_label(dlss_preset == k, lbl)
                                                    .clicked()
                                                    && dlss_preset != k
                                                {
                                                    self.apply_quick_graphics_patch(
                                                        state,
                                                        json!({ "dlss_preset": k }),
                                                        "DLSS Model Preset",
                                                    );
                                                }
                                            }
                                        });
                                });
                            });

                            ui.vertical(|ui| {
                                ui.label(
                                    RichText::new("RR Model (rr-preset.txt)")
                                        .font(theme::font_semibold(11.5))
                                        .color(theme::text_secondary()),
                                );
                                ui.add_space(2.0);
                                let current_lbl = RR_PRESET_OPTIONS
                                    .iter()
                                    .find(|(k, _)| *k == rr_preset.as_str())
                                    .map(|(_, l)| *l)
                                    .unwrap_or(&rr_preset);
                                ui.add_enabled_ui(!running, |ui| {
                                    egui::ComboBox::from_id_salt("home_rr_preset")
                                        .width(combo_w)
                                        .selected_text(current_lbl)
                                        .show_ui(ui, |ui| {
                                            for &(k, lbl) in RR_PRESET_OPTIONS {
                                                if ui
                                                    .selectable_label(rr_preset == k, lbl)
                                                    .clicked()
                                                    && rr_preset != k
                                                {
                                                    self.apply_quick_graphics_patch(
                                                        state,
                                                        json!({ "rr_preset": k }),
                                                        "RR Model Preset",
                                                    );
                                                }
                                            }
                                        });
                                });
                            });
                        });

                        ui.add_space(10.0);
                        ui.separator();
                        ui.add_space(6.0);

                        ui.horizontal(|ui| {
                            let kbm_label = if kbm_version.is_empty() {
                                format!("KBM: {kbm_engine}")
                            } else {
                                format!("KBM: {kbm_engine} v{kbm_version}")
                            };
                            widgets::pill_badge(ui, &kbm_label, BadgeTone::Teal);
                            if vise_fg_conflict {
                                widgets::pill_badge(ui, "VISE FG Conflict", BadgeTone::Gold);
                            } else {
                                widgets::pill_badge(ui, "VISE FG Safe", BadgeTone::Mint);
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if widgets::ghost_button(ui, "Controls & DualSense ->")
                                        .clicked()
                                    {
                                        state.navigate(Route::Controls);
                                    }
                                },
                            );
                        });
                    });
                },
            );

            // Right: Snapshots & Maintenance
            ui.allocate_ui_with_layout(
                Vec2::new(right_w, 0.0),
                egui::Layout::top_down(egui::Align::LEFT),
                |ui| {
                    widgets::surface_card(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        widgets::section_header(
                            ui,
                            "Snapshots & Maintenance",
                            Some("One-click graphics preset restore, recovery markers & port tools."),
                        );
                        ui.add_space(10.0);

                        // Custom Preset Snapshot selector + Apply
                        let custom_presets: Vec<&PresetEntry> =
                            self.presets.iter().filter(|p| !p.builtin).collect();
                        ui.horizontal(|ui| {
                            let selected_label = custom_presets
                                .iter()
                                .find(|p| p.id == self.selected_preset_id)
                                .map(|p| p.name.as_str())
                                .unwrap_or(if custom_presets.is_empty() {
                                    "No custom snapshots saved yet"
                                } else {
                                    "Select a custom snapshot..."
                                });

                            ui.add_enabled_ui(!running && !custom_presets.is_empty(), |ui| {
                                egui::ComboBox::from_id_salt("home_preset_selector")
                                    .width((ui.available_width() - 78.0).max(130.0))
                                    .selected_text(selected_label)
                                    .show_ui(ui, |ui| {
                                        for p in &custom_presets {
                                            if ui
                                                .selectable_label(
                                                    self.selected_preset_id == p.id,
                                                    &p.name,
                                                )
                                                .on_hover_text(&p.tagline)
                                                .clicked()
                                            {
                                                self.selected_preset_id = p.id.clone();
                                            }
                                        }
                                    });
                            });

                            let can_apply = !running
                                && !self.selected_preset_id.is_empty()
                                && custom_presets.iter().any(|p| p.id == self.selected_preset_id);
                            if ui
                                .add_enabled(
                                    can_apply,
                                    egui::Button::new(
                                        RichText::new("Apply")
                                            .font(theme::font_semibold(12.0))
                                            .color(BadgeTone::Teal.accent()),
                                    )
                                    .fill(BadgeTone::Teal.fill())
                                    .stroke(Stroke::new(1.0, BadgeTone::Teal.border()))
                                    .corner_radius(CornerRadius::same(7)),
                                )
                                .clicked()
                            {
                                state.rpc.call(
                                    "home:apply_preset",
                                    "graphics:apply_preset",
                                    json!({
                                        "console": state.console_tier.as_str(),
                                        "id": self.selected_preset_id,
                                    }),
                                );
                            }
                        });

                        ui.add_space(8.0);

                        // NGX Crash Markers / lost-with status
                        if !markers.is_empty() {
                            for (id, name) in &markers {
                                if widgets::callout_banner(
                                    ui,
                                    BadgeTone::Gold,
                                    "NGX Recovery Marker Detected",
                                    &format!(
                                        "{name} in %TEMP% auto-disables DLSS 5 NR / Frame Warp until cleared."
                                    ),
                                    if running { None } else { Some("Safe Clear") },
                                ) {
                                    state.rpc.call(
                                        "global:clear_marker",
                                        "launch:clear_crash_marker",
                                        json!({ "id": id }),
                                    );
                                }
                                ui.add_space(4.0);
                            }
                        } else if let Some(ref lw) = lost_with {
                            widgets::callout_banner(
                                ui,
                                BadgeTone::Gold,
                                "Previous Setting Crash Reset (lost-with.txt)",
                                &format!("Hustler will auto-reset `{lw}` on next launch."),
                                None,
                            );
                        } else {
                            widgets::callout_banner(
                                ui,
                                BadgeTone::Teal,
                                "Recovery Status Clean",
                                "Zero stale NGX crash markers or lost-with resets detected.",
                                None,
                            );
                        }

                        ui.add_space(10.0);
                        ui.horizontal_wrapped(|ui| {
                            if widgets::accent_button(ui, "Rebuild Shaders", BadgeTone::Pink)
                                .on_hover_text(
                                    "Open Shader Rebuild Studio (bin\\render.pack & PSO cache tools)",
                                )
                                .clicked()
                            {
                                state.open_shader_rebuild();
                            }
                            if ui
                                .add_enabled(
                                    !running,
                                    egui::Button::new(
                                        RichText::new("Setup / Repair")
                                            .font(theme::font_semibold(12.0))
                                            .color(theme::text_primary()),
                                    )
                                    .fill(theme::bg_surface_2())
                                    .stroke(Stroke::new(1.0, theme::border_strong()))
                                    .corner_radius(CornerRadius::same(7)),
                                )
                                .clicked()
                            {
                                state.open_setup_wizard();
                            }
                            if widgets::secondary_button(ui, "Backup Vault").clicked() {
                                state.navigate_to_subtab(Route::Diagnostics, "backups");
                            }
                            if widgets::ghost_button(ui, "Refresh").clicked() {
                                state.refresh_global_state();
                                state.rpc.call(
                                    "home:presets",
                                    "graphics:list_presets",
                                    json!({ "console": state.console_tier.as_str() }),
                                );
                            }
                        });
                    });
                },
            );
        });
    }
}

impl LauncherView for HomeView {
    fn on_enter(&mut self, state: &mut SharedAppState) {
        if !self.hydrated {
            state.refresh_global_state();
        } else if state.preflight.is_some() {
            state.view_ready_for_screenshot = true;
        }
        if !self.presets_loaded {
            self.presets_loaded = true;
            state.rpc.call(
                "home:presets",
                "graphics:list_presets",
                json!({ "console": state.console_tier.as_str() }),
            );
        }
        self.apply_screenshot_state_once(state);
    }

    fn on_rpc_response(&mut self, msg: &RpcResponseMsg, state: &mut SharedAppState) -> bool {
        if msg.tag == "global:preflight" {
            self.hydrated = true;
            if let Ok(val) = &msg.result {
                if let Some(ap) = val.get("active_preset_id").and_then(|v| v.as_str()) {
                    self.active_preset_id = ap.to_string();
                }
                if let Some(ent_v) = val.get("entitlements") {
                    if let Ok(ent) = serde_json::from_value::<EntitlementPrefs>(ent_v.clone()) {
                        state.prefs.entitlements = ent;
                    }
                }
            }
            if state.active_route == Route::Home && state.preflight.is_some() {
                state.view_ready_for_screenshot = true;
            }
            return false;
        }
        if msg.tag == "global:bootstrap" {
            return false;
        }
        if msg.tag == "home:presets" {
            if let Ok(val) = &msg.result {
                if let Some(ap) = val.get("active_preset_id").and_then(|v| v.as_str()) {
                    self.active_preset_id = ap.to_string();
                }
                let arr_opt = val
                    .get("presets")
                    .and_then(|v| v.as_array())
                    .or_else(|| val.as_array());
                if let Some(arr) = arr_opt {
                    self.presets = arr
                        .iter()
                        .filter_map(|v| {
                            let id = v.get("id")?.as_str()?.to_string();
                            let name = v
                                .get("name")
                                .and_then(|n| n.as_str())
                                .unwrap_or(&id)
                                .to_string();
                            let tagline = v
                                .get("tagline")
                                .and_then(|t| t.as_str())
                                .unwrap_or("")
                                .to_string();
                            let builtin = v
                                .get("builtin")
                                .and_then(|b| b.as_bool())
                                .unwrap_or(false);
                            Some(PresetEntry {
                                id,
                                name,
                                tagline,
                                builtin,
                            })
                        })
                        .collect();
                    if !self
                        .presets
                        .iter()
                        .any(|p| !p.builtin && p.id == self.selected_preset_id)
                    {
                        self.selected_preset_id = self
                            .presets
                            .iter()
                            .find(|p| !p.builtin)
                            .map(|p| p.id.clone())
                            .unwrap_or_default();
                    }
                }
            }
            return true;
        }
        if let Some(tier_str) = msg.tag.strip_prefix("home:set_tier:") {
            match &msg.result {
                Ok(_) => {
                    if let Some(t) = ConsoleTier::from_str_opt(tier_str) {
                        state.console_tier = t;
                        state.push_toast(
                            BadgeTone::Teal,
                            format!("Switched to {}", t.display_name()),
                            format!("Active profile: {}\\7952987A", t.data_folder_name()),
                        );
                    }
                    state.refresh_global_state();
                    state.rpc.call(
                        "home:presets",
                        "graphics:list_presets",
                        json!({ "console": state.console_tier.as_str() }),
                    );
                }
                Err(err) => {
                    state.push_toast(BadgeTone::Crimson, "Profile Switch Failed", &err.message);
                }
            }
            return true;
        }
        if let Some(label) = msg.tag.strip_prefix("home:quick_patch:") {
            match &msg.result {
                Ok(_) => {
                    state.push_toast(
                        BadgeTone::Mint,
                        "Saved",
                        format!("{label} updated for {}.", state.console_tier.display_name()),
                    );
                    state.refresh_global_state();
                    state.rpc.call(
                        "home:presets",
                        "graphics:list_presets",
                        json!({ "console": state.console_tier.as_str() }),
                    );
                }
                Err(err) => {
                    state.push_toast(BadgeTone::Crimson, "Update Failed", &err.message);
                }
            }
            return true;
        }
        if msg.tag == "home:apply_preset" {
            match &msg.result {
                Ok(val) => {
                    let pname = val
                        .get("applied_preset_name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("Graphics Preset");
                    if let Some(ap) = val.get("active_preset_id").and_then(|v| v.as_str()) {
                        self.active_preset_id = ap.to_string();
                    }
                    state.push_toast(
                        BadgeTone::Mint,
                        "Preset Applied",
                        format!(
                            "Applied \"{pname}\" to {}.",
                            state.console_tier.display_name()
                        ),
                    );
                    state.refresh_global_state();
                    state.rpc.call(
                        "home:presets",
                        "graphics:list_presets",
                        json!({ "console": state.console_tier.as_str() }),
                    );
                }
                Err(err) => {
                    state.push_toast(BadgeTone::Crimson, "Preset Error", &err.message);
                }
            }
            return true;
        }
        if msg.tag == "home:set_entitlements" {
            match &msg.result {
                Ok(val) => {
                    if let Some(ent_v) = val.get("entitlements") {
                        if let Ok(ent) = serde_json::from_value::<EntitlementPrefs>(ent_v.clone()) {
                            state.prefs.entitlements = ent;
                        }
                    }
                    let msg_str = match val.get("resolved_larp_owned").and_then(|v| v.as_str()) {
                        Some(ids) => format!("Ultimate Edition active (LARP_OWNED={ids})."),
                        None => "Standard Edition active — LARP_OWNED omitted on launch.".to_string(),
                    };
                    state.push_toast(BadgeTone::Mint, "Edition Updated", msg_str);
                    state.refresh_global_state();
                }
                Err(err) => {
                    state.push_toast(BadgeTone::Crimson, "Entitlement Update Failed", &err.message);
                }
            }
            return true;
        }
        if msg.tag == "home:open_saves" || msg.tag == "home:open_play_cmd" {
            if let Err(err) = &msg.result {
                state.push_toast(BadgeTone::Crimson, "Action Failed", &err.message);
            }
            return true;
        }
        false
    }

    fn ui(&mut self, ui: &mut Ui, state: &mut SharedAppState) {
        self.apply_screenshot_state_once(state);

        let scroll_to_lower = state
            .screenshot_state
            .as_deref()
            .is_some_and(|s| s == "quick_overrides");
        let mut area = ScrollArea::vertical()
            .id_salt("home_main_scroll")
            .auto_shrink([false, false]);
        if scroll_to_lower {
            area = area.vertical_scroll_offset(700.0);
        }
        area.show(ui, |ui| {
                let avail_w = (ui.available_width() - 4.0).max(600.0);

                // 1. Official GTA VI Cinematic Hero Showcase + Launch Deck
                self.render_hero_showcase(ui, state, avail_w);
                ui.add_space(12.0);

                // 2. External Runner Scope Banner (only when non-builtin runner selected)
                if !state.active_runner_is_builtin() {
                    let notice = state
                        .active_runner_spec
                        .as_ref()
                        .and_then(|s| s.scope_notice.as_deref())
                        .unwrap_or("External runner selected — Graphics Studio, Controls Lab, and Mod Manager edit H:\\GTA6HUST (Hustler); external runners use their own local configs/mods unless Shared Data is enabled.");
                    if widgets::callout_banner(
                        ui,
                        BadgeTone::Teal,
                        &format!("External Runner Active: {}", state.active_runner_name()),
                        notice,
                        Some("Manage Runners"),
                    ) {
                        state.navigate(Route::Runners);
                    }
                    ui.add_space(10.0);
                }

                // 3. Series X vs Series S Switcher Cards
                self.render_tier_switcher(ui, state);
                ui.add_space(12.0);

                // 4. 6-Chip Clickable Preflight Health Strip (2 rows x 3 columns)
                self.render_preflight_strip(ui, state);
                ui.add_space(12.0);

                // 5. Quick Launch Overrides & Snapshots/Maintenance Cards
                self.render_lower_cards(ui, state, avail_w);
                ui.add_space(12.0);
            });
    }
}

fn runner_supports_no_native_mods(state: &SharedAppState) -> bool {
    state
        .active_runner_spec
        .as_ref()
        .map(|s| s.supports_no_native_mods)
        .unwrap_or(true)
}

fn active_saves_dir(state: &SharedAppState) -> String {
    let ptr = match state.console_tier {
        ConsoleTier::SeriesX => "/series_x_saves/path",
        ConsoleTier::SeriesS => "/series_s_saves/path",
    };
    state
        .preflight
        .as_ref()
        .and_then(|p| p.pointer(ptr))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| {
            state
                .app_ctx
                .paths
                .title_dir(state.console_tier)
                .display()
                .to_string()
        })
}

fn paint_glass_pill(
    painter: &egui::Painter,
    anchor: Pos2,
    dot_color: Color32,
    text: &str,
    right_aligned: bool,
) -> Rect {
    let galley = painter.layout_no_wrap(
        text.to_string(),
        theme::font_semibold(11.5),
        theme::text_primary(),
    );
    let pad_x = 10.0;
    let dot_space = 13.0;
    let w = pad_x * 2.0 + dot_space + galley.size().x;
    let h = 24.0;
    let left = if right_aligned {
        anchor.x - w
    } else {
        anchor.x
    };
    let rect = Rect::from_min_size(Pos2::new(left, anchor.y), Vec2::new(w, h));
    painter.rect_filled(
        rect,
        CornerRadius::same(12),
        theme::with_alpha(theme::bg_canvas(), 198),
    );
    painter.rect_stroke(
        rect,
        CornerRadius::same(12),
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 42)),
        StrokeKind::Inside,
    );
    painter.circle_filled(Pos2::new(rect.left() + pad_x + 3.5, rect.center().y), 3.5, dot_color);
    painter.galley(
        Pos2::new(
            rect.left() + pad_x + dot_space,
            rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        theme::text_primary(),
    );
    rect
}

#[allow(clippy::too_many_arguments)]
fn render_tier_card(
    ui: &mut Ui,
    title: &str,
    desc: &str,
    path_hint: &str,
    save_pill: &str,
    tone: BadgeTone,
    active: bool,
    enabled: bool,
) -> egui::Response {
    let fill = if active {
        theme::with_alpha(tone.accent(), 24)
    } else {
        theme::bg_surface_1()
    };
    let stroke_col = if active {
        tone.border()
    } else {
        theme::border_subtle()
    };

    let resp = Frame::new()
        .fill(fill)
        .stroke(Stroke::new(if active { 1.2 } else { 1.0 }, stroke_col))
        .corner_radius(CornerRadius::same(theme::RADIUS_MD))
        .inner_margin(Margin::symmetric(14, 11))
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (dot_r, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                    ui.painter().circle_filled(dot_r.center(), 4.0, tone.accent());
                    ui.label(
                        RichText::new(title)
                            .font(theme::font_display(14.0))
                            .color(theme::text_primary()),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        widgets::pill_badge(
                            ui,
                            if active { "Active" } else { "Switch" },
                            if active { tone } else { BadgeTone::Neutral },
                        );
                    });
                });
                ui.add_space(4.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(desc)
                            .font(theme::font_body(11.5))
                            .color(theme::text_secondary()),
                    )
                    .wrap(),
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        widgets::pill_badge(ui, save_pill, BadgeTone::Neutral);
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(path_hint)
                                        .font(theme::font_mono(10.5))
                                        .color(theme::text_muted()),
                                )
                                .truncate(),
                            );
                        });
                    });
                });
            });
        })
        .response;

    if active {
        let r = resp.rect;
        let bar = Rect::from_min_max(
            Pos2::new(r.left() + 1.0, r.top() + 8.0),
            Pos2::new(r.left() + 4.0, r.bottom() - 8.0),
        );
        ui.painter()
            .rect_filled(bar, CornerRadius::same(2), tone.accent());
    }

    let sense = if enabled && !active {
        Sense::click()
    } else {
        Sense::hover()
    };
    let click_resp = ui.interact(resp.rect, ui.scope_id().with(title), sense);
    if enabled && !active && click_resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        ui.painter().rect_stroke(
            resp.rect,
            CornerRadius::same(theme::RADIUS_MD),
            Stroke::new(1.0, theme::border_pink_glow()),
            StrokeKind::Inside,
        );
    }
    click_resp
}

fn render_preflight_chip(
    ui: &mut Ui,
    kicker: &str,
    value: &str,
    sub: &str,
    tone: BadgeTone,
) -> bool {
    let border = match tone {
        BadgeTone::Crimson => theme::with_alpha(theme::accent_crimson(), 120),
        BadgeTone::Gold => theme::with_alpha(theme::accent_gold(), 110),
        _ => theme::border_subtle(),
    };

    let resp = Frame::new()
        .fill(theme::bg_surface_1())
        .stroke(Stroke::new(1.0, border))
        .corner_radius(CornerRadius::same(theme::RADIUS_MD))
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.set_min_width(ui.available_width());
                ui.set_min_height(60.0);
                // Row 1: Kicker + status dot
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(kicker)
                            .font(theme::font_semibold(10.0))
                            .color(theme::text_muted()),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let (dot_r, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                        ui.painter().circle_filled(dot_r.center(), 3.5, tone.accent());
                    });
                });
                ui.add_space(4.0);
                // Row 2: Bold primary status value
                ui.add(
                    egui::Label::new(
                        RichText::new(value)
                            .font(theme::font_semibold(13.0))
                            .color(theme::text_primary()),
                    )
                    .truncate(),
                );
                ui.add_space(3.0);
                // Row 3: Wrapped subtitle
                ui.add(
                    egui::Label::new(
                        RichText::new(sub)
                            .font(theme::font_mono(10.8))
                            .color(theme::text_secondary()),
                    )
                    .wrap(),
                );
            });
        })
        .response;

    let click = ui.interact(resp.rect, ui.scope_id().with(("pf_chip", kicker)), Sense::click());
    if click.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        ui.painter().rect_stroke(
            resp.rect,
            CornerRadius::same(theme::RADIUS_MD),
            Stroke::new(1.0, theme::border_pink_glow()),
            StrokeKind::Inside,
        );
    }
    click.on_hover_text(sub).clicked()
}

fn pf_bool(pf: Option<&Value>, key: &str, default: bool) -> bool {
    pf.and_then(|p| p.get(key))
        .and_then(|v| v.as_bool())
        .unwrap_or(default)
}

fn pf_u64(pf: Option<&Value>, key: &str) -> Option<u64> {
    pf.and_then(|p| p.get(key)).and_then(|v| v.as_u64())
}

fn pf_str(pf: Option<&Value>, key: &str) -> String {
    pf.and_then(|p| p.get(key))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string()
}

fn pf_str_or(pf: Option<&Value>, key: &str, default: &str) -> String {
    pf.and_then(|p| p.get(key))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(default)
        .to_string()
}

fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let units = ["KB", "MB", "GB", "TB"];
    let mut val = bytes as f64 / 1024.0;
    let mut idx = 0usize;
    while val >= 1024.0 && idx + 1 < units.len() {
        val /= 1024.0;
        idx += 1;
    }
    if val >= 100.0 {
        format!("{val:.0} {}", units[idx])
    } else {
        format!("{val:.1} {}", units[idx])
    }
}
