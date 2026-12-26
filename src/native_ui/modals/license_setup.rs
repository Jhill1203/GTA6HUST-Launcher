use crate::native_ui::state::{LaunchMode, SharedAppState};
use crate::native_ui::widgets::BadgeTone;
use crate::native_ui::{ansi, theme, widgets};
use egui::{
    Align2, Area, Color32, CornerRadius, Frame, Id, Margin, Order, RichText, ScrollArea, Stroke,
    Vec2, Window,
};
use serde_json::json;

#[derive(Debug, Clone)]
struct SetupStepSelection {
    initialized: bool,
    fetch_direct3d: bool,
    rebuild_larp: bool,
    rebuild_shaders: bool,
}

impl Default for SetupStepSelection {
    fn default() -> Self {
        Self {
            initialized: false,
            fetch_direct3d: true,
            rebuild_larp: true,
            rebuild_shaders: true,
        }
    }
}

/// Global Safe/Vanilla Launch modal + MS/NVIDIA License & Setup Wizard modal.
pub fn show(ctx: &egui::Context, state: &mut SharedAppState) {
    show_safe_launch_modal(ctx, state);
    show_setup_wizard_modal(ctx, state);
}

fn show_safe_launch_modal(ctx: &egui::Context, state: &mut SharedAppState) {
    if !state.safe_launch_modal.open {
        return;
    }
    let mode = state.safe_launch_modal.mode;
    let is_full_vanilla = mode == LaunchMode::FullVanilla;
    let bindings_enabled = state
        .preflight
        .as_ref()
        .and_then(|p| p.get("bindings_enabled"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    let screen = ctx.content_rect();
    Area::new(Id::unique("safe_launch_backdrop"))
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

    let mut close = false;
    let mut confirm = false;
    let modal_frame = Frame::window(&ctx.style_of(egui::Theme::Dark))
        .fill(theme::bg_surface_1())
        .stroke(Stroke::new(1.2, theme::border_pink_glow()))
        .corner_radius(CornerRadius::same(theme::RADIUS_LG));

    Window::new(if is_full_vanilla {
        "Confirm Full Vanilla Launch"
    } else {
        "Confirm Safe Mode Launch"
    })
    .id(Id::unique("safe_launch_modal_win"))
    .frame(modal_frame)
    .collapsible(false)
    .resizable(false)
    .fade_in(false)
    .order(Order::Foreground)
    .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
    .fixed_size(Vec2::new(560.0, 325.0))
    .show(ctx, |ui| {
        ui.horizontal_wrapped(|ui| {
            widgets::pill_badge(
                ui,
                mode.label(),
                if is_full_vanilla {
                    BadgeTone::Pink
                } else {
                    BadgeTone::Gold
                },
            );
            widgets::pill_badge(
                ui,
                &format!("Runner: {}", state.active_runner_name()),
                BadgeTone::Violet,
            );
            widgets::pill_badge(
                ui,
                state.console_tier.display_name(),
                if state.console_tier == crate::core::paths::ConsoleTier::SeriesS {
                    BadgeTone::Gold
                } else {
                    BadgeTone::Teal
                },
            );
        });

        ui.add_space(8.0);
        let desc = match mode {
            LaunchMode::NoNativeMods => {
                "Sets LARP_NO_MODS=1 so Hustler skips bin\\mods\\ (.dll/.asi, including TrueKeys). VISE plugins/scripts loaded via bin\\xinput1_4.dll remain active."
            }
            LaunchMode::FullVanilla => {
                "Sets LARP_NO_MODS=1 AND temporarily pauses bin\\xinput1_4.dll -> xinput1_4.dll.off for this run, recording .launcher\\crash-recovery.json so VISE restores automatically on exit or crash."
            }
            LaunchMode::Normal => "Standard parity launch.",
        };
        widgets::callout_banner(
            ui,
            if is_full_vanilla {
                BadgeTone::Pink
            } else {
                BadgeTone::Gold
            },
            if is_full_vanilla {
                "Hustler Native Mods + VISE Proxy Paused"
            } else {
                "Hustler Native Mods Disabled"
            },
            desc,
            None,
        );
        ui.add_space(10.0);

        if !bindings_enabled {
            widgets::surface_card(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    widgets::toggle_switch(
                        ui,
                        &mut state.safe_launch_modal.temp_enable_builtin_kbm,
                        true,
                    );
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new("Enable temporary Hustler Built-In KBM (zero-mutation)")
                                .font(theme::font_semibold(12.5))
                                .color(theme::text_primary()),
                        );
                        ui.label(
                            RichText::new(
                                "TrueKeys will not load while bindings.ini has Enabled = 0. When ON, launcher uses isolated .launcher\\safe-bindings.ini via LARP_MNK_BINDINGS — zero writes to bindings.ini.",
                            )
                            .font(theme::font_body(11.5))
                            .color(theme::text_muted()),
                        );
                    });
                });
            });
        }

        ui.add_space(14.0);
        ui.horizontal(|ui| {
            if widgets::ghost_button(ui, "Cancel").clicked() {
                close = true;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if widgets::gradient_cta_button(
                    ui,
                    if is_full_vanilla {
                        "Launch Full Vanilla"
                    } else {
                        "Launch Without Native Mods"
                    },
                    None,
                    Vec2::new(210.0, 36.0),
                    !state.is_game_running(),
                )
                .clicked()
                {
                    confirm = true;
                    close = true;
                }
            });
        });
    });

    if confirm {
        let temp_kbm = !bindings_enabled && state.safe_launch_modal.temp_enable_builtin_kbm;
        state.execute_launch(mode, temp_kbm);
    }
    if close {
        state.safe_launch_modal.open = false;
    }
}

