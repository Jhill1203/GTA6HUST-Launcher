use crate::core::paths::ConsoleTier;
use crate::native_ui::bridge::RpcResponseMsg;
use crate::native_ui::state::SharedAppState;
use crate::native_ui::views::LauncherView;
use crate::native_ui::widgets::BadgeTone;
use crate::native_ui::{theme, widgets};
use crate::services::saves::{ConsoleSaveState, SaveBackupRecord, SaveSlotInfo};
use egui::{CornerRadius, Frame, Margin, RichText, ScrollArea, Stroke, Ui, Vec2};
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum VaultFilter {
    #[default]
    All,
    Launcher,
    Legacy,
}

#[derive(Debug, Clone)]
struct BackupDirInfo {
    path: String,
    default_path: String,
    is_custom: bool,
    exists: bool,
    free_bytes: Option<u64>,
}

#[derive(Debug, Clone)]
struct PendingRestore {
    id_or_path: String,
    label: String,
    target_console: ConsoleTier,
    slot_count: usize,
    file_count: usize,
    is_legacy: bool,
}

#[derive(Debug, Clone)]
struct PendingImportZip {
    zip_path: String,
    target_console: ConsoleTier,
}

#[derive(Debug, Clone)]
struct PendingActiveDirChange {
    console: ConsoleTier,
    new_path: Option<String>,
    migrate_existing: bool,
    conflict_notice: Option<String>,
}

#[derive(Debug, Clone)]
struct PendingDeleteBackup {
    path: String,
    label: String,
}

pub struct SavesView {
    loaded: bool,
    loading: bool,
    busy: bool,
    busy_label: String,
    last_error: Option<String>,

    active_console: ConsoleTier,
    series_x: Option<ConsoleSaveState>,
    series_s: Option<ConsoleSaveState>,
    backup_dir: Option<BackupDirInfo>,
    backups: Vec<SaveBackupRecord>,
    legacy_archives: Vec<SaveBackupRecord>,

    // Quick backup label inputs per console
    label_x: String,
    label_s: String,
    expand_slots_x: bool,
    expand_slots_s: bool,

    // Vault filter & search
    vault_filter: VaultFilter,
    vault_search: String,

    // Inline confirmation drawers
    show_copy_panel: bool,
    pending_restore: Option<PendingRestore>,
    pending_import: Option<PendingImportZip>,
    pending_dir_change: Option<PendingActiveDirChange>,
    last_dir_change_console: ConsoleTier,
    pending_delete: Option<PendingDeleteBackup>,
}

impl Default for SavesView {
    fn default() -> Self {
        Self {
            loaded: false,
            loading: false,
            busy: false,
            busy_label: String::new(),
            last_error: None,
            active_console: ConsoleTier::SeriesX,
            series_x: None,
            series_s: None,
            backup_dir: None,
            backups: Vec::new(),
            legacy_archives: Vec::new(),
            label_x: String::new(),
            label_s: String::new(),
            expand_slots_x: true,
            expand_slots_s: false,
            vault_filter: VaultFilter::All,
            vault_search: String::new(),
            show_copy_panel: false,
            pending_restore: None,
            pending_import: None,
            pending_dir_change: None,
            last_dir_change_console: ConsoleTier::SeriesX,
            pending_delete: None,
        }
    }
}

impl SavesView {
    fn refresh(&mut self, state: &SharedAppState) {
        self.loading = true;
        state.rpc.call("saves:state", "saves:get_state", json!({}));
    }

    fn apply_state_payload(&mut self, val: &Value, state: &mut SharedAppState) {
        self.loading = false;
        self.loaded = true;
        self.last_error = None;

        if let Some(c) = val
            .get("active_console")
            .and_then(|v| v.as_str())
            .and_then(ConsoleTier::from_str_opt)
        {
            self.active_console = c;
        }
        if let Some(sx) = val.get("series_x") {
            if let Ok(parsed) = serde_json::from_value::<ConsoleSaveState>(sx.clone()) {
                self.series_x = Some(parsed);
            }
        }
        if let Some(ss) = val.get("series_s") {
            if let Ok(parsed) = serde_json::from_value::<ConsoleSaveState>(ss.clone()) {
                self.series_s = Some(parsed);
            }
        }
        if let Some(bd) = val.get("backup_dir") {
            self.backup_dir = Some(BackupDirInfo {
                path: bd
                    .get("path")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string(),
                default_path: bd
                    .get("default_path")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string(),
                is_custom: bd
                    .get("is_custom")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false),
                exists: bd.get("exists").and_then(|v| v.as_bool()).unwrap_or(false),
                free_bytes: bd.get("free_bytes").and_then(|v| v.as_u64()),
            });
        }
        if let Some(arr) = val.get("backups") {
            if let Ok(parsed) = serde_json::from_value::<Vec<SaveBackupRecord>>(arr.clone()) {
                self.backups = parsed;
            }
        }
        if let Some(arr) = val.get("legacy_archives") {
            if let Ok(parsed) = serde_json::from_value::<Vec<SaveBackupRecord>>(arr.clone()) {
                self.legacy_archives = parsed;
            }
        }

