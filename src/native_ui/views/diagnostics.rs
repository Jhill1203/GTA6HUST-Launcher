use crate::core::backup::BackupManifest;
use crate::native_ui::bridge::RpcResponseMsg;
use crate::native_ui::state::{Route, SharedAppState};
use crate::native_ui::views::LauncherView;
use crate::native_ui::widgets::BadgeTone;
use crate::native_ui::{ansi, theme, widgets};
use egui::{CornerRadius, Frame, Margin, RichText, ScrollArea, Sense, Stroke, StrokeKind, Ui, Vec2};
use serde_json::{Value, json};
use std::collections::VecDeque;

const MAX_DIAG_LOG_LINES: usize = 4000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum DiagTab {
    #[default]
    Logs,
    Backups,
    Setup,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum SeverityFilter {
    #[default]
    All,
    WarnAndErr,
    ErrorsOnly,
    Hitches,
}

impl SeverityFilter {
    fn label(self) -> &'static str {
        match self {
            SeverityFilter::All => "All Severities",
            SeverityFilter::WarnAndErr => "Warnings & Errors",
            SeverityFilter::ErrorsOnly => "Errors Only",
            SeverityFilter::Hitches => "Perf Hitches (ms)",
        }
    }
}

#[derive(Debug, Clone)]
struct LogSourceItem {
    id: String,
    label: String,
    path: String,
    exists: bool,
    size_bytes: u64,
}

#[derive(Debug, Clone)]
struct BackupDiffFile {
    rel_path: String,
    identical: bool,
    backup_sha256: String,
    live_sha256: String,
    lines: Vec<String>,
}

pub struct DiagnosticsView {
    active_tab: DiagTab,
    is_mounted: bool,

    // Log Inspector state
    log_sources: Vec<LogSourceItem>,
    selected_source: String,
    subscribed_source: Option<String>,
    log_lines: VecDeque<String>,
    log_severities: VecDeque<LineSeverity>,
    log_generation: u64,
    cached_filter_query: String,
    cached_filter_sev: SeverityFilter,
    cached_filter_gen: u64,
    cached_filtered_indices: Vec<usize>,
    log_loading: bool,
    log_search: String,
    severity_filter: SeverityFilter,
    follow_tail: bool,
    nul_bytes_stripped: u64,
    total_bytes: u64,
    error_cursor: usize,
    pending_scroll_to_row: Option<usize>,
    tail_request_seq: u64,

    // Backup Vault state
    backups: Vec<BackupManifest>,
    backups_loaded: bool,
    backups_loading: bool,
    selected_backup_id: Option<String>,
    diff_files: Vec<BackupDiffFile>,
    diff_loading: bool,
    confirm_restore_id: Option<String>,
    manual_reason: String,

    // Setup / Repair state
    game_dir_draft: String,
    game_dir_initialized: bool,
    screenshot_state_applied: bool,
}

impl Default for DiagnosticsView {
    fn default() -> Self {
        Self {
            active_tab: DiagTab::Logs,
            is_mounted: false,
            log_sources: Vec::new(),
            selected_source: "play.log".to_string(),
            subscribed_source: None,
            log_lines: VecDeque::new(),
            log_severities: VecDeque::new(),
            log_generation: 0,
            cached_filter_query: String::new(),
            cached_filter_sev: SeverityFilter::All,
            cached_filter_gen: u64::MAX,
            cached_filtered_indices: Vec::new(),
            log_loading: false,
            log_search: String::new(),
            severity_filter: SeverityFilter::All,
            follow_tail: true,
            nul_bytes_stripped: 0,
            total_bytes: 0,
            error_cursor: 0,
            pending_scroll_to_row: None,
            tail_request_seq: 0,
            backups: Vec::new(),
            backups_loaded: false,
            backups_loading: false,
            selected_backup_id: None,
            diff_files: Vec::new(),
            diff_loading: false,
            confirm_restore_id: None,
            manual_reason: "manual_checkpoint".to_string(),
            game_dir_draft: String::new(),
            game_dir_initialized: false,
            screenshot_state_applied: false,
        }
    }
}

impl DiagnosticsView {
    fn unsubscribe_live_log(&mut self, state: &SharedAppState) {
        if let Some(prev) = self.subscribed_source.take() {
            state.rpc.call(
                "diag:unsub_live",
                "logs:unsubscribe_live",
                json!({ "source": prev }),
            );
        }
    }

    fn request_log_sources(&mut self, state: &SharedAppState) {
        state
            .rpc
            .call("diag:log_sources", "logs:list_sources", json!({}));
    }

    fn request_log_tail(&mut self, state: &SharedAppState, source_id: String) {
        self.selected_source = source_id.clone();
        self.log_loading = true;
        self.error_cursor = 0;
        self.tail_request_seq = self.tail_request_seq.wrapping_add(1);
        let seq = self.tail_request_seq;
        state.rpc.call(
            format!("diag:log_tail:{seq}"),
            "logs:read_tail",
            json!({
                "source": source_id,
                "offset": 0,
                "limit": 2000,
                "strip_ansi": false,
            }),
        );
    }

    fn request_backups(&mut self, state: &SharedAppState) {
        self.backups_loading = true;
        self.backups_loaded = true;
        state
            .rpc
            .call("diag:backups_list", "backups:list", json!({}));
    }

    fn request_backup_diff(&mut self, state: &SharedAppState, backup_id: String) {
        self.selected_backup_id = Some(backup_id.clone());
        self.confirm_restore_id = None;
        self.diff_loading = true;
        self.diff_files.clear();
        state.rpc.call(
            format!("diag:backup_diff:{backup_id}"),
            "backups:diff_backup",
            json!({ "backup_id": backup_id }),
        );
    }

    fn switch_tab(&mut self, next: DiagTab, state: &SharedAppState) {
        if self.active_tab == next {
            return;
        }
        let prev = self.active_tab;
        self.active_tab = next;
        if prev == DiagTab::Logs && next != DiagTab::Logs {
            self.tail_request_seq = self.tail_request_seq.wrapping_add(1);
            self.unsubscribe_live_log(state);
        }
        match next {
            DiagTab::Logs => {
                if self.log_sources.is_empty() {
                    self.request_log_sources(state);
                } else {
                    self.request_log_tail(state, self.selected_source.clone());
                }
            }
            DiagTab::Backups => {
                if !self.backups_loaded {
                    self.request_backups(state);
                }
            }
            DiagTab::Setup => {
                if !self.game_dir_initialized {
                    self.sync_game_dir_from_state(state);
                }
            }
        }
    }

    fn sync_game_dir_from_state(&mut self, state: &SharedAppState) {
        if let Some(dir) = state
            .preflight
            .as_ref()
            .and_then(|p| p.get("game_dir"))
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .or_else(|| {
                state
                    .bootstrap
                    .as_ref()
                    .and_then(|b| b.get("game_dir"))
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
            })
        {
            self.game_dir_draft = dir.to_string();
            self.game_dir_initialized = true;
        }
    }

