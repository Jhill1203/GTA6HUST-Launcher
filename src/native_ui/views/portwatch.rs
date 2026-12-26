use crate::core::prefs::{PORTWATCH_INTERVALS, portwatch_interval_label};
use crate::native_ui::bridge::RpcResponseMsg;
use crate::native_ui::state::{Route, SharedAppState};
use crate::native_ui::theme;
use crate::native_ui::views::LauncherView;
use crate::native_ui::widgets::{self, BadgeTone};
use crate::services::portwatch::{
    PORTWATCH_BASE_URL, PORTWATCH_GITHUB_URL, PortWatchBuild, PortWatchNewsItem,
    PortWatchSnapshot, PortWatchStatePayload, TrackedDiffEntry,
};
use chrono::{DateTime, Utc};
use egui::{
    Align, Align2, Color32, ComboBox, CornerRadius, Frame, Layout, Margin, Pos2, Rect, RichText,
    ScrollArea, Stroke, StrokeKind, TextEdit, Ui, Vec2, Window,
};
use serde_json::{Value, json};
use std::collections::HashSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum PortWatchTab {
    #[default]
    Leaderboard,
    Updates,
    News,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum BuildFilter {
    #[default]
    Ranked,
    InstalledLocally,
    Playable,
    AwaitingVerification,
    All,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum HardwareFilter {
    #[default]
    All,
    Nvidia,
    Amd,
    Intel,
    Windows,
    Linux,
}

impl HardwareFilter {
    fn label(self) -> &'static str {
        match self {
            HardwareFilter::All => "All HW",
            HardwareFilter::Nvidia => "NVIDIA",
            HardwareFilter::Amd => "AMD",
            HardwareFilter::Intel => "Intel",
            HardwareFilter::Windows => "Windows",
            HardwareFilter::Linux => "Linux",
        }
    }

    fn matches(self, b: &PortWatchBuild) -> bool {
        match self {
            HardwareFilter::All => true,
            HardwareFilter::Nvidia => b.gpus.iter().any(|g| g.eq_ignore_ascii_case("nvidia")),
            HardwareFilter::Amd => b.gpus.iter().any(|g| g.eq_ignore_ascii_case("amd")),
            HardwareFilter::Intel => b.gpus.iter().any(|g| g.eq_ignore_ascii_case("intel")),
            HardwareFilter::Windows => b.oses.iter().any(|o| o.eq_ignore_ascii_case("windows")),
            HardwareFilter::Linux => b.oses.iter().any(|o| o.eq_ignore_ascii_case("linux")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum BuildSort {
    #[default]
    Score,
    Fps,
    Testers,
    RecentlyUpdated,
}

impl BuildSort {
    fn label(self) -> &'static str {
        match self {
            BuildSort::Score => "Sort: Score",
            BuildSort::Fps => "Sort: FPS",
            BuildSort::Testers => "Sort: Testers",
            BuildSort::RecentlyUpdated => "Sort: Updated",
        }
    }
}

#[derive(Default)]
pub struct PortWatchView {
    loaded: bool,
    loading: bool,
    refreshing: bool,
    data: Option<PortWatchStatePayload>,
    load_error: Option<String>,

    active_tab: PortWatchTab,
    build_filter: BuildFilter,
    hw_filter: HardwareFilter,
    sort_by: BuildSort,
    search_query: String,
    expanded_builds: HashSet<String>,
    reading_article: Option<PortWatchNewsItem>,
    screenshot_state_applied: bool,
}

impl PortWatchView {
    fn request_state(&mut self, state: &SharedAppState, silent: bool) {
        if !silent {
            self.loading = true;
        }
        self.load_error = None;
        state.rpc.call(
            "portwatch:get_state",
            "portwatch:get_state",
            json!({ "demo_if_empty": state.screenshot_mode }),
        );
    }

    fn request_refresh(&mut self, state: &SharedAppState) {
        if self.refreshing {
            return;
        }
        self.refreshing = true;
        state.rpc.call(
            "portwatch:refresh",
            "portwatch:refresh",
            json!({ "force": true }),
        );
    }

    fn request_mark_seen(&mut self, state: &SharedAppState) {
        state
            .rpc
            .call("portwatch:mark_seen", "portwatch:mark_seen", json!({}));
    }

    fn request_set_schedule(
        &mut self,
        state: &SharedAppState,
        enabled: Option<bool>,
        interval: Option<&str>,
    ) {
        let mut body = serde_json::Map::new();
        if let Some(en) = enabled {
            body.insert("enabled".to_string(), json!(en));
        }
        if let Some(iv) = interval {
            body.insert("interval".to_string(), json!(iv));
        }
        state.rpc.call(
            "portwatch:set_schedule",
            "portwatch:set_schedule",
            Value::Object(body),
        );
    }

    fn request_open_url(&self, state: &SharedAppState, url: &str) {
        state
            .rpc
            .call("portwatch:open_url", "portwatch:open_url", json!({ "url": url }));
    }

    fn apply_screenshot_state_once(&mut self, state: &SharedAppState) {
        if self.screenshot_state_applied || !state.screenshot_mode {
            return;
        }
        self.screenshot_state_applied = true;
        if let Some(ref sub) = state.screenshot_state {
            match sub.trim().to_ascii_lowercase().as_str() {
                "updates" | "diff" => self.active_tab = PortWatchTab::Updates,
                "news" => self.active_tab = PortWatchTab::News,
                "expanded" => {
                    if let Some(first_id) = self
                        .data
                        .as_ref()
                        .and_then(|d| d.snapshot.as_ref())
                        .and_then(|s| s.builds.first())
                        .map(|b| b.id.clone())
                    {
                        self.expanded_builds.insert(first_id);
                    }
                }
                _ => {}
            }
        }
    }

    fn render_header(&mut self, ui: &mut Ui, state: &mut SharedAppState) {
        let (enabled, interval, interval_label, last_checked, cache_status) =
            if let Some(ref d) = self.data {
                (
                    d.enabled,
                    d.update_interval.clone(),
                    d.update_interval_label.clone(),
                    d.last_checked_utc.clone(),
                    d.cache_status.clone(),
                )
            } else {
                (
                    state.prefs.portwatch_enabled,
                    state.prefs.portwatch_update_interval.clone(),
                    portwatch_interval_label(&state.prefs.portwatch_update_interval).to_string(),
                    None,
                    "empty".to_string(),
                )
            };

        let mut next_enabled = enabled;
        let mut next_interval: Option<String> = None;
        let mut trigger_refresh = false;
        let mut open_site = false;

        ui.horizontal_wrapped(|ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("PortWatch VI")
                            .font(theme::font_display(21.0))
                            .color(theme::text_primary()),
                    );
                    widgets::pill_badge(ui, "portwatch-vi.xyz", BadgeTone::Teal);

                    let (status_txt, status_tone) = if self.refreshing {
                        ("Syncing Live Feed...".to_string(), BadgeTone::Pink)
                    } else if cache_status == "offline_error" {
                        ("Offline · Cached".to_string(), BadgeTone::Gold)
                    } else if cache_status == "demo" {
                        ("Preview Snapshot".to_string(), BadgeTone::Violet)
                    } else if !enabled {
                        ("Live Sync Off".to_string(), BadgeTone::Muted)
                    } else if let Some(ref ts) = last_checked {
                        (format!("Synced {}", format_relative_utc(ts)), BadgeTone::Mint)
                    } else {
                        ("Not Synced Yet".to_string(), BadgeTone::Neutral)
                    };
                    widgets::pill_badge(ui, &status_txt, status_tone);
                });
                ui.label(
                    RichText::new(
                        "Read-only community PC port leaderboard, 1440p->4K RT-ON Lab scores & daily change tracker.",
                    )
                    .font(theme::font_body(12.0))
                    .color(theme::text_muted()),
                );
            });

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if widgets::secondary_button(ui, "Open portwatch-vi.xyz").clicked() {
                    open_site = true;
                }

                let check_lbl = if self.refreshing {
                    "Checking..."
                } else {
                    "Check Now"
                };
                if ui
                    .add_enabled(
                        !self.refreshing,
                        egui::Button::new(
                            RichText::new(check_lbl)
                                .font(theme::font_semibold(12.5))
                                .color(BadgeTone::Pink.accent()),
                        )
                        .fill(BadgeTone::Pink.fill())
                        .stroke(Stroke::new(1.0, BadgeTone::Pink.border()))
                        .corner_radius(CornerRadius::same(8)),
                    )
                    .clicked()
                {
                    trigger_refresh = true;
                }

                // Inline Auto-Refresh Cadence Selector
                let schedule_badge = if enabled {
                    format!("Auto-refresh: {interval_label}")
                } else {
                    "Auto-refresh: Off".to_string()
                };
                ComboBox::from_id_salt("portwatch_interval_combo")
                    .selected_text(
                        RichText::new(schedule_badge)
                            .font(theme::font_semibold(11.5))
                            .color(if enabled {
                                theme::accent_teal()
                            } else {
                                theme::text_muted()
                            }),
                    )
                    .width(152.0)
                    .show_ui(ui, |ui| {
                        for &iv in PORTWATCH_INTERVALS {
                            let lbl = portwatch_interval_label(iv);
                            let selected = interval == iv;
                            if ui.selectable_label(selected, lbl).clicked() && !selected {
                                next_interval = Some(iv.to_string());
                            }
                        }
                    });

                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    if widgets::toggle_switch(ui, &mut next_enabled, true)
                        .on_hover_text(
                            "Enable/disable background PortWatch VI updates (updates Daily by default).",
                        )
                        .changed()
                    {}
                    ui.label(
                        RichText::new("Live")
                            .font(theme::font_semibold(11.5))
                            .color(if next_enabled {
                                theme::text_primary()
                            } else {
                                theme::text_muted()
                            }),
                    );
                });
            });
        });

        if open_site {
            self.request_open_url(state, PORTWATCH_BASE_URL);
        }
        if trigger_refresh {
            self.request_refresh(state);
        }
        if next_enabled != enabled || next_interval.is_some() {
            let en_arg = if next_enabled != enabled {
                Some(next_enabled)
            } else {
                None
            };
            self.request_set_schedule(state, en_arg, next_interval.as_deref());
        }
    }

    fn render_pinned_and_diff_banners(&mut self, ui: &mut Ui, state: &mut SharedAppState) {
        let Some(ref data) = self.data else {
            return;
        };

        // 1. Offline / Error Callout (preserves cached snapshot cleanly)
        if let Some(ref err) = data.last_error {
            let body = if data.snapshot.is_some() {
                format!("{err} — displaying last cached PortWatch VI snapshot.")
            } else {
                format!("{err} — you can still open portwatch-vi.xyz directly in your browser.")
            };
            if widgets::callout_banner(
                ui,
                BadgeTone::Gold,
                "PortWatch Live Sync Offline",
                &body,
                Some("Retry Sync"),
            ) {
                self.request_refresh(state);
                return;
            }
            ui.add_space(6.0);
        }

        // 2. Pinned Announcement Card
        if let Some(pin) = data
            .snapshot
            .as_ref()
            .and_then(|s| s.pinned.as_ref())
            .filter(|p| p.show && !p.text.trim().is_empty())
        {
            let unseen_pinned = data.unseen_pinned;
            let pin_name = pin.name.clone();
            let pin_text = pin.text.clone();
            let pin_updated = pin.updated.clone();
            Frame::new()
                .fill(theme::bg_surface_1())
                .stroke(Stroke::new(1.0, theme::with_alpha(theme::accent_gold(), 110)))
                .corner_radius(CornerRadius::same(9))
                .inner_margin(Margin::symmetric(12, 6))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 3.0;
                    ui.horizontal(|ui| {
                        widgets::pill_badge(ui, "PINNED", BadgeTone::Gold);
                        if !pin_name.is_empty() {
                            ui.label(
                                RichText::new(&pin_name)
                                    .font(theme::font_semibold(12.0))
                                    .color(theme::text_primary()),
                            );
                        }
                        if unseen_pinned {
                            widgets::pill_badge(ui, "NEW", BadgeTone::Pink);
                        }
                        if let Some(ref ts) = pin_updated {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(
                                    RichText::new(format_short_date_utc(ts))
                                        .font(theme::font_mono(10.0))
                                        .color(theme::text_muted()),
                                );
                            });
                        }
                    });
                    ui.label(
                        RichText::new(pin_text)
                            .font(theme::font_body(11.5))
                            .color(theme::text_secondary()),
                    );
                });
            ui.add_space(4.0);
        }

        // 3. "What Changed" Snapshot Diff Banner
        let has_diff_summary = data.unread_count > 0
            || !data.diff.new_projects.is_empty()
            || !data.diff.updated_projects.is_empty();
        if has_diff_summary && !data.diff.changes.is_empty() {
            let unread = data.unread_count;
            let new_n = data.diff.new_projects.len();
            let upd_n = data.diff.updated_projects.len();
            let preview: Vec<TrackedDiffEntry> = data.diff.changes.iter().take(3).cloned().collect();
            let mut mark_seen_clicked = false;
            let mut open_updates_tab = false;

            Frame::new()
                .fill(theme::with_alpha(theme::accent_pink(), 22))
                .stroke(Stroke::new(1.0, theme::with_alpha(theme::accent_pink(), 95)))
                .corner_radius(CornerRadius::same(9))
                .inner_margin(Margin::symmetric(12, 7))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("What Changed")
                                .font(theme::font_semibold(12.5))
                                .color(theme::accent_pink()),
                        );
                        if unread > 0 {
                            widgets::pill_badge(
                                ui,
                                &format!("{unread} Unread"),
                                BadgeTone::Pink,
                            );
                        }
                        if new_n > 0 {
                            widgets::pill_badge(
                                ui,
                                &format!("+{new_n} New"),
                                BadgeTone::Gold,
                            );
                        }
                        if upd_n > 0 {
                            widgets::pill_badge(
                                ui,
                                &format!("{upd_n} Updated"),
                                BadgeTone::Mint,
                            );
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if unread > 0 && widgets::accent_button(ui, "Mark Seen", BadgeTone::Teal).clicked() {
                                mark_seen_clicked = true;
                            }
                            if self.active_tab != PortWatchTab::Updates
                                && widgets::ghost_button(ui, "View Diff Feed").clicked()
                            {
                                open_updates_tab = true;
                            }
                        });
                    });
                    ui.add_space(3.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(10.0, 3.0);
                        for ch in &preview {
                            let tone = diff_kind_tone(&ch.kind);
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                ui.label(
                                    RichText::new(&ch.target_name)
                                        .font(theme::font_semibold(11.5))
                                        .color(tone.accent()),
                                );
                                ui.label(
                                    RichText::new(&ch.summary)
                                        .font(theme::font_body(11.5))
                                        .color(theme::text_secondary()),
                                );
                            });
                        }
                    });
                });
            ui.add_space(5.0);

            if mark_seen_clicked {
                self.request_mark_seen(state);
            }
            if open_updates_tab {
                self.active_tab = PortWatchTab::Updates;
            }
        }
    }

    fn render_hero_summary(&mut self, ui: &mut Ui, state: &mut SharedAppState, snap: &PortWatchSnapshot) {
        let local_summary = self.data.as_ref().map(|d| d.local_runners.clone());
        let next_check = self.data.as_ref().and_then(|d| d.next_check_utc.clone());
        let mut go_runners = false;

        Frame::new()
            .fill(theme::bg_surface_1())
            .stroke(Stroke::new(1.0, theme::border_subtle()))
            .corner_radius(CornerRadius::same(theme::RADIUS_MD))
            .inner_margin(Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());

                // Top row: Answer + Leader on left, 4 crisp fixed-width KPI tiles on right
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("DOES GTA VI RUN ON PC YET?")
                                    .font(theme::font_semibold(10.5))
                                    .color(theme::text_muted()),
                            );
                            ui.label(
                                RichText::new("· 1440p->4K · RT ON · No FG")
                                    .font(theme::font_mono(10.0))
                                    .color(theme::text_muted()),
                            );
                        });
                        ui.horizontal(|ui| {
                            let ans_tone = match snap.overall_answer.as_str() {
                                "Yes" | "Mostly" => BadgeTone::Mint,
                                "Sort of" => BadgeTone::Gold,
                                _ => BadgeTone::Coral,
                            };
                            ui.label(
                                RichText::new(&snap.overall_answer)
                                    .font(theme::font_display(22.0))
                                    .color(ans_tone.accent()),
                            );
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(format!("{:.1}%", snap.overall_score))
                                    .font(theme::font_display(22.0))
                                    .color(theme::text_primary()),
                            );
                            if let Some(ref leader) = snap.leader_name {
                                widgets::pill_badge(
                                    ui,
                                    &format!("Leader: {leader}"),
                                    BadgeTone::Pink,
                                );
                            }
                            if let Some(ref stage) = snap.leader_stage {
                                widgets::pill_badge(ui, stage, BadgeTone::Teal);
                            }
                        });
                    });

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let matched_n = local_summary
                            .as_ref()
                            .map(|s| s.matched_portwatch_count)
                            .unwrap_or(0);
                        render_kpi_tile(
                            ui,
                            &matched_n.to_string(),
                            "Local Match",
                            if matched_n > 0 {
                                theme::accent_mint()
                            } else {
                                theme::text_secondary()
                            },
                        );
                        render_kpi_tile(
                            ui,
                            &format_count(snap.total_reports),
                            "Reports",
                            theme::accent_teal(),
                        );
                        render_kpi_tile(
                            ui,
                            &format_count(snap.total_testers),
                            "Testers",
                            theme::accent_gold(),
                        );
                        render_kpi_tile(
                            ui,
                            &format!("{}/{}", snap.ranked_count, snap.testing_count),
                            "Ranked",
                            theme::accent_pink(),
                        );
                    });
                });

                ui.add_space(6.0);

                // Custom GPU-painted 0–100% PortWatch Milestone Bar
                paint_overall_progress_bar(ui, snap.overall_score);

                ui.add_space(4.0);

                // Bottom cross-reference & sync metadata strip (non-overlapping left/right split)
                ui.horizontal(|ui| {
                    if let Some(ref local) = local_summary {
                        widgets::pill_badge(
                            ui,
                            &format!("Active: {}", local.active_runner_name),
                            BadgeTone::Violet,
                        );
                        if local.matched_portwatch_count > 0 {
                            let names: Vec<&str> = local
                                .items
                                .iter()
                                .filter_map(|i| i.matched_build_name.as_deref())
                                .take(3)
                                .collect();
                            ui.label(
                                RichText::new(format!("Matched: {}", names.join(", ")))
                                    .font(theme::font_body(11.5))
                                    .color(theme::accent_mint()),
                            );
                        } else {
                            ui.label(
                                RichText::new("Local port (unlisted on PortWatch)")
                                    .font(theme::font_body(11.5))
                                    .color(theme::text_muted()),
                            );
                        }
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if widgets::ghost_button(ui, "Manage Runners ->").clicked() {
                            go_runners = true;
                        }
                        if let Some(ref next_iso) = next_check {
                            ui.label(
                                RichText::new(format!("Next check: {}", format_short_date_utc(next_iso)))
                                    .font(theme::font_mono(10.5))
                                    .color(theme::text_muted()),
                            );
                        }
                    });
                });
            });

        if go_runners {
            state.navigate(Route::Runners);
        }
    }

    fn render_tabs_and_filters(&mut self, ui: &mut Ui, snap: &PortWatchSnapshot) {
        let updates_count = self
            .data
            .as_ref()
            .map(|d| d.diff.changes.len())
            .unwrap_or(0);
        let news_count = snap.news.len();
        let tab_opts = [
            (PortWatchTab::Leaderboard, "Leaderboard"),
            (PortWatchTab::Updates, "What Changed"),
            (PortWatchTab::News, "News & Headlines"),
        ];

        ui.horizontal_wrapped(|ui| {
            widgets::segmented_control(ui, &mut self.active_tab, &tab_opts, true);
            widgets::pill_badge(
                ui,
                &format!("{} builds", snap.builds.len()),
                BadgeTone::Neutral,
            );
            if updates_count > 0 {
                widgets::pill_badge(
                    ui,
                    &format!("{updates_count} tracked diffs"),
                    BadgeTone::Pink,
                );
            }
            if news_count > 0 {
                widgets::pill_badge(
                    ui,
                    &format!("{news_count} articles"),
                    BadgeTone::Muted,
                );
            }
        });

        if self.active_tab == PortWatchTab::Leaderboard {
            ui.add_space(6.0);
            let ranked_n = snap.builds.iter().filter(|b| b.counts_in_race).count();
            let local_n = snap.builds.iter().filter(|b| b.installed_locally).count();
            let playable_n = snap.builds.iter().filter(|b| b.playable).count();
            let testing_n = snap
                .builds
                .iter()
                .filter(|b| !b.counts_in_race && b.status == "testing")
                .count();

            ui.horizontal_wrapped(|ui| {
                filter_pill(
                    ui,
                    &mut self.build_filter,
                    BuildFilter::Ranked,
                    &format!("Ranked ({ranked_n})"),
                    BadgeTone::Pink,
                );
                filter_pill(
                    ui,
                    &mut self.build_filter,
                    BuildFilter::InstalledLocally,
                    &format!("Installed Locally ({local_n})"),
                    BadgeTone::Mint,
                );
                filter_pill(
                    ui,
                    &mut self.build_filter,
                    BuildFilter::Playable,
                    &format!("Playable ({playable_n})"),
                    BadgeTone::Teal,
                );
                filter_pill(
                    ui,
                    &mut self.build_filter,
                    BuildFilter::AwaitingVerification,
                    &format!("Testing ({testing_n})"),
                    BadgeTone::Gold,
                );
                filter_pill(
                    ui,
                    &mut self.build_filter,
                    BuildFilter::All,
                    &format!("All ({})", snap.builds.len()),
                    BadgeTone::Neutral,
                );

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ComboBox::from_id_salt("portwatch_sort_combo")
                        .selected_text(
                            RichText::new(self.sort_by.label())
                                .font(theme::font_semibold(11.5))
                                .color(theme::text_primary()),
                        )
                        .width(126.0)
                        .show_ui(ui, |ui| {
                            for s in [
                                BuildSort::Score,
                                BuildSort::Fps,
                                BuildSort::Testers,
                                BuildSort::RecentlyUpdated,
                            ] {
                                ui.selectable_value(&mut self.sort_by, s, s.label());
                            }
                        });

                    ui.add(
                        TextEdit::singleline(&mut self.search_query)
                            .hint_text("Search builds, repos...")
                            .desired_width(180.0),
                    );
                });
            });

            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new("Runs on:")
                        .font(theme::font_semibold(11.0))
                        .color(theme::text_muted()),
                );
                for hw in [
                    HardwareFilter::All,
                    HardwareFilter::Nvidia,
                    HardwareFilter::Amd,
                    HardwareFilter::Intel,
                    HardwareFilter::Windows,
                    HardwareFilter::Linux,
                ] {
                    let active = self.hw_filter == hw;
                    let fill = if active {
                        BadgeTone::Teal.fill()
                    } else {
                        theme::bg_surface_1()
                    };
                    let stroke = if active {
                        Stroke::new(1.0, BadgeTone::Teal.border())
                    } else {
                        Stroke::new(1.0, theme::border_subtle())
                    };
                    let col = if active {
                        theme::accent_teal()
                    } else {
                        theme::text_secondary()
                    };
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(hw.label())
                                    .font(theme::font_semibold(11.0))
                                    .color(col),
                            )
                            .fill(fill)
                            .stroke(stroke)
                            .corner_radius(CornerRadius::same(10)),
                        )
                        .clicked()
                    {
                        self.hw_filter = hw;
                    }
                }
            });
        }
    }

    fn render_leaderboard(
        &mut self,
        ui: &mut Ui,
        state: &mut SharedAppState,
        snap: &PortWatchSnapshot,
    ) {
        let filtered = filter_and_sort_builds(
            &snap.builds,
            self.build_filter,
            self.hw_filter,
            self.sort_by,
            &self.search_query,
        );

        if filtered.is_empty() {
            let msg = if self.build_filter == BuildFilter::InstalledLocally {
                "None of your locally detected runners match a build currently listed on PortWatch VI. Built-in Hustler runs independently, and any VODKA / LarpCity / PengVIn runners you add in Runners will match automatically."
            } else {
                "No PortWatch builds match your current search or hardware filter."
            };
            if widgets::empty_state(ui, "No Matching Builds", msg, Some("Reset Filters")) {
                self.build_filter = BuildFilter::Ranked;
                self.hw_filter = HardwareFilter::All;
                self.search_query.clear();
            }
            return;
        }

        let mut open_url_req: Option<String> = None;
        let mut go_runners = false;

        for b in filtered {
            let accent = if b.installed_locally {
                theme::accent_mint()
            } else {
                match b.rank {
                    Some(1) => theme::accent_gold(),
                    Some(2) => theme::accent_teal(),
                    Some(3) => theme::accent_coral(),
                    Some(_) => theme::accent_pink(),
                    None => theme::border_strong(),
                }
            };

            let expanded = self.expanded_builds.contains(&b.id);
            let mut toggle_expand = false;

            widgets::accent_card(ui, accent, |ui| {
                ui.set_min_width(ui.available_width());

                // Card Top Row: Rank + Name + Badges | Score + Stage
                ui.horizontal(|ui| {
                    let (rank_lbl, rank_tone) = match b.rank {
                        Some(1) => ("#1".to_string(), BadgeTone::Gold),
                        Some(2) => ("#2".to_string(), BadgeTone::Teal),
                        Some(3) => ("#3".to_string(), BadgeTone::Coral),
                        Some(n) => (format!("#{n}"), BadgeTone::Pink),
                        None if b.status == "retired" => ("Retired".to_string(), BadgeTone::Muted),
                        None => ("Testing".to_string(), BadgeTone::Neutral),
                    };
                    widgets::pill_badge(ui, &rank_lbl, rank_tone);

                    ui.label(
                        RichText::new(&b.name)
                            .font(theme::font_display(15.5))
                            .color(theme::text_primary()),
                    );

                    if b.dev_verified {
                        widgets::pill_badge(ui, "Verified", BadgeTone::Teal);
                    }
                    if b.installed_locally {
                        widgets::pill_badge(ui, "Installed Locally", BadgeTone::Mint);
                    }
                    if b.is_active_runner {
                        widgets::pill_badge(ui, "Active Runner", BadgeTone::Pink);
                    }
                    if b.is_new {
                        widgets::pill_badge(ui, "NEW", BadgeTone::Gold);
                    } else if b.recently_updated {
                        let lbl = if let Some(ds) = b.delta_score {
                            format!("Updated {:+.1}%", ds)
                        } else if let Some(df) = b.delta_fps {
                            format!("Updated {:+.1} fps", df)
                        } else {
                            "Updated".to_string()
                        };
                        let tone = if b.delta_score.unwrap_or(0.0) < 0.0 {
                            BadgeTone::Coral
                        } else {
                            BadgeTone::Gold
                        };
                        widgets::pill_badge(ui, &lbl, tone);
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let stage_tone = if b.playable {
                            BadgeTone::Mint
                        } else if b.score >= 18.0 {
                            BadgeTone::Gold
                        } else {
                            BadgeTone::Neutral
                        };
                        widgets::pill_badge(ui, &b.reached_label, stage_tone);
                        ui.label(
                            RichText::new(format!("{:.1}%", b.score))
                                .font(theme::font_display(18.0))
                                .color(theme::text_primary()),
                        );
                    });
                });

                // Repo slug + Hardware & Telemetry Chips
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    if let Some(ref repo) = b.repo {
                        ui.label(
                            RichText::new(truncate_repo(repo, 46))
                                .font(theme::font_mono(11.0))
                                .color(theme::text_muted()),
                        );
                    }
                    for g in &b.gpus {
                        let gtone = match g.to_ascii_lowercase().as_str() {
                            "nvidia" => BadgeTone::Mint,
                            "amd" => BadgeTone::Coral,
                            "intel" => BadgeTone::Teal,
                            _ => BadgeTone::Neutral,
                        };
                        widgets::pill_badge(ui, g, gtone);
                    }
                    for o in &b.oses {
                        widgets::pill_badge(ui, o, BadgeTone::Neutral);
                    }
                    widgets::pill_badge(
                        ui,
                        &format!("{} testers", format_count(b.testers)),
                        BadgeTone::Muted,
                    );
                    if let Some(cph) = b.crashes_per_hour {
                        let ctone = if cph < 0.5 {
                            BadgeTone::Mint
                        } else if cph < 1.5 {
                            BadgeTone::Gold
                        } else {
                            BadgeTone::Crimson
                        };
                        widgets::pill_badge(ui, &format!("{cph:.2} crashes/hr"), ctone);
                    }
                    if let Some(ref note) = b.change_note {
                        ui.label(
                            RichText::new(format!("Δ {note}"))
                                .font(theme::font_semibold(11.0))
                                .color(theme::accent_gold()),
                        );
                    }
                });

                // Progress bar + 5-step Ladder & 3 Lab Tracks
                ui.add_space(6.0);
                paint_build_progress_bar(ui, b.score, accent);

                ui.add_space(5.0);
                ui.horizontal_wrapped(|ui| {
                    // 5-Step Ladder
                    let step_names = ["Exe", "Boot", "Menu", "World", "Playable"];
                    for (idx, step_lbl) in step_names.iter().enumerate() {
                        let ok = b.ladder_steps[idx];
                        let col = if ok {
                            theme::accent_mint()
                        } else {
                            theme::text_muted()
                        };
                        let mark = if ok { "●" } else { "○" };
                        ui.label(
                            RichText::new(format!("{mark} {step_lbl}"))
                                .font(theme::font_semibold(11.0))
                                .color(col),
                        );
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let mem_txt = match (b.vram_gb, b.ram_gb) {
                            (Some(v), Some(r)) => format!("Mem {:.1}G V / {:.0}G R", v, r),
                            (Some(v), None) => format!("VRAM {:.1}G", v),
                            (None, Some(r)) => format!("RAM {:.0}G", r),
                            _ => "Mem —".to_string(),
                        };
                        render_mini_track_chip(ui, &mem_txt, b.memory_track, theme::accent_violet());

                        let fid_txt = b
                            .render_pct
                            .map(|p| format!("Fidelity {:.0}%", p))
                            .unwrap_or_else(|| "Fidelity —".to_string());
                        render_mini_track_chip(ui, &fid_txt, b.render_track, theme::accent_teal());

                        let fps_txt = b
                            .fps
                            .map(|f| format!("{:.1} fps", f))
                            .unwrap_or_else(|| "FPS —".to_string());
                        render_mini_track_chip(ui, &fps_txt, b.perf_track, theme::accent_pink());
                    });
                });

                // Expandable Details (11 Series X features + tracker highlights/blockers)
                if expanded {
                    ui.add_space(8.0);
                    Frame::new()
                        .fill(theme::bg_surface_2())
                        .stroke(Stroke::new(1.0, theme::border_subtle()))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::same(10))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            if let Some(ref sum) = b.summary {
                                ui.label(
                                    RichText::new(sum)
                                        .font(theme::font_body(12.0))
                                        .color(theme::text_primary()),
                                );
                                ui.add_space(6.0);
                            }
                            if !b.features.is_empty() {
                                ui.label(
                                    RichText::new("SERIES X VISUAL PARITY RATINGS (LAB TESTERS)")
                                        .font(theme::font_semibold(10.5))
                                        .color(theme::accent_teal()),
                                );
                                ui.add_space(4.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 4.0);
                                    for (k, v) in &b.features {
                                        let pct = (v * 100.0).round() as u32;
                                        let tone = if pct >= 85 {
                                            BadgeTone::Mint
                                        } else if pct >= 55 {
                                            BadgeTone::Gold
                                        } else {
                                            BadgeTone::Coral
                                        };
                                        widgets::pill_badge(
                                            ui,
                                            &format!("{}: {pct}%", feature_label(k)),
                                            tone,
                                        );
                                    }
                                });
                            }
                            if !b.highlights.is_empty() {
                                ui.add_space(6.0);
                                for h in b.highlights.iter().take(3) {
                                    ui.label(
                                        RichText::new(format!("+ {h}"))
                                            .font(theme::font_body(11.5))
                                            .color(theme::accent_mint()),
                                    );
                                }
                            }
                            if !b.blockers.is_empty() {
                                ui.add_space(4.0);
                                for bl in b.blockers.iter().take(3) {
                                    ui.label(
                                        RichText::new(format!("! {bl}"))
                                            .font(theme::font_body(11.5))
                                            .color(theme::accent_gold()),
                                    );
                                }
                            }
                            if !b.matched_runner_names.is_empty() {
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new(format!(
                                        "Matched local runner(s): {}",
                                        b.matched_runner_names.join(", ")
                                    ))
                                    .font(theme::font_semibold(11.5))
                                    .color(theme::accent_mint()),
                                );
                            }
                        });
                }

                // Footer Action Bar (Strictly read-only external browser links + Runners jump)
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let det_lbl = if expanded {
                        "Hide Details"
                    } else {
                        "Details & Parity"
                    };
                    if widgets::ghost_button(ui, det_lbl).clicked() {
                        toggle_expand = true;
                    }
                    if b.installed_locally && widgets::accent_button(ui, "Open in Runners", BadgeTone::Mint).clicked() {
                        go_runners = true;
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if widgets::ghost_button(ui, "View on PortWatch ↗").clicked() {
                            open_url_req = Some(b.portwatch_url.clone());
                        }
                        if let Some(ref repo_url) = b.repo_url {
                            let host = b.repo_host_label.as_deref().unwrap_or("Source");
                            if widgets::ghost_button(ui, &format!("{host} Repo ↗")).clicked() {
                                open_url_req = Some(repo_url.clone());
                            }
                        }
                    });
                });
            });
            ui.add_space(8.0);

            if toggle_expand {
                if expanded {
                    self.expanded_builds.remove(&b.id);
                } else {
                    self.expanded_builds.insert(b.id.clone());
                }
            }
        }

        if let Some(url) = open_url_req {
            self.request_open_url(state, &url);
        }
        if go_runners {
            state.navigate(Route::Runners);
        }
    }

    fn render_updates_tab(
        &mut self,
        ui: &mut Ui,
        state: &mut SharedAppState,
        snap: &PortWatchSnapshot,
    ) {
        let Some(ref data) = self.data else {
            return;
        };
        let changes = data.diff.changes.clone();
        let unread = data.unread_count;
        let mut mark_seen_clicked = false;

        widgets::surface_card(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                widgets::section_header(
                    ui,
                    "Tracked Snapshot Diffs (Local History)",
                    Some("Automatically recorded whenever a PortWatch refresh detects new builds, score/FPS changes, rank moves, or pinned posts."),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if unread > 0 && widgets::accent_button(ui, "Mark All Seen", BadgeTone::Teal).clicked() {
                        mark_seen_clicked = true;
                    }
                });
            });
            ui.add_space(8.0);

            if changes.is_empty() {
                ui.label(
                    RichText::new("No local snapshot diffs recorded yet. When PortWatch updates daily (or on Check Now), score deltas, rank climbs, and new builds appear here.")
                        .font(theme::font_body(12.0))
                        .color(theme::text_muted()),
                );
            } else {
                for ch in &changes {
                    let tone = diff_kind_tone(&ch.kind);
                    Frame::new()
                        .fill(theme::bg_surface_2())
                        .stroke(Stroke::new(1.0, theme::border_subtle()))
                        .corner_radius(CornerRadius::same(7))
                        .inner_margin(Margin::symmetric(10, 7))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.horizontal(|ui| {
                                widgets::pill_badge(ui, diff_kind_label(&ch.kind), tone);
                                ui.label(
                                    RichText::new(&ch.target_name)
                                        .font(theme::font_semibold(12.5))
                                        .color(theme::text_primary()),
                                );
                                ui.label(
                                    RichText::new(&ch.summary)
                                        .font(theme::font_body(12.0))
                                        .color(theme::text_secondary()),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(
                                        RichText::new(format_short_date_utc(&ch.detected_at_utc))
                                            .font(theme::font_mono(10.5))
                                            .color(theme::text_muted()),
                                    );
                                });
                            });
                        });
                    ui.add_space(4.0);
                }
            }
        });

        ui.add_space(10.0);

        // Upstream PortWatch Changelog (`tracker.json` `changes[]`)
        widgets::surface_card(ui, |ui| {
            ui.set_min_width(ui.available_width());
            widgets::section_header(
                ui,
                "PortWatch VI Upstream Changelog",
                snap.scout_summary.as_deref(),
            );
            ui.add_space(8.0);

            if snap.upstream_changes.is_empty() {
                ui.label(
                    RichText::new("No upstream changelog entries cached.")
                        .font(theme::font_body(12.0))
                        .color(theme::text_muted()),
                );
            } else {
                for up in &snap.upstream_changes {
                    let tone = match up.kind.as_str() {
                        "up" => BadgeTone::Mint,
                        "down" | "removed" => BadgeTone::Crimson,
                        "new" => BadgeTone::Teal,
                        "flag" | "claim" => BadgeTone::Gold,
                        _ => BadgeTone::Neutral,
                    };
                    ui.horizontal_wrapped(|ui| {
                        widgets::pill_badge(ui, &up.date, tone);
                        ui.label(
                            RichText::new(&up.text)
                                .font(theme::font_body(12.0))
                                .color(theme::text_secondary()),
                        );
                    });
                    ui.add_space(4.0);
                }
            }
        });

        if mark_seen_clicked {
            self.request_mark_seen(state);
        }
    }

    fn render_news_tab(
        &mut self,
        ui: &mut Ui,
        state: &mut SharedAppState,
        snap: &PortWatchSnapshot,
    ) {
        let mut open_url_req: Option<String> = None;

        widgets::section_header(
            ui,
            "PortWatch VI News & Reports",
            Some("Community port milestones, takedown tracking, and Lab announcements."),
        );
        ui.add_space(8.0);

        if snap.news.is_empty() {
            widgets::empty_state(
                ui,
                "No News Cached",
                "Click Check Now to fetch the latest PortWatch VI news articles.",
                None,
            );
        } else {
            for item in &snap.news {
                let cat_tone = match item.category.as_str() {
                    "Takedown" | "Legal" => BadgeTone::Crimson,
                    "Security" | "Safety" => BadgeTone::Gold,
                    "Mods" => BadgeTone::Violet,
                    "Lab" => BadgeTone::Teal,
                    _ => BadgeTone::Pink,
                };
                widgets::accent_card(ui, cat_tone.accent(), |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal(|ui| {
                        widgets::pill_badge(ui, &item.category, cat_tone);
                        ui.label(
                            RichText::new(&item.date)
                                .font(theme::font_mono(11.0))
                                .color(theme::text_muted()),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if let Some(ref url) = item.article_url {
                                if widgets::ghost_button(ui, "Open on Site ↗").clicked() {
                                    open_url_req = Some(url.clone());
                                }
                            }
                            if !item.body.is_empty()
                                && widgets::accent_button(ui, "Read Article", BadgeTone::Teal)
                                    .clicked()
                            {
                                self.reading_article = Some(item.clone());
                            }
                        });
                    });
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(&item.title)
                            .font(theme::font_display(14.5))
                            .color(theme::text_primary()),
                    );
                    if !item.dek.is_empty() {
                        ui.add_space(2.0);
                        ui.label(
                            RichText::new(&item.dek)
                                .font(theme::font_body(12.0))
                                .color(theme::text_secondary()),
                        );
                    }
                });
                ui.add_space(6.0);
            }
        }

        if !snap.headlines.is_empty() {
            ui.add_space(8.0);
            widgets::surface_card(ui, |ui| {
                ui.set_min_width(ui.available_width());
                widgets::section_header(
                    ui,
                    "Press Headlines",
                    Some("External coverage curated by PortWatch VI (opens in default browser)."),
                );
                ui.add_space(6.0);
                for h in &snap.headlines {
                    ui.horizontal(|ui| {
                        widgets::pill_badge(ui, &h.outlet, BadgeTone::Neutral);
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(&h.title)
                                        .font(theme::font_body(12.0))
                                        .color(theme::accent_teal()),
                                )
                                .fill(Color32::TRANSPARENT)
                                .stroke(Stroke::NONE),
                            )
                            .clicked()
                        {
                            open_url_req = Some(h.url.clone());
                        }
                    });
                    ui.add_space(2.0);
                }
            });
        }

        if let Some(url) = open_url_req {
            self.request_open_url(state, &url);
        }
    }

    fn render_article_reader_modal(&mut self, ctx: &egui::Context, state: &SharedAppState) {
        let Some(article) = self.reading_article.clone() else {
            return;
        };
        let mut keep_open = true;
        let mut open_url_req: Option<String> = None;

        Window::new(format!("PortWatch VI · {}", article.category))
            .open(&mut keep_open)
            .collapsible(false)
            .resizable(true)
            .default_width(680.0)
            .default_height(500.0)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ScrollArea::vertical().show(ui, |ui| {
                    ui.label(
                        RichText::new(&article.title)
                            .font(theme::font_display(18.0))
                            .color(theme::text_primary()),
                    );
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        widgets::pill_badge(ui, &article.category, BadgeTone::Teal);
                        ui.label(
                            RichText::new(&article.date)
                                .font(theme::font_mono(11.0))
                                .color(theme::text_muted()),
                        );
                    });
                    if !article.dek.is_empty() {
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new(&article.dek)
                                .font(theme::font_semibold(13.0))
                                .color(theme::accent_gold()),
                        );
                    }
                    ui.add_space(10.0);
                    for p in &article.body {
                        ui.label(
                            RichText::new(p)
                                .font(theme::font_body(12.5))
                                .color(theme::text_secondary()),
                        );
                        ui.add_space(7.0);
                    }
                    if !article.sources.is_empty() {
                        ui.separator();
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new("SOURCES")
                                .font(theme::font_semibold(11.0))
                                .color(theme::text_muted()),
                        );
                        for src in &article.sources {
                            if widgets::ghost_button(
                                ui,
                                &format!("{}: {} ↗", src.outlet, src.title),
                            )
                            .clicked()
                            {
                                open_url_req = Some(src.url.clone());
                            }
                        }
                    }
                });
            });

        if !keep_open {
            self.reading_article = None;
        }
        if let Some(url) = open_url_req {
            self.request_open_url(state, &url);
        }
    }
}

