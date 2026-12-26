use crate::native_ui::state::{ShaderActionMode, SharedAppState};
use crate::native_ui::widgets::BadgeTone;
use crate::native_ui::{ansi, theme, widgets};
use egui::{
    Align2, Area, Color32, CornerRadius, Frame, Id, Margin, Order, RichText, ScrollArea, Sense,
    Stroke, StrokeKind, Ui, Vec2, Window,
};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// GTA VI Vice-Noir native **Shader Rebuild Studio** modal.
///
/// - Opaque `Order::Foreground` + `.fade_in(false)` over `Order::Middle` dark scrim.
/// - Displays live read-only telemetry (`render.pack`, `shaders.rpf`, PSO Pipeline Cache,
///   DirectStorage Cache, resumable parts, GPU vendor & shader pair count).
/// - 3 modes: Incremental / Resume Rebuild, Clean Full Rebuild (with Backup & Auto-Restore
///   and optional PSO cache clearing), and Clear PSO Pipeline Cache Only.
/// - Zero unconditional `request_repaint` when idle (only ticks timer while actively building).
pub fn show(ctx: &egui::Context, state: &mut SharedAppState) {
    if !state.shader_rebuild.open {
        return;
    }

    let screen = ctx.content_rect();
    Area::new(Id::unique("shader_rebuild_backdrop"))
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

    let modal_w = 770.0_f32.min((screen.width() - 40.0).max(620.0));
    let modal_h = 665.0_f32.min((screen.height() - 40.0).max(540.0));

    let modal_frame = Frame::window(&ctx.style_of(egui::Theme::Dark))
        .fill(theme::bg_surface_1())
        .stroke(Stroke::new(1.2, theme::border_pink_glow()))
        .corner_radius(CornerRadius::same(theme::RADIUS_LG));

    let running = state.shader_rebuild.running;
    let cancelling = state.shader_rebuild.cancelling;
    let clearing_pso = state.shader_rebuild.clearing_pso;
    let busy = running || clearing_pso;
    let game_locked = state.is_game_running() && !running;

    let mut close = false;
    let mut trigger_refresh = false;
    let mut trigger_rebuild = false;
    let mut trigger_cancel = false;
    let mut trigger_clear_pso = false;
    let mut trigger_open_cache = false;

    Window::new("Shader Rebuild Studio")
        .id(Id::unique("shader_rebuild_modal_win"))
        .frame(modal_frame)
        .collapsible(false)
        .resizable(false)
        .fade_in(false)
        .order(Order::Foreground)
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .fixed_size(Vec2::new(modal_w, modal_h))
        .show(ctx, |ui| {
            // ── Header subtitle & live status pill ─────────────────────────
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(
                        "Compile bin\\render.pack via shadermaker.exe or clear D3D12 PSO caches. Your game folder stays strictly read-only.",
                    )
                    .font(theme::font_body(11.8))
                    .color(theme::text_secondary()),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add_enabled(
                            !busy,
                            egui::Button::new(
                                RichText::new("Refresh")
                                    .font(theme::font_body(11.5))
                                    .color(theme::text_secondary()),
                            )
                            .fill(Color32::TRANSPARENT)
                            .stroke(Stroke::NONE),
                        )
                        .clicked()
                    {
                        trigger_refresh = true;
                    }
                    let (pill_txt, pill_tone) = if running {
                        ("Compiling Shaders", BadgeTone::Gold)
                    } else if clearing_pso {
                        ("Clearing PSO Cache", BadgeTone::Teal)
                    } else if game_locked {
                        ("Locked (423 · Game Running)", BadgeTone::Crimson)
                    } else {
                        ("Ready", BadgeTone::Mint)
                    };
                    widgets::pill_badge(ui, pill_txt, pill_tone);
                });
            });

            ui.add_space(6.0);

            if game_locked {
                widgets::callout_banner(
                    ui,
                    BadgeTone::Crimson,
                    "Game-Running Lock Active (423 LOCKED)",
                    "Close Grand Theft Auto VI before rebuilding shaders or clearing cache\\pipelines\\pc\\.",
                    None,
                );
                ui.add_space(6.0);
            }

            // ── Telemetry Snapshot (2x2 Grid) ──────────────────────────────
            let status_ref = state.shader_rebuild.status.as_ref();
            let shadermaker_ok = val_bool(status_ref, "shadermaker_exists", false);
            let rpf_ok = val_bool(status_ref, "shaders_rpf_exists", false);
            let rpf_bytes = val_u64(status_ref, "shaders_rpf_bytes", 0);
            let pack_ok = val_bool(status_ref, "render_pack_exists", false);
            let pack_bytes = val_u64(status_ref, "render_pack_bytes", 0);
            let pack_mod = val_str(status_ref, "render_pack_modified_utc");
            let pack_bak = val_bool(status_ref, "render_pack_backup_exists", false);
            let prog_count = val_u64(status_ref, "manifest_program_count", 0);
            let gpu_vendor = val_str(status_ref, "manifest_gpu_vendor");
            let pso_total_bytes = val_ptr_u64(status_ref, "/pso_cache/total_bytes", 0);
            let pso_clearable_files = val_ptr_u64(status_ref, "/pso_cache/clearable_files", 0);
            let pso_clearable_bytes = val_ptr_u64(status_ref, "/pso_cache/clearable_bytes", 0);
            let pso_collected_cnt = val_ptr_u64(status_ref, "/pso_cache/collected_txt_count", 0);
            let dstorage_bytes = val_u64(status_ref, "dstorage_cache_bytes", 0);
            let parts_has = val_ptr_bool(status_ref, "/shader_parts_cache/has_resumable_parts", false);
            let parts_count = val_ptr_u64(status_ref, "/shader_parts_cache/part_files", 0);
            let parts_total_files = val_ptr_u64(status_ref, "/shader_parts_cache/total_files", 0);
            let parts_bytes = val_ptr_u64(status_ref, "/shader_parts_cache/total_bytes", 0);
            let logical_cpus = val_u64(status_ref, "logical_cpus", 8).clamp(1, 256) as u32;
            let rec_threads = val_u64(
                status_ref,
                "recommended_threads",
                (logical_cpus.div_ceil(2)).clamp(1, 256) as u64,
            )
            .clamp(1, 256) as u32;

            let scroll_h = (ui.available_height() - 46.0).max(260.0);
            ScrollArea::vertical()
                .id_salt("shader_rebuild_body_scroll")
                .max_height(scroll_h)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if state.shader_rebuild.loading_status && status_ref.is_none() {
                        widgets::loading_spinner_row(ui, "Inspecting shader pack and caches...");
                        ui.add_space(6.0);
                    } else {
                        // Row 1: render.pack & Source shaders.rpf
                        ui.columns(2, |cols| {
                            let pack_val = if pack_ok {
                                format!(
                                    "{}{}",
                                    format_bytes(pack_bytes),
                                    if prog_count > 0 {
                                        format!(" · {} pairs", format_count(prog_count))
                                    } else {
                                        String::new()
                                    }
                                )
                            } else {
                                "Not Compiled Yet".to_string()
                            };
                            let mut pack_sub = if pack_ok && !pack_mod.is_empty() {
                                format!("Updated {}", short_utc(&pack_mod))
                            } else if pack_ok {
                                "bin\\render.pack present".to_string()
                            } else {
                                "Run Clean Full or Incremental Rebuild".to_string()
                            };
                            if pack_bak {
                                pack_sub.push_str(" · .bak present");
                            }
                            let vendor_badge = if !gpu_vendor.is_empty() {
                                Some((gpu_vendor.as_str(), BadgeTone::Teal))
                            } else if pack_ok {
                                Some(("Ready", BadgeTone::Mint))
                            } else {
                                Some(("Missing", BadgeTone::Gold))
                            };
                            render_telemetry_tile(
                                &mut cols[0],
                                "SHADER PACK (bin\\render.pack)",
                                &pack_val,
                                &pack_sub,
                                if pack_ok { BadgeTone::Mint } else { BadgeTone::Gold },
                                vendor_badge,
                            );

                            let rpf_val = if rpf_ok {
                                format!("shaders.rpf ({})", format_bytes(rpf_bytes))
                            } else {
                                "shaders.rpf Missing".to_string()
                            };
                            let parts_str = if parts_has {
                                format!(
                                    "Resumable: {} part(s) / {} file(s) ({})",
                                    parts_count,
                                    parts_total_files,
                                    format_bytes(parts_bytes)
                                )
                            } else {
                                "No partial shader parts queued".to_string()
                            };
                            render_telemetry_tile(
                                &mut cols[1],
                                "SOURCE & COMPILER (READ-ONLY)",
                                &rpf_val,
                                &parts_str,
                                if rpf_ok && shadermaker_ok {
                                    BadgeTone::Mint
                                } else {
                                    BadgeTone::Crimson
                                },
                                Some((
                                    if shadermaker_ok {
                                        "shadermaker OK"
                                    } else {
                                        "shadermaker Missing"
                                    },
                                    if shadermaker_ok {
                                        BadgeTone::Mint
                                    } else {
                                        BadgeTone::Crimson
                                    },
                                )),
                            );
                        });

                        ui.add_space(6.0);

                        // Row 2: PSO Pipeline Cache & DirectStorage Cache
                        ui.columns(2, |cols| {
                            let pso_val = if pso_total_bytes > 0 {
                                format_bytes(pso_total_bytes)
                            } else {
                                "Empty (0 B)".to_string()
                            };
                            let pso_sub = format!(
                                "{} clearable ({}) · {} collected list(s)",
                                pso_clearable_files,
                                format_bytes(pso_clearable_bytes),
                                pso_collected_cnt
                            );
                            render_telemetry_tile(
                                &mut cols[0],
                                "PSO PIPELINE CACHE (cache\\pipelines\\pc)",
                                &pso_val,
                                &pso_sub,
                                if pso_clearable_bytes > 0 {
                                    BadgeTone::Gold
                                } else {
                                    BadgeTone::Teal
                                },
                                Some(("Clearable", BadgeTone::Gold)),
                            );

                            let ds_val = if dstorage_bytes > 0 {
                                format_bytes(dstorage_bytes)
                            } else {
                                "0 B".to_string()
                            };
                            render_telemetry_tile(
                                &mut cols[1],
                                "DIRECTSTORAGE CACHE (cache\\dstorage)",
                                &ds_val,
                                "Asset streaming cache — never deleted by shader tools.",
                                BadgeTone::Teal,
                                Some(("Protected", BadgeTone::Teal)),
                            );
                        });
                    }

                    ui.add_space(10.0);

                    // ── 3-Mode Action Selector ─────────────────────────────
                    ui.label(
                        RichText::new("OPERATION MODE")
                            .font(theme::font_semibold(10.5))
                            .color(theme::text_muted()),
                    );
                    ui.add_space(4.0);

                    let current_mode = state.shader_rebuild.mode;
                    let mut next_mode = current_mode;
                    ui.columns(3, |cols| {
                        if render_mode_card(
                            &mut cols[0],
                            "Incremental / Resume",
                            "Resumes partial builds and compiles only newly seen pairs.",
                            "Fastest · Keeps pack",
                            BadgeTone::Teal,
                            current_mode == ShaderActionMode::Incremental,
                            !busy,
                        ) {
                            next_mode = ShaderActionMode::Incremental;
                        }
                        if render_mode_card(
                            &mut cols[1],
                            "Clean Full Rebuild",
                            "Recompiles render.pack from scratch with auto-backup safety.",
                            "Fresh pack · Optional PSO",
                            BadgeTone::Pink,
                            current_mode == ShaderActionMode::CleanFull,
                            !busy,
                        ) {
                            next_mode = ShaderActionMode::CleanFull;
                        }
                        if render_mode_card(
                            &mut cols[2],
                            "Clear PSO Cache Only",
                            "Removes pipelines.bin & ready-*.bin for GPU driver updates.",
                            "Instant · Keeps render.pack",
                            BadgeTone::Gold,
                            current_mode == ShaderActionMode::ClearPsoOnly,
                            !busy,
                        ) {
                            next_mode = ShaderActionMode::ClearPsoOnly;
                        }
                    });
                    state.shader_rebuild.mode = next_mode;

                    ui.add_space(8.0);

                    // ── Mode-Specific Options & Thread Slider ──────────────
                    widgets::surface_card(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        match state.shader_rebuild.mode {
                            ShaderActionMode::Incremental | ShaderActionMode::CleanFull => {
                                if state.shader_rebuild.mode == ShaderActionMode::CleanFull {
                                    ui.horizontal_wrapped(|ui| {
                                        widgets::toggle_switch(
                                            ui,
                                            &mut state.shader_rebuild.backup_existing_pack,
                                            !busy,
                                        );
                                        ui.label(
                                            RichText::new(
                                                "Backup existing bin\\render.pack (.bak) & auto-restore on cancel or error",
                                            )
                                            .font(theme::font_semibold(12.0))
                                            .color(theme::text_primary()),
                                        );
                                        widgets::pill_badge(ui, "Recommended", BadgeTone::Mint);
                                    });
                                    ui.add_space(4.0);
                                    ui.horizontal_wrapped(|ui| {
                                        ui.add_enabled(
                                            !busy,
                                            egui::Checkbox::new(
                                                &mut state.shader_rebuild.also_clear_pso_cache,
                                                "Also clear PSO Pipeline Cache (cache\\pipelines\\pc\\pipelines.bin & ready-*.bin)",
                                            ),
                                        );
                                    });
                                    ui.add_space(6.0);
                                } else {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.add_enabled(
                                            !busy,
                                            egui::Checkbox::new(
                                                &mut state.shader_rebuild.also_clear_pso_cache,
                                                "Also clear PSO Pipeline Cache before resuming",
                                            ),
                                        );
                                    });
                                    ui.add_space(6.0);
                                }

                                // SHADER_THREADS Slider with 50% Sweet Spot marker
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        RichText::new("SHADER_THREADS:")
                                            .font(theme::font_mono(11.8))
                                            .color(theme::text_secondary()),
                                    );
                                    let max_t = logical_cpus.max(1);
                                    state.shader_rebuild.threads =
                                        state.shader_rebuild.threads.clamp(1, max_t);
                                    ui.add_enabled(
                                        !busy,
                                        egui::Slider::new(
                                            &mut state.shader_rebuild.threads,
                                            1..=max_t,
                                        )
                                        .suffix(format!(" / {max_t} logical CPUs")),
                                    );
                                    let is_rec = state.shader_rebuild.threads == rec_threads;
                                    if ui
                                        .add_enabled(
                                            !busy && !is_rec,
                                            egui::Button::new(
                                                RichText::new(format!(
                                                    "50% Sweet Spot ({rec_threads})"
                                                ))
                                                .font(theme::font_semibold(11.0))
                                                .color(if is_rec {
                                                    BadgeTone::Mint.accent()
                                                } else {
                                                    BadgeTone::Teal.accent()
                                                }),
                                            )
                                            .fill(if is_rec {
                                                BadgeTone::Mint.fill()
                                            } else {
                                                BadgeTone::Teal.fill()
                                            })
                                            .stroke(Stroke::new(
                                                1.0,
                                                if is_rec {
                                                    BadgeTone::Mint.border()
                                                } else {
                                                    BadgeTone::Teal.border()
                                                },
                                            ))
                                            .corner_radius(CornerRadius::same(10)),
                                        )
                                        .clicked()
                                    {
                                        state.shader_rebuild.threads = rec_threads;
                                    }
                                });

                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new(
                                        "Typical clean build takes ~5-15 min depending on CPU cores. Game launch & config edits lock (423 LOCKED) while compiling; cancelling safely terminates shadermaker.exe and restores .bak if backed up.",
                                    )
                                    .font(theme::font_body(11.2))
                                    .color(theme::text_muted()),
                                );
                            }
                            ShaderActionMode::ClearPsoOnly => {
                                ui.label(
                                    RichText::new(
                                        "Best fix after an NVIDIA/AMD GPU driver update when in-game shader stutter or PSO crashes occur.",
                                    )
                                    .font(theme::font_semibold(12.0))
                                    .color(theme::text_primary()),
                                );
                                ui.add_space(4.0);
                                ui.add_enabled(
                                    !busy,
                                    egui::Checkbox::new(
                                        &mut state.shader_rebuild.include_collected,
                                        "Also remove collected*.txt pipeline collection logs (optional — forces full pipeline rediscovery)",
                                    ),
                                );
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new(
                                        "Only removes files strictly inside cache\\pipelines\\pc\\. Never touches bin\\render.pack, cache\\dstorage\\, or your game folder.",
                                    )
                                    .font(theme::font_body(11.2))
                                    .color(theme::text_muted()),
                                );
                            }
                        }
                    });

                    ui.add_space(8.0);

                    // ── Live Progress Bar + Elapsed Timer ──────────────────
                    let live_elapsed = if running {
                        state
                            .shader_rebuild
                            .started_at
                            .map(|t| t.elapsed().as_secs_f64())
                            .unwrap_or(state.shader_rebuild.elapsed_secs)
                    } else {
                        state.shader_rebuild.elapsed_secs
                    };

                    ui.horizontal(|ui| {
                        let stage_lbl = stage_display_label(&state.shader_rebuild.stage);
                        let stage_tone = stage_badge_tone(&state.shader_rebuild.stage);
                        widgets::pill_badge(ui, stage_lbl, stage_tone);

                        ui.add(
                            egui::Label::new(
                                RichText::new(&state.shader_rebuild.message)
                                    .font(theme::font_semibold(11.8))
                                    .color(theme::text_primary()),
                            )
                            .truncate(),
                        );

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if live_elapsed > 0.0 || running {
                                widgets::pill_badge(
                                    ui,
                                    &format!("Elapsed {}", format_elapsed(live_elapsed)),
                                    BadgeTone::Neutral,
                                );
                            }
                            if state.shader_rebuild.total_parts > 0 {
                                widgets::pill_badge(
                                    ui,
                                    &format!(
                                        "{} / {} parts",
                                        state.shader_rebuild.completed_parts,
                                        state.shader_rebuild.total_parts
                                    ),
                                    BadgeTone::Teal,
                                );
                            }
                        });
                    });

                    ui.add_space(4.0);
                    ui.add(
                        egui::ProgressBar::new(state.shader_rebuild.percent.clamp(0.0, 1.0))
                            .show_percentage(),
                    );

                    if let Some(ref err) = state.shader_rebuild.last_error {
                        ui.add_space(5.0);
                        widgets::callout_banner(ui, BadgeTone::Crimson, "Shader Error", err, None);
                    } else if let Some(ref ok_msg) = state.shader_rebuild.last_success {
                        ui.add_space(5.0);
                        widgets::callout_banner(ui, BadgeTone::Mint, "Completed", ok_msg, None);
                    }

                    ui.add_space(6.0);

                    // ── Virtualized O(1) Bounded ANSI Log Output (<= 600 lines) ─
                    Frame::new()
                        .fill(theme::bg_input())
                        .stroke(Stroke::new(1.0, theme::border_subtle()))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::same(8))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            let total_lines = state.shader_rebuild.log_lines.len();
                            ScrollArea::vertical()
                                .id_salt("shader_rebuild_log_scroll")
                                .max_height(112.0)
                                .stick_to_bottom(true)
                                .auto_shrink([false, false])
                                .show_rows(ui, 16.0, total_lines.max(1), |ui, range| {
                                    if total_lines == 0 {
                                        ui.label(
                                            RichText::new(
                                                "shadermaker.exe output will stream here cleanly once started (bounded 600-line ring buffer).",
                                            )
                                            .font(theme::font_mono(11.0))
                                            .color(theme::text_muted()),
                                        );
                                        return;
                                    }
                                    for i in range {
                                        if let Some(line) = state.shader_rebuild.log_lines.get(i) {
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
                });

            ui.add_space(8.0);

            // ── Footer Action Row ──────────────────────────────────────────
            let can_build = !busy && !game_locked && shadermaker_ok && rpf_ok;
            let can_clear_pso = !busy && !game_locked;

            ui.horizontal(|ui| {
                if ui
                    .add_enabled(!running, egui::Button::new("Close"))
                    .clicked()
                {
                    close = true;
                }
                if widgets::ghost_button(ui, "Open cache\\ Folder").clicked() {
                    trigger_open_cache = true;
                }
                if !state.shader_rebuild.log_lines.is_empty()
                    && widgets::ghost_button(ui, "Copy Log").clicked()
                {
                    let text: String = state
                        .shader_rebuild
                        .log_lines
                        .iter()
                        .map(|l| ansi::strip_ansi_str(l))
                        .collect::<Vec<_>>()
                        .join("\n");
                    ui.ctx().copy_text(text);
                    state.push_toast(
                        BadgeTone::Mint,
                        "Shader Log Copied",
                        format!("{} line(s) copied.", state.shader_rebuild.log_lines.len()),
                    );
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if running {
                        let cancel_lbl = if cancelling {
                            "Cancelling Build..."
                        } else {
                            "Cancel Build"
                        };
                        if ui
                            .add_enabled(
                                !cancelling,
                                egui::Button::new(
                                    RichText::new(cancel_lbl)
                                        .font(theme::font_semibold(13.0))
                                        .color(theme::text_primary()),
                                )
                                .fill(theme::with_alpha(theme::accent_crimson(), 185))
                                .stroke(Stroke::new(1.2, theme::accent_crimson()))
                                .corner_radius(CornerRadius::same(9))
                                .min_size(Vec2::new(172.0, 34.0)),
                            )
                            .clicked()
                        {
                            trigger_cancel = true;
                        }
                    } else if state.shader_rebuild.mode == ShaderActionMode::ClearPsoOnly {
                        if widgets::gradient_cta_button(
                            ui,
                            if clearing_pso {
                                "Clearing PSO Cache..."
                            } else {
                                "Clear PSO Cache"
                            },
                            None,
                            Vec2::new(186.0, 34.0),
                            can_clear_pso,
                        )
                        .clicked()
                        {
                            trigger_clear_pso = true;
                        }
                    } else {
                        let cta_label = match state.shader_rebuild.mode {
                            ShaderActionMode::CleanFull => "Clean Rebuild Shaders",
                            _ => "Rebuild Shaders",
                        };
                        if widgets::gradient_cta_button(
                            ui,
                            cta_label,
                            None,
                            Vec2::new(196.0, 34.0),
                            can_build,
                        )
                        .clicked()
                        {
                            trigger_rebuild = true;
                        }
                    }
                });
            });
        });

    // Only tick elapsed timer repaints while actively building (ZERO idle repaints!).
    if state.shader_rebuild.running {
        ctx.request_repaint_after(Duration::from_millis(500));
    }

    if trigger_refresh {
        state.refresh_shader_status();
    }
    if trigger_open_cache {
        let cache_dir = state.app_ctx.paths.cache_dir().display().to_string();
        state.rpc.call(
            "shaders:open_cache",
            "app:reveal_in_explorer",
            json!({ "path": cache_dir }),
        );
    }
    if trigger_rebuild {
        let mode_str = match state.shader_rebuild.mode {
            ShaderActionMode::CleanFull => "clean_full",
            _ => "incremental",
        };
        state.shader_rebuild.running = true;
        state.shader_rebuild.cancelling = false;
        state.shader_rebuild.started_at = Some(Instant::now());
        state.shader_rebuild.last_error = None;
        state.shader_rebuild.last_success = None;
        state.shader_rebuild.log_lines.clear();
        state.shader_rebuild.stage = "preparing".to_string();
        state.shader_rebuild.message = "Starting shadermaker.exe rebuild...".to_string();
        state.shader_rebuild.percent = 0.0;
        state.shader_rebuild.completed_parts = 0;
        state.shader_rebuild.total_parts = 0;
        state.shader_rebuild.elapsed_secs = 0.0;

        state.rpc.call(
            "global:shader_rebuild",
            "shaders:rebuild",
            json!({
                "mode": mode_str,
                "threads": state.shader_rebuild.threads,
                "also_clear_pso_cache": state.shader_rebuild.also_clear_pso_cache,
                "backup_existing_pack": state.shader_rebuild.backup_existing_pack,
            }),
        );
    }
    if trigger_cancel {
        state.shader_rebuild.cancelling = true;
        state.shader_rebuild.message =
            "Cancelling shadermaker.exe and restoring backup if needed...".to_string();
        state
            .rpc
            .call("global:shader_cancel", "shaders:cancel", json!({}));
    }
    if trigger_clear_pso {
        state.shader_rebuild.clearing_pso = true;
        state.shader_rebuild.last_error = None;
        state.shader_rebuild.last_success = None;
        state.shader_rebuild.stage = "preparing".to_string();
        state.shader_rebuild.message = "Clearing cache\\pipelines\\pc\\...".to_string();
        state.rpc.call(
            "global:shader_clear_pso",
            "shaders:clear_pso_cache",
            json!({ "include_collected": state.shader_rebuild.include_collected }),
        );
    }
    if close {
        state.shader_rebuild.open = false;
        state.shader_rebuild.release_transient_buffers();
    }
}

