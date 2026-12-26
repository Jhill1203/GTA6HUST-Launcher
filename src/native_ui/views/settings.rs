use crate::native_ui::bridge::RpcResponseMsg;
use crate::native_ui::state::SharedAppState;
use crate::native_ui::theme::{self, ThemeSummary};
use crate::native_ui::views::LauncherView;
use crate::native_ui::widgets::{self, BadgeTone};
use crate::services::settings::discord_rpc::{
    DEFAULT_DISCORD_CLIENT_ID, DiscordStatusKind, DiscordStatusSnapshot,
};
use crate::services::settings::finder::{ScanResult, ScanRootInfo};
use crate::services::settings::updater::{BuildInfo, LauncherUpdateCheck};
use egui::{
    Align2, Area, Color32, CornerRadius, Frame, Id, Margin, Order, Pos2, Rect, RichText,
    ScrollArea, Sense, Stroke, StrokeKind, Vec2,
};
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsTab {
    #[default]
    Themes,
    ControllerDiscord,
    Updates,
    Paths,
    Accessibility,
}

impl SettingsTab {
    const ALL: &'static [SettingsTab] = &[
        SettingsTab::Themes,
        SettingsTab::ControllerDiscord,
        SettingsTab::Updates,
        SettingsTab::Paths,
        SettingsTab::Accessibility,
    ];

    fn label(self) -> &'static str {
        match self {
            SettingsTab::Themes => "Appearance & Themes",
            SettingsTab::ControllerDiscord => "Controller & Discord",
            SettingsTab::Updates => "Updates & Sync",
            SettingsTab::Paths => "Game Paths & Finder",
            SettingsTab::Accessibility => "Accessibility",
        }
    }
}

#[derive(Debug, Clone, Default)]
struct GamePathsUiState {
    game_dir: String,
    game_dir_ok: bool,
    has_game_exe: bool,
    has_shaders_rpf: bool,
    has_cover_art: bool,
    active_runner_name: String,
    active_executable: String,
    custom_executable_override: Option<String>,
    executable_override_exists: bool,
}

#[derive(Default)]
pub struct SettingsView {
    pub active_tab: SettingsTab,
    loaded: bool,
    loading: bool,

    // Build info & themes
    build_info: Option<BuildInfo>,
    themes: Vec<ThemeSummary>,
    themes_dir: String,

    // Controller & Discord
    discord_status: DiscordStatusSnapshot,
    discord_client_id_input: String,
    discord_client_id_synced: bool,

    // Updates & Sync
    checking_update: bool,
    applying_update: bool,
    update_check: Option<LauncherUpdateCheck>,

    // Game Paths & Permission-Gated Auto-Finder
    game_paths: GamePathsUiState,
    game_dir_input: String,
    exe_override_input: String,
    paths_synced: bool,
    scan_preview_roots: Vec<ScanRootInfo>,
    scan_max_depth: usize,
    scan_skipped_dirs: Vec<String>,
    pub scan_permission_modal_open: bool,
    scanning: bool,
    scan_result: Option<ScanResult>,
}

impl SettingsView {
    pub fn close_active_modal(&mut self) -> bool {
        if self.scan_permission_modal_open {
            self.scan_permission_modal_open = false;
            return true;
        }
        false
    }

    fn request_refresh(&mut self, state: &SharedAppState) {
        self.loading = true;
        state
            .rpc
            .call("settings:get_state", "settings:get_state", json!({}));
    }

    fn apply_state_payload(&mut self, val: &Value, state: &mut SharedAppState) {
        self.loading = false;
        self.loaded = true;

        if let Some(bi) = val.get("build_info") {
            if let Ok(parsed) = serde_json::from_value::<BuildInfo>(bi.clone()) {
                self.build_info = Some(parsed);
            }
        }
        if let Some(arr) = val.get("themes") {
            if let Ok(list) = serde_json::from_value::<Vec<ThemeSummary>>(arr.clone()) {
                self.themes = list;
            }
        }
        if let Some(td) = val.get("themes_dir").and_then(|v| v.as_str()) {
            self.themes_dir = td.to_string();
        }
        if let Some(p) = val.get("prefs") {
            if let Some(t) = p.get("active_theme").and_then(|v| v.as_str()) {
                state.prefs.active_theme = t.to_string();
            }
            if let Some(b) = p.get("controller_nav_enabled").and_then(|v| v.as_bool()) {
                state.prefs.controller_nav_enabled = b;
            }
            if let Some(b) = p.get("discord_rpc_enabled").and_then(|v| v.as_bool()) {
                state.prefs.discord_rpc_enabled = b;
            }
            if let Some(cid) = p.get("discord_client_id").and_then(|v| v.as_str()) {
                state.prefs.discord_client_id = cid.to_string();
                if !self.discord_client_id_synced {
                    self.discord_client_id_input = cid.to_string();
                    self.discord_client_id_synced = true;
                }
            }
            if let Some(b) = p.get("auto_update_enabled").and_then(|v| v.as_bool()) {
                state.prefs.auto_update_enabled = b;
            }
            if let Some(b) = p.get("mod_online_update_checks").and_then(|v| v.as_bool()) {
                state.prefs.mod_online_update_checks = b;
            }
            if let Some(b) = p.get("portwatch_enabled").and_then(|v| v.as_bool()) {
                state.prefs.portwatch_enabled = b;
            }
            if let Some(s) = p.get("portwatch_update_interval").and_then(|v| v.as_str()) {
                state.prefs.portwatch_update_interval = s.to_string();
            }
            if let Some(s) = p.get("ultrawide_layout_mode").and_then(|v| v.as_str()) {
                state.prefs.ultrawide_layout_mode = s.to_string();
            }
            state.prefs.custom_executable_override = p
                .get("custom_executable_override")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
        }

        if let Some(ds) = val.get("discord_status") {
            if let Ok(snap) = serde_json::from_value::<DiscordStatusSnapshot>(ds.clone()) {
                self.discord_status = snap;
            }
        }
        if let Some(uc) = val.get("last_update_check") {
            if !uc.is_null() {
                if let Ok(parsed) = serde_json::from_value::<LauncherUpdateCheck>(uc.clone()) {
                    if parsed.update_available {
                        state.launcher_update_tag = parsed.latest_tag.clone();
                    }
                    self.update_check = Some(parsed);
                }
            }
        }

        if let Some(gp) = val.get("game_paths") {
            self.apply_game_paths_json(gp, !self.paths_synced);
            self.paths_synced = true;
        }

        if let Some(sp) = val.get("scan_preview") {
            if let Some(roots) = sp.get("roots") {
                if let Ok(list) = serde_json::from_value::<Vec<ScanRootInfo>>(roots.clone()) {
                    self.scan_preview_roots = list;
                }
            }
            self.scan_max_depth = sp
                .get("max_depth")
                .and_then(|v| v.as_u64())
                .unwrap_or(3) as usize;
            if let Some(sk) = sp.get("skipped_dirs").and_then(|v| v.as_array()) {
                self.scan_skipped_dirs = sk
                    .iter()
                    .filter_map(|v| v.as_str().map(|s| s.to_string()))
                    .collect();
            }
        }

        // Handle automated screenshot states deterministically
        if let Some(ref sc_state) = state.screenshot_state {
            match sc_state.as_str() {
                "paths" | "finder" => {
                    self.active_tab = SettingsTab::Paths;
                }
                "scan_permission" => {
                    self.active_tab = SettingsTab::Paths;
                    self.scan_permission_modal_open = true;
                }
                "accessibility" => {
                    self.active_tab = SettingsTab::Accessibility;
                }
                "updates" => {
                    self.active_tab = SettingsTab::Updates;
                }
                "controller" | "discord" => {
                    self.active_tab = SettingsTab::ControllerDiscord;
                }
                _ => {}
            }
        }

        state.view_ready_for_screenshot = true;
    }

    fn apply_game_paths_json(&mut self, gp: &Value, sync_inputs: bool) {
        self.game_paths = GamePathsUiState {
            game_dir: gp
                .get("game_dir")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            game_dir_ok: gp
                .get("game_dir_ok")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            has_game_exe: gp
                .get("has_game_exe")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            has_shaders_rpf: gp
                .get("has_shaders_rpf")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            has_cover_art: gp
                .get("has_cover_art")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            active_runner_name: gp
                .get("active_runner_name")
                .and_then(|v| v.as_str())
                .unwrap_or("Hustler — Current Install")
                .to_string(),
            active_executable: gp
                .get("active_executable")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            custom_executable_override: gp
                .get("custom_executable_override")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
            executable_override_exists: gp
                .get("executable_override_exists")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
        };
        if sync_inputs {
            self.game_dir_input = self.game_paths.game_dir.clone();
            self.exe_override_input = self
                .game_paths
                .custom_executable_override
                .clone()
                .unwrap_or_default();
        }
    }