    fn push_log_line(&mut self, line: String) {
        if self.log_lines.len() >= MAX_DIAG_LOG_LINES {
            self.log_lines.pop_front();
            self.log_severities.pop_front();
        }
        let sev = classify_log_line(&line);
        self.log_lines.push_back(line);
        self.log_severities.push_back(sev);
        self.log_generation = self.log_generation.wrapping_add(1);
    }

    fn clear_log_buffers(&mut self, shrink: bool) {
        self.log_lines.clear();
        self.log_severities.clear();
        self.cached_filtered_indices.clear();
        self.log_generation = self.log_generation.wrapping_add(1);
        self.cached_filter_gen = u64::MAX;
        if shrink {
            self.log_lines.shrink_to_fit();
            self.log_severities.shrink_to_fit();
            self.cached_filtered_indices.shrink_to_fit();
        }
    }

    fn refresh_filtered_cache(&mut self) {
        let search_low = self.log_search.trim().to_ascii_lowercase();
        if self.cached_filter_gen == self.log_generation
            && self.cached_filter_sev == self.severity_filter
            && self.cached_filter_query == search_low
        {
            return;
        }
        self.cached_filtered_indices.clear();
        for (i, (raw, &sev)) in self
            .log_lines
            .iter()
            .zip(self.log_severities.iter())
            .enumerate()
        {
            let sev_ok = match self.severity_filter {
                SeverityFilter::All => true,
                SeverityFilter::WarnAndErr => sev != LineSeverity::Info,
                SeverityFilter::ErrorsOnly => sev == LineSeverity::Error,
                SeverityFilter::Hitches => sev == LineSeverity::Hitch,
            };
            if !sev_ok {
                continue;
            }
            if search_low.is_empty()
                || ansi::strip_ansi_str(raw)
                    .to_ascii_lowercase()
                    .contains(&search_low)
            {
                self.cached_filtered_indices.push(i);
            }
        }
        self.cached_filter_query = search_low;
        self.cached_filter_sev = self.severity_filter;
        self.cached_filter_gen = self.log_generation;
    }