fn show_setup_wizard_modal(ctx: &egui::Context, state: &mut SharedAppState) {
    if !state.setup_wizard.open {
        return;
    }

    let step_state_id = Id::unique("setup_wizard_step_sel");
    let mut steps = ctx.data_mut(|d| {
        d.get_temp::<SetupStepSelection>(step_state_id)
            .unwrap_or_default()
    });

    let pf = state.preflight.as_ref();
    let d3d_ok = pf
        .and_then(|p| p.get("direct3d_ok"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let nv_ok = pf
        .and_then(|p| p.get("nvidia_ok"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let larp_ok = pf
        .and_then(|p| p.get("larp_exists"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let pack_ok = pf
        .and_then(|p| p.get("render_pack_exists"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let made_ok = pf
        .and_then(|p| p.get("made_ok"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let game_dir = pf
        .and_then(|p| p.get("game_dir"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    if !steps.initialized {
        steps.initialized = true;
        steps.fetch_direct3d = !d3d_ok;
        state.setup_wizard.fetch_nvidia = !nv_ok;
        steps.rebuild_larp = !larp_ok || !made_ok;
        steps.rebuild_shaders = !pack_ok || !made_ok;
        // If everything is already green, default to shader rebuild so user has a clear action.
        if !steps.fetch_direct3d
            && !state.setup_wizard.fetch_nvidia
            && !steps.rebuild_larp
            && !steps.rebuild_shaders
        {
            steps.rebuild_shaders = true;
        }
    }

    let screen = ctx.content_rect();
    Area::new(Id::unique("setup_wizard_backdrop"))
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

    let mut close = false;
    let mut start_setup = false;
    let running = state.setup_wizard.running;
    let modal_frame = Frame::window(&ctx.style_of(egui::Theme::Dark))
        .fill(theme::bg_surface_1())
        .stroke(Stroke::new(1.2, theme::border_pink_glow()))
        .corner_radius(CornerRadius::same(theme::RADIUS_LG));

    Window::new("Port Setup, Runtime Fetch & Shader Repair")
        .id(Id::unique("setup_wizard_modal_win"))
        .frame(modal_frame)
        .collapsible(false)
        .resizable(false)
        .fade_in(false)
        .order(Order::Foreground)
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .fixed_size(Vec2::new(660.0, 520.0))
        .show(ctx, |ui| {
            ui.label(
                RichText::new(
                    "Full PLAY.cmd setup parity with live progress — PLAY.cmd stays unmodified on disk and your game folder stays strictly read-only.",
                )
                .font(theme::font_body(12.2))
                .color(theme::text_secondary()),
            );
            ui.add_space(6.0);

            if !game_dir.is_empty() {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Game Dir:")
                            .font(theme::font_semibold(11.5))
                            .color(theme::text_muted()),
                    );
                    ui.label(
                        RichText::new(&game_dir)
                            .font(theme::font_mono(11.5))
                            .color(theme::text_primary()),
                    );
                });
                ui.add_space(6.0);
            }

            widgets::surface_card(ui, |ui| {
                ui.set_min_width(ui.available_width());

                ui.horizontal(|ui| {
                    widgets::toggle_switch(ui, &mut steps.fetch_direct3d, !running);
                    ui.label(
                        RichText::new("Fetch Microsoft Direct3D 12 Agility SDK 1.621.0 (34 MB, SHA-256 verified)")
                            .font(theme::font_semibold(12.0))
                            .color(theme::text_primary()),
                    );
                    widgets::pill_badge(
                        ui,
                        if d3d_ok { "Present" } else { "Missing" },
                        if d3d_ok { BadgeTone::Mint } else { BadgeTone::Crimson },
                    );
                });
                ui.add_space(4.0);

                ui.horizontal(|ui| {
                    widgets::toggle_switch(ui, &mut state.setup_wizard.fetch_nvidia, !running);
                    ui.label(
                        RichText::new("Fetch NVIDIA DLSS / Ray Reconstruction / Streamline (263 MB, RTX cards)")
                            .font(theme::font_semibold(12.0))
                            .color(theme::text_primary()),
                    );
                    widgets::pill_badge(
                        ui,
                        if nv_ok { "Present" } else { "Optional" },
                        if nv_ok { BadgeTone::Mint } else { BadgeTone::Neutral },
                    );
                });
                ui.add_space(4.0);

                ui.horizontal(|ui| {
                    widgets::toggle_switch(ui, &mut steps.rebuild_larp, !running);
                    ui.label(
                        RichText::new("Build PC Program (bin\\larp.exe via hustler.exe pc-program)")
                            .font(theme::font_semibold(12.0))
                            .color(theme::text_primary()),
                    );
                    widgets::pill_badge(
                        ui,
                        if larp_ok { "Built" } else { "Needed" },
                        if larp_ok { BadgeTone::Mint } else { BadgeTone::Gold },
                    );
                });
                ui.add_space(4.0);

                ui.horizontal(|ui| {
                    widgets::toggle_switch(ui, &mut steps.rebuild_shaders, !running);
                    ui.label(
                        RichText::new("Compile Shader Pack (bin\\render.pack via resumable shadermaker)")
                            .font(theme::font_semibold(12.0))
                            .color(theme::text_primary()),
                    );
                    widgets::pill_badge(
                        ui,
                        if pack_ok { "Ready" } else { "Needed" },
                        if pack_ok { BadgeTone::Mint } else { BadgeTone::Gold },
                    );
                });

                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("SHADER_THREADS:")
                            .font(theme::font_mono(11.5))
                            .color(theme::text_secondary()),
                    );
                    ui.add_enabled(
                        !running,
                        egui::Slider::new(&mut state.setup_wizard.shader_threads, 1..=32),
                    );
                });
            });

            let needs_license = steps.fetch_direct3d || state.setup_wizard.fetch_nvidia;
            if needs_license {
                ui.add_space(6.0);
                widgets::callout_banner(
                    ui,
                    BadgeTone::Teal,
                    "Third-Party Publisher Licenses",
                    "Microsoft D3D12 (nuget.org/packages/Microsoft.Direct3D.D3D12/1.621.0/License) & NVIDIA Streamline/DLSS (github.com/NVIDIA) apply to fetched runtimes.",
                    None,
                );
                ui.add_space(4.0);
                ui.add_enabled(
                    !running,
                    egui::Checkbox::new(
                        &mut state.setup_wizard.license_accepted,
                        "I accept Microsoft Direct3D 12 and/or NVIDIA Streamline/DLSS publisher licenses",
                    ),
                );
            }

            ui.add_space(8.0);
            ui.label(
                RichText::new(&state.setup_wizard.step_label)
                    .font(theme::font_semibold(12.0))
                    .color(theme::accent_teal()),
            );
            ui.add(
                egui::ProgressBar::new(state.setup_wizard.progress_pct.clamp(0.0, 1.0))
                    .show_percentage(),
            );
            if let Some(ref err) = state.setup_wizard.last_error {
                ui.add_space(4.0);
                widgets::callout_banner(ui, BadgeTone::Crimson, "Setup Error", err, None);
            }

            ui.add_space(6.0);
            Frame::new()
                .fill(theme::bg_input())
                .stroke(Stroke::new(1.0, theme::border_subtle()))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::same(8))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    let total_lines = state.setup_wizard.log_lines.len();
                    ScrollArea::vertical()
                        .id_salt("setup_wizard_log_scroll")
                        .max_height(105.0)
                        .stick_to_bottom(true)
                        .auto_shrink([false, false])
                        .show_rows(ui, 16.0, total_lines.max(1), |ui, range| {
                            if total_lines == 0 {
                                ui.label(
                                    RichText::new("Setup output will stream here once started.")
                                        .font(theme::font_mono(11.0))
                                        .color(theme::text_muted()),
                                );
                                return;
                            }
                            for i in range {
                                if let Some(line) = state.setup_wizard.log_lines.get(i) {
                                    ui.add(
                                        egui::Label::new(ansi::ansi_line_to_layout_job(
                                            line,
                                            11.0,
                                            theme::text_secondary(),
                                        ))
                                        .extend(),
                                    );
                                }
                            }
                        });
                });

            ui.add_space(10.0);
            let any_step = steps.fetch_direct3d
                || state.setup_wizard.fetch_nvidia
                || steps.rebuild_larp
                || steps.rebuild_shaders;
            let can_start = !running
                && any_step
                && (!needs_license || state.setup_wizard.license_accepted)
                && !state.is_game_running();

            ui.horizontal(|ui| {
                if ui
                    .add_enabled(!running, egui::Button::new("Close"))
                    .clicked()
                {
                    close = true;
                }
                if ui
                    .add_enabled(
                        !running,
                        egui::Button::new(
                            RichText::new("PLAY.cmd Terminal")
                                .font(theme::font_body(12.0))
                                .color(theme::text_secondary()),
                        )
                        .fill(Color32::TRANSPARENT)
                        .stroke(Stroke::NONE),
                    )
                    .clicked()
                {
                    state.rpc.call(
                        "diag:open_play_cmd",
                        "launch:open_play_cmd_setup",
                        json!({}),
                    );
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if widgets::gradient_cta_button(
                        ui,
                        if running {
                            "Running Setup..."
                        } else {
                            "Run Setup / Repair"
                        },
                        None,
                        Vec2::new(186.0, 34.0),
                        can_start,
                    )
                    .clicked()
                    {
                        start_setup = true;
                    }
                });
            });
        });

    if start_setup {
        state.setup_wizard.running = true;
        state.setup_wizard.last_error = None;
        state.setup_wizard.log_lines.clear();
        state.setup_wizard.progress_pct = 0.02;
        state.setup_wizard.step_label = "Starting setup pipeline...".to_string();
        state.rpc.call(
            "global:run_setup",
            "launch:run_setup",
            json!({
                "game_dir": game_dir,
                "fetch_direct3d": steps.fetch_direct3d,
                "fetch_nvidia": state.setup_wizard.fetch_nvidia,
                "rebuild_larp": steps.rebuild_larp,
                "rebuild_shaders": steps.rebuild_shaders,
                "shader_threads": state.setup_wizard.shader_threads,
                "licenses_accepted": state.setup_wizard.license_accepted,
            }),
        );
    }

    if close {
        steps.initialized = false;
        state.setup_wizard.open = false;
        state.setup_wizard.release_transient_buffers();
    }

    ctx.data_mut(|d| d.insert_temp(step_state_id, steps));
}