impl LauncherView for PortWatchView {
    fn on_enter(&mut self, state: &mut SharedAppState) {
        self.request_state(state, self.loaded);
    }

    fn on_leave(&mut self, _state: &mut SharedAppState) {
        self.reading_article = None;
        self.expanded_builds.clear();
        self.expanded_builds.shrink_to_fit();
    }

    fn on_rpc_response(&mut self, msg: &RpcResponseMsg, state: &mut SharedAppState) -> bool {
        match msg.tag.as_str() {
            "portwatch:get_state" | "portwatch:refresh" | "portwatch:mark_seen" => {
                self.loading = false;
                if msg.tag == "portwatch:refresh" {
                    self.refreshing = false;
                }
                match &msg.result {
                    Ok(val) => {
                        match serde_json::from_value::<PortWatchStatePayload>(val.clone()) {
                            Ok(payload) => {
                                state.nav_badges.portwatch_updates = payload.unread_count;
                                state.prefs.portwatch_enabled = payload.enabled;
                                state.prefs.portwatch_update_interval =
                                    payload.update_interval.clone();
                                if msg.tag == "portwatch:refresh" {
                                    if let Some(ref err) = payload.last_error {
                                        state.push_toast(
                                            BadgeTone::Gold,
                                            "PortWatch Sync Issue",
                                            err,
                                        );
                                    } else {
                                        let diff_n = payload.diff.new_projects.len()
                                            + payload.diff.updated_projects.len();
                                        let detail = if diff_n > 0 {
                                            format!(
                                                "Synced live data ({diff_n} build change(s) detected)."
                                            )
                                        } else {
                                            "PortWatch VI leaderboard is up to date.".to_string()
                                        };
                                        state.push_toast(
                                            BadgeTone::Mint,
                                            "PortWatch VI Synced",
                                            detail,
                                        );
                                    }
                                }
                                self.data = Some(payload);
                                self.loaded = true;
                                self.load_error = None;
                                self.apply_screenshot_state_once(state);
                                state.view_ready_for_screenshot = true;
                            }
                            Err(e) => {
                                self.load_error =
                                    Some(format!("Failed decoding PortWatch state: {e}"));
                                state.view_ready_for_screenshot = true;
                            }
                        }
                    }
                    Err(err) => {
                        self.load_error = Some(err.message.clone());
                        state.push_toast(
                            BadgeTone::Crimson,
                            "PortWatch Error",
                            &err.message,
                        );
                        state.view_ready_for_screenshot = true;
                    }
                }
                true
            }
            "portwatch:set_schedule" => {
                match &msg.result {
                    Ok(val) => {
                        let enabled = val
                            .get("enabled")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(true);
                        let interval = val
                            .get("update_interval")
                            .and_then(|v| v.as_str())
                            .unwrap_or("daily")
                            .to_string();
                        let label = val
                            .get("update_interval_label")
                            .and_then(|v| v.as_str())
                            .unwrap_or("Daily");
                        state.prefs.portwatch_enabled = enabled;
                        state.prefs.portwatch_update_interval = interval.clone();
                        if let Some(ref mut d) = self.data {
                            d.enabled = enabled;
                            d.update_interval = interval;
                            d.update_interval_label = label.to_string();
                            d.next_check_utc = val
                                .get("next_check_utc")
                                .and_then(|v| v.as_str())
                                .map(|s| s.to_string());
                        }
                        let summary = if enabled {
                            format!("Live tracking ON ({label}).")
                        } else {
                            "Background PortWatch updates paused (manual checks still available)."
                                .to_string()
                        };
                        state.push_toast(BadgeTone::Teal, "PortWatch Schedule Saved", summary);
                    }
                    Err(err) => {
                        state.push_toast(
                            BadgeTone::Crimson,
                            "Schedule Update Failed",
                            &err.message,
                        );
                    }
                }
                true
            }
            "portwatch:open_url" => {
                if let Err(err) = &msg.result {
                    state.push_toast(BadgeTone::Crimson, "Could Not Open Link", &err.message);
                }
                true
            }
            _ => false,
        }
    }