fn render_telemetry_tile(
    ui: &mut Ui,
    kicker: &str,
    value: &str,
    sub: &str,
    tone: BadgeTone,
    badge: Option<(&str, BadgeTone)>,
) {
    Frame::new()
        .fill(theme::bg_surface_2())
        .stroke(Stroke::new(1.0, theme::border_subtle()))
        .corner_radius(CornerRadius::same(9))
        .inner_margin(Margin::symmetric(11, 8))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.set_min_height(62.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(kicker)
                        .font(theme::font_semibold(9.8))
                        .color(theme::text_muted()),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if let Some((txt, bt)) = badge {
                        widgets::pill_badge(ui, txt, bt);
                    } else {
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                        ui.painter().circle_filled(r.center(), 3.5, tone.accent());
                    }
                });
            });
            ui.add_space(3.0);
            ui.add(
                egui::Label::new(
                    RichText::new(value)
                        .font(theme::font_semibold(13.0))
                        .color(theme::text_primary()),
                )
                .truncate(),
            );
            ui.add_space(2.0);
            ui.add(
                egui::Label::new(
                    RichText::new(sub)
                        .font(theme::font_mono(10.3))
                        .color(theme::text_secondary()),
                )
                .truncate(),
            );
        });
}

#[allow(clippy::too_many_arguments)]
fn render_mode_card(
    ui: &mut Ui,
    title: &str,
    desc: &str,
    tag: &str,
    tone: BadgeTone,
    selected: bool,
    enabled: bool,
) -> bool {
    let fill = if selected {
        theme::with_alpha(tone.accent(), 28)
    } else {
        theme::bg_surface_2()
    };
    let border = if selected {
        tone.border()
    } else {
        theme::border_subtle()
    };

    let resp = Frame::new()
        .fill(fill)
        .stroke(Stroke::new(if selected { 1.3 } else { 1.0 }, border))
        .corner_radius(CornerRadius::same(9))
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.set_min_height(78.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(title)
                        .font(theme::font_semibold(12.2))
                        .color(if selected {
                            theme::text_primary()
                        } else {
                            theme::text_secondary()
                        }),
                );
                if selected {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                        ui.painter().circle_filled(r.center(), 3.5, tone.accent());
                    });
                }
            });
            ui.add_space(3.0);
            ui.add(
                egui::Label::new(
                    RichText::new(desc)
                        .font(theme::font_body(11.0))
                        .color(theme::text_muted()),
                )
                .wrap(),
            );
            ui.add_space(4.0);
            ui.label(
                RichText::new(tag)
                    .font(theme::font_mono(10.0))
                    .color(tone.accent()),
            );
        })
        .response;

    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let click = ui.interact(resp.rect, ui.scope_id().with(("shader_mode", title)), sense);
    if enabled && click.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        if !selected {
            ui.painter().rect_stroke(
                resp.rect,
                CornerRadius::same(9),
                Stroke::new(1.0, theme::border_pink_glow()),
                StrokeKind::Inside,
            );
        }
    }
    enabled && click.clicked()
}