    fn render_themes_tab(&mut self, ui: &mut egui::Ui, state: &mut SharedAppState) {
        // 1. Live Palette Preview + Custom Theme Import / Export Bar
        widgets::accent_card(ui, theme::accent_pink(), |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                widgets::section_header(
                    ui,
                    "Custom Themes Loader",
                    Some("Live-skins every surface, Left Rail, CTA gradient, and Windows 11 DWM titlebar with zero idle CPU."),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if widgets::ghost_button(ui, "Open Themes Folder").clicked() {
                        state.rpc.call(
                            "settings:reveal_themes",
                            "app:reveal_in_explorer",
                            json!({ "path": self.themes_dir }),
                        );
                    }
                    if widgets::secondary_button(ui, "Export Template...").clicked() {
                        state.rpc.call(
                            "settings:export_theme",
                            "settings:export_theme_template",
                            json!({
                                "theme_id": state.prefs.active_theme,
                                "pick_destination": true
                            }),
                        );
                    }
                    if widgets::accent_button(ui, "Import Theme (.json)...", BadgeTone::Teal)
                        .clicked()
                    {
                        state.rpc.call(
                            "settings:pick_theme_file",
                            "app:pick_file",
                            json!({
                                "title": "Import GTA6HUST Custom Theme (.json)",
                                "directory": self.themes_dir,
                                "filters": [{ "name": "GTA6HUST Theme JSON", "extensions": ["json"] }]
                            }),
                        );
                    }
                });
            });

            ui.add_space(10.0);

            // Live active palette swatch preview strip
            let p = theme::active_palette();
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
                for (label, color) in [
                    ("Canvas", p.bg_canvas),
                    ("Rail / Titlebar", p.titlebar_bg),
                    ("Surface", p.bg_surface_2),
                    ("Primary", p.accent_pink),
                    ("Coral", p.accent_coral),
                    ("Gold", p.accent_gold),
                    ("Teal", p.accent_teal),
                    ("Mint", p.accent_mint),
                ] {
                    Frame::new()
                        .fill(theme::bg_input())
                        .stroke(Stroke::new(1.0, theme::border_subtle()))
                        .corner_radius(CornerRadius::same(7))
                        .inner_margin(Margin::symmetric(8, 4))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let (r, _) =
                                    ui.allocate_exact_size(Vec2::splat(13.0), Sense::hover());
                                ui.painter().rect_filled(r, CornerRadius::same(3), color);
                                ui.painter().rect_stroke(
                                    r,
                                    CornerRadius::same(3),
                                    Stroke::new(1.0, theme::border_strong()),
                                    StrokeKind::Inside,
                                );
                                ui.label(
                                    RichText::new(label)
                                        .font(theme::font_body(11.5))
                                        .color(theme::text_secondary()),
                                );
                            });
                        });
                }
            });
        });

        ui.add_space(10.0);

        // 2. Theme Swatch Cards (2-column grid)
        let active_id = state.prefs.active_theme.clone();
        let themes_snapshot = self.themes.clone();
        let cols = if ui.available_width() >= 760.0 { 2 } else { 1 };
        let card_w = ((ui.available_width() - (cols as f32 - 1.0) * 10.0) / cols as f32).max(280.0);

        for row in themes_snapshot.chunks(cols) {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                for item in row {
                    let is_active = item.id.eq_ignore_ascii_case(&active_id);
                    let border_col = if is_active {
                        theme::accent_pink()
                    } else {
                        theme::border_subtle()
                    };
                    Frame::new()
                        .fill(theme::bg_surface_1())
                        .stroke(Stroke::new(if is_active { 1.5 } else { 1.0 }, border_col))
                        .corner_radius(CornerRadius::same(theme::RADIUS_MD))
                        .inner_margin(Margin::same(12))
                        .show(ui, |ui| {
                            ui.vertical(|ui| {
                                let inner_w = (card_w - 26.0).max(240.0);
                                ui.set_width(inner_w);
                                ui.set_min_height(114.0);

                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(&item.name)
                                            .font(theme::font_semibold(13.5))
                                            .color(theme::text_primary()),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if is_active {
                                                widgets::pill_badge(ui, "Active", BadgeTone::Mint);
                                            }
                                            if item.builtin {
                                                widgets::pill_badge(
                                                    ui,
                                                    "Built-In",
                                                    BadgeTone::Neutral,
                                                );
                                            } else {
                                                widgets::pill_badge(
                                                    ui,
                                                    "Custom JSON",
                                                    BadgeTone::Teal,
                                                );
                                            }
                                        },
                                    );
                                });

                                ui.add_space(6.0);
                                paint_theme_swatch_bar(ui, &item.colors);
                                ui.add_space(6.0);

                                let desc = if item.description.is_empty() {
                                    format!("By {}", item.author)
                                } else {
                                    item.description.clone()
                                };
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(desc)
                                            .font(theme::font_body(11.5))
                                            .color(theme::text_muted()),
                                    )
                                    .wrap(),
                                );

                                ui.add_space(8.0);
                                ui.horizontal(|ui| {
                                    if is_active {
                                        ui.add_enabled(
                                            false,
                                            egui::Button::new(
                                                RichText::new("Currently Applied")
                                                    .font(theme::font_semibold(12.0))
                                                    .color(theme::text_muted()),
                                            )
                                            .fill(theme::bg_surface_2())
                                            .corner_radius(CornerRadius::same(7)),
                                        );
                                    } else if widgets::accent_button(
                                        ui,
                                        "Apply Theme",
                                        BadgeTone::Pink,
                                    )
                                    .clicked()
                                    {
                                        state.rpc.call(
                                            "settings:apply_theme",
                                            "settings:apply_theme",
                                            json!({ "theme_id": item.id }),
                                        );
                                    }

                                    if !item.builtin {
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if widgets::danger_button(ui, "Delete").clicked() {
                                                    state.rpc.call(
                                                        "settings:delete_theme",
                                                        "settings:delete_custom_theme",
                                                        json!({ "theme_id": item.id }),
                                                    );
                                                }
                                            },
                                        );
                                    }
                                });
                            });
                        });
                }
            });
            ui.add_space(8.0);
        }

        // 3. Ultrawide Layout Mode Preference (synced with feat/ultrawide #155)
        ui.add_space(4.0);
        widgets::surface_card(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                widgets::section_header(
                    ui,
                    "Ultrawide Workspace Layout",
                    Some("Choose centered readability (1600 px max width) or edge-to-edge layout on 21:9 / 32:9 monitors."),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let mut mode = if state.prefs.ultrawide_layout_mode == "full_width" {
                        1u8
                    } else {
                        0u8
                    };
                    if widgets::segmented_control(
                        ui,
                        &mut mode,
                        &[(0, "Compact Centered"), (1, "Full-Width")],
                        true,
                    ) {
                        let next = if mode == 1 {
                            "full_width"
                        } else {
                            "compact_centered"
                        };
                        state.prefs.ultrawide_layout_mode = next.to_string();
                        state.rpc.call(
                            "settings:set_ultrawide_layout",
                            "settings:set_ultrawide_layout",
                            json!({ "mode": next }),
                        );
                    }
                });
            });
        });
    }

    fn render_controller_discord_tab(&mut self, ui: &mut egui::Ui, state: &mut SharedAppState) {
        // 1. Controller Navigation Card
        widgets::accent_card(ui, theme::accent_teal(), |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                widgets::section_header(
                    ui,
                    "Controller Navigation (XInput)",
                    Some("Navigate the entire launcher with an Xbox / XInput gamepad. Strictly foreground-only."),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let mut enabled = state.prefs.controller_nav_enabled;
                    if widgets::toggle_switch(ui, &mut enabled, true).changed() {
                        state.prefs.controller_nav_enabled = enabled;
                        state.rpc.call(
                            "settings:set_controller_nav",
                            "settings:set_controller_nav",
                            json!({ "enabled": enabled }),
                        );
                    }
                    let (badge_txt, badge_tone) = if !state.prefs.controller_nav_enabled {
                        ("OFF · 0.0% CPU".to_string(), BadgeTone::Muted)
                    } else if let Some(slot) = state.gamepad_connected_slot {
                        (format!("ON · Pad #{}", slot + 1), BadgeTone::Mint)
                    } else {
                        ("ON · No Pad Detected".to_string(), BadgeTone::Teal)
                    };
                    widgets::pill_badge(ui, &badge_txt, badge_tone);
                });
            });

            ui.add_space(10.0);

            // Button mapping legend grid
            Frame::new()
                .fill(theme::bg_input())
                .stroke(Stroke::new(1.0, theme::border_subtle()))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    egui::Grid::new("controller_nav_legend")
                        .num_columns(4)
                        .spacing(Vec2::new(14.0, 7.0))
                        .show(ui, |ui| {
                            let pairs = [
                                ("D-Pad / L-Stick", "Move Focus", "LB / RB", "Switch Left Rail Views"),
                                ("A Button", "Activate / Click", "B Button", "Back / Close Modal"),
                                ("R-Stick", "Smooth Vertical Scroll", "Y Button", "Quick Launch GTA VI"),
                            ];
                            for (k1, v1, k2, v2) in pairs {
                                let _ = widgets::keycap_chip(ui, k1, Some(theme::accent_teal()));
                                ui.label(
                                    RichText::new(v1)
                                        .font(theme::font_body(12.0))
                                        .color(theme::text_secondary()),
                                );
                                let _ = widgets::keycap_chip(ui, k2, Some(theme::accent_pink()));
                                ui.label(
                                    RichText::new(v2)
                                        .font(theme::font_body(12.0))
                                        .color(theme::text_secondary()),
                                );
                                ui.end_row();
                            }
                        });
                });

            ui.add_space(8.0);
            ui.label(
                RichText::new(
                    "Auto-pauses when the launcher is unfocused, while Key Capture modal is open, or while GTA VI is running. Consumes 0.0% idle CPU when OFF.",
                )
                .font(theme::font_body(11.5))
                .color(theme::text_muted()),
            );
        });

        ui.add_space(12.0);

        // 2. Discord Rich Presence Card
        widgets::accent_card(ui, theme::accent_violet(), |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                widgets::section_header(
                    ui,
                    "Discord Rich Presence (Native Win32 Named Pipe)",
                    Some("Connects directly to \\\\.\\pipe\\discord-ipc-0..9 with zero third-party SDKs or idle background threads when OFF."),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let mut enabled = state.prefs.discord_rpc_enabled;
                    if widgets::toggle_switch(ui, &mut enabled, true).changed() {
                        state.prefs.discord_rpc_enabled = enabled;
                        state.rpc.call(
                            "settings:set_discord_rpc",
                            "settings:set_discord_rpc",
                            json!({
                                "enabled": enabled,
                                "client_id": self.discord_client_id_input.trim()
                            }),
                        );
                    }
                    let (status_lbl, status_tone) = match self.discord_status.state {
                        DiscordStatusKind::Connected => ("Connected", BadgeTone::Mint),
                        DiscordStatusKind::Connecting => ("Connecting...", BadgeTone::Teal),
                        DiscordStatusKind::DiscordNotRunning => {
                            ("Discord Not Running", BadgeTone::Gold)
                        }
                        DiscordStatusKind::InvalidClientId => {
                            ("Invalid Client ID", BadgeTone::Crimson)
                        }
                        DiscordStatusKind::Error => ("Error", BadgeTone::Crimson),
                        DiscordStatusKind::Disabled => ("Disabled", BadgeTone::Muted),
                    };
                    widgets::pill_badge(ui, status_lbl, status_tone);
                });
            });

            ui.add_space(10.0);

            // Live status & presence preview box
            Frame::new()
                .fill(theme::bg_input())
                .stroke(Stroke::new(1.0, theme::border_subtle()))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("LIVE PRESENCE PREVIEW")
                                .font(theme::font_semibold(10.5))
                                .color(theme::text_muted()),
                        );
                        if let Some(ref user) = self.discord_status.username {
                            widgets::pill_badge(
                                ui,
                                &format!("User: {user}"),
                                BadgeTone::Violet,
                            );
                        }
                        if let Some(idx) = self.discord_status.pipe_index {
                            widgets::pill_badge(
                                ui,
                                &format!("discord-ipc-{idx}"),
                                BadgeTone::Neutral,
                            );
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if widgets::ghost_button(ui, "Refresh Status").clicked() {
                                state.rpc.call(
                                    "settings:discord_status",
                                    "settings:get_discord_status",
                                    json!({}),
                                );
                            }
                        });
                    });
                    ui.add_space(4.0);
                    let details = self
                        .discord_status
                        .activity_details
                        .as_deref()
                        .unwrap_or(if state.is_game_running() {
                            "Playing Grand Theft Auto VI"
                        } else {
                            "In Hustler Native Launcher"
                        });
                    let sub_state = self
                        .discord_status
                        .activity_state
                        .as_deref()
                        .unwrap_or("Automatically updates between Launcher views and active gameplay with elapsed timer");
                    ui.label(
                        RichText::new(details)
                            .font(theme::font_semibold(13.0))
                            .color(theme::text_primary()),
                    );
                    ui.label(
                        RichText::new(sub_state)
                            .font(theme::font_body(12.0))
                            .color(theme::text_secondary()),
                    );
                    if let Some(ref err) = self.discord_status.last_error {
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(err)
                                .font(theme::font_body(11.5))
                                .color(theme::accent_gold()),
                        );
                    }
                });

            ui.add_space(10.0);

            // Configurable Discord Application Client ID
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Discord Client ID:")
                        .font(theme::font_semibold(12.5))
                        .color(theme::text_secondary()),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut self.discord_client_id_input)
                        .hint_text(format!("Default ({DEFAULT_DISCORD_CLIENT_ID})"))
                        .font(theme::font_mono(12.0))
                        .desired_width(250.0),
                );
                if widgets::secondary_button(ui, "Save Client ID").clicked() {
                    state.rpc.call(
                        "settings:set_discord_rpc",
                        "settings:set_discord_rpc",
                        json!({
                            "enabled": state.prefs.discord_rpc_enabled,
                            "client_id": self.discord_client_id_input.trim()
                        }),
                    );
                }
                if !self.discord_client_id_input.trim().is_empty()
                    && widgets::ghost_button(ui, "Reset Default").clicked()
                {
                    self.discord_client_id_input.clear();
                    state.rpc.call(
                        "settings:set_discord_rpc",
                        "settings:set_discord_rpc",
                        json!({
                            "enabled": state.prefs.discord_rpc_enabled,
                            "client_id": ""
                        }),
                    );
                }
            });
            ui.add_space(3.0);
            ui.label(
                RichText::new(
                    "Leave blank to use the built-in default ID, or paste a 17-20 digit Application ID from the Discord Developer Portal.",
                )
                .font(theme::font_body(11.5))
                .color(theme::text_muted()),
            );
        });
    }

    fn render_updates_tab(&mut self, ui: &mut egui::Ui, state: &mut SharedAppState) {
        let running = state.is_game_running();

        // 1. Launcher Build Info & Auto-Updater Card
        widgets::accent_card(ui, theme::accent_gold(), |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                widgets::section_header(
                    ui,
                    "Launcher Build Info & Auto-Updates",
                    Some("Checks Jhill1203/GTA6HUST-Launcher GitHub Releases via native Win32 WinHTTP with PE64 + SHA-256 verification."),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let mut auto_upd = state.prefs.auto_update_enabled;
                    if widgets::toggle_switch(ui, &mut auto_upd, true).changed() {
                        state.prefs.auto_update_enabled = auto_upd;
                        state.rpc.call(
                            "settings:set_auto_update",
                            "settings:set_auto_update",
                            json!({ "enabled": auto_upd }),
                        );
                    }
                    ui.label(
                        RichText::new("Auto-Check on Startup")
                            .font(theme::font_semibold(12.0))
                            .color(theme::text_secondary()),
                    );
                });
            });

            ui.add_space(10.0);

            // Build metadata pills
            let bi = self.build_info.clone().unwrap_or_else(crate::services::settings::updater::build_info);
            ui.horizontal_wrapped(|ui| {
                widgets::pill_badge(ui, &format!("Version v{}", bi.version), BadgeTone::Pink);
                widgets::pill_badge(ui, &format!("Git {}", bi.git_sha), BadgeTone::Teal);
                widgets::pill_badge(ui, &format!("Built {}", bi.build_date_utc), BadgeTone::Neutral);
                widgets::pill_badge(ui, &bi.target_triple, BadgeTone::Muted);
            });

            ui.add_space(10.0);

            // Actions row
            ui.horizontal(|ui| {
                if self.checking_update {
                    widgets::loading_spinner_row(ui, "Checking GitHub Releases...");
                } else if widgets::accent_button(ui, "Check for Updates Now", BadgeTone::Gold)
                    .clicked()
                {
                    self.checking_update = true;
                    state.rpc.call(
                        "settings:check_update",
                        "settings:check_launcher_update",
                        json!({ "manual": true }),
                    );
                }

                if widgets::secondary_button(ui, "Open Release Page").clicked() {
                    let url = self
                        .update_check
                        .as_ref()
                        .and_then(|u| u.html_url.as_deref())
                        .unwrap_or(&bi.releases_url);
                    state.rpc.call(
                        "settings:open_release",
                        "settings:open_release_page",
                        json!({ "url": url }),
                    );
                }
            });

            if !state.prefs.auto_update_enabled {
                ui.add_space(6.0);
                ui.label(
                    RichText::new(
                        "Auto-Check is OFF: zero outbound launcher update checks occur at startup unless you click Check for Updates Now.",
                    )
                    .font(theme::font_body(11.5))
                    .color(theme::text_muted()),
                );
            }

            // Update check result panel
            if let Some(check) = self.update_check.clone() {
                ui.add_space(10.0);
                if let Some(ref err) = check.error {
                    widgets::callout_banner(
                        ui,
                        BadgeTone::Coral,
                        "Update Check Failed",
                        err,
                        None,
                    );
                } else if check.skipped {
                    widgets::callout_banner(
                        ui,
                        BadgeTone::Neutral,
                        "Auto-Update Check Skipped",
                        "Auto-Check on Startup is disabled. Click Check for Updates Now to query GitHub manually.",
                        None,
                    );
                } else if check.update_available {
                    let latest = check.latest_tag.as_deref().unwrap_or("New Release");
                    Frame::new()
                        .fill(BadgeTone::Mint.fill())
                        .stroke(Stroke::new(1.0, BadgeTone::Mint.border()))
                        .corner_radius(CornerRadius::same(9))
                        .inner_margin(Margin::same(12))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "Update Available: v{} -> {}",
                                        check.current_version, latest
                                    ))
                                    .font(theme::font_semibold(13.5))
                                    .color(theme::accent_mint()),
                                );
                                if check.expected_sha256.is_some() {
                                    widgets::pill_badge(ui, "SHA-256 Verified", BadgeTone::Teal);
                                }
                                if let Some(sz) = check.asset_size {
                                    widgets::pill_badge(
                                        ui,
                                        &format!("{:.1} MiB", sz as f64 / (1024.0 * 1024.0)),
                                        BadgeTone::Neutral,
                                    );
                                }
                            });

                            if let Some(ref notes) = check.changelog {
                                ui.add_space(6.0);
                                ScrollArea::vertical()
                                    .id_salt("update_changelog_scroll")
                                    .max_height(130.0)
                                    .show(ui, |ui| {
                                        ui.label(
                                            RichText::new(notes)
                                                .font(theme::font_mono(11.5))
                                                .color(theme::text_secondary()),
                                        );
                                    });
                            }

                            ui.add_space(8.0);
                            if let Some(ref dl_url) = check.download_url {
                                ui.horizontal(|ui| {
                                    if self.applying_update {
                                        widgets::loading_spinner_row(
                                            ui,
                                            "Downloading & verifying PE64 + SHA-256...",
                                        );
                                    } else {
                                        let can_apply = !running;
                                        if widgets::gradient_cta_button(
                                            ui,
                                            "Download & Apply Update",
                                            Some(if can_apply {
                                                "Downloads to .launcher\\updates, verifies PE64/SHA-256 & relaunches"
                                            } else {
                                                "Close GTA VI before updating launcher"
                                            }),
                                            Vec2::new(290.0, 42.0),
                                            can_apply,
                                        )
                                        .clicked()
                                        {
                                            self.applying_update = true;
                                            state.rpc.call(
                                                "settings:apply_update",
                                                "settings:apply_launcher_update",
                                                json!({
                                                    "download_url": dl_url,
                                                    "tag": latest,
                                                    "expected_sha256": check.expected_sha256,
                                                    "expected_size": check.asset_size,
                                                }),
                                            );
                                        }
                                    }
                                });
                            }
                        });
                } else {
                    let latest = check
                        .latest_tag
                        .as_deref()
                        .unwrap_or(&check.current_version);
                    widgets::callout_banner(
                        ui,
                        BadgeTone::Mint,
                        "Launcher Is Up to Date",
                        &format!(
                            "Installed v{} matches or exceeds latest release ({}).",
                            check.current_version, latest
                        ),
                        None,
                    );
                }
            }
        });

        ui.add_space(12.0);

        // 2. PortWatch VI & Mod Update Sync Cadence Card (#124 / #125)
        widgets::surface_card(ui, |ui| {
            ui.set_min_width(ui.available_width());
            widgets::section_header(
                ui,
                "PortWatch VI & Mod Update Sync",
                Some("Control how often PortWatch VI tracks community port updates while the launcher is open, plus online Mod update checks."),
            );
            ui.add_space(10.0);

            // PortWatch VI Live Tracking Toggle + Frequency ComboBox
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("PortWatch VI Live Tracking")
                        .font(theme::font_semibold(13.0))
                        .color(theme::text_primary()),
                );
                let mut pw_on = state.prefs.portwatch_enabled;
                if widgets::toggle_switch(ui, &mut pw_on, true).changed() {
                    state.prefs.portwatch_enabled = pw_on;
                    state.rpc.call(
                        "settings:set_portwatch",
                        "settings:set_portwatch_schedule",
                        json!({
                            "enabled": pw_on,
                            "interval": state.prefs.portwatch_update_interval
                        }),
                    );
                }
                ui.add_space(16.0);
                ui.label(
                    RichText::new("Update Frequency:")
                        .font(theme::font_body(12.5))
                        .color(theme::text_secondary()),
                );

                let current_iv = state.prefs.portwatch_update_interval.clone();
                let current_label = portwatch_interval_label(&current_iv);
                egui::ComboBox::from_id_salt("settings_portwatch_interval")
                    .selected_text(current_label)
                    .width(175.0)
                    .show_ui(ui, |ui| {
                        for (val, lbl) in [
                            ("manual", "Manual Only"),
                            ("1h", "Every 1 Hour"),
                            ("6h", "Every 6 Hours"),
                            ("12h", "Every 12 Hours"),
                            ("daily", "Daily (Default)"),
                            ("weekly", "Weekly"),
                        ] {
                            let selected = current_iv.eq_ignore_ascii_case(val);
                            if ui.selectable_label(selected, lbl).clicked() && !selected {
                                state.prefs.portwatch_update_interval = val.to_string();
                                state.rpc.call(
                                    "settings:set_portwatch",
                                    "settings:set_portwatch_schedule",
                                    json!({
                                        "enabled": state.prefs.portwatch_enabled,
                                        "interval": val
                                    }),
                                );
                            }
                        }
                    });
            });

            ui.add_space(10.0);
            ui.separator();
            ui.add_space(8.0);

            // Mod Online Update Checks quick toggle
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(
                        RichText::new("Mod Manager Online Update Checks")
                            .font(theme::font_semibold(13.0))
                            .color(theme::text_primary()),
                    );
                    ui.label(
                        RichText::new(
                            "When OFF, Mod Manager never sends outbound requests to GitHub / Forgejo endpoints.",
                        )
                        .font(theme::font_body(11.5))
                        .color(theme::text_muted()),
                    );
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let mut mod_upd = state.prefs.mod_online_update_checks;
                    if widgets::toggle_switch(ui, &mut mod_upd, true).changed() {
                        state.prefs.mod_online_update_checks = mod_upd;
                        state.rpc.call(
                            "settings:set_mod_updates",
                            "mods:set_online_updates_enabled",
                            json!({ "enabled": mod_upd }),
                        );
                    }
                    widgets::pill_badge(
                        ui,
                        if state.prefs.mod_online_update_checks {
                            "Online Checks ON"
                        } else {
                            "Offline Only"
                        },
                        if state.prefs.mod_online_update_checks {
                            BadgeTone::Teal
                        } else {
                            BadgeTone::Muted
                        },
                    );
                });
            });
        });
    }

    fn render_paths_tab(&mut self, ui: &mut egui::Ui, state: &mut SharedAppState) {
        let locked = state.is_game_running();

        // 1. Game Folder (`game-dir.txt`) Card
        widgets::accent_card(ui, theme::accent_mint(), |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                widgets::section_header(
                    ui,
                    "Game Folder (game-dir.txt)",
                    Some("Strictly read-only location containing game_scarlett_master.exe and shaders.rpf. Launcher never modifies files inside."),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    widgets::pill_badge(
                        ui,
                        if self.game_paths.game_dir_ok {
                            "Verified"
                        } else {
                            "Needs Folder"
                        },
                        if self.game_paths.game_dir_ok {
                            BadgeTone::Mint
                        } else {
                            BadgeTone::Crimson
                        },
                    );
                });
            });

            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                widgets::pill_badge(
                    ui,
                    if self.game_paths.has_game_exe {
                        "game_scarlett_master.exe OK"
                    } else {
                        "game_scarlett_master.exe Missing"
                    },
                    if self.game_paths.has_game_exe {
                        BadgeTone::Mint
                    } else {
                        BadgeTone::Crimson
                    },
                );
                widgets::pill_badge(
                    ui,
                    if self.game_paths.has_shaders_rpf {
                        "shaders.rpf OK"
                    } else {
                        "shaders.rpf Missing"
                    },
                    if self.game_paths.has_shaders_rpf {
                        BadgeTone::Mint
                    } else {
                        BadgeTone::Crimson
                    },
                );
                widgets::pill_badge(
                    ui,
                    if self.game_paths.has_cover_art {
                        "Cover Art Detected"
                    } else {
                        "No Cover Art"
                    },
                    if self.game_paths.has_cover_art {
                        BadgeTone::Teal
                    } else {
                        BadgeTone::Muted
                    },
                );
            });

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let input_w = (ui.available_width() - 295.0).max(220.0);
                ui.add_enabled(
                    !locked,
                    egui::TextEdit::singleline(&mut self.game_dir_input)
                        .hint_text(r"H:\Grand Theft Auto VI\game")
                        .font(theme::font_mono(12.0))
                        .desired_width(input_w),
                );
                if ui.add_enabled(!locked, egui::Button::new("Browse...")).clicked() {
                    state.rpc.call(
                        "settings:pick_game_folder",
                        "app:pick_folder",
                        json!({
                            "title": "Select Grand Theft Auto VI Game Folder",
                            "directory": self.game_dir_input
                        }),
                    );
                }
                if ui
                    .add_enabled(
                        !locked && !self.game_dir_input.trim().is_empty(),
                        egui::Button::new(
                            RichText::new("Apply")
                                .font(theme::font_semibold(12.0))
                                .color(theme::accent_mint()),
                        )
                        .fill(BadgeTone::Mint.fill())
                        .stroke(Stroke::new(1.0, BadgeTone::Mint.border())),
                    )
                    .clicked()
                {
                    state.rpc.call(
                        "settings:set_game_paths",
                        "settings:set_game_paths",
                        json!({ "game_dir": self.game_dir_input.trim() }),
                    );
                }
                if !self.game_paths.game_dir.is_empty()
                    && widgets::ghost_button(ui, "Reveal").clicked()
                {
                    state.rpc.call(
                        "settings:reveal_game_dir",
                        "app:reveal_in_explorer",
                        json!({ "path": self.game_paths.game_dir }),
                    );
                }
            });
        });

        ui.add_space(10.0);

        // 2. Runner Executable Path & Optional Custom Override Card
        widgets::accent_card(ui, theme::accent_teal(), |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                widgets::section_header(
                    ui,
                    "Runner Executable Path",
                    Some("Active Windows PC runner executable (e.g. bin\\larp.exe or vodka.exe) with optional custom override."),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if self.game_paths.custom_executable_override.is_some() {
                        widgets::pill_badge(
                            ui,
                            if self.game_paths.executable_override_exists {
                                "Custom Override Active"
                            } else {
                                "Override Missing"
                            },
                            if self.game_paths.executable_override_exists {
                                BadgeTone::Gold
                            } else {
                                BadgeTone::Crimson
                            },
                        );
                    } else {
                        widgets::pill_badge(ui, "Active Runner Default", BadgeTone::Teal);
                    }
                });
            });

            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("Active Runner ({}):", self.game_paths.active_runner_name))
                        .font(theme::font_body(12.0))
                        .color(theme::text_muted()),
                );
                ui.label(
                    RichText::new(&self.game_paths.active_executable)
                        .font(theme::font_mono(11.5))
                        .color(theme::text_primary()),
                );
            });

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let input_w = (ui.available_width() - 340.0).max(200.0);
                ui.add_enabled(
                    !locked,
                    egui::TextEdit::singleline(&mut self.exe_override_input)
                        .hint_text("Optional custom PC runner override (.exe, .cmd, .bat, .ps1)")
                        .font(theme::font_mono(12.0))
                        .desired_width(input_w),
                );
                if ui.add_enabled(!locked, egui::Button::new("Browse...")).clicked() {
                    state.rpc.call(
                        "settings:pick_exe_file",
                        "app:pick_file",
                        json!({
                            "title": "Select Custom PC Runner Executable",
                            "filters": [{
                                "name": "PC Runner Executables",
                                "extensions": ["exe", "cmd", "bat", "ps1"]
                            }]
                        }),
                    );
                }
                if ui
                    .add_enabled(
                        !locked && !self.exe_override_input.trim().is_empty(),
                        egui::Button::new(
                            RichText::new("Apply")
                                .font(theme::font_semibold(12.0))
                                .color(theme::accent_teal()),
                        )
                        .fill(BadgeTone::Teal.fill())
                        .stroke(Stroke::new(1.0, BadgeTone::Teal.border())),
                    )
                    .clicked()
                {
                    state.rpc.call(
                        "settings:set_game_paths",
                        "settings:set_game_paths",
                        json!({ "executable_override": self.exe_override_input.trim() }),
                    );
                }
                if self.game_paths.custom_executable_override.is_some()
                    && ui
                        .add_enabled(!locked, egui::Button::new("Reset Default"))
                        .clicked()
                {
                    self.exe_override_input.clear();
                    state.rpc.call(
                        "settings:set_game_paths",
                        "settings:set_game_paths",
                        json!({ "reset_executable_override": true }),
                    );
                }
            });

            ui.add_space(4.0);
            ui.label(
                RichText::new(
                    "Note: game_scarlett_master.exe is the Xbox console binary and belongs in Game Folder above — select a PC runner executable here.",
                )
                .font(theme::font_body(11.5))
                .color(theme::text_muted()),
            );
        });

        ui.add_space(10.0);

        // 3. Permission-Gated Auto-Finder Card
        widgets::accent_card(ui, theme::accent_pink(), |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                widgets::section_header(
                    ui,
                    "Permission-Gated Auto-Finder",
                    Some("Optionally scan local fixed/removable drives read-only (depth <= 3) to locate GTA VI game folders & PC runners."),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if self.scanning {
                        widgets::loading_spinner_row(ui, "Scanning local drives read-only...");
                    } else if widgets::accent_button(
                        ui,
                        "Auto-Find Game & Executable...",
                        BadgeTone::Pink,
                    )
                    .clicked()
                    {
                        // ALWAYS show explicit permission confirmation dialog BEFORE any disk scan!
                        self.scan_permission_modal_open = true;
                    }
                });
            });

            ui.add_space(6.0);
            ui.label(
                RichText::new(
                    "Zero disk scanning ever occurs until you explicitly review the target drives & roots and click Allow Read-Only Scan.",
                )
                .font(theme::font_body(11.5))
                .color(theme::text_muted()),
            );

            if let Some(res) = self.scan_result.clone() {
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    widgets::pill_badge(
                        ui,
                        &format!("{} Game Folder(s)", res.game_candidates.len()),
                        BadgeTone::Mint,
                    );
                    widgets::pill_badge(
                        ui,
                        &format!("{} Runner Exe(s)", res.executable_candidates.len()),
                        BadgeTone::Teal,
                    );
                    widgets::pill_badge(
                        ui,
                        &format!("{} dirs · {} ms", res.dirs_visited, res.elapsed_ms),
                        BadgeTone::Neutral,
                    );
                    if res.truncated {
                        widgets::pill_badge(ui, "Bounded Cap Reached", BadgeTone::Gold);
                    }
                });

                ui.add_space(8.0);
                if res.game_candidates.is_empty() && res.executable_candidates.is_empty() {
                    widgets::callout_banner(
                        ui,
                        BadgeTone::Neutral,
                        "No Candidates Found",
                        "No GTA VI game folders or PC runners were found within shallow depth <= 3. Use Browse above for custom paths.",
                        None,
                    );
                }

                if !res.game_candidates.is_empty() {
                    ui.label(
                        RichText::new("DISCOVERED GAME FOLDERS")
                            .font(theme::font_semibold(10.5))
                            .color(theme::text_muted()),
                    );
                    ui.add_space(4.0);
                    for cand in &res.game_candidates {
                        Frame::new()
                            .fill(theme::bg_input())
                            .stroke(Stroke::new(1.0, theme::border_subtle()))
                            .corner_radius(CornerRadius::same(7))
                            .inner_margin(Margin::symmetric(10, 7))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(&cand.path)
                                            .font(theme::font_mono(11.5))
                                            .color(theme::text_primary()),
                                    );
                                    if cand.valid {
                                        widgets::pill_badge(ui, "Valid", BadgeTone::Mint);
                                    } else {
                                        widgets::pill_badge(
                                            ui,
                                            "Missing shaders.rpf",
                                            BadgeTone::Gold,
                                        );
                                    }
                                    if cand.is_current {
                                        widgets::pill_badge(ui, "Current", BadgeTone::Teal);
                                    }
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if !cand.is_current
                                                && cand.valid
                                                && !locked
                                                && widgets::accent_button(
                                                    ui,
                                                    "Use Game Folder",
                                                    BadgeTone::Mint,
                                                )
                                                .clicked()
                                            {
                                                self.game_dir_input = cand.path.clone();
                                                state.rpc.call(
                                                    "settings:set_game_paths",
                                                    "settings:set_game_paths",
                                                    json!({ "game_dir": cand.path }),
                                                );
                                            }
                                        },
                                    );
                                });
                            });
                        ui.add_space(4.0);
                    }
                }

                if !res.executable_candidates.is_empty() {
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new("DISCOVERED PC RUNNER EXECUTABLES")
                            .font(theme::font_semibold(10.5))
                            .color(theme::text_muted()),
                    );
                    ui.add_space(4.0);
                    for cand in &res.executable_candidates {
                        Frame::new()
                            .fill(theme::bg_input())
                            .stroke(Stroke::new(1.0, theme::border_subtle()))
                            .corner_radius(CornerRadius::same(7))
                            .inner_margin(Margin::symmetric(10, 7))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(&cand.path)
                                            .font(theme::font_mono(11.5))
                                            .color(theme::text_primary()),
                                    );
                                    widgets::pill_badge(ui, &cand.runner_hint, BadgeTone::Neutral);
                                    if cand.is_current_active {
                                        widgets::pill_badge(ui, "Active", BadgeTone::Teal);
                                    }
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if !cand.is_current_override
                                                && !locked
                                                && widgets::accent_button(
                                                    ui,
                                                    "Use Override",
                                                    BadgeTone::Teal,
                                                )
                                                .clicked()
                                            {
                                                self.exe_override_input = cand.path.clone();
                                                state.rpc.call(
                                                    "settings:set_game_paths",
                                                    "settings:set_game_paths",
                                                    json!({ "executable_override": cand.path }),
                                                );
                                            }
                                        },
                                    );
                                });
                            });
                        ui.add_space(4.0);
                    }
                }
            }
        });
    }

    /// Clean plug-in seam for `@accessibility-specialist` (`views::accessibility_tab::render_accessibility_tab`).
    fn render_accessibility_tab_stub(&mut self, ui: &mut egui::Ui, _state: &mut SharedAppState) {
        widgets::accent_card(ui, theme::accent_teal(), |ui| {
            ui.set_min_width(ui.available_width());
            widgets::section_header(
                ui,
                "Accessibility Suite",
                Some("Colorblind palette adaptation, non-color semantic badges, UI scaling, high-contrast, focus outlines, reduced motion, and AccessKit screen reader support."),
            );
            ui.add_space(10.0);
            widgets::callout_banner(
                ui,
                BadgeTone::Teal,
                "Accessibility Module Seam Ready",
                "This tab connects directly to ThemePalette (BASE_PALETTE -> resolve_effective_palette -> AtomicU32 active slots) and renders accessibility_tab::render_accessibility_tab once merged.",
                None,
            );
        });
    }

    fn render_scan_permission_modal(&mut self, ctx: &egui::Context, state: &mut SharedAppState) {
        if !self.scan_permission_modal_open {
            return;
        }
        let screen = ctx.content_rect();

        // Opaque dark scrim (`Order::Middle`)
        Area::new(Id::unique("settings_scan_perm_scrim"))
            .fixed_pos(screen.min)
            .order(Order::Middle)
            .interactable(true)
            .show(ctx, |ui| {
                let (_, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
                ui.painter().rect_filled(
                    screen,
                    CornerRadius::ZERO,
                    Color32::from_black_alpha(190),
                );
                if resp.clicked() {
                    self.scan_permission_modal_open = false;
                }
            });

        // Foreground permission confirmation modal (`Order::Foreground`, `.fade_in(false)`)
        let modal_w = (screen.width() - 80.0).clamp(480.0, 660.0);
        Area::new(Id::unique("settings_scan_perm_modal"))
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .order(Order::Foreground)
            .fade_in(false)
            .show(ctx, |ui| {
                Frame::new()
                    .fill(theme::bg_surface_1())
                    .stroke(Stroke::new(1.4, theme::border_pink_glow()))
                    .corner_radius(CornerRadius::same(theme::RADIUS_LG))
                    .inner_margin(Margin::same(18))
                    .show(ui, |ui| {
                        ui.set_width(modal_w);

                        ui.horizontal(|ui| {
                            widgets::pill_badge(ui, "PERMISSION REQUIRED", BadgeTone::Gold);
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new("Read-Only Local Drive Auto-Finder")
                                    .font(theme::font_display(16.5))
                                    .color(theme::text_primary()),
                            );
                        });
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new(
                                "GTA6HUST Launcher will NEVER scan your drives without permission. If you approve below, the launcher will perform a strictly read-only, bounded shallow search (depth <= 3, max 8 seconds) to find GTA VI game folders (game_scarlett_master.exe + shaders.rpf) and PC runners (larp.exe / vodka.exe).",
                            )
                            .font(theme::font_body(12.5))
                            .color(theme::text_secondary()),
                        );

                        ui.add_space(10.0);
                        ui.label(
                            RichText::new(format!(
                                "LOCAL ROOTS TO INSPECT READ-ONLY (DEPTH <= {}):",
                                self.scan_max_depth.max(3)
                            ))
                            .font(theme::font_semibold(10.5))
                            .color(theme::accent_teal()),
                        );
                        ui.add_space(4.0);

                        Frame::new()
                            .fill(theme::bg_input())
                            .stroke(Stroke::new(1.0, theme::border_subtle()))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::same(10))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ScrollArea::vertical()
                                    .id_salt("scan_perm_roots_scroll")
                                    .max_height(155.0)
                                    .auto_shrink([false, false])
                                    .show(ui, |ui| {
                                        ui.set_min_width(ui.available_width());
                                        if self.scan_preview_roots.is_empty() {
                                            ui.label(
                                                RichText::new("Local fixed/removable drive roots & common game folders")
                                                    .font(theme::font_mono(11.5))
                                                    .color(theme::text_secondary()),
                                            );
                                        } else {
                                            for root in &self.scan_preview_roots {
                                                ui.horizontal(|ui| {
                                                    ui.label(
                                                        RichText::new(&root.path)
                                                            .font(theme::font_mono(11.5))
                                                            .color(theme::text_primary()),
                                                    );
                                                    ui.label(
                                                        RichText::new(format!("— {}", root.label))
                                                            .font(theme::font_body(11.0))
                                                            .color(theme::text_muted()),
                                                    );
                                                });
                                            }
                                        }
                                    });
                            });

                        ui.add_space(8.0);
                        ui.label(
                            RichText::new(
                                "Explicitly skipped: Windows\\, $Recycle.Bin\\, System Volume Information\\, ProgramData\\, node_modules\\, .git\\, backups\\, network drives, and NTFS junctions/symlinks.",
                            )
                            .font(theme::font_body(11.5))
                            .color(theme::text_muted()),
                        );

                        ui.add_space(14.0);
                        ui.horizontal(|ui| {
                            if widgets::secondary_button(ui, "Cancel").clicked() {
                                self.scan_permission_modal_open = false;
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if widgets::gradient_cta_button(
                                        ui,
                                        "Allow Read-Only Scan",
                                        None,
                                        Vec2::new(205.0, 36.0),
                                        true,
                                    )
                                    .clicked()
                                    {
                                        self.scan_permission_modal_open = false;
                                        self.scanning = true;
                                        state.rpc.call(
                                            "settings:scan_for_game",
                                            "settings:scan_for_game",
                                            json!({ "permission_granted": true }),
                                        );
                                    }
                                },
                            );
                        });
                    });
            });
    }
}

