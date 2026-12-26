pub mod accessibility;
pub mod ansi;
pub mod bridge;
pub mod modals;
pub mod monitor_map;
pub mod state;
pub mod theme;
pub mod views;
pub mod widgets;

use crate::core::locks::GameStateSnapshot;
use crate::core::paths::ConsoleTier;
use crate::core::prefs::{LauncherPrefs, ULTRAWIDE_LAYOUT_FULL_WIDTH};
use crate::host::gamepad_nav::{GamepadNavAction, GamepadNavigator};
use crate::host::key_capture::HwndKeyCapture;
use crate::host::window::{self, CoverArtLoaded};
use crate::ipc::dispatch::AppContext;
use crate::ipc::protocol::HostEvent;
use crate::native_ui::bridge::RpcClient;
use crate::native_ui::state::{
    DiffConfirmContext, DiffConfirmRequest, LaunchMode, MonitorStateSnapshot, Route,
    SharedAppState,
};
use crate::native_ui::views::LauncherView;
use crate::native_ui::views::controls::ControlsView;
use crate::native_ui::views::diagnostics::DiagnosticsView;
use crate::native_ui::views::graphics::GraphicsView;
use crate::native_ui::views::home::HomeView;
use crate::native_ui::views::mods::ModsView;
use crate::native_ui::views::portwatch::PortWatchView;
use crate::native_ui::views::runners::RunnersView;
use crate::native_ui::views::saves::SavesView;
use crate::native_ui::views::settings::SettingsView;
use crate::native_ui::widgets::BadgeTone;
use crate::services::runners::ResolvedRunnerSpec;
use crate::services::settings::discord_rpc::DiscordPresenceUpdate;
use crossbeam_channel::Receiver;
use egui::{
    Align2, Area, CentralPanel, Color32, CornerRadius, Frame, Id, Margin, Order, Panel, Pos2, Rect,
    RichText, ScrollArea, Stroke, StrokeKind, Vec2, ViewportCommand,
};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// Maximum centered workspace width (px) in `"compact_centered"` ultrawide layout mode.
/// Keeps cards, tables, and setting rows comfortably scannable on 21:9 (2560/3440/3840)
/// and 32:9 (5120) displays while standard 16:9 windows remain 100% edge-to-edge.
pub const ULTRAWIDE_COMPACT_MAX_WIDTH: f32 = 1600.0;

/// Computes the target workspace width for `CentralPanel` given available width and
/// `LauncherPrefs::ultrawide_layout_mode` (`"compact_centered"` | `"full_width"`).
pub fn compute_workspace_width(avail_width: f32, layout_mode: &str) -> f32 {
    if !avail_width.is_finite() || avail_width <= 0.0 {
        return 0.0;
    }
    if layout_mode.trim().eq_ignore_ascii_case(ULTRAWIDE_LAYOUT_FULL_WIDTH) {
        avail_width
    } else {
        avail_width.min(ULTRAWIDE_COMPACT_MAX_WIDTH)
    }
}

/// Responsive card-grid column count for wide / ultrawide launcher viewports:
/// - `< 1650px`: 2 columns (default 1280x800 / 1080p / 1440p)
/// - `1650..2300px`: 3 columns (21:9 full-width)
/// - `>= 2300px`: 4 columns (32:9 full-width)
pub fn responsive_grid_columns(avail_width: f32) -> usize {
    if avail_width >= 2300.0 {
        4
    } else if avail_width >= 1650.0 {
        3
    } else {
        2
    }
}

#[derive(Debug, Clone)]
pub struct ScreenshotJob {
    pub view: Route,
    pub out_path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub state: Option<String>,
}

pub struct LauncherApp {
    pub state: SharedAppState,
    host_rx: Receiver<HostEvent>,
    cover_rx: Receiver<CoverArtLoaded>,

    // Native HWND integration (applied lazily on first frame when HWND is available)
    hwnd_initialized: bool,
    key_capture: Option<HwndKeyCapture>,
    gamepad_nav: GamepadNavigator,
    force_closing: bool,

    // One-shot soft working-set trim triggers (zero periodic polling -> 0.0% idle CPU)
    warmup_ready_at: Option<Instant>,
    warmup_trim_done: bool,
    was_minimized: bool,
    was_game_running_for_trim: bool,

    // All 9 native views
    home_view: HomeView,
    runners_view: RunnersView,
    graphics_view: GraphicsView,
    controls_view: ControlsView,
    mods_view: ModsView,
    saves_view: SavesView,
    portwatch_view: PortWatchView,
    diagnostics_view: DiagnosticsView,
    settings_view: SettingsView,

    // Automated Screenshot QA state machine
    screenshot_job: Option<ScreenshotJob>,
    screenshot_started_at: Instant,
    screenshot_frames: u32,
    screenshot_ready_frames: u32,
    screenshot_requested: bool,
}