        let any_missing = self
            .series_x
            .as_ref()
            .is_some_and(|s| s.target_missing)
            || self.series_s.as_ref().is_some_and(|s| s.target_missing);
        state.nav_badges.saves_warning = any_missing;
        state.view_ready_for_screenshot = true;
    }

    fn render_header(&mut self, ui: &mut Ui, state: &mut SharedAppState) {
        let running = state.is_game_running();
        let can_mutate = !running && !self.busy;

        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Save Vault & Folder Routing")
                    .font(theme::font_display(18.0))
                    .color(theme::text_primary()),
            );

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(!self.loading && !self.busy, |ui: &mut Ui| {
                        widgets::ghost_button(ui, "Refresh")
                    })
                    .clicked()
                {
                    self.refresh(state);
                }

                let copy_lbl = if self.show_copy_panel {
                    "Close X <-> S"
                } else {
                    "Copy X <-> S"
                };
                if ui
                    .add_enabled(can_mutate, |ui: &mut Ui| {
                        widgets::secondary_button(ui, copy_lbl)
                    })
                    .on_hover_text("Copy active saves between Series X and Series S profiles")
                    .clicked()
                {
                    self.show_copy_panel = !self.show_copy_panel;
                }

                if ui
                    .add_enabled(can_mutate, |ui: &mut Ui| {
                        widgets::accent_button(ui, "Import .zip...", BadgeTone::Teal)
                    })
                    .on_hover_text(
                        "Import an external Hustler save .zip (supports saves/ and 7952987A/saves/ layouts)",
                    )
                    .clicked()
                {
                    state.rpc.call(
                        "saves:pick_import_zip",
                        "app:pick_file",
                        json!({
                            "title": "Select GTA VI Save Archive (.zip)",
                            "filters": [{ "name": "Save Archives (.zip)", "extensions": ["zip"] }],
                        }),
                    );
                }
            });
        });
        ui.label(
            RichText::new(
                "Back up, restore, import, or copy GTA VI saves — and pick custom folders for both backups and active game saves.",
            )
            .font(theme::font_body(12.0))
            .color(theme::text_muted()),
        );

        if self.busy {
            ui.add_space(6.0);
            widgets::loading_spinner_row(ui, &self.busy_label);
        }

        if let Some(ref err) = self.last_error.clone() {
            ui.add_space(6.0);
            if widgets::callout_banner(ui, BadgeTone::Crimson, "Save Operation Error", err, Some("Dismiss")) {
                self.last_error = None;
            }
        }
    }

    fn render_inline_action_drawers(&mut self, ui: &mut Ui, state: &mut SharedAppState) {
        let running = state.is_game_running();
        let can_mutate = !running && !self.busy;

        // 1. Cross-Console Copy Strip
        if self.show_copy_panel {
            ui.add_space(8.0);
            widgets::accent_card(ui, theme::accent_violet(), |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new("Copy Saves Between Series X & Series S")
                                .font(theme::font_semibold(13.5))
                                .color(theme::text_primary()),
                        );
                        ui.label(
                            RichText::new(
                                "Automatically creates a pre-copy safety .zip of the destination console before swapping atomically. Custom folder junctions are preserved.",
                            )
                            .font(theme::font_body(12.0))
                            .color(theme::text_secondary()),
                        );
                    });
                });
                ui.add_space(8.0);
                let x_files = self.series_x.as_ref().map(|s| s.file_count).unwrap_or(0);
                let s_files = self.series_s.as_ref().map(|s| s.file_count).unwrap_or(0);
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(can_mutate && x_files > 0, |ui: &mut Ui| {
                            widgets::accent_button(
                                ui,
                                &format!("Copy Series X -> Series S ({x_files} files)"),
                                BadgeTone::Teal,
                            )
                        })
                        .clicked()
                    {
                        self.busy = true;
                        self.busy_label = "Copying Series X saves to Series S...".to_string();
                        self.show_copy_panel = false;
                        state.rpc.call(
                            "saves:copy_between",
                            "saves:copy_between_consoles",
                            json!({ "from": "x", "to": "s" }),
                        );
                    }

                    if ui
                        .add_enabled(can_mutate && s_files > 0, |ui: &mut Ui| {
                            widgets::accent_button(
                                ui,
                                &format!("Copy Series S -> Series X ({s_files} files)"),
                                BadgeTone::Gold,
                            )
                        })
                        .clicked()
                    {
                        self.busy = true;
                        self.busy_label = "Copying Series S saves to Series X...".to_string();
                        self.show_copy_panel = false;
                        state.rpc.call(
                            "saves:copy_between",
                            "saves:copy_between_consoles",
                            json!({ "from": "s", "to": "x" }),
                        );
                    }

                    if widgets::ghost_button(ui, "Cancel").clicked() {
                        self.show_copy_panel = false;
                    }
                });
            });
        }

        // 2. External .zip Import Confirmation
        if let Some(mut imp) = self.pending_import.clone() {
            ui.add_space(8.0);
            let mut keep_open = true;
            widgets::accent_card(ui, theme::accent_teal(), |ui| {
                ui.set_min_width(ui.available_width());
                ui.label(
                    RichText::new("Confirm External Save Archive Import")
                        .font(theme::font_semibold(13.5))
                        .color(theme::accent_teal()),
                );
                ui.label(
                    RichText::new(&imp.zip_path)
                        .font(theme::font_mono(11.5))
                        .color(theme::text_secondary()),
                );
                ui.label(
                    RichText::new(
                        "Zip-slip & Hustler manifest integrity are verified before modifying disk. A pre-import safety backup of the target console is created first.",
                    )
                    .font(theme::font_body(12.0))
                    .color(theme::text_muted()),
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Target Console:")
                            .font(theme::font_semibold(12.0))
                            .color(theme::text_secondary()),
                    );
                    widgets::segmented_control(
                        ui,
                        &mut imp.target_console,
                        &[
                            (ConsoleTier::SeriesX, "Series X"),
                            (ConsoleTier::SeriesS, "Series S"),
                        ],
                        can_mutate,
                    );
                    ui.add_space(8.0);
                    if ui
                        .add_enabled(can_mutate, |ui: &mut Ui| {
                            widgets::accent_button(
                                ui,
                                &format!("Import into {}", imp.target_console.display_name()),
                                BadgeTone::Pink,
                            )
                        })
                        .clicked()
                    {
                        self.busy = true;
                        self.busy_label = format!(
                            "Validating & importing archive into {}...",
                            imp.target_console.display_name()
                        );
                        state.rpc.call(
                            "saves:import_zip",
                            "saves:import_zip",
                            json!({
                                "zip_path": imp.zip_path,
                                "target_console": imp.target_console.as_str(),
                            }),
                        );
                        keep_open = false;
                    }
                    if widgets::ghost_button(ui, "Cancel").clicked() {
                        keep_open = false;
                    }
                });
            });
            if keep_open {
                self.pending_import = Some(imp);
            } else {
                self.pending_import = None;
            }
        }

        // 3. Pending Active Save Folder Change / Reset Confirmation
        if let Some(mut chg) = self.pending_dir_change.clone() {
            ui.add_space(8.0);
            let mut keep_open = true;
            let accent = if chg.conflict_notice.is_some() {
                theme::accent_gold()
            } else {
                theme::accent_pink()
            };
            widgets::accent_card(ui, accent, |ui| {
                ui.set_min_width(ui.available_width());
                let title = match &chg.new_path {
                    Some(_) => format!(
                        "Route {} Active Saves to Custom Folder",
                        chg.console.display_name()
                    ),
                    None => format!(
                        "Reset {} Active Saves to Default Folder",
                        chg.console.display_name()
                    ),
                };
                ui.label(
                    RichText::new(title)
                        .font(theme::font_semibold(13.5))
                        .color(theme::text_primary()),
                );
                if let Some(ref dest) = chg.new_path {
                    ui.label(
                        RichText::new(format!("Destination: {dest}"))
                            .font(theme::font_mono(11.5))
                            .color(theme::accent_teal()),
                    );
                    ui.label(
                        RichText::new(
                            "Links data\\7952987A\\saves via a non-admin NTFS Directory Junction so both the Launcher and PLAY.cmd save directly here while keeping settings.ini, locks, and VISE mods untouched. A pre-move safety .zip backup is created first.",
                        )
                        .font(theme::font_body(12.0))
                        .color(theme::text_secondary()),
                    );
                } else {
                    ui.label(
                        RichText::new(
                            "Removes ONLY the NTFS junction reparse point (your custom folder's files stay untouched) and restores a normal saves\\ directory inside the launcher root.",
                        )
                        .font(theme::font_body(12.0))
                        .color(theme::text_secondary()),
                    );
                }

                if let Some(ref conflict) = chg.conflict_notice {
                    ui.add_space(4.0);
                    widgets::callout_banner(
                        ui,
                        BadgeTone::Gold,
                        "Destination Folder Already Contains Save Files",
                        conflict,
                        None,
                    );
                } else {
                    ui.add_space(4.0);
                    let chk_label = if chg.new_path.is_some() {
                        "Migrate existing saves into the new folder (recommended)"
                    } else {
                        "Copy current saves back into the default folder"
                    };
                    ui.checkbox(&mut chg.migrate_existing, chk_label);
                }

                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if chg.conflict_notice.is_some() {
                        if ui
                            .add_enabled(can_mutate, |ui: &mut Ui| {
                                widgets::accent_button(
                                    ui,
                                    "Use Existing Folder Saves (Keep Target)",
                                    BadgeTone::Teal,
                                )
                            })
                            .clicked()
                        {
                            self.busy = true;
                            self.busy_label = format!(
                                "Linking {} saves to existing folder...",
                                chg.console.display_name()
                            );
                            state.rpc.call(
                                "saves:set_active_dir",
                                "saves:set_active_saves_dir",
                                json!({
                                    "console": chg.console.as_str(),
                                    "path": chg.new_path,
                                    "migrate_existing": false,
                                    "overwrite_target": false,
                                }),
                            );
                            keep_open = false;
                        }
                        if ui
                            .add_enabled(can_mutate, |ui: &mut Ui| {
                                widgets::accent_button(
                                    ui,
                                    "Overwrite Target (Backs Up Both First)",
                                    BadgeTone::Gold,
                                )
                            })
                            .clicked()
                        {
                            self.busy = true;
                            self.busy_label = format!(
                                "Backing up & migrating {} saves...",
                                chg.console.display_name()
                            );
                            state.rpc.call(
                                "saves:set_active_dir",
                                "saves:set_active_saves_dir",
                                json!({
                                    "console": chg.console.as_str(),
                                    "path": chg.new_path,
                                    "migrate_existing": true,
                                    "overwrite_target": true,
                                }),
                            );
                            keep_open = false;
                        }
                    } else {
                        let cta_lbl = if chg.new_path.is_some() {
                            "Apply Custom Folder"
                        } else {
                            "Confirm Reset to Default"
                        };
                        if ui
                            .add_enabled(can_mutate, |ui: &mut Ui| {
                                widgets::accent_button(ui, cta_lbl, BadgeTone::Pink)
                            })
                            .clicked()
                        {
                            self.busy = true;
                            self.last_dir_change_console = chg.console;
                            self.busy_label = format!(
                                "Updating {} active saves folder...",
                                chg.console.display_name()
                            );
                            state.rpc.call(
                                "saves:set_active_dir",
                                "saves:set_active_saves_dir",
                                json!({
                                    "console": chg.console.as_str(),
                                    "path": chg.new_path,
                                    "migrate_existing": chg.migrate_existing,
                                    "overwrite_target": false,
                                }),
                            );
                            keep_open = false;
                        }
                    }

                    if widgets::ghost_button(ui, "Cancel").clicked() {
                        keep_open = false;
                    }
                });
            });
            if keep_open {
                self.pending_dir_change = Some(chg);
            } else {
                self.pending_dir_change = None;
            }
        }
    }

    fn render_console_cards(&mut self, ui: &mut Ui, state: &mut SharedAppState) {
        let sx = self.series_x.clone();
        let ss = self.series_s.clone();

        ui.columns(2, |cols| {
            cols[0].vertical(|ui| {
                if let Some(ref info) = sx {
                    self.render_single_console_card(ui, state, ConsoleTier::SeriesX, info);
                }
            });
            cols[1].vertical(|ui| {
                if let Some(ref info) = ss {
                    self.render_single_console_card(ui, state, ConsoleTier::SeriesS, info);
                }
            });
        });
    }

    fn render_single_console_card(
        &mut self,
        ui: &mut Ui,
        state: &mut SharedAppState,
        tier: ConsoleTier,
        info: &ConsoleSaveState,
    ) {
        let running = state.is_game_running();
        let can_mutate = !running && !self.busy;
        let is_active_tier = self.active_console == tier;
        let accent = match tier {
            ConsoleTier::SeriesX => theme::accent_teal(),
            ConsoleTier::SeriesS => theme::accent_gold(),
        };

        widgets::accent_card(ui, accent, |ui| {
            ui.set_min_width(ui.available_width());

            // Top Title + Badges Row
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(format!("{} Saves", tier.display_name()))
                        .font(theme::font_display(15.5))
                        .color(theme::text_primary()),
                );
                if is_active_tier {
                    widgets::pill_badge(ui, "Active Tier", BadgeTone::Pink);
                }
                if info.target_missing {
                    widgets::pill_badge(ui, "Folder Missing!", BadgeTone::Crimson);
                } else if info.junction_active {
                    widgets::pill_badge(ui, "Custom Folder", BadgeTone::Teal);
                } else {
                    widgets::pill_badge(ui, "Default Path", BadgeTone::Neutral);
                }
            });

            ui.add_space(4.0);

            // Stats Strip
            if info.file_count == 0 {
                ui.label(
                    RichText::new(
                        "No save files yet — Hustler auto-copies from the other console on first launch, or use Copy X <-> S / Restore below.",
                    )
                    .font(theme::font_body(12.0))
                    .color(theme::text_muted()),
                );
            } else {
                let updated = info
                    .last_modified_utc
                    .as_deref()
                    .map(format_short_utc)
                    .unwrap_or_else(|| "—".to_string());
                ui.label(
                    RichText::new(format!(
                        "{} story/auto slot(s) · {} total slots · {} files · {} · Updated {}",
                        info.story_slot_count,
                        info.slot_count,
                        info.file_count,
                        format_bytes(info.total_bytes),
                        updated
                    ))
                    .font(theme::font_body(12.0))
                    .color(theme::text_secondary()),
                );
            }

            if info.target_missing {
                ui.add_space(6.0);
                if widgets::callout_banner(
                    ui,
                    BadgeTone::Crimson,
                    "Linked Custom Folder Disconnected",
                    "The external drive or custom folder targeted by this junction could not be found. Reconnect the drive or reset back to the default path.",
                    Some("Reset to Default"),
                ) {
                    self.pending_dir_change = Some(PendingActiveDirChange {
                        console: tier,
                        new_path: None,
                        migrate_existing: false,
                        conflict_notice: None,
                    });
                }
            }

            ui.add_space(8.0);

            // Active Folder Routing Box
            Frame::new()
                .fill(theme::bg_input())
                .stroke(Stroke::new(1.0, theme::border_subtle()))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("ACTIVE SAVE FOLDER")
                                .font(theme::font_semibold(10.0))
                                .color(theme::text_muted()),
                        );
                        if let Some(free) = info.free_bytes {
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(
                                    RichText::new(format!("{} free", format_bytes(free)))
                                        .font(theme::font_mono(10.5))
                                        .color(theme::text_muted()),
                                );
                            });
                        }
                    });
                    ui.add_space(2.0);
                    let path_resp = ui.label(
                        RichText::new(truncate_middle(&info.active_path, 58))
                            .font(theme::font_mono(11.5))
                            .color(if info.junction_active {
                                theme::accent_teal()
                            } else {
                                theme::text_primary()
                            }),
                    );
                    if info.junction_active {
                        path_resp.on_hover_text(format!(
                            "Active Custom Folder:\n{}\n\nLinked via NTFS Junction from:\n{}",
                            info.active_path, info.default_path
                        ));
                    } else {
                        path_resp.on_hover_text(&info.active_path);
                    }

                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .add_enabled(can_mutate, |ui: &mut Ui| {
                                widgets::secondary_button(ui, "Select Folder...")
                            })
                            .on_hover_text(
                                "Choose a custom local folder where this console tier's game saves live (uses a non-admin NTFS junction)",
                            )
                            .clicked()
                        {
                            let tag = match tier {
                                ConsoleTier::SeriesX => "saves:pick_active_x",
                                ConsoleTier::SeriesS => "saves:pick_active_s",
                            };
                            state.rpc.call(
                                tag,
                                "app:pick_folder",
                                json!({
                                    "title": format!("Select Active Save Folder ({})", tier.display_name()),
                                    "directory": info.active_path,
                                }),
                            );
                        }

                        if info.is_custom {
                            if ui
                                .add_enabled(can_mutate, |ui: &mut Ui| {
                                    widgets::accent_button(ui, "Reset to Default", BadgeTone::Gold)
                                })
                                .clicked()
                            {
                                self.pending_dir_change = Some(PendingActiveDirChange {
                                    console: tier,
                                    new_path: None,
                                    migrate_existing: true,
                                    conflict_notice: None,
                                });
                            }
                        }

                        if widgets::ghost_button(ui, "Open").clicked() {
                            state.rpc.call(
                                "saves:reveal",
                                "app:reveal_in_explorer",
                                json!({ "path": info.active_path }),
                            );
                        }
                    });
                });

            ui.add_space(8.0);

            // Quick Backup Action Row
            let label_buf = match tier {
                ConsoleTier::SeriesX => &mut self.label_x,
                ConsoleTier::SeriesS => &mut self.label_s,
            };
            ui.horizontal(|ui| {
                let edit_w = (ui.available_width() - 122.0).max(110.0);
                ui.add(
                    egui::TextEdit::singleline(label_buf)
                        .hint_text("Snapshot label (optional)...")
                        .desired_width(edit_w),
                );
                let can_backup = !self.busy && info.file_count > 0 && !info.target_missing;
                if widgets::gradient_cta_button(
                    ui,
                    "Back Up Now",
                    None,
                    Vec2::new(112.0, 28.0),
                    can_backup,
                )
                .on_hover_text("Create an atomic labeled .zip snapshot in the Save Backup Folder")
                .clicked()
                {
                    let lbl = label_buf.trim().to_string();
                    label_buf.clear();
                    self.busy = true;
                    self.busy_label = format!("Creating {} save backup...", tier.display_name());
                    state.rpc.call(
                        "saves:create_backup",
                        "saves:create_backup",
                        json!({
                            "console": tier.as_str(),
                            "label": if lbl.is_empty() { Value::Null } else { json!(lbl) },
                        }),
                    );
                }
            });

            // Collapsible Slot Inventory
            if !info.slots.is_empty() {
                ui.add_space(6.0);
                let expanded = match tier {
                    ConsoleTier::SeriesX => &mut self.expand_slots_x,
                    ConsoleTier::SeriesS => &mut self.expand_slots_s,
                };
                let toggle_txt = if *expanded {
                    format!("Hide {} Save Slot(s) ▲", info.slots.len())
                } else {
                    format!("Show {} Save Slot(s) ▼", info.slots.len())
                };
                if widgets::ghost_button(ui, &toggle_txt).clicked() {
                    *expanded = !*expanded;
                }
                if *expanded {
                    ui.add_space(4.0);
                    ScrollArea::vertical()
                        .id_salt(format!("saves_slots_{}", tier.as_str()))
                        .max_height(104.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            for slot in &info.slots {
                                render_slot_row(ui, slot);
                            }
                        });
                }
            }
        });
    }

    fn render_backup_folder_card(&mut self, ui: &mut Ui, state: &mut SharedAppState) {
        let Some(ref bd) = self.backup_dir.clone() else {
            return;
        };
        widgets::surface_card(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("SAVE BACKUP DESTINATION FOLDER")
                                .font(theme::font_semibold(10.5))
                                .color(theme::text_muted()),
                        );
                        if bd.is_custom {
                            widgets::pill_badge(ui, "Custom Backup Folder", BadgeTone::Violet);
                        } else {
                            widgets::pill_badge(ui, "Default (.launcher/save-backups)", BadgeTone::Neutral);
                        }
                        if let Some(free) = bd.free_bytes {
                            ui.label(
                                RichText::new(format!("{} free", format_bytes(free)))
                                    .font(theme::font_mono(10.5))
                                    .color(theme::text_muted()),
                            );
                        }
                    });
                    ui.add_space(2.0);
                    ui.label(
                        RichText::new(&bd.path)
                            .font(theme::font_mono(12.0))
                            .color(theme::text_primary()),
                    )
                    .on_hover_text(format!("Default path: {}", bd.default_path));
                });

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if widgets::ghost_button(ui, "Open Folder").clicked() {
                        let open_target = if bd.exists {
                            bd.path.clone()
                        } else {
                            bd.default_path.clone()
                        };
                        state.rpc.call(
                            "saves:reveal",
                            "app:reveal_in_explorer",
                            json!({ "path": open_target }),
                        );
                    }
                    if bd.is_custom {
                        if ui
                            .add_enabled(!self.busy, |ui: &mut Ui| {
                                widgets::ghost_button(ui, "Reset Default")
                            })
                            .clicked()
                        {
                            self.busy = true;
                            self.busy_label = "Resetting Save Backup Folder...".to_string();
                            state.rpc.call(
                                "saves:set_backup_dir",
                                "saves:set_backup_dir",
                                json!({ "path": Value::Null }),
                            );
                        }
                    }
                    if ui
                        .add_enabled(!self.busy, |ui: &mut Ui| {
                            widgets::secondary_button(ui, "Select Backup Folder...")
                        })
                        .on_hover_text("Choose where labeled .zip save snapshots are stored (supports any drive)")
                        .clicked()
                    {
                        state.rpc.call(
                            "saves:pick_backup_dir",
                            "app:pick_folder",
                            json!({
                                "title": "Select Save Backup Destination Folder",
                                "directory": bd.path,
                            }),
                        );
                    }
                });
            });
        });
    }

    fn render_vault_list(&mut self, ui: &mut Ui, state: &mut SharedAppState) {
        let running = state.is_game_running();
        let can_mutate = !running && !self.busy;

        // Pending Restore Confirmation Banner
        if let Some(rest) = self.pending_restore.clone() {
            widgets::accent_card(ui, theme::accent_gold(), |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new(format!(
                                "Confirm Restore -> {}",
                                rest.target_console.display_name()
                            ))
                            .font(theme::font_semibold(13.5))
                            .color(theme::accent_gold()),
                        );
                        ui.label(
                            RichText::new(format!(
                                "Source: {} ({} slots · {} files){}",
                                rest.label,
                                rest.slot_count,
                                rest.file_count,
                                if rest.is_legacy { " · Read-Only Legacy Archive" } else { "" }
                            ))
                            .font(theme::font_body(12.0))
                            .color(theme::text_primary()),
                        );
                        ui.label(
                            RichText::new(
                                "A pre-restore safety .zip backup of the target console's current saves will be created automatically before swapping.",
                            )
                            .font(theme::font_body(11.5))
                            .color(theme::text_secondary()),
                        );
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if widgets::ghost_button(ui, "Cancel").clicked() {
                            self.pending_restore = None;
                        }
                        if ui
                            .add_enabled(can_mutate, |ui: &mut Ui| {
                                widgets::accent_button(ui, "Confirm Atomic Restore", BadgeTone::Pink)
                            })
                            .clicked()
                        {
                            self.busy = true;
                            self.busy_label = format!(
                                "Creating safety backup & restoring to {}...",
                                rest.target_console.display_name()
                            );
                            state.rpc.call(
                                "saves:restore_backup",
                                "saves:restore_backup",
                                json!({
                                    "backup_id_or_path": rest.id_or_path,
                                    "target_console": rest.target_console.as_str(),
                                }),
                            );
                            self.pending_restore = None;
                        }
                    });
                });
            });
            ui.add_space(8.0);
        }

        // Pending Delete Confirmation Banner
        if let Some(del) = self.pending_delete.clone() {
            widgets::accent_card(ui, theme::accent_crimson(), |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new("Confirm Delete Launcher Backup")
                                .font(theme::font_semibold(13.0))
                                .color(theme::accent_crimson()),
                        );
                        ui.label(
                            RichText::new(format!("Permanently delete `{}`?", del.label))
                                .font(theme::font_body(12.0))
                                .color(theme::text_secondary()),
                        );
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if widgets::ghost_button(ui, "Cancel").clicked() {
                            self.pending_delete = None;
                        }
                        if ui
                            .add_enabled(!self.busy, |ui: &mut Ui| {
                                widgets::danger_button(ui, "Delete Snapshot")
                            })
                            .clicked()
                        {
                            self.busy = true;
                            self.busy_label = "Deleting launcher backup...".to_string();
                            state.rpc.call(
                                "saves:delete_backup",
                                "saves:delete_backup",
                                json!({ "backup_path": del.path }),
                            );
                            self.pending_delete = None;
                        }
                    });
                });
            });
            ui.add_space(8.0);
        }

        // Vault Toolbar (Filter + Search)
        let total_count = self.backups.len() + self.legacy_archives.len();
        let all_lbl = format!("All ({total_count})");
        let launcher_lbl = format!("Launcher Backups ({})", self.backups.len());
        let legacy_lbl = format!("Legacy & Root ({})", self.legacy_archives.len());

        ui.horizontal(|ui| {
            ui.label(
                RichText::new("SAVE BACKUP SNAPSHOTS & ARCHIVES")
                    .font(theme::font_semibold(11.5))
                    .color(theme::accent_teal()),
            );
            ui.add_space(8.0);
            widgets::segmented_control(
                ui,
                &mut self.vault_filter,
                &[
                    (VaultFilter::All, all_lbl.as_str()),
                    (VaultFilter::Launcher, launcher_lbl.as_str()),
                    (VaultFilter::Legacy, legacy_lbl.as_str()),
                ],
                true,
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.vault_search)
                        .hint_text("Filter backups...")
                        .desired_width(190.0),
                );
            });
        });

        ui.add_space(8.0);

        let query = self.vault_search.trim().to_ascii_lowercase();
        let mut items: Vec<SaveBackupRecord> = Vec::new();
        if matches!(self.vault_filter, VaultFilter::All | VaultFilter::Launcher) {
            items.extend(self.backups.iter().cloned());
        }
        if matches!(self.vault_filter, VaultFilter::All | VaultFilter::Legacy) {
            items.extend(self.legacy_archives.iter().cloned());
        }
        if !query.is_empty() {
            items.retain(|r| {
                r.label.to_ascii_lowercase().contains(&query)
                    || r.filename.to_ascii_lowercase().contains(&query)
                    || r.kind.to_ascii_lowercase().contains(&query)
            });
        }

        if items.is_empty() {
            let desc = if !query.is_empty() {
                "No backups match the current filter."
            } else if self.vault_filter == VaultFilter::Launcher {
                "No launcher .zip save backups yet — click \"Back Up Now\" on Series X or Series S above to create your first verified snapshot."
            } else {
                "No save snapshots or legacy archives found."
            };
            widgets::empty_state(ui, "No Save Snapshots Shown", desc, None);
            return;
        }

        for rec in &items {
            self.render_backup_row(ui, state, rec, can_mutate);
            ui.add_space(6.0);
        }
    }

    fn render_backup_row(
        &mut self,
        ui: &mut Ui,
        state: &SharedAppState,
        rec: &SaveBackupRecord,
        can_mutate: bool,
    ) {
        Frame::new()
            .fill(theme::bg_surface_1())
            .stroke(Stroke::new(1.0, theme::border_subtle()))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::symmetric(12, 10))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(&rec.label)
                                    .font(theme::font_semibold(13.0))
                                    .color(theme::text_primary()),
                            );
                            match rec.console.as_deref() {
                                Some("x") => widgets::pill_badge(ui, "Series X", BadgeTone::Teal),
                                Some("s") => widgets::pill_badge(ui, "Series S", BadgeTone::Gold),
                                _ => {}
                            }
                            match rec.kind.as_str() {
                                "manual" => widgets::pill_badge(ui, "Manual", BadgeTone::Pink),
                                "pre_restore" => {
                                    widgets::pill_badge(ui, "Pre-Restore Safety", BadgeTone::Gold)
                                }
                                "pre_import" => {
                                    widgets::pill_badge(ui, "Pre-Import Safety", BadgeTone::Gold)
                                }
                                "pre_copy" => {
                                    widgets::pill_badge(ui, "Pre-Copy Safety", BadgeTone::Gold)
                                }
                                "pre_move" => {
                                    widgets::pill_badge(ui, "Pre-Move Safety", BadgeTone::Gold)
                                }
                                "legacy" => widgets::pill_badge(ui, "Read-Only Legacy", BadgeTone::Muted),
                                _ => widgets::pill_badge(ui, "Archive", BadgeTone::Neutral),
                            }
                        });

                        ui.add_space(2.0);
                        let sha_str = rec
                            .sha256
                            .as_deref()
                            .map(|s| format!(" · SHA {}", &s[..s.len().min(10)]))
                            .unwrap_or_default();
                        ui.label(
                            RichText::new(format!(
                                "{} · {} slots ({} story) · {} files · {}{}",
                                format_short_utc(&rec.created_at_utc),
                                rec.slot_count,
                                rec.story_slot_count,
                                rec.file_count,
                                format_bytes(rec.archive_bytes),
                                sha_str
                            ))
                            .font(theme::font_mono(11.0))
                            .color(theme::text_muted()),
                        )
                        .on_hover_text(&rec.path);
                    });

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if !rec.read_only {
                            if ui
                                .add_enabled(!self.busy, |ui: &mut Ui| {
                                    widgets::danger_button(ui, "Delete")
                                })
                                .clicked()
                            {
                                self.pending_delete = Some(PendingDeleteBackup {
                                    path: rec.path.clone(),
                                    label: rec.label.clone(),
                                });
                            }
                        }

                        if widgets::ghost_button(ui, "Reveal").clicked() {
                            state.rpc.call(
                                "saves:reveal",
                                "app:reveal_in_explorer",
                                json!({ "path": rec.path }),
                            );
                        }

                        if ui
                            .add_enabled(can_mutate, |ui: &mut Ui| {
                                widgets::accent_button(ui, "Restore -> S", BadgeTone::Gold)
                            })
                            .clicked()
                        {
                            self.pending_restore = Some(PendingRestore {
                                id_or_path: rec.id.clone(),
                                label: rec.label.clone(),
                                target_console: ConsoleTier::SeriesS,
                                slot_count: rec.slot_count,
                                file_count: rec.file_count,
                                is_legacy: rec.read_only,
                            });
                        }

                        if ui
                            .add_enabled(can_mutate, |ui: &mut Ui| {
                                widgets::accent_button(ui, "Restore -> X", BadgeTone::Teal)
                            })
                            .clicked()
                        {
                            self.pending_restore = Some(PendingRestore {
                                id_or_path: rec.id.clone(),
                                label: rec.label.clone(),
                                target_console: ConsoleTier::SeriesX,
                                slot_count: rec.slot_count,
                                file_count: rec.file_count,
                                is_legacy: rec.read_only,
                            });
                        }
                    });
                });
            });
    }
}

