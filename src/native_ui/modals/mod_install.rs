use crate::native_ui::bridge::RpcResponseMsg;
use crate::native_ui::state::SharedAppState;
use crate::native_ui::widgets::BadgeTone;
use crate::native_ui::{theme, widgets};
use egui::{
    Align2, Area, Color32, ComboBox, CornerRadius, Frame, Id, Margin, Order, Pos2, RichText,
    ScrollArea, Sense, Stroke, Ui, Vec2, Window,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CollisionAction {
    Abort,
    UpdateSnapshot,
    BackupOverwrite,
}

impl CollisionAction {
    pub fn as_str(self) -> &'static str {
        match self {
            CollisionAction::Abort => "abort",
            CollisionAction::UpdateSnapshot => "update_snapshot",
            CollisionAction::BackupOverwrite => "backup_overwrite",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            CollisionAction::Abort => "Abort (Do Not Overwrite)",
            CollisionAction::UpdateSnapshot => "Update & Snapshot",
            CollisionAction::BackupOverwrite => "Backup & Overwrite",
        }
    }
}

#[derive(Debug, Clone)]
struct HardBlockItem {
    rel_path: String,
    reason: String,
}

#[derive(Debug, Clone)]
struct PeClassificationItem {
    file: String,
    suggested_dir: String, // "plugins" | "mods"
    ambiguous: bool,
    symbols: Vec<String>,
    reason: String,
}

#[derive(Debug, Clone)]
struct InactiveLoaderItem {
    loader_id: String,
    reason: String,
}

#[derive(Debug, Clone)]
struct CollisionItem {
    rel_path: String,
    owner: String,
    user_modified: bool,
    blocked: bool,
    recommended: CollisionAction,
}

#[derive(Debug, Clone)]
struct DestFileItem {
    rel_path: String,
    role: String,
    size_bytes: u64,
    status: String,
}

#[derive(Debug, Clone)]
struct StagedPlanView {
    tx_id: String,
    display_name: String,
    version: String,
    detected_kind: String,
    min_vise_version: String,
    archive_sha256: String,
    dependencies: Vec<String>,
    warnings: Vec<String>,
    hard_blocks: Vec<HardBlockItem>,
    pe_classifications: Vec<PeClassificationItem>,
    inactive_loaders: Vec<InactiveLoaderItem>,
    collisions: Vec<CollisionItem>,
    files: Vec<DestFileItem>,
    has_blocked_collisions: bool,
}

pub enum InstallOutcome {
    Committed { tx_id: String, mod_name: String },
    Cancelled,
}

#[derive(Default)]
pub struct ModInstallModal {
    pub open: bool,
    loading: bool,
    committing: bool,
    preview_mode: bool,
    source_paths: Vec<String>,
    stage_error: Option<String>,
    plan: Option<StagedPlanView>,
    resolutions: BTreeMap<String, CollisionAction>,
    target_overrides: BTreeMap<String, String>,
    enable_loaders: BTreeSet<String>,
}

impl ModInstallModal {
    pub fn open_for_paths(&mut self, paths: Vec<String>, state: &mut SharedAppState) {
        if paths.is_empty() {
            return;
        }
        if state.is_game_running() {
            state.push_toast(
                BadgeTone::Gold,
                "Game Running",
                "Close Grand Theft Auto VI before installing mods.",
            );
            return;
        }
        self.cancel_staging_if_needed(state);
        self.open = true;
        self.loading = true;
        self.committing = false;
        self.preview_mode = false;
        self.source_paths = paths.clone();
        self.stage_error = None;
        self.plan = None;
        self.resolutions.clear();
        self.target_overrides.clear();
        self.enable_loaders.clear();

        state.rpc.call(
            "mods:stage_install",
            "mods:stage_install",
            json!({ "paths": paths }),
        );
    }

