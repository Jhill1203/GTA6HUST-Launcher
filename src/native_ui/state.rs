use crate::core::locks::GameStateSnapshot;
use crate::core::paths::ConsoleTier;
use crate::core::prefs::LauncherPrefs;
use crate::ipc::dispatch::AppContext;
use crate::native_ui::bridge::RpcClient;
use crate::native_ui::widgets::BadgeTone;
use crate::services::monitors::MonitorInfo;
use crate::services::runners::ResolvedRunnerSpec;
use serde_json::{Value, json};
use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Instant;

pub const MAX_CONSOLE_LOG_LINES: usize = 4000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Route {
    Home,
    Runners,
    Graphics,
    Controls,
    Mods,
    Saves,
    PortWatch,
    Diagnostics,
    Settings,
}

impl Route {
    pub const ALL: &'static [Route] = &[
        Route::Home,
        Route::Runners,
        Route::Graphics,
        Route::Controls,
        Route::Mods,
        Route::Saves,
        Route::PortWatch,
        Route::Diagnostics,
        Route::Settings,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Route::Home => "home",
            Route::Runners => "runners",
            Route::Graphics => "graphics",
            Route::Controls => "controls",
            Route::Mods => "mods",
            Route::Saves => "saves",
            Route::PortWatch => "portwatch",
            Route::Diagnostics => "diagnostics",
            Route::Settings => "settings",
        }
    }

    pub fn from_str_opt(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "home" | "hub" | "launch" => Some(Route::Home),
            "runners" | "runner" => Some(Route::Runners),
            "graphics" | "gfx" => Some(Route::Graphics),
            "controls" | "input" | "bindings" => Some(Route::Controls),
            "mods" | "mod" => Some(Route::Mods),
            "saves" | "save" | "save-vault" | "save_vault" => Some(Route::Saves),
            "portwatch" | "portwatch-vi" | "pw" | "tracker" => Some(Route::PortWatch),
            "diagnostics" | "diag" | "logs" | "backups" | "setup" => Some(Route::Diagnostics),
            "settings" | "prefs" | "themes" | "config" => Some(Route::Settings),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Route::Home => "Launch Hub",
            Route::Runners => "Runners",
            Route::Graphics => "Graphics Studio",
            Route::Controls => "Controls Lab",
            Route::Mods => "Mod Manager",
            Route::Saves => "Saves",
            Route::PortWatch => "PortWatch VI",
            Route::Diagnostics => "Diagnostics & Backups",
            Route::Settings => "Settings",
        }
    }
}

#[derive(Debug, Clone)]
pub struct DirtyDraft {
    pub view: Route,
    pub label: String,
    pub count: usize,
    pub summary_lines: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct Toast {
    pub id: u64,
    pub tone: BadgeTone,
    pub title: String,
    pub message: String,
    pub created_at: Instant,
    pub ttl_secs: f32,
}

#[derive(Debug, Clone, Default)]
pub struct NavBadgeCounts {
    pub runners_count: Option<usize>,
    pub graphics_modified: usize,
    pub controls_conflicts: usize,
    pub mods_active: usize,
    pub mods_warnings: usize,
    pub saves_warning: bool,
    pub portwatch_updates: usize,
    pub diag_alerts: usize,
}

#[derive(Debug, Clone)]
pub struct ConsoleLogState {
    pub open: bool,
    pub height: f32,
    pub follow_tail: bool,
    pub filter: String,
    pub lines: VecDeque<String>,
    generation: u64,
    cached_filter_low: String,
    cached_gen: u64,
    cached_indices: Vec<usize>,
}

impl Default for ConsoleLogState {
    fn default() -> Self {
        Self {
            open: false,
            height: 210.0,
            follow_tail: true,
            filter: String::new(),
            lines: VecDeque::new(),
            generation: 0,
            cached_filter_low: String::new(),
            cached_gen: u64::MAX,
            cached_indices: Vec::new(),
        }
    }
}

impl ConsoleLogState {
    pub fn push_lines<I: IntoIterator<Item = String>>(&mut self, incoming: I) {
        let mut pushed = false;
        for line in incoming {
            if self.lines.len() >= MAX_CONSOLE_LOG_LINES {
                self.lines.pop_front();
            }
            self.lines.push_back(line);
            pushed = true;
        }
        if pushed {
            self.generation = self.generation.wrapping_add(1);
        }
    }

    pub fn clear(&mut self) {
        self.lines.clear();
        self.lines.shrink_to_fit();
        self.cached_indices.clear();
        self.cached_indices.shrink_to_fit();
        self.generation = self.generation.wrapping_add(1);
        self.cached_gen = u64::MAX;
    }