impl LauncherView for SettingsView {
    fn on_enter(&mut self, state: &mut SharedAppState) {
        if let Some(sub) = state.take_requested_subtab(crate::native_ui::state::Route::Settings) {
            self.active_tab = match sub.as_str() {
                "themes" => SettingsTab::Themes,
                "controller" | "discord" => SettingsTab::ControllerDiscord,
                "updates" | "portwatch" => SettingsTab::Updates,
                "paths" | "finder" => SettingsTab::Paths,
                "accessibility" | "a11y" => SettingsTab::Accessibility,
                _ => self.active_tab,
            };
        }
        self.request_refresh(state);
    }

    fn on_leave(&mut self, _state: &mut SharedAppState) {
        self.scan_permission_modal_open = false;
        self.scan_result = None;
        self.scan_preview_roots.clear();
        self.scan_preview_roots.shrink_to_fit();
        self.scan_skipped_dirs.clear();
        self.scan_skipped_dirs.shrink_to_fit();
    }

    fn on_event(&mut self, event: &str, payload: &Value, _state: &mut SharedAppState) {
        if event == "discord_rpc_status" {
            if let Ok(snap) = serde_json::from_value::<DiscordStatusSnapshot>(payload.clone()) {
                self.discord_status = snap;
            }
        }
    }