    /// Deterministic preview fixture strictly for `--screenshot-state=mod_install` QA.
    pub fn open_screenshot_preview(&mut self) {
        self.open = true;
        self.loading = false;
        self.committing = false;
        self.preview_mode = true;
        self.stage_error = None;
        let plan = StagedPlanView {
            tx_id: "tx-qa-20261226-preview".to_string(),
            display_name: "Leonida Street Overhaul (.vmod)".to_string(),
            version: "1.4.2".to_string(),
            detected_kind: "VMOD".to_string(),
            min_vise_version: "0.9.10".to_string(),
            archive_sha256: "8f4c1a90e2b7d411c9a05ef1227b6a883f1d09c441e822a7".to_string(),
            dependencies: vec!["vise-luau.asi".to_string(), "vise-vfs.asi".to_string()],
            warnings: vec![
                "Luau script count will become 24 / 64 (within vise.ini max_scripts limit)."
                    .to_string(),
            ],
            hard_blocks: Vec::new(),
            pe_classifications: vec![PeClassificationItem {
                file: "street_overhaul.asi".to_string(),
                suggested_dir: "plugins".to_string(),
                ambiguous: false,
                symbols: vec!["vise_plugin_init".to_string(), "ViceHook.dll".to_string()],
                reason: "Exports vise_plugin_init & imports ViceHook.dll".to_string(),
            }],
            inactive_loaders: vec![InactiveLoaderItem {
                loader_id: "vise-vfs".to_string(),
                reason: "Installs streaming assets into bin\\mods\\stream\\, which requires vise-vfs.asi."
                    .to_string(),
            }],
            collisions: vec![CollisionItem {
                rel_path: "bin/scripts/lib/street_tuning.luau".to_string(),
                owner: "User-Modified Disk File".to_string(),
                user_modified: true,
                blocked: false,
                recommended: CollisionAction::UpdateSnapshot,
            }],
            files: vec![
                DestFileItem {
                    rel_path: "bin/plugins/street_overhaul.asi".to_string(),
                    role: "binary".to_string(),
                    size_bytes: 284_672,
                    status: "new".to_string(),
                },
                DestFileItem {
                    rel_path: "bin/scripts/street_overhaul.luau".to_string(),
                    role: "script".to_string(),
                    size_bytes: 34_816,
                    status: "new".to_string(),
                },
                DestFileItem {
                    rel_path: "bin/scripts/lib/street_tuning.luau".to_string(),
                    role: "lib".to_string(),
                    size_bytes: 12_288,
                    status: "collision".to_string(),
                },
                DestFileItem {
                    rel_path: "bin/mods/stream/vice_billboards.ytd".to_string(),
                    role: "asset".to_string(),
                    size_bytes: 4_823_040,
                    status: "new".to_string(),
                },
            ],
            has_blocked_collisions: false,
        };
        self.init_defaults_from_plan(&plan);
        self.plan = Some(plan);
    }

    fn init_defaults_from_plan(&mut self, plan: &StagedPlanView) {
        self.resolutions.clear();
        self.target_overrides.clear();
        self.enable_loaders.clear();
        for c in &plan.collisions {
            self.resolutions.insert(c.rel_path.clone(), c.recommended);
        }
        for p in &plan.pe_classifications {
            self.target_overrides
                .insert(p.file.clone(), p.suggested_dir.clone());
        }
        for l in &plan.inactive_loaders {
            self.enable_loaders.insert(l.loader_id.clone());
        }
    }