    fn on_event(&mut self, event: &str, payload: &Value, state: &mut SharedAppState) {
        match event {
            "portwatch_updated" => {
                if let Some(st_val) = payload.get("state") {
                    if let Ok(parsed) =
                        serde_json::from_value::<PortWatchStatePayload>(st_val.clone())
                    {
                        state.nav_badges.portwatch_updates = parsed.unread_count;
                        self.data = Some(parsed);
                        self.loaded = true;
                        self.refreshing = false;
                    }
                }
            }
            "portwatch_schedule_changed" => {
                if let Some(ref mut d) = self.data {
                    if let Some(en) = payload.get("enabled").and_then(|v| v.as_bool()) {
                        d.enabled = en;
                    }
                    if let Some(iv) = payload
                        .get("update_interval")
                        .or_else(|| payload.get("interval"))
                        .and_then(|v| v.as_str())
                    {
                        d.update_interval = iv.to_string();
                        d.update_interval_label = portwatch_interval_label(iv).to_string();
                    }
                    if let Some(nc) = payload.get("next_check_utc").and_then(|v| v.as_str()) {
                        d.next_check_utc = Some(nc.to_string());
                    } else if payload.get("next_check_utc").is_some_and(|v| v.is_null()) {
                        d.next_check_utc = None;
                    }
                }
            }
            "runners_changed" => {
                if self.loaded && state.active_route == Route::PortWatch {
                    self.request_state(state, true);
                }
            }
            _ => {}
        }
    }