    fn on_rpc_response(&mut self, msg: &RpcResponseMsg, state: &mut SharedAppState) -> bool {
        match msg.tag.as_str() {
            "settings:get_state" => {
                match &msg.result {
                    Ok(val) => self.apply_state_payload(val, state),
                    Err(err) => {
                        self.loading = false;
                        state.push_toast(
                            BadgeTone::Crimson,
                            "Settings Load Failed",
                            &err.message,
                        );
                    }
                }
                true
            }
            "settings:apply_theme" => {
                match &msg.result {
                    Ok(val) => {
                        if let Some(id) = val.get("active_theme").and_then(|v| v.as_str()) {
                            state.prefs.active_theme = id.to_string();
                        }
                        let name = val
                            .pointer("/theme/name")
                            .and_then(|v| v.as_str())
                            .unwrap_or("Theme");
                        state.push_toast(
                            BadgeTone::Mint,
                            "Theme Applied",
                            format!("Switched live to {name}."),
                        );
                    }
                    Err(err) => {
                        state.push_toast(BadgeTone::Crimson, "Theme Error", &err.message);
                    }
                }
                true
            }
            "settings:pick_theme_file" => {
                if let Ok(val) = &msg.result {
                    if let Some(path) = val.get("path").and_then(|v| v.as_str()) {
                        state.rpc.call(
                            "settings:import_theme",
                            "settings:import_theme_file",
                            json!({ "path": path, "apply": true }),
                        );
                    }
                }
                true
            }
            "settings:import_theme" => {
                match &msg.result {
                    Ok(val) => {
                        if let Some(arr) = val.get("themes") {
                            if let Ok(list) = serde_json::from_value::<Vec<ThemeSummary>>(arr.clone())
                            {
                                self.themes = list;
                            }
                        }
                        if let Some(id) = val.pointer("/imported/id").and_then(|v| v.as_str()) {
                            state.prefs.active_theme = id.to_string();
                        }
                        let name = val
                            .pointer("/imported/name")
                            .and_then(|v| v.as_str())
                            .unwrap_or("Custom Theme");
                        state.push_toast(
                            BadgeTone::Mint,
                            "Custom Theme Imported",
                            format!("Loaded and applied `{name}`."),
                        );
                    }
                    Err(err) => {
                        state.push_toast(
                            BadgeTone::Crimson,
                            "Theme Import Failed",
                            &err.message,
                        );
                    }
                }
                true
            }
            "settings:export_theme" => {
                match &msg.result {
                    Ok(val) => {
                        if !val.get("cancelled").and_then(|v| v.as_bool()).unwrap_or(false) {
                            let p = val.get("path").and_then(|v| v.as_str()).unwrap_or("");
                            state.push_toast(
                                BadgeTone::Teal,
                                "Theme Template Exported",
                                format!("Saved JSON template to {p}"),
                            );
                        }
                    }
                    Err(err) => {
                        state.push_toast(BadgeTone::Crimson, "Export Failed", &err.message);
                    }
                }
                true
            }
            "settings:delete_theme" => {
                match &msg.result {
                    Ok(val) => {
                        if let Some(arr) = val.get("themes") {
                            if let Ok(list) = serde_json::from_value::<Vec<ThemeSummary>>(arr.clone())
                            {
                                self.themes = list;
                            }
                        }
                        if let Some(active) = val.get("active_theme").and_then(|v| v.as_str()) {
                            state.prefs.active_theme = active.to_string();
                        }
                        state.push_toast(
                            BadgeTone::Gold,
                            "Custom Theme Deleted",
                            "Removed custom JSON theme from .launcher\\themes.",
                        );
                    }
                    Err(err) => {
                        state.push_toast(BadgeTone::Crimson, "Delete Failed", &err.message);
                    }
                }
                true
            }
            "settings:set_controller_nav" => {
                match &msg.result {
                    Ok(val) => {
                        if let Some(on) =
                            val.get("controller_nav_enabled").and_then(|v| v.as_bool())
                        {
                            state.prefs.controller_nav_enabled = on;
                            state.push_toast(
                                if on { BadgeTone::Teal } else { BadgeTone::Neutral },
                                "Controller Navigation",
                                if on {
                                    "Foreground XInput navigation enabled."
                                } else {
                                    "Controller navigation disabled (0.0% idle CPU)."
                                },
                            );
                        }
                    }
                    Err(err) => {
                        state.push_toast(BadgeTone::Crimson, "Save Failed", &err.message);
                    }
                }
                true
            }
            "settings:set_discord_rpc" => {
                match &msg.result {
                    Ok(val) => {
                        if let Some(on) = val.get("discord_rpc_enabled").and_then(|v| v.as_bool()) {
                            state.prefs.discord_rpc_enabled = on;
                        }
                        if let Some(st) = val.get("status") {
                            if let Ok(snap) =
                                serde_json::from_value::<DiscordStatusSnapshot>(st.clone())
                            {
                                self.discord_status = snap;
                            }
                        }
                        state.push_toast(
                            BadgeTone::Violet,
                            "Discord Rich Presence",
                            if state.prefs.discord_rpc_enabled {
                                "Discord IPC presence active."
                            } else {
                                "Disconnected cleanly from Discord IPC."
                            },
                        );
                    }
                    Err(err) => {
                        state.push_toast(
                            BadgeTone::Crimson,
                            "Discord RPC Error",
                            &err.message,
                        );
                    }
                }
                true
            }
            "settings:discord_status" => {
                if let Ok(val) = &msg.result {
                    if let Ok(snap) = serde_json::from_value::<DiscordStatusSnapshot>(val.clone()) {
                        self.discord_status = snap;
                    }
                }
                true
            }
            "settings:check_update" => {
                self.checking_update = false;
                match &msg.result {
                    Ok(val) => {
                        if let Ok(parsed) =
                            serde_json::from_value::<LauncherUpdateCheck>(val.clone())
                        {
                            if parsed.update_available {
                                state.launcher_update_tag = parsed.latest_tag.clone();
                                state.push_toast(
                                    BadgeTone::Mint,
                                    "Launcher Update Available",
                                    format!(
                                        "Release {} is available on GitHub.",
                                        parsed.latest_tag.as_deref().unwrap_or("new")
                                    ),
                                );
                            } else if parsed.error.is_none() && !parsed.skipped {
                                state.launcher_update_tag = None;
                                state.push_toast(
                                    BadgeTone::Teal,
                                    "Up to Date",
                                    format!("You are running v{}.", parsed.current_version),
                                );
                            }
                            self.update_check = Some(parsed);
                        }
                    }
                    Err(err) => {
                        state.push_toast(
                            BadgeTone::Crimson,
                            "Update Check Failed",
                            &err.message,
                        );
                    }
                }
                true
            }
            "settings:set_auto_update" => {
                if let Ok(val) = &msg.result {
                    if let Some(on) = val.get("auto_update_enabled").and_then(|v| v.as_bool()) {
                        state.prefs.auto_update_enabled = on;
                    }
                }
                true
            }
            "settings:apply_update" => {
                self.applying_update = false;
                match &msg.result {
                    Ok(_) => {
                        state.push_toast(
                            BadgeTone::Mint,
                            "Applying Update",
                            "Verified update staged — restarting launcher...",
                        );
                    }
                    Err(err) => {
                        state.push_toast(
                            BadgeTone::Crimson,
                            "Update Apply Failed",
                            &err.message,
                        );
                    }
                }
                true
            }
            "settings:pick_game_folder" => {
                if let Ok(val) = &msg.result {
                    if let Some(path) = val.get("path").and_then(|v| v.as_str()) {
                        self.game_dir_input = path.to_string();
                        state.rpc.call(
                            "settings:set_game_paths",
                            "settings:set_game_paths",
                            json!({ "game_dir": path }),
                        );
                    }
                }
                true
            }
            "settings:pick_exe_file" => {
                if let Ok(val) = &msg.result {
                    if let Some(path) = val.get("path").and_then(|v| v.as_str()) {
                        self.exe_override_input = path.to_string();
                        state.rpc.call(
                            "settings:set_game_paths",
                            "settings:set_game_paths",
                            json!({ "executable_override": path }),
                        );
                    }
                }
                true
            }
            "settings:set_game_paths" => {
                match &msg.result {
                    Ok(val) => {
                        if let Some(gp) = val.get("game_paths") {
                            self.apply_game_paths_json(gp, true);
                        }
                        state.refresh_global_state();
                        state.push_toast(
                            BadgeTone::Mint,
                            "Game Paths Updated",
                            "Saved validated path settings cleanly.",
                        );
                    }
                    Err(err) => {
                        state.push_toast(
                            BadgeTone::Crimson,
                            "Invalid Path",
                            &err.message,
                        );
                    }
                }
                true
            }
            "settings:scan_for_game" => {
                self.scanning = false;
                match &msg.result {
                    Ok(val) => {
                        if let Ok(res) = serde_json::from_value::<ScanResult>(val.clone()) {
                            let summary = format!(
                                "Found {} game folder(s) & {} PC runner(s) in {} ms.",
                                res.game_candidates.len(),
                                res.executable_candidates.len(),
                                res.elapsed_ms
                            );
                            self.scan_result = Some(res);
                            state.push_toast(BadgeTone::Teal, "Auto-Finder Complete", summary);
                        }
                    }
                    Err(err) => {
                        state.push_toast(BadgeTone::Crimson, "Scan Failed", &err.message);
                    }
                }
                true
            }
            "settings:set_portwatch" => {
                match &msg.result {
                    Ok(val) => {
                        if let Some(en) = val.get("portwatch_enabled").and_then(|v| v.as_bool()) {
                            state.prefs.portwatch_enabled = en;
                        }
                        if let Some(iv) =
                            val.get("portwatch_update_interval").and_then(|v| v.as_str())
                        {
                            state.prefs.portwatch_update_interval = iv.to_string();
                        }
                        state.push_toast(
                            BadgeTone::Teal,
                            "PortWatch Schedule Saved",
                            format!(
                                "Live Tracking: {} · Frequency: {}",
                                if state.prefs.portwatch_enabled { "ON" } else { "OFF" },
                                portwatch_interval_label(&state.prefs.portwatch_update_interval)
                            ),
                        );
                    }
                    Err(err) => {
                        state.push_toast(BadgeTone::Crimson, "Schedule Error", &err.message);
                    }
                }
                true
            }
            "settings:set_mod_updates" | "settings:set_ultrawide_layout" | "settings:open_release"
            | "settings:reveal_themes" | "settings:reveal_game_dir" => {
                if let Err(err) = &msg.result {
                    state.push_toast(BadgeTone::Crimson, "Action Failed", &err.message);
                }
                true
            }
            _ => false,
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, state: &mut SharedAppState) {
        if !self.loaded && !self.loading {
            self.request_refresh(state);
        }

        // Top View Header
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(
                    RichText::new("Settings")
                        .font(theme::font_display(22.0))
                        .color(theme::text_primary()),
                );
                ui.label(
                    RichText::new(
                        "Custom themes, foreground XInput navigation, Discord IPC presence, verified auto-updates, and permission-gated game finder.",
                    )
                    .font(theme::font_body(12.5))
                    .color(theme::text_muted()),
                );
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if widgets::secondary_button(ui, "Refresh").clicked() {
                    self.request_refresh(state);
                }
                let ver_label = format!("v{}", env!("CARGO_PKG_VERSION"));
                widgets::pill_badge(ui, &ver_label, BadgeTone::Pink);
            });
        });

        ui.add_space(10.0);

        // Settings Tab Bar
        Frame::new()
            .fill(theme::bg_input())
            .stroke(Stroke::new(1.0, theme::border_subtle()))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::same(4))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for &tab in SettingsTab::ALL {
                        let selected = self.active_tab == tab;
                        let fill = if selected {
                            theme::with_alpha(theme::accent_pink(), 52)
                        } else {
                            Color32::TRANSPARENT
                        };
                        let stroke = if selected {
                            Stroke::new(1.0, theme::with_alpha(theme::accent_pink(), 170))
                        } else {
                            Stroke::NONE
                        };
                        let text_col = if selected {
                            theme::text_primary()
                        } else {
                            theme::text_secondary()
                        };
                        let resp = ui.add(
                            egui::Button::new(
                                RichText::new(tab.label())
                                    .font(theme::font_semibold(12.5))
                                    .color(text_col),
                            )
                            .fill(fill)
                            .stroke(stroke)
                            .corner_radius(CornerRadius::same(7)),
                        );
                        if resp.clicked() {
                            self.active_tab = tab;
                        }
                    }
                });
            });

        ui.add_space(12.0);

        if self.loading && !self.loaded {
            widgets::loading_spinner_row(ui, "Loading launcher settings...");
            return;
        }

        ScrollArea::vertical()
            .id_salt("settings_main_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                match self.active_tab {
                    SettingsTab::Themes => self.render_themes_tab(ui, state),
                    SettingsTab::ControllerDiscord => self.render_controller_discord_tab(ui, state),
                    SettingsTab::Updates => self.render_updates_tab(ui, state),
                    SettingsTab::Paths => self.render_paths_tab(ui, state),
                    SettingsTab::Accessibility => self.render_accessibility_tab_stub(ui, state),
                }
                ui.add_space(16.0);
            });

        // Permission confirmation dialog (strictly Foreground over Middle scrim)
        let ctx = ui.ctx().clone();
        self.render_scan_permission_modal(&ctx, state);
    }
}