    pub fn handle_rpc(
        &mut self,
        msg: &RpcResponseMsg,
        state: &mut SharedAppState,
    ) -> Option<InstallOutcome> {
        match msg.tag.as_str() {
            "mods:stage_install" => {
                self.loading = false;
                match &msg.result {
                    Ok(val) => {
                        let parsed = parse_stage_plan(val);
                        self.init_defaults_from_plan(&parsed);
                        self.plan = Some(parsed);
                        self.stage_error = None;
                    }
                    Err(e) => {
                        self.stage_error = Some(e.message.clone());
                        self.plan = None;
                    }
                }
                None
            }
            "mods:commit_install" => {
                self.committing = false;
                match &msg.result {
                    Ok(val) => {
                        let tx_id = val
                            .get("tx_id")
                            .or_else(|| val.get("snapshot_id"))
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_string())
                            .or_else(|| self.plan.as_ref().map(|p| p.tx_id.clone()))
                            .unwrap_or_default();
                        let mod_name = self
                            .plan
                            .as_ref()
                            .map(|p| p.display_name.clone())
                            .unwrap_or_else(|| "Mod".to_string());
                        let file_cnt = self.plan.as_ref().map(|p| p.files.len()).unwrap_or(0);
                        self.open = false;
                        self.release_transient_buffers();
                        state.push_toast(
                            BadgeTone::Mint,
                            "Mod Installed Atomically",
                            format!("{mod_name} installed ({file_cnt} files). Rollback snapshot saved."),
                        );
                        Some(InstallOutcome::Committed { tx_id, mod_name })
                    }
                    Err(e) => {
                        state.push_toast(
                            BadgeTone::Crimson,
                            "Install Failed (Unwound Cleanly)",
                            e.message.clone(),
                        );
                        None
                    }
                }
            }
            "mods:cancel_install" => Some(InstallOutcome::Cancelled),
            _ => None,
        }
    }

    pub fn release_transient_buffers(&mut self) {
        if !self.open && !self.loading && !self.committing {
            self.plan = None;
            self.stage_error = None;
            self.source_paths.clear();
            self.source_paths.shrink_to_fit();
            self.resolutions.clear();
            self.target_overrides.clear();
            self.enable_loaders.clear();
        }
    }

    fn cancel_staging_if_needed(&mut self, state: &SharedAppState) {
        if self.preview_mode {
            return;
        }
        if let Some(ref plan) = self.plan {
            if !plan.tx_id.is_empty() {
                state.rpc.call(
                    "mods:cancel_install",
                    "mods:cancel_install",
                    json!({ "tx_id": plan.tx_id }),
                );
            }
        }
    }

    fn has_blocking_aborts(&self) -> bool {
        let Some(ref plan) = self.plan else {
            return true;
        };
        if !plan.hard_blocks.is_empty() || plan.has_blocked_collisions {
            return true;
        }
        for c in &plan.collisions {
            if c.blocked {
                return true;
            }
            if self
                .resolutions
                .get(&c.rel_path)
                .copied()
                .unwrap_or(CollisionAction::Abort)
                == CollisionAction::Abort
            {
                return true;
            }
        }
        false
    }

    pub fn show(&mut self, ctx: &egui::Context, state: &mut SharedAppState) {
        if !self.open {
            return;
        }

        // Dimmed backdrop covering viewport
        let screen = ctx.content_rect();
        Area::new(Id::unique("mod_install_backdrop"))
            .order(Order::Middle)
            .fade_in(false)
            .fixed_pos(Pos2::ZERO)
            .show(ctx, |ui| {
                let (rect, _) = ui.allocate_exact_size(screen.size(), Sense::click());
                ui.painter().rect_filled(
                    rect,
                    CornerRadius::ZERO,
                    Color32::from_black_alpha(crate::native_ui::accessibility::modal_scrim_alpha()),
                );
            });

        let modal_w = (screen.width() - 64.0).clamp(640.0, 820.0);
        let modal_h = (screen.height() - 64.0).clamp(480.0, 660.0);
        let mut request_close = false;
        let mut request_commit = false;

        Window::new("Install Preview & Collision Checker")
            .id(Id::unique("mod_install_modal_win"))
            .order(Order::Foreground)
            .fade_in(false)
            .frame(
                Frame::new()
                    .fill(theme::bg_surface_1())
                    .stroke(Stroke::new(1.0, theme::border_strong()))
                    .corner_radius(CornerRadius::same(theme::RADIUS_LG))
                    .inner_margin(Margin::same(16))
                    .shadow(egui::Shadow {
                        offset: [0, 12],
                        blur: 28,
                        spread: 0,
                        color: Color32::from_black_alpha(150),
                    }),
            )
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .fixed_size(Vec2::new(modal_w, modal_h))
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(
                        "Review staged targets, PE64 .asi classification, and SHA-256 collisions before any file is written to bin\\.",
                    )
                    .font(theme::font_body(12.5))
                    .color(theme::text_secondary()),
                );
                ui.add_space(8.0);

                let scroll_h = (modal_h - 122.0).max(240.0);
                ScrollArea::vertical()
                    .id_salt("mod_install_scroll")
                    .max_height(scroll_h)
                    .show(ui, |ui| {
                        self.render_body(ui);
                    });

                ui.add_space(10.0);
                ui.separator();
                ui.add_space(6.0);

                ui.horizontal(|ui| {
                    let blocked = self.has_blocking_aborts();
                    let file_cnt = self.plan.as_ref().map(|p| p.files.len()).unwrap_or(0);
                    let status_note = if self.loading {
                        "Staging archive into .launcher\\staging\\..."
                    } else if let Some(ref p) = self.plan {
                        if !p.hard_blocks.is_empty() || p.has_blocked_collisions {
                            "Blocked by core DLL / protected path policy."
                        } else if blocked && !p.collisions.is_empty() {
                            "Resolve 'Abort' collisions above or cancel."
                        } else {
                            "Atomic transaction with automatic rollback snapshot."
                        }
                    } else {
                        ""
                    };
                    ui.label(
                        RichText::new(status_note)
                            .font(theme::font_body(12.0))
                            .color(if blocked && !self.loading {
                                theme::accent_gold()
                            } else {
                                theme::text_muted()
                            }),
                    );

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let can_commit = !self.loading
                            && !self.committing
                            && !blocked
                            && !state.is_game_running()
                            && self.plan.is_some();
                        let commit_lbl = if self.committing {
                            "Installing...".to_string()
                        } else {
                            format!("Commit Install ({file_cnt} files)")
                        };
                        if widgets::gradient_cta_button(
                            ui,
                            &commit_lbl,
                            None,
                            Vec2::new(205.0, 32.0),
                            can_commit,
                        )
                        .clicked()
                        {
                            request_commit = true;
                        }
                        ui.add_space(6.0);
                        if ui
                            .add_enabled(
                                !self.committing,
                                egui::Button::new(
                                    RichText::new("Cancel")
                                        .font(theme::font_semibold(12.5))
                                        .color(theme::text_secondary()),
                                )
                                .fill(Color32::TRANSPARENT),
                            )
                            .clicked()
                        {
                            request_close = true;
                        }
                    });
                });
            });

        if !self.committing && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            request_close = true;
        }

        if request_close {
            self.cancel_staging_if_needed(state);
            self.open = false;
            self.release_transient_buffers();
            return;
        }

        if request_commit {
            if self.preview_mode {
                state.push_toast(
                    BadgeTone::Teal,
                    "Preview Mode",
                    "Install Preview modal is open in screenshot QA mode.",
                );
                return;
            }
            if let Some(ref plan) = self.plan {
                self.committing = true;
                let res_map: serde_json::Map<String, Value> = self
                    .resolutions
                    .iter()
                    .map(|(k, v)| (k.clone(), Value::String(v.as_str().to_string())))
                    .collect();
                let ov_map: serde_json::Map<String, Value> = self
                    .target_overrides
                    .iter()
                    .map(|(k, v)| (k.clone(), Value::String(v.clone())))
                    .collect();
                let loaders: Vec<String> = self.enable_loaders.iter().cloned().collect();
                state.rpc.call(
                    "mods:commit_install",
                    "mods:commit_install",
                    json!({
                        "tx_id": plan.tx_id,
                        "resolutions": Value::Object(res_map),
                        "target_overrides": Value::Object(ov_map),
                        "enable_loaders": loaders,
                    }),
                );
            }
        }
    }

    fn render_body(&mut self, ui: &mut Ui) {
        if self.loading {
            widgets::callout_banner(
                ui,
                BadgeTone::Teal,
                "Inspecting & Staging Mod Package...",
                &format!(
                    "Staging {} item(s) inside .launcher\\staging\\ - checking archive integrity, PE64 headers, SHA-256 hashes, and collision targets. Zero files in bin\\ are touched yet.",
                    self.source_paths.len()
                ),
                None,
            );
            ui.add_space(10.0);
            widgets::loading_spinner_row(ui, "Analyzing archive & computing SHA-256 hashes...");
            return;
        }

        if let Some(ref err) = self.stage_error {
            widgets::callout_banner(ui, BadgeTone::Crimson, "Could Not Stage Mod Archive", err, None);
            if !self.source_paths.is_empty() {
                ui.add_space(6.0);
                ui.label(
                    RichText::new(self.source_paths.join("\n"))
                        .font(theme::font_mono(11.5))
                        .color(theme::text_muted()),
                );
            }
            return;
        }

        let Some(plan) = self.plan.clone() else {
            return;
        };

        let total_bytes: u64 = plan.files.iter().map(|f| f.size_bytes).sum();

        // 1. 3-column Package Overview Summary
        ui.columns(3, |cols| {
            kv_tile(
                &mut cols[0],
                "DETECTED PACKAGE",
                &if plan.version.is_empty() {
                    plan.display_name.clone()
                } else {
                    format!("{} v{}", plan.display_name, plan.version)
                },
            );
            kv_tile(
                &mut cols[1],
                "FORMAT / LAYER",
                &if plan.min_vise_version.is_empty() {
                    plan.detected_kind.clone()
                } else {
                    format!("{}  |  VISE >= {}", plan.detected_kind, plan.min_vise_version)
                },
            );
            kv_tile(
                &mut cols[2],
                "STAGED PAYLOAD",
                &format!("{} file(s)  |  {}", plan.files.len(), format_bytes(total_bytes)),
            );
        });

        if !plan.archive_sha256.is_empty() || !plan.dependencies.is_empty() {
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if !plan.archive_sha256.is_empty() {
                    let short: String = plan.archive_sha256.chars().take(24).collect();
                    ui.label(
                        RichText::new(format!("SHA-256: {short}..."))
                            .font(theme::font_mono(11.0))
                            .color(theme::text_muted()),
                    );
                }
                if !plan.dependencies.is_empty() {
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new("Depends:")
                            .font(theme::font_body(11.5))
                            .color(theme::text_muted()),
                    );
                    for dep in &plan.dependencies {
                        widgets::pill_badge(ui, dep, BadgeTone::Violet);
                    }
                }
            });
        }

        // 2. Hard Blocks (Core DLL / <game-dir> / Zip-Slip)
        if !plan.hard_blocks.is_empty() {
            ui.add_space(8.0);
            let joined = plan
                .hard_blocks
                .iter()
                .map(|b| format!("{}: {}", b.rel_path, b.reason))
                .collect::<Vec<_>>()
                .join(" | ");
            widgets::callout_banner(
                ui,
                BadgeTone::Crimson,
                "Install Blocked - Protected Core DLL or Forbidden Target Path",
                &joined,
                None,
            );
        }

        // 3. PE64 Binary Classification (.asi)
        if !plan.pe_classifications.is_empty() {
            ui.add_space(8.0);
            Frame::new()
                .fill(theme::bg_surface_2())
                .stroke(Stroke::new(1.0, BadgeTone::Violet.border()))
                .corner_radius(CornerRadius::same(9))
                .inner_margin(Margin::same(12))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("PE64 Binary Classification (.asi)")
                                .font(theme::font_semibold(13.0))
                                .color(theme::text_primary()),
                        );
                        widgets::pill_badge(ui, "pelite Verified", BadgeTone::Violet);
                    });
                    ui.add_space(6.0);
                    for p in &plan.pe_classifications {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(&p.file)
                                    .font(theme::font_mono(12.0))
                                    .color(theme::text_primary()),
                            );
                            for sym in &p.symbols {
                                widgets::pill_badge(ui, sym, BadgeTone::Teal);
                            }
                            if p.ambiguous {
                                widgets::pill_badge(ui, "Choose Target", BadgeTone::Gold);
                            } else {
                                widgets::pill_badge(ui, "Auto-Detected", BadgeTone::Mint);
                            }

                            let cur = self
                                .target_overrides
                                .entry(p.file.clone())
                                .or_insert_with(|| p.suggested_dir.clone());
                            ComboBox::from_id_salt(format!("pe_target_{}", p.file))
                                .width(210.0)
                                .selected_text(if cur == "plugins" {
                                    "bin\\plugins\\ (VISE / ViceHook)"
                                } else {
                                    "bin\\mods\\ (Hustler Native)"
                                })
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(
                                        cur,
                                        "plugins".to_string(),
                                        "bin\\plugins\\ (VISE / ViceHook)",
                                    );
                                    ui.selectable_value(
                                        cur,
                                        "mods".to_string(),
                                        "bin\\mods\\ (Hustler Native)",
                                    );
                                });
                        });
                        if !p.reason.is_empty() {
                            ui.label(
                                RichText::new(&p.reason)
                                    .font(theme::font_body(11.5))
                                    .color(theme::text_secondary()),
                            );
                        }
                    }
                });
        }

        // 4. Required VISE Loader Currently Disabled
        if !plan.inactive_loaders.is_empty() {
            ui.add_space(8.0);
            Frame::new()
                .fill(BadgeTone::Gold.fill())
                .stroke(Stroke::new(1.0, BadgeTone::Gold.border()))
                .corner_radius(CornerRadius::same(9))
                .inner_margin(Margin::same(12))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new("Required VISE Loader Currently Disabled")
                            .font(theme::font_semibold(13.0))
                            .color(theme::accent_gold()),
                    );
                    ui.add_space(4.0);
                    for l in &plan.inactive_loaders {
                        let mut checked = self.enable_loaders.contains(&l.loader_id);
                        if ui
                            .checkbox(
                                &mut checked,
                                RichText::new(format!(
                                    "Enable {} automatically on install",
                                    l.loader_id
                                ))
                                .font(theme::font_semibold(12.5))
                                .color(theme::text_primary()),
                            )
                            .changed()
                        {
                            if checked {
                                self.enable_loaders.insert(l.loader_id.clone());
                            } else {
                                self.enable_loaders.remove(&l.loader_id);
                            }
                        }
                        if !l.reason.is_empty() {
                            ui.label(
                                RichText::new(&l.reason)
                                    .font(theme::font_body(11.5))
                                    .color(theme::text_secondary()),
                            );
                        }
                    }
                });
        }

        // 5. File Collisions & Resolution Controls
        if !plan.collisions.is_empty() {
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(format!("File Collisions Detected ({})", plan.collisions.len()))
                        .font(theme::font_semibold(13.5))
                        .color(theme::text_primary()),
                );
                ui.add_space(8.0);
                if widgets::accent_button(ui, "All: Update & Snapshot", BadgeTone::Teal).clicked() {
                    for c in &plan.collisions {
                        self.resolutions
                            .insert(c.rel_path.clone(), CollisionAction::UpdateSnapshot);
                    }
                }
                if widgets::accent_button(ui, "All: Backup & Overwrite", BadgeTone::Gold).clicked()
                {
                    for c in &plan.collisions {
                        self.resolutions
                            .insert(c.rel_path.clone(), CollisionAction::BackupOverwrite);
                    }
                }
                if widgets::ghost_button(ui, "All: Abort").clicked() {
                    for c in &plan.collisions {
                        self.resolutions
                            .insert(c.rel_path.clone(), CollisionAction::Abort);
                    }
                }
            });
            ui.add_space(4.0);

            for c in &plan.collisions {
                let tone = if c.blocked || c.user_modified {
                    BadgeTone::Crimson
                } else {
                    BadgeTone::Gold
                };
                Frame::new()
                    .fill(tone.fill())
                    .stroke(Stroke::new(1.0, tone.border()))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        let avail_w = ui.available_width();
                        let left_w = if c.blocked {
                            avail_w
                        } else {
                            (avail_w - 208.0).max(220.0)
                        };
                        ui.horizontal(|ui| {
                            ui.allocate_ui_with_layout(
                                Vec2::new(left_w, 0.0),
                                egui::Layout::top_down(egui::Align::LEFT),
                                |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(
                                            RichText::new(&c.rel_path)
                                                .font(theme::font_mono(12.0))
                                                .color(theme::text_primary()),
                                        );
                                        widgets::pill_badge(ui, &c.owner, BadgeTone::Neutral);
                                        if c.user_modified {
                                            widgets::pill_badge(
                                                ui,
                                                "User Modified (SHA-256 Diff)",
                                                BadgeTone::Crimson,
                                            );
                                        }
                                        if c.blocked {
                                            widgets::pill_badge(ui, "Blocked", BadgeTone::Crimson);
                                        }
                                    });
                                    ui.label(
                                        RichText::new(if c.user_modified {
                                            "Existing file differs from installed hash - snapshot recommended before overwriting."
                                        } else {
                                            "Existing file will be snapshotted into .launcher\\snapshots\\ before commit."
                                        })
                                        .font(theme::font_body(11.5))
                                        .color(theme::text_secondary()),
                                    );
                                },
                            );
                            if !c.blocked {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let cur = self
                                            .resolutions
                                            .entry(c.rel_path.clone())
                                            .or_insert(c.recommended);
                                        ComboBox::from_id_salt(format!("col_res_{}", c.rel_path))
                                            .width(190.0)
                                            .selected_text(cur.label())
                                            .show_ui(ui, |ui| {
                                                for opt in [
                                                    CollisionAction::UpdateSnapshot,
                                                    CollisionAction::BackupOverwrite,
                                                    CollisionAction::Abort,
                                                ] {
                                                    ui.selectable_value(cur, opt, opt.label());
                                                }
                                            });
                                    },
                                );
                            }
                        });
                    });
                ui.add_space(4.0);
            }
        }

        // 6. General Warnings
        for w in &plan.warnings {
            ui.add_space(6.0);
            widgets::callout_banner(ui, BadgeTone::Gold, "Staging Notice", w, None);
        }

        // 7. Exact Destination File Tree
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Exact Destination Paths")
                    .font(theme::font_semibold(13.5))
                    .color(theme::text_primary()),
            );
            widgets::pill_badge(ui, "Zero writes until Commit", BadgeTone::Teal);
        });
        ui.add_space(4.0);

        Frame::new()
            .fill(theme::bg_input())
            .stroke(Stroke::new(1.0, theme::border_subtle()))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::same(8))
            .show(ui, |ui| {
                for f in &plan.files {
                    let is_blk = f.status == "blocked"
                        || plan.hard_blocks.iter().any(|b| b.rel_path == f.rel_path);
                    let is_col = f.status == "collision"
                        || plan.collisions.iter().any(|c| c.rel_path == f.rel_path);
                    let (act_lbl, act_tone) = if is_blk {
                        ("Blocked", BadgeTone::Crimson)
                    } else if is_col {
                        let chosen = self
                            .resolutions
                            .get(&f.rel_path)
                            .copied()
                            .unwrap_or(CollisionAction::Abort);
                        if chosen == CollisionAction::Abort {
                            ("Abort", BadgeTone::Crimson)
                        } else {
                            ("Snapshot + Write", BadgeTone::Gold)
                        }
                    } else {
                        ("Create", BadgeTone::Mint)
                    };

                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(&f.rel_path)
                                .font(theme::font_mono(11.5))
                                .color(theme::text_primary()),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            widgets::pill_badge(ui, act_lbl, act_tone);
                            ui.label(
                                RichText::new(format_bytes(f.size_bytes))
                                    .font(theme::font_mono(11.0))
                                    .color(theme::text_muted()),
                            );
                            widgets::pill_badge(ui, &f.role, BadgeTone::Neutral);
                        });
                    });
                    ui.add_space(3.0);
                }
            });
    }
}