    fn render_logs_tab(&mut self, ui: &mut Ui, state: &mut SharedAppState) {
        self.refresh_filtered_cache();
        let filtered_count = self.cached_filtered_indices.len();

        widgets::surface_card(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                widgets::section_header(
                    ui,
                    "Live & Historical Log Inspector",
                    Some("ANSI colors rendered safely; bin\\vise.log embedded NUL bytes automatically sanitized; perf hitches highlighted."),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    widgets::pill_badge(
                        ui,
                        &format!("{} / {} lines", filtered_count, self.log_lines.len()),
                        BadgeTone::Neutral,
                    );
                    if self.nul_bytes_stripped > 0 {
                        widgets::pill_badge(
                            ui,
                            &format!("{} NULs stripped", self.nul_bytes_stripped),
                            BadgeTone::Teal,
                        );
                    }
                    if self.total_bytes > 0 {
                        widgets::pill_badge(
                            ui,
                            &format_bytes(self.total_bytes),
                            BadgeTone::Muted,
                        );
                    }
                });
            });

            ui.add_space(10.0);

            // Toolbar
            let mut next_source: Option<String> = None;
            ui.horizontal_wrapped(|ui| {
                let cur_label = self
                    .log_sources
                    .iter()
                    .find(|s| s.id == self.selected_source)
                    .map(|s| {
                        if s.size_bytes > 0 {
                            format!("{} ({})", s.label, format_bytes(s.size_bytes))
                        } else {
                            s.label.clone()
                        }
                    })
                    .unwrap_or_else(|| self.selected_source.clone());

                egui::ComboBox::from_id_salt("diag_log_source_combo")
                    .width(260.0)
                    .selected_text(cur_label)
                    .show_ui(ui, |ui| {
                        for src in &self.log_sources {
                            let lbl = if !src.exists {
                                format!("{} [absent]", src.label)
                            } else if src.size_bytes > 0 {
                                format!("{} ({})", src.label, format_bytes(src.size_bytes))
                            } else {
                                src.label.clone()
                            };
                            if ui
                                .selectable_label(self.selected_source == src.id, lbl)
                                .clicked()
                                && self.selected_source != src.id
                            {
                                next_source = Some(src.id.clone());
                            }
                        }
                    });

                ui.add(
                    egui::TextEdit::singleline(&mut self.log_search)
                        .hint_text("Filter log text...")
                        .desired_width(190.0),
                );

                egui::ComboBox::from_id_salt("diag_log_sev_combo")
                    .width(150.0)
                    .selected_text(self.severity_filter.label())
                    .show_ui(ui, |ui| {
                        for sev in [
                            SeverityFilter::All,
                            SeverityFilter::WarnAndErr,
                            SeverityFilter::ErrorsOnly,
                            SeverityFilter::Hitches,
                        ] {
                            ui.selectable_value(&mut self.severity_filter, sev, sev.label());
                        }
                    });

                ui.checkbox(&mut self.follow_tail, "Follow Tail");

                if widgets::danger_button(ui, "Jump Error").clicked() {
                    self.refresh_filtered_cache();
                    let err_rows: Vec<usize> = self
                        .cached_filtered_indices
                        .iter()
                        .enumerate()
                        .filter(|(_, idx)| {
                            self.log_severities
                                .get(**idx)
                                .copied()
                                .unwrap_or(LineSeverity::Info)
                                == LineSeverity::Error
                        })
                        .map(|(row, _)| row)
                        .collect();
                    if err_rows.is_empty() {
                        state.push_toast(
                            BadgeTone::Mint,
                            "No Errors Found",
                            format!("{} has no error lines in the current view.", self.selected_source),
                        );
                    } else {
                        let target = err_rows[self.error_cursor % err_rows.len()];
                        self.error_cursor = self.error_cursor.wrapping_add(1);
                        self.follow_tail = false;
                        self.pending_scroll_to_row = Some(target);
                    }
                }

                if widgets::secondary_button(ui, "Copy").clicked() {
                    self.refresh_filtered_cache();
                    let joined: String = self
                        .cached_filtered_indices
                        .iter()
                        .filter_map(|i| self.log_lines.get(*i))
                        .map(|l| ansi::strip_ansi_str(l))
                        .collect::<Vec<_>>()
                        .join("\n");
                    ui.ctx().copy_text(joined);
                    state.push_toast(
                        BadgeTone::Mint,
                        "Copied to Clipboard",
                        format!("{} log line(s) copied.", self.cached_filtered_indices.len()),
                    );
                }

                if widgets::secondary_button(ui, "Reveal").clicked() {
                    if let Some(src) = self.log_sources.iter().find(|s| s.id == self.selected_source)
                    {
                        state.rpc.call(
                            "diag:reveal_log",
                            "app:reveal_in_explorer",
                            json!({ "path": src.path }),
                        );
                    }
                }

                if widgets::ghost_button(ui, "Refresh").clicked() {
                    next_source = Some(self.selected_source.clone());
                }
            });

            if let Some(src) = next_source {
                self.request_log_tail(state, src);
            }

            ui.add_space(8.0);

            // Virtualized O(1) ANSI Log Viewport using show_rows
            let viewport_h = (ui.available_height() - 18.0).clamp(320.0, 620.0);
            Frame::new()
                .fill(theme::bg_input())
                .stroke(Stroke::new(1.0, theme::border_subtle()))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.set_min_height(viewport_h);

                    if self.log_loading {
                        widgets::loading_spinner_row(
                            ui,
                            &format!("Loading {}...", self.selected_source),
                        );
                        return;
                    }
                    self.refresh_filtered_cache();
                    if self.cached_filtered_indices.is_empty() {
                        ui.label(
                            RichText::new("No matching log entries.")
                                .font(theme::font_mono(12.0))
                                .color(theme::text_muted()),
                        );
                        return;
                    }

                    let row_height = 17.5;
                    let mut scroll = ScrollArea::both()
                        .id_salt(("diag_log_scroll", &self.selected_source))
                        .max_height(viewport_h)
                        .auto_shrink([false, false]);
                    if self.follow_tail && self.pending_scroll_to_row.is_none() {
                        scroll = scroll.stick_to_bottom(true);
                    }
                    if let Some(target_row) = self.pending_scroll_to_row.take() {
                        scroll = scroll.vertical_scroll_offset(
                            (target_row as f32 * row_height).max(0.0),
                        );
                    }

                    let filtered = &self.cached_filtered_indices;
                    let log_lines = &self.log_lines;
                    let log_sevs = &self.log_severities;
                    scroll.show_rows(ui, row_height, filtered.len(), |ui, row_range| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        for row_idx in row_range {
                            let line_idx = filtered[row_idx];
                            if let Some(raw) = log_lines.get(line_idx) {
                                let sev = log_sevs
                                    .get(line_idx)
                                    .copied()
                                    .unwrap_or(LineSeverity::Info);
                                let default_col = match sev {
                                    LineSeverity::Error => theme::accent_crimson(),
                                    LineSeverity::Warn | LineSeverity::Hitch => theme::accent_gold(),
                                    LineSeverity::Info => theme::text_secondary(),
                                };
                                let job = ansi::ansi_line_to_layout_job(raw, 11.8, default_col);
                                ui.add(egui::Label::new(job).extend());
                            }
                        }
                    });
                });
        });
    }

    fn render_backups_tab(&mut self, ui: &mut Ui, state: &mut SharedAppState) {
        let running = state.is_game_running();
        let avail_w = ui.available_width();
        let gap = 12.0;
        let left_w = ((avail_w - gap) * 0.45).max(320.0);
        let right_w = (avail_w - gap - left_w).max(340.0);

        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;

            // Left: Backup & Rollback Timeline
            ui.allocate_ui_with_layout(
                Vec2::new(left_w, 0.0),
                egui::Layout::top_down(egui::Align::LEFT),
                |ui| {
                    widgets::surface_card(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.horizontal(|ui| {
                            widgets::section_header(
                                ui,
                                "Backup & Rollback Vault",
                                Some(".launcher/backups, snapshots, baselines & legacy backups\\."),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if widgets::ghost_button(ui, "Refresh").clicked() {
                                        self.request_backups(state);
                                    }
                                },
                            );
                        });
                        ui.add_space(8.0);

                        // Create Manual Snapshot row
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut self.manual_reason)
                                    .hint_text("Checkpoint label...")
                                    .desired_width((ui.available_width() - 140.0).max(120.0)),
                            );
                            if ui
                                .add_enabled(
                                    !running,
                                    egui::Button::new(
                                        RichText::new("Create Snapshot")
                                            .font(theme::font_semibold(12.0))
                                            .color(BadgeTone::Teal.accent()),
                                    )
                                    .fill(BadgeTone::Teal.fill())
                                    .stroke(Stroke::new(1.0, BadgeTone::Teal.border()))
                                    .corner_radius(CornerRadius::same(7)),
                                )
                                .clicked()
                            {
                                let reason = if self.manual_reason.trim().is_empty() {
                                    "manual_checkpoint"
                                } else {
                                    self.manual_reason.trim()
                                };
                                state.rpc.call(
                                    "diag:create_backup",
                                    "backups:create_manual",
                                    json!({ "reason": reason }),
                                );
                            }
                        });

                        ui.add_space(10.0);

                        if self.backups_loading {
                            widgets::loading_spinner_row(ui, "Scanning backup manifests...");
                        } else if self.backups.is_empty() {
                            widgets::empty_state(
                                ui,
                                "No Backups Recorded Yet",
                                "Automatic timestamped backups are saved inside .launcher/backups/ before every config edit or mod install.",
                                None,
                            );
                        } else {
                            let mut select_id: Option<String> = None;
                            let mut delete_id: Option<String> = None;
                            let list_h = (ui.available_height() - 16.0).clamp(300.0, 540.0);

                            ScrollArea::vertical()
                                .id_salt("diag_backups_list_scroll")
                                .max_height(list_h)
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    for b in &self.backups {
                                        let is_sel = self.selected_backup_id.as_deref()
                                            == Some(b.id.as_str());
                                        let tone = match b.kind.as_str() {
                                            "legacy" => BadgeTone::Violet,
                                            "mod_snapshot" => BadgeTone::Pink,
                                            "baseline" => BadgeTone::Teal,
                                            "manual" => BadgeTone::Gold,
                                            _ => BadgeTone::Neutral,
                                        };
                                        let fill = if is_sel {
                                            theme::with_alpha(theme::accent_teal(), 26)
                                        } else {
                                            theme::bg_surface_2()
                                        };
                                        let border = if is_sel {
                                            theme::accent_teal()
                                        } else {
                                            theme::border_subtle()
                                        };

                                        let resp = Frame::new()
                                            .fill(fill)
                                            .stroke(Stroke::new(1.0, border))
                                            .corner_radius(CornerRadius::same(8))
                                            .inner_margin(Margin::symmetric(10, 8))
                                            .show(ui, |ui| {
                                                ui.set_min_width(ui.available_width());
                                                ui.horizontal(|ui| {
                                                    widgets::pill_badge(ui, &b.kind, tone);
                                                    if b.read_only {
                                                        widgets::pill_badge(
                                                            ui,
                                                            "Read-Only",
                                                            BadgeTone::Muted,
                                                        );
                                                    }
                                                    ui.with_layout(
                                                        egui::Layout::right_to_left(
                                                            egui::Align::Center,
                                                        ),
                                                        |ui| {
                                                            if !b.read_only
                                                                && !running
                                                                && widgets::ghost_button(
                                                                    ui, "Delete",
                                                                )
                                                                .clicked()
                                                            {
                                                                delete_id = Some(b.id.clone());
                                                            }
                                                            ui.label(
                                                                RichText::new(format!(
                                                                    "{} file(s)",
                                                                    b.files.len()
                                                                ))
                                                                .font(theme::font_mono(10.5))
                                                                .color(theme::text_muted()),
                                                            );
                                                        },
                                                    );
                                                });
                                                ui.add_space(3.0);
                                                ui.label(
                                                    RichText::new(&b.reason)
                                                        .font(theme::font_semibold(12.5))
                                                        .color(theme::text_primary()),
                                                );
                                                ui.label(
                                                    RichText::new(format!(
                                                        "{} · {}",
                                                        short_utc(&b.created_at_utc),
                                                        b.id
                                                    ))
                                                    .font(theme::font_mono(10.5))
                                                    .color(theme::text_muted()),
                                                );
                                            })
                                            .response;

                                        let click = ui.interact(
                                            resp.rect,
                                            ui.scope_id().with(("bk_row", &b.id)),
                                            Sense::click(),
                                        );
                                        if click.hovered() {
                                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                            if !is_sel {
                                                ui.painter().rect_stroke(
                                                    resp.rect,
                                                    CornerRadius::same(8),
                                                    Stroke::new(1.0, theme::border_pink_glow()),
                                                    StrokeKind::Inside,
                                                );
                                            }
                                        }
                                        if click.clicked() {
                                            select_id = Some(b.id.clone());
                                        }
                                        ui.add_space(6.0);
                                    }
                                });

                            if let Some(id) = select_id {
                                self.request_backup_diff(state, id);
                            }
                            if let Some(id) = delete_id {
                                state.rpc.call(
                                    "diag:delete_backup",
                                    "backups:delete_backup",
                                    json!({ "backup_id": id }),
                                );
                            }
                        }
                    });
                },
            );

            // Right: Diff Preview & Atomic Restore
            ui.allocate_ui_with_layout(
                Vec2::new(right_w, 0.0),
                egui::Layout::top_down(egui::Align::LEFT),
                |ui| {
                    widgets::surface_card(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        let sel_id = self.selected_backup_id.clone();

                        ui.horizontal(|ui| {
                            let title = match &sel_id {
                                Some(id) => format!("Diff Preview — {id}"),
                                None => "Diff Preview & Atomic Restore".to_string(),
                            };
                            widgets::section_header(
                                ui,
                                &title,
                                Some("A pre-restore safety snapshot is created automatically before writing."),
                            );
                            if let Some(ref id) = sel_id {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let confirming =
                                            self.confirm_restore_id.as_deref() == Some(id.as_str());
                                        if confirming {
                                            if ui
                                                .add_enabled(
                                                    !running,
                                                    egui::Button::new(
                                                        RichText::new("Confirm Atomic Restore")
                                                            .font(theme::font_semibold(12.0))
                                                            .color(BadgeTone::Gold.accent()),
                                                    )
                                                    .fill(BadgeTone::Gold.fill())
                                                    .stroke(Stroke::new(1.0, BadgeTone::Gold.border()))
                                                    .corner_radius(CornerRadius::same(7)),
                                                )
                                                .clicked()
                                            {
                                                self.confirm_restore_id = None;
                                                state.rpc.call(
                                                    "diag:restore_backup",
                                                    "backups:restore_backup",
                                                    json!({ "backup_id": id }),
                                                );
                                            }
                                            if widgets::ghost_button(ui, "Cancel").clicked() {
                                                self.confirm_restore_id = None;
                                            }
                                        } else if ui
                                            .add_enabled(
                                                !running,
                                                egui::Button::new(
                                                    RichText::new("Restore Snapshot")
                                                        .font(theme::font_semibold(12.0))
                                                        .color(BadgeTone::Gold.accent()),
                                                )
                                                .fill(BadgeTone::Gold.fill())
                                                .stroke(Stroke::new(1.0, BadgeTone::Gold.border()))
                                                .corner_radius(CornerRadius::same(7)),
                                            )
                                            .clicked()
                                        {
                                            self.confirm_restore_id = Some(id.clone());
                                        }
                                    },
                                );
                            }
                        });

                        ui.add_space(10.0);

                        if self.diff_loading {
                            widgets::loading_spinner_row(ui, "Computing line-by-line diff...");
                        } else if sel_id.is_none() {
                            widgets::empty_state(
                                ui,
                                "Select a Backup Snapshot",
                                "Pick any snapshot on the left (including legacy backups\\truekeys.ini.before-w4.bak) to inspect exact changes before restoring.",
                                None,
                            );
                        } else if self.diff_files.is_empty() {
                            widgets::empty_state(
                                ui,
                                "No Files in Snapshot",
                                "This manifest recorded zero files.",
                                None,
                            );
                        } else {
                            let diff_h = (ui.available_height() - 16.0).clamp(320.0, 560.0);
                            ScrollArea::vertical()
                                .id_salt("diag_backup_diff_scroll")
                                .max_height(diff_h)
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    for df in &self.diff_files {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(&df.rel_path)
                                                    .font(theme::font_mono(12.0))
                                                    .color(theme::text_primary()),
                                            );
                                            if df.identical {
                                                widgets::pill_badge(
                                                    ui,
                                                    "Identical to Disk",
                                                    BadgeTone::Mint,
                                                );
                                            } else {
                                                widgets::pill_badge(
                                                    ui,
                                                    &format!("{} diff line(s)", df.lines.len()),
                                                    BadgeTone::Gold,
                                                );
                                            }
                                        });
                                        ui.label(
                                            RichText::new(format!(
                                                "Backup SHA: {}  |  Live SHA: {}",
                                                short_sha(&df.backup_sha256),
                                                short_sha(&df.live_sha256)
                                            ))
                                            .font(theme::font_mono(10.0))
                                            .color(theme::text_muted()),
                                        );
                                        if !df.identical && !df.lines.is_empty() {
                                            ui.add_space(4.0);
                                            Frame::new()
                                                .fill(theme::bg_input())
                                                .stroke(Stroke::new(1.0, theme::border_subtle()))
                                                .corner_radius(CornerRadius::same(7))
                                                .inner_margin(Margin::same(8))
                                                .show(ui, |ui| {
                                                    ui.set_min_width(ui.available_width());
                                                    for line in df.lines.iter().take(250) {
                                                        let col = if line.starts_with('+') {
                                                            theme::accent_mint()
                                                        } else if line.starts_with('-') {
                                                            theme::accent_crimson()
                                                        } else {
                                                            theme::text_secondary()
                                                        };
                                                        ui.label(
                                                            RichText::new(line)
                                                                .font(theme::font_mono(11.2))
                                                                .color(col),
                                                        );
                                                    }
                                                });
                                        }
                                        ui.add_space(10.0);
                                    }
                                });
                        }
                    });
                },
            );
        });
    }

    fn render_setup_tab(&mut self, ui: &mut Ui, state: &mut SharedAppState) {
        if !self.game_dir_initialized {
            self.sync_game_dir_from_state(state);
        }

        let pf = state.preflight.as_ref();
        let running = state.is_game_running();
        let avail_w = ui.available_width();
        let gap = 12.0;
        let left_w = ((avail_w - gap) * 0.57).max(360.0);
        let right_w = (avail_w - gap - left_w).max(280.0);

        let game_dir_ok = pf_bool(pf, "game_dir_ok", false);
        let made_ok = pf_bool(pf, "made_ok", false);
        let made_ver = pf.and_then(|p| p.get("made_version")).and_then(|v| v.as_u64());
        let expected_rel = pf
            .and_then(|p| p.get("expected_release"))
            .and_then(|v| v.as_u64())
            .unwrap_or(6);
        let larp_exists = pf_bool(pf, "larp_exists", false);
        let render_pack_exists = pf_bool(pf, "render_pack_exists", false);
        let render_pack_summary = pf_str(pf, "render_pack_summary");
        let vc_ok = pf_bool(pf, "vc_runtime_ok", true);
        let d3d_ok = pf_bool(pf, "direct3d_ok", false);
        let nv_ok = pf_bool(pf, "nvidia_ok", false);
        let dlssnr = pf
            .and_then(|p| p.pointer("/dlss_dlls/dlssnr"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let latewarp = pf
            .and_then(|p| p.pointer("/dlss_dlls/latewarp"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let vise_fg_conflict = pf_bool(pf, "vise_fg_conflict", false);
        let pipelines_bytes = pf
            .and_then(|p| p.get("pipelines_cache_bytes"))
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        let dstorage_bytes = pf
            .and_then(|p| p.get("dstorage_cache_bytes"))
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        let lost_with = pf
            .and_then(|p| p.get("lost_with"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        let markers: Vec<(String, String, String)> = pf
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
                        let path = m
                            .get("path")
                            .and_then(|v| v.as_str())
                            .unwrap_or("%TEMP%")
                            .to_string();
                        Some((id, name, path))
                    })
                    .collect()
            })
            .unwrap_or_default();

        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;

            // Left: Game Directory & Port Integrity
            ui.allocate_ui_with_layout(
                Vec2::new(left_w, 0.0),
                egui::Layout::top_down(egui::Align::LEFT),
                |ui| {
                    widgets::surface_card(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.horizontal(|ui| {
                            widgets::section_header(
                                ui,
                                "Game Directory & Port Integrity",
                                Some("The launcher NEVER creates, edits, or deletes files inside your game folder."),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if widgets::gradient_cta_button(
                                        ui,
                                        "Setup / Repair Wizard",
                                        None,
                                        Vec2::new(168.0, 32.0),
                                        !running,
                                    )
                                    .clicked()
                                    {
                                        state.open_setup_wizard();
                                    }
                                },
                            );
                        });
                        ui.add_space(10.0);

                        // game-dir.txt editor
                        ui.label(
                            RichText::new("Xbox Series Game Folder (game-dir.txt — Read-Only)")
                                .font(theme::font_semibold(12.0))
                                .color(theme::text_secondary()),
                        );
                        ui.add_space(3.0);
                        ui.horizontal(|ui| {
                            let input_w = (ui.available_width() - 196.0).max(160.0);
                            ui.add_enabled(
                                !running,
                                egui::TextEdit::singleline(&mut self.game_dir_draft)
                                    .hint_text("H:\\Grand Theft Auto VI\\game")
                                    .font(theme::font_mono(12.0))
                                    .desired_width(input_w),
                            );
                            if ui
                                .add_enabled(
                                    !running,
                                    egui::Button::new("Browse...").corner_radius(CornerRadius::same(7)),
                                )
                                .clicked()
                            {
                                state.rpc.call(
                                    "diag:pick_game_dir",
                                    "app:pick_folder",
                                    json!({
                                        "title": "Select GTA VI Game Folder (containing game_scarlett_master.exe)",
                                        "directory": self.game_dir_draft,
                                    }),
                                );
                            }
                            let can_save = !running && !self.game_dir_draft.trim().is_empty();
                            if ui
                                .add_enabled(
                                    can_save,
                                    egui::Button::new(
                                        RichText::new("Validate & Save")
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
                                    "diag:set_game_dir",
                                    "launch:set_game_dir",
                                    json!({ "path": self.game_dir_draft.trim() }),
                                );
                            }
                        });

                        ui.add_space(12.0);

                        let rows: Vec<(&str, String, BadgeTone, &str)> = vec![
                            (
                                "Game Copy (game-dir.txt)",
                                if game_dir_ok {
                                    "game_scarlett_master.exe + shaders.rpf verified".into()
                                } else {
                                    "Missing game_scarlett_master.exe or shaders.rpf".into()
                                },
                                if game_dir_ok { BadgeTone::Mint } else { BadgeTone::Crimson },
                                if game_dir_ok { "Healthy" } else { "Missing" },
                            ),
                            (
                                "Port Release (bin\\made.txt)",
                                if made_ok {
                                    format!("Matches PLAY.cmd RELEASE={expected_rel}")
                                } else {
                                    format!(
                                        "Got {} (expected {expected_rel})",
                                        made_ver
                                            .map(|v| v.to_string())
                                            .unwrap_or_else(|| "none".into())
                                    )
                                },
                                if made_ok { BadgeTone::Mint } else { BadgeTone::Gold },
                                if made_ok { "Healthy" } else { "Attention" },
                            ),
                            (
                                "PC Program (bin\\larp.exe)",
                                if larp_exists {
                                    "Present".into()
                                } else {
                                    "Not generated yet".into()
                                },
                                if larp_exists { BadgeTone::Mint } else { BadgeTone::Gold },
                                if larp_exists { "Healthy" } else { "Needed" },
                            ),
                            (
                                "Shader Pack (bin\\render.pack)",
                                if render_pack_exists {
                                    if render_pack_summary.is_empty() {
                                        "Present".into()
                                    } else {
                                        render_pack_summary
                                    }
                                } else {
                                    "Not compiled yet".into()
                                },
                                if render_pack_exists {
                                    BadgeTone::Mint
                                } else {
                                    BadgeTone::Gold
                                },
                                if render_pack_exists { "Healthy" } else { "Needed" },
                            ),
                            (
                                "Visual C++ 2015-2022 x64",
                                if vc_ok {
                                    "vcruntime140 / msvcp140 present in System32".into()
                                } else {
                                    "Missing Microsoft Visual C++ Redistributable".into()
                                },
                                if vc_ok { BadgeTone::Mint } else { BadgeTone::Crimson },
                                if vc_ok { "Healthy" } else { "Missing" },
                            ),
                            (
                                "Direct3D 12 Agility SDK 1.621.0",
                                if d3d_ok {
                                    "Exact SHA-256 match on bin\\D3D12\\D3D12Core.dll".into()
                                } else {
                                    "Missing or checksum mismatch".into()
                                },
                                if d3d_ok { BadgeTone::Mint } else { BadgeTone::Crimson },
                                if d3d_ok { "Healthy" } else { "Missing" },
                            ),
                            (
                                "NVIDIA DLSS / RR / Streamline",
                                if nv_ok {
                                    format!(
                                        "Core DLLs OK{}{}",
                                        if dlssnr { " · DLSS 5 NR" } else { "" },
                                        if latewarp { " · LateWarp" } else { "" }
                                    )
                                } else {
                                    "Not installed (RTX optional)".into()
                                },
                                if nv_ok { BadgeTone::Mint } else { BadgeTone::Neutral },
                                if nv_ok { "Healthy" } else { "Optional" },
                            ),
                            (
                                "VISE Frame Gen Compat (bin\\vise.ini)",
                                if vise_fg_conflict {
                                    "frame_gen_compat = off conflicts with DLSS FG".into()
                                } else {
                                    "Compatible (safe)".into()
                                },
                                if vise_fg_conflict {
                                    BadgeTone::Gold
                                } else {
                                    BadgeTone::Mint
                                },
                                if vise_fg_conflict { "Conflict" } else { "Healthy" },
                            ),
                        ];

                        for (name, detail, tone, status_txt) in rows {
                            Frame::new()
                                .fill(theme::bg_surface_2())
                                .stroke(Stroke::new(1.0, theme::border_subtle()))
                                .corner_radius(CornerRadius::same(7))
                                .inner_margin(Margin::symmetric(10, 7))
                                .show(ui, |ui| {
                                    ui.set_min_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        ui.vertical(|ui| {
                                            ui.spacing_mut().item_spacing.y = 1.0;
                                            ui.label(
                                                RichText::new(name)
                                                    .font(theme::font_semibold(12.2))
                                                    .color(theme::text_primary()),
                                            );
                                            ui.label(
                                                RichText::new(detail)
                                                    .font(theme::font_mono(10.8))
                                                    .color(theme::text_muted()),
                                            );
                                        });
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                widgets::pill_badge(ui, status_txt, tone);
                                            },
                                        );
                                    });
                                });
                            ui.add_space(4.0);
                        }

                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            if ui
                                .add_enabled(
                                    !running,
                                    egui::Button::new("Run PLAY.cmd setup in Terminal")
                                        .corner_radius(CornerRadius::same(7)),
                                )
                                .clicked()
                            {
                                state.rpc.call(
                                    "diag:open_play_cmd",
                                    "launch:open_play_cmd_setup",
                                    json!({}),
                                );
                            }
                        });
                    });
                },
            );

            // Right: Recovery Markers & Cache Breakdown
            ui.allocate_ui_with_layout(
                Vec2::new(right_w, 0.0),
                egui::Layout::top_down(egui::Align::LEFT),
                |ui| {
                    widgets::surface_card(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        widgets::section_header(
                            ui,
                            "Recovery Markers & Cache",
                            Some("Clear stale NVIDIA NGX crash markers and inspect shared caches."),
                        );
                        ui.add_space(10.0);

                        if !markers.is_empty() {
                            for (id, name, path) in &markers {
                                if widgets::callout_banner(
                                    ui,
                                    BadgeTone::Gold,
                                    &format!("Stale Marker: {name}"),
                                    &format!(
                                        "{path} — clearing re-enables DLSS 5 NR / Reflex 2 Frame Warp on next boot."
                                    ),
                                    if running { None } else { Some("Clear Marker") },
                                ) {
                                    state.rpc.call(
                                        "global:clear_marker",
                                        "launch:clear_crash_marker",
                                        json!({ "id": id }),
                                    );
                                }
                                ui.add_space(6.0);
                            }
                        } else {
                            widgets::callout_banner(
                                ui,
                                BadgeTone::Teal,
                                "NGX Crash Markers Clean",
                                "No stale %TEMP%\\hustler_*_ngxf*.marker files found.",
                                None,
                            );
                            ui.add_space(6.0);
                        }

                        if let Some(ref lw) = lost_with {
                            widgets::callout_banner(
                                ui,
                                BadgeTone::Gold,
                                "Previous Crash Auto-Reset (lost-with.txt)",
                                &format!("Hustler will reset `{lw}` to default on next launch."),
                                None,
                            );
                            ui.add_space(6.0);
                        }

                        if vise_fg_conflict {
                            if widgets::callout_banner(
                                ui,
                                BadgeTone::Coral,
                                "VISE Frame Gen Conflict",
                                "bin\\vise.ini has frame_gen_compat = off while DLSS FG is enabled.",
                                if running { None } else { Some("Set safe") },
                            ) {
                                state.rpc.call(
                                    "global:fix_vise_fg",
                                    "launch:fix_vise_fg_compat",
                                    json!({}),
                                );
                            }
                            ui.add_space(6.0);
                        }

                        // Cache cards
                        render_cache_row(
                            ui,
                            "Pipeline State Cache (cache\\pipelines\\pc)",
                            "Shared across Series X and S to avoid in-game shader stutter.",
                            pipelines_bytes,
                        );
                        ui.add_space(6.0);
                        render_cache_row(
                            ui,
                            "DirectStorage Cache (cache\\dstorage)",
                            "Controlled by LARP_DSTORAGE_CACHE_GB (baseline 200 GB).",
                            dstorage_bytes,
                        );

                        ui.add_space(12.0);
                        ui.horizontal_wrapped(|ui| {
                            if widgets::accent_button(
                                ui,
                                "Rebuild Shaders & PSO Cache",
                                BadgeTone::Pink,
                            )
                            .on_hover_text(
                                "Open Shader Rebuild Studio (Incremental / Clean Full / Clear PSO Pipeline Cache)",
                            )
                            .clicked()
                            {
                                state.open_shader_rebuild();
                            }
                            if widgets::accent_button(
                                ui,
                                "Export Diagnostics Bundle (.zip)",
                                BadgeTone::Teal,
                            )
                            .clicked()
                            {
                                state.rpc.call(
                                    "diag:export_bundle",
                                    "logs:export_diag_bundle",
                                    json!({}),
                                );
                            }
                            if widgets::secondary_button(ui, "Open Logs Folder").clicked() {
                                let logs_dir =
                                    state.app_ctx.paths.logs_dir().display().to_string();
                                state.rpc.call(
                                    "diag:open_logs_dir",
                                    "app:reveal_in_explorer",
                                    json!({ "path": logs_dir }),
                                );
                            }
                        });
                    });
                },
            );
        });
    }
}