impl LauncherApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        app_ctx: Arc<AppContext>,
        rpc: Arc<RpcClient>,
        host_rx: Receiver<HostEvent>,
        screenshot_job: Option<ScreenshotJob>,
    ) -> Self {
        window::register_windows_fonts(&cc.egui_ctx);
        let initial_prefs = crate::core::prefs::load_prefs(&app_ctx.paths);
        let _ = theme::activate_theme_by_id(&app_ctx.paths, &initial_prefs.active_theme);
        theme::apply_active_theme(&cc.egui_ctx);

        app_ctx.emitter.attach_egui_ctx(cc.egui_ctx.clone());
        rpc.attach_egui_ctx(cc.egui_ctx.clone());

        let (cover_tx, cover_rx) = crossbeam_channel::bounded::<CoverArtLoaded>(1);
        window::spawn_cover_art_loader(
            Arc::clone(&app_ctx.paths),
            cover_tx,
            cc.egui_ctx.clone(),
        );

        let initial_route = screenshot_job
            .as_ref()
            .map(|j| j.view)
            .unwrap_or(Route::Home);
        let screenshot_mode = screenshot_job.is_some();
        let screenshot_state = screenshot_job.as_ref().and_then(|j| j.state.clone());

        let mut state = SharedAppState::new(
            initial_route,
            rpc,
            app_ctx,
            screenshot_mode,
            screenshot_state,
        );
        // Apply persisted Accessibility preferences immediately on frame 1 (zero unscaled flash)
        if let Some(sc_state) = state.screenshot_state.as_deref() {
            if sc_state == "accessibility_deuteranopia" {
                state.prefs.accessibility.colorblind_mode =
                    crate::core::prefs::ColorblindMode::Deuteranopia;
                state.prefs.accessibility.semantic_symbols = true;
                state.prefs.accessibility.strong_focus_rings = true;
            } else if sc_state == "accessibility_high_contrast" {
                state.prefs.accessibility.high_contrast = true;
                state.prefs.accessibility.semantic_symbols = true;
                state.prefs.accessibility.strong_focus_rings = true;
            }
        }
        theme::apply_accessibility_prefs(&cc.egui_ctx, &state.prefs.accessibility);
        state.refresh_global_state();

        // Startup hooks (STRICTLY skipped in automated screenshot mode; zero network when auto-update OFF)
        if !screenshot_mode {
            if state.prefs.discord_rpc_enabled {
                let _ = state.app_ctx.discord_rpc.configure(
                    true,
                    &state.prefs.discord_client_id,
                    &state.app_ctx.emitter,
                );
            }
            if state.prefs.auto_update_enabled {
                state.rpc.call(
                    "global:startup_update_check",
                    "settings:check_launcher_update",
                    json!({ "manual": false }),
                );
            }
        }

        let mut app = Self {
            state,
            host_rx,
            cover_rx,
            hwnd_initialized: false,
            key_capture: None,
            gamepad_nav: GamepadNavigator::default(),
            force_closing: false,
            warmup_ready_at: None,
            warmup_trim_done: false,
            was_minimized: false,
            was_game_running_for_trim: false,
            home_view: HomeView::default(),
            runners_view: RunnersView::default(),
            graphics_view: GraphicsView::default(),
            controls_view: ControlsView::default(),
            mods_view: ModsView::default(),
            saves_view: SavesView::default(),
            portwatch_view: PortWatchView::default(),
            diagnostics_view: DiagnosticsView::default(),
            settings_view: SettingsView::default(),
            screenshot_job,
            screenshot_started_at: Instant::now(),
            screenshot_frames: 0,
            screenshot_ready_frames: 0,
            screenshot_requested: false,
        };

        app.sync_discord_presence();
        app.trigger_view_enter(initial_route);
        app
    }

    fn init_hwnd_once(&mut self, frame: &eframe::Frame) {
        if self.hwnd_initialized {
            return;
        }
        self.hwnd_initialized = true;
        if let Some(hwnd) = window::extract_hwnd_from_frame(frame) {
            self.state.app_ctx.hwnd_raw.store(hwnd, Ordering::Relaxed);
            window::apply_dark_vice_titlebar_hwnd(hwnd);
            self.key_capture = HwndKeyCapture::install(hwnd, self.state.app_ctx.emitter.clone());
            self.state.refresh_monitors();
        }
    }

    fn trigger_view_enter(&mut self, route: Route) {
        match route {
            Route::Home => self.home_view.on_enter(&mut self.state),
            Route::Runners => self.runners_view.on_enter(&mut self.state),
            Route::Graphics => self.graphics_view.on_enter(&mut self.state),
            Route::Controls => self.controls_view.on_enter(&mut self.state),
            Route::Mods => self.mods_view.on_enter(&mut self.state),
            Route::Saves => self.saves_view.on_enter(&mut self.state),
            Route::PortWatch => self.portwatch_view.on_enter(&mut self.state),
            Route::Diagnostics => self.diagnostics_view.on_enter(&mut self.state),
            Route::Settings => self.settings_view.on_enter(&mut self.state),
        }
    }

    fn trigger_view_leave(&mut self, route: Route) {
        match route {
            Route::Home => self.home_view.on_leave(&mut self.state),
            Route::Runners => self.runners_view.on_leave(&mut self.state),
            Route::Graphics => self.graphics_view.on_leave(&mut self.state),
            Route::Controls => self.controls_view.on_leave(&mut self.state),
            Route::Mods => self.mods_view.on_leave(&mut self.state),
            Route::Saves => self.saves_view.on_leave(&mut self.state),
            Route::PortWatch => self.portwatch_view.on_leave(&mut self.state),
            Route::Diagnostics => {
                self.diagnostics_view.on_leave(&mut self.state);
                self.diagnostics_view
                    .on_event("__route_leave", &Value::Null, &mut self.state);
            }
            Route::Settings => self.settings_view.on_leave(&mut self.state),
        }
    }

    fn sync_discord_presence(&self) {
        if !self.state.prefs.discord_rpc_enabled {
            return;
        }
        self.state
            .app_ctx
            .discord_rpc
            .update_presence(DiscordPresenceUpdate {
                game_running: self.state.is_game_running(),
                console_label: self.state.console_tier.display_name().to_string(),
                runner_name: self.state.active_runner_name().to_string(),
                active_view_label: self.state.active_route.label().to_string(),
            });
    }

    fn apply_live_theme_to_host(&self, ctx: &egui::Context) {
        theme::apply_active_theme(ctx);
        let hwnd = self.state.app_ctx.hwnd_raw.load(Ordering::Relaxed);
        window::apply_theme_titlebar_hwnd(
            hwnd,
            theme::titlebar_bg(),
            theme::titlebar_text(),
            theme::is_dark_mode(),
        );
    }

    fn process_gamepad_navigation(&mut self, ctx: &egui::Context) {
        let hwnd = self.state.app_ctx.hwnd_raw.load(Ordering::Relaxed);
        let paused = self.state.key_capture_active
            || self.state.is_game_running()
            || self.state.screenshot_mode;
        let actions = self.gamepad_nav.poll_frame(
            ctx,
            hwnd,
            self.state.prefs.controller_nav_enabled,
            paused,
        );
        self.state.gamepad_connected_slot = self.gamepad_nav.connected_slot();

        for act in actions {
            match act {
                GamepadNavAction::PrevRoute => {
                    let routes = Route::ALL;
                    if let Some(idx) = routes.iter().position(|&r| r == self.state.active_route) {
                        let prev = if idx == 0 { routes.len() - 1 } else { idx - 1 };
                        self.state.navigate(routes[prev]);
                    }
                }
                GamepadNavAction::NextRoute => {
                    let routes = Route::ALL;
                    if let Some(idx) = routes.iter().position(|&r| r == self.state.active_route) {
                        let next = (idx + 1) % routes.len();
                        self.state.navigate(routes[next]);
                    }
                }
                GamepadNavAction::MoveFocus(dir) => {
                    ctx.memory_mut(|m| m.move_focus(dir));
                    if ctx.memory(|m| m.focused()).is_none() {
                        let dy = match dir {
                            egui::FocusDirection::Up => 80.0,
                            egui::FocusDirection::Down => -80.0,
                            _ => 0.0,
                        };
                        if dy != 0.0 {
                            ctx.input_mut(|i| {
                                i.events.push(egui::Event::MouseWheel {
                                    unit: egui::MouseWheelUnit::Point,
                                    delta: Vec2::new(0.0, dy),
                                    phase: egui::TouchPhase::Move,
                                    source: egui::MouseWheelSource::Unknown,
                                    modifiers: egui::Modifiers::NONE,
                                });
                            });
                        }
                    }
                }
                GamepadNavAction::ScrollY(dy) => {
                    ctx.input_mut(|i| {
                        i.events.push(egui::Event::MouseWheel {
                            unit: egui::MouseWheelUnit::Point,
                            delta: Vec2::new(0.0, dy),
                            phase: egui::TouchPhase::Move,
                            source: egui::MouseWheelSource::Unknown,
                            modifiers: egui::Modifiers::NONE,
                        });
                    });
                }
                GamepadNavAction::Activate => {
                    ctx.input_mut(|i| {
                        i.events.push(egui::Event::Key {
                            key: egui::Key::Enter,
                            physical_key: Some(egui::Key::Enter),
                            pressed: true,
                            repeat: false,
                            modifiers: egui::Modifiers::NONE,
                        });
                    });
                }
                GamepadNavAction::Back => {
                    if self.state.diff_confirm.is_some() {
                        self.state.diff_confirm = None;
                    } else if self.state.safe_launch_modal.open {
                        self.state.safe_launch_modal.open = false;
                    } else if self.state.setup_wizard.open && !self.state.setup_wizard.running {
                        self.state.setup_wizard.open = false;
                    } else if self.state.shader_rebuild.open && !self.state.shader_rebuild.running {
                        self.state.shader_rebuild.open = false;
                    } else if self.settings_view.close_active_modal() {
                        // closed scan permission dialog
                    } else if self.state.active_route != Route::Home {
                        self.state.navigate(Route::Home);
                    }
                }
                GamepadNavAction::QuickLaunch => {
                    let any_modal = self.state.diff_confirm.is_some()
                        || self.state.safe_launch_modal.open
                        || self.state.setup_wizard.open
                        || self.state.shader_rebuild.open
                        || self.settings_view.scan_permission_modal_open;
                    if !any_modal && !self.state.is_game_running() {
                        self.state.request_launch(LaunchMode::Normal);
                    }
                }
            }
        }
    }

    /// Triggers safe, one-shot OS working-set soft trimming on discrete lifecycle edges
    /// (once 2s after startup warmup settles, once on minimize, once on game launch).
    /// Zero background threads and zero ongoing repaints once warmup settles (0.0% idle CPU).
    fn check_soft_working_set_trim(&mut self, ctx: &egui::Context) {
        if self.screenshot_job.is_some() {
            return;
        }

        // 1. One-shot post-warmup trim (2s after cover art + bootstrap hydrate)
        if !self.warmup_trim_done && self.state.cover_art_loaded && self.state.bootstrap.is_some() {
            match self.warmup_ready_at {
                None => {
                    self.warmup_ready_at = Some(Instant::now());
                    ctx.request_repaint_after(Duration::from_secs(2));
                }
                Some(t0) if t0.elapsed() >= Duration::from_secs(2) => {
                    self.warmup_trim_done = true;
                    window::trim_working_set_soft();
                }
                Some(_) => {}
            }
        }

        // 2. Edge-triggered trim when window minimizes
        let minimized = ctx.input(|i| i.viewport().minimized == Some(true));
        if minimized && !self.was_minimized {
            window::trim_working_set_soft();
        }
        self.was_minimized = minimized;

        // 3. Edge-triggered trim when GTA VI starts running (frees physical RAM for the game)
        let running = self.state.is_game_running();
        if running && !self.was_game_running_for_trim {
            window::trim_working_set_soft();
        }
        self.was_game_running_for_trim = running;
    }

    fn drain_cover_art(&mut self, ctx: &egui::Context) {
        if let Ok(loaded) = self.cover_rx.try_recv() {
            if let Some(img) = loaded.splash {
                self.state.splash_texture =
                    Some(ctx.load_texture("gta6_splash", img, egui::TextureOptions::LINEAR));
            }
            if let Some(img) = loaded.logo {
                self.state.logo_texture =
                    Some(ctx.load_texture("gta6_logo", img, egui::TextureOptions::LINEAR));
            }
            if let Some(icon) = loaded.window_icon {
                ctx.send_viewport_cmd(ViewportCommand::Icon(Some(Arc::new(icon))));
            }
            self.state.cover_art_loaded = true;
        }
    }

    fn drain_host_events(&mut self, ctx: &egui::Context) {
        while let Ok(ev) = self.host_rx.try_recv() {
            match ev {
                HostEvent::SetCapture { active, mode } => {
                    self.state.key_capture_active = active;
                    if let Some(ref cap) = self.key_capture {
                        cap.set_active(active, mode);
                    }
                }
                HostEvent::ForceClose => {
                    self.force_closing = true;
                    self.state.app_ctx.discord_rpc.stop();
                    self.state.app_ctx.locks.stop();
                    self.state.app_ctx.portwatch_scheduler.stop_and_join();
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
                HostEvent::ScreenshotReady => {
                    self.state.view_ready_for_screenshot = true;
                }
                HostEvent::UiEvent { event, payload } => {
                    if event == "theme_changed" {
                        self.apply_live_theme_to_host(ctx);
                    }
                    self.handle_push_event(ctx, &event, &payload);
                }
            }
        }
    }

    fn handle_push_event(&mut self, ctx: &egui::Context, event: &str, payload: &Value) {
        match event {
            "game_state_changed" => {
                if let Ok(snap) = serde_json::from_value::<GameStateSnapshot>(payload.clone()) {
                    let was_running = self.state.game_state.is_locked();
                    self.state.game_state = snap;
                    if was_running && !self.state.game_state.is_locked() {
                        self.state.launch_in_flight = false;
                        self.state.refresh_global_state();
                    }
                    self.sync_discord_presence();
                }
            }
            "log_chunk" => {
                let source = payload
                    .get("source")
                    .and_then(|v| v.as_str())
                    .unwrap_or("play");
                if let Some(arr) = payload.get("lines").and_then(|v| v.as_array()) {
                    let lines: Vec<String> = arr
                        .iter()
                        .filter_map(|v| v.as_str().map(|s| s.to_string()))
                        .collect();
                    if source == "setup" {
                        for l in &lines {
                            if self.state.setup_wizard.log_lines.len() >= 600 {
                                self.state.setup_wizard.log_lines.pop_front();
                            }
                            self.state.setup_wizard.log_lines.push_back(l.clone());
                        }
                    } else if source == "shaders" {
                        for l in &lines {
                            if self.state.shader_rebuild.log_lines.len() >= 600 {
                                self.state.shader_rebuild.log_lines.pop_front();
                            }
                            self.state.shader_rebuild.log_lines.push_back(l.clone());
                        }
                    }
                    self.state.console_drawer.push_lines(lines);
                }
            }
            "shader_progress" => {
                if let Some(stage) = payload.get("stage").and_then(|v| v.as_str()) {
                    self.state.shader_rebuild.stage = stage.to_string();
                }
                if let Some(msg) = payload.get("message").and_then(|v| v.as_str()) {
                    self.state.shader_rebuild.message = msg.to_string();
                }
                if let Some(pct) = payload.get("percent").and_then(|v| v.as_f64()) {
                    self.state.shader_rebuild.percent = (pct as f32 / 100.0).clamp(0.0, 1.0);
                }
                if let Some(done) = payload.get("completed_parts").and_then(|v| v.as_u64()) {
                    self.state.shader_rebuild.completed_parts = done as u32;
                }
                if let Some(total) = payload.get("total_parts").and_then(|v| v.as_u64()) {
                    self.state.shader_rebuild.total_parts = total as u32;
                }
                if let Some(el) = payload.get("elapsed_secs").and_then(|v| v.as_f64()) {
                    self.state.shader_rebuild.elapsed_secs = el;
                }
                if let Some(running) = payload.get("running").and_then(|v| v.as_bool()) {
                    self.state.shader_rebuild.running = running;
                    if !running {
                        self.state.shader_rebuild.cancelling = false;
                        self.state.shader_rebuild.started_at = None;
                        self.state.refresh_shader_status();
                        self.state.refresh_global_state();
                    }
                }
            }
            "setup_progress" => {
                if let Some(msg) = payload
                    .get("message")
                    .or_else(|| payload.get("step"))
                    .or_else(|| payload.get("stage"))
                    .and_then(|v| v.as_str())
                {
                    self.state.setup_wizard.step_label = msg.to_string();
                }
                if let Some(pct) = payload.get("percent").and_then(|v| v.as_f64()) {
                    self.state.setup_wizard.progress_pct = (pct as f32) / 100.0;
                }
                let stage_done = payload
                    .get("stage")
                    .and_then(|v| v.as_str())
                    .is_some_and(|s| s.eq_ignore_ascii_case("done"));
                let flag_done = payload
                    .get("done")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                if stage_done || flag_done {
                    self.state.setup_wizard.running = false;
                    self.state.refresh_global_state();
                }
            }
            "runners_changed" => {
                if let Some(runner) = payload.get("active_runner") {
                    self.state.active_runner = Some(runner.clone());
                }
                if let Some(spec_val) = payload.get("resolved_spec") {
                    if let Ok(spec) =
                        serde_json::from_value::<ResolvedRunnerSpec>(spec_val.clone())
                    {
                        self.state.active_runner_spec = Some(spec);
                    }
                }
            }
            "monitors_changed" => {
                if let Some(snap) = MonitorStateSnapshot::parse_from_value(payload) {
                    self.state.prefs.target_game_monitor = snap.target_game_monitor.clone();
                    self.state.monitors = snap;
                } else {
                    self.state.refresh_monitors();
                }
            }
            "portwatch_updated" => {
                if let Some(unread) = payload.get("unread_count").and_then(|v| v.as_u64()) {
                    self.state.nav_badges.portwatch_updates = unread as usize;
                }
                let from_bg = payload
                    .get("from_background")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let has_new = payload
                    .get("has_new_changes")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                if from_bg && has_new {
                    let unread = self.state.nav_badges.portwatch_updates;
                    self.state.push_toast(
                        BadgeTone::Teal,
                        "PortWatch VI Updated",
                        format!("{unread} tracked change(s) detected on portwatch-vi.xyz."),
                    );
                }
            }
            "portwatch_schedule_changed" => {
                if let Some(en) = payload.get("enabled").and_then(|v| v.as_bool()) {
                    self.state.prefs.portwatch_enabled = en;
                }
                if let Some(iv) = payload
                    .get("update_interval")
                    .or_else(|| payload.get("interval"))
                    .and_then(|v| v.as_str())
                {
                    self.state.prefs.portwatch_update_interval = iv.to_string();
                }
                self.state
                    .app_ctx
                    .portwatch_scheduler
                    .notify_schedule_changed();
            }
            "discord_rpc_status" => {
                self.state.discord_status = Some(payload.clone());
            }
            "accessibility_changed" => {
                if let Some(a_val) = payload.get("accessibility") {
                    if let Ok(a11y) =
                        serde_json::from_value::<crate::core::prefs::AccessibilityPrefs>(a_val.clone())
                    {
                        let norm = a11y.normalized();
                        self.state.prefs.accessibility = norm.clone();
                        theme::apply_accessibility_prefs(ctx, &norm);
                        let hwnd = self.state.app_ctx.hwnd_raw.load(Ordering::Relaxed);
                        window::apply_dark_vice_titlebar_hwnd(hwnd);
                    }
                }
            }
            _ => {}
        }

        // Broadcast to all views so e.g. ControlsView receives `key_captured`,
        // DiagnosticsView receives `log_chunk`, RunnersView receives `runners_changed`.
        self.home_view.on_event(event, payload, &mut self.state);
        self.runners_view.on_event(event, payload, &mut self.state);
        self.graphics_view.on_event(event, payload, &mut self.state);
        self.controls_view.on_event(event, payload, &mut self.state);
        self.mods_view.on_event(event, payload, &mut self.state);
        self.saves_view.on_event(event, payload, &mut self.state);
        self.portwatch_view.on_event(event, payload, &mut self.state);
        self.diagnostics_view
            .on_event(event, payload, &mut self.state);
        self.settings_view.on_event(event, payload, &mut self.state);
    }

    fn drain_rpc_responses(&mut self, ctx: &egui::Context) {
        let responses = self.state.rpc.drain_responses();
        for msg in responses {
            if views::accessibility_tab::handle_accessibility_rpc(ctx, &msg, &mut self.state) {
                continue;
            }
            // Global state updates
            match msg.tag.as_str() {
                "global:bootstrap" => {
                    if let Ok(ref val) = msg.result {
                        if let Some(tier_s) = val.get("console_tier").and_then(|v| v.as_str()) {
                            if let Some(t) = ConsoleTier::from_str_opt(tier_s) {
                                self.state.console_tier = t;
                            }
                        }
                        if let Some(p_val) = val.get("prefs") {
                            if let Ok(mut p) = serde_json::from_value::<LauncherPrefs>(p_val.clone()) {
                                let preserve_qa_a11y = self
                                    .state
                                    .screenshot_state
                                    .as_deref()
                                    .is_some_and(|s| s.starts_with("accessibility_"));
                                if preserve_qa_a11y {
                                    p.accessibility = self.state.prefs.accessibility.clone();
                                } else {
                                    p.accessibility = p.accessibility.normalized();
                                    theme::apply_accessibility_prefs(ctx, &p.accessibility);
                                }
                                self.state.prefs = p;
                            }
                        }
                        if let Some(gs) = val.get("game_state") {
                            if let Ok(s) = serde_json::from_value::<GameStateSnapshot>(gs.clone()) {
                                self.state.game_state = s;
                            }
                        }
                        if let Some(note) = val.get("crash_recovery_note").and_then(|v| v.as_str())
                        {
                            self.state.push_toast(
                                BadgeTone::Teal,
                                "Crash Recovery Restored",
                                note,
                            );
                        }
                        self.state.bootstrap = Some(val.clone());
                    }
                }
                "global:preflight" => {
                    if let Ok(ref val) = msg.result {
                        let mut alerts = 0usize;
                        if val
                            .get("ngx_dlssnr_marker")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false)
                        {
                            alerts += 1;
                        }
                        if val
                            .get("ngx_framewarp_marker")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false)
                        {
                            alerts += 1;
                        }
                        if val
                            .get("vise_fg_conflict")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false)
                        {
                            alerts += 1;
                        }
                        self.state.nav_badges.diag_alerts = alerts;
                        self.state.preflight = Some(val.clone());
                    }
                }
                "global:active_runner" => {
                    if let Ok(ref val) = msg.result {
                        if let Some(r) = val.get("runner") {
                            self.state.active_runner = Some(r.clone());
                        }
                        if let Some(s) = val.get("spec") {
                            if let Ok(spec) =
                                serde_json::from_value::<ResolvedRunnerSpec>(s.clone())
                            {
                                self.state.active_runner_spec = Some(spec);
                            }
                        }
                    }
                }
                "global:play" => match &msg.result {
                    Ok(val) => {
                        let pid = val.get("pid").and_then(|v| v.as_u64()).unwrap_or(0);
                        self.state.push_toast(
                            BadgeTone::Mint,
                            "Game Launched",
                            format!("Started {} (PID {pid})", self.state.active_runner_name()),
                        );
                    }
                    Err(err) => {
                        self.state.launch_in_flight = false;
                        self.state
                            .push_toast(BadgeTone::Crimson, "Launch Failed", &err.message);
                    }
                },
                "global:fix_vise_fg" => match &msg.result {
                    Ok(_) => {
                        self.state.push_toast(
                            BadgeTone::Mint,
                            "VISE Fixed",
                            "Set frame_gen_compat = safe in bin\\vise.ini.",
                        );
                        self.state.refresh_global_state();
                    }
                    Err(err) => {
                        self.state.push_toast(
                            BadgeTone::Crimson,
                            "Could Not Fix vise.ini",
                            &err.message,
                        );
                    }
                },
                "global:clear_marker" => match &msg.result {
                    Ok(_) => {
                        self.state.push_toast(
                            BadgeTone::Mint,
                            "Crash Marker Cleared",
                            "Removed stale NGX crash marker.",
                        );
                        self.state.refresh_global_state();
                    }
                    Err(err) => {
                        self.state
                            .push_toast(BadgeTone::Crimson, "Clear Failed", &err.message);
                    }
                },
                "global:run_setup" => {
                    self.state.setup_wizard.running = false;
                    match &msg.result {
                        Ok(_) => {
                            self.state.setup_wizard.progress_pct = 1.0;
                            self.state.setup_wizard.step_label =
                                "Setup completed successfully!".to_string();
                            self.state.push_toast(
                                BadgeTone::Mint,
                                "Port Setup Complete",
                                "All Direct3D/NVIDIA files and shaders verified.",
                            );
                            self.state.refresh_global_state();
                        }
                        Err(err) => {
                            self.state.setup_wizard.last_error = Some(err.message.clone());
                            self.state.push_toast(
                                BadgeTone::Crimson,
                                "Setup Failed",
                                &err.message,
                            );
                        }
                    }
                }
                "global:shader_status" => {
                    self.state.shader_rebuild.loading_status = false;
                    if let Ok(ref val) = msg.result {
                        if !self.state.shader_rebuild.threads_initialized {
                            if let Some(rec) =
                                val.get("recommended_threads").and_then(|v| v.as_u64())
                            {
                                self.state.shader_rebuild.threads = rec.clamp(1, 256) as u32;
                                self.state.shader_rebuild.threads_initialized = true;
                            }
                        }
                        self.state.shader_rebuild.status = Some(val.clone());
                    }
                }
                "global:shader_rebuild" => {
                    self.state.shader_rebuild.running = false;
                    self.state.shader_rebuild.cancelling = false;
                    self.state.shader_rebuild.started_at = None;
                    match &msg.result {
                        Ok(val) => {
                            let cancelled = val
                                .get("cancelled")
                                .and_then(|v| v.as_bool())
                                .unwrap_or(false);
                            let restored = val
                                .get("backup_restored")
                                .and_then(|v| v.as_bool())
                                .unwrap_or(false);
                            if cancelled {
                                self.state.shader_rebuild.stage = "cancelled".to_string();
                                let detail = if restored {
                                    "Shader rebuild cancelled — restored previous bin\\render.pack."
                                } else {
                                    "Shader rebuild cancelled — resumable parts kept."
                                };
                                self.state.shader_rebuild.message = detail.to_string();
                                self.state.push_toast(
                                    BadgeTone::Gold,
                                    "Shader Rebuild Cancelled",
                                    detail,
                                );
                            } else {
                                self.state.shader_rebuild.stage = "done".to_string();
                                self.state.shader_rebuild.percent = 1.0;
                                let elapsed = val
                                    .get("elapsed_secs")
                                    .and_then(|v| v.as_f64())
                                    .unwrap_or(0.0);
                                let detail = format!(
                                    "bin\\render.pack compiled cleanly in {:.1}s.",
                                    elapsed
                                );
                                self.state.shader_rebuild.last_success = Some(detail.clone());
                                self.state.push_toast(
                                    BadgeTone::Mint,
                                    "Shader Rebuild Complete",
                                    detail,
                                );
                            }
                            self.state.refresh_shader_status();
                            self.state.refresh_global_state();
                        }
                        Err(err) => {
                            self.state.shader_rebuild.stage = "error".to_string();
                            self.state.shader_rebuild.last_error = Some(err.message.clone());
                            self.state.push_toast(
                                BadgeTone::Crimson,
                                "Shader Rebuild Failed",
                                &err.message,
                            );
                            self.state.refresh_shader_status();
                            self.state.refresh_global_state();
                        }
                    }
                }
                "global:shader_cancel" => {
                    self.state.shader_rebuild.cancelling = false;
                    match &msg.result {
                        Ok(val) => {
                            let was_running = val
                                .get("was_running")
                                .and_then(|v| v.as_bool())
                                .unwrap_or(false);
                            if !was_running {
                                self.state.shader_rebuild.running = false;
                                self.state.shader_rebuild.started_at = None;
                            }
                            self.state.refresh_shader_status();
                        }
                        Err(err) => {
                            self.state.push_toast(
                                BadgeTone::Crimson,
                                "Cancel Failed",
                                &err.message,
                            );
                        }
                    }
                }
                "global:shader_clear_pso" => {
                    self.state.shader_rebuild.clearing_pso = false;
                    match &msg.result {
                        Ok(val) => {
                            let files = val
                                .get("files_removed")
                                .and_then(|v| v.as_u64())
                                .unwrap_or(0);
                            let freed = val
                                .get("bytes_freed")
                                .and_then(|v| v.as_u64())
                                .unwrap_or(0);
                            let detail = if files == 0 {
                                "PSO cache was already clean (0 files removed).".to_string()
                            } else {
                                format!(
                                    "Removed {} PSO cache file(s) ({:.1} MB freed). bin\\render.pack & dstorage untouched.",
                                    files,
                                    freed as f64 / (1024.0 * 1024.0)
                                )
                            };
                            self.state.shader_rebuild.stage = "done".to_string();
                            self.state.shader_rebuild.percent = 1.0;
                            self.state.shader_rebuild.message = detail.clone();
                            self.state.shader_rebuild.last_success = Some(detail.clone());
                            self.state.push_toast(
                                BadgeTone::Mint,
                                "PSO Pipeline Cache Cleared",
                                detail,
                            );
                            self.state.refresh_shader_status();
                            self.state.refresh_global_state();
                        }
                        Err(err) => {
                            self.state.shader_rebuild.stage = "error".to_string();
                            self.state.shader_rebuild.last_error = Some(err.message.clone());
                            self.state.push_toast(
                                BadgeTone::Crimson,
                                "PSO Clear Failed",
                                &err.message,
                            );
                        }
                    }
                }
                "global:monitors_list" => {
                    if let Ok(ref val) = msg.result {
                        if let Some(snap) = MonitorStateSnapshot::parse_from_value(val) {
                            self.state.prefs.target_game_monitor = snap.target_game_monitor.clone();
                            self.state.monitors = snap;
                        }
                    }
                }
                "global:portwatch_state" => {
                    if let Ok(ref val) = msg.result {
                        if let Some(unread) = val.get("unread_count").and_then(|v| v.as_u64()) {
                            self.state.nav_badges.portwatch_updates = unread as usize;
                        }
                    }
                }
                "global:monitors_set" => match &msg.result {
                    Ok(val) => {
                        if let Some(snap) = MonitorStateSnapshot::parse_from_value(val) {
                            self.state.prefs.target_game_monitor = snap.target_game_monitor.clone();
                            let label = snap.short_target_label();
                            self.state.monitors = snap;
                            self.state.push_toast(
                                BadgeTone::Teal,
                                "Target Display Saved",
                                format!("Grand Theft Auto VI will target {label}."),
                            );
                        }
                    }
                    Err(err) => {
                        self.state.push_toast(
                            BadgeTone::Crimson,
                            "Display Selection Failed",
                            &err.message,
                        );
                    }
                },
                "global:monitors_swap" => match &msg.result {
                    Ok(val) => {
                        let moved_live = val
                            .get("moved_live_game")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false);
                        if let Some(snap) = MonitorStateSnapshot::parse_from_value(val) {
                            self.state.prefs.target_game_monitor = snap.target_game_monitor.clone();
                            let multi = snap.is_multi_monitor();
                            let label = snap.short_target_label();
                            self.state.monitors = snap;
                            if !multi {
                                self.state.push_toast(
                                    BadgeTone::Neutral,
                                    "Single Display Connected",
                                    format!("Active target: {label}. Connect a 2nd monitor to cycle displays."),
                                );
                            } else if moved_live {
                                self.state.push_toast(
                                    BadgeTone::Pink,
                                    "Swapped & Moved Live Game",
                                    format!("Target switched to {label} and moved active game window."),
                                );
                            } else {
                                self.state.push_toast(
                                    BadgeTone::Teal,
                                    "Swapped Game Monitor",
                                    format!("Next launch target: {label}."),
                                );
                            }
                        }
                    }
                    Err(err) => {
                        self.state.push_toast(
                            BadgeTone::Crimson,
                            "Monitor Swap Failed",
                            &err.message,
                        );
                    }
                },
                "global:monitors_move_game" => match &msg.result {
                    Ok(val) => {
                        let to_dev = val
                            .get("to_device")
                            .and_then(|v| v.as_str())
                            .unwrap_or("target display");
                        let nice = self
                            .state
                            .monitors
                            .monitor_by_device(to_dev)
                            .map(|m| format!("#{} {}", m.index + 1, m.friendly_name))
                            .unwrap_or_else(|| to_dev.to_string());
                        self.state.push_toast(
                            BadgeTone::Pink,
                            "Moved Live Game Window",
                            format!("Snapped Grand Theft Auto VI onto {nice}."),
                        );
                        self.state.refresh_monitors();
                    }
                    Err(err) => {
                        self.state.push_toast(
                            BadgeTone::Crimson,
                            "Move Game Window Failed",
                            &err.message,
                        );
                    }
                },
                "global:monitors_move_launcher" => match &msg.result {
                    Ok(val) => {
                        let to_dev = val
                            .get("to_device")
                            .and_then(|v| v.as_str())
                            .unwrap_or("display");
                        let nice = self
                            .state
                            .monitors
                            .monitor_by_device(to_dev)
                            .map(|m| format!("#{} {}", m.index + 1, m.friendly_name))
                            .unwrap_or_else(|| to_dev.to_string());
                        let title = if self.state.monitors.is_multi_monitor() {
                            "Launcher Window Moved"
                        } else {
                            "Launcher Re-Centered"
                        };
                        self.state.push_toast(
                            BadgeTone::Teal,
                            title,
                            format!("Positioned launcher window on {nice}."),
                        );
                        self.state.refresh_monitors();
                    }
                    Err(err) => {
                        self.state.push_toast(
                            BadgeTone::Crimson,
                            "Move Launcher Failed",
                            &err.message,
                        );
                    }
                },
                "global:startup_update_check" => {
                    if let Ok(ref val) = msg.result {
                        let available = val
                            .get("update_available")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false);
                        if available {
                            let tag = val
                                .get("latest_tag")
                                .and_then(|v| v.as_str())
                                .unwrap_or("New")
                                .to_string();
                            self.state.launcher_update_tag = Some(tag.clone());
                            self.state.push_toast(
                                BadgeTone::Mint,
                                "Launcher Update Available",
                                format!("Release {tag} is available — open Settings -> Updates & Sync."),
                            );
                        }
                    }
                }
                "global:save_layout_prefs" => match &msg.result {
                    Ok(val) => {
                        if let Ok(p) = serde_json::from_value::<LauncherPrefs>(val.clone()) {
                            self.state.prefs = p;
                        }
                    }
                    Err(err) => {
                        self.state.push_toast(
                            BadgeTone::Crimson,
                            "Layout Preference Save Failed",
                            &err.message,
                        );
                    }
                },
                _ => {}
            }

            // Route to every view, but ONLY allow the currently active route to flip
            // `view_ready_for_screenshot` (#88.1 — prevents inactive HomeView from
            // triggering early screenshot capture for Controls/Mods).
            let active = self.state.active_route;
            let mut dispatch_view = |route: Route, f: &mut dyn FnMut(&mut SharedAppState)| {
                let prev_ready = self.state.view_ready_for_screenshot;
                f(&mut self.state);
                if route != active {
                    self.state.view_ready_for_screenshot = prev_ready;
                }
            };
            let home_view = &mut self.home_view;
            dispatch_view(Route::Home, &mut |st| {
                let _ = home_view.on_rpc_response(&msg, st);
            });
            let runners_view = &mut self.runners_view;
            dispatch_view(Route::Runners, &mut |st| {
                let _ = runners_view.on_rpc_response(&msg, st);
            });
            let graphics_view = &mut self.graphics_view;
            dispatch_view(Route::Graphics, &mut |st| {
                let _ = graphics_view.on_rpc_response(&msg, st);
            });
            let controls_view = &mut self.controls_view;
            dispatch_view(Route::Controls, &mut |st| {
                let _ = controls_view.on_rpc_response(&msg, st);
            });
            let mods_view = &mut self.mods_view;
            dispatch_view(Route::Mods, &mut |st| {
                let _ = mods_view.on_rpc_response(&msg, st);
            });
            let saves_view = &mut self.saves_view;
            dispatch_view(Route::Saves, &mut |st| {
                let _ = saves_view.on_rpc_response(&msg, st);
            });
            let portwatch_view = &mut self.portwatch_view;
            dispatch_view(Route::PortWatch, &mut |st| {
                let _ = portwatch_view.on_rpc_response(&msg, st);
            });
            let diagnostics_view = &mut self.diagnostics_view;
            dispatch_view(Route::Diagnostics, &mut |st| {
                let _ = diagnostics_view.on_rpc_response(&msg, st);
            });
            let settings_view = &mut self.settings_view;
            dispatch_view(Route::Settings, &mut |st| {
                let _ = settings_view.on_rpc_response(&msg, st);
            });
        }
    }

    fn process_pending_actions(&mut self, ctx: &egui::Context) {
        if let Some(next_route) = self.state.pending_route.take() {
            let prev_route = self.state.active_route;
            self.state.active_route = next_route;
            if prev_route != next_route {
                self.trigger_view_leave(prev_route);
            }
            self.trigger_view_enter(next_route);
            self.sync_discord_presence();
        }

        if self.state.pending_discard_all {
            self.state.pending_discard_all = false;
            self.home_view.discard_draft(&mut self.state);
            self.runners_view.discard_draft(&mut self.state);
            self.graphics_view.discard_draft(&mut self.state);
            self.controls_view.discard_draft(&mut self.state);
            self.mods_view.discard_draft(&mut self.state);
            self.saves_view.discard_draft(&mut self.state);
            self.portwatch_view.discard_draft(&mut self.state);
            self.diagnostics_view.discard_draft(&mut self.state);
            self.state.dirty_drafts.clear();
            self.state.app_ctx.dirty.store(false, Ordering::Relaxed);
        }

        if let Some(after) = self.state.pending_save_all_then_action.take() {
            self.home_view.save_draft(&mut self.state);
            self.runners_view.save_draft(&mut self.state);
            self.graphics_view.save_draft(&mut self.state);
            self.controls_view.save_draft(&mut self.state);
            self.mods_view.save_draft(&mut self.state);
            self.saves_view.save_draft(&mut self.state);
            self.portwatch_view.save_draft(&mut self.state);
            self.diagnostics_view.save_draft(&mut self.state);
            self.state.dirty_drafts.clear();
            self.state.app_ctx.dirty.store(false, Ordering::Relaxed);

            match after {
                DiffConfirmContext::WindowClose => {
                    self.force_closing = true;
                    self.state.app_ctx.locks.stop();
                    self.state.app_ctx.portwatch_scheduler.stop_and_join();
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
                DiffConfirmContext::LaunchGame { mode } => {
                    self.state.request_launch(mode);
                }
                DiffConfirmContext::ViewChanges => {}
            }
        }
    }

    fn handle_os_drag_and_drop(&mut self, ctx: &egui::Context) {
        let (hovered_count, dropped_paths): (usize, Vec<PathBuf>) = ctx.input(|i| {
            let hovered = i.raw.hovered_files.len();
            let dropped = i
                .raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect();
            (hovered, dropped)
        });

        if !dropped_paths.is_empty() {
            self.state.pending_mod_drop_paths.extend(dropped_paths);
            if self.state.active_route != Route::Mods {
                self.state.navigate(Route::Mods);
            }
        }

        if hovered_count > 0 {
            let screen = ctx.content_rect();
            Area::new(Id::unique("os_drag_overlay"))
                .fixed_pos(screen.min)
                .order(Order::Foreground)
                .interactable(false)
                .show(ctx, |ui| {
                    let painter = ui.painter();
                    painter.rect_filled(
                        screen,
                        CornerRadius::ZERO,
                        Color32::from_black_alpha(accessibility::modal_scrim_alpha()),
                    );
                    let box_rect = screen.shrink(36.0);
                    painter.rect_filled(
                        box_rect,
                        CornerRadius::same(16),
                        theme::with_alpha(theme::bg_surface_1(), 240),
                    );
                    painter.rect_stroke(
                        box_rect,
                        CornerRadius::same(16),
                        Stroke::new(2.0, theme::accent_pink()),
                        StrokeKind::Inside,
                    );
                    painter.text(
                        box_rect.center() - Vec2::new(0.0, 14.0),
                        Align2::CENTER_CENTER,
                        "Drop Mod Archives or Files to Stage & Preview",
                        theme::font_display(22.0),
                        theme::text_primary(),
                    );
                    painter.text(
                        box_rect.center() + Vec2::new(0.0, 18.0),
                        Align2::CENTER_CENTER,
                        "Supports .vmod, .zip, .7z, .dll, .asi, .luau, .dgtex, and folders — zero writes before review",
                        theme::font_body(13.5),
                        theme::accent_teal(),
                    );
                });
        }
    }

    fn render_left_rail(&mut self, ui: &mut egui::Ui) {
        let rail_w = accessibility::effective_rail_width(self.state.prefs.accessibility.ui_scale);
        Panel::left("vice_left_rail")
            .resizable(false)
            .exact_size(rail_w)
            .frame(
                Frame::new()
                    .fill(theme::bg_rail())
                    .stroke(Stroke::new(
                        accessibility::border_stroke_width(),
                        theme::border_subtle(),
                    ))
                    .inner_margin(Margin::symmetric(12, 14)),
            )
            .show(ui, |ui| {
                // Brand card with official square GTA VI cover thumbnail (`xbs_logo_480.png`)
                ui.horizontal(|ui| {
                    let logo_size = Vec2::new(46.0, 46.0);
                    let (logo_rect, _) = ui.allocate_exact_size(logo_size, egui::Sense::hover());
                    let painter = ui.painter();
                    if let Some(ref tex) = self.state.logo_texture {
                        widgets::paint_cover_image_cropped(
                            painter,
                            logo_rect,
                            tex,
                            0.5,
                            CornerRadius::same(8),
                        );
                        painter.rect_stroke(
                            logo_rect,
                            CornerRadius::same(8),
                            Stroke::new(1.5, theme::with_alpha(theme::accent_pink(), 165)),
                            StrokeKind::Inside,
                        );
                    } else {
                        painter.rect_filled(logo_rect, CornerRadius::same(8), theme::bg_surface_2());
                        painter.rect_stroke(
                            logo_rect,
                            CornerRadius::same(8),
                            Stroke::new(1.5, theme::accent_pink()),
                            StrokeKind::Inside,
                        );
                        painter.text(
                            logo_rect.center(),
                            Align2::CENTER_CENTER,
                            "VI",
                            theme::font_display(20.0),
                            theme::accent_gold(),
                        );
                    }

                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.label(
                            RichText::new("GRAND THEFT AUTO VI")
                                .font(theme::font_display(12.5))
                                .color(theme::text_primary()),
                        );
                        ui.label(
                            RichText::new("Hustler Native Launcher")
                                .font(theme::font_body(11.0))
                                .color(theme::accent_pink()),
                        );
                        let rel = self
                            .state
                            .bootstrap
                            .as_ref()
                            .and_then(|b| b.get("release_version"))
                            .and_then(|v| v.as_u64())
                            .map(|r| format!("Release {r}"))
                            .unwrap_or_else(|| "Port".to_string());
                        let vise = self
                            .state
                            .bootstrap
                            .as_ref()
                            .and_then(|b| b.get("vise_version"))
                            .and_then(|v| v.as_str())
                            .map(|v| format!(" · VISE {v}"))
                            .unwrap_or_default();
                        ui.label(
                            RichText::new(format!("{rel}{vise}"))
                                .font(theme::font_mono(10.0))
                                .color(theme::text_muted()),
                        );
                    });
                });

                ui.add_space(10.0);

                // Console Tier + Active Runner quick pill
                Frame::new()
                    .fill(theme::bg_surface_1())
                    .stroke(Stroke::new(
                        accessibility::border_stroke_width(),
                        theme::border_subtle(),
                    ))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(10, 7))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.horizontal(|ui| {
                            let tone = match self.state.console_tier {
                                ConsoleTier::SeriesX => BadgeTone::Teal,
                                ConsoleTier::SeriesS => BadgeTone::Gold,
                            };
                            widgets::pill_badge(ui, self.state.console_tier.display_name(), tone);
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if widgets::ghost_button(ui, "Switch").clicked() {
                                        self.state.navigate(Route::Runners);
                                    }
                                },
                            );
                        });
                        ui.add_space(3.0);
                        ui.label(
                            RichText::new(self.state.active_runner_name())
                                .font(theme::font_body(11.5))
                                .color(theme::text_secondary()),
                        );
                    });

                ui.add_space(12.0);
                ui.label(
                    RichText::new("NAVIGATION")
                        .font(theme::font_semibold(10.0))
                        .color(theme::text_muted()),
                );
                ui.add_space(4.0);

                // 6 Navigation items with active 3px sunset bar, AccessKit Role::Tab, and live badges
                let nav_row_h = if accessibility::is_relaxed_spacing_enabled() {
                    44.0
                } else {
                    38.0
                };
                for &route in Route::ALL {
                    let active = self.state.active_route == route;
                    let is_dirty = self.state.dirty_drafts.contains_key(&route);
                    let row_size = Vec2::new(ui.available_width(), nav_row_h);
                    let (rect, resp) = ui.allocate_exact_size(row_size, egui::Sense::click());
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if resp.clicked() {
                        self.state.navigate(route);
                    }

                    // Right-aligned badge indicator + spoken AccessKit suffix
                    let badge_info: Option<(String, Color32, String)> = if is_dirty {
                        Some((
                            "●".to_string(),
                            theme::accent_gold(),
                            "unsaved changes".to_string(),
                        ))
                    } else {
                        match route {
                            Route::Controls if self.state.nav_badges.controls_conflicts > 0 => {
                                let n = self.state.nav_badges.controls_conflicts;
                                Some((
                                    n.to_string(),
                                    theme::accent_crimson(),
                                    format!("{n} conflicts"),
                                ))
                            }
                            Route::Mods if self.state.nav_badges.mods_warnings > 0 => {
                                let n = self.state.nav_badges.mods_warnings;
                                Some((
                                    n.to_string(),
                                    theme::accent_gold(),
                                    format!("{n} warnings"),
                                ))
                            }
                            Route::Saves if self.state.nav_badges.saves_warning => Some((
                                "!".to_string(),
                                theme::accent_crimson(),
                                "save folder warning".to_string(),
                            )),
                            Route::PortWatch if self.state.nav_badges.portwatch_updates > 0 => {
                                let n = self.state.nav_badges.portwatch_updates;
                                Some((
                                    n.to_string(),
                                    theme::accent_teal(),
                                    format!("{n} updates"),
                                ))
                            }
                            Route::Diagnostics if self.state.nav_badges.diag_alerts > 0 => {
                                let n = self.state.nav_badges.diag_alerts;
                                Some((
                                    n.to_string(),
                                    theme::accent_gold(),
                                    format!("{n} alerts"),
                                ))
                            }
                            Route::Graphics if self.state.nav_badges.graphics_modified > 0 => {
                                let n = self.state.nav_badges.graphics_modified;
                                Some((
                                    n.to_string(),
                                    theme::accent_teal(),
                                    format!("{n} modified"),
                                ))
                            }
                            Route::Settings if self.state.launcher_update_tag.is_some() => Some((
                                "UPD".to_string(),
                                theme::accent_mint(),
                                "update available".to_string(),
                            )),
                            _ => None,
                        }
                    };

                    let accessible_nav_name = match &badge_info {
                        Some((_, _, spoken)) => format!("{}, {spoken}", route.label()),
                        None => route.label().to_string(),
                    };
                    resp.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::Role::Tab,
                            true,
                            active,
                            accessible_nav_name.clone(),
                        )
                    });

                    let painter = ui.painter();
                    let bg = if active {
                        theme::with_alpha(
                            theme::accent_pink(),
                            if accessibility::is_high_contrast_enabled() {
                                68
                            } else {
                                36
                            },
                        )
                    } else if resp.hovered() {
                        theme::bg_surface_2()
                    } else {
                        Color32::TRANSPARENT
                    };
                    painter.rect_filled(rect, CornerRadius::same(8), bg);
                    if active {
                        let bar = Rect::from_min_max(
                            Pos2::new(rect.left() + 1.0, rect.top() + 7.0),
                            Pos2::new(rect.left() + 4.5, rect.bottom() - 7.0),
                        );
                        painter.rect_filled(bar, CornerRadius::same(2), theme::accent_pink());
                        painter.rect_stroke(
                            rect,
                            CornerRadius::same(8),
                            Stroke::new(
                                accessibility::border_stroke_width(),
                                theme::with_alpha(theme::accent_pink(), 140),
                            ),
                            StrokeKind::Inside,
                        );
                    }

                    widgets::paint_nav_icon(
                        painter,
                        Pos2::new(rect.left() + 20.0, rect.center().y),
                        route,
                        if active {
                            theme::accent_pink()
                        } else {
                            theme::text_muted()
                        },
                    );
                    painter.text(
                        Pos2::new(rect.left() + 36.0, rect.center().y),
                        Align2::LEFT_CENTER,
                        route.label(),
                        theme::font_semibold(13.0),
                        if active {
                            theme::text_primary()
                        } else {
                            theme::text_secondary()
                        },
                    );

                    if let Some((txt, col, _)) = badge_info {
                        painter.text(
                            Pos2::new(rect.right() - 10.0, rect.center().y),
                            Align2::RIGHT_CENTER,
                            txt,
                            theme::font_semibold(11.5),
                            col,
                        );
                    }
                    accessibility::paint_focus_ring_if_focused(ui, &resp, CornerRadius::same(8));
                    ui.add_space(2.0);
                }

                // Bottom pinned Play & Status Dock
                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    ui.add_space(2.0);

                    // Live Console Drawer toggle
                    let console_lbl = if self.state.console_drawer.open {
                        format!("Hide Live Console ({})", self.state.console_drawer.lines.len())
                    } else {
                        format!("Live Console ({})", self.state.console_drawer.lines.len())
                    };
                    if ui
                        .add_sized(
                            Vec2::new(ui.available_width(), 28.0),
                            egui::Button::new(
                                RichText::new(console_lbl)
                                    .font(theme::font_mono(11.0))
                                    .color(theme::text_secondary()),
                            )
                            .fill(theme::bg_surface_1())
                            .stroke(Stroke::new(
                                accessibility::border_stroke_width(),
                                theme::border_subtle(),
                            ))
                            .corner_radius(CornerRadius::same(7)),
                        )
                        .clicked()
                    {
                        self.state.console_drawer.open = !self.state.console_drawer.open;
                    }

                    ui.add_space(5.0);

                    // Compact Display Target + 1-click Launcher Monitor Swap strip
                    Frame::new()
                        .fill(theme::bg_surface_1())
                        .stroke(Stroke::new(
                            accessibility::border_stroke_width(),
                            theme::border_subtle(),
                        ))
                        .corner_radius(CornerRadius::same(7))
                        .inner_margin(Margin::symmetric(8, 5))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            let disp_short = self
                                .state
                                .monitors
                                .effective_target()
                                .map(|m| format!("Disp #{} · {}p", m.index + 1, m.height))
                                .unwrap_or_else(|| "Disp #1".to_string());
                            let disp_hover = format!(
                                "Target Display: {}\nClick to open Display & Monitor Target layout in Graphics Studio.",
                                self.state.monitors.short_target_label()
                            );
                            ui.horizontal(|ui| {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let swap_tip = if self.state.monitors.is_multi_monitor() {
                                            "Move Launcher window to next connected display"
                                        } else {
                                            "Re-center Launcher window on current display"
                                        };
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new("Swap Win")
                                                        .font(theme::font_semibold(10.5))
                                                        .color(theme::accent_teal()),
                                                )
                                                .fill(BadgeTone::Teal.fill())
                                                .stroke(Stroke::new(
                                                    accessibility::border_stroke_width(),
                                                    BadgeTone::Teal.border(),
                                                ))
                                                .corner_radius(CornerRadius::same(5)),
                                            )
                                            .on_hover_text(swap_tip)
                                            .clicked()
                                        {
                                            self.state.move_launcher_window_monitor(None, true);
                                        }

                                        ui.with_layout(
                                            egui::Layout::left_to_right(egui::Align::Center),
                                            |ui| {
                                                if ui
                                                    .add(
                                                        egui::Button::new(
                                                            RichText::new(disp_short)
                                                                .font(theme::font_mono(10.5))
                                                                .color(theme::text_secondary()),
                                                        )
                                                        .fill(Color32::TRANSPARENT)
                                                        .stroke(Stroke::NONE),
                                                    )
                                                    .on_hover_text(disp_hover)
                                                    .clicked()
                                                {
                                                    self.state.navigate_to_subtab(
                                                        Route::Graphics,
                                                        "display",
                                                    );
                                                }
                                            },
                                        );
                                    },
                                );
                            });
                        });

                    ui.add_space(6.0);

                    // Pinned Primary Play CTA
                    let running = self.state.is_game_running();
                    let play_label = if running {
                        "GAME RUNNING"
                    } else {
                        "PLAY GTA VI"
                    };
                    let sub_label = if running {
                        self.state
                            .game_state
                            .pid
                            .map(|p| format!("PID {p} · Safety Lock On"))
                            .unwrap_or_else(|| "Active Session".to_string())
                    } else {
                        format!("{} · Direct Parity", self.state.console_tier.display_name())
                    };
                    if widgets::gradient_cta_button(
                        ui,
                        play_label,
                        Some(&sub_label),
                        Vec2::new(ui.available_width(), 46.0),
                        !running,
                    )
                    .clicked()
                    {
                        self.state.request_launch(LaunchMode::Normal);
                    }

                    ui.add_space(6.0);

                    // Status indicator line
                    ui.horizontal(|ui| {
                        let (status_tone, raw_status_txt) = if running {
                            (BadgeTone::Gold, "Session Active (Locked)")
                        } else if self.state.has_any_dirty() {
                            (BadgeTone::Pink, "Unsaved Drafts")
                        } else {
                            (BadgeTone::Mint, "Ready to Launch")
                        };
                        let dot_col = status_tone.accent();
                        let status_txt = widgets::format_semantic_text(status_tone, raw_status_txt);
                        let (dot_r, _) =
                            ui.allocate_exact_size(Vec2::splat(10.0), egui::Sense::hover());
                        ui.painter().circle_filled(dot_r.center(), 4.0, dot_col);
                        let resp = ui.label(
                            RichText::new(&status_txt)
                                .font(theme::font_semibold(11.5))
                                .color(dot_col),
                        );
                        resp.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::Role::Status, true, status_txt.clone())
                        });
                    });
                });
            });
    }

    fn render_global_alerts(&mut self, ui: &mut egui::Ui) {
        let running = self.state.is_game_running();
        if running {
            let detail = match self.state.game_state.pid {
                Some(pid) => format!(
                    "Game process active (PID {pid}). Profile switches, mod ops, settings.ini, and restart-only configs are locked to prevent file corruption."
                ),
                None => "Active game lockfile detected. File-mutating actions are read-only until the game exits.".to_string(),
            };
            widgets::callout_banner(
                ui,
                BadgeTone::Gold,
                "Game-Running Safety Lock Active",
                &detail,
                None,
            );
            ui.add_space(6.0);
        }

        // VISE frame_gen_compat conflict alert
        let vise_fg_conflict = self
            .state
            .preflight
            .as_ref()
            .and_then(|p| p.get("vise_fg_conflict"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        if vise_fg_conflict && !running {
            if widgets::callout_banner(
                ui,
                BadgeTone::Coral,
                "DLSS Frame Generation Blocked by bin\\vise.ini",
                "frame_generation is enabled in settings.ini while vise.ini has frame_gen_compat = off.",
                Some("Fix (Set safe)"),
            ) {
                self.state
                    .rpc
                    .call("global:fix_vise_fg", "launch:fix_vise_fg_compat", json!({}));
            }
            ui.add_space(6.0);
        }

        // Stale NGX crash markers alert (`%TEMP%\hustler_dlssnr_ngxf18.marker`)
        let has_dlssnr_marker = self
            .state
            .preflight
            .as_ref()
            .and_then(|p| p.get("ngx_dlssnr_marker"))
            .and_then(|v| v.as_bool())
            .or_else(|| {
                self.state
                    .bootstrap
                    .as_ref()
                    .and_then(|b| b.pointer("/alerts/ngx_dlssnr_marker"))
                    .and_then(|v| v.as_bool())
            })
            .unwrap_or(false);
        if has_dlssnr_marker {
            if widgets::callout_banner(
                ui,
                BadgeTone::Gold,
                "Stale DLSS 5 Neural Rendering Crash Marker Detected",
                "%TEMP%\\hustler_dlssnr_ngxf18.marker exists — Hustler will auto-disable Neural Rendering until cleared.",
                Some("Clear Marker"),
            ) {
                self.state.rpc.call(
                    "global:clear_marker",
                    "launch:clear_crash_marker",
                    json!({ "marker": "dlssnr" }),
                );
            }
            ui.add_space(6.0);
        }

        // Unsaved drafts bar
        if self.state.has_any_dirty() {
            let count = self.state.total_dirty_count();
            if widgets::callout_banner(
                ui,
                BadgeTone::Pink,
                &format!("{count} Unsaved Draft Change(s)"),
                "Review diffs or apply changes before launching the game.",
                Some("Review & Save"),
            ) {
                self.state.diff_confirm = Some(DiffConfirmRequest {
                    context: DiffConfirmContext::ViewChanges,
                });
            }
            ui.add_space(6.0);
        }
    }

    fn render_console_drawer(&mut self, ui: &mut egui::Ui) {
        if !self.state.console_drawer.open {
            return;
        }
        Panel::bottom("live_console_drawer")
            .resizable(true)
            .min_size(140.0)
            .max_size(380.0)
            .default_size(self.state.console_drawer.height)
            .frame(
                Frame::new()
                    .fill(theme::bg_rail())
                    .stroke(Stroke::new(
                        accessibility::border_stroke_width(),
                        theme::border_strong(),
                    ))
                    .inner_margin(Margin::symmetric(12, 8)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("LIVE LAUNCH CONSOLE")
                            .font(theme::font_semibold(11.5))
                            .color(theme::accent_teal()),
                    );
                    widgets::pill_badge(
                        ui,
                        &format!("{} lines", self.state.console_drawer.lines.len()),
                        BadgeTone::Neutral,
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut self.state.console_drawer.filter)
                            .hint_text("Filter console...")
                            .desired_width(180.0),
                    );
                    ui.checkbox(&mut self.state.console_drawer.follow_tail, "Follow");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if widgets::ghost_button(ui, "Close").clicked() {
                            self.state.console_drawer.open = false;
                        }
                        if widgets::ghost_button(ui, "Clear").clicked() {
                            self.state.console_drawer.clear();
                        }
                        if widgets::ghost_button(ui, "Copy").clicked() {
                            let all: String = self
                                .state
                                .console_drawer
                                .lines
                                .iter()
                                .map(|l| ansi::strip_ansi_str(l))
                                .collect::<Vec<_>>()
                                .join("\n");
                            ui.ctx().copy_text(all);
                        }
                    });
                });
                ui.add_space(4.0);

                let mut scroll = ScrollArea::vertical()
                    .id_salt("console_drawer_scroll")
                    .auto_shrink([false, false]);
                if self.state.console_drawer.follow_tail {
                    scroll = scroll.stick_to_bottom(true);
                }

                if self.state.console_drawer.lines.is_empty() {
                    scroll.show(ui, |ui| {
                        ui.label(
                            RichText::new("No live output yet - click PLAY GTA VI or open Diagnostics -> Log Inspector.")
                                .font(theme::font_mono(11.5))
                                .color(theme::text_muted()),
                        );
                    });
                } else {
                    let (matched, lines) = self.state.console_drawer.filtered_indices_and_lines();
                    let total = matched.len();
                    scroll.show_rows(ui, 16.0, total, |ui, row_range| {
                        for row_idx in row_range {
                            if let Some(line) = lines.get(matched[row_idx]) {
                                ui.label(ansi::ansi_line_to_layout_job(
                                    line,
                                    11.5,
                                    theme::text_secondary(),
                                ));
                            }
                        }
                    });
                }
            });
    }

    fn render_toasts(&mut self, ctx: &egui::Context) {
        self.state.prune_expired_toasts();
        if self.state.toasts.is_empty() {
            return;
        }
        let mut dismiss_id: Option<u64> = None;
        Area::new(Id::unique("toast_stack"))
            .anchor(Align2::RIGHT_BOTTOM, Vec2::new(-16.0, -16.0))
            .order(Order::Foreground)
            .show(ctx, |ui| {
                ui.set_max_width(360.0);
                for toast in &self.state.toasts {
                    let rendered_title = widgets::format_semantic_text(toast.tone, &toast.title);
                    Frame::new()
                        .fill(theme::bg_surface_2())
                        .stroke(Stroke::new(
                            accessibility::border_stroke_width().max(1.2),
                            toast.tone.border(),
                        ))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::symmetric(12, 9))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.label(
                                        RichText::new(&rendered_title)
                                            .font(theme::font_semibold(12.5))
                                            .color(toast.tone.accent()),
                                    );
                                    if !toast.message.is_empty() {
                                        ui.label(
                                            RichText::new(&toast.message)
                                                .font(theme::font_body(11.5))
                                                .color(theme::text_secondary()),
                                        );
                                    }
                                });
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::TOP),
                                    |ui| {
                                        if widgets::ghost_button(ui, "×").clicked() {
                                            dismiss_id = Some(toast.id);
                                        }
                                    },
                                );
                            });
                        });
                    ui.add_space(6.0);
                }
            });
        if let Some(id) = dismiss_id {
            self.state.toasts.retain(|t| t.id != id);
        }
        // Only schedule repaint while a toast is actively ticking down!
        if !self.state.toasts.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }

    fn handle_screenshot_qa(&mut self, ctx: &egui::Context) {
        let Some(ref job) = self.screenshot_job else {
            return;
        };
        self.screenshot_frames += 1;

        let shader_ready = !self.state.shader_rebuild.open
            || self.state.shader_rebuild.status.is_some();
        let monitors_ready = self.state.monitors.loaded
            || !matches!(self.state.active_route, Route::Home | Route::Graphics);
        let hydrated = self.state.cover_art_loaded
            && self.state.preflight.is_some()
            && self.state.view_ready_for_screenshot
            && shader_ready
            && monitors_ready;
        if hydrated {
            self.screenshot_ready_frames += 1;
        }

        // Wait 6 full settle frames AFTER active view + cover art + preflight hydrate
        // so egui modals, scroll areas, and layouts finish sizing cleanly (#88.1).
        let elapsed = self.screenshot_started_at.elapsed();
        let ready = self.screenshot_ready_frames >= 6;
        let timed_out = self.screenshot_frames >= 10 && elapsed >= Duration::from_millis(4000);

        if !self.screenshot_requested && (ready || timed_out) {
            self.screenshot_requested = true;
            let out_path = job.out_path.clone();
            let emitter = self.state.app_ctx.emitter.clone();
            ctx.request_screenshot(move |img| {
                let w = img.width() as u32;
                let h = img.height() as u32;
                if let Some(parent) = out_path.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                match image::save_buffer(
                    &out_path,
                    img.as_raw(),
                    w,
                    h,
                    image::ColorType::Rgba8,
                ) {
                    Ok(()) => eprintln!(
                        "[native-screenshot] Saved {} ({}x{})",
                        out_path.display(),
                        w,
                        h
                    ),
                    Err(err) => eprintln!(
                        "[native-screenshot] Failed saving {}: {err}",
                        out_path.display()
                    ),
                }
                emitter.request_force_close();
            });
        }

        if !self.screenshot_requested {
            ctx.request_repaint_after(Duration::from_millis(80));
        } else {
            // Keep repainting briefly until the next frame flushes the screenshot callback.
            ctx.request_repaint_after(Duration::from_millis(50));
        }
    }
    fn render_workspace_content(&mut self, ui: &mut egui::Ui) {
        self.render_global_alerts(ui);

        let preview_a11y_tab = self
            .state
            .screenshot_state
            .as_deref()
            .is_some_and(|s| s == "accessibility" || s.starts_with("accessibility_"));
        if preview_a11y_tab {
            views::accessibility_tab::render_accessibility_tab(ui, &mut self.state);
            self.state.view_ready_for_screenshot = true;
        } else {
            match self.state.active_route {
                Route::Home => self.home_view.ui(ui, &mut self.state),
                Route::Runners => self.runners_view.ui(ui, &mut self.state),
                Route::Graphics => self.graphics_view.ui(ui, &mut self.state),
                Route::Controls => self.controls_view.ui(ui, &mut self.state),
                Route::Mods => self.mods_view.ui(ui, &mut self.state),
                Route::Saves => self.saves_view.ui(ui, &mut self.state),
                Route::PortWatch => self.portwatch_view.ui(ui, &mut self.state),
                Route::Diagnostics => self.diagnostics_view.ui(ui, &mut self.state),
                Route::Settings => self.settings_view.ui(ui, &mut self.state),
            }
        }
    }
}