    fn ui(&mut self, ui: &mut Ui, state: &mut SharedAppState) {
        self.render_header(ui, state);
        ui.add_space(8.0);

        if self.loading && !self.loaded {
            widgets::loading_spinner_row(ui, "Loading PortWatch VI cache...");
            return;
        }

        if let Some(ref err) = self.load_error.clone() {
            if widgets::callout_banner(
                ui,
                BadgeTone::Crimson,
                "Could Not Load PortWatch State",
                err,
                Some("Retry"),
            ) {
                self.request_state(state, false);
            }
            ui.add_space(8.0);
        }

        let ctx = ui.ctx().clone();

        ScrollArea::vertical()
            .id_salt("portwatch_main_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                self.render_pinned_and_diff_banners(ui, state);

                let snap_opt = self.data.as_ref().and_then(|d| d.snapshot.clone());
                let Some(snap) = snap_opt else {
                    if widgets::empty_state(
                        ui,
                        "PortWatch VI Not Synced Yet",
                        "Click Check Now to fetch the live community leaderboard, progress milestones, and news from portwatch-vi.xyz (read-only JSON, cached offline in .launcher/portwatch-cache.json).",
                        Some("Check Now"),
                    ) {
                        self.request_refresh(state);
                    }
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if widgets::ghost_button(ui, "Open portwatch-vi.xyz in Browser ↗").clicked()
                        {
                            self.request_open_url(state, PORTWATCH_BASE_URL);
                        }
                        if widgets::ghost_button(ui, "PortWatch Source on GitHub ↗").clicked() {
                            self.request_open_url(state, PORTWATCH_GITHUB_URL);
                        }
                    });
                    return;
                };