fn stage_display_label(stage: &str) -> &'static str {
    match stage {
        "preparing" => "Preparing",
        "scanning" => "Scanning",
        "resuming" => "Resuming",
        "compiling" => "Compiling",
        "linking" => "Linking",
        "up_to_date" => "Up to Date",
        "done" => "Complete",
        "cancelled" => "Cancelled",
        "error" => "Error",
        _ => "Idle",
    }
}

fn stage_badge_tone(stage: &str) -> BadgeTone {
    match stage {
        "compiling" | "resuming" | "linking" | "preparing" | "scanning" => BadgeTone::Gold,
        "done" | "up_to_date" => BadgeTone::Mint,
        "cancelled" => BadgeTone::Coral,
        "error" => BadgeTone::Crimson,
        _ => BadgeTone::Neutral,
    }
}

fn val_bool(v: Option<&Value>, key: &str, default: bool) -> bool {
    v.and_then(|o| o.get(key))
        .and_then(|x| x.as_bool())
        .unwrap_or(default)
}

fn val_u64(v: Option<&Value>, key: &str, default: u64) -> u64 {
    v.and_then(|o| o.get(key))
        .and_then(|x| x.as_u64())
        .unwrap_or(default)
}

fn val_str(v: Option<&Value>, key: &str) -> String {
    v.and_then(|o| o.get(key))
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string()
}

fn val_ptr_u64(v: Option<&Value>, ptr: &str, default: u64) -> u64 {
    v.and_then(|o| o.pointer(ptr))
        .and_then(|x| x.as_u64())
        .unwrap_or(default)
}

fn val_ptr_bool(v: Option<&Value>, ptr: &str, default: bool) -> bool {
    v.and_then(|o| o.pointer(ptr))
        .and_then(|x| x.as_bool())
        .unwrap_or(default)
}

fn short_utc(iso: &str) -> String {
    let base: String = iso
        .replace('T', " ")
        .trim_end_matches('Z')
        .chars()
        .take(16)
        .collect();
    format!("{base} UTC")
}

fn format_elapsed(secs: f64) -> String {
    let total = secs.max(0.0).round() as u64;
    let m = total / 60;
    let s = total % 60;
    format!("{m:02}:{s:02}")
}

fn format_count(n: u64) -> String {
    let s = n.to_string();
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, &b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(b as char);
    }
    out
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