fn paint_theme_swatch_bar(ui: &mut egui::Ui, colors: &theme::ThemeColorsJson) {
    let parse_or = |opt: &Option<String>, fallback: Color32| -> Color32 {
        opt.as_deref()
            .and_then(|s| theme::parse_hex_color(s).ok())
            .unwrap_or(fallback)
    };
    let d = theme::ThemePalette::vice_noir();
    let swatches = [
        parse_or(&colors.bg_canvas, d.bg_canvas),
        parse_or(&colors.bg_rail, d.bg_rail),
        parse_or(&colors.bg_surface_2, d.bg_surface_2),
        parse_or(&colors.accent_pink, d.accent_pink),
        parse_or(&colors.accent_coral, d.accent_coral),
        parse_or(&colors.accent_teal, d.accent_teal),
        parse_or(&colors.accent_gold, d.accent_gold),
    ];

    let h = 14.0;
    let w = ui.available_width().max(120.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let seg_w = rect.width() / (swatches.len() as f32);
        for (i, col) in swatches.into_iter().enumerate() {
            let r = Rect::from_min_max(
                Pos2::new(rect.left() + seg_w * i as f32, rect.top()),
                Pos2::new(rect.left() + seg_w * (i + 1) as f32, rect.bottom()),
            );
            painter.rect_filled(r, CornerRadius::same(2), col);
        }
        painter.rect_stroke(
            rect,
            CornerRadius::same(4),
            Stroke::new(1.0, theme::border_strong()),
            StrokeKind::Inside,
        );
    }
}

fn portwatch_interval_label(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "manual" => "Manual Only",
        "1h" => "Every 1 Hour",
        "6h" => "Every 6 Hours",
        "12h" => "Every 12 Hours",
        "weekly" => "Weekly",
        _ => "Daily (Default)",
    }
}