    /// Returns cached matching line indices and a shared borrow of `lines` so
    /// `render_console_drawer` avoids re-allocating or lowercasing up to 4,000 log lines per repaint.
    pub fn filtered_indices_and_lines(&mut self) -> (&[usize], &VecDeque<String>) {
        let filter_low = self.filter.trim().to_ascii_lowercase();
        if self.cached_gen != self.generation || self.cached_filter_low != filter_low {
            self.cached_indices.clear();
            for (idx, line) in self.lines.iter().enumerate() {
                if filter_low.is_empty() || line.to_ascii_lowercase().contains(&filter_low) {
                    self.cached_indices.push(idx);
                }
            }
            self.cached_filter_low = filter_low;
            self.cached_gen = self.generation;
        }
        (&self.cached_indices, &self.lines)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffConfirmContext {
    WindowClose,
    LaunchGame { mode: LaunchMode },
    ViewChanges,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchMode {
    Normal,
    NoNativeMods,
    FullVanilla,
}

impl LaunchMode {
    pub fn as_str(self) -> &'static str {
        match self {
            LaunchMode::Normal => "normal",
            LaunchMode::NoNativeMods => "no_native_mods",
            LaunchMode::FullVanilla => "full_vanilla",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            LaunchMode::Normal => "Standard Launch",
            LaunchMode::NoNativeMods => "No Hustler Native Mods (LARP_NO_MODS=1)",
            LaunchMode::FullVanilla => "Full Vanilla Bypass (Pauses VISE Proxy)",
        }
    }
}

#[derive(Debug, Clone)]
pub struct DiffConfirmRequest {
    pub context: DiffConfirmContext,
}

#[derive(Debug, Clone)]
pub struct SafeLaunchModalState {
    pub open: bool,
    pub mode: LaunchMode,
    pub temp_enable_builtin_kbm: bool,
}

impl Default for SafeLaunchModalState {
    fn default() -> Self {
        Self {
            open: false,
            mode: LaunchMode::Normal,
            temp_enable_builtin_kbm: true,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SetupWizardState {
    pub open: bool,
    pub license_accepted: bool,
    pub fetch_nvidia: bool,
    pub shader_threads: u32,
    pub running: bool,
    pub step_label: String,
    pub progress_pct: f32,
    pub log_lines: VecDeque<String>,
    pub last_error: Option<String>,
}

impl Default for SetupWizardState {
    fn default() -> Self {
        let default_threads = std::thread::available_parallelism()
            .map(|n| (n.get() / 2).max(1) as u32)
            .unwrap_or(4);
        Self {
            open: false,
            license_accepted: false,
            fetch_nvidia: true,
            shader_threads: default_threads,
            running: false,
            step_label: "Ready to verify and build port files".to_string(),
            progress_pct: 0.0,
            log_lines: VecDeque::new(),
            last_error: None,
        }
    }
}

impl SetupWizardState {
    pub fn release_transient_buffers(&mut self) {
        if !self.running {
            self.log_lines.clear();
            self.log_lines.shrink_to_fit();
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ShaderActionMode {
    #[default]
    Incremental,
    CleanFull,
    ClearPsoOnly,
}

#[derive(Debug, Clone)]
pub struct ShaderRebuildState {
    pub open: bool,
    pub mode: ShaderActionMode,
    pub threads: u32,
    pub threads_initialized: bool,
    pub backup_existing_pack: bool,
    pub also_clear_pso_cache: bool,
    pub include_collected: bool,
    pub loading_status: bool,
    pub status: Option<Value>,
    pub running: bool,
    pub cancelling: bool,
    pub clearing_pso: bool,
    pub started_at: Option<Instant>,
    pub stage: String,
    pub message: String,
    pub percent: f32,
    pub completed_parts: u32,
    pub total_parts: u32,
    pub elapsed_secs: f64,
    pub last_error: Option<String>,
    pub last_success: Option<String>,
    pub log_lines: VecDeque<String>,
}

impl Default for ShaderRebuildState {
    fn default() -> Self {
        let default_threads = std::thread::available_parallelism()
            .map(|n| n.get().div_ceil(2).clamp(1, 256) as u32)
            .unwrap_or(4);
        Self {
            open: false,
            mode: ShaderActionMode::Incremental,
            threads: default_threads,
            threads_initialized: false,
            backup_existing_pack: true,
            also_clear_pso_cache: false,
            include_collected: false,
            loading_status: false,
            status: None,
            running: false,
            cancelling: false,
            clearing_pso: false,
            started_at: None,
            stage: "idle".to_string(),
            message: "Select a mode and click Rebuild Shaders or Clear PSO Cache.".to_string(),
            percent: 0.0,
            completed_parts: 0,
            total_parts: 0,
            elapsed_secs: 0.0,
            last_error: None,
            last_success: None,
            log_lines: VecDeque::new(),
        }
    }
}

impl ShaderRebuildState {
    pub fn release_transient_buffers(&mut self) {
        if !self.running && !self.clearing_pso {
            self.log_lines.clear();
            self.log_lines.shrink_to_fit();
            self.status = None;
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct MonitorStateSnapshot {
    pub monitors: Vec<MonitorInfo>,
    pub target_game_monitor: Option<String>,
    pub effective_target_device: Option<String>,
    pub launcher_monitor_device: Option<String>,
    pub live_game_running: bool,
    pub live_game_monitor: Option<String>,
    pub live_game_hwnd: Option<isize>,
    pub loaded: bool,
}

impl MonitorStateSnapshot {
    pub fn parse_from_value(val: &Value) -> Option<Self> {
        let monitors_val = val.get("monitors")?;
        let monitors: Vec<MonitorInfo> = serde_json::from_value(monitors_val.clone()).ok()?;
        Some(Self {
            monitors,
            target_game_monitor: val
                .get("target_game_monitor")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
            effective_target_device: val
                .get("effective_target_device")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
            launcher_monitor_device: val
                .get("launcher_monitor_device")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
            live_game_running: val
                .get("live_game_running")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            live_game_monitor: val
                .get("live_game_monitor")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
            live_game_hwnd: val.get("live_game_hwnd").and_then(|v| v.as_i64()).map(|n| n as isize),
            loaded: true,
        })
    }

    pub fn is_multi_monitor(&self) -> bool {
        self.monitors.len() > 1
    }

    pub fn effective_target(&self) -> Option<&MonitorInfo> {
        if let Some(ref dev) = self.effective_target_device {
            if let Some(m) = self
                .monitors
                .iter()
                .find(|m| m.device_name.eq_ignore_ascii_case(dev))
            {
                return Some(m);
            }
        }
        self.monitors
            .iter()
            .find(|m| m.is_primary)
            .or_else(|| self.monitors.first())
    }

    pub fn monitor_by_device(&self, device: &str) -> Option<&MonitorInfo> {
        self.monitors
            .iter()
            .find(|m| m.device_name.eq_ignore_ascii_case(device))
    }

    pub fn short_target_label(&self) -> String {
        let Some(m) = self.effective_target() else {
            return "Primary Display".to_string();
        };
        let num = m.index + 1;
        let hz = if m.refresh_hz > 1 {
            format!(" · {} Hz", m.refresh_hz)
        } else {
            String::new()
        };
        if m.is_primary && self.target_game_monitor.is_none() {
            format!("#{num} Primary ({}x{}{hz})", m.width, m.height)
        } else {
            format!("#{num} {} ({}x{}{hz})", truncate_label(&m.friendly_name, 18), m.width, m.height)
        }
    }

    pub fn hero_pill_label(&self) -> String {
        let Some(m) = self.effective_target() else {
            return "Display: Primary".to_string();
        };
        let num = m.index + 1;
        let suffix = if m.is_primary { "Primary" } else { "Target" };
        if m.refresh_hz > 1 {
            format!("Display #{num} · {}x{} {}Hz ({suffix})", m.width, m.height, m.refresh_hz)
        } else {
            format!("Display #{num} · {}x{} ({suffix})", m.width, m.height)
        }
    }
}

fn truncate_label(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let collected: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{collected}...")
    } else {
        collected
    }
}

pub struct SharedAppState {
    pub active_route: Route,
    pub pending_route: Option<Route>,
    pub requested_subtab: Option<(Route, String)>,

    // Hydrated backend payloads
    pub bootstrap: Option<Value>,
    pub preflight: Option<Value>,
    pub game_state: GameStateSnapshot,
    pub console_tier: ConsoleTier,
    pub active_runner: Option<Value>,
    pub active_runner_spec: Option<ResolvedRunnerSpec>,
    pub prefs: LauncherPrefs,
    pub monitors: MonitorStateSnapshot,

    // Global alerts & interactive states
    pub dirty_drafts: BTreeMap<Route, DirtyDraft>,
    pub nav_badges: NavBadgeCounts,
    pub console_drawer: ConsoleLogState,
    pub toasts: Vec<Toast>,
    next_toast_id: u64,

    // Native GPU Cover Textures (loaded async read-only from `<game-dir>`)
    pub splash_texture: Option<egui::TextureHandle>,
    pub logo_texture: Option<egui::TextureHandle>,
    pub cover_art_loaded: bool,

    // Drag-and-drop & global modals
    pub pending_mod_drop_paths: Vec<PathBuf>,
    pub diff_confirm: Option<DiffConfirmRequest>,
    pub safe_launch_modal: SafeLaunchModalState,
    pub setup_wizard: SetupWizardState,
    pub shader_rebuild: ShaderRebuildState,
    pub pending_save_all_then_action: Option<DiffConfirmContext>,
    pub pending_discard_all: bool,
    pub launch_in_flight: bool,

    // Settings / Controller Nav / Discord / Update live shell states
    pub key_capture_active: bool,
    pub gamepad_connected_slot: Option<u32>,
    pub launcher_update_tag: Option<String>,
    pub discord_status: Option<Value>,

    // Automated Screenshot QA hooks
    pub screenshot_mode: bool,
    pub screenshot_state: Option<String>,
    pub view_ready_for_screenshot: bool,

    // Core handles
    pub rpc: Arc<RpcClient>,
    pub app_ctx: Arc<AppContext>,
}

impl SharedAppState {
    pub fn new(
        initial_route: Route,
        rpc: Arc<RpcClient>,
        app_ctx: Arc<AppContext>,
        screenshot_mode: bool,
        screenshot_state: Option<String>,
    ) -> Self {
        let console_tier = app_ctx.paths.read_console_tier();
        let game_state = app_ctx.locks.snapshot();
        let prefs = crate::core::prefs::load_prefs(&app_ctx.paths);
        Self {
            active_route: initial_route,
            pending_route: None,
            requested_subtab: None,
            bootstrap: None,
            preflight: None,
            game_state,
            console_tier,
            active_runner: None,
            active_runner_spec: None,
            prefs,
            monitors: MonitorStateSnapshot::default(),
            dirty_drafts: BTreeMap::new(),
            nav_badges: NavBadgeCounts::default(),
            console_drawer: ConsoleLogState::default(),
            toasts: Vec::new(),
            next_toast_id: 1,
            splash_texture: None,
            logo_texture: None,
            cover_art_loaded: false,
            pending_mod_drop_paths: Vec::new(),
            diff_confirm: None,
            safe_launch_modal: SafeLaunchModalState::default(),
            setup_wizard: SetupWizardState::default(),
            shader_rebuild: ShaderRebuildState::default(),
            pending_save_all_then_action: None,
            pending_discard_all: false,
            launch_in_flight: false,
            key_capture_active: false,
            gamepad_connected_slot: None,
            launcher_update_tag: None,
            discord_status: None,
            screenshot_mode,
            screenshot_state,
            view_ready_for_screenshot: false,
            rpc,
            app_ctx,
        }
    }

    pub fn is_game_running(&self) -> bool {
        self.game_state.is_locked() || self.launch_in_flight
    }

    pub fn has_any_dirty(&self) -> bool {
        !self.dirty_drafts.is_empty()
    }

    pub fn total_dirty_count(&self) -> usize {
        self.dirty_drafts.values().map(|d| d.count.max(1)).sum()
    }

    pub fn set_dirty(&mut self, route: Route, draft: Option<DirtyDraft>) {
        match draft {
            Some(d) if d.count > 0 || !d.summary_lines.is_empty() => {
                self.dirty_drafts.insert(route, d);
            }
            _ => {
                self.dirty_drafts.remove(&route);
            }
        }
        self.app_ctx
            .dirty
            .store(!self.dirty_drafts.is_empty(), Ordering::Relaxed);
    }

    pub fn navigate(&mut self, route: Route) {
        if self.active_route != route {
            self.pending_route = Some(route);
        }
    }

    pub fn navigate_to_subtab(&mut self, route: Route, subtab: impl Into<String>) {
        self.requested_subtab = Some((route, subtab.into()));
        self.pending_route = Some(route);
    }

    pub fn take_requested_subtab(&mut self, route: Route) -> Option<String> {
        if self.requested_subtab.as_ref().is_some_and(|(r, _)| *r == route) {
            self.requested_subtab.take().map(|(_, s)| s)
        } else {
            None
        }
    }

    pub fn push_toast(&mut self, tone: BadgeTone, title: impl Into<String>, message: impl Into<String>) {
        let id = self.next_toast_id;
        self.next_toast_id += 1;
        let ttl = match tone {
            BadgeTone::Crimson | BadgeTone::Gold => 7.0,
            _ => 4.5,
        };
        if self.toasts.len() >= 5 {
            self.toasts.remove(0);
        }
        self.toasts.push(Toast {
            id,
            tone,
            title: title.into(),
            message: message.into(),
            created_at: Instant::now(),
            ttl_secs: ttl,
        });
    }

    pub fn prune_expired_toasts(&mut self) {
        self.toasts
            .retain(|t| t.created_at.elapsed().as_secs_f32() < t.ttl_secs);
    }

    pub fn refresh_global_state(&self) {
        self.rpc.call("global:bootstrap", "app:get_bootstrap", json!({}));
        self.rpc.call("global:preflight", "launch:get_preflight", json!({}));
        self.rpc.call(
            "global:active_runner",
            "runners:get_active_spec",
            json!({ "console": self.console_tier.as_str() }),
        );
        self.rpc
            .call("global:portwatch_state", "portwatch:get_state", json!({}));
        self.refresh_monitors();
    }

    pub fn refresh_monitors(&self) {
        self.rpc
            .call("global:monitors_list", "monitors:list", json!({}));
    }

    pub fn set_game_monitor(&self, device_name: Option<&str>) {
        self.rpc.call(
            "global:monitors_set",
            "monitors:set_game_monitor",
            json!({ "device_name": device_name }),
        );
    }

    pub fn swap_game_monitor(&self, also_move_live: bool) {
        self.rpc.call(
            "global:monitors_swap",
            "monitors:swap_game_monitor",
            json!({ "also_move_live": also_move_live }),
        );
    }

    pub fn move_live_game_monitor(&self, device_name: Option<&str>, swap_next: bool) {
        self.rpc.call(
            "global:monitors_move_game",
            "monitors:move_live_game",
            json!({
                "device_name": device_name,
                "swap_next": swap_next,
            }),
        );
    }

    pub fn move_launcher_window_monitor(&self, device_name: Option<&str>, swap_next: bool) {
        self.rpc.call(
            "global:monitors_move_launcher",
            "monitors:move_launcher_window",
            json!({
                "device_name": device_name,
                "swap_next": swap_next,
            }),
        );
    }

    /// Initiate launch: if unsaved drafts exist, opens `diff_confirm` first;
    /// if Safe/Vanilla mode requested, opens `safe_launch_modal`; else spawns directly!
    pub fn request_launch(&mut self, mode: LaunchMode) {
        if self.is_game_running() {
            self.push_toast(
                BadgeTone::Gold,
                "Game Already Running",
                "Close the active game session before launching again.",
            );
            return;
        }
        if self.has_any_dirty() {
            self.diff_confirm = Some(DiffConfirmRequest {
                context: DiffConfirmContext::LaunchGame { mode },
            });
            return;
        }
        if mode != LaunchMode::Normal {
            self.safe_launch_modal.mode = mode;
            self.safe_launch_modal.open = true;
            return;
        }
        self.execute_launch(LaunchMode::Normal, false);
    }

    pub fn execute_launch(&mut self, mode: LaunchMode, temp_enable_builtin_kbm: bool) {
        self.launch_in_flight = true;
        self.console_drawer.open = true;
        self.rpc.call(
            "global:play",
            "launch:play",
            json!({
                "mode": mode.as_str(),
                "console": self.console_tier.as_str(),
                "temp_enable_builtin_kbm": temp_enable_builtin_kbm,
                "env_overrides": self.prefs.env_overrides,
            }),
        );
    }

    pub fn open_setup_wizard(&mut self) {
        self.setup_wizard.open = true;
        self.setup_wizard.last_error = None;
    }

    pub fn open_shader_rebuild(&mut self) {
        self.shader_rebuild.open = true;
        if !self.shader_rebuild.running {
            self.shader_rebuild.last_error = None;
            self.shader_rebuild.last_success = None;
        }
        self.refresh_shader_status();
    }

    pub fn refresh_shader_status(&mut self) {
        self.shader_rebuild.loading_status = true;
        self.rpc
            .call("global:shader_status", "shaders:get_status", json!({}));
    }

    pub fn active_runner_name(&self) -> &str {
        self.active_runner_spec
            .as_ref()
            .map(|s| s.runner_name.as_str())
            .or_else(|| {
                self.active_runner
                    .as_ref()
                    .and_then(|v| v.get("name"))
                    .and_then(|v| v.as_str())
            })
            .unwrap_or("Hustler — Current Install")
    }

    pub fn active_runner_is_builtin(&self) -> bool {
        self.active_runner_spec
            .as_ref()
            .map(|s| s.is_builtin)
            .unwrap_or(true)
    }

    pub fn active_runner_supports_full_vanilla(&self) -> bool {
        self.active_runner_spec
            .as_ref()
            .map(|s| s.supports_full_vanilla_swap)
            .unwrap_or(true)
    }
}