impl LauncherView for DiagnosticsView {
    fn on_enter(&mut self, state: &mut SharedAppState) {
        self.is_mounted = true;
        if let Some(sub) = state.take_requested_subtab(Route::Diagnostics) {
            self.active_tab = match sub.as_str() {
                "backups" => DiagTab::Backups,
                "setup" => DiagTab::Setup,
                _ => DiagTab::Logs,
            };
        }
        if !self.screenshot_state_applied {
            if let Some(mode) = state.screenshot_state.clone() {
                self.screenshot_state_applied = true;
                if mode == "shader_rebuild" {
                    self.active_tab = DiagTab::Setup;
                    state.open_shader_rebuild();
                }
            }
        }
        self.sync_game_dir_from_state(state);

        match self.active_tab {
            DiagTab::Logs => {
                self.request_log_sources(state);
            }
            DiagTab::Backups => {
                self.unsubscribe_live_log(state);
                self.request_backups(state);
            }
            DiagTab::Setup => {
                self.unsubscribe_live_log(state);
                state.refresh_global_state();
                state.view_ready_for_screenshot = true;
            }
        }
    }

    fn on_leave(&mut self, state: &mut SharedAppState) {
        self.is_mounted = false;
        self.tail_request_seq = self.tail_request_seq.wrapping_add(1);
        self.unsubscribe_live_log(state);
        self.clear_log_buffers(true);
        self.diff_files.clear();
        self.diff_files.shrink_to_fit();
        self.backups.clear();
        self.backups.shrink_to_fit();
        self.backups_loaded = false;
    }