                self.render_hero_summary(ui, state, &snap);
                ui.add_space(6.0);

                self.render_tabs_and_filters(ui, &snap);
                ui.add_space(6.0);

                match self.active_tab {
                    PortWatchTab::Leaderboard => self.render_leaderboard(ui, state, &snap),
                    PortWatchTab::Updates => self.render_updates_tab(ui, state, &snap),
                    PortWatchTab::News => self.render_news_tab(ui, state, &snap),
                }

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(
                            "Data attribution: PortWatch VI (portwatch-vi.xyz) · Read-only tracker, zero third-party binary downloads.",
                        )
                        .font(theme::font_body(11.0))
                        .color(theme::text_muted()),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if widgets::ghost_button(ui, "GitHub ↗").clicked() {
                            self.request_open_url(state, PORTWATCH_GITHUB_URL);
                        }
                    });
                });
            });

        self.render_article_reader_modal(&ctx, state);
    }
}

// =============================================================================
// Pure Filtering, Sorting & Paint Helpers
// =============================================================================

fn filter_and_sort_builds<'a>(
    builds: &'a [PortWatchBuild],
    filter: BuildFilter,
    hw: HardwareFilter,
    sort_by: BuildSort,
    query: &str,
) -> Vec<&'a PortWatchBuild> {
    let q = query.trim().to_ascii_lowercase();
    let mut out: Vec<&'a PortWatchBuild> = builds
        .iter()
        .filter(|b| match filter {
            BuildFilter::Ranked => b.counts_in_race,
            BuildFilter::InstalledLocally => b.installed_locally,
            BuildFilter::Playable => b.playable,
            BuildFilter::AwaitingVerification => !b.counts_in_race && b.status == "testing",
            BuildFilter::All => true,
        })
        .filter(|b| hw.matches(b))
        .filter(|b| {
            if q.is_empty() {
                return true;
            }
            b.name.to_ascii_lowercase().contains(&q)
                || b.id.to_ascii_lowercase().contains(&q)
                || b.repo
                    .as_deref()
                    .is_some_and(|r| r.to_ascii_lowercase().contains(&q))
                || b.gpus.iter().any(|g| g.to_ascii_lowercase().contains(&q))
                || b.oses.iter().any(|o| o.to_ascii_lowercase().contains(&q))
        })
        .collect();

    out.sort_by(|a, b| match sort_by {
        BuildSort::Score => b
            .score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| b.testers.cmp(&a.testers)),
        BuildSort::Fps => b
            .fps
            .unwrap_or(-1.0)
            .partial_cmp(&a.fps.unwrap_or(-1.0))
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| {
                b.score
                    .partial_cmp(&a.score)
                    .unwrap_or(std::cmp::Ordering::Equal)
            }),
        BuildSort::Testers => b.testers.cmp(&a.testers).then_with(|| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
        }),
        BuildSort::RecentlyUpdated => b
            .recently_updated
            .cmp(&a.recently_updated)
            .then_with(|| b.is_new.cmp(&a.is_new))
            .then_with(|| {
                b.score
                    .partial_cmp(&a.score)
                    .unwrap_or(std::cmp::Ordering::Equal)
            }),
    });
    out
}