impl eframe::App for LauncherApp {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.init_hwnd_once(frame);
        self.drain_cover_art(&ctx);
        self.drain_host_events(&ctx);
        self.drain_rpc_responses(&ctx);
        self.process_gamepad_navigation(&ctx);
        self.process_pending_actions(&ctx);

        // Dirty-close guard (cancels native Win32 close if drafts are unsaved)
        if ctx.input(|i| i.viewport().close_requested()) && !self.force_closing {
            if self.state.has_any_dirty() {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.state.diff_confirm = Some(DiffConfirmRequest {
                    context: DiffConfirmContext::WindowClose,
                });
            } else {
                self.state.app_ctx.locks.stop();
            }
        }

        // 1. Left Rail
        self.render_left_rail(ui);

        // 2. Optional Collapsible Live Console Drawer
        self.render_console_drawer(ui);

        // 3. Main Workspace Canvas (with Tier 3 Ultrawide Responsive Max-Width Ergonomics)
        CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(theme::bg_canvas())
                    .inner_margin(Margin::symmetric(18, 16)),
            )
            .show(ui, |ui| {
                let full_rect = ui.max_rect();
                let avail_w = full_rect.width();
                let target_w =
                    compute_workspace_width(avail_w, &self.state.prefs.ultrawide_layout_mode);
                if avail_w > target_w + 1.0 {
                    let side = ((avail_w - target_w) * 0.5).max(0.0);
                    let centered = Rect::from_min_max(
                        Pos2::new(full_rect.left() + side, full_rect.top()),
                        Pos2::new(full_rect.right() - side, full_rect.bottom()),
                    );
                    ui.scope_builder(egui::UiBuilder::new().max_rect(centered), |ui| {
                        self.render_workspace_content(ui);
                    });
                } else {
                    self.render_workspace_content(ui);
                }
            });

        // Optional subtle Controller Navigation HUD bar ONLY when ON & gamepad attached
        if self.state.prefs.controller_nav_enabled && self.state.gamepad_connected_slot.is_some() {
            Area::new(Id::unique("gamepad_nav_hud"))
                .anchor(
                    Align2::CENTER_BOTTOM,
                    Vec2::new(
                        accessibility::effective_rail_width(self.state.prefs.accessibility.ui_scale)
                            * 0.5,
                        -10.0,
                    ),
                )
                .order(Order::Foreground)
                .interactable(false)
                .show(&ctx, |ui| {
                    Frame::new()
                        .fill(theme::with_alpha(theme::bg_rail(), 235))
                        .stroke(Stroke::new(
                            accessibility::border_stroke_width(),
                            theme::with_alpha(theme::accent_teal(), 130),
                        ))
                        .corner_radius(CornerRadius::same(14))
                        .inner_margin(Margin::symmetric(12, 4))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new("PAD NAV:  LB/RB Views  ·  D-Pad Focus  ·  R-Stick Scroll  ·  A Select  ·  B Back  ·  Y Play")
                                    .font(theme::font_mono(10.5))
                                    .color(theme::accent_teal()),
                            );
                        });
                });
        }

        // 4. Global Modals, Drag-and-Drop Overlay, Toasts & Focus Ring
        modals::diff_confirm::show(&ctx, &mut self.state);
        modals::license_setup::show(&ctx, &mut self.state);
        modals::shader_rebuild::show(&ctx, &mut self.state);
        self.handle_os_drag_and_drop(&ctx);
        self.render_toasts(&ctx);
        accessibility::paint_global_focus_ring(&ctx);

        // 5. One-shot post-warmup / minimize / game-launch working-set relief
        self.check_soft_working_set_trim(&ctx);

        // 6. Automated Native Screenshot QA Hook
        self.handle_screenshot_qa(&ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // Ensure any active shader rebuild or live log tail stops cleanly on shutdown.
        if self.state.shader_rebuild.running {
            let _ = crate::services::shaders::handle("cancel", json!({}), &self.state.app_ctx);
        }
        let _ = crate::services::logs::handle(
            "unsubscribe_live",
            json!({}),
            &self.state.app_ctx,
        );
        self.state.app_ctx.discord_rpc.stop();
        self.state.app_ctx.locks.stop();
        self.state.app_ctx.portwatch_scheduler.stop_and_join();
        self.key_capture = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::prefs::{ULTRAWIDE_LAYOUT_COMPACT_CENTERED, ULTRAWIDE_LAYOUT_FULL_WIDTH};

    #[test]
    fn ultrawide_workspace_width_clamps_in_compact_and_expands_in_full_width() {
        assert_eq!(
            compute_workspace_width(1020.0, ULTRAWIDE_LAYOUT_COMPACT_CENTERED),
            1020.0
        );
        assert_eq!(
            compute_workspace_width(1600.0, ULTRAWIDE_LAYOUT_COMPACT_CENTERED),
            1600.0
        );
        assert_eq!(
            compute_workspace_width(3180.0, ULTRAWIDE_LAYOUT_COMPACT_CENTERED),
            ULTRAWIDE_COMPACT_MAX_WIDTH
        );
        assert_eq!(
            compute_workspace_width(4860.0, ULTRAWIDE_LAYOUT_COMPACT_CENTERED),
            ULTRAWIDE_COMPACT_MAX_WIDTH
        );
        assert_eq!(
            compute_workspace_width(3180.0, ULTRAWIDE_LAYOUT_FULL_WIDTH),
            3180.0
        );
        assert_eq!(
            compute_workspace_width(4860.0, ULTRAWIDE_LAYOUT_FULL_WIDTH),
            4860.0
        );
        assert_eq!(compute_workspace_width(-10.0, ULTRAWIDE_LAYOUT_COMPACT_CENTERED), 0.0);
    }

    #[test]
    fn responsive_grid_columns_scales_for_21_9_and_32_9_viewports() {
        assert_eq!(responsive_grid_columns(1020.0), 2);
        assert_eq!(responsive_grid_columns(1600.0), 2);
        assert_eq!(responsive_grid_columns(1650.0), 3);
        assert_eq!(responsive_grid_columns(2299.0), 3);
        assert_eq!(responsive_grid_columns(2300.0), 4);
        assert_eq!(responsive_grid_columns(4800.0), 4);
    }
}