    fn on_event(&mut self, event: &str, payload: &Value, state: &mut SharedAppState) {
        // Ensure live tail unsubscribes promptly when user navigates away from Diagnostics!
        if self.is_mounted && state.active_route != Route::Diagnostics {
            self.on_leave(state);
            return;
        }
        if event != "log_chunk"
            || state.active_route != Route::Diagnostics
            || self.active_tab != DiagTab::Logs
        {
            return;
        }
        let src = payload.get("source").and_then(|v| v.as_str()).unwrap_or("");
        if !src.eq_ignore_ascii_case(&self.selected_source) {
            return;
        }
        if let Some(arr) = payload.get("lines").and_then(|v| v.as_array()) {
            for item in arr {
                if let Some(s) = item.as_str() {
                    self.push_log_line(s.to_string());
                }
            }
        }
    }

    fn on_rpc_response(&mut self, msg: &RpcResponseMsg, state: &mut SharedAppState) -> bool {
        // Also enforce cleanup if user left Diagnostics before an async response returned.
        if self.is_mounted && state.active_route != Route::Diagnostics {
            self.is_mounted = false;
            self.tail_request_seq = self.tail_request_seq.wrapping_add(1);
            self.unsubscribe_live_log(state);
        }

        if msg.tag == "diag:log_sources" {
            if let Ok(Value::Array(arr)) = &msg.result {
                self.log_sources = arr
                    .iter()
                    .filter_map(|v| {
                        Some(LogSourceItem {
                            id: v.get("id")?.as_str()?.to_string(),
                            label: v.get("label")?.as_str()?.to_string(),
                            path: v.get("path")?.as_str()?.to_string(),
                            exists: v.get("exists").and_then(|e| e.as_bool()).unwrap_or(false),
                            size_bytes: v.get("size_bytes").and_then(|s| s.as_u64()).unwrap_or(0),
                        })
                    })
                    .collect();
                if !self.log_sources.is_empty()
                    && !self
                        .log_sources
                        .iter()
                        .any(|s| s.id == self.selected_source)
                {
                    self.selected_source = self.log_sources[0].id.clone();
                }
            }
            if state.active_route == Route::Diagnostics && self.active_tab == DiagTab::Logs {
                self.request_log_tail(state, self.selected_source.clone());
            } else {
                state.view_ready_for_screenshot = true;
            }
            return true;
        }

        if let Some(seq_str) = msg.tag.strip_prefix("diag:log_tail:") {
            let seq = seq_str.parse::<u64>().unwrap_or(0);
            if seq != self.tail_request_seq {
                return true;
            }
            self.log_loading = false;
            match &msg.result {
                Ok(val) => {
                    self.clear_log_buffers(false);
                    if let Some(arr) = val.get("lines").and_then(|v| v.as_array()) {
                        for item in arr {
                            if let Some(s) = item.as_str() {
                                self.push_log_line(s.to_string());
                            }
                        }
                    }
                    self.nul_bytes_stripped = val
                        .get("nul_bytes_stripped")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0);
                    self.total_bytes = val
                        .get("total_bytes")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0);

                    if state.active_route == Route::Diagnostics && self.active_tab == DiagTab::Logs {
                        if self.subscribed_source.as_deref() != Some(self.selected_source.as_str()) {
                            self.unsubscribe_live_log(state);
                            self.subscribed_source = Some(self.selected_source.clone());
                            state.rpc.call(
                                "diag:sub_live",
                                "logs:subscribe_live",
                                json!({ "source": self.selected_source }),
                            );
                        }
                    }
                }
                Err(err) => {
                    self.clear_log_buffers(false);
                    self.push_log_line(format!(
                        "ERROR: Could not read {}: {}",
                        self.selected_source, err.message
                    ));
                }
            }
            state.view_ready_for_screenshot = true;
            return true;
        }

        if msg.tag == "diag:backups_list" {
            self.backups_loading = false;
            match &msg.result {
                Ok(val) => {
                    self.backups = val
                        .get("backups")
                        .and_then(|v| serde_json::from_value::<Vec<BackupManifest>>(v.clone()).ok())
                        .unwrap_or_default();
                    if let Some(ref sel) = self.selected_backup_id {
                        if !self.backups.iter().any(|b| &b.id == sel) {
                            self.selected_backup_id = None;
                            self.diff_files.clear();
                        }
                    }
                }
                Err(err) => {
                    state.push_toast(BadgeTone::Crimson, "Backup List Error", &err.message);
                }
            }
            state.view_ready_for_screenshot = true;
            return true;
        }

        if msg.tag.starts_with("diag:backup_diff:") {
            self.diff_loading = false;
            match &msg.result {
                Ok(val) => {
                    self.diff_files = val
                        .get("diffs")
                        .and_then(|v| v.as_array())
                        .map(|arr| {
                            arr.iter()
                                .map(|d| BackupDiffFile {
                                    rel_path: d
                                        .get("rel_path")
                                        .and_then(|v| v.as_str())
                                        .unwrap_or("")
                                        .to_string(),
                                    identical: d
                                        .get("identical")
                                        .and_then(|v| v.as_bool())
                                        .unwrap_or(true),
                                    backup_sha256: d
                                        .get("backup_sha256")
                                        .and_then(|v| v.as_str())
                                        .unwrap_or("")
                                        .to_string(),
                                    live_sha256: d
                                        .get("live_sha256")
                                        .and_then(|v| v.as_str())
                                        .unwrap_or("")
                                        .to_string(),
                                    lines: d
                                        .get("lines")
                                        .and_then(|v| v.as_array())
                                        .map(|la| {
                                            la.iter()
                                                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                                                .collect()
                                        })
                                        .unwrap_or_default(),
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                }
                Err(err) => {
                    state.push_toast(BadgeTone::Crimson, "Diff Error", &err.message);
                }
            }
            return true;
        }

        if msg.tag == "diag:create_backup" {
            match &msg.result {
                Ok(_) => {
                    state.push_toast(
                        BadgeTone::Mint,
                        "Manual Snapshot Created",
                        "Current configs saved to .launcher\\backups\\.",
                    );
                    self.request_backups(state);
                }
                Err(err) => {
                    state.push_toast(BadgeTone::Crimson, "Snapshot Failed", &err.message);
                }
            }
            return true;
        }

        if msg.tag == "diag:restore_backup" {
            match &msg.result {
                Ok(val) => {
                    let count = val
                        .get("restored")
                        .and_then(|v| v.as_array())
                        .map(|a| a.len())
                        .unwrap_or(0);
                    state.push_toast(
                        BadgeTone::Mint,
                        "Backup Restored",
                        format!("Atomically restored {count} file(s) with pre-restore safety snapshot."),
                    );
                    self.request_backups(state);
                    state.refresh_global_state();
                    if let Some(id) = self.selected_backup_id.clone() {
                        self.request_backup_diff(state, id);
                    }
                }
                Err(err) => {
                    state.push_toast(BadgeTone::Crimson, "Restore Failed", &err.message);
                }
            }
            return true;
        }

        if msg.tag == "diag:delete_backup" {
            match &msg.result {
                Ok(_) => {
                    state.push_toast(BadgeTone::Teal, "Backup Deleted", "Removed backup folder.");
                    self.request_backups(state);
                }
                Err(err) => {
                    state.push_toast(BadgeTone::Crimson, "Delete Failed", &err.message);
                }
            }
            return true;
        }

        if msg.tag == "diag:pick_game_dir" {
            if let Ok(val) = &msg.result {
                if let Some(p) = val.get("path").and_then(|v| v.as_str()) {
                    self.game_dir_draft = p.to_string();
                    self.game_dir_initialized = true;
                }
            }
            return true;
        }

        if msg.tag == "diag:set_game_dir" {
            match &msg.result {
                Ok(_) => {
                    state.push_toast(
                        BadgeTone::Mint,
                        "game-dir.txt Updated",
                        "Validated game_scarlett_master.exe and shaders.rpf.",
                    );
                    state.refresh_global_state();
                }
                Err(err) => {
                    state.push_toast(BadgeTone::Crimson, "Invalid Game Folder", &err.message);
                }
            }
            return true;
        }

        if msg.tag == "diag:export_bundle" {
            match &msg.result {
                Ok(val) => {
                    let path = val
                        .get("path")
                        .and_then(|v| v.as_str())
                        .unwrap_or(".launcher\\diag-bundle.zip");
                    state.push_toast(
                        BadgeTone::Mint,
                        "Diagnostics Bundle Exported",
                        path.to_string(),
                    );
                }
                Err(err) => {
                    state.push_toast(BadgeTone::Crimson, "Export Failed", &err.message);
                }
            }
            return true;
        }

        if msg.tag == "diag:sub_live"
            || msg.tag == "diag:unsub_live"
            || msg.tag == "diag:reveal_log"
            || msg.tag == "diag:open_logs_dir"
            || msg.tag == "diag:open_play_cmd"
        {
            if let Err(err) = &msg.result {
                if msg.tag != "diag:sub_live" && msg.tag != "diag:unsub_live" {
                    state.push_toast(BadgeTone::Crimson, "Action Failed", &err.message);
                }
            }
            return true;
        }

        false
    }

    fn ui(&mut self, ui: &mut Ui, state: &mut SharedAppState) {
        if let Some(sub) = state.take_requested_subtab(Route::Diagnostics) {
            let next = match sub.as_str() {
                "backups" => DiagTab::Backups,
                "setup" => DiagTab::Setup,
                _ => DiagTab::Logs,
            };
            self.switch_tab(next, state);
        }

        // Top View Header + Sub-Tab Strip
        ui.horizontal(|ui| {
            widgets::section_header(
                ui,
                "Diagnostics, Backups & Setup",
                Some("Inspect sanitized live logs, preview & restore atomic snapshots, and repair port runtimes."),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if widgets::secondary_button(ui, "Refresh Preflight").clicked() {
                    state.refresh_global_state();
                    state.push_toast(BadgeTone::Teal, "Preflight Refreshed", "");
                }
            });
        });

        ui.add_space(10.0);

        let mut next_tab = self.active_tab;
        if widgets::segmented_control(
            ui,
            &mut next_tab,
            &[
                (DiagTab::Logs, "Log Inspector"),
                (DiagTab::Backups, "Backups & Rollback"),
                (DiagTab::Setup, "Setup, Repair & Cache"),
            ],
            true,
        ) {
            self.switch_tab(next_tab, state);
        }

        ui.add_space(12.0);

        ScrollArea::vertical()
            .id_salt(("diag_tab_scroll", self.active_tab as u8))
            .auto_shrink([false, false])
            .show(ui, |ui| match self.active_tab {
                DiagTab::Logs => self.render_logs_tab(ui, state),
                DiagTab::Backups => self.render_backups_tab(ui, state),
                DiagTab::Setup => self.render_setup_tab(ui, state),
            });
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LineSeverity {
    Info,
    Warn,
    Hitch,
    Error,
}

fn classify_log_line(raw: &str) -> LineSeverity {
    let plain = ansi::strip_ansi_str(raw);
    let low = plain.to_ascii_lowercase();
    if low.contains("error")
        || low.contains("fatal")
        || low.contains("panic")
        || low.contains("exception")
        || low.contains("crash")
        || low.contains("failed")
        || (low.contains("problems ") && !low.contains("problems 0"))
    {
        return LineSeverity::Error;
    }
    if low.contains("ms")
        && (low.contains("hitch")
            || low.contains("slow")
            || low.contains("took")
            || low.contains("vise-luau")
            || low.contains("mandy-love"))
    {
        return LineSeverity::Hitch;
    }
    if low.contains("warn")
        || low.contains("standby")
        || low.contains("unreadable")
        || low.contains("missing")
        || low.contains("blocked")
        || low.contains("disabled")
    {
        return LineSeverity::Warn;
    }
    LineSeverity::Info
}

fn render_cache_row(ui: &mut Ui, title: &str, desc: &str, bytes: u64) {
    Frame::new()
        .fill(theme::bg_surface_2())
        .stroke(Stroke::new(1.0, theme::border_subtle()))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(title)
                            .font(theme::font_semibold(12.2))
                            .color(theme::text_primary()),
                    );
                    ui.label(
                        RichText::new(desc)
                            .font(theme::font_body(11.0))
                            .color(theme::text_muted()),
                    );
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let size_txt = if bytes > 0 {
                        format_bytes(bytes)
                    } else {
                        "0 B".to_string()
                    };
                    widgets::pill_badge(ui, &size_txt, BadgeTone::Neutral);
                });
            });
        });
}

fn pf_bool(pf: Option<&Value>, key: &str, default: bool) -> bool {
    pf.and_then(|p| p.get(key))
        .and_then(|v| v.as_bool())
        .unwrap_or(default)
}

fn pf_str(pf: Option<&Value>, key: &str) -> String {
    pf.and_then(|p| p.get(key))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string()
}

fn short_utc(iso: &str) -> String {
    iso.replace('T', " ")
        .trim_end_matches('Z')
        .chars()
        .take(19)
        .collect()
}

fn short_sha(sha: &str) -> &str {
    if sha.len() > 12 {
        &sha[..12]
    } else if sha.is_empty() {
        "none"
    } else {
        sha
    }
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