fn filter_pill(
    ui: &mut Ui,
    current: &mut BuildFilter,
    target: BuildFilter,
    label: &str,
    tone: BadgeTone,
) {
    let active = *current == target;
    let fill = if active {
        tone.fill()
    } else {
        theme::bg_surface_1()
    };
    let stroke = if active {
        Stroke::new(1.0, tone.border())
    } else {
        Stroke::new(1.0, theme::border_subtle())
    };
    let text_col = if active {
        tone.accent()
    } else {
        theme::text_secondary()
    };
    if ui
        .add(
            egui::Button::new(
                RichText::new(label)
                    .font(theme::font_semibold(11.5))
                    .color(text_col),
            )
            .fill(fill)
            .stroke(stroke)
            .corner_radius(CornerRadius::same(12)),
        )
        .clicked()
    {
        *current = target;
    }
}

fn render_kpi_tile(ui: &mut Ui, value: &str, label: &str, accent: Color32) {
    let size = Vec2::new(76.0, 38.0);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(8), theme::bg_surface_2());
    painter.rect_stroke(
        rect,
        CornerRadius::same(8),
        Stroke::new(1.0, theme::border_subtle()),
        StrokeKind::Inside,
    );
    painter.text(
        Pos2::new(rect.center().x, rect.top() + 12.0),
        Align2::CENTER_CENTER,
        value,
        theme::font_display(13.5),
        accent,
    );
    painter.text(
        Pos2::new(rect.center().x, rect.bottom() - 9.0),
        Align2::CENTER_CENTER,
        label,
        theme::font_body(9.5),
        theme::text_muted(),
    );
}