fn kv_tile(ui: &mut Ui, key: &str, value: &str) {
    Frame::new()
        .fill(theme::bg_surface_2())
        .stroke(Stroke::new(1.0, theme::border_subtle()))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(
                RichText::new(key)
                    .font(theme::font_semibold(10.0))
                    .color(theme::text_muted()),
            );
            ui.label(
                RichText::new(value)
                    .font(theme::font_mono(12.0))
                    .color(theme::text_primary()),
            );
        });
}

fn parse_stage_plan(val: &Value) -> StagedPlanView {
    let tx_id = str_field(val, &["tx_id", "transaction_id", "id"]);
    let display_name = {
        let s = str_field(val, &["display_name", "mod_name", "source_name", "name"]);
        if s.is_empty() {
            "Staged Mod Package".to_string()
        } else {
            s
        }
    };
    let version = str_field(val, &["version"]).if_empty_or(|| {
        val.get("vmod_meta")
            .map(|m| str_field(m, &["version"]))
            .unwrap_or_default()
    });
    let detected_kind = str_field(val, &["source_kind", "detected_kind", "loader_kind"])
        .to_ascii_uppercase();
    let min_vise_version = val
        .get("vmod_meta")
        .map(|m| str_field(m, &["min_vise_version"]))
        .unwrap_or_default();
    let archive_sha256 = str_field(val, &["archive_sha256", "sha256"]);

    let dependencies = val
        .get("vmod_meta")
        .and_then(|m| m.get("depends"))
        .or_else(|| val.get("dependencies"))
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();

    let warnings = val
        .get("warnings")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();

    let hard_blocks = val
        .get("hard_blocks")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .map(|b| {
                    if let Some(s) = b.as_str() {
                        HardBlockItem {
                            rel_path: s.to_string(),
                            reason: "Blocked by core DLL / read-only <game> guard.".to_string(),
                        }
                    } else {
                        HardBlockItem {
                            rel_path: str_field(b, &["rel_path", "path", "file"]),
                            reason: str_field(b, &["reason", "message"]),
                        }
                    }
                })
                .collect()
        })
        .unwrap_or_default();

    let pe_classifications = val
        .get("pe_classifications")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .map(|p| {
                    let rec = str_field(p, &["recommended_target_dir", "suggested_dir", "target_dir"]);
                    let suggested = if rec.contains("mods") && !rec.contains("plugins") {
                        "mods".to_string()
                    } else {
                        "plugins".to_string()
                    };
                    let mut syms: Vec<String> = p
                        .get("detected_symbols")
                        .and_then(|v| v.as_array())
                        .map(|a| {
                            a.iter()
                                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                                .collect()
                        })
                        .unwrap_or_default();
                    if syms.is_empty() {
                        if p.get("exports_vise_plugin_init").and_then(|v| v.as_bool()) == Some(true)
                        {
                            syms.push("vise_plugin_init".to_string());
                        }
                        if p.get("exports_shvi_plugin_load").and_then(|v| v.as_bool()) == Some(true)
                        {
                            syms.push("shvi_plugin_load".to_string());
                        }
                        if p.get("imports_vicehook_dll").and_then(|v| v.as_bool()) == Some(true) {
                            syms.push("ViceHook.dll".to_string());
                        }
                        if p.get("imports_uikit_dll").and_then(|v| v.as_bool()) == Some(true) {
                            syms.push("UiKit.dll".to_string());
                        }
                    }
                    let ambiguous = p
                        .get("ambiguous")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(rec == "prompt" || syms.is_empty());
                    PeClassificationItem {
                        file: str_field(p, &["file", "filename", "rel_path"]),
                        suggested_dir: suggested,
                        ambiguous,
                        symbols: syms,
                        reason: str_field(p, &["reason", "summary", "classification"]),
                    }
                })
                .collect()
        })
        .unwrap_or_default();

    let inactive_loaders = val
        .get("inactive_loaders")
        .or_else(|| val.get("inactive_loader_warnings"))
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .map(|l| {
                    if let Some(s) = l.as_str() {
                        InactiveLoaderItem {
                            loader_id: s.to_string(),
                            reason: format!("Required loader {s} is currently disabled."),
                        }
                    } else {
                        let id = str_field(l, &["loader_id", "mod_id", "loader", "name"]);
                        let reason = str_field(l, &["reason", "message"]);
                        InactiveLoaderItem {
                            loader_id: if id.is_empty() {
                                "vise-vfs".to_string()
                            } else {
                                id
                            },
                            reason,
                        }
                    }
                })
                .collect()
        })
        .unwrap_or_default();

    let collisions = val
        .get("collisions")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .map(|c| {
                    let rel = str_field(c, &["rel_path", "target_bin_rel", "path"]);
                    let owner = {
                        let o = str_field(c, &["owner", "owner_mod_name", "kind"]);
                        if o.is_empty() {
                            "Unmanaged disk file".to_string()
                        } else {
                            o
                        }
                    };
                    let user_modified = c
                        .get("user_modified")
                        .or_else(|| c.get("user_modified_since_install"))
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    let blocked = c.get("blocked").and_then(|v| v.as_bool()).unwrap_or(false);
                    let rec = match str_field(c, &["recommended"]).as_str() {
                        "abort" => CollisionAction::Abort,
                        "backup_overwrite" | "backup_and_overwrite" => {
                            CollisionAction::BackupOverwrite
                        }
                        _ => CollisionAction::UpdateSnapshot,
                    };
                    CollisionItem {
                        rel_path: rel,
                        owner,
                        user_modified,
                        blocked,
                        recommended: if blocked { CollisionAction::Abort } else { rec },
                    }
                })
                .collect()
        })
        .unwrap_or_default();

    let files = val
        .get("files")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .map(|f| {
                    let rel = {
                        let r = str_field(f, &["rel_path", "target_bin_rel", "path"]);
                        if r.starts_with("bin/") || r.starts_with("<game>/") {
                            r
                        } else {
                            format!("bin/{r}")
                        }
                    };
                    DestFileItem {
                        rel_path: rel,
                        role: {
                            let r = str_field(f, &["role"]);
                            if r.is_empty() { "file".to_string() } else { r }
                        },
                        size_bytes: f.get("size_bytes").and_then(|v| v.as_u64()).unwrap_or(0),
                        status: {
                            let s = str_field(f, &["status"]);
                            if s.is_empty() { "new".to_string() } else { s }
                        },
                    }
                })
                .collect()
        })
        .unwrap_or_default();

    let has_blocked_collisions = val
        .get("has_blocked_collisions")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    StagedPlanView {
        tx_id,
        display_name,
        version,
        detected_kind,
        min_vise_version,
        archive_sha256,
        dependencies,
        warnings,
        hard_blocks,
        pe_classifications,
        inactive_loaders,
        collisions,
        files,
        has_blocked_collisions,
    }
}

fn str_field(val: &Value, keys: &[&str]) -> String {
    for k in keys {
        if let Some(s) = val.get(*k).and_then(|v| v.as_str()) {
            if !s.is_empty() {
                return s.to_string();
            }
        }
    }
    String::new()
}

trait StrFallback {
    fn if_empty_or(self, f: impl FnOnce() -> String) -> String;
}

impl StrFallback for String {
    fn if_empty_or(self, f: impl FnOnce() -> String) -> String {
        if self.is_empty() { f() } else { self }
    }
}

pub fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let units = ["KB", "MB", "GB", "TB"];
    let mut v = bytes as f64 / 1024.0;
    let mut idx = 0usize;
    while v >= 1024.0 && idx + 1 < units.len() {
        v /= 1024.0;
        idx += 1;
    }
    if v >= 100.0 {
        format!("{v:.0} {}", units[idx])
    } else {
        format!("{v:.1} {}", units[idx])
    }
}