impl LauncherView for SavesView {
    fn on_enter(&mut self, state: &mut SharedAppState) {
        self.refresh(state);
    }

    fn on_leave(&mut self, _state: &mut SharedAppState) {
        self.show_copy_panel = false;
        self.pending_restore = None;
        self.pending_import = None;
        self.pending_dir_change = None;
        self.pending_delete = None;
        self.vault_search.clear();
        self.vault_search.shrink_to_fit();
    }

    fn on_rpc_response(&mut self, msg: &RpcResponseMsg, state: &mut SharedAppState) -> bool {
        match msg.tag.as_str() {
            "saves:state" => {
                match &msg.result {
                    Ok(val) => self.apply_state_payload(val, state),
                    Err(err) => {
                        self.loading = false;
                        self.last_error = Some(err.message.clone());
                        state.view_ready_for_screenshot = true;
                    }
                }
                true
            }
            "saves:create_backup" => {
                self.busy = false;
                match &msg.result {
                    Ok(val) => {
                        let lbl = val
                            .pointer("/backup/label")
                            .and_then(|v| v.as_str())
                            .unwrap_or("Save Snapshot");
                        let files = val
                            .pointer("/backup/file_count")
                            .and_then(|v| v.as_u64())
                            .unwrap_or(0);
                        state.push_toast(
                            BadgeTone::Mint,
                            "Save Backup Created",
                            format!("{lbl} ({files} files zipped & verified)."),
                        );
                        self.refresh(state);
                    }
                    Err(err) => {
                        self.last_error = Some(err.message.clone());
                        state.push_toast(BadgeTone::Crimson, "Backup Failed", &err.message);
                    }
                }
                true
            }
            "saves:restore_backup" => {
                self.busy = false;
                match &msg.result {
                    Ok(val) => {
                        let target = val
                            .get("target_console")
                            .and_then(|v| v.as_str())
                            .and_then(ConsoleTier::from_str_opt)
                            .map(|t| t.display_name())
                            .unwrap_or("Console");
                        let files = val
                            .get("restored_files")
                            .and_then(|v| v.as_u64())
                            .unwrap_or(0);
                        state.push_toast(
                            BadgeTone::Mint,
                            "Saves Restored",
                            format!("Atomically restored {files} file(s) to {target} (safety snapshot saved)."),
                        );
                        self.refresh(state);
                        state.refresh_global_state();
                    }
                    Err(err) => {
                        self.last_error = Some(err.message.clone());
                        state.push_toast(BadgeTone::Crimson, "Restore Failed", &err.message);
                    }
                }
                true
            }
            "saves:import_zip" => {
                self.busy = false;
                match &msg.result {
                    Ok(val) => {
                        let target = val
                            .get("target_console")
                            .and_then(|v| v.as_str())
                            .and_then(ConsoleTier::from_str_opt)
                            .map(|t| t.display_name())
                            .unwrap_or("Console");
                        let slots = val
                            .get("restored_slots")
                            .and_then(|v| v.as_u64())
                            .unwrap_or(0);
                        state.push_toast(
                            BadgeTone::Mint,
                            "Save Archive Imported",
                            format!("Imported {slots} verified save slot(s) into {target}."),
                        );
                        self.refresh(state);
                        state.refresh_global_state();
                    }
                    Err(err) => {
                        self.last_error = Some(err.message.clone());
                        state.push_toast(BadgeTone::Crimson, "Import Failed", &err.message);
                    }
                }
                true
            }
            "saves:copy_between" => {
                self.busy = false;
                match &msg.result {
                    Ok(val) => {
                        let files = val
                            .get("copied_files")
                            .and_then(|v| v.as_u64())
                            .unwrap_or(0);
                        state.push_toast(
                            BadgeTone::Mint,
                            "Cross-Console Copy Complete",
                            format!("Copied {files} save file(s) safely (pre-copy backup saved)."),
                        );
                        self.refresh(state);
                        state.refresh_global_state();
                    }
                    Err(err) => {
                        self.last_error = Some(err.message.clone());
                        state.push_toast(BadgeTone::Crimson, "Copy Failed", &err.message);
                    }
                }
                true
            }
            "saves:set_backup_dir" => {
                self.busy = false;
                match &msg.result {
                    Ok(val) => {
                        let p = val.get("path").and_then(|v| v.as_str()).unwrap_or_default();
                        state.push_toast(
                            BadgeTone::Teal,
                            "Backup Folder Updated",
                            format!("Save snapshots now go to {p}."),
                        );
                        self.refresh(state);
                    }
                    Err(err) => {
                        self.last_error = Some(err.message.clone());
                        state.push_toast(BadgeTone::Crimson, "Backup Folder Rejected", &err.message);
                    }
                }
                true
            }
            "saves:set_active_dir" => {
                self.busy = false;
                match &msg.result {
                    Ok(val) => {
                        let custom = val
                            .get("is_custom")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false);
                        let p = val
                            .get("active_path")
                            .and_then(|v| v.as_str())
                            .unwrap_or_default();
                        let title = if custom {
                            "Custom Active Save Folder Linked"
                        } else {
                            "Active Save Folder Reset to Default"
                        };
                        state.push_toast(BadgeTone::Mint, title, format!("Active saves now at {p}."));
                        self.refresh(state);
                        state.refresh_global_state();
                    }
                    Err(err) => {
                        if err.code == crate::ipc::protocol::ErrorCode::Conflict {
                            let target_path = err
                                .details
                                .as_ref()
                                .and_then(|d| d.get("target_path"))
                                .and_then(|v| v.as_str())
                                .map(|s| s.to_string());
                            let console = self.last_dir_change_console;
                            self.pending_dir_change = Some(PendingActiveDirChange {
                                console,
                                new_path: target_path,
                                migrate_existing: true,
                                conflict_notice: Some(err.message.clone()),
                            });
                        } else {
                            self.last_error = Some(err.message.clone());
                            state.push_toast(
                                BadgeTone::Crimson,
                                "Active Save Folder Error",
                                &err.message,
                            );
                        }
                    }
                }
                true
            }
            "saves:delete_backup" => {
                self.busy = false;
                match &msg.result {
                    Ok(_) => {
                        state.push_toast(
                            BadgeTone::Neutral,
                            "Backup Deleted",
                            "Removed launcher save snapshot.",
                        );
                        self.refresh(state);
                    }
                    Err(err) => {
                        self.last_error = Some(err.message.clone());
                        state.push_toast(BadgeTone::Crimson, "Delete Failed", &err.message);
                    }
                }
                true
            }
            "saves:pick_import_zip" => {
                if let Ok(val) = &msg.result {
                    if let Some(path) = val.get("path").and_then(|v| v.as_str()) {
                        if !path.trim().is_empty() {
                            self.pending_import = Some(PendingImportZip {
                                zip_path: path.to_string(),
                                target_console: self.active_console,
                            });
                        }
                    }
                }
                true
            }
            "saves:pick_backup_dir" => {
                if let Ok(val) = &msg.result {
                    if let Some(path) = val.get("path").and_then(|v| v.as_str()) {
                        if !path.trim().is_empty() {
                            self.busy = true;
                            self.busy_label = "Updating Save Backup Folder...".to_string();
                            state.rpc.call(
                                "saves:set_backup_dir",
                                "saves:set_backup_dir",
                                json!({ "path": path }),
                            );
                        }
                    }
                }
                true
            }
            "saves:pick_active_x" => {
                if let Ok(val) = &msg.result {
                    if let Some(path) = val.get("path").and_then(|v| v.as_str()) {
                        if !path.trim().is_empty() {
                            self.pending_dir_change = Some(PendingActiveDirChange {
                                console: ConsoleTier::SeriesX,
                                new_path: Some(path.to_string()),
                                migrate_existing: true,
                                conflict_notice: None,
                            });
                        }
                    }
                }
                true
            }
            "saves:pick_active_s" => {
                if let Ok(val) = &msg.result {
                    if let Some(path) = val.get("path").and_then(|v| v.as_str()) {
                        if !path.trim().is_empty() {
                            self.pending_dir_change = Some(PendingActiveDirChange {
                                console: ConsoleTier::SeriesS,
                                new_path: Some(path.to_string()),
                                migrate_existing: true,
                                conflict_notice: None,
                            });
                        }
                    }
                }
                true
            }
            "saves:reveal" => {
                if let Err(err) = &msg.result {
                    state.push_toast(BadgeTone::Crimson, "Open Folder Failed", &err.message);
                }
                true
            }
            _ => false,
        }
    }

    fn on_event(&mut self, event: &str, _payload: &Value, state: &mut SharedAppState) {
        if event == "game_state_changed" && self.loaded {
            self.refresh(state);
        }
    }

    fn ui(&mut self, ui: &mut Ui, state: &mut SharedAppState) {
        self.render_header(ui, state);
        self.render_inline_action_drawers(ui, state);

        ui.add_space(10.0);

        if !self.loaded && self.loading {
            widgets::loading_spinner_row(ui, "Inspecting Series X & Series S saves and backup vault...");
            return;
        }

        ScrollArea::vertical()
            .id_salt("saves_view_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                self.render_console_cards(ui, state);
                ui.add_space(10.0);
                self.render_backup_folder_card(ui, state);
                ui.add_space(12.0);
                self.render_vault_list(ui, state);
                ui.add_space(12.0);
            });
    }
}