fn render_mini_track_chip(ui: &mut Ui, text: &str, fraction: f64, color: Color32) {
    Frame::new()
        .fill(theme::bg_surface_2())
        .stroke(Stroke::new(1.0, theme::border_subtle()))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(7, 3))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                let (r, _) = ui.allocate_exact_size(Vec2::new(26.0, 6.0), egui::Sense::hover());
                let p = ui.painter();
                p.rect_filled(r, CornerRadius::same(3), theme::bg_input());
                let fill_w = (r.width() * (fraction as f32).clamp(0.0, 1.0)).max(0.0);
                if fill_w > 0.5 {
                    let fr = Rect::from_min_size(r.min, Vec2::new(fill_w, r.height()));
                    p.rect_filled(fr, CornerRadius::same(3), color);
                }
                ui.label(
                    RichText::new(text)
                        .font(theme::font_mono(10.5))
                        .color(theme::text_secondary()),
                );
            });
        });
}

fn paint_overall_progress_bar(ui: &mut Ui, score: f64) {
    let width = ui.available_width().max(240.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 34.0), egui::Sense::hover());
    let painter = ui.painter();

    let bar_rect = Rect::from_min_size(rect.min, Vec2::new(width, 13.0));
    painter.rect_filled(bar_rect, CornerRadius::same(6), theme::bg_input());
    painter.rect_stroke(
        bar_rect,
        CornerRadius::same(6),
        Stroke::new(1.0, theme::border_strong()),
        StrokeKind::Inside,
    );

    let frac = (score as f32 / 100.0).clamp(0.0, 1.0);
    let fill_w = (bar_rect.width() * frac).max(0.0);
    if fill_w > 2.0 {
        let fill_rect = Rect::from_min_size(bar_rect.min, Vec2::new(fill_w, bar_rect.height()));
        let fill_col = if score >= 75.0 {
            theme::accent_mint()
        } else if score >= 30.0 {
            theme::accent_pink()
        } else {
            theme::accent_gold()
        };
        painter.rect_filled(fill_rect, CornerRadius::same(6), fill_col);
    }

    // Milestone ticks: Exe 6%, Boot 12%, Menu 18%, World 24%, Playable 30%, Complete 100%
    let ticks: &[(f32, &str)] = &[
        (0.06, "Exe 6%"),
        (0.12, "Boot"),
        (0.18, "Menu"),
        (0.24, "World"),
        (0.30, "Playable 30%"),
        (0.65, "FPS · Fidelity · Memory"),
        (1.00, "100%"),
    ];
    for &(pos, lbl) in ticks {
        let x = bar_rect.left() + bar_rect.width() * pos;
        if pos > 0.0 && pos < 1.0 && pos <= 0.31 {
            painter.line_segment(
                [Pos2::new(x, bar_rect.top()), Pos2::new(x, bar_rect.bottom())],
                Stroke::new(1.0, theme::with_alpha(theme::bg_canvas(), 180)),
            );
        }
        let align = if pos >= 0.99 {
            Align2::RIGHT_TOP
        } else if pos <= 0.07 {
            Align2::LEFT_TOP
        } else {
            Align2::CENTER_TOP
        };
        let reached = frac >= pos - 0.005;
        painter.text(
            Pos2::new(x, bar_rect.bottom() + 4.0),
            align,
            lbl,
            theme::font_body(10.0),
            if reached {
                theme::text_secondary()
            } else {
                theme::text_muted()
            },
        );
    }
}

fn paint_build_progress_bar(ui: &mut Ui, score: f64, accent: Color32) {
    let width = ui.available_width().max(160.0);
    let (bar_rect, _) = ui.allocate_exact_size(Vec2::new(width, 8.0), egui::Sense::hover());
    let painter = ui.painter();

    painter.rect_filled(bar_rect, CornerRadius::same(4), theme::bg_input());
    let frac = (score as f32 / 100.0).clamp(0.0, 1.0);
    let fill_w = (bar_rect.width() * frac).max(0.0);
    if fill_w > 1.0 {
        let fill_rect = Rect::from_min_size(bar_rect.min, Vec2::new(fill_w, bar_rect.height()));
        painter.rect_filled(fill_rect, CornerRadius::same(4), accent);
    }
    // 30% Playable threshold marker
    let x30 = bar_rect.left() + bar_rect.width() * 0.30;
    painter.line_segment(
        [
            Pos2::new(x30, bar_rect.top()),
            Pos2::new(x30, bar_rect.bottom()),
        ],
        Stroke::new(1.2, theme::with_alpha(theme::bg_canvas(), 200)),
    );
}

fn diff_kind_tone(kind: &str) -> BadgeTone {
    match kind {
        "new_project" => BadgeTone::Gold,
        "score_up" | "milestone" | "fps_change" => BadgeTone::Mint,
        "score_down" | "status_change" => BadgeTone::Coral,
        "rank_change" => BadgeTone::Teal,
        "new_pinned" => BadgeTone::Pink,
        "new_news" => BadgeTone::Violet,
        _ => BadgeTone::Neutral,
    }
}

fn diff_kind_label(kind: &str) -> &'static str {
    match kind {
        "new_project" => "NEW BUILD",
        "score_up" => "SCORE UP",
        "score_down" => "SCORE DOWN",
        "rank_change" => "RANK MOVE",
        "milestone" => "MILESTONE",
        "fps_change" => "FPS UPDATE",
        "status_change" => "STATUS",
        "new_pinned" => "PINNED",
        "new_news" => "NEWS",
        _ => "UPDATE",
    }
}

fn feature_label(key: &str) -> &str {
    match key {
        "lighting" => "Lighting",
        "shadows" => "Shadows",
        "textures" => "Textures",
        "characters" => "Characters",
        "vegetation" => "Foliage",
        "water" => "Water",
        "sky" => "Sky",
        "reflections" => "Reflections",
        "raytracing" => "Ray Tracing",
        "vehicles" => "Vehicles",
        "hud" => "HUD",
        other => other,
    }
}

fn format_count(n: u64) -> String {
    if n >= 1_000 {
        format!("{:.1}k", n as f64 / 1000.0)
    } else {
        n.to_string()
    }
}

fn truncate_repo(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{head}...")
    } else {
        head
    }
}

fn format_relative_utc(iso: &str) -> String {
    let Ok(dt) = DateTime::parse_from_rfc3339(iso) else {
        return iso.to_string();
    };
    let secs = (Utc::now() - dt.with_timezone(&Utc)).num_seconds();
    if secs < 60 {
        "just now".to_string()
    } else if secs < 3600 {
        format!("{}m ago", secs / 60)
    } else if secs < 86_400 {
        format!("{}h ago", secs / 3600)
    } else {
        format!("{}d ago", secs / 86_400)
    }
}

fn format_short_date_utc(iso: &str) -> String {
    if let Ok(dt) = DateTime::parse_from_rfc3339(iso) {
        dt.format("%b %d · %H:%M UTC").to_string()
    } else {
        iso.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::portwatch::build_screenshot_demo_snapshot;

    #[test]
    fn leaderboard_filtering_and_sorting_work_deterministically() {
        let (mut snap, _) = build_screenshot_demo_snapshot();
        snap.builds[1].installed_locally = true;

        let all_ranked = filter_and_sort_builds(
            &snap.builds,
            BuildFilter::Ranked,
            HardwareFilter::All,
            BuildSort::Score,
            "",
        );
        assert_eq!(all_ranked.len(), 4);
        assert_eq!(all_ranked[0].id, "pengvin");

        let only_local = filter_and_sort_builds(
            &snap.builds,
            BuildFilter::InstalledLocally,
            HardwareFilter::All,
            BuildSort::Score,
            "",
        );
        assert_eq!(only_local.len(), 1);
        assert_eq!(only_local[0].id, "larp-more-better");

        let only_linux = filter_and_sort_builds(
            &snap.builds,
            BuildFilter::All,
            HardwareFilter::Linux,
            BuildSort::Fps,
            "",
        );
        assert_eq!(only_linux.len(), 2);
        assert_eq!(only_linux[0].id, "pengvin");
        assert_eq!(only_linux[1].id, "vodka-rdna");

        let searched = filter_and_sort_builds(
            &snap.builds,
            BuildFilter::All,
            HardwareFilter::All,
            BuildSort::Score,
            "larpcity",
        );
        assert_eq!(searched.len(), 1);
        assert_eq!(searched[0].id, "cnf");
    }
}