fn render_slot_row(ui: &mut Ui, slot: &SaveSlotInfo) {
    Frame::new()
        .fill(theme::bg_surface_2())
        .stroke(Stroke::new(1.0, theme::border_subtle()))
        .corner_radius(CornerRadius::same(7))
        .inner_margin(Margin::symmetric(8, 5))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                let (badge_lbl, tone) = match slot.kind.as_str() {
                    "autosave" => ("Auto", BadgeTone::Pink),
                    "story" => ("Story", BadgeTone::Teal),
                    "player" => ("Player", BadgeTone::Violet),
                    "profile" => ("Profile", BadgeTone::Gold),
                    _ => ("Slot", BadgeTone::Neutral),
                };
                widgets::pill_badge(ui, badge_lbl, tone);
                ui.label(
                    RichText::new(&slot.display_label)
                        .font(theme::font_semibold(12.0))
                        .color(theme::text_primary()),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if slot.healthy {
                        widgets::pill_badge(ui, "OK", BadgeTone::Mint);
                    } else {
                        widgets::pill_badge(ui, "Damaged", BadgeTone::Crimson);
                    }
                    let ver_info = if slot.version_count > 1 {
                        format!("v{} ({} rev)", slot.latest_version, slot.version_count)
                    } else {
                        format!("v{}", slot.latest_version)
                    };
                    ui.label(
                        RichText::new(format!("{ver_info} · {}", format_bytes(slot.latest_bytes)))
                            .font(theme::font_mono(10.5))
                            .color(theme::text_muted()),
                    );
                });
            });
        });
    ui.add_space(3.0);
}

fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.1} GB", b / GB)
    } else if b >= MB {
        format!("{:.2} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

fn format_short_utc(raw: &str) -> String {
    if raw.len() >= 16 && raw.contains('T') {
        format!("{} {}", &raw[..10], &raw[11..16])
    } else {
        raw.to_string()
    }
}

fn truncate_middle(s: &str, max_chars: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= max_chars || max_chars < 10 {
        return s.to_string();
    }
    let head = max_chars / 2 - 2;
    let tail = max_chars - head - 3;
    let start: String = chars[..head].iter().collect();
    let end: String = chars[chars.len() - tail..].iter().collect();
    format!("{start}...{end}")
}
